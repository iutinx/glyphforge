//! Deriving the maps of a painted layer from a height map.
//!
//! A painted layer needs four maps (docs/architecture.md 7.3): the colour,
//! the way the surface faces, the depth of a pixel and the material. The
//! colour and the material are painted or rendered; the normal and the
//! depth can be **derived** from a height map, which is what this module
//! does, and what `gf_assetc derive-maps` runs.
//!
//! The derivation is a pure function of the bytes of the map, so the same
//! height map gives the same normal and the same depth on every machine,
//! and the maps of a set can be rebuilt in the continuous integration
//! (docs/architecture.md 11.8).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

/// The version of the format of the descriptor this tool writes.
pub const DERIVED_SET_VERSION: u32 = 1;

/// The normal of a surface that faces the camera.
///
/// A painted layer stands up in the world and faces the way the camera
/// looks (docs/architecture.md 7.3): a surface of it is a wall, and a wall
/// faces the one who looks at it. The bumps of the height map lean this
/// way and that.
const FACING_THE_CAMERA: [f32; 3] = [0.0, -1.0, 0.0];

/// The maps derived from a height map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedMaps {
    /// The way the surface faces, RGBA8, encoded the way the G-buffer
    /// holds it (`n * 0.5 + 0.5`).
    pub normal: Vec<u8>,
    /// The depth of a pixel, one byte a pixel: the height of the map.
    pub depth: Vec<u8>,
    /// How many pixels the maps are, wide.
    pub width: u32,
    /// How many pixels the maps are, tall.
    pub height: u32,
}

/// Derives the normal and the depth of a painted layer from its height.
///
/// The height map is one byte a pixel, the height of the surface at that
/// pixel. The normal of a pixel is the way the height leans there: the
/// difference of the height to the right and to the left, and to the top
/// and to the bottom, over the strength of the derivation. The depth of a
/// pixel is the height itself, which the `depth_scale` of the layer turns
/// into a distance.
///
/// The picture is taken to face the camera, which is what a painted layer
/// is: the height leans the normal to the right or to the left, and up or
/// down the picture, and the middle of the normal is the way out of the
/// picture towards the one who looks at it.
#[must_use]
pub fn derive_maps(height: &[u8], width: u32, height_px: u32, strength: f32) -> DerivedMaps {
    let wide = usize::try_from(width).unwrap_or(0);
    let tall = usize::try_from(height_px).unwrap_or(0);
    let pixels = wide * tall;
    // The height of a pixel, of the map, as a share of the highest: the
    // pixel at the edge of the map has no neighbour beyond it, and the
    // height of the one it has is the height of the edge.
    let at = |x: usize, y: usize| -> f32 {
        let x = x.min(wide.saturating_sub(1));
        let y = y.min(tall.saturating_sub(1));
        f32::from(height.get(y * wide + x).copied().unwrap_or(0)) / f32::from(u8::MAX)
    };

    let mut normal = Vec::with_capacity(pixels * 4);
    let mut depth = Vec::with_capacity(pixels);
    for y in 0..tall {
        for x in 0..wide {
            let across = (at(x.saturating_add(1), y) - at(x.saturating_sub(1), y)) * 0.5 * strength;
            let down = (at(x, y.saturating_add(1)) - at(x, y.saturating_sub(1))) * 0.5 * strength;
            // The height leans the normal away from the way it rises: a
            // hill to the right of a pixel faces to the left. The picture
            // grows down, and the world grows up, so the leaning of the
            // picture is the leaning of the world the other way.
            let leaning = [-across, FACING_THE_CAMERA[1], down];
            let magnitude =
                (leaning[0] * leaning[0] + leaning[1] * leaning[1] + leaning[2] * leaning[2])
                    .sqrt()
                    .max(1.0e-6);
            for value in leaning {
                normal.push(encode(value / magnitude));
            }
            normal.push(u8::MAX);
            depth.push(height.get(y * wide + x).copied().unwrap_or(0));
        }
    }

    DerivedMaps {
        normal,
        depth,
        width,
        height: height_px,
    }
}

