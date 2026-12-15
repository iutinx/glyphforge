//! The texture sets: the maps of a painted layer.
//!
//! A painted layer is a picture standing in the world whose every pixel
//! says what it is: the colour, the way the surface faces, how deep it is,
//! which material it is and how much of it glows (docs/architecture.md
//! 7.3). A texture set is the file that says where those maps are, and the
//! renderer holds the maps as five 2D array textures, one layer a texture
//! set, the way the sprite sheets are held (8.3).
//!
//! The file is a versioned RON beside the PNGs of the maps
//! (`docs/formats/texture_set.md`), so it is read through the asset layer,
//! watched like the other files are, and refused when its version is one
//! the engine does not know.
//!
//! A map the set does not have is a default: a surface that faces up, a
//! depth of nothing, the first material, and no glow. The scene pass then
//! draws a picture of the colour alone without a branch of its own, and a
//! set that is only a colour still works.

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

/// The version of the format of the texture set file.
pub const TEXTURE_SET_FILE_VERSION: u32 = 1;

/// The format of the map of the colour.
const ALBEDO_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
/// The format of the map of the normals.
const NORMAL_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
/// The format of the map of the depth.
const DEPTH_FORMAT: TextureFormat = TextureFormat::R32Float;
/// The format of the map of the materials.
const MATERIAL_FORMAT: TextureFormat = TextureFormat::R8Uint;
/// The format of the map of the glow.
const EMISSIVE_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
/// The format of the map of the shadows: a share of the light, of eight
/// bits, which the shader reads as a number of zero to one.
const SHADOW_FORMAT: TextureFormat = TextureFormat::R8Unorm;

/// A texture set as it is written to disk.
///
/// The maps are PNGs beside the file, and every map of them is the same
/// size: the size of the set is the size of the colour map, and a map of
/// another size is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureSetFile {
    /// The version of the format.
    pub version: u32,
    /// The colour map (sRGB), required.
    pub albedo: String,
    /// The normal map: the way the surface faces at every pixel.
    pub normal: Option<String>,
    /// The depth map: how much deeper than the plane of the layer a pixel
    /// is, as a share of the `depth_scale` of the layer.
    pub depth: Option<String>,
    /// The material map: which material a pixel is, as a number of eight
    /// bits. The materials of the game are in the order they are loaded
    /// (docs/architecture.md 9.4).
    pub material: Option<String>,
    /// The glow map: the light a pixel gives off.
    pub emissive: Option<String>,
    /// The baked shadow map: how much of the light reaches a pixel. A
    /// black pixel is in shadow, a white one is in the light.
    pub shadow: Option<String>,
    /// How much a unit of the depth map is, in sub-units of the world:
    /// the distance between the plane of the layer and a pixel of it that
    /// the depth map says is the deepest. The layer of a scene places the
    /// picture; the map says how deep it is.
    pub depth_scale: i32,
}

impl Default for TextureSetFile {
    /// A set of a colour alone, half a unit deep at the deepest.
    fn default() -> Self {
        Self {
            version: TEXTURE_SET_FILE_VERSION,
            albedo: String::new(),
            normal: None,
            depth: None,
            material: None,
            emissive: None,
            shadow: None,
            depth_scale: 128,
        }
    }
}

impl Versioned for TextureSetFile {
    const VERSION: u32 = TEXTURE_SET_FILE_VERSION;
}

/// The maps of a texture set, in the forms the scene pass reads.
///
/// Every map is there, of the size of the set: a map the set does not
/// have is filled with its default, so that the scene pass has one way to
/// draw a picture and the shader has no branch for a missing map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureSetMaps {
    /// The colour map, RGBA8.
    pub albedo: Vec<u8>,
    /// The normal map, RGBA8.
    pub normal: Vec<u8>,
    /// The depth map, one byte per pixel.
    pub depth: Vec<u8>,
    /// The material map, one byte per pixel.
    pub material: Vec<u8>,
    /// The glow map, RGBA8.
    pub emissive: Vec<u8>,
    /// The baked shadow map, one byte per pixel.
    pub shadow: Vec<u8>,
}

impl TextureSetMaps {
    /// The maps of a set that has nothing but a colour.
    ///
    /// The surface faces up, the depth is nothing, the material is the
    /// first one, and nothing glows.
    #[must_use]
    pub fn of_albedo(albedo: Vec<u8>, pixels: usize) -> Self {
        Self {
            albedo,
            normal: up_normal(pixels),
            depth: vec![0; pixels],
            material: vec![0; pixels],
            emissive: vec![0; pixels * 4],
            shadow: vec![255; pixels],
        }
    }
}

