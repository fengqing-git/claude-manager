//! What the account seed makes a renderer report, mirroring the core's
//! `AccountProfileWord`, `AccountHardwareConcurrency` and `AccountProfileMemory`.

use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;

const CPU_DOMAIN: u32 = 0x4350_5531;
const MEMORY_DOMAIN: u32 = 0x4d45_4d31;
const COUNTS: [u32; 11] = [2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 32];
/// The profile a renderer falls back to when it was never configured.
pub(super) const NEUTRAL_SEED: [u8; 32] = [0; 32];

pub(super) fn profile_word(seed: &[u8; 32], domain: u32, index: u32) -> u32 {
    // The core signs a fixed 24-byte message: a 12-byte tag, then the domain and index as
    // big-endian words, then four trailing zero bytes.
    let mut message = [0_u8; 24];
    message[..12].copy_from_slice(b"CMPROFILE\0\0\x01");
    message[12..16].copy_from_slice(&domain.to_be_bytes());
    message[16..20].copy_from_slice(&index.to_be_bytes());
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(seed).expect("HMAC-SHA256 accepts a 32-byte key");
    mac.update(&message);
    let digest = mac.finalize().into_bytes();
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]])
}

pub(super) fn hardware_concurrency(seed: &[u8; 32], available: u32) -> u32 {
    if available <= 1 {
        return 1;
    }
    let count = COUNTS.iter().filter(|count| **count <= available).count() as u32;
    COUNTS[(profile_word(seed, CPU_DOMAIN, 0) % count) as usize]
}

pub(super) fn device_memory(seed: &[u8; 32], available: f64) -> f64 {
    if available < 8.0 {
        return available;
    }
    let count = if available >= 32.0 {
        3
    } else if available >= 16.0 {
        2
    } else {
        1
    };
    f64::from(8_u32 << (profile_word(seed, MEMORY_DOMAIN, 0) % count))
}

/// Chromium's approximation of installed memory: the nearest power of two in MiB (the
/// lower one on a tie), in GiB, before any upper clamp.
pub(super) fn approximate_memory(bytes: u64) -> f64 {
    let megabytes = (bytes / (1024 * 1024)).max(1);
    let power = 63 - megabytes.leading_zeros();
    let lower = 1_u64 << power;
    let upper = lower << 1;
    let nearest = if megabytes - lower <= upper - megabytes {
        lower
    } else {
        upper
    };
    (nearest as f64 / 1024.0).max(0.25)
}

