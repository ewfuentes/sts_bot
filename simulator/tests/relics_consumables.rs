//! Batch 5 tests: 7 consumable boss relics (BGAstrolabe, BGEmpty Cage, BGPandora's Box,
//! BGEnchiridion, BGOrrery, BGCalling Bell, BGTiny House) and 2 out-of-combat clickables
//! (BGWar Paint, BGWhetstone) + multi-pick Screen::Grid.

use std::collections::HashSet;
use sts_simulator::effects::Effect;
use sts_simulator::{Action, Card, GameState, Relic, Reward, Screen};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn make_relic(id: &str, counter: i32) -> Relic {
    Relic { id: id.into(), name: id.into(), counter, clickable: false, pulsing: false }
}

fn new_game_at_map(seed: u64) -> GameState {
    let mut s = GameState::new_ironclad_game(seed);
    s.screen.truncate(1);
    s
}

fn trigger_gain_relic(state: &mut GameState, relic_id: &str) {
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("Gain".into(), vec![Effect::GainRelic(relic_id.into())])],
        target_index: None,
    });
    state.apply(&Action::PickChoice { label: "Gain".into(), choice_index: 0 });
}

fn use_relic_action(state: &GameState, relic_id: &str) -> Option<Action> {
    state.available_actions().into_iter().find(|a| {
        matches!(a, Action::UseRelic { relic_id: id, .. } if id == relic_id)
    })
}

#[test]
fn astrolabe_upgrades_three_cards_roundtrips_mid_pick_and_auto_upgrades_small_decks() {
    // BGAstrolabe.java (onEquip, update, giveCards).
    let mut s = new_game_at_map(10);
    trigger_gain_relic(&mut s, "BGAstrolabe");
    assert_eq!(s.relics.iter().find(|r| r.id == "BGAstrolabe").unwrap().counter, -1);
    assert!(matches!(s.current_screen(), Screen::Grid { purpose, remaining: 3, .. } if purpose == "upgrade"));

    // Pick 1st card (Bash, sorted first alphabetically), then verify JSON round-trip preserves remaining == 2 & picked.
    let pick1 = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGBash"))
        .unwrap();
    s.apply(&pick1);
    assert!(matches!(s.current_screen(), Screen::Grid { remaining: 2, .. }));

    let json = s.to_json_with_stack().unwrap();
    let mut restored = GameState::from_json(&json).unwrap();
    assert!(matches!(restored.current_screen(), Screen::Grid { remaining: 2, .. }));

    for st in [&mut s, &mut restored] {
        // Pick 2nd & 3rd cards (two Strikes).
        let p2 = st.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGStrike_R"))
            .unwrap();
        st.apply(&p2);
        assert!(matches!(st.current_screen(), Screen::Grid { remaining: 1, .. }));
        let p3 = st.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGStrike_R"))
            .unwrap();
        st.apply(&p3);
        assert!(matches!(st.current_screen(), Screen::Map { .. }));
        assert_eq!(st.deck.iter().filter(|c| c.upgraded).count(), 3);
        assert_eq!(st.deck.iter().filter(|c| c.id == "BGStrike_R" && c.upgraded).count(), 2);
        assert!(st.deck.iter().any(|c| c.id == "BGBash" && c.upgraded));
    }

    // Auto-upgrade when <= 3 upgradable cards exist (no Grid pushed).
    let mut small = new_game_at_map(11);
    small.deck = vec![
        make_card("BGStrike_R", 1, "ATTACK"),
        make_card("BGDefend_R", 1, "SKILL"),
    ];
    trigger_gain_relic(&mut small, "BGAstrolabe");
    assert!(matches!(small.current_screen(), Screen::Map { .. }));
    assert!(small.deck.iter().all(|c| c.upgraded));
}

