//! Act 3 elites and bosses (`BGTheBeyond.generateElites` / `initializeBoss`,
//! `BoardGame.java:704-723`, `monsters/bgbeyond/`): encounters, rewards, every monster's moves and
//! special rules, and the Void card.

use std::collections::BTreeSet;

use sts_simulator::dungeon::generate_act_map;
use sts_simulator::effects::{Effect, ResolvedTarget};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::{
    card_db, ActMap, Action, Card, GameState, HandCard, MapNode, MapNodeKind, Monster, MonsterState, Potion, Power,
    Rng, Screen,
};

const BREW: &str = "BoardGame:BGGamblersBrew";
const HP: u16 = 500;

/// The current combat's fields.
macro_rules! combat {
    ($state:expr, $($field:ident),+) => {
        match $state.screen.iter_mut().rev().find(|s| matches!(s, Screen::Combat { .. })) {
            Some(Screen::Combat { $($field),+, .. }) => ($($field),+),
            _ => panic!("not in combat"),
        }
    };
}

fn card(id: &str, upgraded: bool) -> Card {
    let info = card_db::lookup(id).unwrap_or_else(|| panic!("unknown card {id}"));
    let card_type = format!("{:?}", info.card_type).to_uppercase();
    Card { id: id.into(), name: id.into(), cost: info.effective_cost(upgraded), card_type, upgraded }
}

fn in_hand(id: &str) -> HandCard {
    HandCard { card: card(id, false), cost_override: None }
}

fn potion(id: &str) -> Potion {
    Potion { id: id.into(), name: id.into() }
}

/// Enter `encounter_id` from a one-room map, with a Defend deck and a Gambler's Brew that holds
/// the die until it is locked.
fn enter(encounter_id: &str, seed: u64, boss_hp_scale: f32) -> GameState {
    let mut state = GameState::new_ironclad_game(seed);
    state.boss_hp_scales = [boss_hp_scale; 4];
    state.waiting_effects.clear();
    state.hp = HP;
    state.max_hp = HP;
    state.relics.clear();
    state.deck = vec![card("BGDefend_R", false); 10];
    state.potions = vec![Some(potion(BREW)), None];
    let node = |y, encounter: &str, edges| MapNode {
        x: 3,
        y,
        kind: MapNodeKind::Monster,
        edges,
        encounter: Some(encounter.into()),
        seed,
    };
    let map = ActMap::new(vec![node(0, encounter_id, vec![1]), node(1, "BoardGame:Cultist", vec![])]);
    state.map = Some(map.clone());
    state.screen.clear();
    state.push_screen(Screen::new_map(&map, 0));
    let travel = state.available_actions().into_iter().find(|a| matches!(a, Action::TravelTo { .. })).unwrap();
    state.apply(&travel);
    state
}

/// `enter`, with the first turn's die locked.
fn fight(encounter_id: &str) -> GameState {
    let mut state = enter(encounter_id, 5, 1.0);
    state.apply(&Action::LockInDie { roll: 3 });
    state
}

/// End the turn up to the next turn's die; returns the HP lost. Leftover Block is taken away
/// first, and Burns, so that only the monsters do damage.
fn end_turn_unlocked(state: &mut GameState) -> u16 {
    let before = state.hp;
    {
        let (player_block, hand, draw_pile) = combat!(state, player_block, hand, draw_pile);
        *player_block = 0;
        hand.retain(|hc| hc.card.id != "BGBurn");
        draw_pile.retain(|c| c.id != "BGBurn");
    }
    state.potions[0] = Some(potion(BREW));
    state.apply(&Action::EndTurn);
    before - state.hp
}

/// `end_turn_unlocked`, then lock the next turn's die if the fight goes on.
fn end_turn(state: &mut GameState) -> u16 {
    let lost = end_turn_unlocked(state);
    if matches!(state.current_screen(), Screen::Combat { .. }) {
        state.apply(&Action::LockInDie { roll: 3 });
    }
    lost
}

/// The HP lost on each of the next `n` turns.
fn turns(state: &mut GameState, n: usize) -> Vec<u16> {
    (0..n).map(|_| end_turn(state)).collect()
}

/// Play `id` from the hand as it is.
fn play_from_hand(state: &mut GameState, id: &str, target: Option<u8>) {
    let actions = state.available_actions();
    let action = actions
        .iter()
        .find(|a| matches!(a, Action::PlayCard { card, target_index, .. } if card.id == id && *target_index == target))
        .unwrap_or_else(|| panic!("can't play {id}: {actions:?}"));
    state.apply(action);
}

/// Play one card with 3 energy, from a hand with nothing else in it.
fn play(state: &mut GameState, id: &str, target: Option<u8>) {
    let (hand, player_energy) = combat!(state, hand, player_energy);
    *hand = vec![in_hand(id)];
    *player_energy = 3;
    play_from_hand(state, id, target);
}

fn can_play_something(state: &GameState) -> bool {
    state.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. }))
}

/// Run one effect. The action is only there to drain the queue.
fn run(state: &mut GameState, effect: Effect, target: ResolvedTarget) {
    state.effect_queue.push_back((effect, target));
    state.potions.push(Some(potion(BREW)));
    state.apply(&Action::DiscardPotion { slot: state.potions.len() as u8 - 1 });
    state.potions.pop();
}

