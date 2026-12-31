//! Stratum client for Verus (VRSC) pools.
//!
//! Verus uses the Zcash/Equihash-compatible wire protocol rather than the
//! Bitcoin one: the pool sends the complete block template (header fields,
//! nBits, nTime and the partial 1344-byte solution) and the miner returns a
//! solved solution. There is no coinbase construction or merkle branch
//! handling on the miner side.
//!
//! Handshake and notifications handled here:
//!
//! 1. `mining.subscribe`      -> `["session", "<extranonce1 hex>", ...]`
//! 2. `mining.authorize`      -> `true`
//! 3. `mining.set_target`     -> 32-byte target, display (big-endian) hex
//! 4. `mining.notify`         -> job template
//! 5. `mining.submit`         -> `[worker, job_id, ntime, extranonce2, solution]`
//!
//! VIPoR (and compatible pools) send a 10-field `mining.notify`:
//!
//! ```text
//! [job_id, version, prevhash, merkleroot, hashReserved,
//!  ntime, nbits, clean, solution_prefix, header_140]
//! ```
//!
//! The optional 10th field is the full 140-byte header with the 32-byte nonce
//! already filled in. That nonce is bound into the PBaaS `hashPreHeader` at
//! `solution[92..124]`, so it must not be modified. Instead we roll the last
//! 15 bytes of the solution (`solution[1329..1344]`), which are outside every
//! field covered by the PBaaS pre-header hash.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::blake2b::blake2b_verus_personal;

/// Fixed Verus block header size in bytes.
pub const HEADER_LEN: usize = 140;
/// Fixed Verus solution size in bytes.
pub const SOLUTION_LEN: usize = 1344;
/// Serialized Verus block header buffer: 140-byte header + CompactSize + solution.
pub const TEMPLATE_LEN: usize = 1487;
/// Start of the 1344-byte solution inside the 1487-byte template.
pub const SOLUTION_START: usize = 143;
/// Start of the 15-byte nonce tail inside the 1344-byte solution.
pub const TAIL_START: usize = 1329;
/// Length of the miner-rolled nonce tail at the end of the solution.
pub const TAIL_LEN: usize = 15;

/// A parsed Stratum JSON-RPC message.
#[derive(Debug, Clone)]
pub enum StratumMessage {
    /// A response to a request we sent (matched by `id`).
    Response { id: i64, result: Value, error: Value },
    /// A server-initiated method call (e.g. `mining.notify`).
    Notify { method: String, params: Vec<Value> },
    /// Anything we could not parse into the above.
    Other(Value),
}

impl StratumMessage {
    /// Parse a raw JSON line into a [`StratumMessage`].
    pub fn parse(line: &str) -> Option<StratumMessage> {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        Some(Self::from_value(v))
    }

    fn from_value(v: Value) -> StratumMessage {
        // Server-initiated call: has a string `method` and no `id` (or null id).
        if let Some(method) = v.get("method").and_then(|m| m.as_str()) {
            let params = v
                .get("params")
                .and_then(|p| p.as_array())
                .cloned()
                .unwrap_or_default();
            return StratumMessage::Notify {
                method: method.to_string(),
                params,
            };
        }

        // Response to our request: has an `id`.
        if let Some(id) = v.get("id").and_then(|i| i.as_i64()) {
            let result = v.get("result").cloned().unwrap_or(Value::Null);
            let error = v.get("error").cloned().unwrap_or(Value::Null);
            return StratumMessage::Response { id, result, error };
        }

        StratumMessage::Other(v)
    }
}

/// Decode an even-length hex string (whitespace trimmed) into bytes.
pub fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err(format!("odd hex length ({} chars)", b.len()));
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        let hi = hex_nibble(b[i]).ok_or_else(|| format!("invalid hex byte at offset {i}"))?;
        let lo = hex_nibble(b[i + 1]).ok_or_else(|| format!("invalid hex byte at offset {}", i + 1))?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

#[inline]
fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Encode bytes as lowercase hex.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Encode a 32-byte internal-order hash as reversed (display) hex.
pub fn display_hash_hex(hash_le: &[u8; 32]) -> String {
    let mut rev = *hash_le;
    rev.reverse();
    encode_hex(&rev)
}

/// A 256-bit PoW target.
///
/// Stored in internal little-endian byte order: `le[31]` is the most
/// significant byte. Pool `mining.set_target` values are display-order
/// (big-endian) hex and are reversed on parsing. VerusHash digests are also in
/// internal order, so both sides are compared directly from byte 31 down to 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    le: [u8; 32],
}

impl Target {
    /// Largest possible target: every hash meets it.
    pub const MAX: Target = Target { le: [0xffu8; 32] };

    /// Wrap raw little-endian target bytes.
    pub fn from_le(le: [u8; 32]) -> Self {
        Self { le }
    }

    /// Raw little-endian target bytes.
    pub fn to_le(&self) -> [u8; 32] {
        self.le
    }

