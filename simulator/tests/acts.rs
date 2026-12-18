//! Batch 2 integration tests: multi-act runs (Acts 1–3), `final_act`, `Effect::AdvanceAct`,
//! per-act map generation, hidden-information determinization, floor count / Wing Boots,
//! `post_combat_state` / `post_combat_key`, and act-dependent mod rules.

use std::collections::{BTreeSet, VecDeque};

use sts_simulator::dungeon::{COLS, generate_act_map};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::rng::Rng;
use sts_simulator::{ActMap, Action, Card, GameState, MapNode, MapNodeKind, Potion, Relic, Screen};

/// Play through the initial Neow starter card + blessing to reach Act 1 Map.
fn reach_map(state: &mut GameState) {
    for _ in 0..50 {
        if matches!(state.current_screen(), Screen::Map { .. }) {
            return;
        }
        let actions = state.available_actions();
        assert!(!actions.is_empty(), "stuck before map: {:?}", state.current_screen());
        state.apply(&actions[0]);
    }
    panic!("did not reach Map screen: {:?}", state.current_screen());
}

/// Set up a state on the boss node (empty `available_nodes`) with a `BossRelic` screen open,
/// ready to leave the boss chest of `state.act`.
fn setup_boss_relic_at_act_end(seed: u64, final_act: u8, relics: Vec<Relic>, cards: Vec<Card>) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
    reach_map(&mut state);
    let boss_idx = state.map.as_ref().unwrap().nodes.len() - 4; // (rows-1, 3)
    state.floor = state.map.as_ref().unwrap().rows() as u8;
    state.set_screen(Screen::Map {
        current_node: boss_idx,
        available_nodes: vec![],
    });
    state.push_screen(Screen::BossRelic { relics, cards });
    state
}

/// Put a state into the boss fight of its current act (underlying Map has empty `available_nodes`).
fn enter_boss_fight(state: &mut GameState) {
    let map = state.map.as_ref().expect("state must have a map");
    let rows = map.rows();
    let boss_idx = (rows - 1) * COLS + 3;
    let boss_node = &map.nodes[boss_idx];
    assert_eq!(boss_node.kind, MapNodeKind::Boss);
    let enc = boss_node.encounter.clone().expect("boss must have encounter");
    let boss_seed = boss_node.seed;
    state.floor = rows as u8;
    state.set_screen(Screen::Map {
        current_node: boss_idx,
        available_nodes: vec![],
    });
    let mut combat = Screen::new_combat(&enc, boss_seed);
    if let Screen::Combat { monsters, .. } = &mut combat {
        if let Some(info) = encounter_db::lookup(&enc) {
            for em in info.monsters {
                monsters.push(sts_simulator::Monster {
                    id: em.id.to_string(),
                    name: em.id.to_string(),
                    hp: 1, // 1 HP so a single Strike ends the boss fight cleanly
                    max_hp: em.hp,
                    block: 0,
                    intent: "UNKNOWN".to_string(),
                    damage: None,
                    hits: 1,
                    powers: vec![],
                    state: sts_simulator::MonsterState::Alive,
                    move_index: em.move_index,
                    pattern: em.pattern.unwrap_or_default(),
                    lethal_response_used: false,
                    cannot_lose: false,
                    x: em.x,
                });
            }
        }
    }
    state.push_screen(combat);
    state.start_combat();
}

/// Verify that every non-empty node in `map` is reachable from `start_node`
/// and can reach the boss node at `(rows - 1, 3)`, with no duplicate edges.
fn assert_map_graph_valid(map: &ActMap, start_node: usize, expected_rows: usize) {
    assert_eq!(map.rows(), expected_rows);
    assert_eq!(map.nodes.len(), expected_rows * COLS);
    let boss_idx = (expected_rows - 1) * COLS + 3;
    assert_eq!(map.nodes[start_node].kind, MapNodeKind::Monster);
    assert_eq!(map.nodes[boss_idx].kind, MapNodeKind::Boss);

    // No duplicate edges, and every edge goes strictly upward to a non-empty node.
    for (idx, node) in map.nodes.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for &dst in &node.edges {
            assert!(seen.insert(dst), "duplicate edge {idx} -> {dst}");
            assert!(map.nodes[dst].y > node.y, "edge {idx} -> {dst} does not go upward");
            assert_ne!(map.nodes[dst].kind, MapNodeKind::Unknown, "edge to empty cell {dst}");
        }
    }

    // Forward reachability from start_node.
    let mut forward = vec![false; map.nodes.len()];
    let mut q = VecDeque::new();
    forward[start_node] = true;
    q.push_back(start_node);
    while let Some(u) = q.pop_front() {
        for &v in &map.nodes[u].edges {
            if !forward[v] {
                forward[v] = true;
                q.push_back(v);
            }
        }
    }

    // Backward reachability from boss_idx.
    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); map.nodes.len()];
    for (u, node) in map.nodes.iter().enumerate() {
        for &v in &node.edges {
            rev_adj[v].push(u);
        }
    }
    let mut backward = vec![false; map.nodes.len()];
    backward[boss_idx] = true;
    q.push_back(boss_idx);
    while let Some(u) = q.pop_front() {
        for &p in &rev_adj[u] {
            if !backward[p] {
                backward[p] = true;
                q.push_back(p);
            }
        }
    }

    for (idx, node) in map.nodes.iter().enumerate() {
        if node.kind == MapNodeKind::Unknown {
            assert!(node.edges.is_empty(), "empty cell {idx} should have no edges");
        } else {
            assert!(forward[idx], "node ({},{}) not reachable from start", node.x, node.y);
            assert!(backward[idx], "node ({},{}) cannot reach boss", node.x, node.y);
        }
    }
}

