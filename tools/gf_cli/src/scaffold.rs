//! `gf_cli new`: the scaffold of a project (docs/architecture.md 13.10).
//!
//! A project is a manifest (`project.ron`), its assets, and the code of
//! the game. The scaffold writes all three: the manifest, a starter scene
//! with a tileset and the font bake and glyph materials of the engine, and
//! a game crate that loads the scene and draws it.
//!
//! The engine the project is made with is a checkout of this repository:
//! the scaffold copies what the starter needs out of its `assets`, and the
//! game crate depends on its crates by path.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use gf_assets::project::{ProjectFile, write_project};

/// The template files, and where each of them goes in the project.
const TEMPLATES: &[(&str, &str)] = &[
    ("Cargo.toml.tmpl", "Cargo.toml"),
    ("main.rs.tmpl", "src/main.rs"),
    ("game.rs.tmpl", "src/game.rs"),
    ("README.md.tmpl", "README.md"),
    ("gitignore.tmpl", ".gitignore"),
    ("main.scene.ron.tmpl", "assets/scenes/main.scene.ron"),
    ("ground.ron.tmpl", "assets/tilesets/ground.ron"),
];

/// The font bake of the engine, copied so that the starter can draw text.
const FONT_BAKE: &[&str] = &[
    "atlas_regular.png",
    "glyphs_regular.ron",
    "desc_regular.bin",
];

/// The glyph materials of the engine, copied so that the starter's tiles
/// are drawn with a look of their own.
const MATERIALS: &[&str] = &[
    "default.glyphmat.ron",
    "earth.glyphmat.ron",
    "grass.glyphmat.ron",
    "stone.glyphmat.ron",
    "water.glyphmat.ron",
];

/// The scaffold of one project.
pub struct Scaffold<'a> {
    /// The name of the project, and of its crate.
    name: &'a str,
    /// The checkout of the engine the project is made with.
    engine: &'a Path,
    /// Where the project is put: `<out>/<name>`.
    out: &'a Path,
}

impl<'a> Scaffold<'a> {
    /// A scaffold of a project called `name`.
    #[must_use]
    pub fn new(name: &'a str, engine: &'a Path, out: &'a Path) -> Self {
        Self { name, engine, out }
    }

    /// Writes the project, and returns the directory of it.
    ///
    /// # Errors
    ///
    /// Returns an error when the name is not the name of a crate, when the
    /// directory is there already, when it would be inside the engine's
    /// own workspace, when the engine checkout has no assets to copy from,
    /// or when a file cannot be written.
    pub fn run(&self) -> Result<PathBuf> {
        ensure!(
            is_crate_name(self.name),
            "`{}` is not the name of a crate: use lower case letters, digits and underscores, and start with a letter",
            self.name
        );
        let root = self.out.join(self.name);
        ensure!(
            !root.exists(),
            "{} is there already; `gf_cli new` does not write over a project",
            root.display()
        );

        std::fs::create_dir_all(self.out)
            .with_context(|| format!("cannot make {}", self.out.display()))?;
        let engine = canonical(self.engine)?;
        let out = canonical(self.out)?;
        ensure!(
            !out.join(self.name).starts_with(&engine),
            "{} is inside the engine checkout, whose workspace claims `games/*`: \
             scaffold the project outside it, or add it to the workspace members yourself",
            root.display()
        );
        ensure!(
            engine.join("assets/fonts/bake/6x12").is_dir(),
            "{} has no assets/fonts/bake/6x12: pass the checkout of the engine with --engine <path>",
            engine.display()
        );

        let name = self.name.to_owned();
        let engine_text = engine.to_string_lossy().replace('\\', "/");
        for (template, place) in TEMPLATES {
            let text = template_text(template)?;
            let text = text
                .replace("{{NAME}}", &name)
                .replace("{{ENGINE}}", &engine_text);
            write(&root.join(place), text.as_bytes())?;
        }

        // The manifest, from the model: the same file the editor writes.
        write_project(&ProjectFile::starter(&name), &root.join("project.ron"))
            .with_context(|| format!("cannot write {}", root.join("project.ron").display()))?;

        // The font bake and the materials of the engine.
        let bake = root.join("assets/fonts/bake/6x12");
        std::fs::create_dir_all(&bake)
            .with_context(|| format!("cannot make {}", bake.display()))?;
        for file in FONT_BAKE {
            copy(
                &engine.join("assets/fonts/bake/6x12").join(file),
                &bake.join(file),
            )?;
        }
        let materials = root.join("assets/materials");
        std::fs::create_dir_all(&materials)
            .with_context(|| format!("cannot make {}", materials.display()))?;
        for file in MATERIALS {
            copy(
                &engine.join("assets/materials").join(file),
                &materials.join(file),
            )?;
        }

        Ok(root)
    }
}

/// The text of a template file of this crate.
fn template_text(name: &str) -> Result<String> {
    let text = match name {
        "Cargo.toml.tmpl" => include_str!("../templates/Cargo.toml.tmpl"),
        "main.rs.tmpl" => include_str!("../templates/main.rs.tmpl"),
        "game.rs.tmpl" => include_str!("../templates/game.rs.tmpl"),
        "README.md.tmpl" => include_str!("../templates/README.md.tmpl"),
        "gitignore.tmpl" => include_str!("../templates/gitignore.tmpl"),
        "main.scene.ron.tmpl" => include_str!("../templates/main.scene.ron.tmpl"),
        "ground.ron.tmpl" => include_str!("../templates/ground.ron.tmpl"),
        other => anyhow::bail!("there is no template called `{other}`"),
    };
    Ok(text.to_owned())
}

