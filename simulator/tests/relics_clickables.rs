//! Batch 4 tests: 10 combat clickable relics (BGAkabeko, BGBlue Candle, BGCalipers,
//! BGCentennialPuzzle, BGDead Branch, BGHolyWater, BGMummified Hand, BGNinjaScroll,
//! BGRunic Pyramid, BGSelf Forming Clay), pre-lock-in usability, per-relic HP loss,
//! no-op gating, and post_combat_key invariance.

use sts_simulator::{relic_db, Action, Card, GameState, HandCard, Power, Relic, Screen, TargetReason};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn make_combat_state(
    relic_ids: &[&str],
    hand: Vec<HandCard>,
    draw_pile: Vec<Card>,
    die_locked: bool,
    monsters: Vec<serde_json::Value>,
) -> GameState {
    let relics: Vec<Relic> = relic_ids
        .iter()
        .map(|&id| Relic { id: id.into(), name: id.into(), counter: -1, clickable: false, pulsing: false })
        .collect();
    let relic_states: Vec<serde_json::Value> = relic_ids
        .iter()
        .map(|&id| serde_json::json!({
            "uses_left": relic_db::combat_initial_uses(id),
            "lost_hp_seen": false,
            "played_power_this_turn": false
        }))
        .collect();
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": relics,
        "potions": [null, null, null],
        "screen": {
            "type": "combat",
            "encounter": "Test",
            "monsters": monsters,
            "hand": hand,
            "draw_pile": draw_pile,
            "discard_pile": [],
            "exhaust_pile": [],
            "player_block": 0,
            "player_energy": 3,
            "player_powers": [],
            "turn": 1,
            "die_roll": 3,
            "initial_die_roll": 3,
            "die_locked": die_locked,
            "relic_states": relic_states
        }
    });
    GameState::from_json(&json.to_string()).unwrap()
}

fn louse(hp: u16) -> serde_json::Value {
    serde_json::json!({
        "id": "BGLouse", "name": "Louse", "hp": hp, "max_hp": hp,
        "block": 0, "intent": "ATTACK", "damage": 2, "hits": 1, "powers": [], "is_gone": false
    })
}

fn use_relic_action(state: &GameState, relic_id: &str) -> Option<Action> {
    state.available_actions().into_iter().find(|a| {
        matches!(a, Action::UseRelic { relic_id: id, .. } if id == relic_id)
    })
}