fn make_relic(id: &str, counter: i32) -> Relic {
    Relic {
        id: id.to_string(),
        name: id.to_string(),
        counter,
        clickable: false,
        pulsing: false,
    }
}

#[test]
fn final_act_validation_and_serde_default() {
    assert_eq!(GameState::new_ironclad_game(1).final_act, 1);
    for a in 1..=3 {
        let s = GameState::new_ironclad_game_with_final_act(1, a).unwrap();
        assert_eq!(s.final_act, a);
        assert_eq!(s.act, 1);
    }
    assert!(GameState::new_ironclad_game_with_final_act(1, 0).is_err());
    assert!(GameState::new_ironclad_game_with_final_act(1, 5).is_err());
    assert!(GameState::new_ironclad_game_with_final_act(1, 99).is_err());

    // Serde default: JSON without `final_act` deserializes as 1.
    let json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 5, "floor": 0, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [null, null],
        "screen": { "type": "complete" }
    });
    let state = GameState::from_json(&json.to_string()).unwrap();
    assert_eq!(state.final_act, 1);
}

#[test]
fn maps_match_java_dimensions_edges_layout_rolls_and_pools() {
    // Act 1: 13 rows, 2 layouts (layout roll happens), first fight is Weak.
    let weak_ids = encounter_db::encounter_pool(1, EncounterPool::Weak);
    let mut saw_layout_a = false;
    let mut saw_layout_b = false;
    for seed in 0..30 {
        let mut rng = Rng::from_seed(seed);
        let (map, start) = generate_act_map(1, &mut rng);
        assert_map_graph_valid(&map, start, 13);
        assert_eq!(start, 3);
        let first_enc = map.nodes[start].encounter.as_deref().unwrap();
        assert!(weak_ids.contains(&first_enc), "Act 1 first fight must be weak, got {first_enc}");
        // Layout A has row 6 = "T..T.T." (col 0 = T); Layout B has ".T.TT.T" (col 0 = empty).
        if map.nodes[6 * COLS].kind == MapNodeKind::Treasure {
            saw_layout_a = true;
        } else {
            saw_layout_b = true;
        }
    }
    assert!(saw_layout_a && saw_layout_b, "Act 1 should draw both Layout A and Layout B");

    // Act 2 (`BGTheCity.java:351-413`): 10 rows, 1 layout (NO layout roll), no weak fights.
    let mut rng_a2 = Rng::from_seed(777);
    let (map2, start2) = generate_act_map(2, &mut rng_a2);
    assert_map_graph_valid(&map2, start2, 10);
    assert_eq!(start2, 3);
    // Spot-check fixed rooms from BGTheCity.java:351-361.
    assert_eq!(map2.nodes[2 * COLS + 1].kind, MapNodeKind::Shop); // row 2 col 1 = '$'
    assert_eq!(map2.nodes[7 * COLS + 6].kind, MapNodeKind::Elite); // row 7 col 6 = 'E'
    assert_eq!(map2.nodes[8 * COLS + 1].kind, MapNodeKind::Rest); // row 8 col 1 = 'R'
    assert_eq!(map2.nodes[9 * COLS + 3].kind, MapNodeKind::Boss); // row 9 col 3 = 'B'
    // First fight in Act 2 must be Act 2 Strong (`generateWeakEnemies(0)` in `BGTheCity.java:204`).
    let act2_strong_ids = encounter_db::encounter_pool(2, EncounterPool::Strong);
    let a2_first = map2.nodes[start2].encounter.as_deref().unwrap();
    assert!(act2_strong_ids.contains(&a2_first), "Act 2 first fight must be Act 2 strong, got {a2_first}");
    assert!(!weak_ids.contains(&a2_first));
    // Verify no layout roll was consumed: dark_tokens shuffle uses the very first RNG draw.
    let mut check_rng = Rng::from_seed(777);
    let mut dark: Vec<char> = vec!['E', 'E', 'E', 'M', 'M', 'M', '?', '?'];
    check_rng.shuffle(&mut dark);
    let expected_first_dark = match dark[0] {
        'E' => MapNodeKind::Elite,
        'M' => MapNodeKind::Monster,
        '?' => MapNodeKind::Event,
        _ => unreachable!(),
    };
    // First 'D' encountered scanning row 0..10 left-to-right in Act 2 is row 3 col 0.
    assert_eq!(map2.nodes[3 * COLS].kind, expected_first_dark,
        "Act 2 single-layout map must make no layout roll before dark-token shuffle");

    // Act 3 (`BGTheBeyond.java:296-354`): 9 rows, 1 layout (NO layout roll), no weak fights.
    let mut rng_a3 = Rng::from_seed(888);
    let (map3, start3) = generate_act_map(3, &mut rng_a3);
    assert_map_graph_valid(&map3, start3, 9);
    assert_eq!(start3, 3);
    assert_eq!(map3.nodes[6 * COLS + 4].kind, MapNodeKind::Shop); // row 6 col 4 = '$'
    assert_eq!(map3.nodes[7 * COLS + 5].kind, MapNodeKind::Rest); // row 7 col 5 = 'R'
    assert_eq!(map3.nodes[8 * COLS + 3].kind, MapNodeKind::Boss); // row 8 col 3 = 'B'
    let a3_first = map3.nodes[start3].encounter.as_deref().unwrap();
    let act3_strong_ids = encounter_db::encounter_pool(3, EncounterPool::Strong);
    assert!(act3_strong_ids.contains(&a3_first), "Act 3 first fight must be Act 3 strong, got {a3_first}");
    // Verify no layout roll: first 'D' in Act 3 scanning row 0..9 left-to-right is row 3 col 1.
    let mut check_rng3 = Rng::from_seed(888);
    let mut dark3: Vec<char> = vec!['E', 'E', 'E', 'M', 'M', 'M', '?', '?'];
    check_rng3.shuffle(&mut dark3);
    let expected_first_dark3 = match dark3[0] {
        'E' => MapNodeKind::Elite,
        'M' => MapNodeKind::Monster,
        '?' => MapNodeKind::Event,
        _ => unreachable!(),
    };
    assert_eq!(map3.nodes[3 * COLS + 1].kind, expected_first_dark3,
        "Act 3 single-layout map must make no layout roll before dark-token shuffle");
}

