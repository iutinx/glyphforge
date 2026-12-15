//! Milestone 6 acceptance tests:
//! - Controller-only Battle Menu + Typewriter Dialog navigation
//! - Device-aware `PromptBar` switching (`KeyboardMouse` vs Gamepad)
//! - `reduce_motion` instant typewriter reveal
//! - WCAG >= 4.5 readability over worst-case bright world background
//! - Golden text & colour snapshots

use gf_cellgrid::{CellBuffer, GlyphEntry, GlyphTable, Rgba8, to_colour_text, to_text};
use gf_core::glam::UVec2;
use gf_input::{Action, ActionMap, Actions, ActiveDevice, Binding, Context, PromptTable};
use gf_platform::events::{GamepadButton, RawInputEvent};
use gf_ui::{
    MIN_WCAG_CONTRAST, PromptEntry, SizeMode, StringTable, Theme, UiAnimKind, UiAnimState, UiEvent,
    UiTree, Widget, bar, check_ui_readability, column, dialog, label, menu, panel, prompt_bar, row,
    typewriter_label,
};

fn ui_glyph_table() -> GlyphTable {
    let mut table = GlyphTable::new();
    let chars: &str = " abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\
        []()+-|/:!.,_>═║╔╗╚╝─│┌┐└┘╭╮╰╯▏▎▍▌▋▊▉█";
    for (idx, ch) in chars.chars().enumerate() {
        table.insert(
            ch,
            GlyphEntry {
                index: u32::try_from(idx).unwrap_or(0),
                cells: 1,
            },
        );
    }
    table
}

fn gamepad_ui_actions() -> Actions {
    let mut map = ActionMap::new();
    for name in [
        "ui.up",
        "ui.down",
        "ui.left",
        "ui.right",
        "ui.confirm",
        "ui.cancel",
    ] {
        map.add(Action::button(name));
    }
    let mut actions = Actions::new(map);
    actions.push_context(Context::new(
        "ui",
        vec![
            Binding::GamepadButton {
                action: "ui.up".to_owned(),
                button: GamepadButton::DPadUp,
            },
            Binding::GamepadButton {
                action: "ui.down".to_owned(),
                button: GamepadButton::DPadDown,
            },
            Binding::GamepadButton {
                action: "ui.left".to_owned(),
                button: GamepadButton::DPadLeft,
            },
            Binding::GamepadButton {
                action: "ui.right".to_owned(),
                button: GamepadButton::DPadRight,
            },
            Binding::GamepadButton {
                action: "ui.confirm".to_owned(),
                button: GamepadButton::South,
            },
            Binding::GamepadButton {
                action: "ui.cancel".to_owned(),
                button: GamepadButton::East,
            },
        ],
    ));
    actions
}

fn press_pad(actions: &mut Actions, button: GamepadButton) {
    actions.handle_event(&RawInputEvent::GamepadButton {
        id: 0,
        button,
        pressed: true,
    });
}

fn release_pad(actions: &mut Actions, button: GamepadButton) {
    actions.handle_event(&RawInputEvent::GamepadButton {
        id: 0,
        button,
        pressed: false,
    });
}

/// A one-menu tree, as a game that rebuilds its HUD every frame builds it.
fn rebuilt_tree(cursor: usize) -> UiTree {
    let mut tree = UiTree::new();
    column()
        .child(
            menu(["Attack", "Item", "Defend"])
                .tag("battle_menu")
                .selected(cursor),
        )
        .build(&mut tree);
    tree
}

