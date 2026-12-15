//! Deterministic simulation for the vertical slice turn-based RPG.
//!
//! Covers exploration movement, NPC interaction, turn-based combat,
//! canonical state hashing, and `postcard` save/load snapshots.

use std::fmt::Write as _;

use gf_audio::{AudioEvent, AudioEventQueue};
use gf_core::fixed::Vec2Fx;
use gf_core::random::SimRng;
use gf_core::time::Tick;
use gf_sim::hash::StateHash;
use gf_sim::ids::SimIdAllocator;
use gf_sim::input::ActionFrame;
use gf_sim::snapshot::{SaveContainer, SaveHeader, SnapshotError};
use gf_world::components::Transform25;
use gf_world::ecs::World;
use gf_world::hash::state_hash as world_state_hash;
use gf_world::scene::{SceneFile, spawn_scene};
use serde::{Deserialize, Serialize};

/// Action IDs matching the order in `assets/bindings.ron`.
pub mod actions {
    /// Move up.
    pub const UP: u16 = 0;
    /// Move down.
    pub const DOWN: u16 = 1;
    /// Move left.
    pub const LEFT: u16 = 2;
    /// Move right.
    pub const RIGHT: u16 = 3;
    /// Interact / confirm.
    pub const CONFIRM: u16 = 4;
    /// Cancel / back.
    pub const CANCEL: u16 = 5;
    /// Toggle pause menu.
    pub const PAUSE: u16 = 6;
    /// UI confirm.
    pub const UI_CONFIRM: u16 = 11;
    /// UI cancel.
    pub const UI_CANCEL: u16 = 12;
}

/// Active screen/mode of the vertical slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SliceMode {
    /// Title screen.
    Title,
    /// Free-roaming 2.5D exploration.
    Explore,
    /// NPC dialog modal.
    Dialog,
    /// Turn-based combat encounter.
    Battle,
    /// Pause menu.
    Pause,
    /// Settings screen, reached from the pause menu.
    Settings,
    /// Victory screen after defeating the Shadow Golem.
    Victory,
}

/// Turn-based battle command chosen by the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleAction {
    /// Basic physical strike.
    Attack,
    /// MP-consuming arcane strike.
    RunicStrike,
    /// Consume a Glow Potion to restore HP.
    Potion,
    /// Brace for half damage this turn.
    Guard,
    /// Attempt to disengage back to exploration.
    Flee,
}

/// Serializable gameplay state stored inside [`SaveContainer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliceSaveData {
    /// Simulation tick.
    pub tick: Tick,
    /// RNG seed.
    pub seed: u64,
    /// Current mode.
    pub mode: SliceMode,
    /// Player world position.
    pub player_pos: Vec2Fx,
    /// Player current HP.
    pub player_hp: u16,
    /// Player max HP.
    pub player_max_hp: u16,
    /// Player current MP.
    pub player_mp: u16,
    /// Player max MP.
    pub player_max_mp: u16,
    /// Remaining Glow Potions.
    pub potions: u8,
    /// Enemy current HP.
    pub enemy_hp: u16,
    /// Enemy max HP.
    pub enemy_max_hp: u16,
    /// Whether the Shadow Golem has been defeated.
    pub enemy_defeated: bool,
    /// Whether the player already spoke to the Archivist.
    pub talked_to_npc: bool,
    /// Current dialog line index.
    pub dialog_step: u8,
    /// Latest combat/event log line.
    pub battle_log: String,
}

/// Complete deterministic state of the vertical slice simulation.
pub struct SliceSim {
    /// Current tick counter.
    pub tick: Tick,
    /// Run seed.
    pub seed: u64,
    /// Active mode.
    pub mode: SliceMode,
    /// Mode to return to when unpausing.
    pub pre_pause_mode: SliceMode,
    /// Player position in fixed-point world units (`256` sub-units = 1 unit).
    pub player_pos: Vec2Fx,
    /// NPC Archivist world position.
    pub npc_pos: Vec2Fx,
    /// Shadow Golem encounter position.
    pub enemy_pos: Vec2Fx,
    /// Player HP.
    pub player_hp: u16,
    /// Player max HP.
    pub player_max_hp: u16,
    /// Player MP.
    pub player_mp: u16,
    /// Player max MP.
    pub player_max_mp: u16,
    /// Remaining Glow Potions.
    pub potions: u8,
    /// Whether player is guarding this turn.
    pub guarding: bool,
    /// Shadow Golem HP.
    pub enemy_hp: u16,
    /// Shadow Golem max HP.
    pub enemy_max_hp: u16,
    /// Whether the Shadow Golem is defeated.
    pub enemy_defeated: bool,
    /// Whether the player has spoken to the Archivist.
    pub talked_to_npc: bool,
    /// Current dialog step (`0` or `1`).
    pub dialog_step: u8,
    /// Latest combat log message.
    pub battle_log: String,
    /// Deterministic RNG.
    pub rng: SimRng,
    /// ECS world holding scene entities.
    pub world: World,
    /// Deterministic entity ID allocator.
    pub allocator: SimIdAllocator,
    player_entity: Option<gf_world::ecs::Entity>,
}

