//! `gf_ui` screens and WCAG readability verification for the vertical slice.

use std::collections::BTreeMap;

use gf_cellgrid::{CellBuffer, GlyphTable, color::Rgba8};
use gf_input::{ActiveDevice, PromptTable};
use gf_ui::{
    Justify, PromptEntry, SizeMode, StringTable, Theme, UiTree, bar, check_ui_readability, column,
    dialog, label, menu, panel, prompt_bar, row, spacer,
};
use gf_world::settings::GraphicsSettings;

use crate::settings::{SETTINGS_ROWS, settings_label};
use crate::sim::{SliceMode, SliceSim};

/// Where each menu's cursor was last seen, by tag.
///
/// A tree that is rebuilt every frame forgets its cursor; the game
/// remembers it here and builds the next tree with `.selected()`.
pub type MenuCursors = BTreeMap<String, usize>;

/// The cursor a menu starts at, from where it was last seen.
#[must_use]
pub fn cursor_for(cursors: &MenuCursors, tag: &str) -> usize {
    cursors.get(tag).copied().unwrap_or(0)
}

/// Remembers where a menu's cursor went.
pub fn remember_cursor(cursors: &mut MenuCursors, tag: &str, index: usize) {
    cursors.insert(tag.to_string(), index);
}

/// Builds the [`UiTree`] corresponding to the current [`SliceMode`].
#[must_use]
pub fn build_ui_tree(
    sim: &SliceSim,
    settings: &GraphicsSettings,
    cursors: &MenuCursors,
    rebinding: Option<&str>,
) -> UiTree {
    // The settings screen is built on its own: it shows the live values,
    // not the state of the simulation.
    if sim.mode == SliceMode::Settings {
        return build_settings_tree(settings, cursors, rebinding);
    }
    let mut tree = UiTree::new();
    match sim.mode {
        SliceMode::Title => {
            column()
                .padding(2)
                .gap(1)
                .justify(Justify::Center)
                .child(
                    panel("GLYPHFORGE")
                        .width(SizeMode::Fixed(44))
                        .height(SizeMode::Fixed(9))
                        .gap(1)
                        .child(label("RUINS OUTPOST — VERTICAL SLICE"))
                        .child(label("2.5D ASCII RPG"))
                        .child(
                            menu(["Start Expedition", "Quit"])
                                .tag("title_menu")
                                .selected(cursor_for(cursors, "title_menu"))
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fixed(3)),
                        ),
                )
                .child(
                    prompt_bar(vec![
                        PromptEntry::new("ui.up", "Move"),
                        PromptEntry::new("ui.confirm", "Start"),
                    ])
                    .height(SizeMode::Fixed(1)),
                )
                .build(&mut tree);
        }
        SliceMode::Explore => build_explore_tree(sim, &mut tree),
        SliceMode::Dialog => {
            let line = if sim.dialog_step == 0 {
                "Archivist: The eastern brazier flickers. A Shadow Golem guards the gate."
            } else {
                "Archivist: Take this Glow Potion and strike true when the runes align."
            };
            let root = column()
                .padding(1)
                .gap(1)
                .justify(Justify::End)
                .child(spacer())
                .build(&mut tree);
            let dlg = dialog("Archivist", None, false)
                .height(SizeMode::Fixed(6))
                .child(label(line))
                .build(&mut tree);
            tree.add_child(root, dlg);
        }
        SliceMode::Battle => build_battle_tree(sim, cursors, &mut tree),
        SliceMode::Pause => {
            column()
                .padding(2)
                .justify(Justify::Center)
                .child(
                    panel("Paused")
                        .width(SizeMode::Fixed(30))
                        .height(SizeMode::Fixed(10))
                        .child(
                            menu(["Resume", "Settings", "Save Game", "Load Game", "Quit"])
                                .tag("pause_menu")
                                .selected(cursor_for(cursors, "pause_menu"))
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fill(1)),
                        ),
                )
                .build(&mut tree);
        }
        // Unreachable: the settings screen is returned above.
        SliceMode::Settings => {}
        SliceMode::Victory => {
            column()
                .padding(2)
                .justify(Justify::Center)
                .child(
                    panel("OUTPOST CLEARED")
                        .width(SizeMode::Fixed(46))
                        .height(SizeMode::Fixed(6))
                        .child(label("The Shadow Golem dissolves into quiet embers."))
                        .child(label("Press Enter / South to continue exploring.")),
                )
                .build(&mut tree);
        }
    }
    tree
}

