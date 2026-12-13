//! Tests for Board Game Neow Blessings (`BGNeowEvent.java` & `BGNeowReward.java`).

use sts_simulator::pool::Pool;
use sts_simulator::pools::IRONCLAD_RARES;
use sts_simulator::{Action, EventOption, GameState, Screen};

fn neow_over_map(seed: u64, reward_type: &str, drawback: &str) -> GameState {
    let mut s = GameState::new_ironclad_game(seed);
    // Keep only Map, then push a controlled Neow screen on top.
    s.screen.truncate(1);
    s.push_screen(Screen::Neow {
        options: vec![EventOption {
            label: format!("{} {}", drawback, reward_type),
            disabled: false,
            reward_type: Some(reward_type.into()),
            drawback: Some(drawback.into()),
        }],
    });
    s
}

#[test]
fn new_ironclad_game_starts_with_starter_card_reward_then_neow_then_map() {
    // BGNeowEvent.java (constructor, case 2, blessing): guaranteed "Choose a Card" reward
    // followed by 3 Neow Blessing options from a randomly drawn card, then Act 1 Map.
    let mut s = GameState::new_ironclad_game(42);
    assert_eq!(s.screen.len(), 3);
    assert!(matches!(s.screen[0], Screen::Map { .. }));
    assert!(matches!(s.screen[1], Screen::Neow { ref options } if options.len() == 3));
    assert!(matches!(s.current_screen(), Screen::CardReward { cards, skippable: true } if cards.len() == 3));

    // Take a starter card -> pops to Screen::Neow.
    let deck_before = s.deck.len();
    let take = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeCard { .. }))
        .unwrap();
    s.apply(&take);
    assert_eq!(s.deck.len(), deck_before + 1);
    let Screen::Neow { options } = s.current_screen() else {
        panic!("expected Screen::Neow after starter card reward, got {:?}", s.current_screen());
    };
    assert_eq!(options.len(), 3);
    assert!(options.iter().all(|o| !o.disabled && o.reward_type.is_some() && o.drawback.is_some()));

    // Across many seeds, every drawn Neow option is from the non-colorless Board Game cards
    // and can be played through cleanly to Screen::Map.
    for seed in 0..40u64 {
        let mut g = GameState::new_ironclad_game(seed);
        g.apply(&Action::SkipCardReward);
        assert!(matches!(g.current_screen(), Screen::Neow { .. }), "seed {seed}");
        let pick_idx = (seed as usize) % 3;
        let act = g.available_actions()[pick_idx].clone();
        g.apply(&act);
        for _ in 0..10 {
            if matches!(g.current_screen(), Screen::Map { .. }) {
                break;
            }
            let a = g.available_actions().into_iter().next().expect("must have action");
            g.apply(&a);
        }
        assert!(matches!(g.current_screen(), Screen::Map { .. }), "seed {seed} did not reach Map: {:?}", g.current_screen());
    }
}

#[test]
fn neow_immediate_rewards_pop_to_map_and_remove_drawn_cards_from_pools() {
    // Immediate gold / random card / random rare / upgrade 2 random / relic rewards land on Map.
    let mut g = neow_over_map(10, "TEN_GOLD", "LOSE_HP");
    let hp_before = g.hp;
    let gold_before = g.gold;
    let act = g.available_actions()[0].clone();
    g.apply(&act);
    assert!(matches!(g.current_screen(), Screen::Map { .. }));
    assert_eq!(g.hp, hp_before - 2);
    assert_eq!(g.gold, gold_before + 10);

    // RANDOM_RARE_CARD removes the drawn card from rare_deck (BGNeowReward.java activate).
    let mut rr = neow_over_map(11, "RANDOM_RARE_CARD", "NONE");
    let rares_before = rr.reward_pools.as_ref().unwrap().rare_deck.len();
    let act = rr.available_actions()[0].clone();
    rr.apply(&act);
    assert!(matches!(rr.current_screen(), Screen::Map { .. }));
    assert_eq!(rr.reward_pools.as_ref().unwrap().rare_deck.len(), rares_before - 1);
    let added = rr.deck.last().unwrap();
    assert!(IRONCLAD_RARES.contains(&added.id.as_str()), "expected rare, got {}", added.id);

    // GET_TWO_RANDOM_CARDS removes both drawn cards from reward decks.
    let mut two = neow_over_map(12, "GET_TWO_RANDOM_CARDS", "NONE");
    let deck_before = two.deck.len();
    let total_pool_before = {
        let p = two.reward_pools.as_ref().unwrap();
        p.card_deck.len() + p.rare_deck.len()
    };
    let act = two.available_actions()[0].clone();
    two.apply(&act);
    assert!(matches!(two.current_screen(), Screen::Map { .. }));
    assert_eq!(two.deck.len(), deck_before + 2);
    let total_pool_after = {
        let p = two.reward_pools.as_ref().unwrap();
        p.card_deck.len() + p.rare_deck.len()
    };
    assert_eq!(total_pool_after, total_pool_before - 2);
}