/// The normal of a surface that faces up, encoded the way the G-buffer
/// holds it (`n * 0.5 + 0.5`, docs/architecture.md 8.3).
fn up_normal(pixels: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels * 4);
    for _ in 0..pixels {
        out.extend_from_slice(&[128, 128, 255, 255]);
    }
    out
}

/// A texture set as the renderer holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureSetAsset {
    /// What the file says.
    pub file: TextureSetFile,
    /// How many pixels a map of the set is, wide and tall.
    pub size: UVec2,
    /// The maps.
    pub maps: TextureSetMaps,
}

impl TextureSetAsset {
    /// The number of pixels of a map of the set.
    #[must_use]
    pub fn pixels(&self) -> usize {
        usize::try_from(self.size.x * self.size.y).unwrap_or(0)
    }
}

/// The loader of a texture set.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextureSetLoader;

impl AssetLoader for TextureSetLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: TextureSetFile =
            read_versioned(bytes, path, &[], files.is_strict(), &["albedo"])?;
        if file.albedo.is_empty() {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "a texture set has no colour map".to_owned(),
            });
        }

        let directory = path.parent().unwrap_or(path);
        let albedo_path = directory.join(&file.albedo);
        let (width, height, albedo) =
            read_map(&files.read(&albedo_path)?, &albedo_path, Channels::Rgba)?;
        if width == 0 || height == 0 {
            return Err(AssetError::Parse {
                path: albedo_path,
                message: "the colour map of a texture set is empty".to_owned(),
            });
        }
        let size = UVec2::new(width, height);
        let pixels = usize::try_from(width * height).unwrap_or(0);
        let mut maps = TextureSetMaps::of_albedo(albedo, pixels);

        if let Some(name) = &file.normal {
            let map_path = directory.join(name);
            let (w, h, map) = read_map(&files.read(&map_path)?, &map_path, Channels::Rgba)?;
            check_size(&map_path, w, h, size)?;
            maps.normal = map;
        }
        if let Some(name) = &file.depth {
            let map_path = directory.join(name);
            let (w, h, map) = read_map(&files.read(&map_path)?, &map_path, Channels::Gray)?;
            check_size(&map_path, w, h, size)?;
            maps.depth = map;
        }
        if let Some(name) = &file.material {
            let map_path = directory.join(name);
            let (w, h, map) = read_map(&files.read(&map_path)?, &map_path, Channels::Gray)?;
            check_size(&map_path, w, h, size)?;
            maps.material = map;
        }
        if let Some(name) = &file.emissive {
            let map_path = directory.join(name);
            let (w, h, map) = read_map(&files.read(&map_path)?, &map_path, Channels::Rgba)?;
            check_size(&map_path, w, h, size)?;
            maps.emissive = map;
        }
        if let Some(name) = &file.shadow {
            let map_path = directory.join(name);
            let (w, h, map) = read_map(&files.read(&map_path)?, &map_path, Channels::Gray)?;
            check_size(&map_path, w, h, size)?;
            maps.shadow = map;
        }

        Ok(Box::new(TextureSetAsset { file, size, maps }))
    }
}

/// Refuses a map of another size than the colour map of the set.
fn check_size(path: &Path, width: u32, height: u32, size: UVec2) -> Result<(), AssetError> {
    if width != size.x || height != size.y {
        return Err(AssetError::Parse {
            path: path.to_path_buf(),
            message: format!(
                "the map is {width}x{height}, and the colour map of the set is {}x{}",
                size.x, size.y
            ),
        });
    }
    Ok(())
}

/// Which channels the pixels of a map are wanted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channels {
    /// Four bytes a pixel: a colour.
    Rgba,
    /// One byte a pixel: a value of eight bits.
    Gray,
}

/// Reads a PNG map of a texture set.
///
/// A colour map is RGB or RGBA of eight bits a channel, and a grayscale
/// image is taken as a colour too. A value map is grayscale, and an RGB
/// image is taken by its red channel: the Z pass of a renderer is gray,
/// and an indexed map is the one channel that says it.
///
/// # Errors
///
/// Returns an error when the image is not a PNG of eight bits a channel,
/// or when it cannot be decoded.
fn read_map(
    bytes: &[u8],
    path: &Path,
    channels: Channels,
) -> Result<(u32, u32, Vec<u8>), AssetError> {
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
    if info.bit_depth != png::BitDepth::Eight {
        return Err(AssetError::Parse {
            path: path.to_path_buf(),
            message: format!(
                "the map is of {:?} bits a channel; a map is eight",
                info.bit_depth
            ),
        });
    }

    let width = info.width;
    let height = info.height;
    let length = info.buffer_size();
    let bytes = &buffer[..length];
    let source = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "the map is indexed; a map is gray, RGB or RGBA".to_owned(),
            });
        }
    };

    let out = match channels {
        Channels::Gray => {
            let mut out = Vec::with_capacity(bytes.len() / source);
            for pixel in bytes.chunks_exact(source) {
                out.push(pixel[0]);
            }
            out
        }
        Channels::Rgba => {
            let mut out = Vec::with_capacity(bytes.len() / source * 4);
            for pixel in bytes.chunks_exact(source) {
                match source {
                    1 | 2 => out.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
                    3 => out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
                    _ => out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], pixel[3]]),
                }
            }
            out
        }
    };
    Ok((width, height, out))
}

