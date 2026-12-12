//! Glyph sets: which characters a layer can draw, and how they are grouped.
//!
//! A glyph set is a list of code points, grouped with tags, and a fallback
//! glyph for the characters it does not have (docs/architecture.md 9.9). The
//! tags are what the glyphize modes use: a ramp picks from the dense glyphs,
//! the edge mode from the diagonal ones, and so on.

use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use serde::{Deserialize, Serialize};

/// The version of the glyph set file format.
pub const GLYPH_SET_FILE_VERSION: u32 = 1;

/// The identifier of a glyph set.
///
/// The sets are registered by the app layer, so the identifier is small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphSetId(u32);

impl GlyphSetId {
    /// The identifier of a set.
    #[must_use]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// The number behind the identifier.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A tag that groups the glyphs of a set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GlyphTag(Cow<'static, str>);

impl GlyphTag {
    /// The dense glyphs a ramp is built from.
    pub const RAMP_DENSE: Self = Self(Cow::Borrowed("ramp:dense"));
    /// The diagonal glyphs the edge mode picks from.
    pub const EDGE_DIAGONAL: Self = Self(Cow::Borrowed("edge:diag"));
    /// The single-line box drawing glyphs.
    pub const BOX_SINGLE: Self = Self(Cow::Borrowed("box:single"));
    /// The block glyphs that shade an area.
    pub const BLOCK_SHADE: Self = Self(Cow::Borrowed("block:shade"));
    /// The sparkles that mark a highlight.
    pub const SPARKLE: Self = Self(Cow::Borrowed("sparkle"));

    /// A tag from its text name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(Cow::Owned(name.into()))
    }

    /// The tag as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A range of code points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodePointRange {
    /// The first character of the range.
    pub start: char,
    /// The last character of the range.
    pub end: char,
}

impl CodePointRange {
    /// A range of code points.
    ///
    /// A range that runs backwards is empty.
    #[must_use]
    pub fn new(start: char, end: char) -> Self {
        Self { start, end }
    }

    /// How many characters the range holds.
    #[must_use]
    pub fn len(self) -> usize {
        let start = u32::from(self.start);
        let end = u32::from(self.end);
        if end < start {
            0
        } else {
            (end - start) as usize + 1
        }
    }

    /// Whether the range holds no characters at all.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Whether the range holds that character.
    #[must_use]
    pub fn contains(self, ch: char) -> bool {
        u32::from(ch) >= u32::from(self.start) && u32::from(ch) <= u32::from(self.end)
    }
}

/// A glyph set: the characters a layer can draw.
///
/// The set remembers the order in which its characters were added (so the
/// baker keeps the atlas indices stable) as well as a sorted map for lookup
/// and tags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphSet {
    id: GlyphSetId,
    fallback: Option<char>,
    order: Vec<char>,
    glyphs: BTreeMap<char, BTreeSet<GlyphTag>>,
}

impl GlyphSet {
    /// An empty set.
    #[must_use]
    pub fn new(id: GlyphSetId) -> Self {
        Self {
            id,
            fallback: None,
            order: Vec::new(),
            glyphs: BTreeMap::new(),
        }
    }

    /// The identifier of the set.
    #[must_use]
    pub const fn id(&self) -> GlyphSetId {
        self.id
    }

    /// The glyph drawn for a character the set does not have.
    #[must_use]
    pub const fn fallback(&self) -> Option<char> {
        self.fallback
    }

    /// Sets the fallback glyph.
    #[must_use]
    pub fn with_fallback(mut self, ch: char) -> Self {
        self.fallback = Some(ch);
        self
    }

    /// Adds a character, with its tags.
    ///
    /// Returns whether the character was new (either as a glyph or with new tags).
    pub fn add(&mut self, ch: char, tags: impl IntoIterator<Item = GlyphTag>) -> bool {
        let is_new = !self.glyphs.contains_key(&ch);
        if is_new {
            self.order.push(ch);
        }
        let entry = self.glyphs.entry(ch).or_default();
        let mut added = is_new;
        for tag in tags {
            added |= entry.insert(tag);
        }
        added
    }

