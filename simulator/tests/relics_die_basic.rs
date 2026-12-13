//! Batch 3a tests: Loaded Die starter, mod-exact die lock-in, die modifiers
//! (Gambling Chip, The Abacus, Toolbox, Gambler's Brew incl. spent Abacus/Toolbox bug),
//! BGTriggerAnyDieAbilityPower, and all 16 single-mode die relics.

use sts_simulator::{Action, Card, GameState, HandCard, Screen};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

/// Build an unlocked Combat screen with a deterministic `initial_die_roll = roll`
/// so tests can verify exact lock-in behavior for any die face 1..=6.
fn unlocked_combat(
    relics: &[&str],
    potions: Vec<Option<&str>>,
    roll: u8,
    monsters_count: usize,
) -> GameState {
    let relic_json: Vec<_> = relics.iter().map(|id| serde_json::json!({
        "id": id, "name": id, "counter": -1, "clickable": false, "pulsing": false
    })).collect();
    let potion_json: Vec<_> = potions.iter().map(|p| match p {
        Some(id) => serde_json::json!({"id": id, "name": id}),
        None => serde_json::Value::Null,
    }).collect();
    let monsters: Vec<_> = (0..monsters_count).map(|i| serde_json::json!({
        "id": "BGJawWorm", "name": format!("Jaw Worm {}", i), "hp": 10, "max_hp": 10,
        "block": 0, "intent": "BUFF", "damage": null, "hits": 1,
        "powers": [], "state": "alive"
    })).collect();
    let draw_pile: Vec<_> = (0..6).map(|_| make_card("BGStrike_R", 1, "ATTACK")).collect();
    let hand = vec![
        HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
        HandCard { card: make_card("BGBody Slam", 1, "ATTACK"), cost_override: None },
    ];
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": draw_pile,
        "relics": relic_json,
        "potions": potion_json,
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": draw_pile,
            "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 3, "player_powers": [],
            "die_roll": roll,
            "initial_die_roll": roll,
            "die_locked": false,
            "turn": 1
        }
    });
    GameState::from_json(&json.to_string()).unwrap()
}

#[test]
fn new_ironclad_game_starts_with_loaded_die_and_burning_blood() {
    let state = GameState::new_ironclad_game(42);
    assert!(state.has_relic("BoardGame:BGTheDieRelic"));
    assert!(state.has_relic("BoardGame:BurningBlood"));
}

#[test]
fn no_modifiers_auto_locks_in_at_turn_start() {
    // TheDie.roll(): immediately queues BGLockInRollAction when no modifier is available.
    let mut state = unlocked_combat(&["BoardGame:BGTheDieRelic"], vec![None, None], 1, 1);
    state.start_combat();
    let Screen::Combat { die_locked, die_roll, .. } = state.current_screen() else { panic!() };
    assert!(*die_locked);
    assert!(die_roll.is_some());
    assert!(!state.available_actions().iter().any(|a| matches!(a, Action::LockInDie { .. })));
}

