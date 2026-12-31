//! Mining orchestration: job preparation, CPU workers, share submission, stats.
//!
//! Each worker thread owns a reusable [`JobScratch`] and sweeps the 15-byte
//! nonce tail at the end of the 1344-byte solution (`solution[1329..1344]`).
//! That region is outside the PBaaS pre-header and outside the header itself,
//! so the pool-provided `hashPreHeader` (and the header nonce for VIPoR's
//! 10-field notify) stays valid while we search.
//!
//! The heavy lifting is done by [`PreparedJob`], which precomputes the 46-block
//! Haraka512 midstate and the 8,832-byte CLHash key for a job. A fast top-64
//! bit prefilter rejects almost all candidates before a full digest is built.
//!
//! # Submit format
//!
//! Verus pools use the Zcash-style `mining.submit`:
//!
//! ```text
//! [worker_login, job_id, ntime_hex, extranonce2_hex, "fd4005" + solution_hex]
//! ```
//!
//! `extranonce2` is zero filled to `32 - extranonce1.len()` bytes (28 bytes for
//! VIPoR's 4-byte extranonce1); the real nonce search happens in the solution
//! tail. The solution is serialized with its `fd 40 05` CompactSize prefix.

use crate::config::Config;
use crate::hasher::{
    hash_block, JobScratch, PreparedJob, VerusAlgo, LANES, SOLUTION_VERUSHHASH_V2_3,
};
use crate::stratum::{
    display_hash_hex, encode_hex, Job, StratumClient, StratumEvent, SubmitRequest, TAIL_LEN,
};

use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Number of hashes a worker performs between checking for a new job.
const HASHES_PER_CHUNK: u64 = 1024;

/// High-level miner state exposed by [`Stats::to_json`] (used by the Android UI).
#[derive(Debug)]
struct StatusState {
    phase: String,
    connected: bool,
    authorized: bool,
    job_id: String,
    solution_version: Option<u32>,
    target: String,
    algo: String,
    pool: String,
    worker: String,
    threads: usize,
    last_error: String,
    last_rejection: String,
}

impl Default for StatusState {
    fn default() -> Self {
        Self {
            phase: "starting".to_string(),
            connected: false,
            authorized: false,
            job_id: String::new(),
            solution_version: None,
            target: String::new(),
            algo: String::new(),
            pool: String::new(),
            worker: String::new(),
            threads: 0,
            last_error: String::new(),
            last_rejection: String::new(),
        }
    }
}

/// State for the short-window hashrate estimate shown in the UI.
#[derive(Debug)]
struct RateState {
    last_hashes: u64,
    last_time: Instant,
    ewma_hps: f64,
}

/// Runtime statistics shared between workers, the stats printer, and the UI.
#[derive(Debug)]
pub struct Stats {
    pub accepted: AtomicU64,
    pub rejected: AtomicU64,
    pub found: AtomicU64,
    pub hashes: AtomicU64,
    pub start: Instant,
    state: Mutex<StatusState>,
    rate: Mutex<RateState>,
}

