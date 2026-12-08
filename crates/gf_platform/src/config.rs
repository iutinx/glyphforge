//! Window and platform configuration, and the command line that sets it.
//!
//! The flags follow docs/architecture.md 12.3. They are parsed by hand rather
//! than with an argument-parsing crate: there are only a handful, the binary
//! is the only consumer, and a game binary gains nothing from a parser's
//! dependency tree.

use std::time::Duration;

use crate::error::{PlatformError, Result};

/// Usage text for the command line.
pub const USAGE: &str = "\
Usage: <app> [options]

Options:
  --title <text>        Window title
  --width <pixels>      Window width in logical pixels
  --height <pixels>     Window height in logical pixels
  --fullscreen <mode>   windowed | borderless | exclusive
  --backend <name>      auto | metal | dx12 | vulkan
  --adapter <name>      Prefer an adapter whose name contains this text
  --exit-after <secs>   Quit automatically after this many seconds
  --minimise-after <secs>  Minimise the window after this many seconds
  --restore-after <secs>   Restore the window after this many seconds
  --resize-after <secs>    Resize the window after this many seconds
  --resize-to <WxH>        The size the window is resized to, in logical pixels
  -h, --help            Show this message";

/// Which GPU backend to ask for.
///
/// The platform layer does not know about GPUs; it only records the
/// preference so that `gf_gpu` can act on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendPreference {
    /// Let the driver choose.
    #[default]
    Auto,
    /// Prefer Metal (macOS).
    Metal,
    /// Prefer DX12 (Windows).
    Dx12,
    /// Prefer Vulkan.
    Vulkan,
}

impl BackendPreference {
    /// Parses a backend name, case-insensitively.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::InvalidConfig`] for an unknown name.
    pub fn parse(name: &str) -> Result<Self> {
        match name.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "metal" => Ok(Self::Metal),
            "dx12" => Ok(Self::Dx12),
            "vulkan" => Ok(Self::Vulkan),
            other => Err(PlatformError::InvalidConfig(format!(
                "unknown backend `{other}`; expected auto, metal, dx12 or vulkan"
            ))),
        }
    }

    /// Returns the name used on the command line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Metal => "metal",
            Self::Dx12 => "dx12",
            Self::Vulkan => "vulkan",
        }
    }
}

/// How the window is presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FullscreenMode {
    /// A normal window.
    #[default]
    Windowed,
    /// Borderless fullscreen: the window covers the display.
    ///
    /// The default for games, because it is robust across monitors and
    /// escapes (docs/architecture.md 14.2).
    Borderless,
    /// Exclusive fullscreen.
    Exclusive,
}

impl FullscreenMode {
    /// Parses a fullscreen mode name, case-insensitively.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::InvalidConfig`] for an unknown name.
    pub fn parse(name: &str) -> Result<Self> {
        match name.to_ascii_lowercase().as_str() {
            "windowed" => Ok(Self::Windowed),
            "borderless" => Ok(Self::Borderless),
            "exclusive" => Ok(Self::Exclusive),
            other => Err(PlatformError::InvalidConfig(format!(
                "unknown fullscreen mode `{other}`; expected windowed, borderless or exclusive"
            ))),
        }
    }
}

/// How the window, the platform and the user directories are set up.
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformConfig {
    /// Window title.
    pub title: String,
    /// Window width, in logical pixels.
    pub width: u32,
    /// Window height, in logical pixels.
    pub height: u32,
    /// How the window is presented.
    pub fullscreen: FullscreenMode,
    /// Preferred GPU backend.
    pub backend: BackendPreference,
    /// Preferred adapter, matched as a substring of the adapter name.
    pub adapter: Option<String>,
    /// Quit automatically after this long. Used by smoke runs.
    pub exit_after: Option<Duration>,
    /// Minimise the window after this long. Used by smoke runs, to exercise
    /// the path a minimised window takes through the engine.
    pub minimise_after: Option<Duration>,
    /// Restore the window after this long. Used by smoke runs, to exercise
    /// the path back from a minimised window.
    pub restore_after: Option<Duration>,
    /// Resize the window after this long. Used by smoke runs, to exercise
    /// the path a resized window takes through the engine.
    pub resize_after: Option<Duration>,
    /// The size the window is resized to, in logical pixels.
    pub resize_to: Option<(u32, u32)>,
    /// Application name, used to resolve user directories.
    pub app_name: String,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            title: "Glyphforge".to_string(),
            width: 1280,
            height: 720,
            fullscreen: FullscreenMode::Windowed,
            backend: BackendPreference::Auto,
            adapter: None,
            exit_after: None,
            minimise_after: None,
            restore_after: None,
            resize_after: None,
            resize_to: None,
            app_name: "Glyphforge".to_string(),
        }
    }
}

