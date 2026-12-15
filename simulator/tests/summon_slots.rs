use sts_simulator::effects::Effect;
use sts_simulator::monster_db::MovePattern;
use sts_simulator::{
    encoded_monster_order, encounter_db, monster_target_ptrs, monster_turn_order, Action, Card,
    GameState, Monster, MonsterState, Power, Rng, Screen, MAX_ENCODED_MONSTERS,
};

fn make_encounter_state(encounter_id: &str, seed: u64, hp: u16, deck: Vec<Card>) -> GameState {
    let json = serde_json::json!({
        "hp": hp,
        "max_hp": hp,
        "gold": 0,
        "floor": 1,
        "act": 1,
        "ascension": 0,
        "deck": deck,
        "relics": [],
        "potions": [null, null],
        "actions": [],
        "screen": {
            "type": "combat",
            "encounter": encounter_id,
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    state.move_order_decks.determinize(seed);
    let enc = encounter_db::lookup(encounter_id).expect("known encounter");
    if let Screen::Combat { monsters, rng, .. } = state.current_screen_mut() {
        *rng = Rng::from_seed(seed);
        for em in enc.monsters {
            monsters.push(Monster {
                id: em.id.to_string(),
                name: em.id.to_string(),
                hp: em.hp,
                max_hp: em.hp,
                block: 0,
                intent: "UNKNOWN".to_string(),
                damage: None,
                hits: 1,
                powers: vec![],
                state: MonsterState::Alive,
                move_index: em.move_index,
                pattern: em.pattern.unwrap_or_default(),
                lethal_response_used: false,
                cannot_lose: false,
                x: em.x,
            });
        }
    }
    state.start_combat();
    state
}

fn strike_card() -> Card {
    Card {
        id: "BGStrike_R".to_string(),
        name: "Strike".to_string(),
        cost: 1,
        card_type: "ATTACK".to_string(),
        upgraded: false,
    }
}

fn cleave_card() -> Card {
    Card {
        id: "BGCleave".to_string(),
        name: "Cleave".to_string(),
        cost: 1,
        card_type: "ATTACK".to_string(),
        upgraded: false,
    }
}

fn defend_card() -> Card {
    Card {
        id: "BGDefend_R".to_string(),
        name: "Defend".to_string(),
        cost: 1,
        card_type: "SKILL".to_string(),
        upgraded: false,
    }
}

fn run_effects(state: &mut GameState, effects: Vec<Effect>) {
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("run".to_string(), effects)],
        target_index: None,
    });
    state.apply(&Action::PickChoice {
        choice_index: 0,
        label: "run".to_string(),
    });
}

fn make_monster(id: &str, hp: u16, x: Option<i16>, state: MonsterState) -> Monster {
    Monster {
        id: id.to_string(),
        name: id.to_string(),
        hp,
        max_hp: hp,
        block: 0,
        intent: "UNKNOWN".to_string(),
        damage: None,
        hits: 1,
        powers: vec![],
        state,
        move_index: 0,
        pattern: MovePattern::default(),
        lethal_response_used: false,
        cannot_lose: false,
        x,
    }
}

