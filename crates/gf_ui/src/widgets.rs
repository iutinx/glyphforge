//! Core v1 in-game ASCII widget set (`docs/architecture.md` §10.2).

use gf_cellgrid::{CellFlags, Rgba8};
use gf_input::{ActiveDevice, PromptTable};

use crate::canvas::{BackplateMode, Rect, UiCanvas};
use crate::glyph_art::GlyphArt;
use crate::text::{
    RichText, StringTable, Text, TextAlign, grapheme_count, text_display_width, wrap_text,
};
use crate::theme::Theme;

/// An entry in a [`Widget::Menu`] list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// Display label.
    pub label: Text,
    /// Disabled items are rendered muted and skipped during navigation.
    pub enabled: bool,
}

impl MenuItem {
    /// Creates an enabled menu item.
    #[must_use]
    pub fn new(label: impl Into<Text>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
        }
    }

    /// Sets whether the item is enabled.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// A tab page header inside [`Widget::Tabs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabPage {
    /// Tab header title.
    pub title: Text,
}

impl TabPage {
    /// Creates a tab header.
    #[must_use]
    pub fn new(title: impl Into<Text>) -> Self {
        Self {
            title: title.into(),
        }
    }
}

/// Preferred placement side for a [`Widget::Tooltip`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TooltipSide {
    /// Below the anchor rectangle.
    #[default]
    Below,
    /// Above the anchor rectangle.
    Above,
    /// To the right of the anchor rectangle.
    Right,
    /// To the left of the anchor rectangle.
    Left,
}

/// Orientation for [`Widget::Divider`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DividerDir {
    /// Horizontal line (`─`).
    #[default]
    Horizontal,
    /// Vertical line (`│`).
    Vertical,
}

/// A prompt entry rendered by [`Widget::PromptBar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptEntry {
    /// Action name looked up in [`PromptTable`] (e.g. `"ui.confirm"`).
    pub action: String,
    /// Short human-readable label (e.g. `"Select"`).
    pub label: Text,
}

impl PromptEntry {
    /// Creates a new prompt entry.
    #[must_use]
    pub fn new(action: impl Into<String>, label: impl Into<Text>) -> Self {
        Self {
            action: action.into(),
            label: label.into(),
        }
    }
}

