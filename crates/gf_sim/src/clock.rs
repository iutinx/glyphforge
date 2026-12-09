//! The clock of the simulation.
//!
//! The simulation runs at a fixed rate, whatever the rate of the frames
//! is (docs/architecture.md 5.3). The clock is what turns the time of
//! the frames into the ticks of the simulation, and it is the only thing
//! in the engine that is allowed to know about both.
//!
//! The clock never reads a clock of its own: the time of a frame comes
//! in, and the ticks go out. That keeps the simulation free of the wall
//! clock (docs/architecture.md 6.2).

use gf_core::time::{DEFAULT_SIM_HZ, Tick};

/// The largest amount of time one frame may bring, in seconds.
///
/// The rest is thrown away. A frame that took a long time — a window
/// that was dragged, a machine that slept — must not make the
/// simulation run a thousand ticks to catch up (docs/architecture.md
/// 5.3).
pub const MAX_FRAME_DELTA: f64 = 0.25;

/// The largest number of ticks one frame may run.
///
/// The other ticks are dropped, and the simulation falls behind the wall
/// clock instead of spiralling (docs/architecture.md 5.3).
pub const MAX_SIM_STEPS_PER_FRAME: u32 = 5;

/// The clock of the simulation.
#[derive(Clone, Debug)]
pub struct SimClock {
    /// The rate of the simulation, in ticks a second.
    hz: u32,
    /// The length of a tick, in seconds.
    dt: f64,
    /// The time that is left over, in seconds.
    remainder: f64,
    /// The tick that is running.
    tick: Tick,
}

impl Default for SimClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SimClock {
    /// A clock at the default rate.
    #[must_use]
    pub fn new() -> Self {
        Self::with_hz(DEFAULT_SIM_HZ)
    }

    /// A clock at a rate, in ticks a second.
    ///
    /// A rate of zero is not a rate, so it becomes one.
    #[must_use]
    pub fn with_hz(hz: u32) -> Self {
        let hz = hz.max(1);
        Self {
            hz,
            dt: 1.0 / f64::from(hz),
            remainder: 0.0,
            tick: Tick::ZERO,
        }
    }

    /// The rate of the simulation, in ticks a second.
    #[must_use]
    pub fn hz(&self) -> u32 {
        self.hz
    }

    /// The length of a tick, in seconds.
    #[must_use]
    pub fn dt(&self) -> f64 {
        self.dt
    }

    /// The tick that is running.
    #[must_use]
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// The time that is left over, in seconds.
    #[must_use]
    pub fn remainder(&self) -> f64 {
        self.remainder
    }

    /// Brings the time of a frame.
    ///
    /// The time beyond [`MAX_FRAME_DELTA`] is thrown away, and a warning
    /// is logged: the simulation falls behind rather than catching up.
    pub fn accumulate(&mut self, seconds: f64) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        if seconds > MAX_FRAME_DELTA {
            tracing::warn!(
                seconds,
                limit = MAX_FRAME_DELTA,
                "the frame took too long; the time beyond the limit is thrown away"
            );
            self.remainder += MAX_FRAME_DELTA;
            return;
        }
        self.remainder += seconds;
    }

    /// Whether a tick can run.
    #[must_use]
    pub fn can_step(&self) -> bool {
        self.remainder >= self.dt
    }

    /// How many ticks could run now.
    ///
    /// Never more than [`MAX_SIM_STEPS_PER_FRAME`], so that one frame
    /// cannot make the simulation spiral.
    #[must_use]
    pub fn steps_available(&self) -> u32 {
        if !self.can_step() {
            return 0;
        }
        let steps = (self.remainder / self.dt).floor();
        let steps = if steps >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            // The number is whole and in range, so the cast is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                steps as u32
            }
        };
        steps.min(MAX_SIM_STEPS_PER_FRAME)
    }

    /// Runs a tick.
    ///
    /// The time of the tick is taken off the remainder, and the tick
    /// counter goes up.
    pub fn consume_step(&mut self) {
        self.remainder -= self.dt;
        if self.remainder < 0.0 {
            // The remainder can go a little below zero, because the
            // length of a tick is not a whole number of seconds.
            self.remainder = 0.0;
        }
        self.tick = self.tick.next();
    }

    /// How far the frame is into the tick, from 0 to 1.
    ///
    /// This is what the presentation interpolates with
    /// (docs/architecture.md 5.3).
    #[must_use]
    pub fn alpha(&self) -> f32 {
        let alpha = self.remainder / self.dt;
        let alpha = if alpha.is_finite() { alpha } else { 0.0 };
        let alpha = alpha.clamp(0.0, 1.0);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        {
            alpha as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_is_sixty_ticks() {
        let mut clock = SimClock::new();
        assert_eq!(clock.hz(), 60);

        clock.accumulate(1.0);
        assert_eq!(clock.steps_available(), 5, "the cap of a frame");
        for _ in 0..60 {
            clock.consume_step();
        }
        assert_eq!(clock.tick().as_u64(), 60);
    }

    #[test]
    fn a_tick_runs_when_the_time_of_it_is_there() {
        let mut clock = SimClock::new();
        assert!(!clock.can_step());

        clock.accumulate(clock.dt());
        assert!(clock.can_step());
        assert_eq!(clock.steps_available(), 1);
    }

    #[test]
    fn the_time_of_a_frame_that_is_too_long_is_thrown_away() {
        let mut clock = SimClock::new();
        clock.accumulate(10.0);
        assert_eq!(clock.steps_available(), 5, "no more than five ticks");
        assert!(
            clock.remainder() < 1.0,
            "the rest of the ten seconds is gone"
        );
    }

    #[test]
    fn a_frame_of_no_time_runs_no_tick() {
        let mut clock = SimClock::new();
        clock.accumulate(0.0);
        clock.accumulate(-1.0);
        clock.accumulate(f64::NAN);
        assert_eq!(clock.steps_available(), 0);
    }

    #[test]
    fn the_fraction_of_a_tick_is_between_zero_and_one() {
        let mut clock = SimClock::new();
        assert!(clock.alpha() >= 0.0 && clock.alpha() <= 1.0);

        clock.accumulate(clock.dt() / 2.0);
        let alpha = clock.alpha();
        assert!(alpha > 0.0 && alpha < 1.0, "the frame is half a tick in");
    }

    #[test]
    fn the_rate_of_the_clock_can_be_another_one() {
        let mut clock = SimClock::with_hz(30);
        assert_eq!(clock.hz(), 30);

        clock.accumulate(1.0);
        assert_eq!(clock.steps_available(), 5);
    }

    #[test]
    fn a_rate_of_zero_is_a_rate_of_one() {
        let clock = SimClock::with_hz(0);
        assert_eq!(clock.hz(), 1);
    }

    #[test]
    fn the_clock_of_a_rate_is_the_default_one() {
        let clock = SimClock::default();
        assert_eq!(clock.hz(), DEFAULT_SIM_HZ);
    }
}
