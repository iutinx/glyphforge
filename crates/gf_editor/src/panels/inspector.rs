//! Reflected ECS component inspector panel (`docs/architecture.md` §13.6, ADR 0008).

use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_reflect::{FieldAttrs, ReflectValue};
use gf_world::TypeRegistry;
use gf_world::components::Identity;
use gf_world::ecs::{Entity, World};

use crate::command::{CommandStack, EditorCommandCtx, SetComponentFieldCmd};

/// Draws the Inspector panel for the currently selected entity.
pub fn inspector_ui(
    ui: &mut egui::Ui,
    selected: Option<SimId>,
    ctx: &mut EditorCommandCtx<'_>,
    commands: &mut CommandStack,
) {
    let Some(sim_id) = selected else {
        ui.label("Select an entity in Hierarchy to inspect its components.");
        return;
    };

    let Some(entity) = find_entity(ctx.world, sim_id) else {
        ui.colored_label(
            egui::Color32::from_rgb(240, 180, 80),
            format!("Selected entity {sim_id:?} no longer exists."),
        );
        return;
    };

    let inspected = {
        let Some(registry) = ctx.world.get_resource::<TypeRegistry>() else {
            ui.label("TypeRegistry resource is not present.");
            return;
        };
        registry.inspect_entity(ctx.world, entity)
    };

    ui.heading(format!("Entity {sim_id:?}"));
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        for comp in inspected {
            let ReflectValue::Struct(fields) = comp.value else {
                continue;
            };
            egui::CollapsingHeader::new(comp.info.type_name)
                .default_open(true)
                .show(ui, |ui| {
                    egui::Grid::new(format!("insp_{}_{:?}", comp.info.type_name, sim_id))
                        .num_columns(2)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            for (field_name, value) in fields {
                                let attrs = comp
                                    .info
                                    .fields
                                    .iter()
                                    .find(|f| f.name == field_name)
                                    .map_or_else(FieldAttrs::const_default, |f| f.attrs);
                                if attrs.hidden {
                                    continue;
                                }

                                ui.horizontal(|ui| {
                                    ui.label(field_name);
                                    if attrs.affects_sim {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(255, 195, 90),
                                            "[sim]",
                                        )
                                        .on_hover_text("Affects deterministic simulation state");
                                    }
                                });

                                if let Some((new_val, seal)) =
                                    edit_field_value(ui, field_name, &value, attrs)
                                {
                                    let cmd = SetComponentFieldCmd::new(
                                        sim_id,
                                        comp.info.type_name,
                                        field_name,
                                        value,
                                        new_val,
                                        commands.epoch(),
                                    );
                                    if let Err(err) = commands.execute(Box::new(cmd), ctx) {
                                        tracing::warn!(%err, "inspector edit failed");
                                    }
                                    if seal {
                                        commands.seal_merge();
                                    }
                                } else if attrs.readonly {
                                    // `edit_field_value` already rendered disabled UI.
                                }
                                ui.end_row();
                            }
                        });
                });
        }
    });
}

fn find_entity(world: &mut World, sim_id: SimId) -> Option<Entity> {
    let mut query = world.query::<(Entity, &Identity)>();
    query
        .iter(world)
        .find_map(|(entity, id)| (id.0 == sim_id).then_some(entity))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]