/// Core v1 UI widget variants.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Widget {
    /// Invisible layout container (`Row` / `Column`).
    Container,
    /// Bordered panel with optional title, backplate, and drop shadow.
    Panel {
        /// Optional header title drawn on the top border.
        title: Option<Text>,
        /// Named box style in [`Theme::box_styles`].
        border: Option<String>,
        /// Optional backplate override (defaults to theme's `panel_backplate`).
        backplate: Option<BackplateMode>,
        /// Optional drop shadow override.
        shadow: Option<bool>,
    },
    /// Plain text label with optional wrapping and alignment.
    Label {
        /// Text content or key.
        text: Text,
        /// Alignment inside the node rect.
        align: TextAlign,
        /// Wrap lines to container width.
        wrap: bool,
        /// Optional foreground color override.
        fg: Option<Rgba8>,
        /// Bold flag.
        bold: bool,
    },
    /// Multi-span styled rich text.
    RichText(RichText),
    /// Selectable vertical menu/list with scroll and selection marker.
    Menu {
        /// Menu entries.
        items: Vec<MenuItem>,
        /// Currently highlighted index.
        selected: usize,
        /// First visible item row (scroll offset).
        scroll: usize,
        /// Wrap cursor from last item to first and vice versa.
        wrap_around: bool,
    },
    /// Focusable push button.
    Button {
        /// Button text.
        label: Text,
        /// Whether the button accepts focus and clicks.
        enabled: bool,
    },
    /// Sub-cell progress / HP bar using block glyphs (`▏▎▍▌▋▊▉█`).
    Bar {
        /// Current value.
        value: u32,
        /// Maximum value (`>= 1`).
        max: u32,
        /// Optional foreground color override.
        fg: Option<Rgba8>,
        /// Show numeric `"value/max"` text centered on the bar.
        show_text: bool,
    },
    /// Horizontal tab strip.
    Tabs {
        /// Tab headers.
        tabs: Vec<TabPage>,
        /// Active tab index.
        active: usize,
    },
    /// 2D inventory-style selectable grid.
    Grid {
        /// Number of columns.
        cols: usize,
        /// Number of rows.
        rows: usize,
        /// Cell labels (`rows * cols`, row-major).
        cells: Vec<Text>,
        /// Selected column.
        cursor_col: usize,
        /// Selected row.
        cursor_row: usize,
        /// Cell width in terminal columns.
        cell_w: u16,
    },
    /// Modal dialog overlay with focus trap.
    Dialog {
        /// Dialog title.
        title: Text,
        /// Input context pushed while open.
        input_context: Option<String>,
        /// Whether the dialog is currently open.
        open: bool,
    },
    /// Single-line editable text field.
    TextInput {
        /// Current text buffer.
        value: String,
        /// Placeholder shown when `value` is empty.
        placeholder: Text,
        /// Byte/char cursor index (in chars).
        cursor: usize,
        /// Maximum allowed characters.
        max_len: usize,
    },
    /// Floating tooltip that auto-flips near viewport edges.
    Tooltip {
        /// Tooltip text.
        text: Text,
        /// Target anchor rectangle in cell space.
        anchor: Rect,
        /// Preferred placement relative to `anchor`.
        preferred: TooltipSide,
    },
    /// Vertical scrollable container with scrollbar indicator.
    Scroll {
        /// Vertical scroll offset in rows.
        offset: usize,
        /// Total content rows (updated during render/layout).
        content_rows: usize,
    },
    /// Authored static glyph art block.
    GlyphArt(GlyphArt),
    /// Flexible or fixed empty spacer.
    Spacer,
    /// Horizontal or vertical line divider.
    Divider(DividerDir),
    /// Active-device-aware prompt bar (`[Enter] Select  [Esc] Back` or `(A) Select  (B) Back`).
    PromptBar {
        /// Prompts to display.
        entries: Vec<PromptEntry>,
    },
}

impl Widget {
    /// Returns `true` if this widget can receive keyboard/gamepad focus.
    #[must_use]
    pub fn is_focusable(&self) -> bool {
        match self {
            Self::Button { enabled, .. } => *enabled,
            Self::Menu { items, .. } => items.iter().any(|i| i.enabled),
            Self::Tabs { tabs, .. } => !tabs.is_empty(),
            Self::Grid { cols, rows, .. } => *cols > 0 && *rows > 0,
            Self::TextInput { .. } => true,
            _ => false,
        }
    }