#[test]
fn akabeko_scales_heavy_blade_hides_from_limit_break_consumes_on_attack_and_works_pre_lockin() {
    // BGAkabeko.java (onRightClick), BGAkabekoPower.java (onInitialApplication, onUseCard),
    // CheckAkabekoStrengthCapAction.java (update).
    let mut s = make_combat_state(
        &["BoardGame:BGTheDieRelic", "BGTheAbacus", "BGAkabeko"],
        vec![
            HandCard { card: make_card("BGLimit Break", 1, "SKILL"), cost_override: None },
            HandCard { card: make_card("BGHeavy Blade", 2, "ATTACK"), cost_override: None },
        ],
        vec![],
        false, // tentative die phase (Abacus available)
        vec![louse(30)],
    );
    // Give 3 base Strength so Limit Break test is exact: 3 + 1(Akabeko) = 4 -> LB doubles 3->6 + 1 = 7.
    if let Screen::Combat { player_powers, .. } = s.current_screen_mut() {
        player_powers.push(Power { id: "Strength".into(), amount: 3 });
    }

    // Usable BEFORE die lock-in, and clicking it does NOT lock the die.
    let click = use_relic_action(&s, "BGAkabeko").expect("Akabeko should be usable pre-lock-in");
    s.apply(&click);
    if let Screen::Combat { die_locked, player_powers, .. } = s.current_screen() {
        assert!(!die_locked, "BGAkabeko.onRightClick does not force-lock the die");
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").unwrap().amount, 4);
        assert_eq!(player_powers.iter().find(|p| p.id == "BGAkabeko").unwrap().amount, 1);
    }
    // Spent once per combat.
    assert!(use_relic_action(&s, "BGAkabeko").is_none());

    // Play Limit Break: temporarily removes Akabeko's +1 Str before doubling (3 -> 6), then re-adds (+1 -> 7).
    s.apply(&Action::PlayCard {
        card: make_card("BGLimit Break", 1, "SKILL"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    if let Screen::Combat { player_powers, .. } = s.current_screen() {
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").unwrap().amount, 7);
        assert!(player_powers.iter().any(|p| p.id == "BGAkabeko"));
    }

    // Play Heavy Blade (base 3 + 3x Strength = 3 + 21 = 24 damage), then Akabeko consumes (-1 Str -> 6).
    s.apply(&Action::PlayCard {
        card: make_card("BGHeavy Blade", 2, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Louse".into()),
    });
    if let Screen::Combat { monsters, player_powers, .. } = s.current_screen() {
        assert_eq!(monsters[0].hp, 30 - 24);
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").unwrap().amount, 6);
        assert!(!player_powers.iter().any(|p| p.id == "BGAkabeko"));
    }

    // Strength-8 cap no-op gate: Akabeko is not offered when already at MAX_STRENGTH (8).
    let mut capped = make_combat_state(&["BGAkabeko"], vec![], vec![], true, vec![louse(10)]);
    if let Screen::Combat { player_powers, .. } = capped.current_screen_mut() {
        player_powers.push(Power { id: "Strength".into(), amount: 8 });
    }
    assert!(use_relic_action(&capped, "BGAkabeko").is_none());
}

#[test]
fn akabeko_double_tap_only_buffs_first_copy() {
    // BGAkabekoPower.onUseCard removes Strength after first play before Double Tap's copy resolves.
    let mut s = make_combat_state(
        &["BGAkabeko"],
        vec![HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None }],
        vec![],
        true,
        vec![louse(10)],
    );
    if let Screen::Combat { player_powers, .. } = s.current_screen_mut() {
        player_powers.push(Power { id: "BGDoubleAttack".into(), amount: 1 });
    }
    let click = use_relic_action(&s, "BGAkabeko").unwrap();
    s.apply(&click);
    s.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Louse".into()),
    });
    if let Screen::Combat { monsters, player_powers, .. } = s.current_screen() {
        // 1st Strike: 1 + 1 (Akabeko) = 2; 2nd Strike: 1 (Akabeko consumed) => total 3 damage.
        assert_eq!(monsters[0].hp, 7);
        assert!(!player_powers.iter().any(|p| p.id == "Strength"));
        assert!(!player_powers.iter().any(|p| p.id == "BGAkabeko"));
    }
}

#[test]
fn ninja_scroll_two_shivs_interact_with_akabeko_wrist_blade_and_sharp_hide() {
    // BGNinjaScroll.java (onRightClick) -> 2x BGUseShivAction.java (update):
    // Both Shivs are queued before the first Shiv's UseCardAction queues BGAkabekoPower's
    // addToBot(-Strength, RemoveAkabeko), so BOTH Shivs get Akabeko's +1 and Strength drops twice
    // (floored at 0 by StrengthCap.Patch2). Example: Str 2 + Akabeko (+1->3) + Wrist Blade (+1)
    // => both Shivs deal 1 + 1 + 3 = 5 damage, final Strength = 1!
    let mut s = make_combat_state(
        &["BGNinjaScroll", "BGAkabeko", "BGWristBlade"],
        vec![],
        vec![],
        true,
        vec![louse(20), louse(20)],
    );
    if let Screen::Combat { player_powers, .. } = s.current_screen_mut() {
        player_powers.push(Power { id: "Strength".into(), amount: 2 });
    }
    s.apply(&use_relic_action(&s, "BGAkabeko").unwrap());
    s.apply(&use_relic_action(&s, "BGNinjaScroll").unwrap());

    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));
    s.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 0,
        target_name: "Louse".into(),
    });
    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));
    s.apply(&Action::PickTarget {
        reason: TargetReason::Pending,
        target_index: 1,
        target_name: "Louse".into(),
    });

    if let Screen::Combat { monsters, player_powers, .. } = s.current_screen() {
        assert_eq!(monsters[0].hp, 15, "1st shiv: 1 base + 1 Wrist Blade + 3 Str = 5");
        assert_eq!(monsters[1].hp, 15, "2nd shiv: 1 base + 1 Wrist Blade + 3 Str = 5 (Akabeko addToBot queued behind 2nd shiv)");
        assert!(!player_powers.iter().any(|p| p.id == "BGAkabeko"));
        assert_eq!(
            player_powers.iter().find(|p| p.id == "Strength").unwrap().amount,
            1,
            "Strength dropped twice (3 -> 2 -> 1)"
        );
    }
    assert!(use_relic_action(&s, "BGNinjaScroll").is_none());

    // Starting at 0 Strength + Akabeko -> Strength drops twice and floors cleanly at 0 (StrengthCap.Patch2).
    let mut s_zero = make_combat_state(&["BGNinjaScroll", "BGAkabeko"], vec![], vec![], true, vec![louse(10), louse(10)]);
    s_zero.apply(&use_relic_action(&s_zero, "BGAkabeko").unwrap());
    s_zero.apply(&use_relic_action(&s_zero, "BGNinjaScroll").unwrap());
    s_zero.apply(&Action::PickTarget { reason: TargetReason::Pending, target_index: 0, target_name: "Louse".into() });
    s_zero.apply(&Action::PickTarget { reason: TargetReason::Pending, target_index: 1, target_name: "Louse".into() });
    if let Screen::Combat { monsters, player_powers, .. } = s_zero.current_screen() {
        assert_eq!(monsters[0].hp, 8);
        assert_eq!(monsters[1].hp, 8);
        assert!(!player_powers.iter().any(|p| p.id == "Strength"), "Strength floors at 0");
    }

    // BGSharpHide triggers on Ninja Scroll Shivs (BGUseShivAction creates ATTACK UseCardAction).
    let mut m_sh = louse(20);
    m_sh["powers"] = serde_json::json!([{"id": "BGSharpHide", "amount": 1}]);
    let mut s_sh = make_combat_state(&["BGNinjaScroll"], vec![], vec![], true, vec![m_sh]);
    s_sh.apply(&use_relic_action(&s_sh, "BGNinjaScroll").unwrap());
    assert_eq!(s_sh.hp, 8, "Two Shivs against Sharp Hide(1) deal 2 total thorns damage (10 -> 8)");
}