#[test]
fn neow_choose_rare_card_draws_from_rare_deck_and_returns_to_map() {
    // BGNeowReward.java CHOOSE_RARE_CARD: forceRareRewards = true.
    let mut s = neow_over_map(20, "CHOOSE_RARE_CARD", "LOSE_GOLD");
    let gold_before = s.gold;
    let act = s.available_actions()[0].clone();
    s.apply(&act);
    assert_eq!(s.gold, gold_before - 3);

    let Screen::CardReward { cards, skippable } = s.current_screen() else {
        panic!("expected CardReward, got {:?}", s.current_screen());
    };
    assert!(skippable);
    assert_eq!(cards.len(), 3);
    for c in cards {
        assert!(IRONCLAD_RARES.contains(&c.id.as_str()), "CHOOSE_RARE_CARD offered non-rare: {}", c.id);
    }

    let take = s.available_actions()[0].clone();
    s.apply(&take);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
}

#[test]
fn neow_choose_two_cards_and_card_gold_combo_open_combat_rewards() {
    // BGNeowReward.java CHOOSE_TWO_CARDS: opens CombatRewards with 2 3-card packs, no extra deck advance.
    let mut s = neow_over_map(30, "CHOOSE_TWO_CARDS", "NONE");
    let act = s.available_actions()[0].clone();
    s.apply(&act);
    let Screen::CombatRewards { rewards, .. } = s.current_screen() else {
        panic!("expected CombatRewards, got {:?}", s.current_screen());
    };
    assert_eq!(rewards.len(), 2);
    assert!(rewards.iter().all(|r| r.reward_type == "CARD" && r.cards.len() == 3));

    // Take 1 from each pack -> returns to Map with +2 cards.
    let deck_before = s.deck.len();
    let take1 = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeRewardCard { reward_index: 0, .. }))
        .unwrap();
    s.apply(&take1);
    assert!(matches!(s.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1));
    let take2 = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeRewardCard { reward_index: 0, .. }))
        .unwrap();
    s.apply(&take2);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), deck_before + 2);

    // BGNeowReward.java CARD_GOLD_COMBO: +5 Gold immediately + CombatRewards with 1 card pack.
    let mut combo = neow_over_map(31, "CARD_GOLD_COMBO", "CURSE");
    let gold_before = combo.gold;
    let deck_before = combo.deck.len();
    let act = combo.available_actions()[0].clone();
    combo.apply(&act);
    assert_eq!(combo.gold, gold_before + 5);
    assert_eq!(combo.deck.len(), deck_before + 1, "CURSE added immediately on CW");
    assert_eq!(combo.deck.last().unwrap().card_type, "CURSE");
    assert!(matches!(combo.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1 && rewards[0].reward_type == "CARD"));
    combo.apply(&Action::Proceed);
    assert!(matches!(combo.current_screen(), Screen::Map { .. }));

    // BGNeowReward.java CHOOSE_TWO_COLORLESS_CARDS: 2 colorless 3-card packs in CombatRewards.
    let mut cl = neow_over_map(32, "CHOOSE_TWO_COLORLESS_CARDS", "NONE");
    let act = cl.available_actions()[0].clone();
    cl.apply(&act);
    let Screen::CombatRewards { rewards, .. } = cl.current_screen() else {
        panic!("expected CombatRewards, got {:?}", cl.current_screen());
    };
    assert_eq!(rewards.len(), 2);
    assert!(rewards.iter().all(|r| r.reward_type == "CARD" && r.cards.len() == 3));
}