/// The texture sets the renderer knows, by the identity of their asset.
///
/// A painted layer whose texture set is not here is not drawn, with one
/// warning for it, not one every frame.
#[derive(Debug, Default)]
pub struct TextureSets {
    by_id: BTreeMap<AssetId, TextureSetAsset>,
    warned: BTreeSet<AssetId>,
}

impl TextureSets {
    /// A store with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a texture set in the store.
    pub fn insert(&mut self, id: AssetId, set: TextureSetAsset) {
        self.by_id.insert(id, set);
    }

    /// The texture set of an identity.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&TextureSetAsset> {
        self.by_id.get(&id)
    }

    /// The texture sets, in the order of their identities, which is the
    /// order of the layers of the textures.
    pub fn iter(&self) -> impl Iterator<Item = (AssetId, &TextureSetAsset)> {
        self.by_id.iter().map(|(id, set)| (*id, set))
    }

    /// Which layer of the textures a texture set is.
    #[must_use]
    pub fn layer(&self, id: AssetId) -> Option<u32> {
        self.iter()
            .position(|(known, _)| known == id)
            .map(|layer| u32::try_from(layer).unwrap_or(u32::MAX))
    }

    /// Says once that a texture set is missing.
    pub fn warn_missing(&mut self, id: AssetId) {
        if self.warned.insert(id) {
            tracing::warn!(
                ?id,
                "the texture set of a painted layer is not loaded; it is not drawn"
            );
        }
    }

    /// How many texture sets there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether there are no texture sets.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// One array texture: the map of every texture set, a layer each.
struct ArrayLayer {
    texture: Texture,
    view: TextureView,
}

impl ArrayLayer {
    /// Makes an array texture of the size and the format, and the layers.
    fn new(
        device: &Device,
        label: &'static str,
        size: UVec2,
        layers: u32,
        format: TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: size.x.max(1),
                height: size.y.max(1),
                depth_or_array_layers: layers.max(1),
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2Array),
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self { texture, view }
    }

    /// The view a pass binds.
    #[must_use]
    const fn view(&self) -> &TextureView {
        &self.view
    }
}

/// The maps of the texture sets on the GPU: five 2D array textures, one
/// layer a texture set.
pub struct TextureSetTexture {
    albedo: ArrayLayer,
    normal: ArrayLayer,
    depth: ArrayLayer,
    material: ArrayLayer,
    emissive: ArrayLayer,
    shadow: ArrayLayer,
    size: UVec2,
    layers: u32,
}

impl TextureSetTexture {
    /// Builds the textures of the sets.
    ///
    /// Every texture is the size of the largest set, and there is one
    /// layer for each set, in the order of their identities. A set that is
    /// smaller than the largest sits in the top left of its layer.
    #[must_use]
    pub fn new(device: &Device, queue: &Queue, sets: &TextureSets) -> Self {
        let size = sets
            .iter()
            .map(|(_, set)| set.size)
            .fold(UVec2::ZERO, |one, other| {
                UVec2::new(one.x.max(other.x), one.y.max(other.y))
            });
        let layers = u32::try_from(sets.len()).unwrap_or(u32::MAX).max(1);
        let built = Self {
            albedo: ArrayLayer::new(device, "texture set albedo", size, layers, ALBEDO_FORMAT),
            normal: ArrayLayer::new(device, "texture set normal", size, layers, NORMAL_FORMAT),
            depth: ArrayLayer::new(device, "texture set depth", size, layers, DEPTH_FORMAT),
            material: ArrayLayer::new(
                device,
                "texture set material",
                size,
                layers,
                MATERIAL_FORMAT,
            ),
            emissive: ArrayLayer::new(
                device,
                "texture set emissive",
                size,
                layers,
                EMISSIVE_FORMAT,
            ),
            shadow: ArrayLayer::new(device, "texture set shadow", size, layers, SHADOW_FORMAT),
            size,
            layers,
        };
        for (layer, (_, set)) in sets.iter().enumerate() {
            built.upload(queue, layer, set);
        }
        built
    }

