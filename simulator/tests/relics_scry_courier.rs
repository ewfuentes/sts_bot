//! Batch 6 tests + review fixes: BGGoldenEye (Scry 3 & original grid indices),
//! BGTheCourier (unconditional click, force-lock, Potion/Relic, full-slot pending potion,
//! Old Coin cycling, mid-combat relic state for Abacus/Toolbox/Gambling Chip/Lantern),
//! mod shop layout & prices (3 colored cards by rarity, first relic -1, 0.95-1.05 jitter),
//! event die modifiers (auto-applied Lab/Blacksmith + Gambler's Brew + Wheel of Change)
//! + BGTombRedMask, and deep full-run fuzz test across all 81 Board Game relics.

use sts_simulator::effects::{DieOutcome, Effect};
use sts_simulator::pool::Pool;
use sts_simulator::{
    card_db, event_db, potion_db, relic_db, ActMap, Action, Card, GameState, HandCard, MapNode,
    MapNodeKind, Potion, Relic, Reward, Rng, Screen,
};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn make_relic(id: &str) -> Relic {
    Relic { id: id.into(), name: id.into(), counter: -1, clickable: false, pulsing: false }
}

fn use_relic_action(state: &GameState, relic_id: &str) -> Option<Action> {
    state.available_actions().into_iter().find(|a| {
        matches!(a, Action::UseRelic { relic_id: id, .. } if id == relic_id)
    })
}

fn combat_with_pools(relic_ids: &[&str], gold: u16, die_locked: bool, roll: u8) -> GameState {
    let mut s = GameState::new_ironclad_game(123);
    s.screen.truncate(1);
    s.gold = gold;
    s.relics = relic_ids.iter().map(|&id| make_relic(id)).collect();
    let relic_states: Vec<serde_json::Value> = relic_ids
        .iter()
        .map(|&id| serde_json::json!({
            "uses_left": relic_db::combat_initial_uses(id),
            "lost_hp_seen": false,
            "played_power_this_turn": false,
            "lantern_ready": false
        }))
        .collect();
    let c_val = serde_json::json!({
        "type": "combat",
        "encounter": "Test",
        "monsters": [{
            "id": "BGLouse", "name": "Louse", "hp": 15, "max_hp": 15,
            "block": 0, "intent": "ATTACK", "damage": 2, "hits": 1, "powers": [], "is_gone": false
        }],
        "hand": [HandCard { card: make_card("BGOffering", 0, "SKILL"), cost_override: None }],
        "draw_pile": [
            make_card("BGClumsy", -2, "CURSE"),
            make_card("BGBash", 2, "ATTACK"),
            make_card("BGDefend_R", 1, "SKILL"),
            make_card("BGStrike_R", 1, "ATTACK")
        ],
        "discard_pile": [],
        "exhaust_pile": [],
        "player_block": 0,
        "player_energy": 3,
        "player_powers": [],
        "turn": 1,
        "die_roll": roll,
        "initial_die_roll": roll,
        "die_locked": die_locked,
        "relic_states": relic_states
    });
    let c: Screen = serde_json::from_value(c_val).unwrap();
    s.push_screen(c);
    s
}

