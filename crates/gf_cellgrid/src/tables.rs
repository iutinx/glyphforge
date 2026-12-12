//! The tables of the characters the engine draws with: box drawing, block
//! elements and the like.
//!
//! The characters live in the Unicode block drawing area, and the engine
//! uses a few of them for the frames of its panels (docs/architecture.md
//! 9.9). The tables are here so that the rest of the engine asks about
//! them by name instead of by code point.

/// The first character of the box drawing block.
pub const BOX_DRAWING_START: char = '\u{2500}';

/// The last character of the box drawing block.
pub const BOX_DRAWING_END: char = '\u{257f}';

/// The first character of the block elements block.
pub const BLOCK_ELEMENTS_START: char = '\u{2580}';

/// The last character of the block elements block.
pub const BLOCK_ELEMENTS_END: char = '\u{259f}';

/// The first character of the braille block.
pub const BRAILLE_START: char = '\u{2800}';

/// The last character of the braille block.
pub const BRAILLE_END: char = '\u{28ff}';

/// The style of a box drawing character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxStyle {
    /// The thin lines.
    Single,
    /// The double lines.
    Double,
    /// One thin and one thick.
    Mixed,
}

/// The thin box drawing characters.
pub const SINGLE_BOX: &[char] = &[
    '\u{2500}', '\u{2502}', '\u{250c}', '\u{2510}', '\u{2514}', '\u{2518}', '\u{251c}', '\u{2524}',
    '\u{252c}', '\u{2534}', '\u{253c}',
];

/// The double box drawing characters.
pub const DOUBLE_BOX: &[char] = &[
    '\u{2550}', '\u{2551}', '\u{2554}', '\u{2557}', '\u{255a}', '\u{255d}', '\u{2560}', '\u{2563}',
    '\u{2566}', '\u{2569}', '\u{256c}',
];

/// The box drawing characters with one thin and one thick line.
pub const MIXED_BOX: &[char] = &[
    '\u{2552}', '\u{2555}', '\u{2558}', '\u{255b}', '\u{255e}', '\u{2561}', '\u{255f}', '\u{2564}',
    '\u{2567}', '\u{256a}', '\u{256d}',
];

/// Whether the character is a box drawing character.
#[must_use]
pub fn is_box_drawing(ch: char) -> bool {
    u32::from(ch) >= u32::from(BOX_DRAWING_START) && u32::from(ch) <= u32::from(BOX_DRAWING_END)
}

/// Whether the character is a block element.
#[must_use]
pub fn is_block_element(ch: char) -> bool {
    u32::from(ch) >= u32::from(BLOCK_ELEMENTS_START)
        && u32::from(ch) <= u32::from(BLOCK_ELEMENTS_END)
}

/// Whether the character is a braille pattern.
#[must_use]
pub fn is_braille(ch: char) -> bool {
    u32::from(ch) >= u32::from(BRAILLE_START) && u32::from(ch) <= u32::from(BRAILLE_END)
}

/// The style of a box drawing character.
///
/// `None` for the characters that are not box drawing characters.
#[must_use]
pub fn box_style(ch: char) -> Option<BoxStyle> {
    if SINGLE_BOX.contains(&ch) {
        Some(BoxStyle::Single)
    } else if DOUBLE_BOX.contains(&ch) {
        Some(BoxStyle::Double)
    } else if MIXED_BOX.contains(&ch) {
        Some(BoxStyle::Mixed)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blocks_are_where_they_are() {
        assert!(is_box_drawing('\u{2500}'));
        assert!(is_box_drawing('\u{257f}'));
        assert!(!is_box_drawing('\u{24ff}'), "just before the block");
        assert!(
            !is_box_drawing('\u{2580}'),
            "the block elements are their own block"
        );

        assert!(is_block_element('\u{2580}'));
        assert!(is_block_element('\u{259f}'));
        assert!(!is_block_element('\u{25a0}'));

        assert!(is_braille('\u{2800}'));
        assert!(is_braille('\u{28ff}'));
    }

    #[test]
    fn the_styles_are_told_apart() {
        assert_eq!(box_style('\u{2500}'), Some(BoxStyle::Single));
        assert_eq!(box_style('\u{2550}'), Some(BoxStyle::Double));
        assert_eq!(box_style('\u{2552}'), Some(BoxStyle::Mixed));
        assert_eq!(box_style('a'), None);
    }

    #[test]
    fn the_styles_do_not_overlap() {
        assert!(
            SINGLE_BOX
                .iter()
                .all(|ch| box_style(*ch) == Some(BoxStyle::Single))
        );
        assert!(
            DOUBLE_BOX
                .iter()
                .all(|ch| box_style(*ch) == Some(BoxStyle::Double))
        );
        assert!(
            MIXED_BOX
                .iter()
                .all(|ch| box_style(*ch) == Some(BoxStyle::Mixed))
        );
    }
}