#[test]
fn loaded_die_four_five_blocks_and_six_grants_wildcard_power() {
    let brew = vec![Some("BoardGame:BGGamblersBrew"), None];
    // Roll 4 and 5: immediate 1 Block.
    for roll in [4, 5] {
        let mut s = unlocked_combat(&["BoardGame:BGTheDieRelic"], brew.clone(), roll, 1);
        s.apply(&Action::LockInDie { roll });
        let Screen::Combat { player_block, player_powers, .. } = s.current_screen() else { panic!() };
        assert_eq!(*player_block, 1, "Loaded Die roll {roll} grants 1 Block");
        assert!(player_powers.is_empty());
    }

    // Roll 6: grants BGTriggerAnyDieAbilityPower; right-clicking Loaded Die gives 1 Block
    // immediately (so Body Slam sees it!).
    let mut s_click = unlocked_combat(&["BoardGame:BGTheDieRelic"], brew.clone(), 6, 1);
    s_click.apply(&Action::LockInDie { roll: 6 });
    assert!(matches!(s_click.current_screen(), Screen::Combat { player_block: 0, .. }));
    assert!(s_click.available_actions().contains(&Action::UseRelic {
        relic_index: 0,
        relic_id: "BoardGame:BGTheDieRelic".into(),
        clickable_index: 0,
    }));
    s_click.apply(&Action::UseRelic { relic_index: 0, relic_id: "BoardGame:BGTheDieRelic".into(), clickable_index: 0 });
    s_click.apply(&Action::PlayCard {
        card: make_card("BGBody Slam", 1, "ATTACK"),
        hand_index: 1,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { monsters, player_block, .. } = s_click.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 9, "Body Slam deals 1 dmg when Loaded Die clicked first");
    assert_eq!(*player_block, 1);

    // Playing Body Slam BEFORE clicking Loaded Die:
    // BGTriggerAnyDieAbilityPower.onAboutToUseCard (patches/BGAboutToUseCard.Patch2) runs in
    // CardQueueItem constructor and resolves RemoveSpecificPowerAction BEFORE card.use(),
    // so the fallback 1 Block is in place before Body Slam computes damage (deals 1 dmg).
    let mut s_play = unlocked_combat(&["BoardGame:BGTheDieRelic"], brew.clone(), 6, 1);
    s_play.apply(&Action::LockInDie { roll: 6 });
    s_play.apply(&Action::PlayCard {
        card: make_card("BGBody Slam", 1, "ATTACK"),
        hand_index: 1,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { monsters, player_block, player_powers, .. } = s_play.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 9, "BGTriggerAnyDieAbilityPower fallback 1 Block must resolve before Body Slam");
    assert_eq!(*player_block, 1, "fallback 1 Block applied before card");
    assert!(!player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));

    // Ending turn without clicking triggers fallback 1 Block (BGTriggerAnyDieAbilityPower.atEndOfTurn)
    // BEFORE enemy attacks, blocking 1 damage from Jaw Worm's 3-dmg attack (10 -> 8 HP instead of 7).
    let mut s_end = unlocked_combat(&["BoardGame:BGTheDieRelic"], brew, 6, 1);
    if let Screen::Combat { monsters, .. } = s_end.current_screen_mut() {
        monsters[0].intent = "ATTACK".into();
        monsters[0].damage = Some(3);
        monsters[0].move_index = 0; // Jaw Worm move 0 is Chomp (3 dmg)
    }
    s_end.apply(&Action::LockInDie { roll: 6 });
    s_end.apply(&Action::EndTurn);
    assert_eq!(s_end.hp, 8, "BGTriggerAnyDieAbilityPower atEndOfTurn fallback 1 Block absorbs 1 of 3 dmg");
}

#[test]
fn loaded_die_roll_six_can_trigger_another_die_relic() {
    let mut s = unlocked_combat(
        &["BoardGame:BGTheDieRelic", "BGSundial", "BGCaptainsWheel"],
        vec![Some("BoardGame:BGGamblersBrew"), None],
        6,
        1,
    );
    s.apply(&Action::LockInDie { roll: 6 });
    // Right-click Sundial to gain 2 Energy instead of Loaded Die's 1 Block
    s.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGSundial".into(), clickable_index: 1 });
    let Screen::Combat { player_energy, player_block, player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(*player_energy, 5);
    assert_eq!(*player_block, 0, "doNotActivateOnRemove prevents Loaded Die fallback");
    assert!(player_powers.is_empty());
}

#[test]
fn gambling_chip_abacus_toolbox_and_spent_abacus_gamblers_brew_mod_bug() {
    // 1. Abacus wraps 6 -> 1 and consumes once-per-combat use
    let mut s = unlocked_combat(&["BGTheAbacus", "BGNecronomicon"], vec![None, None], 6, 1);
    assert_eq!(s.relic_effective_counter(0), 1.0);
    let locks: Vec<u8> = s.available_actions().into_iter()
        .filter_map(|a| match a { Action::LockInDie { roll } => Some(roll), _ => None })
        .collect();
    assert_eq!(locks, vec![1, 6]);
    s.apply(&Action::LockInDie { roll: 1 });
    assert_eq!(s.relic_effective_counter(0), 0.0, "Abacus spent this combat");
    let Screen::Combat { die_roll, player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(*die_roll, Some(1));
    assert!(player_powers.iter().any(|p| p.id == "BGDoubleAttack"));

    // 2. Toolbox wraps 1 -> 6
    let mut s = unlocked_combat(&["BGToolbox", "BGInkBottle"], vec![None, None], 1, 1);
    let locks: Vec<u8> = s.available_actions().into_iter()
        .filter_map(|a| match a { Action::LockInDie { roll } => Some(roll), _ => None })
        .collect();
    assert_eq!(locks, vec![1, 6]);
    s.apply(&Action::LockInDie { roll: 6 });
    assert_eq!(s.relic_effective_counter(0), 0.0);
    let Screen::Combat { hand, .. } = s.current_screen() else { panic!() };
    assert_eq!(hand.len(), 3, "Ink Bottle drew 1 on roll 6");

    // 3. Gambling Chip rerolls once and marks used (auto-locks if no other modifiers)
    let mut s = unlocked_combat(&["BGGambling Chip"], vec![None, None], 2, 1);
    assert_eq!(s.relic_effective_counter(0), 1.0);
    s.apply(&Action::UseRelic { relic_index: 0, relic_id: "BGGambling Chip".into(), clickable_index: 0 });
    assert_eq!(s.relic_effective_counter(0), 0.0);
    let Screen::Combat { die_locked, .. } = s.current_screen() else { panic!() };
    assert!(*die_locked, "auto-locks after Gambling Chip when no other modifiers remain");

    // 4. Mod exact behavior (BGTheDieRelic.lockRollAndActivateDieRelics):
    //    A SPENT Abacus still sets relicWasUsed = true when locking in initial + 1
    //    via Gambler's Brew, so Gambler's Brew is NOT consumed!
    let mut s = unlocked_combat(
        &["BGTheAbacus"],
        vec![Some("BoardGame:BGGamblersBrew"), None],
        3,
        1,
    );
    // Spend Abacus on turn 1 (3 -> 4)
    s.apply(&Action::LockInDie { roll: 4 });
    assert_eq!(s.relic_effective_counter(0), 0.0);
    assert!(s.potions[0].is_some(), "Abacus used, not Gambler's Brew");
    // Next turn: Gambler's Brew leaves die unlocked; pick initial + 1
    s.apply(&Action::EndTurn);
    let initial = match s.current_screen() {
        Screen::Combat { initial_die_roll: Some(r), die_locked: false, .. } => *r,
        other => panic!("Expected unlocked combat, got {:?}", other),
    };
    let plus_one = (initial % 6) + 1;
    s.apply(&Action::LockInDie { roll: plus_one });
    assert!(s.potions[0].is_some(),
        "Mod exact: spent Abacus makes Gambler's Brew free on initial+1");
    // Picking initial + 2 DOES consume Gambler's Brew
    s.apply(&Action::EndTurn);
    let initial2 = match s.current_screen() {
        Screen::Combat { initial_die_roll: Some(r), die_locked: false, .. } => *r,
        other => panic!("Expected unlocked combat, got {:?}", other),
    };
    let plus_two = ((initial2 + 1) % 6) + 1;
    s.apply(&Action::LockInDie { roll: plus_two });
    assert!(s.potions[0].is_none(), "Gambler's Brew consumed on initial+2");
}

#[test]
fn necronomicon_forced_lock_in_applies_to_next_attack_like_mod() {
    // BGNecronomicon.java comment: if player plays an Attack BEFORE locking in roll 1,
    // BGDoubleAttack activates after that first attack, applying to the NEXT attack.
    let mut s = unlocked_combat(&["BGTheAbacus", "BGNecronomicon"], vec![None, None], 1, 1);
    s.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { monsters, player_powers, die_locked, .. } = s.current_screen() else { panic!() };
    assert!(*die_locked);
    assert_eq!(monsters[0].hp, 9, "First Strike only hit once");
    assert!(player_powers.iter().any(|p| p.id == "BGDoubleAttack"),
        "BGDoubleAttack queued for next attack");
}

#[test]
fn all_sixteen_single_mode_die_relics_fire_on_exact_faces() {
    let brew = vec![Some("BoardGame:BGGamblersBrew")];
    // Captain's Wheel [3] -> 3 Block
    let mut s = unlocked_combat(&["BGCaptainsWheel"], brew.clone(), 3, 1);
    s.apply(&Action::LockInDie { roll: 3 });
    assert!(matches!(s.current_screen(), Screen::Combat { player_block: 3, .. }));

    // Happy Flower [3, 4] -> +1 Energy
    for r in [3, 4] {
        let mut s = unlocked_combat(&["BGHappy Flower"], brew.clone(), r, 1);
        s.apply(&Action::LockInDie { roll: r });
        assert!(matches!(s.current_screen(), Screen::Combat { player_energy: 4, .. }));
    }

    // Horn Cleat [1, 2] -> 1 Block
    for r in [1, 2] {
        let mut s = unlocked_combat(&["BGHornCleat"], brew.clone(), r, 1);
        s.apply(&Action::LockInDie { roll: r });
        assert!(matches!(s.current_screen(), Screen::Combat { player_block: 1, .. }));
    }

    // Incense Burner [6] -> BGIntangible(1); if player already took damage this turn, amount is 0!
    let mut s = unlocked_combat(&["BGIncense Burner"], brew.clone(), 6, 1);
    s.apply(&Action::LockInDie { roll: 6 });
    let Screen::Combat { player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(player_powers.iter().find(|p| p.id == "BGIntangible").map(|p| p.amount), Some(1));

    let mut s_hurt = unlocked_combat(&["BGIncense Burner"], brew.clone(), 6, 1);
    if let Screen::Combat { took_damage_this_turn, .. } = s_hurt.current_screen_mut() {
        *took_damage_this_turn = true;
    }
    s_hurt.apply(&Action::LockInDie { roll: 6 });
    let Screen::Combat { player_powers, .. } = s_hurt.current_screen() else { panic!() };
    assert_eq!(player_powers.iter().find(|p| p.id == "BGIntangible").map(|p| p.amount), Some(0),
        "BGInvinciblePlayerPower starts at 0 if player already took damage this turn");

    // Ink Bottle [5, 6] -> Draw 1
    for r in [5, 6] {
        let mut s = unlocked_combat(&["BGInkBottle"], brew.clone(), r, 1);
        s.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { hand, .. } = s.current_screen() else { panic!() };
        assert_eq!(hand.len(), 3);
    }

    // Mercury Hourglass [1, 2] -> 1 THORNS dmg to all enemies
    for r in [1, 2] {
        let mut s = unlocked_combat(&["BGMercury Hourglass"], brew.clone(), r, 2);
        s.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
        assert_eq!((monsters[0].hp, monsters[1].hp), (9, 9));
    }

    // Oddly Smooth Stone [4] -> 2 Block
    let mut s = unlocked_combat(&["BGOddly Smooth Stone"], brew.clone(), 4, 1);
    s.apply(&Action::LockInDie { roll: 4 });
    assert!(matches!(s.current_screen(), Screen::Combat { player_block: 2, .. }));

    // Pen Nib [5] -> 1 BGVulnerable (target select with 2 enemies)
    let mut s = unlocked_combat(&["BGPen Nib"], brew.clone(), 5, 2);
    s.apply(&Action::LockInDie { roll: 5 });
    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));
    s.apply(&Action::PickTarget {
        reason: sts_simulator::TargetReason::Pending,
        target_index: 1,
        target_name: "Jaw Worm 1".into(),
    });
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[1].powers.iter().find(|p| p.id == "BGVulnerable").map(|p| p.amount), Some(1));

    // Pocketwatch [3] -> Draw 3
    let mut s = unlocked_combat(&["BGPocketwatch"], brew.clone(), 3, 1);
    s.apply(&Action::LockInDie { roll: 3 });
    let Screen::Combat { hand, .. } = s.current_screen() else { panic!() };
    assert_eq!(hand.len(), 5);

    // Red Mask [5, 6] -> 1 BGWeakened
    for r in [5, 6] {
        let mut s = unlocked_combat(&["BGRedMask"], brew.clone(), r, 1);
        s.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
        assert_eq!(monsters[0].powers.iter().find(|p| p.id == "BGWeakened").map(|p| p.amount), Some(1));
    }

    // Stone Calendar [4] -> 4 THORNS dmg
    let mut s = unlocked_combat(&["BGStoneCalendar"], brew.clone(), 4, 1);
    s.apply(&Action::LockInDie { roll: 4 });
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 6);

    // Sundial [2] -> +2 Energy
    let mut s = unlocked_combat(&["BGSundial"], brew.clone(), 2, 1);
    s.apply(&Action::LockInDie { roll: 2 });
    assert!(matches!(s.current_screen(), Screen::Combat { player_energy: 5, .. }));

    // The Boot [4, 5, 6] -> 1 THORNS dmg
    for r in [4, 5, 6] {
        let mut s = unlocked_combat(&["BGTheBoot"], brew.clone(), r, 1);
        s.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
        assert_eq!(monsters[0].hp, 9);
    }

    // Tungsten Rod [5] -> 3 Block
    let mut s = unlocked_combat(&["BGTungstenRod"], brew.clone(), 5, 1);
    s.apply(&Action::LockInDie { roll: 5 });
    assert!(matches!(s.current_screen(), Screen::Combat { player_block: 3, .. }));

    // Vajra [2] -> +1 temp Strength
    let mut s = unlocked_combat(&["BGVajra"], brew, 2, 1);
    s.apply(&Action::LockInDie { roll: 2 });
    let Screen::Combat { player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1));
    assert_eq!(player_powers.iter().find(|p| p.id == "LoseStrength").map(|p| p.amount), Some(1));
}