#[test]
fn neow_three_potions_advances_card_deck_by_three_and_avoids_full_slot_self_loop() {
    // BGNeowReward.java THREE_POTIONS: combatRewardScreen.open() discards default 3-card pack,
    // advancing card_deck by 3; full potion slots omit unclaimable TakeReward(POTION) so there is
    // no infinite self-loop (player can still DiscardPotion or Proceed).
    let mut s = neow_over_map(40, "THREE_POTIONS", "NONE");
    s.potions = vec![None, None];
    s.reward_pools.as_mut().unwrap().card_deck = Pool::ordered(vec![
        "BGAnger".into(), "BGCleave".into(), "BGFlex".into(), "BGBody Slam".into(),
    ]);
    let act = s.available_actions()[0].clone();
    s.apply(&act);

    assert_eq!(
        s.reward_pools.as_mut().unwrap().card_deck.draw().as_deref(),
        Some("BGBody Slam"),
        "THREE_POTIONS must advance card_deck by 3 for the discarded default CARD reward"
    );
    assert!(matches!(s.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 3));

    // Claim 2 potions to fill both slots; 3rd potion must not offer a no-op TakeReward.
    s.apply(&Action::TakeReward { choice_index: 0 });
    s.apply(&Action::TakeReward { choice_index: 0 });
    assert!(s.potions.iter().all(|p| p.is_some()));
    let acts = s.available_actions();
    assert!(!acts.iter().any(|a| matches!(a, Action::TakeReward { .. })), "No no-op TakeReward when potion slots full");
    assert!(acts.iter().any(|a| matches!(a, Action::DiscardPotion { .. })), "Player can still discard a potion");
    assert!(acts.contains(&Action::Proceed));
    s.apply(&Action::Proceed);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
}

#[test]
fn neow_curse_with_relic_equips_omamori_first_and_blocks_curse() {
    // BGNeowReward.java (activate sets this.cursed = true; update() adds Curse after activate):
    // When C% draws BGOmamori, Omamori is equipped FIRST and blocks the Curse!
    let mut s = neow_over_map(50, "RELIC", "CURSE");
    s.reward_pools.as_mut().unwrap().relic_deck = Pool::ordered(vec!["BGOmamori".into()]);
    let deck_before = s.deck.len();

    let act = s.available_actions()[0].clone();
    s.apply(&act);
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert!(s.has_relic("BGOmamori"));
    assert_eq!(s.deck.len(), deck_before, "BGOmamori obtained from C% must block Neow's Curse");
}

#[test]
fn neow_transform_two_with_curse_excludes_curses_and_returns_to_map() {
    // BGNeowReward.java TRANSFORM_TWO_CARDS + TransformPatch.getTransformableCards:
    // Curses cannot be transformed; after 2 picks, returns cleanly to Map.
    let mut s = neow_over_map(60, "TRANSFORM_TWO_CARDS", "CURSE");
    let deck_before = s.deck.len();

    let act = s.available_actions()[0].clone();
    s.apply(&act);
    // Curse added to deck, but excluded from transform Grid!
    assert_eq!(s.deck.len(), deck_before + 1);
    let Screen::Grid { purpose, cards, remaining, .. } = s.current_screen() else {
        panic!("expected transform Grid, got {:?}", s.current_screen());
    };
    assert_eq!(purpose, "transform");
    assert_eq!(*remaining, 2);
    assert!(!cards.iter().any(|c| c.card_type == "CURSE"), "Curse must not be transformable");

    for _ in 0..2 {
        let pick = s.available_actions()[0].clone();
        s.apply(&pick);
    }
    assert!(matches!(s.current_screen(), Screen::Map { .. }));
    assert_eq!(s.deck.len(), deck_before + 1);
}

#[test]
fn neow_upgrade_two_random_shuffles_with_seed() {
    // BGNeowReward.java upgradeTwoCards: shuffles upgradable cards rather than always picking deck[0..2].
    let mut saw_non_strike_upgraded = false;
    for seed in 1..20u64 {
        let mut s = neow_over_map(seed, "UPGRADE_TWO_RANDOM", "NONE");
        let act = s.available_actions()[0].clone();
        s.apply(&act);
        assert_eq!(s.deck.iter().filter(|c| c.upgraded).count(), 2);
        if s.deck.iter().any(|c| c.upgraded && c.id != "BGStrike_R") {
            saw_non_strike_upgraded = true;
            break;
        }
    }
    assert!(saw_non_strike_upgraded, "UPGRADE_TWO_RANDOM should shuffle rather than always upgrading first 2 Strikes");
}

#[test]
fn bare_pick_event_option_without_reward_type_does_not_pop_event_screen() {
    // Live-translated Screen::Event options and Neow's bare proceed option carry reward_type: None
    // and must not pop the Event screen when applied.
    let json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "event",
            "event_id": "BGThe Library",
            "event_name": "The Library",
            "options": [
                {"label": "Proceed", "disabled": false}
            ]
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    let act = state.available_actions()[0].clone();
    state.apply(&act);
    assert!(
        matches!(state.current_screen(), Screen::Event { .. }),
        "Bare PickEventOption with reward_type: None must not pop Screen::Event"
    );
}

