//! Batch 2 tests: 6 energy boss relics (Coffee Dripper, Fusion Hammer, Cursed Key,
//! Ectoplasm, Mark of Pain, Sozu) + 2 damage modifiers (Strike Dummy, Wrist Blade).

use sts_simulator::effects::Effect;
use sts_simulator::{
    Action, Card, GameState, HandCard, Monster, MonsterState, Potion, Relic, Reward, Screen,
    ShopPotion,
};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn make_relic(id: &str) -> Relic {
    Relic { id: id.into(), name: id.into(), counter: -1, clickable: false, pulsing: false }
}

fn make_monster(id: &str, hp: u16) -> Monster {
    Monster {
        id: id.into(),
        name: id.into(),
        hp,
        max_hp: hp,
        block: 0,
        intent: "BUFF".into(),
        damage: None,
        hits: 1,
        powers: vec![],
        state: MonsterState::Alive,
        move_index: 0,
        pattern: Default::default(),
        lethal_response_used: false,
        cannot_lose: false,
        x: None,
    }
}

fn run_effects(state: &mut GameState, effects: Vec<Effect>) {
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("run".into(), effects)],
        target_index: None,
    });
    state.apply(&Action::PickChoice { choice_index: 0, label: "run".into() });
}

fn make_combat_state(deck: Vec<Card>, relics: Vec<Relic>, monsters: Vec<Monster>) -> GameState {
    let mut state = GameState::new_ironclad_game(42);
    state.deck = deck;
    state.relics = relics;
    let mut combat = Screen::new_combat("TestEncounter", 123);
    if let Screen::Combat { monsters: ref mut ms, .. } = combat {
        *ms = monsters;
    }
    state.set_screen(combat);
    state
}

fn play_card(state: &mut GameState, card: Card, hand_index: u8, target_index: Option<u8>) {
    state.apply(&Action::PlayCard {
        card,
        hand_index,
        target_index,
        target_name: None,
    });
}

#[test]
fn all_six_energy_boss_relics_increase_base_energy_capped_at_six() {
    let energy_relics = [
        "BGCoffee Dripper",
        "BGFusion Hammer",
        "BGCursed Key",
        "BGEctoplasm",
        "BGMarkOfPain",
        "BGSozu",
    ];
    for id in energy_relics {
        let mut s = make_combat_state(
            vec![make_card("BGStrike_R", 1, "ATTACK"); 5],
            vec![make_relic(id)],
            vec![make_monster("BGCultist", 20)],
        );
        s.start_combat();
        assert!(
            matches!(s.current_screen(), Screen::Combat { player_energy: 4, .. }),
            "{id} must grant 4 base energy on Turn 1"
        );
        s.apply(&Action::EndTurn);
        assert!(
            matches!(s.current_screen(), Screen::Combat { player_energy: 4, .. }),
            "{id} must refill 4 base energy on Turn 2"
        );
    }

    // Reachable 6-energy cap setup: 1 energy boss relic (4 base) + Ice Cream carry-over.
    let mut reachable_cap = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 5],
        vec![make_relic("BGCoffee Dripper"), make_relic("BGIce Cream")],
        vec![make_monster("BGCultist", 20)],
    );
    reachable_cap.start_combat();
    assert!(matches!(reachable_cap.current_screen(), Screen::Combat { player_energy: 4, .. }));
    reachable_cap.apply(&Action::EndTurn); // 4 leftover + 4 base = 8 -> capped at 6
    assert!(matches!(reachable_cap.current_screen(), Screen::Combat { player_energy: 6, .. }));
}

