//! The rows of the in-game settings screen and what cycling one does.
//!
//! The screen is a `gf_ui` menu; each row shows the current value of a
//! [`GraphicsSettings`] field and confirming it moves the value to its
//! next step (docs/architecture.md §8.8: every effect has an intensity
//! setting and can be disabled by the player). The row logic is pure so
//! it can be tested without a window; the plugin applies the side
//! effect a change needs (a new present mode, a fullscreen request) and
//! saves the settings to the user's config directory.

use gf_world::settings::{FullscreenMode, GraphicsSettings, VsyncMode};

/// The rows of the settings screen, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsRow {
    /// Glow strength.
    Glow,
    /// Effect intensity.
    Effects,
    /// CRT post-processing.
    Crt,
    /// Reduce motion.
    ReduceMotion,
    /// High-contrast UI.
    HighContrast,
    /// UI text size.
    TextSize,
    /// `VSync` mode.
    Vsync,
    /// Fullscreen mode.
    Fullscreen,
    /// Rebind the key that confirms.
    Controls,
    /// Close the screen.
    Back,
}

/// Every row, in screen order.
pub const SETTINGS_ROWS: [SettingsRow; 10] = [
    SettingsRow::Glow,
    SettingsRow::Effects,
    SettingsRow::Crt,
    SettingsRow::ReduceMotion,
    SettingsRow::HighContrast,
    SettingsRow::TextSize,
    SettingsRow::Vsync,
    SettingsRow::Fullscreen,
    SettingsRow::Controls,
    SettingsRow::Back,
];

/// The side effect applying a changed setting needs, beyond the settings
/// struct itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsChange {
    /// Nothing but the struct changed; it is read again every frame.
    None,
    /// The present mode has to change: the surface is made again.
    Vsync,
    /// The window has to change its fullscreen mode.
    Fullscreen,
    /// The UI text size changed: the matching atlas is picked again.
    TextSize,
    /// The player wants to rebind an action: the screen waits for the next
    /// key or button (docs/architecture.md 12.1).
    Rebind,
}

/// The glow steps a player can cycle through.
const GLOW_STEPS: [f32; 6] = [0.0, 0.3, 0.6, 1.0, 1.5, 2.0];
/// The intensity steps a player can cycle through.
const INTENSITY_STEPS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// The UI text sizes, as the cell size of the atlas bake each one needs.
const TEXT_SIZES: [gf_core::glam::UVec2; 2] = [
    gf_core::glam::UVec2::new(10, 20),
    gf_core::glam::UVec2::new(12, 24),
];

/// The next value in a cycle of steps, wrapping at the end.
fn next_step<T: PartialEq + Copy>(steps: &[T], current: T) -> T {
    let pos = steps.iter().position(|s| s == &current).unwrap_or(0);
    steps[(pos + 1) % steps.len()]
}

/// The label of one row, current value included.
#[must_use]
pub fn settings_label(settings: &GraphicsSettings, row: SettingsRow) -> String {
    match row {
        SettingsRow::Glow => format!("Glow: {}", glow_name(settings.glow_strength)),
        SettingsRow::Effects => format!("Effects: {}%", percent(settings.effects_intensity)),
        SettingsRow::Crt => format!("CRT: {}", on_off(settings.crt)),
        SettingsRow::ReduceMotion => format!("Reduce Motion: {}", on_off(settings.reduce_motion)),
        SettingsRow::HighContrast => {
            format!("High Contrast: {}", on_off(settings.high_contrast_ui))
        }
        SettingsRow::TextSize => format!(
            "Text Size: {}",
            if text_size_index(settings.ui_cell_px) == 0 {
                "Normal"
            } else {
                "Large"
            }
        ),
        SettingsRow::Vsync => format!("VSync: {}", vsync_name(settings.vsync)),
        SettingsRow::Controls => "Controls: rebind the confirm key".to_owned(),
        SettingsRow::Fullscreen => {
            format!("Fullscreen: {}", fullscreen_name(settings.fullscreen))
        }
        SettingsRow::Back => "Back".to_string(),
    }
}

/// Cycles one row to its next value, in place.
///
/// Returns the side effect the change needs.
pub fn cycle_settings_row(settings: &mut GraphicsSettings, row: SettingsRow) -> SettingsChange {
    match row {
        SettingsRow::Glow => {
            settings.glow_strength = next_step(&GLOW_STEPS, settings.glow_strength);
            SettingsChange::None
        }
        SettingsRow::Effects => {
            settings.effects_intensity = next_step(&INTENSITY_STEPS, settings.effects_intensity);
            SettingsChange::None
        }
        SettingsRow::Crt => {
            settings.crt = !settings.crt;
            SettingsChange::None
        }
        SettingsRow::ReduceMotion => {
            settings.reduce_motion = !settings.reduce_motion;
            SettingsChange::None
        }
        SettingsRow::HighContrast => {
            settings.high_contrast_ui = !settings.high_contrast_ui;
            SettingsChange::None
        }
        SettingsRow::TextSize => {
            let index = text_size_index(settings.ui_cell_px);
            settings.ui_cell_px = TEXT_SIZES[(index + 1) % TEXT_SIZES.len()];
            SettingsChange::TextSize
        }
        SettingsRow::Vsync => {
            settings.vsync = next_step(
                &[VsyncMode::Fifo, VsyncMode::Mailbox, VsyncMode::Immediate],
                settings.vsync,
            );
            SettingsChange::Vsync
        }
        SettingsRow::Controls => SettingsChange::Rebind,
        SettingsRow::Fullscreen => {
            settings.fullscreen = next_step(
                &[
                    FullscreenMode::Windowed,
                    FullscreenMode::Borderless,
                    FullscreenMode::Exclusive,
                ],
                settings.fullscreen,
            );
            SettingsChange::Fullscreen
        }
        SettingsRow::Back => SettingsChange::None,
    }
}