#[test]
fn advance_act_heals_shuffles_card_deck_preserves_other_state_and_adds_boss_chest_floor() {
    // Ascension 0: heals to full (`Ascension259Patch.java:49`).
    let mut s = setup_boss_relic_at_act_end(10, 3, vec![make_relic("BGSozu", -1)], vec![]);
    s.hp = 2;
    s.max_hp = 9;
    s.gold = 7;
    s.potions[0] = Some(Potion { id: "BoardGame:BGFire Potion".into(), name: "Fire Potion".into() });
    s.relics.push(make_relic("BGWingedGreaves", 2));
    let deck_before = s.deck.clone();
    let potions_before = s.potions.clone();
    let pools = s.reward_pools.as_ref().unwrap();
    let card_order_before: Vec<String> = pools.card_deck.contents().into_iter().map(String::from).collect();
    let rare_before: Vec<String> = pools.rare_deck.contents().into_iter().map(String::from).collect();
    let relic_before: Vec<String> = pools.relic_deck.contents().into_iter().map(String::from).collect();
    let boss_relic_before: Vec<String> = pools.boss_relic_deck.contents().into_iter().map(String::from).collect();
    let potion_before: Vec<String> = pools.potion_deck.contents().into_iter().map(String::from).collect();
    let curse_before: Vec<String> = pools.curse_deck.contents().into_iter().map(String::from).collect();
    let colorless_before: Vec<String> = pools.colorless_deck.contents().into_iter().map(String::from).collect();
    assert_eq!(s.floor, 13);

    s.apply(&Action::SkipBossRelic);

    assert_eq!(s.act, 2);
    assert_eq!(s.floor, 14, "Boss chest floor is added when continuing to Act 2");
    assert_eq!(s.hp, 9, "Below A6, AdvanceAct heals to full max_hp");
    assert_eq!(s.max_hp, 9);
    assert_eq!(s.gold, 7);
    assert_eq!(s.deck, deck_before);
    assert_eq!(s.potions, potions_before);
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 2);
    assert_eq!(s.map.as_ref().unwrap().rows(), 10);
    match s.current_screen() {
        Screen::Map { current_node, available_nodes } => {
            assert_eq!(*current_node, 3);
            assert_eq!(available_nodes.len(), 1);
            assert_eq!(available_nodes[0].node_index, 3);
        }
        other => panic!("expected Act 2 Map, got {other:?}"),
    }

    // Only `card_deck` is reshuffled (`BGTheCity.java:154`); all other decks carry over unchanged.
    let pools_after = s.reward_pools.as_ref().unwrap();
    let card_order_after: Vec<String> = pools_after.card_deck.contents().into_iter().map(String::from).collect();
    assert_ne!(card_order_after, card_order_before, "card_deck must be reshuffled on AdvanceAct");
    let mut sorted_before = card_order_before.clone();
    let mut sorted_after = card_order_after.clone();
    sorted_before.sort();
    sorted_after.sort();
    assert_eq!(sorted_after, sorted_before, "card_deck shuffle must preserve exact multiset");
    assert_eq!(pools_after.rare_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), rare_before);
    assert_eq!(pools_after.relic_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), relic_before);
    assert_eq!(pools_after.boss_relic_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), boss_relic_before);
    assert_eq!(pools_after.potion_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), potion_before);
    assert_eq!(pools_after.curse_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), curse_before);
    assert_eq!(pools_after.colorless_deck.contents().into_iter().map(String::from).collect::<Vec<_>>(), colorless_before);

    // Ascension 6+: heals by 4, capped at max_hp (`Ascension259Patch.java:46-47`).
    let mut s_a6 = setup_boss_relic_at_act_end(10, 3, vec![make_relic("BGSozu", -1)], vec![]);
    s_a6.ascension = 6;
    s_a6.max_hp = 10;
    s_a6.hp = 2;
    s_a6.apply(&Action::SkipBossRelic);
    assert_eq!(s_a6.act, 2);
    assert_eq!(s_a6.hp, 6, "At A6+, AdvanceAct heals flat 4 HP (2 + 4 = 6)");

    // With final_act = 1, leaving BossRelic wins immediately and does NOT add boss chest floor.
    let mut s1 = setup_boss_relic_at_act_end(10, 1, vec![make_relic("BGSozu", -1)], vec![]);
    s1.apply(&Action::SkipBossRelic);
    assert_eq!(s1.act, 1);
    assert_eq!(s1.floor, 13, "final_act = 1 must keep Act 1 floor unchanged");
    assert!(matches!(s1.current_screen(), Screen::GameOver { victory: true }));
}

