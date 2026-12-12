//! Monotonic time.
//!
//! The simulation never reads a clock (docs/architecture.md 6.2): this clock
//! belongs to the frame schedule, which is free to be non-deterministic.

use std::time::{Duration, Instant};

/// A source of monotonic time.
pub trait PlatformClock {
    /// Seconds since a fixed point. Never goes backwards.
    fn now(&self) -> f64;

    /// The instant this clock started from.
    fn origin(&self) -> Instant;
}

/// The system monotonic clock.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Starts a clock at the current instant.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    /// How much time has passed since the clock started.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.origin.elapsed()
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformClock for SystemClock {
    fn now(&self) -> f64 {
        self.elapsed().as_secs_f64()
    }

    fn origin(&self) -> Instant {
        self.origin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_only_moves_forwards() {
        let clock = SystemClock::new();
        let first = clock.now();
        let second = clock.now();
        assert!(second >= first, "{second} < {first}");
        assert!(clock.elapsed() >= Duration::ZERO);
    }

    #[test]
    fn the_origin_is_fixed() {
        let clock = SystemClock::new();
        assert_eq!(clock.origin(), clock.origin());
    }
}