/// One channel of a normal, encoded the way the G-buffer holds it.
///
/// The value is a number of the world from minus one to one, and the byte
/// is the same number from zero to 255. The value is clamped to the range
/// of a byte before it is turned into one, so the cast loses nothing.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn encode(value: f32) -> u8 {
    ((value * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The descriptor of a texture set, written beside the maps it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DerivedSet {
    /// The version of the format.
    pub version: u32,
    /// The colour map.
    pub albedo: String,
    /// The normal map.
    pub normal: Option<String>,
    /// The depth map.
    pub depth: Option<String>,
    /// The material map.
    pub material: Option<String>,
    /// How much a unit of the depth map is, in sub-units of the world.
    ///
    /// The layer of a scene may say its own; this is the one the tool
    /// suggests, and the one a scene that does not say anything gets.
    pub depth_scale: i32,
}

impl Default for DerivedSet {
    fn default() -> Self {
        Self {
            version: DERIVED_SET_VERSION,
            albedo: String::new(),
            normal: None,
            depth: None,
            material: None,
            depth_scale: 128,
        }
    }
}

/// The files `derive-maps` writes in the directory of the set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedFiles {
    /// The normal map.
    pub normal: PathBuf,
    /// The depth map.
    pub depth: PathBuf,
    /// The descriptor of the set, when a colour map was given.
    pub set: Option<PathBuf>,
}

/// Writes the maps of a height map, and the descriptor of the set.
///
/// The maps are `<name>_normal.png` (RGB) and `<name>_depth.png` (gray),
/// and, when a colour map is given, `<name>.texture.ron` naming the colour
/// map, the normal and the depth.
///
/// # Errors
///
/// Returns an error when the maps cannot be written, or when the descriptor
/// cannot be written.
pub fn write_derived(
    derived: &DerivedMaps,
    directory: &Path,
    name: &str,
    albedo: Option<&str>,
    material: Option<&str>,
    depth_scale: i32,
) -> Result<DerivedFiles> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("cannot make {}", directory.display()))?;
    let normal = directory.join(format!("{name}_normal.png"));
    let depth = directory.join(format!("{name}_depth.png"));
    // The normal is four channels: the G-buffer holds it as RGBA, and a
    // map of three channels would be read as a colour.
    write_png(
        &normal,
        derived.width,
        derived.height,
        png::ColorType::Rgba,
        &derived.normal,
    )?;
    write_png(
        &depth,
        derived.width,
        derived.height,
        png::ColorType::Grayscale,
        &derived.depth,
    )?;

    let set = if let Some(albedo) = albedo {
        let file = directory.join(format!("{name}.texture.ron"));
        let descriptor = DerivedSet {
            version: DERIVED_SET_VERSION,
            albedo: albedo.to_owned(),
            normal: Some(format!("{name}_normal.png")),
            depth: Some(format!("{name}_depth.png")),
            material: material.map(str::to_owned),
            depth_scale,
        };
        let text = ron::ser::to_string_pretty(&descriptor, ron::ser::PrettyConfig::default())
            .context("cannot write the descriptor of the set")?;
        std::fs::write(&file, text).with_context(|| format!("cannot write {}", file.display()))?;
        Some(file)
    } else {
        None
    };

    Ok(DerivedFiles { normal, depth, set })
}