#[test]
fn golden_eye_scry_preserves_order_original_indices_roundtrips_and_gates_empty_draw_pile() {
    // BGGoldenEye.java (onRightClick) -> ScryAction(3).
    let mut s = combat_with_pools(&["BGGoldenEye"], 0, true, 3);
    // Draw pile (bottom -> top): [Clumsy, Bash, Defend, Strike].
    let click = use_relic_action(&s, "BGGoldenEye").expect("Golden Eye usable with non-empty draw pile");
    s.apply(&click);

    // ScrySelect has top-to-bottom with original 0-based grid indices: [(0, Strike), (1, Defend), (2, Bash)].
    assert!(matches!(s.current_screen(), Screen::ScrySelect { cards, .. } if cards.len() == 3));
    let json = s.to_json_with_stack().unwrap();
    let restored = GameState::from_json(&json).unwrap();
    assert_eq!(s.available_actions(), restored.available_actions());

    // Discard Defend (original grid index 1): Strike(0) moves to kept, Defend goes to discard,
    // and Bash keeps its original grid index 2 (so live CommunicationMod `choose 2` matches!).
    let pick_defend = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, choice_index: 1 } if card.id == "BGDefend_R"))
        .unwrap();
    assert_eq!(pick_defend.to_commod_command(), "choose 1");
    s.apply(&pick_defend);
    assert!(matches!(s.current_screen(), Screen::ScrySelect { cards, .. } if cards.len() == 1));
    let pick_bash = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGBash"))
        .unwrap();
    assert_eq!(pick_bash.to_commod_command(), "choose 2", "Remaining Scry card must retain original grid index");

    // Round-trip mid-pick preserves original index and kept cards identically.
    let mid_json = s.to_json_with_stack().unwrap();
    let mut mid_restored = GameState::from_json(&mid_json).unwrap();
    assert_eq!(s.available_actions(), mid_restored.available_actions());

    // Branch A: Proceed keeps Bash -> draw pile top-to-bottom is Strike, Bash, Clumsy.
    s.apply(&Action::Proceed);
    if let Screen::Combat { draw_pile, discard_pile, .. } = s.current_screen() {
        assert_eq!(discard_pile.len(), 1);
        assert_eq!(discard_pile[0].id, "BGDefend_R");
        let ids: Vec<&str> = draw_pile.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["BGClumsy", "BGBash", "BGStrike_R"], "Original relative top order preserved");
    } else {
        panic!("expected Combat");
    }

    // Branch B: Discarding Bash (orig index 2) on restored finishes Scry with Strike kept.
    mid_restored.apply(&pick_bash);
    if let Screen::Combat { draw_pile, discard_pile, .. } = mid_restored.current_screen() {
        let disc_ids: Vec<&str> = discard_pile.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(disc_ids, vec!["BGDefend_R", "BGBash"]);
        let draw_ids: Vec<&str> = draw_pile.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(draw_ids, vec!["BGClumsy", "BGStrike_R"]);
    } else {
        panic!("expected Combat");
    }

    // Used up for this combat.
    assert!(use_relic_action(&s, "BGGoldenEye").is_none());

    // Duplicate cards in Scry keep distinct choice indices (not deduplicated away).
    let mut dup = combat_with_pools(&["BGGoldenEye"], 0, true, 3);
    if let Screen::Combat { draw_pile, .. } = dup.current_screen_mut() {
        *draw_pile = vec![
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGDefend_R", 1, "SKILL"),
            make_card("BGStrike_R", 1, "ATTACK"),
        ];
    }
    dup.apply(&use_relic_action(&dup, "BGGoldenEye").unwrap());
    let grid_picks: Vec<_> = dup.available_actions().into_iter()
        .filter(|a| matches!(a, Action::PickGridCard { .. }))
        .collect();
    assert_eq!(grid_picks.len(), 3, "All 3 Scry positions must stay selectable even with duplicate cards");

    // Empty draw pile no-op gate.
    let mut empty = combat_with_pools(&["BGGoldenEye"], 0, true, 3);
    if let Screen::Combat { draw_pile, .. } = empty.current_screen_mut() {
        draw_pile.clear();
    }
    assert!(use_relic_action(&empty, "BGGoldenEye").is_none());
}

