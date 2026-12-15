//! Asset compiler library: validation, incremental packing, font baking, and cleaning.
//!
//! Implements the `gf_assetc` CLI commands described in `docs/architecture.md` 11.5.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use gf_assets::{ArchiveWriter, AssetError, AssetLoader, FileSource, LoaderRegistry, fnv1a_64};
use gf_cellgrid::{
    atlas::AtlasLoader, glyph_set::GlyphSetLoader, material::GlyphMaterialLoader,
    palette::PaletteLoader,
};
use gf_input::{bindings::BindingsLoader, prompts::PromptTableLoader};
use gf_ui::{glyph_art::GlyphArtLoader, text::StringTableLoader, theme::ThemeLoader};
use gf_world::{GraphicsSettingsLoader, PrefabLoader, SceneLoader};
use serde::{Deserialize, Serialize};

/// Target platform for `gf_assetc build`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetPlatform {
    /// macOS bundle layout.
    Mac,
    /// Windows bundle layout.
    Win,
}

impl TargetPlatform {
    /// Parses `mac` or `win` (case-insensitive).
    ///
    /// # Errors
    ///
    /// Returns an error for unrecognized platform strings.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "mac" | "macos" => Ok(Self::Mac),
            "win" | "windows" => Ok(Self::Win),
            other => bail!("unknown platform `{other}` (expected `mac` or `win`)"),
        }
    }

    /// Returns the host platform as the default target.
    #[must_use]
    pub const fn host() -> Self {
        if cfg!(target_os = "windows") {
            Self::Win
        } else {
            Self::Mac
        }
    }
}

/// Build profile for `gf_assetc build`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildProfile {
    /// Development build.
    Dev,
    /// Release build.
    Release,
}

impl BuildProfile {
    /// Parses `dev` or `release` (case-insensitive).
    ///
    /// # Errors
    ///
    /// Returns an error for unrecognized profile strings.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "dev" => Ok(Self::Dev),
            "release" => Ok(Self::Release),
            other => bail!("unknown profile `{other}` (expected `dev` or `release`)"),
        }
    }
}

/// Summary returned by [`validate_project`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationReport {
    /// Number of asset files checked.
    pub files_checked: usize,
    /// Non-fatal warnings (e.g. missing optional assets dir).
    pub warnings: Vec<String>,
    /// Fatal validation errors.
    pub errors: Vec<String>,
}

/// Incremental build manifest written alongside `assets.gfpack`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildManifest {
    /// Manifest format version.
    pub version: u32,
    /// Target platform.
    pub platform: TargetPlatform,
    /// Build profile.
    pub profile: BuildProfile,
    /// Normalized relative asset path -> 64-bit FNV-1a hash.
    pub hashes: BTreeMap<String, u64>,
}

struct DiskFileSource {
    root: PathBuf,
    strict: bool,
}

impl FileSource for DiskFileSource {
    fn read(&self, path: &Path) -> std::result::Result<Vec<u8>, AssetError> {
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        fs::read(&full).map_err(|error| AssetError::Io {
            path: full,
            message: error.to_string(),
        })
    }

    fn is_strict(&self) -> bool {
        self.strict
    }
}

/// Deriving the maps of a painted layer from a height map.
pub mod derive;

/// Builds a [`LoaderRegistry`] populated with all engine asset loaders.
#[must_use]
pub fn default_loader_registry() -> LoaderRegistry {
    let mut reg = LoaderRegistry::new();
    reg.add(Box::new(SceneLoader));
    reg.add(Box::new(PrefabLoader));
    reg.add(Box::new(GraphicsSettingsLoader));
    reg.add(Box::new(GlyphMaterialLoader));
    reg.add(Box::new(GlyphSetLoader));
    reg.add(Box::new(PaletteLoader));
    reg.add(Box::new(AtlasLoader));
    reg.add(Box::new(ThemeLoader));
    reg.add(Box::new(StringTableLoader));
    reg.add(Box::new(GlyphArtLoader));
    reg.add(Box::new(PromptTableLoader));
    reg.add(Box::new(BindingsLoader));
    reg
}