const MOVE_SPEED_SUBUNITS: i32 = 24;
const INTERACT_RADIUS_SQ: i64 = 320 * 320;
const ENCOUNTER_RADIUS_SQ: i64 = 280 * 280;

impl SliceSim {
    /// Creates a new vertical slice simulation from `seed` and an optional [`SceneFile`].
    #[must_use]
    pub fn new(seed: u64, scene: Option<&SceneFile>) -> Self {
        let mut world = World::new();
        let mut allocator = SimIdAllocator::new();
        let player_entity = if let Some(scene) = scene {
            let spawned = spawn_scene(&mut world, scene, &mut allocator);
            spawned.first().copied()
        } else {
            let e = gf_world::spawn(&mut world, &mut allocator);
            world
                .entity_mut(e)
                .insert(Transform25::at(Vec2Fx::new(512, 512)));
            Some(e)
        };

        Self {
            tick: Tick::ZERO,
            seed,
            mode: SliceMode::Title,
            pre_pause_mode: SliceMode::Explore,
            player_pos: Vec2Fx::new(512, 512),
            npc_pos: Vec2Fx::new(1280, 512),
            enemy_pos: Vec2Fx::new(2048, 768),
            player_hp: 100,
            player_max_hp: 100,
            player_mp: 30,
            player_max_mp: 30,
            potions: 2,
            guarding: false,
            enemy_hp: 80,
            enemy_max_hp: 80,
            enemy_defeated: false,
            talked_to_npc: false,
            dialog_step: 0,
            battle_log: "A Shadow Golem emerges from the lantern light!".to_string(),
            rng: SimRng::from_seed(seed),
            world,
            allocator,
            player_entity,
        }
    }

    /// Advances the simulation by one deterministic tick.
    pub fn step(&mut self, input: &ActionFrame, audio: &mut AudioEventQueue) {
        self.tick = self.tick.next();

        match self.mode {
            SliceMode::Title => {
                if input.is_pressed(actions::CONFIRM) || input.is_pressed(actions::UI_CONFIRM) {
                    self.mode = SliceMode::Explore;
                    audio.push(AudioEvent::PlayUi {
                        key: "ui_confirm".to_string(),
                        volume: 0.8,
                    });
                    audio.push(AudioEvent::PlayMusic {
                        key: "explore_theme".to_string(),
                        fade_in_secs: 0.5,
                        looping: true,
                    });
                }
            }
            SliceMode::Explore => self.step_explore(input, audio),
            SliceMode::Dialog => {
                if input.is_pressed(actions::CONFIRM) || input.is_pressed(actions::UI_CONFIRM) {
                    if self.dialog_step == 0 {
                        self.dialog_step = 1;
                        if !self.talked_to_npc {
                            self.talked_to_npc = true;
                            self.potions = self.potions.saturating_add(1);
                        }
                    } else {
                        self.mode = SliceMode::Explore;
                    }
                    audio.push(AudioEvent::PlayUi {
                        key: "ui_confirm".to_string(),
                        volume: 0.7,
                    });
                } else if input.is_pressed(actions::CANCEL) || input.is_pressed(actions::UI_CANCEL)
                {
                    self.mode = SliceMode::Explore;
                }
            }
            SliceMode::Battle => {
                if input.is_pressed(actions::PAUSE) {
                    self.pre_pause_mode = SliceMode::Battle;
                    self.mode = SliceMode::Pause;
                }
            }
            SliceMode::Pause => {
                if input.is_pressed(actions::CANCEL)
                    || input.is_pressed(actions::UI_CANCEL)
                    || input.is_pressed(actions::PAUSE)
                {
                    self.mode = self.pre_pause_mode;
                }
            }
            // The settings screen lives in the pause stack: back is the
            // pause menu, and the pause menu's own cancel resumes the
            // game. The settings themselves are presentation state and
            // never enter the simulation (docs/architecture.md 6.2).
            SliceMode::Settings => {
                if input.is_pressed(actions::CANCEL)
                    || input.is_pressed(actions::UI_CANCEL)
                    || input.is_pressed(actions::PAUSE)
                {
                    self.mode = SliceMode::Pause;
                }
            }
            SliceMode::Victory => {
                if input.is_pressed(actions::CONFIRM) || input.is_pressed(actions::UI_CONFIRM) {
                    self.mode = SliceMode::Explore;
                }
            }
        }
    }