/// Deal fixed damage to one monster.
fn hit(state: &mut GameState, idx: u8, damage: i16) {
    run(state, Effect::DamageFixed(damage), ResolvedTarget::Monster(idx));
}

fn monsters(state: &GameState) -> &[Monster] {
    match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => monsters,
        other => panic!("not in combat: {other:?}"),
    }
}

fn power(state: &GameState, idx: usize, id: &str) -> i32 {
    monsters(state)[idx].powers.iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

fn player_power(state: &mut GameState, id: &str) -> i32 {
    combat!(state, player_powers).iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

fn give_player(state: &mut GameState, id: &str, amount: i32) {
    combat!(state, player_powers).push(Power { id: id.into(), amount });
}

fn give_monster(state: &mut GameState, idx: usize, id: &str, amount: i32) {
    combat!(state, monsters)[idx].powers.push(Power { id: id.into(), amount });
}

/// How many `id` are in the draw, discard and exhaust piles.
fn piles(state: &mut GameState, id: &str) -> (usize, usize, usize) {
    let (draw_pile, discard_pile, exhaust_pile) = combat!(state, draw_pile, discard_pile, exhaust_pile);
    let count = |pile: &[Card]| pile.iter().filter(|c| c.id == id).count();
    (count(draw_pile), count(discard_pile), count(exhaust_pile))
}

fn hand_ids(state: &mut GameState) -> Vec<String> {
    combat!(state, hand).iter().map(|hc| hc.card.id.clone()).collect()
}

/// Set the hand, the draw pile (the last card is drawn first) and the energy.
fn set_cards(state: &mut GameState, in_the_hand: &[&str], draws: &[&str], energy: u8) {
    let (hand, draw_pile, discard_pile, player_energy) = combat!(state, hand, draw_pile, discard_pile, player_energy);
    *hand = in_the_hand.iter().map(|id| in_hand(id)).collect();
    *draw_pile = draws.iter().map(|id| card(id, false)).collect();
    discard_pile.clear();
    *player_energy = energy;
}

fn energy(state: &mut GameState) -> u8 {
    *combat!(state, player_energy)
}

fn progress_is(state: &GameState, expected: f32) {
    let progress = state.fight_progress();
    assert!((progress - expected).abs() < 1e-6, "expected {expected}, got {progress}");
}

// ── Encounters ──

const ELITES: &[(&str, &[(&str, u16)])] = &[
    ("BoardGame:Giant Head", &[("BGGiantHead", 80)]),
    ("BoardGame:Nemesis", &[("BGNemesis", 30)]),
    ("BoardGame:Reptomancer", &[("BGReptomancer", 35)]),
];
const BOSSES: &[(&str, &[(&str, u16)])] = &[
    ("Awakened One", &[("BGCultist", 9), ("BGCultist", 9), ("BGAwakenedOne", 50)]),
    ("Time Eater", &[("BGTimeEater", 60)]),
    ("Donu and Deca", &[("BGDeca", 50), ("BGDonu", 50)]),
];

/// Deal `damage` to every monster until the fight is over.
fn kill_everything(state: &mut GameState) {
    for _ in 0..10 {
        if state.active_combat().is_none() {
            return;
        }
        for idx in 0..monsters(state).len() {
            if state.active_combat().is_some() && monsters(state)[idx].state == MonsterState::Alive {
                hit(state, idx as u8, 200);
            }
        }
        if state.active_combat().is_some() {
            end_turn(state);
        }
    }
    panic!("still fighting");
}

#[test]
fn encounters_monsters_hp_and_rewards() {
    for (pool, expected) in [(EncounterPool::Elite, ELITES), (EncounterPool::Boss, BOSSES)] {
        let ids: Vec<_> = encounter_db::encounter_pool(3, pool);
        assert_eq!(ids, expected.iter().map(|e| e.0).collect::<Vec<_>>());
        let elite = matches!(pool, EncounterPool::Elite);
        for &(id, expected_monsters) in expected {
            assert_eq!((encounter_db::is_elite(id), encounter_db::is_boss(id)), (elite, !elite), "{id}");
            let mut state = fight(id);
            let found: Vec<_> = monsters(&state).iter().map(|m| (m.id.as_str(), m.hp)).collect();
            assert_eq!(found, expected_monsters, "{id}");
            kill_everything(&mut state);
            if elite {
                let Screen::CombatRewards { rewards, .. } = state.current_screen() else {
                    panic!("{id}: {:?}", state.current_screen())
                };
                assert_eq!(rewards.iter().filter_map(|r| r.gold).sum::<u16>(), 3, "{id}");
                assert_eq!(rewards.iter().filter(|r| r.relic.is_some()).count(), 1, "{id}");
                assert!(rewards.iter().all(|r| r.potion.is_none()), "{id}");
            }
        }
    }
}

#[test]
fn act_3_maps_use_these_elites_and_bosses_and_only_those() {
    let (mut elites, mut bosses) = (BTreeSet::new(), BTreeSet::new());
    for seed in 0..60 {
        let (map, _) = generate_act_map(3, &mut Rng::from_seed(seed));
        for node in map.nodes.iter() {
            match node.kind {
                MapNodeKind::Elite => elites.insert(node.encounter.clone().unwrap()),
                MapNodeKind::Boss => bosses.insert(node.encounter.clone().unwrap()),
                _ => false,
            };
        }
    }
    assert_eq!(elites, ELITES.iter().map(|e| e.0.to_string()).collect());
    assert_eq!(bosses, BOSSES.iter().map(|e| e.0.to_string()).collect());
}

// ── Giant Head ──

#[test]
fn giant_head_waits_three_turns_then_hits_harder_each_turn() {
    let mut s = fight("BoardGame:Giant Head");
    assert_eq!(turns(&mut s, 3), [0, 0, 0]);
    assert_eq!(monsters(&s)[0].damage, Some(7));
    assert_eq!(turns(&mut s, 10), [7, 8, 9, 10, 11, 12, 13, 14, 15, 15], "Strength stops at 8");
}

#[test]
fn slow_adds_one_to_each_attack_hit_before_vulnerable() {
    let dealt = |set_up: fn(&mut GameState), id: &str| {
        let mut s = fight("BoardGame:Giant Head");
        set_up(&mut s);
        play(&mut s, id, Some(0));
        80 - monsters(&s)[0].hp
    };
    assert_eq!(dealt(|_| (), "BGStrike_R"), 1 + 1);
    assert_eq!(dealt(|_| (), "BGTwin Strike"), 2 * (1 + 1));
    let vulnerable: fn(&mut GameState) = |s| give_monster(s, 0, "BGVulnerable", 1);
    assert_eq!(dealt(vulnerable, "BGStrike_R"), (1 + 1) * 2);
    let weak: fn(&mut GameState) = |s| give_player(s, "BGWeakened", 1);
    assert_eq!(dealt(weak, "BGStrike_R"), 1 - 1 + 1);
    let both: fn(&mut GameState) = |s| {
        give_monster(s, 0, "BGVulnerable", 1);
        give_player(s, "BGWeakened", 1);
    };
    assert_eq!(dealt(both, "BGStrike_R"), 1 + 1, "Weak and Vulnerable cancel out");

    let mut s = fight("BoardGame:Giant Head");
    hit(&mut s, 0, 3);
    assert_eq!(monsters(&s)[0].hp, 77, "only NORMAL damage");
    end_turn(&mut s);
    assert_eq!(power(&s, 0, "BGSlowPower"), 1, "the amount never changes");
}

// ── Nemesis ──

#[test]
fn nemesis_moves() {
    let mut s = fight("BoardGame:Nemesis");
    assert_eq!(turns(&mut s, 8), [0, 4, 4, 7, 4, 7, 4, 7]);
    for (move_index, burns) in [(0, 4), (1, 0), (2, 1), (3, 0)] {
        let mut s = fight("BoardGame:Nemesis");
        combat!(s, monsters)[0].move_index = move_index;
        end_turn(&mut s);
        assert_eq!(piles(&mut s, "BGBurn").1, burns, "state {move_index}");
    }
}

#[test]
fn nemesis_is_untouchable_on_even_turns() {
    let mut s = fight("BoardGame:Nemesis");
    for turn in 1..=9 {
        let untouchable = turn % 2 == 0;
        combat!(s, monsters)[0].hp = 30;
        play(&mut s, "BGStrike_R", Some(0));
        hit(&mut s, 0, 2); // THORNS
        run(&mut s, Effect::DamageFixedAll(3), ResolvedTarget::NoTarget);
        assert_eq!(monsters(&s)[0].hp, if untouchable { 30 } else { 30 - 1 - 2 - 3 }, "turn {turn}");
        assert_eq!(power(&s, 0, "BGIntangiblePower") > 0, untouchable, "turn {turn}");
        end_turn(&mut s);
    }
}

#[test]
fn hits_on_an_untouchable_nemesis_still_count_as_hits() {
    let mut s = fight("BoardGame:Nemesis");
    end_turn(&mut s);
    combat!(s, monsters)[0].block = 2;
    give_monster(&mut s, 0, "BGVulnerable", 2);
    give_player(&mut s, "BGWeakened", 2);
    play(&mut s, "BGBludgeon", Some(0));
    assert_eq!((monsters(&s)[0].hp, monsters(&s)[0].block), (30, 2), "0 damage uses no Block");
    assert_eq!((power(&s, 0, "BGVulnerable"), player_power(&mut s, "BGWeakened")), (1, 1));
    // Not a kill, even at 1 HP.
    combat!(s, monsters)[0].hp = 1;
    play(&mut s, "BGFeed", Some(0));
    assert_eq!((monsters(&s)[0].state, player_power(&mut s, "Strength")), (MonsterState::Alive, 0));
}

// ── Reptomancer ──

fn alive_daggers(state: &GameState) -> Vec<Option<i16>> {
    monsters(state)
        .iter()
        .filter(|m| m.id == "BGSnakeDagger" && m.state == MonsterState::Alive)
        .map(|m| m.x)
        .collect()
}

#[test]
fn reptomancer_and_daggers_cycle() {
    let mut s = fight("BoardGame:Reptomancer");
    assert_eq!(end_turn(&mut s), 0);
    assert_eq!(alive_daggers(&s).into_iter().collect::<BTreeSet<_>>(), BTreeSet::from([Some(210), Some(-220)]));
    assert!(monsters(&s).iter().filter(|m| m.id == "BGSnakeDagger").all(|m| m.hp == 5 && m.damage == Some(2)));
    // The new daggers don't act on the turn they come.
    assert_eq!(end_turn(&mut s), 2 * 3 + 2 * 2);
    assert_eq!(monsters(&s)[0].damage, Some(7), "a dagger was alive");
    assert_eq!(end_turn(&mut s), 7 + 2 * 5);
    assert_eq!(alive_daggers(&s).len(), 0, "they blew themselves up");
    assert_eq!(end_turn(&mut s), 0);
    assert_eq!(alive_daggers(&s).len(), 2);
    assert_eq!(turns(&mut s, 3), [10, 17, 0]);
}

#[test]
fn reptomancer_summons_again_if_no_dagger_is_left() {
    let mut s = fight("BoardGame:Reptomancer");
    end_turn(&mut s);
    for idx in 0..monsters(&s).len() as u8 {
        if monsters(&s)[idx as usize].id == "BGSnakeDagger" {
            hit(&mut s, idx, 5);
        }
    }
    assert_eq!(end_turn(&mut s), 2 * 3);
    assert_eq!(monsters(&s).iter().find(|m| m.id == "BGReptomancer").unwrap().damage, None);
    assert_eq!(end_turn(&mut s), 0);
    assert_eq!(alive_daggers(&s).len(), 2);
}

#[test]
fn reptomancer_only_fills_empty_places() {
    let mut s = fight("BoardGame:Reptomancer");
    end_turn(&mut s);
    let repto = monsters(&s).iter().position(|m| m.id == "BGReptomancer").unwrap();
    combat!(s, monsters)[repto].move_index = 0;
    let left = monsters(&s).iter().position(|m| m.x == Some(-220)).unwrap();
    hit(&mut s, left as u8, 5);
    end_turn(&mut s);
    assert_eq!(alive_daggers(&s).into_iter().collect::<BTreeSet<_>>(), BTreeSet::from([Some(210), Some(-220)]));
    assert_eq!(alive_daggers(&s).len(), 2);
}

#[test]
fn daggers_fight_on_after_the_reptomancer() {
    let mut s = fight("BoardGame:Reptomancer");
    end_turn(&mut s);
    let repto = monsters(&s).iter().position(|m| m.id == "BGReptomancer").unwrap();
    hit(&mut s, repto as u8, 35);
    assert_eq!(alive_daggers(&s).len(), 2);
    assert!(s.fight_progress() < 1.0);
    assert_eq!(end_turn(&mut s), 2 * 2);
    assert_eq!(end_turn(&mut s), 2 * 5);
    assert!(matches!(s.current_screen(), Screen::CombatRewards { .. }), "the last one's explosion ends the fight");
}

// ── Time Eater ──

#[test]
fn time_eater_moves_and_time_warp_amounts() {
    let mut s = fight("Time Eater");
    assert_eq!(player_power(&mut s, "BGTimeWarpPower"), 5);
    let mut warp = Vec::new();
    let mut lost = Vec::new();
    for _ in 0..6 {
        lost.push(end_turn(&mut s));
        warp.push(player_power(&mut s, "BGTimeWarpPower"));
    }
    assert_eq!(lost, [4, 0, 6, 2 * 3, 0, 7]);
    assert_eq!(warp, [4, 3, 5, 4, 3, 5]);
    assert_eq!(power(&s, 0, "Strength"), 2);

    let mut s = fight("Time Eater");
    combat!(s, monsters)[0].move_index = 1;
    end_turn(&mut s);
    assert_eq!(piles(&mut s, "BGSlimed").1, 3);
    let mut s = fight("Time Eater");
    combat!(s, monsters)[0].move_index = 2;
    end_turn(&mut s);
    let (draw, discard, _) = piles(&mut s, "Dazed");
    assert_eq!(draw + discard + hand_ids(&mut s).iter().filter(|id| *id == "Dazed").count(), 1);
}

#[test]
fn time_warp_counts_cards_and_stops_play_at_0() {
    let mut s = fight("Time Eater");
    for left in (0..5).rev() {
        play(&mut s, "BGDefend_R", None);
        assert_eq!(player_power(&mut s, "BGTimeWarpPower"), left);
    }
    assert!(combat!(s, player_powers).iter().any(|p| p.id == "BGTimeWarpPower"), "it stays at 0");
    set_cards(&mut s, &["BGDefend_R", "BGStrike_R"], &["BGDefend_R"; 5], 3);
    assert!(!can_play_something(&s));
    end_turn(&mut s);
    assert_eq!(player_power(&mut s, "BGTimeWarpPower"), 4, "replaced, not added to");
    assert!(can_play_something(&s));
}

#[test]
fn burns_at_the_end_of_the_turn_do_not_use_time_warp() {
    let mut s = fight("Time Eater");
    combat!(s, player_powers)[0].amount = 0;
    combat!(s, monsters)[0].move_index = 1; // no damage
    set_cards(&mut s, &["BGBurn", "BGDecay"], &["BGDefend_R"; 5], 3);
    let before = s.hp;
    s.potions[0] = Some(potion(BREW));
    s.apply(&Action::EndTurn);
    assert_eq!(before - s.hp, 2, "and they still hurt at 0");
}

/// A Time Eater fight with `left` cards to play.
fn warped(left: i32) -> GameState {
    let mut s = fight("Time Eater");
    combat!(s, player_powers).iter_mut().find(|p| p.id == "BGTimeWarpPower").unwrap().amount = left;
    s
}

#[test]
fn a_double_tapped_attack_uses_two_and_the_second_fizzles_at_0() {
    let mut s = warped(5);
    give_player(&mut s, "BGDoubleAttack", 1);
    play(&mut s, "BGStrike_R", Some(0));
    assert_eq!((monsters(&s)[0].hp, player_power(&mut s, "BGTimeWarpPower")), (58, 3));

    let mut s = warped(1);
    give_player(&mut s, "BGDoubleAttack", 1);
    play(&mut s, "BGStrike_R", Some(0));
    assert_eq!((monsters(&s)[0].hp, player_power(&mut s, "BGTimeWarpPower")), (59, 0));
    assert_eq!(piles(&mut s, "BGStrike_R"), (0, 1, 0), "the original is discarded");
}

#[test]
fn a_card_havoc_plays_at_0_does_nothing() {
    let havoc = |left, id: &str| {
        let mut s = warped(left);
        set_cards(&mut s, &["BGHavoc"], &[id], 3);
        give_player(&mut s, "FeelNoPain", 1);
        play_from_hand(&mut s, "BGHavoc", None);
        let pile = piles(&mut s, id);
        (60 - monsters(&s)[0].hp, player_power(&mut s, "Strength"), player_power(&mut s, "BGTimeWarpPower"), pile)
    };
    assert_eq!(havoc(2, "BGStrike_R"), (1, 0, 0, (0, 0, 1)));
    assert_eq!(havoc(1, "BGStrike_R"), (0, 0, 0, (0, 0, 1)), "exhausted all the same");
    assert_eq!(havoc(2, "BGInflame"), (0, 1, 0, (0, 0, 0)));
    assert_eq!(havoc(1, "BGInflame"), (0, 0, 0, (0, 0, 0)), "a Power vanishes (UseCardAction.update)");
}

#[test]
fn a_card_distilled_chaos_plays_at_0_is_discarded() {
    let mut s = warped(1);
    set_cards(&mut s, &[], &["BGDefend_R", "BGDefend_R", "BGDefend_R"], 3);
    run(&mut s, Effect::DrawThenPlay { count: 3, exhaust: false }, ResolvedTarget::NoTarget);
    while matches!(s.current_screen(), Screen::AutoPlaySelect { .. }) {
        let pick = s.available_actions().remove(0);
        s.apply(&pick);
    }
    assert_eq!(*combat!(s, player_block), 1, "only the first one works");
    assert_eq!(piles(&mut s, "BGDefend_R"), (0, 3, 0));
    assert_eq!(player_power(&mut s, "BGTimeWarpPower"), 0);
}

#[test]
fn time_eater_second_life() {
    let mut s = fight("Time Eater");
    assert_eq!(power(&s, 0, "BGTimeEaterPhase2WarningPower"), 1);
    end_turn(&mut s);
    give_monster(&mut s, 0, "BGVulnerable", 3);
    give_monster(&mut s, 0, "BGWeakened", 2);
    combat!(s, monsters)[0].hp = 1;
    progress_is(&s, (60.0 + 30.0 - 31.0) / 90.0);
    play(&mut s, "BGFeed", Some(0));
    assert_eq!(player_power(&mut s, "Strength"), 1, "Feed counts it");
    let m = &monsters(&s)[0];
    assert_eq!((m.state, m.hp, m.max_hp, m.cannot_lose), (MonsterState::Alive, 30, 60, false));
    assert_eq!(m.powers, [Power { id: "Strength".into(), amount: 1 }]);
    progress_is(&s, 60.0 / 90.0);
    // It goes on with its cycle.
    let before = s.hp;
    assert_eq!(end_turn(&mut s), 0);
    assert_eq!(s.hp, before);
    assert_eq!(end_turn(&mut s), 6 + 1);
    assert_eq!(end_turn(&mut s), 2 * (2 + 2));
    play(&mut s, "BGFeed", Some(0));
    hit(&mut s, 0, 30);
    assert!(s.active_combat().is_none(), "only one second life");
}

// ── Awakened One ──

fn awakened(state: &GameState) -> &Monster {
    &monsters(state)[2]
}

/// An Awakened One fight without the Cultists.
fn awakened_alone() -> GameState {
    let mut s = fight("Awakened One");
    hit(&mut s, 0, 9);
    hit(&mut s, 1, 9);
    s
}

#[test]
fn awakened_one_both_forms_moves() {
    let mut s = awakened_alone();
    assert_eq!(turns(&mut s, 5), [3, 5, 4, 3, 5]);
    give_monster(&mut s, 2, "BGVulnerable", 2);
    give_monster(&mut s, 2, "Strength", 2);
    hit(&mut s, 2, 60);
    let m = awakened(&s);
    assert_eq!((m.state, m.hp, m.powers.len(), m.damage), (MonsterState::HalfDead, 0, 0, None));
    assert!(s.available_actions().iter().all(|a| !matches!(a, Action::PlayCard { target_index: Some(_), .. })));

    assert_eq!(end_turn(&mut s), 0, "Rebirth");
    let m = awakened(&s);
    assert_eq!((m.state, m.hp, m.damage, m.powers.len()), (MonsterState::Alive, 50, Some(7), 0));
    assert_eq!(turns(&mut s, 5), [7, 4, 6, 7 + 1, 4 + 1]);
    hit(&mut s, 2, 50);
    assert!(s.active_combat().is_none(), "dead for good");
}

#[test]
fn sludge_adds_two_voids_to_the_discard_pile() {
    let mut s = awakened_alone();
    hit(&mut s, 2, 50);
    assert_eq!(turns(&mut s, 2), [0, 7]);
    set_cards(&mut s, &[], &["BGDefend_R"; 5], 3);
    assert_eq!(end_turn(&mut s), 4);
    assert_eq!(piles(&mut s, "BGVoidCard"), (0, 2, 0));
}

#[test]
fn the_fight_goes_on_while_a_cultist_is_alive() {
    let mut s = fight("Awakened One");
    hit(&mut s, 0, 9);
    hit(&mut s, 2, 50);
    end_turn(&mut s);
    hit(&mut s, 2, 50);
    assert_eq!(awakened(&s).state, MonsterState::Dead);
    assert_eq!(monsters(&s)[1].state, MonsterState::Alive);
    assert!(end_turn(&mut s) > 0);
    hit(&mut s, 1, 9);
    assert!(s.active_combat().is_none());
}

#[test]
fn cultists_dying_while_it_is_down_do_not_end_the_fight() {
    let mut s = fight("Awakened One");
    run(&mut s, Effect::DamageFixedAll(50), ResolvedTarget::NoTarget);
    assert_eq!(awakened(&s).state, MonsterState::HalfDead);
    assert_eq!(end_turn(&mut s), 0);
    assert_eq!(awakened(&s).hp, 50);
}

#[test]
fn feed_counts_the_first_death_of_the_awakened_one() {
    let mut s = awakened_alone();
    combat!(s, monsters)[2].hp = 3;
    play(&mut s, "BGFeed", Some(2));
    assert_eq!((awakened(&s).state, player_power(&mut s, "Strength")), (MonsterState::HalfDead, 1));
}

#[test]
fn curiosity_gives_its_own_strength_without_a_cap() {
    let mut s = awakened_alone();
    play(&mut s, "BGStrike_R", Some(2));
    play(&mut s, "BGDefend_R", None);
    assert_eq!(power(&s, 2, "BGUncappedStrengthPower"), 0, "only Powers");
    for n in 1..=10 {
        play(&mut s, "BGInflame", None);
        assert_eq!(power(&s, 2, "BGUncappedStrengthPower"), n);
    }
    give_monster(&mut s, 2, "Strength", 8);
    assert_eq!(end_turn(&mut s), 3 + 10 + 8);
    hit(&mut s, 2, 50);
    end_turn(&mut s);
    play(&mut s, "BGInflame", None);
    assert_eq!(power(&s, 2, "BGUncappedStrengthPower"), 0, "form 2 has no Curiosity");
    assert_eq!(end_turn(&mut s), 7);
}

#[test]
fn the_bomb_going_off_takes_back_one_curiosity_strength() {
    let mut s = awakened_alone();
    play(&mut s, "BGThe Bomb", None);
    assert_eq!(power(&s, 2, "BGUncappedStrengthPower"), 1);
    assert_eq!(turns(&mut s, 2), [3 + 1, 5 + 1]);
    assert_eq!(end_turn(&mut s), 2 * 2, "gone before its attack");
    assert_eq!(awakened(&s).hp, 40);
    assert_eq!(power(&s, 2, "BGUncappedStrengthPower"), 0);
}

#[test]
fn both_deaths_empty_the_card_queue() {
    // The Bomb goes off with a Burn and a Decay waiting in the card queue.
    let lost_from_hand = |second_form: bool, hp: u16| {
        let mut s = fight("Awakened One");
        if second_form {
            hit(&mut s, 2, 50);
            end_turn(&mut s);
        }
        {
            let monsters = combat!(s, monsters);
            monsters[2].hp = hp;
            for m in &mut monsters[..2] {
                (m.hp, m.max_hp) = (100, 100);
            }
        }
        give_player(&mut s, "BGTheBomb", 1);
        set_cards(&mut s, &["BGBurn", "BGDecay"], &["BGDefend_R"; 5], 3);
        // The Cultists and the Awakened One would hurt too.
        *combat!(s, player_block) = 0;
        let cultists: i16 = (0..2).map(|i| 1 + power(&s, i, "Strength") as i16).sum();
        let own = if hp > 10 { awakened(&s).damage.unwrap() } else { 0 };
        let before = s.hp;
        s.potions[0] = Some(potion(BREW));
        s.apply(&Action::EndTurn);
        (before - s.hp) as i16 - cultists - own
    };
    for second_form in [false, true] {
        assert_eq!(lost_from_hand(second_form, 40), 2, "it survives: both cards hurt");
        assert_eq!(lost_from_hand(second_form, 10), 0, "it falls: neither is played");
    }
}

#[test]
fn awakened_one_fight_progress_and_boss_hp_scale() {
    let mut s = enter("Awakened One", 5, 0.5);
    s.apply(&Action::LockInDie { roll: 3 });
    let hp: Vec<_> = monsters(&s).iter().map(|m| m.hp).collect();
    let total = (hp.iter().sum::<u16>() + hp[2]) as f32;
    assert_eq!(hp[2], 25);
    progress_is(&s, 0.0);
    hit(&mut s, 2, 24);
    progress_is(&s, 24.0 / total);
    hit(&mut s, 2, 24);
    progress_is(&s, 25.0 / total);
    end_turn(&mut s);
    assert_eq!(awakened(&s).hp, 25);
    progress_is(&s, 25.0 / total);
    hit(&mut s, 2, 25);
    progress_is(&s, 50.0 / total);

    let mut s = enter("Time Eater", 5, 0.5);
    s.apply(&Action::LockInDie { roll: 3 });
    assert_eq!(monsters(&s)[0].hp, 30);
    progress_is(&s, 0.0);
    hit(&mut s, 0, 30);
    assert_eq!(monsters(&s)[0].hp, 15, "the 30 HP it heals are scaled too");
    progress_is(&s, 30.0 / 45.0);
}

// ── Donu and Deca ──

#[test]
fn donu_and_deca_moves() {
    let mut s = fight("Donu and Deca");
    assert_eq!((monsters(&s)[0].damage, monsters(&s)[1].damage), (Some(3), None));
    set_cards(&mut s, &[], &["BGDefend_R"; 20], 3);
    assert_eq!(end_turn(&mut s), 2 * 3);
    assert_eq!((power(&s, 0, "Strength"), power(&s, 1, "Strength")), (1, 1));
    assert_eq!((piles(&mut s, "Dazed").0, piles(&mut s, "BGSlimed").1), (0, 0));
    assert_eq!(end_turn(&mut s), 2 * (3 + 1));
    let dazed_in_hand = hand_ids(&mut s).iter().filter(|id| *id == "Dazed").count();
    assert_eq!(piles(&mut s, "Dazed").0 + dazed_in_hand, 1);
    assert_eq!(piles(&mut s, "BGSlimed").1, 1);
    assert_eq!(turns(&mut s, 2), [2 * (3 + 1), 2 * (3 + 2)]);
}

#[test]
fn donu_and_deca_fight_on_alone() {
    let mut s = fight("Donu and Deca");
    hit(&mut s, 1, 50);
    assert_eq!(turns(&mut s, 3), [6, 0, 6]);
    hit(&mut s, 0, 50);
    assert!(s.active_combat().is_none());
}

// ── Void ──

/// A Nemesis fight with an empty hand, this draw pile and energy, then `draw` cards drawn.
fn draw(draws: &[&str], energy: u8, powers: &[&str], draw: u8) -> GameState {
    let mut s = fight("BoardGame:Nemesis");
    set_cards(&mut s, &[], draws, energy);
    for id in powers {
        give_player(&mut s, id, 1);
    }
    run(&mut s, Effect::Draw(draw), ResolvedTarget::NoTarget);
    s
}

#[test]
fn a_drawn_void_plays_itself_for_one_energy_and_disappears() {
    let mut s = draw(&["BGVoidCard"], 3, &["FeelNoPain"], 1);
    assert_eq!((hand_ids(&mut s).len(), energy(&mut s)), (0, 2));
    assert_eq!(piles(&mut s, "BGVoidCard"), (0, 0, 0), "not even in the exhaust pile");
    assert_eq!(*combat!(s, player_block), 1, "but it was exhausted");
}

#[test]
fn two_voids_drawn_together_both_play_with_one_energy() {
    let mut s = draw(&["BGVoidCard", "BGVoidCard"], 1, &[], 2);
    assert_eq!((hand_ids(&mut s).len(), energy(&mut s)), (0, 0));
}

#[test]
fn a_void_without_energy_stays_in_hand() {
    let mut s = draw(&["BGDefend_R", "BGVoidCard"], 0, &[], 1);
    assert_eq!(hand_ids(&mut s), ["BGVoidCard"]);
    assert!(!can_play_something(&s));
    // It can be played by hand later, and is discarded, not exhausted, at the end of the turn.
    let mut played = s.clone();
    *combat!(played, player_energy) = 2;
    play_from_hand(&mut played, "BGVoidCard", None);
    assert_eq!((hand_ids(&mut played).len(), energy(&mut played)), (0, 1));
    assert_eq!(piles(&mut played, "BGVoidCard"), (0, 0, 0));
    combat!(s, draw_pile).extend(vec![card("BGDefend_R", false); 9]);
    end_turn(&mut s);
    assert_eq!(piles(&mut s, "BGVoidCard"), (0, 1, 0));
}

#[test]
fn havoc_on_a_void_still_costs_the_energy() {
    let mut s = fight("BoardGame:Nemesis");
    set_cards(&mut s, &["BGHavoc"], &["BGVoidCard"], 3);
    give_player(&mut s, "FeelNoPain", 1);
    play_from_hand(&mut s, "BGHavoc", None);
    assert_eq!((energy(&mut s), hand_ids(&mut s).len()), (3 - 1 - 1, 0));
    assert_eq!(*combat!(s, player_block), 1, "played once");
}

#[test]
fn a_void_counts_as_a_card_played() {
    let mut s = warped(3);
    set_cards(&mut s, &[], &["BGVoidCard"], 3);
    run(&mut s, Effect::Draw(1), ResolvedTarget::NoTarget);
    assert_eq!((player_power(&mut s, "BGTimeWarpPower"), energy(&mut s)), (2, 2));
    // At 0 it does nothing, but it is exhausted and the energy is lost.
    let mut s = warped(0);
    set_cards(&mut s, &[], &["BGVoidCard"], 3);
    run(&mut s, Effect::Draw(1), ResolvedTarget::NoTarget);
    assert_eq!((player_power(&mut s, "BGTimeWarpPower"), energy(&mut s)), (0, 2));
    assert_eq!((hand_ids(&mut s).len(), piles(&mut s, "BGVoidCard")), (0, (0, 0, 0)));
}

#[test]
fn a_void_in_the_new_hand_locks_the_die() {
    // CardQueueItem's constructor calls onAboutToUseCard, so the roll can't be changed any more.
    for (top, locked) in [("BGDefend_R", false), ("BGVoidCard", true)] {
        let mut s = fight("BoardGame:Giant Head");
        set_cards(&mut s, &[], &["BGDefend_R", "BGDefend_R", "BGDefend_R", "BGDefend_R", top], 3);
        end_turn_unlocked(&mut s);
        assert_eq!(*combat!(s, die_locked), locked, "{top}");
        assert_eq!(energy(&mut s), if locked { 2 } else { 3 });
        assert_eq!(hand_ids(&mut s).len(), if locked { 4 } else { 5 });
    }
}

#[test]
fn a_void_drawn_at_the_end_of_the_turn_is_discarded() {
    // Nilry's Codex's fallback draws 1 in the power's atEndOfTurn, after which the hand is
    // discarded before AttemptAutoplayCardAction runs.
    let mut s = fight("BoardGame:Giant Head");
    s.relics = vec![serde_json::from_value(serde_json::json!({
        "id": "BGNilry's Codex", "name": "", "counter": -1, "clickable": false, "pulsing": false,
    }))
    .unwrap()];
    set_cards(&mut s, &[], &["BGDefend_R", "BGDefend_R", "BGDefend_R", "BGDefend_R", "BGDefend_R", "BGVoidCard"], 3);
    give_player(&mut s, "BGTrigger2DieAbilityPower", 1);
    give_player(&mut s, "FeelNoPain", 1);
    end_turn_unlocked(&mut s);
    assert_eq!(piles(&mut s, "BGVoidCard"), (0, 1, 0));
    assert_eq!(energy(&mut s), 3);
}

// ── JSON ──

#[test]
fn new_effects_and_fights_survive_json() {
    for effect in [
        Effect::ClearCardQueue,
        Effect::TriggerPlayerLostPowerCard,
        Effect::AttemptAutoplay { card: card("BGVoidCard", false) },
        Effect::IfMonsterAlive {
            monster_id: "BGSnakeDagger",
            then: &[],
            otherwise: &[Effect::SetMonsterMove(0)],
        },
    ] {
        let json = serde_json::to_string(&effect).unwrap();
        assert_eq!(serde_json::from_str::<Effect>(&json).unwrap(), effect);
    }
    for &(id, _) in ELITES.iter().chain(BOSSES) {
        for rounds in 0..7 {
            let mut s = fight(id);
            turns(&mut s, rounds);
            // With the first deaths of the bosses that have two lives on the way.
            if rounds == 4 {
                for idx in 0..monsters(&s).len() {
                    let m = &monsters(&s)[idx];
                    if matches!(m.id.as_str(), "BGAwakenedOne" | "BGTimeEater") {
                        hit(&mut s, idx as u8, 60);
                    }
                }
            }
            let mut back = GameState::from_json(&s.to_json_with_stack().unwrap()).unwrap();
            assert_eq!(monsters(&back), monsters(&s), "{id}, {rounds}");
            assert_eq!(back.fight_progress(), s.fight_progress(), "{id}, {rounds}");
            assert_eq!(turns(&mut back, 3), turns(&mut s, 3), "{id}, {rounds}");
            assert_eq!(monsters(&back), monsters(&s), "{id}, {rounds}");
        }
    }
}