#[test]
fn calipers_applies_blur_retaining_block_one_turn_and_gates_on_barricade() {
    // BGCalipers.java (onRightClick) -> BlurPower(1).
    let mut s = make_combat_state(
        &["BoardGame:BGTheDieRelic", "BGCalipers"],
        vec![HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None }],
        vec![
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
        ],
        true,
        vec![serde_json::json!({
            "id": "BGLouse", "name": "Louse", "hp": 10, "max_hp": 10,
            "block": 0, "intent": "DEFEND", "damage": null, "hits": 1, "powers": [], "is_gone": false,
            "pattern": {"kind": "fixed", "moves": [{"intent": "DEFEND", "effects": [{"type": "monster_block", "amount": 1}]}]}
        })],
    );
    // Usable even when player_block == 0 (buffs for end of turn).
    let click = use_relic_action(&s, "BGCalipers").expect("Calipers usable at 0 block");
    s.apply(&click);
    // Gain 5 block (or 1 block from Defend) then end turn.
    if let Screen::Combat { player_block, .. } = s.current_screen_mut() {
        *player_block = 4;
    }
    s.apply(&Action::EndTurn);
    // Start of Turn 2: Blur preserved Block = 4, then Blur decremented and removed.
    if let Screen::Combat { player_block, player_powers, turn, .. } = s.current_screen() {
        assert_eq!(*turn, 2);
        assert_eq!(*player_block, 4, "Blur should preserve block at start of next turn");
        assert!(!player_powers.iter().any(|p| p.id == "Blur"), "Blur should wear off after 1 turn");
    }
    // End Turn 2: without Blur, Block decays to 0 on Turn 3.
    s.apply(&Action::EndTurn);
    if let Screen::Combat { player_block, turn, .. } = s.current_screen() {
        assert_eq!(*turn, 3);
        assert_eq!(*player_block, 0, "Block should decay on turn after Blur expired");
    }

    // No-op gate: Calipers not offered when Barricade is active.
    let mut barr = make_combat_state(&["BGCalipers"], vec![], vec![], true, vec![louse(10)]);
    if let Screen::Combat { player_powers, .. } = barr.current_screen_mut() {
        player_powers.push(Power { id: "Barricade".into(), amount: 1 });
    }
    assert!(use_relic_action(&barr, "BGCalipers").is_none());
}