#[test]
fn boss_relic_modals_and_on_equip_finish_before_advance_act() {
    // 1. BGMarkOfPain sets max_hp to 6 in on_equip, so AdvanceAct heals to 6 (not 8).
    let mut s_mop = setup_boss_relic_at_act_end(20, 2, vec![make_relic("BGMarkOfPain", -1)], vec![]);
    s_mop.hp = 3;
    s_mop.max_hp = 8;
    s_mop.apply(&Action::PickBossRelic { choice_index: 0 });
    assert_eq!(s_mop.act, 2);
    assert_eq!(s_mop.max_hp, 6);
    assert_eq!(s_mop.hp, 6, "AdvanceAct must heal to new max_hp (6) after BGMarkOfPain equips");

    // 2. BGEmpty Cage opens a 2-pick purge Grid; AdvanceAct must wait until Grid completes.
    let mut s_cage = setup_boss_relic_at_act_end(21, 2, vec![make_relic("BGEmpty Cage", -1)], vec![]);
    let deck_len_before = s_cage.deck.len();
    s_cage.apply(&Action::PickBossRelic { choice_index: 0 });
    assert_eq!(s_cage.act, 1, "Must still be in Act 1 while Empty Cage Grid is open");
    assert!(matches!(s_cage.current_screen(), Screen::Grid { purpose, remaining: 2, .. } if purpose == "purge"));
    let a1 = s_cage.available_actions().into_iter().next().unwrap();
    s_cage.apply(&a1);
    assert_eq!(s_cage.act, 1, "Must still be in Act 1 after first of two purges");
    let a2 = s_cage.available_actions().into_iter().next().unwrap();
    s_cage.apply(&a2);
    assert_eq!(s_cage.deck.len(), deck_len_before - 2);
    assert_eq!(s_cage.act, 2, "Must advance to Act 2 right after Empty Cage finishes");
    assert!(matches!(s_cage.current_screen(), Screen::Map { .. }));

    // 3. BGCalling Bell opens 3-relic CombatRewards with curse_on_close; all 3 + curse resolve before AdvanceAct.
    let mut s_bell = setup_boss_relic_at_act_end(22, 2, vec![make_relic("BGCalling Bell", -1)], vec![]);
    let deck_len_bell = s_bell.deck.len();
    s_bell.apply(&Action::PickBossRelic { choice_index: 0 });
    assert_eq!(s_bell.act, 1);
    assert!(matches!(s_bell.current_screen(), Screen::CombatRewards { curse_on_close: true, .. }));
    // Claim 1st relic — must NOT advance act yet.
    s_bell.apply(&Action::TakeReward { choice_index: 0 });
    assert_eq!(s_bell.act, 1, "Must not advance act while Calling Bell rewards remain");
    // Skip remaining rewards via Proceed — grants Curse (unless Omamori) then advances to Act 2.
    s_bell.apply(&Action::Proceed);
    assert_eq!(s_bell.act, 2);
    assert!(matches!(s_bell.current_screen(), Screen::Map { .. }));
    if !s_bell.has_relic("BGOmamori") {
        assert_eq!(s_bell.deck.len(), deck_len_bell + 1, "Calling Bell curse must be applied before AdvanceAct");
    }

    // 4. BGEnchiridion opens non-skippable 5-rare CardReward directly over Map; picking card advances to Act 2.
    let mut s_ench = setup_boss_relic_at_act_end(23, 2, vec![make_relic("BGEnchiridion", -1)], vec![]);
    s_ench.apply(&Action::PickBossRelic { choice_index: 0 });
    assert_eq!(s_ench.act, 1);
    assert!(matches!(s_ench.current_screen(), Screen::CardReward { skippable: false, .. }));
    let pick = s_ench.available_actions().into_iter().next().unwrap();
    s_ench.apply(&pick);
    assert_eq!(s_ench.act, 2);
    assert!(matches!(s_ench.current_screen(), Screen::Map { .. }));
}