#[test]
fn empty_cage_removes_two_cards_and_auto_removes_small_decks() {
    // BGEmptyCage.java (onEquip, update, deleteCards).
    let mut s = new_game_at_map(20);
    s.deck.push(make_card("AscendersBane", -2, "CURSE"));
    s.deck.push(make_card("BGParasite", -2, "CURSE"));
    let start_len = s.deck.len();
    let start_hp = s.hp;

    trigger_gain_relic(&mut s, "BGEmpty Cage");
    if let Screen::Grid { purpose, cards, remaining, .. } = s.current_screen() {
        assert_eq!(purpose, "purge");
        assert_eq!(*remaining, 2);
        assert!(!cards.iter().any(|c| c.id == "AscendersBane"), "AscendersBane is not purgeable");
        assert!(cards.iter().any(|c| c.id == "BGParasite"), "Parasite is purgeable");
    } else {
        panic!("expected purge Grid");
    }

    // Sorted canonical increasing-index order: BGParasite sorts before BGStrike_R.
    let pick_parasite = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGParasite"))
        .unwrap();
    s.apply(&pick_parasite);
    assert!(matches!(s.current_screen(), Screen::Grid { remaining: 1, .. }));

    let pick_strike = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGStrike_R"))
        .unwrap();
    s.apply(&pick_strike);

    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), start_len - 2);
    assert_eq!(s.hp, start_hp - 2, "Removing BGParasite via Empty Cage still deals 2 HP loss");

    // Auto-remove when <= 2 purgeable cards exist.
    let mut small = new_game_at_map(21);
    small.deck = vec![make_card("BGStrike_R", 1, "ATTACK"), make_card("AscendersBane", -2, "CURSE")];
    trigger_gain_relic(&mut small, "BGEmpty Cage");
    assert!(matches!(small.current_screen(), Screen::Map { .. }));
    assert_eq!(small.deck.len(), 1);
    assert_eq!(small.deck[0].id, "AscendersBane");
}

#[test]
fn pandoras_box_transforms_three_non_curse_cards_without_repicking_outputs() {
    // BGPandorasBox.java (onEquip, giveCards) + TransformPatch.java (getTransformableCards).
    let mut s = new_game_at_map(30);
    s.deck.push(make_card("BGParasite", -2, "CURSE"));
    let start_len = s.deck.len();

    trigger_gain_relic(&mut s, "BGPandora's Box");
    if let Screen::Grid { purpose, cards, remaining, .. } = s.current_screen() {
        assert_eq!(purpose, "transform");
        assert_eq!(*remaining, 3);
        assert!(
            !cards.iter().any(|c| c.card_type == "CURSE"),
            "TransformPatch.getTransformableCards excludes BG_CURSE"
        );
    } else {
        panic!("expected transform Grid");
    }

    // Pick 3 Strikes; transforms are batched until all 3 picks complete so outputs aren't revealed early.
    for expected_rem in [2u8, 1u8] {
        let pick = s.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGStrike_R"))
            .unwrap();
        s.apply(&pick);
        assert!(matches!(s.current_screen(), Screen::Grid { remaining, .. } if *remaining == expected_rem));
        assert_eq!(s.deck.iter().filter(|c| c.id == "BGStrike_R").count(), 5, "Deck unchanged until all 3 picked");
    }
    let pick3 = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGStrike_R"))
        .unwrap();
    s.apply(&pick3);

    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), start_len);
    assert_eq!(s.deck.iter().filter(|c| c.id == "BGStrike_R").count(), 2);
    assert!(s.deck.iter().any(|c| c.id == "BGParasite"), "Curse untouched");
}

#[test]
fn enchiridion_offers_five_distinct_rares_non_skippable_with_egg_preview() {
    // BGEnchiridion.java (onEquip, giveCards).
    let mut s = new_game_at_map(40);
    s.relics.push(make_relic("BGMolten Egg 2", 1));
    let deck_before = s.deck.len();

    trigger_gain_relic(&mut s, "BGEnchiridion");
    let Screen::CardReward { cards, skippable } = s.current_screen() else {
        panic!("expected CardReward, got {:?}", s.current_screen());
    };
    assert!(!skippable, "BGEnchiridion grid selection is non-skippable");
    assert_eq!(cards.len(), 5);
    let unique: HashSet<&str> = cards.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(unique.len(), 5, "5 distinct Rare cards");
    assert!(
        !s.available_actions().iter().any(|a| matches!(a, Action::SkipCardReward)),
        "SkipCardReward must not be offered for BGEnchiridion"
    );

    // Take an Attack rare if present (upgraded by Molten Egg), else first card.
    let take = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeCard { card, .. } if card.upgraded))
        .unwrap_or_else(|| s.available_actions().into_iter().next().unwrap());
    let took_upgraded = matches!(&take, Action::TakeCard { card, .. } if card.upgraded);
    s.apply(&take);

    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), deck_before + 1);
    if took_upgraded {
        assert!(s.deck.last().unwrap().upgraded);
        assert_eq!(s.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, -2);
    }
}

