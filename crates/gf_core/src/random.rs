//! Deterministic random numbers for the simulation.
//!
//! [`SimRng`] is the only randomness source allowed in sim code
//! (docs/architecture.md 6.2, 6.4). It is a xoshiro256\*\* generator seeded
//! through `SplitMix64`, implemented in this crate rather than pulled in as a
//! dependency: the simulation's determinism should not depend on a
//! third-party crate's release cadence. The algorithm is pinned by golden
//! vectors taken from the reference implementations (see the tests).
//!
//! # Streams
//!
//! One root seed per run. A system that needs randomness takes a named stream
//! with [`SimRng::stream`], which derives an independent generator from the
//! root seed and the name. Adding a new random system therefore does not
//! change the sequence any existing system sees, so old replays stay valid.

use serde::{Deserialize, Serialize};

const SPLITMIX_INCREMENT: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_MUL_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_MUL_2: u64 = 0x94D0_49BB_1331_11EB;
const FNV_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

/// Applies the `SplitMix64` output function to `z`.
///
/// This is a bijection on `u64`, which is what makes it a good mixer for
/// deriving stream seeds.
const fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(SPLITMIX_MUL_1);
    z = (z ^ (z >> 27)).wrapping_mul(SPLITMIX_MUL_2);
    z ^ (z >> 31)
}

/// FNV-1a, 64 bit.
///
/// Hand-rolled rather than using [`std::hash::Hasher`], whose output is not
/// guaranteed to be stable across Rust versions.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Deterministic random number generator for simulation code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimRng {
    seed: u64,
    state: [u64; 4],
}

impl SimRng {
    /// Creates a generator from a root seed.
    ///
    /// The seed is expanded into the four state words with `SplitMix64`, as
    /// the reference implementation recommends.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        let mut splitmix_state = seed;
        let mut state = [0_u64; 4];
        for word in &mut state {
            splitmix_state = splitmix_state.wrapping_add(SPLITMIX_INCREMENT);
            *word = mix64(splitmix_state);
        }
        Self { seed, state }
    }

    /// Derives an independent stream by name.
    ///
    /// The same root seed and name always produce the same stream, on every
    /// platform. Taking a stream does not consume or disturb this generator.
    #[must_use]
    pub fn stream(&self, name: &str) -> Self {
        Self::from_seed(mix64(self.seed ^ fnv1a64(name.as_bytes())))
    }

    /// Returns the seed this generator or stream was derived from.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Returns the generator state, for snapshots and replays.
    #[must_use]
    pub const fn state(&self) -> [u64; 4] {
        self.state
    }

    /// Rebuilds a generator from a saved seed and state.
    ///
    /// Returns `None` for the all-zero state, which is not a valid xoshiro
    /// state: it would produce zeros forever.
    #[must_use]
    pub const fn from_state(seed: u64, state: [u64; 4]) -> Option<Self> {
        if state[0] == 0 && state[1] == 0 && state[2] == 0 && state[3] == 0 {
            None
        } else {
            Some(Self { seed, state })
        }
    }

    /// Returns the next 64 random bits.
    #[must_use]
    pub fn next_u64(&mut self) -> u64 {
        let result = self.state[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.state[1] << 17;

        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];

        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);

        result
    }

    /// Returns the next 32 random bits: the high half of a 64-bit draw.
    #[must_use]
    pub fn next_u32(&mut self) -> u32 {
        #[allow(clippy::cast_possible_truncation)]
        let value = (self.next_u64() >> 32) as u32;
        value
    }

    /// Returns a value in `[0, 1)` with 53 bits of precision.
    ///
    /// The conversion is exact: the high 53 bits become an integer, and
    /// multiplying by `2^-53` is exact in binary floating point.
    #[must_use]
    pub fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / 9_007_199_254_740_992.0; // 2^-53
        #[allow(clippy::cast_precision_loss)]
        let value = (self.next_u64() >> 11) as f64;
        value * SCALE
    }

    /// Returns a uniformly distributed value in `[0, bound)`.
    ///
    /// Rejection sampling keeps every outcome equally likely. The number of
    /// draws depends only on the stream, so the result stays deterministic.
    ///
    /// # Panics
    ///
    /// Panics if `bound` is zero.
    #[must_use]
    pub fn below(&mut self, bound: u64) -> u64 {
        assert!(bound != 0, "SimRng::below requires a non-zero bound");
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % bound;
            }
        }
    }
}

/// Cosmetic random number generator for presentation-only state.
///
/// Kept distinct from [`SimRng`] by the type system so render-side effects
/// (particles, screen shake, dithering) never accidentally share or perturb
/// simulation RNG streams (docs/architecture.md 6.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderRng(SimRng);

