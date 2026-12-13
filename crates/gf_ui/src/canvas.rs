//! Cell-grid drawing canvas for UI rendering.
//!
//! Wraps a [`gf_cellgrid::CellBuffer`] and [`gf_cellgrid::GlyphTable`] with a
//! clip-rect stack, automatic [`CellFlags::PROTECTED`] tagging (so UI is excluded
//! from glow, wave distortion, and CRT by default), backplate fills, box-drawing
//! borders, wide-character placement, and 8-step sub-cell bars.

use gf_cellgrid::{Cell, CellBuffer, CellFlags, GlyphTable, Rgba8};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::text::{TextAlign, grapheme_width, text_display_width};

/// Integer cell-space rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    /// Left column.
    pub x: u16,
    /// Top row.
    pub y: u16,
    /// Width in cells.
    pub w: u16,
    /// Height in cells.
    pub h: u16,
}

impl Rect {
    /// Creates a new cell rectangle.
    #[must_use]
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge (`x + w`).
    #[must_use]
    pub const fn right(self) -> u16 {
        self.x.saturating_add(self.w)
    }

    /// Bottom edge (`y + h`).
    #[must_use]
    pub const fn bottom(self) -> u16 {
        self.y.saturating_add(self.h)
    }

    /// Whether the rectangle has zero area.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// Whether `(col, row)` lies inside this rectangle.
    #[must_use]
    pub const fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.right() && row >= self.y && row < self.bottom()
    }

    /// Computes the intersection of two rectangles.
    #[must_use]
    pub fn intersection(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Self {
            x: x0,
            y: y0,
            w: x1.saturating_sub(x0),
            h: y1.saturating_sub(y0),
        }
    }

    /// Shrinks the rectangle inward by `top`, `right`, `bottom`, `left`.
    #[must_use]
    pub const fn inset(self, top: u16, right: u16, bottom: u16, left: u16) -> Self {
        let w = self.w.saturating_sub(left.saturating_add(right));
        let h = self.h.saturating_sub(top.saturating_add(bottom));
        Self {
            x: self.x.saturating_add(left),
            y: self.y.saturating_add(top),
            w,
            h,
        }
    }
}

/// How a panel or modal fills its background (`docs/architecture.md` §10.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackplateMode {
    /// Solid opaque background.
    Opaque(Rgba8),
    /// Semi-transparent scrim dimming the world below (Spike S3: `alpha >= 192` recommended).
    Scrim {
        /// Base scrim color (alpha channel is overridden by `alpha`).
        color: Rgba8,
        /// Opacity (`0..=255`).
        alpha: u8,
    },
    /// Transparent background (borders and text only; discouraged over busy worlds).
    Clear,
}

impl Default for BackplateMode {
    fn default() -> Self {
        Self::Scrim {
            color: Rgba8::new(5, 7, 13, 255),
            alpha: 196,
        }
    }
}

/// Characters used to draw a box border.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoxGlyphs {
    /// Top-left corner.
    pub tl: char,
    /// Top-right corner.
    pub tr: char,
    /// Bottom-left corner.
    pub bl: char,
    /// Bottom-right corner.
    pub br: char,
    /// Horizontal edge.
    pub h: char,
    /// Vertical edge.
    pub v: char,
}

impl BoxGlyphs {
    /// ASCII fallback box (`+`, `-`, `|`).
    #[must_use]
    pub const fn ascii() -> Self {
        Self {
            tl: '+',
            tr: '+',
            bl: '+',
            br: '+',
            h: '-',
            v: '|',
        }
    }

    /// Single-line Unicode box.
    #[must_use]
    pub const fn single() -> Self {
        Self {
            tl: '┌',
            tr: '┐',
            bl: '└',
            br: '┘',
            h: '─',
            v: '│',
        }
    }

    /// Double-line Unicode box.
    #[must_use]
    pub const fn double() -> Self {
        Self {
            tl: '╔',
            tr: '╗',
            bl: '╚',
            br: '╝',
            h: '═',
            v: '║',
        }
    }

    /// Rounded-corner Unicode box.
    #[must_use]
    pub const fn rounded() -> Self {
        Self {
            tl: '╭',
            tr: '╮',
            bl: '╰',
            br: '╯',
            h: '─',
            v: '│',
        }
    }