impl Stats {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            accepted: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            found: AtomicU64::new(0),
            hashes: AtomicU64::new(0),
            start: now,
            state: Mutex::new(StatusState::default()),
            rate: Mutex::new(RateState {
                last_hashes: 0,
                last_time: now,
                ewma_hps: 0.0,
            }),
        }
    }

    /// Average hashrate in hashes per second since mining started.
    pub fn hashrate(&self) -> f64 {
        let elapsed = self.start.elapsed().as_secs_f64();
        if elapsed <= 0.0 {
            0.0
        } else {
            self.hashes.load(Ordering::Relaxed) as f64 / elapsed
        }
    }

    /// Smoothed recent hashrate (updated whenever it is polled, at most every
    /// 250 ms). Falls back to the lifetime average before enough samples exist.
    pub fn recent_hashrate(&self) -> f64 {
        let total = self.hashes.load(Ordering::Relaxed);
        let now = Instant::now();
        let mut r = self.rate.lock().unwrap();
        let dt = now.duration_since(r.last_time).as_secs_f64();
        if dt >= 0.25 {
            let inst = total.saturating_sub(r.last_hashes) as f64 / dt;
            r.ewma_hps = if r.ewma_hps <= 0.0 {
                inst
            } else {
                r.ewma_hps * 0.65 + inst * 0.35
            };
            r.last_hashes = total;
            r.last_time = now;
        }
        if r.ewma_hps > 0.0 {
            r.ewma_hps
        } else {
            self.hashrate()
        }
    }

    /// Store the static run configuration and reset the connection phase.
    pub fn configure(&self, algo: &str, pool: &str, worker: &str, threads: usize) {
        let mut st = self.state.lock().unwrap();
        st.algo = algo.to_string();
        st.pool = pool.to_string();
        st.worker = worker.to_string();
        st.threads = threads;
        st.phase = "connecting".to_string();
        st.connected = false;
        st.authorized = false;
        st.job_id.clear();
        st.solution_version = None;
        st.target.clear();
        st.last_error.clear();
        st.last_rejection.clear();
    }

    pub fn on_connecting(&self) {
        let mut st = self.state.lock().unwrap();
        st.phase = "connecting".to_string();
        st.connected = false;
        st.authorized = false;
        st.job_id.clear();
        st.solution_version = None;
        st.target.clear();
        st.last_error.clear();
    }

    pub fn on_connected(&self) {
        let mut st = self.state.lock().unwrap();
        st.phase = "connected".to_string();
        st.connected = true;
        st.authorized = false;
        st.last_error.clear();
    }

    pub fn on_authorized(&self) {
        let mut st = self.state.lock().unwrap();
        st.authorized = true;
        if st.phase != "mining" {
            st.phase = "authorized".to_string();
        }
        st.last_error.clear();
    }

    pub fn on_job(&self, job_id: &str, solution_version: u32, target: &str) {
        let mut st = self.state.lock().unwrap();
        st.phase = "mining".to_string();
        st.connected = true;
        st.authorized = true;
        st.job_id = job_id.to_string();
        st.solution_version = Some(solution_version);
        st.target = target.to_string();
        st.last_error.clear();
    }

    pub fn on_target(&self, target: &str) {
        self.state.lock().unwrap().target = target.to_string();
    }

    pub fn on_share_accepted(&self) {
        self.state.lock().unwrap().last_error.clear();
    }

    pub fn on_share_rejected(&self, reason: &str) {
        self.state.lock().unwrap().last_rejection = reason.to_string();
    }

    pub fn on_disconnected(&self, reason: &str) {
        let mut st = self.state.lock().unwrap();
        st.phase = "disconnected".to_string();
        st.connected = false;
        st.authorized = false;
        st.job_id.clear();
        st.solution_version = None;
        st.target.clear();
        st.last_error = reason.to_string();
    }

    /// Mark the miner thread as stopped (fatal error or normal exit).
    pub fn set_stopped(&self, error: Option<&str>) {
        let mut st = self.state.lock().unwrap();
        st.phase = "stopped".to_string();
        st.connected = false;
        st.authorized = false;
        if let Some(e) = error {
            st.last_error = e.to_string();
        }
    }

    /// JSON snapshot for the Android UI (and potentially other embedders).
    pub fn to_json(&self, running: bool) -> String {
        let hashrate = self.recent_hashrate();
        let hashrate_avg = self.hashrate();
        let hashes = self.hashes.load(Ordering::Relaxed);
        let accepted = self.accepted.load(Ordering::Relaxed);
        let rejected = self.rejected.load(Ordering::Relaxed);
        let found = self.found.load(Ordering::Relaxed);
        let uptime = self.start.elapsed().as_secs_f64();
        let st = self.state.lock().unwrap();
        json!({
            "running": running,
            "phase": st.phase,
            "connected": st.connected,
            "authorized": st.authorized,
            "mining": st.phase == "mining",
            "hashrate": hashrate,
            "hashrateAvg": hashrate_avg,
            "hashes": hashes,
            "accepted": accepted,
            "rejected": rejected,
            "found": found,
            "uptimeSecs": uptime,
            "jobId": st.job_id,
            "solutionVersion": st.solution_version,
            "target": st.target,
            "algo": st.algo,
            "pool": st.pool,
            "worker": st.worker,
            "threads": st.threads,
            "lastError": st.last_error,
            "lastRejection": st.last_rejection,
        })
        .to_string()
    }
}

impl Default for Stats {
    fn default() -> Self {
        Self::new()
    }
}

/// A job together with its precomputed VerusHash state.
struct ActiveJob {
    job: Job,
    prepared: PreparedJob,
}

/// Shared mining state handed to every worker thread.
#[derive(Clone)]
struct WorkerContext {
    active: Arc<Mutex<Option<Arc<ActiveJob>>>>,
    epoch: Arc<AtomicU64>,
    notify: Arc<Condvar>,
    submit_tx: mpsc::Sender<SubmitRequest>,
    stats: Arc<Stats>,
    stop_requested: Arc<AtomicBool>,
    worker_login: String,
    algo: VerusAlgo,
}

/// The miner: wires configuration, workers, and the Stratum client together.
pub struct Miner {
    config: Config,
    active: Arc<Mutex<Option<Arc<ActiveJob>>>>,
    epoch: Arc<AtomicU64>,
    notify: Arc<Condvar>,
    stats: Arc<Stats>,
    stop_requested: Arc<AtomicBool>,
}