#[test]
fn hidden_information_determinize_controls_next_act_map() {
    let base = setup_boss_relic_at_act_end(30, 3, vec![make_relic("BGSozu", -1)], vec![]);

    let mut copy_a1 = base.clone();
    let mut copy_a2 = base.clone();
    let mut copy_b = base.clone();

    copy_a1.determinize(1111);
    copy_a2.determinize(1111);
    copy_b.determinize(2222);

    copy_a1.apply(&Action::SkipBossRelic);
    copy_a2.apply(&Action::SkipBossRelic);
    copy_b.apply(&Action::SkipBossRelic);

    let map_a1 = copy_a1.map.as_ref().unwrap();
    let map_a2 = copy_a2.map.as_ref().unwrap();
    let map_b = copy_b.map.as_ref().unwrap();

    let sig = |m: &ActMap| -> Vec<(MapNodeKind, Option<String>, u64)> {
        m.nodes.iter().map(|n| (n.kind, n.encounter.clone(), n.seed)).collect()
    };

    assert_eq!(sig(map_a1), sig(map_a2), "Same determinize seed must produce identical Act 2 map");
    assert_ne!(sig(map_a1), sig(map_b), "Different determinize seeds must produce different Act 2 maps");
}

#[test]
fn wing_boots_does_not_apply_to_first_step_of_act_2_even_with_nonzero_floor() {
    // BGWingBoots.java (wingedIsConnectedToPatch): before entering row 0 of ANY act,
    // currMapNode is (0, -1) with no edges, so Wing Boots cannot jump on row 0 or spend a charge.
    let mut s = setup_boss_relic_at_act_end(40, 2, vec![make_relic("BGSozu", -1)], vec![]);
    s.relics.push(make_relic("BGWingedGreaves", 3));
    s.apply(&Action::SkipBossRelic);
    assert_eq!(s.act, 2);
    assert!(s.floor > 0, "Act 2 starts with floor > 0");

    // Even if row 0 had an extra non-empty node, Wing Boots must NOT expose it before entering the map.
    let mut custom_nodes = s.map.as_ref().unwrap().nodes.as_ref().clone();
    custom_nodes[0] = MapNode {
        x: 0,
        y: 0,
        kind: MapNodeKind::Rest,
        edges: vec![1 * COLS + 1],
        encounter: None,
        seed: 99,
    };
    let custom_map = ActMap::new(custom_nodes);
    s.map = Some(custom_map.clone());
    s.set_screen(Screen::new_map(&custom_map, 3));

    let row0_actions = s.available_actions();
    assert_eq!(row0_actions.len(), 1, "Wing Boots must not expose extra row-0 nodes at Act 2 start");
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 3);

    // Take row 0 start node (3): must NOT spend a Wing Boots charge!
    s.apply(&row0_actions[0]);
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 3);

    // Finish row-0 fight via Skip -> back on Act 2 Map (now entered!).
    s.apply(&Action::Skip);
    s.apply(&Action::Proceed);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    // From (3,0), normal edges go to (1,1), (3,1), (5,1) — add a non-edge node on row 1 (0,1)
    // to verify Wing Boots DOES activate once the Act 2 map has been entered.
    let mut nodes_row1 = s.map.as_ref().unwrap().nodes.as_ref().clone();
    nodes_row1[COLS] = MapNode {
        x: 0,
        y: 1,
        kind: MapNodeKind::Rest,
        edges: vec![2 * COLS + 1],
        encounter: None,
        seed: 100,
    };
    s.map = Some(ActMap::new(nodes_row1));
    let row1_actions = s.available_actions();
    assert_eq!(row1_actions.len(), 4, "Wing Boots must expand row 1 once Act 2 map is entered");
    // Jump to non-edge (0,1) (choice_index 0) -> spends 1 charge (3 -> 2).
    s.apply(&row1_actions[0]);
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 2);
}

#[test]
fn post_combat_state_and_key_across_acts() {
    // Act 1 boss with final_act = 1 -> victory.
    let mut s1 = GameState::new_ironclad_game_with_final_act(50, 1).unwrap();
    reach_map(&mut s1);
    enter_boss_fight(&mut s1);
    assert!(matches!(s1.post_combat_state(2).unwrap().current_screen(), Screen::GameOver { victory: true }));

    // Act 1 boss with final_act = 2 (A0) -> Act 2 start, healed to max_hp for EVERY h.
    let mut s2 = GameState::new_ironclad_game_with_final_act(50, 2).unwrap();
    reach_map(&mut s2);
    enter_boss_fight(&mut s2);
    assert_ne!(s1.post_combat_key(), s2.post_combat_key(), "post_combat_key must include final_act");

    for h in 1..=s2.max_hp {
        let post = s2.post_combat_state(h).unwrap();
        assert_eq!(post.act, 2);
        assert_eq!(post.floor, 14);
        assert_eq!(post.hp, s2.max_hp, "A0 AdvanceAct heals to full for every surviving h={h}");
        assert!(matches!(post.current_screen(), Screen::Map { current_node: 3, .. }));
        assert_eq!(post.available_actions().len(), 1);
    }

    // Same fight at different current HP -> equal post_combat_key.
    let mut s2_hurt = s2.clone();
    s2_hurt.hp = 1;
    assert_eq!(s2.post_combat_key(), s2_hurt.post_combat_key());

    // Ascension 6+: post_combat_state heals by 4 (capped at max_hp), and key differs from A0.
    let mut s2_a6 = s2.clone();
    s2_a6.ascension = 6;
    assert_ne!(s2.post_combat_key(), s2_a6.post_combat_key());
    assert_eq!(s2_a6.post_combat_state(2).unwrap().hp, 6);
    assert_eq!(s2_a6.post_combat_state(6).unwrap().hp, s2_a6.max_hp);
}

