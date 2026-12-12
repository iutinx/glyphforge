//! The stages of the frame.
//!
//! The frame has two halves: the simulation, which runs at a fixed rate
//! and has to be the same on every machine, and the frame, which runs
//! once a frame and does not (docs/architecture.md 5.2).
//!
//! The stages of the frame are the second half. They run in the order
//! below, and every one of them can be empty.

/// The stages of the frame, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameStage {
    /// The time, the events of the platform, the events of the assets.
    First,
    /// The raw input becomes the actions of the frame.
    Input,
    /// The ticks of the simulation run.
    SimDriver,
    /// The things that are not the simulation: the interface, the
    /// camera, the interpolation, the effects.
    PreRender,
    /// The state of the simulation becomes the state of the renderer.
    Extract,
    /// The passes are built and submitted.
    Render,
    /// The frame is presented.
    Present,
    /// The housekeeping: the screenshots, the profiler.
    Last,
}

impl FrameStage {
    /// The stages, in the order they run.
    pub const ALL: [FrameStage; 8] = [
        FrameStage::First,
        FrameStage::Input,
        FrameStage::SimDriver,
        FrameStage::PreRender,
        FrameStage::Extract,
        FrameStage::Render,
        FrameStage::Present,
        FrameStage::Last,
    ];

    /// The name of the stage, for the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Input => "input",
            Self::SimDriver => "sim driver",
            Self::PreRender => "pre render",
            Self::Extract => "extract",
            Self::Render => "render",
            Self::Present => "present",
            Self::Last => "last",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stages_are_the_eight_of_them() {
        assert_eq!(FrameStage::ALL.len(), 8);
        assert_eq!(FrameStage::ALL[0], FrameStage::First);
        assert_eq!(FrameStage::ALL[7], FrameStage::Last);
    }

    #[test]
    fn every_stage_has_a_name() {
        for stage in FrameStage::ALL {
            assert_ne!(stage.name().len(), 0);
        }
    }
}
