//! Command line entry point for the project tooling.
//!
//! ```text
//! gf_cli layers    check the crate layer rules (architecture.md 4.3)
//! gf_cli id        the asset id of a path (architecture.md 11.1)
//! gf_cli package   assemble a release bundle
//! gf_cli help      show usage
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use gf_cli::layering;
use gf_cli::package::{PackageConfig, PackagePlatform, package_bundle};
use gf_cli::scaffold::{Scaffold, find_engine_root};

const USAGE: &str = "\
Usage: gf_cli <command>

Commands:
  layers    Check the crate layer rules (default)
  id        Print the asset id of each path given
  new       Scaffold a project: gf_cli new <name> [--engine <path>] [--out <dir>]
  package   Assemble a macOS .app/.zip or Windows .zip release bundle
  help      Show this message";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("layers") => check_layers(),
        Some("id") => print_ids(&args[1..]),
        Some("new") => run_new(&args[1..]),
        Some("package") => run_package(&args[1..]),
        Some("help" | "-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => anyhow::bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

fn check_layers() -> anyhow::Result<()> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .no_deps()
        .exec()
        .context("failed to run `cargo metadata`")?;

    let graph = layering::graph_from_metadata(&metadata);
    let violations = layering::check(&graph);

    if violations.is_empty() {
        println!(
            "layer rules: ok ({} workspace members, {} dependency edges)",
            graph.members.len(),
            graph.edges.len()
        );
        return Ok(());
    }

    eprintln!("layer rule violations ({}):", violations.len());
    for violation in &violations {
        eprintln!("  {violation}");
    }
    eprintln!("\nSee docs/architecture.md section 4.3. Adding an exception requires an ADR.");
    anyhow::bail!("{} layer rule violation(s)", violations.len())
}

/// Prints the asset id of each path: the uuid a data file may write
/// instead of the path, and the id the asset server gives the same file
/// (docs/architecture.md 11.1).
fn print_ids(args: &[String]) -> anyhow::Result<()> {
    if args.is_empty() {
        anyhow::bail!("usage: gf_cli id <path>...");
    }
    for path in args {
        println!("{}  {}", gf_core::ids::AssetId::from_path(path), path);
    }
    Ok(())
}

/// Scaffolds a project: `gf_cli new <name> [--engine <path>] [--out <dir>]`.
fn run_new(args: &[String]) -> anyhow::Result<()> {
    let mut name: Option<String> = None;
    let mut engine: Option<PathBuf> = None;
    let mut out = PathBuf::from(".");

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--engine" => {
                index += 1;
                engine = Some(PathBuf::from(
                    args.get(index).context("--engine requires a path")?,
                ));
            }
            "--out" => {
                index += 1;
                out = PathBuf::from(args.get(index).context("--out requires a directory")?);
            }
            flag if flag.starts_with("--") => anyhow::bail!("unknown flag `{flag}`"),
            other => {
                if name.is_some() {
                    anyhow::bail!("`gf_cli new` takes one name, not `{other}` as well");
                }
                name = Some(other.to_owned());
            }
        }
        index += 1;
    }

    let name = name.context("usage: gf_cli new <name> [--engine <path>] [--out <dir>]")?;
    let engine = match engine {
        Some(engine) => engine,
        None => find_engine_root()?,
    };
    let root = Scaffold::new(&name, &engine, &out).run()?;
    println!("project written to {}", root.display());
    println!("  cd {} && cargo run", root.display());
    Ok(())
}

fn run_package(args: &[String]) -> anyhow::Result<()> {
    let mut name = String::from("vertical_slice");
    let mut display_name = String::from("GlyphforgeSlice");
    let mut version = String::from("0.1.0");
    let mut bundle_id = String::from("dev.glyphforge.vertical_slice");
    let mut binary_path: Option<PathBuf> = None;
    let mut assets_pack: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from("dist");
    let mut platform = if cfg!(target_os = "windows") {
        PackagePlatform::Windows
    } else {
        PackagePlatform::MacOs
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => {
                i += 1;
                name.clone_from(args.get(i).context("--name requires a value")?);
            }
            "--display-name" => {
                i += 1;
                display_name.clone_from(args.get(i).context("--display-name requires a value")?);
            }
            "--version" => {
                i += 1;
                version.clone_from(args.get(i).context("--version requires a value")?);
            }
            "--bundle-id" => {
                i += 1;
                bundle_id.clone_from(args.get(i).context("--bundle-id requires a value")?);
            }
            "--bin" => {
                i += 1;
                binary_path = Some(PathBuf::from(args.get(i).context("--bin requires a path")?));
            }
            "--assets" => {
                i += 1;
                assets_pack = Some(PathBuf::from(
                    args.get(i).context("--assets requires a path")?,
                ));
            }
            "--out" => {
                i += 1;
                out_dir = PathBuf::from(args.get(i).context("--out requires a dir")?);
            }
            "--platform" => {
                i += 1;
                platform =
                    PackagePlatform::parse(args.get(i).context("--platform requires mac|win")?)?;
            }
            flag => anyhow::bail!("unknown flag `{flag}`"),
        }
        i += 1;
    }

    let binary_path = binary_path.context("--bin <executable> is required")?;
    let cfg = PackageConfig {
        name,
        display_name,
        version,
        bundle_id,
        binary_path,
        assets_pack,
        out_dir,
        platform,
    };
    let result = package_bundle(&cfg)?;
    println!("packaged bundle at {}", result.display());
    Ok(())
}