/// Writes a PNG of eight bits a channel.
///
/// # Errors
///
/// Returns an error when the file cannot be written, or when the encoder
/// refuses the image.
pub fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    color: png::ColorType,
    pixels: &[u8],
) -> Result<()> {
    let file =
        std::fs::File::create(path).with_context(|| format!("cannot write {}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .with_context(|| format!("cannot write the header of {}", path.display()))?;
    writer
        .write_image_data(pixels)
        .with_context(|| format!("cannot write the image of {}", path.display()))?;
    writer
        .finish()
        .with_context(|| format!("cannot finish the image of {}", path.display()))?;
    Ok(())
}

/// Reads a PNG as one byte a pixel: a gray map, or the red channel of an
/// RGB one (the Z pass of a renderer is gray, and an indexed map is the
/// one channel that says it).
///
/// # Errors
///
/// Returns an error when the file cannot be read, or when it is not a PNG
/// of eight bits a channel.
pub fn read_height_map(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("{} is not a PNG", path.display()))?;
    let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .with_context(|| format!("cannot read the image of {}", path.display()))?;
    if info.bit_depth != png::BitDepth::Eight {
        anyhow::bail!(
            "{} is of {:?} bits a channel; a height map is eight",
            path.display(),
            info.bit_depth
        );
    }
    let source = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => anyhow::bail!(
            "{} is indexed; a height map is gray, RGB or RGBA",
            path.display()
        ),
    };
    let length = info.buffer_size();
    let bytes = &buffer[..length];
    let mut out = Vec::with_capacity(bytes.len() / source);
    for pixel in bytes.chunks_exact(source) {
        out.push(pixel[0]);
    }
    Ok((info.width, info.height, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_height_map_is_a_flat_normal() {
        let derived = derive_maps(&[128; 4], 2, 2, 1.0);
        assert_eq!(derived.normal.len(), 4 * 4);
        for pixel in derived.normal.as_chunks::<4>().0 {
            // A surface that is flat faces the camera, and a surface that
            // faces the camera is a normal of nothing to the right, of
            // nothing up, and of the way out of the picture.
            assert_eq!(pixel[0], 128, "nothing to the right");
            assert_eq!(pixel[1], 0, "out of the picture");
            assert_eq!(pixel[2], 128, "nothing up");
            assert_eq!(pixel[3], 255);
        }
        assert_eq!(derived.depth, vec![128; 4]);
    }

    #[test]
    fn a_hill_leans_the_normal_away_from_it() {
        // A step up to the right: the pixel to the left of it faces to the
        // left, which is a normal of less than nothing to the right.
        let height = [0, 255, 0, 255];
        let derived = derive_maps(&height, 2, 2, 4.0);
        let left = &derived.normal[0..4];
        assert!(
            left[0] < 128,
            "the pixel of the low side leans away from the hill: {left:?}"
        );
    }

    #[test]
    fn the_strength_says_how_much_the_height_leans() {
        let height = [0, 255, 0, 255];
        let gentle = derive_maps(&height, 2, 2, 0.1);
        let steep = derive_maps(&height, 2, 2, 8.0);
        assert!(
            gentle.normal[0] > steep.normal[0],
            "a stronger derivation leans further: {} and {}",
            gentle.normal[0],
            steep.normal[0]
        );
    }

    #[test]
    fn the_maps_of_a_height_map_are_its_size() {
        let derived = derive_maps(&[0; 12], 3, 4, 1.0);
        assert_eq!(derived.width, 3);
        assert_eq!(derived.height, 4);
        assert_eq!(derived.normal.len(), 12 * 4);
        assert_eq!(derived.depth.len(), 12);
    }

    #[test]
    fn the_descriptor_round_trips() {
        let set = DerivedSet {
            version: DERIVED_SET_VERSION,
            albedo: "cliff_albedo.png".to_owned(),
            normal: Some("cliff_normal.png".to_owned()),
            depth: Some("cliff_depth.png".to_owned()),
            material: Some("cliff_material.png".to_owned()),
            depth_scale: 256,
        };
        let text = ron::ser::to_string(&set).expect("the descriptor is written");
        let read: DerivedSet = ron::de::from_str(&text).expect("the descriptor is read");
        assert_eq!(read, set);
    }

    #[test]
    fn the_files_are_written_where_they_are_said() {
        let directory = std::env::temp_dir().join(format!("gf_derive_{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        let derived = derive_maps(&[64, 128, 192, 255], 2, 2, 1.0);
        let files = write_derived(
            &derived,
            &directory,
            "demo",
            Some("demo_albedo.png"),
            Some("demo_material.png"),
            64,
        )
        .expect("the maps are written");
        assert!(files.normal.is_file());
        assert!(files.depth.is_file());
        let set = files.set.expect("the descriptor is written");
        assert!(set.is_file());
        let text = std::fs::read_to_string(&set).expect("the descriptor is read");
        assert!(text.contains("demo_albedo.png"));
        assert!(text.contains("demo_material.png"));
        assert!(text.contains("depth_scale: 64"));

        // The maps are PNGs of the size of the height map.
        let (width, height, pixels) = read_height_map(&files.depth).expect("the depth is read");
        assert_eq!((width, height), (2, 2));
        assert_eq!(pixels, vec![64, 128, 192, 255]);
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_height_map_of_another_depth_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("gf_derive_refused_{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("height.png");
        // A PNG of sixteen bits a channel: the tool reads eight.
        let file = std::fs::File::create(&path).expect("the file is made");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 2);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().expect("the header is written");
        writer
            .write_image_data(&[0_u8; 8])
            .expect("the image is written");
        writer.finish().expect("the image is finished");
        let error = read_height_map(&path).expect_err("the map is too deep");
        assert!(
            error.to_string().contains("a height map is eight"),
            "the refusal says what is wrong: {error}"
        );
        std::fs::remove_dir_all(&directory).ok();
    }
}
