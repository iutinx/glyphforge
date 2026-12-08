//! The snap of the camera, and the shimmer it is there to stop.
//!
//! The camera of the world moves, and the cells of the picture are
//! standing still: the world slides under them, and the glyph of a cell
//! changes with it. That is the shimmer — the picture twitches when the
//! camera moves, and it is the thing that makes a world of glyphs feel
//! alive or feel broken.
//!
//! Architecture.md 7.5 leaves the answer open: the camera can move
//! freely, it can be snapped to the cells, or it can be snapped to a
//! quarter of a cell. The spike measures all three.

/// How the camera is snapped to the cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    /// The camera moves freely, and the cells under it change.
    None,
    /// The camera moves a whole cell at a time, and the cells under it
    /// stay the same until it does.
    Cell,
    /// The camera moves a quarter of a cell at a time.
    Quarter,
}

impl Snap {
    /// The snap of a name, for the command line.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "none" => Some(Self::None),
            "cell" => Some(Self::Cell),
            "quarter" | "4" => Some(Self::Quarter),
            _ => None,
        }
    }

    /// The name of it, for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Cell => "cell",
            Self::Quarter => "quarter",
        }
    }

    /// Where the camera looks, after the snap.
    ///
    /// The cell is given in the design units of the world, because that
    /// is what the camera is in.
    #[must_use]
    pub fn apply(self, camera: [f32; 2], cell: [f32; 2]) -> [f32; 2] {
        match self {
            Self::None => camera,
            Self::Cell => [snap(camera[0], cell[0]), snap(camera[1], cell[1])],
            Self::Quarter => [
                snap(camera[0], cell[0] / 4.0),
                snap(camera[1], cell[1] / 4.0),
            ],
        }
    }
}

/// The nearest multiple of a step.
fn snap(value: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return value;
    }
    (value / step).round() * step
}
