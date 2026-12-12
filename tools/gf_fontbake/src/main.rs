//! Command line entry point for the font baker.
//!
//! ```text
//! gf_fontbake [options]
//!
//! Options:
//!   --fonts <dir>      Where the fonts are (default: assets/fonts)
//!   --out <dir>        Where the bake is written (default: <fonts>/bake)
//!   --glyph-set <file> The glyph set file (default: <fonts>/glyph_sets/default.glyphset.ron)
//!   --cell <w>x<h>     A cell size to bake; may be given more than once
//!   --check            Check the files that are there instead of writing
//!   --help             Show this message
//! ```
//!
//! The bake is offline: the runtime loads what this writes
//! (docs/architecture.md 9.9).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use gf_core::glam::UVec2;
use gf_core::logging;
use tracing::{info, warn};

use gf_fontbake::bake::{FALLBACK_GLYPH, FontChain, bake};
use gf_fontbake::font::LoadedFont;
use gf_fontbake::manifest;
use gf_fontbake::output;

const USAGE: &str = "\
Usage: gf_fontbake [options]

Options:
  --fonts <dir>      Where the fonts are (default: assets/fonts)
  --out <dir>        Where the bake is written (default: <fonts>/bake)
  --glyph-set <file> The glyph set file (default: <fonts>/glyph_sets/default.glyphset.ron)
  --cell <w>x<h>     A cell size to bake; may be given more than once
  --check            Check the files that are there instead of writing them
  --help             Show this message";

/// The cell sizes the engine bakes: the world cells and the interface
/// cells, each in the two sizes of a screen (docs/architecture.md 8.7).
const CELL_SIZES: &[UVec2] = &[
    UVec2::new(6, 12),
    UVec2::new(12, 24),
    UVec2::new(10, 20),
    UVec2::new(20, 40),
];

/// The fonts of the engine, and the font behind them.
struct FontSpec {
    /// The name of the weight.
    weight: &'static str,
    /// The file the glyphs come from.
    primary: &'static str,
    /// The file for the characters the primary does not have.
    fallback: &'static str,
}

const FONT_SPECS: &[FontSpec] = &[
    FontSpec {
        weight: "regular",
        primary: "iosevka_term_regular.ttf",
        fallback: "unifont_18.0.02.otf",
    },
    FontSpec {
        weight: "bold",
        primary: "iosevka_term_bold.ttf",
        fallback: "unifont_18.0.02.otf",
    },
];

/// What the command line said.
struct Options {
    fonts: PathBuf,
    out: PathBuf,
    glyph_set: PathBuf,
    cells: Vec<UVec2>,
    check: bool,
}

fn main() -> ExitCode {
    logging::init("info");

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let Some(options) = parse(std::env::args().skip(1))? else {
        println!("{USAGE}");
        return Ok(());
    };

    let chains = load_fonts(&options.fonts)?;
    let glyph_set = manifest::load(&options.glyph_set)?;
    if let Some(fallback) = glyph_set.fallback()
        && fallback != FALLBACK_GLYPH
    {
        anyhow::bail!(
            "glyph set {} has fallback {fallback:?}, but the baker uses {FALLBACK_GLYPH:?}",
            options.glyph_set.display()
        );
    }

    for cell_px in &options.cells {
        for chain in &chains {
            let baked = bake(chain, *cell_px, glyph_set.characters());
            let directory = options.out.join(cell_name(*cell_px));
            let image_path = directory.join(&baked.file.image);
            let atlas_path = directory.join(format!("glyphs_{}.ron", chain.weight));
            let descriptor_path = directory.join(&baked.file.descriptors);

            info!(
                cell = %cell_name(*cell_px),
                weight = %chain.weight,
                glyphs = baked.file.atlas.glyph_count,
                fallback = baked.file.fallback_glyphs,
                size = %format!("{}x{}", baked.file.atlas.size_px.x, baked.file.atlas.size_px.y),
                "baked"
            );

            if options.check {
                check_image(&image_path, baked.file.atlas.size_px, &baked.image)?;
                let config = ron::ser::PrettyConfig::new().new_line("\n");
                let text = ron::ser::to_string_pretty(&baked.file, config)?;
                check_file(&atlas_path, text.as_bytes())?;
                check_file(
                    &descriptor_path,
                    bytemuck::cast_slice(baked.descriptors.as_slice()),
                )?;
            } else {
                std::fs::create_dir_all(&directory)
                    .with_context(|| format!("cannot make {}", directory.display()))?;
                output::write_image(&image_path, baked.file.atlas.size_px, &baked.image)?;
                output::write_atlas_file(&atlas_path, &baked.file)?;
                output::write_descriptors(&descriptor_path, &baked.descriptors)?;
            }
        }
    }

    Ok(())
}

/// Reads the fonts of every weight.
fn load_fonts(directory: &Path) -> anyhow::Result<Vec<FontChain>> {
    let mut chains = Vec::with_capacity(FONT_SPECS.len());
    for spec in FONT_SPECS {
        let primary = LoadedFont::load(spec.weight, &directory.join(spec.primary))
            .with_context(|| format!("cannot read the font {}", spec.primary))?;
        let fallback = LoadedFont::load("unifont", &directory.join(spec.fallback))
            .with_context(|| format!("cannot read the font {}", spec.fallback))?;
        chains.push(FontChain {
            weight: spec.weight.to_owned(),
            primary,
            fallback,
        });
    }
    Ok(chains)
}