/// The settings screen: one menu row per setting, value included.
#[must_use]
pub fn build_settings_tree(
    settings: &GraphicsSettings,
    cursors: &MenuCursors,
    rebinding: Option<&str>,
) -> UiTree {
    let mut tree = UiTree::new();
    column()
        .padding(2)
        .gap(1)
        .justify(Justify::Center)
        .child(
            panel("Settings")
                .width(SizeMode::Fixed(36))
                .height(SizeMode::Fixed(16))
                .child(
                    menu(SETTINGS_ROWS.map(|row| settings_label(settings, row)))
                        .tag("settings_menu")
                        .selected(cursor_for(cursors, "settings_menu"))
                        .width(SizeMode::Fill(1))
                        .height(SizeMode::Fill(1)),
                ),
        )
        .child(
            // The bar says what the screen is waiting for: while a rebind
            // is open, the next key or button of the player is the binding
            // (docs/architecture.md 12.1).
            match rebinding {
                Some(action) => prompt_bar(vec![PromptEntry::new(
                    "ui.cancel",
                    format!("Press a key or button for {action} (Esc cancels)"),
                )]),
                None => prompt_bar(vec![
                    PromptEntry::new("ui.confirm", "Change"),
                    PromptEntry::new("ui.cancel", "Back"),
                ]),
            }
            .height(SizeMode::Fixed(1)),
        )
        .build(&mut tree);
    tree
}

fn build_explore_tree(sim: &SliceSim, tree: &mut UiTree) {
    column()
        .padding(1)
        .gap(1)
        .child(
            panel("Explorer")
                .width(SizeMode::Fixed(36))
                .height(SizeMode::Fixed(5))
                .child(label(format!(
                    "HP {}/{}  MP {}/{}  Potions {}",
                    sim.player_hp, sim.player_max_hp, sim.player_mp, sim.player_max_mp, sim.potions
                )))
                .child(label(if sim.enemy_defeated {
                    "Objective: Outpost Cleared!"
                } else {
                    "Objective: Talk to Archivist / Confront Golem"
                })),
        )
        .child(spacer())
        .child(
            prompt_bar(vec![
                PromptEntry::new("up", "Move"),
                PromptEntry::new("confirm", "Interact"),
                PromptEntry::new("pause", "Pause"),
            ])
            .height(SizeMode::Fixed(1)),
        )
        .build(tree);
}

fn build_battle_tree(sim: &SliceSim, cursors: &MenuCursors, tree: &mut UiTree) {
    column()
        .padding(1)
        .gap(1)
        .justify(Justify::End)
        .child(
            panel("Shadow Golem")
                .width(SizeMode::Fixed(38))
                .height(SizeMode::Fixed(4))
                .child(bar(
                    u32::from(sim.enemy_hp),
                    u32::from(sim.enemy_max_hp),
                    Some(Rgba8::new(235, 90, 90, 255)),
                )),
        )
        .child(spacer())
        .child(
            panel("Battle Log")
                .height(SizeMode::Fixed(3))
                .child(label(sim.battle_log.clone())),
        )
        .child(
            row()
                .height(SizeMode::Fixed(8))
                .gap(1)
                .child(
                    panel("Command")
                        .width(SizeMode::Fixed(20))
                        .height(SizeMode::Fill(1))
                        .child(
                            menu(["Attack", "Runic Strike", "Potion", "Guard", "Flee"])
                                .tag("battle_menu")
                                .selected(cursor_for(cursors, "battle_menu"))
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fill(1)),
                        ),
                )
                .child(
                    panel("Wanderer")
                        .width(SizeMode::Fill(1))
                        .height(SizeMode::Fill(1))
                        .gap(1)
                        .child(bar(
                            u32::from(sim.player_hp),
                            u32::from(sim.player_max_hp),
                            None,
                        ))
                        .child(bar(
                            u32::from(sim.player_mp),
                            u32::from(sim.player_max_mp),
                            Some(Rgba8::new(96, 180, 255, 255)),
                        ))
                        .child(label(format!("Potions: {}", sim.potions))),
                ),
        )
        .child(
            prompt_bar(vec![
                PromptEntry::new("ui.up", "Select"),
                PromptEntry::new("ui.confirm", "Confirm"),
            ])
            .height(SizeMode::Fixed(1)),
        )
        .build(tree);
}

