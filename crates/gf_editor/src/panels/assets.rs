//! The assets browser: the files of the project, and the import of new ones
//! (`docs/architecture.md` 13.5, 13.9).
//!
//! The browser lists the files of `assets/`, by the kind of each one, and
//! says the id of it: the id of a file is the id of its path
//! (docs/architecture.md 11.1), which is what a scene writes when it names
//! the file. A file dropped on the editor is copied into the project, and a
//! picture of eight bits a channel gets a sheet descriptor beside it, so
//! that a sprite can be placed without writing the descriptor by hand.

use std::path::{Path, PathBuf};

use gf_core::ids::AssetId;

/// One file of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFile {
    /// The file, from the root of the project.
    pub path: PathBuf,
    /// The path of it, from `assets/`: what a scene writes.
    pub relative: String,
    /// The kind of it: the extension, without the dot.
    pub kind: String,
    /// The id of it: the id of the path, which is the same in every build.
    pub id: AssetId,
    /// How many bytes it is.
    pub bytes: u64,
}

/// The browser: the files of the project, and the import of new ones.
pub struct AssetsBrowserPanel {
    /// The directory the browser looks at: the `assets/` of the project,
    /// as the text of the panel.
    pub root: String,
    /// The files of the project, in the order of their paths.
    pub files: Vec<AssetFile>,
    /// The text the browser filters on.
    pub filter: String,
    /// What the last import said.
    pub message: Option<String>,
    /// Whether the files have been looked for.
    pub scanned: bool,
}

impl Default for AssetsBrowserPanel {
    fn default() -> Self {
        Self {
            root: "assets".to_owned(),
            files: Vec::new(),
            filter: String::new(),
            message: None,
            scanned: false,
        }
    }
}

impl AssetsBrowserPanel {
    /// Looks for the files of the project, once.
    pub fn scan(&mut self) {
        self.files = scan_assets(Path::new(&self.root));
        self.scanned = true;
    }

    /// The files that pass the filter, in the order of their paths.
    #[must_use]
    pub fn visible(&self) -> Vec<&AssetFile> {
        let filter = self.filter.to_ascii_lowercase();
        self.files
            .iter()
            .filter(|file| {
                filter.is_empty()
                    || file.relative.to_ascii_lowercase().contains(&filter)
                    || file.kind.to_ascii_lowercase().contains(&filter)
            })
            .collect()
    }

    /// Imports the files dropped on the editor: each one is copied into
    /// `assets/imported/`, and a picture gets a sheet descriptor beside it.
    pub fn import(&mut self, dropped: &[PathBuf]) {
        if dropped.is_empty() {
            return;
        }
        let imported = Path::new(&self.root).join("imported");
        if let Err(error) = std::fs::create_dir_all(&imported) {
            self.message = Some(format!("cannot make {}: {error}", imported.display()));
            return;
        }
        let mut said = Vec::new();
        for from in dropped {
            let Some(name) = from.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let to = imported.join(name);
            match std::fs::copy(from, &to) {
                Ok(_) => said.push(format!("{name} is in {}", imported.display())),
                Err(error) => {
                    said.push(format!("{name}: {error}"));
                    continue;
                }
            }
            if from.extension().and_then(|e| e.to_str()) == Some("png") {
                match write_sheet(&to, name) {
                    Ok(descriptor) => said.push(format!("wrote {}", descriptor.display())),
                    Err(error) => said.push(error),
                }
            }
        }
        self.message = Some(said.join("; "));
        self.scan();
    }

    /// The panel.
    pub fn ui(&mut self, ui: &mut egui::Ui, dropped: &[PathBuf]) {
        if !self.scanned {
            self.scan();
        }
        self.import(dropped);

        ui.horizontal(|ui| {
            ui.label("assets/");
            ui.text_edit_singleline(&mut self.root);
            if ui.button("Look again").clicked() {
                self.scan();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Filter");
            ui.text_edit_singleline(&mut self.filter);
            ui.label(format!("{} of {}", self.visible().len(), self.files.len()));
        });
        ui.separator();

        if let Some(message) = &self.message {
            ui.monospace(message.clone());
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            for file in self.visible() {
                ui.horizontal(|ui| {
                    ui.monospace(&file.relative);
                    ui.label(format!("{} B", file.bytes));
                    if ui.small_button("id").clicked() {
                        ui.ctx().copy_text(file.id.to_string());
                    }
                    ui.label(file.id.to_string());
                });
            }
        });

        ui.separator();
        ui.label("Drop a file on the editor to import it into assets/imported/.");
    }
}

/// The files of `assets/`, in the order of their paths.
///
/// # Errors
///
/// This function does not fail: a directory that cannot be read is a
/// directory with nothing in it, and the browser says how many files it
/// found.
#[must_use]
pub fn scan_assets(root: &Path) -> Vec<AssetFile> {
    fn walk(root: &Path, directory: &Path, out: &mut Vec<AssetFile>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::path);
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(AssetFile {
                id: AssetId::from_path(&relative),
                kind: path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or("bin")
                    .to_ascii_lowercase(),
                bytes: entry.metadata().map_or(0, |metadata| metadata.len()),
                path,
                relative,
            });
        }
    }

    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