#[test]
fn courier_gates_force_lock_old_coin_cycling_full_slots_and_mid_combat_relics() {
    // BGTheCourier.java (onRightClick), BGTheCourierRelic.java, BGTheCourierConfirmPurchase.java,
    // EntropicBrewPotionButton.java, AbstractBGRelic.java (drawFromRelicDeck, setupObtainedDuringCombat).

    // 1. Even at 0 gold, Courier is clickable (force-locks die & cycles deck) and offers Potion + Relic.
    let mut g0 = combat_with_pools(&["BoardGame:BGTheDieRelic", "BGTheCourier"], 0, false, 4);
    if let Some(pools) = &mut g0.reward_pools {
        pools.relic_deck = Pool::ordered(vec!["BGAnchor".into(), "BGVajra".into()]);
    }
    let click0 = use_relic_action(&g0, "BGTheCourier").expect("BGTheCourier must be clickable even at 0 gold");
    g0.apply(&click0);
    if let Some(Screen::Combat { die_locked, player_block, .. }) = g0.active_combat() {
        assert!(*die_locked, "BGTheCourier.onRightClick must force-lock the die first");
        assert_eq!(*player_block, 1, "Loaded Die roll 4 triggered on Courier force-lock");
    }
    assert!(matches!(g0.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 2));
    // Picking Relic at 0 gold cycles BGAnchor to back of relic_deck without buying.
    g0.apply(&Action::PickChoice { label: "Courier: Relic".into(), choice_index: 1 });
    assert!(matches!(g0.current_screen(), Screen::Combat { .. }));
    assert_eq!(g0.reward_pools.as_mut().unwrap().draw_relic().as_deref(), Some("BGVajra"));

    // 2. At gold 3 without BGSozu, still offers BOTH Potion and Relic (not auto-picked Potion).
    let mut g3 = combat_with_pools(&["BGTheCourier"], 3, true, 4);
    g3.apply(&use_relic_action(&g3, "BGTheCourier").unwrap());
    assert!(matches!(g3.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 2));

    // 3. Full potion slots: Courier still offers Potion + Relic; buying a potion takes gold and
    // opens pending claim (EntropicBrewPotionButton) so player can use/discard a slot and claim it!
    let mut full = combat_with_pools(&["BGTheCourier"], 10, true, 4);
    full.potions = vec![
        Some(Potion { id: "BoardGame:BGBlock Potion".into(), name: "Block Potion".into() }),
        Some(Potion { id: "BoardGame:BGEnergy Potion".into(), name: "Energy Potion".into() }),
    ];
    full.reward_pools.as_mut().unwrap().potion_deck = Pool::ordered(vec!["BoardGame:BGFire Potion".into()]);
    full.apply(&use_relic_action(&full, "BGTheCourier").unwrap());
    assert!(matches!(full.current_screen(), Screen::ChoiceSelect { choices, .. } if choices.len() == 2));
    full.apply(&Action::PickChoice { label: "Courier: Potion".into(), choice_index: 0 });
    let buy_pot = full.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Buy BoardGame:BGFire Potion")))
        .expect("Courier must offer buying revealed potion even with full slots");
    full.apply(&buy_pot);
    assert_eq!(full.gold, 8, "Buying Fire Potion (2g) takes gold");
    assert!(matches!(full.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1));
    // Player can UsePotion (e.g. Block Potion) to free a slot, then claim the bought Fire Potion!
    let use_blk = full.available_actions().into_iter()
        .find(|a| matches!(a, Action::UsePotion { slot: 0, .. }))
        .expect("UsePotion available while holding pending Courier potion");
    full.apply(&use_blk);
    assert!(full.potions[0].is_none());
    full.apply(&Action::TakeReward { choice_index: 0 });
    assert!(matches!(full.current_screen(), Screen::Combat { .. }));
    assert_eq!(full.potions[0].as_ref().map(|p| p.id.as_str()), Some("BoardGame:BGFire Potion"));

    // 4. BGOld Coin cycles back into relic_deck (NOT removed) when skipped by Courier or Shop.
    let mut oc = combat_with_pools(&["BGSozu", "BGTheCourier"], 20, true, 4);
    oc.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec![
        "BGOld Coin".into(),
        "BGAnchor".into(),
        "BGVajra".into(),
    ]);
    oc.apply(&use_relic_action(&oc, "BGTheCourier").unwrap());
    assert!(oc.has_relic("BGDiscardedOld Coin"));
    // Discard BGAnchor, then check relic_deck still contains BGOld Coin after cycling BGVajra!
    oc.apply(&Action::PickChoice { label: "Discard BGAnchor".into(), choice_index: 1 });
    assert_eq!(oc.reward_pools.as_mut().unwrap().draw_relic().as_deref(), Some("BGVajra"));
    assert_eq!(
        oc.reward_pools.as_mut().unwrap().draw_relic().as_deref(),
        Some("BGOld Coin"),
        "BGOld Coin must cycle back into relic_deck, not be removed"
    );

    // 5. Mid-combat relic acquisition matches AbstractBGRelic.setupObtainedDuringCombat:
    // - Self-Forming Clay bought AFTER HP loss starts with lost_hp_seen = false.
    let mut clay = combat_with_pools(&["BGSozu", "BGTheCourier"], 20, true, 4);
    clay.apply(&Action::PlayCard {
        card: make_card("BGOffering", 0, "SKILL"),
        hand_index: 0,
        target_index: None,
        target_name: None,
    });
    clay.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec!["BGSelf Forming Clay".into()]);
    clay.apply(&use_relic_action(&clay, "BGTheCourier").unwrap());
    let buy = clay.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.starts_with("Buy")))
        .unwrap();
    clay.apply(&buy);
    assert!(clay.has_relic("BGSelf Forming Clay"));
    assert!(use_relic_action(&clay, "BGSelf Forming Clay").is_none());

    // - Non-clickable die modifiers (BGTheAbacus, BGToolbox, BGGambling Chip) start with
    //   available = false (uses_left = 0) when bought mid-combat — unusable for rest of combat!
    for mod_relic in ["BGTheAbacus", "BGToolbox", "BGGambling Chip"] {
        let mut mr = combat_with_pools(&["BGSozu", "BGTheCourier"], 20, true, 3);
        mr.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec![mod_relic.into()]);
        mr.apply(&use_relic_action(&mr, "BGTheCourier").unwrap());
        let buy = mr.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickChoice { label, .. } if label.starts_with("Buy")))
            .unwrap();
        mr.apply(&buy);
        assert!(mr.has_relic(mod_relic));
        // End turn: next turn must auto-lock (die_locked == true) because uses_left == 0!
        mr.apply(&Action::EndTurn);
        if let Some(Screen::Combat { die_locked, relic_states, .. }) = mr.active_combat() {
            assert_eq!(relic_states.last().unwrap().uses_left, 0, "{mod_relic} must have 0 uses mid-combat");
            assert!(*die_locked, "{mod_relic} bought mid-combat must not unlock die on next turn");
        }
    }

    // - BGLantern bought mid-combat starts with firstTurn = true -> gives +1 Energy at next turn start!
    let mut lan = combat_with_pools(&["BGSozu", "BGTheCourier"], 20, true, 3);
    lan.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec!["BGLantern".into()]);
    lan.apply(&use_relic_action(&lan, "BGTheCourier").unwrap());
    let buy = lan.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.starts_with("Buy")))
        .unwrap();
    lan.apply(&buy);
    assert!(lan.has_relic("BGLantern"));
    lan.apply(&Action::EndTurn);
    if let Some(Screen::Combat { player_energy, .. }) = lan.active_combat() {
        // BGSozu gives 4 base energy + mid-combat BGLantern gives +1 = 5.
        assert_eq!(*player_energy, 5, "BGLantern bought mid-combat must grant +1 Energy on next turn start");
    }
    // Only fires once (turn after that is back to base 4 energy from BGSozu).
    lan.apply(&Action::EndTurn);
    if let Some(Screen::Combat { player_energy, .. }) = lan.active_combat() {
        assert_eq!(*player_energy, 4, "BGLantern mid-combat +1 Energy fires only once");
    }
}

