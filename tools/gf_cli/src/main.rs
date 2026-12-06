//! Command line entry point for the project tooling.
//!
//! ```text
//! gf_cli layers    check the crate layer rules (architecture.md 4.3)
//! gf_cli help      show usage
//! ```

use std::process::ExitCode;

use anyhow::Context as _;
use gf_cli::layering;

const USAGE: &str = "\
Usage: gf_cli <command>

Commands:
  layers    Check the crate layer rules (default)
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
