//! Acceptance tests for Milestone 8 (`games/vertical_slice`).

use gf_audio::AudioEventQueue;
use gf_sim::input::ActionFrame;
use vertical_slice::{
    BattleAction, SliceMode, SliceSim, sim::actions, verify_all_screens_readability,
};

#[test]
fn vertical_slice_full_loop_determinism_and_readability() {
    verify_all_screens_readability().expect("all UI screens pass WCAG readability");

    let mut sim_a = SliceSim::new(4242, None);
    let mut sim_b = SliceSim::new(4242, None);
    let mut audio = AudioEventQueue::new();

    let mut confirm = ActionFrame::default();
    confirm.pressed.push(actions::CONFIRM);
    sim_a.step(&confirm, &mut audio);
    sim_b.step(&confirm, &mut audio);
    assert_eq!(sim_a.mode, SliceMode::Explore);

    // Move right and engage battle.
    let mut right = ActionFrame::default();
    right.held.push(actions::RIGHT);
    for _ in 0..40 {
        sim_a.step(&right, &mut audio);
        sim_b.step(&right, &mut audio);
    }

    sim_a.start_battle(&mut audio);
    sim_b.start_battle(&mut audio);
    for _ in 0..10 {
        if sim_a.mode == SliceMode::Victory {
            break;
        }
        sim_a.apply_battle_action(BattleAction::RunicStrike, &mut audio);
        sim_b.apply_battle_action(BattleAction::RunicStrike, &mut audio);
        sim_a.apply_battle_action(BattleAction::Attack, &mut audio);
        sim_b.apply_battle_action(BattleAction::Attack, &mut audio);
    }

    assert_eq!(sim_a.state_hash(), sim_b.state_hash());
}