/// Validates all assets under `<project>/assets` (and shared workspace `assets/` if present when validating a game).
///
/// # Errors
///
/// Returns an error if the project directory does not exist or cannot be traversed.
pub fn validate_project(project_dir: &Path) -> Result<ValidationReport> {
    if !project_dir.exists() {
        bail!(
            "project directory does not exist: {}",
            project_dir.display()
        );
    }

    let mut report = ValidationReport::default();
    let _registry = default_loader_registry();
    let assets_dir = project_dir.join("assets");
    if !assets_dir.is_dir() {
        report.warnings.push(format!(
            "no `assets/` directory found in {}",
            project_dir.display()
        ));
        return Ok(report);
    }

    // The project file (docs/architecture.md 13.10): when the project has
    // one, it is read as the versioned file it is, and the scene it starts
    // in has to be in the assets.
    let manifest = project_dir.join("project.ron");
    if manifest.is_file() {
        report.files_checked += 1;
        let read = fs::read(&manifest)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                gf_assets::project::read_project(&bytes, &manifest, true)
                    .map_err(|error| error.to_string())
            });
        match read {
            Ok(project) => {
                if !project.startup_scene.is_empty() {
                    let scene = assets_dir.join(&project.startup_scene);
                    if !scene.is_file() {
                        report.errors.push(format!(
                            "project.ron: the startup scene `{}` is not in assets/",
                            project.startup_scene
                        ));
                    }
                }
            }
            Err(message) => report.errors.push(format!("project.ron: {message}")),
        }
    } else {
        report
            .warnings
            .push("no project.ron: the project file of docs/architecture.md 13.10".to_owned());
    }

    let files = collect_files_sorted(&assets_dir)?;
    let source = DiskFileSource {
        root: assets_dir.clone(),
        strict: true,
    };

    for file in files {
        report.files_checked += 1;
        let rel = file.strip_prefix(&assets_dir).unwrap_or(&file);
        validate_single_file(&file, rel, &source, &mut report);
    }

    Ok(report)
}

fn validate_single_file(
    full_path: &Path,
    rel_path: &Path,
    source: &DiskFileSource,
    report: &mut ValidationReport,
) {
    let file_name = full_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();

    // Enforce lowercase snake_case asset filenames (CLAUDE.md).
    if file_name != file_name.to_ascii_lowercase() || file_name.contains(' ') {
        report.errors.push(format!(
            "{}: asset filename must be lowercase snake_case without spaces",
            rel_path.display()
        ));
    }

    let bytes = match fs::read(full_path) {
        Ok(b) => b,
        Err(error) => {
            report
                .errors
                .push(format!("{}: read failed: {error}", rel_path.display()));
            return;
        }
    };

    let rel_str = rel_path.to_string_lossy();
    if rel_str.ends_with(".ron") {
        // UTF-8 and LF check.
        match std::str::from_utf8(&bytes) {
            Ok(text) => {
                if text.contains("\r\n") {
                    report.errors.push(format!(
                        "{}: RON file must use LF line endings (found CRLF)",
                        rel_path.display()
                    ));
                }
            }
            Err(error) => {
                report.errors.push(format!(
                    "{}: RON file is not valid UTF-8: {error}",
                    rel_path.display()
                ));
                return;
            }
        }

        // Try registered typed versioned loaders first (matching longest suffix).
        if let Some(loader) = loader_for_path(&rel_str) {
            if let Err(error) = loader.load(&bytes, full_path, source) {
                report
                    .errors
                    .push(format!("{}: {error}", rel_path.display()));
            }
        } else if let Err(error) = ron::de::from_bytes::<ron::Value>(&bytes) {
            report.errors.push(format!(
                "{}: invalid RON syntax: {error}",
                rel_path.display()
            ));
        }
    } else if rel_str.ends_with(".png") {
        let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        if let Err(error) = decoder.read_info() {
            report
                .errors
                .push(format!("{}: invalid PNG: {error}", rel_path.display()));
        }
    }
}