impl Miner {
    pub fn new(config: Config) -> Self {
        Self::with_stats(config, Arc::new(Stats::new()))
    }

    /// Build a miner that publishes live status into a caller-owned [`Stats`]
    /// (used by the Android JNI bridge to answer UI polls).
    pub fn with_stats(config: Config, stats: Arc<Stats>) -> Self {
        Self {
            config,
            active: Arc::new(Mutex::new(None)),
            epoch: Arc::new(AtomicU64::new(0)),
            notify: Arc::new(Condvar::new()),
            stats,
            stop_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Build a miner with a caller-owned stop flag (used by embedders such as
    /// Android JNI that need to stop the same instance asynchronously).
    pub fn with_stop_flag(config: Config, stats: Arc<Stats>, stop_requested: Arc<AtomicBool>) -> Self {
        Self {
            config,
            active: Arc::new(Mutex::new(None)),
            epoch: Arc::new(AtomicU64::new(0)),
            notify: Arc::new(Condvar::new()),
            stats,
            stop_requested,
        }
    }

    /// Shared runtime statistics for this miner.
    pub fn stats(&self) -> Arc<Stats> {
        self.stats.clone()
    }

    /// Request all workers in this miner instance to stop hashing.
    pub fn stop(&self) {
        self.stop_requested.store(true, Ordering::SeqCst);
        clear_job(&self.active, &self.epoch, &self.notify);
    }

    /// Run the miner until the process is interrupted. The Stratum client
    /// reconnects automatically if the pool drops the connection.
    pub async fn run(self) -> Result<(), String> {
        let (event_tx, mut event_rx) = mpsc::channel::<StratumEvent>(64);
        let (submit_tx, submit_rx) = mpsc::channel::<SubmitRequest>(256);

        let algo = self.config.verus_algo();
        log::info!("Algorithm: {}", algo.name());

        // Spawn CPU workers.
        let threads = self.config.thread_count();
        self.stats.configure(
            algo.name(),
            &self.config.pool,
            &self.config.worker_login(),
            threads,
        );
        log::info!("Starting {} mining thread(s)", threads);
        for i in 0..threads {
            self.spawn_worker(i, submit_tx.clone());
        }

        // Spawn the periodic stats printer.
        let stats_for_printer = self.stats.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(15));
            let mut reported = 0u64;
            loop {
                interval.tick().await;
                let total = stats_for_printer.hashes.load(Ordering::Relaxed);
                let delta = total.saturating_sub(reported);
                reported = total;
                let instant = delta as f64 / 15.0;
                let avg = stats_for_printer.hashrate();
                log::info!(
                    "Hashrate: {:.2} kH/s (avg {:.2} kH/s) | Accepted: {} | Rejected: {} | Found: {} | Hashes: {}",
                    instant / 1000.0,
                    avg / 1000.0,
                    stats_for_printer.accepted.load(Ordering::Relaxed),
                    stats_for_printer.rejected.load(Ordering::Relaxed),
                    stats_for_printer.found.load(Ordering::Relaxed),
                    total,
                );
            }
        });

        // Event consumer: routes pool events into the shared mining state.
        let active = self.active.clone();
        let epoch = self.epoch.clone();
        let notify = self.notify.clone();
        let stats = self.stats.clone();
        let consumer = tokio::spawn(async move {
            while let Some(event) = event_rx.recv().await {
                match event {
                    StratumEvent::Connecting => {
                        stats.on_connecting();
                    }
                    StratumEvent::Connected => {
                        stats.on_connected();
                    }
                    StratumEvent::Authorized => {
                        stats.on_authorized();
                    }
                    StratumEvent::NewJob(job) => {
                        stats.on_job(
                            &job.job_id,
                            job.solution_version,
                            &job.target.to_display_hex(),
                        );
                        install_job(job, algo, &active, &epoch, &notify);
                    }
                    StratumEvent::TargetUpdated(target) => {
                        stats.on_target(&target.to_display_hex());
                        let current_job = {
                            let guard = active.lock().unwrap();
                            guard.as_ref().map(|aj| {
                                let mut job = aj.job.clone();
                                job.target = target;
                                job
                            })
                        };
                        if let Some(job) = current_job {
                            log::info!(
                                "Applying new target {} to job {}",
                                target.to_display_hex(),
                                job.job_id
                            );
                            install_job(job, algo, &active, &epoch, &notify);
                        }
                    }
                    StratumEvent::ShareAccepted { job_id } => {
                        stats.accepted.fetch_add(1, Ordering::Relaxed);
                        stats.on_share_accepted();
                        log::info!("Share accepted (job {})", job_id);
                    }
                    StratumEvent::ShareRejected { job_id, reason } => {
                        stats.rejected.fetch_add(1, Ordering::Relaxed);
                        stats.on_share_rejected(&reason);
                        log::warn!("Share rejected (job {}): {}", job_id, reason);
                    }
                    StratumEvent::Disconnected(reason) => {
                        log::warn!("Disconnected: {} — discarding current job", reason);
                        stats.on_disconnected(&reason);
                        clear_job(&active, &epoch, &notify);
                    }
                }
            }
        });

        // Run the stratum client; it reconnects internally and only returns
        // on a fatal condition (e.g. the submit channel closing).
        let (host, port) = self.config.host_port();
        let client =
            StratumClient::new(host, port, self.config.worker_login(), self.config.password)
                .with_difficulty(self.config.difficulty);
        let result = client.run(event_tx, submit_rx).await;
        consumer.await.ok();
        result
    }