/// The index of the closest text size a bake exists for.
#[must_use]
pub fn text_size_index(ui_cell_px: gf_core::glam::UVec2) -> usize {
    TEXT_SIZES
        .iter()
        .position(|size| *size == ui_cell_px)
        .unwrap_or(0)
}

fn on_off(value: bool) -> &'static str {
    if value { "On" } else { "Off" }
}

fn percent(value: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (value * 100.0).round() as i32
    }
}

fn glow_name(strength: f32) -> &'static str {
    match strength {
        s if s <= 0.0 => "Off",
        s if s < 0.45 => "Dim",
        s if s < 0.8 => "Bright",
        s if s < 1.2 => "Brighter",
        s if s < 1.75 => "Radiant",
        _ => "Blinding",
    }
}

fn vsync_name(mode: VsyncMode) -> &'static str {
    // The enums are `#[non_exhaustive]`, so a wildcard is required —
    // and it keeps the name of the mode it stands for.
    #[allow(clippy::match_same_arms)]
    match mode {
        VsyncMode::Fifo => "On",
        VsyncMode::Mailbox => "Mailbox",
        VsyncMode::Immediate => "Off",
        _ => "On",
    }
}

fn fullscreen_name(mode: FullscreenMode) -> &'static str {
    #[allow(clippy::match_same_arms)]
    match mode {
        FullscreenMode::Windowed => "Windowed",
        FullscreenMode::Borderless => "Borderless",
        FullscreenMode::Exclusive => "Exclusive",
        _ => "Borderless",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_a_label_with_its_value() {
        let settings = GraphicsSettings::default();
        for row in SETTINGS_ROWS {
            let label = settings_label(&settings, row);
            assert!(!label.is_empty(), "{row:?} has a label");
        }
        assert!(settings_label(&settings, SettingsRow::Crt).contains("Off"));
        assert!(settings_label(&settings, SettingsRow::Glow).contains("Bright"));
    }

    #[test]
    fn toggles_flip_and_report_no_side_effect() {
        let mut settings = GraphicsSettings::default();
        assert!(!settings.crt);
        assert_eq!(
            cycle_settings_row(&mut settings, SettingsRow::Crt),
            SettingsChange::None
        );
        assert!(settings.crt);
        assert_eq!(
            cycle_settings_row(&mut settings, SettingsRow::Crt),
            SettingsChange::None
        );
        assert!(!settings.crt);
    }

    #[test]
    fn glow_walks_its_steps_and_wraps() {
        let mut settings = GraphicsSettings::default();
        assert!((settings.glow_strength - 0.6).abs() < 1e-6);
        for expected in [1.0, 1.5, 2.0, 0.0, 0.3] {
            assert_eq!(
                cycle_settings_row(&mut settings, SettingsRow::Glow),
                SettingsChange::None
            );
            assert!(
                (settings.glow_strength - expected).abs() < 1e-6,
                "{settings:?}"
            );
        }
    }

    #[test]
    fn vsync_reports_the_surface_change() {
        let mut settings = GraphicsSettings::default();
        assert_eq!(
            cycle_settings_row(&mut settings, SettingsRow::Vsync),
            SettingsChange::Vsync
        );
        assert_eq!(settings.vsync, VsyncMode::Mailbox);
    }

    #[test]
    fn text_size_walks_the_baked_sizes() {
        let mut settings = GraphicsSettings::default();
        assert_eq!(settings.ui_cell_px, gf_core::glam::UVec2::new(10, 20));
        assert_eq!(
            cycle_settings_row(&mut settings, SettingsRow::TextSize),
            SettingsChange::TextSize
        );
        assert_eq!(settings.ui_cell_px, gf_core::glam::UVec2::new(12, 24));
        assert_eq!(
            cycle_settings_row(&mut settings, SettingsRow::TextSize),
            SettingsChange::TextSize
        );
        assert_eq!(settings.ui_cell_px, gf_core::glam::UVec2::new(10, 20));
    }

    #[test]
    fn an_unknown_cell_size_reads_as_the_normal_text_size() {
        assert_eq!(text_size_index(gf_core::glam::UVec2::new(9, 99)), 0);
    }
}