#[test]
fn coffee_dripper_and_fusion_hammer_restrict_campfire_and_combo_proceeds() {
    // Coffee Dripper disables Rest (only Smith available).
    let mut s1 = GameState::new_ironclad_game(1);
    s1.relics.push(make_relic("BGCoffee Dripper"));
    s1.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    let acts1 = s1.available_actions();
    assert!(!acts1.iter().any(|a| matches!(a, Action::Rest { .. })));
    assert!(acts1.iter().any(|a| matches!(a, Action::Smith { .. })));

    // Fusion Hammer disables Smith (only Rest available).
    let mut s2 = GameState::new_ironclad_game(2);
    s2.relics.push(make_relic("BGFusion Hammer"));
    s2.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    let acts2 = s2.available_actions();
    assert!(acts2.iter().any(|a| matches!(a, Action::Rest { .. })));
    assert!(!acts2.iter().any(|a| matches!(a, Action::Smith { .. })));

    // Both Coffee Dripper + Fusion Hammer: Proceed is exposed so Rest doesn't deadlock!
    let mut s3 = GameState::new_ironclad_game(3);
    s3.screen.truncate(1);
    s3.relics.push(make_relic("BGCoffee Dripper"));
    s3.relics.push(make_relic("BGFusion Hammer"));
    s3.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    let acts3 = s3.available_actions();
    assert_eq!(acts3, vec![Action::Proceed]);
    s3.apply(&Action::Proceed);
    assert!(matches!(s3.current_screen(), Screen::Map { .. }));

    // CampfireUI.initializeButtons: SmithOption is disabled when nothing in deck is upgradable.
    // Without relics -> only Rest; with Coffee Dripper -> Proceed (no dead-end empty Grid!).
    let mut s4 = GameState::new_ironclad_game(4);
    s4.screen.truncate(1);
    for c in &mut s4.deck {
        c.upgraded = true;
    }
    s4.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    let acts4 = s4.available_actions();
    assert!(acts4.iter().any(|a| matches!(a, Action::Rest { .. })));
    assert!(!acts4.iter().any(|a| matches!(a, Action::Smith { .. })));

    s4.relics.push(make_relic("BGCoffee Dripper"));
    assert_eq!(s4.available_actions(), vec![Action::Proceed]);
    s4.apply(&Action::Proceed);
    assert!(matches!(s4.current_screen(), Screen::Map { .. }));
}

#[test]
fn cursed_key_adds_two_curses_and_removes_them_from_curse_deck_even_with_omamori() {
    // BGCursedKey.onEquip: adds 2 random curses immediately and removes them from curse_deck.
    let mut s = GameState::new_ironclad_game(10);
    let deck_before = s.deck.len();
    let pool_before = s.reward_pools.as_ref().unwrap().curse_deck.len();
    run_effects(&mut s, vec![Effect::GainRelic("BGCursed Key".into())]);
    assert_eq!(s.deck.len(), deck_before + 2);
    assert!(s.deck[deck_before..].iter().all(|c| c.card_type == "CURSE"));
    assert_eq!(
        s.reward_pools.as_ref().unwrap().curse_deck.len(),
        pool_before - 2,
        "BGCursedKey.onEquip removes drawn curses from curse_deck"
    );

    // With BGOmamori, both curses are blocked from the player's deck, yet STILL removed from curse_deck!
    let mut s2 = GameState::new_ironclad_game(11);
    s2.relics.push(make_relic("BGOmamori"));
    let deck_before2 = s2.deck.len();
    let pool_before2 = s2.reward_pools.as_ref().unwrap().curse_deck.len();
    run_effects(&mut s2, vec![Effect::GainRelic("BGCursed Key".into())]);
    assert_eq!(s2.deck.len(), deck_before2, "Omamori must block both Cursed Key curses");
    assert_eq!(
        s2.reward_pools.as_ref().unwrap().curse_deck.len(),
        pool_before2 - 2,
        "Drawn curses must still leave curse_deck when Omamori blocks obtain"
    );
}