#[test]
fn mod_shop_layout_and_prices_match_merchant_and_shop_screen_patches() {
    // Base price tables.
    assert_eq!(relic_db::price_of("BGGolden Idol"), 4);
    assert_eq!(relic_db::price_of("BGOrichalcum"), 5);
    assert_eq!(relic_db::price_of("BGAnchor"), 6);
    assert_eq!(relic_db::price_of("BGGoldenEye"), 7);
    assert_eq!(relic_db::price_of("BGMolten Egg 2"), 8);
    assert_eq!(relic_db::price_of("BGDead Branch"), 9);
    assert_eq!(relic_db::price_of("BGMummified Hand"), 10);
    assert_eq!(relic_db::price_of("BGIncense Burner"), 11);
    assert_eq!(potion_db::price_of("BoardGame:BGBlock Potion"), 2);
    assert_eq!(potion_db::price_of("BoardGame:BGFairyPotion"), 3);
    assert_eq!(potion_db::price_of("BoardGame:BGGhostInAJar"), 4);

    // Travel into generated shops across many seeds and verify:
    // - 3 colored cards, then 3 colorless ones, the last in its own row (BGMerchant.java:50-68)
    // - Cards priced strictly by rarity: Common/Basic=2, Uncommon=3, Rare=6
    // - First relic discounted by 1 (BGShopScreen.ShopScreenInitRelicsPatch)
    // - Vanilla 0.95-1.05 jitter lets Incense Burner (base 11) vary across 10..=12
    // - Purge cost 3 (A<8) / 4 (A>=8)
    let mut saw_incense_prices = std::collections::HashSet::new();
    for seed in 0..80u64 {
        let mut s = GameState::new_ironclad_game(seed + 500);
        s.screen.truncate(1);
        if seed == 0 {
            s.ascension = 8;
        }
        // Put Incense Burner at slot 1 (non-discounted) on every seed to check jitter range.
        s.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec![
            "BGAnchor".into(),
            "BGIncense Burner".into(),
            "BGVajra".into(),
        ]);
        let map = ActMap::new(vec![MapNode {
            x: 0,
            y: 0,
            kind: MapNodeKind::Shop,
            edges: vec![],
            encounter: None,
            seed: seed + 1,
        }]);
        s.map = Some(map.clone());
        s.set_screen(Screen::new_map(&map, 0));
        s.apply(&Action::TravelTo {
            kind: MapNodeKind::Shop,
            choice_index: 0,
            label: "Shop (0,0)".into(),
        });
        let Screen::Shop { cards, relics, potions, purge_cost } = s.current_screen() else {
            panic!("expected Shop");
        };
        assert_eq!(cards.len(), 6, "BGMerchant offers 3 colored and 3 colorless cards");
        for (i, sc) in cards.iter().enumerate() {
            assert_eq!(card_db::lookup(&sc.card.id).unwrap().colorless, i >= 3, "{} in slot {i}", sc.card.id);
            assert_eq!(sc.second_row, i == 5);
            let expected = match card_db::lookup(&sc.card.id).unwrap().rarity {
                card_db::CardRarity::Basic | card_db::CardRarity::Common => 2,
                card_db::CardRarity::Uncommon => 3,
                card_db::CardRarity::Rare => 6,
            };
            assert_eq!(sc.price, Some(expected), "Card {} price must match rarity", sc.card.id);
        }
        assert_eq!(relics.len(), 3);
        assert_eq!(relics[0].id, "BGAnchor");
        assert_eq!(relics[0].price, Some(5), "First shop relic gets -1 discount (BGAnchor 6 -> 5)");
        assert_eq!(relics[1].id, "BGIncense Burner");
        let inc_price = relics[1].price.unwrap();
        assert!((10..=12).contains(&inc_price), "Incense Burner jittered price must be in 10..=12, got {inc_price}");
        saw_incense_prices.insert(inc_price);
        assert_eq!(relics[2].id, "BGVajra");
        assert_eq!(relics[2].price, Some(7));
        assert_eq!(potions.len(), 3);
        assert_eq!(*purge_cost, Some(if seed == 0 { 4 } else { 3 }));
    }
    assert!(
        saw_incense_prices.len() >= 2,
        "Expected 0.95-1.05 jitter to vary Incense Burner price across seeds, saw {:?}",
        saw_incense_prices
    );
    // 2. Basic cards in shop price at 9999 (AbstractBGCard.AbstractCardGetPricePatch).
    let mut basic_shop = GameState::new_ironclad_game(600);
    basic_shop.screen.truncate(1);
    basic_shop.reward_pools.as_mut().unwrap().card_deck = Pool::ordered(vec![
        "BGStrike_R".into(),
        "BGAnger".into(),
        "BGBattle Trance".into(),
    ]);
    basic_shop.reward_pools.as_mut().unwrap().colorless_deck = Pool::ordered(vec![]);
    let bmap = ActMap::new(vec![MapNode {
        x: 0,
        y: 0,
        kind: MapNodeKind::Shop,
        edges: vec![],
        encounter: None,
        seed: 1,
    }]);
    basic_shop.map = Some(bmap.clone());
    basic_shop.set_screen(Screen::new_map(&bmap, 0));
    basic_shop.apply(&Action::TravelTo {
        kind: MapNodeKind::Shop,
        choice_index: 0,
        label: "Shop (0,0)".into(),
    });
    let Screen::Shop { cards: bcards, .. } = basic_shop.current_screen() else { panic!("expected Shop") };
    assert_eq!(bcards.iter().map(|c| c.price).collect::<Vec<_>>(), vec![Some(9999), Some(2), Some(3)]);
}

