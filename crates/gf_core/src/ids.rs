//! Stable identifiers.
//!
//! Two kinds of identity exist in the engine (docs/architecture.md 4.2, 6.7):
//!
//! - [`AssetId`] identifies an asset independently of its path, so moving or
//!   renaming a file does not break references to it.
//! - [`SimId`] identifies a simulation entity. The sim allocates these
//!   deterministically and never reuses one within a run. The allocator lives
//!   in `gf_sim`; this crate owns only the type.

use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Stable identity of an asset, independent of its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssetId(Uuid);

impl AssetId {
    /// Creates a new random asset id.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// The nil id, used as a placeholder for a missing reference.
    #[must_use]
    pub const fn nil() -> Self {
        Self(Uuid::nil())
    }

    /// Wraps an existing UUID.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// Returns the wrapped UUID.
    #[must_use]
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }

    /// Returns `true` if this is the nil id.
    #[must_use]
    pub fn is_nil(self) -> bool {
        self.0.is_nil()
    }
}

impl Default for AssetId {
    fn default() -> Self {
        Self::nil()
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Stable identity of a simulation entity.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct SimId(u64);

impl SimId {
    /// Wraps a raw identifier.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw identifier.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SimId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sim {}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: u128 = 0x936d_a01f_9abd_4d9d_80c7_02af_85c8_22a8;

    fn assert_serialisable<T: Serialize + serde::de::DeserializeOwned>() {}

    #[test]
    fn asset_ids_wrap_uuids() {
        let id = AssetId::from_uuid(Uuid::from_u128(SAMPLE));
        assert_eq!(id.as_uuid(), Uuid::from_u128(SAMPLE));
        assert!(!id.is_nil());
    }

    #[test]
    fn nil_and_default_are_the_same_placeholder() {
        assert!(AssetId::nil().is_nil());
        assert_eq!(AssetId::default(), AssetId::nil());
    }

    #[test]
    fn new_asset_ids_differ() {
        assert_ne!(AssetId::new(), AssetId::new());
    }

    #[test]
    fn asset_ids_display_as_hyphenated_uuids() {
        let id = AssetId::from_uuid(Uuid::from_u128(SAMPLE));
        assert_eq!(id.to_string(), "936da01f-9abd-4d9d-80c7-02af85c822a8");
    }

    #[test]
    fn sim_ids_wrap_raw_values() {
        assert_eq!(SimId::new(7).as_u64(), 7);
        assert_eq!(SimId::default().as_u64(), 0);
        assert_eq!(SimId::new(7).to_string(), "sim 7");
    }

    #[test]
    fn ids_are_serialisable() {
        // The exact on-disk representation is pinned once RON lands with the
        // asset pipeline; for now this guards the derive.
        assert_serialisable::<AssetId>();
        assert_serialisable::<SimId>();
    }
}
