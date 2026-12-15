//! UI themes and accessibility styling (`*.theme.ron`).
//!
//! Themes are versioned RON assets (`docs/architecture.md` §10.4). Missing
//! theme colors or box-drawing glyphs fail soft by falling back to built-in
//! defaults or `"ascii"` box borders.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_cellgrid::{GlyphTable, Rgba8};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::canvas::{BackplateMode, BoxGlyphs};

/// Current version of the `*.theme.ron` format.
pub const THEME_FILE_VERSION: u32 = 1;

/// Backplate configuration in a theme file, referencing named palette colors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeBackplate {
    /// Solid opaque fill using palette key `color`.
    Opaque(String),
    /// Translucent scrim using palette key `color` and opacity `alpha`.
    Scrim {
        /// Palette key.
        color: String,
        /// Opacity (`0..=255`).
        alpha: u8,
    },
    /// Clear (transparent) backplate.
    Clear,
}

impl Default for ThemeBackplate {
    fn default() -> Self {
        Self::Scrim {
            color: "bg".to_owned(),
            alpha: 204,
        }
    }
}

/// On-disk RON representation of a UI theme (`*.theme.ron`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeFile {
    /// Format version.
    pub version: u32,
    /// Named hex colors (`#RRGGBB` or `#RRGGBBAA`).
    pub palette: BTreeMap<String, String>,
    /// Named box-drawing styles (`single`, `double`, `rounded`, `ascii`).
    pub box_styles: BTreeMap<String, BoxGlyphs>,
    /// Selection marker glyph (e.g. `'>'`).
    pub selection_marker: char,
    /// Default panel border style key.
    pub panel_border: String,
    /// Default panel backplate.
    pub panel_backplate: ThemeBackplate,
    /// Whether panels cast a 1-cell drop shadow.
    pub panel_shadow: bool,
    /// Whether to fall back to `"ascii"` box style when the atlas lacks border glyphs.
    pub fallback_ascii: bool,
    /// Whether UI cells are marked [`gf_cellgrid::CellFlags::PROTECTED`] (default `true`).
    pub protected: bool,
}

impl Default for ThemeFile {
    fn default() -> Self {
        let mut palette = BTreeMap::new();
        palette.insert("bg".to_owned(), "#05070d".to_owned());
        palette.insert("fg".to_owned(), "#c9d1d9".to_owned());
        palette.insert("accent".to_owned(), "#39d0ff".to_owned());
        palette.insert("muted".to_owned(), "#a6b0bc".to_owned());
        palette.insert("warn".to_owned(), "#ffb454".to_owned());
        palette.insert("danger".to_owned(), "#ff5c5c".to_owned());
        palette.insert("shadow".to_owned(), "#020306c0".to_owned());

        let mut box_styles = BTreeMap::new();
        box_styles.insert("single".to_owned(), BoxGlyphs::single());
        box_styles.insert("double".to_owned(), BoxGlyphs::double());
        box_styles.insert("rounded".to_owned(), BoxGlyphs::rounded());
        box_styles.insert("ascii".to_owned(), BoxGlyphs::ascii());

        Self {
            version: THEME_FILE_VERSION,
            palette,
            box_styles,
            selection_marker: '>',
            panel_border: "double".to_owned(),
            panel_backplate: ThemeBackplate::default(),
            panel_shadow: false,
            fallback_ascii: true,
            protected: true,
        }
    }
}

impl Versioned for ThemeFile {
    const VERSION: u32 = THEME_FILE_VERSION;
}

/// Resolved runtime UI theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Background color.
    pub bg: Rgba8,
    /// Primary foreground ink color.
    pub fg: Rgba8,
    /// Focus / title / highlight accent color.
    pub accent: Rgba8,
    /// Muted / disabled text color.
    pub muted: Rgba8,
    /// Warning color.
    pub warn: Rgba8,
    /// Danger / low-HP color.
    pub danger: Rgba8,
    /// Drop-shadow color.
    pub shadow: Rgba8,
    /// Named palette lookup for custom spans.
    pub palette: BTreeMap<String, Rgba8>,
    /// Box-drawing styles.
    pub box_styles: BTreeMap<String, BoxGlyphs>,
    /// Selection marker character.
    pub selection_marker: char,
    /// Default panel border key.
    pub panel_border: String,
    /// Resolved default panel backplate.
    pub panel_backplate: BackplateMode,
    /// Whether panels draw a 1-cell drop shadow.
    pub panel_shadow: bool,
    /// Whether missing box-drawing glyphs fall back to `"ascii"`.
    pub fallback_ascii: bool,
    /// Whether UI cells are protected from world effects.
    pub protected: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::default_builtin()
    }
}

impl Theme {
    /// Built-in neon fallback theme (`docs/architecture.md` §10.4).
    #[must_use]
    pub fn default_builtin() -> Self {
        Self::from_file(&ThemeFile::default())
    }

    /// Built-in high-contrast accessibility theme (`>= 10:1` WCAG contrast).
    #[must_use]
    pub fn high_contrast_builtin() -> Self {
        let mut file = ThemeFile::default();
        file.palette.insert("bg".to_owned(), "#000000".to_owned());
        file.palette.insert("fg".to_owned(), "#ffffff".to_owned());
        file.palette
            .insert("accent".to_owned(), "#ffe600".to_owned());
        file.palette
            .insert("muted".to_owned(), "#b8b8b8".to_owned());
        file.palette.insert("warn".to_owned(), "#ffae00".to_owned());
        file.palette
            .insert("danger".to_owned(), "#ff4d4d".to_owned());
        file.panel_backplate = ThemeBackplate::Opaque("bg".to_owned());
        Self::from_file(&file)
    }

