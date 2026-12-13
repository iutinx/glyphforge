//! Editor console command registry and `tracing` log viewer panel
//! (`docs/architecture.md` §13.5).

use std::collections::BTreeMap;

use gf_core::logging::{LogBuffer, LogLevel};

use crate::command::{
    CommandStack, EditorCommandCtx, SetGlyphizeSettingsCmd, SetGraphicsSettingsCmd,
};

/// Environment actions that console commands can request from the editor shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsoleActions {
    /// Requested viewport mode name (e.g. `"albedo"`, `"lit"`, `"picture"`).
    pub requested_view: Option<String>,
    /// Set to `true` when `reload` is executed.
    pub reload_requested: bool,
}

/// Callback signature for a registered console command.
pub type ConsoleHandler = Box<
    dyn Fn(
            &[&str],
            &mut EditorCommandCtx<'_>,
            &mut CommandStack,
            &mut ConsoleActions,
        ) -> Result<String, String>
        + Send
        + Sync,
>;

/// Registry of text commands executable from the editor Console prompt.
pub struct ConsoleRegistry {
    commands: BTreeMap<&'static str, (&'static str, ConsoleHandler)>,
}

impl Default for ConsoleRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl ConsoleRegistry {
    /// Creates a registry pre-populated with built-in editor commands
    /// (`help`, `clear`, `view`, `set`, `reload`).
    #[allow(clippy::too_many_lines)]
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self {
            commands: BTreeMap::new(),
        };
        reg.register(
            "help",
            "List available console commands",
            |_args, _ctx, _stack, _act| {
                Ok("Commands: help, clear, view <mode>, set <key> <value>, reload".to_owned())
            },
        );
        reg.register(
            "clear",
            "Clear console log buffer",
            |_args, _ctx, _stack, _act| Ok("CLEARED".to_owned()),
        );
        reg.register(
            "view",
            "Switch scene view mode (picture|world|albedo|normal|depth|material|emissive|lit|glow)",
            |args, _ctx, _stack, act| {
                let Some(mode) = args.first() else {
                    return Err("usage: view <picture|world|albedo|normal|depth|material|emissive|lit|glow>".to_owned());
                };
                act.requested_view = Some((*mode).to_ascii_lowercase());
                Ok(format!("Switched view to `{mode}`"))
            },
        );
        reg.register(
            "set",
            "Set a live tuning parameter (e.g. `set hysteresis 0.2`, `set glow 0.8`, `set crt true`)",
            |args, ctx, stack, _act| {
                let [key, val] = args else {
                    return Err("usage: set <hysteresis|glow|intensity|crt|reduce_motion> <value>".to_owned());
                };
                match *key {
                    "hysteresis" => {
                        let v: f32 = val.parse().map_err(|_| format!("invalid float `{val}`"))?;
                        let mut after = *ctx.glyphize_settings;
                        after.hysteresis = v.clamp(0.0, 1.0);
                        stack
                            .execute(
                                Box::new(SetGlyphizeSettingsCmd {
                                    before: *ctx.glyphize_settings,
                                    after,
                                    epoch: stack.epoch(),
                                }),
                                ctx,
                            )
                            .map_err(|e| e.to_string())?;
                        stack.seal_merge();
                        Ok(format!("hysteresis = {:.3}", ctx.glyphize_settings.hysteresis))
                    }
                    "glow" | "glow_strength" => {
                        let v: f32 = val.parse().map_err(|_| format!("invalid float `{val}`"))?;
                        let mut after = ctx.graphics_settings.clone();
                        after.glow_strength = v.clamp(0.0, 4.0);
                        stack
                            .execute(
                                Box::new(SetGraphicsSettingsCmd {
                                    before: ctx.graphics_settings.clone(),
                                    after,
                                    epoch: stack.epoch(),
                                }),
                                ctx,
                            )
                            .map_err(|e| e.to_string())?;
                        stack.seal_merge();
                        Ok(format!("glow_strength = {:.2}", ctx.graphics_settings.glow_strength))
                    }
                    "intensity" | "effects_intensity" => {
                        let v: f32 = val.parse().map_err(|_| format!("invalid float `{val}`"))?;
                        let mut after = ctx.graphics_settings.clone();
                        after.effects_intensity = v.clamp(0.0, 4.0);
                        stack
                            .execute(
                                Box::new(SetGraphicsSettingsCmd {
                                    before: ctx.graphics_settings.clone(),
                                    after,
                                    epoch: stack.epoch(),
                                }),
                                ctx,
                            )
                            .map_err(|e| e.to_string())?;
                        stack.seal_merge();
                        Ok(format!(
                            "effects_intensity = {:.2}",
                            ctx.graphics_settings.effects_intensity
                        ))
                    }
                    "crt" => {
                        let v: bool = val.parse().map_err(|_| format!("invalid bool `{val}`"))?;
                        let mut after = ctx.graphics_settings.clone();
                        after.crt = v;
                        stack
                            .execute(
                                Box::new(SetGraphicsSettingsCmd {
                                    before: ctx.graphics_settings.clone(),
                                    after,
                                    epoch: stack.epoch(),
                                }),
                                ctx,
                            )
                            .map_err(|e| e.to_string())?;
                        stack.seal_merge();
                        Ok(format!("crt = {}", ctx.graphics_settings.crt))
                    }
                    "reduce_motion" => {
                        let v: bool = val.parse().map_err(|_| format!("invalid bool `{val}`"))?;
                        let mut after = ctx.graphics_settings.clone();
                        after.reduce_motion = v;
                        stack
                            .execute(
                                Box::new(SetGraphicsSettingsCmd {
                                    before: ctx.graphics_settings.clone(),
                                    after,
                                    epoch: stack.epoch(),
                                }),
                                ctx,
                            )
                            .map_err(|e| e.to_string())?;
                        stack.seal_merge();
                        Ok(format!("reduce_motion = {}", ctx.graphics_settings.reduce_motion))
                    }
                    other => Err(format!("unknown setting `{other}`")),
                }
            },
        );
        reg.register(
            "reload",
            "Request asset/material reload from disk",
            |_args, _ctx, _stack, act| {
                act.reload_requested = true;
                Ok("Asset reload requested".to_owned())
            },
        );
        reg
    }

    /// Registers or replaces a named console command.
    pub fn register(
        &mut self,
        name: &'static str,
        help: &'static str,
        handler: impl Fn(
            &[&str],
            &mut EditorCommandCtx<'_>,
            &mut CommandStack,
            &mut ConsoleActions,
        ) -> Result<String, String>
        + Send
        + Sync
        + 'static,
    ) {
        self.commands.insert(name, (help, Box::new(handler)));
    }

    /// Executes a command line string and returns its output or error message.
    ///
    /// # Errors
    ///
    /// Returns an error string if the command is unknown or fails validation.
    pub fn execute_line(
        &self,
        line: &str,
        ctx: &mut EditorCommandCtx<'_>,
        stack: &mut CommandStack,
        actions: &mut ConsoleActions,
    ) -> Result<String, String> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some((&cmd, args)) = parts.split_first() else {
            return Ok(String::new());
        };
        let Some((_, handler)) = self.commands.get(cmd) else {
            return Err(format!("unknown command `{cmd}` (try `help`)"));
        };
        handler(args, ctx, stack, actions)
    }

    /// Lists `(name, help)` pairs in alphabetical order.
    #[must_use]
    pub fn list(&self) -> Vec<(&'static str, &'static str)> {
        self.commands
            .iter()
            .map(|(&name, (help, _))| (name, *help))
            .collect()
    }
}

