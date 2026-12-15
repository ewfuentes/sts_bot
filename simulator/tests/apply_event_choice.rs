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

/// Wheel of Change: spin with the given roll seed, starting from 4 HP.
fn spin_wheel(seed: u64) -> (GameState, GameState) {
    let mut state = GameState::new_ironclad_game(1);
    state.hp = 4;
    let info = sts_simulator::event_db::lookup("BGWheel of Change").unwrap();
    let choices = info
        .options
        .iter()
        .map(|o| {
            let effects = o.effects.iter().map(|e| match e {
                sts_simulator::effects::Effect::EventDieRoll { outcomes, auto_apply_relics, .. } =>
                    sts_simulator::effects::Effect::EventDieRoll { seed, outcomes, auto_apply_relics: *auto_apply_relics },
                other => other.clone(),
            }).collect();
            (o.label.to_string(), effects)
        })
        .collect();
    state.push_screen(Screen::ChoiceSelect { choices, target_index: None });
    let before = state.clone();
    pick(&mut state, "Spin the Wheel");
    (before, state)
}

#[test]
fn wheel_of_change_gives_each_of_its_six_prizes() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..200 {
        let (before, after) = spin_wheel(seed);
        let curses = |s: &GameState| s.deck.iter().filter(|c| c.card_type == "CURSE").count();
        let prize = if after.gold == before.gold + 4 {
            "gold"
        } else if matches!(after.current_screen(), Screen::CombatRewards { rewards, .. } if rewards.len() == 1) {
            "relic"
        } else if after.hp == after.max_hp {
            "full heal"
        } else if curses(&after) == curses(&before) + 1 {
            "curse"
        } else if matches!(after.current_screen(), Screen::Grid { purpose, .. } if purpose == "purge") {
            "remove a card"
        } else if after.hp == before.hp - 2 {
            "lose 2 HP"
        } else {
            panic!("seed {seed}: no prize; screen {:?}", after.current_screen());
        };
        seen.insert(prize);
    }
    assert_eq!(seen.len(), 6, "prizes seen: {seen:?}");
}
