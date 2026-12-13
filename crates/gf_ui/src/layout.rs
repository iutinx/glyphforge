//! Integer cell flexbox layout solver (ADR 0006).
//!
//! Operates strictly in `u16` cell units with deterministic remainder
//! distribution and zero 1-cell resize jitter.

use serde::{Deserialize, Serialize};

use crate::canvas::Rect;

/// Axis along which a container lays out its children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlexDir {
    /// Left-to-right horizontal layout.
    Row,
    /// Top-to-bottom vertical layout.
    #[default]
    Column,
}

/// Sizing rule for a single dimension (`width` or `height`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SizeMode {
    /// Fixed size in cells.
    Fixed(u16),
    /// Proportional share of remaining space (`weight >= 1`).
    Fill(u16),
    /// Shrink-wrap to intrinsic content size.
    #[default]
    Content,
    /// Percentage of parent's inner size (`0..=100`).
    Percent(u8),
}

/// Cross-axis alignment of children inside a container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Align {
    /// Align to the start of the cross axis.
    #[default]
    Start,
    /// Center on the cross axis.
    Center,
    /// Align to the end of the cross axis.
    End,
    /// Stretch to fill the cross axis.
    Stretch,
}

/// Main-axis distribution of children when free space remains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Justify {
    /// Pack at the start of the main axis.
    #[default]
    Start,
    /// Center along the main axis.
    Center,
    /// Pack at the end of the main axis.
    End,
    /// Distribute remaining space evenly between children.
    SpaceBetween,
}

/// Four-sided cell padding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edges {
    /// Top padding in cells.
    pub top: u16,
    /// Right padding in cells.
    pub right: u16,
    /// Bottom padding in cells.
    pub bottom: u16,
    /// Left padding in cells.
    pub left: u16,
}

impl Edges {
    /// Uniform padding on all four sides.
    #[must_use]
    pub const fn all(v: u16) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    /// Symmetric horizontal and vertical padding.
    #[must_use]
    pub const fn hv(h: u16, v: u16) -> Self {
        Self {
            top: v,
            right: h,
            bottom: v,
            left: h,
        }
    }

    /// Total horizontal padding.
    #[must_use]
    pub const fn horizontal(self) -> u16 {
        self.left.saturating_add(self.right)
    }

    /// Total vertical padding.
    #[must_use]
    pub const fn vertical(self) -> u16 {
        self.top.saturating_add(self.bottom)
    }
}

/// Layout properties attached to each UI node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LayoutStyle {
    /// Child flow direction.
    pub dir: FlexDir,
    /// Width rule.
    pub width: SizeMode,
    /// Height rule.
    pub height: SizeMode,
    /// Minimum width in cells.
    pub min_w: u16,
    /// Maximum width in cells (`u16::MAX` = unbounded).
    pub max_w: u16,
    /// Minimum height in cells.
    pub min_h: u16,
    /// Maximum height in cells (`u16::MAX` = unbounded).
    pub max_h: u16,
    /// Gap between adjacent children in cells.
    pub gap: u16,
    /// Inner padding in cells.
    pub padding: Edges,
    /// Cross-axis alignment.
    pub align: Align,
    /// Main-axis justification.
    pub justify: Justify,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            dir: FlexDir::Column,
            width: SizeMode::Content,
            height: SizeMode::Content,
            min_w: 0,
            max_w: u16::MAX,
            min_h: 0,
            max_h: u16::MAX,
            gap: 0,
            padding: Edges::default(),
            align: Align::Stretch,
            justify: Justify::Start,
        }
    }
}

impl LayoutStyle {
    /// Clamps `(w, h)` to `[min, max]`.
    #[must_use]
    pub fn clamp_size(self, w: u16, h: u16) -> (u16, u16) {
        (
            w.clamp(self.min_w, self.max_w.max(self.min_w)),
            h.clamp(self.min_h, self.max_h.max(self.min_h)),
        )
    }
}

