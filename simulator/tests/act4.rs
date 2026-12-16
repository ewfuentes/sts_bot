//! Act 4 at Ascension 0 (`dungeons/BGTheEnding.java`): the three keys that open it, its fixed map,
//! and the Corrupt Heart (`monsters/bgending/BGCorruptHeart.java`).

use std::collections::BTreeSet;

use sts_simulator::dungeon::{generate_act_map, generate_act_map_with_key, COLS};
use sts_simulator::effects::{Effect, EffectTarget, ResolvedTarget};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::{
    card_db, ActMap, Action, Card, GameState, HandCard, Key, Keys, MapNode, MapNodeKind, Monster, Potion, Relic, Rng,
    Screen,
};

const BREW: &str = "BoardGame:BGGamblersBrew";
const HEART: &str = "The Heart";
const ALL_KEYS: Keys = Keys { ruby: true, emerald: true, sapphire: true };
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

fn card(id: &str) -> Card {
    let info = card_db::lookup(id).unwrap_or_else(|| panic!("unknown card {id}"));
    let card_type = format!("{:?}", info.card_type).to_uppercase();
    Card { id: id.into(), name: id.into(), cost: info.effective_cost(false), card_type, upgraded: false }
}

fn potion(id: &str) -> Potion {
    Potion { id: id.into(), name: id.into() }
}

fn relic(id: &str) -> Relic {
    Relic { id: id.into(), name: id.into(), counter: -1, clickable: false, pulsing: false }
}

/// A run on a straight map of `rooms`, before the first one, with a Defend deck and no relics.
/// One more room follows, so that finishing the last of `rooms` doesn't end the act.
fn run_through(final_act: u8, seed: u64, rooms: &[(MapNodeKind, Option<&str>)]) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
    state.waiting_effects.clear();
    state.hp = HP;
    state.max_hp = HP;
    state.relics.clear();
    state.deck = vec![card("BGDefend_R"); 10];
    state.potions = vec![Some(potion(BREW)), None];
    let last = (MapNodeKind::Rest, None);
    let nodes = rooms.iter().chain([&last]).enumerate().map(|(i, &(kind, encounter))| MapNode {
        x: 3,
        y: i as u8,
        kind,
        edges: if i < rooms.len() { vec![i + 1] } else { vec![] },
        encounter: encounter.map(String::from),
        seed,
    });
    let map = ActMap::new(nodes.collect());
    state.map = Some(map.clone());
    state.screen = vec![Screen::new_map(&map, 0)];
    state
}

/// Enter the next room (the only one there is).
fn travel(state: &mut GameState) {
    let actions = state.available_actions();
    let travel = actions.iter().find(|a| matches!(a, Action::TravelTo { .. }));
    state.apply(travel.unwrap_or_else(|| panic!("can't travel: {actions:?}")));
}

/// Enter a rest site.
fn at_rest_site(final_act: u8, relics: &[&str]) -> GameState {
    let mut state = run_through(final_act, 5, &[(MapNodeKind::Rest, None)]);
    state.relics = relics.iter().map(|id| relic(id)).collect();
    travel(&mut state);
    state
}

/// Run one effect. The action is only there to drain the queue.
fn run(state: &mut GameState, effect: Effect, target: ResolvedTarget) {
    state.effect_queue.push_back((effect, target));
    state.potions.push(Some(potion(BREW)));
    state.apply(&Action::DiscardPotion { slot: state.potions.len() as u8 - 1 });
    state.potions.pop();
}

/// Deal fixed damage to the first monster.
fn hit(state: &mut GameState, damage: i16) {
    run(state, Effect::DamageFixed(damage), ResolvedTarget::Monster(0));
}

fn kill_first_monster(state: &mut GameState) {
    combat!(state, monsters)[0].powers.clear();
    hit(state, 500);
}

fn reward_types(state: &GameState) -> Vec<String> {
    match state.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards.iter().map(|r| r.reward_type.clone()).collect(),
        other => panic!("no rewards: {other:?}"),
    }
}

fn take(state: &mut GameState, reward_type: &str) {
    let idx = reward_types(state).iter().position(|r| r == reward_type).unwrap();
    let action = Action::TakeReward { choice_index: idx as u8 };
    assert!(state.available_actions().contains(&action));
    state.apply(&action);
}

// ── Keys ──

