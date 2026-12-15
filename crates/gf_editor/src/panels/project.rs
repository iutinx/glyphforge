//! The project panel: the manifest of the project, and the build of it
//! (`docs/architecture.md` 13.9, 13.10).
//!
//! The project file says what a game is: its name, the scene it starts in,
//! how big a cell of each layer is and how its window opens. This panel is
//! where that file is read, edited and written, and where the assets of the
//! project are packed and the release bundle is assembled, with the same
//! commands the continuous integration runs (`gf_assetc build` and
//! `gf_cli package`).

use std::path::{Path, PathBuf};
use std::process::Command;

use gf_assets::project::{ProjectFile, read_project, write_project};

/// The panel: the project file, and the build of the project.
pub struct ProjectPanel {
    /// The project file, when one was read.
    pub project: Option<ProjectFile>,
    /// The file the project was read from, as the text of the panel.
    pub path: String,
    /// What the last load or save said.
    pub message: Option<String>,
    /// The output directory of `gf_assetc build`.
    pub build_dir: String,
    /// The output directory of `gf_cli package`.
    pub package_dir: String,
    /// What the last build or package said.
    pub build_message: Option<String>,
}

impl Default for ProjectPanel {
    fn default() -> Self {
        Self {
            project: None,
            path: "project.ron".to_owned(),
            message: None,
            build_dir: "build".to_owned(),
            package_dir: "dist".to_owned(),
            build_message: None,
        }
    }
}

impl ProjectPanel {
    /// Reads `project.ron` from the path of the panel.
    ///
    /// A project that is not there is not an error: the panel says so, and
    /// the editor works on the assets of the directory all the same.
    pub fn load(&mut self) {
        let path = PathBuf::from(&self.path);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.message = Some(format!("{}: {error}", path.display()));
                return;
            }
        };
        match read_project(&bytes, &path, false) {
            Ok(project) => {
                self.message = Some(format!("read {}", path.display()));
                self.project = Some(project);
            }
            Err(error) => {
                self.message = Some(error.to_string());
            }
        }
    }

    /// Looks for a project file where a game is run from: the directory
    /// itself, and the games of the workspace.
    ///
    /// A workspace of the engine has its games under `games/`, and the
    /// editor is run from the root of the workspace, so the file of a game
    /// is one directory down.
    pub fn find_and_load(&mut self) {
        let candidates = project_candidates();
        for candidate in candidates {
            if candidate.is_file() {
                self.path = candidate.to_string_lossy().into_owned();
                self.load();
                if self.project.is_some() {
                    return;
                }
            }
        }
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        self.message = Some(format!(
            "no project.ron in {} (looked in the directory and in games/*)",
            here.display()
        ));
    }

    /// Writes the project file back.
    pub fn save(&mut self) {
        let Some(project) = self.project.as_ref() else {
            self.message = Some("there is no project to write".to_owned());
            return;
        };
        let path = PathBuf::from(&self.path);
        match write_project(project, &path) {
            Ok(()) => {
                self.message = Some(format!("wrote {}", path.display()));
            }
            Err(error) => {
                self.message = Some(error.to_string());
            }
        }
    }

    /// Packs the assets of the project with `gf_assetc build`.
    ///
    /// The command is the one the continuous integration runs, so what the
    /// editor builds is what a release is made of.
    pub fn build(&mut self, project_dir: &Path) {
        let output = Command::new("cargo")
            .arg("run")
            .arg("--quiet")
            .arg("-p")
            .arg("gf_assetc")
            .arg("--")
            .arg("build")
            .arg(project_dir)
            .arg("--out")
            .arg(&self.build_dir)
            .output();
        self.build_message = Some(command_said("the assets", output));
    }

    /// Assembles the release bundle with `gf_cli package`.
    ///
    /// The binary and the pack are the ones of the build directory; the
    /// signing of a macOS bundle is the part of the command line that needs
    /// the identity of the author, and the command says so when it is not
    /// there.
    pub fn package(&mut self, project_dir: &Path) {
        let binary = project_dir
            .join("target")
            .join("release")
            .join(binary_name(project_dir));
        let output = Command::new("cargo")
            .arg("run")
            .arg("--quiet")
            .arg("-p")
            .arg("gf_cli")
            .arg("--")
            .arg("package")
            .arg("--bin")
            .arg(&binary)
            .arg("--assets")
            .arg(Path::new(&self.build_dir).join("assets.gfpack"))
            .arg("--out")
            .arg(&self.package_dir)
            .output();
        self.build_message = Some(command_said("the bundle", output));
    }

    /// The panel.
    pub fn ui(&mut self, ui: &mut egui::Ui, project_dir: &Path, engine_version: &str) {
        ui.horizontal(|ui| {
            ui.label("project.ron");
            ui.text_edit_singleline(&mut self.path);
            if ui.button("Read").clicked() {
                self.load();
            }
            if ui.button("Find").clicked() {
                self.find_and_load();
            }
        });

        if let Some(message) = &self.message {
            ui.monospace(message.clone());
        }

        let Some(project) = self.project.as_mut() else {
            ui.separator();
            ui.label("No project file is read. `gf_cli new <name>` writes one.");
            return;
        };

        ui.separator();
        ui.heading(project.name.clone());
        if project.engine_version != engine_version {
            ui.colored_label(
                egui::Color32::from_rgb(255, 190, 90),
                format!(
                    "made with {} of the engine, and this is {}: the project may need a migration",
                    project.engine_version, engine_version
                ),
            );
        }

        ui.label("Name");
        ui.text_edit_singleline(&mut project.name);

        ui.label("The scene the game starts in");
        ui.text_edit_singleline(&mut project.startup_scene);

        ui.horizontal(|ui| {
            ui.label("World cell");
            ui.add(egui::DragValue::new(&mut project.layers.world_cell_px.x).range(1..=64));
            ui.add(egui::DragValue::new(&mut project.layers.world_cell_px.y).range(1..=64));
            ui.label("UI cell");
            ui.add(egui::DragValue::new(&mut project.layers.ui_cell_px.x).range(1..=64));
            ui.add(egui::DragValue::new(&mut project.layers.ui_cell_px.y).range(1..=64));
        });

        ui.horizontal(|ui| {
            ui.label("Window");
            ui.add(egui::DragValue::new(&mut project.platform.window_width).range(320..=7680));
            ui.add(egui::DragValue::new(&mut project.platform.window_height).range(200..=4320));
            ui.checkbox(&mut project.platform.fullscreen, "fullscreen");
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Write project.ron").clicked() {
                self.save();
            }
        });

        ui.separator();
        ui.heading("Build");
        ui.horizontal(|ui| {
            ui.label("Assets to");
            ui.text_edit_singleline(&mut self.build_dir);
            if ui.button("Build assets").clicked() {
                self.build(project_dir);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Bundle to");
            ui.text_edit_singleline(&mut self.package_dir);
            if ui.button("Package").clicked() {
                self.package(project_dir);
            }
        });
        if let Some(message) = &self.build_message {
            ui.monospace(message.clone());
        }
    }
}