    /// Spawn a single CPU-bound mining worker on its own OS thread.
    fn spawn_worker(&self, id: usize, submit_tx: mpsc::Sender<SubmitRequest>) {
        let ctx = WorkerContext {
            active: self.active.clone(),
            epoch: self.epoch.clone(),
            notify: self.notify.clone(),
            submit_tx,
            stats: self.stats.clone(),
            stop_requested: self.stop_requested.clone(),
            worker_login: self.config.worker_login(),
            algo: self.config.verus_algo(),
        };

        let pin_cpus = self.config.pin_cpus.clone();
        std::thread::Builder::new()
            .name(format!("mine-{id:02}"))
            .spawn(move || {
                pin_worker_thread(id, pin_cpus.as_deref());
                worker_loop(id, ctx);
            })
            .expect("failed to spawn mining thread");
    }
}

/// Choose the CPU for mining worker `id`: the explicit `--pin-cpus` list
/// (custom Big/Little selection from the app) when present, otherwise the
/// fallback order (biggest cores first).
#[allow(dead_code)]
fn select_pinned_cpu(
    id: usize,
    explicit: Option<&[usize]>,
    default_order: &[u32],
) -> Option<u32> {
    if let Some(list) = explicit {
        if !list.is_empty() {
            return Some(list[id % list.len()] as u32);
        }
    }
    if default_order.is_empty() {
        None
    } else {
        Some(default_order[id % default_order.len()])
    }
}

/// Pin mining worker `id` to a CPU core on Android. With an explicit CPU list
/// (custom Big/Little thread pick) the worker gets exactly that core; otherwise
/// cores are used fastest (Big) first, so a thread count below the number of
/// Big cores keeps all hashing on the performance cluster. Best-effort:
/// unsupported devices stay unpinned.
#[cfg(not(target_os = "android"))]
fn pin_worker_thread(_id: usize, _pin_cpus: Option<&[usize]>) {}

#[cfg(target_os = "android")]
fn pin_worker_thread(id: usize, pin_cpus: Option<&[usize]>) {
    let allowed = online_allowed_cpus();
    // Keep only CPUs the app asked for that are online and allowed for this
    // process; if none survive, fall back to the default Big-first order.
    let explicit: Vec<usize> = pin_cpus
        .unwrap_or(&[])
        .iter()
        .copied()
        .filter(|cpu| *cpu < libc::CPU_SETSIZE as usize && allowed.contains(&(*cpu as u32)))
        .collect();
    let explicit_ref = if explicit.is_empty() {
        None
    } else {
        Some(explicit.as_slice())
    };
    let default_order = ordered_big_first_cpus();
    let Some(cpu) = select_pinned_cpu(id, explicit_ref, &default_order) else {
        return;
    };
    if cpu as usize >= libc::CPU_SETSIZE as usize {
        return;
    }
    let ok = unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_ZERO(&mut set);
        libc::CPU_SET(cpu as usize, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    };
    if ok {
        log::info!(
            "Worker {:02} pinned to CPU {} (explicit={})",
            id,
            cpu,
            explicit_ref.is_some()
        );
    } else {
        log::debug!(
            "Could not pin worker {:02} to CPU {}: {}",
            id,
            cpu,
            std::io::Error::last_os_error()
        );
    }
}

/// Online CPUs allowed for this process (respecting the cpuset / affinity
/// mask when available), sorted by CPU id.
#[cfg(target_os = "android")]
fn online_allowed_cpus() -> Vec<u32> {
    let allowed = unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0 {
            Some(set)
        } else {
            None
        }
    };

    let mut ids = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(num) = name.strip_prefix("cpu") else {
                continue;
            };
            if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(id) = num.parse::<u32>() else {
                continue;
            };
            let base = entry.path();
            if std::fs::read_to_string(base.join("online"))
                .map(|s| s.trim() == "0")
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(mask) = allowed.as_ref() {
                if id as usize >= libc::CPU_SETSIZE as usize
                    || unsafe { !libc::CPU_ISSET(id as usize, mask) }
                {
                    continue;
                }
            }
            ids.push(id);
        }
    }
    ids.sort_unstable();
    ids
}