    /// Adds every character of a range, with the same tags.
    ///
    /// Returns how many characters were added.
    pub fn add_range(
        &mut self,
        range: CodePointRange,
        tags: impl IntoIterator<Item = GlyphTag>,
    ) -> usize {
        let tags: Vec<GlyphTag> = tags.into_iter().collect();
        let mut added = 0;
        for code in u32::from(range.start)..=u32::from(range.end) {
            if let Some(ch) = char::from_u32(code) {
                let is_new = !self.glyphs.contains_key(&ch);
                self.add(ch, tags.iter().cloned());
                if is_new {
                    added += 1;
                }
            }
        }
        added
    }

    /// Whether the set has that character.
    #[must_use]
    pub fn contains(&self, ch: char) -> bool {
        self.glyphs.contains_key(&ch)
    }

    /// The tags of a character.
    #[must_use]
    pub fn tags_of(&self, ch: char) -> Option<&BTreeSet<GlyphTag>> {
        self.glyphs.get(&ch)
    }

    /// The characters with a tag, in order.
    #[must_use]
    pub fn with_tag(&self, tag: &GlyphTag) -> Vec<char> {
        self.glyphs
            .iter()
            .filter(|(_, tags)| tags.contains(tag))
            .map(|(ch, _)| *ch)
            .collect()
    }

    /// How many characters the set holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// Whether the set holds no characters at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// The characters of the set, in code-point order.
    pub fn iter(&self) -> impl Iterator<Item = (char, &BTreeSet<GlyphTag>)> {
        self.glyphs.iter().map(|(ch, tags)| (*ch, tags))
    }

    /// The characters of the set, in the order they were added.
    ///
    /// The baker uses this order so that atlas indices stay stable when a
    /// block with lower code points sits at the end of the file.
    #[must_use]
    pub fn characters(&self) -> &[char] {
        &self.order
    }
}

/// One entry in a [`GlyphSetFile`], in the order the glyphs are baked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlyphSetEntry {
    /// An inclusive range of code points.
    Range {
        /// What the range is for, for logs and format docs.
        name: String,
        /// The first character of the range.
        start: char,
        /// The last character of the range.
        end: char,
        /// Tags applied to every character in the range.
        #[serde(default)]
        tags: Vec<String>,
    },
    /// Explicit characters, written as one string.
    Chars {
        /// What the group is for.
        name: String,
        /// The characters, in the order they should appear.
        chars: String,
        /// Tags applied to every character in the group.
        #[serde(default)]
        tags: Vec<String>,
    },
}

/// A glyph set as it is written to disk.
///
/// The file starts with `version: 1` and lists the entries in bake order
/// (`docs/formats/glyph_set.md`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlyphSetFile {
    /// The version of the format.
    pub version: u32,
    /// Drawn for a character the set does not have (docs/architecture.md 9.9).
    #[serde(default)]
    pub fallback: Option<char>,
    /// The entries, in the order the glyphs are numbered.
    pub entries: Vec<GlyphSetEntry>,
}

impl Versioned for GlyphSetFile {
    const VERSION: u32 = GLYPH_SET_FILE_VERSION;
}

impl GlyphSetFile {
    /// Reads a glyph set file through the versioned reader.
    ///
    /// The migration chain is empty at version 1; the first change of the
    /// format's shape adds a step here (see `docs/formats/versioned_ron.md`).
    ///
    /// # Errors
    ///
    /// Returns an [`AssetError`] if the file cannot be parsed, has an unknown
    /// or unsupported version, is missing `entries`, or has unknown fields when
    /// `strict` is set.
    pub fn read(bytes: &[u8], path: &Path, strict: bool) -> Result<Self, AssetError> {
        read_versioned(bytes, path, &[], strict, &["entries"])
    }

    /// Converts the file into a [`GlyphSet`], keeping the authored order.
    #[must_use]
    pub fn to_set(&self, id: GlyphSetId) -> GlyphSet {
        let mut set = GlyphSet::new(id);
        if let Some(ch) = self.fallback {
            set = set.with_fallback(ch);
        }
        for entry in &self.entries {
            match entry {
                GlyphSetEntry::Range {
                    start, end, tags, ..
                } => {
                    let tags: Vec<GlyphTag> =
                        tags.iter().map(|t| GlyphTag::new(t.clone())).collect();
                    set.add_range(CodePointRange::new(*start, *end), tags);
                }
                GlyphSetEntry::Chars { chars, tags, .. } => {
                    let tags: Vec<GlyphTag> =
                        tags.iter().map(|t| GlyphTag::new(t.clone())).collect();
                    for ch in chars.chars() {
                        set.add(ch, tags.iter().cloned());
                    }
                }
            }
        }
        set
    }
}