#[test]
fn runic_pyramid_retains_chosen_cards_filters_noops_canonicalizes_order_and_roundtrips_screen() {
    // BGRunicPyramid.java (onRightClick), BGOneTurnRetainCardPower.java (atEndOfTurn).
    // Ethereal (Dazed) and inherently-retaining (BGRegret) cards are excluded from Retain HandSelect
    // (they exhaust / retain anyway), and picks are canonicalized in increasing hand-index order.
    let mut s = make_combat_state(
        &["BoardGame:BGTheDieRelic", "BGRunic Pyramid"],
        vec![
            HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
            HandCard { card: make_card("BGBurn", -2, "STATUS"), cost_override: None },
            HandCard { card: make_card("BGInflame", 2, "POWER"), cost_override: None },
            HandCard { card: make_card("Dazed", -2, "STATUS"), cost_override: None },
            HandCard { card: make_card("BGRegret", -2, "CURSE"), cost_override: None },
            HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None },
        ],
        vec![
            make_card("BGBash", 2, "ATTACK"),
            make_card("BGBash", 2, "ATTACK"),
        ],
        true,
        vec![serde_json::json!({
            "id": "BGLouse", "name": "Louse", "hp": 10, "max_hp": 10,
            "block": 0, "intent": "DEFEND", "damage": null, "hits": 1, "powers": [], "is_gone": false,
            "pattern": {"kind": "fixed", "moves": [{"intent": "DEFEND", "effects": [{"type": "monster_block", "amount": 1}]}]}
        })],
    );
    s.apply(&use_relic_action(&s, "BGRunic Pyramid").unwrap());
    s.apply(&Action::EndTurn);

    // Only Strike, Inflame and Defend are retainable candidates (Dazed & Regret filtered out!).
    // Burn already played itself into the discard pile (BGBurn.triggerOnEndOfTurnForPlayingCard).
    assert!(matches!(s.current_screen(), Screen::HandSelect { min_cards: 0, max_cards: 3, .. }));
    let open_actions = s.available_actions();
    assert!(!open_actions.iter().any(|a| matches!(a, Action::PickHandCard { card, .. }
        if ["Dazed", "BGRegret", "BGBurn"].contains(&card.id.as_str()))));
    let Some(Screen::Combat { discard_pile, .. }) = s.active_combat() else { panic!() };
    assert!(discard_pile.iter().any(|c| c.id == "BGBurn"));

    // JSON round-trip preserves the HandSelect screen and its legal actions.
    let json = s.to_json_with_stack().unwrap();
    let restored = GameState::from_json(&json).unwrap();
    assert_eq!(restored.available_actions(), open_actions);

    // Pick Strike (idx 0) -> Inflame (now idx 0) -> Skip (leave Defend unretained).
    // Canonical order test: picking Inflame (idx 1) first would leave ONLY Defend (not Strike!).
    let mut order_check = s.clone();
    order_check.apply(&Action::PickHandCard { card: make_card("BGInflame", 2, "POWER"), choice_index: 1 });
    assert!(
        !order_check.available_actions().iter().any(|a| matches!(a, Action::PickHandCard { card, .. } if card.id == "BGStrike_R")),
        "Increasing-index canonicalization must not offer earlier cards after picking a later card"
    );

    s.apply(&Action::PickHandCard { card: make_card("BGStrike_R", 1, "ATTACK"), choice_index: 0 });
    s.apply(&Action::PickHandCard { card: make_card("BGInflame", 2, "POWER"), choice_index: 0 });
    s.apply(&Action::Skip);

    // Burn dealt 1 damage (10 -> 9), Dazed exhausted, Regret stayed via innate retain,
    // Strike & Inflame stayed via Runic Pyramid retain, and Turn 2 drew on top!
    assert_eq!(s.hp, 9, "Burn triggers end-of-turn damage before retain/discard");
    if let Screen::Combat { hand, exhaust_pile, player_powers, turn, .. } = s.current_screen() {
        assert_eq!(*turn, 2);
        assert!(!player_powers.iter().any(|p| p.id == "BGOneTurnRetain Cards"));
        assert!(exhaust_pile.is_empty(), "Dazed vanishes when it exhausts (CardDisappearsOnExhaust)");
        assert!(!hand.iter().any(|hc| hc.card.id == "Dazed"), "Ethereal Dazed must exhaust");
        assert!(hand.iter().any(|hc| hc.card.id == "BGStrike_R"), "Strike retained");
        assert!(hand.iter().any(|hc| hc.card.id == "BGInflame"), "Inflame retained");
        assert!(hand.iter().any(|hc| hc.card.id == "BGRegret"), "Regret retained via innate retain");
    }
}

