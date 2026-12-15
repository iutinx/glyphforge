//! The prefab panel: a prefab of the project, placed in the scene, and
//! what is in the scene written back as a prefab
//! (`docs/architecture.md` 13.5, 13.9).
//!
//! A prefab is a root entity and what it carries, in a file of its own
//! (`*.prefab.ron`): a torch with its light, a door with its collider. This
//! panel reads one, places it in the scene with the commands of the editor
//! (so it can be undone), and writes the selected entity back as a prefab.

use std::path::{Path, PathBuf};

use gf_world::scene::{PrefabFile, read_prefab};

/// What the panel asks the shell to do.
#[derive(Clone, Debug, PartialEq)]
pub enum PrefabAction {
    /// Place the prefab that is read, at the offset of the panel.
    Place {
        /// The prefab to place.
        prefab: PrefabFile,
        /// Where it is placed.
        offset: (i32, i32),
    },
}

/// The panel: the prefab of the project.
pub struct PrefabPanel {
    /// The file the panel reads and writes, as the text of the panel.
    pub path: String,
    /// The prefab that is read.
    pub prefab: Option<PrefabFile>,
    /// What the last read or write said.
    pub message: Option<String>,
    /// Where the prefab is placed, in sub-units of the world.
    pub offset: (i32, i32),
}

impl Default for PrefabPanel {
    fn default() -> Self {
        Self {
            path: "prefabs/thing.prefab.ron".to_owned(),
            prefab: None,
            message: None,
            offset: (0, 0),
        }
    }
}

impl PrefabPanel {
    /// Reads the prefab of the path of the panel.
    pub fn read(&mut self) {
        let path = PathBuf::from(&self.path);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.message = Some(format!("{}: {error}", path.display()));
                return;
            }
        };
        match read_prefab(&bytes, &path, false) {
            Ok(prefab) => {
                self.message = Some(format!("read {}", path.display()));
                self.prefab = Some(prefab);
            }
            Err(error) => self.message = Some(error.to_string()),
        }
    }

    /// Writes the prefab that is read back to the path of the panel.
    pub fn write(&mut self) {
        let Some(prefab) = self.prefab.as_ref() else {
            self.message = Some("there is no prefab to write".to_owned());
            return;
        };
        let path = PathBuf::from(&self.path);
        if let Some(directory) = path.parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        match write_prefab(prefab, &path) {
            Ok(()) => self.message = Some(format!("wrote {}", path.display())),
            Err(error) => self.message = Some(error),
        }
    }

    /// Writes the selected entity of the world as the prefab of the panel.
    ///
    /// # Errors
    ///
    /// Returns a message when the entity is not there, or the file cannot be
    /// written.
    pub fn capture(&mut self, world: &mut gf_world::ecs::World, sim_id: gf_core::ids::SimId) {
        let mut query = world.query::<(&gf_world::components::Identity, gf_world::ecs::Entity)>();
        let entity = query
            .iter(world)
            .find(|(identity, _)| identity.0 == sim_id)
            .map(|(_, entity)| entity);
        let Some(entity) = entity else {
            self.message = Some(format!("entity {sim_id:?} is not in the world"));
            return;
        };
        let blueprint = crate::command::capture_entity_blueprint(world, entity, sim_id);
        let prefab = PrefabFile {
            version: gf_world::scene::PREFAB_FILE_VERSION,
            name: blueprint
                .name
                .clone()
                .unwrap_or_else(|| "prefab".to_owned()),
            root: blueprint,
        };
        let path = PathBuf::from(&self.path);
        if let Some(directory) = path.parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        match write_prefab(&prefab, &path) {
            Ok(()) => {
                self.message = Some(format!("wrote {}", path.display()));
                self.prefab = Some(prefab);
            }
            Err(error) => self.message = Some(error),
        }
    }

    /// The panel.
    ///
    /// The action it returns is what the shell does: the panel has no world
    /// of its own, and the placing of a prefab is a command like the others.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut gf_world::ecs::World,
        selected: Option<gf_core::ids::SimId>,
    ) -> Option<PrefabAction> {
        ui.horizontal(|ui| {
            ui.label("prefab");
            ui.text_edit_singleline(&mut self.path);
            if ui.button("Read").clicked() {
                self.read();
            }
            if ui.button("Write").clicked() {
                self.write();
            }
        });
        if let Some(message) = &self.message {
            ui.monospace(message.clone());
        }

        if let Some(prefab) = self.prefab.as_ref() {
            ui.separator();
            ui.heading(prefab.name.clone());
            ui.label(format!(
                "the root of it carries {} of the parts of an entity",
                carried_parts(&prefab.root)
            ));
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("place at");
            ui.add(egui::DragValue::new(&mut self.offset.0).range(-4096..=4096));
            ui.add(egui::DragValue::new(&mut self.offset.1).range(-4096..=4096));
        });

        let mut action = None;
        ui.horizontal(|ui| {
            let can_place = self.prefab.is_some();
            if ui
                .add_enabled(can_place, egui::Button::new("Place in the scene"))
                .clicked()
                && let Some(prefab) = self.prefab.clone()
            {
                action = Some(PrefabAction::Place {
                    prefab,
                    offset: self.offset,
                });
            }
            let can_capture = selected.is_some();
            if ui
                .add_enabled(
                    can_capture,
                    egui::Button::new("Write the selection as this prefab"),
                )
                .clicked()
                && let Some(sim_id) = selected
            {
                self.capture(world, sim_id);
            }
        });

        ui.separator();
        ui.label(
            "A prefab is a root entity and what it carries. The file is RON, and it is read by \
             the engine the way a scene is.",
        );
        action
    }
}

