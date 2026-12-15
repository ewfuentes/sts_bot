//! Batch 2b integration tests: Looter A0 HP (`BGLooter.java:59-61`) and per-run
//! draw-without-replacement monster move-order decks (`BGExordium.getSummon*`).

use std::collections::BTreeSet;

use sts_simulator::encounter_db;
use sts_simulator::monster_db::{self, MovePattern};
use sts_simulator::{ActMap, Action, GameState, MapNode, MapNodeKind, Screen};

/// Play through Neow starter card + blessing to reach Act 1 Map.
fn reach_map(state: &mut GameState) {
    for _ in 0..50 {
        if matches!(state.current_screen(), Screen::Map { .. }) {
            return;
        }
        let action = state.available_actions().into_iter().next().expect("no actions");
        state.apply(&action);
    }
    panic!("did not reach Map screen");
}

/// Travel into a specific encounter via a 1-node Map so all encounter-creation paths run.
fn travel_to_encounter(state: &mut GameState, encounter_id: &str, seed: u64) {
    let map = ActMap::new(vec![MapNode {
        x: 3,
        y: 0,
        kind: MapNodeKind::Monster,
        edges: vec![],
        encounter: Some(encounter_id.to_string()),
        seed,
    }]);
    state.map = Some(map.clone());
    state.set_screen(Screen::new_map(&map, 0));
    state.apply(&Action::TravelTo {
        kind: MapNodeKind::Monster,
        choice_index: 0,
        label: "Monster (3,0)".to_string(),
    });
}

fn die_roll3_of(pattern: MovePattern) -> [u8; 3] {
    match pattern {
        MovePattern::DieRoll3(order) => order,
        other => panic!("expected concrete DieRoll3 pattern, got {other:?}"),
    }
}

#[test]
fn looter_has_9_hp_below_ascension_7() {
    // BGLooter.java:59-61: non-hardmode Looter has 9 HP below A7 (7 HP at A7+).
    let enc = encounter_db::lookup("BoardGame:Looter").expect("Looter encounter");
    assert_eq!(enc.monsters.len(), 1);
    assert_eq!(enc.monsters[0].id, "BGLooter");
    assert_eq!(enc.monsters[0].hp, 9);

    let mut state = GameState::new_ironclad_game(1);
    reach_map(&mut state);
    travel_to_encounter(&mut state, "BoardGame:Looter", 101);
    match state.current_screen() {
        Screen::Combat { monsters, .. } => {
            assert_eq!(monsters.len(), 1);
            assert_eq!(monsters[0].id, "BGLooter");
            assert_eq!(monsters[0].hp, 9);
            assert_eq!(monsters[0].max_hp, 9);
        }
        other => panic!("expected Combat, got {other:?}"),
    }
}

