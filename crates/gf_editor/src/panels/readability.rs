//! WCAG UI readability checker panel (`docs/architecture.md` §10.7, §13.5).

use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::color::Rgba8;
use gf_core::glam::UVec2;
use gf_ui::{MIN_WCAG_CONTRAST, ReadabilityReport, check_ui_readability};

/// Worst-case world background scenario for readability testing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorstCaseBackground {
    /// Sampled live world background from the active host.
    #[default]
    LiveWorld,
    /// Pure white (`#FFFFFF`) worst-case emissive glow test.
    PureWhite,
    /// Mid-gray (`#808080`) low-contrast stress test.
    MidGray,
    /// High-contrast neon cyan/magenta checkerboard stress test.
    NeonChecker,
}

impl WorstCaseBackground {
    /// All selectable scenarios.
    pub const ALL: &[Self] = &[
        Self::LiveWorld,
        Self::PureWhite,
        Self::MidGray,
        Self::NeonChecker,
    ];

    /// Display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LiveWorld => "Live World",
            Self::PureWhite => "Pure White",
            Self::MidGray => "Mid Gray",
            Self::NeonChecker => "Neon Checker",
        }
    }
}

/// Interactive WCAG readability checker panel.
#[derive(Default)]
pub struct ReadabilityPanel {
    /// Selected background stress-test mode.
    pub scenario: WorstCaseBackground,
    /// Last computed readability report.
    pub last_report: Option<ReadabilityReport>,
}

impl ReadabilityPanel {
    /// Runs `gf_ui::check_ui_readability` and renders the results + Scene View overlay toggle.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: Option<(CellBuffer, Vec<[u8; 4]>)>,
        highlight_failures: &mut bool,
        failure_coords: &mut Vec<UVec2>,
    ) {
        let Some((ui_buf, live_bgs)) = snapshot else {
            ui.label("No active UI cell layer snapshot available.");
            return;
        };

        ui.horizontal_wrapped(|ui| {
            ui.label("Background:");
            for &s in WorstCaseBackground::ALL {
                ui.selectable_value(&mut self.scenario, s, s.label());
            }
            ui.separator();
            ui.checkbox(highlight_failures, "Highlight Failing Cells in Scene View");
        });

        let world_bg = match self.scenario {
            WorstCaseBackground::LiveWorld => {
                let raw = live_bgs.first().copied().unwrap_or([12, 16, 24, 255]);
                Rgba8::new(raw[0], raw[1], raw[2], raw[3])
            }
            WorstCaseBackground::PureWhite => Rgba8::WHITE,
            WorstCaseBackground::MidGray => Rgba8::new(128, 128, 128, 255),
            WorstCaseBackground::NeonChecker => Rgba8::new(57, 208, 255, 255),
        };

        let report = check_ui_readability(&ui_buf, world_bg, MIN_WCAG_CONTRAST);
        *failure_coords = report
            .failing_cells
            .iter()
            .map(|&(col, row, _)| UVec2::new(col, row))
            .collect();

        ui.separator();
        ui.horizontal(|ui| {
            if report.passed() {
                ui.colored_label(
                    egui::Color32::from_rgb(90, 220, 130),
                    format!("PASS (threshold {MIN_WCAG_CONTRAST:.1}:1)"),
                );
            } else {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 90, 90),
                    format!(
                        "FAIL ({} failing cells < {MIN_WCAG_CONTRAST:.1}:1)",
                        report.failing_cells.len()
                    ),
                );
            }
            ui.separator();
            ui.monospace(format!(
                "Checked: {} | Min: {:.2}:1 | Median: {:.2}:1",
                report.checked_cells, report.min_contrast, report.median_contrast
            ));
        });

        if !report.failing_cells.is_empty() {
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for &(col, row, contrast) in report.failing_cells.iter().take(64) {
                    ui.monospace(format!(
                        "Cell ({col:>3}, {row:>2}) contrast {contrast:.2}:1"
                    ));
                }
            });
        }

        self.last_report = Some(report);
    }
}