/// Online, allowed CPUs ordered by descending max frequency (Big cores first).
/// Falls back to CPU id order when cpufreq is unavailable.
#[cfg(target_os = "android")]
fn ordered_big_first_cpus() -> Vec<u32> {
    let mut cpus: Vec<(u32, u64)> = online_allowed_cpus()
        .into_iter()
        .map(|id| {
            let base = std::path::PathBuf::from(format!("/sys/devices/system/cpu/cpu{id}"));
            let freq = std::fs::read_to_string(base.join("cpufreq/cpuinfo_max_freq"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .or_else(|| {
                    std::fs::read_to_string(base.join("cpufreq/scaling_max_freq"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                })
                .unwrap_or(0);
            (id, freq)
        })
        .collect();
    cpus.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    cpus.into_iter().map(|(id, _)| id).collect()
}

/// Prepare and publish a job, waking all workers.
fn install_job(
    job: Job,
    algo: VerusAlgo,
    active: &Mutex<Option<Arc<ActiveJob>>>,
    epoch: &AtomicU64,
    notify: &Condvar,
) {
    let natural_v23 = job.solution_version >= SOLUTION_VERUSHHASH_V2_3;
    if let Some(forced) = algo.force_v23() {
        if forced != natural_v23 {
            log::warn!(
                "Job {} uses solution v{} ({} expected) but --algo forces VerusHash {}; the pool will likely reject shares",
                job.job_id,
                job.solution_version,
                if natural_v23 { "2.3" } else { "2.2" },
                if forced { "2.3" } else { "2.2" },
            );
        }
    }

    let prepared = PreparedJob::new_with_v23(&job.template, algo.force_v23());
    let job_id = job.job_id.clone();
    let v22 = job.solution_version;
    let mut guard = active.lock().unwrap();
    *guard = Some(Arc::new(ActiveJob { job, prepared }));
    let next = epoch.load(Ordering::Relaxed).wrapping_add(1);
    epoch.store(next, Ordering::Release);
    drop(guard);
    notify.notify_all();
    log::debug!("Prepared job {} (solution v{})", job_id, v22);
}

/// Discard the active job (e.g. on disconnect).
fn clear_job(
    active: &Mutex<Option<Arc<ActiveJob>>>,
    epoch: &AtomicU64,
    notify: &Condvar,
) {
    let mut guard = active.lock().unwrap();
    *guard = None;
    let next = epoch.load(Ordering::Relaxed).wrapping_add(1);
    epoch.store(next, Ordering::Release);
    drop(guard);
    notify.notify_all();
}

/// Build the 7-byte prefix of the 15-byte nonce tail.
///
/// The pool requires its `extranonce1` ("pool nonce") to be present in the
/// solution tail, otherwise VIPoR rejects the share with
/// `invalid solution, pool nonce missing`. We place it at the start of the
/// tail (the same location vrsminer uses) and use any remaining prefix bytes
/// for a per-thread tag so threads do not overlap.
pub fn make_prefix7(extranonce1: &[u8], thread_id: usize) -> [u8; 7] {
    let mut prefix = [0u8; 7];
    let n = extranonce1.len().min(7);
    prefix[..n].copy_from_slice(&extranonce1[..n]);
    if n <= 5 {
        prefix[5..7].copy_from_slice(&(thread_id as u16).to_le_bytes());
    } else if n == 6 {
        prefix[6] = thread_id as u8;
    }
    prefix
}

/// Build the 15-byte nonce tail from a 7-byte per-thread prefix and a 64-bit
/// counter (little-endian in bytes `7..15`).
#[inline]
pub fn make_tail(prefix7: &[u8; 7], nonce: u64) -> [u8; TAIL_LEN] {
    let mut tail = [0u8; TAIL_LEN];
    tail[..7].copy_from_slice(prefix7);
    tail[7..].copy_from_slice(&nonce.to_le_bytes());
    tail
}

/// Build the `mining.submit` request for a candidate tail.
///
/// Params: `[worker_login, job_id, ntime_hex, extranonce2_hex,
/// "fd4005" + solution_hex]`.
pub fn build_submit_request(
    worker_login: &str,
    job: &Job,
    tail15: &[u8; TAIL_LEN],
) -> SubmitRequest {
    let solution = job.solution_with_tail(tail15);
    let solution_hex = format!("fd4005{}", encode_hex(&solution));
    let extranonce2 = job.extranonce2();

    SubmitRequest {
        params: vec![
            json!(worker_login),
            json!(job.job_id),
            json!(job.ntime_hex),
            json!(encode_hex(&extranonce2)),
            json!(solution_hex),
        ],
    }
}

/// The per-thread mining loop.
fn worker_loop(id: usize, ctx: WorkerContext) {
    let mut local_epoch = u64::MAX;
    let mut current: Option<Arc<ActiveJob>> = None;
    let mut scratches: Option<[JobScratch; LANES]> = None;
    let mut prefix7 = [0u8; 7];
    let mut target_top64 = 0u64;

    // Never reset across jobs/reconnects: avoids re-hashing the same tail
    // range when a pool re-sends equivalent work.
    let mut nonce: u64 = rand::random::<u64>();
    let mut local_hashes: u64 = 0;

    loop {
        if ctx.stop_requested.load(Ordering::SeqCst) {
            break;
        }

        // Fast path: has the job epoch changed?
        let latest = ctx.epoch.load(Ordering::Acquire);
        if latest != local_epoch {
            let guard = ctx.active.lock().unwrap();
            let locked_epoch = ctx.epoch.load(Ordering::Acquire);
            if locked_epoch != local_epoch {
                local_epoch = locked_epoch;
                match guard.clone() {
                    Some(aj) => {
                        match scratches.as_mut() {
                            Some(sc) => sc.iter_mut().for_each(|s| s.sync_job(&aj.prepared)),
                            None => {
                                let prep = &aj.prepared;
                                scratches = Some(std::array::from_fn(|_| JobScratch::from_job(prep)));
                            }
                        }
                        target_top64 = aj.job.target.top64();
                        // Tail prefix starts with the pool nonce (extranonce1),
                        // then a per-thread tag; the remaining 8 tail bytes are
                        // the rolling counter.
                        prefix7 = make_prefix7(&aj.job.extranonce1, id);
                        if aj.job.extranonce1.len() > 7 {
                            log::warn!(
                                "extranonce1 is {} bytes; only its first 7 bytes fit in the solution tail prefix",
                                aj.job.extranonce1.len()
                            );
                        }
                        log::debug!(
                            "worker {:02}: switched to job {} (solution v{}, target {})",
                            id,
                            aj.job.job_id,
                            aj.job.solution_version,
                            aj.job.target.to_display_hex()
                        );
                        current = Some(aj);
                    }
                    None => {
                        current = None;
                    }
                }
            }
            continue;
        }

        // Wait for work when idle.
        let Some(job) = current.clone() else {
            let guard = ctx.active.lock().unwrap();
            if ctx.epoch.load(Ordering::Acquire) == local_epoch && guard.is_none() {
                let _ = ctx.notify.wait_timeout(guard, Duration::from_millis(250));
            }
            continue;
        };
        let Some(sc) = scratches.as_mut() else {
            continue;
        };

        let prepared = &job.prepared;
        let target = job.job.target;

        for _ in 0..(HASHES_PER_CHUNK / LANES as u64) {
            let nonces: [u64; LANES] = std::array::from_fn(|l| nonce.wrapping_add(l as u64));
            nonce = nonce.wrapping_add(LANES as u64);

            let tops = prepared.hash_tails_nonces_top64(&prefix7, nonces, sc);

            for (lane, &h_top) in tops.iter().enumerate() {
                if h_top > target_top64 {
                    continue;
                }
                let tail = make_tail(&prefix7, nonces[lane]);
                let h = prepared.hash_tail15(&tail, &mut sc[lane]);
                if !target.meets(&h) {
                    continue;
                }

                // Full independent verification against the selected algorithm
                // (and PBaaS canonical clearing) before spending a submit.
                let mut full = job.job.template;
                full[1472..1487].copy_from_slice(&tail);
                let verified = hash_block(ctx.algo, job.job.solution_version, &full);
                if !target.meets(&verified) {
                    log::debug!(
                        "worker {:02}: candidate failed full verification (job {})",
                        id,
                        job.job.job_id
                    );
                    continue;
                }

                ctx.stats.found.fetch_add(1, Ordering::Relaxed);
                log::info!(
                    "[thread {:02}] share found job={} hash={} target={}",
                    id,
                    job.job.job_id,
                    display_hash_hex(&verified),
                    target.to_display_hex()
                );
                let req = build_submit_request(&ctx.worker_login, &job.job, &tail);
                if let Err(e) = ctx.submit_tx.blocking_send(req) {
                    log::error!("worker {:02}: failed to queue share: {}", id, e);
                }
            }
        }

        local_hashes += HASHES_PER_CHUNK;
        if local_hashes >= 4096 {
            ctx.stats.hashes.fetch_add(local_hashes, Ordering::Relaxed);
            local_hashes = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stratum::{decode_hex, Target};

    fn sample_job() -> Job {
        // Minimal synthetic Verus template with no PBaaS headers.
        let mut template = [0u8; crate::stratum::TEMPLATE_LEN];
        template[0..4].copy_from_slice(&[0x04, 0x00, 0x01, 0x00]);
        template[140..143].copy_from_slice(&[0xfd, 0x40, 0x05]);
        template[143..147].copy_from_slice(&9u32.to_le_bytes());
        // solution[5] = 0 => no PBaaS headers; all-zero hashPreHeader ignored.
        Job {
            job_id: "testjob".into(),
            ntime_hex: "a1b7356b".into(),
            template,
            target: Target::from_display_hex(
                "00000078787878787878787878787878787878787878787878787878787877d3",
            )
            .unwrap(),
            clean: false,
            solution_version: 9,
            extranonce1: decode_hex("ba8d7caa").unwrap(),
        }
    }

    #[test]
    fn selects_explicit_pin_cpus_then_falls_back() {
        // Custom selection: worker i gets the i-th CPU from the explicit list.
        assert_eq!(select_pinned_cpu(0, Some(&[4, 0, 1]), &[7, 6]), Some(4));
        assert_eq!(select_pinned_cpu(1, Some(&[4, 0, 1]), &[7, 6]), Some(0));
        assert_eq!(select_pinned_cpu(3, Some(&[4, 0, 1]), &[7, 6]), Some(4));
        // No explicit list (or an empty one): Big-first default order.
        assert_eq!(select_pinned_cpu(1, None, &[7, 6, 5]), Some(6));
        assert_eq!(select_pinned_cpu(100, Some(&[]), &[7]), Some(7));
        assert_eq!(select_pinned_cpu(0, Some(&[]), &[]), None);
    }

    #[test]
    fn make_tail_layout() {
        let prefix = [1u8, 2, 3, 4, 5, 6, 7];
        let tail = make_tail(&prefix, 0x1122_3344_5566_7788);
        assert_eq!(&tail[..7], &prefix);
        assert_eq!(&tail[7..], &0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(tail.len(), 15);
    }

    #[test]
    fn prefix7_starts_with_pool_nonce() {
        // VIPoR: 4-byte extranonce1 must be at tail[0..4].
        let xn1 = decode_hex("ba8d7caa").unwrap();
        let p0 = make_prefix7(&xn1, 0);
        let p3 = make_prefix7(&xn1, 3);
        assert_eq!(&p0[..4], &xn1[..]);
        assert_eq!(&p0[4..7], &[0, 0, 0]);
        assert_eq!(&p3[..4], &xn1[..]);
        assert_eq!(&p3[5..7], &3u16.to_le_bytes());
        assert_ne!(p0, p3);

        // Empty extranonce1 still works.
        let pe = make_prefix7(&[], 7);
        assert_eq!(pe, [0, 0, 0, 0, 0, 7, 0]);

        // Long extranonce1 keeps its leading bytes.
        let long = [9u8; 10];
        let pl = make_prefix7(&long, 2);
        assert_eq!(pl, [9u8; 7]);
    }

    #[test]
    fn submit_tail_contains_extranonce1() {
        let job = sample_job();
        let prefix = make_prefix7(&job.extranonce1, 1);
        let tail = make_tail(&prefix, 0xdead_beef_cafe_f00d);
        let req = build_submit_request("RW.worker", &job, &tail);
        let soln = req.params[4].as_str().unwrap();
        // The submitted solution's tail begins with extranonce1.
        let tail_hex = &soln[6 + 1329 * 2..];
        assert!(tail_hex.starts_with("ba8d7caa"));
        assert_eq!(tail_hex.len(), 30);
    }

    #[test]
    fn submit_request_has_zcash_verus_shape() {
        let job = sample_job();
        let mut tail = [0u8; 15];
        tail[0] = 0xaa;
        tail[14] = 0x55;
        let req = build_submit_request("RW.worker", &job, &tail);

        assert_eq!(req.params.len(), 5);
        assert_eq!(req.params[0], json!("RW.worker"));
        assert_eq!(req.params[1], json!("testjob"));
        assert_eq!(req.params[2], json!("a1b7356b"));

        // 28 zero bytes for 4-byte extranonce1.
        let en2 = req.params[3].as_str().unwrap();
        assert_eq!(en2, "00".repeat(28));

        // "fd4005" + 1344-byte solution.
        let soln = req.params[4].as_str().unwrap();
        assert_eq!(soln.len(), 6 + 1344 * 2);
        assert!(soln.starts_with("fd4005"));

        // The tail lives at solution[1329..1344].
        let expected_tail = encode_hex(&tail);
        let tail_offset = 6 + 1329 * 2;
        assert_eq!(&soln[tail_offset..tail_offset + 30], expected_tail);

        // Everything else in the solution matches the template.
        let soln_bytes = decode_hex(&soln[6..]).unwrap();
        assert_eq!(soln_bytes.len(), 1344);
        assert_eq!(&soln_bytes[..1329], &job.template[143..1472]);
        assert_eq!(&soln_bytes[1329..], &tail);
    }

    #[test]
    fn submit_extranonce2_length_tracks_extranonce1() {
        let mut job = sample_job();
        job.extranonce1 = Vec::new();
        let req = build_submit_request("W", &job, &[0u8; 15]);
        assert_eq!(req.params[3].as_str().unwrap().len(), 64);
        job.extranonce1 = vec![0u8; 8];
        let req = build_submit_request("W", &job, &[0u8; 15]);
        assert_eq!(req.params[3].as_str().unwrap().len(), 48);
        job.extranonce1 = vec![0u8; 40];
        let req = build_submit_request("W", &job, &[0u8; 15]);
        assert_eq!(req.params[3].as_str().unwrap().len(), 0);
    }

    #[test]
    fn sample_job_prepared_matches_hash_block() {
        let job = sample_job();
        let prepared = PreparedJob::new_with_v23(&job.template, None);
        let mut scratch = JobScratch::from_job(&prepared);
        let prefix = [0u8; 7];
        let tail = make_tail(&prefix, 42);
        let fast = prepared.hash_tail15(&tail, &mut scratch);
        let mut full = job.template;
        full[1472..1487].copy_from_slice(&tail);
        let full_hash = hash_block(VerusAlgo::Auto, job.solution_version, &full);
        assert_eq!(fast, full_hash);
    }

    #[test]
    fn stats_snapshot_tracks_connection_and_shares() {
        let stats = Stats::new();
        stats.configure(
            "auto (test)",
            "stratum+tcp://sg.vipor.net:5040",
            "RW.worker",
            4,
        );
        stats.on_connecting();
        let v: serde_json::Value = serde_json::from_str(&stats.to_json(true)).unwrap();
        assert_eq!(v["phase"], "connecting");
        assert_eq!(v["running"], true);
        assert_eq!(v["connected"], false);
        assert_eq!(v["threads"], 4);

        stats.on_connected();
        stats.on_authorized();
        stats.on_job("job-1", 9, "00ff");
        stats.hashes.store(1_000_000, Ordering::Relaxed);
        stats.accepted.store(3, Ordering::Relaxed);
        stats.rejected.store(1, Ordering::Relaxed);
        stats.found.store(4, Ordering::Relaxed);
        stats.on_share_rejected("low difficulty share");
        let v: serde_json::Value = serde_json::from_str(&stats.to_json(true)).unwrap();
        assert_eq!(v["phase"], "mining");
        assert_eq!(v["connected"], true);
        assert_eq!(v["authorized"], true);
        assert_eq!(v["mining"], true);
        assert_eq!(v["jobId"], "job-1");
        assert_eq!(v["solutionVersion"], 9);
        assert_eq!(v["target"], "00ff");
        assert_eq!(v["accepted"], 3);
        assert_eq!(v["rejected"], 1);
        assert_eq!(v["found"], 4);
        assert_eq!(v["hashes"], 1_000_000);
        assert_eq!(v["lastRejection"], "low difficulty share");
        assert!(v["hashrate"].as_f64().unwrap() >= 0.0);
        assert!(v["uptimeSecs"].as_f64().unwrap() >= 0.0);

        stats.on_disconnected("server closed connection");
        let v: serde_json::Value = serde_json::from_str(&stats.to_json(false)).unwrap();
        assert_eq!(v["phase"], "disconnected");
        assert_eq!(v["running"], false);
        assert_eq!(v["connected"], false);
        assert_eq!(v["jobId"], "");
        assert_eq!(v["lastError"], "server closed connection");
    }

    #[test]
    fn algo_override_changes_prepared_hash() {
        let job = sample_job();
        let tail = [0u8; 15];
        let mut full = job.template;
        full[1472..1487].copy_from_slice(&tail);

        let auto = PreparedJob::new_with_v23(&job.template, None);
        let v22 = PreparedJob::new_with_v23(&job.template, Some(false));
        let v23 = PreparedJob::new_with_v23(&job.template, Some(true));
        let mut s1 = JobScratch::from_job(&auto);
        let mut s2 = JobScratch::from_job(&v22);
        let mut s3 = JobScratch::from_job(&v23);
        let h_auto = auto.hash_tail15(&tail, &mut s1);
        let h_v22 = v22.hash_tail15(&tail, &mut s2);
        let h_v23 = v23.hash_tail15(&tail, &mut s3);
        // Solution v9 auto-selects 2.3.
        assert_eq!(h_auto, h_v23);
        assert_ne!(h_auto, h_v22);
        assert_eq!(h_v22, hash_block(VerusAlgo::V22, 9, &full));
        assert_eq!(h_v23, hash_block(VerusAlgo::V23, 9, &full));
    }
}