/// UI state and renderer for the docked Console panel.
pub struct ConsolePanel {
    /// Ring buffer receiving `tracing` lines + command outputs.
    pub buffer: LogBuffer,
    /// Command registry.
    pub registry: ConsoleRegistry,
    /// Minimum severity shown.
    pub min_level: LogLevel,
    /// Case-insensitive substring filter.
    pub search: String,
    /// Stick scroll to newest line.
    pub auto_scroll: bool,
    /// Current command prompt input.
    pub input: String,
    history: Vec<String>,
    history_cursor: Option<usize>,
}

impl ConsolePanel {
    /// Creates a new console panel backed by `buffer`.
    #[must_use]
    pub fn new(buffer: LogBuffer) -> Self {
        Self {
            buffer,
            registry: ConsoleRegistry::with_builtins(),
            min_level: LogLevel::Info,
            search: String::new(),
            auto_scroll: true,
            input: String::new(),
            history: Vec::new(),
            history_cursor: None,
        }
    }

    /// Draws the Console panel inside `ui`.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &mut EditorCommandCtx<'_>,
        stack: &mut CommandStack,
        actions: &mut ConsoleActions,
    ) {
        ui.horizontal(|ui| {
            if ui.button("Clear").clicked() {
                self.buffer.clear();
            }
            ui.separator();
            ui.selectable_value(&mut self.min_level, LogLevel::Trace, "All");
            ui.selectable_value(&mut self.min_level, LogLevel::Debug, "Debug+");
            ui.selectable_value(&mut self.min_level, LogLevel::Info, "Info+");
            ui.selectable_value(&mut self.min_level, LogLevel::Warn, "Warn+");
            ui.selectable_value(&mut self.min_level, LogLevel::Error, "Error");
            ui.separator();
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.search);
            ui.checkbox(&mut self.auto_scroll, "Auto-scroll");
        });
        ui.separator();

        let avail_h = (ui.available_height() - 28.0).max(40.0);
        let filter_lower = self.search.to_ascii_lowercase();
        let entries = self.buffer.snapshot();

        egui::ScrollArea::vertical()
            .max_height(avail_h)
            .stick_to_bottom(self.auto_scroll)
            .show(ui, |ui| {
                for entry in &entries {
                    if entry.level < self.min_level {
                        continue;
                    }
                    if !filter_lower.is_empty()
                        && !entry.message.to_ascii_lowercase().contains(&filter_lower)
                    {
                        continue;
                    }
                    let color = match entry.level {
                        LogLevel::Error => egui::Color32::from_rgb(255, 100, 100),
                        LogLevel::Warn => egui::Color32::from_rgb(255, 195, 90),
                        LogLevel::Info => egui::Color32::from_rgb(210, 220, 230),
                        LogLevel::Debug | LogLevel::Trace => egui::Color32::from_rgb(145, 155, 165),
                    };
                    ui.colored_label(
                        color,
                        egui::RichText::new(&entry.message).monospace().size(11.5),
                    );
                }
            });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label(">");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .desired_width(ui.available_width() - 60.0)
                    .hint_text("Type a command (help, view lit, set hysteresis 0.2, reload)"),
            );
            let submit = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                || ui.button("Run").clicked();

            if resp.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::ArrowUp))
                && !self.history.is_empty()
            {
                let next = match self.history_cursor {
                    None => self.history.len() - 1,
                    Some(idx) => idx.saturating_sub(1),
                };
                self.history_cursor = Some(next);
                self.input.clone_from(&self.history[next]);
            } else if resp.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::ArrowDown))
                && let Some(idx) = self.history_cursor
            {
                if idx + 1 < self.history.len() {
                    self.history_cursor = Some(idx + 1);
                    self.input.clone_from(&self.history[idx + 1]);
                } else {
                    self.history_cursor = None;
                    self.input.clear();
                }
            }

            if submit {
                let line = self.input.trim().to_owned();
                if !line.is_empty() {
                    self.history.push(line.clone());
                    self.history_cursor = None;
                    self.buffer.push(LogLevel::Info, format!("> {line}"));
                    match self.registry.execute_line(&line, ctx, stack, actions) {
                        Ok(msg) if msg == "CLEARED" => self.buffer.clear(),
                        Ok(msg) if !msg.is_empty() => self.buffer.push(LogLevel::Info, msg),
                        Ok(_) => {}
                        Err(err) => self.buffer.push(LogLevel::Error, err),
                    }
                    self.input.clear();
                }
                resp.request_focus();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_cellgrid::glyphize::GlyphizeSettings;
    use gf_world::GraphicsSettings;
    use gf_world::ecs::World;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn console_commands_mutate_settings_through_command_stack() {
        let mut world = World::new();
        let mut glyphize = GlyphizeSettings::default();
        let mut graphics = GraphicsSettings::default();
        let mut materials = BTreeMap::new();
        let mut dirty = BTreeSet::new();
        let mut stack = CommandStack::new();
        let mut actions = ConsoleActions::default();
        let reg = ConsoleRegistry::with_builtins();

        let mut ctx = EditorCommandCtx {
            world: &mut world,
            glyphize_settings: &mut glyphize,
            graphics_settings: &mut graphics,
            materials: &mut materials,
            dirty_materials: &mut dirty,
        };

        let out = reg
            .execute_line("set hysteresis 0.30", &mut ctx, &mut stack, &mut actions)
            .expect("set hysteresis");
        assert!(out.contains("0.300"));
        assert!((ctx.glyphize_settings.hysteresis - 0.30).abs() < 1e-6);

        reg.execute_line("view depth", &mut ctx, &mut stack, &mut actions)
            .expect("view depth");
        assert_eq!(actions.requested_view.as_deref(), Some("depth"));

        assert!(stack.undo(&mut ctx).expect("undo console set"));
        assert!((ctx.glyphize_settings.hysteresis - 0.15).abs() < 1e-6);
    }
}