/// 1. A summoned monster does NOT act in the turn it appears (MonsterGroup builds the turn
///    queue before any monster takes its turn).
/// 2. A slime summoned into an earlier slot (-240) after that slot is vacated goes BEFORE
///    a living slime in a later slot (-80) and acts before it (proven via player Vulnerable
///    consumed by the earlier-slot slime's attack rather than the later-slot slime's attack).
#[test]
fn summoned_slime_does_not_act_same_turn_and_earlier_slot_acts_first() {
    let deck = vec![defend_card(); 10];
    let mut state = make_encounter_state("BoardGame:Large Slime", 7, 100, deck);

    // BGAcidSlime_L starts at x = -480, sequence: 0=Splash, 1=Wound, 2=Summon.
    // Advance to turn 3 so Large Slime is about to use Summon.
    state.apply(&Action::EndTurn); // Turn 1: Splash (1 dmg)
    state.apply(&Action::EndTurn); // Turn 2: Wound (4 dmg + Dazed)

    let hp_before_summon_turn = state.hp;
    state.apply(&Action::EndTurn); // Turn 3: Summon slot 0 (-240)
    // Summoned BGAcidSlime_M must NOT attack on the turn it appears.
    assert_eq!(
        state.hp, hp_before_summon_turn,
        "summoned slime must not act in the turn it appears"
    );

    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 2);
        assert_eq!(monsters[0].x, Some(-480));
        assert_eq!(monsters[1].x, Some(-240));
        // -480 < -240 => storage order, so turn_order stays empty.
        assert!(turn_order.is_empty());
    } else {
        panic!("expected Combat");
    }

    // Advance 3 more turns so Large Slime summons slot 1 (-80).
    state.apply(&Action::EndTurn); // Turn 4: Splash + slime 1 acts
    state.apply(&Action::EndTurn); // Turn 5: Wound + slime 1 acts
    state.apply(&Action::EndTurn); // Turn 6: Summon slot 1 (-80)

    // Verify slot 0 (-240, idx 1) and slot 1 (-80, idx 2) exist.
    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 3);
        assert_eq!(monsters[1].x, Some(-240));
        assert_eq!(monsters[2].x, Some(-80));
        assert!(turn_order.is_empty());
    }

    // Kill slot-0 slime (idx 1) and set Large Slime (idx 0) to Summon (move 2) next.
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[1].hp = 0;
        monsters[1].state = MonsterState::Dead;
        monsters[0].move_index = 2; // Summon
        // Give slot-1 slime (idx 2) a deterministic non-attacking or small move for this turn.
        monsters[2].pattern = MovePattern::Fixed(0); // Lick (1 dmg + Weak)
        monsters[2].move_index = 0;
    }

    // End turn: Large Slime refills slot 0 (-240) at storage index 3!
    // Per SpawnMonsterAction: strict `>`, dead monsters included ->
    // existing order: [0 (-480), 1 (-240 dead), 2 (-80 alive)]
    // -240 > -480 (yes), -240 > -240 (no), -240 > -80 (no) => position = 1
    // New turn_order: [0 (-480), 3 (-240 new), 1 (-240 dead), 2 (-80 alive)].
    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 4);
        assert_eq!(monsters[3].x, Some(-240));
        assert_eq!(turn_order, &vec![0, 3, 1, 2]);
    } else {
        panic!("expected Combat");
    }

    // Now prove storage index 3 (slot -240) actually acts BEFORE storage index 2 (slot -80):
    // - Kill Large Slime (idx 0) so only idx 3 (-240) and idx 2 (-80) act.
    // - Give both Fixed(1) (Tackle, 2 base damage), and give idx 2 (-80) +3 Strength (5 damage).
    // - Give player BGVulnerable (1 stack): doubles the FIRST incoming attack only, then ticks down.
    //   - If idx 3 (-240) acts first: 2*2 + 5 = 9 damage -> HP 41.
    //   - If idx 2 (-80) acted first (storage order): 5*2 + 2 = 12 damage -> HP 38.
    state.hp = 50;
    if let Screen::Combat {
        monsters,
        player_block,
        player_powers,
        ..
    } = state.current_screen_mut()
    {
        monsters[0].hp = 0;
        monsters[0].state = MonsterState::Dead;
        monsters[3].pattern = MovePattern::Fixed(1); // Tackle (2 dmg)
        monsters[3].move_index = 1;
        monsters[3].powers.clear();
        monsters[2].pattern = MovePattern::Fixed(1); // Tackle (2 + 3 Str = 5 dmg)
        monsters[2].move_index = 1;
        monsters[2].powers = vec![Power {
            id: "Strength".to_string(),
            amount: 3,
        }];
        *player_block = 0;
        player_powers.clear();
        player_powers.push(Power {
            id: "BGVulnerable".to_string(),
            amount: 1,
        });
    }

    state.apply(&Action::EndTurn);
    assert_eq!(
        state.hp, 41,
        "slime at earlier slot -240 (2*2=4) must act before slime at -80 (5), dealing 9 total instead of 12"
    );
}