#[test]
fn recall_is_the_last_option_and_uses_up_the_rest_site() {
    let mut state = at_rest_site(4, &[]);
    assert_eq!(
        state.available_actions(),
        [Action::Rest { choice_index: 0 }, Action::Smith { choice_index: 1 }, Action::Recall { choice_index: 2 }]
            .into_iter()
            .chain([Action::DiscardPotion { slot: 0 }])
            .collect::<Vec<_>>()
    );
    state.hp = 100;
    state.apply(&Action::Recall { choice_index: 2 });
    assert_eq!(state.keys, Keys { ruby: true, ..Keys::default() });
    assert_eq!(state.hp, 100);
    assert!(matches!(state.current_screen(), Screen::Map { .. }));

    // The next rest site doesn't offer it again.
    travel(&mut state);
    let Screen::Rest { options } = state.current_screen() else { panic!("not at a rest site") };
    assert_eq!(options, &["rest", "smith"]);
}

#[test]
fn recall_works_with_coffee_dripper_and_fusion_hammer() {
    let both = ["BGCoffee Dripper", "BGFusion Hammer"];
    let mut state = at_rest_site(4, &both);
    let actions = state.available_actions();
    assert!(actions.contains(&Action::Recall { choice_index: 0 }));
    // With an option left, the rest site can't be skipped (`CampfireUI`).
    assert!(!actions.contains(&Action::Proceed));
    state.apply(&Action::Recall { choice_index: 0 });
    assert!(state.keys.ruby);

    let state = at_rest_site(3, &both);
    assert!(state.available_actions().contains(&Action::Proceed));
}

/// Run up to the first room's chest and open it.
fn open_chest(final_act: u8, keys: Keys) -> GameState {
    let mut state = run_through(final_act, 5, &[(MapNodeKind::Treasure, None), (MapNodeKind::Treasure, None)]);
    state.keys = keys;
    travel(&mut state);
    state.apply(&Action::OpenChest { choice_index: 0 });
    state
}

#[test]
fn a_chest_offers_the_relic_or_the_sapphire_key() {
    let start = open_chest(4, Keys::default());
    assert_eq!(reward_types(&start), ["RELIC", "SAPPHIRE_KEY"]);
    assert!(start.relics.is_empty());

    let mut with_relic = start.clone();
    take(&mut with_relic, "RELIC");
    assert_eq!((with_relic.relics.len(), with_relic.keys), (1, Keys::default()));
    assert!(matches!(with_relic.current_screen(), Screen::Map { .. }));

    let mut with_key = start.clone();
    take(&mut with_key, "SAPPHIRE_KEY");
    assert_eq!((with_key.relics.len(), with_key.keys), (0, Keys { sapphire: true, ..Keys::default() }));
    assert!(matches!(with_key.current_screen(), Screen::Map { .. }));
    // Once owned it isn't offered: the next chest just gives its relic.
    travel(&mut with_key);
    with_key.apply(&Action::OpenChest { choice_index: 0 });
    assert_eq!(with_key.relics.len(), 1);
    assert!(matches!(with_key.current_screen(), Screen::Map { .. }));

    // Leaving both behind is allowed, and the next chest offers the key again.
    let mut neither = start;
    neither.apply(&Action::Proceed);
    assert_eq!((neither.relics.len(), neither.keys), (0, Keys::default()));
    travel(&mut neither);
    neither.apply(&Action::OpenChest { choice_index: 0 });
    assert_eq!(reward_types(&neither), ["RELIC", "SAPPHIRE_KEY"]);
}

/// Beat an elite of `act`, which is the one with the Emerald Key if `emerald`.
fn beat_elite(final_act: u8, act: u8, keys: Keys, relics: &[&str], emerald: bool) -> GameState {
    let encounter = encounter_db::encounter_pool(act, EncounterPool::Elite)[0];
    let mut state = run_through(final_act, 5, &[(MapNodeKind::Elite, Some(encounter))]);
    state.act = act;
    state.keys = keys;
    state.relics = relics.iter().map(|id| relic(id)).collect();
    state.map.as_mut().unwrap().emerald_node = emerald.then_some(0);
    travel(&mut state);
    while state.active_combat().is_some() {
        kill_first_monster(&mut state);
    }
    state
}

#[test]
fn elites_offer_the_keys() {
    let act_1 = ["GOLD", "RELIC", "SAPPHIRE_KEY", "CARD"];
    assert_eq!(reward_types(&beat_elite(4, 1, Keys::default(), &[], false)), act_1);
    let with_emerald = ["GOLD", "RELIC", "SAPPHIRE_KEY", "EMERALD_KEY", "UPGRADED_CARD", "POTION"];
    let white_beast = ["BGWhite Beast Statue"];
    let start = beat_elite(4, 2, Keys::default(), &white_beast, true);
    assert_eq!(reward_types(&start), with_emerald);

    // Only the relic and the Sapphire Key are alternatives.
    let mut state = start.clone();
    take(&mut state, "EMERALD_KEY");
    assert_eq!(state.keys, Keys { emerald: true, ..Keys::default() });
    assert_eq!(reward_types(&state), ["GOLD", "RELIC", "SAPPHIRE_KEY", "UPGRADED_CARD", "POTION"]);
    take(&mut state, "SAPPHIRE_KEY");
    assert_eq!(state.keys, Keys { emerald: true, sapphire: true, ruby: false });
    assert_eq!(reward_types(&state), ["GOLD", "UPGRADED_CARD", "POTION"]);
    assert_eq!(state.relics.len(), 1);

    let mut state = start;
    take(&mut state, "RELIC");
    assert_eq!(reward_types(&state), ["GOLD", "EMERALD_KEY", "UPGRADED_CARD", "POTION"]);
    assert_eq!((state.relics.len(), state.keys), (2, Keys::default()));
}

