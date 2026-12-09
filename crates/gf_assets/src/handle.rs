//! The handles: what a piece of code holds of an asset.
//!
//! An asset is identified by its [`AssetId`], not by its path, so moving or
//! renaming a file does not break the references to it
//! (docs/architecture.md 11.1).
//!
//! A handle is strong: as long as one is alive the asset is alive, and the
//! server can say that the asset is gone. A [`WeakHandle`] is the other
//! half: it does not keep the asset alive, and it can be asked whether the
//! asset still is.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gf_core::ids::AssetId;

/// What a handle points at.
pub(crate) struct HandleState {
    /// The id of the asset.
    id: AssetId,
    /// Whether the asset is still there.
    alive: AtomicBool,
}

impl HandleState {
    /// The state of an asset that is there.
    pub(crate) fn new(id: AssetId) -> Self {
        Self {
            id,
            alive: AtomicBool::new(true),
        }
    }

    /// The id of the asset.
    pub(crate) fn id(&self) -> AssetId {
        self.id
    }

    /// Says that the asset is gone.
    pub(crate) fn kill(&self) {
        self.alive.store(false, Ordering::Relaxed);
    }

    /// Whether the asset is still there.
    pub(crate) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

/// A strong handle to an asset.
///
/// The handle is cheap to copy and is not tied to the file the asset came
/// from: it holds the id of the asset, which does not change when the file
/// is edited and the asset is loaded again.
pub struct Handle<T> {
    /// The state the handle points at.
    state: Arc<HandleState>,
    /// The kind of asset the handle is for.
    marker: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// A handle to an asset that is there.
    #[must_use]
    pub fn new(id: AssetId) -> Self {
        Self::from_state(Arc::new(HandleState::new(id)))
    }

    /// A handle built from the state of an asset.
    pub(crate) fn from_state(state: Arc<HandleState>) -> Self {
        Self {
            state,
            marker: PhantomData,
        }
    }

    /// The id of the asset.
    #[must_use]
    pub fn id(&self) -> AssetId {
        self.state.id()
    }

    /// Whether the asset is still there.
    ///
    /// A handle of an asset that failed to load is not alive, and the
    /// server has nothing for it.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.is_alive()
    }

    /// The weak half of this handle.
    #[must_use]
    pub fn downgrade(&self) -> WeakHandle<T> {
        WeakHandle {
            id: self.state.id(),
            state: Arc::downgrade(&self.state),
            marker: PhantomData,
        }
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        Self::from_state(Arc::clone(&self.state))
    }
}

impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl<T> Eq for Handle<T> {}

impl<T> std::hash::Hash for Handle<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

impl<T> std::fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "handle({})", self.id())
    }
}

/// A weak handle to an asset.
///
/// The weak handle does not keep the asset alive. It is what a piece of
/// code holds when it wants to know whether the asset is still there, and
/// not to keep it there itself.
pub struct WeakHandle<T> {
    /// The id of the asset, which is known even when the asset is not.
    id: AssetId,
    /// The state of the asset, if it is still there.
    state: std::sync::Weak<HandleState>,
    /// The kind of asset the handle is for.
    marker: PhantomData<fn() -> T>,
}

impl<T> WeakHandle<T> {
    /// The id of the asset.
    #[must_use]
    pub fn id(&self) -> AssetId {
        self.id
    }

    /// Whether the asset is still there.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.state.strong_count() > 0
    }

    /// The strong handle, if the asset is still there.
    #[must_use]
    pub fn upgrade(&self) -> Option<Handle<T>> {
        self.state.upgrade().map(Handle::from_state)
    }
}

impl<T> Clone for WeakHandle<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            state: self.state.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> std::fmt::Debug for WeakHandle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "weak handle({})", self.id)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{Hash, Hasher};

    use super::*;

    #[test]
    fn a_handle_knows_its_asset() {
        let id = AssetId::new();
        let handle = Handle::<u32>::new(id);
        assert_eq!(handle.id(), id);
        assert!(handle.is_alive());
    }

    #[test]
    fn two_handles_of_one_asset_are_the_same_handle() {
        let id = AssetId::new();
        let one = Handle::<u32>::new(id);
        let other = one.clone();
        assert_eq!(one, other);

        let mut first = std::collections::hash_map::DefaultHasher::new();
        one.hash(&mut first);
        let mut second = std::collections::hash_map::DefaultHasher::new();
        other.hash(&mut second);
        assert_eq!(first.finish(), second.finish(), "the handles hash the same");
    }

    #[test]
    fn a_weak_handle_does_not_keep_the_asset_alive() {
        let handle = Handle::<u32>::new(AssetId::new());
        let weak = handle.downgrade();
        assert!(weak.is_alive());
        assert!(weak.upgrade().is_some());

        drop(handle);
        assert!(!weak.is_alive());
        assert!(weak.upgrade().is_none());
        assert_eq!(weak.id(), weak.id());
    }

    #[test]
    fn a_dead_asset_is_not_alive() {
        let state = Arc::new(HandleState::new(AssetId::new()));
        let handle = Handle::<u32>::from_state(Arc::clone(&state));
        assert!(handle.is_alive());

        state.kill();
        assert!(!handle.is_alive());
    }
}
