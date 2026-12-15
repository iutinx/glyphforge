//! Stable identifiers.
//!
//! Two kinds of identity exist in the engine (docs/architecture.md 4.2, 6.7):
//!
//! - [`AssetId`] identifies an asset. It is derived from the canonical path
//!   of the file, so the id of an asset is the same on every machine, in
//!   every build and in the packed archive, and a data file may name its
//!   asset either by the path or by the id (docs/architecture.md 11.1).
//! - [`SimId`] identifies a simulation entity. The sim allocates these
//!   deterministically and never reuses one within a run. The allocator lives
//!   in `gf_sim`; this crate owns only the type.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

/// Stable identity of an asset.
///
/// The id is the `UUIDv5` of the canonical path of the file
/// ([`AssetId::from_path`]), which is what makes it reproducible: the same
/// file has the same id in a dev build, in a release build, in the packed
/// archive, and on every machine. The nil id ([`AssetId::nil`]) is the
/// placeholder of a reference that is not said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetId(Uuid);

impl AssetId {
    /// Creates a new random asset id.
    ///
    /// This is the id of an asset that has no file of its own: one made by
    /// the engine at run time, or one of a test. An asset that is a file
    /// gets its id from its path ([`AssetId::from_path`]), so that two runs
    /// and two machines agree on it.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// The id of the asset of a path: the `UUIDv5` of the canonical path.
    ///
    /// The path is the one the asset server is given, relative to the asset
    /// root (`"sprites/wanderer.ron"`). It is canonicalised first — forward
    /// slashes, no leading `./`, no empty segments — so that the same file
    /// named in two ways has one id.
    ///
    /// The namespace is the engine's own, so an asset id never collides
    /// with a uuid minted somewhere else.
    #[must_use]
    pub fn from_path(path: &str) -> Self {
        let canonical = canonical_path(path);
        Self(Uuid::new_v5(&ASSET_NAMESPACE, canonical.as_bytes()))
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

    /// Reads an id out of the text of a data file.
    ///
    /// The text is a uuid, or the path of the asset. The path is what a
    /// hand writes (`tileset: "tilesets/ruins.ron"`), and the uuid is what
    /// the editor writes when it saves a file: both mean the same asset
    /// (docs/architecture.md 11.1).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let trimmed = text.trim();
        Uuid::parse_str(trimmed).map_or_else(|_| Self::from_path(trimmed), Self)
    }
}

/// The namespace the ids of the paths are derived in.
///
/// The bytes read `glyphforge-asset`. They are fixed here, and changing
/// them changes the id of every asset of every project, so they do not
/// change.
const ASSET_NAMESPACE: Uuid = Uuid::from_bytes(*b"glyphforge-asset");

/// The canonical form of an asset path.
///
/// Forward slashes, no leading `./`, no empty segment, no trailing slash,
/// so that `"assets/./sprites//wanderer.ron"` and
/// `"assets\\sprites\\wanderer.ron"` are the one file they are.
fn canonical_path(path: &str) -> Cow<'_, str> {
    if !path.contains(['/', '\\', '.']) {
        return Cow::Borrowed(path);
    }
    let mut out = String::with_capacity(path.len());
    for segment in path.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(segment);
    }
    Cow::Owned(out)
}

impl Serialize for AssetId {
    /// The id is written as its uuid, in the human-readable formats.
    ///
    /// The binary formats (the saves and the replays) carry the sixteen
    /// bytes of the uuid, which is what they always carried.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AssetId {
    /// Reads a uuid, or the path of an asset.
    ///
    /// The human-readable formats (RON) take either; the binary formats
    /// take the sixteen bytes of the uuid.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if deserializer.is_human_readable() {
            deserializer.deserialize_any(TextVisitor)
        } else {
            Uuid::deserialize(deserializer).map(Self)
        }
    }
}

/// Reads the text of an asset reference: a uuid, or a path.
struct TextVisitor;