    fn step_explore(&mut self, input: &ActionFrame, audio: &mut AudioEventQueue) {
        if input.is_pressed(actions::PAUSE) {
            self.pre_pause_mode = SliceMode::Explore;
            self.mode = SliceMode::Pause;
            audio.push(AudioEvent::PlayUi {
                key: "ui_open".to_string(),
                volume: 0.7,
            });
            return;
        }

        let mut dx = 0_i32;
        let mut dy = 0_i32;
        if input.is_held(actions::LEFT) {
            dx -= MOVE_SPEED_SUBUNITS;
        }
        if input.is_held(actions::RIGHT) {
            dx += MOVE_SPEED_SUBUNITS;
        }
        if input.is_held(actions::UP) {
            dy -= MOVE_SPEED_SUBUNITS;
        }
        if input.is_held(actions::DOWN) {
            dy += MOVE_SPEED_SUBUNITS;
        }

        if dx != 0 || dy != 0 {
            self.player_pos = Vec2Fx::new(
                (self.player_pos.x + dx).clamp(128, 2560),
                (self.player_pos.y + dy).clamp(128, 1280),
            );
            if let Some(e) = self.player_entity {
                self.world
                    .entity_mut(e)
                    .insert(Transform25::at(self.player_pos));
            }
            if self.tick.as_u64().is_multiple_of(18) {
                audio.push(AudioEvent::PlaySfx {
                    key: "step".to_string(),
                    world_pos: Some(self.player_pos),
                    volume: 0.45,
                });
            }
        }

        if input.is_pressed(actions::CONFIRM)
            && dist_sq(self.player_pos, self.npc_pos) <= INTERACT_RADIUS_SQ
        {
            self.mode = SliceMode::Dialog;
            self.dialog_step = 0;
            audio.push(AudioEvent::PlayUi {
                key: "ui_confirm".to_string(),
                volume: 0.7,
            });
        } else if !self.enemy_defeated
            && dist_sq(self.player_pos, self.enemy_pos) <= ENCOUNTER_RADIUS_SQ
        {
            self.start_battle(audio);
        }
    }

    /// Transitions into turn-based battle.
    pub fn start_battle(&mut self, audio: &mut AudioEventQueue) {
        self.mode = SliceMode::Battle;
        self.guarding = false;
        self.battle_log = "A Shadow Golem emerges from the lantern light!".to_string();
        audio.push(AudioEvent::PlayMusic {
            key: "battle_theme".to_string(),
            fade_in_secs: 0.35,
            looping: true,
        });
    }

