//! Loading a baked atlas.
//!
//! The atlas is baked offline by `gf_fontbake` and loaded here: the
//! image of the coverage, the table of the characters, and the shape
//! features of the glyphs (docs/architecture.md 9.9).
//!
//! The asset layer of milestone 2 takes this over: it is the layer that
//! finds the files and watches them for changes.

use std::path::Path;

use gf_cellgrid::atlas::{ATLAS_FILE_VERSION, AtlasFile, GlyphTable};
use gf_cellgrid::{GlyphCoverage, GlyphDesc};
use gf_core::glam::UVec2;

use crate::error::RenderError;

/// A baked atlas, ready to draw with.
pub struct Atlas {
    /// What the atlas file says.
    pub file: AtlasFile,
    /// The coverage of every pixel of the atlas image.
    coverage: Vec<u8>,
    /// The shape features of the glyphs.
    pub descriptors: Vec<GlyphDesc>,
}

impl Atlas {
    /// Reads the atlas of a cell size and weight.
    ///
    /// The directory holds the atlas file, the image it names and the
    /// descriptor blob it names.
    ///
    /// # Errors
    ///
    /// Returns an error when a file is missing, when the atlas file is of
    /// a version the engine does not know, or when a file is not what it
    /// should be.
    pub fn load(directory: &Path, weight: &str) -> Result<Self, RenderError> {
        let atlas_path = directory.join(format!("glyphs_{weight}.ron"));
        let text = std::fs::read_to_string(&atlas_path).map_err(|error| RenderError::Atlas {
            message: format!("cannot read {}: {error}", atlas_path.display()),
        })?;
        let file: AtlasFile = ron::from_str(&text).map_err(|error| RenderError::Atlas {
            message: format!("cannot read {}: {error}", atlas_path.display()),
        })?;

        if file.version != ATLAS_FILE_VERSION {
            return Err(RenderError::Atlas {
                message: format!(
                    "the atlas file is version {}, the engine knows version {ATLAS_FILE_VERSION}",
                    file.version
                ),
            });
        }

        let image_path = directory.join(&file.image);
        let coverage =
            read_image(&image_path, file.atlas.size_px).map_err(|error| RenderError::Atlas {
                message: format!("cannot read {}: {error}", image_path.display()),
            })?;

        let descriptor_path = directory.join(&file.descriptors);
        let descriptors =
            read_descriptors(&descriptor_path).map_err(|error| RenderError::Atlas {
                message: format!("cannot read {}: {error}", descriptor_path.display()),
            })?;

        Ok(Self {
            file,
            coverage,
            descriptors,
        })
    }

    /// The characters of the atlas.
    #[must_use]
    pub fn table(&self) -> &GlyphTable {
        &self.file.table
    }

    /// The coverage of the atlas image, one byte per pixel.
    #[must_use]
    pub fn coverage(&self) -> &[u8] {
        &self.coverage
    }
}

impl GlyphCoverage for Atlas {
    fn cell_px(&self) -> UVec2 {
        self.file.cell_px
    }

    fn coverage_at(&self, glyph: u32, x: u32, y: u32) -> Option<u8> {
        let cell = self.file.cell_px;
        if x >= cell.x || y >= cell.y {
            return None;
        }
        let position = self.file.atlas.position(glyph)?;
        // The atlas is a grid of cells, so the pixels of a glyph are a
        // row apart: the row of the atlas is the stride.
        let stride = self.file.atlas.size_px.x;
        let index = (position.y + y) * stride + position.x + x;
        self.coverage.get(usize::try_from(index).ok()?).copied()
    }
}

/// Reads the atlas image: one byte of coverage per pixel.
fn read_image(path: &Path, size_px: UVec2) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;

    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err("the atlas image is not eight bits of grey".to_owned());
    }

    let expected = usize::try_from(size_px.x * size_px.y).unwrap_or(0);
    buffer.truncate(expected);
    Ok(buffer)
}

/// Reads the descriptor blob: the plain bytes of every glyph.
fn read_descriptors(path: &Path) -> Result<Vec<GlyphDesc>, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let size = std::mem::size_of::<GlyphDesc>();
    if bytes.len() % size != 0 {
        return Err("the descriptor blob is not a whole number of descriptors".to_owned());
    }

    let count = bytes.len() / size;
    let mut descriptors = Vec::with_capacity(count);
    for index in 0..count {
        let start = index * size;
        let slice = bytes
            .get(start..start + size)
            .ok_or_else(|| "the blob ends in the middle of a descriptor".to_owned())?;
        // The bytes come from a file, so they are read one at a time and
        // without assuming they are lined up.
        descriptors.push(bytemuck::pod_read_unaligned::<GlyphDesc>(slice));
    }
    Ok(descriptors)
}
