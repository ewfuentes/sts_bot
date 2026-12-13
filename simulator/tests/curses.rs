//! Board game curses (BGCurse/*.java in the mod).

use sts_simulator::{Action, Card, GameState, HandCard, Screen};

fn card(id: &str) -> Card {
    let cost = sts_simulator::card_db::lookup(id).map_or(-2, |i| i.cost);
    Card { id: id.into(), name: id.into(), cost, card_type: "CURSE".into(), upgraded: false }
}

fn strike() -> Card {
    Card { id: "BGStrike_R".into(), name: "BGStrike_R".into(), cost: 1, card_type: "ATTACK".into(), upgraded: false }
}

/// A fight against a Jaw Worm with `hand` in hand, `block` Block and five
/// Strikes to draw next turn.
fn fight(hand: &[&str], block: u16) -> GameState {
    let hand: Vec<HandCard> = hand.iter().map(|id| HandCard { card: card(id), cost_override: None }).collect();
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [null, null, null],
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 8, "max_hp": 8, "block": 0,
                "intent": "ATTACK", "damage": 1, "hits": 1, "powers": [], "state": "alive", "move_index": 0
            }],
            "hand": hand,
            "draw_pile": vec![strike(); 5],
            "discard_pile": [], "exhaust_pile": [],
            "player_block": block, "player_energy": 3, "player_powers": [],
            "die_roll": 1, "turn": 1
        }
    });
    GameState::from_json(&json.to_string()).unwrap()
}

fn end_turn(mut state: GameState) -> GameState {
    state.apply(&Action::EndTurn);
    state
}

fn player_weak(state: &GameState) -> i32 {
    match state.current_screen() {
        Screen::Combat { player_powers, .. } => {
            player_powers.iter().filter(|p| p.id == "BGWeakened").map(|p| p.amount).sum()
        }
        other => panic!("expected combat, got {other:?}"),
    }
}

fn hand_ids(state: &GameState) -> Vec<String> {
    match state.current_screen() {
        Screen::Combat { hand, .. } => hand.iter().map(|h| h.card.id.clone()).collect(),
        other => panic!("expected combat, got {other:?}"),
    }
}

#[test]
fn every_curse_in_the_pool_is_a_known_card() {
    for id in sts_simulator::pools::CURSES {
        assert!(sts_simulator::card_db::lookup(id).is_some(), "{id} missing from card_db");
    }
}

#[test]
fn unplayable_curses_cannot_be_played_but_writhe_can() {
    let state = fight(&["BGInjury", "BGPain", "BGWrithe"], 0);
    let playable: Vec<String> = state
        .available_actions()
        .into_iter()
        .filter_map(|a| match a {
            Action::PlayCard { card, .. } => Some(card.id),
            _ => None,
        })
        .collect();
    assert_eq!(playable, vec!["BGWrithe".to_string()]);
}

#[test]
fn writhe_costs_one_and_exhausts() {
    let mut state = fight(&["BGWrithe"], 0);
    let play = state.available_actions().into_iter().find(|a| matches!(a, Action::PlayCard { .. })).unwrap();
    state.apply(&play);
    match state.current_screen() {
        Screen::Combat { player_energy, exhaust_pile, .. } => {
            assert_eq!(*player_energy, 2);
            assert_eq!(exhaust_pile.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["BGWrithe"]);
        }
        other => panic!("expected combat, got {other:?}"),
    }
}

#[test]
fn decay_deals_one_damage_at_end_of_turn() {
    let control = end_turn(fight(&["BGInjury"], 0));
    let decay = end_turn(fight(&["BGDecay"], 0));
    assert_eq!(decay.hp + 1, control.hp);
}

#[test]
fn doubt_gives_one_weak_at_end_of_turn() {
    let control = end_turn(fight(&["BGInjury"], 0));
    let doubt = end_turn(fight(&["BGDoubt"], 0));
    assert_eq!(player_weak(&doubt), player_weak(&control) + 1);
}

#[test]
fn shame_loses_one_block_at_end_of_turn() {
    // With 1 Block, the Jaw Worm's attack is 1 point more effective under Shame.
    let control = end_turn(fight(&["BGInjury"], 1));
    let shame = end_turn(fight(&["BGShame"], 1));
    assert_eq!(shame.hp + 1, control.hp);
}

