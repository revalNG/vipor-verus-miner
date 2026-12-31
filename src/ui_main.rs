//! Native Windows desktop entry point.

#![cfg(all(windows, feature = "desktop"))]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    env_logger::Builder::from_default_env()
        .filter_level(log::LevelFilter::Info)
        .init();
    verus_miner::desktop::run()
}
