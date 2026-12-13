//! Asset compiler CLI: `validate`, `build`, `bake-fonts`, `clean` (docs/architecture.md 11.5).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context as _, Result, bail};
use gf_assetc::{BuildProfile, TargetPlatform, build_project, clean_project, validate_project};

const USAGE: &str = "\
Usage: gf_assetc <command> [options]

Commands:
  validate <project>                                       Validate all assets in <project>/assets
  build <project> --out <dir> [--platform mac|win] [--profile dev|release]
                                                           Validate and pack assets into <dir>/assets.gfpack
  bake-fonts <project>                                     Bake font atlases via gf_fontbake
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