    /// Parse a 32-byte display-order (big-endian) hex target, as sent by
    /// `mining.set_target`.
    pub fn from_display_hex(hex: &str) -> Result<Self, String> {
        let bytes = decode_hex(hex)?;
        if bytes.len() != 32 {
            return Err(format!(
                "target must be 32 bytes (64 hex chars), got {} bytes",
                bytes.len()
            ));
        }
        let mut le = [0u8; 32];
        for (i, b) in bytes.iter().rev().enumerate() {
            le[i] = *b;
        }
        Ok(Self { le })
    }

    /// Build a target from compact `nBits` stored as 4 little-endian header
    /// bytes (the same byte order as the block header).
    pub fn from_compact_le(nbits_le: [u8; 4]) -> Self {
        let nbits = u32::from_le_bytes(nbits_le);
        let exponent = (nbits >> 24) as usize;
        let mantissa = nbits & 0x007f_ffff;
        let mut le = [0u8; 32];

        if exponent <= 3 {
            let value = mantissa >> (8 * (3 - exponent));
            le[..4].copy_from_slice(&value.to_le_bytes());
        } else {
            let shift = exponent - 3;
            let m = mantissa.to_le_bytes();
            for i in 0..3 {
                let idx = shift + i;
                if idx < 32 {
                    le[idx] = m[i];
                }
            }
        }
        Self { le }
    }

