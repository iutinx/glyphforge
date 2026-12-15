//! Release packaging helper for macOS `.app`/`.zip`/`.dmg` and Windows `.zip`
//! (Spike S7, `docs/architecture.md` 14.3–14.6).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// Target OS for packaging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackagePlatform {
    /// macOS `.app` bundle + `.zip` (and `.dmg` when `hdiutil` is available).
    MacOs,
    /// Windows portable `.zip`.
    Windows,
}

impl PackagePlatform {
    /// Parses `mac` / `macos` or `win` / `windows`.
    ///
    /// # Errors
    ///
    /// Returns an error for unknown platform strings.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "mac" | "macos" => Ok(Self::MacOs),
            "win" | "windows" => Ok(Self::Windows),
            other => bail!("unknown package platform `{other}` (expected `mac` or `win`)"),
        }
    }
}

/// Configuration for assembling a distributable game bundle.
#[derive(Clone, Debug)]
pub struct PackageConfig {
    /// Lowercase crate/binary name (e.g. `vertical_slice`).
    pub name: String,
    /// Display title (e.g. `Glyphforge`).
    pub display_name: String,
    /// Bundle version (e.g. `0.1.0`).
    pub version: String,
    /// Reverse-DNS bundle identifier for macOS `Info.plist`.
    pub bundle_id: String,
    /// Path to the compiled executable.
    pub binary_path: PathBuf,
    /// Optional path to `assets.gfpack` to include in bundle resources.
    pub assets_pack: Option<PathBuf>,
    /// Output directory where the bundle and archive are written.
    pub out_dir: PathBuf,
    /// Target platform.
    pub platform: PackagePlatform,
}

/// Generates a minimal `Info.plist` for a macOS `.app` bundle.
#[must_use]
pub fn render_info_plist(cfg: &PackageConfig) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>{exec}</string>
    <key>CFBundleIdentifier</key>
    <string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{display_name}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
"#,
        exec = cfg.name,
        bundle_id = cfg.bundle_id,
        display_name = cfg.display_name,
        version = cfg.version,
    )
}

/// Assembles the bundle for `cfg` and returns the path to the primary bundle/directory.
///
/// # Errors
///
/// Returns an error if copying files, writing `Info.plist`, or running platform
/// bundling tools fails.
pub fn package_bundle(cfg: &PackageConfig) -> Result<PathBuf> {
    if !cfg.binary_path.is_file() {
        bail!("binary not found: {}", cfg.binary_path.display());
    }
    fs::create_dir_all(&cfg.out_dir)
        .with_context(|| format!("failed to create {}", cfg.out_dir.display()))?;

    match cfg.platform {
        PackagePlatform::MacOs => package_macos(cfg),
        PackagePlatform::Windows => package_windows(cfg),
    }
}

