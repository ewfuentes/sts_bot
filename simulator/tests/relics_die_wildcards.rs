//! Batch 3b tests: 6 wildcard & multi-mode die relics (Dolly's Mirror, Nilry's Codex,
//! Duality, Gremlin Horn, Snecko Eye, Charon's Ashes), BGTrigger2DieAbilityPower,
//! BGTriggerCharonsAshesPower, activation priorities, fallbacks, and HandSelect serde.

use sts_simulator::{Action, Card, GameState, HandCard, Power, Screen};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn unlocked_combat(
    relics: &[&str],
    roll: u8,
    monsters_count: usize,
) -> GameState {
    let relic_json: Vec<_> = relics.iter().map(|id| serde_json::json!({
        "id": id, "name": id, "counter": -1, "clickable": false, "pulsing": false
    })).collect();
    let monsters: Vec<_> = (0..monsters_count).map(|i| serde_json::json!({
        "id": "BGJawWorm", "name": format!("Jaw Worm {}", i), "hp": 10, "max_hp": 10,
        "block": 0, "intent": "BUFF", "damage": null, "hits": 1,
        "powers": [], "state": "alive"
    })).collect();
    let draw_pile: Vec<_> = (0..6).map(|_| make_card("BGStrike_R", 1, "ATTACK")).collect();
    let hand = vec![
        HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
        HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None },
    ];
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": draw_pile,
        "relics": relic_json,
        "potions": [{"id": "BoardGame:BGGamblersBrew", "name": "Gambler's Brew"}, null],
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
fn dollys_mirror_roll_one_grants_wildcard_and_cannot_copy_itself() {
    // BGDollysMirror.checkDieAbility: roll 1 -> BGTriggerAnyDieAbilityPower;
    // BGDollysMirror.onRightClick is a no-op (cannot copy itself).
    let mut s = unlocked_combat(&["BoardGame:BGTheDieRelic", "BGDollysMirror", "BGSundial"], 1, 1);
    s.apply(&Action::LockInDie { roll: 1 });
    let Screen::Combat { player_powers, .. } = s.current_screen() else { panic!() };
    assert!(player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));

    let actions = s.available_actions();
    assert!(
        !actions.iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGDollysMirror")),
        "Dolly's Mirror cannot be right-clicked to copy itself"
    );
    assert!(actions.contains(&Action::UseRelic { relic_index: 2, relic_id: "BGSundial".into(), clickable_index: 2 }));

    s.apply(&Action::UseRelic { relic_index: 2, relic_id: "BGSundial".into(), clickable_index: 2 });
    let Screen::Combat { player_energy, player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(*player_energy, 5, "Dolly's Mirror copying Sundial grants +2 Energy");
    assert!(player_powers.is_empty());

    // Forced lock-in on roll 1 resolves directly to Loaded Die's 1 Block fallback.
    let mut s_forced = unlocked_combat(&["BoardGame:BGTheDieRelic", "BGDollysMirror"], 1, 1);
    s_forced.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { player_block, player_powers, .. } = s_forced.current_screen() else { panic!() };
    assert_eq!(*player_block, 1, "Forced roll 1 with Dolly's Mirror resolves to Loaded Die's 1 Block");
    assert!(player_powers.is_empty());
}