/// The asset-layer loader for glyph set files.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlyphSetLoader;

impl AssetLoader for GlyphSetLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file = GlyphSetFile::read(bytes, path, files.is_strict())?;
        Ok(Box::new(file.to_set(GlyphSetId::default())))
    }
}

/// A ramp: the glyphs a brightness picks from.
///
/// The ramp is ordered from the darkest to the brightest, and the glyphize
/// mode A picks the one that matches the brightness of the cell
/// (docs/architecture.md 9.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphRamp {
    glyphs: Vec<char>,
}

impl GlyphRamp {
    /// A ramp of those glyphs, darkest first.
    #[must_use]
    pub fn new(glyphs: Vec<char>) -> Self {
        Self { glyphs }
    }

    /// The glyphs of the ramp, in order.
    #[must_use]
    pub fn glyphs(&self) -> &[char] {
        &self.glyphs
    }

    /// The glyph for a brightness.
    ///
    /// The brightness is in 0..1; the ends pick the first and the last
    /// glyph, and anything outside is clamped.
    #[must_use]
    pub fn select(&self, luma: f32) -> Option<char> {
        if self.glyphs.is_empty() {
            return None;
        }
        let last = self.glyphs.len().saturating_sub(1);
        // The rule is the one the architecture gives: floor(luma * (len-1)).
        // The glyph count is small and the brightness is in 0..1, so the
        // conversions lose nothing that matters.
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let index = (luma.clamp(0.0, 1.0) * last as f32).floor() as usize;
        self.glyphs.get(index).copied()
    }

    /// How many glyphs the ramp holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// Whether the ramp holds no glyphs at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_holds_its_characters() {
        let mut set = GlyphSet::new(GlyphSetId::new(1));
        set.add('a', [GlyphTag::RAMP_DENSE]);
        set.add('b', [GlyphTag::RAMP_DENSE, GlyphTag::SPARKLE]);

