//! Retained UI widget tree, layout pass, input routing, and cell rendering.

use gf_cellgrid::{CellBuffer, GlyphTable};
use gf_core::glam::UVec2;
use gf_input::{Actions, ActiveDevice, PromptTable};
use gf_platform::events::{MouseButton, NamedKey, RawInputEvent};

use crate::anim::UiAnimState;
use crate::canvas::{Rect, UiCanvas};
use crate::events::{NodeId, UiEvent};
use crate::focus::{FocusCandidate, FocusDir, FocusOverrides, FocusState, find_next_focus};
use crate::layout::{Edges, LayoutNode, LayoutStyle, solve_layout};
use crate::text::StringTable;
use crate::theme::Theme;
use crate::widgets::{Widget, render_widget, resolve_tooltip_rect};

/// A single node inside [`UiTree`].
#[derive(Clone, Debug)]
pub struct UiNode {
    /// Node identifier.
    pub id: NodeId,
    /// Optional caller-assigned tag returned in [`UiEvent`]s.
    pub tag: Option<String>,
    /// Widget payload.
    pub widget: Widget,
    /// Flexbox layout style.
    pub layout: LayoutStyle,
    /// Computed integer cell rectangle from the latest layout pass.
    pub rect: Rect,
    /// Whether the node is visible and participates in layout/focus/render.
    pub visible: bool,
    /// Child node indices.
    pub children: Vec<usize>,
    /// Explicit directional focus overrides.
    pub focus_overrides: FocusOverrides,
    /// Optional active animation.
    pub anim: Option<UiAnimState>,
}

/// Wrapper slice implementing [`LayoutNode`] with access to string/prompt tables.
struct LayoutView<'a> {
    nodes: &'a [UiNode],
    strings: &'a StringTable,
    prompts: Option<(&'a PromptTable, ActiveDevice)>,
}

struct NodeRef<'a> {
    idx: usize,
    view: &'a LayoutView<'a>,
}

impl LayoutNode for NodeRef<'_> {
    fn style(&self) -> LayoutStyle {
        self.view.nodes[self.idx].layout
    }

    fn children(&self) -> &[usize] {
        &self.view.nodes[self.idx].children
    }

    fn intrinsic_size(&self, max_w: u16) -> (u16, u16) {
        self.view.nodes[self.idx]
            .widget
            .intrinsic_size(max_w, self.view.strings, self.view.prompts)
    }

    fn is_visible(&self) -> bool {
        let n = &self.view.nodes[self.idx];
        if !n.visible {
            return false;
        }
        !matches!(n.widget, Widget::Dialog { open: false, .. })
    }
}

/// Retained UI widget tree (`docs/architecture.md` §10.1).
#[derive(Clone, Debug, Default)]
pub struct UiTree {
    nodes: Vec<UiNode>,
    root: Option<usize>,
    focus: FocusState,
    last_viewport: Rect,
}

impl UiTree {
    /// Creates an empty [`UiTree`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a node and returns its [`NodeId`]. The first node becomes root if unset.
    pub fn add_node(&mut self, widget: Widget, layout: LayoutStyle) -> NodeId {
        let idx = self.nodes.len();
        let id = NodeId(u32::try_from(idx).unwrap_or(u32::MAX));
        self.nodes.push(UiNode {
            id,
            tag: None,
            widget,
            layout,
            rect: Rect::default(),
            visible: true,
            children: Vec::new(),
            focus_overrides: FocusOverrides::default(),
            anim: None,
        });
        if self.root.is_none() {
            self.root = Some(idx);
        }
        id
    }

