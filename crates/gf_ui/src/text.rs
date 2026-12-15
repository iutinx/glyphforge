//! Cell-based text shaping, wrapping, and localization string tables.
//!
//! Supports Latin, Cyrillic, and East Asian wide characters (2-cell width)
//! using `unicode-width` and `unicode-segmentation`. Right-to-left scripts and
//! complex shaping (Arabic, Indic) are explicitly out of scope
//! (`docs/architecture.md` §10.8).

use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_cellgrid::Rgba8;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Current version of the `*.strings.ron` localization table format.
pub const STRING_TABLE_FILE_VERSION: u32 = 1;

/// User-facing text: either a literal string or a localization key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Text {
    /// Inline literal string.
    Literal(String),
    /// Lookup key resolved against [`StringTable`].
    Key(String),
}

impl Text {
    /// Creates a literal [`Text`].
    #[must_use]
    pub fn literal(value: impl Into<String>) -> Self {
        Self::Literal(value.into())
    }

    /// Creates a localized [`Text`] key.
    #[must_use]
    pub fn key(key: impl Into<String>) -> Self {
        Self::Key(key.into())
    }

    /// Resolves this text against `table`, falling back to the key string if missing.
    #[must_use]
    pub fn resolve<'a>(&'a self, table: &'a StringTable) -> &'a str {
        match self {
            Self::Literal(s) => s.as_str(),
            Self::Key(k) => table.get(k),
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::Literal(String::new())
    }
}

impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self::Literal(value.to_owned())
    }
}

impl From<String> for Text {
    fn from(value: String) -> Self {
        Self::Literal(value)
    }
}

/// On-disk RON representation of a `*.strings.ron` localization table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringTableFile {
    /// Format version.
    pub version: u32,
    /// Key-to-localized-string entries.
    pub entries: BTreeMap<String, String>,
}

impl Default for StringTableFile {
    fn default() -> Self {
        Self {
            version: STRING_TABLE_FILE_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

impl Versioned for StringTableFile {
    const VERSION: u32 = STRING_TABLE_FILE_VERSION;
}

/// Runtime string table for `Text::key(...)` lookups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StringTable {
    entries: BTreeMap<String, String>,
}

impl StringTable {
    /// Creates a string table from a parsed [`StringTableFile`].
    #[must_use]
    pub fn from_file(file: StringTableFile) -> Self {
        Self {
            entries: file.entries,
        }
    }

    /// Inserts or replaces a localized entry.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.entries.insert(key.into(), value.into());
    }

    /// Resolves `key`, returning `key` itself as a soft fallback when absent.
    #[must_use]
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.entries.get(key).map_or(key, String::as_str)
    }
}

/// Asset loader for `*.strings.ron` localization tables.
#[derive(Debug, Default)]
pub struct StringTableLoader;

impl StringTableLoader {
    /// Migration chain for string tables (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for StringTableLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: StringTableFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["entries"],
        )?;
        Ok(Box::new(StringTable::from_file(file)))
    }
}

/// Horizontal text alignment inside a cell rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextAlign {
    /// Align to the left edge.
    #[default]
    Left,
    /// Center horizontally.
    Center,
    /// Align to the right edge.
    Right,
}

/// A styled text span inside [`RichText`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichSpan {
    /// Text content or localization key.
    pub text: Text,
    /// Optional foreground override.
    pub fg: Option<Rgba8>,
    /// Optional background override.
    pub bg: Option<Rgba8>,
    /// Whether to set [`gf_cellgrid::CellFlags::BOLD`].
    pub bold: bool,
}

impl RichSpan {
    /// Creates a plain span with no color overrides.
    #[must_use]
    pub fn plain(text: impl Into<Text>) -> Self {
        Self {
            text: text.into(),
            fg: None,
            bg: None,
            bold: false,
        }
    }

    /// Sets the foreground color override.
    #[must_use]
    pub fn fg(mut self, color: Rgba8) -> Self {
        self.fg = Some(color);
        self
    }

    /// Sets the background color override.
    #[must_use]
    pub fn bg(mut self, color: Rgba8) -> Self {
        self.bg = Some(color);
        self
    }

    /// Enables or disables bold styling.
    #[must_use]
    pub fn bold(mut self, bold: bool) -> Self {
        self.bold = bold;
        self
    }
}

/// Multi-span styled text with alignment and wrapping options.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichText {
    /// Styled spans rendered in sequence.
    pub spans: Vec<RichSpan>,
    /// Horizontal alignment.
    pub align: TextAlign,
    /// Whether lines wrap at the container width.
    pub wrap: bool,
}