#[test]
fn pending_courier_potion_survives_combat_victory_and_full_slot_reward_gates_claim() {
    // Item 1 + Owner decision: EntropicBrewPotionButton is NOT cleared on combat victory
    // (only on nextRoomTransition or non-potion die lock-in). Killing the last monster while
    // a bought Courier potion is pending must carry it into post-combat CombatRewards as a
    // visible POTION reward, claimable once a slot is free.
    let mut s = combat_with_pools(&["BGTheCourier"], 10, true, 4);
    // Give the sole monster 3 HP so BGFire Potion (4 dmg) kills it immediately.
    if let Some(Screen::Combat { encounter, monsters, .. }) = s.screen.iter_mut().rev().find(|sc| matches!(sc, Screen::Combat { .. })) {
        *encounter = "UNKNOWN_MONSTER".into();
        monsters[0].hp = 3;
        monsters[0].max_hp = 3;
    }
    s.potions = vec![
        Some(Potion { id: "BoardGame:BGFire Potion".into(), name: "Fire Potion".into() }),
        Some(Potion { id: "BoardGame:BGBlock Potion".into(), name: "Block Potion".into() }),
    ];
    // Courier draws BGEnergy Potion, then combat reward draws BGSwift Potion.
    s.reward_pools.as_mut().unwrap().potion_deck = Pool::ordered(vec![
        "BoardGame:BGEnergy Potion".into(),
        "BoardGame:BGSwift Potion".into(),
    ]);

    // Click Courier -> Potion -> Buy BGEnergy Potion (full slots -> pending CombatRewards).
    s.apply(&use_relic_action(&s, "BGTheCourier").unwrap());
    s.apply(&Action::PickChoice { label: "Courier: Potion".into(), choice_index: 0 });
    let buy = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Buy BoardGame:BGEnergy Potion")))
        .expect("should offer buying Energy Potion");
    s.apply(&buy);
    assert_eq!(s.gold, 8);
    assert!(matches!(s.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1));

    // Use Fire Potion (slot 0) -> TargetSelect -> kill the monster -> combat ends!
    let use_fire = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::UsePotion { slot: 0, .. }))
        .expect("Fire Potion usable while Courier potion pending");
    s.apply(&use_fire);
    if matches!(s.current_screen(), Screen::TargetSelect { .. }) {
        let tgt = s.available_actions()[0].clone();
        s.apply(&tgt);
    }

    // Combat ended: post-combat CombatRewards must contain the fight's own potion reward AND
    // the carried-over Courier potion (BoardGame:BGEnergy Potion)!
    let Screen::CombatRewards { rewards, .. } = s.current_screen() else {
        panic!("expected post-combat CombatRewards, got {:?}", s.current_screen());
    };
    let _courier_idx = rewards.iter().position(|r| {
        r.reward_type == "POTION"
            && r.potion.as_ref().is_some_and(|p| p.id == "BoardGame:BGEnergy Potion")
    }).expect("Carried-over Courier potion must remain visible in post-combat CombatRewards");
    let fight_pot_idx = rewards.iter().position(|r| {
        r.reward_type == "POTION"
            && r.potion.as_ref().is_some_and(|p| p.id == "BoardGame:BGSwift Potion")
    }).expect("Normal combat potion reward must also be present");

    // Claim the fight's potion first -> slots are now full again ([Swift, Block]).
    s.apply(&Action::TakeReward { choice_index: fight_pot_idx as u8 });
    assert!(s.potions.iter().all(|p| p.is_some()));

    // Carried-over Courier potion stays visible in rewards, but TakeReward is omitted while full!
    let remaining_courier_idx = match s.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards.iter().position(|r| {
            r.reward_type == "POTION"
                && r.potion.as_ref().is_some_and(|p| p.id == "BoardGame:BGEnergy Potion")
        }).expect("Carried-over Courier potion must stay visible while slots are full"),
        other => panic!("expected CombatRewards, got {:?}", other),
    };
    assert!(
        !s.available_actions().iter().any(|a| matches!(a, Action::TakeReward { choice_index } if *choice_index == remaining_courier_idx as u8)),
        "TakeReward for carried-over Courier potion must be hidden while slots are full"
    );
    // Discard Block Potion (slot 1) -> TakeReward appears and claims BGEnergy Potion!
    s.apply(&Action::DiscardPotion { slot: 1 });
    assert!(
        s.available_actions().iter().any(|a| matches!(a, Action::TakeReward { choice_index } if *choice_index == remaining_courier_idx as u8)),
        "TakeReward must appear once a potion slot is freed"
    );
    s.apply(&Action::TakeReward { choice_index: remaining_courier_idx as u8 });
    assert_eq!(s.potions[1].as_ref().map(|p| p.id.as_str()), Some("BoardGame:BGEnergy Potion"));

    // Standalone full-slot CombatRewards gate: potion stays visible, TakeReward hidden until DiscardPotion.
    let mut r = GameState::new_ironclad_game(601);
    r.screen.truncate(1);
    r.potions = vec![
        Some(Potion { id: "BoardGame:BGBlock Potion".into(), name: "Block Potion".into() }),
        Some(Potion { id: "BoardGame:BGSwift Potion".into(), name: "Swift Potion".into() }),
    ];
    r.push_screen(Screen::CombatRewards {
        rewards: vec![Reward::potion(Potion { id: "BoardGame:BGFire Potion".into(), name: "Fire Potion".into() })],
        from_elite: false,
        curse_on_close: false,
    });
    assert!(matches!(r.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1));
    assert!(!r.available_actions().iter().any(|a| matches!(a, Action::TakeReward { .. })));
    r.apply(&Action::DiscardPotion { slot: 0 });
    assert!(r.available_actions().iter().any(|a| matches!(a, Action::TakeReward { choice_index: 0 })));
    r.apply(&Action::TakeReward { choice_index: 0 });
    assert_eq!(r.potions[0].as_ref().map(|p| p.id.as_str()), Some("BoardGame:BGFire Potion"));
    assert!(matches!(r.current_screen(), Screen::Map { .. }));
}