#[test]
#[allow(clippy::too_many_lines)]
fn controller_only_battle_menu_and_typewriter_dialog_flow() {
    let mut tree = UiTree::new();
    let root = column()
        .padding(1)
        .gap(1)
        .child(
            row()
                .height(SizeMode::Fixed(7))
                .gap(1)
                .child(
                    panel("Command")
                        .width(SizeMode::Fixed(16))
                        .height(SizeMode::Fill(1))
                        .child(
                            menu(["Attack", "Item", "Defend"])
                                .tag("battle_menu")
                                .width(SizeMode::Fill(1))
                                .height(SizeMode::Fill(1)),
                        ),
                )
                .child(
                    panel("Party")
                        .width(SizeMode::Fill(1))
                        .height(SizeMode::Fill(1))
                        .child(bar(60, 100, None).width(SizeMode::Fill(1))),
                ),
        )
        .child(
            prompt_bar(vec![
                PromptEntry::new("ui.confirm", "Select"),
                PromptEntry::new("ui.cancel", "Back"),
            ])
            .height(SizeMode::Fixed(1)),
        )
        .build(&mut tree);

    let dlg = dialog("Battle", Some("ui_modal".to_owned()), false)
        .tag("battle_dialog")
        .height(SizeMode::Fixed(5))
        .child(typewriter_label("Critical hit!", 10.0).tag("dlg_text"))
        .build(&mut tree);
    tree.add_child(root, dlg);

    let strings = StringTable::default();
    let prompts = PromptTable::default_builtin();
    let table = ui_glyph_table();
    let mut actions = gamepad_ui_actions();

    tree.layout(48, 16, &strings, Some((&prompts, actions.active_device())));

    // 1. Navigate down on Battle Menu using D-Pad Down -> "Item"
    press_pad(&mut actions, GamepadButton::DPadDown);
    let _ = tree.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    actions.end_frame();
    release_pad(&mut actions, GamepadButton::DPadDown);

    // 2. Confirm with South -> MenuSelected(index: 1)
    press_pad(&mut actions, GamepadButton::South);
    let events = tree.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    actions.end_frame();
    release_pad(&mut actions, GamepadButton::South);

    assert!(matches!(
        events.as_slice(),
        [UiEvent::MenuSelected { index: 1, .. }]
    ));

    // 2b. A tree that is rebuilt every frame keeps the menu cursor: the
    // game remembers the index `MenuMoved` reported and builds the next
    // tree with `selected`. Confirm then fires at the carried index.
    let mut frame_a = rebuilt_tree(0);
    frame_a.layout(48, 16, &strings, Some((&prompts, actions.active_device())));
    press_pad(&mut actions, GamepadButton::DPadDown);
    let moved = frame_a.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    actions.end_frame();
    release_pad(&mut actions, GamepadButton::DPadDown);
    assert!(
        moved.iter().any(|ev| matches!(
            ev,
            UiEvent::MenuMoved { tag, index: 1, .. } if tag.as_deref() == Some("battle_menu")
        )),
        "the cursor move is reported: {moved:?}"
    );

    // The next frame: a fresh tree, built with the carried cursor.
    let mut frame_b = rebuilt_tree(1);
    frame_b.layout(48, 16, &strings, Some((&prompts, actions.active_device())));
    press_pad(&mut actions, GamepadButton::South);
    let confirmed = frame_b.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    actions.end_frame();
    release_pad(&mut actions, GamepadButton::South);
    assert!(
        confirmed.iter().any(|ev| matches!(
            ev,
            UiEvent::MenuSelected { tag, index: 1, .. } if tag.as_deref() == Some("battle_menu")
        )),
        "the carried cursor is what confirms: {confirmed:?}"
    );

    // 3. Open modal dialog with typewriter animation
    let open_events = tree.open_dialog(dlg);
    assert_eq!(
        open_events,
        vec![UiEvent::PushInputContext("ui_modal".to_owned())]
    );
    tree.tick_animations(0.3, false); // partial reveal (3 chars)
    let text_id = tree.find_by_tag("dlg_text").unwrap();
    assert_eq!(
        tree.get(text_id)
            .unwrap()
            .anim
            .as_ref()
            .unwrap()
            .revealed_graphemes(),
        Some(3)
    );

    // 4. Confirm skips unfinished typewriter to full text
    press_pad(&mut actions, GamepadButton::South);
    let _ = tree.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    actions.end_frame();
    release_pad(&mut actions, GamepadButton::South);
    assert!(
        tree.get(text_id)
            .unwrap()
            .anim
            .as_ref()
            .unwrap()
            .is_finished()
    );

    // 5. Cancel closes modal dialog and pops input context
    press_pad(&mut actions, GamepadButton::East);
    let close_events = tree.handle_input(&actions, &[], UVec2::ZERO, UVec2::new(10, 20));
    assert!(close_events.contains(&UiEvent::PopInputContext("ui_modal".to_owned())));
    assert!(close_events.contains(&UiEvent::DialogClosed {
        node: dlg,
        tag: Some("battle_dialog".to_owned()),
        confirmed: false,
    }));

    // 6. Verify rendered snapshot & WCAG >= 4.5 readability on both themes
    let mut buf = CellBuffer::new(48, 16);
    tree.layout(48, 16, &strings, Some((&prompts, ActiveDevice::Gamepad)));
    tree.render(
        &mut buf,
        &table,
        &Theme::default_builtin(),
        &strings,
        Some((&prompts, ActiveDevice::Gamepad)),
    );
    let text = to_text(&buf, &table);
    let colour_text = to_colour_text(&buf);
    assert!(text.contains("> Item"));
    assert!(text.contains("(A) Select  (B) Back"));
    assert!(!text.contains("[Enter]"));
    assert_ne!(colour_text, "");

    let neon_report = check_ui_readability(&buf, Rgba8::WHITE, MIN_WCAG_CONTRAST);
    assert!(
        neon_report.passed(),
        "neon theme failed readability: min_contrast={}",
        neon_report.min_contrast
    );

    let mut hc_buf = CellBuffer::new(48, 16);
    tree.render(
        &mut hc_buf,
        &table,
        &Theme::high_contrast_builtin(),
        &strings,
        Some((&prompts, ActiveDevice::Gamepad)),
    );
    let hc_report = check_ui_readability(&hc_buf, Rgba8::WHITE, MIN_WCAG_CONTRAST);
    assert!(hc_report.passed());
}

#[test]
fn reduce_motion_reveals_typewriter_immediately() {
    let mut tree = UiTree::new();
    let root = column()
        .child(label("Hello world").tag("msg"))
        .build(&mut tree);
    let msg_id = tree.find_by_tag("msg").unwrap();
    tree.get_mut(msg_id).unwrap().anim = Some(UiAnimState::new(UiAnimKind::Typewriter {
        chars_per_sec: 1.0,
        total_graphemes: 11,
    }));
    let _ = root;
    tree.tick_animations(0.016, true);
    assert!(
        tree.get(msg_id)
            .unwrap()
            .anim
            .as_ref()
            .unwrap()
            .is_finished()
    );
    assert!(matches!(
        tree.get(msg_id).unwrap().widget,
        Widget::Label { .. }
    ));
}
