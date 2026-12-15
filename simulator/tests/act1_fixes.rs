//! Act 1 mechanics that used to differ from the mod. Each test cites the Java it was derived
//! from, under `BoardGame/`.

use sts_simulator::{card_db, monster_db, Action, Card, GameState, Potion, Power, Relic, Screen};

// ── Helpers ──

/// A card by ID, with a trailing `+` if it is upgraded.
fn card(id: &str) -> Card {
    match id.strip_suffix('+') {
        Some(base) => card_db::new_card(base, true),
        None => card_db::new_card(id, false),
    }
}

/// A fight on turn 2 with 3 Energy, the die locked on 1 and `monsters` Cultists with 50 HP,
/// which attack for 1.
fn fight(hand: &[&str], draw: &[&str], monsters: usize) -> GameState {
    let cards = |ids: &[&str]| ids.iter().map(|id| card(id)).collect::<Vec<_>>();
    let monster = serde_json::json!({
        "id": "BGCultist", "name": "Cultist", "hp": 50, "max_hp": 50, "intent": "BUFF", "damage": null,
    });
    let state = serde_json::json!({
        "hp": 20, "max_hp": 20, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [], "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null],
        "screen": {
            "type": "combat", "encounter": "test", "monsters": vec![monster; monsters],
            "hand": cards(hand), "draw_pile": cards(draw), "player_energy": 3,
            "die_roll": 1, "turn": 2,
        }
    });
    GameState::from_json(&state.to_string()).unwrap()
}

macro_rules! combat {
    ($state:expr, $field:ident) => {
        match $state.screen.iter_mut().find(|s| matches!(s, Screen::Combat { .. })).expect("in combat") {
            Screen::Combat { $field, .. } => $field,
            _ => unreachable!(),
        }
    };
}

fn ids<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Vec<String> {
    cards.into_iter().map(|c| format!("{}{}", c.id, if c.upgraded { "+" } else { "" })).collect()
}

fn hand(state: &mut GameState) -> Vec<String> {
    ids(combat!(state, hand).iter().map(|hc| &hc.card))
}

/// Make the first monster Lagavulin, in this state of its `StateMachine` (0 sleeps, 3 is Siphon Soul).
fn make_lagavulin(state: &mut GameState, move_index: u8) {
    let monster = &mut combat!(state, monsters)[0];
    monster.id = "BGLagavulin".into();
    monster.pattern = monster_db::lookup("BGLagavulin").unwrap().pattern;
    monster.move_index = move_index;
}

/// Damage dealt so far to each monster.
fn damage(state: &mut GameState) -> Vec<u16> {
    combat!(state, monsters).iter().map(|m| 50 - m.hp).collect()
}

fn power(id: &str, amount: i32) -> Power {
    Power { id: id.into(), amount }
}

fn player_power(state: &mut GameState, id: &str) -> i32 {
    combat!(state, player_powers).iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

fn give_power(state: &mut GameState, id: &str, amount: i32) {
    combat!(state, player_powers).push(power(id, amount));
}

/// The action that plays this card, on the first monster if it needs a target.
fn play_action(state: &GameState, id: &str) -> Option<Action> {
    let wanted = card(id);
    state.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index, .. }
            if card.id == wanted.id && card.upgraded == wanted.upgraded && target_index.unwrap_or(0) == 0)
    })
}

fn play(state: &mut GameState, id: &str) {
    let action = play_action(state, id).unwrap_or_else(|| panic!("{id} can't be played"));
    state.apply(&action);
}

fn drink(state: &mut GameState, id: &str) {
    state.potions[0] = Some(Potion { id: id.into(), name: id.into() });
    state.apply(&Action::UsePotion { slot: 0, label: id.into() });
}

fn click_action(state: &GameState, power: &str) -> Option<Action> {
    state.available_actions().into_iter()
        .find(|a| matches!(a, Action::UsePower { power_id, .. } if power_id == power))
}