    /// Computes intrinsic `(width, height)` in cells given `max_w`.
    #[must_use]
    pub fn intrinsic_size(
        &self,
        max_w: u16,
        strings: &StringTable,
        prompts: Option<(&PromptTable, ActiveDevice)>,
    ) -> (u16, u16) {
        match self {
            Self::Container | Self::Spacer | Self::Scroll { .. } => (0, 0),
            Self::Panel { title, .. } => {
                let tw = title.as_ref().map_or(0, |t| {
                    text_display_width(t.resolve(strings)).saturating_add(4)
                });
                (tw.max(4), 3)
            }
            Self::Dialog { title, .. } => {
                let tw = text_display_width(title.resolve(strings)).saturating_add(4);
                (tw.max(4), 3)
            }
            Self::Label { text, wrap, .. } => {
                let s = text.resolve(strings);
                if *wrap && max_w > 0 {
                    let lines = wrap_text(s, max_w);
                    let w = lines
                        .iter()
                        .map(|l| text_display_width(l))
                        .max()
                        .unwrap_or(0);
                    (w, u16::try_from(lines.len()).unwrap_or(u16::MAX))
                } else {
                    (text_display_width(s), 1)
                }
            }
            Self::RichText(rt) => {
                let combined: String = rt.spans.iter().map(|sp| sp.text.resolve(strings)).collect();
                if rt.wrap && max_w > 0 {
                    let lines = wrap_text(&combined, max_w);
                    let w = lines
                        .iter()
                        .map(|l| text_display_width(l))
                        .max()
                        .unwrap_or(0);
                    (w, u16::try_from(lines.len()).unwrap_or(u16::MAX))
                } else {
                    (text_display_width(&combined), 1)
                }
            }
            Self::Menu { items, .. } => {
                let max_label = items
                    .iter()
                    .map(|i| text_display_width(i.label.resolve(strings)))
                    .max()
                    .unwrap_or(0);
                (
                    max_label.saturating_add(2),
                    u16::try_from(items.len().max(1)).unwrap_or(u16::MAX),
                )
            }
            Self::Button { label, .. } => {
                let w = text_display_width(label.resolve(strings)).saturating_add(4);
                (w, 1)
            }
            Self::Bar { .. } => (10, 1),
            Self::Tabs { tabs, .. } => {
                let w = tabs.iter().fold(0u16, |acc, t| {
                    acc.saturating_add(text_display_width(t.title.resolve(strings)))
                        .saturating_add(3)
                });
                (w.max(4), 1)
            }
            Self::Grid {
                cols, rows, cell_w, ..
            } => (
                u16::try_from(*cols)
                    .unwrap_or(u16::MAX)
                    .saturating_mul(*cell_w),
                u16::try_from(*rows).unwrap_or(u16::MAX),
            ),
            Self::TextInput {
                value, placeholder, ..
            } => {
                let shown = if value.is_empty() {
                    placeholder.resolve(strings)
                } else {
                    value.as_str()
                };
                (text_display_width(shown).saturating_add(2).max(12), 1)
            }
            Self::Tooltip { text, .. } => {
                let w = text_display_width(text.resolve(strings)).saturating_add(4);
                (w, 3)
            }
            Self::GlyphArt(art) => art.dimensions(),
            Self::Divider(DividerDir::Horizontal | DividerDir::Vertical) => (1, 1),
            Self::PromptBar { entries } => {
                let line = format_prompt_bar(entries, strings, prompts);
                (text_display_width(&line), 1)
            }
        }
    }
}

/// Formats a [`Widget::PromptBar`] string for the active device.
#[must_use]
pub fn format_prompt_bar(
    entries: &[PromptEntry],
    strings: &StringTable,
    prompts: Option<(&PromptTable, ActiveDevice)>,
) -> String {
    let fallback = PromptTable::default_builtin();
    let (table, device) = prompts.unwrap_or((&fallback, ActiveDevice::KeyboardMouse));
    let mut parts = Vec::with_capacity(entries.len());
    for e in entries {
        let key = table.get(device, &e.action).unwrap_or(e.action.as_str());
        let label = e.label.resolve(strings);
        parts.push(format!("{key} {label}"));
    }
    parts.join("  ")
}

