//! The knobs of the glyphize, for the tuning.
//!
//! The spike is judged by eye, and the eye needs to turn things. Every
//! number here is a setting of the engine — the Glyphize Tuner of
//! architecture.md appendix F — and the spike only turns them.

/// The knobs of the glyphize.
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    /// The curve of the brightness that picks the glyph.
    pub gamma: f32,
    /// How strong an edge has to be before it is drawn.
    pub edge_threshold: f32,
    /// How much the brightness of a cell counts towards an edge.
    pub edge_weight: f32,
    /// How much a material boundary counts towards an edge.
    pub material_edge_weight: f32,
    /// How much a step in the depth counts towards an edge.
    pub depth_edge_weight: f32,
    /// How much worse the glyph of the last frame may be before it
    /// changes.
    pub hysteresis: f32,
    /// How many texels the block is read with: one, or every other.
    pub block_stride: u32,
    /// The weights of the match, when they are forced for every
    /// material.
    ///
    /// The weights are a setting of the material (architecture.md 9.5),
    /// and without these every material keeps its own.
    pub match_weights: Option<[f32; 3]>,
}

/// The weights of the match, when nothing has turned them yet.
pub const DEFAULT_MATCH: [f32; 3] = [1.0, 0.6, 0.8];

impl Default for Knobs {
    fn default() -> Self {
        Self {
            gamma: 1.0,
            edge_threshold: 0.08,
            edge_weight: 1.0,
            material_edge_weight: 0.35,
            depth_edge_weight: 0.6,
            hysteresis: 0.15,
            block_stride: 1,
            match_weights: None,
        }
    }
}

impl Knobs {
    /// The weights of the match, as they are now.
    ///
    /// The weights of the materials are the ones of the table, unless
    /// the tuning has turned them.
    #[must_use]
    pub fn weights(&self) -> Option<[f32; 3]> {
        self.match_weights
    }

    /// The weights of the match, as they are now, with the ones that
    /// have never been turned.
    #[must_use]
    pub fn weights_or(&self) -> [f32; 3] {
        self.match_weights.unwrap_or(DEFAULT_MATCH)
    }

    /// The knobs, as a line of text.
    ///
    /// The line is what the log says when a knob is turned, and what
    /// the spike writes down when it is done: the picture and the knobs
    /// that made it are one thing.
    #[must_use]
    pub fn describe(&self) -> String {
        let weights = self.weights_or();
        format!(
            "gamma {:.2}, edge {:.3} (weights {:.2}, {:.2}, {:.2}), match {:.2}, {:.2}, {:.2}, hysteresis {:.2}",
            self.gamma,
            self.edge_threshold,
            self.edge_weight,
            self.material_edge_weight,
            self.depth_edge_weight,
            weights[0],
            weights[1],
            weights[2],
            self.hysteresis,
        )
    }
}