#[test]
fn pain_costs_one_hp_only_with_two_or_fewer_cards_in_hand() {
    let control_small = end_turn(fight(&["BGInjury", "BGInjury"], 0));
    let pain_small = end_turn(fight(&["BGPain", "BGInjury"], 0));
    assert_eq!(pain_small.hp + 1, control_small.hp);

    let control_big = end_turn(fight(&["BGInjury", "BGInjury", "BGInjury"], 0));
    let pain_big = end_turn(fight(&["BGPain", "BGInjury", "BGInjury"], 0));
    assert_eq!(pain_big.hp, control_big.hp);
}

#[test]
fn regret_is_retained_and_clumsy_exhausts() {
    let state = end_turn(fight(&["BGRegret", "BGClumsy", "BGInjury"], 0));
    let hand = hand_ids(&state);
    assert_eq!(hand.iter().filter(|id| *id == "BGRegret").count(), 1, "Regret stays in hand: {hand:?}");
    assert_eq!(hand.iter().filter(|id| *id == "BGStrike_R").count(), 5);
    match state.current_screen() {
        Screen::Combat { discard_pile, exhaust_pile, .. } => {
            assert_eq!(discard_pile.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["BGInjury"]);
            assert_eq!(exhaust_pile.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["BGClumsy"]);
        }
        other => panic!("expected combat, got {other:?}"),
    }
}

#[test]
fn removing_parasite_from_the_deck_costs_two_hp() {
    let mut state = GameState::new_ironclad_game(1);
    state.deck.push(card("BGParasite"));
    let info = sts_simulator::event_db::lookup("BGLiving Wall").unwrap();
    let choices = info.options.iter().map(|o| (o.label.to_string(), o.effects.to_vec())).collect();
    state.push_screen(Screen::ChoiceSelect { choices, target_index: None });
    let hp = state.hp;

    let purge = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label == "Forget (Purge)"))
        .unwrap();
    state.apply(&purge);
    let pick = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGParasite"))
        .unwrap();
    state.apply(&pick);

    assert!(state.deck.iter().all(|c| c.id != "BGParasite"));
    assert_eq!(state.hp + 2, hp);
}

#[test]
fn parasite_costs_two_hp_however_it_leaves_the_deck() {
    // Purge and Bonfire remove Parasite through Effect::RemoveCardFromDeck, which applies its
    // on-remove effect. TransformPatch.getTransformableCards excludes Curses, so TransformFromDeck
    // must NOT offer Parasite.
    use sts_simulator::effects::{Effect, ResolvedTarget};
    for opener in [Effect::PurgeFromDeck, Effect::BonfireOffer] {
        let mut state = GameState::new_ironclad_game(1);
        state.deck.push(card("BGParasite"));
        let hp = state.hp;
        state.effect_queue.push_back((opener.clone(), ResolvedTarget::NoTarget));
        // Open the grid through an event-style choice so the queue drains.
        state.push_screen(Screen::ChoiceSelect {
            choices: vec![("Go".to_string(), vec![])], target_index: None });
        state.apply(&Action::PickChoice { label: "Go".into(), choice_index: 0 });
        let pick = state.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGParasite"))
            .unwrap_or_else(|| panic!("{opener:?}: no Parasite to pick"));
        state.apply(&pick);
        assert!(state.deck.iter().all(|c| c.id != "BGParasite"), "{opener:?}");
        // Bonfire's reward for a curse is another 1 HP.
        let bonfire_extra = if opener == Effect::BonfireOffer { 1 } else { 0 };
        assert_eq!(state.hp + 2 + bonfire_extra, hp, "{opener:?}");
    }

    // TransformPatch.getTransformableCards: Curses cannot be transformed.
    let mut state = GameState::new_ironclad_game(1);
    state.deck.push(card("BGParasite"));
    state.effect_queue.push_back((Effect::TransformFromDeck, ResolvedTarget::NoTarget));
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("Go".to_string(), vec![])], target_index: None });
    state.apply(&Action::PickChoice { label: "Go".into(), choice_index: 0 });
    assert!(
        !state.available_actions().iter().any(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == "BGParasite")),
        "TransformFromDeck must exclude Curses (TransformPatch.getTransformableCards)"
    );
}

#[test]
fn a_retained_card_loses_its_cost_for_this_turn() {
    let mut state = fight(&["BGRegret"], 0);
    if let Screen::Combat { hand, .. } = state.current_screen_mut() {
        hand[0].cost_override = Some(0);
    }
    let state = end_turn(state);
    match state.current_screen() {
        Screen::Combat { hand, .. } => {
            let regret = hand.iter().find(|h| h.card.id == "BGRegret").unwrap();
            assert_eq!(regret.cost_override, None);
        }
        other => panic!("expected combat, got {other:?}"),
    }
}
