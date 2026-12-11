//! Event options are ChoiceSelect screens whose effects run outside combat.

use sts_simulator::{Action, GameState, Screen};

/// A fresh game with the given event's options on top, as entering its map node does.
fn at_event(event_id: &str) -> GameState {
    let mut state = GameState::new_ironclad_game(1);
    let info = sts_simulator::event_db::lookup(event_id).unwrap();
    let choices = info
        .options
        .iter()
        .map(|o| (o.label.to_string(), o.effects.to_vec()))
        .collect();
    state.push_screen(Screen::ChoiceSelect { choices, target_index: None });
    state
}

fn pick(state: &mut GameState, label: &str) {
    let action = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PickChoice { label: l, .. } if l == label))
        .unwrap_or_else(|| panic!("no choice {label:?} on {:?}", state.current_screen()));
    state.apply(&action);
}

/// Pick the first card of the open transform grid.
fn transform_first(state: &mut GameState) {
    match state.current_screen() {
        Screen::Grid { purpose, .. } => assert_eq!(purpose, "transform"),
        other => panic!("expected the transform grid, got {other:?}"),
    }
    let action = state.available_actions()[0].clone();
    assert!(matches!(action, Action::PickGridCard { .. }));
    state.apply(&action);
}

#[test]
fn transform_one_card_lets_the_player_choose() {
    let mut state = at_event("BGTransmorgrifier");
    let deck_size = state.deck.len();
    pick(&mut state, "Transform 1 Card");
    transform_first(&mut state);
    assert_eq!(state.deck.len(), deck_size);
    assert!(!matches!(state.current_screen(), Screen::Grid { .. } | Screen::ChoiceSelect { .. }));
}

#[test]
fn tempt_fate_transforms_two_chosen_cards_then_adds_a_curse() {
    let mut state = at_event("BGTransmorgrifier");
    let deck_size = state.deck.len();
    let curses = |s: &GameState| s.deck.iter().filter(|c| c.card_type == "CURSE").count();
    let curses_before = curses(&state);

    pick(&mut state, "Tempt Fate (Transform 2 + Curse)");
    transform_first(&mut state);
    transform_first(&mut state);

    assert_eq!(state.deck.len(), deck_size + 1, "two transforms keep the size; the curse adds one");
    assert_eq!(curses(&state), curses_before + 1);
    assert!(!matches!(state.current_screen(), Screen::Grid { .. } | Screen::ChoiceSelect { .. }));
}
