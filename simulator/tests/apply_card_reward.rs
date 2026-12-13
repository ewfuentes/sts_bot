use sts_simulator::{Action, GameState, Screen};

#[test]
fn take_card_adds_to_deck() {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
        ],
        "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "card_reward",
            "cards": [
                {"id": "BGInflame", "name": "Inflame", "cost": 1, "type": "POWER", "upgraded": false},
                {"id": "BGPommelStrike", "name": "Pommel Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            ]
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    assert_eq!(state.deck.len(), 1);

    let actions = state.available_actions();
    assert_eq!(actions.len(), 3); // 2 cards + skip

    // Take Inflame
    let take = actions.iter()
        .find(|a| matches!(a, Action::TakeCard { card, .. } if card.id == "BGInflame"))
        .unwrap()
        .clone();
    state.apply(&take);

    assert_eq!(state.deck.len(), 2);
    assert!(state.deck.iter().any(|c| c.id == "BGInflame"));
    assert!(matches!(state.current_screen(), Screen::Complete));
}

#[test]
fn skip_card_reward() {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
        ],
        "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "card_reward",
            "cards": [
                {"id": "BGInflame", "name": "Inflame", "cost": 1, "type": "POWER", "upgraded": false},
            ]
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();

    state.apply(&Action::SkipCardReward);

    assert_eq!(state.deck.len(), 1); // unchanged
    assert!(matches!(state.current_screen(), Screen::Complete));
}

/// Play random actions from a fresh game until the first combat rewards screen
/// that offers a card reward. Returns None if the game ends first.
fn play_to_card_reward(seed: u64) -> Option<GameState> {
    use rand::{rngs::SmallRng, Rng, SeedableRng};
    let mut state = GameState::new_ironclad_game(seed);
    let mut rng = SmallRng::seed_from_u64(seed);
    for _ in 0..2000 {
        if let Screen::CombatRewards { rewards, .. } = state.current_screen() {
            if rewards.iter().any(|r| r.reward_type.ends_with("CARD")) {
                return Some(state);
            }
        }
        let actions = state.available_actions();
        if actions.is_empty() {
            return None;
        }
        state.apply(&actions[rng.random_range(0..actions.len())]);
    }
    None
}

fn card(id: &str) -> serde_json::Value {
    serde_json::json!({"id": id, "name": id, "cost": 1, "type": "ATTACK", "upgraded": false})
}

/// A rewards screen with gold and two card rewards whose offers are known.
fn two_card_rewards_state() -> GameState {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [card("BGStrike_R")],
        "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "combat_rewards",
            "rewards": [
                {"type": "GOLD", "gold": 1, "relic": null, "potion": null},
                {"type": "CARD", "gold": null, "relic": null, "potion": null,
                 "cards": [card("BGInflame"), card("BGPommelStrike"), card("BGAnger")]},
                {"type": "CARD", "gold": null, "relic": null, "potion": null,
                 "cards": [card("BGCleave"), card("BGClothesline"), card("BGHeadbutt")]},
            ]
        }
    });
    GameState::from_json(&json.to_string()).unwrap()
}

fn reward_card_ids(state: &GameState) -> Vec<Vec<String>> {
    match state.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards
            .iter()
            .map(|r| r.cards.iter().map(|c| c.id.clone()).collect())
            .collect(),
        other => panic!("Expected CombatRewards, got {:?}", other),
    }
}

#[test]
fn combat_card_reward_is_offered_as_flat_card_actions() {
    let state = (0..50).find_map(play_to_card_reward).expect("no seed reached a card reward");
    let Screen::CombatRewards { rewards, .. } = state.current_screen() else { unreachable!() };
    let card_reward_idx = rewards.iter().position(|r| r.reward_type.ends_with("CARD")).unwrap();
    let offered: Vec<_> = rewards[card_reward_idx].cards.clone();
    assert_eq!(offered.len(), 3, "cards are drawn when the rewards screen is created");

    let actions = state.available_actions();
    let flat: Vec<_> = actions.iter()
        .filter_map(|a| match a {
            Action::TakeRewardCard { card, reward_index, .. } => Some((card.clone(), *reward_index as usize)),
            _ => None,
        })
        .collect();
    assert_eq!(flat.len(), 3);
    assert!(flat.iter().all(|(c, i)| *i == card_reward_idx && offered.contains(c)));
    // No "open card reward" action, and no skip action that returns to this state.
    assert!(!actions.iter().any(|a| matches!(a,
        Action::TakeReward { choice_index } if *choice_index as usize == card_reward_idx)));
    assert!(!actions.iter().any(|a| matches!(a, Action::SkipCardReward)));
}

#[test]
fn taking_a_flat_reward_card_consumes_only_that_reward() {
    let mut state = two_card_rewards_state();
    let take_pommel = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeRewardCard { card, .. } if card.id == "BGPommelStrike"))
        .unwrap();
    state.apply(&take_pommel);

    assert!(state.deck.iter().any(|c| c.id == "BGPommelStrike"));
    assert_eq!(state.deck.len(), 2);
    // Gold and the second card reward remain; the first card reward is gone.
    assert_eq!(reward_card_ids(&state), vec![
        vec![],
        vec!["BGCleave".to_string(), "BGClothesline".into(), "BGHeadbutt".into()],
    ]);

    // The second card reward can still be resolved independently.
    let take_cleave = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeRewardCard { card, .. } if card.id == "BGCleave"))
        .unwrap();
    state.apply(&take_cleave);
    assert!(state.deck.iter().any(|c| c.id == "BGCleave"));
    assert_eq!(reward_card_ids(&state), vec![Vec::<String>::new()]);
}

#[test]
fn card_reward_with_unknown_offer_opens_sub_screen() {
    // States translated from the live game don't know the offer until it is opened.
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "combat_rewards",
            "rewards": [{"type": "CARD", "gold": null, "relic": null, "potion": null}]
        }
    });
    let state = GameState::from_json(&json.to_string()).unwrap();
    let actions = state.available_actions();
    assert!(actions.contains(&Action::TakeReward { choice_index: 0 }));
    assert!(!actions.iter().any(|a| matches!(a, Action::TakeRewardCard { .. })));
}

#[test]
fn neow_choose_card_opens_card_reward() {
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 5, "floor": 0, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [], "actions": [],
        "screen": {
            "type": "event", "event_id": "", "event_name": "Neow",
            "options": [{"label": "test", "disabled": false, "reward_type": "CHOOSE_A_CARD", "drawback": "NONE"}]
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();

    state.apply(&state.available_actions()[0].clone());

    assert!(matches!(state.current_screen(), Screen::CardReward { .. }));
}