#[test]
fn ectoplasm_blocks_all_gold_and_can_still_spawn_in_act_two_like_mod() {
    // BGEctoplasm.EctoplasmGainGoldPatch: blocks GainGold from rewards, Old Coin, Ssserpent Head, etc.
    let mut s = GameState::new_ironclad_game(20);
    s.relics.push(make_relic("BGEctoplasm"));
    s.gold = 4;
    run_effects(&mut s, vec![Effect::GainGold(5), Effect::GainRelic("BGOld Coin".into())]);
    assert_eq!(s.gold, 4, "Ectoplasm must block all gold gains");

    s.push_screen(Screen::CombatRewards { rewards: vec![Reward::gold(3)], from_elite: false, curse_on_close: false });
    s.apply(&Action::TakeReward { choice_index: 0 });
    assert_eq!(s.gold, 4, "Ectoplasm must block gold rewards");

    // AbstractBGRelic.AbstractDungeonReturnRelicPatch1 returns drawFromBossRelicDeck() directly
    // without calling BGEctoplasm.canSpawn(), so BGEctoplasm CAN spawn in Act 2+ boss rewards.
    let mut saw_ectoplasm_in_act2 = false;
    for seed in 0..40u64 {
        let mut s2 = GameState::new_ironclad_game(seed);
        s2.act = 2;
        let mut boss = Screen::new_combat("BoardGame:TheGuardian", 7);
        if let Screen::Combat { monsters, .. } = &mut boss {
            monsters.push(make_monster("BGTheGuardian", 1));
        }
        s2.push_screen(boss);
        s2.start_combat();
        if let Screen::Combat { hand, player_energy, .. } = s2.current_screen_mut() {
            hand.clear();
            hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None });
            *player_energy = 3;
        }
        play_card(&mut s2, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
        if matches!(s2.current_screen(), Screen::CombatRewards { .. }) {
            s2.apply(&Action::Proceed);
        }
        if let Screen::BossRelic { relics, .. } = s2.current_screen() {
            if relics.iter().any(|r| r.id == "BGEctoplasm") {
                saw_ectoplasm_in_act2 = true;
                break;
            }
        }
    }
    assert!(saw_ectoplasm_in_act2, "BGEctoplasm must remain drawable in Act 2+ per AbstractDungeonReturnRelicPatch1");
}

#[test]
fn mark_of_pain_sets_max_hp_to_six_and_clamps_current_hp() {
    // BGMarkOfPain.onEquip: max_hp = 6, clamps hp <= 6.
    let mut s = GameState::new_ironclad_game(30);
    s.max_hp = 8;
    s.hp = 8;
    run_effects(&mut s, vec![Effect::GainRelic("BGMarkOfPain".into())]);
    assert_eq!(s.max_hp, 6);
    assert_eq!(s.hp, 6);

    // If hp was already <= 6, hp stays unchanged while max_hp drops to 6.
    let mut s2 = GameState::new_ironclad_game(31);
    s2.max_hp = 8;
    s2.hp = 4;
    run_effects(&mut s2, vec![Effect::GainRelic("BGMarkOfPain".into())]);
    assert_eq!(s2.max_hp, 6);
    assert_eq!(s2.hp, 4);
}

