//! VerusHash 2.2 / 2.3 facade.
//!
//! The real cryptographic implementation lives in [`crate::verushash`],
//! [`crate::clhash`], [`crate::haraka`], [`crate::simd`] and
//! [`crate::blake2b`]. This module exposes a small, stable API for the miner
//! and selects between VerusHash 2.2 and 2.3.
//!
//! - VerusHash 2.2: 64-bit CLHash finalization, used for solution versions
//!   up to 8 (legacy / pre-v2.3).
//! - VerusHash 2.3: solution versions 9+ (current Verus mainnet since the
//!   December 2026 network upgrade). PBaaS solutions (version > 6) are
//!   preprocessed by binding the 196-byte pre-header into the hash through
//!   BLAKE2b-256 with the `"VerusDefaultHash"` personalization.
//!
//! `hash2b2` automatically picks 2.3 when the serialized block's solution
//! version is >= 9, and 2.2 otherwise.

pub use crate::verushash::{
    hash2b2, hash2b3, JobScratch, PreparedJob, LANES,
    SOLUTION_VERUSHHASH_V2_2, SOLUTION_VERUSHHASH_V2_3,
};
use crate::verushash::hash2b2_with_version;

/// Which VerusHash variant to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerusAlgo {
    /// Automatically follow the job's solution version: 2.3 for version 9+,
    /// 2.2 for older versions.
    #[default]
    Auto,
    /// Force VerusHash 2.2 CLHash finalization (solution versions < 9).
    V22,
    /// Force VerusHash 2.3 CLHash finalization (solution versions >= 9).
    V23,
}

impl VerusAlgo {
    /// Parse from a CLI string. Accepts `auto`, `v22`/`2.2`/`22`, and
    /// `v23`/`2.3`/`23` (case-insensitive).
    pub fn parse(s: &str) -> Option<VerusAlgo> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "detect" => Some(VerusAlgo::Auto),
            "v22" | "2.2" | "22" | "v2.2" => Some(VerusAlgo::V22),
            "v23" | "2.3" | "23" | "v2.3" => Some(VerusAlgo::V23),
            _ => None,
        }
    }

    /// Human-readable name for logging.
    pub fn name(&self) -> &'static str {
        match self {
            VerusAlgo::Auto => "VerusHash auto (2.3 for solution v9+, else 2.2)",
            VerusAlgo::V22 => "VerusHash 2.2",
            VerusAlgo::V23 => "VerusHash 2.3",
        }
    }

    /// True if this selection should use VerusHash 2.3 for the given
    /// solution version.
    pub fn is_v23(&self, solution_version: u32) -> bool {
        match self {
            VerusAlgo::Auto => solution_version >= SOLUTION_VERUSHHASH_V2_3,
            VerusAlgo::V22 => false,
            VerusAlgo::V23 => true,
        }
    }

    /// Forced variant for [`PreparedJob::new_with_v23`]: `None` = auto-detect
    /// from the job's solution version, `Some(false)` = force 2.2, `Some(true)`
    /// = force 2.3.
    pub fn force_v23(&self) -> Option<bool> {
        match self {
            VerusAlgo::Auto => None,
            VerusAlgo::V22 => Some(false),
            VerusAlgo::V23 => Some(true),
        }
    }
}

/// Extract the 4-byte little-endian solution version from a 1487-byte
/// serialized Verus block (140-byte header + 3-byte CompactSize + solution).
pub fn solution_version(block_1487: &[u8]) -> Option<u32> {
    if block_1487.len() < 147 {
        return None;
    }
    if block_1487[140..143] != [0xfd, 0x40, 0x05] {
        return None;
    }
    Some(u32::from_le_bytes(
        block_1487[143..147].try_into().unwrap(),
    ))
}

/// Hash a serialized Verus block with the selected algorithm.
///
/// `solution_version` is the version found in the job's solution (e.g. read
/// from bytes 143..147 of the 1487-byte block). For [`VerusAlgo::Auto`] this
/// selects VerusHash 2.3 when the version is >= 9.
pub fn hash_block(algo: VerusAlgo, solution_version: u32, block: &[u8]) -> [u8; 32] {
    let forced_version = match algo {
        VerusAlgo::Auto => {
            if solution_version >= SOLUTION_VERUSHHASH_V2_3 {
                SOLUTION_VERUSHHASH_V2_3
            } else {
                SOLUTION_VERUSHHASH_V2_2
            }
        }
        VerusAlgo::V22 => SOLUTION_VERUSHHASH_V2_2,
        VerusAlgo::V23 => SOLUTION_VERUSHHASH_V2_3,
    };
    // hash2b2_with_version applies the full PBaaS pre-header check and clear,
    // then runs the version-selected keyed CLHash/Haraka finalization.
    hash2b2_with_version(block, forced_version, true)
}

