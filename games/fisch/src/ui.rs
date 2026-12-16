//! `gf_ui` screens and WCAG readability verification for fisch.

use std::collections::BTreeMap;

use gf_cellgrid::{CellBuffer, GlyphTable, color::Rgba8};
use gf_input::{ActiveDevice, PromptTable};
use gf_ui::{
    Justify, PromptEntry, SizeMode, StringTable, Text, Theme, UiTree, check_ui_readability, column,
    label, menu, panel, prompt_bar, row, spacer,
};
use gf_world::settings::GraphicsSettings;

use crate::sim::{FischMode, FischSim};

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

/// Builds the [`UiTree`] for the screen the simulation is on.
#[must_use]
pub fn build_ui_tree(sim: &FischSim, cursors: &MenuCursors) -> UiTree {
    let mut tree = UiTree::new();
    match sim.mode {
        FischMode::Title => {
            column()
                .padding(2)
                .gap(1)
                .justify(Justify::Center)
                .child(
                    panel(Text::key("title.heading"))
                        .width(SizeMode::Fixed(44))
                        .height(SizeMode::Fixed(9))
                        .gap(1)
                        .child(label(Text::key("title.subheading")))
                        .child(
                            menu([Text::key("title.start"), Text::key("title.quit")])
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
        FischMode::Dock => build_dock_tree(sim, &mut tree),
        FischMode::Cast => placeholder(&mut tree, "The rod is out.", "Escape to reel in"),
        FischMode::Wait => placeholder(&mut tree, "Waiting for a bite", "Escape to give up"),
        FischMode::Reel => placeholder(&mut tree, "Reel!", "Keep the marker in the green"),
        FischMode::CatchResult => {
            let caught = sim.last_catch.as_deref().unwrap_or("nothing");
            column()
                .padding(1)
                .gap(1)
                .justify(Justify::End)
                .child(spacer())
                .child(
                    panel("Caught")
                        .width(SizeMode::Fixed(32))
                        .height(SizeMode::Fixed(5))
                        .gap(1)
                        .child(label(caught))
                        .child(
                            prompt_bar(vec![PromptEntry::new("ui.confirm", "Back to the dock")])
                                .height(SizeMode::Fixed(1)),
                        ),
                )
                .build(&mut tree);
        }
        FischMode::Shop | FischMode::Inventory => {
            placeholder(&mut tree, "The shop", "Escape to the dock");
        }
        FischMode::Pause => {
            column()
                .padding(2)
                .gap(1)
                .justify(Justify::Center)
                .child(
                    panel("Paused")
                        .width(SizeMode::Fixed(36))
                        .height(SizeMode::Fixed(8))
                        .gap(1)
                        .child(
                            menu([Text::key("pause.continue"), Text::key("pause.quit")])
                                .tag("pause_menu")
                                .selected(cursor_for(cursors, "pause_menu"))
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fixed(3)),
                        ),
                )
                .build(&mut tree);
        }
    }
    tree
}

/// The dock: the status bar of the fisher, and the hint of what to do.
fn build_dock_tree(sim: &FischSim, tree: &mut UiTree) {
    let coins = sim.coins;
    column()
        .padding(1)
        .gap(1)
        .justify(Justify::End)
        .child(spacer())
        .child(
            row()
                .gap(2)
                .child(label(Text::key("dock.rod")))
                .child(label(format!("tier {}", sim.rod_tier)))
                .child(label(Text::key("dock.money")))
                .child(label(format!("{coins}"))),
        )
        .child(
            prompt_bar(vec![
                PromptEntry::new("cast", Text::key("dock.hint")),
                PromptEntry::new("pause", "Pause"),
            ])
            .height(SizeMode::Fixed(1)),
        )
        .build(tree);
}

/// A screen F1 has not built yet: a panel that says so, and a way back.
fn placeholder(tree: &mut UiTree, title: &str, hint: &str) {
    column()
        .padding(1)
        .gap(1)
        .justify(Justify::End)
        .child(spacer())
        .child(
            panel(title)
                .width(SizeMode::Fixed(40))
                .height(SizeMode::Fixed(5))
                .gap(1)
                .child(label(hint)),
        )
        .build(tree);
}

/// The glyph table of the screens of fisch.
#[must_use]
pub fn fisch_screen_glyph_table() -> GlyphTable {
    let mut table = GlyphTable::new();
    let chars = " abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\
        :%-></()[]+.,!?_'\u{2014}\u{2019}\
        \u{2500}\u{2502}\u{250c}\u{2510}\u{2514}\u{2518}\
        \u{2550}\u{2551}\u{2554}\u{2557}\u{255a}\u{255d}\
        \u{258f}\u{258e}\u{258d}\u{258c}\u{258b}\u{258a}\u{2589}\u{2588}";
    for (index, character) in chars.chars().enumerate() {
        table.insert(
            character,
            gf_cellgrid::GlyphEntry {
                index: u32::try_from(index).unwrap_or(0),
                cells: 1,
            },
        );
    }
    table
}

/// Renders the current screen into a protected [`CellBuffer`].
#[must_use]
pub fn render_fisch_ui(
    sim: &FischSim,
    strings: &StringTable,
    theme: &Theme,
    cols: u16,
    rows: u16,
) -> CellBuffer {
    let cursors = MenuCursors::default();
    render_fisch_ui_with_cursors(sim, strings, &cursors, theme, cols, rows)
}

/// As [`render_fisch_ui`], with the menu cursors carried in.
#[must_use]
pub fn render_fisch_ui_with_cursors(
    sim: &FischSim,
    strings: &StringTable,
    cursors: &MenuCursors,
    theme: &Theme,
    cols: u16,
    rows: u16,
) -> CellBuffer {
    let mut tree = build_ui_tree(sim, cursors);
    let prompts = PromptTable::default_builtin();
    let glyph_table = fisch_screen_glyph_table();
    let mut buffer = CellBuffer::new(u32::from(cols), u32::from(rows));
    let device = ActiveDevice::default();
    tree.layout(cols, rows, strings, Some((&prompts, device)));
    tree.render(
        &mut buffer,
        &glyph_table,
        theme,
        strings,
        Some((&prompts, device)),
    );
    buffer
}

/// Checks WCAG contrast readability across every screen and theme.
///
/// # Errors
///
/// Returns a descriptive error string if any screen fails readability checks.
pub fn verify_all_screens_readability(settings: &GraphicsSettings) -> Result<(), String> {
    let modes = [
        FischMode::Title,
        FischMode::Dock,
        FischMode::Cast,
        FischMode::Wait,
        FischMode::Reel,
        FischMode::CatchResult,
        FischMode::Shop,
        FischMode::Inventory,
        FischMode::Pause,
    ];
    let themes = [
        ("default", Theme::default_builtin()),
        ("high_contrast", Theme::high_contrast_builtin()),
    ];
    let strings = StringTable::default();

    for (theme_name, theme) in &themes {
        for mode in modes {
            let mut sim = FischSim::new(1);
            sim.mode = mode;
            let buffer = render_fisch_ui(&sim, &strings, theme, 96, 36);
            let report = check_ui_readability(&buffer, Rgba8::BLACK, 4.5);
            if !report.passed() {
                return Err(format!(
                    "readability failed for {mode:?} ({theme_name}): {} failing cells",
                    report.failing_cells.len()
                ));
            }
        }
    }
    let _ = settings;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strings of the project, read from its file the way the loader
    /// reads them, so the screens are checked with the text they show.
    fn strings() -> StringTable {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/strings/en.strings.ron");
        let bytes = std::fs::read(path).expect("the strings are there");
        let file: gf_ui::StringTableFile = ron::de::from_bytes(&bytes).expect("the strings parse");
        StringTable::from_file(file)
    }

    #[test]
    fn every_fisch_screen_passes_wcag_readability() {
        verify_all_screens_readability(&GraphicsSettings::default())
            .expect("all UI screens must pass WCAG contrast");
    }

    #[test]
    fn the_title_shows_the_heading_and_the_two_choices() {
        let sim = FischSim::new(1);
        let buffer = render_fisch_ui(&sim, &strings(), &Theme::default_builtin(), 96, 36);
        let text = gf_cellgrid::to_text(&buffer, &fisch_screen_glyph_table());
        assert!(text.contains("FISCH"), "{text}");
        assert!(text.contains("Start fishing"), "{text}");
        assert!(text.contains("Quit"), "{text}");
    }

    #[test]
    fn the_dock_shows_the_rod_and_the_coins() {
        let mut sim = FischSim::new(1);
        sim.mode = FischMode::Dock;
        sim.coins = 12;
        let buffer = render_fisch_ui(&sim, &strings(), &Theme::default_builtin(), 96, 36);
        let text = gf_cellgrid::to_text(&buffer, &fisch_screen_glyph_table());
        assert!(text.contains("Rod"), "{text}");
        assert!(text.contains("Coins"), "{text}");
        assert!(text.contains("12"), "{text}");
    }
}