    /// Executes one player turn + enemy counter-turn deterministically.
    pub fn apply_battle_action(&mut self, action: BattleAction, audio: &mut AudioEventQueue) {
        if self.mode != SliceMode::Battle {
            return;
        }
        self.guarding = false;

        let mut stream = self.rng.stream("battle");
        match action {
            BattleAction::Attack => {
                let dmg = 16 + u16::try_from(stream.next_u64() % 7).unwrap_or(0);
                self.enemy_hp = self.enemy_hp.saturating_sub(dmg);
                self.battle_log = format!("Wanderer strikes for {dmg} damage!");
                audio.push(AudioEvent::PlaySfx {
                    key: "hit".to_string(),
                    world_pos: Some(self.enemy_pos),
                    volume: 0.9,
                });
            }
            BattleAction::RunicStrike => {
                if self.player_mp >= 10 {
                    self.player_mp -= 10;
                    let dmg = 28 + u16::try_from(stream.next_u64() % 9).unwrap_or(0);
                    self.enemy_hp = self.enemy_hp.saturating_sub(dmg);
                    self.battle_log = format!("Runic Strike deals {dmg} radiant damage!");
                    audio.push(AudioEvent::PlaySfx {
                        key: "rune".to_string(),
                        world_pos: Some(self.enemy_pos),
                        volume: 0.95,
                    });
                } else {
                    self.battle_log = "Not enough MP for Runic Strike!".to_string();
                    return;
                }
            }
            BattleAction::Potion => {
                if self.potions > 0 {
                    self.potions -= 1;
                    self.player_hp = (self.player_hp + 35).min(self.player_max_hp);
                    self.battle_log = "Drank Glow Potion! Restored 35 HP.".to_string();
                    audio.push(AudioEvent::PlayUi {
                        key: "heal".to_string(),
                        volume: 0.8,
                    });
                } else {
                    self.battle_log = "No Glow Potions remaining!".to_string();
                    return;
                }
            }
            BattleAction::Guard => {
                self.guarding = true;
                self.player_mp = (self.player_mp + 5).min(self.player_max_mp);
                self.battle_log = "Braced behind a glyphic ward (+5 MP).".to_string();
            }
            BattleAction::Flee => {
                self.player_pos = Vec2Fx::new(1536, 512);
                self.mode = SliceMode::Explore;
                self.battle_log = "Escaped back to the lantern path.".to_string();
                audio.push(AudioEvent::PlayMusic {
                    key: "explore_theme".to_string(),
                    fade_in_secs: 0.4,
                    looping: true,
                });
                return;
            }
        }

        if self.enemy_hp == 0 {
            self.enemy_defeated = true;
            self.mode = SliceMode::Victory;
            self.battle_log = "The Shadow Golem dissolves into quiet embers!".to_string();
            audio.push(AudioEvent::PlayMusic {
                key: "explore_theme".to_string(),
                fade_in_secs: 0.6,
                looping: true,
            });
            return;
        }

        // Enemy counter-attack.
        let raw_enemy_dmg = 10 + u16::try_from(stream.next_u64() % 6).unwrap_or(0);
        let enemy_dmg = if self.guarding {
            raw_enemy_dmg / 2
        } else {
            raw_enemy_dmg
        };
        self.player_hp = self.player_hp.saturating_sub(enemy_dmg);
        let _ = write!(self.battle_log, " Golem hits for {enemy_dmg} HP.");
        if self.player_hp == 0 {
            // Soft respawn at outpost entrance so the player never soft-locks.
            self.player_hp = self.player_max_hp;
            self.player_mp = self.player_max_mp;
            self.enemy_hp = self.enemy_max_hp;
            self.player_pos = Vec2Fx::new(512, 512);
            self.mode = SliceMode::Explore;
            self.battle_log = "Collapsed! Awakened back at the outpost gate.".to_string();
        }
    }

    /// Computes canonical simulation [`StateHash`].
    #[must_use]
    pub fn state_hash(&mut self) -> StateHash {
        let mut h = world_state_hash(&mut self.world);
        h.write(&self.tick.as_u64().to_le_bytes());
        h.write(&[
            self.mode as u8,
            u8::from(self.enemy_defeated),
            u8::from(self.talked_to_npc),
        ]);
        h.write(&self.player_pos.x.to_le_bytes());
        h.write(&self.player_pos.y.to_le_bytes());
        h.write(&self.player_hp.to_le_bytes());
        h.write(&self.player_mp.to_le_bytes());
        h.write(&[self.potions, self.dialog_step]);
        h.write(&self.enemy_hp.to_le_bytes());
        h
    }

    /// Serializes the simulation state into a checksummed `postcard` save container.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError`] if encoding fails.
    pub fn save_to_bytes(&mut self) -> Result<Vec<u8>, SnapshotError> {
        let hash = self.state_hash();
        let data = SliceSaveData {
            tick: self.tick,
            seed: self.seed,
            mode: self.mode,
            player_pos: self.player_pos,
            player_hp: self.player_hp,
            player_max_hp: self.player_max_hp,
            player_mp: self.player_mp,
            player_max_mp: self.player_max_mp,
            potions: self.potions,
            enemy_hp: self.enemy_hp,
            enemy_max_hp: self.enemy_max_hp,
            enemy_defeated: self.enemy_defeated,
            talked_to_npc: self.talked_to_npc,
            dialog_step: self.dialog_step,
            battle_log: self.battle_log.clone(),
        };
        let header = SaveHeader {
            version: gf_sim::snapshot::SAVE_FILE_VERSION,
            engine: env!("CARGO_PKG_VERSION").to_string(),
            game: "vertical_slice".to_string(),
            tick: self.tick,
            seed: self.seed,
            state_hash: hash,
        };
        SaveContainer::new(header, data).to_bytes()
    }