fn click(state: &mut GameState, power: &str) {
    let action = click_action(state, power).unwrap_or_else(|| panic!("{power} can't be clicked"));
    state.apply(&action);
}

fn pick_order(state: &mut GameState, order: &[&str]) {
    for id in order {
        let action = state.available_actions().into_iter()
            .find(|a| matches!(a, Action::PickAutoPlay { card, .. } if card.id == *id))
            .unwrap_or_else(|| panic!("{id} is not on offer in {:?}", state.current_screen()));
        state.apply(&action);
    }
}

// ── 1. Lagavulin ──

/// `monsters/bgexordium/BGLagavulin.java:120`: Siphon Soul puts 2 Weak on the player and gives
/// Lagavulin 1 Strength.
#[test]
fn siphon_soul_weakens_the_player() {
    let mut state = fight(&[], &[], 1);
    make_lagavulin(&mut state, 3);
    state.apply(&Action::EndTurn);
    assert_eq!(player_power(&mut state, "BGWeakened"), 2);
    assert_eq!(combat!(state, monsters)[0].powers, [power("Strength", 1)]);
}

// ── 2. The cap on Weak and Vulnerable ──

/// `powers/BGWeakPower.java` and `powers/BGVulnerablePower.java`, `stackPower`: at most 3.
#[test]
fn weak_and_vulnerable_stop_at_three() {
    // potions/BGWeakPotion.java: 2 Weak. cards/BGColorless/BGTrip.java: 1 Vulnerable, no attack.
    let mut state = fight(&["BGTrip"], &[], 1);
    combat!(state, monsters)[0].powers = vec![power("BGWeakened", 2), power("BGVulnerable", 3)];
    drink(&mut state, "BoardGame:BGWeak Potion");
    play(&mut state, "BGTrip");
    assert_eq!(combat!(state, monsters)[0].powers, [power("BGWeakened", 3), power("BGVulnerable", 3)]);

    // cards/BGCurse/BGDoubt.java: 1 Weak on the player at the end of the turn.
    let mut player = fight(&["BGDoubt"], &[], 1);
    give_power(&mut player, "BGWeakened", 3);
    player.apply(&Action::EndTurn);
    assert_eq!(player_power(&mut player, "BGWeakened"), 3);
}

/// `BGVulnerablePower.stackPower`: up to 4 while `BGVulnerableProccedPower` is on the monster,
/// which then takes one away. From the comment at the top of the file: "Bash an enemy with 3 vuln
/// stacks -> should still have 3 vuln stacks, not 2".
#[test]
fn bash_on_three_vulnerable_leaves_three() {
    for (before, after) in [(0, 1), (1, 1), (3, 3)] {
        let mut state = fight(&["BGBash"], &[], 1);
        if before > 0 {
            combat!(state, monsters)[0].powers = vec![power("BGVulnerable", before)];
        }
        play(&mut state, "BGBash");
        assert_eq!(combat!(state, monsters)[0].powers, [power("BGVulnerable", after)]);
    }
}

// ── 3. Cards without a type ──

/// `cards/BGRed/BGClash.java`, `canUse`: only Attacks in hand. A card's type comes from its ID.
#[test]
fn clash_knows_every_attack() {
    let mut state = fight(&["BGClash", "BGAnger"], &[], 1);
    combat!(state, hand)[1].card.card_type = "UNKNOWN".into();
    assert!(play_action(&state, "BGClash").is_some());
    let mut other = fight(&["BGClash", "BGDefend_R"], &[], 1);
    combat!(other, hand)[1].card.card_type = "UNKNOWN".into();
    assert!(play_action(&other, "BGClash").is_none());
}