#[test]
fn orrery_opens_four_card_packs_over_boss_relic_screen() {
    // BGOrrery.java (onEquip): 3 explicit packs + 1 default setupItemReward pack in TreasureRoomBoss = 4 packs.
    let mut s = GameState::new_ironclad_game(50);
    let boss_card = make_card("BGBludgeon", 3, "ATTACK");
    s.push_screen(Screen::BossRelic {
        relics: vec![make_relic("BGOrrery", -1)],
        cards: vec![boss_card.clone()],
    });
    let deck_before = s.deck.len();

    s.apply(&Action::PickBossRelic { choice_index: 0 });
    let Screen::CombatRewards { rewards, .. } = s.current_screen() else {
        panic!("expected CombatRewards for Orrery, got {:?}", s.current_screen());
    };
    assert_eq!(rewards.len(), 4, "BGOrrery grants 4 card packs in TreasureRoomBoss");
    assert!(rewards.iter().all(|r| r.reward_type == "CARD" && r.cards.len() == 3));

    // Take 1 card from pack 0, 1 card from pack 1, then Proceed to skip pack 2 -> returns to BossRelic!
    let c0 = rewards[0].cards[0].clone();
    s.apply(&Action::TakeRewardCard { card: c0, reward_index: 0, card_index: 0 });
    let c1 = match s.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards[0].cards[0].clone(),
        _ => panic!(),
    };
    s.apply(&Action::TakeRewardCard { card: c1, reward_index: 0, card_index: 0 });
    s.apply(&Action::Proceed);

    assert_eq!(s.deck.len(), deck_before + 2);
    assert!(
        matches!(s.current_screen(), Screen::BossRelic { relics, cards } if relics.is_empty() && cards.len() == 1),
        "Should return to BossRelic to pick remaining boss rare card"
    );
}

#[test]
fn calling_bell_grants_three_relics_then_curse_on_close_blocked_by_omamori_even_as_last_relic() {
    // BGCallingBell.java (onEquip, update): 3 relics in CombatRewards; Curse granted on close.
    let mut s = new_game_at_map(60);
    trigger_gain_relic(&mut s, "BGCalling Bell");
    let Screen::CombatRewards { rewards, curse_on_close, .. } = s.current_screen() else {
        panic!("expected CombatRewards, got {:?}", s.current_screen());
    };
    assert_eq!(rewards.len(), 3);
    assert!(rewards.iter().all(|r| r.reward_type == "RELIC"));
    assert!(curse_on_close);

    // Skipping all 3 relics via Proceed STILL grants the Curse!
    let deck_before = s.deck.len();
    s.apply(&Action::Proceed);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), deck_before + 1);
    assert_eq!(s.deck.last().unwrap().card_type, "CURSE");

    // If BGOmamori is the LAST relic claimed from Calling Bell, BGOmamori equips BEFORE
    // GainRandomCurse runs and blocks the Curse!
    let mut s2 = new_game_at_map(61);
    let deck_before2 = s2.deck.len();
    s2.push_screen(Screen::CombatRewards {
        rewards: vec![
            Reward::relic(make_relic("BGAnchor", -1)),
            Reward::relic(make_relic("BGOmamori", -1)),
        ],
        from_elite: false,
        curse_on_close: true,
    });
    s2.apply(&Action::TakeReward { choice_index: 0 }); // BGAnchor
    s2.apply(&Action::TakeReward { choice_index: 0 }); // BGOmamori (last reward -> closes screen)
    assert!(matches!(s2.current_screen(), Screen::Map { .. }));
    assert!(s2.has_relic("BGOmamori"));
    assert_eq!(s2.deck.len(), deck_before2, "BGOmamori taken last from Calling Bell must block the Curse");
}

#[test]
fn tiny_house_offers_card_potion_three_gold_and_upgrade_reward() {
    // BGTinyHouse.java (onEquip) & TinyHouseUpgrade1Card.java (claimReward).
    let mut s = new_game_at_map(70);
    let gold_before = s.gold;
    let deck_before = s.deck.len();

    trigger_gain_relic(&mut s, "BGTiny House");
    let Screen::CombatRewards { rewards, .. } = s.current_screen() else {
        panic!("expected CombatRewards, got {:?}", s.current_screen());
    };
    assert_eq!(rewards.len(), 4);
    assert_eq!(rewards[0].reward_type, "CARD");
    assert_eq!(rewards[1].reward_type, "POTION");
    assert_eq!(rewards[2].reward_type, "GOLD");
    assert_eq!(rewards[2].gold, Some(3));
    assert_eq!(rewards[3].reward_type, "UPGRADE_CARD");

    // Take gold (index 2), potion (index 1), card (index 0), then upgrade (now index 0).
    s.apply(&Action::TakeReward { choice_index: 2 });
    assert_eq!(s.gold, gold_before + 3);
    s.apply(&Action::TakeReward { choice_index: 1 });
    assert!(s.potions.iter().any(|p| p.is_some()));
    let card0 = match s.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards[0].cards[0].clone(),
        _ => panic!(),
    };
    s.apply(&Action::TakeRewardCard { card: card0, reward_index: 0, card_index: 0 });
    assert_eq!(s.deck.len(), deck_before + 1);

    // Claim UPGRADE_CARD -> opens Grid("upgrade").
    s.apply(&Action::TakeReward { choice_index: 0 });
    assert!(matches!(s.current_screen(), Screen::Grid { purpose, remaining: 1, .. } if purpose == "upgrade"));
    let pick = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGBash"))
        .unwrap();
    s.apply(&pick);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert!(s.deck.iter().any(|c| c.id == "BGBash" && c.upgraded));
}