impl RenderRng {
    /// Creates a cosmetic generator from a seed.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        Self(SimRng::from_seed(seed))
    }

    /// Derives an independent cosmetic stream by name.
    #[must_use]
    pub fn stream(&self, name: &str) -> Self {
        Self(self.0.stream(name))
    }

    /// Returns the next 64 random bits.
    #[must_use]
    pub fn next_u64(&mut self) -> u64 {
        self.0.next_u64()
    }

    /// Returns the next 32 random bits.
    #[must_use]
    pub fn next_u32(&mut self) -> u32 {
        self.0.next_u32()
    }

    /// Returns a value in `[0.0, 1.0)`.
    #[must_use]
    pub fn next_f32(&mut self) -> f32 {
        const SCALE: f32 = 1.0 / 16_777_216.0; // 2^-24
        #[allow(clippy::cast_precision_loss)]
        let mantissa = (self.0.next_u32() >> 8) as f32;
        mantissa * SCALE
    }

    /// Returns a value in `[0.0, 1.0)` with 53 bits of precision.
    #[must_use]
    pub fn next_f64(&mut self) -> f64 {
        self.0.next_f64()
    }

    /// Returns a value in `[min, max)`.
    ///
    /// If `min >= max`, returns `min`.
    #[must_use]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        if min >= max {
            return min;
        }
        min + (max - min) * self.next_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Names used by the property tests, to avoid a regex strategy.
    const NAMES: [&str; 6] = ["movement", "loot", "ai", "combat", "weather", "spawn"];

    fn assert_serialisable<T: Serialize + serde::de::DeserializeOwned>() {}

    // The golden vectors below were produced by the reference implementations
    // (prng.di.unimi.it/splitmix64.c and xoshiro256starstar.c) compiled as C,
    // not by this code. They are what makes a silent algorithm change or a
    // platform divergence fail loudly.

    #[test]
    fn fnv1a_matches_published_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a64(b"movement"), 0x70d7_928f_bc56_45d8);
    }

    #[test]
    fn seeding_matches_the_reference() {
        assert_eq!(
            SimRng::from_seed(0).state(),
            [
                0xe220_a839_7b1d_cdaf,
                0x6e78_9e6a_a1b9_65f4,
                0x06c4_5d18_8009_454f,
                0xf88b_b8a8_724c_81ec,
            ]
        );
    }

    #[test]
    fn reference_state_vector_is_reproduced() {
        let mut rng = SimRng::from_state(0, [1, 2, 3, 4]).expect("non-zero state");
        assert_eq!(rng.next_u64(), 0x2d00);
        assert_eq!(rng.next_u64(), 0);
        assert_eq!(rng.next_u64(), 0x5a00_7080);
        assert_eq!(rng.next_u64(), 0x10e0_0000_0000_9d80);
    }

    #[test]
    fn next_u64_matches_the_reference_for_seed_zero() {
        let mut rng = SimRng::from_seed(0);
        let expected = [
            0x99ec_5f36_cb75_f2b4,
            0xbf6e_1f78_4956_452a,
            0x1a5f_849d_4933_e6e0,
            0x6aa5_94f1_262d_2d2c,
            0xbba5_ad4a_1f84_2e59,
            0xffef_8375_d9eb_caca,
            0x6c16_0dee_d2f5_4c98,
            0x8920_ad64_8fc3_0a3f,
        ];
        for want in expected {
            assert_eq!(rng.next_u64(), want);
        }
    }

    #[test]
    fn next_u64_matches_the_reference_for_seed_42() {
        let mut rng = SimRng::from_seed(42);
        let expected = [
            0x1578_0b2e_0c2e_c716,
            0x6104_d986_6d11_3a7e,
            0xae17_5332_39e4_99a1,
            0xecb8_ad47_03b3_60a1,
        ];
        for want in expected {
            assert_eq!(rng.next_u64(), want);
        }
    }

    #[test]
    fn next_u32_matches_the_reference() {
        let mut rng = SimRng::from_seed(0);
        let expected = [0x99ec_5f36, 0xbf6e_1f78, 0x1a5f_849d, 0x6aa5_94f1];
        for want in expected {
            assert_eq!(rng.next_u32(), want);
        }
    }

    #[test]
    fn next_f64_matches_the_reference() {
        let mut rng = SimRng::from_seed(0);
        let expected = [
            0x3fe3_3d8b_e6d9_6ebe,
            0x3fe7_edc3_ef09_2ac8,
            0x3fba_5f84_9d49_33e0,
            0x3fda_a965_3c49_8b4a,
        ];
        for want in expected {
            assert_eq!(rng.next_f64().to_bits(), want);
        }
    }

    #[test]
    fn below_matches_the_reference() {
        let mut rng = SimRng::from_seed(0);
        let expected = [2, 2, 4, 4, 3, 2, 2, 1];
        for want in expected {
            assert_eq!(rng.below(6), want);
        }

        let mut rng = SimRng::from_seed(0);
        let expected = [420, 82, 768, 532, 737, 498];
        for want in expected {
            assert_eq!(rng.below(1000), want);
        }
    }

    #[test]
    fn named_streams_match_the_reference() {
        let cases: [(&str, u64, u64, [u64; 4]); 4] = [
            (
                "movement",
                0,
                0xd6f2_ac03_8d95_4a30,
                [
                    0x9cbc_ec56_a3a9_81f6,
                    0x0ecb_eebf_766a_5298,
                    0x74cc_e9c1_16a6_9bb4,
                    0x576c_8f50_1d2a_05e9,
                ],
            ),
            (
                "loot",
                0,
                0x74a1_d443_1bb4_c296,
                [
                    0x7177_c04a_99c3_c40a,
                    0x252a_bacd_a27f_4634,
                    0xfd96_b2a6_fd6e_2133,
                    0xe27e_02e4_cd88_8826,
                ],
            ),
            (
                "ai",
                0,
                0x23e5_d745_3d80_8974,
                [
                    0x127f_2e05_1c11_4bbf,
                    0xe292_e41e_6634_4ee0,
                    0x8945_490b_22b4_7f86,
                    0xc5e2_2618_eb06_a444,
                ],
            ),
            (
                "movement",
                12_345,
                0xdce5_604c_87c4_89b9,
                [
                    0x16b5_0824_6fac_822a,
                    0xa658_203a_4aa2_399b,
                    0xca1e_47c5_c566_d32b,
                    0x961c_15d0_50ee_6f6e,
                ],
            ),
        ];

        for (name, root_seed, want_seed, expected) in cases {
            let stream = SimRng::from_seed(root_seed).stream(name);
            assert_eq!(stream.seed(), want_seed, "stream seed for {name}");
            let mut stream = stream;
            for want in expected {
                assert_eq!(stream.next_u64(), want, "stream {name} from {root_seed}");
            }
        }
    }

    #[test]
    fn state_after_draws_matches_the_reference() {
        let mut rng = SimRng::from_seed(0);
        for _ in 0..5 {
            let _ = rng.next_u64();
        }
        assert_eq!(
            rng.state(),
            [
                0x6cc1_418b_ddee_b4ac,
                0xfdd2_7c6c_3e20_70e1,
                0xc78b_8ae1_ad2f_49f2,
                0x96f0_9ba5_2715_2248,
            ]
        );
    }

    #[test]
    fn taking_a_stream_does_not_disturb_the_parent() {
        let parent = SimRng::from_seed(0);
        let before = parent.clone();
        let _stream = parent.stream("loot");
        assert_eq!(parent, before);
    }

    #[test]
    fn all_zero_state_is_rejected() {
        assert!(SimRng::from_state(0, [0; 4]).is_none());
    }

    #[test]
    #[should_panic(expected = "non-zero bound")]
    fn below_rejects_a_zero_bound() {
        let _ = SimRng::from_seed(0).below(0);
    }

    #[test]
    fn generators_are_serialisable() {
        assert_serialisable::<SimRng>();
    }

    proptest! {
        #[test]
        fn streams_are_reproducible(seed in any::<u64>(), index in 0_usize..NAMES.len()) {
            let name = NAMES[index];
            let mut first = SimRng::from_seed(seed).stream(name);
            let mut second = SimRng::from_seed(seed).stream(name);
            for _ in 0..8 {
                prop_assert_eq!(first.next_u64(), second.next_u64());
            }
        }

        #[test]
        fn distinct_names_give_distinct_streams(
            seed in any::<u64>(),
            first in 0_usize..NAMES.len(),
            second in 0_usize..NAMES.len(),
        ) {
            prop_assume!(first != second);
            let mut a = SimRng::from_seed(seed).stream(NAMES[first]);
            let mut b = SimRng::from_seed(seed).stream(NAMES[second]);
            prop_assert_ne!(a.next_u64(), b.next_u64());
        }

        #[test]
        fn below_stays_in_range(seed in any::<u64>(), bound in 1_u64..1_000_000) {
            let mut rng = SimRng::from_seed(seed);
            for _ in 0..16 {
                prop_assert!(rng.below(bound) < bound);
            }
        }

        #[test]
        fn next_f64_stays_in_the_unit_interval(seed in any::<u64>()) {
            let mut rng = SimRng::from_seed(seed);
            for _ in 0..16 {
                prop_assert!((0.0..1.0).contains(&rng.next_f64()));
            }
        }

        #[test]
        fn saved_state_restores_the_sequence(seed in any::<u64>(), draws in 0_usize..64) {
            let mut rng = SimRng::from_seed(seed);
            for _ in 0..draws {
                let _ = rng.next_u64();
            }
            let mut restored = SimRng::from_state(rng.seed(), rng.state()).expect("valid state");
            for _ in 0..8 {
                prop_assert_eq!(restored.next_u64(), rng.next_u64());
            }
        }
    }
}