#[test]
fn elites_do_not_offer_keys_already_gained() {
    let state = beat_elite(4, 1, ALL_KEYS, &[], true);
    assert_eq!(reward_types(&state), ["GOLD", "RELIC", "CARD"]);
    let only_emerald = Keys { sapphire: true, ..Keys::default() };
    assert_eq!(reward_types(&beat_elite(4, 1, only_emerald, &[], true)), ["GOLD", "RELIC", "EMERALD_KEY", "CARD"]);
}

/// `EliteSapphireKeyPatch` only looks at elite rooms, and this is an event room.
#[test]
fn an_elite_fought_in_an_event_offers_no_key() {
    let mut state = run_through(4, 5, &[(MapNodeKind::Event, Some("BGColosseum"))]);
    travel(&mut state);
    let fight = Effect::StartEventCombat {
        pool: EncounterPool::Elite,
        relic: true,
        upgraded_cards: true,
        act: None,
        encounter_rewards: true,
    };
    state.screen.truncate(1);
    run(&mut state, fight, ResolvedTarget::NoTarget);
    while state.active_combat().is_some() {
        kill_first_monster(&mut state);
    }
    assert_eq!(reward_types(&state), ["GOLD", "RELIC", "UPGRADED_CARD"]);
}

#[test]
fn without_final_act_4_there_are_no_keys() {
    let Screen::Rest { options } = at_rest_site(3, &[]).current_screen().clone() else { panic!("not at a rest site") };
    assert_eq!(options, ["rest", "smith"]);
    let chest = open_chest(3, Keys::default());
    assert_eq!(chest.relics.len(), 1);
    assert!(matches!(chest.current_screen(), Screen::Map { .. }));
    assert_eq!(reward_types(&beat_elite(3, 1, Keys::default(), &[], false)), ["GOLD", "RELIC", "CARD"]);
    for seed in 0..20 {
        for final_act in 1..=4 {
            let state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
            assert_eq!(state.map.unwrap().emerald_node.is_some(), final_act == 4, "seed {seed}");
        }
    }
}

/// `shuffleMapTokens`: the Emerald elite takes the place of one of the three hallway fights.
#[test]
fn one_elite_has_the_emerald_key() {
    let kinds = |map: &ActMap| map.nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
    let mut places = BTreeSet::new();
    for act in 1..=3 {
        for seed in 0..50 {
            let (with, _) = generate_act_map_with_key(act, true, &mut Rng::from_seed(seed));
            let (without, _) = generate_act_map(act, &mut Rng::from_seed(seed));
            assert_eq!(without.emerald_node, None);
            let emerald = with.emerald_node.expect("every act's map uses all 8 dark tokens");
            places.insert((act, emerald));
            let mut expected = kinds(&without);
            assert_eq!(expected[emerald], MapNodeKind::Monster, "act {act}, seed {seed}");
            expected[emerald] = MapNodeKind::Elite;
            assert_eq!(kinds(&with), expected, "act {act}, seed {seed}");
        }
    }
    assert!(places.len() > 15, "{places:?}");
}

#[test]
fn the_next_act_has_an_emerald_elite_only_while_the_key_is_missing() {
    for (emerald, expected) in [(false, true), (true, false)] {
        let mut state = at_act_end(4, 1, Keys { emerald, ..Keys::default() });
        state.apply(&Action::SkipBossRelic);
        assert_eq!(state.act, 2);
        assert_eq!(state.map.unwrap().emerald_node.is_some(), expected);
    }
}

