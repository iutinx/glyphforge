//! Reading the baked atlas.
//!
//! This is a stopgap. The asset layer of milestone 2 loads the atlas for
//! real (docs/architecture.md 11.5); until then the sandbox reads the
//! three files the baker wrote, so the whole path from the font to the
//! pixels can be checked by hand.

use std::path::Path;

use anyhow::Context as _;
use gf_cellgrid::atlas::{ATLAS_FILE_VERSION, AtlasFile, GlyphTable};
use gf_cellgrid::{GlyphCoverage, GlyphDesc};
use gf_core::glam::UVec2;

/// A baked atlas, ready to draw with.
pub struct BakedAtlas {
    /// What the atlas file says.
    pub file: AtlasFile,
    /// The coverage of every pixel of the atlas image.
    coverage: Vec<u8>,
    /// The shape features of the glyphs.
    pub descriptors: Vec<GlyphDesc>,
}

impl BakedAtlas {
    /// Reads the atlas of a cell size and weight.
    ///
    /// The directory holds the atlas file, the image it names and the
    /// descriptor blob it names.
    ///
    /// # Errors
    ///
    /// Returns an error when a file is missing, when the atlas file is
    /// of a version the engine does not know, or when a file is not what
    /// it should be.
    pub fn load(directory: &Path, weight: &str) -> anyhow::Result<Self> {
        let atlas_path = directory.join(format!("glyphs_{weight}.ron"));
        let text = std::fs::read_to_string(&atlas_path)
            .with_context(|| format!("cannot read {}", atlas_path.display()))?;
        let file: AtlasFile = ron::from_str(&text)
            .with_context(|| format!("cannot read {}", atlas_path.display()))?;

        if file.version != ATLAS_FILE_VERSION {
            anyhow::bail!(
                "the atlas file is version {}, the engine knows version {ATLAS_FILE_VERSION}",
                file.version
            );
        }

        let image_path = directory.join(&file.image);
        let coverage = read_image(&image_path, file.atlas.size_px)
            .with_context(|| format!("cannot read {}", image_path.display()))?;

        let descriptor_path = directory.join(&file.descriptors);
        let descriptors = read_descriptors(&descriptor_path)
            .with_context(|| format!("cannot read {}", descriptor_path.display()))?;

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
}

impl GlyphCoverage for BakedAtlas {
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
        let index = position.y + y;
        let index = index * stride + position.x + x;
        self.coverage.get(usize::try_from(index).ok()?).copied()
    }
}

/// Reads the atlas image: one byte of coverage per pixel.
fn read_image(path: &Path, size_px: UVec2) -> anyhow::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info()?;
    let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buffer)?;

    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        anyhow::bail!("the atlas image is not eight bits of grey");
    }

    let expected = usize::try_from(size_px.x * size_px.y).unwrap_or(0);
    buffer.truncate(expected);
    Ok(buffer)
}

/// Reads the descriptor blob: the plain bytes of every glyph.
fn read_descriptors(path: &Path) -> anyhow::Result<Vec<GlyphDesc>> {
    let bytes = std::fs::read(path)?;
    let size = std::mem::size_of::<GlyphDesc>();
    if bytes.len() % size != 0 {
        anyhow::bail!("the descriptor blob is not a whole number of descriptors");
    }

    let count = bytes.len() / size;
    let mut descriptors = Vec::with_capacity(count);
    for index in 0..count {
        let start = index * size;
        let slice = bytes.get(start..start + size).expect("the slice is there");
        // The bytes come from a file, so they are read one at a time and
        // without assuming they are lined up.
        descriptors.push(bytemuck::pod_read_unaligned::<GlyphDesc>(slice));
    }
    Ok(descriptors)
}

/// Writes an image of pixels as a PNG.
///
/// # Errors
///
/// Returns an error when the file cannot be written, or when the image
/// cannot be encoded.
pub fn write_png(path: &Path, image: &gf_cellgrid::RgbaImage) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(image.pixels())?;
    Ok(())
}