impl PlatformConfig {
    /// Parses configuration from command line arguments.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::InvalidConfig`] for an unknown option or a
    /// malformed value, and [`PlatformError::HelpRequested`] when `--help` is
    /// given.
    pub fn from_args<I: IntoIterator<Item = String>>(args: I) -> Result<Self> {
        let mut config = Self::default();
        let mut args = args.into_iter().peekable();

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--title" => config.title = value(&mut args, "--title")?,
                "--width" => config.width = number(&mut args, "--width")?,
                "--height" => config.height = number(&mut args, "--height")?,
                "--fullscreen" => {
                    config.fullscreen = FullscreenMode::parse(&value(&mut args, "--fullscreen")?)?;
                }
                "--backend" => {
                    config.backend = BackendPreference::parse(&value(&mut args, "--backend")?)?;
                }
                "--adapter" => config.adapter = Some(value(&mut args, "--adapter")?),
                "--exit-after" => {
                    let seconds: u32 = number(&mut args, "--exit-after")?;
                    config.exit_after = Some(Duration::from_secs(u64::from(seconds)));
                }
                "--minimise-after" => {
                    let seconds: u32 = number(&mut args, "--minimise-after")?;
                    config.minimise_after = Some(Duration::from_secs(u64::from(seconds)));
                }
                "--restore-after" => {
                    let seconds: u32 = number(&mut args, "--restore-after")?;
                    config.restore_after = Some(Duration::from_secs(u64::from(seconds)));
                }
                "--resize-after" => {
                    let seconds: u32 = number(&mut args, "--resize-after")?;
                    config.resize_after = Some(Duration::from_secs(u64::from(seconds)));
                }
                "--resize-to" => {
                    let raw = value(&mut args, "--resize-to")?;
                    config.resize_to = Some(size(&raw)?);
                }
                "-h" | "--help" => return Err(PlatformError::HelpRequested),
                other => {
                    return Err(PlatformError::InvalidConfig(format!(
                        "unknown option `{other}`\n\n{USAGE}"
                    )));
                }
            }
        }

        config.validate()?;
        Ok(config)
    }

    /// Checks the configuration for values that cannot work.
    ///
    /// # Errors
    ///
    /// Returns [`PlatformError::InvalidConfig`] if the window has no area.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(PlatformError::InvalidConfig(format!(
                "window size must be non-zero, got {}x{}",
                self.width, self.height
            )));
        }
        Ok(())
    }
}

fn value<I: Iterator<Item = String>>(
    args: &mut std::iter::Peekable<I>,
    name: &str,
) -> Result<String> {
    args.next()
        .ok_or_else(|| PlatformError::InvalidConfig(format!("{name} needs a value")))
}

/// Reads a size, such as "800x600".
fn size(raw: &str) -> Result<(u32, u32)> {
    let (width, height) = raw.split_once(['x', ',']).ok_or_else(|| {
        PlatformError::InvalidConfig(format!("--resize-to needs a size, got `{raw}`"))
    })?;
    let width = width.parse::<u32>().map_err(|_| {
        PlatformError::InvalidConfig(format!("--resize-to needs a size, got `{raw}`"))
    })?;
    let height = height.parse::<u32>().map_err(|_| {
        PlatformError::InvalidConfig(format!("--resize-to needs a size, got `{raw}`"))
    })?;
    if width == 0 || height == 0 {
        return Err(PlatformError::InvalidConfig(format!(
            "--resize-to needs a size that is not zero, got `{raw}`"
        )));
    }
    Ok((width, height))
}

