//! The entry point of the game.

use std::process::ExitCode;

use anyhow::Result;
use fisch::plugin::{FischPlugin, project_file};
use gf_app::App;
use gf_core::logging;
use gf_platform::config::{PlatformConfig, USAGE};
use gf_platform::error::PlatformError;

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

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config = match PlatformConfig::from_args(args) {
        Ok(config) => config,
        Err(PlatformError::HelpRequested) => {
            println!("{USAGE}");
            return Ok(());
        }
        Err(error) => anyhow::bail!("{error}"),
    };

    // The name and the window of the project file, unless the command line
    // said otherwise (docs/architecture.md 12.4).
    if let Some(project) = project_file() {
        if config.title == PlatformConfig::default().title {
            config.title.clone_from(&project.name);
        }
        config.width = project.platform.window_width;
        config.height = project.platform.window_height;
        if project.platform.fullscreen {
            config.fullscreen = gf_platform::config::FullscreenMode::Borderless;
        }
    }

    let mut app = App::new();
    app.add_plugin(FischPlugin::new());
    app.run(config)
        .map_err(|error| anyhow::anyhow!("the app exited with an error: {error}"))?;
    Ok(())
}