    /// Returns `true` if `table` contains all six border glyphs.
    #[must_use]
    pub fn all_in_table(&self, table: &GlyphTable) -> bool {
        [self.tl, self.tr, self.bl, self.br, self.h, self.v]
            .into_iter()
            .all(|ch| table.lookup(ch).is_some())
    }
}

/// Sub-cell horizontal bar block glyphs from 1/8 to 8/8 (`▏▎▍▌▋▊▉█`).
const BAR_BLOCKS: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

/// Cell-grid drawing surface with clip stack and automatic `PROTECTED` flag.
pub struct UiCanvas<'a> {
    buffer: &'a mut CellBuffer,
    table: &'a GlyphTable,
    clip_stack: Vec<Rect>,
    protected: bool,
}

impl<'a> UiCanvas<'a> {
    /// Creates a new canvas covering the entire `buffer`.
    #[must_use]
    pub fn new(buffer: &'a mut CellBuffer, table: &'a GlyphTable) -> Self {
        let full = Rect::new(
            0,
            0,
            u16::try_from(buffer.width()).unwrap_or(u16::MAX),
            u16::try_from(buffer.height()).unwrap_or(u16::MAX),
        );
        Self {
            buffer,
            table,
            clip_stack: vec![full],
            protected: true,
        }
    }

    /// Sets whether drawn cells carry [`CellFlags::PROTECTED`].
    pub fn set_protected(&mut self, protected: bool) {
        self.protected = protected;
    }

    /// Current active clip rectangle.
    #[must_use]
    pub fn clip(&self) -> Rect {
        self.clip_stack.last().copied().unwrap_or_default()
    }

    /// Pushes a clip rectangle intersected with the current clip.
    pub fn push_clip(&mut self, rect: Rect) {
        let next = self.clip().intersection(rect);
        self.clip_stack.push(next);
    }

    /// Pops the top clip rectangle (keeping at least the root viewport clip).
    pub fn pop_clip(&mut self) {
        if self.clip_stack.len() > 1 {
            self.clip_stack.pop();
        }
    }

    /// Resolves a character to its atlas glyph index, falling back safely.
    #[must_use]
    pub fn glyph_index(&self, ch: char) -> u32 {
        if ch == ' ' {
            return 0;
        }
        self.table
            .lookup_or_fallback(ch)
            .map_or(0, |entry| entry.index)
    }

    fn base_flags(&self, extra: CellFlags) -> CellFlags {
        if self.protected {
            extra | CellFlags::PROTECTED
        } else {
            extra
        }
    }

    /// Writes a single cell if `(x, y)` is inside the active clip.
    pub fn put_cell(&mut self, x: u16, y: u16, ch: char, fg: Rgba8, bg: Rgba8, flags: CellFlags) {
        if !self.clip().contains(x, y) {
            return;
        }
        let glyph = self.glyph_index(ch);
        self.buffer.set_cell(
            u32::from(x),
            u32::from(y),
            Cell {
                glyph,
                fg,
                bg,
                flags: self.base_flags(flags),
            },
        );
    }

    /// Fills `rect` with the specified [`BackplateMode`].
    pub fn fill_backplate(&mut self, rect: Rect, mode: BackplateMode) {
        let bg = match mode {
            BackplateMode::Opaque(c) => Rgba8::new(c.r, c.g, c.b, 255),
            BackplateMode::Scrim { color, alpha } => Rgba8::new(color.r, color.g, color.b, alpha),
            BackplateMode::Clear => return,
        };
        let clipped = rect.intersection(self.clip());
        for row in clipped.y..clipped.bottom() {
            for col in clipped.x..clipped.right() {
                self.buffer.set_cell(
                    u32::from(col),
                    u32::from(row),
                    Cell {
                        glyph: 0,
                        fg: Rgba8::TRANSPARENT,
                        bg,
                        flags: self.base_flags(CellFlags::default()),
                    },
                );
            }
        }
    }