#[test]
fn four_acid_slimes_get_four_distinct_orders_and_fifth_refills_deck() {
    // BGExordium.java:73-84: getSummonAcidSlime deals 4 distinct orders ("CAL", "LCA", "ALC", "LAC")
    // without replacement, refilling and shuffling only when empty.
    let mut state = GameState::new_ironclad_game(42);
    reach_map(&mut state);
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
        4
    );

    // 1st medium Acid Slime from an encounter.
    travel_to_encounter(&mut state, "BoardGame:Easy Small Slimes", 200);
    let mut dealt = Vec::new();
    if let Some(Screen::Combat { monsters, .. }) = state.active_combat() {
        let slime = monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap();
        dealt.push(die_roll3_of(slime.pattern));
    }
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
        3
    );

    // 2nd medium Acid Slime via Large Slime's turn-3 Summon (`Effect::SpawnMonster`).
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);
    state.max_hp = 50;
    state.hp = 50;
    travel_to_encounter(&mut state, "BoardGame:Large Slime", 250);
    // Turn 1: Splash, Turn 2: Wound, Turn 3: Summon (`BGAcidSlime_M`).
    for _ in 0..3 {
        state.apply(&Action::EndTurn);
    }
    if let Some(Screen::Combat { monsters, .. }) = state.active_combat() {
        let summoned = monsters
            .iter()
            .find(|m| m.id == "BGAcidSlime_M")
            .expect("Large Slime must summon BGAcidSlime_M on turn 3");
        dealt.push(die_roll3_of(summoned.pattern));
    }
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
        2
    );

    // 3rd and 4th medium Acid Slimes from encounters.
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);
    for (i, enc) in ["BoardGame:Slime Trio", "BoardGame:Easy Small Slimes"]
        .iter()
        .enumerate()
    {
        travel_to_encounter(&mut state, enc, 300 + i as u64);
        if let Some(Screen::Combat { monsters, .. }) = state.active_combat() {
            let slime = monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap();
            dealt.push(die_roll3_of(slime.pattern));
        }
        assert_eq!(
            state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
            1 - i
        );
        if i == 0 {
            state.apply(&Action::Skip);
            state.apply(&Action::Proceed);
        }
    }

    // First 4 orders must be all 4 distinct entries of ACID_SLIME_M_ORDERS.
    assert_eq!(dealt.len(), 4);
    let dealt_set: BTreeSet<[u8; 3]> = dealt.iter().copied().collect();
    let expected_set: BTreeSet<[u8; 3]> = monster_db::ACID_SLIME_M_ORDERS.iter().copied().collect();
    assert_eq!(dealt_set, expected_set, "first 4 Acid Slimes must deal all 4 distinct orders");
    assert!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().is_empty(),
        "deck must be empty after 4 deals"
    );

    // 5th medium Acid Slime refills the deck (leaving 3 cards) and deals a valid order.
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);
    travel_to_encounter(&mut state, "BoardGame:Easy Small Slimes", 400);
    let fifth = match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };
    assert!(expected_set.contains(&fifth), "5th Acid Slime must come from refilled deck");
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
        3,
        "refilled 4-card deck must have 3 cards left after dealing the 5th"
    );
}

#[test]
fn duplicate_order_in_large_slime_split_deck_is_preserved() {
    // BGExordium.java:111-121: getSummonLargeSlime has "4SW", "SW4", "W4S", "W4S"
    // ([0,1,2], [1,2,0], [2,0,1], [2,0,1]) — [2,0,1] appears twice.
    let mut state = GameState::new_ironclad_game(7);
    let info = monster_db::lookup("BGAcidSlime_L_Split").unwrap();
    let mut dealt: Vec<[u8; 3]> = (0..4)
        .map(|_| die_roll3_of(state.move_order_decks.draw(info)))
        .collect();
    dealt.sort();

    let mut expected: Vec<[u8; 3]> = monster_db::ACID_SLIME_L_SPLIT_ORDERS.to_vec();
    expected.sort();
    assert_eq!(dealt, expected, "duplicate W4S order must be preserved in the 4-card deck");
    assert!(state.move_order_decks.remaining_orders("BGAcidSlime_L_Split").unwrap().is_empty());
}

#[test]
fn move_order_decks_survive_across_fights_and_acts() {
    // BGExordium.java:73-84: decks carry over across fights and acts without resetting on AdvanceAct.
    let mut state = GameState::new_ironclad_game_with_final_act(99, 2).unwrap();
    reach_map(&mut state);

    // Fight 1 in Act 1: draw 1 BGAcidSlime_M.
    travel_to_encounter(&mut state, "BoardGame:Easy Small Slimes", 500);
    let first = match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);

    // Fight 2 in Act 1: draw 2nd BGAcidSlime_M (different from 1st).
    travel_to_encounter(&mut state, "BoardGame:Slime Trio", 501);
    let second = match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };
    assert_ne!(first, second);
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);

    let remaining_before_act2 = state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap();
    assert_eq!(remaining_before_act2.len(), 2);

    // Transition Act 1 -> Act 2 via BossRelic -> AdvanceAct.
    let boss_idx = state.map.as_ref().unwrap().nodes.len() - 1;
    state.set_screen(Screen::Map { current_node: boss_idx, available_nodes: vec![] });
    state.push_screen(Screen::BossRelic { relics: vec![], cards: vec![] });
    state.apply(&Action::SkipBossRelic);
    assert_eq!(state.act, 2);

    // Deck must still have the exact same 2 remaining orders in Act 2!
    let remaining_in_act2 = state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap();
    assert_eq!(remaining_in_act2, remaining_before_act2);

    // Draw 3rd and 4th BGAcidSlime_M in Act 2: must exhaust the remaining 2 without repeating 1st or 2nd.
    travel_to_encounter(&mut state, "BoardGame:Easy Small Slimes", 600);
    let third = match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };
    state.apply(&Action::Skip);
    state.apply(&Action::Proceed);

    travel_to_encounter(&mut state, "BoardGame:Easy Small Slimes", 601);
    let fourth = match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };

    let all_four: BTreeSet<[u8; 3]> = [first, second, third, fourth].into_iter().collect();
    assert_eq!(all_four.len(), 4, "all 4 orders across Act 1 and Act 2 must be distinct");
}