impl<'de> serde::de::Visitor<'de> for TextVisitor {
    type Value = AssetId;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("an asset id: the uuid of the asset, or the path of its file")
    }

    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
        if text.trim().is_empty() {
            return Err(E::custom("an asset id is a uuid or a path, not nothing"));
        }
        Ok(AssetId::parse(text))
    }

    fn visit_string<E: serde::de::Error>(self, text: String) -> Result<Self::Value, E> {
        self.visit_str(&text)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        // The `("uuid")` the engine's files have always written: the id
        // was a newtype of a uuid before a path could be one.
        let text = String::deserialize(deserializer)?;
        self.visit_str(&text)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        // RON reads `("uuid")` as a sequence of one, which is the form
        // the files of the engine have always carried. The one element is
        // the text of the reference.
        let Some(text) = seq.next_element::<String>()? else {
            return Err(serde::de::Error::custom("an asset id is missing"));
        };
        if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
            return Err(serde::de::Error::custom(
                "an asset id is one uuid or one path, not a list",
            ));
        }
        self.visit_str(&text)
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

    use serde::de::value::{Error as ValueError, StrDeserializer};

    const SAMPLE: u128 = 0x936d_a01f_9abd_4d9d_80c7_02af_85c8_22a8;

    fn assert_serialisable<T: Serialize + serde::de::DeserializeOwned>() {}

    /// Reads an id the way a data file does.
    fn read(text: &str) -> Result<AssetId, ValueError> {
        AssetId::deserialize(StrDeserializer::<ValueError>::new(text))
    }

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
    fn the_id_of_a_path_is_the_same_twice() {
        // The point of the id: two runs, two machines and the packed
        // archive agree on what a file is.
        assert_eq!(
            AssetId::from_path("sprites/wanderer.ron"),
            AssetId::from_path("sprites/wanderer.ron")
        );
    }

    #[test]
    fn two_paths_have_two_ids() {
        assert_ne!(
            AssetId::from_path("sprites/wanderer.ron"),
            AssetId::from_path("sprites/archivist.ron")
        );
    }

    #[test]
    fn a_path_is_canonicalised_before_it_is_hashed() {
        let one = AssetId::from_path("sprites/wanderer.ron");
        assert_eq!(one, AssetId::from_path("./sprites/wanderer.ron"));
        assert_eq!(one, AssetId::from_path("sprites//wanderer.ron"));
        assert_eq!(one, AssetId::from_path("sprites\\wanderer.ron"));
        assert_eq!(one, AssetId::from_path("/sprites/wanderer.ron"));
    }

    #[test]
    fn a_path_and_its_uuid_are_the_same_asset_in_a_file() {
        // A hand writes the path; the editor writes the uuid. Both mean
        // the one asset (docs/architecture.md 11.1).
        let by_path = read("tilesets/ruins.ron").expect("the path is read");
        let by_uuid = read(&by_path.to_string()).expect("the uuid is read");
        assert_eq!(by_path, by_uuid);
        assert_eq!(by_path, AssetId::from_path("tilesets/ruins.ron"));
    }

    #[test]
    fn a_uuid_text_is_read_as_itself() {
        let id = read("936da01f-9abd-4d9d-80c7-02af85c822a8").expect("the uuid is read");
        assert_eq!(id.as_uuid(), Uuid::from_u128(SAMPLE));
    }

    #[test]
    fn a_reference_that_is_nothing_is_refused() {
        assert!(read("").is_err());
        assert!(read("   ").is_err());
    }

    #[test]
    fn sim_ids_wrap_raw_values() {
        assert_eq!(SimId::new(7).as_u64(), 7);
        assert_eq!(SimId::default().as_u64(), 0);
        assert_eq!(SimId::new(7).to_string(), "sim 7");
    }

    #[test]
    fn ids_are_serialisable() {
        assert_serialisable::<AssetId>();
        assert_serialisable::<SimId>();
    }
}