    /// Draws a box border around `rect` using `glyphs`.
    pub fn draw_box(&mut self, rect: Rect, glyphs: &BoxGlyphs, fg: Rgba8, bg: Option<Rgba8>) {
        if rect.w < 2 || rect.h < 2 {
            return;
        }
        let right = rect.right() - 1;
        let bottom = rect.bottom() - 1;

        let resolve_bg = |this: &Self, x: u16, y: u16| -> Rgba8 {
            if let Some(c) = bg {
                return c;
            }
            this.buffer
                .get(u32::from(x), u32::from(y))
                .map_or(Rgba8::TRANSPARENT, |c| Rgba8::unpack(c.bg))
        };

        for col in (rect.x + 1)..right {
            let top_bg = resolve_bg(self, col, rect.y);
            self.put_cell(col, rect.y, glyphs.h, fg, top_bg, CellFlags::default());
            let bot_bg = resolve_bg(self, col, bottom);
            self.put_cell(col, bottom, glyphs.h, fg, bot_bg, CellFlags::default());
        }
        for row in (rect.y + 1)..bottom {
            let l_bg = resolve_bg(self, rect.x, row);
            self.put_cell(rect.x, row, glyphs.v, fg, l_bg, CellFlags::default());
            let r_bg = resolve_bg(self, right, row);
            self.put_cell(right, row, glyphs.v, fg, r_bg, CellFlags::default());
        }

        let top_left_bg = resolve_bg(self, rect.x, rect.y);
        self.put_cell(
            rect.x,
            rect.y,
            glyphs.tl,
            fg,
            top_left_bg,
            CellFlags::default(),
        );
        let top_right_bg = resolve_bg(self, right, rect.y);
        self.put_cell(
            right,
            rect.y,
            glyphs.tr,
            fg,
            top_right_bg,
            CellFlags::default(),
        );
        let bottom_left_bg = resolve_bg(self, rect.x, bottom);
        self.put_cell(
            rect.x,
            bottom,
            glyphs.bl,
            fg,
            bottom_left_bg,
            CellFlags::default(),
        );
        let bottom_right_bg = resolve_bg(self, right, bottom);
        self.put_cell(
            right,
            bottom,
            glyphs.br,
            fg,
            bottom_right_bg,
            CellFlags::default(),
        );
    }

