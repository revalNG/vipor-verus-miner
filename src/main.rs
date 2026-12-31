//! verus-miner — a Verus Coin (VRSC) CPU miner written in Rust.
//!
//! Connects to a Verus mining pool over the Stratum protocol, receives mining
//! jobs, solves proof-of-work with VerusHash (auto-detected 2.2 / 2.3 with
//! PBaaS support), and submits shares.
//!
//! Example:
//! ```text
//! verus-miner --wallet RYourWalletAddress --worker rig1 --pool stratum+tcp://sg.vipor.net:5040 -P c=VRSC
//! ```

use clap::Parser;
use verus_miner::config::Config;

#[tokio::main]
async fn main() {
    let mut config = Config::parse();

    // `--interactive` or a no-argument start opens the terminal wizard.
    // This makes it clear in CMD/PowerShell that the app runs in a terminal,
    // while script/headless usage continues to work with explicit arguments.
    if config.interactive || config.wallet.trim().is_empty() {
        config = match verus_miner::interactive::wizard(config) {
            Ok(config) => config,
            Err(e) => {
                eprintln!("Terminal wizard gagal: {e}");
                std::process::exit(1);
            }
        };
    }

    // Initialise logging with the requested verbosity.
    env_logger::Builder::from_default_env()
        .filter_level(match config.log_level.to_ascii_lowercase().as_str() {
            "trace" => log::LevelFilter::Trace,
            "debug" => log::LevelFilter::Debug,
            "warn" => log::LevelFilter::Warn,
            "error" => log::LevelFilter::Error,
            _ => log::LevelFilter::Info,
        })
        .init();

    let (host, port) = config.host_port();
    log::info!(
        "verus-miner v{} — wallet {} worker '{}' -> {}:{}",
        env!("CARGO_PKG_VERSION"),
        config.wallet,
        config.worker,
        host,
        port
    );

    let miner = verus_miner::miner::Miner::new(config);
    if let Err(e) = miner.run().await {
        log::error!("Fatal miner error: {}", e);
        std::process::exit(1);
    }
}