    /// Puts the maps of one set in its layer.
    fn upload(&self, queue: &Queue, layer: usize, set: &TextureSetAsset) {
        let size = set.size;
        if size.x == 0 || size.y == 0 || size.x > self.size.x || size.y > self.size.y {
            return;
        }
        let layer_index = u32::try_from(layer).unwrap_or(0);
        let pixels = set.pixels();
        if set.maps.albedo.len() < pixels * 4 {
            return;
        }
        self.write(queue, &self.albedo, layer_index, &set.maps.albedo, size, 4);
        self.write(queue, &self.normal, layer_index, &set.maps.normal, size, 4);
        self.write(
            queue,
            &self.emissive,
            layer_index,
            &set.maps.emissive,
            size,
            4,
        );
        self.write(
            queue,
            &self.material,
            layer_index,
            &set.maps.material,
            size,
            1,
        );
        self.write(queue, &self.shadow, layer_index, &set.maps.shadow, size, 1);

        // The depth is a float a pixel, and the map of the file is one
        // byte a pixel: the byte is the share of the depth scale of the
        // layer that the pixel is deeper than its plane.
        let mut floats = Vec::with_capacity(pixels);
        for value in set.maps.depth.iter().take(pixels) {
            floats.push(f32::from(*value) / 255.0);
        }
        self.write_f32(queue, layer_index, &floats, size);
    }

