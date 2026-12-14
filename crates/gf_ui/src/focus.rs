//! Spatial focus graph, controller-first navigation, and modal focus trap
//! (`docs/architecture.md` §10.5).

use serde::{Deserialize, Serialize};

use crate::canvas::Rect;
use crate::events::NodeId;

/// Cardinal navigation direction for focus movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusDir {
    /// Move focus up.
    Up,
    /// Move focus down.
    Down,
    /// Move focus left.
    Left,
    /// Move focus right.
    Right,
}

/// Optional explicit neighbor overrides on a focusable node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusOverrides {
    /// Target when pressing Up.
    pub up: Option<NodeId>,
    /// Target when pressing Down.
    pub down: Option<NodeId>,
    /// Target when pressing Left.
    pub left: Option<NodeId>,
    /// Target when pressing Right.
    pub right: Option<NodeId>,
}

impl FocusOverrides {
    /// Returns the explicit override for `dir`, if any.
    #[must_use]
    pub const fn get(self, dir: FocusDir) -> Option<NodeId> {
        match dir {
            FocusDir::Up => self.up,
            FocusDir::Down => self.down,
            FocusDir::Left => self.left,
            FocusDir::Right => self.right,
        }
    }
}

/// Tracks active keyboard/gamepad focus, mouse hover, and modal focus trap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusState {
    /// Currently focused widget node.
    pub focused: Option<NodeId>,
    /// Currently mouse-hovered widget node.
    pub hovered: Option<NodeId>,
    /// Active modal dialog node trapping focus, if any.
    pub modal_root: Option<NodeId>,
}

/// Candidate node for spatial nearest-in-direction focus search.
#[derive(Clone, Copy, Debug)]
pub struct FocusCandidate {
    /// Node identifier.
    pub id: NodeId,
    /// Laid-out cell rectangle.
    pub rect: Rect,
    /// Explicit overrides on this node.
    pub overrides: FocusOverrides,
}

/// Finds the best focusable neighbor from `current` in `dir` among `candidates`.
#[must_use]
pub fn find_next_focus(
    current: Option<FocusCandidate>,
    dir: FocusDir,
    candidates: &[FocusCandidate],
) -> Option<NodeId> {
    let Some(curr) = current else {
        return candidates.first().map(|c| c.id);
    };

    if let Some(target) = curr.overrides.get(dir)
        && candidates.iter().any(|c| c.id == target)
    {
        return Some(target);
    }

    let cx = i32::from(curr.rect.x) * 2 + i32::from(curr.rect.w);
    let cy = i32::from(curr.rect.y) * 2 + i32::from(curr.rect.h);

    let mut best: Option<(i32, NodeId)> = None;
    for cand in candidates {
        if cand.id == curr.id {
            continue;
        }
        let tx = i32::from(cand.rect.x) * 2 + i32::from(cand.rect.w);
        let ty = i32::from(cand.rect.y) * 2 + i32::from(cand.rect.h);
        let dx = tx - cx;
        let dy = ty - cy;

        let (primary, perp) = match dir {
            FocusDir::Up => (-dy, dx.abs()),
            FocusDir::Down => (dy, dx.abs()),
            FocusDir::Left => (-dx, dy.abs()),
            FocusDir::Right => (dx, dy.abs()),
        };

        if primary <= 0 {
            continue;
        }
        // Weighted Manhattan distance: strongly prefer aligned widgets.
        let score = primary + perp * 2;
        match best {
            Some((best_score, _)) if score >= best_score => {}
            _ => best = Some((score, cand.id)),
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_navigation_picks_nearest_aligned_candidate() {
        let a = FocusCandidate {
            id: NodeId(1),
            rect: Rect::new(2, 2, 10, 1),
            overrides: FocusOverrides::default(),
        };
        let b = FocusCandidate {
            id: NodeId(2),
            rect: Rect::new(2, 5, 10, 1),
            overrides: FocusOverrides::default(),
        };
        let c = FocusCandidate {
            id: NodeId(3),
            rect: Rect::new(20, 4, 10, 1),
            overrides: FocusOverrides::default(),
        };
        let all = [a, b, c];
        assert_eq!(
            find_next_focus(Some(a), FocusDir::Down, &all),
            Some(NodeId(2))
        );
        assert_eq!(
            find_next_focus(Some(a), FocusDir::Right, &all),
            Some(NodeId(3))
        );
        assert_eq!(
            find_next_focus(Some(b), FocusDir::Up, &all),
            Some(NodeId(1))
        );
    }
}
