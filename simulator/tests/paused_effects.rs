//! Effects waiting for a sub-decision, and the actions that can be taken without answering it.
//!
//! In the mod the top panel is updated before the open screen (`AbstractDungeon.update`), so a
//! potion can be discarded on every select screen (`PotionPopUp.updateInput`). That only
//! empties the slot (`TopPanel.destroyPotion`): the action manager stays on the action that
//! opened the screen, and everything behind it keeps waiting.

use sts_simulator::effects::{Effect, HandSelectAction, ResolvedTarget};
use sts_simulator::{card_db, Action, Card, GameState, MapNodeKind, Potion, Screen};

const BLOCK: &str = "BoardGame:BGBlock Potion";
const CHAOS: &str = "BoardGame:BGDistilledChaos";
const FIRE: &str = "BoardGame:BGFire Potion";

fn potion(id: &str) -> Potion {
    Potion { id: id.into(), name: id.into() }
}

fn card(id: &str) -> Card {
    let info = card_db::lookup(id).unwrap();
    let card_type = format!("{:?}", info.card_type).to_uppercase();
    Card { id: id.into(), name: id.into(), cost: info.effective_cost(false), card_type, upgraded: false }
}

/// A run on the map, with 10 Gold and three Block Potions.
fn on_map() -> GameState {
    let mut state = GameState::new_ironclad_game(123);
    state.screen.truncate(1);
    state.waiting_effects.clear();
    state.hp = 8;
    state.gold = 10;
    state.relics.clear();
    state.potions = vec![Some(potion(BLOCK)); 3];
    state
}

/// `on_map`, in a fight with 3 energy and cards in every pile.
fn in_combat(monster_hp: &[u16]) -> GameState {
    let monsters: Vec<_> = monster_hp.iter().map(|hp| serde_json::json!({
        "id": "BGLouse", "name": "Louse", "hp": hp, "max_hp": hp, "intent": "ATTACK",
    })).collect();
    let strikes = [card("BGStrike_R"), card("BGDefend_R"), card("BGBash")];
    let mut state = on_map();
    state.push_screen(serde_json::from_value(serde_json::json!({
        "type": "combat",
        "encounter": "BoardGame:2 Louse",
        "monsters": monsters,
        "hand": strikes,
        "draw_pile": [card("BGInflame"), card("BGInflame"), card("BGInflame"), card("BGInflame")],
        "discard_pile": strikes,
        "exhaust_pile": strikes,
        "player_energy": 3,
        "turn": 1,
        "die_roll": 4,
    })).unwrap());
    state
}

/// Run `effects` from the front of the queue. The action is only there to drain it.
fn run(state: &mut GameState, effects: &[Effect]) {
    state.effect_queue.extend(effects.iter().map(|e| (e.clone(), ResolvedTarget::NoTarget)));
    state.potions.push(Some(potion(BLOCK)));
    let action = Action::DiscardPotion { slot: state.potions.len() as u8 - 1 };
    state.apply(&action);
    state.potions.pop();
}

/// Open `question` with "gain 1 Gold" waiting behind it.
fn ask(mut state: GameState, question: Effect) -> GameState {
    run(&mut state, &[question, Effect::GainGold(1)]);
    assert_eq!((state.gold, effects_left(&state)), (10, 1), "{:?}", state.current_screen());
    state
}

fn effects_left(state: &GameState) -> usize {
    assert!(state.effect_queue.is_empty(), "only a running action may have queued effects");
    state.waiting_effects.iter().map(|w| w.effects.len()).sum()
}

fn discard_potions(state: &mut GameState) {
    let before = format!("{:?}", state.screen);
    for slot in 0..3 {
        let discard = Action::DiscardPotion { slot };
        assert!(slot > 0 || state.available_actions().contains(&discard));
        state.apply(&discard);
        assert_eq!(state.potions[slot as usize], None);
        assert_eq!((state.gold, effects_left(state)), (10, 1), "the question is still open");
        assert_eq!(format!("{:?}", state.screen), before);
    }
}

/// Discarding potions leaves the question and the effects behind it alone; answering it (with
/// the first choice, as often as needed) runs them once.
fn assert_waits_for_answer(mut state: GameState) {
    let open_screens = state.screen.len();
    discard_potions(&mut state);
    while state.screen.len() == open_screens {
        let answer = state.available_actions().into_iter().next().unwrap();
        assert!(!matches!(answer, Action::DiscardPotion { .. }));
        state.apply(&answer);
    }
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
}