        assert!(set.contains('a'));
        assert!(!set.contains('z'));
        assert_eq!(set.len(), 2);
        assert_eq!(set.with_tag(&GlyphTag::SPARKLE), vec!['b']);
        assert_eq!(set.with_tag(&GlyphTag::RAMP_DENSE), vec!['a', 'b']);
    }

    #[test]
    fn a_range_adds_every_character() {
        let mut set = GlyphSet::new(GlyphSetId::new(1));
        let added = set.add_range(CodePointRange::new('a', 'e'), [GlyphTag::RAMP_DENSE]);
        assert_eq!(added, 5);
        assert!(set.contains('c'));
        assert_eq!(set.with_tag(&GlyphTag::RAMP_DENSE).len(), 5);
    }

    #[test]
    fn the_characters_come_out_in_order() {
        let mut set = GlyphSet::new(GlyphSetId::new(1));
        set.add('z', []);
        set.add('a', []);
        set.add('m', []);
        let characters: Vec<char> = set.iter().map(|(ch, _)| ch).collect();
        assert_eq!(
            characters,
            vec!['a', 'm', 'z'],
            "the order does not depend on a hash"
        );
    }

    #[test]
    fn a_backwards_range_holds_nothing() {
        let range = CodePointRange::new('z', 'a');
        assert!(range.is_empty());
        assert_eq!(range.len(), 0);
        assert!(!range.contains('m'));
    }

    #[test]
    fn a_ramp_picks_the_glyph_of_the_brightness() {
        // The rule is the one the architecture gives: floor(luma * (len-1)).
        let ramp = GlyphRamp::new(vec![' ', '.', ':', '@']);
        assert_eq!(ramp.select(0.0), Some(' '));
        assert_eq!(ramp.select(1.0), Some('@'));
        assert_eq!(ramp.select(0.5), Some('.'), "floor(0.5 * 3) is 1");
        assert_eq!(ramp.select(0.7), Some(':'), "floor(0.7 * 3) is 2");
        assert_eq!(ramp.select(-1.0), Some(' '), "the ends are clamped");
        assert_eq!(ramp.select(2.0), Some('@'));
    }

    #[test]
    fn an_empty_ramp_picks_nothing() {
        assert_eq!(GlyphRamp::default().select(0.5), None);
    }

    #[test]
    fn the_fallback_is_remembered() {
        let set = GlyphSet::new(GlyphSetId::new(2)).with_fallback('?');
        assert_eq!(set.fallback(), Some('?'));
    }

    #[test]
    fn authored_order_places_cyrillic_after_braille() {
        let mut set = GlyphSet::new(GlyphSetId::new(1));
        set.add_range(CodePointRange::new(' ', '~'), []);
        set.add_range(CodePointRange::new('\u{2800}', '\u{28ff}'), []);
        set.add_range(CodePointRange::new('\u{0401}', '\u{0451}'), []);

        let chars = set.characters();
        let braille_end = chars
            .iter()
            .position(|&c| c == '\u{28ff}')
            .expect("braille end");
        let cyrillic_yo = chars
            .iter()
            .position(|&c| c == '\u{0401}')
            .expect("cyrillic yo");
        assert!(
            cyrillic_yo > braille_end,
            "authored order keeps cyrillic after braille, unlike code-point order"
        );
        // iter() remains sorted by code point.
        let first_sorted = set.iter().next().map(|(c, _)| c);
        assert_eq!(first_sorted, Some(' '));
    }

    #[test]
    fn a_glyph_set_file_round_trips_and_preserves_order() {
        let ron = r#"
(
    version: 1,
    fallback: Some('?'),
    entries: [
        Range(name: "ascii", start: ' ', end: '"'),
        Chars(name: "extras", chars: "✦*", tags: ["sparkle"]),
        Range(name: "cyrillic", start: '\u{0401}', end: '\u{0401}'),
    ],
)
"#;
        let file = GlyphSetFile::read(ron.as_bytes(), Path::new("set.glyphset.ron"), true)
            .expect("valid v1 glyph set");
        let set = file.to_set(GlyphSetId::new(1));
        assert_eq!(set.fallback(), Some('?'));
        assert_eq!(set.characters(), &[' ', '!', '"', '✦', '*', '\u{0401}']);
        assert_eq!(set.with_tag(&GlyphTag::SPARKLE), vec!['*', '✦']);
    }

    #[test]
    fn a_glyph_set_of_an_unknown_version_is_refused() {
        let ron = "(version: 99, entries: [])";
        let err = GlyphSetFile::read(ron.as_bytes(), Path::new("set.glyphset.ron"), false)
            .expect_err("version 99 must be refused");
        assert!(matches!(err, AssetError::Version { found: 99, .. }));
    }

    #[test]
    fn a_glyph_set_with_unknown_fields_warns_in_dev_and_errors_in_strict() {
        let ron = "(version: 1, entries: [], extra: 42)";
        assert!(
            GlyphSetFile::read(ron.as_bytes(), Path::new("set.glyphset.ron"), false).is_ok(),
            "dev mode warns and succeeds"
        );
        let err = GlyphSetFile::read(ron.as_bytes(), Path::new("set.glyphset.ron"), true)
            .expect_err("strict mode refuses unknown fields");
        assert!(matches!(err, AssetError::UnknownFields { .. }));
    }

    #[test]
    fn the_default_glyph_set_file_loads_through_asset_server() {
        let mut path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.pop();
        path.pop();
        path.push("assets/fonts/glyph_sets/default.glyphset.ron");

        let mut server = gf_assets::AssetServer::new().strict();
        server.add_loader(Box::new(GlyphSetLoader));
        let handle = server.load::<GlyphSet>(&path);
        let events = server.drain_events();
        let set = server
            .get(&handle)
            .unwrap_or_else(|| panic!("default glyph set failed to load: {events:?}"));
        assert_eq!(set.characters().first(), Some(&' '));
        assert_eq!(set.fallback(), Some('?'));
    }
}