#[test]
fn sozu_blocks_potions_from_rewards_shop_events_and_entropic_brew() {
    // BGSozu: blocks GainPotion everywhere; RewardItemPatch discards claimed potion rewards;
    // StorePotionPatch disables buying potions in Shop.
    let mut s = GameState::new_ironclad_game(40);
    s.screen.truncate(1);
    s.relics.push(make_relic("BGSozu"));
    s.potions = vec![None, None];
    s.gold = 20;

    // 1. Direct GainRandomPotion & FillPotionSlots (Entropic Brew) give nothing.
    run_effects(&mut s, vec![Effect::GainRandomPotion, Effect::FillPotionSlots]);
    assert!(s.potions.iter().all(|p| p.is_none()));

    // 2. Claiming a potion reward consumes the reward without granting a potion.
    s.push_screen(Screen::CombatRewards {
        rewards: vec![Reward::potion(Potion { id: "BoardGame:BGBlock Potion".into(), name: "Block Potion".into() })],
        from_elite: false,
        curse_on_close: false,
    });
    s.apply(&Action::TakeReward { choice_index: 0 });
    assert!(s.potions.iter().all(|p| p.is_none()));
    assert!(matches!(s.current_screen(), Screen::Map { .. }), "Reward consumed on claim per BGSozu.RewardItemPatch");

    // 3. Shop does not offer BuyPotion when Sozu is owned, and gold is not spent.
    s.push_screen(Screen::Shop {
        cards: vec![],
        relics: vec![],
        potions: vec![ShopPotion { id: "BoardGame:BGBlock Potion".into(), name: "Block Potion".into(), price: Some(2) }],
        purge_cost: None,
    });
    assert!(
        !s.available_actions().iter().any(|a| matches!(a, Action::BuyPotion { .. })),
        "Shop must not offer BuyPotion when BGSozu is owned"
    );
    s.apply(&Action::BuyPotion { potion: "BoardGame:BGBlock Potion".into(), price: 2, choice_index: 0 });
    assert_eq!(s.gold, 20);
    assert!(s.potions.iter().all(|p| p.is_none()));
}

#[test]
fn strike_dummy_buffs_only_starter_strikes_not_other_strike_cards() {
    // BGStrikeDummy.atDamageModify: STARTER_STRIKE only (+1 before Vulnerable/Weak).
    let mut s = make_combat_state(
        vec![
            make_card("BGStrike_R", 1, "ATTACK"),
            make_card("BGPommel Strike", 1, "ATTACK"),
            make_card("BGTwin Strike", 1, "ATTACK"),
        ],
        vec![make_relic("BGStrikeDummy")],
        vec![make_monster("BGCultist", 20)],
    );
    s.start_combat();
    if let Screen::Combat { hand, player_energy, .. } = s.current_screen_mut() {
        hand.clear();
        hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None });
        hand.push(HandCard { card: make_card("BGPommel Strike", 1, "ATTACK"), cost_override: None });
        hand.push(HandCard { card: make_card("BGTwin Strike", 1, "ATTACK"), cost_override: None });
        *player_energy = 6;
    }

    // Starter Strike: 1 + 1 = 2 dmg (20 -> 18)
    play_card(&mut s, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 18, "Starter Strike deals 1 + 1 = 2 with Strike Dummy");

    // Pommel Strike: NOT a starter strike -> base 2 dmg (18 -> 16)
    play_card(&mut s, make_card("BGPommel Strike", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 16, "Pommel Strike must NOT get Strike Dummy bonus");

    // Twin Strike: NOT a starter strike -> 1 + 1 = 2 dmg (16 -> 14)
    play_card(&mut s, make_card("BGTwin Strike", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 14, "Twin Strike must NOT get Strike Dummy bonus");

    // Verify Strike Dummy applies BEFORE Strength / Vulnerable / Weak:
    // 1. With Strength 2 + Vulnerable (no Weak): (1 + 1 Dummy + 2 Str) * 2 = 8 dmg (14 -> 6)!
    if let Screen::Combat { hand, player_powers, monsters, player_energy, .. } = s.current_screen_mut() {
        hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None });
        player_powers.push(sts_simulator::Power { id: "Strength".into(), amount: 2 });
        monsters[0].powers.push(sts_simulator::Power { id: "BGVulnerable".into(), amount: 1 });
        *player_energy = 3;
    }
    play_card(&mut s, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 6, "(1 + 1 Dummy + 2 Str) * 2 Vuln = 8 dmg (14 -> 6)");

    // 2. With Strength 2 + Weak (no Vuln): (1 + 1 Dummy + 2 Str) - 1 Weak = 3 dmg (6 -> 3)!
    if let Screen::Combat { hand, player_powers, player_energy, .. } = s.current_screen_mut() {
        hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None });
        player_powers.push(sts_simulator::Power { id: "BGWeakened".into(), amount: 1 });
        *player_energy = 3;
    }
    play_card(&mut s, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 3, "(1 + 1 Dummy + 2 Str) - 1 Weak = 3 dmg (6 -> 3)");
}

