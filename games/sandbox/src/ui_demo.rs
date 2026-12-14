//! Interactive Battle Menu + Party Status + Typewriter Dialog UI demo
//! overlaid onto the sandbox's protected cell layer.

use gf_cellgrid::Rgba8;
use gf_ui::{
    Justify, NodeId, PromptEntry, SizeMode, UiAnimKind, UiAnimState, UiEvent, UiState, UiTree, bar,
    column, dialog, label, menu, panel, prompt_bar, row, spacer, typewriter_label,
};

/// Builds the Battle Menu + Party Status + Modal Dialog [`UiTree`].
#[must_use]
pub fn build_battle_demo_tree() -> (UiTree, NodeId) {
    let mut tree = UiTree::new();

    let root = column()
        .padding(1)
        .gap(1)
        .justify(Justify::End)
        .child(spacer())
        .child(
            row()
                .height(SizeMode::Fixed(8))
                .gap(1)
                .child(
                    panel("Command")
                        .tag("command_panel")
                        .width(SizeMode::Fixed(18))
                        .height(SizeMode::Fill(1))
                        .child(
                            menu(["Attack", "Item", "Defend", "Flee"])
                                .tag("battle_menu")
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fill(1)),
                        ),
                )
                .child(
                    panel("Party")
                        .tag("party_panel")
                        .width(SizeMode::Fill(1))
                        .height(SizeMode::Fill(1))
                        .gap(1)
                        .child(
                            row()
                                .height(SizeMode::Fixed(1))
                                .gap(1)
                                .child(label("Wanderer").width(SizeMode::Fixed(10)))
                                .child(bar(84, 100, None).width(SizeMode::Fill(1))),
                        )
                        .child(
                            row()
                                .height(SizeMode::Fixed(1))
                                .gap(1)
                                .child(label("Lantern").width(SizeMode::Fixed(10)))
                                .child(
                                    bar(28, 100, Some(Rgba8::new(255, 180, 84, 255)))
                                        .width(SizeMode::Fill(1)),
                                ),
                        ),
                ),
        )
        .child(
            prompt_bar(vec![
                PromptEntry::new("ui.up", "Move"),
                PromptEntry::new("ui.confirm", "Select"),
                PromptEntry::new("ui.cancel", "Close"),
            ])
            .height(SizeMode::Fixed(1)),
        )
        .build(&mut tree);

    let dlg = dialog("Battle Log", Some("ui_modal".to_owned()), false)
        .tag("battle_dialog")
        .height(SizeMode::Fixed(6))
        .child(
            typewriter_label("Wanderer strikes the Shadow Slime for 24 damage!", 28.0)
                .tag("dialog_text"),
        )
        .build(&mut tree);
    tree.add_child(root, dlg);

    (tree, dlg)
}

/// Processes emitted [`UiEvent`]s for the battle demo (e.g. opening the
/// typewriter dialog when a battle command is selected).
pub fn handle_demo_events(ui: &mut UiState, dialog_id: NodeId, events: &[UiEvent]) {
    for ev in events {
        if let UiEvent::MenuSelected { tag, index, .. } = ev
            && tag.as_deref() == Some("battle_menu")
        {
            let msg = match index {
                0 => "Wanderer strikes the Shadow Slime for 24 damage!",
                1 => "Used Glow Potion! Restored 35 HP.",
                2 => "Wanderer braces behind a glyphic ward.",
                _ => "Escaped safely into the glowing ruins!",
            };
            if let Some(text_id) = ui.tree.find_by_tag("dialog_text")
                && let Some(node) = ui.tree.get_mut(text_id)
            {
                let total = gf_ui::grapheme_count(msg);
                node.widget = gf_ui::Widget::Label {
                    text: gf_ui::Text::literal(msg),
                    align: gf_ui::TextAlign::Left,
                    wrap: true,
                    fg: None,
                    bold: false,
                };
                node.anim = Some(UiAnimState::new(UiAnimKind::Typewriter {
                    chars_per_sec: 28.0,
                    total_graphemes: total,
                }));
            }
            ui.tree.open_dialog(dialog_id);
        }
    }
}