#[test]
fn nilrys_codex_roll_two_draws_and_roll_four_triggers_only_nilrys_compatible_relics_with_fallback() {
    // Roll 2 -> Draw 1.
    let mut s2 = unlocked_combat(&["BGNilry's Codex"], 2, 1);
    s2.apply(&Action::LockInDie { roll: 2 });
    let Screen::Combat { hand, .. } = s2.current_screen() else { panic!() };
    assert_eq!(hand.len(), 3, "Nilry's Codex roll 2 draws 1 card");

    // Roll 4 -> BGTrigger2DieAbilityPower; only NilrysCodexCompatible relics offered (NOT Captain's Wheel/Loaded Die!).
    let mut s4 = unlocked_combat(
        &["BoardGame:BGTheDieRelic", "BGNilry's Codex", "BGCaptainsWheel", "BGDuality", "BGSnecko Eye"],
        4,
        1,
    );
    s4.apply(&Action::LockInDie { roll: 4 });
    let actions = s4.available_actions();
    assert!(!actions.iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BoardGame:BGTheDieRelic")));
    assert!(!actions.iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGCaptainsWheel")));
    assert!(actions.contains(&Action::UseRelic { relic_index: 1, relic_id: "BGNilry's Codex".into(), clickable_index: 1 }));
    assert!(actions.contains(&Action::UseRelic { relic_index: 3, relic_id: "BGDuality".into(), clickable_index: 3 }));
    assert!(actions.contains(&Action::UseRelic { relic_index: 4, relic_id: "BGSnecko Eye".into(), clickable_index: 4 }));

    // Clicking Duality via BGTrigger2DieAbilityPower runs Trigger2Ability() = 2 Block directly (no ChoiceSelect!).
    let mut s4_duality = s4.clone();
    s4_duality.apply(&Action::UseRelic { relic_index: 3, relic_id: "BGDuality".into(), clickable_index: 3 });
    let Screen::Combat { player_block, player_powers, .. } = s4_duality.current_screen() else { panic!() };
    // Loaded Die roll 4 gave 1 Block + Duality Trigger2Ability gave 2 Block = 3 Block!
    assert_eq!(*player_block, 3);
    assert!(player_powers.is_empty());

    // Clicking Snecko Eye via BGTrigger2DieAbilityPower runs Trigger2Ability() = Draw 2 directly!
    let mut s4_snecko = s4.clone();
    s4_snecko.apply(&Action::UseRelic { relic_index: 4, relic_id: "BGSnecko Eye".into(), clickable_index: 4 });
    let Screen::Combat { hand, player_powers, .. } = s4_snecko.current_screen() else { panic!() };
    assert_eq!(hand.len(), 4, "Snecko Eye Trigger2Ability draws 2 cards (2 -> 4)");
    assert!(player_powers.is_empty());

    // Playing a card while BGTrigger2DieAbilityPower is active fires Nilry's Codex Draw 1 fallback BEFORE card!
    let mut s4_play = unlocked_combat(&["BGNilry's Codex"], 4, 1);
    s4_play.apply(&Action::LockInDie { roll: 4 });
    s4_play.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { hand, player_powers, .. } = s4_play.current_screen() else { panic!() };
    assert_eq!(hand.len(), 2, "Played 1 of 2 cards, Nilry's fallback drew 1 -> 2 cards in hand");
    assert!(player_powers.is_empty());

    // Ending turn while BGTrigger2DieAbilityPower is active draws 1 BEFORE hand discard, so Turn 2 has normal 5 cards.
    let mut s4_end = unlocked_combat(&["BGNilry's Codex"], 4, 1);
    s4_end.apply(&Action::LockInDie { roll: 4 });
    s4_end.apply(&Action::EndTurn);
    let Screen::Combat { turn, hand, .. } = s4_end.current_screen() else { panic!() };
    assert_eq!(*turn, 2);
    assert_eq!(hand.len(), 5, "Nilry's EndTurn fallback draw must be discarded before Turn 2 draw");
}

#[test]
fn trigger2_has_priority_over_trigger_any_on_nilrys_compatible_relics() {
    // BGActivateDieAbilityAction.update(): if BOTH BGTrigger2DieAbilityPower and
    // BGTriggerAnyDieAbilityPower are active and user clicks a NilrysCodexCompatible relic,
    // BGTrigger2DieAbilityPower is consumed FIRST (running Trigger2Ability).
    let mut s = unlocked_combat(&["BGNilry's Codex", "BGDuality"], 4, 1);
    s.apply(&Action::LockInDie { roll: 4 }); // grants BGTrigger2DieAbilityPower (and Duality 2 dmg)
    if let Screen::Combat { player_powers, .. } = s.current_screen_mut() {
        player_powers.push(Power { id: "BGTriggerAnyDieAbilityPower".into(), amount: 1 });
    }
    // 1st click on Duality consumes BGTrigger2DieAbilityPower -> immediate 2 Block (Trigger2Ability).
    s.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGDuality".into(), clickable_index: 1 });
    let Screen::Combat { player_block, player_powers, .. } = s.current_screen() else { panic!() };
    assert_eq!(*player_block, 2);
    assert!(!player_powers.iter().any(|p| p.id == "BGTrigger2DieAbilityPower"));
    assert!(player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));

    // 2nd click on Duality consumes BGTriggerAnyDieAbilityPower -> ChoiceSelect (2 Block vs 2 Damage)!
    s.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGDuality".into(), clickable_index: 1 });
    assert!(matches!(s.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 2));
}

#[test]
fn duality_gremlin_horn_and_snecko_eye_faces_and_wildcard_choices() {
    // Duality: [2] -> 2 Block, [4] -> 2 THORNS dmg, wildcard -> ChoiceSelect(2 Block, 2 Damage).
    let mut d2 = unlocked_combat(&["BGDuality"], 2, 1);
    d2.apply(&Action::LockInDie { roll: 2 });
    assert!(matches!(d2.current_screen(), Screen::Combat { player_block: 2, .. }));

    let mut d4 = unlocked_combat(&["BGDuality"], 4, 1);
    d4.apply(&Action::LockInDie { roll: 4 });
    let Screen::Combat { monsters, .. } = d4.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 8);

    // Gremlin Horn: [4] -> Draw 1, [5] -> +1 Energy, wildcard -> ChoiceSelect(Draw 1, +1 Energy).
    let mut g4 = unlocked_combat(&["BGGremlin Horn"], 4, 1);
    g4.apply(&Action::LockInDie { roll: 4 });
    let Screen::Combat { hand, .. } = g4.current_screen() else { panic!() };
    assert_eq!(hand.len(), 3);

    let mut g5 = unlocked_combat(&["BGGremlin Horn"], 5, 1);
    g5.apply(&Action::LockInDie { roll: 5 });
    assert!(matches!(g5.current_screen(), Screen::Combat { player_energy: 4, .. }));

    let mut g_wild = unlocked_combat(&["BoardGame:BGTheDieRelic", "BGGremlin Horn"], 6, 1);
    g_wild.apply(&Action::LockInDie { roll: 6 });
    g_wild.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGGremlin Horn".into(), clickable_index: 1 });
    assert!(matches!(g_wild.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 2));
    g_wild.apply(&Action::PickChoice { choice_index: 1, label: "Gain 1 Energy".into() });
    assert!(matches!(g_wild.current_screen(), Screen::Combat { player_energy: 4, .. }));

    // Snecko Eye: [1,2] -> Draw 2, [3,4] -> +1 Energy, [5,6] -> Dazed on TOP of draw pile, wildcard -> 3 choices.
    for r in [1, 2] {
        let mut sn = unlocked_combat(&["BGSnecko Eye"], r, 1);
        sn.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { hand, .. } = sn.current_screen() else { panic!() };
        assert_eq!(hand.len(), 4);
    }
    for r in [3, 4] {
        let mut sn = unlocked_combat(&["BGSnecko Eye"], r, 1);
        sn.apply(&Action::LockInDie { roll: r });
        assert!(matches!(sn.current_screen(), Screen::Combat { player_energy: 4, .. }));
    }
    for r in [5, 6] {
        let mut sn = unlocked_combat(&["BGSnecko Eye"], r, 1);
        sn.apply(&Action::LockInDie { roll: r });
        let Screen::Combat { draw_pile, .. } = sn.current_screen() else { panic!() };
        assert_eq!(draw_pile.last().map(|c| c.id.as_str()), Some("Dazed"),
            "Snecko Eye roll {r} must put Dazed on TOP (end) of draw_pile");
    }
    let mut sn_wild = unlocked_combat(&["BoardGame:BGTheDieRelic", "BGSnecko Eye"], 6, 1);
    sn_wild.apply(&Action::LockInDie { roll: 6 });
    sn_wild.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGSnecko Eye".into(), clickable_index: 1 });
    assert!(matches!(sn_wild.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 3));
    sn_wild.apply(&Action::PickChoice { choice_index: 0, label: "Draw 2".into() });
    let Screen::Combat { hand, .. } = sn_wild.current_screen() else { panic!() };
    assert_eq!(hand.len(), 4);
}

