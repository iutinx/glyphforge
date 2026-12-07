//! Development playground. Every engine feature gets exercised here before
//! it is used by a real game.
//!
//! Milestone 1: opens a window through the platform layer and reports what
//! the platform tells it, so window creation, resizing, DPI changes and
//! input can be checked by hand.

use std::process::ExitCode;

use gf_core::logging;
use gf_platform::config::{PlatformConfig, USAGE};
use gf_platform::error::PlatformError;
use gf_platform::events::WindowEvent;
use gf_platform::fs::{PlatformFs, UserDirKind};
use gf_platform::platform::{Flow, Platform};

fn main() -> ExitCode {
    logging::init("info");

    let config = match PlatformConfig::from_args(std::env::args().skip(1)) {
        Ok(config) => config,
        Err(PlatformError::HelpRequested) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let platform = match Platform::new(config) {
        Ok(platform) => platform,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let result = platform.run(|event, context| {
        match event {
            WindowEvent::Resized { width, height } => {
                tracing::info!(width, height, "window resized");
            }
            WindowEvent::ScaleFactorChanged { scale_factor } => {
                tracing::info!(scale_factor, "display scale factor changed");
            }
            WindowEvent::Focused { focused } => {
                tracing::info!(focused, "focus changed");
            }
            WindowEvent::Minimized => tracing::info!("window minimised"),
            WindowEvent::Restored => tracing::info!("window restored"),
            WindowEvent::Occluded => tracing::info!("window occluded"),
            WindowEvent::CloseRequested => {
                tracing::info!("close requested");
                return Flow::Exit;
            }
            WindowEvent::RedrawRequested | WindowEvent::CursorMoved { .. } => {}
        }

        for input in context.take_input_events() {
            tracing::debug!(?input, "input");
        }

        Flow::Wait
    });

    if let Err(error) = result {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

/// Where the engine would keep its user data. Printed on request so the
/// platform's directory resolution can be checked by hand.
#[allow(dead_code)]
fn describe_user_dirs() {
    let platform_fs = gf_platform::fs::NativeFs::new("Glyphforge");
    for kind in [
        UserDirKind::Saves,
        UserDirKind::Config,
        UserDirKind::Logs,
        UserDirKind::Cache,
    ] {
        if let Some(path) = platform_fs.user_dir(kind) {
            println!("{kind:?}: {}", path.display());
        }
    }
}