#[test]
fn war_paint_and_whetstone_upgrade_starter_plus_choice_and_gate_on_screen_and_targets() {
    // BGWarPaint.java (onRightClick) & BGWhetstone.java (onRightClick).
    let mut s = new_game_at_map(80);
    s.relics.push(make_relic("BGWar Paint", -1));
    s.relics.push(make_relic("BGWhetstone", -1));
    s.deck.push(make_card("BGShrug It Off", 1, "SKILL"));

    // Usable on Map.
    let wp = use_relic_action(&s, "BGWar Paint").expect("War Paint usable on Map");
    s.apply(&wp);
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWar Paint").unwrap().counter, -2);
    // 1 starter Defend auto-upgraded, plus Grid for remaining un-upgraded Skills (3 Defends + Shrug It Off).
    assert_eq!(s.deck.iter().filter(|c| c.id == "BGDefend_R" && c.upgraded).count(), 1);
    assert!(matches!(s.current_screen(), Screen::Grid { purpose, .. } if purpose == "upgrade"));
    // Whetstone NOT offered while Grid is open (BGWhetstone.blockingScreens / isScreenUp).
    assert!(use_relic_action(&s, "BGWhetstone").is_none());

    let pick_shrug = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGShrug It Off"))
        .unwrap();
    s.apply(&pick_shrug);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert!(s.deck.iter().any(|c| c.id == "BGShrug It Off" && c.upgraded));
    // War Paint is now permanently used up (-2).
    assert!(use_relic_action(&s, "BGWar Paint").is_none());

    // Now test Whetstone with only 1 Strike + 1 Bash -> auto-upgrades BOTH with no Grid!
    s.deck = vec![make_card("BGStrike_R", 1, "ATTACK"), make_card("BGBash", 2, "ATTACK")];
    let wh = use_relic_action(&s, "BGWhetstone").expect("Whetstone usable on Map");
    s.apply(&wh);
    assert_eq!(s.relics.iter().find(|r| r.id == "BGWhetstone").unwrap().counter, -2);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert!(s.deck.iter().all(|c| c.upgraded), "Auto-upgraded Strike + sole remaining Attack (Bash)");

    // No-op gate: War Paint / Whetstone not offered when all Skills / Attacks are already upgraded.
    let mut no_targets = new_game_at_map(81);
    for c in &mut no_targets.deck {
        c.upgraded = true;
    }
    no_targets.relics.push(make_relic("BGWar Paint", -1));
    no_targets.relics.push(make_relic("BGWhetstone", -1));
    assert!(use_relic_action(&no_targets, "BGWar Paint").is_none());
    assert!(use_relic_action(&no_targets, "BGWhetstone").is_none());
}

