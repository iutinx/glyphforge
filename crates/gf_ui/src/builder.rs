//! Declarative builder API for constructing [`UiTree`]s (`docs/architecture.md` §10.1).

use gf_cellgrid::Rgba8;

use crate::anim::{UiAnimKind, UiAnimState};
use crate::canvas::BackplateMode;
use crate::events::NodeId;
use crate::layout::{Align, Edges, FlexDir, Justify, LayoutStyle, SizeMode};
use crate::text::{Text, TextAlign, grapheme_count};
use crate::tree::UiTree;
use crate::widgets::{DividerDir, MenuItem, PromptEntry, TabPage, Widget};

/// Fluent node builder that inserts into a [`UiTree`].
pub struct NodeBuilder {
    widget: Widget,
    layout: LayoutStyle,
    tag: Option<String>,
    anim: Option<UiAnimState>,
    children: Vec<NodeBuilder>,
}

impl NodeBuilder {
    /// Creates a builder from a [`Widget`] and default [`LayoutStyle`].
    #[must_use]
    pub fn new(widget: Widget) -> Self {
        Self {
            widget,
            layout: LayoutStyle::default(),
            tag: None,
            anim: None,
            children: Vec::new(),
        }
    }

    /// Assigns a string tag returned in [`crate::UiEvent`]s.
    #[must_use]
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Sets the index a menu's cursor starts at, clamped to its items.
    ///
    /// A tree that is rebuilt every frame forgets its cursor; the game
    /// carries the last one back in here (a `UiEvent::MenuMoved` says
    /// where it went, `UiEvent::MenuSelected` where it confirmed).
    #[must_use]
    pub fn selected(mut self, index: usize) -> Self {
        if let Widget::Menu {
            items, selected, ..
        } = &mut self.widget
        {
            *selected = index.min(items.len().saturating_sub(1));
        }
        self
    }

    /// Sets the gap between children in cells.
    #[must_use]
    pub fn gap(mut self, gap: u16) -> Self {
        self.layout.gap = gap;
        self
    }

    /// Sets uniform inner padding in cells.
    #[must_use]
    pub fn padding(mut self, pad: u16) -> Self {
        self.layout.padding = Edges::all(pad);
        self
    }

    /// Sets explicit width rule.
    #[must_use]
    pub fn width(mut self, width: SizeMode) -> Self {
        self.layout.width = width;
        self
    }

    /// Sets explicit height rule.
    #[must_use]
    pub fn height(mut self, height: SizeMode) -> Self {
        self.layout.height = height;
        self
    }

    /// Sets cross-axis alignment.
    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.layout.align = align;
        self
    }

    /// Sets main-axis justification.
    #[must_use]
    pub fn justify(mut self, justify: Justify) -> Self {
        self.layout.justify = justify;
        self
    }

    /// Attaches an initial UI animation.
    #[must_use]
    pub fn anim(mut self, kind: UiAnimKind) -> Self {
        self.anim = Some(UiAnimState::new(kind));
        self
    }

    /// Appends a child builder.
    #[must_use]
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    /// Materializes this builder subtree into `tree` and returns its root [`NodeId`].
    pub fn build(self, tree: &mut UiTree) -> NodeId {
        let id = tree.add_node(self.widget, self.layout);
        if let Some(node) = tree.get_mut(id) {
            node.tag = self.tag;
            node.anim = self.anim;
        }
        for child in self.children {
            let cid = child.build(tree);
            tree.add_child(id, cid);
        }
        id
    }
}

/// Vertical flex container.
#[must_use]
pub fn column() -> NodeBuilder {
    let mut b = NodeBuilder::new(Widget::Container);
    b.layout.dir = FlexDir::Column;
    b
}

/// Horizontal flex container.
#[must_use]
pub fn row() -> NodeBuilder {
    let mut b = NodeBuilder::new(Widget::Container);
    b.layout.dir = FlexDir::Row;
    b
}

/// Bordered panel with 1-cell default padding.
#[must_use]
pub fn panel(title: impl Into<Text>) -> NodeBuilder {
    let mut b = NodeBuilder::new(Widget::Panel {
        title: Some(title.into()),
        border: None,
        backplate: None,
        shadow: None,
    });
    b.layout.padding = Edges::all(1);
    b
}

/// Bordered panel with explicit backplate override.
#[must_use]
pub fn panel_with_backplate(title: impl Into<Text>, backplate: BackplateMode) -> NodeBuilder {
    let mut b = NodeBuilder::new(Widget::Panel {
        title: Some(title.into()),
        border: None,
        backplate: Some(backplate),
        shadow: None,
    });
    b.layout.padding = Edges::all(1);
    b
}

/// Single or wrapped text label.
#[must_use]
pub fn label(text: impl Into<Text>) -> NodeBuilder {
    NodeBuilder::new(Widget::Label {
        text: text.into(),
        align: TextAlign::Left,
        wrap: true,
        fg: None,
        bold: false,
    })
}

/// Typewriter-animated text label.
#[must_use]
pub fn typewriter_label(text: impl Into<String>, chars_per_sec: f32) -> NodeBuilder {
    let s = text.into();
    let total = grapheme_count(&s);
    label(s).anim(UiAnimKind::Typewriter {
        chars_per_sec,
        total_graphemes: total,
    })
}

/// Selectable vertical menu.
#[must_use]
pub fn menu<I, T>(items: I) -> NodeBuilder
where
    I: IntoIterator<Item = T>,
    T: Into<Text>,
{
    NodeBuilder::new(Widget::Menu {
        items: items.into_iter().map(MenuItem::new).collect(),
        selected: 0,
        scroll: 0,
        wrap_around: true,
    })
}

/// Focusable push button.
#[must_use]
pub fn button(label: impl Into<Text>) -> NodeBuilder {
    NodeBuilder::new(Widget::Button {
        label: label.into(),
        enabled: true,
    })
}

/// Sub-cell progress / HP bar.
#[must_use]
pub fn bar(value: u32, max: u32, fg: Option<Rgba8>) -> NodeBuilder {
    NodeBuilder::new(Widget::Bar {
        value,
        max,
        fg,
        show_text: true,
    })
}

/// Horizontal tab strip.
#[must_use]
pub fn tabs<I, T>(titles: I) -> NodeBuilder
where
    I: IntoIterator<Item = T>,
    T: Into<Text>,
{
    NodeBuilder::new(Widget::Tabs {
        tabs: titles.into_iter().map(TabPage::new).collect(),
        active: 0,
    })
}

/// Modal dialog box.
#[must_use]
pub fn dialog(title: impl Into<Text>, input_context: Option<String>, open: bool) -> NodeBuilder {
    let mut b = NodeBuilder::new(Widget::Dialog {
        title: title.into(),
        input_context,
        open,
    });
    b.layout.padding = Edges::all(1);
    b
}

/// Flexible spacer.
#[must_use]
pub fn spacer() -> NodeBuilder {
    NodeBuilder::new(Widget::Spacer)
        .width(SizeMode::Fill(1))
        .height(SizeMode::Fill(1))
}

/// Horizontal or vertical divider.
#[must_use]
pub fn divider(dir: DividerDir) -> NodeBuilder {
    NodeBuilder::new(Widget::Divider(dir))
}

/// Device-aware prompt bar.
#[must_use]
pub fn prompt_bar(entries: Vec<PromptEntry>) -> NodeBuilder {
    NodeBuilder::new(Widget::PromptBar { entries })
}