/// Five medium slimes can be alive simultaneously when a medium slime stands outside
/// `BGAcidSlime_L`'s four slot coordinates (e.g. Slime Boss's medium slime at -132):
/// the slime at -132 does not occupy any of `[-240, -80, 90, 280]`, so all four slots fill.
#[test]
fn five_medium_slimes_alive_with_non_slot_slime_at_minus_132() {
    let deck = vec![defend_card(); 10];
    let mut state = make_encounter_state("BoardGame:Large Slime", 11, 100, deck);

    // Place a medium slime at Slime Boss's coordinate x = -132 (not in [-240, -80, 90, 280]).
    run_effects(
        &mut state,
        vec![Effect::SpawnMonster {
            id: "BGAcidSlime_M",
            hp: 5,
            x: Some(-132),
        }],
    );

    // Trigger BGAcidSlime_L's SummonIntoFreeSlots 5 times (only 4 should succeed, filling all 4 slots).
    for _ in 0..5 {
        run_effects(
            &mut state,
            vec![Effect::SummonIntoFreeSlots {
                id: "BGAcidSlime_M",
                hp: 5,
                slots: &[-240, -80, 90, 280],
                max: 1,
            }],
        );
    }

    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        let alive_medium: Vec<Option<i16>> = monsters
            .iter()
            .filter(|m| m.id == "BGAcidSlime_M" && m.state == MonsterState::Alive)
            .map(|m| m.x)
            .collect();
        assert_eq!(alive_medium.len(), 5, "all 4 slots + the slime at -132 = 5 living medium slimes");
        assert_eq!(
            alive_medium,
            vec![Some(-132), Some(-240), Some(-80), Some(90), Some(280)]
        );
        // Turn order must be sorted left-to-right by x:
        // idx 0 (-480), idx 2 (-240), idx 1 (-132), idx 3 (-80), idx 4 (90), idx 5 (280).
        assert_eq!(turn_order, &vec![0, 2, 1, 3, 4, 5]);
    } else {
        panic!("expected Combat");
    }
}

/// Verify Slime Boss splits into the exact mod coordinates (-385, -132, 120) and turn order,
/// and that `BGAcidSlime_L_Split` matches `BGAcidSlime_L.java:71-76` + `BGExordium.java:111-121`
/// (hard = true draws from `getSummonLargeSlime()`, which has no Summon move).
#[test]
fn slime_boss_split_coordinates_and_turn_order() {
    let deck = vec![strike_card(); 10];
    let mut state = make_encounter_state("BoardGame:SlimeBoss", 5, 50, deck);

    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        assert_eq!(monsters[0].x, Some(0));
        monsters[0].hp = 1;
    }

    // Play a Strike to trigger Slime Boss's HalfDead lethal response (sets Split).
    let play_strike = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R"))
        .expect("Strike playable");
    state.apply(&play_strike);

    // End turn so Slime Boss executes Split.
    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 4);
        assert_eq!(monsters[0].state, MonsterState::Dead);
        assert_eq!(monsters[0].x, Some(0));
        assert_eq!(monsters[1].id, "BGAcidSlime_L_Split");
        assert_eq!(monsters[1].x, Some(-385));
        assert_eq!(monsters[2].id, "BGAcidSlime_M");
        assert_eq!(monsters[2].x, Some(-132));
        assert_eq!(monsters[3].id, "BGSpikeSlime_M");
        assert_eq!(monsters[3].x, Some(120));
        // Order by x: -385 (1), -132 (2), 0 (0, dead boss), 120 (3).
        assert_eq!(turn_order, &vec![1, 2, 0, 3]);
        assert!(matches!(monsters[1].pattern, MovePattern::DieRoll3(_)));
    } else {
        panic!("expected Combat");
    }
}