#[test]
fn act_dependent_rules_elites_eggs_and_ssserpent_head() {
    // 1. Elite rewards: Act 1 drops un-upgraded CARD; Act 2 & Act 3 drop UPGRADED_CARD
    //    (`AbstractBGDungeon.java:342-346`), and Molten/Toxic Egg charges are NOT spent on
    //    Act 2+ Elites (`BGMoltenEgg2.java:73`, `BGToxicEgg2.java:68`).
    for act in [1u8, 2, 3] {
        let mut s = GameState::new_ironclad_game_with_final_act(60, 3).unwrap();
        reach_map(&mut s);
        s.act = act;
        s.relics.push(make_relic("BGMolten Egg 2", 3));
        s.relics.push(make_relic("BGToxic Egg 2", 3));
        // Put player in an Elite fight directly.
        let combat = Screen::new_combat("BoardGame:Gremlin Nob", 123);
        s.push_screen(combat);
        s.apply(&Action::Skip); // finish combat -> CombatRewards
        let card_reward = match s.current_screen() {
            Screen::CombatRewards { rewards, from_elite, .. } => {
                assert!(*from_elite);
                rewards
                    .iter()
                    .enumerate()
                    .find(|(_, r)| matches!(r.reward_type.as_str(), "CARD" | "UPGRADED_CARD"))
                    .map(|(i, r)| (i, r.reward_type.clone(), r.cards.clone()))
                    .expect("Elite must drop card reward")
            }
            other => panic!("expected CombatRewards, got {other:?}"),
        };
        if act == 1 {
            assert_eq!(card_reward.1, "CARD", "Act 1 Elite drops un-upgraded card reward");
        } else {
            assert_eq!(card_reward.1, "UPGRADED_CARD", "Act {act} Elite drops upgraded card reward");
            assert!(card_reward.2.iter().all(|c| c.upgraded));
        }

        // Take an Attack or Skill from the Elite reward to test Egg charge behavior.
        if let Some(pick) = card_reward.2.iter().find(|c| {
            sts_simulator::card_db::lookup(&c.id).is_some_and(|i| {
                matches!(
                    i.card_type,
                    sts_simulator::card_db::CardType::Attack | sts_simulator::card_db::CardType::Skill
                )
            })
        }) {
            let is_attack = sts_simulator::card_db::lookup(&pick.id).unwrap().card_type
                == sts_simulator::card_db::CardType::Attack;
            let egg_id = if is_attack { "BGMolten Egg 2" } else { "BGToxic Egg 2" };
            s.apply(&Action::TakeRewardCard {
                reward_index: card_reward.0 as u8,
                card_index: 0,
                card: pick.clone(),
            });
            let counter_after = s.relics.iter().find(|r| r.id == egg_id).unwrap().counter;
            if act == 1 {
                assert_eq!(counter_after, 2, "Egg MUST spend a charge on Act 1 Elite");
            } else {
                assert_eq!(counter_after, 3, "Egg must NOT spend a charge on Act {act} Elite");
            }
        }
    }

    // 2. BGSsserpentHead (`BGSsserpentHead.java:25-31`): +2 gold on Event room in Acts 1, 2, 3;
    //    0 gold in Act 4 (`!(dungeon instanceof BGTheEnding)`).
    for (act, expected_gain) in [(1u8, 2u16), (2, 2), (3, 2), (4, 0)] {
        let mut s = GameState::new_ironclad_game_with_final_act(61, 3).unwrap();
        reach_map(&mut s);
        s.act = act;
        s.gold = 5;
        s.relics.push(make_relic("BGSsserpentHead", -1));
        let map = ActMap::new(vec![MapNode {
            x: 3,
            y: 0,
            kind: MapNodeKind::Event,
            edges: vec![],
            encounter: Some("BGBigFish".to_string()),
            seed: 42,
        }]);
        s.map = Some(map.clone());
        s.set_screen(Screen::new_map(&map, 0));
        s.apply(&Action::TravelTo {
            kind: MapNodeKind::Event,
            choice_index: 0,
            label: "Event (3,0)".to_string(),
        });
        assert_eq!(s.gold, 5 + expected_gain, "Ssserpent Head gold in act {act}");
    }
}

