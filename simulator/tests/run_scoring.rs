//! How a run is scored: boss floors, `progress_floor`, the utility of a loss, the post-combat
//! cache key and the per-act boss HP multiplier.

use std::collections::BTreeSet;

use rand::{Rng as _, SeedableRng};
use sts_simulator::mcts_adapter::{min_outcome_floor, outcome_utility, progress_floor, BOSS_FLOORS};
use sts_simulator::{encounter_db, Action, GameState, Screen};

fn random_action(state: &GameState, rng: &mut rand::rngs::SmallRng) -> Action {
    let actions = state.available_actions();
    actions[rng.random_range(0..actions.len())].clone()
}

/// Random runs from Act 1 that can't die early; `visit` sees every state before its action.
fn play_runs(final_act: u8, seeds: std::ops::Range<u64>, visit: impl FnMut(u64, &GameState)) {
    play_runs_from(final_act, seeds, |_| 1, visit);
}

/// `play_runs`, starting each seed's run in `start_act(seed)` (a quick start past Act 1).
fn play_runs_from(
    final_act: u8, seeds: std::ops::Range<u64>, start_act: impl Fn(u64) -> u8,
    mut visit: impl FnMut(u64, &GameState),
) {
    for seed in seeds {
        let mut rng = rand::rngs::SmallRng::seed_from_u64(seed);
        let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
        state.forced_start_act = Some(start_act(seed));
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
    play_runs(3, 40..140, |seed, state| {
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
    play_runs(3, 40..140, |_, state| {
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

#[test]
fn once_a_room_cant_kill_the_player_hp_only_drops_on_a_later_floor() {
    // With HP to spare, random runs reach every act (some by quick start); whenever
    // `min_outcome_floor` rules out dying on this floor, HP must not drop until the run has
    // moved up a floor.
    let mut checked = 0;
    let mut last: Option<(u64, u8, u8, u16, u16)> = None;
    play_runs_from(3, 40..70, |seed| (seed % 3) as u8 + 1, |seed, state| {
        let floor = progress_floor(state);
        if let Some((prev_seed, prev_floor, prev_min, prev_hp, prev_max_hp)) = last {
            // Boss relics that lower max HP take HP with it, but can't kill.
            if prev_seed == seed && prev_min > prev_floor && floor == prev_floor && state.max_hp == prev_max_hp {
                assert!(state.hp >= prev_hp, "seed {seed}: lost HP on floor {floor} after it was ruled out");
                checked += 1;
            }
        }
        last = Some((seed, floor, min_outcome_floor(state), state.hp, state.max_hp));
    });
    assert!(checked > 1000, "only {checked} states checked");
}

#[test]
fn runs_are_never_lost_below_min_outcome_floor() {
    let mut deaths = 0;
    for seed in 0..300 {
        let mut rng = rand::rngs::SmallRng::seed_from_u64(seed);
        let mut state = GameState::new_ironclad_game_with_final_act(seed, 3).unwrap();
        state.forced_start_act = Some((seed % 3) as u8 + 1);
        // Some runs get far enough to die in later acts.
        if seed % 2 == 0 {
            (state.hp, state.max_hp) = (40, 40);
        }
        let mut lowest = 0;
        for _ in 0..20_000 {
            if let Screen::GameOver { victory } = state.current_screen() {
                if !victory {
                    deaths += 1;
                    assert!(progress_floor(&state) >= lowest,
                        "seed {seed}: lost on floor {} after floor {lowest} was the lowest left",
                        progress_floor(&state));
                }
                break;
            }
            lowest = lowest.max(min_outcome_floor(&state));
            let action = random_action(&state, &mut rng);
            state.apply(&action);
        }
    }
    assert!(deaths > 100, "only {deaths} deaths");
}

#[test]
fn a_run_lost_outside_a_fight_is_scored_where_it_died() {
    // A death outside a fight (an event's HP loss) replaces the Map screen with GameOver; the
    // floor it is scored on must not fall back to `floor`, which a quick start leaves behind.
    let mut outside = 0;
    for seed in 0..3000 {
        let mut rng = rand::rngs::SmallRng::seed_from_u64(seed);
        let mut state = GameState::new_ironclad_game_with_final_act(seed, 3).unwrap();
        state.forced_start_act = Some(3);
        (state.hp, state.max_hp) = (40, 40);
        for _ in 0..20_000 {
            if matches!(state.current_screen(), Screen::GameOver { .. }) {
                break;
            }
            let before = progress_floor(&state);
            let fighting = in_fight(&state);
            let action = random_action(&state, &mut rng);
            state.apply(&action);
            if matches!(state.current_screen(), Screen::GameOver { victory: false }) {
                assert!(progress_floor(&state) >= before, "seed {seed}: died on {before}, scored {}", progress_floor(&state));
                assert!(progress_floor(&state) > BOSS_FLOORS[1]);
                outside += usize::from(!fighting);
            }
        }
    }
    assert!(outside > 0, "no run died outside a fight");
}