    /// Fallback target from the `nbits` notify field (e.g. `"3dd7221b"`).
    pub fn from_nbits_hex(hex: &str) -> Result<Self, String> {
        let bytes = decode_hex(hex)?;
        if bytes.len() != 4 {
            return Err(format!("nbits must be 4 bytes, got {}", bytes.len()));
        }
        Ok(Self::from_compact_le([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Returns true if `hash_le` (a 32-byte VerusHash digest in internal byte
    /// order) is less than or equal to this target.
    #[inline]
    pub fn meets(&self, hash_le: &[u8; 32]) -> bool {
        meet_target(hash_le, &self.le)
    }

    /// Top 64 bits of the target as a little-endian u64 (the numeric value of
    /// bytes 24..32). Comparable with the fast top-64 hash prefilter.
    #[inline]
    pub fn top64(&self) -> u64 {
        u64::from_le_bytes(self.le[24..32].try_into().unwrap())
    }

    /// Display-order (big-endian) hex.
    pub fn to_display_hex(&self) -> String {
        let mut rev = self.le;
        rev.reverse();
        encode_hex(&rev)
    }
}

/// Compare an internal-order 32-byte hash against an internal-order target.
#[inline]
pub fn meet_target(hash_le: &[u8; 32], target_le: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if hash_le[i] < target_le[i] {
            return true;
        }
        if hash_le[i] > target_le[i] {
            return false;
        }
    }
    true
}

/// Mining work decoded from a `mining.notify` message.
#[derive(Debug, Clone)]
pub struct Job {
    /// Job id used when submitting shares.
    pub job_id: String,
    /// nTime as the lowercase 8-char hex string to echo back on submit.
    pub ntime_hex: String,
    /// Complete 1487-byte Verus block header buffer:
    /// `[0..140]` header, `[140..143]` CompactSize `fd 40 05`, `[143..1487]`
    /// 1344-byte solution. Bytes `[1472..1487]` (solution `[1329..1344]`) are
    /// the 15-byte nonce tail the miner rolls.
    pub template: [u8; TEMPLATE_LEN],
    /// Share target currently assigned by the pool.
    pub target: Target,
    /// Whether the pool asked miners to drop previous jobs.
    pub clean: bool,
    /// Solution descriptor version (little-endian at `template[143..147]`).
    /// 9 selects VerusHash 2.3; 4 and below select VerusHash 2.2.
    pub solution_version: u32,
    /// Extranonce1 advertised by the pool in the subscribe response.
    pub extranonce1: Vec<u8>,
}

impl Job {
    /// Number of zero bytes to send as extranonce2 so that
    /// `extranonce1 || extranonce2` is 32 bytes. The actual nonce search is
    /// performed in the solution tail, not in extranonce2.
    pub fn extranonce2(&self) -> Vec<u8> {
        let used = self.extranonce1.len().min(32);
        vec![0u8; 32 - used]
    }

    /// Build the 1344-byte solution with `tail15` written at `[1329..1344]`.
    pub fn solution_with_tail(&self, tail15: &[u8; TAIL_LEN]) -> [u8; SOLUTION_LEN] {
        let mut solution: [u8; SOLUTION_LEN] = self.template[SOLUTION_START..TEMPLATE_LEN]
            .try_into()
            .unwrap();
        solution[TAIL_START..SOLUTION_LEN].copy_from_slice(tail15);
        solution
    }

    /// Decode a `mining.notify` params array into a [`Job`].
    ///
    /// Accepts both the 10-field VIPoR form (with the 140-byte header as
    /// `params[9]`) and the 9-field form without a header template. In the
    /// 9-field form the header nonce is filled with `extranonce1` (zero
    /// padded) and the PBaaS `hashPreHeader` is recomputed so the template is
    /// internally consistent.
    pub fn from_notify_params(
        params: &[Value],
        extranonce1: &[u8],
        target: Target,
    ) -> Result<Job, String> {
        if params.len() < 9 {
            return Err(format!(
                "expected at least 9 notify params, got {}",
                params.len()
            ));
        }

        let job_id = params[0]
            .as_str()
            .ok_or_else(|| "notify param[0] (job_id) is not a string".to_string())?
            .to_string();

        let version = field_exact(params, 1, "version", 4)?;
        let prev_hash = field_exact(params, 2, "prevhash", 32)?;
        let merkle_root = field_exact(params, 3, "merkleroot", 32)?;
        let hash_reserved = field_exact(params, 4, "hashReserved", 32)?;
        let ntime = field_exact(params, 5, "ntime", 4)?;
        let nbits = field_exact(params, 6, "nbits", 4)?;

        let clean = match params.get(7) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().map(|v| v != 0).unwrap_or(false),
            Some(Value::String(s)) => matches!(s.as_str(), "true" | "True" | "1"),
            _ => false,
        };

        let sol_hex = params
            .get(8)
            .and_then(|v| v.as_str())
            .ok_or_else(|| "notify param[8] (solution) is not a string".to_string())?;
        let mut sol_raw =
            decode_hex(sol_hex).map_err(|e| format!("notify param[8] (solution): {e}"))?;
        // Strip a serialized CompactSize prefix if the pool included one.
        if sol_raw.len() >= 3 && sol_raw[0] == 0xfd {
            let declared = u16::from_le_bytes([sol_raw[1], sol_raw[2]]) as usize;
            if sol_raw.len() >= 3 + declared {
                sol_raw = sol_raw[3..3 + declared].to_vec();
            }
        }
        if sol_raw.len() > SOLUTION_LEN {
            return Err(format!(
                "notify solution has {} bytes, expected at most {}",
                sol_raw.len(),
                SOLUTION_LEN
            ));
        }
        let mut solution = [0u8; SOLUTION_LEN];
        solution[..sol_raw.len()].copy_from_slice(&sol_raw);

        // Header: prefer the pool-provided 140-byte template (VIPoR).
        let mut header = [0u8; HEADER_LEN];
        header[0..4].copy_from_slice(&version);
        header[4..36].copy_from_slice(&prev_hash);
        header[36..68].copy_from_slice(&merkle_root);
        header[68..100].copy_from_slice(&hash_reserved);
        header[100..104].copy_from_slice(&ntime);
        header[104..108].copy_from_slice(&nbits);

        let header_from_pool = match params.get(9).and_then(|v| v.as_str()) {
            Some(h) => {
                let hb = decode_hex(h).map_err(|e| format!("notify param[9] (header): {e}"))?;
                if hb.len() != HEADER_LEN {
                    return Err(format!(
                        "notify param[9] (header) must be {HEADER_LEN} bytes, got {}",
                        hb.len()
                    ));
                }
                if hb[0..100] != header[0..100] || hb[100..108] != header[100..108] {
                    log::debug!(
                        "job {}: param[9] header fields differ from notify params; using param[9]",
                        job_id
                    );
                }
                header.copy_from_slice(&hb);
                true
            }
            None => {
                // 9-field notify: no header template. Bind extranonce1 into the
                // nonce and let the PBaaS block below make hashPreHeader match.
                let n = extranonce1.len().min(32);
                header[108..108 + n].copy_from_slice(&extranonce1[..n]);
                false
            }
        };

        let solution_version = u32::from_le_bytes(solution[0..4].try_into().unwrap());

        // PBaaS (solution version > 6, numPBaaSHeaders > 0): make sure the
        // hashPreHeader stored at solution[92..124] matches the header fields
        // that the hash will be validated against.
        if solution_version > 6 && solution[5] > 0 {
            let expected = pbaas_hash_preheader(&header, &solution);
            if solution[92..124] != expected {
                if header_from_pool {
                    log::warn!(
                        "job {}: PBaaS hashPreHeader mismatch; recomputing for header",
                        job_id
                    );
                } else {
                    log::debug!(
                        "job {}: recomputing PBaaS hashPreHeader for local header nonce",
                        job_id
                    );
                }
                solution[92..124].copy_from_slice(&expected);
            }
        }

        let mut template = [0u8; TEMPLATE_LEN];
        template[0..HEADER_LEN].copy_from_slice(&header);
        template[HEADER_LEN..SOLUTION_START].copy_from_slice(&[0xfd, 0x40, 0x05]);
        template[SOLUTION_START..TEMPLATE_LEN].copy_from_slice(&solution);

        Ok(Job {
            job_id,
            ntime_hex: encode_hex(&ntime),
            template,
            target,
            clean,
            solution_version,
            extranonce1: extranonce1.to_vec(),
        })
    }
}

fn field_exact(params: &[Value], idx: usize, name: &str, len: usize) -> Result<Vec<u8>, String> {
    let s = params
        .get(idx)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("notify param[{idx}] ({name}) is not a string"))?;
    let bytes = decode_hex(s).map_err(|e| format!("notify param[{idx}] ({name}): {e}"))?;
    if bytes.len() != len {
        return Err(format!(
            "notify param[{idx}] ({name}) must be {len} bytes, got {}",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Compute the 32-byte PBaaS `hashPreHeader` for a 140-byte header and a
/// 1344-byte solution.
///
/// The 196-byte pre-header is:
/// `prevhash(32) || merkleroot(32) || hashReserved(32) || nonce(32) ||
///  nbits(4) || hashPrevMMRRoot(32) || hashBlockMMRRoot(32)`,
/// hashed with BLAKE2b-256 personalized with `"VerusDefaultHash"`.
pub fn pbaas_hash_preheader(header: &[u8; HEADER_LEN], solution: &[u8; SOLUTION_LEN]) -> [u8; 32] {
    let mut pre = [0u8; 196];
    pre[0..32].copy_from_slice(&header[4..36]);
    pre[32..64].copy_from_slice(&header[36..68]);
    pre[64..96].copy_from_slice(&header[68..100]);
    pre[96..128].copy_from_slice(&header[108..140]);
    pre[128..132].copy_from_slice(&header[104..108]);
    pre[132..196].copy_from_slice(&solution[8..72]);
    blake2b_verus_personal(&pre)
}

/// Events produced by the [`StratumClient`] for the miner to consume.
#[derive(Debug)]
pub enum StratumEvent {
    /// A TCP connection attempt is starting (or retrying).
    Connecting,
    /// TCP connected; subscribe/authorize handshake is in progress.
    Connected,
    /// `mining.authorize` succeeded.
    Authorized,
    /// A new job is available.
    NewJob(Job),
    /// The pool changed the share target; re-evaluate the current job.
    TargetUpdated(Target),
    /// A submitted share was accepted by the pool.
    ShareAccepted { job_id: String },
    /// A submitted share was rejected by the pool.
    ShareRejected { job_id: String, reason: String },
    /// The connection dropped; the miner should discard stale work.
    Disconnected(String),
}

/// Asynchronous Stratum client.
pub struct StratumClient {
    host: String,
    port: u16,
    worker_login: String,
    password: String,
    #[allow(dead_code)]
    initial_difficulty: f64,
    agent_name: String,
    next_id: i64,
    pending: HashMap<i64, PendingKind>,
    extranonce1: Vec<u8>,
    target: Option<Target>,
    warned_no_target: bool,
}

#[derive(Debug, Clone)]
enum PendingKind {
    Subscribe,
    Authorize,
    Submit { job_id: String },
}

impl StratumClient {
    pub fn new(host: String, port: u16, worker_login: String, password: String) -> Self {
        Self {
            host,
            port,
            worker_login,
            password,
            initial_difficulty: 0.05,
            agent_name: env!("CARGO_PKG_NAME").to_string(),
            next_id: 1,
            pending: HashMap::new(),
            extranonce1: Vec::new(),
            target: None,
            warned_no_target: false,
        }
    }

    pub fn with_difficulty(mut self, d: f64) -> Self {
        self.initial_difficulty = d;
        self
    }

    fn next_request_id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Connect, perform the handshake, then stream events until the socket
    /// closes — automatically reconnecting forever. Emits [`StratumEvent`]s on
    /// `event_tx`.
    ///
    /// `submit_rx` delivers shares the miner wants to submit; each share is a
    /// [`SubmitRequest`] whose `params` are forwarded verbatim to
    /// `mining.submit`.
    pub async fn run(
        mut self,
        event_tx: mpsc::Sender<StratumEvent>,
        mut submit_rx: mpsc::Receiver<SubmitRequest>,
    ) -> Result<(), String> {
        loop {
            if event_tx.send(StratumEvent::Connecting).await.is_err() {
                return Ok(());
            }
            if let Err(e) = self
                .connect_and_stream(&event_tx, &mut submit_rx)
                .await
            {
                log::warn!("Connection error: {}", e);
                let _ = event_tx.send(StratumEvent::Disconnected(e)).await;
            }
            log::info!("Reconnecting in 5s...");
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    /// A single connection attempt: TCP connect, handshake, and the message
    /// pump. Returns when the connection ends (cleanly or with an error).
    async fn connect_and_stream(
        &mut self,
        event_tx: &mpsc::Sender<StratumEvent>,
        submit_rx: &mut mpsc::Receiver<SubmitRequest>,
    ) -> Result<(), String> {
        log::info!("Connecting to {}:{} ...", self.host, self.port);
        let stream = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|e| format!("TCP connect failed: {}", e))?;
        log::info!("Connected.");
        let _ = event_tx.send(StratumEvent::Connected).await;

        // Fresh session state.
        self.pending.clear();
        self.extranonce1.clear();
        self.target = None;
        self.warned_no_target = false;
        // Drop any shares queued while disconnected: job ids belong to the
        // previous session and would only be rejected by the new connection.
        while submit_rx.try_recv().is_ok() {}

        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);

        // Handshake: subscribe then authorize.
        self.do_subscribe(&mut writer).await?;
        self.do_authorize(&mut writer).await?;

        let mut line = String::new();
        loop {
            tokio::select! {
                // Incoming pool messages.
                read = reader.read_line(&mut line) => {
                    match read {
                        Ok(0) => {
                            let _ = event_tx
                                .send(StratumEvent::Disconnected("server closed connection".into()))
                                .await;
                            return Ok(());
                        }
                        Ok(_) => {
                            let msg = StratumMessage::parse(&line);
                            line.clear();
                            if let Some(msg) = msg {
                                self.handle_message(msg, event_tx).await;
                            }
                        }
                        Err(e) => {
                            let reason = format!("read error: {e}");
                            let _ = event_tx.send(StratumEvent::Disconnected(reason.clone())).await;
                            return Err(reason);
                        }
                    }
                }
                // Outgoing shares from the miner.
                submit = submit_rx.recv() => {
                    match submit {
                        Some(req) => {
                            if let Err(e) = self.send_submit(&mut writer, req).await {
                                let _ = event_tx
                                    .send(StratumEvent::Disconnected(format!("write error: {e}")))
                                    .await;
                                return Err(e);
                            }
                        }
                        None => return Ok(()),
                    }
                }
            }
        }
    }

    async fn handle_message(&mut self, msg: StratumMessage, event_tx: &mpsc::Sender<StratumEvent>) {
        match msg {
            StratumMessage::Notify { method, params } => match method.as_str() {
                "mining.notify" => {
                    let target = match self.target {
                        Some(t) => t,
                        None => {
                            if !self.warned_no_target {
                                self.warned_no_target = true;
                                log::warn!(
                                    "Pool has not sent mining.set_target yet; using block nBits target as fallback"
                                );
                            }
                            params
                                .get(6)
                                .and_then(|v| v.as_str())
                                .and_then(|s| Target::from_nbits_hex(s).ok())
                                .unwrap_or(Target::MAX)
                        }
                    };
                    match Job::from_notify_params(&params, &self.extranonce1, target) {
                        Ok(job) => {
                            log::info!(
                                "New job {} (solution v{}, target {}{})",
                                job.job_id,
                                job.solution_version,
                                job.target.to_display_hex(),
                                if job.clean { ", clean" } else { "" }
                            );
                            let _ = event_tx.send(StratumEvent::NewJob(job)).await;
                        }
                        Err(e) => {
                            log::warn!("Ignoring mining.notify: {}", e);
                        }
                    }
                }
                "mining.set_target" => {
                    let Some(hex) = params.first().and_then(|v| v.as_str()) else {
                        log::warn!("mining.set_target without a target string: {:?}", params);
                        return;
                    };
                    match Target::from_display_hex(hex) {
                        Ok(target) => {
                            log::info!("Pool target set: {}", target.to_display_hex());
                            self.target = Some(target);
                            let _ = event_tx.send(StratumEvent::TargetUpdated(target)).await;
                        }
                        Err(e) => log::warn!("Bad mining.set_target '{}': {}", hex, e),
                    }
                }
                "mining.set_extranonce" => {
                    if let Some(hex) = params.first().and_then(|v| v.as_str()) {
                        match decode_hex(hex) {
                            Ok(xn1) => {
                                log::info!("Pool set extranonce1 = {}", encode_hex(&xn1));
                                self.extranonce1 = xn1;
                            }
                            Err(e) => log::warn!("Bad mining.set_extranonce '{}': {}", hex, e),
                        }
                    }
                }
                "mining.set_difficulty" => {
                    log::debug!(
                        "Ignoring mining.set_difficulty {:?} (Verus pools use mining.set_target)",
                        params
                    );
                }
                other => log::debug!("Ignoring server notification: {}", other),
            },
            StratumMessage::Response { id, result, error } => {
                self.handle_response(id, result, error, event_tx).await;
            }
            StratumMessage::Other(v) => {
                log::trace!("Unhandled message: {}", v);
            }
        }
    }

    async fn handle_response(
        &mut self,
        id: i64,
        result: Value,
        error: Value,
        event_tx: &mpsc::Sender<StratumEvent>,
    ) {
        let kind = self.pending.remove(&id);

        match kind {
            Some(PendingKind::Subscribe) => {
                if !error.is_null() {
                    log::error!("Subscribe error: {}", error);
                } else {
                    let xn1_hex = result
                        .get(1)
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    match decode_hex(&xn1_hex) {
                        Ok(xn1) => {
                            log::info!(
                                "Subscribed (extranonce1 = {}{})",
                                if xn1.is_empty() { "<empty>" } else { &xn1_hex },
                                if xn1.len() == 4 { "" } else { " [non-standard length]" }
                            );
                            self.extranonce1 = xn1;
                        }
                        Err(e) => {
                            log::warn!("Subscribe returned bad extranonce1 '{}': {}", xn1_hex, e);
                        }
                    }
                    if let Some(n2) = result.get(2) {
                        log::debug!("Pool extranonce2 size hint: {}", n2);
                    }
                }
            }
            Some(PendingKind::Authorize) => {
                if error.is_null() && result.as_bool().unwrap_or(false) {
                    log::info!("Authorized as {}.", self.worker_login);
                    let _ = event_tx.send(StratumEvent::Authorized).await;
                } else if !error.is_null() {
                    log::error!("Authorize error: {}", error);
                } else {
                    log::error!("Authorize failed: {}", result);
                }
            }
            Some(PendingKind::Submit { job_id }) => {
                let accepted = error.is_null() && result.as_bool().unwrap_or(false);
                if accepted {
                    let _ = event_tx
                        .send(StratumEvent::ShareAccepted { job_id })
                        .await;
                } else {
                    let reason = if error.is_null() {
                        format!("pool returned {}", result)
                    } else if let Some(msg) = error.get("message").and_then(|m| m.as_str()) {
                        msg.to_string()
                    } else {
                        error.to_string()
                    };
                    let _ = event_tx
                        .send(StratumEvent::ShareRejected { job_id, reason })
                        .await;
                }
            }
            None => {
                log::trace!("Response with no pending request: id={}", id);
            }
        }

        if !error.is_null() {
            log::debug!("Pool error (id {}): {}", id, error);
        }
    }

    async fn do_subscribe(
        &mut self,
        writer: &mut tokio::net::tcp::OwnedWriteHalf,
    ) -> Result<(), String> {
        let id = self.next_request_id();
        let msg = json!({
            "id": id,
            "method": "mining.subscribe",
            "params": [self.agent_name.clone()]
        });
        self.pending.insert(id, PendingKind::Subscribe);
        self.send_line(writer, &msg).await
    }

    async fn do_authorize(
        &mut self,
        writer: &mut tokio::net::tcp::OwnedWriteHalf,
    ) -> Result<(), String> {
        let id = self.next_request_id();
        let msg = json!({
            "id": id,
            "method": "mining.authorize",
            "params": [self.worker_login.clone(), self.password.clone()]
        });
        self.pending.insert(id, PendingKind::Authorize);
        self.send_line(writer, &msg).await
    }

    async fn send_submit(
        &mut self,
        writer: &mut tokio::net::tcp::OwnedWriteHalf,
        req: SubmitRequest,
    ) -> Result<(), String> {
        let id = self.next_request_id();
        let job_id = req
            .params
            .get(1)
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let msg = json!({
            "id": id,
            "method": "mining.submit",
            "params": req.params
        });
        self.pending.insert(id, PendingKind::Submit { job_id });
        self.send_line(writer, &msg).await
    }

    async fn send_line(
        &self,
        writer: &mut tokio::net::tcp::OwnedWriteHalf,
        msg: &Value,
    ) -> Result<(), String> {
        let mut line = serde_json::to_string(msg).map_err(|e| format!("serialize error: {}", e))?;
        line.push('\n');
        writer
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("write error: {}", e))?;
        writer.flush().await.map_err(|e| format!("flush error: {}", e))?;
        log::trace!(">> {}", line.trim());
        Ok(())
    }
}

/// A share the miner wants to submit to the pool.
#[derive(Debug, Clone)]
pub struct SubmitRequest {
    pub params: Vec<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const VIPOR_TARGET: &str = "00000078787878787878787878787878787878787878787878787878787877d3";

    #[test]
    fn parses_notify_message() {
        let line = r#"{"id":null,"method":"mining.notify","params":["abc123","prevhash"]}"#;
        let msg = StratumMessage::parse(line).unwrap();
        match msg {
            StratumMessage::Notify { method, params } => {
                assert_eq!(method, "mining.notify");
                assert_eq!(params.len(), 2);
            }
            _ => panic!("expected notify"),
        }
    }

    #[test]
    fn parses_response_message() {
        let line = r#"{"id":1,"result":true,"error":null}"#;
        let msg = StratumMessage::parse(line).unwrap();
        match msg {
            StratumMessage::Response { id, result, .. } => {
                assert_eq!(id, 1);
                assert!(result.as_bool().unwrap());
            }
            _ => panic!("expected response"),
        }
    }

    #[test]
    fn hex_helpers_roundtrip() {
        assert_eq!(decode_hex("0a1b2c").unwrap(), vec![0x0a, 0x1b, 0x2c]);
        assert_eq!(decode_hex("").unwrap(), Vec::<u8>::new());
        assert!(decode_hex("abc").is_err());
        assert!(decode_hex("zz").is_err());
        assert_eq!(encode_hex(&[0x0a, 0x1b, 0x2c]), "0a1b2c");
        assert_eq!(display_hash_hex(&[1u8; 32]), "01".repeat(32));
    }

    #[test]
    fn target_parse_is_reversed_and_compares_msb_first() {
        let t = Target::from_display_hex(VIPOR_TARGET).unwrap();
        let le = t.to_le();
        // Display starts with 0x00 0x00 0x00 0x78, so internal top bytes are
        // target_le[31] = 0x00, target_le[30] = 0x00, target_le[29] = 0x00,
        // target_le[28] = 0x78.
        assert_eq!(le[31], 0x00);
        assert_eq!(le[30], 0x00);
        assert_eq!(le[29], 0x00);
        assert_eq!(le[28], 0x78);
        assert_eq!(le[0], 0xd3);
        assert_eq!(t.top64(), u64::from_le_bytes(le[24..32].try_into().unwrap()));
        assert_eq!(t.to_display_hex(), VIPOR_TARGET);
    }

    #[test]
    fn target_meets_boundaries() {
        let mut display = [0u8; 32];
        display[0] = 0x00;
        display[1] = 0x00;
        display[2] = 0x00;
        display[3] = 0x78;
        let target = Target::from_display_hex(&encode_hex(&display)).unwrap();

        // Zero hash always meets.
        assert!(target.meets(&[0u8; 32]));
        // All-ff never meets.
        assert!(!target.meets(&[0xffu8; 32]));

        // Exactly equal meets.
        let equal_le = target.to_le();
        assert!(target.meets(&equal_le));

        // One LSB more fails.
        let mut above = equal_le;
        above[0] = above[0].wrapping_add(1);
        assert!(!target.meets(&above));

        // One MSB less (display byte 3 = 0x77) meets.
        let mut below = [0u8; 32];
        below[28] = 0x77; // internal index 28 == display index 3
        assert!(target.meets(&below));
    }

    #[test]
    fn target_from_nbits_matches_block_4382500() {
        // Block 4382500 nBits 0x1b23d59b -> target 0x23d59b << 192.
        let t = Target::from_compact_le([0x9b, 0xd5, 0x23, 0x1b]);
        let disp = t.to_display_hex();
        assert!(disp.starts_with("000000000023d59b"));
        assert!(disp.ends_with(&"00".repeat(22)));

        let hash = decode_hex(
            "f868f6f71ab7036848043ec5f7b3c358bcf1b80e736fd27a9d20060000000000",
        )
        .unwrap();
        let hash: [u8; 32] = hash.try_into().unwrap();
        assert!(t.meets(&hash));

        // Block 2000000 nBits 0x1b083611 is stored little-endian in the header
        // (and in notify strings) as "1136081b".
        let t2 = Target::from_nbits_hex("1136081b").unwrap();
        assert_eq!(t2.to_display_hex(), format!("0000000000083611{}", "00".repeat(24)));
        let h2 = decode_hex(
            "e96148c388a770d32efdf62b5510827edf893bd5a06ce867d3e7000000000000",
        )
        .unwrap();
        let h2: [u8; 32] = h2.try_into().unwrap();
        assert!(t2.meets(&h2));
    }

    /// Full 10-param VIPoR notify captured from sg.vipor.net:5040.
    fn vipor_params() -> Vec<Value> {
        vec![
            json!("000269ec"),
            json!("04000100"),
            json!("e20498c205e641e6dda9eb8c52e3ad51569061952ccc100279330f0000000000"),
            json!("ba2e568e606ceafc880718205ad743e8977d52ff7ae2a508f4dcd021ecf1c7b6"),
            json!("770bc2f4f2f968766c3a18e44a4c15e607d303cbddc2e36e8bff4e32b726e95e"),
            json!("a1b7356b"),
            json!("90e7271b"),
            json!(true),
            json!("0900000000010400c0d5ee5a50dcb7e949c2b85b20789ea2ca43cf34229f6b72af20dc48388e6adaf933c6a93e5fb1d7a068639ee4552f84f94077ca47bfdd530d21c32f2afd06951af5b8015c64d39ab44c60ead8317f9f5a9b6c4c5ec779d056348702b87892e21c76b9407ba50e3914f62673afadbe2089765f6d01"),
            json!("04000100e20498c205e641e6dda9eb8c52e3ad51569061952ccc100279330f0000000000ba2e568e606ceafc880718205ad743e8977d52ff7ae2a508f4dcd021ecf1c7b6770bc2f4f2f968766c3a18e44a4c15e607d303cbddc2e36e8bff4e32b726e95ea1b7356b90e7271b0e90b30367cb2d03b6007cc1d119b00e67b4b01a2b2216b3ec7ccf691c770000"),
        ]
    }

    #[test]
    fn builds_vipor_10_param_job() {
        let target = Target::from_display_hex(VIPOR_TARGET).unwrap();
        let xn1 = decode_hex("ba8d7caa").unwrap();
        let params = vipor_params();
        let job = Job::from_notify_params(&params, &xn1, target).unwrap();

        assert_eq!(job.job_id, "000269ec");
        assert_eq!(job.ntime_hex, "a1b7356b");
        assert_eq!(job.solution_version, 9);
        assert!(job.clean);
        assert!(!job.template[0..140].iter().all(|&b| b == 0));
        assert_eq!(&job.template[140..143], &[0xfd, 0x40, 0x05]);
        assert_eq!(&job.template[143..147], &9u32.to_le_bytes());
        assert_eq!(job.extranonce2().len(), 28);

        // Header must be exactly the pool-provided 140-byte header (nonce kept).
        let header = field_exact(&params, 9, "header", 140).unwrap();
        assert_eq!(&job.template[0..140], &header[..]);
        // The header nonce is NOT overwritten with extranonce1.
        assert_ne!(&job.template[108..112], &xn1[..]);

        // PBaaS hashPreHeader stored at solution[92..124] == template[235..267].
        let solution: [u8; 1344] = job.template[143..1487].try_into().unwrap();
        let header_arr: [u8; 140] = job.template[0..140].try_into().unwrap();
        let expected = pbaas_hash_preheader(&header_arr, &solution);
        assert_eq!(&solution[92..124], &expected[..]);
        // No "recomputing" path was taken: the pool's hashPreHeader is intact.
        assert_eq!(
            &solution[72..92],
            &decode_hex("1af5b8015c64d39ab44c60ead8317f9f5a9b6c4c").unwrap()[..]
        );
    }

    #[test]
    fn vipor_job_hashes_to_a_real_digest() {
        use crate::hasher::{hash_block, VerusAlgo};

        let target = Target::from_display_hex(VIPOR_TARGET).unwrap();
        let xn1 = decode_hex("ba8d7caa").unwrap();
        let params = vipor_params();
        let job = Job::from_notify_params(&params, &xn1, target).unwrap();
        let mut tail = [0u8; 15];
        tail[..4].copy_from_slice(&xn1);
        let mut full = job.template;
        full[1472..1487].copy_from_slice(&tail);
        let h = hash_block(VerusAlgo::V23, job.solution_version, &full);
        // Must not be the PBaaS rejection value.
        assert_ne!(h, [0xffu8; 32]);
        // Verify local hash matches the full-buffer helper (PBaaS clear path).
        let h2 = hash_block(VerusAlgo::Auto, job.solution_version, &full);
        assert_eq!(h, h2);
    }

    #[test]
    fn builds_9_param_job_and_recomputes_pbaas() {
        // Synthesize the 9-field form from block 4382500 (solution v9, 3 PBaaS
        // headers). Without param[9] the header nonce comes from extranonce1.
        let block = decode_hex(include_str!("../tests/vectors/block4382500.txt").trim()).unwrap();
        assert_eq!(block.len(), 1487);
        let enc = |a: usize, b: usize| encode_hex(&block[a..b]);
        let sol = block[143..1487].to_vec();
        // Trim trailing zeros like a daemon would.
        let mut end = sol.len();
        while end > 0 && sol[end - 1] == 0 {
            end -= 1;
        }
        let params = vec![
            json!("block4382500"),
            json!(enc(0, 4)),
            json!(enc(4, 36)),
            json!(enc(36, 68)),
            json!(enc(68, 100)),
            json!(enc(100, 104)),
            json!(enc(104, 108)),
            json!(false),
            json!(encode_hex(&sol[..end])),
        ];
        let xn1 = decode_hex("11223344").unwrap();
        let target = Target::from_nbits_hex(&enc(104, 108)).unwrap();
        let job = Job::from_notify_params(&params, &xn1, target).unwrap();
        assert_eq!(job.solution_version, 9);
        // Header nonce starts with extranonce1, zero padded.
        assert_eq!(&job.template[108..112], &xn1[..]);
        assert!(job.template[112..140].iter().all(|&b| b == 0));

        // hashPreHeader was recomputed so hashing is valid (not 0xff..).
        let h = crate::hasher::hash_block(crate::hasher::VerusAlgo::Auto, 9, &job.template);
        assert_ne!(h, [0xffu8; 32]);
        // Rebuilding with the same params is deterministic.
        let job2 = Job::from_notify_params(&params, &xn1, target).unwrap();
        assert_eq!(job.template, job2.template);
        // Changing extranonce1 changes the header nonce and hashPreHeader.
        let xn1b = decode_hex("55667788").unwrap();
        let job3 = Job::from_notify_params(&params, &xn1b, target).unwrap();
        assert_ne!(&job.template[235..267], &job3.template[235..267]);
        // But the old job's preheader still validates against its own header.
        let solution: [u8; 1344] = job.template[143..1487].try_into().unwrap();
        let header: [u8; 140] = job.template[0..140].try_into().unwrap();
        assert_eq!(&solution[92..124], &pbaas_hash_preheader(&header, &solution));
    }

    #[test]
    fn rejects_bad_notify() {
        let target = Target::MAX;
        let mut params = vipor_params();
        params[6] = json!("zz"); // bad nbits hex
        assert!(Job::from_notify_params(&params, &[], target).is_err());

        let mut params = vipor_params();
        params[1] = json!("0400"); // version wrong length
        assert!(Job::from_notify_params(&params, &[], target).is_err());

        let mut params = vipor_params();
        params.truncate(8);
        assert!(Job::from_notify_params(&params, &[], target).is_err());
    }

    #[test]
    fn solution_with_tail_only_changes_tail() {
        let target = Target::from_display_hex(VIPOR_TARGET).unwrap();
        let params = vipor_params();
        let job = Job::from_notify_params(&params, &[], target).unwrap();
        let mut tail = [0u8; 15];
        tail[0] = 0xaa;
        let sol = job.solution_with_tail(&tail);
        assert_eq!(&sol[..1329], &job.template[143..1472]);
        assert_eq!(&sol[1329..], &tail);
    }
}
