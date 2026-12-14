//! Replay recording & determinism scrubber panel (`docs/architecture.md` §13.5, §13.8).

use std::path::PathBuf;

use gf_core::time::Tick;
use gf_sim::hash::StateHash;
use gf_sim::replay::Replay;

/// State for the docked Replay & Determinism panel.
#[derive(Default)]
pub struct ReplayPanel {
    /// Last recorded or loaded replay.
    pub replay: Option<Replay>,
    /// Recorded `(Tick, StateHash)` checkpoints.
    pub checkpoints: Vec<(Tick, StateHash)>,
    /// Scrubber tick index into `replay`.
    pub scrub_index: usize,
    /// Optional status message (e.g. save/load/verify result).
    pub status: String,
    /// Output path for saving replays.
    pub save_path: String,
}

impl ReplayPanel {
    /// Draws the Replay panel UI.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Play-in-Editor Replay");
        if self.save_path.is_empty() {
            self.save_path = "play_session.replay".to_string();
        }

        let Some(replay) = self.replay.as_ref() else {
            ui.label("Press Play in the toolbar to record a deterministic replay.");
            return;
        };

        ui.label(format!(
            "Seed: {}   Recorded ticks: {}   Checkpoints: {}",
            replay.seed,
            replay.len(),
            self.checkpoints.len()
        ));

        ui.horizontal(|ui| {
            ui.label("File:");
            ui.text_edit_singleline(&mut self.save_path);
            if ui.button("Save").clicked() {
                let path = PathBuf::from(&self.save_path);
                match replay.write(&path) {
                    Ok(()) => {
                        self.status = format!("Saved {}", path.display());
                    }
                    Err(err) => {
                        self.status = format!("Save failed: {err}");
                    }
                }
            }
        });

        if !self.status.is_empty() {
            ui.label(&self.status);
        }

        ui.separator();
        if !replay.is_empty() {
            let max_idx = replay.len().saturating_sub(1);
            self.scrub_index = self.scrub_index.min(max_idx);
            ui.add(egui::Slider::new(&mut self.scrub_index, 0..=max_idx).text("Frame"));
            if let Some(inp) = replay.inputs.get(self.scrub_index) {
                ui.label(format!(
                    "Tick {} | pressed={:?} held={:?}",
                    inp.tick.as_u64(),
                    inp.actions.pressed,
                    inp.actions.held
                ));
            }
        }

        ui.separator();
        ui.label("StateHash Checkpoints:");
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| {
                for (tick, hash) in &self.checkpoints {
                    ui.monospace(format!("tick {:>5}: {}", tick.as_u64(), hash));
                }
            });
    }
}