/// Computes a tooltip rectangle that stays inside `viewport`, auto-flipping
/// away from edges when needed.
#[must_use]
pub fn resolve_tooltip_rect(
    anchor: Rect,
    preferred: TooltipSide,
    tip_w: u16,
    tip_h: u16,
    viewport: Rect,
) -> Rect {
    let try_place = |side: TooltipSide| -> Rect {
        match side {
            TooltipSide::Below => Rect::new(anchor.x, anchor.bottom(), tip_w, tip_h),
            TooltipSide::Above => Rect::new(anchor.x, anchor.y.saturating_sub(tip_h), tip_w, tip_h),
            TooltipSide::Right => Rect::new(anchor.right(), anchor.y, tip_w, tip_h),
            TooltipSide::Left => Rect::new(anchor.x.saturating_sub(tip_w), anchor.y, tip_w, tip_h),
        }
    };

    let fits = |r: Rect| -> bool {
        r.x >= viewport.x
            && r.y >= viewport.y
            && r.right() <= viewport.right()
            && r.bottom() <= viewport.bottom()
    };

    let order = match preferred {
        TooltipSide::Below => [
            TooltipSide::Below,
            TooltipSide::Above,
            TooltipSide::Right,
            TooltipSide::Left,
        ],
        TooltipSide::Above => [
            TooltipSide::Above,
            TooltipSide::Below,
            TooltipSide::Right,
            TooltipSide::Left,
        ],
        TooltipSide::Right => [
            TooltipSide::Right,
            TooltipSide::Left,
            TooltipSide::Below,
            TooltipSide::Above,
        ],
        TooltipSide::Left => [
            TooltipSide::Left,
            TooltipSide::Right,
            TooltipSide::Below,
            TooltipSide::Above,
        ],
    };

    for side in order {
        let candidate = try_place(side);
        if fits(candidate) {
            return candidate;
        }
    }

    // Clamp to viewport as last resort.
    let mut r = try_place(preferred);
    r.x =
        r.x.min(viewport.right().saturating_sub(tip_w))
            .max(viewport.x);
    r.y =
        r.y.min(viewport.bottom().saturating_sub(tip_h))
            .max(viewport.y);
    r
}

