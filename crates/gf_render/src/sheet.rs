//! The sprite sheets: what the sprites of the world are drawn with.
//!
//! A sheet is one image and a grid of frames in it, the way the font
//! atlas is (docs/architecture.md 11.2). A sprite of the world names
//! its sheet, its frame and how big it is; the sheet says which pixels
//! the frame is and what material and normal the sprite has.
//!
//! The file is a versioned RON, so it is read through the asset layer,
//! watched like the other files are, and refused when its version is
//! one the engine does not know (docs/architecture.md 11.3). The image
//! beside it is a PNG of eight bits a channel, in RGB or RGBA.
//!
//! **All the sheets share one texture**, because the painter's order is
//! the only depth there is and every sprite has to be in one draw call:
//! a 2D array texture, one layer a sheet, in the order of the identities
//! of the assets. The texture is the size of the largest sheet, and a
//! smaller sheet sits in the corner of its layer.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use gf_assets::{AssetError, AssetId, AssetLoader, FileSource, Versioned, read_versioned};
use gf_core::glam::UVec2;
use serde::{Deserialize, Serialize};
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor, TextureViewDimension,
};

use crate::tileset::SurfaceNormal;

/// The version of the format of the sheet file.
pub const SHEET_FILE_VERSION: u32 = 1;

/// The format of the image of a sheet: eight bits a channel.
const IMAGE_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// A sheet as it is written to disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetFile {
    /// The version of the format.
    pub version: u32,
    /// The image file, next to this one.
    pub image: String,
    /// How big one frame is, in pixels.
    pub frame: UVec2,
    /// How many frames the sheet holds.
    pub frames: u32,
    /// Which material the sprites are, for the lighting and the glyphize.
    #[serde(default)]
    pub material: u16,
    /// The way the sprites face, in world space. A sprite stands up in
    /// the world and faces the camera, which is the negative forward.
    #[serde(default = "facing_camera")]
    pub normal: SurfaceNormal,
}

/// The normal of a sprite: it stands up and faces the camera.
fn facing_camera() -> SurfaceNormal {
    SurfaceNormal {
        x: 0.0,
        y: -1.0,
        z: 0.0,
    }
}

impl SheetFile {
    /// Where a frame is in the image, in pixels from the top left, from
    /// how many frames fit in a row.
    #[must_use]
    pub fn frame_at(&self, frame: u32, columns: u32) -> Option<UVec2> {
        if columns == 0 || frame >= self.frames {
            return None;
        }
        Some(UVec2::new(
            (frame % columns) * self.frame.x,
            (frame / columns) * self.frame.y,
        ))
    }
}

/// A sheet as the renderer holds it.
#[derive(Clone, Debug)]
pub struct SheetAsset {
    /// What the file says.
    pub file: SheetFile,
    /// How many frames fit in a row of the image. The file does not say
    /// it: it is the width of the image over the size of a frame, read
    /// out of the image at the load.
    pub columns: u32,
    /// How wide the image is, in pixels.
    pub width: u32,
    /// The image, RGBA8, row by row.
    pub image: Vec<u8>,
}

impl SheetAsset {
    /// The size of the image, in pixels.
    #[must_use]
    pub fn size(&self) -> UVec2 {
        UVec2::new(self.width, self.rows())
    }

    /// How many rows the image has.
    #[must_use]
    pub fn rows(&self) -> u32 {
        if self.width == 0 {
            return 0;
        }
        let pixels = u32::try_from(self.image.len() / 4).unwrap_or(u32::MAX);
        pixels / self.width
    }

    /// Where a frame is in the image, in pixels from the top left.
    #[must_use]
    pub fn frame_at(&self, frame: u32) -> Option<UVec2> {
        if self.columns == 0 || frame >= self.file.frames {
            return None;
        }
        Some(UVec2::new(
            (frame % self.columns) * self.file.frame.x,
            (frame / self.columns) * self.file.frame.y,
        ))
    }
}

impl Versioned for SheetFile {
    const VERSION: u32 = SHEET_FILE_VERSION;
}