#[test]
fn the_emerald_elite_starts_with_two_burns_in_the_draw_pile() {
    let encounter = "BoardGame:Lagavulin";
    let mut opening_hands_with_a_burn = 0;
    for seed in 0..40 {
        for (final_act, emerald_node, burns) in [(4, Some(0), 2), (4, None, 0), (4, Some(1), 0)] {
            let mut state = run_through(final_act, seed, &[(MapNodeKind::Elite, Some(encounter))]);
            state.keys = if seed % 2 == 0 { Keys::default() } else { ALL_KEYS };
            state.map.as_mut().unwrap().emerald_node = emerald_node;
            travel(&mut state);
            let (hand, draw_pile) = combat!(state, hand, draw_pile);
            let in_hand = hand.iter().filter(|hc| hc.card.id == "BGBurn").count();
            let in_draw_pile = draw_pile.iter().filter(|c| c.id == "BGBurn").count();
            assert_eq!(in_hand + in_draw_pile, burns, "seed {seed}");
            assert_eq!(hand.len() + draw_pile.len(), 10 + burns);
            // Never the first card drawn: a random place is never the top of the pile.
            assert_ne!(hand[0].card.id, "BGBurn");
            opening_hands_with_a_burn += usize::from(in_hand > 0);
        }
    }
    // They are there before the opening hand is drawn.
    assert!(opening_hands_with_a_burn > 10, "{opening_hands_with_a_burn}");
}

#[test]
fn a_random_place_in_the_draw_pile_is_any_but_the_top() {
    let mut spots = BTreeSet::new();
    for seed in 0..60 {
        let mut state = heart(seed, 1.0);
        *combat!(state, draw_pile) = vec![card("BGDefend_R"); 3];
        run(&mut state, Effect::AddCardToDrawPileAtRandom { card_id: "Dazed", count: 1 }, ResolvedTarget::NoTarget);
        let draw_pile = combat!(state, draw_pile);
        assert_eq!(draw_pile.len(), 4);
        spots.insert(draw_pile.iter().position(|c| c.id == "Dazed").unwrap());
    }
    assert_eq!(spots.into_iter().collect::<Vec<_>>(), [0, 1, 2]);

    let mut state = heart(1, 1.0);
    combat!(state, draw_pile).clear();
    run(&mut state, Effect::AddCardToDrawPileAtRandom { card_id: "Dazed", count: 2 }, ResolvedTarget::NoTarget);
    assert_eq!(combat!(state, draw_pile).len(), 2);
}

// ── The way to Act 4 ──

/// At the end of `act`, its boss beaten; before Act 3 the boss relics are still to be picked.
fn at_act_end(final_act: u8, act: u8, keys: Keys) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(9, final_act).unwrap();
    state.waiting_effects.clear();
    state.act = act;
    state.keys = keys;
    let map = generate_act_map(act, &mut Rng::from_seed(9)).0;
    let boss = (map.rows() - 1) * COLS + 3;
    state.map = Some(map);
    state.screen = vec![Screen::Map { current_node: boss, available_nodes: vec![] }];
    if act < 3 {
        state.push_screen(Screen::BossRelic { relics: vec![relic("BGAnchor")], cards: vec![] });
    }
    state
}

/// Win Act 3's boss fight with `keys`.
fn beat_act_3(final_act: u8, keys: Keys, relics: &[&str]) -> GameState {
    let mut state = at_act_end(final_act, 3, keys);
    state.relics = relics.iter().map(|id| relic(id)).collect();
    state.floor = 34;
    state.hp = 3;
    let mut fight = Screen::new_combat("Time Eater", 4);
    if let Screen::Combat { monsters, .. } = &mut fight {
        monsters.push(
            serde_json::from_value(serde_json::json!({
                "id": "BGCultist", "name": "Cultist", "hp": 1, "max_hp": 9, "damage": null
            }))
            .unwrap(),
        );
    }
    state.push_screen(fight);
    state.start_combat();
    hit(&mut state, 5);
    state
}

#[test]
fn act_4_needs_all_three_keys() {
    let two_keys = [
        Keys { ruby: false, ..ALL_KEYS },
        Keys { emerald: false, ..ALL_KEYS },
        Keys { sapphire: false, ..ALL_KEYS },
    ];
    for keys in two_keys {
        let state = beat_act_3(4, keys, &[]);
        assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }), "{keys:?}");
        assert_eq!((state.act, state.floor), (3, 34));
    }
    // A run that ends after Act 3 anyway doesn't care.
    let state = beat_act_3(3, ALL_KEYS, &[]);
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }));
}

#[test]
fn entering_act_4_heals_costs_a_floor_and_shuffles_the_card_deck() {
    let before_state = at_act_end(4, 3, ALL_KEYS);
    let before = before_state.reward_pools.as_ref().unwrap().card_deck.contents();
    let state = beat_act_3(4, ALL_KEYS, &[]);
    assert_eq!((state.act, state.floor), (4, 35));
    assert_eq!(state.hp, state.max_hp);
    let after = state.reward_pools.as_ref().unwrap().card_deck.contents();
    assert_ne!(before, after);
    let (mut sorted_before, mut sorted_after) = (before.clone(), after.clone());
    sorted_before.sort();
    sorted_after.sort();
    assert_eq!(sorted_before, sorted_after);
    let Screen::Map { available_nodes, .. } = state.current_screen() else { panic!("not on the map") };
    assert_eq!(available_nodes.len(), 1);
    assert_eq!(available_nodes[0].kind, MapNodeKind::Rest);
}