#[test]
fn batch5_review_mod_fidelity_deck_advancement_transform_removal_cycling_and_grid_dedup() {
    use sts_simulator::pool::Pool;

    // 1. Tiny House & Calling Bell advance card_deck by the 3-card default pack discarded by
    //    combatRewardScreen.open() -> rewards.clear().
    let deck6 = vec![
        "BGAnger".into(), "BGCleave".into(), "BGClothesline".into(),
        "BGPommel Strike".into(), "BGShrug It Off".into(), "BGTwin Strike".into(),
    ];
    let mut th = GameState::new_ironclad_game(90);
    th.reward_pools.as_mut().unwrap().card_deck = Pool::ordered(deck6.clone());
    trigger_gain_relic(&mut th, "BGTiny House");
    if let Screen::CombatRewards { rewards, .. } = th.current_screen() {
        let offered: Vec<&str> = rewards[0].cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(offered, vec!["BGPommel Strike", "BGShrug It Off", "BGTwin Strike"],
            "Tiny House card reward must be cards 4-6 after open()'s discarded default pack");
    } else {
        panic!("expected CombatRewards");
    }

    let mut cb = GameState::new_ironclad_game(91);
    cb.reward_pools.as_mut().unwrap().card_deck = Pool::ordered(deck6);
    trigger_gain_relic(&mut cb, "BGCalling Bell");
    let next_card = cb.reward_pools.as_mut().unwrap().draw_card_reward(1).pop().unwrap();
    assert_eq!(next_card.id, "BGPommel Strike", "Calling Bell must advance card_deck by 3");

    // 2. Obtained relics & offered boss relics cycle without being removed from relic_deck/boss_relic_deck.
    let mut cyc = GameState::new_ironclad_game(92);
    let relic_len = cyc.reward_pools.as_ref().unwrap().relic_deck.len();
    let boss_len = cyc.reward_pools.as_ref().unwrap().boss_relic_deck.len();
    cyc.push_screen(Screen::BossRelic {
        relics: vec![make_relic("BGSozu", -1), make_relic("BGEctoplasm", -1)],
        cards: vec![],
    });
    cyc.apply(&Action::PickBossRelic { choice_index: 0 });
    assert_eq!(cyc.reward_pools.as_ref().unwrap().relic_deck.len(), relic_len);
    assert_eq!(cyc.reward_pools.as_ref().unwrap().boss_relic_deck.len(), boss_len);

    // 3. TransformDeckCard removes the produced card from the reward deck (AbstractBGDungeon.getTransformedCardPatch).
    let mut tr = GameState::new_ironclad_game(93);
    let pools = tr.reward_pools.as_ref().unwrap();
    let total_before = pools.card_deck.len() + pools.rare_deck.len();
    tr.deck = vec![
        make_card("BGStrike_R", 1, "ATTACK"),
        make_card("BGDefend_R", 1, "SKILL"),
        make_card("BGBash", 2, "ATTACK"),
    ];
    trigger_gain_relic(&mut tr, "BGPandora's Box"); // auto-transforms all 3
    let pools_after = tr.reward_pools.as_ref().unwrap();
    let total_after = pools_after.card_deck.len() + pools_after.rare_deck.len();
    assert_eq!(total_after, total_before - 3, "Each transformed output must be removed from reward deck");

    // 4. Enchiridion does not dedupe by ID (always draws 5 objects even if rare_deck has < 5).
    let mut ench = GameState::new_ironclad_game(94);
    ench.reward_pools.as_mut().unwrap().rare_deck = Pool::ordered(vec![
        "BGBludgeon".into(), "BGFeed".into(), "BGOffer".into(),
    ]);
    trigger_gain_relic(&mut ench, "BGEnchiridion");
    if let Screen::CardReward { cards, .. } = ench.current_screen() {
        assert_eq!(cards.len(), 5, "Enchiridion always shows 5 cards without ID deduplication");
    } else {
        panic!("expected CardReward");
    }

    // 5. Multi-pick Grid canonicalization on non-contiguous duplicate deck [Defend, Strike, Defend, Bash]:
    //    every distinct 2-card multiset is reached by EXACTLY 1 path (0 duplicates, 0 missed).
    let mut g = GameState::new_ironclad_game(95);
    g.deck = vec![
        make_card("BGDefend_R", 1, "SKILL"),
        make_card("BGStrike_R", 1, "ATTACK"),
        make_card("BGDefend_R", 1, "SKILL"),
        make_card("BGBash", 2, "ATTACK"),
    ];
    trigger_gain_relic(&mut g, "BGEmpty Cage");
    let mut paths: Vec<Vec<String>> = Vec::new();
    for a1 in g.available_actions() {
        let mut s1 = g.clone();
        s1.apply(&a1);
        for a2 in s1.available_actions() {
            let mut s2 = s1.clone();
            s2.apply(&a2);
            let mut rem: Vec<String> = s2.deck.iter().map(|c| c.id.clone()).collect();
            rem.sort();
            paths.push(rem);
        }
    }
    // 4 cards with 1 pair {D, D, S, B} has 5 distinct 2-card remaining multisets:
    // {D, D}, {D, S}, {D, B}, {S, B} -> wait: removing 2 from {B, D, D, S}:
    // remove {B,D}->{D,S}; {B,S}->{D,D}; {D,D}->{B,S}; {D,S}->{B,D} => 4 distinct multisets!
    let unique: HashSet<Vec<String>> = paths.iter().cloned().collect();
    assert_eq!(paths.len(), 4, "No duplicate paths: got {:?}", paths);
    assert_eq!(unique.len(), 4, "All 4 distinct multisets reachable");
}