/// The loader of a sheet.
#[derive(Clone, Copy, Debug, Default)]
pub struct SheetLoader;

impl AssetLoader for SheetLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: SheetFile = read_versioned(
            bytes,
            path,
            &[],
            files.is_strict(),
            &["image", "frame", "frames"],
        )?;
        let directory = path.parent().unwrap_or(path);
        let image_path = directory.join(&file.image);
        let bytes = files.read(&image_path)?;
        let (width, image) = read_image(&bytes, &image_path)?;
        if width == 0 {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "the image of the sheet is empty".to_owned(),
            });
        }
        if file.frame.x == 0 || file.frame.y == 0 {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "a frame of a sheet has no size".to_owned(),
            });
        }
        // The image has to hold every frame the file says.
        let pixels = u32::try_from(image.len() / 4).unwrap_or(u32::MAX);
        let rows = pixels / width;
        let held = (width / file.frame.x).saturating_mul(rows / file.frame.y);
        if file.frames > held {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: format!(
                    "the sheet says {} frames, and the image holds {held}",
                    file.frames
                ),
            });
        }
        let columns = width / file.frame.x;
        Ok(Box::new(SheetAsset {
            file,
            columns,
            width,
            image,
        }))
    }
}

/// Reads the image of a sheet: RGBA8, whatever the PNG holds.
fn read_image(bytes: &[u8], path: &Path) -> Result<(u32, Vec<u8>), AssetError> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| AssetError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    let width = info.width;
    let length = info.buffer_size();
    let bytes = &buffer[..length];

    let channels = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        (other, depth) => {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: format!(
                    "the image is {other:?} at {depth:?}; a sheet is RGB or RGBA, eight bits"
                ),
            });
        }
    };

    let mut image = Vec::with_capacity(length / channels * 4);
    for pixel in bytes.chunks_exact(channels) {
        image.extend_from_slice(&[
            pixel[0],
            pixel[1],
            pixel[2],
            if channels == 4 { pixel[3] } else { 255 },
        ]);
    }
    Ok((width, image))
}

/// The sheets the renderer knows, by the identity of their asset.
///
/// A sprite whose sheet is not here is not drawn, with one warning for
/// it, not one every frame.
#[derive(Debug, Default)]
pub struct Sheets {
    by_id: BTreeMap<AssetId, SheetAsset>,
    warned: BTreeSet<AssetId>,
}

impl Sheets {
    /// A store with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a sheet in the store.
    pub fn insert(&mut self, id: AssetId, sheet: SheetAsset) {
        self.by_id.insert(id, sheet);
    }

    /// The sheet of an identity.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&SheetAsset> {
        self.by_id.get(&id)
    }

    /// The sheets, in the order of their identities, which is the order
    /// of the layers of the texture.
    pub fn iter(&self) -> impl Iterator<Item = (AssetId, &SheetAsset)> {
        self.by_id.iter().map(|(id, sheet)| (*id, sheet))
    }

    /// Which layer of the texture a sheet is.
    #[must_use]
    pub fn layer(&self, id: AssetId) -> Option<u32> {
        self.iter()
            .position(|(known, _)| known == id)
            .map(|layer| u32::try_from(layer).unwrap_or(u32::MAX))
    }

    /// Says once that a sheet is missing.
    pub fn warn_missing(&mut self, id: AssetId) {
        if self.warned.insert(id) {
            tracing::warn!(?id, "the sheet of a sprite is not loaded; it is not drawn");
        }
    }

    /// How many sheets there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether there are no sheets.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// The sheets on the GPU: one 2D array texture, one layer a sheet.
pub struct SheetTexture {
    texture: Texture,
    view: TextureView,
    size: UVec2,
    layers: u32,
}

