//! Writing the bake out, and reading it back.
//!
//! The three files of a bake are the image (PNG, one byte of coverage
//! per pixel), the atlas file (RON: the layout, the characters and where
//! they are) and the descriptor blob (the plain bytes the GPU uploads).

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use gf_cellgrid::GlyphDesc;
use gf_cellgrid::atlas::AtlasFile;
use gf_core::glam::UVec2;

use crate::bake::BakeError;

/// Writes the atlas image.
///
/// # Errors
///
/// Returns an error when the file cannot be written, or when the image
/// cannot be encoded.
pub fn write_image(path: &Path, size_px: UVec2, image: &[u8]) -> Result<(), BakeError> {
    let file = File::create(path).map_err(|source| BakeError::Write {
        path: path.to_path_buf(),
        source,
    })?;
    let width = size_px.x;
    let height = size_px.y;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);

    let mut writer = encoder.write_header().map_err(|source| BakeError::Image {
        path: path.to_path_buf(),
        source,
    })?;
    writer
        .write_image_data(image)
        .map_err(|source| BakeError::Image {
            path: path.to_path_buf(),
            source,
        })
}

/// Writes the atlas file.
///
/// # Errors
///
/// Returns an error when the file cannot be written, or when the atlas
/// cannot be written as RON.
pub fn write_atlas_file(path: &Path, file: &AtlasFile) -> Result<(), BakeError> {
    let config = ron::ser::PrettyConfig::new().new_line("\n");
    let text =
        ron::ser::to_string_pretty(file, config).map_err(|source| BakeError::Format { source })?;
    std::fs::write(path, text).map_err(|source| BakeError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes the descriptor blob.
///
/// The descriptors are plain bytes, and they are uploaded as they are
/// (docs/architecture.md 9.3), so the file is the bytes and nothing
/// else.
///
/// # Errors
///
/// Returns an error when the file cannot be written.
pub fn write_descriptors(path: &Path, descriptors: &[GlyphDesc]) -> Result<(), BakeError> {
    let bytes = bytemuck::cast_slice(descriptors);
    std::fs::write(path, bytes).map_err(|source| BakeError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Reads the atlas image.
///
/// # Errors
///
/// Returns an error when the file cannot be read, when it is not an
/// image, or when the image is not eight bits of grey.
pub fn read_image(path: &Path, size_px: UVec2) -> Result<Vec<u8>, BakeError> {
    let file = File::open(path).map_err(|source| BakeError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder.read_info().map_err(|source| BakeError::Decode {
        path: path.to_path_buf(),
        source,
    })?;

    let size = reader.output_buffer_size().unwrap_or(0);
    let mut buffer = vec![0_u8; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|source| BakeError::Decode {
            path: path.to_path_buf(),
            source,
        })?;

    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(BakeError::Unexpected {
            path: path.to_path_buf(),
            message: "the image is not eight bits of grey".to_owned(),
        });
    }

    buffer.truncate(usize::try_from(size_px.x * size_px.y).unwrap_or(0));
    Ok(buffer)
}

/// Reads the atlas file.
///
/// # Errors
///
/// Returns an error when the file cannot be read, or when it is not an
/// atlas file.
pub fn read_atlas_file(path: &Path) -> Result<AtlasFile, BakeError> {
    let text = std::fs::read_to_string(path).map_err(|source| BakeError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    ron::from_str(&text).map_err(|source| BakeError::Format {
        source: source.into(),
    })
}

/// Reads the descriptor blob.
///
/// # Errors
///
/// Returns an error when the file cannot be read, or when it is not a
/// whole number of descriptors.
pub fn read_descriptors(path: &Path) -> Result<Vec<GlyphDesc>, BakeError> {
    let bytes = std::fs::read(path).map_err(|source| BakeError::Read {
        path: path.to_path_buf(),
        source,
    })?;

    let size = std::mem::size_of::<GlyphDesc>();
    if bytes.len() % size != 0 {
        return Err(BakeError::Unexpected {
            path: path.to_path_buf(),
            message: "the blob is not a whole number of descriptors".to_owned(),
        });
    }

    let count = bytes.len() / size;
    let mut descriptors = Vec::with_capacity(count);
    for index in 0..count {
        let start = index * size;
        let slice = bytes
            .get(start..start + size)
            .ok_or_else(|| BakeError::Unexpected {
                path: path.to_path_buf(),
                message: "the blob ends in the middle of a descriptor".to_owned(),
            })?;
        // The bytes come from a file, so they are read one at a time and
        // without assuming they are lined up.
        let descriptor = bytemuck::pod_read_unaligned::<GlyphDesc>(slice);
        descriptors.push(descriptor);
    }
    Ok(descriptors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push("gf_fontbake_test");
        std::fs::create_dir_all(&path).expect("the directory is there");
        path
    }

    #[test]
    fn an_image_survives_the_round_trip() {
        let path = temp_dir().join("round_trip_image.png");
        let size = UVec2::new(3, 2);
        let image = vec![0, 1, 2, 3, 4, 255];
        write_image(&path, size, &image).expect("the image is written");
        let read = read_image(&path, size).expect("the image is read");
        assert_eq!(read, image);
    }

    #[test]
    fn an_atlas_file_survives_the_round_trip() {
        let path = temp_dir().join("round_trip_atlas.ron");
        let mut table = gf_cellgrid::GlyphTable::new().with_fallback('?');
        table.insert('a', gf_cellgrid::GlyphEntry { index: 1, cells: 1 });
        table.insert('\u{2554}', gf_cellgrid::GlyphEntry { index: 2, cells: 1 });

        let file = AtlasFile {
            version: gf_cellgrid::ATLAS_FILE_VERSION,
            cell_px: UVec2::new(6, 12),
            weight: "regular".to_owned(),
            atlas: gf_cellgrid::AtlasDesc::grid(UVec2::new(6, 12), UVec2::new(30, 48), 5),
            table,
            image: "atlas_regular.png".to_owned(),
            descriptors: "desc_regular.bin".to_owned(),
            fallback_glyphs: 3,
        };

        write_atlas_file(&path, &file).expect("the file is written");
        let read = read_atlas_file(&path).expect("the file is read");
        assert_eq!(read, file);
    }

    #[test]
    fn the_descriptors_survive_the_round_trip() {
        let path = temp_dir().join("round_trip_desc.bin");
        let descriptors = vec![
            GlyphDesc::new([1; 32], [3, -4]),
            GlyphDesc::new([2; 32], [0, 0]),
        ];
        write_descriptors(&path, &descriptors).expect("the blob is written");
        let read = read_descriptors(&path).expect("the blob is read");
        assert_eq!(read, descriptors);
    }

    #[test]
    fn the_image_reads_back_what_was_written() {
        let path = temp_dir().join("round_trip_image2.png");
        let size = UVec2::new(3, 2);
        let image = vec![0, 1, 2, 3, 4, 255];
        write_image(&path, size, &image).expect("the image is written");
        let read = read_image(&path, size).expect("the image is read");
        assert_eq!(read.len(), image.len(), "the same number of bytes");
        assert_eq!(read, image);
    }

    #[test]
    fn a_blob_that_is_not_a_whole_descriptor_is_refused() {
        let path = temp_dir().join("broken_desc.bin");
        std::fs::write(&path, vec![0_u8; 10]).expect("the file is written");
        let read = read_descriptors(&path);
        assert!(read.is_err(), "the blob is refused, not guessed at");
    }
}