fn edit_field_value(
    ui: &mut egui::Ui,
    field_name: &str,
    value: &ReflectValue,
    attrs: FieldAttrs,
) -> Option<(ReflectValue, bool)> {
    let mut edited: Option<(ReflectValue, bool)> = None;
    ui.add_enabled_ui(!attrs.readonly, |ui| match value {
        ReflectValue::Bool(b) => {
            let mut v = *b;
            if ui.checkbox(&mut v, "").changed() {
                edited = Some((ReflectValue::Bool(v), true));
            }
        }
        ReflectValue::I32(i) => {
            let mut v = *i;
            let mut drag = egui::DragValue::new(&mut v)
                .speed(attrs.step.unwrap_or(1.0))
                .range(attrs.min.unwrap_or(-1_000_000.0)..=attrs.max.unwrap_or(1_000_000.0));
            if let Some(u) = attrs.unit {
                drag = drag.suffix(format!(" {u}"));
            }
            let resp = ui.add(drag);
            if resp.changed() {
                edited = Some((
                    ReflectValue::I32(v),
                    resp.drag_stopped() || resp.lost_focus(),
                ));
            } else if resp.drag_stopped() {
                edited = Some((ReflectValue::I32(*i), true));
            }
        }
        ReflectValue::U32(u) => {
            let mut v = *u;
            let drag = egui::DragValue::new(&mut v)
                .speed(attrs.step.unwrap_or(1.0))
                .range(attrs.min.unwrap_or(0.0)..=attrs.max.unwrap_or(1_000_000.0));
            let resp = ui.add(drag);
            if resp.changed() {
                edited = Some((
                    ReflectValue::U32(v),
                    resp.drag_stopped() || resp.lost_focus(),
                ));
            }
        }
        ReflectValue::U16(u) => {
            let mut v = *u;
            let resp = ui.add(
                egui::DragValue::new(&mut v)
                    .speed(attrs.step.unwrap_or(1.0))
                    .range(attrs.min.unwrap_or(0.0)..=attrs.max.unwrap_or(f64::from(u16::MAX))),
            );
            if resp.changed() {
                edited = Some((
                    ReflectValue::U16(v),
                    resp.drag_stopped() || resp.lost_focus(),
                ));
            }
        }
        ReflectValue::U8(u) => {
            let mut v = *u;
            let resp = ui.add(
                egui::DragValue::new(&mut v)
                    .speed(attrs.step.unwrap_or(1.0))
                    .range(attrs.min.unwrap_or(0.0)..=attrs.max.unwrap_or(255.0)),
            );
            if resp.changed() {
                edited = Some((
                    ReflectValue::U8(v),
                    resp.drag_stopped() || resp.lost_focus(),
                ));
            }
        }
        ReflectValue::F32(f) => {
            let mut v = *f;
            let mut drag = egui::DragValue::new(&mut v)
                .speed(attrs.step.unwrap_or(0.05))
                .range(attrs.min.unwrap_or(-10_000.0)..=attrs.max.unwrap_or(10_000.0));
            if let Some(u) = attrs.unit {
                drag = drag.suffix(format!(" {u}"));
            }
            let resp = ui.add(drag);
            if resp.changed() {
                edited = Some((
                    ReflectValue::F32(v),
                    resp.drag_stopped() || resp.lost_focus(),
                ));
            }
        }
        ReflectValue::Vec2Fx(vec) => {
            let mut ux = vec.x as f32 / 256.0;
            let mut uy = vec.y as f32 / 256.0;
            ui.horizontal(|ui| {
                let rx = ui
                    .add(
                        egui::DragValue::new(&mut ux)
                            .speed(1.0 / 32.0)
                            .prefix("x: ")
                            .suffix(" u"),
                    )
                    .on_hover_text(format!("raw fx: ({}, {})", vec.x, vec.y));
                let ry = ui
                    .add(
                        egui::DragValue::new(&mut uy)
                            .speed(1.0 / 32.0)
                            .prefix("y: ")
                            .suffix(" u"),
                    )
                    .on_hover_text(format!("raw fx: ({}, {})", vec.x, vec.y));
                if rx.changed() || ry.changed() {
                    let nx = (ux * 256.0).round() as i32;
                    let ny = (uy * 256.0).round() as i32;
                    let seal = rx.drag_stopped()
                        || rx.lost_focus()
                        || ry.drag_stopped()
                        || ry.lost_focus();
                    edited = Some((ReflectValue::Vec2Fx(Vec2Fx::new(nx, ny)), seal));
                }
            });
        }
        ReflectValue::Rgba8(rgba) => {
            let mut srgba =
                egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
            if ui.color_edit_button_srgba(&mut srgba).changed() {
                edited = Some((
                    ReflectValue::Rgba8([srgba.r(), srgba.g(), srgba.b(), srgba.a()]),
                    true,
                ));
            }
        }
        ReflectValue::OptionRgba8(opt) => {
            // A colour that may be unset: the box turns it on and off, and
            // the button picks the colour when it is on.
            let mut current = *opt;
            let mut on = current.is_some();
            ui.horizontal(|ui| {
                let box_changed = ui.checkbox(&mut on, "on").changed();
                if let Some(rgba) = current.as_mut() {
                    let mut srgba =
                        egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
                    if ui.color_edit_button_srgba(&mut srgba).changed() {
                        *rgba = [srgba.r(), srgba.g(), srgba.b(), srgba.a()];
                    }
                }
                if box_changed {
                    current = on.then_some(current.unwrap_or([0, 0, 0, 255]));
                }
            });
            if current != *opt {
                edited = Some((ReflectValue::OptionRgba8(current), true));
            }
        }
        ReflectValue::Enum { variant, variants } => {
            let mut current = variant.clone();
            egui::ComboBox::from_id_salt(field_name)
                .selected_text(&current)
                .show_ui(ui, |ui| {
                    for &opt in *variants {
                        if ui
                            .selectable_value(&mut current, opt.to_owned(), opt)
                            .changed()
                        {
                            edited = Some((
                                ReflectValue::Enum {
                                    variant: current.clone(),
                                    variants,
                                },
                                true,
                            ));
                        }
                    }
                });
        }
        ReflectValue::AssetId(id) => {
            ui.monospace(id.to_string());
        }
        ReflectValue::SimId(id) => {
            ui.monospace(format!("{id:?}"));
        }
        ReflectValue::OptionSimId(opt) => {
            ui.monospace(format!("{opt:?}"));
        }
        ReflectValue::String(s) => {
            let mut text = s.clone();
            let resp = ui.text_edit_singleline(&mut text);
            if resp.changed() {
                edited = Some((ReflectValue::String(text), resp.lost_focus()));
            }
        }
        ReflectValue::Struct(_) | ReflectValue::List(_) | _ => {
            ui.label("<composite>");
        }
    });
    edited
}