    /// Restores simulation state from a `postcard` save container.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError`] if decoding or checksum validation fails.
    pub fn load_from_bytes(&mut self, bytes: &[u8]) -> Result<(), SnapshotError> {
        let container = SaveContainer::<SliceSaveData>::from_bytes(bytes)?;
        let d = container.payload;
        self.tick = d.tick;
        self.seed = d.seed;
        self.mode = d.mode;
        self.player_pos = d.player_pos;
        self.player_hp = d.player_hp;
        self.player_max_hp = d.player_max_hp;
        self.player_mp = d.player_mp;
        self.player_max_mp = d.player_max_mp;
        self.potions = d.potions;
        self.enemy_hp = d.enemy_hp;
        self.enemy_max_hp = d.enemy_max_hp;
        self.enemy_defeated = d.enemy_defeated;
        self.talked_to_npc = d.talked_to_npc;
        self.dialog_step = d.dialog_step;
        self.battle_log = d.battle_log;
        if let Some(e) = self.player_entity {
            self.world
                .entity_mut(e)
                .insert(Transform25::at(self.player_pos));
        }
        Ok(())
    }
}

fn dist_sq(a: Vec2Fx, b: Vec2Fx) -> i64 {
    let dx = i64::from(a.x - b.x);
    let dy = i64::from(a.y - b.y);
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_open_from_pause_and_back_does_not_perturb_the_run() {
        let mut sim_a = SliceSim::new(42, None);
        let mut sim_b = SliceSim::new(42, None);
        let mut audio = AudioEventQueue::new();

        let mut confirm = ActionFrame::default();
        confirm.pressed.push(actions::CONFIRM);
        sim_a.step(&confirm, &mut audio);
        sim_b.step(&confirm, &mut audio);
        assert_eq!(sim_a.mode, SliceMode::Explore);

        // Explore -> Pause -> Settings -> back to Pause -> resume. The
        // two sims stay identical, and the hash across the detour is
        // the hash of the run that never opened the settings.
        let mut pause = ActionFrame::default();
        pause.pressed.push(actions::PAUSE);
        sim_a.step(&pause, &mut audio);
        sim_b.step(&pause, &mut audio);
        assert_eq!(sim_a.mode, SliceMode::Pause);

        sim_a.mode = SliceMode::Settings;
        let mut cancel = ActionFrame::default();
        cancel.pressed.push(actions::UI_CANCEL);
        sim_a.step(&cancel, &mut audio);
        assert_eq!(
            sim_a.mode,
            SliceMode::Pause,
            "cancel in settings is the pause menu"
        );

        sim_a.step(&pause, &mut audio);
        sim_b.step(&cancel, &mut audio);
        sim_b.step(&cancel, &mut audio);
        assert_eq!(sim_a.mode, SliceMode::Explore);
        assert_eq!(sim_b.mode, SliceMode::Explore);
        assert_eq!(sim_a.state_hash(), sim_b.state_hash());
    }

    #[test]
    fn deterministic_playthrough_and_save_load_round_trip() {
        let mut sim_a = SliceSim::new(777, None);
        let mut sim_b = SliceSim::new(777, None);
        let mut audio = AudioEventQueue::new();

        let mut confirm = ActionFrame::default();
        confirm.pressed.push(actions::CONFIRM);
        sim_a.step(&confirm, &mut audio);
        sim_b.step(&confirm, &mut audio);
        assert_eq!(sim_a.mode, SliceMode::Explore);
        assert_eq!(sim_a.state_hash(), sim_b.state_hash());

        sim_a.start_battle(&mut audio);
        sim_b.start_battle(&mut audio);
        sim_a.apply_battle_action(BattleAction::Attack, &mut audio);
        sim_b.apply_battle_action(BattleAction::Attack, &mut audio);
        assert_eq!(sim_a.state_hash(), sim_b.state_hash());

        let saved = sim_a.save_to_bytes().expect("save");
        sim_a.apply_battle_action(BattleAction::Potion, &mut audio);
        assert_ne!(sim_a.state_hash(), sim_b.state_hash());

        sim_a.load_from_bytes(&saved).expect("load");
        assert_eq!(sim_a.state_hash(), sim_b.state_hash());
    }
}