// ── One test per kind of screen ──

#[test]
fn grid_waits() {
    for question in [Effect::UpgradeFromDeck, Effect::PurgeFromDeckCount(2), Effect::TransformFromDeck] {
        let state = ask(on_map(), question);
        assert!(matches!(state.current_screen(), Screen::Grid { .. }));
        assert_waits_for_answer(state);
    }
}

#[test]
fn card_reward_waits() {
    let state = ask(on_map(), Effect::ChooseCardReward);
    assert!(matches!(state.current_screen(), Screen::CardReward { .. }));
    let mut skipped = state.clone();
    discard_potions(&mut skipped);
    skipped.apply(&Action::SkipCardReward);
    assert_eq!((skipped.gold, effects_left(&skipped)), (11, 0));
    assert_waits_for_answer(state);
}

#[test]
fn choice_select_waits_in_and_out_of_combat() {
    let lose_potion = Effect::ChoosePotionToLose { then: &[] };
    let state = ask(on_map(), lose_potion.clone());
    assert!(matches!(state.current_screen(), Screen::ChoiceSelect { .. }));
    assert_waits_for_answer(state);

    let state = ask(in_combat(&[5, 5]), Effect::OpenCourierChoice);
    assert!(matches!(state.current_screen(), Screen::ChoiceSelect { .. }));
    let mut state = state;
    discard_potions(&mut state);
    state.gold = 0; // the revealed relic can't be bought, so there is no second question
    let relic = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickChoice { label, .. } if label == "Courier: Relic")).unwrap();
    state.apply(&relic);
    assert_eq!((state.gold, effects_left(&state)), (1, 0));
}

#[test]
fn hand_select_waits() {
    for action in [HandSelectAction::Exhaust, HandSelectAction::Upgrade, HandSelectAction::PutOnTopOfDraw] {
        let state = ask(in_combat(&[5, 5]), Effect::SelectFromHand { min: 1, max: 1, action });
        assert!(matches!(state.current_screen(), Screen::HandSelect { .. }));
        assert_waits_for_answer(state);
    }
}

#[test]
fn discard_select_waits() {
    let state = ask(in_combat(&[5, 5]), Effect::SelectFromDiscardToDrawTop);
    assert!(matches!(state.current_screen(), Screen::DiscardSelect { .. }));
    assert_waits_for_answer(state);
}

#[test]
fn exhaust_select_waits() {
    let state = ask(in_combat(&[5, 5]), Effect::SelectFromExhaustToHand);
    assert!(matches!(state.current_screen(), Screen::ExhaustSelect { .. }));
    assert_waits_for_answer(state);
}

#[test]
fn target_select_waits() {
    let state = ask(in_combat(&[5, 5]), Effect::ApplyPowerTargetSelect { power_id: "BGWeakened", amount: 1 });
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));
    assert_waits_for_answer(state);
}

/// Whirlwind's own tick-down, disposal and `onAfterUseCard` triggers wait for the energy.
#[test]
fn x_cost_select_waits() {
    let mut state = in_combat(&[5, 5]);
    let Screen::Combat { hand, .. } = state.current_screen_mut() else { unreachable!() };
    hand[0].card = card("BGWhirlwind");
    let play = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGWhirlwind")).unwrap();
    state.apply(&play);
    assert!(matches!(state.current_screen(), Screen::XCostSelect { .. }));
    let waiting = effects_left(&state);
    assert!(waiting > 0);
    let mut discarded = state.clone();
    discarded.apply(&Action::DiscardPotion { slot: 0 });
    assert_eq!(effects_left(&discarded), waiting);
    for s in [&mut state, &mut discarded] {
        s.apply(&Action::PickChoice { label: "Spend 2".into(), choice_index: 2 });
        assert_eq!(effects_left(s), 0);
    }
    assert_eq!(format!("{:?}", state.screen), format!("{:?}", discarded.screen));
}

/// `ScryAction` ends when the whole selection is confirmed, so choosing one card to discard
/// doesn't let the next action start either.
#[test]
fn scry_waits_until_it_is_finished() {
    let mut state = ask(in_combat(&[5, 5]), Effect::Scry(3));
    assert!(matches!(state.current_screen(), Screen::ScrySelect { .. }));
    discard_potions(&mut state);
    let mut all = state.clone();
    let pick = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { .. })).unwrap();
    state.apply(&pick);
    assert!(matches!(state.current_screen(), Screen::ScrySelect { .. }));
    assert_eq!((state.gold, effects_left(&state)), (10, 1), "still scrying");
    state.apply(&Action::Proceed);
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
    all.apply(&Action::Proceed);
    assert_eq!((all.gold, effects_left(&all)), (11, 0));
}