/// Writes a prefab file: UTF-8, LF, the fields of the version in order.
///
/// The editor is the one that writes the files of a project, and it has
/// RON; the engine reads them with the versioned reader of `gf_assets`.
///
/// # Errors
///
/// Returns a message when the prefab cannot be encoded or the file cannot
/// be written.
fn write_prefab(prefab: &PrefabFile, path: &Path) -> Result<(), String> {
    let text = ron::ser::to_string_pretty(prefab, ron::ser::PrettyConfig::default())
        .map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// How many of the parts of an entity the root of a prefab carries.
fn carried_parts(root: &gf_world::scene::EntityBlueprint) -> usize {
    let mut carried = 0;
    carried += usize::from(root.transform.is_some());
    carried += usize::from(root.sprite.is_some());
    carried += usize::from(root.tile_layer.is_some());
    carried += usize::from(root.painted_layer.is_some());
    carried += usize::from(root.material.is_some());
    carried += usize::from(root.light.is_some());
    carried += usize::from(root.collider.is_some());
    carried += usize::from(root.camera.is_some());
    carried
}

/// Reads a prefab of a project, when the game wants one without the asset
/// server (the editor reads it from the disk of the project).
///
/// # Errors
///
/// Returns the error of the asset layer, as a message.
#[must_use]
pub fn prefab_path(directory: &Path) -> PathBuf {
    directory.join("prefabs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefab_round_trips_through_the_panel() {
        let directory =
            std::env::temp_dir().join(format!("gf_editor_prefab_{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("thing.prefab.ron");

        let mut panel = PrefabPanel {
            path: path.to_string_lossy().into_owned(),
            ..PrefabPanel::default()
        };
        panel.prefab = Some(PrefabFile {
            version: gf_world::scene::PREFAB_FILE_VERSION,
            name: "torch".to_owned(),
            root: gf_world::scene::EntityBlueprint {
                name: Some("torch".to_owned()),
                ..gf_world::scene::EntityBlueprint::default()
            },
        });
        panel.write();
        assert!(path.is_file());

        panel.prefab = None;
        panel.read();
        let read = panel.prefab.as_ref().expect("the prefab is read");
        assert_eq!(read.name, "torch");
        assert_eq!(read.root.name.as_deref(), Some("torch"));

        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_prefab_that_is_not_there_is_said() {
        let mut panel = PrefabPanel {
            path: "there/is/no/prefab/here.ron".to_owned(),
            ..PrefabPanel::default()
        };
        panel.read();
        assert!(panel.prefab.is_none());
        assert!(panel.message.is_some());
    }

    #[test]
    fn the_parts_of_a_root_are_counted() {
        let mut root = gf_world::scene::EntityBlueprint::default();
        assert_eq!(carried_parts(&root), 0);
        root.transform = Some(gf_world::components::Transform25::new());
        root.sprite = Some(gf_world::components::Sprite {
            sheet: gf_core::ids::AssetId::from_path("sprites/thing.ron"),
            frame: 0,
            size: gf_core::fixed::Vec2Fx::new(256, 256),
        });
        assert_eq!(carried_parts(&root), 2);
    }
}
