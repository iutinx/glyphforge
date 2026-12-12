//! The look of the demo picture.
//!
//! The colours of the picture are a file, and the file is watched: edit
//! it while the sandbox runs and the picture changes (docs/architecture.md
//! 11.6). That is the acceptance of milestone 2 — "edit a RON file and
//! see it reload live" — in the smallest form it can take.

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use gf_cellgrid::color::Rgba8;
use serde::{Deserialize, Serialize};

/// The version of the format of the look file.
pub const LOOK_FILE_VERSION: u32 = 1;

/// The colours of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// The version of the format.
    pub version: u32,
    /// The colour of the text.
    pub foreground: Rgba8,
    /// The colour behind the text.
    pub background: Rgba8,
    /// The colour of the frame.
    pub frame: Rgba8,
    /// The colour of the spark that walks along the frame.
    pub spark: Rgba8,
}

impl Versioned for Look {
    const VERSION: u32 = LOOK_FILE_VERSION;
}

impl Default for Look {
    fn default() -> Self {
        Self {
            version: LOOK_FILE_VERSION,
            foreground: Rgba8::new(220, 220, 220, 255),
            background: Rgba8::new(20, 20, 30, 255),
            frame: Rgba8::new(120, 130, 150, 255),
            spark: Rgba8::new(240, 200, 90, 255),
        }
    }
}

/// The loader of the look file.
#[derive(Clone, Copy, Debug, Default)]
pub struct LookLoader;

impl AssetLoader for LookLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let look: Look = read_versioned(
            bytes,
            path,
            &[],
            files.is_strict(),
            &["foreground", "background", "frame", "spark"],
        )?;
        Ok(Box::new(look))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_survives_the_round_trip() {
        let look = Look::default();
        let text = ron::to_string(&look).expect("the look is written");
        let read: Look = ron::from_str(&text).expect("the look is read");
        assert_eq!(read, look);
    }

    #[test]
    fn the_look_carries_its_version() {
        assert_eq!(Look::default().version, LOOK_FILE_VERSION);
    }
}