#[test]
fn wrist_blade_buffs_zero_cost_attacks_body_slam_plus_shivs_and_excludes_x_cost() {
    // BGWristBlade.atDamageModify: +1 per hit on 0-cost Attacks (costForTurn == 0 or
    // freeToPlayOnce && cost != -1), including Shivs, Body Slam+, Liquid Memories 0-cost,
    // and stacking with BGStrikeDummy; excludes X-cost (BGWhirlwind).
    let mut s = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 5],
        vec![make_relic("BGWristBlade"), make_relic("BGStrikeDummy")],
        vec![make_monster("BGCultist", 30)],
    );
    s.potions = vec![Some(Potion { id: "BoardGame:BGCunningPotion".into(), name: "Cunning Potion".into() }), None];
    s.start_combat();

    let mut body_slam_plus = make_card("BGBody Slam", 0, "ATTACK");
    body_slam_plus.upgraded = true;
    let mut whirlwind_plus = make_card("BGWhirlwind", -1, "ATTACK");
    whirlwind_plus.upgraded = true;

    if let Screen::Combat { hand, player_energy, player_block, .. } = s.current_screen_mut() {
        hand.clear();
        // 0: BGAnger (0-cost, base 1 -> +1 Wrist Blade = 2)
        hand.push(HandCard { card: make_card("BGAnger", 0, "ATTACK"), cost_override: None });
        // 1: BGStrike_R with cost_override 0 (Liquid Memories): 1 + 1 (Strike Dummy) + 1 (Wrist Blade) = 3!
        hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: Some(0) });
        // 2: BGBody Slam+ (0-cost, DamageBasedOn CurrentBlock=4 -> 4 + 1 = 5!)
        hand.push(HandCard { card: body_slam_plus.clone(), cost_override: None });
        // 3: BGWhirlwind+ (X-cost: spending 0 deals 1 hit of 1 dmg -> NO Wrist Blade bonus!)
        hand.push(HandCard { card: whirlwind_plus.clone(), cost_override: None });
        *player_block = 4;
        *player_energy = 6;
    }

    // 1. Anger: 30 -> 28 (2 dmg)
    play_card(&mut s, make_card("BGAnger", 0, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 28, "Anger (0-cost) gets +1 from Wrist Blade");

    // 2. 0-cost Strike: 28 -> 25 (3 dmg = 1 base + 1 Strike Dummy + 1 Wrist Blade)
    play_card(&mut s, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 25, "0-cost Starter Strike stacks Strike Dummy + Wrist Blade (+2)");

    // 3. Body Slam+ (0-cost, 4 block): 25 -> 20 (5 dmg)
    play_card(&mut s, body_slam_plus, 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 20, "0-cost Body Slam+ gets +1 from Wrist Blade");

    // 4. Whirlwind+ (X-cost, spend 0 -> 1 hit of 1 dmg, NO Wrist Blade bonus): 20 -> 19
    play_card(&mut s, whirlwind_plus, 0, None);
    assert!(matches!(s.current_screen(), Screen::XCostSelect { .. }));
    s.apply(&Action::PickChoice { choice_index: 0, label: "Spend 0".into() });
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 19, "X-cost Whirlwind+ played for 0 must NOT get Wrist Blade bonus");

    // 5. Cunning Potion (3 Shivs): each Shiv deals 1 + 1 (Wrist Blade) = 2 dmg -> 19 - 6 = 13!
    s.apply(&Action::UsePotion { slot: 0, label: "Cunning Potion".into() });
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 13, "Each Shiv gets +1 from Wrist Blade (3 x 2 = 6 dmg)");
}