/// Checks that the image holds what the bake would draw.
///
/// The image is compared by its pixels and not by its bytes, because the
/// bytes of a PNG are compressed and the compression is none of the
/// bake's business.
fn check_image(path: &Path, size_px: UVec2, expected: &[u8]) -> anyhow::Result<()> {
    let found = output::read_image(path, size_px)
        .with_context(|| format!("cannot read {}", path.display()))?;
    if found == expected {
        return Ok(());
    }
    warn!(path = %path.display(), "the image is not what the bake would draw");
    anyhow::bail!("{} is out of date", path.display());
}

/// Checks that a file holds what the bake would write.
fn check_file(path: &Path, expected: &[u8]) -> anyhow::Result<()> {
    let found = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    if found == expected {
        return Ok(());
    }
    warn!(path = %path.display(), "the file is not what the bake would write");
    anyhow::bail!("{} is out of date", path.display());
}

/// The name of a cell size, as a directory name.
fn cell_name(cell_px: UVec2) -> String {
    format!("{}x{}", cell_px.x, cell_px.y)
}

/// Reads the command line.
///
/// `None` means the usage was asked for.
fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Option<Options>> {
    let mut fonts: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut glyph_set: Option<PathBuf> = None;
    let mut cells: Vec<UVec2> = Vec::new();
    let mut check = false;

    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--check" => check = true,
            "--fonts" => {
                let value = args.next().context("--fonts needs a directory")?;
                fonts = Some(PathBuf::from(value));
            }
            "--out" => {
                let value = args.next().context("--out needs a directory")?;
                out = Some(PathBuf::from(value));
            }
            "--glyph-set" => {
                let value = args.next().context("--glyph-set needs a file")?;
                glyph_set = Some(PathBuf::from(value));
            }
            "--cell" => {
                let value = args.next().context("--cell needs a size")?;
                cells.push(parse_cell(&value)?);
            }
            other => anyhow::bail!("unknown option: {other}"),
        }
    }

    let fonts = fonts.unwrap_or_else(|| PathBuf::from("assets/fonts"));
    let out = out.unwrap_or_else(|| fonts.join("bake"));
    let glyph_set = glyph_set.unwrap_or_else(|| fonts.join(manifest::DEFAULT_GLYPH_SET));
    if cells.is_empty() {
        cells = CELL_SIZES.to_vec();
    }

    Ok(Some(Options {
        fonts,
        out,
        glyph_set,
        cells,
        check,
    }))
}

/// Reads a cell size, like `6x12`.
fn parse_cell(text: &str) -> anyhow::Result<UVec2> {
    let (width, height) = text
        .split_once(['x', 'X'])
        .with_context(|| format!("{text} is not a cell size, like 6x12"))?;
    let width: u32 = width
        .parse()
        .with_context(|| format!("{text} has no width"))?;
    let height: u32 = height
        .parse()
        .with_context(|| format!("{text} has no height"))?;
    if width == 0 || height == 0 {
        anyhow::bail!("a cell is not empty: {text}");
    }
    Ok(UVec2::new(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> anyhow::Result<Option<Options>> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn the_defaults_are_the_four_cell_sizes() {
        let options = parse_args(&[]).expect("the arguments are fine");
        let options = options.expect("there is no usage request");
        assert_eq!(options.cells.len(), 4);
        assert_eq!(options.fonts, PathBuf::from("assets/fonts"));
        assert_eq!(options.out, PathBuf::from("assets/fonts/bake"));
        assert_eq!(
            options.glyph_set,
            PathBuf::from("assets/fonts/glyph_sets/default.glyphset.ron")
        );
        assert!(!options.check);
    }

    #[test]
    fn a_custom_glyph_set_path_is_read() {
        let options = parse_args(&["--glyph-set", "custom.glyphset.ron"])
            .expect("the arguments are fine")
            .expect("there is no usage request");
        assert_eq!(options.glyph_set, PathBuf::from("custom.glyphset.ron"));
    }

    #[test]
    fn a_cell_size_is_read() {
        let options = parse_args(&["--cell", "8x16"])
            .expect("the arguments are fine")
            .expect("there is no usage request");
        assert_eq!(options.cells, vec![UVec2::new(8, 16)]);
    }

    #[test]
    fn the_usage_is_asked_for() {
        let options = parse_args(&["--help"]).expect("the arguments are fine");
        assert!(options.is_none());
    }

    #[test]
    fn an_unknown_option_is_refused() {
        assert!(parse_args(&["--nonsense"]).is_err());
    }

    #[test]
    fn a_cell_size_without_a_size_is_refused() {
        assert!(parse_args(&["--cell"]).is_err());
    }

    #[test]
    fn an_empty_cell_is_refused() {
        assert!(parse_args(&["--cell", "0x12"]).is_err());
    }

    #[test]
    fn the_cell_sizes_have_names() {
        assert_eq!(cell_name(UVec2::new(6, 12)), "6x12");
        assert_eq!(cell_name(UVec2::new(20, 40)), "20x40");
    }
}