#[test]
fn unlocked_combat_and_wildcard_power_round_trip_through_json_and_keep_post_combat_key_invariant() {
    let mut s = unlocked_combat(
        &["BoardGame:BGTheDieRelic", "BGTheAbacus", "BGGambling Chip"],
        vec![None],
        5,
        1,
    );
    let key_before = s.post_combat_key();
    let json = serde_json::to_string(&s).unwrap();
    let restored = GameState::from_json(&json).unwrap();
    assert_eq!(s.available_actions(), restored.available_actions());

    // Spend Abacus (5 -> 6 -> grants BGTriggerAnyDieAbilityPower)
    s.apply(&Action::LockInDie { roll: 6 });
    assert_eq!(s.post_combat_key(), key_before,
        "spending combat die modifier must not change post_combat_key");

    let json2 = serde_json::to_string(&s).unwrap();
    let restored2 = GameState::from_json(&json2).unwrap();
    assert_eq!(s.available_actions(), restored2.available_actions());

    // post_combat_state resets combat-only relic uses (returns persistent counter = -1)
    let post = s.post_combat_state(8).unwrap();
    assert_eq!(post.relic_effective_counter(1), -1.0);
}

#[test]
fn end_turn_while_unlocked_with_targeted_die_relic_still_ends_turn() {
    // BGTheDieRelic.onPlayerEndTurn: force-locks roll and queues TargetSelect for Pen Nib /
    // Red Mask (2 monsters); the debuff MUST land BEFORE monsters attack and the turn MUST end.
    let mut s = unlocked_combat(
        &["BoardGame:BGTheDieRelic", "BGPen Nib"],
        vec![Some("BoardGame:BGGamblersBrew"), None],
        5,
        2,
    );
    s.apply(&Action::EndTurn);
    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));

    s.apply(&Action::PickTarget {
        reason: sts_simulator::TargetReason::Pending,
        target_index: 1,
        target_name: "Jaw Worm 1".into(),
    });
    let Screen::Combat { turn, monsters, hand, .. } = s.current_screen() else {
        panic!("expected Combat after PickTarget, got {:?}", s.current_screen());
    };
    assert_eq!(*turn, 2, "EndTurn must advance to turn 2 after targeted die relic resolves");
    assert_eq!(
        monsters[1].powers.iter().find(|p| p.id == "BGVulnerable").map(|p| p.amount),
        Some(1),
        "Pen Nib must have applied BGVulnerable to target 1"
    );
    assert_eq!(hand.len(), 5, "Turn 2 hand must have been drawn");

    // Also verify with Red Mask (roll 5 -> BGWeakened) on an attacking Jaw Worm (3 dmg -> 2 dmg)
    // that the targeted die relic resolves BEFORE the monster attacks on that turn!
    let mut s2 = unlocked_combat(
        &["BGRedMask"],
        vec![Some("BoardGame:BGGamblersBrew"), None],
        5,
        2,
    );
    if let Screen::Combat { monsters, .. } = s2.current_screen_mut() {
        monsters[0].intent = "ATTACK".into();
        monsters[0].damage = Some(3);
        monsters[0].move_index = 0; // Chomp (3 dmg; 2 dmg while Weak)
        monsters[1].move_index = 2; // Bellow (non-attack)
    }
    let hp_before = s2.hp;
    s2.apply(&Action::EndTurn);
    assert!(matches!(s2.current_screen(), Screen::TargetSelect { .. }));
    s2.apply(&Action::PickTarget {
        reason: sts_simulator::TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm 0".into(),
    });
    assert_eq!(s2.hp, hp_before - 2, "Red Mask Weak must apply BEFORE monster 0 attacks (3 -> 2 dmg)");
    let Screen::Combat { turn, monsters, .. } = s2.current_screen() else { panic!() };
    assert_eq!(*turn, 2);
    assert!(monsters[0].powers.iter().all(|p| p.id != "BGWeakened"), "Weak consumed by monster 0's attack");
}