/// The characters the slice's screens are written with, as a glyph
/// table: the real game renders with the atlas's own table; the tests
/// and the readability checker render with this one, which knows the
/// letters, the digits, the punctuation and the box glyphs the themes
/// draw with, so a snapshot reads as text and a contrast check has
/// something to check.
#[must_use]
pub fn slice_screen_glyph_table() -> GlyphTable {
    let mut table = GlyphTable::new();
    let chars = " abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\
        :%-></()[]+.,!?_'\u{2014}\u{2019}\
        \u{2500}\u{2502}\u{250c}\u{2510}\u{2514}\u{2518}\
        \u{2550}\u{2551}\u{2554}\u{2557}\u{255a}\u{255d}\
        \u{258f}\u{258e}\u{258d}\u{258c}\u{258b}\u{258a}\u{2589}\u{2588}";
    for (idx, ch) in chars.chars().enumerate() {
        table.insert(
            ch,
            gf_cellgrid::GlyphEntry {
                index: u32::try_from(idx).unwrap_or(0),
                cells: 1,
            },
        );
    }
    table
}

/// Renders the current vertical-slice UI into a protected [`CellBuffer`].
#[must_use]
pub fn render_slice_ui(
    sim: &SliceSim,
    settings: &GraphicsSettings,
    theme: &Theme,
    cols: u16,
    rows: u16,
) -> CellBuffer {
    let cursors = MenuCursors::default();
    render_slice_ui_with_cursors(sim, settings, &cursors, theme, cols, rows)
}

/// As [`render_slice_ui`], with menu cursors carried in.
#[must_use]
pub fn render_slice_ui_with_cursors(
    sim: &SliceSim,
    settings: &GraphicsSettings,
    cursors: &MenuCursors,
    theme: &Theme,
    cols: u16,
    rows: u16,
) -> CellBuffer {
    let mut tree = build_ui_tree(sim, settings, cursors, None);
    let prompts = PromptTable::default_builtin();
    let strings = StringTable::default();
    let glyph_table = slice_screen_glyph_table();
    let mut buffer = CellBuffer::new(u32::from(cols), u32::from(rows));
    tree.layout(
        cols,
        rows,
        &strings,
        Some((&prompts, ActiveDevice::default())),
    );
    tree.render(
        &mut buffer,
        &glyph_table,
        theme,
        &strings,
        Some((&prompts, ActiveDevice::default())),
    );
    buffer
}

/// Checks WCAG contrast readability across all [`SliceMode`] screens and themes.
///
/// # Errors
///
/// Returns a descriptive error string if any screen fails readability checks.
pub fn verify_all_screens_readability(settings: &GraphicsSettings) -> Result<(), String> {
    let modes = [
        SliceMode::Title,
        SliceMode::Explore,
        SliceMode::Dialog,
        SliceMode::Battle,
        SliceMode::Pause,
        SliceMode::Settings,
        SliceMode::Victory,
    ];
    let themes = [
        ("default", Theme::default_builtin()),
        ("high_contrast", Theme::high_contrast_builtin()),
    ];

    for (theme_name, theme) in &themes {
        for mode in modes {
            let mut sim = SliceSim::new(1, None);
            sim.mode = mode;
            let buf = render_slice_ui(&sim, settings, theme, 96, 36);
            let report = check_ui_readability(&buf, Rgba8::BLACK, 4.5);
            if !report.passed() {
                return Err(format!(
                    "readability failed for {mode:?} ({theme_name}): {} failing cells",
                    report.failing_cells.len()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_vertical_slice_screens_pass_wcag_readability() {
        verify_all_screens_readability(&GraphicsSettings::default())
            .expect("all UI screens must pass WCAG contrast");
    }

    #[test]
    fn the_settings_screen_shows_every_row_and_the_current_value() {
        let settings = GraphicsSettings::default();
        let mut sim = SliceSim::new(1, None);
        sim.mode = SliceMode::Settings;
        let buf = render_slice_ui(&sim, &settings, &Theme::default_builtin(), 96, 36);
        let text = gf_cellgrid::to_text(&buf, &slice_screen_glyph_table());
        for row in SETTINGS_ROWS {
            assert!(text.contains(&settings_label(&settings, row)), "{text}");
        }
    }

    #[test]
    fn the_settings_screen_shows_the_changed_value() {
        let mut sim = SliceSim::new(1, None);
        sim.mode = SliceMode::Settings;
        let settings = GraphicsSettings {
            crt: true,
            glow_strength: 2.0,
            ..GraphicsSettings::default()
        };
        let buf = render_slice_ui(&sim, &settings, &Theme::default_builtin(), 96, 36);
        let text = gf_cellgrid::to_text(&buf, &slice_screen_glyph_table());
        assert!(text.contains("CRT: On"), "{text}");
        assert!(text.contains("Glow: Blinding"), "{text}");
    }
}