/// Convenience: hash a serialized block using auto-detection from bytes
/// 143..147 (solution version), falling back to 2.2 for non-1487 byte inputs.
pub fn hash_auto(block: &[u8]) -> [u8; 32] {
    let sol_ver = solution_version(block).unwrap_or(SOLUTION_VERUSHHASH_V2_2);
    hash_block(VerusAlgo::Auto, sol_ver, block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn to_reversed_hex(bytes: &[u8; 32]) -> String {
        let mut s = String::with_capacity(64);
        for b in bytes.iter().rev() {
            use std::fmt::Write;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn sample_block(sol_ver: u32) -> [u8; 1487] {
        let mut buf = [0u8; 1487];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((i * 17 + 3) & 0xff) as u8;
        }
        buf[140..143].copy_from_slice(&[0xfd, 0x40, 0x05]);
        buf[143..147].copy_from_slice(&sol_ver.to_le_bytes());
        // No PBaaS headers for this synthetic sample: skip the PBaaS check.
        buf[148] = 0;
        buf
    }

    #[test]
    fn algo_parsing_is_distinct() {
        assert_eq!(VerusAlgo::parse("auto"), Some(VerusAlgo::Auto));
        assert_eq!(VerusAlgo::parse("v22"), Some(VerusAlgo::V22));
        assert_eq!(VerusAlgo::parse("2.2"), Some(VerusAlgo::V22));
        assert_eq!(VerusAlgo::parse("v23"), Some(VerusAlgo::V23));
        assert_eq!(VerusAlgo::parse("2.3"), Some(VerusAlgo::V23));
        assert_eq!(VerusAlgo::parse("md5"), None);
        assert_eq!(VerusAlgo::default(), VerusAlgo::Auto);
    }

    #[test]
    fn auto_switches_between_v22_and_v23() {
        let b4 = sample_block(4);
        let b9 = sample_block(9);
        assert_eq!(
            hash_block(VerusAlgo::Auto, 4, &b4),
            hash_block(VerusAlgo::V22, 4, &b4)
        );
        assert_eq!(
            hash_block(VerusAlgo::Auto, 9, &b9),
            hash_block(VerusAlgo::V23, 9, &b9)
        );
        assert_ne!(
            hash_block(VerusAlgo::V22, 9, &b9),
            hash_block(VerusAlgo::V23, 9, &b9)
        );
    }

    #[test]
    fn rejects_tampered_pbaas_header() {
        // Same vector as vrsminer's test: solution v9, PBaaS header count > 0
        // but pre-header hash does not match the header fields.
        let mut buf = sample_block(9);
        buf[148] = 1;
        assert_eq!(hash_block(VerusAlgo::Auto, 9, &buf), [0xffu8; 32]);
    }

    #[test]
    fn known_synthetic_vectors() {
        // Vectors pinned in vrsminer's own test-suite (hash2b2 on synthetic
        // 320-byte buffers with solution version at bytes 143..147).
        let mut buf = vec![0u8; 320];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((i * 17 + 3) & 0xff) as u8;
        }
        buf[148] = 0;

        buf[143..147].copy_from_slice(&4u32.to_le_bytes());
        let mut h = hash2b2(&buf);
        assert_eq!(
            to_reversed_hex(&h),
            "e330fae848bd2d8e587c098e442d840d6c96ec7242e6b56a7cbad4c464efaf53"
        );

        buf[143..147].copy_from_slice(&9u32.to_le_bytes());
        h = hash2b2(&buf);
        assert_eq!(
            to_reversed_hex(&h),
            "937804a6f3ec9d8d8db6f077db6cdedcc6dd72fce8273079f44117b23f323bfa"
        );
    }

    #[test]
    fn real_mainnet_block_vectors() {
        // Real Verus mainnet blocks pinned in gocpuminer/verus_realblock_test.go.
        // Each vector is the serialized 1487-byte block (header + CompactSize +
        // 1344-byte solution); `want` is the canonical internal-order digest.
        let b2 = from_hex(include_str!("../tests/vectors/block2000000.txt").trim());
        assert_eq!(b2.len(), 1487);
        let want2 = from_hex("e96148c388a770d32efdf62b5510827edf893bd5a06ce867d3e7000000000000");
        let got2 = hash_auto(&b2);
        assert_eq!(got2.as_slice(), want2.as_slice(), "block 2000000 (v2.2)");
        assert_eq!(
            to_reversed_hex(&got2),
            "000000000000e7d367e86ca0d53b89df7e8210552bf6fd2ed370a788c34861e9"
        );

        // PreparedJob must match the full hash for the block's tail15 as well.
        let job2 = PreparedJob::new(b2[..1487].try_into().unwrap());
        let mut scratch2 = JobScratch::from_job(&job2);
        let tail2: [u8; 15] = b2[1472..1487].try_into().unwrap();
        assert_eq!(job2.hash_tail15(&tail2, &mut scratch2), got2);

        let b3 = from_hex(include_str!("../tests/vectors/block4382500.txt").trim());
        assert_eq!(b3.len(), 1487);
        let want3 = from_hex("f868f6f71ab7036848043ec5f7b3c358bcf1b80e736fd27a9d20060000000000");
        let got3 = hash_auto(&b3);
        assert_eq!(got3.as_slice(), want3.as_slice(), "block 4382500 (v2.3 + PBaaS)");
        assert_eq!(
            to_reversed_hex(&got3),
            "000000000006209d7ad26f730eb8f1bc58c3b3f7c53e04486803b71af7f668f8"
        );

        let job3 = PreparedJob::new(b3[..1487].try_into().unwrap());
        let mut scratch3 = JobScratch::from_job(&job3);
        let tail3: [u8; 15] = b3[1472..1487].try_into().unwrap();
        assert_eq!(job3.hash_tail15(&tail3, &mut scratch3), got3);

        // Changing only the tail must change the hash.
        let mut tail3b = tail3;
        tail3b[0] ^= 1;
        let mut b3b = b3.clone();
        b3b[1472..1487].copy_from_slice(&tail3b);
        assert_eq!(
            job3.hash_tail15(&tail3b, &mut scratch3),
            hash_auto(&b3b)
        );
        assert_ne!(hash_auto(&b3), hash_auto(&b3b));
    }
}
