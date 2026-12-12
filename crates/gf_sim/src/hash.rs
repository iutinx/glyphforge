//! The hash of the state of the simulation.
//!
//! The hash is what says whether two runs are the same run: the
//! simulation writes one every so often, a replay holds the ones of its
//! checkpoints, and a run that does not match is a run that has gone
//! wrong (docs/architecture.md 6.5).
//!
//! The hash is the FNV-1a of 64 bits: it is small, it has no seed to
//! get wrong, and it is the same on every machine. What goes into it is
//! the state of the world in a **canonical order** — the components
//! sorted by their `SimId` — because the order a query hands them over
//! in is not a promise (docs/architecture.md 6.2).

use gf_core::time::Tick;
use serde::{Deserialize, Serialize};

/// The hash of the state of the simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StateHash(u64);

impl Default for StateHash {
    /// The hash of nothing at all.
    fn default() -> Self {
        Self::EMPTY
    }
}

impl StateHash {
    /// The offset basis of the hash: the hash of nothing at all.
    pub const EMPTY: Self = Self(0xcbf2_9ce4_8422_2325);

    /// The prime of the hash.
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    /// A hash that has nothing in it yet.
    #[must_use]
    pub fn new() -> Self {
        Self::EMPTY
    }

    /// Adds bytes to the hash.
    pub fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    /// Adds a number to the hash.
    pub fn write_u64(&mut self, value: u64) {
        self.write(&value.to_le_bytes());
    }

    /// Adds a signed number to the hash.
    pub fn write_i32(&mut self, value: i32) {
        self.write(&value.to_le_bytes());
    }

    /// Adds a tick to the hash.
    pub fn write_tick(&mut self, tick: Tick) {
        self.write_u64(tick.as_u64());
    }

    /// Adds a string to the hash.
    pub fn write_str(&mut self, text: &str) {
        self.write(text.as_bytes());
    }

    /// The hash of what has been written.
    #[must_use]
    pub fn finish(&self) -> Self {
        *self
    }

    /// The hash as a number.
    #[must_use]
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for StateHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_of_nothing_is_the_offset_basis() {
        assert_eq!(StateHash::new().as_u64(), 0xcbf2_9ce4_8422_2325);
        assert_eq!(StateHash::default(), StateHash::EMPTY);
    }

    #[test]
    fn the_hash_is_the_one_of_the_reference() {
        // The test vectors of the FNV-1a of 64 bits.
        let mut hash = StateHash::new();
        hash.write(b"a");
        assert_eq!(hash.as_u64(), 0xaf63_dc4c_8601_ec8c);

        let mut hash = StateHash::new();
        hash.write(b"foobar");
        assert_eq!(hash.as_u64(), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn the_same_state_has_the_same_hash() {
        let one = {
            let mut hash = StateHash::new();
            hash.write_u64(7);
            hash.write_str("player");
            hash.finish()
        };
        let other = {
            let mut hash = StateHash::new();
            hash.write_u64(7);
            hash.write_str("player");
            hash.finish()
        };
        assert_eq!(one, other);
    }

    #[test]
    fn a_different_state_has_a_different_hash() {
        let mut one = StateHash::new();
        one.write_u64(7);
        let mut other = StateHash::new();
        other.write_u64(8);
        assert_ne!(one.finish(), other.finish());
    }

    #[test]
    fn the_order_of_the_state_matters() {
        let mut one = StateHash::new();
        one.write_u64(1);
        one.write_u64(2);

        let mut other = StateHash::new();
        other.write_u64(2);
        other.write_u64(1);

        assert_ne!(one.finish(), other.finish());
    }

    #[test]
    fn the_hash_of_a_tick_is_the_hash_of_its_number() {
        let mut hash = StateHash::new();
        hash.write_tick(Tick::new(42));
        let mut number = StateHash::new();
        number.write_u64(42);
        assert_eq!(hash.finish(), number.finish());
    }

    #[test]
    fn the_hash_shows_itself_in_sixteen_digits() {
        let mut hash = StateHash::new();
        hash.write_str("player");
        assert_eq!(hash.finish().to_string().len(), 16);
    }
}