/// `turn_order` and `Monster.x` survive a JSON round trip, and `turn_order` is omitted
/// from JSON whenever it equals storage order.
#[test]
fn turn_order_and_x_json_round_trip() {
    let deck = vec![defend_card(); 10];
    let mut state = make_encounter_state("BoardGame:Large Slime", 13, 50, deck);

    // Initially storage order -> `turn_order` must be omitted from JSON.
    let initial_json = serde_json::to_string(&state).unwrap();
    let initial_val: serde_json::Value = serde_json::from_str(&initial_json).unwrap();
    assert!(
        initial_val["screen"].get("turn_order").is_none(),
        "storage-order turn_order should be omitted from JSON"
    );
    assert_eq!(initial_val["screen"]["monsters"][0]["x"], -480);

    // Spawn a monster at x = -600 (in front of Large Slime at -480) to make turn_order non-default.
    run_effects(
        &mut state,
        vec![Effect::SpawnMonster {
            id: "BGAcidSlime_M",
            hp: 5,
            x: Some(-600),
        }],
    );

    let json = serde_json::to_string(&state).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(val["screen"]["turn_order"], serde_json::json!([1, 0]));
    assert_eq!(val["screen"]["monsters"][1]["x"], -600);

    let restored = GameState::from_json(&json).unwrap();
    if let Screen::Combat { monsters, turn_order, .. } = restored.current_screen() {
        assert_eq!(turn_order, &vec![1, 0]);
        assert_eq!(monsters[0].x, Some(-480));
        assert_eq!(monsters[1].x, Some(-600));
        assert_eq!(monster_turn_order(monsters, turn_order), vec![1, 0]);
    } else {
        panic!("expected Combat");
    }
}

/// Network encoding positions (ranks in encoded turn order) and action target pointers
/// agree after a summon in front, including with dead monsters earlier in the list,
/// and targeting a monster past `MAX_ENCODED_MONSTERS` (8) yields pointer 0 without panicking.
#[test]
fn network_encoding_and_target_pointers_agree_with_turn_order_and_cap() {
    // Storage layout:
    //   0: Dead   at x = -240 (dead monster earlier in storage)
    //   1: Alive  at x = -480 (Large Slime)
    //   2: Alive  at x = -80  (Medium Slime)
    //   3: Dead   at x = -300 (dead monster earlier in turn order)
    //   4: Alive  at x = -240 (summoned in front of idx 2 and dead idx 0)
    //   5: HalfDead at x = 0  (Slime Boss waiting to split)
    // Turn order by x: [1 (-480), 3 (-300 dead), 4 (-240 alive), 0 (-240 dead), 2 (-80 alive), 5 (0 half_dead)]
    let monsters = vec![
        make_monster("BGAcidSlime_M", 0, Some(-240), MonsterState::Dead),
        make_monster("BGAcidSlime_L", 8, Some(-480), MonsterState::Alive),
        make_monster("BGAcidSlime_M", 5, Some(-80), MonsterState::Alive),
        make_monster("BGAcidSlime_M", 0, Some(-300), MonsterState::Dead),
        make_monster("BGAcidSlime_M", 5, Some(-240), MonsterState::Alive),
        make_monster("BGSlimeBoss", 0, Some(0), MonsterState::HalfDead),
    ];
    let turn_order = vec![1, 3, 4, 0, 2, 5];

    let encoded = encoded_monster_order(&monsters, &turn_order);
    // Only Alive + HalfDead monsters, in turn order, with rank 0..4:
    assert_eq!(encoded, vec![(1, 0), (4, 1), (2, 2), (5, 3)]);

    let ptrs = monster_target_ptrs(&monsters, &turn_order);
    assert_eq!(ptrs.len(), monsters.len());
    // Dead monsters get 0; encoded monsters get 1 + rank:
    assert_eq!(ptrs[0], 0);
    assert_eq!(ptrs[1], 1); // rank 0
    assert_eq!(ptrs[2], 3); // rank 2
    assert_eq!(ptrs[3], 0);
    assert_eq!(ptrs[4], 2); // rank 1 (summoned in front of idx 2)
    assert_eq!(ptrs[5], 4); // rank 3 (HalfDead)

    // Verify cap at MAX_ENCODED_MONSTERS (8) with >8 living monsters (e.g. 10 alive,
    // with index 9 summoned in front of everyone): no panic, 9th and 10th get target_ptr = 0.
    assert_eq!(MAX_ENCODED_MONSTERS, 8);
    let mut many: Vec<Monster> = (0..10)
        .map(|i| make_monster("BGAcidSlime_M", 5, Some(i * 50), MonsterState::Alive))
        .collect();
    // Put storage index 9 first in turn order (at x = -100).
    many[9].x = Some(-100);
    let many_order = vec![9, 0, 1, 2, 3, 4, 5, 6, 7, 8];

    let encoded_many = encoded_monster_order(&many, &many_order);
    assert_eq!(encoded_many.len(), MAX_ENCODED_MONSTERS);
    assert_eq!(encoded_many[0], (9, 0));
    assert_eq!(encoded_many[7], (6, 7));

    let ptrs_many = monster_target_ptrs(&many, &many_order);
    assert_eq!(ptrs_many.len(), 10);
    assert_eq!(ptrs_many[9], 1); // first in turn order -> rank 0 -> ptr 1
    assert_eq!(ptrs_many[6], 8); // 8th in turn order -> rank 7 -> ptr 8
    assert_eq!(ptrs_many[7], 0); // 9th in turn order -> past cap -> ptr 0
    assert_eq!(ptrs_many[8], 0); // 10th in turn order -> past cap -> ptr 0
}