    /// Attaches `child` as a child of `parent`.
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        let p = parent.0 as usize;
        let c = child.0 as usize;
        if p < self.nodes.len() && c < self.nodes.len() {
            self.nodes[p].children.push(c);
        }
    }

    /// Sets the root node.
    pub fn set_root(&mut self, root: NodeId) {
        if (root.0 as usize) < self.nodes.len() {
            self.root = Some(root.0 as usize);
        }
    }

    /// Returns a reference to node `id`.
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&UiNode> {
        self.nodes.get(id.0 as usize)
    }

    /// Returns a mutable reference to node `id`.
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut UiNode> {
        self.nodes.get_mut(id.0 as usize)
    }

    /// Finds the first node matching `tag`.
    #[must_use]
    pub fn find_by_tag(&self, tag: &str) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|n| n.tag.as_deref() == Some(tag))
            .map(|n| n.id)
    }

    /// Current focus state.
    #[must_use]
    pub fn focus(&self) -> &FocusState {
        &self.focus
    }

    /// Sets keyboard/gamepad focus to `id`.
    pub fn set_focus(&mut self, id: Option<NodeId>) {
        self.focus.focused = id;
    }

    /// Opens a modal [`Widget::Dialog`] node, trapping focus inside it and
    /// emitting [`UiEvent::PushInputContext`] if configured.
    pub fn open_dialog(&mut self, dialog_id: NodeId) -> Vec<UiEvent> {
        let mut events = Vec::new();
        let idx = dialog_id.0 as usize;
        if let Some(node) = self.nodes.get_mut(idx)
            && let Widget::Dialog {
                open,
                input_context,
                ..
            } = &mut node.widget
        {
            *open = true;
            node.visible = true;
            self.focus.modal_root = Some(dialog_id);
            if let Some(ctx) = input_context {
                events.push(UiEvent::PushInputContext(ctx.clone()));
            }
            self.ensure_valid_focus();
        }
        events
    }

    /// Closes a modal [`Widget::Dialog`] node, releasing the focus trap.
    pub fn close_dialog(&mut self, dialog_id: NodeId, confirmed: bool) -> Vec<UiEvent> {
        let mut events = Vec::new();
        let idx = dialog_id.0 as usize;
        if let Some(node) = self.nodes.get_mut(idx)
            && let Widget::Dialog {
                open,
                input_context,
                ..
            } = &mut node.widget
        {
            *open = false;
            if self.focus.modal_root == Some(dialog_id) {
                self.focus.modal_root = None;
            }
            if let Some(ctx) = input_context {
                events.push(UiEvent::PopInputContext(ctx.clone()));
            }
            events.push(UiEvent::DialogClosed {
                node: dialog_id,
                tag: node.tag.clone(),
                confirmed,
            });
            self.ensure_valid_focus();
        }
        events
    }

    /// Runs the integer cell layout pass for viewport `(cols, rows)`.
    pub fn layout(
        &mut self,
        cols: u16,
        rows: u16,
        strings: &StringTable,
        prompts: Option<(&PromptTable, ActiveDevice)>,
    ) {
        let viewport = Rect::new(0, 0, cols, rows);
        self.last_viewport = viewport;
        let Some(root_idx) = self.root else {
            return;
        };
        let mut out = vec![Rect::default(); self.nodes.len()];
        {
            let view = LayoutView {
                nodes: &self.nodes,
                strings,
                prompts,
            };
            let refs: Vec<NodeRef<'_>> = (0..self.nodes.len())
                .map(|idx| NodeRef { idx, view: &view })
                .collect();
            solve_layout(&refs, root_idx, viewport, &mut out);
        }
        for (i, rect) in out.into_iter().enumerate() {
            self.nodes[i].rect = rect;
        }
        // Resolve auto-flipped tooltip positions against viewport bounds.
        for node in &mut self.nodes {
            if let Widget::Tooltip {
                anchor, preferred, ..
            } = &node.widget
            {
                let (tw, th) = node.widget.intrinsic_size(cols, strings, prompts);
                node.rect = resolve_tooltip_rect(*anchor, *preferred, tw, th, viewport);
            }
        }
        self.ensure_valid_focus();
    }

    /// Advances all node animations by `dt_secs`, honoring `reduce_motion`.
    pub fn tick_animations(&mut self, dt_secs: f32, reduce_motion: bool) {
        for node in &mut self.nodes {
            if let Some(anim) = &mut node.anim {
                anim.tick(dt_secs, reduce_motion);
            }
        }
    }

    /// Advances all node animations using [`gf_world::GraphicsSettings::reduce_motion`].
    pub fn tick_with_settings(&mut self, dt_secs: f32, settings: &gf_world::GraphicsSettings) {
        self.tick_animations(dt_secs, settings.reduce_motion);
    }

    /// Hit-tests `(col, row)` against visible focusable nodes inside the active focus scope.
    #[must_use]
    pub fn hit_test(&self, col: u16, row: u16) -> Option<NodeId> {
        let candidates = self.focus_candidates();
        candidates
            .into_iter()
            .rev()
            .find(|c| c.rect.contains(col, row))
            .map(|c| c.id)
    }

    /// Routes mapped actions and raw mouse/text events into widget state and [`UiEvent`]s.
    pub fn handle_input(
        &mut self,
        actions: &Actions,
        raw_events: &[RawInputEvent],
        grid_origin_px: UVec2,
        cell_px: UVec2,
    ) -> Vec<UiEvent> {
        let mut events = Vec::new();
        self.ensure_valid_focus();

        // 1. Mouse hover, click, and text input from raw events.
        for ev in raw_events {
            match ev {
                RawInputEvent::MouseMoved { x, y } => {
                    if let Some((col, row)) = px_to_cell(*x, *y, grid_origin_px, cell_px) {
                        let hit = self.hit_test(col, row);
                        self.focus.hovered = hit;
                        if let Some(id) = hit {
                            self.focus.focused = Some(id);
                        }
                    }
                }
                RawInputEvent::MouseButton {
                    button: MouseButton::Left,
                    pressed: true,
                } => {
                    if let Some(id) = self.focus.hovered {
                        self.focus.focused = Some(id);
                        self.activate_focused(&mut events);
                    }
                }
                RawInputEvent::MouseScroll { y, .. } => {
                    if *y != 0.0 {
                        let delta = if *y > 0.0 { -1isize } else { 1isize };
                        self.scroll_hovered(delta);
                    }
                }
                RawInputEvent::Key {
                    key,
                    pressed: true,
                    text,
                    ..
                } => {
                    if let Some(focused_id) = self.focus.focused {
                        self.handle_text_input_key(focused_id, *key, *text, &mut events);
                    }
                }
                _ => {}
            }
        }

        // 2. Controller / keyboard UI navigation actions.
        if actions.just_pressed("ui.up") {
            self.navigate_dir(FocusDir::Up, &mut events);
        }
        if actions.just_pressed("ui.down") {
            self.navigate_dir(FocusDir::Down, &mut events);
        }
        if actions.just_pressed("ui.left") {
            self.navigate_dir(FocusDir::Left, &mut events);
        }
        if actions.just_pressed("ui.right") {
            self.navigate_dir(FocusDir::Right, &mut events);
        }
        if actions.just_pressed("ui.tab_next") {
            self.cycle_tabs(1, &mut events);
        }
        if actions.just_pressed("ui.tab_prev") {
            self.cycle_tabs(-1, &mut events);
        }
        if actions.just_pressed("ui.confirm") {
            self.activate_focused(&mut events);
        }
        if actions.just_pressed("ui.cancel")
            && let Some(modal_id) = self.focus.modal_root
        {
            events.extend(self.close_dialog(modal_id, false));
        }

        events
    }

    /// Renders the entire visible tree into `buffer`.
    pub fn render(
        &self,
        buffer: &mut CellBuffer,
        glyph_table: &GlyphTable,
        theme: &Theme,
        strings: &StringTable,
        prompts: Option<(&PromptTable, ActiveDevice)>,
    ) {
        let Some(root_idx) = self.root else {
            return;
        };
        let mut canvas = UiCanvas::new(buffer, glyph_table);
        canvas.set_protected(theme.protected);
        self.render_node(root_idx, &mut canvas, theme, strings, prompts, glyph_table);
    }

    fn render_node(
        &self,
        idx: usize,
        canvas: &mut UiCanvas<'_>,
        theme: &Theme,
        strings: &StringTable,
        prompts: Option<(&PromptTable, ActiveDevice)>,
        glyph_table: &GlyphTable,
    ) {
        let node = &self.nodes[idx];
        if !node.visible {
            return;
        }
        if matches!(node.widget, Widget::Dialog { open: false, .. }) {
            return;
        }
        let focused = self.focus.focused == Some(node.id);
        let revealed = node.anim.as_ref().and_then(UiAnimState::revealed_graphemes);
        render_widget(
            &node.widget,
            node.rect,
            focused,
            revealed,
            canvas,
            theme,
            strings,
            prompts,
            glyph_table,
        );

        let clip_children = matches!(node.widget, Widget::Panel { .. } | Widget::Scroll { .. });
        if clip_children {
            let pad = node.layout.padding;
            canvas.push_clip(node.rect.inset(pad.top, pad.right, pad.bottom, pad.left));
        }
        for &child in &node.children {
            self.render_node(child, canvas, theme, strings, prompts, glyph_table);
        }
        if clip_children {
            canvas.pop_clip();
        }
    }

    fn focus_candidates(&self) -> Vec<FocusCandidate> {
        let mut out = Vec::new();
        let start = self
            .focus
            .modal_root
            .map_or(self.root, |id| Some(id.0 as usize));
        if let Some(root_idx) = start {
            self.collect_focus_candidates(root_idx, &mut out);
        }
        out
    }

    fn collect_focus_candidates(&self, idx: usize, out: &mut Vec<FocusCandidate>) {
        let node = &self.nodes[idx];
        if !node.visible {
            return;
        }
        if let Widget::Dialog { open: false, .. } = node.widget {
            return;
        }
        if node.widget.is_focusable() {
            out.push(FocusCandidate {
                id: node.id,
                rect: node.rect,
                overrides: node.focus_overrides,
            });
        }
        for &c in &node.children {
            self.collect_focus_candidates(c, out);
        }
    }

    fn ensure_valid_focus(&mut self) {
        let candidates = self.focus_candidates();
        if let Some(curr) = self.focus.focused
            && candidates.iter().any(|c| c.id == curr)
        {
            return;
        }
        self.focus.focused = candidates.first().map(|c| c.id);
    }

    fn navigate_dir(&mut self, dir: FocusDir, events: &mut Vec<UiEvent>) {
        if let Some(id) = self.focus.focused {
            let idx = id.0 as usize;
            if let Some(node) = self.nodes.get_mut(idx) {
                match &mut node.widget {
                    Widget::Menu {
                        items,
                        selected,
                        scroll,
                        wrap_around,
                    } if matches!(dir, FocusDir::Up | FocusDir::Down) => {
                        if move_menu_cursor(items, selected, *wrap_around, dir == FocusDir::Down) {
                            let h = usize::from(node.rect.h.max(1));
                            if *selected < *scroll {
                                *scroll = *selected;
                            } else if *selected >= *scroll + h {
                                *scroll = *selected + 1 - h;
                            }
                            events.push(UiEvent::MenuMoved {
                                node: id,
                                tag: node.tag.clone(),
                                index: *selected,
                            });
                            return;
                        }
                    }
                    Widget::Grid {
                        cols,
                        rows,
                        cursor_col,
                        cursor_row,
                        ..
                    } => {
                        let moved = match dir {
                            FocusDir::Up if *cursor_row > 0 => {
                                *cursor_row -= 1;
                                true
                            }
                            FocusDir::Down if *cursor_row + 1 < *rows => {
                                *cursor_row += 1;
                                true
                            }
                            FocusDir::Left if *cursor_col > 0 => {
                                *cursor_col -= 1;
                                true
                            }
                            FocusDir::Right if *cursor_col + 1 < *cols => {
                                *cursor_col += 1;
                                true
                            }
                            _ => false,
                        };
                        if moved {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }

        let candidates = self.focus_candidates();
        let current = self
            .focus
            .focused
            .and_then(|id| candidates.iter().copied().find(|c| c.id == id));
        if let Some(next) = find_next_focus(current, dir, &candidates) {
            self.focus.focused = Some(next);
        }
    }

    fn activate_focused(&mut self, events: &mut Vec<UiEvent>) {
        // If a modal dialog has an unfinished typewriter animation, skip to end first.
        if let Some(modal_id) = self.focus.modal_root
            && self.skip_unfinished_typewriter(modal_id.0 as usize)
        {
            return;
        }
        let Some(id) = self.focus.focused else {
            if let Some(modal_id) = self.focus.modal_root {
                events.extend(self.close_dialog(modal_id, true));
            }
            return;
        };
        let idx = id.0 as usize;
        let Some(node) = self.nodes.get(idx) else {
            return;
        };
        let tag = node.tag.clone();
        match &node.widget {
            Widget::Button { enabled: true, .. } => {
                events.push(UiEvent::Activated { node: id, tag });
            }
            Widget::Menu {
                items, selected, ..
            } => {
                if items.get(*selected).is_some_and(|i| i.enabled) {
                    events.push(UiEvent::MenuSelected {
                        node: id,
                        tag,
                        index: *selected,
                    });
                }
            }
            Widget::Grid {
                cursor_col,
                cursor_row,
                ..
            } => {
                events.push(UiEvent::GridSelected {
                    node: id,
                    tag,
                    col: *cursor_col,
                    row: *cursor_row,
                });
            }
            Widget::TextInput { value, .. } => {
                events.push(UiEvent::TextSubmitted {
                    node: id,
                    tag,
                    value: value.clone(),
                });
            }
            _ => {}
        }
    }

    fn skip_unfinished_typewriter(&mut self, idx: usize) -> bool {
        let mut skipped = false;
        if let Some(anim) = &mut self.nodes[idx].anim
            && !anim.is_finished()
        {
            anim.skip_to_end();
            skipped = true;
        }
        let children = self.nodes[idx].children.clone();
        for c in children {
            if self.skip_unfinished_typewriter(c) {
                skipped = true;
            }
        }
        skipped
    }

    fn cycle_tabs(&mut self, delta: isize, events: &mut Vec<UiEvent>) {
        for node in &mut self.nodes {
            if !node.visible {
                continue;
            }
            if let Widget::Tabs { tabs, active } = &mut node.widget
                && !tabs.is_empty()
            {
                let len = isize::try_from(tabs.len()).unwrap_or(1);
                let cur = isize::try_from(*active).unwrap_or(0);
                let next = ((cur + delta).rem_euclid(len)) as usize;
                *active = next;
                events.push(UiEvent::TabChanged {
                    node: node.id,
                    tag: node.tag.clone(),
                    index: next,
                });
                break;
            }
        }
    }

    fn scroll_hovered(&mut self, delta: isize) {
        for node in &mut self.nodes {
            if let Widget::Scroll {
                offset,
                content_rows,
            } = &mut node.widget
            {
                let max_off = content_rows.saturating_sub(usize::from(node.rect.h));
                if delta < 0 {
                    *offset = offset.saturating_sub(delta.unsigned_abs());
                } else {
                    *offset = (*offset + delta.unsigned_abs()).min(max_off);
                }
            }
        }
    }

    fn handle_text_input_key(
        &mut self,
        id: NodeId,
        key: gf_platform::events::Key,
        text: Option<char>,
        events: &mut Vec<UiEvent>,
    ) {
        let Some(node) = self.nodes.get_mut(id.0 as usize) else {
            return;
        };
        let tag = node.tag.clone();
        if let Widget::TextInput {
            value,
            cursor,
            max_len,
            ..
        } = &mut node.widget
        {
            match key {
                gf_platform::events::Key::Named(NamedKey::Backspace) => {
                    if *cursor > 0 && !value.is_empty() {
                        value.pop();
                        *cursor = value.chars().count();
                        events.push(UiEvent::TextChanged {
                            node: id,
                            tag,
                            value: value.clone(),
                        });
                    }
                }
                gf_platform::events::Key::Named(NamedKey::Enter) => {
                    events.push(UiEvent::TextSubmitted {
                        node: id,
                        tag,
                        value: value.clone(),
                    });
                }
                _ => {
                    if let Some(ch) = text
                        && !ch.is_control()
                        && value.chars().count() < *max_len
                    {
                        value.push(ch);
                        *cursor = value.chars().count();
                        events.push(UiEvent::TextChanged {
                            node: id,
                            tag,
                            value: value.clone(),
                        });
                    }
                }
            }
        }
    }
}

fn move_menu_cursor(
    items: &[crate::widgets::MenuItem],
    selected: &mut usize,
    wrap_around: bool,
    down: bool,
) -> bool {
    if items.is_empty() || !items.iter().any(|i| i.enabled) {
        return false;
    }
    let len = items.len();
    let mut idx = *selected;
    for _ in 0..len {
        if down {
            if idx + 1 < len {
                idx += 1;
            } else if wrap_around {
                idx = 0;
            } else {
                return false;
            }
        } else if idx > 0 {
            idx -= 1;
        } else if wrap_around {
            idx = len - 1;
        } else {
            return false;
        }
        if items[idx].enabled {
            *selected = idx;
            return true;
        }
    }
    false
}

fn px_to_cell(x: f64, y: f64, origin: UVec2, cell_px: UVec2) -> Option<(u16, u16)> {
    if cell_px.x == 0 || cell_px.y == 0 {
        return None;
    }
    let rx = x - f64::from(origin.x);
    let ry = y - f64::from(origin.y);
    if rx < 0.0 || ry < 0.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let col = (rx / f64::from(cell_px.x)).floor() as u16;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let row = (ry / f64::from(cell_px.y)).floor() as u16;
    Some((col, row))
}

/// Convenience helper for standard panel padding (`Edges::all(1)`).
#[must_use]
pub const fn panel_padding() -> Edges {
    Edges::all(1)
}