#[test]
fn act3_boss_rewards_without_and_with_white_beast_statue() {
    // Act 3 boss without White Beast Statue (`BGDeca.java:102-104`, `MonsterGroupRewardsList.java:99-101`,
    // `AbstractBGDungeon.java:327-330`): no gold, no cards, no boss relic, no reward screen -> Victory.
    // BGGolden Idol still grants +1 gold via onVictory (`BGGoldenIdol.java:25-31`).
    let mut s_no_wb = setup_boss_relic_at_act_end(70, 3, vec![], vec![]);
    s_no_wb.apply(&Action::SkipBossRelic); // Act 1 -> Act 2
    assert_eq!(s_no_wb.act, 2);
    enter_boss_fight(&mut s_no_wb);
    s_no_wb.apply(&Action::Skip); // finish Act 2 boss -> CombatRewards -> BossRelic
    assert!(matches!(s_no_wb.current_screen(), Screen::CombatRewards { .. }));
    s_no_wb.apply(&Action::Proceed); // close Act 2 boss CombatRewards -> BossRelic
    assert!(matches!(s_no_wb.current_screen(), Screen::BossRelic { .. }));
    s_no_wb.apply(&Action::SkipBossRelic); // Act 2 -> Act 3
    assert_eq!(s_no_wb.act, 3);

    s_no_wb.relics.push(make_relic("BGGolden Idol", -1));
    // Give a 1-card Attack deck so turn 1 always draws an Attack to kill both 1-HP bosses
    // via normal Effect::CombatOver (exercising both Act 3 boss rewards and Golden Idol).
    // Donu and Deca, because the other two bosses have a second life.
    let mut nodes = s_no_wb.map.as_ref().unwrap().nodes.to_vec();
    for node in nodes.iter_mut().filter(|n| n.kind == MapNodeKind::Boss) {
        node.encounter = Some("Donu and Deca".to_string());
    }
    s_no_wb.map = Some(ActMap::new(nodes));
    s_no_wb.deck = vec![Card {
        id: "BGImmolate".to_string(),
        name: "Immolate".to_string(),
        cost: 2,
        card_type: "ATTACK".to_string(),
        upgraded: false,
    }];
    let gold_before = s_no_wb.gold;
    enter_boss_fight(&mut s_no_wb);
    let attack_action = s_no_wb
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, .. } if card.card_type == "ATTACK"))
        .expect("1-card Attack deck must draw Immolate on turn 1");
    s_no_wb.apply(&attack_action);
    assert!(
        matches!(s_no_wb.current_screen(), Screen::GameOver { victory: true }),
        "Act 3 boss without White Beast Statue must go straight to victory, got {:?}",
        s_no_wb.current_screen()
    );
    assert_eq!(s_no_wb.gold, gold_before + 1, "Golden Idol grants +1 gold on Act 3 boss victory");

    // Act 3 boss WITH White Beast Statue (`AbstractBGDungeon.java:640-645`, `BGDeca.java:102`):
    // opens CombatRewards containing ONLY 1 potion (no gold, no cards, no BossRelic), then Victory.
    let mut s_wb = setup_boss_relic_at_act_end(71, 3, vec![], vec![]);
    s_wb.apply(&Action::SkipBossRelic); // Act 1 -> Act 2
    enter_boss_fight(&mut s_wb);
    s_wb.apply(&Action::Skip);
    s_wb.apply(&Action::Proceed);
    s_wb.apply(&Action::SkipBossRelic); // Act 2 -> Act 3
    assert_eq!(s_wb.act, 3);
    s_wb.relics.push(make_relic("BGWhite Beast Statue", -1));
    enter_boss_fight(&mut s_wb);
    s_wb.apply(&Action::Skip);

    match s_wb.current_screen() {
        Screen::CombatRewards { rewards, .. } => {
            assert_eq!(rewards.len(), 1, "Act 3 boss + White Beast Statue must drop only 1 potion");
            assert_eq!(rewards[0].reward_type, "POTION");
            assert!(rewards[0].potion.is_some());
        }
        other => panic!("expected CombatRewards with White Beast potion, got {other:?}"),
    }
    // Claiming (or skipping) the potion ends the run in Victory without a BossRelic screen.
    s_wb.apply(&Action::TakeReward { choice_index: 0 });
    assert!(
        matches!(s_wb.current_screen(), Screen::GameOver { victory: true }),
        "Claiming Act 3 boss White Beast potion must end in victory, got {:?}",
        s_wb.current_screen()
    );
}