/// Every card a run creates (rewards, shops, events, curses, upgrades) has the type and cost
/// from the card's constructor and `upgrade`.
#[test]
fn created_cards_have_their_type_and_cost() {
    fn check(value: &serde_json::Value, seen: &mut std::collections::HashSet<String>) {
        if let (Some(id), Some(upgraded)) = (value["id"].as_str(), value["upgraded"].as_bool()) {
            let expected = serde_json::to_value(card_db::new_card(id, upgraded)).unwrap();
            assert_eq!((&value["type"], &value["cost"]), (&expected["type"], &expected["cost"]), "{value}");
            seen.insert(id.into());
        }
        match value {
            serde_json::Value::Object(fields) => fields.values().for_each(|v| check(v, seen)),
            serde_json::Value::Array(items) => items.iter().for_each(|v| check(v, seen)),
            _ => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    for seed in 0..15 {
        let mut state = GameState::new_ironclad_game(seed);
        state.hp = 100;
        let mut random = seed + 1;
        for _ in 0..400 {
            let actions = state.available_actions();
            if actions.is_empty() {
                break;
            }
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            state.apply(&actions[(random >> 33) as usize % actions.len()]);
            state.hp = state.hp.max(100);
            // The X cost and target screens can't be serialized.
            let Ok(json) = state.to_json_with_stack() else { continue };
            let json: serde_json::Value = serde_json::from_str(&json).unwrap();
            check(&json["deck"], &mut seen);
            check(&json["screen"], &mut seen);
        }
    }
    assert!(seen.len() > 60, "only {} cards seen", seen.len());
}

// ── 4. Combust ──

/// `powers/BGCombustPower.java`, `onRightClick`: one hit on every monster for the power's whole
/// amount, once per turn. If it wasn't clicked it goes off at the end of the turn.
#[test]
fn combust_is_clicked_or_goes_off_at_the_end_of_the_turn() {
    let mut state = fight(&["BGCombust", "BGCombust+"], &[], 2);
    play(&mut state, "BGCombust");
    play(&mut state, "BGCombust+");
    let mut unclicked = state.clone();
    click(&mut state, "BGCombust");
    assert_eq!(damage(&mut state), [3, 3]);
    assert!(click_action(&state, "BGCombust").is_none());
    state.apply(&Action::EndTurn);
    assert_eq!(damage(&mut state), [3, 3], "used already");
    assert!(click_action(&state, "BGCombust").is_some(), "a new turn");
    unclicked.apply(&Action::EndTurn);
    assert_eq!(damage(&mut unclicked), [3, 3]);
}

/// `AbstractBGPower.EndTurnPatch` is in `AbstractPlayer.updateInput`, behind its check for an
/// empty queue. Burn (`BGBurn.triggerOnEndOfTurnForPlayingCard`, from
/// `GameActionManager.callEndOfTurnActions`) has been played by then, so Mayhem's Block is late.
#[test]
fn clickable_powers_go_off_after_burn() {
    let mut state = fight(&["BGBurn"], &["BGDefend_R"], 1);
    make_lagavulin(&mut state, 0);
    give_power(&mut state, "BGMayhemPower", 1);
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 19);
}

/// `EndTurnPatch` stops `updateInput` while there is something to do and is called again later,
/// so a Combust that Mayhem plays goes off in the same turn.
#[test]
fn combust_played_by_mayhem_goes_off_at_once() {
    let mut state = fight(&[], &["BGCombust"], 1);
    give_power(&mut state, "BGMayhemPower", 1);
    state.apply(&Action::EndTurn);
    assert_eq!(damage(&mut state), [1]);
}

// ── 5. Havoc ──

/// `actions/BGPlayDrawnCardAction.java`: it plays `DrawCardAction.drawnCards`, so nothing if
/// nothing was drawn.
#[test]
fn havoc_without_a_drawn_card_plays_nothing() {
    let mut empty = fight(&["BGHavoc", "BGStrike_R"], &[], 1);
    let mut no_draw = fight(&["BGHavoc", "BGStrike_R"], &["BGDefend_R"], 1);
    give_power(&mut no_draw, "NoDrawPower", 1);
    for state in [&mut empty, &mut no_draw] {
        play(state, "BGHavoc");
        assert_eq!((hand(state), damage(state)), (vec!["BGStrike_R".to_string()], vec![0]));
        assert!(combat!(state, exhaust_pile).is_empty());
    }
}

// ── 6. Distilled Chaos ──

const CHAOS: &str = "BoardGame:BGDistilledChaos";

/// `patches/BGAboutToUseCard.java`, Patch2: every `CardQueueItem` uses up the powers that
/// trigger a die relic.
#[test]
fn distilled_chaos_uses_up_trigger_die_powers() {
    for id in ["BGTriggerAnyDieAbilityPower", "BGTrigger2DieAbilityPower", "BGTriggerCharonsAshesPower"] {
        let mut state = fight(&[], &["BGDefend_R"], 1);
        give_power(&mut state, id, 1);
        drink(&mut state, CHAOS);
        assert_eq!(player_power(&mut state, id), 0, "{id}");
    }
}

/// `actions/BGPlayThreeDrawnCardsAction.java` never takes the cards out of the hand; each leaves
/// it when it is played (`AbstractPlayer.useCard`). `cards/BGColorless/BGMindBlast.java:48` counts
/// the hand.
#[test]
fn distilled_chaos_cards_wait_in_the_hand() {
    for (order, dealt) in [(["BGMind Blast", "BGDefend_R"], 3), (["BGDefend_R", "BGMind Blast"], 2)] {
        let mut state = fight(&["BGInflame"], &["BGDefend_R", "BGBattle Trance", "BGMind Blast"], 1);
        // Battle Trance can't draw anything: both piles are empty when it is played last.
        drink(&mut state, CHAOS);
        assert_eq!(hand(&mut state).len(), 4);
        pick_order(&mut state, &order);
        assert_eq!(damage(&mut state), [dealt], "{order:?}");
    }
}

/// `BGPlayThreeDrawnCardsAction.update` with one drawn card queues a `BGPlayDrawnCardAction`,
/// without a choice, and with none does nothing.
#[test]
fn distilled_chaos_with_fewer_cards() {
    let mut one = fight(&["BGInflame"], &["BGDefend_R"], 1);
    drink(&mut one, CHAOS);
    assert_eq!((hand(&mut one), *combat!(one, player_block)), (vec!["BGInflame".to_string()], 1));
    let mut none = fight(&["BGInflame"], &[], 1);
    drink(&mut none, CHAOS);
    assert_eq!(hand(&mut none), ["BGInflame"]);
}

/// A bug in the mod: `BGDoubleAttackPower.swapOutQueueCard` replaces the first card's
/// `followUpCardChain`, so the rest of the order is never played and stays in hand.
#[test]
fn double_tap_breaks_the_distilled_chaos_chain() {
    let mut state = fight(&[], &["BGDefend_R", "BGDefend_R", "BGStrike_R"], 1);
    give_power(&mut state, "BGDoubleAttack", 1);
    drink(&mut state, CHAOS);
    pick_order(&mut state, &["BGStrike_R", "BGDefend_R"]);
    assert_eq!(damage(&mut state), [2]);
    assert_eq!((hand(&mut state).len(), *combat!(state, player_block)), (2, 0));
}

// ── 7. Uppercut and Shockwave ──

/// `cards/BGRed/BGUppercut.java:42-44`: Vulnerable, then a Weak power of 1 with a stack amount
/// of `magicNumber`. `powers/BGSadisticPower.java` multiplies by the power's amount.
#[test]
fn uppercut_order_and_amounts() {
    for (id, weak_before, after, sadistic) in [
        ("BGUppercut", 0, [("BGVulnerable", 1), ("BGWeakened", 1)], 2),
        ("BGUppercut+", 0, [("BGVulnerable", 2), ("BGWeakened", 1)], 3),
        ("BGUppercut+", 1, [("BGWeakened", 3), ("BGVulnerable", 2)], 3),
    ] {
        let mut state = fight(&[id], &[], 1);
        give_power(&mut state, "BGSadisticPower", 1);
        if weak_before > 0 {
            combat!(state, monsters)[0].powers = vec![power("BGWeakened", weak_before)];
        }
        play(&mut state, id);
        assert_eq!(combat!(state, monsters)[0].powers, after.map(|(id, amount)| power(id, amount)), "{id}");
        assert_eq!(damage(&mut state), [3 + sadistic], "{id}");
    }
}

/// `cards/BGRed/BGShockwave.java:41-44`: Vulnerable, then Weak, monster by monster. Only Weak is
/// upgraded.
#[test]
fn shockwave_order() {
    for (id, weak) in [("BGShockwave", 1), ("BGShockwave+", 2)] {
        let mut state = fight(&[id], &[], 2);
        play(&mut state, id);
        for monster in combat!(state, monsters) {
            assert_eq!(monster.powers, [power("BGVulnerable", 1), power("BGWeakened", weak)], "{id}");
        }
    }
}

// ── 8. Exhaust triggers ──

/// `powers/BGDarkEmbracePower.java:52-68`: during the turn it draws at once (`addToTop`), so
/// Second Wind isn't in the discard pile yet. While the hand is discarded at the end of the turn it
/// draws last (`addToBot`), when the rest of the hand is there to be shuffled in.
#[test]
fn dark_embrace_draws_at_once_except_at_the_end_of_the_turn() {
    let mut during = fight(&["BGSecond Wind", "BGDefend_R"], &[], 1);
    give_power(&mut during, "BGDarkEmbrace", 1);
    play(&mut during, "BGSecond Wind");
    assert!(hand(&mut during).is_empty());
    assert_eq!(ids(&*combat!(during, discard_pile)), ["BGSecond Wind"]);

    let mut at_end = fight(&["Dazed", "BGStrike_R"], &["BGDefend_R"; 5], 1);
    give_power(&mut at_end, "BGDarkEmbrace", 6);
    at_end.apply(&Action::EndTurn);
    assert_eq!(hand(&mut at_end).len(), 6, "five Defends and the Strike");
}

/// `callEndOfTurnActions` puts Burn in the card queue and `AbstractPlayer.useCard` takes it out of
/// the hand, so it is in the discard pile before the powers' `atEndOfTurn` and before the hand is
/// discarded: Runic Pyramid can't retain it.
#[test]
fn burn_leaves_the_hand_before_cards_are_retained() {
    let mut state = fight(&["BGBurn", "BGInflame"], &["BGStrike_R"; 5], 1);
    state.relics.push(Relic { id: "BGRunic Pyramid".into(), name: String::new(), counter: -1, clickable: true, pulsing: false });
    give_power(&mut state, "BGOneTurnRetain Cards", 5);
    state.apply(&Action::EndTurn);
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }), "{:?}", state.current_screen());
    assert_eq!(hand(&mut state), ["BGInflame"]);
    assert_eq!(ids(&*combat!(state, discard_pile)), ["BGBurn"]);
}

// ── No hand limit ──

/// `relics/BGBurningBlood.java:41` sets `BaseMod.MAX_HAND_SIZE` to 999.
#[test]
fn draws_work_with_more_than_ten_cards_in_hand() {
    let mut twelve = vec!["BGInflame"; 11];
    twelve.push("BGPommel Strike");
    let mut draw = fight(&twelve, &["BGDefend_R"], 1);
    play(&mut draw, "BGPommel Strike");
    assert_eq!((hand(&mut draw).len(), hand(&mut draw).pop()), (12, Some("BGDefend_R".into())));

    let mut mayhem = fight(&["BGInflame"; 12], &["BGDefend_R"], 1);
    give_power(&mut mayhem, "BGMayhemPower", 1);
    click(&mut mayhem, "BGMayhemPower");
    assert_eq!((hand(&mut mayhem).len(), *combat!(mayhem, player_block)), (12, 1));

    // The five cards of a new turn, on top of a hand that was kept.
    let mut kept = fight(&["BGRegret"; 12], &["BGDefend_R"; 5], 1);
    kept.apply(&Action::EndTurn);
    assert_eq!(hand(&mut kept).len(), 17);
}