    /// Resolves a [`ThemeFile`] into a runtime [`Theme`], failing soft on bad hex colors.
    #[must_use]
    pub fn from_file(file: &ThemeFile) -> Self {
        let mut palette = BTreeMap::new();
        for (name, hex) in &file.palette {
            match parse_hex_rgba(hex) {
                Some(color) => {
                    palette.insert(name.clone(), color);
                }
                None => {
                    warn!(color = %name, value = %hex, "invalid hex color in theme; using fallback");
                }
            }
        }

        let bg = palette
            .get("bg")
            .copied()
            .unwrap_or(Rgba8::new(5, 7, 13, 255));
        let fg = palette
            .get("fg")
            .copied()
            .unwrap_or(Rgba8::new(201, 209, 217, 255));
        let accent = palette
            .get("accent")
            .copied()
            .unwrap_or(Rgba8::new(57, 208, 255, 255));
        let muted = palette
            .get("muted")
            .copied()
            .unwrap_or(Rgba8::new(125, 133, 144, 255));
        let warn_c = palette
            .get("warn")
            .copied()
            .unwrap_or(Rgba8::new(255, 180, 84, 255));
        let danger = palette
            .get("danger")
            .copied()
            .unwrap_or(Rgba8::new(255, 92, 92, 255));
        let shadow = palette
            .get("shadow")
            .copied()
            .unwrap_or(Rgba8::new(2, 3, 6, 192));

        let panel_backplate = match &file.panel_backplate {
            ThemeBackplate::Opaque(key) => {
                BackplateMode::Opaque(palette.get(key).copied().unwrap_or(bg))
            }
            ThemeBackplate::Scrim { color, alpha } => BackplateMode::Scrim {
                color: palette.get(color).copied().unwrap_or(bg),
                alpha: *alpha,
            },
            ThemeBackplate::Clear => BackplateMode::Clear,
        };

        let mut box_styles = file.box_styles.clone();
        box_styles
            .entry("ascii".to_owned())
            .or_insert_with(BoxGlyphs::ascii);

        Self {
            bg,
            fg,
            accent,
            muted,
            warn: warn_c,
            danger,
            shadow,
            palette,
            box_styles,
            selection_marker: file.selection_marker,
            panel_border: file.panel_border.clone(),
            panel_backplate,
            panel_shadow: file.panel_shadow,
            fallback_ascii: file.fallback_ascii,
            protected: file.protected,
        }
    }

    /// Resolves a named box style, falling back to `"ascii"` if `fallback_ascii`
    /// is enabled and the atlas lacks any required box-drawing glyph.
    #[must_use]
    pub fn resolve_box_style(&self, name: &str, table: &GlyphTable) -> BoxGlyphs {
        let chosen = self
            .box_styles
            .get(name)
            .cloned()
            .unwrap_or_else(BoxGlyphs::ascii);
        if self.fallback_ascii && !chosen.all_in_table(table) {
            return self
                .box_styles
                .get("ascii")
                .cloned()
                .unwrap_or_else(BoxGlyphs::ascii);
        }
        chosen
    }
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex color strings.
#[must_use]
pub fn parse_hex_rgba(input: &str) -> Option<Rgba8> {
    let hex = input.strip_prefix('#').unwrap_or(input);
    match hex.len() {
        6 => {
            let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba8::new(red, green, blue, 255))
        }
        8 => {
            let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let alpha = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba8::new(red, green, blue, alpha))
        }
        _ => None,
    }
}

/// Asset loader for `*.theme.ron` UI themes.
#[derive(Debug, Default)]
pub struct ThemeLoader;

impl ThemeLoader {
    /// Migration chain for theme files (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for ThemeLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: ThemeFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["palette"],
        )?;
        Ok(Box::new(Theme::from_file(&file)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_cellgrid::GlyphEntry;

    #[test]
    fn theme_file_round_trips_through_read_versioned() {
        let file = ThemeFile::default();
        let encoded =
            ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default()).expect("encode");
        let decoded: ThemeFile = read_versioned(
            encoded.as_bytes(),
            Path::new("neon.theme.ron"),
            ThemeLoader::migrations(),
            true,
            &["palette"],
        )
        .expect("decode");
        assert_eq!(file, decoded);
    }

    #[test]
    fn a_file_without_the_palette_is_not_a_theme() {
        // The theme format is fully optional, so without the required
        // field the loader would otherwise read any file — the shape of
        // the bug that made it swallow the scene file.
        let error = read_versioned::<ThemeFile>(
            br#"(version: 1, name: "ruins_outpost", entities: [])"#,
            Path::new("scenes/ruins_outpost.scene.ron"),
            ThemeLoader::migrations(),
            true,
            &["palette"],
        )
        .expect_err("the file is not a theme");
        assert!(
            error.to_string().contains("not of this kind"),
            "the refusal says what is missing: {error}"
        );
    }

    #[test]
    fn missing_box_glyphs_fall_back_to_ascii() {
        let theme = Theme::default_builtin();
        let mut table = GlyphTable::new();
        for (i, ch) in ['+', '-', '|'].into_iter().enumerate() {
            table.insert(
                ch,
                GlyphEntry {
                    index: u32::try_from(i + 1).unwrap_or(1),
                    cells: 1,
                },
            );
        }
        let resolved = theme.resolve_box_style("double", &table);
        assert_eq!(resolved, BoxGlyphs::ascii());
    }
}