/// `BGPlayThreeDrawnCardsAction` asks for the whole order at once, and
/// `BGDistilledChaosChoice.onChoseThisOption` only queues the first card, which is played
/// when the action queue is empty: the first pick resumes the waiting effects.
#[test]
fn distilled_chaos_order_waits_until_the_first_pick() {
    let mut state = ask(in_combat(&[5, 5]), Effect::CollectForAutoPlay);
    assert!(matches!(state.current_screen(), Screen::AutoPlaySelect { .. }));
    discard_potions(&mut state);
    let defend = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickAutoPlay { card, .. } if card.id == "BGDefend_R")).unwrap();
    state.apply(&defend);
    assert!(matches!(state.current_screen(), Screen::AutoPlaySelect { cards } if cards.len() == 2));
    assert_eq!((state.gold, effects_left(&state)), (11, 0));

    // An attack asks for its target above the cards that are left; the effects behind the
    // order wait for that answer instead.
    let mut state = ask(in_combat(&[5, 5]), Effect::CollectForAutoPlay);
    let strike = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickAutoPlay { card, .. } if card.id == "BGStrike_R")).unwrap();
    state.apply(&strike);
    assert!(matches!(state.current_screen(), Screen::TargetSelect { .. }));
    discard_potions(&mut state);
    let target = state.available_actions().into_iter().next().unwrap();
    state.apply(&target);
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
}

/// Claiming one reward leaves the screen open, so it doesn't resume what waits for the screen.
#[test]
fn reward_screen_waits_for_every_reward() {
    let mut state = ask(on_map(), Effect::OpenPotionRewards { count: 2 });
    discard_potions(&mut state);
    let mut left = state.clone();
    for gold in [10, 11] {
        assert!(matches!(state.current_screen(), Screen::CombatRewards { .. }));
        let claim = state.available_actions().into_iter()
            .find(|a| matches!(a, Action::TakeReward { .. })).unwrap();
        state.apply(&claim);
        assert_eq!(state.gold, gold);
    }
    assert_eq!(effects_left(&state), 0);
    left.apply(&Action::Proceed);
    assert_eq!((left.gold, effects_left(&left)), (11, 0));
}

/// A question asked by a reward is answered on its own: the rewards under it are still open.
#[test]
fn question_inside_a_reward_screen_resumes_only_its_own_effects() {
    let mut state = ask(on_map(), Effect::OpenTinyHouseRewards);
    let height = state.screen.len();
    let Screen::CombatRewards { rewards, .. } = state.current_screen() else { panic!("no rewards") };
    let upgrade = rewards.iter().position(|r| r.reward_type == "UPGRADE_CARD").unwrap() as u8;
    let claim = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeReward { choice_index, .. } if *choice_index == upgrade)).unwrap();
    state.apply(&claim);
    assert!(matches!(state.current_screen(), Screen::Grid { .. }));
    discard_potions(&mut state);
    let pick = state.available_actions().into_iter().next().unwrap();
    state.apply(&pick);
    assert_eq!(state.screen.len(), height);
    assert_eq!((state.gold, effects_left(&state)), (10, 1), "the rewards are still open");
    state.apply(&Action::Proceed);
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
}

// ── The fight or the run ends while effects wait ──

/// `EntropicBrewPotionButton`: an existing potion can be used while the bought one is pending.
fn pending_courier_potion(monster_hp: u16) -> GameState {
    let mut state = in_combat(&[monster_hp]);
    state.potions[0] = Some(potion(FIRE));
    let state = ask(state, Effect::PendingCourierPotion(potion(BLOCK)));
    assert!(matches!(state.current_screen(), Screen::CombatRewards { .. }));
    state
}

#[test]
fn using_a_potion_leaves_the_pending_potion_waiting() {
    let mut state = pending_courier_potion(20);
    let before = state.fight_progress();
    state.apply(&Action::UsePotion { slot: 0, label: FIRE.into() });
    assert!(state.fight_progress() > before);
    assert_eq!((state.gold, effects_left(&state)), (10, 1));
    state.apply(&Action::Proceed);
    assert!(matches!(state.current_screen(), Screen::Combat { .. }));
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
}