/// Renders a single [`Widget`] into `canvas` at `rect`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn render_widget(
    widget: &Widget,
    rect: Rect,
    focused: bool,
    revealed_graphemes: Option<usize>,
    canvas: &mut UiCanvas<'_>,
    theme: &Theme,
    strings: &StringTable,
    prompts: Option<(&PromptTable, ActiveDevice)>,
    glyph_table: &gf_cellgrid::GlyphTable,
) {
    if rect.is_empty() {
        return;
    }

    match widget {
        Widget::Container | Widget::Spacer | Widget::Scroll { .. } => {}
        Widget::Panel {
            title,
            border,
            backplate,
            shadow,
        } => {
            let bp = backplate.unwrap_or(theme.panel_backplate);
            canvas.fill_backplate(rect, bp);
            if shadow.unwrap_or(theme.panel_shadow) {
                canvas.draw_drop_shadow(rect, theme.shadow);
            }
            let border_name = border.as_deref().unwrap_or(&theme.panel_border);
            let glyphs = theme.resolve_box_style(border_name, glyph_table);
            let border_fg = if focused { theme.accent } else { theme.fg };
            canvas.draw_box(rect, &glyphs, border_fg, None);
            if let Some(t) = title
                && rect.w > 4
            {
                let label = format!(" {} ", t.resolve(strings));
                canvas.draw_text_line(
                    Rect::new(rect.x + 2, rect.y, rect.w - 4, 1),
                    rect.y,
                    &label,
                    theme.accent,
                    None,
                    true,
                    TextAlign::Left,
                    None,
                );
            }
        }
        Widget::Dialog { title, open, .. } => {
            if !*open {
                return;
            }
            canvas.fill_backplate(rect, theme.panel_backplate);
            if theme.panel_shadow {
                canvas.draw_drop_shadow(rect, theme.shadow);
            }
            let glyphs = theme.resolve_box_style(&theme.panel_border, glyph_table);
            canvas.draw_box(rect, &glyphs, theme.accent, None);
            if rect.w > 4 {
                let label = format!(" {} ", title.resolve(strings));
                canvas.draw_text_line(
                    Rect::new(rect.x + 2, rect.y, rect.w - 4, 1),
                    rect.y,
                    &label,
                    theme.accent,
                    None,
                    true,
                    TextAlign::Center,
                    None,
                );
            }
        }
        Widget::Label {
            text,
            align,
            wrap,
            fg,
            bold,
        } => {
            let s = text.resolve(strings);
            let color = fg.unwrap_or(theme.fg);
            let lines = if *wrap {
                wrap_text(s, rect.w)
            } else {
                vec![s.to_owned()]
            };
            let mut remaining = revealed_graphemes;
            for (i, line) in lines.iter().enumerate() {
                let row = rect.y + u16::try_from(i).unwrap_or(u16::MAX);
                if row >= rect.bottom() {
                    break;
                }
                let line_limit = remaining.map(|rem| {
                    let count = grapheme_count(line);
                    let take = rem.min(count);
                    remaining = Some(rem.saturating_sub(count));
                    take
                });
                canvas.draw_text_line(rect, row, line, color, None, *bold, *align, line_limit);
            }
        }
        Widget::RichText(rt) => {
            let mut col = rect.x;
            for span in &rt.spans {
                let s = span.text.resolve(strings);
                let w = text_display_width(s).min(rect.right().saturating_sub(col));
                if w == 0 {
                    break;
                }
                canvas.draw_text_line(
                    Rect::new(col, rect.y, w, 1),
                    rect.y,
                    s,
                    span.fg.unwrap_or(theme.fg),
                    span.bg,
                    span.bold,
                    TextAlign::Left,
                    None,
                );
                col = col.saturating_add(w);
            }
        }
        Widget::Menu {
            items,
            selected,
            scroll,
            ..
        } => {
            let visible_rows = usize::from(rect.h);
            for (vis_idx, item_idx) in (*scroll..items.len()).take(visible_rows).enumerate() {
                let item = &items[item_idx];
                let row = rect.y + u16::try_from(vis_idx).unwrap_or(0);
                let is_sel = item_idx == *selected;
                let marker = if is_sel { theme.selection_marker } else { ' ' };
                let fg = if !item.enabled {
                    theme.muted
                } else if is_sel && focused {
                    theme.accent
                } else {
                    theme.fg
                };
                let line = format!("{marker} {}", item.label.resolve(strings));
                canvas.draw_text_line(
                    rect,
                    row,
                    &line,
                    fg,
                    None,
                    is_sel && focused,
                    TextAlign::Left,
                    None,
                );
            }
        }
        Widget::Button { label, enabled } => {
            let fg = if !*enabled {
                theme.muted
            } else if focused {
                theme.bg
            } else {
                theme.fg
            };
            let bg = if focused && *enabled {
                Some(theme.accent)
            } else {
                None
            };
            let text = format!("[ {} ]", label.resolve(strings));
            canvas.draw_text_line(
                rect,
                rect.y,
                &text,
                fg,
                bg,
                focused && *enabled,
                TextAlign::Center,
                None,
            );
        }
        Widget::Bar {
            value,
            max,
            fg,
            show_text,
        } => {
            #[allow(clippy::cast_possible_truncation)]
            let ratio = (f64::from(*value) / f64::from((*max).max(1))) as f32;
            let bar_fg = fg.unwrap_or_else(|| {
                if ratio < 0.25 {
                    theme.danger
                } else if ratio < 0.5 {
                    theme.warn
                } else {
                    theme.accent
                }
            });
            canvas.draw_bar(rect, ratio, bar_fg, theme.bg);
            if *show_text {
                let txt = format!("{value}/{max}");
                canvas.draw_text_line(
                    rect,
                    rect.y,
                    &txt,
                    theme.fg,
                    None,
                    false,
                    TextAlign::Center,
                    None,
                );
            }
        }
        Widget::Tabs { tabs, active } => {
            let mut col = rect.x;
            for (i, tab) in tabs.iter().enumerate() {
                let title = tab.title.resolve(strings);
                let label = if i == *active {
                    format!("[{title}]")
                } else {
                    format!(" {title} ")
                };
                let w = text_display_width(&label).min(rect.right().saturating_sub(col));
                if w == 0 {
                    break;
                }
                let fg = if i == *active {
                    theme.accent
                } else {
                    theme.muted
                };
                canvas.draw_text_line(
                    Rect::new(col, rect.y, w, 1),
                    rect.y,
                    &label,
                    fg,
                    None,
                    i == *active,
                    TextAlign::Left,
                    None,
                );
                col = col.saturating_add(w).saturating_add(1);
            }
        }
        Widget::Grid {
            cols,
            rows,
            cells,
            cursor_col,
            cursor_row,
            cell_w,
        } => {
            for r in 0..(*rows).min(usize::from(rect.h)) {
                for c in 0..*cols {
                    let x = rect.x + u16::try_from(c).unwrap_or(0).saturating_mul(*cell_w);
                    if x >= rect.right() {
                        break;
                    }
                    let idx = r * *cols + c;
                    let text = cells.get(idx).map_or("", |t| t.resolve(strings));
                    let is_sel = focused && r == *cursor_row && c == *cursor_col;
                    let fg = if is_sel { theme.bg } else { theme.fg };
                    let bg = if is_sel { Some(theme.accent) } else { None };
                    canvas.draw_text_line(
                        Rect::new(x, rect.y + u16::try_from(r).unwrap_or(0), *cell_w, 1),
                        rect.y + u16::try_from(r).unwrap_or(0),
                        text,
                        fg,
                        bg,
                        is_sel,
                        TextAlign::Left,
                        None,
                    );
                }
            }
        }
        Widget::TextInput {
            value, placeholder, ..
        } => {
            let (shown, fg) = if value.is_empty() {
                (placeholder.resolve(strings), theme.muted)
            } else {
                (value.as_str(), theme.fg)
            };
            let bg = if focused { Some(theme.bg) } else { None };
            let line = if focused {
                format!("{shown}_")
            } else {
                shown.to_owned()
            };
            canvas.draw_text_line(rect, rect.y, &line, fg, bg, focused, TextAlign::Left, None);
        }
        Widget::Tooltip { text, .. } => {
            canvas.fill_backplate(rect, BackplateMode::Opaque(theme.bg));
            let glyphs = theme.resolve_box_style("single", glyph_table);
            canvas.draw_box(rect, &glyphs, theme.accent, Some(theme.bg));
            if rect.w > 2 && rect.h > 2 {
                canvas.draw_text_line(
                    rect.inset(1, 1, 1, 1),
                    rect.y + 1,
                    text.resolve(strings),
                    theme.fg,
                    Some(theme.bg),
                    false,
                    TextAlign::Left,
                    None,
                );
            }
        }
        Widget::GlyphArt(art) => {
            let fg = art.fg.unwrap_or(theme.fg);
            for (i, line) in art.lines.iter().enumerate() {
                let row = rect.y + u16::try_from(i).unwrap_or(u16::MAX);
                if row >= rect.bottom() {
                    break;
                }
                canvas.draw_text_line(rect, row, line, fg, art.bg, false, TextAlign::Left, None);
            }
        }
        Widget::Divider(DividerDir::Horizontal) => {
            let glyphs = theme.resolve_box_style("single", glyph_table);
            for x in rect.x..rect.right() {
                canvas.put_cell(
                    x,
                    rect.y,
                    glyphs.h,
                    theme.muted,
                    theme.bg,
                    CellFlags::default(),
                );
            }
        }
        Widget::Divider(DividerDir::Vertical) => {
            let glyphs = theme.resolve_box_style("single", glyph_table);
            for y in rect.y..rect.bottom() {
                canvas.put_cell(
                    rect.x,
                    y,
                    glyphs.v,
                    theme.muted,
                    theme.bg,
                    CellFlags::default(),
                );
            }
        }
        Widget::PromptBar { entries } => {
            canvas.fill_backplate(rect, theme.panel_backplate);
            let line = format_prompt_bar(entries, strings, prompts);
            canvas.draw_text_line(
                rect,
                rect.y,
                &line,
                theme.fg,
                None,
                false,
                TextAlign::Left,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_flips_when_near_bottom_edge() {
        let viewport = Rect::new(0, 0, 40, 20);
        let anchor = Rect::new(5, 18, 8, 1);
        let placed = resolve_tooltip_rect(anchor, TooltipSide::Below, 12, 3, viewport);
        assert_eq!(
            placed.y, 15,
            "should flip above anchor when below overflows"
        );
    }
}
