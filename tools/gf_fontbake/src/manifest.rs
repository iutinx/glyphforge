//! What the bake draws: the characters of the engine's default glyph set.
//!
//! The set is a list of blocks of code points. It is written down here
//! rather than in a file, because the asset format for glyph sets belongs
//! to the app layer, which arrives in milestone 2
//! (docs/architecture.md 9.9, 11.5).

/// A block of characters, and what the block is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// The first character of the block.
    pub start: char,
    /// The last character of the block.
    pub end: char,
    /// What the block is for, for the logs.
    pub name: &'static str,
}

impl Block {
    /// A block of characters.
    #[must_use]
    pub const fn new(start: char, end: char, name: &'static str) -> Self {
        Self { start, end, name }
    }

    /// How many characters the block holds.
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

    /// Whether the block holds no characters at all.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// The characters the engine draws with.
///
/// The blocks are in the order the glyphs are baked in, so the first
/// block holds the glyphs with the lowest indices.
pub const BLOCKS: &[Block] = &[
    Block::new(' ', '~', "ascii"),
    Block::new('\u{2500}', '\u{257f}', "box drawing"),
    Block::new('\u{2580}', '\u{259f}', "block elements"),
    Block::new('\u{2800}', '\u{28ff}', "braille"),
    Block::new('\u{0401}', '\u{0451}', "cyrillic"),
];

/// The characters of the manifest, in order.
///
/// The space comes first: it is the blank glyph, and the atlas gives it
/// the first tile (docs/architecture.md 8.4, appendix B).
#[must_use]
pub fn characters() -> Vec<char> {
    let mut characters = Vec::new();
    for block in BLOCKS {
        for code in u32::from(block.start)..=u32::from(block.end) {
            if let Some(ch) = char::from_u32(code) {
                characters.push(ch);
            }
        }
    }
    characters
}

/// How many characters the manifest holds.
#[must_use]
pub fn count() -> usize {
    BLOCKS.iter().map(|block| block.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_starts_with_the_space() {
        // The space is the blank glyph, and it has the first tile.
        let characters = characters();
        assert_eq!(characters.first(), Some(&' '));
    }

    #[test]
    fn the_manifest_has_no_character_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for ch in characters() {
            assert!(seen.insert(ch), "the character appears twice: {ch:?}");
        }
    }

    #[test]
    fn the_manifest_covers_what_the_engine_draws() {
        let characters = characters();
        assert!(characters.contains(&'@'), "ascii");
        assert!(characters.contains(&'\u{2554}'), "box drawing");
        assert!(characters.contains(&'\u{2593}'), "block elements");
        assert!(characters.contains(&'\u{2801}'), "braille");
        assert!(characters.contains(&'\u{0416}'), "cyrillic");
        assert!(characters.contains(&'\u{0451}'), "the cyrillic yo");
    }

    #[test]
    fn the_count_matches_the_characters() {
        assert_eq!(count(), characters().len());
    }

    #[test]
    fn a_block_that_runs_backwards_is_empty() {
        let block = Block::new('z', 'a', "backwards");
        assert!(block.is_empty());
        assert_eq!(block.len(), 0);
    }
}