/// Node descriptor used by [`solve_layout`].
pub trait LayoutNode {
    /// Returns the node's [`LayoutStyle`].
    fn style(&self) -> LayoutStyle;
    /// Returns child indices.
    fn children(&self) -> &[usize];
    /// Intrinsic content size `(w, h)` given available inner width `max_w`.
    fn intrinsic_size(&self, max_w: u16) -> (u16, u16);
    /// Whether the node participates in layout.
    fn is_visible(&self) -> bool;
}

/// Computes intrinsic `(w, h)` for node `idx` recursively.
#[must_use]
pub fn measure_node<N: LayoutNode>(nodes: &[N], idx: usize, max_w: u16) -> (u16, u16) {
    let node = &nodes[idx];
    if !node.is_visible() {
        return (0, 0);
    }
    let style = node.style();
    let pad_w = style.padding.horizontal();
    let pad_h = style.padding.vertical();
    let inner_max_w = max_w.saturating_sub(pad_w);

    let (raw_w, raw_h) = if node.children().is_empty() {
        let (cw, ch) = node.intrinsic_size(inner_max_w);
        (cw.saturating_add(pad_w), ch.saturating_add(pad_h))
    } else {
        let visible: Vec<usize> = node
            .children()
            .iter()
            .copied()
            .filter(|&c| nodes[c].is_visible())
            .collect();
        if visible.is_empty() {
            (pad_w, pad_h)
        } else {
            let gaps = style
                .gap
                .saturating_mul(u16::try_from(visible.len().saturating_sub(1)).unwrap_or(0));
            let mut main_sum = 0u16;
            let mut cross_max = 0u16;
            for &c in &visible {
                let cs = nodes[c].style();
                let (mw, mh) = measure_node(nodes, c, inner_max_w);
                let cw = match cs.width {
                    SizeMode::Fixed(v) => v,
                    _ => mw,
                };
                let ch = match cs.height {
                    SizeMode::Fixed(v) => v,
                    _ => mh,
                };
                let (cw, ch) = cs.clamp_size(cw, ch);
                match style.dir {
                    FlexDir::Row => {
                        main_sum = main_sum.saturating_add(cw);
                        cross_max = cross_max.max(ch);
                    }
                    FlexDir::Column => {
                        main_sum = main_sum.saturating_add(ch);
                        cross_max = cross_max.max(cw);
                    }
                }
            }
            match style.dir {
                FlexDir::Row => (
                    main_sum.saturating_add(gaps).saturating_add(pad_w),
                    cross_max.saturating_add(pad_h),
                ),
                FlexDir::Column => (
                    cross_max.saturating_add(pad_w),
                    main_sum.saturating_add(gaps).saturating_add(pad_h),
                ),
            }
        }
    };

    let w = match style.width {
        SizeMode::Fixed(v) => v,
        _ => raw_w,
    };
    let h = match style.height {
        SizeMode::Fixed(v) => v,
        _ => raw_h,
    };
    style.clamp_size(w, h)
}

/// Solves integer cell [`Rect`]s for all nodes starting from `root` inside `viewport`.
pub fn solve_layout<N: LayoutNode>(nodes: &[N], root: usize, viewport: Rect, out: &mut [Rect]) {
    for r in out.iter_mut() {
        *r = Rect::default();
    }
    if nodes.is_empty() || !nodes[root].is_visible() {
        return;
    }
    layout_recursive(nodes, root, viewport, out);
}