#[test]
fn determinize_reshuffles_only_remaining_orders_in_deck() {
    let mut base = GameState::new_ironclad_game(12);
    reach_map(&mut base);

    // Deal 1 BGAcidSlime_M so 3 known orders remain in the deck.
    travel_to_encounter(&mut base, "BoardGame:Easy Small Slimes", 700);
    let already_dealt = match base.active_combat() {
        Some(Screen::Combat { monsters, .. }) => {
            die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
        }
        _ => panic!("expected combat"),
    };
    base.apply(&Action::Skip);
    base.apply(&Action::Proceed);

    let remaining_set: BTreeSet<[u8; 3]> = base
        .move_order_decks
        .remaining_orders("BGAcidSlime_M")
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(remaining_set.len(), 3);
    assert!(!remaining_set.contains(&already_dealt));

    // Determinizing copies with different seeds must only deal from `remaining_set`,
    // and different seeds produce different next orders.
    let mut next_orders_seen = BTreeSet::new();
    for det_seed in 0..30u64 {
        let mut copy = base.clone();
        copy.determinize(det_seed);
        // Same multiset of remaining cards after determinize.
        let after_set: BTreeSet<[u8; 3]> = copy
            .move_order_decks
            .remaining_orders("BGAcidSlime_M")
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(after_set, remaining_set);

        travel_to_encounter(&mut copy, "BoardGame:Easy Small Slimes", 701);
        let dealt = match copy.active_combat() {
            Some(Screen::Combat { monsters, .. }) => {
                die_roll3_of(monsters.iter().find(|m| m.id == "BGAcidSlime_M").unwrap().pattern)
            }
            _ => panic!("expected combat"),
        };
        assert!(
            remaining_set.contains(&dealt),
            "determinize(seed={det_seed}) dealt {dealt:?} which is not in remaining deck {remaining_set:?}"
        );
        assert_ne!(dealt, already_dealt);
        next_orders_seen.insert(dealt);
    }
    assert!(
        next_orders_seen.len() > 1,
        "different determinize seeds must be able to deal different remaining orders"
    );
}

#[test]
fn old_json_without_decks_loads_with_full_decks() {
    let json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false}
        ],
        "relics": [],
        "potions": [null, null],
        "screen": {
            "type": "combat",
            "encounter": "BoardGame:Easy Small Slimes",
            "monsters": [
                {"id": "BGSpikeSlime_S", "name": "Spike Slime (S)", "hp": 3, "max_hp": 3, "intent": "ATTACK", "damage": 1},
                {"id": "BGAcidSlime_M", "name": "Acid Slime (M)", "hp": 5, "max_hp": 5, "intent": "ATTACK", "damage": 2}
            ]
        }
    });

    let state = GameState::from_json(&json.to_string()).expect("old JSON must load");
    // BGAcidSlime_M had no move_order in JSON, so from_json dealt 1 card from its fresh 4-card deck.
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_M").unwrap().len(),
        3
    );
    // Other pool decks untouched (still full).
    assert_eq!(
        state.move_order_decks.remaining_orders("BGSpikeSlime_M").unwrap().len(),
        4
    );
    assert_eq!(
        state.move_order_decks.remaining_orders("BGGreenLouse").unwrap().len(),
        2
    );
    assert_eq!(
        state.move_order_decks.remaining_orders("BGAcidSlime_L_Split").unwrap().len(),
        4
    );
    if let Some(Screen::Combat { monsters, .. }) = state.active_combat() {
        let order = die_roll3_of(monsters[1].pattern);
        assert!(monster_db::ACID_SLIME_M_ORDERS.contains(&order));
    } else {
        panic!("expected combat");
    }
}
