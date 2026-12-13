use sts_simulator::{Action, Card, GameState, HandCard, Monster, MonsterState, Potion, Power, Screen, TargetReason};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card {
        id: id.to_string(),
        name: id.to_string(),
        cost,
        card_type: card_type.to_string(),
        upgraded: false,
    }
}

fn make_hand_card(id: &str, cost: i8, card_type: &str) -> HandCard {
    HandCard {
        card: make_card(id, cost, card_type),
        cost_override: None,
    }
}

fn make_monster(id: &str, name: &str, hp: u16, block: u16, powers: Vec<Power>) -> Monster {
    Monster {
        id: id.to_string(),
        name: name.to_string(),
        hp,
        max_hp: hp,
        block,
        intent: "ATTACK".to_string(),
        damage: Some(1),
        hits: 1,
        powers,
        state: MonsterState::Alive,
        move_index: 0,
        pattern: Default::default(),
    }
}

fn play_action(id: &str, cost: i8, card_type: &str, hand_index: u8, target: Option<u8>) -> Action {
    Action::PlayCard {
        card: make_card(id, cost, card_type),
        hand_index,
        target_index: target,
        target_name: target.map(|_| "Target".to_string()),
    }
}

fn combat_state_with_monsters(
    hand: Vec<HandCard>,
    monsters: Vec<Monster>,
    energy: u8,
    block: u16,
    player_powers: Vec<Power>,
) -> GameState {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": block,
            "player_energy": energy,
            "player_powers": player_powers,
            "die_roll": 1,
            "turn": 1
        }
    });
    GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap()
}

fn combat_state_with_potions(
    hand: Vec<HandCard>,
    monsters: Vec<Monster>,
    energy: u8,
    block: u16,
    player_powers: Vec<Power>,
    potions: Vec<Option<Potion>>,
) -> GameState {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": potions,
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": block,
            "player_energy": energy,
            "player_powers": player_powers,
            "die_roll": 1,
            "turn": 1
        }
    });
    GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap()
}

fn make_potion(id: &str) -> Potion {
    Potion { id: id.to_string(), name: id.to_string() }
}

fn use_potion(slot: u8, id: &str) -> Action {
    Action::UsePotion { slot, label: id.to_string() }
}

// ── Damage ──