#[test]
fn wrist_blade_does_not_apply_to_havoc_or_distilled_chaos_nonzero_cost_and_applies_to_nested_effects() {
    // 1. Havoc (PlayLastDrawnFromHand) & Distilled Chaos (PickAutoPlay) do NOT set freeToPlayOnce:
    //    a 1-cost BGStrike_R gets NO Wrist Blade bonus (1 dmg), while 0-cost BGAnger gets +1 (2 dmg).
    let mut s = make_combat_state(
        vec![make_card("BGHavoc", 1, "SKILL")],
        vec![make_relic("BGWristBlade")],
        vec![make_monster("BGCultist", 30)],
    );
    s.start_combat();
    if let Screen::Combat { draw_pile, hand, player_energy, .. } = s.current_screen_mut() {
        hand.clear();
        hand.push(HandCard { card: make_card("BGHavoc", 1, "SKILL"), cost_override: None });
        draw_pile.clear();
        draw_pile.push(make_card("BGStrike_R", 1, "ATTACK"));
        *player_energy = 6;
    }
    play_card(&mut s, make_card("BGHavoc", 1, "SKILL"), 0, None);
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 29, "Havoc playing 1-cost Strike must NOT get Wrist Blade bonus (1 dmg)");

    // Distilled Chaos playing 1-cost Strike -> 1 dmg; playing 0-cost Anger -> 2 dmg.
    s.push_screen(Screen::AutoPlaySelect {
        cards: vec![make_card("BGStrike_R", 1, "ATTACK"), make_card("BGAnger", 0, "ATTACK")],
    });
    s.apply(&Action::PickAutoPlay { card: make_card("BGStrike_R", 1, "ATTACK"), choice_index: 0 });
    s.apply(&Action::PickAutoPlay { card: make_card("BGAnger", 0, "ATTACK"), choice_index: 0 });
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 26, "Distilled Chaos: 1-cost Strike (1 dmg) + 0-cost Anger (2 dmg) = 3 dmg");

    // 2. Nested ChooseOne (BGIron Wave+ at cost_override 0): +1 Wrist Blade on Damage inside ChooseOne!
    let mut iron_wave_plus = make_card("BGIron Wave", 1, "ATTACK");
    iron_wave_plus.upgraded = true;
    if let Screen::Combat { hand, player_energy, .. } = s.current_screen_mut() {
        hand.clear();
        hand.push(HandCard { card: iron_wave_plus.clone(), cost_override: Some(0) });
        *player_energy = 3;
    }
    play_card(&mut s, iron_wave_plus, 0, Some(0));
    assert!(matches!(s.current_screen(), Screen::ChoiceSelect { .. }));
    // Option 0 of Iron Wave+ is 2 Damage + 1 Block -> with Wrist Blade = 3 Damage + 1 Block!
    let pick0 = s.available_actions()[0].clone();
    s.apply(&pick0);
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 23, "0-cost Iron Wave+ ChooseOne must get +1 Wrist Blade (26 -> 23)");

    // 3. Nested ForEachInHand (BGFiend Fire at cost_override 0 with 2 cards in hand):
    //    base 1 per card + 1 Wrist Blade = 2 dmg x 2 cards = 4 dmg (23 -> 19)!
    if let Screen::Combat { hand, player_energy, .. } = s.current_screen_mut() {
        hand.clear();
        hand.push(HandCard { card: make_card("BGFiend Fire", 2, "ATTACK"), cost_override: Some(0) });
        hand.push(HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None });
        hand.push(HandCard { card: make_card("BGDefend_R", 1, "SKILL"), cost_override: None });
        *player_energy = 3;
    }
    play_card(&mut s, make_card("BGFiend Fire", 2, "ATTACK"), 0, Some(0));
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 19, "0-cost Fiend Fire ForEachInHand must get +1 Wrist Blade per hit (2 x 2 = 4 dmg)");
}
