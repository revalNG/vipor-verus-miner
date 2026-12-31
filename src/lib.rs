//! verus-miner library crate: VerusHash, Stratum client, and mining engine.

#[cfg(target_os = "android")]
pub mod android;
pub mod blake2b;
pub mod clhash;
pub mod config;
pub mod haraka;
pub mod hasher;
pub mod miner;
pub mod simd;
pub mod stratum;
pub mod verushash;