#[test]
fn event_die_modifiers_auto_apply_for_lab_blacksmith_and_support_gamblers_brew() {
    // 1. Wheel of Change with Abacus + Toolbox + Gambling Chip + Gambler's Brew offers
    //    Reroll, Keep, Abacus, Toolbox, and Use Gambler's Brew (which opens 6 choices).
    let mut s = GameState::new_ironclad_game(50);
    s.screen.truncate(1);
    s.relics.push(make_relic("BGTheAbacus"));
    s.relics.push(make_relic("BGToolbox"));
    s.relics.push(make_relic("BGGambling Chip"));
    s.potions[0] = Some(Potion { id: "BoardGame:BGGamblersBrew".into(), name: "Gambler's Brew".into() });
    let wheel = event_db::lookup("BGWheel of Change").unwrap();
    let roll_eff = match &wheel.options[0].effects[0] {
        Effect::EventDieRoll { outcomes, auto_apply_relics, .. } => {
            Effect::EventDieRoll { seed: 42, outcomes, auto_apply_relics: *auto_apply_relics }
        }
        _ => panic!(),
    };
    s.push_screen(Screen::ChoiceSelect {
        choices: vec![("Spin".into(), vec![roll_eff])],
        target_index: None,
    });
    s.apply(&Action::PickChoice { label: "Spin".into(), choice_index: 0 });
    let choice_acts: Vec<Action> = s.available_actions().into_iter()
        .filter(|a| matches!(a, Action::PickChoice { .. }))
        .collect();
    assert_eq!(choice_acts.len(), 5, "Reroll + Keep + Abacus + Toolbox + Use Gambler's Brew on Wheel of Change");

    // Branch A: Use Gambler's Brew consumes potion and offers all 6 results!
    let mut brew_branch = s.clone();
    let use_brew = brew_branch.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Gambler's Brew")))
        .unwrap();
    brew_branch.apply(&use_brew);
    assert!(brew_branch.potions[0].is_none(), "Gambler's Brew consumed");
    let six_choices = brew_branch.available_actions();
    assert_eq!(six_choices.len(), 6, "BGGremlinWheelGame CUR_SCREEN.POTION offers all 6 outcomes");
    let gold_before = brew_branch.gold;
    brew_branch.apply(&six_choices[0]); // Roll 1 = Gain 4 Gold
    assert_eq!(brew_branch.gold, gold_before + 4);

    // Branch B: Using Gambling Chip reroll transitions to a roll WITHOUT another Reroll option.
    let reroll = choice_acts.into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Gambling Chip")))
        .unwrap();
    s.apply(&reroll);
    let after_reroll = s.available_actions();
    assert!(
        !after_reroll.iter().any(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Gambling Chip"))),
        "Gambling Chip only rerolls once per event"
    );
    assert!(
        after_reroll.iter().any(|a| matches!(a, Action::PickChoice { label, .. } if label.contains("Gambler's Brew"))),
        "Gambler's Brew still offered after Gambling Chip reroll"
    );

    // 2. BGLab & BGAccursedBlacksmith: Abacus (3->win), Toolbox (1->win), Gambling Chip (auto-reroll
    //    on loss) apply AUTOMATICALLY with zero extra choices; on a loss with Gambler's Brew, offer
    //    2 choices (Accept loss vs Use Gambler's Brew to force win).
    let lab = event_db::lookup("BGLab").unwrap();
    let (lab_outcomes, lab_auto) = match &lab.options[0].effects[0] {
        Effect::EventDieRoll { outcomes, auto_apply_relics, .. } => (*outcomes, *auto_apply_relics),
        _ => panic!(),
    };
    assert!(lab_auto, "BGLab must have auto_apply_relics = true");
    let seed_for_roll = |target: u8| -> u64 {
        (0..200u64).find(|&sd| Rng::from_seed(sd).roll_die(6) == target).unwrap()
    };

    // Roll 3 with Abacus -> auto-wins (2 potions, no ChoiceSelect)!
    let mut lab_abacus = GameState::new_ironclad_game(51);
    lab_abacus.screen.truncate(1);
    lab_abacus.relics.push(make_relic("BGTheAbacus"));
    lab_abacus.potions = vec![None, None];
    lab_abacus.push_screen(Screen::ChoiceSelect {
        choices: vec![("Lab".into(), vec![Effect::EventDieRoll { seed: seed_for_roll(3), outcomes: lab_outcomes, auto_apply_relics: true }])],
        target_index: None,
    });
    lab_abacus.apply(&Action::PickChoice { label: "Lab".into(), choice_index: 0 });
    assert!(matches!(lab_abacus.current_screen(), Screen::Map { .. }), "Abacus must auto-apply on Lab roll 3");
    assert_eq!(lab_abacus.potions.iter().filter(|p| p.is_some()).count(), 2);

    // Roll 1 with Toolbox -> auto-wins!
    let mut lab_tb = GameState::new_ironclad_game(52);
    lab_tb.screen.truncate(1);
    lab_tb.relics.push(make_relic("BGToolbox"));
    lab_tb.potions = vec![None, None];
    lab_tb.push_screen(Screen::ChoiceSelect {
        choices: vec![("Lab".into(), vec![Effect::EventDieRoll { seed: seed_for_roll(1), outcomes: lab_outcomes, auto_apply_relics: true }])],
        target_index: None,
    });
    lab_tb.apply(&Action::PickChoice { label: "Lab".into(), choice_index: 0 });
    assert!(matches!(lab_tb.current_screen(), Screen::Map { .. }), "Toolbox must auto-apply on Lab roll 1");
    assert_eq!(lab_tb.potions.iter().filter(|p| p.is_some()).count(), 2);

    // Roll 2 (loss) with Gambler's Brew -> offers Accept loss vs Use Gambler's Brew (force win)!
    let mut lab_brew = GameState::new_ironclad_game(53);
    lab_brew.screen.truncate(1);
    lab_brew.potions = vec![
        Some(Potion { id: "BoardGame:BGGamblersBrew".into(), name: "Gambler's Brew".into() }),
        None,
    ];
    lab_brew.push_screen(Screen::ChoiceSelect {
        choices: vec![("Lab".into(), vec![Effect::EventDieRoll { seed: seed_for_roll(2), outcomes: lab_outcomes, auto_apply_relics: true }])],
        target_index: None,
    });
    lab_brew.apply(&Action::PickChoice { label: "Lab".into(), choice_index: 0 });
    let brew_opts: Vec<Action> = lab_brew.available_actions().into_iter()
        .filter(|a| matches!(a, Action::PickChoice { .. }))
        .collect();
    assert_eq!(brew_opts.len(), 2, "Lab loss with Gambler's Brew offers Accept loss vs Force win");
    lab_brew.apply(&brew_opts[1]); // Use Gambler's Brew -> consumes slot 0, gains 2 potions into slots 0 & 1!
    assert!(matches!(lab_brew.current_screen(), Screen::Map { .. }));
    assert_eq!(lab_brew.potions.iter().filter(|p| p.is_some()).count(), 2);

    // Roll 6 (win) with Gambling Chip -> auto-wins immediately (NO reroll prompt on a win!).
    let mut lab_win = GameState::new_ironclad_game(54);
    lab_win.screen.truncate(1);
    lab_win.relics.push(make_relic("BGGambling Chip"));
    lab_win.potions = vec![None, None];
    lab_win.push_screen(Screen::ChoiceSelect {
        choices: vec![("Lab".into(), vec![Effect::EventDieRoll { seed: seed_for_roll(6), outcomes: lab_outcomes, auto_apply_relics: true }])],
        target_index: None,
    });
    lab_win.apply(&Action::PickChoice { label: "Lab".into(), choice_index: 0 });
    assert!(matches!(lab_win.current_screen(), Screen::Map { .. }), "Gambling Chip must not prompt on a Lab win");
    assert_eq!(lab_win.potions.iter().filter(|p| p.is_some()).count(), 2);

    // Explicit flag check (Item 3): a 2-outcome 1..=3 / 4..=6 roll with auto_apply_relics = false
    // (like Scrap Ooze / Dead Adventurer) must offer explicit choices rather than auto-applying!
    static EXPLICIT_BINARY: &[DieOutcome] = &[
        DieOutcome { min: 1, max: 3, effects: &[Effect::LoseHP(1)] },
        DieOutcome { min: 4, max: 6, effects: &[Effect::GainGold(5)] },
    ];
    let mut explicit_ev = GameState::new_ironclad_game(55);
    explicit_ev.screen.truncate(1);
    explicit_ev.relics.push(make_relic("BGTheAbacus"));
    explicit_ev.push_screen(Screen::ChoiceSelect {
        choices: vec![("Roll".into(), vec![Effect::EventDieRoll { seed: seed_for_roll(3), outcomes: EXPLICIT_BINARY, auto_apply_relics: false }])],
        target_index: None,
    });
    explicit_ev.apply(&Action::PickChoice { label: "Roll".into(), choice_index: 0 });
    let explicit_choices: Vec<Action> = explicit_ev.available_actions().into_iter()
        .filter(|a| matches!(a, Action::PickChoice { .. }))
        .collect();
    assert_eq!(explicit_choices.len(), 2, "auto_apply_relics=false must offer explicit Keep + Abacus choices even on 2 outcomes");

    // 3. BGTombRedMask: BGRedMask unlocks "Don the Red Mask (Gain 6 Gold)".
    let tomb = event_db::lookup("BGTombRedMask").unwrap();
    let build_tomb = |has_mask: bool| -> Vec<String> {
        let mut st = GameState::new_ironclad_game(55);
        if has_mask {
            st.relics.push(make_relic("BGRedMask"));
        }
        tomb.options.iter()
            .filter(|o| o.condition.is_none_or(|c| st.meets_event_condition(&c)))
            .map(|o| o.label.to_string()).collect()
    };
    assert_eq!(build_tomb(false).len(), 2);
    assert_eq!(build_tomb(true).len(), 3);
    assert!(build_tomb(true).iter().any(|l| l.contains("Red Mask")));
}

#[test]
fn fuzz_500_full_runs_with_forced_relics_zero_panics_deadlocks_or_cycles() {
    // 500 full-run fuzz games injecting all 81 relics via Effect::GainRelic (exercising every
    // on_equip, die-controlled, clickable, passive, shop, event, and Neow path). Half the runs
    // use high HP + gold and avoid premature EndTurn so runs regularly reach shops, events,
    // elites, and the Act 1 boss.
    let all_relics: Vec<&str> = relic_db::implemented_relic_ids();
    assert_eq!(all_relics.len(), 81);

    let mut total_shops = 0usize;
    let mut max_floor = 0u8;

    for seed in 0..500u64 {
        let mut s = GameState::new_ironclad_game(seed + 1000);
        let deep = seed % 2 == 0;
        if deep {
            s.hp = 80;
            s.max_hp = 80;
            s.gold = 30;
        } else {
            s.gold = 12;
        }

        // Inject 2 relics via Effect::GainRelic (cycling through all 81 relics, including
        // all on_equip consumables!). Skip starter relics already present.
        let r1 = all_relics[(seed as usize) % all_relics.len()];
        let r2 = all_relics[((seed as usize) * 7 + 13) % all_relics.len()];
        let mut to_gain = Vec::new();
        for rid in [r1, r2] {
            if !s.has_relic(rid) {
                to_gain.push(Effect::GainRelic(rid.into()));
            }
        }
        if !to_gain.is_empty() {
            s.push_screen(Screen::ChoiceSelect {
                choices: vec![("Inject".into(), to_gain)],
                target_index: None,
            });
            s.apply(&Action::PickChoice { label: "Inject".into(), choice_index: 0 });
        }

        let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut steps = 0usize;
        let mut counted_shop_floor: Option<u8> = None;
        while !matches!(s.current_screen(), Screen::GameOver { .. }) {
            if s.floor > max_floor {
                max_floor = s.floor;
            }
            if matches!(s.current_screen(), Screen::Shop { .. }) && counted_shop_floor != Some(s.floor) {
                counted_shop_floor = Some(s.floor);
                total_shops += 1;
            }
            let actions = s.available_actions();
            assert!(
                !actions.is_empty(),
                "Deadlock on seed {} step {} screen {:?}",
                seed,
                steps,
                s.current_screen()
            );
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let mut idx = ((rng >> 33) as usize) % actions.len();
            // On deep runs, usually avoid EndTurn when other actions exist so fights progress.
            if deep && matches!(actions[idx], Action::EndTurn) && actions.len() > 1 && (rng >> 20) % 5 != 0 {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                idx = ((rng >> 33) as usize) % actions.len();
            }
            s.apply(&actions[idx]);
            steps += 1;
            assert!(
                steps < 20_000,
                "Possible infinite cycle on seed {} screen {:?}",
                seed,
                s.current_screen()
            );
        }
    }
    assert!(max_floor >= 5, "Deep fuzz should progress well past floor 1 (max_floor={max_floor})");
    assert!(total_shops >= 50, "Deep fuzz should exercise many shops (total_shops={total_shops})");
}