    /// Draws a single line of text inside `rect` at row `y` with alignment and
    /// optional grapheme limit (for typewriter reveals).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_line(
        &mut self,
        rect: Rect,
        y: u16,
        text: &str,
        fg: Rgba8,
        bg: Option<Rgba8>,
        bold: bool,
        align: TextAlign,
        max_graphemes: Option<usize>,
    ) {
        if rect.is_empty() || y < rect.y || y >= rect.bottom() {
            return;
        }
        let line_w = text_display_width(text).min(rect.w);
        let start_x = match align {
            TextAlign::Left => rect.x,
            TextAlign::Center => rect.x + (rect.w.saturating_sub(line_w)) / 2,
            TextAlign::Right => rect.x + rect.w.saturating_sub(line_w),
        };

        let mut col = start_x;
        let mut drawn_graphemes = 0usize;
        let base_flag = if bold {
            CellFlags::BOLD
        } else {
            CellFlags::default()
        };

        for g in text.graphemes(true) {
            if let Some(limit) = max_graphemes
                && drawn_graphemes >= limit
            {
                break;
            }
            let gw = grapheme_width(g);
            if gw == 0 {
                continue;
            }
            if col.saturating_add(gw) > rect.right() {
                break;
            }
            let ch = g.chars().next().unwrap_or(' ');
            let cell_bg = bg.unwrap_or_else(|| {
                self.buffer
                    .get(u32::from(col), u32::from(y))
                    .map_or(Rgba8::TRANSPARENT, |c| Rgba8::unpack(c.bg))
            });

            if gw == 2 {
                self.put_cell(col, y, ch, fg, cell_bg, base_flag | CellFlags::WIDE_LEAD);
                let trail_bg = bg.unwrap_or_else(|| {
                    self.buffer
                        .get(u32::from(col + 1), u32::from(y))
                        .map_or(Rgba8::TRANSPARENT, |c| Rgba8::unpack(c.bg))
                });
                self.put_cell(
                    col + 1,
                    y,
                    ' ',
                    fg,
                    trail_bg,
                    base_flag | CellFlags::WIDE_CONT,
                );
            } else {
                self.put_cell(col, y, ch, fg, cell_bg, base_flag);
            }
            col += gw;
            drawn_graphemes += 1;
        }
    }

    /// Draws a horizontal progress bar across `rect` (`ratio` in `0.0..=1.0`)
    /// using 8-step sub-cell block glyphs (`▏▎▍▌▋▊▉█`).
    pub fn draw_bar(&mut self, rect: Rect, ratio: f32, fg: Rgba8, bg: Rgba8) {
        if rect.is_empty() {
            return;
        }
        let clamped = ratio.clamp(0.0, 1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let total_eighths = ((f64::from(rect.w) * 8.0) * f64::from(clamped)).round() as u32;
        for row in rect.y..rect.bottom() {
            for i in 0..rect.w {
                let cell_eighths = total_eighths.saturating_sub(u32::from(i) * 8).min(8);
                let ch = if cell_eighths == 0 {
                    ' '
                } else {
                    BAR_BLOCKS[(cell_eighths - 1) as usize]
                };
                self.put_cell(rect.x + i, row, ch, fg, bg, CellFlags::default());
            }
        }
    }

    /// Draws a 1-cell drop shadow along the right and bottom outer edges of `rect`.
    pub fn draw_drop_shadow(&mut self, rect: Rect, shadow_bg: Rgba8) {
        if rect.is_empty() {
            return;
        }
        let rx = rect.right();
        for row in (rect.y + 1)..=rect.bottom() {
            self.put_cell(
                rx,
                row,
                ' ',
                Rgba8::TRANSPARENT,
                shadow_bg,
                CellFlags::default(),
            );
        }
        let by = rect.bottom();
        for col in (rect.x + 1)..rect.right() {
            self.put_cell(
                col,
                by,
                ' ',
                Rgba8::TRANSPARENT,
                shadow_bg,
                CellFlags::default(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_cellgrid::GlyphEntry;

    fn sample_table() -> GlyphTable {
        let mut t = GlyphTable::new();
        for (i, ch) in [
            ' ', 'H', 'i', '勇', '者', '┌', '┐', '└', '┘', '─', '│', '▏', '▎', '▍', '▌', '▋', '▊',
            '▉', '█',
        ]
        .into_iter()
        .enumerate()
        {
            t.insert(
                ch,
                GlyphEntry {
                    index: u32::try_from(i).unwrap_or(0),
                    cells: if ch == '勇' || ch == '者' { 2 } else { 1 },
                },
            );
        }
        t
    }

    #[test]
    fn canvas_tags_cells_protected_and_handles_wide_chars() {
        let table = sample_table();
        let mut buf = CellBuffer::new(10, 3);
        let mut canvas = UiCanvas::new(&mut buf, &table);
        canvas.fill_backplate(Rect::new(0, 0, 10, 3), BackplateMode::default());
        canvas.draw_text_line(
            Rect::new(0, 1, 10, 1),
            1,
            "Hi勇",
            Rgba8::WHITE,
            None,
            false,
            TextAlign::Left,
            None,
        );

        let lead = Cell::from_gpu(buf.get(2, 1).unwrap());
        let cont = Cell::from_gpu(buf.get(3, 1).unwrap());
        assert!(lead.flags.contains(CellFlags::PROTECTED));
        assert!(lead.flags.contains(CellFlags::WIDE_LEAD));
        assert!(cont.flags.contains(CellFlags::WIDE_CONT));
    }

    #[test]
    fn subcell_bar_uses_eighth_blocks() {
        let table = sample_table();
        let mut buf = CellBuffer::new(4, 1);
        let mut canvas = UiCanvas::new(&mut buf, &table);
        // 50% of 4 cells = 2 full blocks + 2 empty
        canvas.draw_bar(Rect::new(0, 0, 4, 1), 0.5, Rgba8::WHITE, Rgba8::BLACK);
        let full_idx = table.lookup('█').unwrap().index;
        assert_eq!(buf.get(0, 0).unwrap().glyph, full_idx);
        assert_eq!(buf.get(1, 0).unwrap().glyph, full_idx);
        assert_eq!(buf.get(2, 0).unwrap().glyph, 0);
    }
}
