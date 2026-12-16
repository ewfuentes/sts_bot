//! How a run is scored: boss floors, `progress_floor`, the utility of a loss, the post-combat
//! cache key and the per-act boss HP multiplier.

use std::collections::BTreeSet;

use rand::{Rng as _, SeedableRng};
use sts_simulator::mcts_adapter::{outcome_utility, progress_floor, BOSS_FLOORS};
use sts_simulator::{encounter_db, Action, GameState, Screen};

fn random_action(state: &GameState, rng: &mut rand::rngs::SmallRng) -> Action {
    let actions = state.available_actions();
    actions[rng.random_range(0..actions.len())].clone()
}

/// Random runs that can't die early; `visit` sees every state before its action.
fn play_runs(final_act: u8, seeds: std::ops::Range<u64>, mut visit: impl FnMut(u64, &GameState)) {
    for seed in seeds {
        let mut rng = rand::rngs::SmallRng::seed_from_u64(seed);
        let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
        (state.hp, state.max_hp) = (900, 900);
        for _ in 0..20_000 {
            if matches!(state.current_screen(), Screen::GameOver { .. }) {
                break;
            }
            visit(seed, &state);
            let action = random_action(&state, &mut rng);
            state.apply(&action);
        }
    }
}

fn in_fight(state: &GameState) -> bool {
    state.screen.iter().any(|s| matches!(s, Screen::Combat { .. }))
}

#[test]
fn boss_floors_match_the_maps() {
    let mut seen = BTreeSet::new();
    let mut skipped = false;
    let mut had_portal = BTreeSet::new();
    play_runs(3, 40..60, |seed, state| {
        // Only the Secret Portal's relic makes the two differ. It is used up by travelling to a
        // later row, after which the floor stays behind.
        if state.has_relic("BGSecretPortalRelic") {
            had_portal.insert(seed);
        }
        assert!(progress_floor(state) == state.floor
                || (progress_floor(state) > state.floor && had_portal.contains(&seed)),
            "seed {seed}: floor {} scored as {}", state.floor, progress_floor(state));
        if let Some(Screen::Combat { encounter, event_rewards: None, .. }) =
            state.screen.iter().find(|s| matches!(s, Screen::Combat { .. }))
        {
            if encounter_db::is_boss(encounter) {
                seen.insert((state.act, progress_floor(state)));
                skipped |= state.floor < progress_floor(state);
            }
        }
    });
    assert!(skipped, "no run took the Secret Portal");
    assert_eq!(seen, (1..=3).map(|act| (act, BOSS_FLOORS[act as usize - 1])).collect());
}

#[test]
fn losing_is_worth_more_for_every_boss_beaten() {
    let mut state = GameState::new_ironclad_game_with_final_act(1, 3).unwrap();
    let mut lost_on = |floor: u8, d: f32| {
        state.floor = floor;
        state.map = None; // scored by `floor` alone
        state.death_fight_progress = d;
        state.set_screen(Screen::GameOver { victory: false });
        outcome_utility(&state, 0.5)
    };
    let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} != {b}");
    close(lost_on(13, 0.5), 0.5 * 13.5 / 35.0);
    close(lost_on(14, 0.0), 0.5 * 14.0 / 35.0 + 0.5 / 3.0);
    close(lost_on(24, 0.5), 0.5 * 24.5 / 35.0 + 0.5 / 3.0);
    close(lost_on(34, 1.0), 0.5 + 1.0 / 3.0);
    state.set_screen(Screen::GameOver { victory: true });
    close(outcome_utility(&state, 0.5), 1.0);
    // A one-act run is scored as before.
    let mut state = GameState::new_ironclad_game(1);
    state.map = None;
    state.floor = 13;
    state.death_fight_progress = 0.25;
    state.set_screen(Screen::GameOver { victory: false });
    close(outcome_utility(&state, 0.5), 0.5 * 13.25 / 14.0);
}

#[test]
fn a_portal_boss_fight_and_a_hallway_fight_have_their_own_cached_values() {
    let mut on_boss = None;
    play_runs(3, 40..60, |_, state| {
        if on_boss.is_none() && in_fight(state) && state.floor < progress_floor(state) {
            on_boss = Some(state.clone());
        }
    });
    let boss_fight = on_boss.expect("no run took the Secret Portal");
    let mut hallway_fight = boss_fight.clone();
    for screen in &mut hallway_fight.screen {
        if let Screen::Map { current_node, .. } = screen {
            *current_node = 3 * 7;
        }
    }
    assert_eq!(boss_fight.floor, hallway_fight.floor);
    assert_ne!(boss_fight.post_combat_key(), hallway_fight.post_combat_key());
}

#[test]
fn each_acts_boss_has_its_own_hp_multiplier() {
    let mut state = GameState::new_ironclad_game_with_final_act(1, 3).unwrap();
    state.boss_hp_scales = [0.25, 0.5, 0.75, 1.0];
    for (act, scale) in [(1, 0.25), (2, 0.5), (3, 0.75)] {
        state.act = act;
        let boss = encounter_db::encounter_pool(act, encounter_db::EncounterPool::Boss)[0];
        let elite = encounter_db::encounter_pool(act, encounter_db::EncounterPool::Elite)[0];
        assert_eq!(state.hp_scale_for(boss), scale);
        assert_eq!(state.hp_scale_for(elite), 1.0);
    }
}