#[test]
fn charons_ashes_optional_power_priority_with_dollys_mirror_noop_empty_hand_and_hand_select_serde() {
    // 1. Roll 1 with Charon's Ashes + Dolly's Mirror grants BOTH BGTriggerCharonsAshesPower and
    //    BGTriggerAnyDieAbilityPower. 1st click consumes BGTriggerCharonsAshesPower first
    //    (BGCharonsAshes.onRightClick), exhausts 1 card, deals 2 THORNS dmg, leaving wildcard active!
    let mut s = unlocked_combat(&["BGCharonsAshes", "BGDollysMirror"], 1, 1);
    s.apply(&Action::LockInDie { roll: 1 });
    let Screen::Combat { player_powers, .. } = s.current_screen() else { panic!() };
    assert!(player_powers.iter().any(|p| p.id == "BGTriggerCharonsAshesPower"));
    assert!(player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));

    s.apply(&Action::UseRelic { relic_index: 0, relic_id: "BGCharonsAshes".into(), clickable_index: 0 });
    assert!(matches!(s.current_screen(), Screen::HandSelect { min_cards: 1, max_cards: 1, .. }));

    // Verify Screen::HandSelect (picked_indices & action) survives JSON round-trip with stack.
    // Note: GameState::effect_queue is #[serde(skip)], so follow-up queued effects after the pause
    // (such as Charon's 2-damage step) are not persisted across JSON deserialization.
    let json = s.to_json_with_stack().unwrap();
    let mut restored = GameState::from_json(&json).unwrap();
    assert_eq!(s.available_actions(), restored.available_actions());
    restored.apply(&Action::PickHandCard { card: make_card("BGStrike_R", 1, "ATTACK"), choice_index: 0 });
    let Screen::Combat { exhaust_pile: r_exh, .. } = restored.current_screen() else { panic!() };
    assert_eq!(r_exh.len(), 1, "Deserialized HandSelectAction::Exhaust must still exhaust the picked card");

    s.apply(&Action::PickHandCard { card: make_card("BGStrike_R", 1, "ATTACK"), choice_index: 0 });
    // After exhausting 1 card, remaining hand has 1 card, monster took 2 dmg (10 -> 8),
    // BGTriggerCharonsAshesPower is gone, BGTriggerAnyDieAbilityPower is STILL active!
    let Screen::Combat { hand, exhaust_pile, monsters, player_powers, .. } = s.current_screen() else {
        panic!("expected Combat, got {:?}", s.current_screen());
    };
    assert_eq!(hand.len(), 1);
    assert_eq!(exhaust_pile.len(), 1);
    assert_eq!(monsters[0].hp, 8);
    assert!(!player_powers.iter().any(|p| p.id == "BGTriggerCharonsAshesPower"));
    assert!(player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower"));

    // 2nd click on Charon's Ashes consumes BGTriggerAnyDieAbilityPower -> auto-exhausts last card -> 2 more dmg (8 -> 6)!
    s.apply(&Action::UseRelic { relic_index: 0, relic_id: "BGCharonsAshes".into(), clickable_index: 0 });
    let Screen::Combat { hand, exhaust_pile, monsters, player_powers, .. } = s.current_screen() else { panic!() };
    assert!(hand.is_empty());
    assert_eq!(exhaust_pile.len(), 2);
    assert_eq!(monsters[0].hp, 6);
    assert!(player_powers.is_empty());

    // 2. Empty hand no-op gate (amended item 5): Charon's Ashes must NOT be offered when hand is empty!
    let mut s_empty = unlocked_combat(&["BGCharonsAshes"], 2, 1);
    if let Screen::Combat { hand, .. } = s_empty.current_screen_mut() {
        hand.clear();
    }
    s_empty.apply(&Action::LockInDie { roll: 2 });
    assert!(
        !s_empty.available_actions().iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGCharonsAshes")),
        "Charon's Ashes must not be offered when hand is empty"
    );

    // 3. Playing a card without clicking removes BGTriggerCharonsAshesPower with NO fallback.
    let mut s_skip = unlocked_combat(&["BGCharonsAshes"], 2, 1);
    s_skip.apply(&Action::LockInDie { roll: 2 });
    s_skip.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm 0".into()),
    });
    let Screen::Combat { exhaust_pile, monsters, player_powers, .. } = s_skip.current_screen() else { panic!() };
    assert!(exhaust_pile.is_empty());
    assert_eq!(monsters[0].hp, 9, "Only Strike hit; Charon's Ashes was skipped");
    assert!(player_powers.is_empty());
}