/// Writes a file, making the directory of it first.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)
            .with_context(|| format!("cannot make {}", directory.display()))?;
    }
    std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}

/// Copies a file, saying which one could not be copied.
fn copy(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to)
        .with_context(|| format!("cannot copy {} to {}", from.display(), to.display()))?;
    Ok(())
}

/// The canonical form of a path that may not exist yet: the canonical
/// form of the nearest directory that does.
fn canonical(path: &Path) -> Result<PathBuf> {
    if let Ok(canonical) = path.canonicalize() {
        return Ok(canonical);
    }
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        missing.push(at.file_name().unwrap_or_default().to_owned());
        let Some(parent) = at.parent() else {
            return path.canonicalize().context("the path has no parent");
        };
        if let Ok(canonical) = parent.canonicalize() {
            let mut out = canonical;
            for part in missing.iter().rev() {
                out.push(part);
            }
            return Ok(out);
        }
        at = parent;
    }
}

/// Whether a name is the name of a crate: lower case, digits and
/// underscores, starting with a letter.
fn is_crate_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    characters.all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
    })
}

/// The checkout of the engine: the nearest directory up from here whose
/// `Cargo.toml` is a workspace.
///
/// # Errors
///
/// Returns an error when there is none: the flag `--engine <path>` is how
/// a project made from somewhere else says where the engine is.
pub fn find_engine_root() -> Result<PathBuf> {
    let mut at = std::env::current_dir().context("cannot tell where we are")?;
    loop {
        let manifest = at.join("Cargo.toml");
        if manifest.is_file() {
            let text = std::fs::read_to_string(&manifest).unwrap_or_default();
            if text.contains("[workspace]") {
                return Ok(at);
            }
        }
        if !at.pop() {
            anyhow::bail!(
                "cannot find the engine checkout from here: pass --engine <path> to the checkout"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_name_is_lower_case_and_starts_with_a_letter() {
        assert!(is_crate_name("my_game"));
        assert!(is_crate_name("game2"));
        assert!(!is_crate_name("MyGame"));
        assert!(!is_crate_name("2game"));
        assert!(!is_crate_name("my-game"));
        assert!(!is_crate_name(""));
        assert!(!is_crate_name("my game"));
    }

    #[test]
    fn the_scaffold_writes_the_project() {
        let engine = find_engine_root().expect("the engine checkout of the tests");
        let out = std::env::temp_dir().join(format!("gf_cli_new_{}", std::process::id()));
        std::fs::remove_dir_all(&out).ok();
        std::fs::create_dir_all(&out).expect("the directory is made");

        let root = Scaffold::new("my_game", &engine, &out)
            .run()
            .expect("the project is written");
        for place in [
            "project.ron",
            "Cargo.toml",
            "README.md",
            ".gitignore",
            "src/main.rs",
            "src/game.rs",
            "assets/scenes/main.scene.ron",
            "assets/tilesets/ground.ron",
            "assets/fonts/bake/6x12/atlas_regular.png",
            "assets/fonts/bake/6x12/glyphs_regular.ron",
            "assets/materials/grass.glyphmat.ron",
        ] {
            assert!(root.join(place).is_file(), "{place} is written");
        }

        // The manifest is the model's, and it says the name of the game.
        let bytes = std::fs::read(root.join("project.ron")).expect("the manifest is read");
        let project = gf_assets::project::read_project(&bytes, &root.join("project.ron"), true)
            .expect("the manifest is a project");
        assert_eq!(project.name, "my_game");
        assert_eq!(project.startup_scene, "scenes/main.scene.ron");

        // The crate is called what the project is called.
        let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("the manifest is read");
        assert!(cargo.contains("name = \"my_game\""));
        assert!(!cargo.contains("{{NAME}}"), "the placeholders are filled");
        let game = std::fs::read_to_string(root.join("src/game.rs")).expect("the game is read");
        assert!(!game.contains("{{"), "the placeholders are filled");

        // The scene names its tileset by path, and the tileset is there.
        let scene = std::fs::read_to_string(root.join("assets/scenes/main.scene.ron"))
            .expect("the scene is read");
        assert!(scene.contains("tilesets/ground.ron"));

        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn a_project_is_not_written_over() {
        let engine = find_engine_root().expect("the engine checkout of the tests");
        let out = std::env::temp_dir().join(format!("gf_cli_new_kept_{}", std::process::id()));
        std::fs::remove_dir_all(&out).ok();
        Scaffold::new("my_game", &engine, &out)
            .run()
            .expect("the project is written");
        let error = Scaffold::new("my_game", &engine, &out)
            .run()
            .expect_err("the second scaffold is refused");
        assert!(error.to_string().contains("is there already"));
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn a_project_is_not_scaffolded_inside_the_engine() {
        let engine = find_engine_root().expect("the engine checkout of the tests");
        let error = Scaffold::new("my_game", &engine, &engine.join("games"))
            .run()
            .expect_err("the engine's own workspace would claim it");
        assert!(error.to_string().contains("inside the engine checkout"));
    }
}