fn package_macos(cfg: &PackageConfig) -> Result<PathBuf> {
    let app_dir = cfg.out_dir.join(format!("{}.app", cfg.display_name));
    let contents = app_dir.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");

    if app_dir.exists() {
        fs::remove_dir_all(&app_dir)?;
    }
    fs::create_dir_all(&macos)?;
    fs::create_dir_all(&resources)?;

    let dest_bin = macos.join(&cfg.name);
    fs::copy(&cfg.binary_path, &dest_bin).with_context(|| {
        format!(
            "failed to copy {} -> {}",
            cfg.binary_path.display(),
            dest_bin.display()
        )
    })?;

    if let Some(pack) = &cfg.assets_pack
        && pack.is_file()
    {
        fs::copy(pack, resources.join("assets.gfpack"))?;
    }

    fs::write(contents.join("Info.plist"), render_info_plist(cfg))?;

    if cfg!(target_os = "macos") {
        let sign_identity =
            std::env::var("APPLE_SIGN_IDENTITY").unwrap_or_else(|_| "-".to_string());
        let mut cmd = Command::new("codesign");
        cmd.args(["--force", "--deep", "--sign", &sign_identity]);
        if sign_identity != "-" {
            cmd.args(["--options", "runtime"]);
        }
        cmd.arg(&app_dir);
        let status = cmd.status().context("failed to invoke codesign")?;
        if !status.success() {
            bail!("codesign failed for {}", app_dir.display());
        }

        let zip_path = cfg.out_dir.join(format!("{}-macos.zip", cfg.name));
        let zip = |zip_path: &PathBuf| -> Result<()> {
            let status = Command::new("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(&app_dir)
                .arg(zip_path)
                .status()
                .context("failed to invoke ditto")?;
            if !status.success() {
                bail!("ditto failed to create {}", zip_path.display());
            }
            Ok(())
        };
        zip(&zip_path)?;

        // Notarization (14.3) runs when a real identity signed the bundle
        // and the submitter's credentials are in the environment. Without
        // credentials the signed-but-unnotarized zip is the artifact, and
        // Gatekeeper will warn a user who runs it.
        if sign_identity != "-" {
            notarize_and_staple(&zip_path, &zip, &app_dir)?;
        }
    }

    Ok(app_dir)
}

/// Submits the zip to Apple's notary service, staples the ticket into
/// the bundle, and zips the stapled bundle back over the artifact.
///
/// Credentials come from the environment, one of:
/// - `APPLE_NOTARY_PROFILE` — a keychain profile made with
///   `xcrun notarytool store-credentials`, or
/// - `APPLE_ID` + `APPLE_PASSWORD` (+ optional `APPLE_TEAM_ID`).
///
/// # Errors
///
/// Returns an error when the submission or the staple fails — a release
/// artifact that was meant to be notarized must not ship silently.
fn notarize_and_staple(
    zip_path: &PathBuf,
    rezip: &dyn Fn(&PathBuf) -> Result<()>,
    app_dir: &std::path::Path,
) -> Result<()> {
    let mut cmd = if let Ok(profile) = std::env::var("APPLE_NOTARY_PROFILE") {
        let mut cmd = Command::new("xcrun");
        cmd.args(["notarytool", "submit", "--keychain-profile", &profile]);
        cmd
    } else if let (Ok(apple_id), Ok(password)) =
        (std::env::var("APPLE_ID"), std::env::var("APPLE_PASSWORD"))
    {
        let mut cmd = Command::new("xcrun");
        cmd.args([
            "notarytool",
            "submit",
            "--apple-id",
            &apple_id,
            "--password",
            &password,
        ]);
        if let Ok(team) = std::env::var("APPLE_TEAM_ID") {
            cmd.args(["--team-id", &team]);
        }
        cmd
    } else {
        eprintln!(
            "signed but not notarized: set APPLE_NOTARY_PROFILE, or APPLE_ID and APPLE_PASSWORD, to notarize"
        );
        return Ok(());
    };
    cmd.arg(zip_path).arg("--wait");
    let status = cmd.status().context("failed to invoke xcrun notarytool")?;
    if !status.success() {
        bail!("notarization failed for {}", zip_path.display());
    }

    let staple = Command::new("xcrun")
        .args(["stapler", "staple"])
        .arg(app_dir)
        .status()
        .context("failed to invoke xcrun stapler")?;
    if !staple.success() {
        bail!("stapling failed for {}", app_dir.display());
    }
    // The artifact carries the stapled bundle.
    rezip(zip_path)?;
    eprintln!("notarized and stapled: {}", app_dir.display());
    Ok(())
}

fn package_windows(cfg: &PackageConfig) -> Result<PathBuf> {
    let stage_dir = cfg.out_dir.join(format!("{}-windows-x64", cfg.name));
    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir)?;
    }
    fs::create_dir_all(&stage_dir)?;

    let exe_name = format!("{}.exe", cfg.name);
    fs::copy(&cfg.binary_path, stage_dir.join(&exe_name))?;
    if let Some(pack) = &cfg.assets_pack
        && pack.is_file()
    {
        fs::copy(pack, stage_dir.join("assets.gfpack"))?;
    }

    if cfg!(target_os = "windows") {
        let zip_path = cfg.out_dir.join(format!("{}-windows-x64.zip", cfg.name));
        if zip_path.exists() {
            fs::remove_file(&zip_path)?;
        }
        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "Compress-Archive -Path '{}' -DestinationPath '{}'",
                    stage_dir.join("*").display(),
                    zip_path.display()
                ),
            ])
            .status()
            .context("failed to invoke powershell Compress-Archive")?;
        if !status.success() {
            bail!("Compress-Archive failed for {}", zip_path.display());
        }
    }

    Ok(stage_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn renders_valid_info_plist() {
        let cfg = PackageConfig {
            name: "vertical_slice".to_string(),
            display_name: "GlyphforgeSlice".to_string(),
            version: "0.1.0".to_string(),
            bundle_id: "dev.glyphforge.slice".to_string(),
            binary_path: PathBuf::from("dummy"),
            assets_pack: None,
            out_dir: PathBuf::from("out"),
            platform: PackagePlatform::MacOs,
        };
        let plist = render_info_plist(&cfg);
        assert!(plist.contains("<string>vertical_slice</string>"));
        assert!(plist.contains("<string>dev.glyphforge.slice</string>"));
        assert!(plist.contains("<key>NSHighResolutionCapable</key>"));
    }

    #[test]
    fn packages_windows_stage_directory() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("gf_pkg_test_{nanos}"));
        fs::create_dir_all(&root).expect("mkdir");
        let bin = root.join("dummy.exe");
        let pack = root.join("assets.gfpack");
        fs::write(&bin, b"MZ").expect("write bin");
        fs::write(&pack, b"GFARCH01").expect("write pack");

        let cfg = PackageConfig {
            name: "vertical_slice".to_string(),
            display_name: "GlyphforgeSlice".to_string(),
            version: "0.1.0".to_string(),
            bundle_id: "dev.glyphforge.slice".to_string(),
            binary_path: bin,
            assets_pack: Some(pack),
            out_dir: root.join("out"),
            platform: PackagePlatform::Windows,
        };
        let stage = package_bundle(&cfg).expect("package");
        assert!(stage.join("vertical_slice.exe").is_file());
        assert!(stage.join("assets.gfpack").is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