#[test]
fn nilrys_and_forced_lock_eot_draws_do_not_trigger_burn_or_change_pain_hand_size() {
    // GameActionManager.callEndOfTurnActions -> AbstractRoom.endTurn:
    // triggerOnEndOfTurnForPlayingCard snapshots hand (Burn/Pain) BEFORE forced-lock
    // and BGTrigger2DieAbilityPower EOT fallback draws execute.
    let make_eot_state = |relics: &[&str], roll: u8, hand: Vec<Card>, top: Card, lock_first: bool| {
        let mut draw: Vec<Card> = (0..8).map(|_| make_card("BGStrike_R", 1, "ATTACK")).collect();
        draw.push(top);
        let relic_json: Vec<_> = relics
            .iter()
            .map(|id| serde_json::json!({"id": id, "name": id, "counter": -1, "clickable": false, "pulsing": false}))
            .collect();
        let hand_hc: Vec<HandCard> = hand.into_iter().map(|c| HandCard { card: c, cost_override: None }).collect();
        let json = serde_json::json!({
            "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
            "deck": [],
            "relics": relic_json,
            "potions": [{"id": "BoardGame:BGGamblersBrew", "name": "Gambler's Brew"}, null],
            "screen": {
                "type": "combat",
                "encounter": "test",
                "monsters": [{
                    "id": "BGLouse", "name": "Louse", "hp": 10, "max_hp": 10,
                    "block": 0, "intent": "DEFEND", "damage": null, "hits": 1, "powers": [], "is_gone": false,
                    "pattern": {"kind": "fixed", "moves": [{"intent": "DEFEND", "effects": [{"type": "monster_block", "amount": 1}]}]}
                }],
                "hand": hand_hc,
                "draw_pile": draw,
                "discard_pile": [],
                "exhaust_pile": [],
                "player_block": 0,
                "player_energy": 3,
                "player_powers": [],
                "die_roll": roll,
                "initial_die_roll": roll,
                "die_locked": false,
                "turn": 1
            }
        });
        let mut s = GameState::from_json(&json.to_string()).unwrap();
        if lock_first {
            s.apply(&Action::LockInDie { roll });
        }
        s.apply(&Action::EndTurn);
        s.hp
    };

    // 1. Nilry's Codex roll 4 locked -> EOT fallback draws BGBurn -> Burn must NOT deal damage!
    let hp_nilry_burn = make_eot_state(
        &["BGNilry's Codex"],
        4,
        vec![make_card("BGStrike_R", 1, "ATTACK"), make_card("BGDefend_R", 1, "SKILL")],
        make_card("BGBurn", -2, "STATUS"),
        true,
    );
    assert_eq!(hp_nilry_burn, 10, "Burn drawn by Nilry's EOT fallback must not deal damage");

    // 2. Nilry's Codex roll 4 locked with [BGPain, Strike] (hand_size=2) -> EOT fallback draws 3rd card,
    //    but Pain already snapshotted hand_size == 2 so Pain MUST still deal 1 HP loss!
    let hp_nilry_pain = make_eot_state(
        &["BGNilry's Codex"],
        4,
        vec![make_card("BGPain", -2, "CURSE"), make_card("BGStrike_R", 1, "ATTACK")],
        make_card("BGStrike_R", 1, "ATTACK"),
        true,
    );
    assert_eq!(hp_nilry_pain, 9, "Nilry's EOT fallback draw must not prevent Pain from firing");

    // 3. Forced-lock draw on EndTurn (BGInkBottle roll 5 unlocked): top=BGBurn must NOT deal damage,
    //    and [BGPain, Strike] MUST still fire Pain!
    let hp_forced_burn_and_pain = make_eot_state(
        &["BGInkBottle"],
        5,
        vec![make_card("BGPain", -2, "CURSE"), make_card("BGStrike_R", 1, "ATTACK")],
        make_card("BGBurn", -2, "STATUS"),
        false,
    );
    assert_eq!(
        hp_forced_burn_and_pain, 9,
        "Forced-lock Ink Bottle draw at EndTurn must neither trigger drawn Burn nor prevent Pain"
    );
}