#[test]
fn use_potion_while_unlocked_fires_die_relics_after_potion() {
    // Vanilla PotionPopUp: AbstractPotion.use() runs FIRST, then BGTheDieRelic.onUsePotion
    // force-locks and runs die relics AFTER.
    // Case A: Fire Potion (4 dmg) + Stone Calendar (roll 4 -> 4 dmg) against a 4-HP monster
    // and a 10-HP monster: Fire Potion kills monster 0 first, so Stone Calendar auto-hits monster 1!
    let mut s = unlocked_combat(
        &["BGStoneCalendar"],
        vec![Some("BoardGame:BGFire Potion"), Some("BoardGame:BGGamblersBrew")],
        4,
        2,
    );
    if let Screen::Combat { monsters, .. } = s.current_screen_mut() {
        monsters[0].hp = 4;
        monsters[0].max_hp = 4;
    }
    s.apply(&Action::UsePotion { slot: 0, label: "Fire Potion".into() });
    // TargetSelect must be for Fire Potion FIRST (not Stone Calendar).
    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));
    s.apply(&Action::PickTarget {
        reason: sts_simulator::TargetReason::Pending,
        target_index: 0,
        target_name: "Jaw Worm 0".into(),
    });
    // Monster 0 died to Fire Potion; Stone Calendar runs AFTER and auto-targets monster 1 (10 -> 6 HP).
    let Screen::Combat { monsters, die_locked, .. } = s.current_screen() else {
        panic!("expected Combat (Stone Calendar should auto-target sole survivor), got {:?}", s.current_screen());
    };
    assert!(*die_locked);
    assert_eq!(monsters[0].state, sts_simulator::MonsterState::Dead);
    assert_eq!(monsters[1].hp, 6, "Stone Calendar must fire AFTER Fire Potion killed monster 0");

    // Case B: Swift Potion (Draw 3) + Ink Bottle (roll 5 -> Draw 1):
    // Verify Swift Potion draws first, then Ink Bottle draws 4th card (draw order preserved).
    let mut s2 = unlocked_combat(
        &["BGInkBottle"],
        vec![Some("BoardGame:BGSwift Potion"), Some("BoardGame:BGGamblersBrew")],
        5,
        1,
    );
    if let Screen::Combat { hand, draw_pile, .. } = s2.current_screen_mut() {
        hand.clear();
        // Top of draw_pile is the last element (pop()).
        draw_pile.clear();
        draw_pile.push(make_card("BGBash", 2, "ATTACK")); // 4th drawn (Ink Bottle)
        draw_pile.push(make_card("BGDefend_R", 1, "SKILL")); // 3rd drawn
        draw_pile.push(make_card("BGDefend_R", 1, "SKILL")); // 2nd drawn
        draw_pile.push(make_card("BGStrike_R", 1, "ATTACK")); // 1st drawn
    }
    s2.apply(&Action::UsePotion { slot: 0, label: "Swift Potion".into() });
    let Screen::Combat { hand, die_locked, .. } = s2.current_screen() else { panic!() };
    assert!(*die_locked);
    assert_eq!(hand.len(), 4);
    assert_eq!(hand[0].card.id, "BGStrike_R");
    assert_eq!(hand[3].card.id, "BGBash", "Ink Bottle must draw 4th after Swift Potion's 3 draws");
}

