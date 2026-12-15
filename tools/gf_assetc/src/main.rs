//! Asset compiler CLI: `validate`, `build`, `bake-fonts`, `derive-maps`, `clean`
//! (docs/architecture.md 11.5, 11.8).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context as _, Result, bail};
use gf_assetc::derive::{derive_maps, read_height_map, write_derived};
use gf_assetc::{BuildProfile, TargetPlatform, build_project, clean_project, validate_project};

const USAGE: &str = "\
Usage: gf_assetc <command> [options]

Commands:
  validate <project>                                       Validate all assets in <project>/assets
  build <project> --out <dir> [--platform mac|win] [--profile dev|release]
                                                           Validate and pack assets into <dir>/assets.gfpack
  bake-fonts <project>                                     Bake font atlases via gf_fontbake
  derive-maps <height.png> --out <dir> [--name <n>] [--albedo <png>] [--material <png>] [--strength <f>] [--depth-scale <n>]
                                                           Derive the normal and the depth of a painted layer from a height map
  clean <project>                                          Remove <project>/build artifacts
  help                                                     Show this message";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("validate") => cmd_validate(&args[1..]),
        Some("build") => cmd_build(&args[1..]),
        Some("bake-fonts") => cmd_bake_fonts(&args[1..]),
        Some("derive-maps") => cmd_derive_maps(&args[1..]),
        Some("clean") => cmd_clean(&args[1..]),
        None | Some("help" | "-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

fn cmd_validate(args: &[String]) -> Result<()> {
    let project = args
        .first()
        .context("missing <project> path\n\nUsage: gf_assetc validate <project>")?;
    let report = validate_project(Path::new(project))?;
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    if !report.errors.is_empty() {
        for err in &report.errors {
            eprintln!("error: {err}");
        }
        bail!("{} validation error(s)", report.errors.len());
    }
    println!(
        "gf_assetc validate {}: ok ({} file(s) checked)",
        project, report.files_checked
    );
    Ok(())
}

fn cmd_build(args: &[String]) -> Result<()> {
    let project = args
        .first()
        .context("missing <project> path\n\nUsage: gf_assetc build <project> --out <dir>")?;
    let mut out_dir: Option<PathBuf> = None;
    let mut platform = TargetPlatform::host();
    let mut profile = BuildProfile::Release;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                let val = args.get(i).context("--out requires a directory")?;
                out_dir = Some(PathBuf::from(val));
            }
            "--platform" => {
                i += 1;
                let val = args.get(i).context("--platform requires mac|win")?;
                platform = TargetPlatform::parse(val)?;
            }
            "--profile" => {
                i += 1;
                let val = args.get(i).context("--profile requires dev|release")?;
                profile = BuildProfile::parse(val)?;
            }
            flag => bail!("unknown flag `{flag}`"),
        }
        i += 1;
    }

    let out_dir = out_dir.context("missing required --out <dir>")?;
    let shared_assets = Path::new("assets");
    let extra: Vec<&Path> = if shared_assets.is_dir() {
        vec![shared_assets]
    } else {
        Vec::new()
    };

    let rebuilt = build_project(Path::new(project), &out_dir, platform, profile, &extra)?;
    if rebuilt {
        println!(
            "gf_assetc build: wrote {}/assets.gfpack ({platform:?}, {profile:?})",
            out_dir.display()
        );
    } else {
        println!(
            "gf_assetc build: up to date ({}/assets.gfpack)",
            out_dir.display()
        );
    }
    Ok(())
}

/// Derives the maps of a painted layer from a height map
/// (docs/architecture.md 11.8): the normal and the depth of the layer,
/// and, when a colour map is named, the descriptor of the set.
fn cmd_derive_maps(args: &[String]) -> Result<()> {
    let mut height: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut albedo: Option<String> = None;
    let mut material: Option<String> = None;
    let mut strength = 1.0_f32;
    let mut depth_scale = 128_i32;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(
                    args.get(index).context("--out requires a directory")?,
                ));
            }
            "--name" => {
                index += 1;
                name = Some(args.get(index).context("--name requires a name")?.clone());
            }
            "--albedo" => {
                index += 1;
                albedo = Some(args.get(index).context("--albedo requires a file")?.clone());
            }
            "--material" => {
                index += 1;
                material = Some(
                    args.get(index)
                        .context("--material requires a file")?
                        .clone(),
                );
            }
            "--strength" => {
                index += 1;
                strength = args
                    .get(index)
                    .context("--strength requires a number")?
                    .parse()
                    .context("--strength requires a number")?;
            }
            "--depth-scale" => {
                index += 1;
                depth_scale = args
                    .get(index)
                    .context("--depth-scale requires a number")?
                    .parse()
                    .context("--depth-scale requires a number")?;
            }
            flag if flag.starts_with("--") => bail!("unknown flag `{flag}`"),
            other => {
                if height.is_some() {
                    bail!("`derive-maps` takes one height map, not `{other}` as well");
                }
                height = Some(PathBuf::from(other));
            }
        }
        index += 1;
    }

    let height = height.context("usage: gf_assetc derive-maps <height.png> --out <dir>")?;
    let out = out.context("missing required --out <dir>")?;
    let name = name.unwrap_or_else(|| {
        height
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("painted")
            .to_owned()
    });

    let (width, height_px, pixels) = read_height_map(&height)?;
    let derived = derive_maps(&pixels, width, height_px, strength);
    let files = write_derived(
        &derived,
        &out,
        &name,
        albedo.as_deref(),
        material.as_deref(),
        depth_scale,
    )?;
    println!(
        "gf_assetc derive-maps: wrote {} and {} ({}x{})",
        files.normal.display(),
        files.depth.display(),
        width,
        height_px
    );
    if let Some(set) = files.set {
        println!("gf_assetc derive-maps: wrote the set {}", set.display());
    }
    Ok(())
}

fn cmd_bake_fonts(args: &[String]) -> Result<()> {
    let project = args
        .first()
        .context("missing <project> path\n\nUsage: gf_assetc bake-fonts <project>")?;
    let project_path = Path::new(project);
    if !project_path.exists() {
        bail!(
            "project directory does not exist: {}",
            project_path.display()
        );
    }

    for cell in ["6x12", "10x20"] {
        let status = Command::new("cargo")
            .args(["run", "-p", "gf_fontbake", "--", "--cell", cell])
            .status()
            .with_context(|| format!("failed to invoke gf_fontbake for cell {cell}"))?;
        if !status.success() {
            bail!("gf_fontbake failed for cell {cell}");
        }
    }
    println!("gf_assetc bake-fonts: baked 6x12 and 10x20 atlases");
    Ok(())
}

fn cmd_clean(args: &[String]) -> Result<()> {
    let project = args
        .first()
        .context("missing <project> path\n\nUsage: gf_assetc clean <project>")?;
    clean_project(Path::new(project))?;
    println!("gf_assetc clean: removed {project}/build");
    Ok(())
}