fn loader_for_path(path: &str) -> Option<Box<dyn AssetLoader>> {
    if path.ends_with("glyphmat.ron") {
        Some(Box::new(GlyphMaterialLoader))
    } else if path.ends_with("glyphset.ron") {
        Some(Box::new(GlyphSetLoader))
    } else if path.ends_with("glyphart.ron") {
        Some(Box::new(GlyphArtLoader))
    } else if path.ends_with("prefab.ron") {
        Some(Box::new(PrefabLoader))
    } else if path.ends_with("prompts.ron") {
        Some(Box::new(PromptTableLoader))
    } else if path.ends_with("scene.ron") {
        Some(Box::new(SceneLoader))
    } else if path.ends_with("theme.ron") {
        Some(Box::new(ThemeLoader))
    } else if path.ends_with("strings.ron") {
        Some(Box::new(StringTableLoader))
    } else if path.ends_with("palette.ron") {
        Some(Box::new(PaletteLoader))
    } else if path.ends_with("atlas.ron") {
        Some(Box::new(AtlasLoader))
    } else if path.ends_with("gfx.ron") {
        Some(Box::new(GraphicsSettingsLoader))
    } else if path.ends_with("bindings.ron") {
        Some(Box::new(BindingsLoader))
    } else {
        None
    }
}

/// Validates and packs `<project>/assets` (and optional `extra_asset_dirs`) into `<out_dir>/assets.gfpack`.
///
/// Returns `true` if the archive was rebuilt, or `false` if the incremental manifest matched.
///
/// # Errors
///
/// Returns an error if validation fails or writing the archive fails.
pub fn build_project(
    project_dir: &Path,
    out_dir: &Path,
    platform: TargetPlatform,
    profile: BuildProfile,
    extra_asset_dirs: &[&Path],
) -> Result<bool> {
    let report = validate_project(project_dir)?;
    if !report.errors.is_empty() {
        bail!(
            "asset validation failed with {} error(s):\n  {}",
            report.errors.len(),
            report.errors.join("\n  ")
        );
    }

    let mut collected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let project_assets = project_dir.join("assets");
    if project_assets.is_dir() {
        collect_into_map(&project_assets, &mut collected)?;
    }
    for dir in extra_asset_dirs {
        if dir.is_dir() {
            collect_into_map(dir, &mut collected)?;
        }
    }

    let hashes: BTreeMap<String, u64> = collected
        .iter()
        .map(|(k, v)| (k.clone(), fnv1a_64(v)))
        .collect();

    let manifest = BuildManifest {
        version: 1,
        platform,
        profile,
        hashes,
    };

    let manifest_path = out_dir.join("manifest.ron");
    let pack_path = out_dir.join("assets.gfpack");
    if manifest_path.is_file()
        && pack_path.is_file()
        && let Ok(existing_bytes) = fs::read(&manifest_path)
        && let Ok(existing) = ron::de::from_bytes::<BuildManifest>(&existing_bytes)
        && existing == manifest
    {
        return Ok(false);
    }

    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create output directory {}", out_dir.display()))?;

    let mut writer = ArchiveWriter::new();
    for (rel, data) in collected {
        let kind = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
            .to_string();
        writer.add_blob(rel, kind, 1, data);
    }

    let pack_file = fs::File::create(&pack_path)
        .with_context(|| format!("failed to create {}", pack_path.display()))?;
    writer
        .write_to(pack_file)
        .map_err(|e| anyhow::anyhow!("failed to write archive: {e}"))?;

    let manifest_ron = ron::ser::to_string_pretty(&manifest, ron::ser::PrettyConfig::default())
        .context("failed to serialize build manifest")?;
    fs::write(&manifest_path, manifest_ron)
        .with_context(|| format!("failed to write {}", manifest_path.display()))?;

    Ok(true)
}