#[test]
fn fifty_seeds_complete_all_three_acts_to_victory() {
    // Drive 50 seeded runs through Acts 1 -> 2 -> 3 with very high HP so random play
    // survives every fight, verifying act progression (1 -> 2 -> 3), full HP at each act start,
    // map reachability for every generated act, and Victory after Act 3's boss.
    for seed in 0..50u64 {
        let mut s = GameState::new_ironclad_game_with_final_act(seed, 3).unwrap();
        // Every act from the start: no quick start.
        s.forced_start_act = Some(1);
        s.max_hp = 5000;
        s.hp = 5000;
        // Add heavy attacks so random play kills bosses cleanly instead of stalling
        // into Burn/Exhaust lockouts over thousands of turns. Immolate, because 3 Darklings
        // revive until all three are down at once.
        for (id, cost) in [("BGBludgeon", 3), ("BGImmolate", 2)].repeat(3) {
            s.deck.push(Card {
                id: id.to_string(),
                name: id.to_string(),
                cost,
                card_type: "ATTACK".to_string(),
                upgraded: true,
            });
        }

        let mut rng = Rng::from_seed(seed.wrapping_add(0xDEAD_BEEF));
        let mut acts_seen = vec![1u8];
        let mut prev_act = 1u8;
        let mut checked_acts = [false; 4];

        // Check Act 1 map graph.
        assert_map_graph_valid(s.map.as_ref().unwrap(), 3, 13);
        checked_acts[1] = true;

        let mut steps = 0usize;
        let mut skipped_rows = 0;
        while steps < 50_000 {
            if matches!(s.current_screen(), Screen::GameOver { .. }) {
                break;
            }
            // Keep HP damaged (not already full) right before boss chest closes so the full-heal
            // assertion on entering Acts 2 and 3 is meaningful, while still safely high.
            if matches!(s.current_screen(), Screen::BossRelic { .. }) && s.hp == s.max_hp {
                s.hp = s.max_hp - 50;
            }

            let actions = s.available_actions();
            assert!(!actions.is_empty(), "seed {seed}: stuck on {:?}", s.current_screen());

            // Pick a random action; in combat prefer Attack plays so random play doesn't
            // exhaust its entire deck with Fiend Fire / True Grit and stall to 0 damage.
            let chosen = if s.active_combat().is_some() {
                let attacks: Vec<&Action> = actions
                    .iter()
                    .filter(|a| matches!(a, Action::PlayCard { card, .. } if card.card_type == "ATTACK" && card.id != "BGFiend Fire"))
                    .collect();
                let non_end: Vec<&Action> = actions
                    .iter()
                    .filter(|a| !matches!(a, Action::EndTurn | Action::DiscardPotion { .. }))
                    .collect();
                if !attacks.is_empty() {
                    attacks[rng.gen_range(attacks.len() as u64) as usize].clone()
                } else if !non_end.is_empty() {
                    non_end[rng.gen_range(non_end.len() as u64) as usize].clone()
                } else {
                    actions[rng.gen_range(actions.len() as u64) as usize].clone()
                }
            } else {
                // Outside combat, avoid buying BGMarkOfPain? Wait: Mark of Pain sets max_hp = 10!
                // If Mark of Pain is offered on BossRelic, skip or pick another relic so our
                // high-HP test harness doesn't drop to 10 max HP.
                let safe: Vec<&Action> = actions
                    .iter()
                    .filter(|a| {
                        if let Action::PickBossRelic { choice_index } = a {
                            if let Screen::BossRelic { relics, .. } = s.current_screen() {
                                return relics
                                    .get(*choice_index as usize)
                                    .is_none_or(|r| r.id != "BGMarkOfPain");
                            }
                        }
                        true
                    })
                    .collect();
                safe[rng.gen_range(safe.len() as u64) as usize].clone()
            };

            // BGSecretPortalRelic lets one move skip rows, whose floors are then never counted.
            let row_before = (matches!(chosen, Action::TravelTo { .. }) && s.has_relic("BGSecretPortalRelic"))
                .then(|| current_row(&s));
            s.apply(&chosen);
            steps += 1;
            if let Some(row) = row_before {
                skipped_rows += current_row(&s) - row - 1;
            }

            if s.act != prev_act {
                assert_eq!(s.act, prev_act + 1, "seed {seed}: act jumped from {prev_act} to {}", s.act);
                acts_seen.push(s.act);
                prev_act = s.act;
                assert_eq!(s.hp, s.max_hp, "seed {seed}: HP must be full at start of Act {}", s.act);
                let expected_rows = match s.act {
                    2 => 10,
                    3 => 9,
                    other => panic!("unexpected act {other}"),
                };
                assert_map_graph_valid(s.map.as_ref().unwrap(), 3, expected_rows);
                checked_acts[s.act as usize] = true;
            }
        }

        assert!(
            matches!(s.current_screen(), Screen::GameOver { victory: true }),
            "seed {seed}: expected Victory after Act 3 boss (act={}, floor={}, hp={}/{}, steps={steps}), got {:?}",
            s.act, s.floor, s.hp, s.max_hp, s.current_screen()
        );
        assert_eq!(acts_seen, vec![1, 2, 3], "seed {seed}: must visit acts 1, 2, 3 in order");
        assert!(checked_acts[1] && checked_acts[2] && checked_acts[3]);
        // Floor at victory: 13 (Act 1) + 1 (boss chest) + 10 (Act 2) + 1 (boss chest) + 9 (Act 3) = 34.
        assert_eq!(s.floor, 34 - skipped_rows, "seed {seed}: Act 3 boss victory should be floor 34");
    }
}

/// Row of the map node the player is on.
fn current_row(s: &GameState) -> u8 {
    let node = s.screen.iter().find_map(|screen| match screen {
        Screen::Map { current_node, .. } => Some(*current_node),
        _ => None,
    });
    s.map.as_ref().unwrap().nodes[node.unwrap()].y as u8
}