/// Live-game states from CommunicationMod omit `x` (`None`). Summoning into such a state
/// must not panic and appends the summon cleanly without corrupting existing monsters.
#[test]
fn live_game_state_without_x_does_not_panic_on_summon() {
    let json = serde_json::json!({
        "hp": 30,
        "max_hp": 30,
        "gold": 0,
        "floor": 3,
        "act": 1,
        "ascension": 0,
        "deck": [{"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false}],
        "relics": [],
        "potions": [null, null],
        "actions": [],
        "screen": {
            "type": "combat",
            "encounter": "BoardGame:Large Slime",
            "monsters": [
                {"id": "BGAcidSlime_L", "name": "Acid Slime (L)", "hp": 8, "max_hp": 8, "intent": "UNKNOWN", "damage": null, "move_index": 2},
                {"id": "BGAcidSlime_M", "name": "Acid Slime (M)", "hp": 5, "max_hp": 5, "intent": "ATTACK", "damage": 1, "move_index": 0}
            ],
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 3,
            "die_roll": 2,
            "die_locked": true
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].x, None);
        assert_eq!(monsters[1].x, None);
    }

    // End turn: Large Slime executes SummonIntoFreeSlots without panicking.
    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 3);
        assert_eq!(monsters[2].x, Some(-240));
        // Unknown-x monsters are treated as strictly before positioned summons -> storage order [0, 1, 2].
        assert!(turn_order.is_empty());
        assert_eq!(monster_turn_order(monsters, turn_order), vec![0, 1, 2]);
    } else {
        panic!("expected Combat");
    }
}