/// Writes a sheet descriptor beside a picture: the whole picture is one
/// frame of it, which is what a sprite wants until the artist cuts it.
///
/// # Errors
///
/// Returns a message when the picture cannot be read or the descriptor
/// cannot be written.
pub fn write_sheet(picture: &Path, name: &str) -> Result<PathBuf, String> {
    let bytes = std::fs::read(picture).map_err(|error| error.to_string())?;
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder
        .read_info()
        .map_err(|error| format!("{name} is not a picture: {error}"))?;
    let width = reader.info().width;
    let height = reader.info().height;

    let descriptor = picture.with_extension("ron");
    let text = format!(
        "(\n    version: 1,\n    image: \"{name}\",\n    frame: (x: {width}, y: {height}),\n    frames: 1,\n    material: 0,\n    normal: (x: 0.0, y: -1.0, z: 0.0),\n)\n"
    );
    std::fs::write(&descriptor, text).map_err(|error| error.to_string())?;
    Ok(descriptor)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of assets, made for one test.
    fn assets(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("gf_editor_assets_{name}_{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(directory.join("scenes")).expect("the directory is made");
        std::fs::create_dir_all(directory.join("sprites")).expect("the directory is made");
        directory
    }

    /// A PNG of the given size, as a file.
    fn picture(path: &Path, width: u32, height: u32) {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut bytes), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("the header is written");
            writer
                .write_image_data(&vec![255_u8; width as usize * height as usize * 4])
                .expect("the image is written");
            writer.finish().expect("the image is finished");
        }
        std::fs::write(path, bytes).expect("the picture is written");
    }

    #[test]
    fn the_files_of_the_project_are_listed_with_their_ids() {
        let root = assets("listed");
        std::fs::write(root.join("scenes/main.scene.ron"), "()").expect("the scene is written");
        picture(&root.join("sprites/hero.png"), 4, 4);

        let files = scan_assets(&root);
        assert_eq!(files.len(), 2);
        let scene = files
            .iter()
            .find(|file| file.relative == "scenes/main.scene.ron")
            .expect("the scene is listed");
        assert_eq!(scene.kind, "ron");
        // The id of a file is the id of its path, which is what a scene
        // writes when it names the file (docs/architecture.md 11.1).
        assert_eq!(scene.id, AssetId::from_path("scenes/main.scene.ron"));
        let hero = files
            .iter()
            .find(|file| file.relative == "sprites/hero.png")
            .expect("the picture is listed");
        assert_eq!(hero.kind, "png");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_filter_is_on_the_path_and_on_the_kind() {
        let root = assets("filtered");
        std::fs::write(root.join("scenes/main.scene.ron"), "()").expect("the scene is written");
        picture(&root.join("sprites/hero.png"), 2, 2);

        let mut panel = AssetsBrowserPanel {
            root: root.to_string_lossy().into_owned(),
            ..AssetsBrowserPanel::default()
        };
        panel.scan();
        assert_eq!(panel.visible().len(), 2);
        panel.filter = "scene".to_owned();
        assert_eq!(panel.visible().len(), 1);
        panel.filter = "png".to_owned();
        assert_eq!(panel.visible().len(), 1);
        panel.filter = "nothing".to_owned();
        assert_eq!(panel.visible().len(), 0);

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dropped_picture_is_copied_and_gets_a_sheet() {
        let root = assets("dropped");
        let dropped = root.join("dropped.png");
        picture(&dropped, 8, 6);

        let mut panel = AssetsBrowserPanel {
            root: root.to_string_lossy().into_owned(),
            ..AssetsBrowserPanel::default()
        };
        panel.scan();
        panel.import(std::slice::from_ref(&dropped));

        let imported = root.join("imported/dropped.png");
        assert!(imported.is_file(), "the picture is in the project");
        let descriptor = root.join("imported/dropped.ron");
        let text = std::fs::read_to_string(&descriptor).expect("the descriptor is written");
        assert!(text.contains("image: \"dropped.png\""));
        assert!(text.contains("frame: (x: 8, y: 6)"));

        // The imported picture is in the list, and its id is the id of its
        // path: a scene can name it now.
        let files = scan_assets(&root);
        let imported_file = files
            .iter()
            .find(|file| file.relative == "imported/dropped.png")
            .expect("the imported picture is listed");
        assert_eq!(imported_file.id, AssetId::from_path("imported/dropped.png"));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dropped_file_that_is_not_a_picture_is_copied_and_said() {
        let root = assets("dropped_text");
        let dropped = root.join("notes.txt");
        std::fs::write(&dropped, "hello").expect("the file is written");

        let mut panel = AssetsBrowserPanel {
            root: root.to_string_lossy().into_owned(),
            ..AssetsBrowserPanel::default()
        };
        panel.scan();
        panel.import(&[dropped]);
        assert!(root.join("imported/notes.txt").is_file());
        assert!(!root.join("imported/notes.ron").exists());
        assert!(
            panel
                .message
                .as_ref()
                .is_some_and(|message| message.contains("notes.txt"))
        );

        std::fs::remove_dir_all(&root).ok();
    }
}
