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
        if let Screen::CombatRewards { rewards } = state.current_screen() {
            if rewards.iter().any(|r| r.reward_type.ends_with("CARD")) {
                return Some(state);
            }
        }
        let actions = state.available_actions();
        if actions.is_empty() {
            return None;
        }
        // Never skip a card reward on the way, so the reward we stop at is fresh.
        let actions: Vec<_> = actions.into_iter().filter(|a| !matches!(a, Action::SkipCardReward)).collect();
        state.apply(&actions[rng.random_range(0..actions.len())]);
    }
    None
}

#[test]
fn skipped_card_reward_reopens_with_same_cards() {
    let mut state = (0..50).find_map(play_to_card_reward).expect("no seed reached a card reward");
    let open = state.available_actions().into_iter()
        .find(|a| match (a, state.current_screen()) {
            (Action::TakeReward { choice_index, .. }, Screen::CombatRewards { rewards }) =>
                rewards[*choice_index as usize].reward_type.ends_with("CARD"),
            _ => false,
        })
        .unwrap();

    state.apply(&open);
    let first = match state.current_screen() {
        Screen::CardReward { cards } => cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        other => panic!("Expected CardReward, got {:?}", other),
    };
    assert_eq!(first.len(), 3);

    state.apply(&Action::SkipCardReward);
    assert!(matches!(state.current_screen(), Screen::CombatRewards { .. }));

    state.apply(&open);
    let second = match state.current_screen() {
        Screen::CardReward { cards } => cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        other => panic!("Expected CardReward, got {:?}", other),
    };
    assert_eq!(first, second, "reopening a skipped card reward must show the same cards");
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
