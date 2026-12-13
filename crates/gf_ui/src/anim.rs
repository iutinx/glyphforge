//! UI animation primitives (`docs/architecture.md` §10.6).
//!
//! All animations are cosmetic, frame-time driven, and respect
//! [`gf_world::GraphicsSettings::reduce_motion`].

use serde::{Deserialize, Serialize};

/// Cardinal direction for wipe/slide transitions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnimDir {
    /// Upward.
    Up,
    /// Downward.
    Down,
    /// Leftward.
    #[default]
    Left,
    /// Rightward.
    Right,
}

/// Supported UI transition / effect primitives.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum UiAnimKind {
    /// Character-by-character typewriter reveal.
    Typewriter {
        /// Reveal speed in grapheme clusters per second.
        chars_per_sec: f32,
        /// Total graphemes to reveal.
        total_graphemes: usize,
    },
    /// Directional cell wipe (`0.0..=1.0`).
    Wipe {
        /// Wipe direction.
        dir: AnimDir,
        /// Duration in seconds.
        duration: f32,
    },
    /// Random per-cell dissolve reveal.
    Dissolve {
        /// Duration in seconds.
        duration: f32,
        /// Deterministic visual seed.
        seed: u64,
    },
    /// Brief glitch jitter reveal.
    Glitch {
        /// Duration in seconds.
        duration: f32,
        /// Deterministic visual seed.
        seed: u64,
    },
    /// Whole-cell step slide.
    Slide {
        /// Origin direction.
        from: AnimDir,
        /// Offset distance in cells.
        cells: u16,
        /// Duration in seconds.
        duration: f32,
    },
    /// Periodic blink (square wave).
    Blink {
        /// Full period in seconds.
        period: f32,
    },
    /// Periodic smooth pulse (`0.25..=1.0`).
    Pulse {
        /// Full period in seconds.
        period: f32,
    },
}

/// Per-node runtime animation state.
#[derive(Clone, Debug, PartialEq)]
pub struct UiAnimState {
    /// Active animation kind.
    pub kind: UiAnimKind,
    /// Elapsed time in seconds.
    pub elapsed: f32,
    /// Normalized completion (`0.0..=1.0`).
    pub progress: f32,
}

impl UiAnimState {
    /// Creates a new animation starting at `elapsed = 0.0`.
    #[must_use]
    pub fn new(kind: UiAnimKind) -> Self {
        Self {
            kind,
            elapsed: 0.0,
            progress: 0.0,
        }
    }

    /// Advances the animation by `dt_secs`, or snaps to completion when `reduce_motion` is true.
    pub fn tick(&mut self, dt_secs: f32, reduce_motion: bool) {
        if reduce_motion {
            self.progress = 1.0;
            return;
        }
        self.elapsed += dt_secs.max(0.0);
        match self.kind {
            UiAnimKind::Typewriter {
                chars_per_sec,
                total_graphemes,
            } => {
                if total_graphemes == 0 || chars_per_sec <= 0.0 {
                    self.progress = 1.0;
                } else {
                    #[allow(clippy::cast_precision_loss)]
                    let revealed = (self.elapsed * chars_per_sec) / (total_graphemes as f32);
                    self.progress = revealed.clamp(0.0, 1.0);
                }
            }
            UiAnimKind::Wipe { duration, .. }
            | UiAnimKind::Dissolve { duration, .. }
            | UiAnimKind::Glitch { duration, .. }
            | UiAnimKind::Slide { duration, .. } => {
                if duration <= 0.0 {
                    self.progress = 1.0;
                } else {
                    self.progress = (self.elapsed / duration).clamp(0.0, 1.0);
                }
            }
            UiAnimKind::Blink { period } => {
                if period <= 0.0 {
                    self.progress = 1.0;
                } else {
                    let phase = (self.elapsed % period) / period;
                    self.progress = if phase < 0.5 { 1.0 } else { 0.0 };
                }
            }
            UiAnimKind::Pulse { period } => {
                if period <= 0.0 {
                    self.progress = 1.0;
                } else {
                    let phase = (self.elapsed % period) / period;
                    let tri = if phase < 0.5 {
                        phase * 2.0
                    } else {
                        (1.0 - phase) * 2.0
                    };
                    self.progress = 0.25 + 0.75 * tri;
                }
            }
        }
    }

    /// Immediately finishes a finite reveal animation (e.g. when player presses confirm).
    pub fn skip_to_end(&mut self) {
        self.progress = 1.0;
    }

    /// Whether a finite animation has completed.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        match self.kind {
            UiAnimKind::Blink { .. } | UiAnimKind::Pulse { .. } => true,
            _ => self.progress >= 1.0,
        }
    }

    /// Number of graphemes visible for a [`UiAnimKind::Typewriter`] animation.
    #[must_use]
    pub fn revealed_graphemes(&self) -> Option<usize> {
        if let UiAnimKind::Typewriter {
            total_graphemes, ..
        } = self.kind
        {
            if self.progress >= 1.0 {
                return Some(total_graphemes);
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            let count = (self.progress * (total_graphemes as f32)).floor() as usize;
            Some(count.min(total_graphemes))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduce_motion_completes_typewriter_and_stabilizes_blink() {
        let mut tw = UiAnimState::new(UiAnimKind::Typewriter {
            chars_per_sec: 10.0,
            total_graphemes: 20,
        });
        tw.tick(0.016, true);
        assert!(tw.is_finished());
        assert_eq!(tw.revealed_graphemes(), Some(20));

        let mut blink = UiAnimState::new(UiAnimKind::Blink { period: 1.0 });
        blink.tick(0.75, true);
        assert!((blink.progress - 1.0).abs() < 1e-6);
    }

    #[test]
    fn typewriter_advances_and_skips() {
        let mut tw = UiAnimState::new(UiAnimKind::Typewriter {
            chars_per_sec: 10.0,
            total_graphemes: 10,
        });
        tw.tick(0.3, false);
        assert_eq!(tw.revealed_graphemes(), Some(3));
        assert!(!tw.is_finished());
        tw.skip_to_end();
        assert!(tw.is_finished());
        assert_eq!(tw.revealed_graphemes(), Some(10));
    }
}