/// More than 8 monsters (including dead ones) with Vulnerable at storage index >= 8
/// must not overflow or panic in `Effect::TickDownAttackPowers` (replaces old `u8` bitmask).
#[test]
fn more_than_eight_monsters_tick_down_vulnerable_without_overflow() {
    let deck = vec![cleave_card(); 5];
    let mut state = make_encounter_state("BoardGame:Large Slime", 19, 50, deck);

    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        // Add 9 more monsters (indices 1..=9): 8 dead + index 9 alive with 2 Vulnerable.
        for i in 1..=8 {
            monsters.push(make_monster(
                "BGAcidSlime_M",
                0,
                Some(-240 + (i as i16) * 20),
                MonsterState::Dead,
            ));
        }
        let mut m9 = make_monster("BGAcidSlime_M", 10, Some(280), MonsterState::Alive);
        m9.powers.push(Power {
            id: "BGVulnerable".to_string(),
            amount: 2,
        });
        monsters.push(m9);
        assert_eq!(monsters.len(), 10);
    }

    let play_cleave = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGCleave"))
        .expect("Cleave playable");
    state.apply(&play_cleave);

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let vuln = monsters[9]
            .powers
            .iter()
            .find(|p| p.id == "BGVulnerable")
            .map(|p| p.amount)
            .unwrap_or(0);
        assert_eq!(vuln, 1, "monster at index 9 must have BGVulnerable ticked down from 2 to 1");
    } else {
        panic!("expected Combat");
    }
}

/// End-to-end check: after a summon in front of a living slime (with a dead slime earlier
/// in storage), `available_actions()` lists targeted attacks in turn order while keeping
/// valid storage indices, `encoded_monster_order` and `monster_target_ptrs` agree with
/// those action targets, and playing a targeted Strike hits the exact intended monster.
#[test]
fn actions_and_network_targets_agree_end_to_end_after_summon_in_front() {
    let deck = vec![strike_card(); 10];
    let mut state = make_encounter_state("BoardGame:Large Slime", 23, 50, deck);

    // Spawn slot 0 (-240, idx 1) and slot 1 (-80, idx 2), kill idx 1, then refill slot 0 (-240, idx 3).
    run_effects(
        &mut state,
        vec![
            Effect::SummonIntoFreeSlots {
                id: "BGAcidSlime_M",
                hp: 5,
                slots: &[-240, -80, 90, 280],
                max: 2,
            },
        ],
    );
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[1].hp = 0;
        monsters[1].state = MonsterState::Dead;
        // Distinct HPs so we can confirm which slime took damage.
        monsters[2].hp = 5;
    }
    run_effects(
        &mut state,
        vec![Effect::SummonIntoFreeSlots {
            id: "BGAcidSlime_M",
            hp: 5,
            slots: &[-240, -80, 90, 280],
            max: 1,
        }],
    );

    let (encoded, ptrs) = match state.current_screen() {
        Screen::Combat { monsters, turn_order, .. } => {
            assert_eq!(turn_order, &vec![0, 3, 1, 2]);
            (
                encoded_monster_order(monsters, turn_order),
                monster_target_ptrs(monsters, turn_order),
            )
        }
        _ => panic!("expected Combat"),
    };
    assert_eq!(encoded, vec![(0, 0), (3, 1), (2, 2)]);
    assert_eq!(ptrs, vec![1, 0, 3, 2]);

    // Targeted Strike actions appear in turn order: storage indices 0, 3, 2.
    let strike_targets: Vec<u8> = state
        .available_actions()
        .into_iter()
        .filter_map(|a| match a {
            Action::PlayCard { card, target_index: Some(ti), .. } if card.id == "BGStrike_R" => Some(ti),
            _ => None,
        })
        .collect();
    assert_eq!(strike_targets, vec![0, 3, 2]);

    // Each action's target_ptr equals 1 + its rank in encoded turn order: 1, 2, 3.
    let action_ptrs: Vec<u32> = strike_targets.iter().map(|&ti| ptrs[ti as usize]).collect();
    assert_eq!(action_ptrs, vec![1, 2, 3]);

    // Play the Strike targeting storage index 3 (the newly summoned slime at -240):
    // it must damage monsters[3], leaving monsters[2] (at -80) untouched.
    let hit_front_slime = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, target_index: Some(3), .. } if card.id == "BGStrike_R"))
        .expect("Strike targeting idx 3");
    state.apply(&hit_front_slime);

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[3].hp, 4, "Strike targeting storage index 3 must hit the -240 slime");
        assert_eq!(monsters[2].hp, 5, "the -80 slime at storage index 2 must be untouched");
    } else {
        panic!("expected Combat");
    }
}