#[test]
fn white_beast_statue_potion_comes_before_act_4() {
    let mut state = beat_act_3(4, ALL_KEYS, &["BGWhite Beast Statue"]);
    assert_eq!(reward_types(&state), ["POTION"]);
    state.apply(&Action::Proceed);
    assert_eq!(state.act, 4);
}

#[test]
fn search_sees_act_4_after_act_3s_boss_only_with_the_keys() {
    let in_fight = |keys| {
        let mut state = at_act_end(4, 3, keys);
        state.push_screen(Screen::new_combat("Time Eater", 1));
        state
    };
    let locked = in_fight(Keys { ruby: false, ..ALL_KEYS });
    let open = in_fight(ALL_KEYS);
    assert!(matches!(locked.post_combat_state(5).unwrap().current_screen(), Screen::GameOver { victory: true }));
    let after = open.post_combat_state(5).unwrap();
    assert_eq!((after.act, after.hp), (4, after.max_hp));
    assert_ne!(locked.post_combat_key(), open.post_combat_key());
}

#[test]
fn act_4s_map_is_rest_shop_empty_room_heart() {
    let (map, start) = generate_act_map(4, &mut Rng::from_seed(1));
    assert_eq!(start, 3);
    assert_eq!(map.rows(), 4);
    let rooms: Vec<_> = map.nodes.iter().filter(|n| n.kind != MapNodeKind::Unknown).collect();
    let summary: Vec<_> = rooms.iter().map(|n| (n.x, n.y, n.kind, n.encounter.as_deref(), &n.edges[..])).collect();
    assert_eq!(
        summary,
        [
            (3, 0, MapNodeKind::Rest, None, &[COLS + 3][..]),
            (3, 1, MapNodeKind::Shop, None, &[2 * COLS + 3][..]),
            (3, 2, MapNodeKind::Event, Some("FakeMonsterRoomEvent"), &[3 * COLS + 3][..]),
            (3, 3, MapNodeKind::Boss, Some(HEART), &[][..]),
        ]
    );
    assert_eq!(map.emerald_node, None);
}

/// Walk through Act 4 to the Heart, with the Serpent Head (which gives no Gold here) and the White
/// Beast Statue (which gives no potion here).
#[test]
fn act_4_from_its_first_room_to_the_win() {
    let mut state = at_act_end(4, 3, ALL_KEYS);
    state = state.post_combat_state(1).unwrap_or(state);
    state.push_screen(Screen::Treasure);
    state.apply(&Action::OpenChest { choice_index: 0 });
    assert_eq!(state.act, 4);
    state.relics = vec![relic("BGSsserpentHead"), relic("BGWhite Beast Statue")];
    state.gold = 7;

    travel(&mut state);
    let Screen::Rest { options } = state.current_screen() else { panic!("not at a rest site") };
    assert_eq!(options, &["rest", "smith"]);
    state.apply(&Action::Rest { choice_index: 0 });

    travel(&mut state);
    let Screen::Shop { cards, relics, potions, purge_cost } = state.current_screen() else { panic!("not in a shop") };
    assert_eq!((cards.len(), relics.len(), potions.len(), purge_cost.is_some()), (6, 3, 3, true));
    state.apply(&Action::LeaveShop);

    travel(&mut state);
    assert_eq!(state.gold, 7);
    let choices = state.available_actions();
    assert!(matches!(&choices[0], Action::PickChoice { label, .. } if label == "Proceed"));
    assert!(!choices.iter().any(|a| matches!(a, Action::PickChoice { choice_index: 1.., .. })));
    state.apply(&choices[0]);

    travel(&mut state);
    assert_eq!(monster(&state).id, "BGCorruptHeart");
    kill_first_monster(&mut state);
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }), "{:?}", state.current_screen());
}

// ── The Corrupt Heart ──

/// Enter the Heart's fight with the die still open.
fn heart(seed: u64, boss_hp_scale: f32) -> GameState {
    let mut state = run_through(4, seed, &[(MapNodeKind::Boss, Some(HEART))]);
    state.keys = ALL_KEYS;
    state.act = 4;
    state.boss_hp_scales = [boss_hp_scale; 4];
    travel(&mut state);
    state
}

/// The Heart's fight, with the first turn's die locked.
fn heart_fight() -> GameState {
    let mut state = heart(5, 1.0);
    state.apply(&Action::LockInDie { roll: 3 });
    state
}

fn monster(state: &GameState) -> &Monster {
    match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => &monsters[0],
        other => panic!("not in combat: {other:?}"),
    }
}

