//! Miner configuration and command-line options.

use clap::Parser;

/// A Verus Coin (VRSC) CPU miner written in Rust.
///
/// Connects to a Verus mining pool over the Stratum protocol, retrieves
/// mining work, solves proof-of-work using VerusHash 2.2 / 2.3, and submits shares.
#[derive(Parser, Debug, Clone)]
#[command(name = "verus-miner", version, about, long_about = None)]
pub struct Config {
    /// Pool hostname (e.g. stratum+tcp://eu1.verusco.in or a bare host).
    #[arg(short, long, default_value = "stratum+tcp://ap.luckpool.net")]
    pub pool: String,

    /// Your Verus wallet address (used as the mining username).
    #[arg(short = 'u', long, default_value = "")]
    pub wallet: String,

    /// Worker name (defaults to "rust").
    #[arg(short, long, default_value = "rust")]
    pub worker: String,

    /// Worker password (most pools accept "x" or "c=VRSC").
    #[arg(short = 'P', long, default_value = "x")]
    pub password: String,

    /// Initial difficulty requested from the pool.
    #[arg(short = 'd', long, default_value_t = 0.05)]
    pub difficulty: f64,

    /// Hash algorithm: "auto" (detect from the job's solution version; v2.3
    /// for solution v9+, v2.2 otherwise), or force "v22"/"2.2" or "v23"/"2.3".
    #[arg(short = 'a', long, default_value = "auto")]
    pub algo: String,

    /// Number of mining threads. Defaults to the number of logical CPUs.
    #[arg(short = 't', long)]
    pub threads: Option<usize>,

    /// Pin mining threads to specific CPU cores (comma-separated CPU ids,
    /// e.g. "4,5,0,1"). Worker `i` is pinned to `pin_cpus[i % len]`.
    /// Mainly used by the Android app for custom Big/Little selection.
    #[arg(long, value_delimiter = ',')]
    pub pin_cpus: Option<Vec<usize>>,

    /// Open an interactive terminal wizard (wallet, pool, worker, password,
    /// algorithm, and thread count). Intended for CMD / PowerShell users.
    #[arg(short = 'i', long)]
    pub interactive: bool,

    /// Logging verbosity (trace, debug, info, warn, error).
    #[arg(short = 'v', long, default_value = "info")]
    pub log_level: String,
}

impl Config {
    /// Parse the pool value into a `(host, port)` pair.
    ///
    /// Accepts either `stratum+tcp://host:port`, `host:port`, or a bare host
    /// (which defaults to port 3333, the common Verus stratum port).
    pub fn host_port(&self) -> (String, u16) {
        let mut s = self.pool.clone();
        for prefix in ["stratum+tcp://", "stratum+ssl://", "tcp://"] {
            if s.starts_with(prefix) {
                s = s[prefix.len()..].to_string();
                break;
            }
        }
        // Strip a trailing slash if present.
        if s.ends_with('/') {
            s.pop();
        }

        match s.rsplit_once(':') {
            Some((host, port_str)) => {
                let port = port_str.parse::<u16>().unwrap_or(3333);
                (host.to_string(), port)
            }
            None => (s, 3333),
        }
    }

    /// Resolve the number of mining threads (defaults to available parallelism,
    /// at least one).
    pub fn thread_count(&self) -> usize {
        self.threads
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4)
            })
            .max(1)
    }

    /// Resolve the selected hash algorithm. Unknown strings fall back to
    /// auto-detection from each job's solution version.
    pub fn verus_algo(&self) -> crate::hasher::VerusAlgo {
        match crate::hasher::VerusAlgo::parse(&self.algo) {
            Some(a) => a,
            None => {
                log::warn!(
                    "Unknown algo '{}', falling back to auto (detect from solution version)",
                    self.algo
                );
                crate::hasher::VerusAlgo::Auto
            }
        }
    }

    /// Build the full stratum "worker login" string: `wallet.worker`.
    pub fn worker_login(&self) -> String {
        format!("{}.{}", self.wallet, self.worker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Config::command().debug_assert();
    }

    #[test]
    fn parses_interactive_flag() {
        let cfg = Config::parse_from(["verus-miner", "--interactive"]);
        assert!(cfg.interactive);
        assert!(cfg.wallet.is_empty());
    }

    #[test]
    fn parses_stratum_url() {
        let cfg = Config::parse_from([
            "verus-miner",
            "--pool",
            "stratum+tcp://eu1.verusco.in:3533",
            "--wallet",
            "RWalletAddress123",
        ]);
        assert_eq!(cfg.host_port(), ("eu1.verusco.in".to_string(), 3533));
        assert_eq!(cfg.worker_login(), "RWalletAddress123.rust");
    }

    #[test]
    fn parses_bare_host() {
        let cfg = Config::parse_from(["verus-miner", "--wallet", "RW addr"]);
        assert_eq!(cfg.host_port(), ("ap.luckpool.net".to_string(), 3333));
    }

    #[test]
    fn parses_host_port_only() {
        let cfg = Config::parse_from([
            "verus-miner",
            "--pool",
            "pool.example.com:4444",
            "--wallet",
            "RW",
        ]);
        assert_eq!(cfg.host_port(), ("pool.example.com".to_string(), 4444));
    }

    #[test]
    fn parses_pin_cpu_list() {
        let cfg = Config::parse_from([
            "verus-miner",
            "--wallet",
            "RW",
            "--pin-cpus",
            "4,0,1,2,3",
        ]);
        assert_eq!(cfg.pin_cpus, Some(vec![4, 0, 1, 2, 3]));
        let none = Config::parse_from(["verus-miner", "--wallet", "RW"]);
        assert_eq!(none.pin_cpus, None);
    }
}
