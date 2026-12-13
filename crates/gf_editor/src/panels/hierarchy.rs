//! Entity hierarchy panel (`docs/architecture.md` §13.4–§13.5).

use gf_core::ids::SimId;
use gf_world::Camera25;
use gf_world::components::{Collider, Identity, Light25, LightKind, Name, Sprite, TileLayer};
use gf_world::ecs::{Entity, World};
use gf_world::sorted_by_identity;

/// State for the docked Hierarchy panel.
#[derive(Default)]
pub struct HierarchyPanel {
    /// Case-insensitive entity/badge filter string.
    pub search: String,
}

impl HierarchyPanel {
    /// Draws the Hierarchy panel inside `ui`.
    pub fn ui(&mut self, ui: &mut egui::Ui, world: &mut World, selected: &mut Option<SimId>) {
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.text_edit_singleline(&mut self.search);
        });
        ui.separator();

        let rows: Vec<(Entity, SimId, String)> = {
            let mut query = world.query::<(Entity, &Identity)>();
            let pairs: Vec<(SimId, Entity)> = query
                .iter(world)
                .map(|(entity, id)| (id.0, entity))
                .collect();
            sorted_by_identity(pairs)
                .into_iter()
                .map(|(sim_id, entity)| {
                    let mut badges = Vec::new();
                    if world.get::<TileLayer>(entity).is_some() {
                        badges.push("TileLayer");
                    }
                    if world.get::<Sprite>(entity).is_some() {
                        badges.push("Sprite");
                    }
                    if let Some(l) = world.get::<Light25>(entity) {
                        badges.push(match l.kind {
                            LightKind::Ambient => "Light: Ambient",
                            LightKind::Point => "Light: Point",
                        });
                    }
                    if world.get::<Collider>(entity).is_some() {
                        badges.push("Collider");
                    }
                    if world.get::<Camera25>(entity).is_some() {
                        badges.push("Camera");
                    }
                    let base = match world.get::<Name>(entity) {
                        Some(name) if !name.0.is_empty() => format!("{} (#{sim_id:?})", name.0),
                        _ => format!("Entity #{sim_id:?}"),
                    };
                    let label = if badges.is_empty() {
                        base
                    } else {
                        format!("{base} [{}]", badges.join(", "))
                    };
                    (entity, sim_id, label)
                })
                .collect()
        };

        let total = rows.len();
        ui.label(format!("{total} entities"));
        ui.separator();

        let filter = self.search.to_ascii_lowercase();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (_entity, sim_id, label) in rows {
                if !filter.is_empty() && !label.to_ascii_lowercase().contains(&filter) {
                    continue;
                }
                let is_selected = *selected == Some(sim_id);
                if ui.selectable_label(is_selected, label).clicked() {
                    *selected = Some(sim_id);
                }
            }
        });
    }
}