fn number<I: Iterator<Item = String>>(
    args: &mut std::iter::Peekable<I>,
    name: &str,
) -> Result<u32> {
    let raw = value(args, name)?;
    raw.parse::<u32>()
        .map_err(|_| PlatformError::InvalidConfig(format!("{name} needs a number, got `{raw}`")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<PlatformConfig> {
        PlatformConfig::from_args(args.iter().map(ToString::to_string))
    }

    #[test]
    fn defaults_are_a_windowed_1280_by_720_window() {
        let config = PlatformConfig::default();
        assert_eq!(config.width, 1280);
        assert_eq!(config.height, 720);
        assert_eq!(config.fullscreen, FullscreenMode::Windowed);
        assert_eq!(config.backend, BackendPreference::Auto);
        assert!(config.adapter.is_none());
        assert!(config.exit_after.is_none());
        assert!(config.minimise_after.is_none());
        assert!(config.restore_after.is_none());
        assert!(config.resize_after.is_none());
        assert!(config.resize_to.is_none());
    }

    #[test]
    fn flags_are_parsed() {
        let config = parse(&[
            "--title",
            "Glyphforge Dev",
            "--width",
            "800",
            "--height",
            "600",
            "--fullscreen",
            "borderless",
            "--backend",
            "metal",
            "--adapter",
            "Apple M",
            "--exit-after",
            "3",
            "--minimise-after",
            "1",
            "--restore-after",
            "2",
            "--resize-after",
            "1",
            "--resize-to",
            "800x600",
        ])
        .expect("valid arguments");

        assert_eq!(config.title, "Glyphforge Dev");
        assert_eq!(config.width, 800);
        assert_eq!(config.height, 600);
        assert_eq!(config.fullscreen, FullscreenMode::Borderless);
        assert_eq!(config.backend, BackendPreference::Metal);
        assert_eq!(config.adapter.as_deref(), Some("Apple M"));
        assert_eq!(config.exit_after, Some(Duration::from_secs(3)));
        assert_eq!(config.minimise_after, Some(Duration::from_secs(1)));
        assert_eq!(config.restore_after, Some(Duration::from_secs(2)));
        assert_eq!(config.resize_after, Some(Duration::from_secs(1)));
        assert_eq!(config.resize_to, Some((800, 600)));
    }

    #[test]
    fn a_size_that_is_not_a_size_is_rejected() {
        let error = parse(&["--resize-to", "wide"]).expect_err("should fail");
        assert!(matches!(error, PlatformError::InvalidConfig(_)));
        let error = parse(&["--resize-to", "0x600"]).expect_err("should fail");
        assert!(matches!(error, PlatformError::InvalidConfig(_)));
    }

    #[test]
    fn backend_and_fullscreen_names_are_case_insensitive() {
        assert_eq!(
            parse(&["--backend", "DX12"]).expect("valid").backend,
            BackendPreference::Dx12
        );
        assert_eq!(
            parse(&["--fullscreen", "Exclusive"])
                .expect("valid")
                .fullscreen,
            FullscreenMode::Exclusive
        );
    }

    #[test]
    fn unknown_options_are_rejected() {
        let error = parse(&["--nonsense"]).expect_err("should fail");
        assert!(matches!(error, PlatformError::InvalidConfig(_)));
        assert!(error.to_string().contains("--nonsense"));
    }

    #[test]
    fn missing_values_are_rejected() {
        assert!(matches!(
            parse(&["--width"]).expect_err("should fail"),
            PlatformError::InvalidConfig(_)
        ));
    }

    #[test]
    fn malformed_numbers_are_rejected() {
        assert!(matches!(
            parse(&["--width", "wide"]).expect_err("should fail"),
            PlatformError::InvalidConfig(_)
        ));
    }

    #[test]
    fn a_zero_sized_window_is_rejected() {
        assert!(matches!(
            parse(&["--width", "0"]).expect_err("should fail"),
            PlatformError::InvalidConfig(_)
        ));
    }

    #[test]
    fn help_is_reported_separately() {
        assert!(matches!(
            parse(&["--help"]).expect_err("should fail"),
            PlatformError::HelpRequested
        ));
    }
}
