//! `gf_ui` screens and WCAG readability verification for the vertical slice.

use gf_cellgrid::{CellBuffer, GlyphTable, color::Rgba8};
use gf_input::{ActiveDevice, PromptTable};
use gf_ui::{
    Justify, PromptEntry, SizeMode, StringTable, Theme, UiTree, bar, check_ui_readability, column,
    dialog, label, menu, panel, prompt_bar, row, spacer,
};

use crate::sim::{SliceMode, SliceSim};

/// Builds the [`UiTree`] corresponding to the current [`SliceMode`].
#[must_use]
pub fn build_ui_tree(sim: &SliceSim) -> UiTree {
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
        SliceMode::Battle => build_battle_tree(sim, &mut tree),
        SliceMode::Pause => {
            column()
                .padding(2)
                .justify(Justify::Center)
                .child(
                    panel("Paused")
                        .width(SizeMode::Fixed(30))
                        .height(SizeMode::Fixed(9))
                        .child(
                            menu(["Resume", "Save Game", "Load Game", "Quit"])
                                .tag("pause_menu")
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fill(1)),
                        ),
                )
                .build(&mut tree);
        }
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

fn build_battle_tree(sim: &SliceSim, tree: &mut UiTree) {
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

/// Renders the current vertical-slice UI into a protected [`CellBuffer`].
#[must_use]
pub fn render_slice_ui(sim: &SliceSim, theme: &Theme, cols: u16, rows: u16) -> CellBuffer {
    let mut tree = build_ui_tree(sim);
    let prompts = PromptTable::default_builtin();
    let strings = StringTable::default();
    let glyph_table = GlyphTable::new();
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
pub fn verify_all_screens_readability() -> Result<(), String> {
    let modes = [
        SliceMode::Title,
        SliceMode::Explore,
        SliceMode::Dialog,
        SliceMode::Battle,
        SliceMode::Pause,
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
            let buf = render_slice_ui(&sim, theme, 96, 36);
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
        verify_all_screens_readability().expect("all UI screens must pass WCAG contrast");
    }
}