/// What this host's renderers may natively report as device memory. Which upper clamp the
/// pinned engine applies is not checked here, so each plausible one stays a candidate.
pub(super) fn native_memory_candidates(bytes: u64) -> Vec<f64> {
    let approximate = approximate_memory(bytes);
    let mut candidates = Vec::new();
    for value in [approximate.min(8.0), approximate.min(32.0), approximate] {
        if !candidates.contains(&value) {
            candidates.push(value);
        }
    }
    candidates
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Expected {
    pub(super) hardware_concurrency: u32,
    pub(super) neutral_hardware_concurrency: u32,
    /// One per native candidate, in the same order.
    pub(super) device_memory: Vec<f64>,
    pub(super) native_device_memory: Vec<f64>,
    pub(super) concurrency_tells_neutral_apart: bool,
    pub(super) memory_tells_neutral_apart: bool,
}

impl Expected {
    pub(super) fn new(seed: &[u8; 32], processors: u32, memory_bytes: u64) -> Self {
        let native = native_memory_candidates(memory_bytes);
        let device_memory: Vec<_> = native.iter().map(|a| device_memory(seed, *a)).collect();
        let hardware_concurrency = hardware_concurrency(seed, processors);
        let neutral_hardware_concurrency = hardware_concurrency_neutral(processors);
        Self {
            concurrency_tells_neutral_apart: hardware_concurrency != neutral_hardware_concurrency,
            memory_tells_neutral_apart: native
                .iter()
                .zip(&device_memory)
                .any(|(native, account)| native != account),
            hardware_concurrency,
            neutral_hardware_concurrency,
            device_memory,
            native_device_memory: native,
        }
    }

    pub(super) fn accepts_memory(&self, value: f64) -> bool {
        self.device_memory.contains(&value)
    }
}

fn hardware_concurrency_neutral(processors: u32) -> u32 {
    hardware_concurrency(&NEUTRAL_SEED, processors)
}

/// A seed whose hardware concurrency and device memory both differ from what an
/// unconfigured renderer reports, where this host makes that possible.
pub(super) fn distinguishing_seed(
    processors: u32,
    memory_bytes: u64,
    mut random: impl FnMut() -> [u8; 32],
) -> [u8; 32] {
    let mut seed = random();
    for _ in 0..4096 {
        if is_distinguishing(&seed, processors, memory_bytes) {
            break;
        }
        seed = random();
    }
    seed
}

fn is_distinguishing(seed: &[u8; 32], processors: u32, memory_bytes: u64) -> bool {
    let concurrency = processors < 4
        || hardware_concurrency(seed, processors) != hardware_concurrency_neutral(processors);
    let memory = native_memory_candidates(memory_bytes)
        .into_iter()
        .filter(|native| *native >= 16.0)
        .all(|native| device_memory(seed, native) != native);
    concurrency && memory
}

/// The logical processor count, which is what `base::SysInfo::NumberOfProcessors` gives an
/// Apple silicon Mac or a single-group Windows PC.
pub(super) fn host_processors() -> u32 {
    std::thread::available_parallelism()
        .map_or(1, |count| u32::try_from(count.get()).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(value: u8) -> [u8; 32] {
        [value; 32]
    }

    #[test]
    fn profile_words_match_the_core_test_vectors() {
        assert_eq!(profile_word(&filled(1), CPU_DOMAIN, 0), 0x58e3_63f9);
        assert_eq!(profile_word(&filled(1), 0x4750_5531, 0), 0x3d5e_453b);
        assert_eq!(profile_word(&filled(1), CPU_DOMAIN, 1), 0xa6d4_55bf);
        assert_eq!(profile_word(&filled(2), CPU_DOMAIN, 0), 0xacc2_4c37);
    }

    #[test]
    fn hardware_concurrency_never_exceeds_the_host() {
        let word = profile_word(&filled(1), CPU_DOMAIN, 0);
        assert_eq!(hardware_concurrency(&filled(1), 1), 1);
        assert_eq!(hardware_concurrency(&filled(1), 3), 2);
        assert_eq!(
            hardware_concurrency(&filled(1), 18),
            COUNTS[(word % 8) as usize]
        );
        for available in 2..=64 {
            let value = hardware_concurrency(&filled(7), available);
            assert!(value <= available && COUNTS.contains(&value));
        }
    }

    #[test]
    fn device_memory_stays_within_the_native_class() {
        for value in 0..16 {
            let seed = filled(value);
            assert_eq!(device_memory(&seed, 4.0), 4.0);
            assert_eq!(device_memory(&seed, 8.0), 8.0);
            assert!([8.0, 16.0].contains(&device_memory(&seed, 16.0)));
            assert!([8.0, 16.0, 32.0].contains(&device_memory(&seed, 64.0)));
        }
    }

    #[test]
    fn memory_approximation_rounds_to_the_nearest_power_of_two() {
        const GIB: u64 = 1 << 30;
        assert_eq!(approximate_memory(64 * GIB), 64.0);
        assert_eq!(approximate_memory(64 * GIB - 300 * 1024 * 1024), 64.0);
        assert_eq!(approximate_memory(24 * GIB), 16.0);
        assert_eq!(approximate_memory(25 * GIB), 32.0);
        assert_eq!(native_memory_candidates(64 * GIB), vec![8.0, 32.0, 64.0]);
        assert_eq!(native_memory_candidates(8 * GIB), vec![8.0]);
    }

    #[test]
    fn a_distinguishing_seed_differs_from_the_neutral_profile() {
        let mut counter = 0_u8;
        let seed = distinguishing_seed(18, 64 << 30, || {
            counter = counter.wrapping_add(1);
            filled(counter)
        });
        let expected = Expected::new(&seed, 18, 64 << 30);
        assert!(expected.concurrency_tells_neutral_apart);
        assert!(expected.memory_tells_neutral_apart);
        assert!(
            expected
                .device_memory
                .iter()
                .zip(&expected.native_device_memory)
                .all(|(account, native)| *native < 16.0 || account != native)
        );
        assert_eq!(
            expected.neutral_hardware_concurrency,
            hardware_concurrency(&NEUTRAL_SEED, 18)
        );
    }

    #[test]
    fn small_hosts_cannot_tell_the_neutral_profile_apart() {
        let expected = Expected::new(&filled(3), 1, 4 << 30);
        assert!(!expected.concurrency_tells_neutral_apart);
        assert!(!expected.memory_tells_neutral_apart);
        assert!(expected.accepts_memory(4.0));
        assert!(!expected.accepts_memory(8.0));
    }
}