#[test]
fn centennial_puzzle_and_self_forming_clay_track_hp_loss_per_relic() {
    // BGCentennialPuzzle.java (wasHPLost, onRightClick) & BGSelfFormingClay.java (wasHPLost, onRightClick).
    let mut s = make_combat_state(
        &["BGCentennialPuzzle", "BGSelf Forming Clay"],
        vec![HandCard { card: make_card("BGOffering", 0, "SKILL"), cost_override: None }],
        vec![
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGStrike_R", 1, "ATTACK"),
        ],
        true,
        vec![louse(10)],
    );

    // Before losing HP, neither is usable.
    assert!(use_relic_action(&s, "BGCentennialPuzzle").is_none());
    assert!(use_relic_action(&s, "BGSelf Forming Clay").is_none());

    // Play Offering: LoseHP(1) sets lost_hp_seen = true on existing relics.
    s.apply(&Action::PlayCard {
        card: make_card("BGOffering", 0, "SKILL"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    assert_eq!(s.hp, 9);

    // Now both are usable!
    let hand_before = match s.current_screen() {
        Screen::Combat { hand, .. } => hand.len(),
        _ => panic!(),
    };
    s.apply(&use_relic_action(&s, "BGCentennialPuzzle").unwrap());
    s.apply(&use_relic_action(&s, "BGSelf Forming Clay").unwrap());
    if let Screen::Combat { hand, player_block, .. } = s.current_screen() {
        assert_eq!(hand.len(), hand_before + 3);
        assert_eq!(*player_block, 3);
    }

    // Per-relic tracking: a freshly gained Self Forming Clay mid-combat starts with lost_hp_seen = false.
    let mut mid = make_combat_state(&["BoardGame:BGTheDieRelic"], vec![], vec![], true, vec![louse(10)]);
    if let Screen::Combat { hand, .. } = mid.current_screen_mut() {
        hand.push(HandCard { card: make_card("BGOffering", 0, "SKILL"), cost_override: None });
    }
    mid.apply(&Action::PlayCard {
        card: make_card("BGOffering", 0, "SKILL"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    // Simulate gaining Self Forming Clay via Courier mid-combat: lost_hp_seen must be false.
    mid.relics.push(Relic {
        id: "BGSelf Forming Clay".into(),
        name: "Self-Forming Clay".into(),
        counter: -1,
        clickable: false,
        pulsing: false,
    });
    if let Screen::Combat { relic_states, .. } = mid.current_screen_mut() {
        let mut rs = relic_states[0].clone();
        rs.uses_left = 1;
        rs.lost_hp_seen = false;
        rs.played_power_this_turn = false;
        relic_states.push(rs);
    }
    assert!(
        use_relic_action(&mid, "BGSelf Forming Clay").is_none(),
        "Mid-combat acquired Self Forming Clay must not see HP lost before acquisition"
    );
}

#[test]
fn blue_candle_dead_branch_holy_water_mummified_hand_and_post_combat_key_invariance() {
    // BGBlueCandle.java, BGDeadBranch.java, BGHolyWater.java, BGMummifiedHand.java.
    let mut s = make_combat_state(
        &["BGBlue Candle", "BGDead Branch", "BGHolyWater", "BGMummified Hand"],
        vec![
            HandCard { card: make_card("BGInflame", 1, "POWER"), cost_override: None },
            HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
            HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None },
        ],
        vec![
            make_card("BGBash", 2, "ATTACK"),
            make_card("BGPommel Strike", 1, "ATTACK"),
            make_card("BGShrug It Off", 1, "SKILL"),
        ],
        true,
        vec![louse(10)],
    );
    let key_before = s.post_combat_key();

    // Dead Branch gated off when exhaust pile is empty; Mummified Hand gated off before playing Power.
    assert!(use_relic_action(&s, "BGDead Branch").is_none());
    assert!(use_relic_action(&s, "BGMummified Hand").is_none());

    // Holy Water starts with 2 uses reported by relic_effective_counter.
    assert_eq!(s.relic_effective_counter(2), 2.0);
    s.apply(&use_relic_action(&s, "BGHolyWater").unwrap());
    assert_eq!(s.relic_effective_counter(2), 1.0);
    s.apply(&use_relic_action(&s, "BGHolyWater").unwrap());
    assert_eq!(s.relic_effective_counter(2), 0.0);
    assert!(use_relic_action(&s, "BGHolyWater").is_none());
    if let Screen::Combat { player_energy, .. } = s.current_screen() {
        assert_eq!(*player_energy, 5);
    }

    // Play Inflame (Power, cost 2) -> energy 5->3, enables Mummified Hand -> +2 energy (3->5).
    s.apply(&Action::PlayCard {
        card: make_card("BGInflame", 2, "POWER"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    s.apply(&use_relic_action(&s, "BGMummified Hand").expect("Mummified Hand enabled after Power"));
    if let Screen::Combat { player_energy, .. } = s.current_screen() {
        assert_eq!(*player_energy, 5);
    }
    assert!(use_relic_action(&s, "BGMummified Hand").is_none());

    // Blue Candle: min_cards == 1 (no no-op skip on open), exhaust 2 cards -> exhaust_pile has 2 -> Dead Branch draws 2!
    s.apply(&use_relic_action(&s, "BGBlue Candle").unwrap());
    assert!(matches!(s.current_screen(), Screen::HandSelect { min_cards: 1, max_cards: 2, .. }));
    assert!(!s.available_actions().contains(&Action::Skip), "Blue Candle must require >= 1 exhaust (no no-op click)");
    s.apply(&Action::PickHandCard { card: make_card("BGStrike_R", 1, "ATTACK"), choice_index: 0 });
    s.apply(&Action::PickHandCard { card: make_card("BGDefend_R", 1, "SKILL"), choice_index: 0 });
    if let Screen::Combat { hand, exhaust_pile, .. } = s.current_screen() {
        assert_eq!(hand.len(), 0);
        assert_eq!(exhaust_pile.len(), 2);
    }
    // Now Dead Branch is usable and draws 2 cards.
    s.apply(&use_relic_action(&s, "BGDead Branch").unwrap());
    if let Screen::Combat { hand, .. } = s.current_screen() {
        assert_eq!(hand.len(), 2);
    }
    assert!(use_relic_action(&s, "BGDead Branch").is_none());

    // post_combat_key invariance: using combat clickables never mutates self.relics.
    assert_eq!(s.post_combat_key(), key_before);
}

#[test]
fn mummified_hand_resets_at_end_of_turn_and_blue_candle_auto_finishes_single_card_hand() {
    // BGMummifiedHand.java (onPlayerEndTurn resets powerCardUsedThisTurn).
    let mut s = make_combat_state(
        &["BGMummified Hand", "BGBlue Candle"],
        vec![
            HandCard { card: make_card("BGInflame", 1, "POWER"), cost_override: None },
            HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None },
        ],
        vec![make_card("BGDefend_R", 1, "SKILL")],
        true,
        vec![serde_json::json!({
            "id": "BGLouse", "name": "Louse", "hp": 10, "max_hp": 10,
            "block": 0, "intent": "DEFEND", "damage": null, "hits": 1, "powers": [], "is_gone": false,
            "pattern": {"kind": "fixed", "moves": [{"intent": "DEFEND", "effects": [{"type": "monster_block", "amount": 1}]}]}
        })],
    );
    s.apply(&Action::PlayCard {
        card: make_card("BGInflame", 1, "POWER"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    assert!(use_relic_action(&s, "BGMummified Hand").is_some());

    // Blue Candle on 1-card hand (min=1) auto-exhausts immediately without opening HandSelect.
    s.apply(&use_relic_action(&s, "BGBlue Candle").unwrap());
    assert!(matches!(s.current_screen(), Screen::Combat { .. }));
    if let Screen::Combat { hand, exhaust_pile, .. } = s.current_screen() {
        assert!(hand.is_empty());
        assert_eq!(exhaust_pile.len(), 1);
    }

    // Don't click Mummified Hand this turn -> end turn -> not usable on Turn 2!
    s.apply(&Action::EndTurn);
    assert!(
        use_relic_action(&s, "BGMummified Hand").is_none(),
        "BGMummified Hand must reset played_power_this_turn on EndTurn"
    );
}

#[test]
fn use_relic_commod_command_uses_clickable_index_and_from_json_restores_live_flags() {
    // CommandExecutor.executeRelicCommand indexes only ClickableRelics (incl. DieControlledRelic).
    let s = make_combat_state(
        &["BoardGame:BGTheDieRelic", "BoardGame:BurningBlood", "BGAkabeko"],
        vec![],
        vec![],
        true,
        vec![louse(10)],
    );
    let click = use_relic_action(&s, "BGAkabeko").unwrap();
    assert_eq!(click.to_commod_command(), "relic 1", "BurningBlood is not ClickableRelic, so Akabeko is clickable index 1");

    // Live JSON restoration: counter == -2 -> 0 uses; Holy Water counter == 1 -> 1 use;
    // pulsing Centennial Puzzle / Mummified Hand restore lost_hp_seen / played_power_this_turn.
    let live_json = serde_json::json!({
        "hp": 8, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [
            {"id": "BGHolyWater", "name": "Holy Water", "counter": 1, "clickable": true, "pulsing": true},
            {"id": "BGCentennialPuzzle", "name": "Centennial Puzzle", "counter": -1, "clickable": true, "pulsing": true},
            {"id": "BGMummified Hand", "name": "Mummified Hand", "counter": -1, "clickable": true, "pulsing": true},
            {"id": "BGCalipers", "name": "Calipers", "counter": -2, "clickable": true, "pulsing": false}
        ],
        "potions": [null, null],
        "screen": {
            "type": "combat", "encounter": "Test", "monsters": [louse(10)],
            "hand": [], "draw_pile": [make_card("BGStrike_R", 1, "ATTACK")],
            "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 3, "player_powers": [],
            "turn": 1, "die_roll": 3, "initial_die_roll": 3, "die_locked": true
        }
    });
    let live = GameState::from_json(&live_json.to_string()).unwrap();
    assert_eq!(live.relic_effective_counter(0), 1.0);
    assert!(live.relic_usable_now(0));
    assert!(live.relic_usable_now(1), "pulsing Centennial Puzzle restored lost_hp_seen");
    assert!(live.relic_usable_now(2), "pulsing Mummified Hand restored played_power_this_turn");
    assert!(!live.relic_usable_now(3), "counter == -2 restored uses_left = 0");
}
