//! App plugin wiring `gf_ui` asset loaders and per-frame animation ticking.

use gf_input::PromptTableLoader;
use gf_ui::{GlyphArtLoader, StringTableLoader, ThemeLoader, UiState};
use gf_world::GraphicsSettings;
use gf_world::ecs::Stored;

use crate::app::{App, Plugin};
use crate::stages::FrameStage;

/// Plugin that registers `gf_ui` asset loaders and ticks UI animations in
/// [`FrameStage::PreRender`].
#[derive(Debug, Default)]
pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn name(&self) -> &'static str {
        "gf_ui"
    }

    fn build(&self, app: &mut App) {
        app.assets_mut().add_loader(Box::new(ThemeLoader));
        app.assets_mut().add_loader(Box::new(StringTableLoader));
        app.assets_mut().add_loader(Box::new(GlyphArtLoader));
        app.assets_mut().add_loader(Box::new(PromptTableLoader));
        app.insert_resource(Stored(UiState::default()));

        app.add_frame_system(FrameStage::PreRender, |app| {
            let reduce_motion = app
                .world()
                .get_resource::<GraphicsSettings>()
                .is_some_and(|s| s.reduce_motion);
            let dt = 1.0_f32 / 60.0_f32;
            if let Some(mut ui) = app.world_mut().get_resource_mut::<Stored<UiState>>() {
                ui.0.tree.tick_animations(dt, reduce_motion);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_plugin_registers_resource_and_runs_headless() {
        let mut app = App::new();
        app.add_plugin(UiPlugin);
        assert!(app.world().get_resource::<Stored<UiState>>().is_some());
        app.run_headless(1).expect("headless run succeeds");
    }
}
