use sts_simulator::{Action, GameState, MapNodeKind, Screen};

#[test]
fn deserialize_neow_fixture() {
    let json = include_str!("fixtures/neow.json");
    let state = GameState::from_json(json).expect("Failed to deserialize neow fixture");

    assert!(state.hp > 0);
    assert!(state.max_hp > 0);
    assert_eq!(state.floor, 0);
    assert_eq!(state.act, 1);
    assert!(!state.deck.is_empty());
    assert!(!state.relics.is_empty());

    match state.current_screen() {
        Screen::Event { event_name, options, .. } => {
            assert_eq!(event_name, "Neow");
            assert!(!options.is_empty());
        }
        other => panic!("Expected Event screen, got {:?}", other),
    }
}

#[test]
fn neow_available_actions() {
    let json = include_str!("fixtures/neow.json");
    let state = GameState::from_json(json).unwrap();

    let actions = state.available_actions();

    // Should have one action per non-disabled option
    let non_disabled = match state.current_screen() {
        Screen::Event { options, .. } => options.iter().filter(|o| !o.disabled).count(),
        _ => panic!("Expected Event screen"),
    };
    assert_eq!(actions.len(), non_disabled);

    // All should be PickEventOption
    for action in &actions {
        match action {
            Action::PickEventOption { .. } => {}
            other => panic!("Expected PickEventOption, got {:?}", other),
        }
    }
}

#[test]
fn neow_action_to_commod_command() {
    let json = include_str!("fixtures/neow.json");
    let state = GameState::from_json(json).unwrap();
    let actions = state.available_actions();

    assert_eq!(actions[0].to_commod_command(), "choose 0");
}

#[test]
fn deserialize_map_fixture() {
    let json = include_str!("fixtures/map.json");
    let state = GameState::from_json(json).expect("Failed to deserialize map fixture");

    match state.current_screen() {
        Screen::Map { available_nodes, .. } => {
            assert!(!available_nodes.is_empty());
        }
        other => panic!("Expected Map screen, got {:?}", other),
    }
}

#[test]
fn map_available_actions() {
    let json = include_str!("fixtures/map.json");
    let state = GameState::from_json(json).unwrap();

    let actions = state.available_actions();
    let node_count = match state.current_screen() {
        Screen::Map { available_nodes, .. } => available_nodes.len(),
        _ => panic!("Expected Map screen"),
    };
    assert_eq!(actions.len(), node_count);

    for action in &actions {
        match action {
            Action::TravelTo { .. } => {}
            other => panic!("Expected TravelTo, got {:?}", other),
        }
    }
}

#[test]
fn map_action_to_commod_command() {
    let json = include_str!("fixtures/map.json");
    let state = GameState::from_json(json).unwrap();
    let actions = state.available_actions();

    assert_eq!(actions[0].to_commod_command(), "choose 0");
}

/// Monster move patterns are not serialized; `from_json` must restore them so a
/// mid-combat state keeps cycling through the boss's moves instead of repeating move 0.
#[test]
fn mid_combat_round_trip_keeps_monster_move_cycle() {
    use sts_simulator::mcts_adapter::make_combat_state;
    use sts_simulator::monster_db::MovePattern;

    let mut state = make_combat_state(1, "BoardGame:Hexaghost");
    state.max_hp = 999;
    state.hp = 999; // survive several passed turns
    state.apply(&Action::EndTurn);
    let mut restored = GameState::from_json(&serde_json::to_string(&state).unwrap()).unwrap();

    let moves = |s: &GameState| match s.current_screen() {
        Screen::Combat { monsters, .. } => monsters.iter().map(|m| (m.pattern, m.move_index)).collect::<Vec<_>>(),
        other => panic!("Expected Combat screen, got {:?}", other),
    };
    assert_eq!(moves(&restored), moves(&state));

    // Per-instance shuffled die-roll move orders survive the round trip too.
    for order in [MovePattern::DieRoll2([1, 0]), MovePattern::DieRoll3([2, 0, 1])] {
        let mut shuffled = state.clone();
        if let Screen::Combat { monsters, .. } = shuffled.current_screen_mut() {
            monsters[0].pattern = order;
        }
        let back = GameState::from_json(&serde_json::to_string(&shuffled).unwrap()).unwrap();
        assert_eq!(moves(&back), moves(&shuffled));
    }

    // Hexaghost's moves don't depend on the die, so both copies stay in step.
    for _ in 0..3 {
        state.apply(&Action::EndTurn);
        restored.apply(&Action::EndTurn);
        assert_eq!(moves(&restored), moves(&state));
    }
}
