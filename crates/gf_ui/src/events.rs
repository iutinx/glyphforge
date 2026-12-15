//! UI node identifiers and events emitted to game systems.
//!
//! `gf_ui` never mutates simulation state directly; it emits [`UiEvent`]s that
//! game systems convert into deterministic simulation commands
//! (`docs/architecture.md` §10.1).

use serde::{Deserialize, Serialize};

/// Opaque handle to a node inside a [`crate::UiTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub u32);

/// Events produced by UI interaction in `FrameStage::PreRender`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UiEvent {
    /// A focusable [`crate::Widget::Button`] was activated.
    Activated {
        /// Node that fired.
        node: NodeId,
        /// Optional string tag assigned by the caller.
        tag: Option<String>,
    },
    /// A menu or list item was confirmed.
    MenuSelected {
        /// Menu node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// Selected item index.
        index: usize,
    },
    /// A menu's cursor moved without confirming.
    ///
    /// A tree that is rebuilt every frame forgets its cursor; the game
    /// carries the index back in on the next build through the menu's
    /// `selected`.
    MenuMoved {
        /// Menu node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// The index the cursor moved to.
        index: usize,
    },
    /// Active tab changed on a [`crate::Widget::Tabs`] widget.
    TabChanged {
        /// Tabs node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// New active tab index.
        index: usize,
    },
    /// A cell inside a [`crate::Widget::Grid`] was activated.
    GridSelected {
        /// Grid node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// Column index.
        col: usize,
        /// Row index.
        row: usize,
    },
    /// A [`crate::Widget::TextInput`] value changed.
    TextChanged {
        /// Input node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// Current text value.
        value: String,
    },
    /// A [`crate::Widget::TextInput`] was submitted with Enter.
    TextSubmitted {
        /// Input node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// Submitted text value.
        value: String,
    },
    /// A modal [`crate::Widget::Dialog`] was closed.
    DialogClosed {
        /// Dialog node ID.
        node: NodeId,
        /// Optional string tag.
        tag: Option<String>,
        /// `true` if confirmed, `false` if cancelled.
        confirmed: bool,
    },
    /// Requests pushing a named input context onto `gf_input::Actions`.
    PushInputContext(String),
    /// Requests popping a named input context from `gf_input::Actions`.
    PopInputContext(String),
}