/// The amount of the Heart's power, if it has it.
fn power(state: &GameState, id: &str) -> Option<i32> {
    monster(state).powers.iter().find(|p| p.id == id).map(|p| p.amount)
}

fn player_power(state: &mut GameState, id: &str) -> i32 {
    combat!(state, player_powers).iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

/// End the turn without Block and lock the next die; returns the HP lost.
fn end_turn(state: &mut GameState) -> u16 {
    let before = state.hp;
    *combat!(state, player_block) = 0;
    state.potions[0] = Some(potion(BREW));
    state.apply(&Action::EndTurn);
    state.apply(&Action::LockInDie { roll: 3 });
    before - state.hp
}

fn end_turns(state: &mut GameState, n: usize) {
    for _ in 0..n {
        end_turn(state);
    }
}

/// Play one card with 3 energy, from a hand with nothing else in it.
fn play(state: &mut GameState, id: &str) {
    let (hand, player_energy) = combat!(state, hand, player_energy);
    *hand = vec![HandCard { card: card(id), cost_override: None }];
    *player_energy = 3;
    let actions = state.available_actions();
    let action = actions.iter().find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == id));
    state.apply(action.unwrap_or_else(|| panic!("can't play {id}: {actions:?}")));
}

#[test]
fn the_heart_and_its_starting_powers() {
    let state = heart_fight();
    assert_eq!((monster(&state).hp, monster(&state).max_hp), (100, 100));
    assert_eq!(power(&state, "BGInvinciblePower"), Some(50));
    assert_eq!(power(&state, "BGBeatOfDeathPower"), Some(1));
    assert!(encounter_db::is_boss(HEART));

    // The curriculum's HP scale applies to its HP.
    let easy = heart(5, 0.4);
    assert_eq!((monster(&easy).hp, monster(&easy).max_hp), (40, 40));
}

#[test]
fn the_heart_debuffs_once_then_repeats_three_moves() {
    let mut state = heart_fight();
    let intent = |s: &GameState| (monster(s).intent.clone(), monster(s).damage, monster(s).hits);
    assert_eq!(intent(&state), ("BUFF".into(), None, 1));

    // Turn 1: only Beat of Death hurts. The debuff shuffles 5 Slimed into the draw pile.
    assert_eq!(end_turn(&mut state), 1);
    assert_eq!((player_power(&mut state, "BGWeakened"), player_power(&mut state, "BGVulnerable")), (1, 1));
    let (hand, draw_pile, discard_pile) = combat!(state, hand, draw_pile, discard_pile);
    let slimed = hand.iter().map(|hc| &hc.card).chain(draw_pile.iter()).filter(|c| c.id == "BGSlimed").count();
    assert_eq!((slimed, hand.len() + draw_pile.len(), discard_pile.len()), (5, 10, 5));

    // Turn 2: 5, doubled by Vulnerable, and 1 from Beat of Death, which isn't.
    assert_eq!(intent(&state), ("ATTACK".into(), Some(5), 1));
    assert_eq!(end_turn(&mut state), 11);
    assert_eq!(player_power(&mut state, "BGVulnerable"), 0);

    assert_eq!(intent(&state), ("ATTACK".into(), Some(2), 3));
    assert_eq!(end_turn(&mut state), 7);

    assert_eq!(intent(&state), ("BUFF".into(), None, 1));
    assert_eq!(end_turn(&mut state), 1);
    assert_eq!(power(&state, "Strength"), Some(2));
    assert_eq!(power(&state, "BGBeatOfDeathPower"), Some(2));
    assert_eq!(power(&state, "BGInvinciblePower"), None);

    // Every attack hit gets the Strength. Beat of Death doesn't, and stops at 3.
    let losses: Vec<u16> = (0..9).map(|_| end_turn(&mut state)).collect();
    assert_eq!(losses, [2 + 7, 2 + 12, 2, 3 + 9, 3 + 18, 3, 3 + 11, 3 + 24, 3]);
    assert_eq!(power(&state, "BGBeatOfDeathPower"), Some(3));
    // The mod caps Strength at 8 for everyone.
    assert_eq!(power(&state, "Strength"), Some(8));
    end_turns(&mut state, 3);
    assert_eq!(power(&state, "Strength"), Some(8));
}

#[test]
fn beat_of_death_is_blocked_first_and_does_not_count_as_an_attack() {
    let mut state = heart_fight();
    combat!(state, player_powers).push(sts_simulator::Power { id: "BGVulnerable".into(), amount: 1 });
    *combat!(state, player_block) = 1;
    let before = state.hp;
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, before);
    assert_eq!(player_power(&mut state, "BGVulnerable"), 2);
}