impl RichText {
    /// Creates a single-span [`RichText`].
    #[must_use]
    pub fn plain(text: impl Into<Text>) -> Self {
        Self {
            spans: vec![RichSpan::plain(text)],
            align: TextAlign::Left,
            wrap: true,
        }
    }
}

/// Display width of a single extended grapheme cluster in cells (`0`, `1`, or `2`).
#[must_use]
pub fn grapheme_width(grapheme: &str) -> u16 {
    let w = grapheme.width();
    u16::try_from(w.min(2)).unwrap_or(2)
}

/// Total display width of `s` in terminal cells.
#[must_use]
pub fn text_display_width(s: &str) -> u16 {
    let mut total = 0u16;
    for g in s.graphemes(true) {
        total = total.saturating_add(grapheme_width(g));
    }
    total
}

/// Counts extended grapheme clusters in `s`.
#[must_use]
pub fn grapheme_count(s: &str) -> usize {
    s.graphemes(true).count()
}

/// Returns the prefix of `s` containing at most `max_graphemes` clusters.
#[must_use]
pub fn truncate_graphemes(s: &str, max_graphemes: usize) -> &str {
    if max_graphemes == 0 {
        return "";
    }
    match s.grapheme_indices(true).nth(max_graphemes) {
        Some((byte_idx, _)) => &s[..byte_idx],
        None => s,
    }
}

/// Wraps `s` into lines of at most `max_width` display cells.
///
/// Honors explicit `'\n'` line breaks, prefers word boundaries (`unicode-segmentation`),
/// and splits long words by grapheme cluster without ever exceeding `max_width`
/// (except if a width-2 character is placed in a `max_width == 1` box, which
/// emits an empty line instead of overflowing).
#[must_use]
pub fn wrap_text(s: &str, max_width: u16) -> Vec<String> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for raw_line in s.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0u16;

        for word in raw_line.split_word_bounds() {
            let is_ws = word.chars().all(char::is_whitespace);
            let word_w = text_display_width(word);

            if is_ws {
                if current_w == 0 {
                    continue;
                }
                if current_w.saturating_add(word_w) <= max_width {
                    current.push_str(word);
                    current_w += word_w;
                } else {
                    lines.push(current);
                    current = String::new();
                    current_w = 0;
                }
                continue;
            }

            if current_w.saturating_add(word_w) <= max_width {
                current.push_str(word);
                current_w += word_w;
            } else if word_w <= max_width {
                if !current.is_empty() {
                    lines.push(current.trim_end().to_owned());
                    current = String::new();
                }
                current.push_str(word);
                current_w = word_w;
            } else {
                // Word wider than max_width: break by grapheme cluster.
                if !current.is_empty() {
                    lines.push(current.trim_end().to_owned());
                    current = String::new();
                    current_w = 0;
                }
                for g in word.graphemes(true) {
                    let gw = grapheme_width(g);
                    if gw > max_width {
                        continue;
                    }
                    if current_w.saturating_add(gw) > max_width {
                        lines.push(current);
                        current = String::new();
                        current_w = 0;
                    }
                    current.push_str(g);
                    current_w += gw;
                }
            }
        }

        if !current.is_empty() || lines.is_empty() {
            lines.push(current.trim_end().to_owned());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_table_round_trips_and_falls_back_to_key() {
        let mut file = StringTableFile::default();
        file.entries
            .insert("menu.attack".to_owned(), "Attack".to_owned());
        let encoded =
            ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default()).expect("encode");
        let decoded: StringTableFile = read_versioned(
            encoded.as_bytes(),
            Path::new("en.strings.ron"),
            StringTableLoader::migrations(),
            true,
            &[],
        )
        .expect("decode");
        let table = StringTable::from_file(decoded);

        assert_eq!(Text::key("menu.attack").resolve(&table), "Attack");
        assert_eq!(Text::key("menu.missing").resolve(&table), "menu.missing");
    }

    #[test]
    fn wide_chars_cyrillic_and_combining_marks_measure_correctly() {
        // Combining acute accent on 'e' is 1 cell wide.
        assert_eq!(text_display_width("e\u{0301}"), 1);
        // Cyrillic is 1 cell per char.
        assert_eq!(text_display_width("Привет"), 6);
        // CJK wide chars are 2 cells each.
        assert_eq!(text_display_width("勇者"), 4);
    }

    #[test]
    fn wrap_text_respects_wide_chars_and_word_bounds() {
        let lines = wrap_text("Hello 勇者 world", 8);
        assert_eq!(lines, vec!["Hello 勇", "者 world"]);
        for line in &lines {
            assert!(text_display_width(line) <= 8);
        }
    }
}
