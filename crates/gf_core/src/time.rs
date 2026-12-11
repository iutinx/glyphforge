//! Simulation time.
//!
//! The simulation never reads a wall clock (docs/architecture.md 6.2): its
//! only unit of time is the [`Tick`]. Wall-clock time belongs to the frame
//! schedule, which is not deterministic.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Default simulation rate, in ticks per second (docs/architecture.md 6.8).
pub const DEFAULT_SIM_HZ: u32 = 60;

/// A simulation tick.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Tick(u64);

impl Tick {
    /// The first tick.
    pub const ZERO: Self = Self(0);

    /// Wraps a raw tick count.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw tick count.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Returns the next tick.
    ///
    /// Wraps at `u64::MAX` rather than panicking, so behaviour does not depend
    /// on the build profile. At 60 Hz that boundary is about 9.7 billion years
    /// away.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// Returns `self + delta`, or `None` on overflow.
    #[must_use]
    pub const fn checked_add(self, delta: u64) -> Option<Self> {
        match self.0.checked_add(delta) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Returns how many ticks elapsed from `earlier` to `self`, or `None` if
    /// `earlier` is after `self`.
    #[must_use]
    pub const fn ticks_since(self, earlier: Self) -> Option<u64> {
        self.0.checked_sub(earlier.0)
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tick {}", self.0)
    }
}

/// Converts a tick count to seconds at `hz` ticks per second.
///
/// For presentation code only: the sim counts ticks, never seconds. A zero
/// `hz` yields infinity rather than panicking.
#[must_use]
pub fn ticks_to_seconds(ticks: u64, hz: u32) -> f64 {
    // Presentation-only conversion: precision beyond 2^53 ticks is irrelevant.
    #[allow(clippy::cast_precision_loss)]
    let ticks = ticks as f64;
    ticks / f64::from(hz)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn ticks_advance_by_one() {
        assert_eq!(Tick::ZERO.as_u64(), 0);
        assert_eq!(Tick::ZERO.next(), Tick::new(1));
        assert_eq!(Tick::new(41).next().as_u64(), 42);
    }

    #[test]
    fn next_wraps_instead_of_panicking() {
        assert_eq!(Tick::new(u64::MAX).next(), Tick::ZERO);
    }

    #[test]
    fn checked_add_reports_overflow() {
        assert_eq!(Tick::new(10).checked_add(5), Some(Tick::new(15)));
        assert_eq!(Tick::new(u64::MAX).checked_add(1), None);
    }

    #[test]
    fn ticks_since_measures_elapsed_time() {
        let start = Tick::new(100);
        let now = Tick::new(160);
        assert_eq!(now.ticks_since(start), Some(60));
        assert_eq!(start.ticks_since(now), None);
        assert_eq!(start.ticks_since(start), Some(0));
    }

    #[test]
    fn ticks_display_with_their_count() {
        assert_eq!(Tick::new(7).to_string(), "tick 7");
    }

    #[test]
    fn seconds_conversion_uses_the_tick_rate() {
        assert!((ticks_to_seconds(60, 60) - 1.0).abs() < f64::EPSILON);
        assert!((ticks_to_seconds(30, 60) - 0.5).abs() < f64::EPSILON);
        assert_eq!(ticks_to_seconds(0, 60), 0.0);
        assert!(ticks_to_seconds(60, 0).is_infinite());
    }

    #[test]
    fn default_tick_rate_is_sixty_hertz() {
        assert_eq!(DEFAULT_SIM_HZ, 60);
    }

    proptest! {
        #[test]
        fn next_always_advances_except_at_the_boundary(tick in any::<u64>()) {
            let next = Tick::new(tick).next();
            if tick == u64::MAX {
                prop_assert_eq!(next.as_u64(), 0);
            } else {
                prop_assert_eq!(next.as_u64(), tick + 1);
            }
        }

        #[test]
        fn ticks_since_is_the_inverse_of_checked_add(
            start in any::<u64>(),
            delta in any::<u64>(),
        ) {
            if let Some(end) = Tick::new(start).checked_add(delta) {
                prop_assert_eq!(end.ticks_since(Tick::new(start)), Some(delta));
            }
        }

        #[test]
        fn ordering_matches_the_raw_count(a in any::<u64>(), b in any::<u64>()) {
            prop_assert_eq!(Tick::new(a) < Tick::new(b), a < b);
        }
    }
}
