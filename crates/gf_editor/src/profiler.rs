//! Frame & GPU pass profiler panel (`docs/architecture.md` §13.5).

use std::collections::VecDeque;
use std::time::Duration;

use gf_gpu::GpuContext;

const HISTORY_LEN: usize = 240;

/// Rolling 240-frame timing history and live pass breakdown panel.
pub struct ProfilerPanel {
    frame_times_ms: VecDeque<f32>,
    last_passes: Vec<(&'static str, f32)>,
    last_grid: (u32, u32),
}

impl Default for ProfilerPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ProfilerPanel {
    /// Creates an empty profiler panel.
    #[must_use]
    pub fn new() -> Self {
        Self {
            frame_times_ms: VecDeque::with_capacity(HISTORY_LEN),
            last_passes: Vec::new(),
            last_grid: (0, 0),
        }
    }

    /// Records one frame's total CPU duration and per-pass timings.
    #[allow(clippy::cast_precision_loss)]
    pub fn record_frame(
        &mut self,
        cpu_frame: Duration,
        passes: &[(&'static str, Duration)],
        grid: (u32, u32),
    ) {
        if self.frame_times_ms.len() >= HISTORY_LEN {
            self.frame_times_ms.pop_front();
        }
        self.frame_times_ms
            .push_back(cpu_frame.as_secs_f32() * 1000.0);
        self.last_passes.clear();
        for &(name, dur) in passes {
            self.last_passes.push((name, dur.as_secs_f32() * 1000.0));
        }
        self.last_grid = grid;
    }

    /// Draws the profiler panel inside `ui`.
    #[allow(clippy::cast_precision_loss)]
    pub fn ui(&self, ui: &mut egui::Ui, gpu: &GpuContext, has_gpu_timestamps: bool) {
        let avg_ms = if self.frame_times_ms.is_empty() {
            0.0
        } else {
            self.frame_times_ms.iter().sum::<f32>() / (self.frame_times_ms.len() as f32)
        };
        let fps = if avg_ms > 0.001 { 1000.0 / avg_ms } else { 0.0 };
        let cells = self.last_grid.0.saturating_mul(self.last_grid.1);

        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{fps:.1} FPS ({avg_ms:.2} ms avg)"));
            ui.separator();
            ui.label(format!(
                "Grid: {}x{} ({cells} cells)",
                self.last_grid.0, self.last_grid.1
            ));
            ui.separator();
            ui.label(format!(
                "Adapter: {} ({:?})",
                gpu.info().name,
                gpu.info().backend
            ));
            ui.separator();
            if has_gpu_timestamps {
                ui.colored_label(
                    egui::Color32::from_rgb(100, 220, 140),
                    "GPU timestamps active",
                );
            } else {
                ui.colored_label(
                    egui::Color32::from_rgb(240, 190, 80),
                    "CPU clock fallback (no timestamp queries)",
                );
            }
        });
        ui.separator();

        // 240-frame history graph with 8.0 ms (budget) and 16.67 ms (60 Hz) lines.
        let graph_h = 72.0_f32;
        let graph_w = ui.available_width().max(120.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(graph_w, graph_h), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 2.0, egui::Color32::from_rgb(16, 20, 28));

        let max_ms = 24.0_f32;
        for (budget_ms, color) in [
            (
                8.0_f32,
                egui::Color32::from_rgba_unmultiplied(80, 220, 120, 120),
            ),
            (
                16.67_f32,
                egui::Color32::from_rgba_unmultiplied(240, 180, 70, 120),
            ),
        ] {
            let y = rect.max.y - (budget_ms / max_ms).clamp(0.0, 1.0) * rect.height();
            ui.painter().line_segment(
                [egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)],
                egui::Stroke::new(1.0, color),
            );
        }

        if !self.frame_times_ms.is_empty() {
            let bar_w = rect.width() / (HISTORY_LEN as f32);
            for (i, &ms) in self.frame_times_ms.iter().enumerate() {
                let frac = (ms / max_ms).clamp(0.0, 1.0);
                let x = rect.min.x + (i as f32) * bar_w;
                let y = rect.max.y - frac * rect.height();
                let color = if ms <= 8.0 {
                    egui::Color32::from_rgb(80, 210, 130)
                } else if ms <= 16.67 {
                    egui::Color32::from_rgb(235, 195, 70)
                } else {
                    egui::Color32::from_rgb(235, 85, 85)
                };
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x, y),
                        egui::pos2((x + bar_w).max(x + 1.0), rect.max.y),
                    ),
                    0.0,
                    color,
                );
            }
        }

        ui.add_space(6.0);
        ui.strong("Pass Breakdown");
        if self.last_passes.is_empty() {
            ui.label("No per-pass samples recorded yet.");
        } else {
            for &(name, ms) in &self.last_passes {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{name:<18} {ms:>6.3} ms"));
                    let frac = (ms / 8.0).clamp(0.0, 1.0);
                    ui.add(egui::ProgressBar::new(frac).desired_width(180.0));
                });
            }
        }
    }
}
