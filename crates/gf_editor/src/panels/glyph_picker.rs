//! Font atlas glyph browser / picker panel (`docs/architecture.md` §13.5).

use gf_cellgrid::atlas::AtlasAsset;

/// Unicode block filter for [`GlyphPickerPanel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlyphBlockFilter {
    /// All glyphs in the active atlas.
    #[default]
    All,
    /// Basic ASCII (`U+0020..=U+007E`).
    Ascii,
    /// Box drawing (`U+2500..=U+257F`).
    BoxDrawing,
    /// Block elements (`U+2580..=U+259F`).
    BlockElements,
    /// Braille patterns (`U+2800..=U+28FF`).
    Braille,
    /// Geometric shapes (`U+25A0..=U+25FF`).
    Geometric,
    /// Cyrillic (`U+0400..=U+04FF`).
    Cyrillic,
}

impl GlyphBlockFilter {
    /// All filter variants in UI order.
    pub const ALL: &[Self] = &[
        Self::All,
        Self::Ascii,
        Self::BoxDrawing,
        Self::BlockElements,
        Self::Braille,
        Self::Geometric,
        Self::Cyrillic,
    ];

    /// Display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Ascii => "ASCII",
            Self::BoxDrawing => "Box",
            Self::BlockElements => "Blocks",
            Self::Braille => "Braille",
            Self::Geometric => "Geom",
            Self::Cyrillic => "Cyrillic",
        }
    }

    /// Whether `ch` belongs to this block filter.
    #[must_use]
    pub fn matches(self, ch: char) -> bool {
        let cp = ch as u32;
        match self {
            Self::All => true,
            Self::Ascii => (0x0020..=0x007E).contains(&cp),
            Self::BoxDrawing => (0x2500..=0x257F).contains(&cp),
            Self::BlockElements => (0x2580..=0x259F).contains(&cp),
            Self::Braille => (0x2800..=0x28FF).contains(&cp),
            Self::Geometric => (0x25A0..=0x25FF).contains(&cp),
            Self::Cyrillic => (0x0400..=0x04FF).contains(&cp),
        }
    }
}

/// Interactive atlas glyph picker panel.
#[derive(Default)]
pub struct GlyphPickerPanel {
    /// Active Unicode block filter.
    pub block: GlyphBlockFilter,
    /// Character or hex codepoint search filter.
    pub search: String,
    /// Minimum normalized density (`GlyphDesc::mean`).
    pub min_density: f32,
    /// Most recently clicked glyph character (for Material Editor or copy).
    pub picked_char: Option<char>,
}

impl GlyphPickerPanel {
    /// Draws the Glyph Picker panel inside `ui`.
    pub fn ui(&mut self, ui: &mut egui::Ui, atlas: Option<&AtlasAsset>) {
        let Some(atlas) = atlas else {
            ui.label("No font atlas loaded.");
            return;
        };

        ui.horizontal_wrapped(|ui| {
            for &b in GlyphBlockFilter::ALL {
                ui.selectable_value(&mut self.block, b, b.label());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.text_edit_singleline(&mut self.search);
            ui.add(egui::Slider::new(&mut self.min_density, 0.0..=1.0).text("Min Density"));
        });
        if let Some(ch) = self.picked_char {
            ui.horizontal(|ui| {
                ui.label(format!("Picked: `{ch}` (U+{:04X})", ch as u32));
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(ch.to_string());
                }
            });
        }
        ui.separator();

        let entries: Vec<(char, u32)> = atlas
            .table()
            .iter()
            .map(|(ch, entry)| (ch, entry.index))
            .collect();
        let search_lower = self.search.trim().to_ascii_lowercase();
        let filtered: Vec<(char, u32, f32)> = entries
            .iter()
            .filter_map(|&(ch, index)| {
                if !self.block.matches(ch) {
                    return None;
                }
                let mean = atlas
                    .descriptors
                    .get(index as usize)
                    .map_or(0.0, |d| f32::from(d.mean) / 255.0);
                if mean < self.min_density {
                    return None;
                }
                if !search_lower.is_empty() {
                    let hex = format!("{:04x}", ch as u32);
                    if !ch.to_string().to_ascii_lowercase().contains(&search_lower)
                        && !hex.contains(&search_lower)
                    {
                        return None;
                    }
                }
                Some((ch, index, mean))
            })
            .collect();

        ui.label(format!("{} / {} glyphs", filtered.len(), entries.len()));

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (ch, index, mean) in filtered {
                    let resp = ui
                        .button(egui::RichText::new(ch.to_string()).monospace().size(16.0))
                        .on_hover_text(format!(
                            "`{ch}` U+{:04X} | idx {index} | mean {mean:.3}",
                            ch as u32
                        ));
                    if resp.clicked() {
                        self.picked_char = Some(ch);
                    }
                }
            });
        });
    }
}
