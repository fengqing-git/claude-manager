//! The deterministic generator behind every serial number and identifier.

const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const HEX: &[u8] = b"0123456789ABCDEF";

/// SplitMix64 behind an FNV-1a map of the seed and the field name: every field draws from its
/// own stream, so adding a field never changes the serials of the others.
pub(super) struct Stream(u64);

impl Stream {
    pub(super) fn new(seed: &[u8; 32], name: &str) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in seed.iter().chain(name.as_bytes()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self(hash)
    }

    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    pub(super) fn below(&mut self, bound: u32) -> u32 {
        if bound <= 1 {
            return 0;
        }
        (self.next() % u64::from(bound)) as u32
    }

    pub(super) fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }

    pub(super) fn alnum(&mut self, digits: usize) -> String {
        self.chars(ALNUM, digits)
    }

    pub(super) fn hex(&mut self, digits: usize) -> String {
        self.chars(HEX, digits)
    }

    pub(super) fn chars(&mut self, set: &[u8], digits: usize) -> String {
        let mut value = String::with_capacity(digits);
        while value.len() < digits {
            let mut word = self.next();
            for _ in 0..8 {
                if value.len() == digits {
                    break;
                }
                let index = (word % set.len() as u64) as usize;
                value.push(char::from(set[index]));
                word /= set.len() as u64;
            }
        }
        value
    }
}