#[test]
fn discarding_only_gamblers_brew_hides_lock_in_and_only_allows_forced_lock() {
    // LockInRollButton.update(): hides LockInRollButton once playerHasAnyDieChangingAbilities()
    // is false, so discarding the only Gambler's Brew removes LockInDie; playing a card on
    // roll 6 performs a forced lock (1 Block, no BGTriggerAnyDieAbilityPower).
    let mut s = unlocked_combat(
        &["BoardGame:BGTheDieRelic", "BGSundial"],
        vec![Some("BoardGame:BGGamblersBrew"), None],
        6,
        1,
    );
    assert!(s.available_actions().contains(&Action::LockInDie { roll: 6 }));

    s.apply(&Action::DiscardPotion { slot: 0 });
    assert!(
        !s.available_actions().iter().any(|a| matches!(a, Action::LockInDie { .. })),
        "LockInDie must not be offered once no die-changing abilities remain"
    );

    // Playing Body Slam force-locks roll 6 -> immediate 1 Block (no wildcard power!) -> deals 1 dmg.
    s.apply(&Action::PlayCard {
        card: make_card("BGBody Slam", 1, "ATTACK"),
        hand_index: 1,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { monsters, player_block, player_powers, die_locked, .. } = s.current_screen() else {
        panic!();
    };
    assert!(*die_locked);
    assert_eq!(*player_block, 1);
    assert_eq!(monsters[0].hp, 9, "Forced roll-6 fallback 1 Block resolves before Body Slam");
    assert!(!player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));
}

#[test]
fn lose_hp_respects_bg_intangible_cap() {
    // BGInvinciblePlayerPower.InvincibleDecrementBlockPatch caps ALL damage types including
    // HP_LOSS (LoseHPAction: BGOffering, BGRupture, BGCombust, BGImmolate).
    let mut s = unlocked_combat(
        &["BGIncense Burner"],
        vec![Some("BoardGame:BGGamblersBrew")],
        6,
        1,
    );
    s.apply(&Action::LockInDie { roll: 6 });
    if let Screen::Combat { hand, .. } = s.current_screen_mut() {
        hand.push(HandCard { card: make_card("BGOffering", 0, "SKILL"), cost_override: None });
    }
    let offering_idx = match s.current_screen() {
        Screen::Combat { hand, .. } => hand.len() - 1,
        _ => panic!(),
    };
    let hp_before = s.hp;
    // BGOffering deals 2 HP_LOSS -> capped to 1 by BGIntangible(1), dropping BGIntangible to 0.
    s.apply(&Action::PlayCard {
        card: make_card("BGOffering", 0, "SKILL"),
        hand_index: offering_idx as u8,
        target_index: None,
        target_name: None,
    });
    assert_eq!(s.hp, hp_before - 1, "BGIntangible(1) must cap BGOffering's 2 HP loss to 1");
    let Screen::Combat { player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(
        player_powers.iter().find(|p| p.id == "BGIntangible").map(|p| p.amount),
        Some(0),
        "BGIntangible stays at 0 (not removed) after absorbing 1 HP loss"
    );

    // A second HP_LOSS (BGOffering again) while BGIntangible is 0 loses 0 HP!
    if let Screen::Combat { hand, .. } = s.current_screen_mut() {
        hand.push(HandCard { card: make_card("BGOffering", 0, "SKILL"), cost_override: None });
    }
    let offering_idx2 = match s.current_screen() {
        Screen::Combat { hand, .. } => hand.len() - 1,
        _ => panic!(),
    };
    s.apply(&Action::PlayCard {
        card: make_card("BGOffering", 0, "SKILL"),
        hand_index: offering_idx2 as u8,
        target_index: None,
        target_name: None,
    });
    assert_eq!(s.hp, hp_before - 1, "BGIntangible(0) must block subsequent HP loss completely");
}

#[test]
fn fairy_potion_revive_during_monster_turns_and_end_player_turn_preserves_transition() {
    // BGFairyPotion.BGFairyPotionPlayerDamagePatch: revives immediately to 2 HP without
    // clearing remaining monster attacks or StartPlayerTurn.
    // Case A: Single Jaw Worm dealing 3 dmg to 1-HP player -> revives to 2 HP, advances to Turn 2.
    let mut s1 = unlocked_combat(&[], vec![Some("BoardGame:BGFairyPotion"), None], 1, 1);
    s1.hp = 1;
    if let Screen::Combat { die_locked, monsters, .. } = s1.current_screen_mut() {
        *die_locked = true;
        monsters[0].intent = "ATTACK".into();
        monsters[0].damage = Some(3);
        monsters[0].move_index = 0;
    }
    s1.apply(&Action::EndTurn);
    assert_eq!(s1.hp, 2);
    assert!(s1.potions[0].is_none());
    let Screen::Combat { turn, hand, player_energy, die_roll, .. } = s1.current_screen() else { panic!() };
    assert_eq!(*turn, 2, "Fairy revive must still advance to turn 2");
    assert_eq!(hand.len(), 5, "Turn 2 hand must be drawn after Fairy revive");
    assert_eq!(*player_energy, 3);
    assert!(die_roll.is_some());

    // Case B: 2 Jaw Worms attacking 3 each at 1 HP with 1 Fairy Potion ->
    // Jaw Worm 0 revives player to 2 HP, Jaw Worm 1 STILL hits for 3 -> GameOver (mod rule:
    // BGFairyPotion does NOT protect from subsequent hits).
    let mut s2 = unlocked_combat(&[], vec![Some("BoardGame:BGFairyPotion"), None], 1, 2);
    s2.hp = 1;
    if let Screen::Combat { die_locked, monsters, .. } = s2.current_screen_mut() {
        *die_locked = true;
        for m in monsters.iter_mut() {
            m.intent = "ATTACK".into();
            m.damage = Some(3);
            m.move_index = 0;
        }
    }
    s2.apply(&Action::EndTurn);
    assert!(matches!(s2.current_screen(), Screen::GameOver { victory: false }),
        "Second Jaw Worm must still attack after Fairy Potion revived player to 2 HP");

    // Case C: Burn in hand kills 1-HP player during EndPlayerTurn -> Fairy revives to 2 HP,
    // then Cultist STILL attacks for 1 dmg during RunMonsterTurns -> Turn 2 at 1 HP!
    let mut s3 = unlocked_combat(&[], vec![Some("BoardGame:BGFairyPotion"), None], 1, 1);
    s3.hp = 1;
    if let Screen::Combat { die_locked, hand, monsters, .. } = s3.current_screen_mut() {
        *die_locked = true;
        hand.push(HandCard { card: make_card("BGBurn", -2, "STATUS"), cost_override: None });
        monsters[0].id = "BGCultist".into();
        monsters[0].intent = "ATTACK".into();
        monsters[0].damage = Some(1);
        monsters[0].move_index = 0; // Cultist move 0 is Incantation/Dark Strike 1 dmg
    }
    s3.apply(&Action::EndTurn);
    assert_eq!(s3.hp, 1, "Burn revives to 2 HP, then Cultist hits for 1 -> 1 HP");
    let Screen::Combat { turn, hand, player_energy, .. } = s3.current_screen() else { panic!() };
    assert_eq!(*turn, 2);
    assert_eq!(hand.len(), 5);
    assert_eq!(*player_energy, 3);
}

#[test]
fn monster_death_during_end_player_turn_resolves_before_monster_turns() {
    // BGCombust kills a 1-HP BGFungiBeast (with BGSporeCloud) during EndPlayerTurn while
    // a Jaw Worm attacks for 3 dmg. MonsterDeath must run BEFORE RunMonsterTurns so
    // SporeCloud's BGVulnerable doubles Jaw Worm's attack (3 -> 6 dmg, consuming Vuln).
    let mut s = unlocked_combat(&[], vec![None, None], 1, 2);
    s.hp = 10;
    if let Screen::Combat { die_locked, player_powers, monsters, .. } = s.current_screen_mut() {
        *die_locked = true;
        player_powers.push(sts_simulator::Power { id: "BGCombust".into(), amount: 1 });
        // Monster 0: 1-HP Fungi Beast with Spore Cloud
        monsters[0].id = "BGFungiBeast".into();
        monsters[0].hp = 1;
        monsters[0].max_hp = 5;
        monsters[0].powers.push(sts_simulator::Power { id: "BGSporeCloud".into(), amount: 1 });
        // Monster 1: Jaw Worm attacking for 3 dmg
        monsters[1].intent = "ATTACK".into();
        monsters[1].damage = Some(3);
        monsters[1].move_index = 0;
    }
    s.apply(&Action::EndTurn);
    // Combust kills Fungi Beast -> SporeCloud gives Vulnerable ->
    // Jaw Worm deals 3 * 2 = 6 dmg (10 -> 4 HP) and consumes Vulnerable!
    assert_eq!(s.hp, 4, "SporeCloud Vulnerable must apply BEFORE Jaw Worm attacks (10 - 6 = 4)");
    let Screen::Combat { turn, player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(*turn, 2);
    assert!(
        player_powers.iter().all(|p| p.id != "BGVulnerable"),
        "Vulnerable from SporeCloud must already have been consumed by Jaw Worm's attack"
    );
}