/// It comes before the Heart's move, so it takes the Block that the attack would have met.
#[test]
fn beat_of_death_takes_block_before_the_attack() {
    let mut state = heart_fight();
    end_turn(&mut state);
    combat!(state, player_powers).clear();
    *combat!(state, player_block) = 6;
    let before = state.hp;
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, before);
    assert_eq!(power(&state, "BGBeatOfDeathPower"), Some(1));
}

/// The mod's ShuffleAction here is one that relics react to.
#[test]
fn the_debuff_counts_as_a_shuffle() {
    let mut state = run_through(4, 5, &[(MapNodeKind::Boss, Some(HEART))]);
    state.keys = ALL_KEYS;
    state.relics = vec![relic("BGRed Skull")];
    travel(&mut state);
    state.apply(&Action::LockInDie { roll: 3 });
    assert_eq!(player_power(&mut state, "Strength"), 0);
    end_turn(&mut state);
    assert_eq!(player_power(&mut state, "Strength"), 1);
}

#[test]
fn the_debuff_shuffles_the_draw_pile_but_not_the_discard_pile() {
    let mut state = heart_fight();
    let order = ["BGStrike_R", "BGDefend_R", "BGBash", "BGIron Wave", "BGAnger", "BGCleave", "BGClash", "BGHeadbutt"];
    *combat!(state, draw_pile) = order.iter().map(|id| card(id)).collect();
    *combat!(state, discard_pile) = vec![card("BGBurn")];
    run(&mut state, Effect::ShuffleDrawPile, ResolvedTarget::NoTarget);
    let (draw_pile, discard_pile) = combat!(state, draw_pile, discard_pile);
    let ids: Vec<&str> = draw_pile.iter().map(|c| c.id.as_str()).collect();
    assert_ne!(ids, order);
    assert_eq!(ids.iter().collect::<BTreeSet<_>>(), order.iter().collect::<BTreeSet<_>>());
    assert_eq!(discard_pile.len(), 1);
}

#[test]
fn invincible_caps_the_damage_after_block_and_is_used_up() {
    let mut state = heart_fight();
    // Any kind of damage counts, but only what gets past Block.
    combat!(state, monsters)[0].block = 4;
    hit(&mut state, 10);
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (94, Some(44)));
    combat!(state, monsters)[0].block = 4;
    hit(&mut state, 3);
    assert_eq!((monster(&state).hp, monster(&state).block, power(&state, "BGInvinciblePower")), (94, 1, Some(44)));
    combat!(state, monsters)[0].block = 0;
    play(&mut state, "BGStrike_R");
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (93, Some(43)));
    run(&mut state, Effect::DamageFixedAll(3), ResolvedTarget::NoTarget);
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (90, Some(40)));

    // Once used up it stays, and nothing gets through.
    hit(&mut state, 99);
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (50, Some(0)));
    hit(&mut state, 99);
    play(&mut state, "BGStrike_R");
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (50, Some(0)));

    // It doesn't come back on the next turn. The Buff move takes it away.
    end_turns(&mut state, 3);
    hit(&mut state, 5);
    assert_eq!((monster(&state).hp, power(&state, "BGInvinciblePower")), (50, Some(0)));
    end_turn(&mut state);
    assert_eq!(power(&state, "BGInvinciblePower"), None);
    hit(&mut state, 5);
    assert_eq!(monster(&state).hp, 45);
    hit(&mut state, 45);
    assert!(state.active_combat().is_none());
}

#[test]
fn weak_does_not_stick_to_an_invincible_heart_but_vulnerable_does() {
    let weaken = |state: &mut GameState, id| {
        let weak = Effect::ApplyPower { target: EffectTarget::TargetEnemy, power_id: id, amount: 2 };
        run(state, weak, ResolvedTarget::Monster(0));
    };
    let mut state = heart_fight();
    weaken(&mut state, "BGWeakened");
    weaken(&mut state, "BGVulnerable");
    assert_eq!((power(&state, "BGWeakened"), power(&state, "BGVulnerable")), (None, Some(2)));
    // Not even when Invincible is used up.
    hit(&mut state, 99);
    weaken(&mut state, "BGWeakened");
    assert_eq!(power(&state, "BGWeakened"), None);
    end_turns(&mut state, 4);
    assert_eq!(power(&state, "BGInvinciblePower"), None);
    weaken(&mut state, "BGWeakened");
    assert_eq!(power(&state, "BGWeakened"), Some(2));
}

// ── States as JSON, and search ──