#[test]
fn shame_runs_before_trigger_any_fallback_and_duality_choice_resolves_target_reason() {
    // 1. BGShame (in-hand EOT) runs BEFORE BGTriggerAnyDieAbilityPower.atEndOfTurn fallback Block(1),
    //    so unused wildcard Block(1) survives Shame and blocks a 1-damage enemy attack.
    let draw: Vec<Card> = (0..6).map(|_| make_card("BGStrike_R", 1, "ATTACK")).collect();
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BoardGame:BGTheDieRelic", "name": "The Die", "counter": -1, "clickable": false, "pulsing": false}],
        "potions": [{"id": "BoardGame:BGGamblersBrew", "name": "Gambler's Brew"}, null],
        "screen": {
            "type": "combat",
            "encounter": "test",
            "monsters": [{
                "id": "BGLouse", "name": "Louse", "hp": 10, "max_hp": 10,
                "block": 0, "intent": "ATTACK", "damage": 1, "hits": 1, "powers": [], "is_gone": false,
                "pattern": {"kind": "fixed", "moves": [{"intent": "ATTACK", "effects": [{"type": "damage_to_player", "base": 1, "monster_index": 0}]}]}
            }],
            "hand": [
                HandCard { card: make_card("BGShame", -2, "CURSE"), cost_override: None },
                HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }
            ],
            "draw_pile": draw,
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "die_roll": 6,
            "initial_die_roll": 6,
            "die_locked": false,
            "turn": 1
        }
    });
    let mut s = GameState::from_json(&json.to_string()).unwrap();
    s.apply(&Action::LockInDie { roll: 6 });
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, 10, "BGTriggerAnyDieAbilityPower EOT fallback Block(1) runs after BGShame and blocks 1 dmg");

    // 2. BGDuality wildcard choice "2 Damage" resolves TargetReason::Pending -> TargetReason::Relic("BGDuality").
    let mut d = unlocked_combat(&["BoardGame:BGTheDieRelic", "BGDuality"], 6, 2);
    d.apply(&Action::LockInDie { roll: 6 });
    d.apply(&Action::UseRelic { relic_index: 1, relic_id: "BGDuality".into(), clickable_index: 1 });
    d.apply(&Action::PickChoice { choice_index: 1, label: "2 Damage".into() });
    assert!(
        matches!(
            d.current_screen(),
            Screen::TargetSelect { reason: sts_simulator::TargetReason::Relic(id), .. } if id == "BGDuality"
        ),
        "Expected TargetReason::Relic(\"BGDuality\"), got {:?}",
        d.current_screen()
    );
}