#[test]
fn strike_deals_damage() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_energy, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7); // 8 - 1 = 7
        assert_eq!(*player_energy, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn damage_blocked_by_monster_block() {
    let hand = vec![make_hand_card("BGBludgeon", 3, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 3, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGBludgeon", 3, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // Bludgeon deals 7, monster has 3 block: 7 - 3 = 4 damage to HP
        assert_eq!(monsters[0].block, 0);
        assert_eq!(monsters[0].hp, 4); // 8 - 4 = 4
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn damage_kills_last_monster_transitions_to_rewards() {
    let hand = vec![make_hand_card("BGBludgeon", 3, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 5, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGBludgeon", 3, "ATTACK", 0, Some(0)));

    // Killing the last monster without a map transitions to GameOver (victory)
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }),
        "Expected GameOver(victory), got {:?}", state.current_screen());
}

#[test]
fn damage_kills_one_of_two_monsters_stays_in_combat() {
    let hand = vec![make_hand_card("BGBludgeon", 3, "ATTACK")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 5, 0, vec![]),
        make_monster("BGGreenLouse", "Louse", 5, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGBludgeon", 3, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert!(monsters[0].state == MonsterState::Dead);
        assert!(monsters[1].state == MonsterState::Alive);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn twin_strike_hits_twice() {
    let hand = vec![make_hand_card("BGTwin Strike", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGTwin Strike", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 1 - 1 = 6
    } else {
        panic!("Expected Combat screen");
    }
}

// ── DamageAll ──

#[test]
fn cleave_damages_all_enemies() {
    let hand = vec![make_hand_card("BGCleave", 1, "ATTACK")];
    let monsters = vec![
        make_monster("BGGreenLouse", "Louse A", 5, 0, vec![]),
        make_monster("BGRedLouse", "Louse B", 5, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGCleave", 1, "ATTACK", 0, None));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 3); // 5 - 2
        assert_eq!(monsters[1].hp, 3); // 5 - 2
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn damage_all_skips_dead_monsters() {
    let hand = vec![make_hand_card("BGCleave", 1, "ATTACK")];
    let mut dead = make_monster("BGRedLouse", "Dead Louse", 0, 0, vec![]);
    dead.state = MonsterState::Dead;
    let monsters = vec![
        make_monster("BGGreenLouse", "Louse A", 5, 0, vec![]),
        dead,
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGCleave", 1, "ATTACK", 0, None));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 3);
        assert_eq!(monsters[1].hp, 0); // stayed dead
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Block ──

#[test]
fn defend_gains_block() {
    let hand = vec![make_hand_card("BGDefend_R", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn block_stacks() {
    let hand = vec![
        make_hand_card("BGDefend_R", 1, "SKILL"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 2, vec![]);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 3); // 2 existing + 1
    } else {
        panic!("Expected Combat screen");
    }
}

// ── ApplyPower ──

#[test]
fn bash_applies_vulnerable() {
    let hand = vec![make_hand_card("BGBash", 2, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGBash", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 2
        assert_eq!(monsters[0].powers.len(), 1);
        assert_eq!(monsters[0].powers[0].id, "BGVulnerable");
        assert_eq!(monsters[0].powers[0].amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn shockwave_applies_to_all_enemies() {
    let hand = vec![make_hand_card("BGShockwave", 2, "SKILL")];
    let monsters = vec![
        make_monster("BGGreenLouse", "Louse A", 5, 0, vec![]),
        make_monster("BGRedLouse", "Louse B", 5, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGShockwave", 2, "SKILL", 0, None));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        for m in monsters.iter() {
            let weak = m.powers.iter().find(|p| p.id == "BGWeakened").unwrap();
            let vuln = m.powers.iter().find(|p| p.id == "BGVulnerable").unwrap();
            assert_eq!(weak.amount, 1);
            assert_eq!(vuln.amount, 1);
        }
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn inflame_applies_strength_to_player() {
    let hand = vec![make_hand_card("BGInflame", 2, "POWER")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGInflame", 2, "POWER", 0, None));

    if let Screen::Combat { player_powers, discard_pile, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(player_powers.len(), 1);
        assert_eq!(player_powers[0].id, "Strength");
        assert_eq!(player_powers[0].amount, 1);
        // Power card consumed — not in discard or exhaust
        assert!(discard_pile.is_empty());
        assert!(exhaust_pile.is_empty());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn power_stacks() {
    let hand = vec![
        make_hand_card("BGInflame", 2, "POWER"),
        make_hand_card("BGInflame", 2, "POWER"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 6, 0, vec![]);

    state.apply(&play_action("BGInflame", 2, "POWER", 0, None));
    state.apply(&play_action("BGInflame", 2, "POWER", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert_eq!(player_powers.len(), 1);
        assert_eq!(player_powers[0].id, "Strength");
        assert_eq!(player_powers[0].amount, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Draw ──

#[test]
fn pommel_strike_deals_damage_and_draws() {
    let hand = vec![make_hand_card("BGPommel Strike", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [make_card("BGDefend_R", 1, "SKILL")],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGPommel Strike", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, hand, draw_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 2
        assert_eq!(hand.len(), 1); // drew 1
        assert_eq!(hand[0].card.id, "BGDefend_R");
        assert!(draw_pile.is_empty());
    } else {
        panic!("Expected Combat screen");
    }
}

// ── GainEnergy + LoseHP ──

#[test]
fn offering_loses_hp_gains_energy_draws() {
    let hand = vec![make_hand_card("BGOffering", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL")
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGOffering", 0, "SKILL", 0, None));

    assert_eq!(state.hp, 9); // lost 1 HP

    if let Screen::Combat { hand, player_energy, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(*player_energy, 5); // 3 + 2
        assert_eq!(hand.len(), 3); // drew 3
        assert_eq!(exhaust_pile.len(), 1); // Offering exhausted
        assert_eq!(exhaust_pile[0].id, "BGOffering");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Composite: Uppercut ──

#[test]
fn uppercut_damages_and_debuffs() {
    let hand = vec![make_hand_card("BGUppercut", 2, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGUppercut", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 5); // 8 - 3
        let weak = monsters[0].powers.iter().find(|p| p.id == "BGWeakened").unwrap();
        let vuln = monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").unwrap();
        assert_eq!(weak.amount, 1);
        assert_eq!(vuln.amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── AddCardToPile ──

#[test]
fn wild_strike_adds_dazed_to_draw() {
    let hand = vec![make_hand_card("BGWild Strike", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGWild Strike", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, draw_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 5); // 8 - 3
        assert_eq!(draw_pile.len(), 1);
        assert_eq!(draw_pile[0].id, "Dazed");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn power_through_blocks_and_adds_dazed() {
    let hand = vec![make_hand_card("BGPower Through", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGPower Through", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, draw_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 3);
        assert_eq!(draw_pile.len(), 1);
        assert_eq!(draw_pile[0].id, "Dazed");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn immolate_damages_all_and_adds_two_dazed() {
    let hand = vec![make_hand_card("BGImmolate", 2, "ATTACK")];
    let monsters = vec![
        make_monster("BGGreenLouse", "Louse A", 5, 0, vec![]),
        make_monster("BGRedLouse", "Louse B", 5, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGImmolate", 2, "ATTACK", 0, None));

    if let Screen::Combat { monsters, draw_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 0); // 5 - 5, dead
        assert_eq!(monsters[1].hp, 0); // 5 - 5, dead
        assert_eq!(draw_pile.len(), 2);
        assert!(draw_pile.iter().all(|c| c.id == "Dazed"));
    } else {
        // Both monsters dead, no map — transitions to GameOver
        assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }));
    }
}

// ── PlayCondition ──

#[test]
fn clash_not_in_actions_with_non_attack_in_hand() {
    let hand = vec![
        make_hand_card("BGClash", 0, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    let actions = state.available_actions();
    let has_clash = actions.iter().any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGClash"));
    assert!(!has_clash, "Clash should not be playable with a non-attack in hand");
}

#[test]
fn clash_in_actions_when_hand_all_attacks() {
    let hand = vec![
        make_hand_card("BGClash", 0, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    let actions = state.available_actions();
    let has_clash = actions.iter().any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGClash"));
    assert!(has_clash, "Clash should be playable with only attacks in hand");
}

#[test]
fn clash_becomes_playable_after_playing_non_attack() {
    let hand = vec![
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGClash", 0, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    // With Defend in hand, Clash should not be playable
    let actions = state.available_actions();
    assert!(!actions.iter().any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGClash")));

    // Play Defend — now only attacks remain
    state.apply(&play_action("BGDefend_R", 1, "SKILL", 2, None));

    let actions = state.available_actions();
    assert!(actions.iter().any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGClash")),
        "Clash should be playable after removing non-attack from hand");
}

#[test]
fn clash_deals_damage() {
    let hand = vec![
        make_hand_card("BGClash", 0, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGClash", 0, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_energy, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 5); // 8 - 3
        assert_eq!(*player_energy, 3); // cost 0
    } else {
        panic!("Expected Combat screen");
    }
}

// ── DamageBasedOn ──

#[test]
fn body_slam_deals_damage_equal_to_block() {
    let hand = vec![make_hand_card("BGBody Slam", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 4, vec![]);

    state.apply(&play_action("BGBody Slam", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 4); // 8 - 4 block = 4
        assert_eq!(*player_block, 4); // block not consumed
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn body_slam_zero_block_deals_no_damage() {
    let hand = vec![make_hand_card("BGBody Slam", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGBody Slam", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 8); // no damage
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn rampage_deals_damage_equal_to_exhaust_pile_size() {
    let hand = vec![make_hand_card("BGRampage", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGRampage", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 17); // 20 - 3 (exhaust pile had 3 cards)
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn rampage_empty_exhaust_deals_no_damage() {
    let hand = vec![make_hand_card("BGRampage", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGRampage", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 8); // no damage
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn rampage_upgraded_exhausts_then_deals_damage() {
    let upgraded_rampage = HandCard {
        card: Card {
            id: "BGRampage".to_string(),
            name: "BGRampage".to_string(),
            cost: 1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![
        upgraded_rampage.clone(),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::PlayCard {
        card: upgraded_rampage.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });

    // Should pause for hand select (exhaust a card)
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }));

    state.apply(&Action::PickHandCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });

    // Exhaust pile: 2 original + 1 exhausted = 3, so damage = 3
    if let Screen::Combat { monsters, exhaust_pile, hand, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 3);
        assert_eq!(monsters[0].hp, 17); // 20 - 3
        assert_eq!(hand.len(), 1); // Defend remains
        assert_eq!(hand[0].card.id, "BGDefend_R");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Rebound ──

#[test]
fn anger_deals_damage_and_rebounds_to_draw() {
    let hand = vec![make_hand_card("BGAnger", 0, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGAnger", 0, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, draw_pile, discard_pile, player_energy, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7); // 8 - 1
        assert_eq!(*player_energy, 3); // cost 0
        assert!(discard_pile.is_empty(), "Anger should not go to discard");
        assert_eq!(draw_pile.len(), 1);
        assert_eq!(draw_pile[0].id, "BGAnger");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn anger_rebound_goes_on_top_of_draw() {
    let hand = vec![make_hand_card("BGAnger", 0, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGAnger", 0, "ATTACK", 0, Some(0)));

    if let Screen::Combat { draw_pile, .. } = state.current_screen() {
        assert_eq!(draw_pile.len(), 3); // 2 existing + 1 rebounded
        // Anger should be on top (last element = top of draw pile)
        assert_eq!(draw_pile.last().unwrap().id, "BGAnger");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── DoubleBlock / DoubleStrength ──

#[test]
fn entrench_doubles_block() {
    let hand = vec![make_hand_card("BGEntrench", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 5, vec![]);

    state.apply(&play_action("BGEntrench", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 10); // 5 * 2
        assert_eq!(exhaust_pile.len(), 1); // exhausts
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn entrench_zero_block_stays_zero() {
    let hand = vec![make_hand_card("BGEntrench", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGEntrench", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn limit_break_doubles_strength() {
    let hand = vec![make_hand_card("BGLimit Break", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "Strength", "amount": 3}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGLimit Break", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, exhaust_pile, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 6); // 3 * 2
        assert_eq!(exhaust_pile.len(), 1); // exhausts
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn limit_break_no_strength_does_nothing() {
    let hand = vec![make_hand_card("BGLimit Break", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGLimit Break", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().find(|p| p.id == "Strength").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn limit_break_capped_at_max_strength() {
    let hand = vec![make_hand_card("BGLimit Break", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "Strength", "amount": 5}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGLimit Break", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 8); // 5 * 2 = 10, capped at 8
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn strength_cap_via_apply_power() {
    // Stack Inflame (Strength +1) past the cap
    let hand = vec![
        make_hand_card("BGInflame", 2, "POWER"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "Strength", "amount": 8}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGInflame", 2, "POWER", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 8); // still capped
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn warcry_draws_then_puts_on_top() {
    let hand = vec![make_hand_card("BGWarcry", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGBash", 2, "ATTACK"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGWarcry", 0, "SKILL", 0, None));

    // Drew 2 cards, now should be on HandSelect to put 1 on top of draw
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }),
        "Expected HandSelect, got {:?}", state.current_screen());

    // Pick the first card to put on top of draw
    state.apply(&Action::PickHandCard {
        card: make_card("BGBash", 2, "ATTACK"),
        choice_index: 0,
    });

    if let Screen::Combat { hand, draw_pile, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1); // 2 drawn - 1 put back
        assert_eq!(draw_pile.len(), 2); // 3 - 2 drawn + 1 put back
        assert_eq!(exhaust_pile.len(), 1); // Warcry exhausted
        assert_eq!(exhaust_pile[0].id, "BGWarcry");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── GainTemporaryStrength / Strength cap ──

#[test]
fn battle_trance_draws_and_applies_no_draw() {
    let hand = vec![make_hand_card("BGBattle Trance", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGBattle Trance", 0, "SKILL", 0, None));

    if let Screen::Combat { hand, player_powers, .. } = state.current_screen() {
        assert_eq!(hand.len(), 3); // drew 3
        let no_draw = player_powers.iter().find(|p| p.id == "NoDrawPower");
        assert!(no_draw.is_some(), "Should have NoDrawPower");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn double_tap_applies_power() {
    let hand = vec![make_hand_card("BGDouble Tap", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGDouble Tap", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 2); // cost 1
        let power = player_powers.iter().find(|p| p.id == "BGDoubleAttack");
        assert!(power.is_some(), "Should have BGDoubleAttack power");
        assert_eq!(power.unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn sever_soul_damages_and_exhausts_from_hand() {
    let hand = vec![
        make_hand_card("BGSever Soul", 2, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGSever Soul", 2, "ATTACK", 0, Some(0)));

    // Should pause on HandSelect to exhaust 1 card
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }),
        "Expected HandSelect, got {:?}", state.current_screen());

    state.apply(&Action::PickHandCard {
        card: make_card("BGDefend_R", 1, "SKILL"),
        choice_index: 1,
    });

    if let Screen::Combat { monsters, hand, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 17); // 20 - 3
        assert_eq!(hand.len(), 1); // Strike remains
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGDefend_R");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn sever_soul_upgraded_exhausts_up_to_two() {
    let upgraded = HandCard {
        card: Card {
            id: "BGSever Soul".to_string(),
            name: "BGSever Soul".to_string(),
            cost: 2,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![
        upgraded.clone(),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
        make_hand_card("BGBash", 2, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });

    // Should pause on HandSelect (min 1, max 2)
    if let Screen::HandSelect { min_cards, max_cards, .. } = state.current_screen() {
        assert_eq!(*min_cards, 1);
        assert_eq!(*max_cards, 2);
    } else {
        panic!("Expected HandSelect, got {:?}", state.current_screen());
    }

    // Pick first card
    state.apply(&Action::PickHandCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });
    // Pick second card
    state.apply(&Action::PickHandCard {
        card: make_card("BGDefend_R", 1, "SKILL"),
        choice_index: 0,
    });

    if let Screen::Combat { monsters, hand, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 16); // 20 - 4 (upgraded damage)
        assert_eq!(hand.len(), 1); // Bash remains
        assert_eq!(exhaust_pile.len(), 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn battle_trance_upgraded_draws_four() {
    let upgraded = HandCard {
        card: Card {
            id: "BGBattle Trance".to_string(),
            name: "BGBattle Trance".to_string(),
            cost: 0,
            card_type: "SKILL".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: None,
        target_name: None,
    });

    if let Screen::Combat { hand, draw_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 4); // drew 4
        assert_eq!(draw_pile.len(), 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn flex_gains_temporary_strength_and_exhausts() {
    let hand = vec![make_hand_card("BGFlex", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFlex", 0, "SKILL", 0, None));

    if let Screen::Combat { player_powers, exhaust_pile, player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 3); // cost 0
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 1);
        let lose = player_powers.iter().find(|p| p.id == "LoseStrength").unwrap();
        assert_eq!(lose.amount, 1);
        assert_eq!(exhaust_pile.len(), 1); // Flex exhausts
        assert_eq!(exhaust_pile[0].id, "BGFlex");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn flex_strength_wears_off_at_end_of_turn() {
    // Strength from elsewhere (2) stays; only Flex's +1 is lost.
    let hand = vec![make_hand_card("BGFlex", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let powers = vec![Power { id: "Strength".to_string(), amount: 2 }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, powers);

    state.apply(&play_action("BGFlex", 0, "SKILL", 0, None));
    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, turn, .. } = state.current_screen() {
        assert_eq!(*turn, 2, "should be the next player turn");
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 2);
        assert!(player_powers.iter().all(|p| p.id != "LoseStrength"),
            "LoseStrength should be removed once it fires");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn flex_capped_at_max_strength() {
    let hand = vec![make_hand_card("BGFlex", 0, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "Strength", "amount": 8}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGFlex", 0, "SKILL", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 8); // still capped
        assert!(player_powers.iter().find(|p| p.id == "LoseStrength").is_none(),
            "Should not have LoseStrength when at cap");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── OnExhaust ──

#[test]
fn sentinel_gains_energy_when_exhausted_by_true_grit() {
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGSentinel", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    // Play True Grit — only Sentinel left, auto-exhausts it
    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, player_energy, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 1); // True Grit block
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGSentinel");
        assert_eq!(*player_energy, 4); // 3 - 1 (True Grit cost) + 2 (Sentinel on_exhaust)
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn sentinel_upgraded_gains_more_energy_on_exhaust() {
    let upgraded_sentinel = HandCard {
        card: Card {
            id: "BGSentinel".to_string(),
            name: "BGSentinel".to_string(),
            cost: 1,
            card_type: "SKILL".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        upgraded_sentinel,
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 5); // 3 - 1 + 3 (upgraded on_exhaust)
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn sentinel_no_trigger_when_played_normally() {
    let hand = vec![make_hand_card("BGSentinel", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    // Play Sentinel normally — it goes to discard, not exhaust
    state.apply(&play_action("BGSentinel", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, player_energy, discard_pile, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 2);
        assert_eq!(*player_energy, 2); // 3 - 1, no on_exhaust bonus
        assert_eq!(discard_pile.len(), 1);
        assert!(exhaust_pile.is_empty());
    } else {
        panic!("Expected Combat screen");
    }
}

// ── ForEachInHand ──

#[test]
fn rage_blocks_per_attack_in_hand() {
    let hand = vec![
        make_hand_card("BGRage", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGRage", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, hand, .. } = state.current_screen() {
        assert_eq!(*player_block, 2); // 2 attacks in hand
        assert_eq!(hand.len(), 3); // cards not exhausted
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn rage_zero_attacks_no_block() {
    let hand = vec![
        make_hand_card("BGRage", 1, "SKILL"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGRage", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn second_wind_blocks_and_exhausts_non_attacks() {
    let hand = vec![
        make_hand_card("BGSecond Wind", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGSecond Wind", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, hand, exhaust_pile, .. } = state.current_screen() {
        // 2 non-attack cards (the 2 Defends) — Second Wind itself was already played
        assert_eq!(*player_block, 2); // 1 block per non-attack
        assert_eq!(exhaust_pile.len(), 2); // 2 Defends exhausted
        assert_eq!(hand.len(), 1); // only Strike remains
        assert_eq!(hand[0].card.id, "BGStrike_R");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn second_wind_no_non_attacks_does_nothing() {
    let hand = vec![
        make_hand_card("BGSecond Wind", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGSecond Wind", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, hand, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 0);
        assert_eq!(hand.len(), 1);
        assert_eq!(exhaust_pile.len(), 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn fiend_fire_exhausts_hand_and_damages_per_card() {
    let hand = vec![
        make_hand_card("BGFiend Fire", 2, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
        make_hand_card("BGBash", 2, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFiend Fire", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, hand, exhaust_pile, .. } = state.current_screen() {
        // 3 cards were in hand when ForEachInHand ran (Fiend Fire already played)
        assert_eq!(monsters[0].hp, 17); // 20 - 3 (1 damage per card)
        assert!(hand.is_empty()); // all exhausted
        // exhaust pile: 3 from hand + Fiend Fire itself (it has exhaust flag)
        assert_eq!(exhaust_pile.len(), 4);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn fiend_fire_empty_hand_deals_no_damage() {
    let hand = vec![
        make_hand_card("BGFiend Fire", 2, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFiend Fire", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 8); // no damage
        assert_eq!(exhaust_pile.len(), 1); // just Fiend Fire itself
    } else {
        panic!("Expected Combat screen");
    }
}

// ── SelectFromDiscardToDrawTop ──

#[test]
fn headbutt_damages_and_selects_from_discard() {
    let hand = vec![make_hand_card("BGHeadbutt", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHeadbutt", 1, "ATTACK", 0, Some(0)));

    // Should pause on DiscardSelect
    assert!(matches!(state.current_screen(), Screen::DiscardSelect { .. }),
        "Expected DiscardSelect, got {:?}", state.current_screen());

    let actions = state.available_actions();
    assert_eq!(actions.len(), 2); // two cards in discard (Headbutt not yet disposed)

    state.apply(&Action::PickDiscard {
        card: make_card("BGDefend_R", 1, "SKILL"),
        choice_index: 1,
    });

    if let Screen::Combat { monsters, draw_pile, discard_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 18); // 20 - 2
        assert_eq!(draw_pile.len(), 1);
        assert_eq!(draw_pile[0].id, "BGDefend_R");
        // Strike remains in discard + Headbutt disposed after effects
        assert_eq!(discard_pile.len(), 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn headbutt_empty_discard_skips_selection() {
    let hand = vec![make_hand_card("BGHeadbutt", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    // Empty discard — disposition happens after effects drain, so discard is
    // empty when SelectFromDiscardToDrawTop runs. Selection is skipped entirely.
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGHeadbutt", 1, "ATTACK", 0, Some(0)));

    // Nothing to select, Headbutt just goes to discard after effects
    if let Screen::Combat { draw_pile, discard_pile, .. } = state.current_screen() {
        assert!(draw_pile.is_empty());
        assert_eq!(discard_pile.len(), 1);
        assert_eq!(discard_pile[0].id, "BGHeadbutt");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── FlameBarrier ──

#[test]
fn flame_barrier_blocks_and_damages_attacking_monsters() {
    let hand = vec![make_hand_card("BGFlame Barrier", 2, "SKILL")];
    // Jaw Worm attacks (1 hit), Louse attacks (2 hits), Cultist buffs (no attack)
    let mut cultist = make_monster("BGCultist", "Cultist", 10, 0, vec![]);
    cultist.intent = "BUFF".to_string();
    cultist.damage = None;
    let mut louse = make_monster("BGGreenLouse", "Louse", 10, 0, vec![]);
    louse.hits = 2;
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![]),
        louse,
        cultist,
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFlame Barrier", 2, "SKILL", 0, None));

    if let Screen::Combat { player_block, monsters, .. } = state.current_screen() {
        assert_eq!(*player_block, 3);
        // Jaw Worm: 1 hit → 1 damage
        assert_eq!(monsters[0].hp, 9); // 10 - 1
        // Louse: 2 hits → 2 damage
        assert_eq!(monsters[1].hp, 8); // 10 - 2
        // Cultist: no attack → no damage
        assert_eq!(monsters[2].hp, 10);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn flame_barrier_skips_dead_monsters() {
    let hand = vec![make_hand_card("BGFlame Barrier", 2, "SKILL")];
    let mut dead = make_monster("BGJawWorm", "Jaw Worm", 0, 0, vec![]);
    dead.state = MonsterState::Dead;
    let monsters = vec![
        dead,
        make_monster("BGGreenLouse", "Louse", 10, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFlame Barrier", 2, "SKILL", 0, None));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 0); // dead, untouched
        assert_eq!(monsters[1].hp, 9); // 10 - 1
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn flame_barrier_no_attacking_monsters() {
    let hand = vec![make_hand_card("BGFlame Barrier", 2, "SKILL")];
    let mut cultist = make_monster("BGCultist", "Cultist", 10, 0, vec![]);
    cultist.intent = "BUFF".to_string();
    cultist.damage = None;
    let monsters = vec![cultist];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFlame Barrier", 2, "SKILL", 0, None));

    if let Screen::Combat { player_block, monsters, .. } = state.current_screen() {
        assert_eq!(*player_block, 3); // still get block
        assert_eq!(monsters[0].hp, 10); // no damage
    } else {
        panic!("Expected Combat screen");
    }
}

// ── PlayTopOfDraw ──

#[test]
fn havoc_plays_untargeted_card_from_draw() {
    let hand = vec![make_hand_card("BGHavoc", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [make_card("BGDefend_R", 1, "SKILL")],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHavoc", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, draw_pile, exhaust_pile, discard_pile, .. } = state.current_screen() {
        assert_eq!(*player_block, 1); // Defend gave 1 block
        assert!(draw_pile.is_empty());
        // Defend exhausted (Havoc forces exhaust), Havoc discarded
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGDefend_R");
        assert_eq!(discard_pile.len(), 1);
        assert_eq!(discard_pile[0].id, "BGHavoc");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn havoc_plays_targeted_card_needs_target_select() {
    let hand = vec![make_hand_card("BGHavoc", 1, "SKILL")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
        make_monster("BGGreenLouse", "Louse", 5, 0, vec![]),
    ];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [make_card("BGStrike_R", 1, "ATTACK")],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHavoc", 1, "SKILL", 0, None));

    // Should push TargetSelect for the Strike
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }),
        "Expected TargetSelect, got {:?}", state.current_screen());

    let actions = state.available_actions();
    assert_eq!(actions.len(), 2); // two live monsters

    // Pick Jaw Worm
    state.apply(&Action::PickTarget {
        reason: TargetReason::Card(make_card("BGStrike_R", 1, "ATTACK")),
        target_index: 0,
        target_name: "Jaw Worm".to_string(),
    });

    if let Screen::Combat { monsters, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7); // 8 - 1
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGStrike_R");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn havoc_empty_draw_does_nothing() {
    let hand = vec![make_hand_card("BGHavoc", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGHavoc", 1, "SKILL", 0, None));

    if let Screen::Combat { draw_pile, discard_pile, .. } = state.current_screen() {
        assert!(draw_pile.is_empty());
        assert_eq!(discard_pile.len(), 1); // just Havoc
        assert_eq!(discard_pile[0].id, "BGHavoc");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn havoc_plays_power_card_without_exhaust() {
    let hand = vec![make_hand_card("BGHavoc", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [make_card("BGInflame", 2, "POWER")],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHavoc", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, exhaust_pile, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength");
        assert!(strength.is_some()); // Inflame applied
        assert!(exhaust_pile.is_empty()); // Power not exhausted
    } else {
        panic!("Expected Combat screen");
    }
}

// ── SelectFromExhaustToHand ──

#[test]
fn exhume_selects_from_exhaust_to_hand() {
    let hand = vec![make_hand_card("BGExhume", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [
                make_card("BGOffering", 0, "SKILL"),
                make_card("BGImpervious", 2, "SKILL"),
            ],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGExhume", 1, "SKILL", 0, None));

    // Should pause on ExhaustSelect
    assert!(matches!(state.current_screen(), Screen::ExhaustSelect { .. }),
        "Expected ExhaustSelect, got {:?}", state.current_screen());

    let actions = state.available_actions();
    assert_eq!(actions.len(), 2); // two cards in exhaust pile

    state.apply(&Action::PickExhaust {
        card: make_card("BGOffering", 0, "SKILL"),
        choice_index: 0,
    });

    if let Screen::Combat { hand, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "BGOffering");
        // Impervious remains in exhaust + Exhume disposed there after
        assert_eq!(exhaust_pile.len(), 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn exhume_auto_resolves_with_one_card() {
    let hand = vec![make_hand_card("BGExhume", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [
                make_card("BGOffering", 0, "SKILL"),
            ],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGExhume", 1, "SKILL", 0, None));

    // Auto-resolves with 1 card
    if let Screen::Combat { hand, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "BGOffering");
        assert_eq!(exhaust_pile.len(), 1); // just Exhume itself
        assert_eq!(exhaust_pile[0].id, "BGExhume");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn exhume_empty_exhaust_does_nothing() {
    let hand = vec![make_hand_card("BGExhume", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGExhume", 1, "SKILL", 0, None));

    // Empty exhaust pile (Exhume hasn't been disposed yet), nothing to select
    if let Screen::Combat { hand, exhaust_pile, .. } = state.current_screen() {
        assert!(hand.is_empty());
        assert_eq!(exhaust_pile.len(), 1); // just Exhume itself
    } else {
        panic!("Expected Combat screen");
    }
}

// ── DamageSource::StrikesInHand / StrengthMultiplier ──

#[test]
fn perfected_strike_bonus_per_strike() {
    let hand = vec![
        make_hand_card("BGPerfected Strike", 2, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGTwin Strike", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGPerfected Strike", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // 2 other Strikes in hand (BGStrike_R, BGTwin Strike)
        // Damage = 3 + 1*2 = 5
        assert_eq!(monsters[0].hp, 15); // 20 - 5
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn perfected_strike_no_other_strikes() {
    let hand = vec![
        make_hand_card("BGPerfected Strike", 2, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGPerfected Strike", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 17); // 20 - 3 (base only)
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn heavy_blade_scales_with_strength() {
    let hand = vec![make_hand_card("BGHeavy Blade", 2, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "Strength", "amount": 2}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHeavy Blade", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // Damage = 3 + 3*2 = 9
        assert_eq!(monsters[0].hp, 11); // 20 - 9
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn heavy_blade_no_strength() {
    let hand = vec![make_hand_card("BGHeavy Blade", 2, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGHeavy Blade", 2, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 17); // 20 - 3 (base only)
    } else {
        panic!("Expected Combat screen");
    }
}

// ── ConditionalOnDieRoll ──

#[test]
fn spot_weakness_gains_strength_on_low_roll() {
    let hand = vec![make_hand_card("BGSpot Weakness", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 2,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGSpot Weakness", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn spot_weakness_no_strength_on_high_roll() {
    let hand = vec![make_hand_card("BGSpot Weakness", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 5,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGSpot Weakness", 1, "SKILL", 0, None));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().find(|p| p.id == "Strength").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn spot_weakness_upgraded_succeeds_on_four() {
    let upgraded = HandCard {
        card: Card {
            id: "BGSpot Weakness".to_string(),
            name: "BGSpot Weakness".to_string(),
            cost: 1,
            card_type: "SKILL".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 4,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: None,
        target_name: None,
    });

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── StrengthIfTargetDead ──

#[test]
fn feed_gains_strength_on_kill() {
    let hand = vec![make_hand_card("BGFeed", 1, "ATTACK")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 3, 0, vec![]),
        make_monster("BGGreenLouse", "Louse", 5, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFeed", 1, "ATTACK", 0, Some(0)));

    // Jaw Worm had 3 HP, Feed deals 3 → dead → gain strength
    if let Screen::Combat { monsters, player_powers, exhaust_pile, .. } = state.current_screen() {
        assert!(monsters[0].state == MonsterState::Dead);
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 1);
        assert_eq!(exhaust_pile.len(), 1); // Feed exhausts
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn feed_no_strength_for_slime_boss_waiting_to_split() {
    // In the mod, BGFeedAction skips half-dead monsters; Slime Boss is half-dead until it splits.
    let hand = vec![make_hand_card("BGFeed", 1, "ATTACK")];
    let monsters = vec![make_monster("BGSlimeBoss", "Slime Boss", 3, 0, vec![make_power("BGSplit", 1)])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFeed", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        assert_eq!(monsters[0].state, MonsterState::DeadPendingSummon);
        assert!(player_powers.iter().find(|p| p.id == "Strength").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn feed_no_strength_if_target_survives() {
    let hand = vec![make_hand_card("BGFeed", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGFeed", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        assert!(monsters[0].state == MonsterState::Alive);
        assert_eq!(monsters[0].hp, 7); // 10 - 3
        assert!(player_powers.iter().find(|p| p.id == "Strength").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn feed_upgraded_gains_two_strength_on_kill() {
    let upgraded = HandCard {
        card: Card {
            id: "BGFeed".to_string(),
            name: "BGFeed".to_string(),
            cost: 1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 2, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 2);
    } else {
        // Monster died, transitions to GameOver without a map
        assert!(matches!(state.current_screen(), Screen::GameOver { victory: true }));
    }
}

// ── XCost ──

#[test]
fn whirlwind_presents_energy_choices() {
    let hand = vec![make_hand_card("BGWhirlwind", -1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGWhirlwind", -1, "ATTACK", 0, None));

    // Should present 4 choices: Spend 0, 1, 2, 3
    assert!(matches!(state.current_screen(), Screen::XCostSelect { .. }));
    let actions = state.available_actions();
    assert_eq!(actions.len(), 4);
    assert!(matches!(&actions[0], Action::PickChoice { label, choice_index: 0 } if label == "Spend 0"));
    assert!(matches!(&actions[3], Action::PickChoice { label, choice_index: 3 } if label == "Spend 3"));
}

#[test]
fn whirlwind_spend_two_damages_all_twice() {
    let hand = vec![make_hand_card("BGWhirlwind", -1, "ATTACK")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![]),
        make_monster("BGGreenLouse", "Louse", 10, 0, vec![]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGWhirlwind", -1, "ATTACK", 0, None));
    state.apply(&Action::PickChoice { label: "Spend 2".to_string(), choice_index: 2 });

    if let Screen::Combat { monsters, player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 1); // 3 - 2
        assert_eq!(monsters[0].hp, 18); // 20 - 2 (1 damage x 2 hits)
        assert_eq!(monsters[1].hp, 8);  // 10 - 2
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn whirlwind_spend_zero_deals_no_damage() {
    let hand = vec![make_hand_card("BGWhirlwind", -1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGWhirlwind", -1, "ATTACK", 0, None));
    state.apply(&Action::PickChoice { label: "Spend 0".to_string(), choice_index: 0 });

    if let Screen::Combat { monsters, player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 3); // no energy spent
        assert_eq!(monsters[0].hp, 8); // no damage
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn whirlwind_upgraded_gets_bonus_hit() {
    let upgraded = HandCard {
        card: Card {
            id: "BGWhirlwind".to_string(),
            name: "BGWhirlwind".to_string(),
            cost: -1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 2, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    // Spend 2 energy → 2 + 1 bonus = 3 hits
    state.apply(&Action::PickChoice { label: "Spend 2".to_string(), choice_index: 2 });

    if let Screen::Combat { monsters, player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 0); // 2 - 2
        assert_eq!(monsters[0].hp, 17); // 20 - 3 (1 damage x 3 hits)
    } else {
        panic!("Expected Combat screen");
    }
}

// ── ChooseOne ──

#[test]
fn iron_wave_base_deals_damage_and_blocks() {
    let hand = vec![make_hand_card("BGIron Wave", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGIron Wave", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7); // 8 - 1
        assert_eq!(*player_block, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn iron_wave_upgraded_presents_choice() {
    let upgraded = HandCard {
        card: Card {
            id: "BGIron Wave".to_string(),
            name: "BGIron Wave".to_string(),
            cost: 1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });

    // Should pause on ChoiceSelect
    assert!(matches!(state.current_screen(), Screen::ChoiceSelect { .. }),
        "Expected ChoiceSelect, got {:?}", state.current_screen());

    let actions = state.available_actions();
    assert_eq!(actions.len(), 2);
    assert!(matches!(&actions[0], Action::PickChoice { label, choice_index: 0 } if label == "Spear"));
    assert!(matches!(&actions[1], Action::PickChoice { label, choice_index: 1 } if label == "Shield"));
}

#[test]
fn iron_wave_upgraded_spear_choice() {
    let upgraded = HandCard {
        card: Card {
            id: "BGIron Wave".to_string(),
            name: "BGIron Wave".to_string(),
            cost: 1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });
    state.apply(&Action::PickChoice { label: "Spear".to_string(), choice_index: 0 });

    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 2 (Spear)
        assert_eq!(*player_block, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn iron_wave_upgraded_shield_choice() {
    let upgraded = HandCard {
        card: Card {
            id: "BGIron Wave".to_string(),
            name: "BGIron Wave".to_string(),
            cost: 1,
            card_type: "ATTACK".to_string(),
            upgraded: true,
        },
        cost_override: None,
    };
    let hand = vec![upgraded.clone()];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: upgraded.card,
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".to_string()),
    });
    state.apply(&Action::PickChoice { label: "Shield".to_string(), choice_index: 1 });

    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7); // 8 - 1 (Shield)
        assert_eq!(*player_block, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── ExhaustFromHand (effect queue + sub-decision) ──

#[test]
fn true_grit_blocks_then_pushes_hand_select() {
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    // Should push HandSelect for exhaust choice
    if let Screen::HandSelect { cards, min_cards, max_cards, action, .. } = state.current_screen() {
        assert_eq!(*action, sts_simulator::effects::HandSelectAction::Exhaust);
        assert_eq!(*min_cards, 1);
        assert_eq!(*max_cards, 1);
        assert_eq!(cards.len(), 2); // Strike and Defend remain
    } else {
        panic!("Expected HandSelect, got {:?}", state.current_screen());
    }
}

#[test]
fn true_grit_exhaust_pick_resolves() {
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));
    state.apply(&Action::PickHandCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });

    if let Screen::Combat { hand, exhaust_pile, player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 1);
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "BGDefend_R");
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGStrike_R");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn burning_pact_exhausts_then_draws() {
    let hand = vec![
        make_hand_card("BGBurning Pact", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGBash", 2, "ATTACK"),
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGStrike_R", 1, "ATTACK"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGBurning Pact", 1, "SKILL", 0, None));
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }));

    // Exhaust Strike
    state.apply(&Action::PickHandCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });

    // Back in combat — Defend remains + drew 2 from queue continuation
    if let Screen::Combat { hand, exhaust_pile, draw_pile, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(exhaust_pile[0].id, "BGStrike_R");
        assert_eq!(hand.len(), 3); // Defend + 2 drawn
        assert_eq!(draw_pile.len(), 1); // 3 - 2 = 1
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn exhaust_auto_resolves_with_empty_hand() {
    let hand = vec![
        make_hand_card("BGBurning Pact", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGBash", 2, "ATTACK"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGBurning Pact", 1, "SKILL", 0, None));

    // Empty hand → auto-resolve, no HandSelect, drew 2 directly
    if let Screen::Combat { hand, draw_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 2);
        assert_eq!(draw_pile.len(), 0);
    } else {
        panic!("Expected Combat screen, got {:?}", state.current_screen());
    }
}

// ── calculate_damage: Strength, Vulnerable, Weakened ──

fn make_power(id: &str, amount: i32) -> Power {
    Power { id: id.to_string(), amount }
}

#[test]
fn strength_increases_player_damage() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let player_powers = vec![make_power("Strength", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // Strike base 1 + 2 Strength = 3 damage, 10 - 3 = 7
        assert_eq!(monsters[0].hp, 7);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn vulnerable_doubles_damage_and_ticks_down() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![make_power("BGVulnerable", 2)])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // Strike base 1 × 2 Vulnerable = 2 damage, 10 - 2 = 8
        assert_eq!(monsters[0].hp, 8);
        // Vulnerable ticked from 2 to 1
        assert_eq!(monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn strength_plus_vulnerable() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![make_power("BGVulnerable", 1)])];
    let player_powers = vec![make_power("Strength", 3)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // (1 base + 3 Strength) × 2 Vulnerable = 8 damage, 20 - 8 = 12
        assert_eq!(monsters[0].hp, 12);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn weakened_reduces_damage_and_ticks_down() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let player_powers = vec![make_power("BGWeakened", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // Strike base 1 - 1 Weak = 0 damage, hp unchanged
        assert_eq!(monsters[0].hp, 10);
        // Weakened ticked from 2 to 1
        assert_eq!(player_powers.iter().find(|p| p.id == "BGWeakened").unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn weakened_and_vulnerable_cancel_and_both_tick_down() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![make_power("BGVulnerable", 1)])];
    let player_powers = vec![make_power("BGWeakened", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // Weak and Vulnerable cancel, base damage only: 10 - 1 = 9
        assert_eq!(monsters[0].hp, 9);
        // Both ticked from 1 to 0 and removed
        assert!(monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").is_none());
        assert!(player_powers.iter().find(|p| p.id == "BGWeakened").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn damage_fixed_ignores_strength_and_weak_and_vulnerable() {
    // Flame Barrier queues DamageFixed based on monster intent
    let hand = vec![make_hand_card("BGFlame Barrier", 2, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![make_power("BGVulnerable", 2)])];
    let player_powers = vec![make_power("Strength", 3), make_power("BGWeakened", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGFlame Barrier", 2, "SKILL", 0, None));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // FlameBarrier does 1 DamageFixed per hit — ignores Strength, Weak, Vulnerable
        assert_eq!(monsters[0].hp, 9);
        // Vulnerable should not be ticked down
        assert_eq!(monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").unwrap().amount, 2);
        // Weakened should not be ticked down
        assert_eq!(player_powers.iter().find(|p| p.id == "BGWeakened").unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn aoe_attack_ticks_down_vulnerable_on_all_monsters() {
    // Cleave is DamageAll — should tick Vulnerable on every monster that had it
    let hand = vec![make_hand_card("BGCleave", 1, "ATTACK")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![make_power("BGVulnerable", 2)]),
        make_monster("BGGreenLouse", "Louse", 20, 0, vec![make_power("BGVulnerable", 1)]),
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGCleave", 1, "ATTACK", 0, None));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // Cleave base 2 × 2 Vulnerable = 4 damage each
        assert_eq!(monsters[0].hp, 16);
        assert_eq!(monsters[1].hp, 16);
        // Jaw Worm: 2 → 1
        assert_eq!(monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").unwrap().amount, 1);
        // Louse: 1 → 0, removed
        assert!(monsters[1].powers.iter().find(|p| p.id == "BGVulnerable").is_none());
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn havoc_attack_with_vulnerable_and_weakened() {
    let hand = vec![make_hand_card("BGHavoc", 1, "SKILL")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![make_power("BGVulnerable", 2)]),
        make_monster("BGGreenLouse", "Louse", 20, 0, vec![make_power("BGVulnerable", 1)]),
    ];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [make_card("BGStrike_R", 1, "ATTACK")],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [{"id": "BGWeakened", "amount": 2}],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&play_action("BGHavoc", 1, "SKILL", 0, None));

    // Should push TargetSelect for the Strike
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));

    // Pick Jaw Worm (index 0)
    state.apply(&Action::PickTarget {
        reason: TargetReason::Card(make_card("BGStrike_R", 1, "ATTACK")),
        target_index: 0,
        target_name: "Jaw Worm".to_string(),
    });

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // Weak + Vulnerable cancel: base damage 1, 20 - 1 = 19
        assert_eq!(monsters[0].hp, 19);
        // Jaw Worm Vulnerable ticked from 2 → 1 (targeted)
        assert_eq!(monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").unwrap().amount, 1);
        // Louse Vulnerable unchanged at 1 (not targeted)
        assert_eq!(monsters[1].powers.iter().find(|p| p.id == "BGVulnerable").unwrap().amount, 1);
        // Player Weakened ticked from 2 → 1
        assert_eq!(player_powers.iter().find(|p| p.id == "BGWeakened").unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Block cap and OnGainBlock triggers ──

#[test]
fn block_capped_at_20() {
    // BGDefend_R grants Block(1). Starting at 20, should stay at 20.
    let hand = vec![
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 20, vec![]);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 20, "Block should cap at 20");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn juggernaut_deals_damage_on_block_gain() {
    let hand = vec![
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![]),
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
    ];
    let player_powers = vec![make_power("BGJuggernaut", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }),
        "Expected TargetSelect screen for Juggernaut");

    state.apply(&Action::PickTarget {
        reason: TargetReason::Power(make_power("BGJuggernaut", 2)),
        target_index: 0,
        target_name: "Jaw Worm".to_string(),
    });

    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 1, "Should have 1 block from Defend");
        assert_eq!(monsters[0].hp, 8, "Target should take 2 damage from Juggernaut");
        assert_eq!(monsters[1].hp, 8, "Non-target should be untouched");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn juggernaut_does_not_trigger_at_block_cap() {
    let hand = vec![
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let player_powers = vec![make_power("BGJuggernaut", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 20, player_powers);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, monsters, .. } = state.current_screen() {
        assert_eq!(*player_block, 20, "Block stays at cap");
        assert_eq!(monsters[0].hp, 10, "No Juggernaut damage");
    } else {
        panic!("Expected Combat screen, not TargetSelect");
    }
}

// ── Power modifiers ──

#[test]
fn barricade_prevents_block_decay() {
    let monsters = vec![make_monster("TestMonster", "Test", 10, 0, vec![])];
    let player_powers = vec![make_power("Barricade", 1)];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 5, player_powers);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 5, "Block should not decay with Barricade");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn no_draw_power_prevents_draws() {
    let hand = vec![
        make_hand_card("BGShrug It Off", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let player_powers = vec![make_power("NoDrawPower", 1)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Shrug It Off: Block(2), Draw(1) — but NoDrawPower should prevent the draw
    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, draw_pile, .. } = state.current_screen() {
        assert!(hand.is_empty(), "Draw should be prevented by NoDrawPower");
        assert_eq!(draw_pile.len(), 1, "Card should remain in draw pile");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn no_draw_power_expires_at_end_of_turn() {
    let monsters = vec![make_monster("TestMonster", "Test", 10, 0, vec![])];
    let player_powers = vec![make_power("NoDrawPower", 1)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, hand, .. } = state.current_screen() {
        // NoDrawPower should be removed at end of turn
        assert!(!player_powers.iter().any(|p| p.id == "NoDrawPower"),
            "NoDrawPower should be removed at end of turn");
        // Draw 5 happens after NoDrawPower removal — but NoDrawPower fires
        // at EndOfTurn (before discard), and draw happens at start of next turn.
        // Since NoDrawPower is removed during EndOfTurn triggers, the draw should work.
        assert_eq!(hand.len(), 1, "Should draw after NoDrawPower expires");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── On-exhaust power triggers (BGBerserk) ──

#[test]
fn berserk_deals_damage_to_all_on_exhaust() {
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![]),
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
    ];
    let player_powers = vec![make_power("BGBerserk", 3)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    if let Screen::Combat { monsters, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(monsters[0].hp, 7, "First monster takes 3 damage from BGBerserk");
        assert_eq!(monsters[1].hp, 5, "Second monster takes 3 damage from BGBerserk");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Start-of-turn power triggers ──

#[test]
fn demon_form_gains_strength_at_start_of_turn() {
    let monsters = vec![make_monster("TestMonster", "Test", 20, 0, vec![])];
    let player_powers = vec![make_power("DemonForm", 1)];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, player_powers);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength");
        assert!(strength.is_some(), "Should have Strength power");
        assert_eq!(strength.unwrap().amount, 1, "Should have 1 Strength from DemonForm");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn demon_form_stacks_strength_over_turns() {
    let monsters = vec![make_monster("TestMonster", "Test", 20, 0, vec![])];
    let player_powers = vec![make_power("DemonForm", 1)];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, player_powers);

    state.apply(&Action::EndTurn);
    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let strength = player_powers.iter().find(|p| p.id == "Strength").unwrap();
        assert_eq!(strength.amount, 2, "Should have 2 Strength after 2 turns of DemonForm");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── End-of-turn power triggers ──

#[test]
fn metallicize_grants_block_at_end_of_turn() {
    let monsters = vec![make_monster("TestMonster", "Test", 20, 0, vec![])];
    let player_powers = vec![
        make_power("Metallicize", 2),
        make_power("Barricade", 1),
    ];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, player_powers);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        // Metallicize grants 2 block at end of turn. Barricade prevents
        // block from decaying at start of next turn, so we can verify it.
        assert_eq!(*player_block, 2, "Metallicize should grant 2 block");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn combust_deals_damage_at_end_of_turn() {
    let monsters = vec![
        make_monster("TestMonster", "Test", 10, 0, vec![]),
        make_monster("TestMonster", "Test", 8, 0, vec![]),
    ];
    let player_powers = vec![make_power("BGCombust", 3)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 7, "First monster takes 3 damage from BGCombust");
        assert_eq!(monsters[1].hp, 5, "Second monster takes 3 damage from BGCombust");
    } else {
        panic!("Expected Combat screen");
    }
}

// ── On-draw power triggers ──

#[test]
fn evolve_draws_on_status_draw() {
    let hand = vec![
        make_hand_card("BGShrug It Off", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("Evolve", 1)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("Dazed", -2, "STATUS"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Play Shrug It Off: Block(2), Draw(1)
    // Draw(1) → DrawOneCard → draws Dazed (Status) → Evolve triggers Draw(1) → draws BGDefend_R
    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, draw_pile, .. } = state.current_screen() {
        // Hand should have: Dazed + BGDefend_R (from Evolve trigger)
        assert_eq!(hand.len(), 2, "Expected 2 cards in hand: Dazed + Evolve draw");
        assert_eq!(hand[0].card.id, "Dazed");
        assert_eq!(hand[1].card.id, "BGDefend_R");
        assert_eq!(draw_pile.len(), 1, "One card should remain in draw pile");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn fire_breathing_damages_on_status_draw() {
    let hand = vec![
        make_hand_card("BGShrug It Off", 1, "SKILL"),
    ];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
        make_monster("BGJawWorm", "Jaw Worm", 6, 0, vec![]),
    ];
    let player_powers = vec![make_power("FireBreathing", 2)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("Dazed", -2, "STATUS"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Play Shrug It Off: Block(2), Draw(1) → draws Dazed → FireBreathing deals 2 to all
    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, monsters, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "Dazed");
        assert_eq!(monsters[0].hp, 6, "First monster should take 2 damage");
        assert_eq!(monsters[1].hp, 4, "Second monster should take 2 damage");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn draw_triggers_shuffle_when_draw_pile_empty() {
    let hand = vec![
        make_hand_card("BGShrug It Off", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [],
            "discard_pile": [
                make_card("BGStrike_R", 1, "ATTACK"),
            ],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Play Shrug It Off: Block(2), Draw(1) → draw pile empty → shuffle discard → draw BGStrike_R
    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, draw_pile, discard_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1, "Should have drawn 1 card after shuffle");
        assert_eq!(hand[0].card.id, "BGStrike_R");
        assert!(draw_pile.is_empty());
        // Discard has the played Shrug It Off
        assert_eq!(discard_pile.len(), 1);
        assert_eq!(discard_pile[0].id, "BGShrug It Off");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn evolve_and_fire_breathing_both_trigger_on_status() {
    let hand = vec![
        make_hand_card("BGShrug It Off", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let player_powers = vec![
        make_power("Evolve", 1),
        make_power("FireBreathing", 1),
    ];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("Dazed", -2, "STATUS"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Draw(1) → Dazed → Evolve draws 1 + FireBreathing deals 1 to all
    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, monsters, .. } = state.current_screen() {
        // Hand: Dazed + BGDefend_R (from Evolve)
        assert_eq!(hand.len(), 2);
        // FireBreathing dealt 1 damage
        assert_eq!(monsters[0].hp, 9);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── On-exhaust power triggers ──

#[test]
fn feel_no_pain_gains_block_on_exhaust() {
    // True Grit exhausts a card from hand
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("FeelNoPain", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    // Play True Grit (Block 3 + exhaust a card from hand)
    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    // Auto-resolves since only 1 card left in hand
    if let Screen::Combat { player_block, exhaust_pile, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 1);
        // Block = 1 (True Grit base) + 2 (FeelNoPain)
        assert_eq!(*player_block, 3);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn dark_embrace_draws_on_exhaust() {
    let hand = vec![
        make_hand_card("BGTrue Grit", 1, "SKILL"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGDarkEmbrace", 1)];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": [
                make_card("BGDefend_R", 1, "SKILL"),
                make_card("BGDefend_R", 1, "SKILL"),
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": player_powers,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Play True Grit (auto-exhausts the only other card)
    state.apply(&play_action("BGTrue Grit", 1, "SKILL", 0, None));

    if let Screen::Combat { hand, exhaust_pile, draw_pile, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 1);
        // Drew 1 card from DarkEmbrace
        assert_eq!(hand.len(), 1);
        assert_eq!(draw_pile.len(), 1);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── RepeatAttack (BGDoubleAttack) ──

#[test]
fn double_attack_repeats_strike_damage() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGDoubleAttack", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // Strike deals 1 damage, doubled = 2 total damage: 8 - 2 = 6
        assert_eq!(monsters[0].hp, 6);
        // Power should be consumed
        assert!(player_powers.iter().all(|p| p.id != "BGDoubleAttack" || p.amount == 0));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn double_attack_does_not_repeat_skills() {
    let hand = vec![make_hand_card("BGDefend_R", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGDoubleAttack", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, player_powers, .. } = state.current_screen() {
        // Defend gives 1 block, should NOT be doubled
        assert_eq!(*player_block, 1);
        // Power should still be active
        assert!(player_powers.iter().any(|p| p.id == "BGDoubleAttack" && p.amount == 1));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn double_attack_stacks_repeat_multiple_attacks() {
    let hand = vec![
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGDoubleAttack", 2)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    // Play first strike: doubled, 2 damage total
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    // Play second strike: doubled, 2 damage total
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        // 8 - 2 - 2 = 4
        assert_eq!(monsters[0].hp, 4);
        assert!(player_powers.iter().all(|p| p.id != "BGDoubleAttack" || p.amount == 0));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn double_attack_expires_at_end_of_turn() {
    let hand = vec![make_hand_card("BGDefend_R", 1, "SKILL")];
    let monsters = vec![make_monster("TestMonster", "Test", 8, 0, vec![])];
    let player_powers = vec![make_power("BGDoubleAttack", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    // Don't play any attacks, just end the turn
    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(
            player_powers.iter().all(|p| p.id != "BGDoubleAttack"),
            "BGDoubleAttack should be removed at end of turn"
        );
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn double_attack_with_whirlwind_doubles_xcost_effects() {
    let hand = vec![make_hand_card("BGWhirlwind", -1, "ATTACK")];
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 20, 0, vec![]),
        make_monster("BGGreenLouse", "Louse", 10, 0, vec![]),
    ];
    let player_powers = vec![make_power("BGDoubleAttack", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGWhirlwind", -1, "ATTACK", 0, None));
    // Spend 2 energy: 2 hits of DamageAll(1), doubled by RepeatAttack = 4 hits
    state.apply(&Action::PickChoice { label: "Spend 2".to_string(), choice_index: 2 });

    if let Screen::Combat { monsters, player_energy, player_powers, .. } = state.current_screen() {
        // Energy deducted once: 3 - 2 = 1
        assert_eq!(*player_energy, 1);
        // Each monster takes 4 damage (2 hits x 2 from RepeatAttack)
        assert_eq!(monsters[0].hp, 16); // 20 - 4
        assert_eq!(monsters[1].hp, 6);  // 10 - 4
        // Power consumed
        assert!(player_powers.iter().all(|p| p.id != "BGDoubleAttack" || p.amount == 0));
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Corruption (SkillsCostZero + ForceExhaust) ──

#[test]
fn corruption_makes_skill_cost_zero() {
    // Shrug It Off costs 1, but with Corruption it should cost 0
    let hand = vec![make_hand_card("BGShrug It Off", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGCorruption", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        // No energy deducted
        assert_eq!(*player_energy, 3);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn corruption_exhausts_skill() {
    let hand = vec![make_hand_card("BGShrug It Off", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGCorruption", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGShrug It Off", 1, "SKILL", 0, None));

    if let Screen::Combat { exhaust_pile, discard_pile, .. } = state.current_screen() {
        assert_eq!(exhaust_pile.len(), 1);
        assert_eq!(discard_pile.len(), 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn corruption_does_not_affect_attacks() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGCorruption", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    if let Screen::Combat { player_energy, discard_pile, exhaust_pile, .. } = state.current_screen() {
        // Attack still costs 1 energy
        assert_eq!(*player_energy, 2);
        // Attack goes to discard, not exhaust
        assert_eq!(discard_pile.len(), 1);
        assert_eq!(exhaust_pile.len(), 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn corruption_makes_expensive_skill_playable() {
    // Shrug It Off costs 1, player has 0 energy — with Corruption it's playable
    let hand = vec![make_hand_card("BGShrug It Off", 1, "SKILL")];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![make_power("BGCorruption", 1)];
    let state = combat_state_with_monsters(hand, monsters, 0, 0, player_powers);

    let actions = state.available_actions();
    let has_play = actions.iter().any(|a| matches!(a, Action::PlayCard { .. }));
    assert!(has_play, "Skill should be playable with 0 energy under Corruption");
}

// ── Monster turns ──

#[test]
fn monster_deals_damage_to_player() {
    // Spike Slime S: Tackle = 1 damage
    let monsters = vec![make_monster("BGSpikeSlime_S", "Spike Slime", 3, 0, vec![])];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, vec![]);

    state.apply(&Action::EndTurn);

    assert_eq!(state.hp, 9); // 10 - 1
}

#[test]
fn player_block_absorbs_monster_damage() {
    let monsters = vec![make_monster("BGSpikeSlime_S", "Spike Slime", 3, 0, vec![])];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 5, vec![]);

    state.apply(&Action::EndTurn);

    // Block absorbs the 1 damage, HP unchanged
    assert_eq!(state.hp, 10);
    if let Screen::Combat { player_block, .. } = state.current_screen() {
        // Block decayed to 0 at start of next turn (no Barricade)
        assert_eq!(*player_block, 0);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn player_defeat_on_zero_hp() {
    // Jaw Worm Chomp = 3 damage, player has 2 HP
    let mut monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    monsters[0].move_index = 0; // Chomp
    let json = serde_json::json!({
        "hp": 2, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::EndTurn);

    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
}

#[test]
fn jaw_worm_die_roll_selects_bellow() {
    // Die roll 1-2 → Bellow (move index 2): block + Strength
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 8, "max_hp": 8,
                "block": 0, "intent": "DEFEND_BUFF", "damage": null, "hits": 1,
                "powers": [], "state": "alive", "move_index": 2
            }],
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 2,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::EndTurn);

    // Bellow: no damage to player, monster gained Strength
    assert_eq!(state.hp, 10);
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let str_amount = monsters[0].powers.iter()
            .find(|p| p.id == "Strength").map(|p| p.amount).unwrap_or(0);
        assert_eq!(str_amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn cultist_first_turn_incantation_then_dark_strike() {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": [{
                "id": "BGCultist", "name": "Cultist", "hp": 9, "max_hp": 9,
                "block": 0, "intent": "ATTACK_BUFF", "damage": 1, "hits": 1,
                "powers": [],
                "state": "alive", "move_index": 0
            }],
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Start the combat: applies pre-battle effects (Ritual)
    state.start_combat();
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert!(monsters[0].powers.iter().any(|p| p.id == "Ritual" && p.amount == 1));
    }

    // Turn 1: Incantation (1 dmg). Ritual fires at MonsterEndOfTurn → +1 Str.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 9); // 10 - 1
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let str_amount = monsters[0].powers.iter()
            .find(|p| p.id == "Strength").map(|p| p.amount).unwrap_or(0);
        assert_eq!(str_amount, 1);
        assert_eq!(monsters[0].move_index, 1);
    } else {
        panic!("Expected Combat screen");
    }

    // Turn 2: Dark Strike (1 base + 1 Str = 2 dmg). Ritual fires → +1 Str.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 7); // 9 - 2
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let str_amount = monsters[0].powers.iter()
            .find(|p| p.id == "Strength").map(|p| p.amount).unwrap_or(0);
        assert_eq!(str_amount, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn monster_block_gained_then_decayed_next_turn() {
    // Jaw Worm: turn 1 = Bellow (block + str), turn 2 = Chomp (attack only)
    // Use die_roll=6 to get Chomp on turn 2
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 8, "max_hp": 8,
                "block": 0, "intent": "DEFEND_BUFF", "damage": null, "hits": 1,
                "powers": [], "state": "alive", "move_index": 2
            }],
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 6,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Turn 1: Bellow → gains 2 block + 1 Strength
    state.apply(&Action::EndTurn);
    // die_roll=6 → next move is Chomp (index 0), no block gain

    // Turn 2: DecayMonsterBlock → block goes to 0, then Chomp (attack, no block)
    state.apply(&Action::EndTurn);
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].block, 0, "Monster block should have decayed");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn monster_attack_ticks_down_player_vulnerable() {
    // Player has Vulnerable, monster attacks → Vulnerable should tick down
    let monsters = vec![make_monster("BGSpikeSlime_S", "Spike Slime", 3, 0, vec![])];
    let player_powers = vec![make_power("BGVulnerable", 2)];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, player_powers);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let vuln = player_powers.iter()
            .find(|p| p.id == "BGVulnerable").map(|p| p.amount).unwrap_or(0);
        assert_eq!(vuln, 1, "Vulnerable should tick down by 1 after monster attack");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn monster_attack_ticks_down_monster_weakened() {
    // Monster has Weakened, attacks → Weakened should tick down
    let monsters = vec![make_monster("BGSpikeSlime_S", "Spike Slime", 3, 0,
        vec![make_power("BGWeakened", 2)]
    )];
    let mut state = combat_state_with_monsters(vec![], monsters, 3, 0, vec![]);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let weak = monsters[0].powers.iter()
            .find(|p| p.id == "BGWeakened").map(|p| p.amount).unwrap_or(0);
        assert_eq!(weak, 1, "Monster Weakened should tick down by 1 after attacking");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn curl_up_triggers_only_once_on_multi_hit() {
    // Louse with CurlUp(2) takes two hits from Twin Strike.
    // CurlUp should grant 2 block exactly once, not twice.
    let monsters = vec![make_monster("BGRedLouse", "Red Louse", 10, 0, vec![make_power("BGCurlUp", 2)])];
    let hand = vec![
        HandCard { card: make_card("BGTwin Strike", 1, "ATTACK"), cost_override: None },
    ];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    // Play Twin Strike (deals 1 damage twice at base)
    state.apply(&Action::PlayCard {
        card: make_card("BGTwin Strike", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Red Louse".into()),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // CurlUp removal goes to front (prevents double-trigger),
        // but block goes to back (applies after all hits resolve).
        // Twin Strike deals 1+1=2 damage, both hits land on unblocked HP.
        // Then CurlUp grants 2 block.
        // Final: HP=8, block=2, no CurlUp power.
        assert_eq!(monsters[0].hp, 8, "Both hits should deal damage before CurlUp block");
        assert_eq!(monsters[0].block, 2, "CurlUp should grant 2 block after all hits");
        assert!(!monsters[0].powers.iter().any(|p| p.id == "BGCurlUp"),
            "CurlUp should be removed after triggering");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn angry_triggers_on_attack_not_on_fixed_damage() {
    // Angry Gremlin gains Strength when hit by an Attack card,
    // but NOT from non-attack damage (e.g. BGCombust's DamageFixedAll).
    let monsters = vec![make_monster("BGGremlinAngry", "Angry Gremlin", 10, 0, vec![make_power("Angry", 1)])];
    let hand = vec![
        HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
    ];
    let player_powers = vec![make_power("BGCombust", 1)];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, player_powers);

    // Play Strike → Attack damage → Angry triggers → +1 Strength
    state.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Angry Gremlin".into()),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let str_amount = monsters[0].powers.iter()
            .find(|p| p.id == "Strength").map(|p| p.amount).unwrap_or(0);
        assert_eq!(str_amount, 1, "Angry should trigger once from Attack card");
    } else {
        panic!("Expected Combat screen");
    }

    // End turn → BGCombust fires DamageFixedAll(1) → non-attack damage → Angry should NOT trigger
    state.apply(&Action::EndTurn);

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let str_amount = monsters[0].powers.iter()
            .find(|p| p.id == "Strength").map(|p| p.amount).unwrap_or(0);
        assert_eq!(str_amount, 1, "Angry should NOT trigger from BGCombust fixed damage");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn guardian_mode_shift_on_block_break() {
    let guardian = make_monster("BGTheGuardian", "The Guardian", 40, 5, vec![]);
    let monsters = vec![guardian];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![make_power("Strength", 5)]);

    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[0].move_index = 1;
        monsters[0].pattern = sts_simulator::monster_db::MovePattern::StateMachine {
            states: &[
                sts_simulator::monster_db::SmState { move_index: 0, next_state: 1, triggers: &[] },
                sts_simulator::monster_db::SmState { move_index: 1, next_state: 0, triggers: &[
                    sts_simulator::monster_db::SmTrigger::OnBlockBreak { next_state: 2 },
                ]},
                sts_simulator::monster_db::SmState { move_index: 2, next_state: 3, triggers: &[] },
                sts_simulator::monster_db::SmState { move_index: 3, next_state: 4, triggers: &[] },
                sts_simulator::monster_db::SmState { move_index: 4, next_state: 0, triggers: &[] },
            ],
        };
    }

    state.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("The Guardian".into()),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].block, 0, "Block should be broken");
        assert_eq!(monsters[0].move_index, 2, "Should transition to state 2 (Close Up)");
        assert_eq!(monsters[0].intent, "BUFF", "Close Up intent should be BUFF");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn slime_boss_splits_on_death() {
    let monsters = vec![make_monster("BGSlimeBoss", "Slime Boss", 1, 0, vec![make_power("BGSplit", 1)])];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Slime Boss".into()),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].state, MonsterState::DeadPendingSummon,
            "Slime Boss should be DeadPendingSummon");
        assert_eq!(monsters[0].intent, "UNKNOWN", "Its next move is the split, not an attack");
        assert_eq!(monsters[0].damage, None);
        assert_eq!(monsters.len(), 1, "No children spawned yet");
    } else {
        panic!("Expected Combat screen (combat should not end with DeadPendingSummon)");
    }

    let hp_before = state.hp;
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, hp_before, "Splitting is the boss's move; the spawned slimes first act next turn");

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].state, MonsterState::Dead, "Slime Boss should be Dead");
        assert_eq!(monsters.len(), 4, "Should have 4 monsters (1 dead boss + 3 spawned)");
        assert_eq!(monsters[1].id, "BGAcidSlime_L_Split");
        assert_eq!(monsters[1].hp, 12);
        assert_eq!(monsters[2].id, "BGAcidSlime_M");
        assert_eq!(monsters[2].hp, 5);
        assert_eq!(monsters[3].id, "BGSpikeSlime_M");
        assert_eq!(monsters[3].hp, 5);
        assert!(monsters[1].state == MonsterState::Alive);

        // Split spawns roll their moves from the die, with an order from their behavior pools.
        use sts_simulator::monster_db::{
            MovePattern, ACID_SLIME_L_SPLIT_ORDERS, ACID_SLIME_M_ORDERS, SPIKE_SLIME_M_ORDERS,
        };
        for (m, pool) in monsters[1..].iter().zip(
            [ACID_SLIME_L_SPLIT_ORDERS, ACID_SLIME_M_ORDERS, SPIKE_SLIME_M_ORDERS],
        ) {
            match m.pattern {
                MovePattern::DieRoll3(order) => assert!(pool.contains(&order), "{}: {:?}", m.id, order),
                other => panic!("{}: expected DieRoll3, got {:?}", m.id, other),
            }
        }
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn large_slime_summons_acid_slime_m_every_third_turn_into_four_slots() {
    use sts_simulator::mcts_adapter::make_combat_state;
    use sts_simulator::monster_db::{MovePattern, ACID_SLIME_M_ORDERS};

    // Large Slime encounter: Splash → Wound → Summon an Acid Slime M, repeating.
    let mut state = make_combat_state(3, "BoardGame:Large Slime");
    state.max_hp = 999;
    state.hp = 999;
    let acid_m = |s: &GameState| match s.current_screen() {
        Screen::Combat { monsters, .. } => monsters.iter()
            .filter(|m| m.id == "BGAcidSlime_M" && m.state == MonsterState::Alive)
            .cloned()
            .collect::<Vec<_>>(),
        other => panic!("Expected Combat screen, got {:?}", other),
    };

    state.apply(&Action::EndTurn);
    state.apply(&Action::EndTurn);
    assert!(acid_m(&state).is_empty());
    state.apply(&Action::EndTurn);
    let summoned = acid_m(&state);
    assert_eq!(summoned.len(), 1, "Summons on its third turn");
    assert_eq!(summoned[0].hp, 5);
    match summoned[0].pattern {
        MovePattern::DieRoll3(order) => assert!(ACID_SLIME_M_ORDERS.contains(&order)),
        other => panic!("expected DieRoll3, got {:?}", other),
    }

    // Five summon turns, but only four slots while none of them die.
    for _ in 0..12 {
        state.apply(&Action::EndTurn);
    }
    assert_eq!(acid_m(&state).len(), 4);
}

#[test]
fn encounter_slimes_draw_move_orders_from_their_pools() {
    use sts_simulator::mcts_adapter::make_combat_state;
    use sts_simulator::monster_db::{MovePattern, ACID_SLIME_M_ORDERS, SPIKE_SLIME_M_ORDERS};
    use std::collections::HashSet;

    // The pools apply to every instance, not only summoned ones.
    let mut seen_acid = HashSet::new();
    for seed in 0..40 {
        let state = make_combat_state(seed, "BoardGame:Slime Trio");
        let Screen::Combat { monsters, .. } = state.current_screen() else { panic!("Expected Combat") };
        for m in monsters {
            let pool = match m.id.as_str() {
                "BGAcidSlime_M" => ACID_SLIME_M_ORDERS,
                "BGSpikeSlime_M" => SPIKE_SLIME_M_ORDERS,
                _ => continue,
            };
            match m.pattern {
                MovePattern::DieRoll3(order) => {
                    assert!(pool.contains(&order), "{}: {:?}", m.id, order);
                    if m.id == "BGAcidSlime_M" {
                        seen_acid.insert(order);
                    }
                }
                other => panic!("{}: expected DieRoll3, got {:?}", m.id, other),
            }
        }
    }
    assert_eq!(seen_acid.len(), ACID_SLIME_M_ORDERS.len(), "every pool order shows up");
}

#[test]
fn spore_cloud_applies_vulnerable_immediately_on_death() {
    // Non-summon on-death triggers fire at once (not deferred like Slime Boss's split).
    let monsters = vec![
        make_monster("BGFungiBeast", "Fungi Beast", 1, 0, vec![make_power("BGSporeCloud", 1)]),
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
    ];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Fungi Beast".into()),
    });

    if let Screen::Combat { monsters, player_powers, .. } = state.current_screen() {
        assert_eq!(monsters[0].state, MonsterState::Dead);
        let vuln = player_powers.iter().find(|p| p.id == "BGVulnerable").expect("Spore Cloud should apply Vulnerable");
        assert_eq!(vuln.amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

// ── Potions ──

#[test]
fn block_potion_gains_block() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGBlock Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGBlock Potion"));

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 2);
    } else {
        panic!("Expected Combat screen");
    }
    assert!(state.potions[0].is_none());
}

#[test]
fn energy_potion_gains_energy() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGEnergy Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 1, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGEnergy Potion"));

    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 3);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn explosive_potion_damages_all() {
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
        make_monster("BGCultist", "Cultist", 9, 0, vec![]),
    ];
    let potions = vec![Some(make_potion("BoardGame:BGExplosive Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGExplosive Potion"));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 2
        assert_eq!(monsters[1].hp, 7); // 9 - 2
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn swift_potion_draws_cards() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGSwift Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGSwift Potion"));
    assert!(state.potions[0].is_none());
}

#[test]
fn steroid_potion_gains_temporary_strength() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGSteroidPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGSteroidPotion"));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let str_power = player_powers.iter().find(|p| p.id == "Strength");
        assert!(str_power.is_some());
        assert_eq!(str_power.unwrap().amount, 1);
        let lose_str = player_powers.iter().find(|p| p.id == "LoseStrength");
        assert!(lose_str.is_some());
        assert_eq!(lose_str.unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn attack_potion_grants_double_attack() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGAttackPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGAttackPotion"));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        let dbl = player_powers.iter().find(|p| p.id == "BGDoubleAttack");
        assert!(dbl.is_some());
        assert_eq!(dbl.unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn use_potion_removes_from_inventory() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![
        Some(make_potion("BoardGame:BGBlock Potion")),
        Some(make_potion("BoardGame:BGEnergy Potion")),
        None,
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(1, "BoardGame:BGEnergy Potion"));

    assert!(state.potions[0].is_some());
    assert!(state.potions[1].is_none());
}

#[test]
fn use_potion_appears_in_available_actions() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGBlock Potion")), None, None];
    let state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    let actions = state.available_actions();
    let has_use = actions.iter().any(|a| matches!(a, Action::UsePotion { slot: 0, .. }));
    assert!(has_use, "Expected UsePotion action for slot 0");
}

#[test]
fn unknown_potion_not_usable() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGFairyPotion")), None, None];
    let state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    let actions = state.available_actions();
    let has_use = actions.iter().any(|a| matches!(a, Action::UsePotion { .. }));
    assert!(!has_use, "Unimplemented potion should not be usable");
}

#[test]
fn blood_potion_heals() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGBloodPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);
    state.hp = 5; // damage the player first

    state.apply(&use_potion(0, "BoardGame:BGBloodPotion"));

    assert_eq!(state.hp, 7); // 5 + 2
}

#[test]
fn blood_potion_capped_at_max_hp() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGBloodPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);
    state.hp = 9; // only 1 below max

    state.apply(&use_potion(0, "BoardGame:BGBloodPotion"));

    assert_eq!(state.hp, 10); // capped at max_hp, not 11
}

#[test]
fn ancient_potion_removes_debuffs() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGAncientPotion")), None, None];
    let player_powers = vec![
        Power { id: "BGWeakened".into(), amount: 3 },
        Power { id: "BGVulnerable".into(), amount: 2 },
        Power { id: "Strength".into(), amount: 1 },
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, player_powers, potions);

    state.apply(&use_potion(0, "BoardGame:BGAncientPotion"));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().all(|p| p.id != "BGWeakened"));
        assert!(player_powers.iter().all(|p| p.id != "BGVulnerable"));
        // Strength should be untouched
        let str_power = player_powers.iter().find(|p| p.id == "Strength");
        assert!(str_power.is_some());
        assert_eq!(str_power.unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn elixir_potion_opens_hand_select() {
    let hand = vec![
        make_hand_card("BGStrike_R", 1, "ATTACK"),
        make_hand_card("BGDefend_R", 1, "SKILL"),
        make_hand_card("BGBash", 2, "ATTACK"),
        make_hand_card("BGStrike_R", 1, "ATTACK"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGElixirPotion")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGElixirPotion"));

    // Should open a hand select screen for exhausting 3 cards
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }));
}

#[test]
fn fire_potion_deals_fixed_damage_to_target() {
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
        make_monster("BGCultist", "Cultist", 9, 0, vec![]),
    ];
    let potions = vec![Some(make_potion("BoardGame:BGFire Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGFire Potion"));

    // Should open a target select screen
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));

    // Pick monster 1 (Cultist)
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 1,
        target_name: "Cultist".into(),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 8); // untouched
        assert_eq!(monsters[1].hp, 5); // 9 - 4
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn weak_potion_applies_weakness_to_target() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGWeak Potion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    // Single monster: target auto-resolves
    state.apply(&use_potion(0, "BoardGame:BGWeak Potion"));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let weak = monsters[0].powers.iter().find(|p| p.id == "BGWeakened");
        assert!(weak.is_some());
        assert_eq!(weak.unwrap().amount, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn fear_potion_applies_vulnerable_to_target() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGFearPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    // Single monster: target auto-resolves
    state.apply(&use_potion(0, "BoardGame:BGFearPotion"));

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        let vuln = monsters[0].powers.iter().find(|p| p.id == "BGVulnerable");
        assert!(vuln.is_some());
        assert_eq!(vuln.unwrap().amount, 1);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn cunning_potion_three_shiv_attacks() {
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]),
        make_monster("BGCultist", "Cultist", 9, 0, vec![]),
    ];
    let potions = vec![Some(make_potion("BoardGame:BGCunningPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGCunningPotion"));

    // First shiv: target Jaw Worm
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm".into(),
    });

    // Second shiv: target Cultist
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 1,
        target_name: "Cultist".into(),
    });

    // Third shiv: target Jaw Worm again
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm".into(),
    });

    // Should be back to combat
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 6); // 8 - 1 - 1 = 6
        assert_eq!(monsters[1].hp, 8); // 9 - 1 = 8
    } else {
        panic!("Expected Combat screen, got {:?}", state.current_screen());
    }
}

#[test]
fn cunning_potion_shiv_ticks_down_vulnerable() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![
        Power { id: "BGVulnerable".into(), amount: 1 },
    ])];
    let potions = vec![Some(make_potion("BoardGame:BGCunningPotion")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGCunningPotion"));

    // First shiv hits vulnerable target: 1 damage + 1 bonus = 2, ticks vuln down
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm".into(),
    });

    // Second shiv: vuln should be gone now, so just 1 damage
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm".into(),
    });

    // Third shiv: 1 damage
    state.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm".into(),
    });

    if let Screen::Combat { monsters, .. } = state.current_screen() {
        // 8 - 2 (vuln) - 1 - 1 = 4
        assert_eq!(monsters[0].hp, 4);
        // Vulnerable should be gone
        assert!(monsters[0].powers.iter().all(|p| p.id != "BGVulnerable"));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn gamblers_brew_offers_choice_on_end_turn() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGCultist", "Cultist", 9, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGGamblersBrew")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    state.apply(&Action::EndTurn);

    // Should be on a ChoiceSelect screen with 6 options (keep + change to 1-6)
    if let Screen::ChoiceSelect { choices, .. } = state.current_screen() {
        assert_eq!(choices.len(), 6);
    } else {
        panic!("Expected ChoiceSelect screen, got {:?}", state.current_screen());
    }
}

#[test]
fn gamblers_brew_keep_roll_does_not_consume() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGCultist", "Cultist", 9, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGGamblersBrew")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    state.apply(&Action::EndTurn);

    // Find the "Keep" option
    let keep_idx = if let Screen::ChoiceSelect { choices, .. } = state.current_screen() {
        choices.iter().position(|(label, _)| label.starts_with("Keep")).unwrap()
    } else {
        panic!("Expected ChoiceSelect");
    };

    state.apply(&Action::PickChoice { label: "Keep".into(), choice_index: keep_idx as u8 });

    // Potion should still be present
    assert!(state.potions[0].is_some());
    // Should be back in combat
    assert!(matches!(state.current_screen(), Screen::Combat { .. }));
}

#[test]
fn gamblers_brew_change_roll_consumes_potion() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGCultist", "Cultist", 9, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGGamblersBrew")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    state.apply(&Action::EndTurn);

    // Get the current roll to find a "Change" option
    let (change_idx, change_value) = if let Screen::ChoiceSelect { choices, .. } = state.current_screen() {
        choices.iter().enumerate()
            .find(|(_, (label, _))| label.starts_with("Change"))
            .map(|(i, (label, _))| {
                let value: u8 = label.chars().last().unwrap().to_digit(10).unwrap() as u8;
                (i, value)
            })
            .unwrap()
    } else {
        panic!("Expected ChoiceSelect");
    };

    state.apply(&Action::PickChoice { label: "Change".into(), choice_index: change_idx as u8 });

    // Potion should be consumed
    assert!(state.potions[0].is_none());
    // Should be back in combat with updated die roll
    if let Screen::Combat { die_roll, .. } = state.current_screen() {
        assert_eq!(*die_roll, Some(change_value));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn no_gamblers_brew_no_choice_screen() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGCultist", "Cultist", 9, 0, vec![])];
    let potions = vec![None, None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    state.apply(&Action::EndTurn);

    // Should go straight back to combat, no choice screen
    assert!(matches!(state.current_screen(), Screen::Combat { .. }));
}

#[test]
fn skill_potion_doubles_next_skill() {
    let hand = vec![
        make_hand_card("BGDefend_R", 1, "SKILL"),
    ];
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGSkillPotion")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);

    // Use skill potion to get BGBurst
    state.apply(&use_potion(0, "BoardGame:BGSkillPotion"));

    // Play Defend (a skill) — should be doubled by Burst
    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    if let Screen::Combat { player_block, player_powers, .. } = state.current_screen() {
        // Defend gives 1 block, doubled = 2
        assert_eq!(*player_block, 2);
        // Burst should be consumed
        assert!(player_powers.iter().all(|p| p.id != "BGBurst"));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn liquid_memories_moves_card_to_hand_at_zero_cost() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGLiquidMemories")), None, None];
    // Build state with a card in the discard pile
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": potions,
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [{"id": "BGBash", "name": "BGBash", "cost": 2, "type": "ATTACK", "upgraded": false}],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 1,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&use_potion(0, "BoardGame:BGLiquidMemories"));

    // Only one card in discard, should auto-resolve to hand
    if let Screen::Combat { hand, discard_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "BGBash");
        assert_eq!(hand[0].cost_override, Some(0));
        assert!(discard_pile.is_empty());
    } else {
        panic!("Expected Combat screen");
    }

    // Card should be playable with 1 energy (normally costs 2)
    let actions = state.available_actions();
    let can_play = actions.iter().any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGBash"));
    assert!(can_play, "BGBash should be playable at cost 0 with 1 energy");
}

#[test]
fn liquid_memories_multiple_cards_opens_select() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGLiquidMemories")), None, None];
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": potions,
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [
                {"id": "BGBash", "name": "BGBash", "cost": 2, "type": "ATTACK", "upgraded": false},
                {"id": "BGDefend_R", "name": "BGDefend_R", "cost": 1, "type": "SKILL", "upgraded": false}
            ],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 1,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&use_potion(0, "BoardGame:BGLiquidMemories"));

    // Multiple cards: should open discard select
    assert!(matches!(state.current_screen(), Screen::DiscardSelect { .. }));

    // Pick BGBash
    state.apply(&Action::PickDiscard {
        card: make_card("BGBash", 2, "ATTACK"),
        choice_index: 0,
    });

    if let Screen::Combat { hand, discard_pile, .. } = state.current_screen() {
        assert_eq!(hand.len(), 1);
        assert_eq!(hand[0].card.id, "BGBash");
        assert_eq!(hand[0].cost_override, Some(0));
        assert_eq!(discard_pile.len(), 1); // BGDefend_R remains
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn entropic_brew_fills_empty_potion_slots() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![
        Some(make_potion("BoardGame:BGEntropicBrew")),
        Some(make_potion("BoardGame:BGBlock Potion")),
        None,
        None,
        None,
        None,
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGEntropicBrew"));

    // Slot 0: consumed then refilled from pool
    assert_ne!(state.potions[0].as_ref().unwrap().id, "BoardGame:BGEntropicBrew");
    // Slot 1: untouched (was Block Potion)
    assert_eq!(state.potions[1].as_ref().unwrap().id, "BoardGame:BGBlock Potion");
    // All slots should be filled (brew consumed + 5 empty slots filled from pool)
    let filled = state.potions.iter().filter(|p| p.is_some()).count();
    assert_eq!(filled, 6, "All potion slots should be filled");
}

#[test]
fn fairy_potion_revives_on_lethal() {
    // Player at 1 HP, monster deals enough to kill
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let mut monster = make_monster("BGCultist", "Cultist", 9, 0, vec![]);
    monster.damage = Some(5);
    let monsters = vec![monster];
    let potions = vec![Some(make_potion("BoardGame:BGFairyPotion")), None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);
    state.hp = 1;

    // End turn to trigger monster attack (5 damage to 1 HP player)
    state.apply(&Action::EndTurn);

    // Should not be game over — fairy potion should revive to 2 HP
    assert!(matches!(state.current_screen(), Screen::Combat { .. }),
        "Expected Combat screen, got {:?}", state.current_screen());
    assert_eq!(state.hp, 2);
    // Potion should be consumed
    assert!(state.potions[0].is_none());
}

#[test]
fn fairy_potion_not_present_means_death() {
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let mut monster = make_monster("BGCultist", "Cultist", 9, 0, vec![]);
    monster.damage = Some(5);
    let monsters = vec![monster];
    let potions = vec![None, None, None];
    let mut state = combat_state_with_potions(hand, monsters, 3, 0, vec![], potions);
    state.hp = 1;

    state.apply(&Action::EndTurn);

    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
}

#[test]
fn ghost_in_a_jar_grants_intangible() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGGhostInAJar")), None, None];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, vec![], potions);

    state.apply(&use_potion(0, "BoardGame:BGGhostInAJar"));

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().any(|p| p.id == "BGIntangible"));
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn intangible_caps_large_unblocked_damage() {
    let mut monster = make_monster("BGCultist", "Cultist", 9, 0, vec![]);
    monster.damage = Some(5);
    let monsters = vec![monster];
    let player_powers = vec![
        Power { id: "BGIntangible".into(), amount: 1 },
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, player_powers, vec![None, None, None]);
    state.hp = 10;

    state.apply(&Action::EndTurn);

    // 5 damage capped to 1 by intangible
    assert_eq!(state.hp, 9);
}

#[test]
fn intangible_removed_at_start_of_next_turn() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let player_powers = vec![
        Power { id: "BGIntangible".into(), amount: 1 },
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, player_powers, vec![None, None, None]);

    state.apply(&Action::EndTurn);

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().all(|p| p.id != "BGIntangible"),
            "BGIntangible should be removed at start of turn");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn intangible_at_zero_still_blocks_subsequent_hits() {
    // Two monsters attacking — first hit uses up the intangible amount,
    // second hit should still be blocked (amount at 0 caps to 0)
    let mut m1 = make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![]);
    m1.damage = Some(3);
    let mut m2 = make_monster("BGCultist", "Cultist", 9, 0, vec![]);
    m2.damage = Some(3);
    let monsters = vec![m1, m2];
    let player_powers = vec![
        Power { id: "BGIntangible".into(), amount: 1 },
    ];
    let mut state = combat_state_with_potions(vec![], monsters, 3, 0, player_powers, vec![None, None, None]);
    state.hp = 10;

    state.apply(&Action::EndTurn);

    // First monster: 3 damage capped to 1, intangible goes to 0
    // Second monster: 3 damage capped to 0, no HP lost
    assert_eq!(state.hp, 9); // only 1 total damage taken
}

#[test]
fn distilled_chaos_draws_and_offers_auto_play() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGDistilledChaos")), None, None];
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": potions,
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [
                {"id": "BGStrike_R", "name": "BGStrike_R", "cost": 1, "type": "ATTACK", "upgraded": false},
                {"id": "BGDefend_R", "name": "BGDefend_R", "cost": 1, "type": "SKILL", "upgraded": false},
                {"id": "BGBash", "name": "BGBash", "cost": 2, "type": "ATTACK", "upgraded": false}
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 0,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&use_potion(0, "BoardGame:BGDistilledChaos"));

    // Should be on AutoPlaySelect with 3 cards
    if let Screen::AutoPlaySelect { cards } = state.current_screen() {
        assert_eq!(cards.len(), 3);
    } else {
        panic!("Expected AutoPlaySelect screen, got {:?}", state.current_screen());
    }
}

#[test]
fn distilled_chaos_plays_cards_sequentially() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 10, 0, vec![])];
    let potions = vec![Some(make_potion("BoardGame:BGDistilledChaos")), None, None];
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": potions,
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [
                {"id": "BGStrike_R", "name": "BGStrike_R", "cost": 1, "type": "ATTACK", "upgraded": false},
                {"id": "BGDefend_R", "name": "BGDefend_R", "cost": 1, "type": "SKILL", "upgraded": false},
                {"id": "BGStrike_R", "name": "BGStrike_R", "cost": 1, "type": "ATTACK", "upgraded": false}
            ],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 0,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&use_potion(0, "BoardGame:BGDistilledChaos"));

    // Pick Defend (untargeted) first
    let defend_idx = if let Screen::AutoPlaySelect { cards } = state.current_screen() {
        cards.iter().position(|c| c.id == "BGDefend_R").unwrap()
    } else {
        panic!("Expected AutoPlaySelect");
    };
    state.apply(&Action::PickAutoPlay {
        card: make_card("BGDefend_R", 1, "SKILL"),
        choice_index: defend_idx as u8,
    });

    // Should have gained block and still be on AutoPlaySelect with 2 cards
    if let Screen::AutoPlaySelect { cards } = state.current_screen() {
        assert_eq!(cards.len(), 2);
    } else {
        // Might be on combat if auto-play screen was popped — check block
        panic!("Expected AutoPlaySelect with 2 cards, got {:?}", state.current_screen());
    }

    // Pick a Strike — single monster, target auto-resolves
    state.apply(&Action::PickAutoPlay {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });

    // Should still be on AutoPlaySelect with 1 card
    if let Screen::AutoPlaySelect { cards } = state.current_screen() {
        assert_eq!(cards.len(), 1);
    } else {
        panic!("Expected AutoPlaySelect with 1 card, got {:?}", state.current_screen());
    }

    // Pick the last Strike — auto-resolves, screen pops
    state.apply(&Action::PickAutoPlay {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        choice_index: 0,
    });

    // Should be back in combat — monster took 2 strikes (1 dmg each)
    if let Screen::Combat { monsters, player_block, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 8); // 10 - 1 - 1
        assert_eq!(*player_block, 1); // from Defend
    } else {
        panic!("Expected Combat screen, got {:?}", state.current_screen());
    }
}

// ── Relics ──

fn combat_state_with_relics(
    monsters: Vec<Monster>,
    relics: Vec<(&str, &str)>,
) -> GameState {
    let relic_json: Vec<_> = relics.iter().map(|(id, name)| {
        serde_json::json!({"id": id, "name": name})
    }).collect();
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
        ],
        "relics": relic_json,
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 0,
            "player_powers": [],
            "die_roll": null,
            "turn": 0
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();
    state.start_combat();
    state
}

#[test]
fn anchor_grants_block_at_combat_start() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let state = combat_state_with_relics(monsters, vec![
        ("BoardGame:BurningBlood", "Burning Blood"),
        ("BGAnchor", "Anchor"),
    ]);

    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 2);
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn lantern_grants_energy_at_combat_start() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let state = combat_state_with_relics(monsters, vec![
        ("BoardGame:BurningBlood", "Burning Blood"),
        ("BGLantern", "Lantern"),
    ]);

    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 4); // 3 base + 1 from Lantern
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn blood_vial_heals_at_combat_start() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 8, 0, vec![])];
    let relic_json = serde_json::json!([
        {"id": "BoardGame:BurningBlood", "name": "Burning Blood"},
        {"id": "BGBlood Vial", "name": "Blood Vial"}
    ]);
    let json = serde_json::json!({
        "hp": 8, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
        ],
        "relics": relic_json,
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 0,
            "player_powers": [],
            "die_roll": null,
            "turn": 0
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();
    state.start_combat();

    // Blood Vial heals 1 at combat start: 8 + 1 = 9
    assert_eq!(state.hp, 9);
}

#[test]
fn orichalcum_grants_block_when_zero() {
    // BGCultist deals 1 damage on turn 1. With Orichalcum granting 1 block
    // at end of turn, the block absorbs the damage and HP stays at 10.
    // Without Orichalcum, HP would be 9.
    let monsters = vec![make_monster("BGCultist", "Cultist", 9, 0, vec![])];

    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood"},
            {"id": "BGOrichalcum", "name": "Orichalcum"}
        ],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Without Orichalcum, Cultist does 1 dmg → HP=9
    // With Orichalcum, 1 block absorbs 1 dmg → HP=10
    state.apply(&Action::EndTurn);

    assert_eq!(state.hp, 10, "Orichalcum block should absorb the Cultist's 1 damage");
}

#[test]
fn golden_idol_grants_gold_after_combat() {
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 1, 0, vec![])];
    // Use a direct combat state (already in combat) so hand is predictable
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood"},
            {"id": "BGGolden Idol", "name": "Golden Idol"}
        ],
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": monsters,
            "hand": [{"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false}],
            "draw_pile": [],
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 1,
            "turn": 1
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    // Kill the monster
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    // Should have gotten 1 gold from Golden Idol
    assert!(state.gold >= 1);
}

#[test]
fn regal_pillow_adds_heal_at_rest() {
    let json = serde_json::json!({
        "hp": 2, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood"},
            {"id": "BGRegal Pillow", "name": "Regal Pillow"}
        ],
        "potions": [null, null, null],
        "screen": {
            "type": "rest",
            "options": ["rest", "smith"]
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();

    state.apply(&Action::Rest { choice_index: 0 });

    // 3 base heal + 3 from Regal Pillow = 6
    assert_eq!(state.hp, 8); // 2 + 6
}

#[test]
fn fight_progress_recorded_at_death() {
    use sts_simulator::mcts_adapter::{loss_fight_progress, outcome_utility, MAX_FLOOR};
    let monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 4, 0, vec![]),
        make_monster("BGJawWorm", "Jaw Worm", 4, 0, vec![]),
    ];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);
    state.hp = 1;
    assert_eq!(state.fight_progress(), 0.0);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    let expected = 1.0 - 7.0 / 8.0;
    assert!((state.fight_progress() - expected).abs() < 1e-6);

    state.apply(&Action::EndTurn);
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
    // The combat screen is gone, but d was recorded when the player died.
    assert_eq!(state.fight_progress(), 0.0);
    assert!((state.death_fight_progress - expected).abs() < 1e-6);
    assert!((loss_fight_progress(&state) - expected as f64).abs() < 1e-6);

    let pw = 0.5;
    let floor = state.floor as f64;
    let u = outcome_utility(&state, pw);
    assert!((u - pw * (floor + expected as f64) / (MAX_FLOOR as f64 + 1.0)).abs() < 1e-6);
}

#[test]
fn fight_progress_counts_summoned_monsters() {
    // Slime Boss at 1 HP: killing it removes its 1 HP, but the split adds 22
    // more HP to the fight. The pending children count before they spawn, so
    // progress is the same before and after the split (no spike to 1.0).
    let monsters = vec![make_monster("BGSlimeBoss", "Slime Boss", 1, 0, vec![make_power("BGSplit", 1)])];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    // 1 (boss) + 12 + 5 + 5 total, only the boss's 1 HP removed.
    let expected = 1.0 / 23.0;
    assert!((state.fight_progress() - expected).abs() < 1e-6, "pending split: {}", state.fight_progress());
    state.apply(&Action::EndTurn);
    assert!((state.fight_progress() - expected).abs() < 1e-6, "after split: {}", state.fight_progress());
}

#[test]
fn fight_progress_does_not_count_escaped_hp() {
    let mut monsters = vec![
        make_monster("BGJawWorm", "Jaw Worm", 4, 0, vec![]),
        make_monster("BGLooter", "Looter", 4, 0, vec![]),
    ];
    // The Looter fled at full HP; nothing was damaged.
    monsters[1].state = MonsterState::Dead;
    let state = combat_state_with_monsters(vec![], monsters, 3, 0, vec![]);
    assert_eq!(state.fight_progress(), 0.0);
}

#[test]
fn death_stops_the_drain_before_a_queued_killing_blow() {
    // An HP loss queued ahead of a lethal Strike: the player dies first, the
    // drain stops, and the Strike never lands. d is read from the combat screen,
    // which is still there, and reflects the monster that survived.
    use sts_simulator::mcts_adapter::loss_fight_progress;
    let monsters = vec![make_monster("BGJawWorm", "Jaw Worm", 1, 0, vec![])];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);
    state.hp = 1;
    state.effect_queue.push_back((
        sts_simulator::effects::Effect::LoseHP(1),
        sts_simulator::effects::ResolvedTarget::NoTarget,
    ));
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }),
        "screen: {:?}", state.current_screen());
    assert_eq!(loss_fight_progress(&state), 0.0);
}

fn set_encounter(state: &mut GameState, id: &str) {
    if let Screen::Combat { encounter, .. } = state.current_screen_mut() {
        *encounter = id.to_string();
    }
}

#[test]
fn boss_hp_scale_applies_only_to_boss_encounters() {
    let mut state = combat_state_with_monsters(vec![], vec![], 3, 0, vec![]);
    state.boss_hp_scale = 0.5;
    assert_eq!(state.hp_scale_for("BoardGame:SlimeBoss"), 0.5);
    assert_eq!(state.hp_scale_for("BoardGame:Hexaghost"), 0.5);
    assert_eq!(state.hp_scale_for("BoardGame:Jaw Worm (Easy)"), 1.0);
    assert_eq!(sts_simulator::scale_hp(40, 0.2), 8);
    assert_eq!(sts_simulator::scale_hp(3, 0.1), 1, "never below 1 HP");
}

#[test]
fn boss_hp_scale_shrinks_split_summons() {
    // Slime Boss's split children (12 + 5 + 5) are scaled like the boss: at 0.5
    // they spawn with 6, 3 (2.5 rounded), and 3 HP, and d counts the scaled HP
    // both before and after the split.
    let monsters = vec![make_monster("BGSlimeBoss", "Slime Boss", 1, 0, vec![make_power("BGSplit", 1)])];
    let hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);
    set_encounter(&mut state, "BoardGame:SlimeBoss");
    state.boss_hp_scale = 0.5;
    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    let expected = 1.0 / 13.0;
    assert!((state.fight_progress() - expected).abs() < 1e-6, "pending split: {}", state.fight_progress());
    state.apply(&Action::EndTurn);
    let Screen::Combat { monsters, .. } = state.current_screen() else { panic!("left combat") };
    let spawned: Vec<u16> = monsters.iter()
        .filter(|m| m.state == MonsterState::Alive)
        .map(|m| m.max_hp)
        .collect();
    assert_eq!(spawned, vec![6, 3, 3]);
    assert!((state.fight_progress() - expected).abs() < 1e-6, "after split: {}", state.fight_progress());
}

#[test]
fn sharp_hide_damages_player_on_attack() {
    // BGTheGuardian: SharpHidePower(thornsDamage = 1) — 1 THORNS damage to the
    // player for each Attack played.
    let hand = vec![make_hand_card("BGStrike_R", 1, "ATTACK")];
    let monsters = vec![make_monster("BGTheGuardian", "The Guardian", 40, 0,
        vec![Power { id: "BGSharpHide".to_string(), amount: 1 }])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));

    assert_eq!(state.hp, 9, "Sharp Hide should deal 1 damage to the player");
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].hp, 39, "Strike should deal 1 damage to the Guardian");
    } else {
        panic!("Expected Combat screen");
    }
}

#[test]
fn gremlin_nob_anger_damages_player_on_skill() {
    // BGAngerPower: 1 THORNS damage to the player after each Skill is played.
    let hand = vec![make_hand_card("BGDefend_R", 1, "SKILL")];
    let monsters = vec![make_monster("BGGremlinNob", "Gremlin Nob", 14, 0,
        vec![Power { id: "BGAnger".to_string(), amount: 1 }])];
    let mut state = combat_state_with_monsters(hand, monsters, 3, 0, vec![]);

    state.apply(&play_action("BGDefend_R", 1, "SKILL", 0, None));

    // Defend's 1 block absorbs Anger's 1 thorns damage.
    assert_eq!(state.hp, 10);
    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 0, "Anger's thorns should consume Defend's block");
    } else {
        panic!("Expected Combat screen");
    }
}

/// The Guardian's full cycle with its real move pattern: Whirlwind (2 damage,
/// 5 block) → Fierce Bash, unless its block is broken first, which swaps the
/// Fierce Bash for Close Up (Sharp Hide) → Roll Attack → Twin Slam (+1
/// Strength, Sharp Hide removed) → Whirlwind again.
#[test]
fn guardian_cycles_through_both_modes() {
    let info = sts_simulator::monster_db::lookup("BGTheGuardian").unwrap();
    let mut guardian = make_monster("BGTheGuardian", "The Guardian", 40, 0, vec![]);
    guardian.pattern = info.pattern;
    let mut state = combat_state_with_monsters(vec![], vec![guardian], 3, 0, vec![make_power("Strength", 5)]);
    state.hp = 100;
    state.max_hp = 100;

    let guardian = |s: &GameState| match s.current_screen() {
        Screen::Combat { monsters, .. } => monsters[0].clone(),
        other => panic!("expected combat, got {other:?}"),
    };
    let has_power = |s: &GameState, id: &str| guardian(s).powers.iter().any(|p| p.id == id);
    let strike = |s: &mut GameState| {
        if let Screen::Combat { hand, player_energy, .. } = s.current_screen_mut() {
            *hand = vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }];
            *player_energy = 3;
        }
        s.apply(&play_action("BGStrike_R", 1, "ATTACK", 0, Some(0)));
    };
    let end_turn = |s: &mut GameState| {
        if let Screen::Combat { hand, .. } = s.current_screen_mut() {
            hand.clear();
        }
        s.apply(&Action::EndTurn);
    };

    // Whirlwind: 2 damage and 5 block; Fierce Bash is next.
    assert_eq!(guardian(&state).move_index, 0);
    end_turn(&mut state);
    assert_eq!(state.hp, 98);
    assert_eq!(guardian(&state).block, 5);
    assert_eq!(guardian(&state).move_index, 1);

    // Breaking the block (Strike + 5 Strength = 6) swaps Fierce Bash for Close Up.
    strike(&mut state);
    assert_eq!(guardian(&state).block, 0);
    assert_eq!(guardian(&state).move_index, 2);
    assert_eq!(guardian(&state).intent, "BUFF");

    // Close Up: Sharp Hide; attacking now costs 1 HP.
    end_turn(&mut state);
    assert!(has_power(&state, "BGSharpHide"));
    let hp = state.hp;
    strike(&mut state);
    assert_eq!(state.hp, hp - 1, "Sharp Hide should hit back for 1");

    // Roll Attack: 2 damage.
    let hp = state.hp;
    end_turn(&mut state);
    assert_eq!(state.hp, hp - 2);
    assert_eq!(guardian(&state).move_index, 4);

    // Twin Slam: 4 damage, +1 Strength, Sharp Hide removed, back to Whirlwind.
    let hp = state.hp;
    end_turn(&mut state);
    assert_eq!(state.hp, hp - 4);
    assert!(!has_power(&state, "BGSharpHide"));
    assert!(guardian(&state).powers.iter().any(|p| p.id == "Strength" && p.amount == 1));
    assert_eq!(guardian(&state).move_index, 0);

    // Whirlwind (2 + 1 Strength), then, with the block left alone, Fierce Bash (6 + 1).
    let hp = state.hp;
    end_turn(&mut state);
    assert_eq!(state.hp, hp - 3);
    assert_eq!(guardian(&state).move_index, 1);
    let hp = state.hp;
    end_turn(&mut state);
    assert_eq!(state.hp, hp - 7);
    assert_eq!(guardian(&state).move_index, 0);
}

/// The name of the move a fight's first monster will make next.
fn opening_move(encounter: &str) -> &'static str {
    let state = sts_simulator::mcts_adapter::make_combat_state(1, encounter);
    let Screen::Combat { monsters, .. } = state.current_screen() else { panic!("expected combat") };
    let m = &monsters[0];
    let info = sts_simulator::monster_db::lookup(&m.id).unwrap();
    let idx = sts_simulator::monster_db::resolve_move_index(m.pattern, m.move_index);
    info.moves[idx as usize].name
}

#[test]
fn state_machine_monsters_open_with_their_first_move() {
    // The Guardian opens with Whirlwind (2 damage, 5 block), not Fierce Bash.
    assert_eq!(opening_move("BoardGame:TheGuardian"), "Whirlwind");
    // Lagavulin starts asleep (Ascension 0).
    assert_eq!(opening_move("BoardGame:Lagavulin"), "Sleep");
}

/// (move name, damage, block) of each monster's intended move, and the turn's roll.
fn die_roll_intents(state: &GameState) -> (u8, Vec<(&'static str, i16, i16)>) {
    use sts_simulator::effects::Effect;
    let Screen::Combat { monsters, die_roll, .. } = state.current_screen() else { panic!("expected combat") };
    let intents = monsters.iter().map(|m| {
        let info = sts_simulator::monster_db::lookup(&m.id).unwrap();
        let mv = &info.moves[sts_simulator::monster_db::resolve_move_index(m.pattern, m.move_index) as usize];
        let damage = mv.effects.iter().map(|e| if let Effect::Damage(d) = e { *d } else { 0 }).sum();
        let block = mv.effects.iter().map(|e| if let Effect::MonsterBlock(b) = e { *b as i16 } else { 0 }).sum();
        (mv.name, damage, block)
    }).collect();
    (die_roll.unwrap(), intents)
}

/// Check every monster's intent against `expected(roll)` on the first three turns of many
/// fights, so each roll is seen both at the start of combat and after an End Turn.
fn check_die_roll_intents(encounter: &str, expected: &[&[(&str, i16, i16); 6]], hp: &[u16]) {
    let mut seen = [false; 6];
    for seed in 0..300 {
        let mut state = sts_simulator::mcts_adapter::make_combat_state(seed, encounter);
        let Screen::Combat { monsters, .. } = state.current_screen() else { panic!() };
        assert_eq!(monsters.iter().map(|m| m.max_hp).collect::<Vec<_>>(), hp, "{encounter} HP");
        for _turn in 0..3 {
            if !matches!(state.current_screen(), Screen::Combat { .. }) { break; }
            let (roll, intents) = die_roll_intents(&state);
            seen[roll as usize - 1] = true;
            for (i, intent) in intents.iter().enumerate() {
                let (name, damage, block) = expected[i][roll as usize - 1];
                assert_eq!(*intent, (name, damage, block), "{encounter} monster {i}, roll {roll}");
            }
            state.hp = 99;
            state.apply(&Action::EndTurn);
        }
    }
    assert!(seen.iter().all(|&s| s), "{encounter}: not every roll came up");
}

#[test]
fn die_roll_monsters_use_their_encounter_order() {
    // Rolls 1-2, 3-4, 5-6 pick the behavior string's 1st, 2nd, 3rd letter (BoardGame.java).
    let bellow = ("Bellow", 0, 2);
    let (thrash, chomp) = (("Thrash", 2, 1), ("Chomp", 3, 0));
    let (thrash_m, chomp_m) = (("Thrash", 3, 1), ("Chomp", 4, 0));
    let by3 = |a, b, c| [a, a, b, b, c, c];
    // Easy Jaw Worm "sda" (8 HP); Medium "DAs" (10 HP, Chomp 4, Thrash 3).
    check_die_roll_intents("BoardGame:Jaw Worm (Easy)", &[&by3(bellow, thrash, chomp)], &[8]);
    check_die_roll_intents("BoardGame:Jaw Worm (Medium)", &[&by3(thrash_m, chomp_m, bellow)], &[10]);

    let (strengthen, bite, chomp_l) = (("Strengthen", 0, 0), ("Bite", 1, 0), ("Chomp", 2, 0));
    // Red Louse "S21"; Hard: "S22" (4 HP) and "21S".
    let two_louse = check_first_monster("BoardGame:2 Louse");
    assert_eq!(two_louse.as_slice(), &by3(strengthen, chomp_l, bite)[..]);
    let hard = intents_by_roll("BoardGame:3 Louse (Hard)");
    assert_eq!(hard[0].as_slice(), &by3(strengthen, chomp_l, chomp_l)[..]);
    assert_eq!(hard[2].as_slice(), &by3(chomp_l, bite, strengthen)[..]);

    // Fungi Beasts "21S" and "2S1": Bite 2, Grow 1 (+1 Strength), Strengthen (+2).
    let (fbite, grow, fstr) = (("Bite", 2, 0), ("Grow", 1, 0), ("Strengthen", 0, 0));
    check_die_roll_intents("BoardGame:Fungi Beasts",
        &[&by3(fbite, grow, fstr), &by3(fbite, fstr, grow)], &[5, 5]);

    // Blue Slaver "W3D"; Red Slaver "DV3".
    check_die_roll_intents("BoardGame:Blue Slaver",
        &[&by3(("Rake", 2, 0), ("Sweep", 3, 0), ("Stab", 3, 0))], &[10]);
    check_die_roll_intents("BoardGame:Red Slaver",
        &[&by3(("Entangle", 2, 0), ("Scrape", 2, 0), ("Stab", 3, 0))], &[10]);

    // Sentries "3D" (8 HP), "D3" and "2D" (7 HP): rolls 1-3 the 1st letter, 4-6 the 2nd.
    let (daze, beam2, beam3) = (("Daze", 0, 0), ("Beam", 2, 0), ("Beam", 3, 0));
    let by2 = |a, b| [a, a, a, b, b, b];
    check_die_roll_intents("BoardGame:3 Sentries",
        &[&by2(beam3, daze), &by2(daze, beam3), &by2(beam2, daze)], &[8, 7, 7]);
}

/// Each monster's intent for each roll (1-6), from the first turn of many fights.
fn intents_by_roll(encounter: &str) -> Vec<Vec<(&'static str, i16, i16)>> {
    let mut by_roll: Vec<Option<Vec<(&'static str, i16, i16)>>> = vec![None; 6];
    for seed in 0..300 {
        let state = sts_simulator::mcts_adapter::make_combat_state(seed, encounter);
        let (roll, intents) = die_roll_intents(&state);
        by_roll[roll as usize - 1] = Some(intents);
    }
    let by_roll: Vec<_> = by_roll.into_iter().map(|r| r.expect("every roll comes up")).collect();
    (0..by_roll[0].len()).map(|i| by_roll.iter().map(|r| r[i]).collect()).collect()
}

fn check_first_monster(encounter: &str) -> Vec<(&'static str, i16, i16)> {
    intents_by_roll(encounter).swap_remove(0)
}

#[test]
fn states_loaded_without_move_orders_get_their_encounters_orders() {
    // Translator snapshots carry no move_order: each monster should get its own
    // encounter's order for its slot, not the monster_db default.
    fn strip_move_orders(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => { m.remove("move_order"); m.values_mut().for_each(strip_move_orders); }
            serde_json::Value::Array(a) => a.iter_mut().for_each(strip_move_orders),
            _ => {}
        }
    }
    for encounter in ["BoardGame:Jaw Worm (Medium)", "BoardGame:Fungi Beasts", "BoardGame:3 Sentries",
                      "BoardGame:Blue Slaver", "BoardGame:Red Slaver"] {
        let state = sts_simulator::mcts_adapter::make_combat_state(1, encounter);
        let mut json = serde_json::to_value(&state).unwrap();
        strip_move_orders(&mut json);
        let loaded = GameState::from_json(&json.to_string()).unwrap();
        let slots = sts_simulator::encounter_db::lookup(encounter).unwrap().monsters;
        let (Screen::Combat { monsters: before, .. }, Screen::Combat { monsters: after, .. }) =
            (state.current_screen(), loaded.current_screen()) else { panic!("expected combat") };
        let mut checked = 0;
        for (i, (b, a)) in before.iter().zip(after).enumerate() {
            if let Some(pattern) = slots[i].pattern {
                assert_eq!(a.pattern, pattern, "{encounter} monster {i}");
                assert_eq!(a.pattern, b.pattern, "{encounter} monster {i}");
                checked += 1;
            }
        }
        assert!(checked > 0, "{encounter}: no monster has an encounter order");
    }
}

#[test]
fn turn_one_draws_opening_hand_and_starting_powers_before_die_roll() {
    // Matches the mod (BGTheDieRelic.atTurnStartPostDraw): monster starting
    // powers, StartOfCombat relics, and the opening draw resolve before the
    // turn-1 die roll, so Gambler's Brew decisions see the drawn hand.
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
        ],
        "relics": [],
        "potions": [{"id": "BoardGame:BGGamblersBrew", "name": "Gambler's Brew"}, null, null],
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": [make_monster("BGCultist", "Cultist", 9, 0, vec![])],
            "hand": [], "draw_pile": [], "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 0, "player_powers": [],
            "die_roll": null, "turn": 0
        }
    });
    let mut state = GameState::from_json(&serde_json::to_string(&json).unwrap()).unwrap();
    state.start_combat();

    let Screen::ChoiceSelect { choices, .. } = state.current_screen() else {
        panic!("expected the die-roll choice, got {:?}", state.current_screen());
    };
    let change = choices.iter().position(|(label, _)| label == "Change to 6").unwrap();
    let Some(Screen::Combat { hand, monsters, .. }) = state.screen.iter().rev().nth(1) else { panic!() };
    assert_eq!(hand.len(), 2, "opening hand is drawn before Gambler's Brew choice");
    assert!(monsters[0].powers.iter().any(|p| p.id == "Ritual"),
        "monster starting powers resolve before die roll");

    state.apply(&Action::PickChoice { label: "Change to 6".into(), choice_index: change as u8 });
    let Screen::Combat { hand, monsters, die_roll, .. } = state.current_screen() else { panic!() };
    assert_eq!(*die_roll, Some(6));
    assert_eq!(hand.len(), 2);
    assert!(monsters[0].powers.iter().any(|p| p.id == "Ritual"));
    assert!(state.potions[0].is_none());
}