#[test]
fn keys_marker_and_links_survive_json() {
    let mut state = open_chest(4, Keys { ruby: true, ..Keys::default() });
    state.map.as_mut().unwrap().emerald_node = Some(1);
    let json = state.to_json_with_stack().unwrap();
    let mut back = GameState::from_json(&json).unwrap();
    assert_eq!(back.keys, state.keys);
    assert_eq!(back.map.as_ref().unwrap().emerald_node, Some(1));
    take(&mut back, "SAPPHIRE_KEY");
    assert!(back.keys.sapphire && back.relics.is_empty());
    assert!(matches!(back.current_screen(), Screen::Map { .. }));

    // Without keys, marker or links nothing is added to the JSON, and old JSON still loads.
    let plain = open_chest(3, Keys::default()).to_json_with_stack().unwrap();
    for name in ["keys", "emerald_node", "link_group"] {
        assert!(json.contains(name) && !plain.contains(name), "{name}");
    }
    assert_eq!(GameState::from_json(&plain).unwrap().keys, Keys::default());
}

/// The keys and the marker are known to the player, and Act 4 has no surprises on its map. What
/// the next act's map looks like is not known.
#[test]
fn determinize_keeps_what_the_player_knows() {
    let mut state = GameState::new_ironclad_game_with_final_act(3, 4).unwrap();
    state.keys = Keys { ruby: true, ..Keys::default() };
    let marker = state.map.as_ref().unwrap().emerald_node;
    state.determinize(77);
    assert_eq!(state.keys, Keys { ruby: true, ..Keys::default() });
    assert_eq!(state.map.as_ref().unwrap().emerald_node, marker);

    let next_marker = |seed| {
        let mut state = at_act_end(4, 1, Keys::default());
        state.determinize(seed);
        state.apply(&Action::SkipBossRelic);
        state.map.unwrap().emerald_node
    };
    let markers: BTreeSet<_> = (0..20).map(next_marker).collect();
    assert!(markers.len() > 3, "{markers:?}");
}

// ── Whole runs ──

/// The node indices from which `target` can be reached.
fn leads_to(map: &ActMap, from: usize, target: usize) -> bool {
    from == target || map.nodes[from].edges.iter().any(|&next| leads_to(map, next, target))
}

/// Play a whole run at random, except that it takes every key and heads for the Emerald elite.
fn play_for_the_keys(seed: u64) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(seed, 4).unwrap();
    state.hp = 5000;
    state.max_hp = 5000;
    for _ in 0..3 {
        state.deck.extend([card("BGBludgeon"), card("BGImmolate")]);
    }
    let mut rng = Rng::from_seed(seed.wrapping_add(0xDEAD_BEEF));
    for _ in 0..50_000 {
        if matches!(state.current_screen(), Screen::GameOver { .. }) {
            return state;
        }
        let actions = state.available_actions();
        let wanted = |a: &Action| match (a, state.current_screen()) {
            (Action::Recall { .. }, _) => true,
            (Action::TakeReward { choice_index }, Screen::CombatRewards { rewards, .. }) => {
                Key::from_reward_type(&rewards[*choice_index as usize].reward_type).is_some()
            }
            (Action::TravelTo { choice_index, .. }, Screen::Map { available_nodes, .. }) => {
                let map = state.map.as_ref().unwrap();
                let next = available_nodes.get(*choice_index as usize);
                !state.keys.emerald
                    && map.emerald_node.zip(next).is_some_and(|(elite, n)| leads_to(map, n.node_index, elite))
            }
            (Action::PlayCard { card, .. }, _) => card.card_type == "ATTACK" && card.id != "BGFiend Fire",
            _ => false,
        };
        let allowed = |a: &Action| match (a, state.current_screen()) {
            // It sets the player's max HP to 10.
            (Action::PickBossRelic { choice_index }, Screen::BossRelic { relics, .. }) => {
                relics[*choice_index as usize].id != "BGMarkOfPain"
            }
            _ => true,
        };
        let mut pick: Vec<&Action> = actions.iter().filter(|a| wanted(a)).collect();
        if pick.is_empty() {
            pick = actions.iter().filter(|a| allowed(a)).collect();
        }
        let chosen = pick[rng.gen_range(pick.len() as u64) as usize].clone();
        state.apply(&chosen);
    }
    panic!("seed {seed}: still playing: {:?}", state.current_screen());
}

#[test]
fn runs_from_act_1_to_a_win_over_the_heart() {
    let mut beat_the_heart = 0;
    for seed in 0..20 {
        let state = play_for_the_keys(seed);
        assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }), "seed {seed}: act {}", state.act);
        assert_eq!(state.act, if state.keys.all() { 4 } else { 3 }, "seed {seed}: {:?}", state.keys);
        if state.keys.all() {
            beat_the_heart += 1;
            // 34 up to Act 3's boss, the Victory Room, and Act 4's four rooms. The Secret Portal
            // skips some.
            if !state.has_relic("BGSecretPortalRelic") {
                assert!(state.floor <= 39, "seed {seed}: floor {}", state.floor);
            }
        }
    }
    assert!(beat_the_heart >= 10, "{beat_the_heart}");
}