/// What a command said, or why it did not run.
fn command_said(what: &str, output: std::io::Result<std::process::Output>) -> String {
    match output {
        Ok(output) if output.status.success() => {
            let said = String::from_utf8_lossy(&output.stdout);
            format!("{what}: ok. {}", said.trim())
        }
        Ok(output) => {
            let said = String::from_utf8_lossy(&output.stderr);
            format!("{what}: failed. {}", said.trim())
        }
        Err(error) => format!("{what}: {error}"),
    }
}

/// The name of the binary of a project: the name of the directory, which
/// is the name of the crate `gf_cli new` writes.
fn binary_name(project_dir: &Path) -> String {
    project_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("game")
        .to_owned()
}

/// Where a project file may be: the directory the editor runs in, and the
/// games of the workspace.
fn project_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![PathBuf::from("project.ron")];
    if let Ok(games) = std::fs::read_dir("games") {
        let mut found: Vec<PathBuf> = games
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path().join("project.ron"))
            .collect();
        found.sort();
        candidates.extend(found);
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_read_and_written_back() {
        let directory =
            std::env::temp_dir().join(format!("gf_editor_project_{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("project.ron");
        write_project(&ProjectFile::starter("my_game"), &path).expect("the project is written");

        let mut panel = ProjectPanel {
            path: path.to_string_lossy().into_owned(),
            ..ProjectPanel::default()
        };
        panel.load();
        let project = panel.project.as_ref().expect("the project is read");
        assert_eq!(project.name, "my_game");
        assert_eq!(project.startup_scene, "scenes/main.scene.ron");

        // An edit is written back, and reads as the edit.
        let project = panel.project.as_mut().expect("the project is there");
        project.name = "another_game".to_owned();
        project.platform.window_width = 1600;
        panel.save();
        let read = read_project(
            &std::fs::read(&path).expect("the file is read"),
            &path,
            true,
        )
        .expect("the file is a project");
        assert_eq!(read.name, "another_game");
        assert_eq!(read.platform.window_width, 1600);

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_project_that_is_not_there_is_said_not_crashed_on() {
        let mut panel = ProjectPanel {
            path: "there/is/no/project/here.ron".to_owned(),
            ..ProjectPanel::default()
        };
        panel.load();
        assert!(panel.project.is_none());
        assert!(
            panel
                .message
                .as_ref()
                .is_some_and(|message| message.contains("project"))
        );
    }

    #[test]
    fn a_project_of_another_engine_is_said() {
        let mut project = ProjectFile::starter("my_game");
        project.engine_version = "0.0.1".to_owned();
        assert!(project.is_of_another_engine());
    }
}