/// `GameActionManager.clearPostCombatActions` drops what was still queued when the fight ends
/// (apart from healing, block, damage and card disposal, which the simulator drops as well).
#[test]
fn winning_the_fight_drops_waiting_effects() {
    let mut state = pending_courier_potion(1);
    state.apply(&Action::UsePotion { slot: 0, label: FIRE.into() });
    assert!(state.active_combat().is_none());
    assert!(matches!(state.current_screen(), Screen::CombatRewards { .. }));
    assert_eq!((state.gold, effects_left(&state)), (10, 0));
    state.apply(&Action::Proceed);
    assert!(matches!(state.current_screen(), Screen::Map { .. }));
    assert_eq!((state.gold, effects_left(&state)), (10, 0));
}

#[test]
fn dying_drops_waiting_effects_in_and_out_of_combat() {
    let hand_select = Effect::SelectFromHand { min: 1, max: 1, action: HandSelectAction::Exhaust };
    for mut state in [ask(on_map(), Effect::UpgradeFromDeck), ask(in_combat(&[5, 5]), hand_select)] {
        run(&mut state, &[Effect::LoseHP(99), Effect::GainGold(5)]);
        assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
        assert_eq!((state.gold, effects_left(&state)), (10, 0));
        assert_eq!(state.available_actions(), [Action::Proceed]);
    }
}

/// `BGPlayThreeDrawnCardsAction.update` asks nothing if no card was drawn, so nothing waits.
#[test]
fn distilled_chaos_without_cards_pauses_nothing() {
    let mut state = in_combat(&[5, 5]);
    let Screen::Combat { hand, .. } = state.current_screen_mut() else { unreachable!() };
    hand.clear();
    run(&mut state, &[Effect::CollectForAutoPlay, Effect::GainGold(1)]);
    assert!(matches!(state.current_screen(), Screen::Combat { .. }));
    assert_eq!((state.gold, effects_left(&state)), (11, 0));
}

// ── Copies of a paused state ──

#[test]
fn waiting_effects_survive_json() {
    let hand_select = Effect::SelectFromHand { min: 1, max: 1, action: HandSelectAction::Exhaust };
    for state in [ask(on_map(), Effect::UpgradeFromDeck), ask(in_combat(&[5, 5]), hand_select)] {
        let restored = GameState::from_json(&state.to_json_with_stack().unwrap()).unwrap();
        assert_eq!(restored.waiting_effects, state.waiting_effects);
        assert_waits_for_answer(restored);
    }
}

#[test]
fn dropping_screens_drops_what_waits_for_them() {
    let state = ask(in_combat(&[5, 5]), Effect::SelectFromDiscardToDrawTop);
    let fight = state.without_combat_subscreens();
    assert_eq!(effects_left(&fight), 0);
    fight.available_actions();
    let after = state.post_combat_state(5).unwrap();
    assert_eq!((after.gold, effects_left(&after)), (10, 0));
}

/// Random play: between actions nothing is queued, and effects wait only for open screens.
#[test]
fn nothing_is_queued_between_actions() {
    let mut paused = 0;
    for seed in 0..150 {
        let mut state = GameState::new_ironclad_game(seed);
        let mut rng = sts_simulator::Rng::from_seed(seed);
        (state.hp, state.max_hp) = (60, 60);
        state.potions = [CHAOS, FIRE, "BoardGame:BGElixirPotion"].map(|id| Some(potion(id))).to_vec();
        for _ in 0..600 {
            if matches!(state.current_screen(), Screen::GameOver { .. }) {
                break;
            }
            let actions = state.available_actions();
            let action = &actions[rng.gen_range(actions.len() as u64) as usize];
            state.apply(action);
            if matches!(action, Action::TravelTo { kind: MapNodeKind::Shop, .. }) {
                state.gold += 10;
            }
            let left = effects_left(&state);
            paused += usize::from(left > 0);
            let heights: Vec<usize> = state.waiting_effects.iter().map(|w| w.screen_height).collect();
            assert!(heights.is_sorted() && heights.iter().all(|&h| h <= state.screen.len()), "{action:?}");
            assert!(left == 0 || !matches!(
                state.current_screen(), Screen::Map { .. } | Screen::Combat { .. } | Screen::GameOver { .. }
            ), "{action:?}");
        }
    }
    assert!(paused > 100, "{paused}");
}