/// Removes build artifacts under `<project>/build`.
///
/// # Errors
///
/// Returns an error if removing the directory fails.
pub fn clean_project(project_dir: &Path) -> Result<()> {
    let build_dir = project_dir.join("build");
    if build_dir.exists() {
        fs::remove_dir_all(&build_dir)
            .with_context(|| format!("failed to remove {}", build_dir.display()))?;
    }
    Ok(())
}

fn collect_into_map(root: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    for file in collect_files_sorted(root)? {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let key = rel.to_string_lossy().replace('\\', "/");
        let bytes =
            fs::read(&file).with_context(|| format!("failed to read asset {}", file.display()))?;
        out.insert(key, bytes);
    }
    Ok(())
}

fn collect_files_sorted(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .with_context(|| format!("failed to read directory {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("gf_assetc_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn the_startup_scene_of_the_project_file_has_to_be_there() {
        let proj = temp_dir("project_file");
        let assets = proj.join("assets");
        fs::create_dir_all(assets.join("scenes")).expect("mkdir");
        fs::write(
            proj.join("project.ron"),
            "(version: 1, name: \"start\", startup_scene: \"scenes/start.scene.ron\")\n",
        )
        .expect("write the project file");

        let report = validate_project(&proj).expect("validate");
        assert_eq!(
            report.errors,
            vec![
                "project.ron: the startup scene `scenes/start.scene.ron` is not in assets/"
                    .to_owned()
            ]
        );

        fs::write(
            assets.join("scenes/start.scene.ron"),
            "(version: 1, name: \"start\", entities: [])\n",
        )
        .expect("write the scene");
        let report = validate_project(&proj).expect("validate");
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
    }

    #[test]
    fn a_project_file_of_another_version_is_an_error() {
        let proj = temp_dir("project_file_version");
        fs::create_dir_all(proj.join("assets")).expect("mkdir");
        fs::write(
            proj.join("project.ron"),
            "(version: 7, name: \"start\", startup_scene: \"\")\n",
        )
        .expect("write the project file");

        let report = validate_project(&proj).expect("validate");
        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("version 7")),
            "errors: {:?}",
            report.errors
        );
    }

    #[test]
    fn validates_and_builds_incremental_archive() {
        let proj = temp_dir("build");
        let assets = proj.join("assets");
        fs::create_dir_all(assets.join("scenes")).expect("mkdir");
        fs::write(
            assets.join("scenes/start.scene.ron"),
            "(version: 1, name: \"start\", entities: [])\n",
        )
        .expect("write scene");

        let report = validate_project(&proj).expect("validate");
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
        assert_eq!(report.files_checked, 1);

        let out = proj.join("build");
        let rebuilt_first =
            build_project(&proj, &out, TargetPlatform::Mac, BuildProfile::Release, &[])
                .expect("first build");
        assert!(rebuilt_first);

        let rebuilt_second =
            build_project(&proj, &out, TargetPlatform::Mac, BuildProfile::Release, &[])
                .expect("second build");
        assert!(!rebuilt_second, "second build should be incremental no-op");

        let pack_bytes = fs::read(out.join("assets.gfpack")).expect("read pack");
        let reader = gf_assets::ArchiveReader::from_bytes(&pack_bytes).expect("open pack");
        assert!(reader.read_by_path("scenes/start.scene.ron").is_ok());

        clean_project(&proj).expect("clean");
        assert!(!out.exists());
        let _ = fs::remove_dir_all(&proj);
    }

    #[test]
    fn rejects_crlf_and_unknown_fields() {
        let proj = temp_dir("bad");
        let assets = proj.join("assets");
        fs::create_dir_all(assets.join("scenes")).expect("mkdir");
        fs::write(
            assets.join("scenes/bad.scene.ron"),
            "(version: 1, name: \"bad\", unknown_field: 42, entities: [])\r\n",
        )
        .expect("write bad scene");

        let report = validate_project(&proj).expect("validate");
        assert!(
            report.errors.len() >= 2,
            "expected CRLF + unknown field errors, got {:?}",
            report.errors
        );
        let _ = fs::remove_dir_all(&proj);
    }
}