impl SheetTexture {
    /// Builds the texture of the sheets.
    ///
    /// The texture is the size of the largest sheet, and there is one
    /// layer for each sheet, in the order of their identities. A sheet
    /// that is smaller than the largest sits in the top left of its
    /// layer.
    #[must_use]
    pub fn new(device: &Device, queue: &Queue, sheets: &Sheets) -> Self {
        let size = sheets
            .iter()
            .map(|(_, sheet)| sheet.size())
            .fold(UVec2::ZERO, |one, other| {
                UVec2::new(one.x.max(other.x), one.y.max(other.y))
            });
        let layers = u32::try_from(sheets.len()).unwrap_or(u32::MAX);
        // The texture has at least one layer, even for an empty store:
        // a texture of no layers is not a texture.
        let layers = layers.max(1);
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("sprite sheets"),
            size: Extent3d {
                width: size.x.max(1),
                height: size.y.max(1),
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: IMAGE_FORMAT,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2Array),
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });

        let mut built = Self {
            texture,
            view,
            size,
            layers,
        };
        for (layer, (_, sheet)) in sheets.iter().enumerate() {
            built.upload(queue, layer, sheet);
        }
        built
    }

    /// Puts one sheet in its layer.
    ///
    /// The sheet is padded to the size of the texture, which is the size
    /// of the largest sheet: the frame of a sheet is named in the pixels
    /// of its own image, and the shader divides by the size of the
    /// texture, so a sheet that is smaller sits in the top left of its
    /// layer and the rest of the layer is nothing.
    fn upload(&mut self, queue: &Queue, layer: usize, sheet: &SheetAsset) {
        let size = sheet.size();
        if size.x == 0 || size.y == 0 || size.x > self.size.x || size.y > self.size.y {
            return;
        }
        let mut padded = vec![0_u8; usize::try_from(self.size.x * self.size.y * 4).unwrap_or(0)];
        for y in 0..size.y {
            let from = usize::try_from(y * size.x * 4).unwrap_or(0);
            let to = usize::try_from(y * self.size.x * 4).unwrap_or(0);
            let width = usize::try_from(size.x * 4).unwrap_or(0);
            let Some(source) = sheet.image.get(from..from + width) else {
                break;
            };
            let Some(target) = padded.get_mut(to..to + width) else {
                break;
            };
            target.copy_from_slice(source);
        }
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: u32::try_from(layer).unwrap_or(0),
                },
                aspect: TextureAspect::All,
            },
            &padded,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.size.x * 4),
                rows_per_image: Some(self.size.y),
            },
            Extent3d {
                width: self.size.x,
                height: self.size.y,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The view a pass binds.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// The size of a layer, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// How many layers the texture has.
    #[must_use]
    pub const fn layers(&self) -> u32 {
        self.layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;
    use std::io::Cursor;
    use std::path::PathBuf;

    /// A source of files in the memory, for the loader.
    struct Memory {
        files: BTreeMap<PathBuf, Vec<u8>>,
    }

    impl FileSource for Memory {
        fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
            self.files.get(path).cloned().ok_or_else(|| AssetError::Io {
                path: path.to_path_buf(),
                message: "nothing here".to_owned(),
            })
        }
    }

    /// Writes an image as a PNG of RGBA8.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(usize::try_from(width * height * 4).unwrap_or(0));
        for y in 0..height {
            for x in 0..width {
                let (x, y) = (u8::try_from(x).unwrap_or(0), u8::try_from(y).unwrap_or(0));
                pixels.extend_from_slice(&[x, y, 128, 255]);
            }
        }
        let mut image = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut image), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("the header is written");
            writer
                .write_image_data(&pixels)
                .expect("the image is written");
        }
        image
    }

    /// A sheet of two by two frames, read through the loader.
    fn loaded() -> SheetAsset {
        let text = "(version: 1, image: \"sprites.png\", frame: (8, 8), frames: 4, material: 3)";
        let files = Memory {
            files: BTreeMap::from([(PathBuf::from("sprites.png"), png(16, 16))]),
        };
        let loaded = SheetLoader
            .load(text.as_bytes(), Path::new("sprites.ron"), &files)
            .expect("the sheet is read");
        *loaded.downcast::<SheetAsset>().expect("a sheet")
    }

    #[test]
    fn the_frames_of_a_sheet_are_a_grid() {
        let sheet = loaded();
        assert_eq!(sheet.width, 16);
        assert_eq!(sheet.rows(), 16);
        assert_eq!(sheet.columns, 2);
        assert_eq!(sheet.frame_at(0), Some(UVec2::new(0, 0)));
        assert_eq!(sheet.frame_at(1), Some(UVec2::new(8, 0)));
        assert_eq!(sheet.frame_at(2), Some(UVec2::new(0, 8)));
        assert_eq!(sheet.frame_at(3), Some(UVec2::new(8, 8)));
        assert_eq!(sheet.frame_at(4), None, "there are four frames");
    }

    #[test]
    fn a_sheet_carries_its_version_material_and_normal() {
        let sheet = loaded();
        assert_eq!(sheet.file.version, SHEET_FILE_VERSION);
        assert_eq!(sheet.file.material, 3);
        // A sprite stands up and faces the camera.
        assert_eq!(sheet.file.normal, facing_camera());
    }

    #[test]
    fn a_sheet_of_a_version_the_engine_does_not_know_is_refused() {
        let text = "(version: 9, image: \"sprites.png\", frame: (8, 8), frames: 1)";
        let files = Memory {
            files: BTreeMap::from([(PathBuf::from("sprites.png"), png(16, 16))]),
        };
        let error = SheetLoader
            .load(text.as_bytes(), Path::new("sprites.ron"), &files)
            .expect_err("the version is not one the engine knows");
        assert!(matches!(error, AssetError::Version { .. }));
    }

    #[test]
    fn a_sheet_whose_image_holds_fewer_frames_than_it_says_is_refused() {
        let text = "(version: 1, image: \"sprites.png\", frame: (8, 8), frames: 9)";
        let files = Memory {
            files: BTreeMap::from([(PathBuf::from("sprites.png"), png(16, 16))]),
        };
        let error = SheetLoader
            .load(text.as_bytes(), Path::new("sprites.ron"), &files)
            .expect_err("the image holds four frames");
        assert!(matches!(error, AssetError::Parse { .. }));
    }

    #[test]
    fn the_fields_a_sheet_does_not_have_are_the_defaults() {
        let text = "(version: 1, image: \"sprites.png\", frame: (8, 8), frames: 1)";
        let files = Memory {
            files: BTreeMap::from([(PathBuf::from("sprites.png"), png(8, 8))]),
        };
        let loaded = SheetLoader
            .load(text.as_bytes(), Path::new("sprites.ron"), &files)
            .expect("the sheet is read");
        let sheet = loaded.downcast_ref::<SheetAsset>().expect("a sheet");
        assert_eq!(sheet.file.material, 0, "no material is said");
        assert_eq!(
            sheet.file.normal,
            facing_camera(),
            "a sprite faces the camera"
        );
    }

    #[test]
    fn the_layers_of_the_sheets_are_the_order_of_their_identities() {
        let mut sheets = Sheets::new();
        let one = gf_assets::AssetId::new();
        let two = gf_assets::AssetId::new();
        sheets.insert(one, loaded());
        sheets.insert(two, loaded());

        let order: Vec<_> = sheets.iter().map(|(id, _)| id).collect();
        let mut sorted = vec![one, two];
        sorted.sort();
        assert_eq!(order, sorted, "the order is the order of the identities");
        assert_eq!(sheets.layer(sorted[0]), Some(0));
        assert_eq!(sheets.layer(sorted[1]), Some(1));
        assert_eq!(sheets.layer(gf_assets::AssetId::new()), None);
    }

    #[test]
    fn a_missing_sheet_is_said_once() {
        let mut sheets = Sheets::new();
        let missing = gf_assets::AssetId::new();
        sheets.warn_missing(missing);
        sheets.warn_missing(missing);
        assert_eq!(sheets.len(), 0);
    }

    #[test]
    fn an_empty_store_is_empty() {
        let sheets = Sheets::new();
        assert!(sheets.is_empty());
        assert_eq!(sheets.len(), 0);
    }
}