    /// Puts a map of bytes in its layer, padded to the size of the
    /// textures.
    fn write(
        &self,
        queue: &Queue,
        layer: &ArrayLayer,
        index: u32,
        map: &[u8],
        size: UVec2,
        bytes_per_pixel: u32,
    ) {
        let row = usize::try_from(size.x * bytes_per_pixel).unwrap_or(0);
        let full_row = usize::try_from(self.size.x * bytes_per_pixel).unwrap_or(0);
        let mut padded = vec![0_u8; full_row * usize::try_from(self.size.y).unwrap_or(0)];
        for y in 0..size.y {
            let from = usize::try_from(y).unwrap_or(0) * row;
            let to = usize::try_from(y).unwrap_or(0) * full_row;
            let Some(source) = map.get(from..from + row) else {
                break;
            };
            let Some(target) = padded.get_mut(to..to + row) else {
                break;
            };
            target.copy_from_slice(source);
        }
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &layer.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: index,
                },
                aspect: TextureAspect::All,
            },
            &padded,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::try_from(full_row).unwrap_or(u32::MAX)),
                rows_per_image: Some(self.size.y),
            },
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Puts a map of floats in its layer, padded to the size of the
    /// textures.
    fn write_f32(&self, queue: &Queue, index: u32, map: &[f32], size: UVec2) {
        let width = usize::try_from(size.x).unwrap_or(0);
        let full_width = usize::try_from(self.size.x).unwrap_or(0);
        let full_row = full_width * 4;
        let mut padded = vec![0_u8; full_row * usize::try_from(self.size.y).unwrap_or(0)];
        for y in 0..size.y {
            let row = usize::try_from(y).unwrap_or(0);
            let from = row * width;
            let to = row * full_row;
            let Some(source) = map.get(from..from + width) else {
                break;
            };
            let bytes = bytemuck::cast_slice::<f32, u8>(source);
            let Some(target) = padded.get_mut(to..to + bytes.len()) else {
                break;
            };
            target.copy_from_slice(bytes);
        }
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.depth.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: index,
                },
                aspect: TextureAspect::All,
            },
            &padded,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::try_from(full_row).unwrap_or(u32::MAX)),
                rows_per_image: Some(self.size.y),
            },
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The view of the map of the colours.
    #[must_use]
    pub const fn albedo_view(&self) -> &TextureView {
        self.albedo.view()
    }

    /// The view of the map of the normals.
    #[must_use]
    pub const fn normal_view(&self) -> &TextureView {
        self.normal.view()
    }

    /// The view of the map of the depths.
    #[must_use]
    pub const fn depth_view(&self) -> &TextureView {
        self.depth.view()
    }

    /// The view of the map of the materials.
    #[must_use]
    pub const fn material_view(&self) -> &TextureView {
        self.material.view()
    }

    /// The view of the map of the glow.
    #[must_use]
    pub const fn emissive_view(&self) -> &TextureView {
        self.emissive.view()
    }

    /// The view of the map of the shadows: how much of the light reaches a
    /// pixel of the picture.
    #[must_use]
    pub const fn shadow_view(&self) -> &TextureView {
        self.shadow.view()
    }

    /// The size of a layer, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// How many layers the textures have.
    #[must_use]
    pub const fn layers(&self) -> u32 {
        self.layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A PNG of the given colour type, of one byte a channel.
    fn png(width: u32, height: u32, color: png::ColorType, pixel: &[u8]) -> Vec<u8> {
        let channels = match color {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba | png::ColorType::Indexed => 4,
        };
        let mut pixels = Vec::new();
        for _ in 0..width * height {
            pixels.extend_from_slice(&pixel[..channels]);
        }
        let mut image = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut image), width, height);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("the header is written");
            writer
                .write_image_data(&pixels)
                .expect("the image is written");
        }
        image
    }

    /// The file of a set that has a colour and nothing else.
    fn file(albedo: &str) -> Vec<u8> {
        format!("(version: 1, albedo: \"{albedo}\")").into_bytes()
    }

    fn loader() -> TextureSetLoader {
        TextureSetLoader
    }

    #[test]
    fn a_set_of_a_colour_alone_reads() {
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("painted/colour.png"),
            png(2, 1, png::ColorType::Rgb, &[200, 100, 50]),
        );
        let source = Memory { files };
        let value = loader()
            .load(
                &file("colour.png"),
                Path::new("painted/colour.ron"),
                &source,
            )
            .expect("the set is read");
        let set = value
            .downcast_ref::<TextureSetAsset>()
            .expect("a texture set");
        assert_eq!(set.size, UVec2::new(2, 1));
        assert_eq!(set.maps.albedo.len(), 2 * 4);
        // The maps the file does not say are the defaults.
        assert_eq!(&set.maps.normal[..4], &[128, 128, 255, 255]);
        assert_eq!(set.maps.depth, vec![0, 0]);
        assert_eq!(set.maps.material, vec![0, 0]);
        assert_eq!(set.maps.emissive.len(), 2 * 4);
    }

    #[test]
    fn the_maps_of_a_set_are_read_in_the_form_the_pass_reads_them() {
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("painted/colour.png"),
            png(2, 1, png::ColorType::Rgb, &[10, 20, 30]),
        );
        files.insert(
            PathBuf::from("painted/depth.png"),
            png(2, 1, png::ColorType::Grayscale, &[51]),
        );
        files.insert(
            PathBuf::from("painted/material.png"),
            png(2, 1, png::ColorType::Rgb, &[2, 0, 0]),
        );
        let source = Memory { files };
        let text = b"(version: 1, albedo: \"colour.png\", depth: Some(\"depth.png\"), material: Some(\"material.png\"))";
        let value = loader()
            .load(text, Path::new("painted/set.ron"), &source)
            .expect("the set is read");
        let set = value
            .downcast_ref::<TextureSetAsset>()
            .expect("a texture set");
        assert_eq!(set.maps.depth, vec![51, 51]);
        // An RGB map of a value is the one channel that says it.
        assert_eq!(set.maps.material, vec![2, 2]);
    }

    #[test]
    fn a_map_of_another_size_is_refused() {
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("painted/colour.png"),
            png(2, 2, png::ColorType::Rgb, &[1, 2, 3]),
        );
        files.insert(
            PathBuf::from("painted/normal.png"),
            png(1, 2, png::ColorType::Rgb, &[1, 2, 3]),
        );
        let source = Memory { files };
        let text = b"(version: 1, albedo: \"colour.png\", normal: Some(\"normal.png\"))";
        let error = loader()
            .load(text, Path::new("painted/set.ron"), &source)
            .expect_err("the map is of another size");
        assert!(error.to_string().contains("the map is 1x2"));
    }

    #[test]
    fn a_set_without_a_colour_map_is_refused() {
        let source = Memory {
            files: BTreeMap::new(),
        };
        let error = loader()
            .load(
                b"(version: 1, name: \"nothing\")",
                Path::new("painted/set.ron"),
                &source,
            )
            .expect_err("the file is not a texture set");
        assert!(error.to_string().contains("not of this kind"));
    }

    #[test]
    fn the_layers_of_the_sets_are_their_order() {
        let mut sets = TextureSets::new();
        let one = AssetId::from_path("painted/one.ron");
        let two = AssetId::from_path("painted/two.ron");
        let set = TextureSetAsset {
            file: TextureSetFile::default(),
            size: UVec2::new(1, 1),
            maps: TextureSetMaps::of_albedo(vec![0, 0, 0, 255], 1),
        };
        sets.insert(two, set.clone());
        sets.insert(one, set);
        assert_eq!(sets.layer(one), Some(0));
        assert_eq!(sets.layer(two), Some(1));
        assert_eq!(sets.len(), 2);
    }
}
