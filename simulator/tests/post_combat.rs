use sts_simulator::{GameState, Screen};

/// A fresh game played (first action each time) until the first fight starts.
fn first_fight(seed: u64) -> GameState {
    let mut state = GameState::new_ironclad_game(seed);
    for _ in 0..200 {
        if state.active_combat().is_some() {
            return state;
        }
        let action = state.available_actions().into_iter().next().expect("no actions");
        state.apply(&action);
    }
    panic!("no fight reached");
}

#[test]
fn post_combat_state_reveals_the_map_with_the_given_hp() {
    let state = first_fight(1);
    let post = state.post_combat_state(3).unwrap();
    assert_eq!(post.hp, 3);
    assert!(post.active_combat().is_none());
    assert!(!post.screen.iter().any(|s| matches!(s, Screen::Combat { .. })));
    match post.current_screen() {
        Screen::Map { available_nodes, .. } => assert!(!available_nodes.is_empty()),
        s => panic!("expected the map, got {:?}", s),
    }
    // Everything else carries over.
    assert_eq!((post.gold, post.floor, &post.deck, &post.potions), (state.gold, state.floor, &state.deck, &state.potions));
}

#[test]
fn post_combat_hp_is_capped_at_max_hp() {
    let state = first_fight(1);
    assert_eq!(state.post_combat_state(500).unwrap().hp, state.max_hp);
}

#[test]
fn post_combat_state_is_a_win_when_nothing_is_left_to_play() {
    // A combat-only game: no map under the fight.
    let mut state = first_fight(1);
    let idx = state.screen.iter().rposition(|s| matches!(s, Screen::Combat { .. })).unwrap();
    state.screen.drain(..idx);
    assert!(matches!(state.post_combat_state(2).unwrap().current_screen(), Screen::GameOver { victory: true }));
    // The last fight of the act: the map underneath has no nodes left.
    let mut state = first_fight(1);
    if let Some(Screen::Map { available_nodes, .. }) = state.screen.get_mut(idx - 1) {
        available_nodes.clear();
    }
    assert!(matches!(state.post_combat_state(2).unwrap().current_screen(), Screen::GameOver { victory: true }));
}

#[test]
fn post_combat_state_is_none_outside_a_fight() {
    assert!(GameState::new_ironclad_game(1).post_combat_state(3).is_none());
}

#[test]
fn post_combat_key_ignores_hp_and_the_fight_but_not_run_fields() {
    let state = first_fight(1);
    let key = state.post_combat_key();
    let mut hurt = state.clone();
    hurt.hp = 1;
    assert_eq!(hurt.post_combat_key(), key);
    assert_eq!(state.post_combat_state(4).unwrap().post_combat_key(), key);
    let mut richer = state.clone();
    richer.gold += 1;
    assert_ne!(richer.post_combat_key(), key);
    let mut with_potion = state.clone();
    with_potion.potions = vec![None; state.potions.len().max(1)];
    with_potion.potions[0] = Some(sts_simulator::Potion { id: "BoardGame:BGFire Potion".into(), name: "Fire Potion".into() });
    assert_ne!(with_potion.post_combat_key(), key);
}

#[test]
fn json_with_stack_round_trips_the_map_under_a_fight() {
    let state = first_fight(1);
    let json = state.without_combat_subscreens().to_json_with_stack().unwrap();
    let back = GameState::from_json(&json).unwrap();
    assert_eq!(back.screen.len(), state.screen.len());
    assert!(back.active_combat().is_some());
    assert_eq!(back.post_combat_key(), state.post_combat_key());
    assert!(matches!(back.post_combat_state(3).unwrap().current_screen(), Screen::Map { .. }));
    // The default JSON still holds only the top screen.
    let top_only = GameState::from_json(&serde_json::to_string(&state).unwrap()).unwrap();
    assert_eq!(top_only.screen.len(), 1);
}
