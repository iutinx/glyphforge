//! The identities of the entities of the simulation.
//!
//! Every entity of the simulation has a stable identity, handed out by
//! the simulation and never reused within a run, so that a replay means
//! the same thing (docs/architecture.md 6.7).

use gf_core::ids::SimId;

/// The allocator of the identities of the entities.
///
/// The identities are handed out in order, from one, and never reused
/// within a run. Zero is left alone, so that it can stand for "no
/// entity".
#[derive(Clone, Debug)]
pub struct SimIdAllocator {
    /// The next identity to hand out.
    next: u64,
}

impl Default for SimIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl SimIdAllocator {
    /// An allocator that has handed out nothing.
    ///
    /// The first identity is one, so that zero stands for "no entity".
    #[must_use]
    pub fn new() -> Self {
        Self { next: 1 }
    }

    /// Hands out the next identity.
    pub fn allocate(&mut self) -> SimId {
        let id = SimId::new(self.next);
        self.next = self.next.saturating_add(1);
        id
    }

    /// How many identities have been handed out.
    #[must_use]
    pub fn count(&self) -> u64 {
        // The first identity is one, so the count is one less than the
        // identity that comes next.
        self.next.saturating_sub(1)
    }

    /// Returns the raw counter for the next identity to be allocated.
    #[must_use]
    pub const fn next_raw(&self) -> u64 {
        self.next
    }

    /// Restores an allocator starting from `next` (clamped to at least 1).
    #[must_use]
    pub fn from_next(next: u64) -> Self {
        Self { next: next.max(1) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identities_are_handed_out_in_order() {
        let mut allocator = SimIdAllocator::new();
        assert_eq!(allocator.count(), 0, "nothing has been handed out");

        let first = allocator.allocate();
        let second = allocator.allocate();
        assert!(first.as_u64() < second.as_u64());
        assert_eq!(allocator.count(), 2);
    }

    #[test]
    fn an_identity_is_never_handed_out_twice() {
        let mut allocator = SimIdAllocator::new();
        let mut seen = Vec::new();
        for _ in 0..100 {
            let id = allocator.allocate().as_u64();
            assert!(!seen.contains(&id), "the identity was handed out again");
            seen.push(id);
        }
    }

    #[test]
    fn zero_is_left_alone() {
        let mut allocator = SimIdAllocator::new();
        assert_ne!(allocator.allocate().as_u64(), 0);
    }

    #[test]
    fn the_allocator_of_nothing_is_the_default_one() {
        let allocator = SimIdAllocator::default();
        assert_eq!(allocator.count(), 0);
    }
}