#[allow(clippy::too_many_lines)]
fn layout_recursive<N: LayoutNode>(nodes: &[N], idx: usize, rect: Rect, out: &mut [Rect]) {
    out[idx] = rect;
    let node = &nodes[idx];
    let visible: Vec<usize> = node
        .children()
        .iter()
        .copied()
        .filter(|&c| nodes[c].is_visible())
        .collect();
    if visible.is_empty() {
        return;
    }

    let style = node.style();
    let inner = rect.inset(
        style.padding.top,
        style.padding.right,
        style.padding.bottom,
        style.padding.left,
    );
    let (main_avail, cross_avail) = match style.dir {
        FlexDir::Row => (inner.w, inner.h),
        FlexDir::Column => (inner.h, inner.w),
    };
    let total_gap = style
        .gap
        .saturating_mul(u16::try_from(visible.len().saturating_sub(1)).unwrap_or(0));
    let usable_main = main_avail.saturating_sub(total_gap);

    let mut main_sizes = vec![0u16; visible.len()];
    let mut fill_weights = vec![0u32; visible.len()];
    let mut used_main = 0u16;
    let mut total_weight = 0u32;

    for (i, &c_idx) in visible.iter().enumerate() {
        let cs = nodes[c_idx].style();
        let m_spec = match style.dir {
            FlexDir::Row => cs.width,
            FlexDir::Column => cs.height,
        };
        let (min_m, max_m) = match style.dir {
            FlexDir::Row => (cs.min_w, cs.max_w.max(cs.min_w)),
            FlexDir::Column => (cs.min_h, cs.max_h.max(cs.min_h)),
        };
        match m_spec {
            SizeMode::Fixed(v) => {
                let s = v
                    .clamp(min_m, max_m)
                    .min(usable_main.saturating_sub(used_main));
                main_sizes[i] = s;
                used_main = used_main.saturating_add(s);
            }
            SizeMode::Percent(p) => {
                let raw = u16::try_from((u32::from(usable_main) * u32::from(p.min(100))) / 100)
                    .unwrap_or(u16::MAX);
                let s = raw
                    .clamp(min_m, max_m)
                    .min(usable_main.saturating_sub(used_main));
                main_sizes[i] = s;
                used_main = used_main.saturating_add(s);
            }
            SizeMode::Content => {
                let (iw, ih) = measure_node(nodes, c_idx, inner.w);
                let raw = match style.dir {
                    FlexDir::Row => iw,
                    FlexDir::Column => ih,
                };
                let s = raw
                    .clamp(min_m, max_m)
                    .min(usable_main.saturating_sub(used_main));
                main_sizes[i] = s;
                used_main = used_main.saturating_add(s);
            }
            SizeMode::Fill(w) => {
                let weight = u32::from(w.max(1));
                fill_weights[i] = weight;
                total_weight += weight;
            }
        }
    }

    if total_weight > 0 {
        let rem = usable_main.saturating_sub(used_main);
        let mut distributed = 0u16;
        let mut fill_indices = Vec::new();
        for (i, &w) in fill_weights.iter().enumerate() {
            if w > 0 {
                let share =
                    u16::try_from((u32::from(rem) * w).checked_div(total_weight).unwrap_or(0))
                        .unwrap_or(u16::MAX);
                main_sizes[i] = share;
                distributed = distributed.saturating_add(share);
                fill_indices.push(i);
            }
        }
        let mut leftover = rem.saturating_sub(distributed);
        for i in fill_indices {
            if leftover == 0 {
                break;
            }
            main_sizes[i] = main_sizes[i].saturating_add(1);
            leftover -= 1;
        }
        used_main = main_sizes.iter().copied().sum();
    }

    let free_main = usable_main.saturating_sub(used_main);
    let mut cursor = match style.justify {
        Justify::Start | Justify::SpaceBetween => 0,
        Justify::Center => free_main / 2,
        Justify::End => free_main,
    };
    let extra_gap = if style.justify == Justify::SpaceBetween && visible.len() > 1 {
        free_main / u16::try_from(visible.len() - 1).unwrap_or(1)
    } else {
        0
    };

    for (i, &c_idx) in visible.iter().enumerate() {
        let m = main_sizes[i];
        let cs = nodes[c_idx].style();
        let c_spec = match style.dir {
            FlexDir::Row => cs.height,
            FlexDir::Column => cs.width,
        };
        let (min_c, max_c) = match style.dir {
            FlexDir::Row => (cs.min_h, cs.max_h.max(cs.min_h)),
            FlexDir::Column => (cs.min_w, cs.max_w.max(cs.min_w)),
        };

        let c = match c_spec {
            SizeMode::Fixed(v) => v.clamp(min_c, max_c).min(cross_avail),
            SizeMode::Percent(p) => {
                let raw = u16::try_from((u32::from(cross_avail) * u32::from(p.min(100))) / 100)
                    .unwrap_or(u16::MAX);
                raw.clamp(min_c, max_c).min(cross_avail)
            }
            SizeMode::Fill(_) => cross_avail.clamp(min_c, max_c).min(cross_avail),
            SizeMode::Content => {
                if style.align == Align::Stretch {
                    cross_avail.clamp(min_c, max_c).min(cross_avail)
                } else {
                    let (iw, ih) = measure_node(
                        nodes,
                        c_idx,
                        if style.dir == FlexDir::Row {
                            m
                        } else {
                            cross_avail
                        },
                    );
                    let raw = match style.dir {
                        FlexDir::Row => ih,
                        FlexDir::Column => iw,
                    };
                    raw.clamp(min_c, max_c).min(cross_avail)
                }
            }
        };

        let cross_offset = match style.align {
            Align::Start | Align::Stretch => 0,
            Align::Center => cross_avail.saturating_sub(c) / 2,
            Align::End => cross_avail.saturating_sub(c),
        };

        let child_rect = match style.dir {
            FlexDir::Row => Rect::new(inner.x + cursor, inner.y + cross_offset, m, c),
            FlexDir::Column => Rect::new(inner.x + cross_offset, inner.y + cursor, c, m),
        };

        layout_recursive(nodes, c_idx, child_rect, out);
        cursor = cursor
            .saturating_add(m)
            .saturating_add(style.gap)
            .saturating_add(extra_gap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestNode {
        style: LayoutStyle,
        children: Vec<usize>,
        intrinsic: (u16, u16),
    }

    impl LayoutNode for TestNode {
        fn style(&self) -> LayoutStyle {
            self.style
        }
        fn children(&self) -> &[usize] {
            &self.children
        }
        fn intrinsic_size(&self, _max_w: u16) -> (u16, u16) {
            self.intrinsic
        }
        fn is_visible(&self) -> bool {
            true
        }
    }

    #[test]
    fn fill_siblings_have_zero_jitter_across_resize_sweep() {
        let nodes = vec![
            TestNode {
                style: LayoutStyle {
                    dir: FlexDir::Row,
                    width: SizeMode::Fill(1),
                    height: SizeMode::Fill(1),
                    gap: 1,
                    padding: Edges::all(1),
                    ..Default::default()
                },
                children: vec![1, 2, 3],
                intrinsic: (0, 0),
            },
            TestNode {
                style: LayoutStyle {
                    width: SizeMode::Fill(1),
                    height: SizeMode::Fill(1),
                    ..Default::default()
                },
                children: vec![],
                intrinsic: (5, 1),
            },
            TestNode {
                style: LayoutStyle {
                    width: SizeMode::Fill(2),
                    height: SizeMode::Fill(1),
                    ..Default::default()
                },
                children: vec![],
                intrinsic: (5, 1),
            },
            TestNode {
                style: LayoutStyle {
                    width: SizeMode::Fixed(10),
                    height: SizeMode::Fill(1),
                    ..Default::default()
                },
                children: vec![],
                intrinsic: (10, 1),
            },
        ];

        let mut prev = vec![Rect::default(); nodes.len()];
        for w in 40u16..=160 {
            let mut out = vec![Rect::default(); nodes.len()];
            solve_layout(&nodes, 0, Rect::new(0, 0, w, 24), &mut out);
            if w > 40 {
                for i in 0..nodes.len() {
                    assert!(
                        out[i].w >= prev[i].w,
                        "node {i} shrank from {} to {} at width {w}",
                        prev[i].w,
                        out[i].w
                    );
                }
            }
            assert_eq!(out[1].w + out[2].w + out[3].w + 2, w - 2);
            prev = out;
        }
    }
}
