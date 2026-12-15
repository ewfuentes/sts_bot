//! The 22 colorless cards. Each test cites the Java it was derived from, under `BoardGame/`.
//! Cards are in `cards/BGColorless/` and powers in `powers/` unless another path is given.

use sts_simulator::pool::Pool;
use sts_simulator::{
    card_db, ActMap, Action, Card, GameState, MapNode, MapNodeKind, Potion, Relic, Screen,
};

// ── Helpers ──

/// A card by ID, with a trailing `+` if it is upgraded.
fn card(id: &str) -> Card {
    match id.strip_suffix('+') {
        Some(base) => card_db::new_card(base, true),
        None => card_db::new_card(id, false),
    }
}

/// A Cultist with 50 HP whose shown move deals `damage` (None for no attack).
fn monster(damage: Option<i16>) -> serde_json::Value {
    serde_json::json!({
        "id": "BGCultist", "name": "Cultist", "hp": 50, "max_hp": 50, "block": 0,
        "intent": if damage.is_some() { "ATTACK" } else { "BUFF" }, "damage": damage, "hits": 1,
    })
}

/// A fight on turn 2 with 3 Energy, the die locked on 1 and `monsters` Cultists.
fn fight(hand: &[&str], draw: &[&str], monsters: usize) -> GameState {
    fight_with(hand, draw, &vec![monster(Some(1)); monsters])
}

fn fight_with(hand: &[&str], draw: &[&str], monsters: &[serde_json::Value]) -> GameState {
    let cards = |ids: &[&str]| ids.iter().map(|id| card(id)).collect::<Vec<_>>();
    let state = serde_json::json!({
        "hp": 200, "max_hp": 200, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [], "relics": [{"id": "BoardGame:BurningBlood", "name": "Burning Blood"}],
        "potions": [null, null],
        "screen": {
            "type": "combat", "encounter": "test", "monsters": monsters,
            "hand": cards(hand), "draw_pile": cards(draw), "player_energy": 3,
            "die_roll": 1, "turn": 2,
        }
    });
    GameState::from_json(&state.to_string()).unwrap()
}

macro_rules! combat_field {
    ($state:expr, $field:ident) => {
        match $state.active_combat().expect("in combat") {
            Screen::Combat { $field, .. } => $field.clone(),
            _ => unreachable!(),
        }
    };
}

macro_rules! set_combat {
    ($state:expr, $field:ident = $value:expr) => {
        match $state.screen.last_mut().unwrap() {
            Screen::Combat { $field, .. } => *$field = $value,
            other => panic!("expected combat, got {other:?}"),
        }
    };
}

fn ids(cards: &[Card]) -> Vec<String> {
    cards.iter().map(|c| format!("{}{}", c.id, if c.upgraded { "+" } else { "" })).collect()
}

fn hand(state: &GameState) -> Vec<String> {
    ids(&combat_field!(state, hand).into_iter().map(|hc| hc.card).collect::<Vec<_>>())
}

fn exhausted(state: &GameState) -> Vec<String> {
    ids(&combat_field!(state, exhaust_pile))
}

fn discarded(state: &GameState) -> Vec<String> {
    ids(&combat_field!(state, discard_pile))
}

/// Damage dealt so far to each monster.
fn damage(state: &GameState) -> Vec<u16> {
    combat_field!(state, monsters).iter().map(|m| 50 - m.hp).collect()
}

fn power(state: &GameState, id: &str) -> Option<i32> {
    combat_field!(state, player_powers).iter().find(|p| p.id == id).map(|p| p.amount)
}

fn monster_power(state: &GameState, monster: usize, id: &str) -> i32 {
    combat_field!(state, monsters)[monster].powers.iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

fn block(state: &GameState) -> u16 {
    combat_field!(state, player_block)
}

fn energy(state: &GameState) -> u8 {
    combat_field!(state, player_energy)
}

fn give_power(state: &mut GameState, id: &str, amount: i32) {
    match state.screen.last_mut().unwrap() {
        Screen::Combat { player_powers, .. } => {
            player_powers.push(sts_simulator::Power { id: id.into(), amount });
        }
        other => panic!("expected combat, got {other:?}"),
    }
}

fn give_relic(state: &mut GameState, id: &str) {
    state.relics.push(Relic {
        id: id.into(), name: id.into(), counter: -1, clickable: false, pulsing: false,
    });
}

/// The action that plays this card, on the first monster if it needs a target.
fn play_action(state: &GameState, id: &str) -> Option<Action> {
    let wanted = card(id);
    state.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index, .. }
            if *card == wanted && target_index.unwrap_or(0) == 0)
    })
}

fn play(state: &mut GameState, id: &str) {
    let action = play_action(state, id).unwrap_or_else(|| panic!("{id} can't be played"));
    state.apply(&action);
}

/// Play `id` alone from a fresh fight and return the result.
fn played(id: &str, rest_of_hand: &[&str], draw: &[&str], monsters: usize) -> GameState {
    let mut state = fight(&[&[id], rest_of_hand].concat(), draw, monsters);
    play(&mut state, id);
    state
}

fn pick_from_hand(state: &mut GameState, id: &str) {
    let wanted = card(id);
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickHandCard { card, .. } if *card == wanted))
        .unwrap_or_else(|| panic!("{id} is not on offer in {:?}", state.current_screen()));
    state.apply(&action);
}

fn click(state: &mut GameState, power: &str) {
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::UsePower { power_id, .. } if power_id == power))
        .unwrap_or_else(|| panic!("{power} can't be clicked"));
    state.apply(&action);
}

fn can_click(state: &GameState, power: &str) -> bool {
    state.available_actions().iter().any(|a| matches!(a, Action::UsePower { power_id, .. } if power_id == power))
}

// ── The deck ──

/// `dungeons/AbstractBGDungeon.java:229-240`: one of each colorless card that is neither a
/// Status nor Special. Rarities from each card's constructor.
#[test]
fn the_colorless_deck_holds_22_cards() {
    let rares = ["BGApotheosis", "BGHandOfGreed", "BGMaster of Strategy", "BGMayhem", "BGThe Bomb"];
    let uncommons = [
        "BGBlind", "BGDarkShackles", "BGDramatic Entrance", "BGFinesse", "BGFlash of Steel",
        "BGGhostly", "BGGood Instincts", "BGImpatience", "BGMadness", "BGMind Blast", "BGPanacea",
        "BGPanache", "BGPurity", "BGSadistic Nature", "BGSwift Strike", "BGThinking Ahead", "BGTrip",
    ];
    let mut expected: Vec<&str> = rares.iter().chain(&uncommons).copied().collect();
    expected.sort();
    assert_eq!(expected.len(), 22);

    let state = GameState::new_ironclad_game(3);
    let pools = state.reward_pools.as_ref().unwrap();
    let mut deck = pools.colorless_deck.contents();
    deck.sort();
    assert_eq!(deck, expected);
    let mut all = card_db::colorless_card_ids();
    all.sort();
    assert_eq!(all, expected);
    for id in expected {
        let rarity = card_db::lookup(id).unwrap().rarity;
        let rare = rares.contains(&id);
        assert_eq!(rarity, if rare { card_db::CardRarity::Rare } else { card_db::CardRarity::Uncommon }, "{id}");
        assert!(!pools.card_deck.contents().contains(&id) && !pools.rare_deck.contents().contains(&id));
    }
}

// ── Plain attacks and skills ──

/// `BGSwiftStrike.java`, `BGFlashOfSteel.java`, `BGFinesse.java`, `BGGoodInstincts.java`: the
/// upgrades of Flash of Steel and Finesse only take Exhaust away.
#[test]
fn small_attacks_and_blocks() {
    for (id, dealt, blocked, drawn, exhausts) in [
        ("BGSwift Strike", 1, 0, 0, false),
        ("BGSwift Strike+", 2, 0, 0, false),
        ("BGFlash of Steel", 1, 0, 1, true),
        ("BGFlash of Steel+", 1, 0, 1, false),
        ("BGFinesse", 0, 1, 1, true),
        ("BGFinesse+", 0, 1, 1, false),
        ("BGGood Instincts", 0, 1, 0, false),
        ("BGGood Instincts+", 0, 2, 0, false),
    ] {
        let state = played(id, &[], &["BGInflame", "BGInflame"], 1);
        assert_eq!((damage(&state)[0], block(&state), hand(&state).len()), (dealt, blocked, drawn), "{id}");
        assert_eq!(energy(&state), 3, "{id}");
        let pile = if exhausts { exhausted(&state) } else { discarded(&state) };
        assert_eq!(pile, [id], "{id}");
    }
}

/// `BGBlind.java:24-44`, `BGTrip.java:21-61`: one target, also when upgraded.
#[test]
fn blind_and_trip() {
    for (id, power, amount, cost) in [
        ("BGBlind", "BGWeakened", 1, 0),
        ("BGBlind+", "BGWeakened", 2, 0),
        ("BGTrip", "BGVulnerable", 2, 2),
        ("BGTrip+", "BGVulnerable", 3, 2),
    ] {
        let state = played(id, &[], &[], 2);
        assert_eq!([0, 1].map(|m| monster_power(&state, m, power)), [amount, 0], "{id}");
        assert_eq!(energy(&state), 3 - cost, "{id}");
        assert_eq!(exhausted(&state), [id]);
    }
}

/// `BGDramaticEntrance.java:20-70`: +1/+3 base damage while `GameActionManager.turn == 1`.
#[test]
fn dramatic_entrance() {
    for (id, turn_number, dealt) in [
        ("BGDramatic Entrance", 1, 3),
        ("BGDramatic Entrance", 2, 2),
        ("BGDramatic Entrance+", 1, 5),
        ("BGDramatic Entrance+", 2, 2),
    ] {
        let mut state = fight(&[id], &[], 2);
        set_combat!(state, turn = turn_number);
        play(&mut state, id);
        assert_eq!(damage(&state), [dealt; 2], "{id} on turn {turn_number}");
        assert_eq!(exhausted(&state), [id]);
    }
    // It is base damage, so Strength adds to it.
    let mut strong = fight(&["BGDramatic Entrance"], &[], 2);
    give_power(&mut strong, "Strength", 2);
    play(&mut strong, "BGDramatic Entrance");
    assert_eq!(damage(&strong), [4; 2]);
}

/// `BGHandOfGreed.java:26-67`: +3/+5 base damage with 10 or more Gold.
#[test]
fn hand_of_greed() {
    for (id, gold, dealt) in [
        ("BGHandOfGreed", 9, 4),
        ("BGHandOfGreed", 10, 7),
        ("BGHandOfGreed+", 9, 4),
        ("BGHandOfGreed+", 10, 9),
    ] {
        let mut state = fight(&[id], &[], 1);
        state.gold = gold;
        play(&mut state, id);
        assert_eq!(damage(&state), [dealt], "{id} with {gold} Gold");
        assert_eq!((energy(&state), state.gold), (1, gold));
        assert_eq!(discarded(&state), [id]);
    }
}

/// `BGMasterOfStrategy.java`.
#[test]
fn master_of_strategy() {
    for (id, drawn) in [("BGMaster of Strategy", 3), ("BGMaster of Strategy+", 4)] {
        let state = played(id, &[], &["BGInflame"; 6], 1);
        assert_eq!(hand(&state).len(), drawn, "{id}");
        assert_eq!(exhausted(&state), [id]);
    }
}

/// `BGMindBlast.java:45-52`: the cards in hand without itself, +1 if upgraded.
#[test]
fn mind_blast() {
    for (id, others, dealt) in [
        ("BGMind Blast", 0, 0),
        ("BGMind Blast", 3, 3),
        ("BGMind Blast+", 0, 1),
        ("BGMind Blast+", 3, 4),
    ] {
        let state = played(id, &vec!["BGInflame"; others], &[], 1);
        assert_eq!(damage(&state), [dealt], "{id} with {others} others");
        assert_eq!(energy(&state), 1);
    }
}

/// `BGImpatience.java:36` -> `ConditionalDrawAction`, which looks at the hand as it runs.
#[test]
fn impatience() {
    for (id, drawn) in [("BGImpatience", 2), ("BGImpatience+", 3)] {
        let draw = ["BGInflame"; 5];
        let state = played(id, &["BGDefend_R", "BGInflame"], &draw, 1);
        assert_eq!(hand(&state).len(), 2 + drawn, "{id}");
        assert_eq!(discarded(&state), [id], "doesn't exhaust");
        assert_eq!(hand(&played(id, &["BGStrike_R"], &draw, 1)), ["BGStrike_R"], "{id}");
        assert_eq!(hand(&played(id, &[], &draw, 1)).len(), drawn, "{id}: an empty hand has no Attack");
    }
}

/// `BGPurity.java:36`: `ExhaustAction(3/5, false, anyNumber = true, canPickZero = true)`.
#[test]
fn purity() {
    let others = ["BGStrike_R", "BGDefend_R", "BGInflame", "BGBash", "BGAnger", "BGCleave"];
    for (id, max) in [("BGPurity", 3), ("BGPurity+", 5)] {
        let mut state = played(id, &others, &[], 1);
        let mut none = state.clone();
        none.apply(&Action::Skip);
        assert_eq!((exhausted(&none), hand(&none).len()), (vec![id.to_string()], 6), "{id}: none is fine");
        for other in &others[..max] {
            assert!(state.available_actions().contains(&Action::Skip), "{id}: any number");
            pick_from_hand(&mut state, other);
        }
        if matches!(state.current_screen(), Screen::HandSelect { .. }) {
            assert_eq!(state.available_actions(), [Action::Skip], "{id}: at most {max}");
            state.apply(&Action::Skip);
        }
        assert_eq!(hand(&state), others[max..], "{id}");
        assert_eq!(exhausted(&state).len(), max + 1);
    }
}

/// `BGThinkingAhead.java:38-41`: the hand is checked while the card is still in it, so a card
/// always goes back when it is played from the hand.
#[test]
fn thinking_ahead() {
    for (id, drawn) in [("BGThinking Ahead", 2), ("BGThinking Ahead+", 3)] {
        let mut state = played(id, &["BGBash"], &["BGInflame"; 5], 1);
        assert_eq!(hand(&state).len(), 1 + drawn, "{id}");
        pick_from_hand(&mut state, "BGBash");
        assert_eq!(hand(&state), vec!["BGInflame"; drawn]);
        assert_eq!(combat_field!(state, draw_pile).last().unwrap().id, "BGBash", "{id}: on top");
        assert_eq!(exhausted(&state), [id]);
    }

    // Alone in the hand, with one card to draw: that card goes back.
    let mut alone = played("BGThinking Ahead", &[], &["BGBash"], 1);
    if matches!(alone.current_screen(), Screen::HandSelect { .. }) {
        pick_from_hand(&mut alone, "BGBash");
    }
    assert_eq!(hand(&alone), Vec::<String>::new());
    assert_eq!(ids(&combat_field!(alone, draw_pile)), ["BGBash"]);
}

/// `BGThinkingAhead.java:39`: `BGBurstPower` moves the card out of the hand before its copy is
/// used, so with no other card in hand the first copy doesn't put one back.
#[test]
fn thinking_ahead_repeated_from_an_otherwise_empty_hand() {
    let mut state = fight(&["BGThinking Ahead"], &["BGInflame"; 6], 1);
    give_power(&mut state, "BGBurst", 1);
    play(&mut state, "BGThinking Ahead");
    // The first copy draws 2 without putting one back; the second then sees them in hand.
    assert!(matches!(state.current_screen(), Screen::HandSelect { .. }));
    assert_eq!(hand(&state).len(), 4);
    pick_from_hand(&mut state, "BGInflame");
    assert_eq!(hand(&state).len(), 3);
}

/// `BGPanacea.java:20-40`: removes the player's own Weak and Vulnerable. The upgrade only
/// changes the text, and both versions retain.
#[test]
fn panacea() {
    for id in ["BGPanacea", "BGPanacea+"] {
        let mut state = fight(&[id, "BGBash"], &["BGInflame"; 5], 1);
        give_power(&mut state, "BGWeakened", 2);
        give_power(&mut state, "BGVulnerable", 1);
        let mut kept = state.clone();
        play(&mut state, id);
        assert_eq!((power(&state, "BGWeakened"), power(&state, "BGVulnerable")), (None, None));
        assert_eq!(exhausted(&state), [id]);

        kept.apply(&Action::EndTurn);
        assert!(hand(&kept).contains(&id.to_string()), "{id} retains");
        assert_eq!(discarded(&kept), ["BGBash"]);
    }
}

// ── Dark Shackles ──

/// `actions/BGDarkShacklesAction.java`: once for each living monster whose move has
/// `getIntentBaseDmg() >= 0`, so an attack for 0 counts.
#[test]
fn dark_shackles() {
    for (id, per_attacker) in [("BGDarkShackles", 2), ("BGDarkShackles+", 3)] {
        let mut dead = monster(Some(3));
        dead["hp"] = 0.into();
        dead["state"] = "dead".into();
        let mut state = fight_with(&[id], &[], &[monster(Some(2)), monster(None), monster(Some(0)), dead]);
        play(&mut state, id);
        assert_eq!(block(&state), 2 * per_attacker, "{id}");
        assert_eq!(exhausted(&state), [id]);
    }
    // One GainBlockAction for each, so Juggernaut triggers twice.
    let mut state = fight(&["BGDarkShackles"], &[], 2);
    give_power(&mut state, "BGJuggernaut", 1);
    play(&mut state, "BGDarkShackles");
    while let Some(target) = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickTarget { target_index: 0, .. }))
    {
        state.apply(&target);
    }
    assert_eq!((damage(&state), block(&state)), (vec![2, 0], 4));
}

// ── Apparition ──

/// `BGApparition.java:20-45`, `BGInvinciblePlayerPower`: as Ghost in a Jar. The amount starts at
/// 0 if the player already took damage this turn, and a second copy adds nothing.
#[test]
fn apparition() {
    for id in ["BGGhostly", "BGGhostly+"] {
        let mut state = fight(&[id, id], &[], 1);
        play(&mut state, id);
        assert_eq!((power(&state, "BGIntangible"), energy(&state)), (Some(1), 2), "{id}");
        play(&mut state, id);
        assert_eq!(power(&state, "BGIntangible"), Some(1), "{id} twice");
        assert_eq!(exhausted(&state), [id, id]);

        let mut hurt = fight(&[id], &[], 1);
        set_combat!(hurt, took_damage_this_turn = true);
        play(&mut hurt, id);
        assert_eq!(power(&hurt, "BGIntangible"), Some(0), "{id} after damage");
    }
}

/// `BGApparition.java:33-40`: the upgrade isn't Ethereal.
#[test]
fn only_the_base_apparition_is_ethereal() {
    let mut state = fight(&["BGGhostly", "BGGhostly+"], &["BGInflame"; 5], 1);
    state.apply(&Action::EndTurn);
    assert_eq!(exhausted(&state), ["BGGhostly"]);
    assert_eq!(discarded(&state), ["BGGhostly+"]);
}

// ── Apotheosis ──

/// `BGApotheosisPower.java:53-105`: base damage and Block of the starter Strikes and Defends.
#[test]
fn apotheosis() {
    for (id, cost) in [("BGApotheosis", 2), ("BGApotheosis+", 1)] {
        for (other, dealt, blocked) in [
            ("BGStrike_R", 2, 0), ("BGStrike_R+", 3, 0), ("BGDefend_R", 0, 2), ("BGDefend_R+", 0, 3),
            // Not tagged STARTER_STRIKE or STARTER_DEFEND.
            ("BGSwift Strike", 1, 0), ("BGFinesse", 0, 1), ("BGPommel Strike", 2, 0),
        ] {
            let mut state = played(id, &[other], &[], 1);
            assert_eq!(energy(&state), 3 - cost);
            assert_eq!((discarded(&state), exhausted(&state)), (vec![], vec![]), "a Power leaves play");
            play(&mut state, other);
            assert_eq!((damage(&state)[0], block(&state)), (dealt, blocked), "{other}");
        }
    }
}

/// `BGApotheosis.java:37` applies the power with stack amount 0, so a second copy does nothing.
#[test]
fn apotheosis_does_not_stack() {
    let mut state = played("BGApotheosis+", &["BGApotheosis+", "BGStrike_R"], &[], 1);
    play(&mut state, "BGApotheosis+");
    play(&mut state, "BGStrike_R");
    assert_eq!(damage(&state), [2]);
}

/// The bonus is part of the base damage, so Vulnerable doubles it, and it doesn't outlive the
/// fight (the cards in combat are copies).
#[test]
fn apotheosis_is_base_damage_and_ends_with_the_fight() {
    let mut state = fight(&["BGTrip", "BGApotheosis+", "BGStrike_R"], &[], 1);
    set_combat!(state, player_energy = 4);
    state.deck = vec![card("BGStrike_R")];
    play(&mut state, "BGTrip");
    play(&mut state, "BGApotheosis+");
    play(&mut state, "BGStrike_R");
    assert_eq!(damage(&state), [4]);
    assert_eq!(state.deck, [card("BGStrike_R")]);
}

// ── Madness ──

/// `BGFreeCardPower.java`: the next card is free, whatever it costs. Upgraded Madness retains
/// (`BGMadness.java:46`).
#[test]
fn madness() {
    for id in ["BGMadness", "BGMadness+"] {
        let mut state = fight(&[id, "BGBash", "BGStrike_R"], &["BGInflame"; 5], 1);
        let mut kept = state.clone();
        set_combat!(state, player_energy = 1);
        assert_eq!(play_action(&state, "BGBash"), None);
        play(&mut state, id);
        assert_eq!(power(&state, "BGFreeCardPower"), Some(1), "Madness doesn't use itself up");
        assert_eq!(exhausted(&state), [id]);
        play(&mut state, "BGBash");
        assert_eq!((energy(&state), power(&state, "BGFreeCardPower")), (1, None));
        play(&mut state, "BGStrike_R");
        assert_eq!(energy(&state), 0);

        kept.apply(&Action::EndTurn);
        assert_eq!(hand(&kept).contains(&id.to_string()), id == "BGMadness+", "{id}");
    }
}

/// `BGFreeCardPower.stackPower` caps it at 1; `atEndOfTurn` removes it.
#[test]
fn madness_is_capped_and_lasts_one_turn() {
    let mut state = fight(&["BGMadness", "BGMadness", "BGBash"], &["BGInflame"; 5], 1);
    play(&mut state, "BGMadness");
    // With Burst, the first copy of the second Madness has purgeOnUse: it uses nothing up and
    // stacks to the cap. The other copy uses that up and then applies its own.
    give_power(&mut state, "BGBurst", 1);
    play(&mut state, "BGMadness");
    assert_eq!(power(&state, "BGFreeCardPower"), Some(1));
    let mut ended = state.clone();
    play(&mut state, "BGBash");
    assert_eq!((energy(&state), power(&state, "BGFreeCardPower")), (3, None), "only one free card");

    ended.apply(&Action::EndTurn);
    assert_eq!(power(&ended, "BGFreeCardPower"), None);
}

/// `actions/BGXCostCardAction.java:44`: a free X-cost card is played for X = 0.
#[test]
fn madness_and_x_cost_cards() {
    let mut state = fight(&["BGMadness", "BGWhirlwind"], &[], 2);
    play(&mut state, "BGMadness");
    play(&mut state, "BGWhirlwind");
    assert!(matches!(state.current_screen(), Screen::Combat { .. }), "no Energy choice");
    assert_eq!((energy(&state), damage(&state), power(&state, "BGFreeCardPower")), (3, vec![0, 0], None));
}

/// `BGFreeCardPower.java:66`: Double Tap's first copy has `purgeOnUse`, so only the second,
/// which costs nothing anyway, uses Madness up.
#[test]
fn madness_and_double_tap() {
    let mut state = fight(&["BGMadness", "BGStrike_R", "BGBash"], &[], 1);
    give_power(&mut state, "BGDoubleAttack", 1);
    play(&mut state, "BGMadness");
    play(&mut state, "BGStrike_R");
    assert_eq!((damage(&state), energy(&state)), (vec![2], 3));
    assert_eq!(power(&state, "BGFreeCardPower"), None);
    play(&mut state, "BGBash");
    assert_eq!(energy(&state), 1);
}

// ── Sadistic Nature ──

/// `BGSadisticPower.onApplyPower`: damage for each Weak or Vulnerable the player applies to a
/// monster, as Thorns damage.
#[test]
fn sadistic_nature() {
    for (id, per_stack) in [("BGSadistic Nature", 1), ("BGSadistic Nature+", 2)] {
        let mut state = played(id, &["BGTrip", "BGBlind+"], &[], 2);
        give_power(&mut state, "Strength", 5);
        play(&mut state, "BGTrip");
        assert_eq!(damage(&state), [2 * per_stack, 0], "{id}: not affected by Strength or Vulnerable");
        play(&mut state, "BGBlind+");
        assert_eq!(damage(&state), [4 * per_stack, 0], "{id}");
    }
    let mut both = played("BGSadistic Nature", &["BGSadistic Nature+", "BGBlind"], &[], 1);
    play(&mut both, "BGSadistic Nature+");
    play(&mut both, "BGBlind");
    assert_eq!(damage(&both), [3], "1 + 2 stack");
}

/// All-enemy cards and potions count; other powers, and powers a monster applies, don't.
#[test]
fn what_triggers_sadistic_nature() {
    // BGShockwave.java: 1 Weak and 1 Vulnerable on each monster.
    let mut shock = fight(&["BGShockwave"], &[], 2);
    give_power(&mut shock, "BGSadisticPower", 1);
    play(&mut shock, "BGShockwave");
    assert_eq!(damage(&shock), [2, 2]);

    // potions/BGWeakPotion.java: 2 Weak on one monster.
    let mut weak = fight(&[], &[], 2);
    give_power(&mut weak, "BGSadisticPower", 1);
    weak.potions[0] = Some(Potion { id: "BoardGame:BGWeak Potion".into(), name: "Weak Potion".into() });
    weak.apply(&Action::UsePotion { slot: 0, label: "Weak Potion".into() });
    weak.apply(&weak.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickTarget { target_index: 1, .. }))
        .expect("a target"));
    assert_eq!(damage(&weak), [0, 2]);

    // Strength on the player and Doubt's Weak on the player.
    let mut own = fight(&["BGInflame", "BGDoubt"], &["BGDefend_R"; 5], 1);
    give_power(&mut own, "BGSadisticPower", 1);
    play(&mut own, "BGInflame");
    own.apply(&Action::EndTurn);
    assert_eq!(damage(&own), [0]);
}

/// The trigger fires as the power is applied (`ApplyPowerAction.update`), and its damage is queued
/// behind what the card has already queued.
#[test]
fn sadistic_damage_can_end_the_fight() {
    let mut dying = monster(Some(1));
    dying["hp"] = 2.into();
    let mut state = fight_with(&["BGTrip"], &[], &[dying]);
    give_power(&mut state, "BGSadisticPower", 1);
    play(&mut state, "BGTrip");
    assert!(state.active_combat().is_none(), "{:?}", state.current_screen());
}

// ── Panache ──

/// `BGPanachePower.java:60-66`: 3/5 to every monster if the hand is empty at the end of the turn.
/// A second copy adds its damage.
#[test]
fn panache() {
    for (cards, dealt) in [(&["BGPanache"][..], 3), (&["BGPanache+"], 5), (&["BGPanache", "BGPanache+"], 8)] {
        let mut state = fight(cards, &["BGInflame"; 10], 2);
        for id in cards {
            play(&mut state, id);
        }
        give_power(&mut state, "Strength", 3);
        state.apply(&Action::EndTurn);
        assert_eq!(damage(&state), [dealt; 2], "{cards:?}: Strength doesn't add");
    }
}

/// `atEndOfTurnPreEndTurnCards` runs while Ethereal and retained cards are still in the hand.
#[test]
fn panache_counts_every_card_in_hand() {
    for other in ["BGGhostly", "BGPanacea", "BGBash"] {
        let mut state = played("BGPanache", &[other], &["BGInflame"; 10], 1);
        state.apply(&Action::EndTurn);
        assert_eq!(damage(&state), [0], "{other}");
    }
}

// ── The Bomb ──

/// `BGTheBombPower.java`: goes off at the end of the third turn, then the card is exhausted.
#[test]
fn the_bomb() {
    for (id, power_id, dealt) in [("BGThe Bomb", "BGTheBomb", 10), ("BGThe Bomb+", "BGTheBomb+", 12)] {
        let mut state = played(id, &[], &["BGInflame"; 20], 2);
        assert_eq!((power(&state, power_id), energy(&state)), (Some(3), 1));
        give_power(&mut state, "FeelNoPain", 2);
        give_power(&mut state, "Barricade", 1);
        for left in [Some(2), Some(1)] {
            state.apply(&Action::EndTurn);
            assert_eq!((power(&state, power_id), damage(&state)), (left, vec![0, 0]), "{id}");
            assert_eq!((exhausted(&state).len(), block(&state)), (0, 0));
        }
        state.apply(&Action::EndTurn);
        assert_eq!((power(&state, power_id), damage(&state)), (None, vec![dealt; 2]), "{id}");
        assert_eq!(exhausted(&state), [id]);
        assert!(!discarded(&state).contains(&id.to_string()));
    }
}

/// `BGTheBombPower.java:33-36`: every Bomb has its own ID, so they count down separately.
#[test]
fn each_bomb_has_its_own_countdown() {
    let mut state = played("BGThe Bomb", &[], &["BGInflame"; 20], 1);
    let bombs = |s: &GameState| -> Vec<i32> {
        combat_field!(s, player_powers).iter().filter(|p| p.id == "BGTheBomb").map(|p| p.amount).collect()
    };
    state.apply(&Action::EndTurn);
    match state.screen.last_mut().unwrap() {
        Screen::Combat { hand, player_energy, .. } => {
            *player_energy = 4;
            hand.clear();
            for _ in 0..2 {
                hand.push(sts_simulator::HandCard { card: card("BGThe Bomb"), cost_override: None });
            }
        }
        _ => unreachable!(),
    }
    play(&mut state, "BGThe Bomb");
    play(&mut state, "BGThe Bomb");
    assert_eq!(bombs(&state), [2, 3, 3]);
    state.apply(&Action::EndTurn);
    assert_eq!((bombs(&state), damage(&state)), (vec![1, 2, 2], vec![0]));
    state.apply(&Action::EndTurn);
    assert_eq!((bombs(&state), damage(&state)), (vec![1, 1], vec![10]));
    state.apply(&Action::EndTurn);
    assert_eq!((bombs(&state), damage(&state)), (vec![], vec![30]));
    assert_eq!(exhausted(&state), ["BGThe Bomb"; 3]);
}

// ── Mayhem ──

/// `BGMayhemPower.java`, `AbstractBGPower.java`: once each turn, when the player clicks it or as
/// the turn ends, it draws a card and plays it for free.
#[test]
fn mayhem() {
    for (id, cost) in [("BGMayhem", 2), ("BGMayhem+", 1)] {
        let state = played(id, &[], &["BGInflame", "BGInflame", "BGInflame", "BGInflame", "BGInflame", "BGStrike_R"], 1);
        assert_eq!(energy(&state), 3 - cost);

        let mut clicked = state.clone();
        click(&mut clicked, "BGMayhemPower");
        assert_eq!((damage(&clicked), energy(&clicked)), (vec![1], 3 - cost));
        assert_eq!((hand(&clicked).len(), discarded(&clicked)), (0, vec!["BGStrike_R".to_string()]));
        assert!(!can_click(&clicked, "BGMayhemPower"), "once a turn");
        clicked.apply(&Action::EndTurn);
        assert_eq!(damage(&clicked), [1], "already used");
        assert!(can_click(&clicked, "BGMayhemPower"), "ready again");

        let mut waited = state.clone();
        waited.apply(&Action::EndTurn);
        assert_eq!(damage(&waited), [1], "used as the turn ends");
    }
}

/// `BGMayhemPower.java:onRightClick`: one draw for each stack. `BGPlayDrawnCardAction(false)`
/// doesn't exhaust the card, but a card that exhausts by itself still does.
#[test]
fn mayhem_twice() {
    let mut state = fight(&["BGMayhem+", "BGMayhem+"], &["BGFinesse", "BGStrike_R"], 1);
    play(&mut state, "BGMayhem+");
    play(&mut state, "BGMayhem+");
    assert_eq!(power(&state, "BGMayhemPower"), Some(2));
    click(&mut state, "BGMayhemPower");
    assert_eq!((damage(&state), block(&state)), (vec![1], 1));
    // Finesse exhausts, then draws the Strike back from the reshuffled discard pile.
    assert_eq!((exhausted(&state), hand(&state)), (vec!["BGFinesse".to_string()], vec!["BGStrike_R".to_string()]));
}

/// Nothing happens with No Draw or an empty deck, even with a playable card in the hand.
#[test]
fn mayhem_without_a_card_to_play() {
    let mut empty = fight(&["BGBash"], &[], 1);
    give_power(&mut empty, "BGMayhemPower", 1);
    let mut no_draw = fight(&["BGBash"], &["BGStrike_R"], 1);
    give_power(&mut no_draw, "BGMayhemPower", 1);
    give_power(&mut no_draw, "NoDrawPower", 1);
    for state in [&mut empty, &mut no_draw] {
        click(state, "BGMayhemPower");
        assert_eq!((hand(state), damage(state)), (vec!["BGBash".to_string()], vec![0]));
    }
}

/// `BGThinkingAhead.java:39`, `BGMindBlast.java:48`: a card played by Mayhem is still in the hand
/// while it is used.
#[test]
fn mayhem_plays_from_the_hand() {
    let mut state = fight(&["BGBash", "BGInflame"], &["BGMind Blast"], 1);
    give_power(&mut state, "BGMayhemPower", 1);
    click(&mut state, "BGMayhemPower");
    assert_eq!(damage(&state), [2]);

    let mut ahead = fight(&[], &["BGInflame", "BGInflame", "BGInflame", "BGThinking Ahead"], 1);
    give_power(&mut ahead, "BGMayhemPower", 1);
    click(&mut ahead, "BGMayhemPower");
    assert!(matches!(ahead.current_screen(), Screen::HandSelect { .. }), "it puts a card back");
}

/// `AbstractBGPower.EndTurnPatch` runs when `AbstractPlayer.updateInput` finds no action or
/// card left, so after `GameActionManager.callEndOfTurnActions`: Panache has already looked at
/// the hand when Mayhem plays its card, and a card Mayhem draws can't stop it. A card that
/// can't be played is discarded (base game `GameActionManager.getNextAction`,
/// `!canPlayCard && c.isInAutoplay`).
#[test]
fn mayhem_goes_after_panache() {
    for (top, dealt) in [("BGStrike_R", 4), ("BGInjury", 3), ("BGFinesse", 3)] {
        let mut draw = vec!["BGInflame"; 6];
        draw.push(top);
        let mut state = fight(&[], &draw, 1);
        give_power(&mut state, "BGPanachePower", 3);
        give_power(&mut state, "BGMayhemPower", 1);
        state.apply(&Action::EndTurn);
        assert_eq!(damage(&state), [dealt], "{top}");
    }
}

// ── Saving ──

#[test]
fn powers_and_used_powers_survive_json() {
    let mut state = fight(&["BGThe Bomb", "BGMadness"], &["BGStrike_R"; 3], 1);
    give_power(&mut state, "BGMayhemPower", 1);
    play(&mut state, "BGThe Bomb");
    play(&mut state, "BGMadness");
    click(&mut state, "BGMayhemPower");
    let restored = GameState::from_json(&state.to_json_with_stack().unwrap()).unwrap();
    assert_eq!(restored.available_actions(), state.available_actions());
    assert!(!can_click(&restored, "BGMayhemPower"));
    assert_eq!(format!("{:?}", combat_field!(restored, player_powers)), format!("{:?}", combat_field!(state, player_powers)));
}

// ── Shop ──

/// A shop whose decks offer these cards, with 50 Gold.
fn shop(class_cards: &[&str], colorless: &[&str], relics: &[(&str, i32)]) -> GameState {
    let mut state = GameState::new_ironclad_game(11);
    state.screen.truncate(1);
    state.gold = 50;
    for (id, counter) in relics {
        give_relic(&mut state, id);
        state.relics.last_mut().unwrap().counter = *counter;
    }
    let pools = state.reward_pools.as_mut().unwrap();
    pools.card_deck = Pool::ordered(class_cards.iter().map(|c| c.to_string()).collect());
    pools.colorless_deck = Pool::ordered(colorless.iter().map(|c| c.to_string()).collect());
    let map = ActMap::new(vec![MapNode {
        x: 0, y: 0, kind: MapNodeKind::Shop, edges: vec![], encounter: None, seed: 1,
    }]);
    state.map = Some(map.clone());
    state.set_screen(Screen::new_map(&map, 0));
    state.apply(&Action::TravelTo { kind: MapNodeKind::Shop, choice_index: 0, label: "Shop".into() });
    state
}

fn shop_cards(state: &GameState) -> Vec<(String, u16)> {
    match state.current_screen() {
        Screen::Shop { cards, .. } => cards.iter()
            .map(|c| (ids(&[c.card.clone()]).remove(0), c.price.unwrap()))
            .collect(),
        other => panic!("expected a shop, got {other:?}"),
    }
}

fn buy(state: &mut GameState, id: &str) {
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::BuyCard { card, .. } if ids(&[card.clone()]) == [id]))
        .unwrap_or_else(|| panic!("{id} isn't for sale"));
    state.apply(&action);
}

fn priced(cards: &[(&str, u16)]) -> Vec<(String, u16)> {
    cards.iter().map(|(id, price)| (id.to_string(), *price)).collect()
}

const CLASS: [&str; 4] = ["BGAnger", "BGInflame", "BGFlex", "BGCleave"];
const COLORLESS: [&str; 4] = ["BGSwift Strike", "BGThe Bomb", "BGMaster of Strategy", "BGTrip"];

/// `shop/BGMerchant.java:50-68`, `shop/BGShopScreen.java`: 3 class cards, then 3 colorless ones.
/// Both have the usual prices for their rarity (`cards/AbstractBGCard.AbstractCardGetPricePatch`).
/// The cards go to the bottom of their decks, and a bought one leaves its deck
/// (`BGShopScreen.java:144-156`).
#[test]
fn shop_sells_three_colorless_cards() {
    let mut state = shop(&CLASS, &COLORLESS, &[]);
    assert_eq!(shop_cards(&state), priced(&[
        ("BGAnger", 2), ("BGInflame", 3), ("BGFlex", 2),
        ("BGSwift Strike", 3), ("BGThe Bomb", 6), ("BGMaster of Strategy", 6),
    ]));
    let decks = |s: &GameState| {
        let pools = s.reward_pools.as_ref().unwrap();
        let owned = |p: &Pool| p.contents().into_iter().map(String::from).collect::<Vec<_>>();
        (owned(&pools.card_deck), owned(&pools.colorless_deck))
    };
    assert_eq!(decks(&state).1.len(), 4, "unsold cards stay in the deck");

    buy(&mut state, "BGThe Bomb");
    buy(&mut state, "BGFlex");
    assert_eq!(state.gold, 50 - 6 - 2);
    assert_eq!(ids(&state.deck[state.deck.len() - 2..]), ["BGThe Bomb", "BGFlex"]);
    assert_eq!(shop_cards(&state).len(), 4);
    let (class, colorless) = decks(&state);
    assert!(class.len() == 3 && !class.contains(&"BGFlex".to_string()), "{class:?}");
    assert!(colorless.len() == 3 && !colorless.contains(&"BGThe Bomb".to_string()), "{colorless:?}");
}

/// Base game `ShopScreen.initCards`: an Egg previews its upgrade on both rows.
#[test]
fn eggs_upgrade_colorless_cards_in_the_shop() {
    let state = shop(&CLASS, &COLORLESS, &[("BGMolten Egg 2", 3), ("BGToxic Egg 2", 3)]);
    assert_eq!(shop_cards(&state), priced(&[
        ("BGAnger+", 2), ("BGInflame", 3), ("BGFlex+", 2),
        ("BGSwift Strike+", 3), ("BGThe Bomb", 6), ("BGMaster of Strategy+", 6),
    ]));
}

/// `relics/BGMoltenEgg2.java:96-133`: as an Egg runs out, the loop over the second row writes to
/// the first one. The third colorless card stays upgraded, and the first card of the shop turns
/// into a plain copy of it.
#[test]
fn a_used_up_egg_duplicates_the_third_colorless_card() {
    let mut state = shop(&CLASS, &COLORLESS, &[("BGToxic Egg 2", 1)]);
    buy(&mut state, "BGFlex+");
    assert_eq!(shop_cards(&state), priced(&[
        ("BGMaster of Strategy", 6), ("BGInflame", 3),
        ("BGSwift Strike", 3), ("BGThe Bomb", 6), ("BGMaster of Strategy+", 6),
    ]));

    // Nothing to misplace if the third colorless card was the one bought.
    let mut third = shop(&CLASS, &COLORLESS, &[("BGToxic Egg 2", 1)]);
    buy(&mut third, "BGMaster of Strategy+");
    assert_eq!(shop_cards(&third), priced(&[
        ("BGAnger", 2), ("BGInflame", 3), ("BGFlex", 2), ("BGSwift Strike", 3), ("BGThe Bomb", 6),
    ]));
}

// ── Neow ──

/// `neow/BGNeowEvent.java:881-900`: all 20 cards can come up, the 6 with a colorless reward too.
#[test]
fn every_neow_card_can_be_drawn() {
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..1500 {
        let state = GameState::new_ironclad_game(seed);
        let Screen::Neow { options } = &state.screen[1] else { panic!("expected Neow") };
        let key: Vec<String> = options.iter().map(|o| {
            format!("{}/{}", o.drawback.as_deref().unwrap(), o.reward_type.as_deref().unwrap())
        }).collect();
        *seen.entry(key).or_insert(0) += 1;
    }
    assert_eq!(seen.len(), 20);
    let first = |reward: &str| seen.keys().filter(|k| k[0] == format!("NONE/{reward}")).count();
    let last = |option: &str| seen.keys().filter(|k| k[2] == option).count();
    assert_eq!(first("CHOOSE_COLORLESS_CARD"), 5, "`-=` on 5 cards");
    assert_eq!(last("CURSE/CHOOSE_TWO_COLORLESS_CARDS"), 1, "`C)` on 1 card");
}

/// Enter Neow with this option only.
fn neow(reward: &str, drawback: &str) -> GameState {
    let mut state = GameState::new_ironclad_game(21);
    state.screen.truncate(1);
    state.push_screen(Screen::Neow {
        options: vec![sts_simulator::EventOption {
            label: reward.into(), disabled: false,
            reward_type: Some(reward.into()), drawback: Some(drawback.into()),
        }],
    });
    state.apply(&state.available_actions()[0].clone());
    state
}

/// `neow/BGNeowReward.java`, `CHOOSE_COLORLESS_CARD`: pick one of three, or none. The card
/// leaves the colorless deck.
#[test]
fn neow_choose_a_colorless_card() {
    let start = neow("CHOOSE_COLORLESS_CARD", "NONE");
    let Screen::CardReward { cards, skippable: true } = start.current_screen() else {
        panic!("{:?}", start.current_screen());
    };
    assert_eq!(cards.len(), 3);
    assert!(cards.iter().all(|c| card_db::lookup(&c.id).unwrap().colorless));
    let colorless_left = |s: &GameState| s.reward_pools.as_ref().unwrap().colorless_deck.len();

    let mut skipped = start.clone();
    skipped.apply(&Action::SkipCardReward);
    assert!(matches!(skipped.current_screen(), Screen::Map { .. }));
    assert_eq!((skipped.deck.len(), colorless_left(&skipped)), (start.deck.len(), 22));

    let mut taken = start.clone();
    let take = start.available_actions().into_iter().find(|a| matches!(a, Action::TakeCard { .. })).unwrap();
    taken.apply(&take);
    assert!(matches!(taken.current_screen(), Screen::Map { .. }));
    assert_eq!(taken.deck.len(), start.deck.len() + 1);
    assert_eq!(colorless_left(&taken), 21);
}

/// `neow/BGNeowReward.java:425-433`, `CHOOSE_TWO_COLORLESS_CARDS` with a Curse (`C)`): two
/// rewards of three cards each, which can be left.
#[test]
fn neow_choose_two_colorless_cards() {
    let mut state = neow("CHOOSE_TWO_COLORLESS_CARDS", "CURSE");
    assert_eq!(state.deck.iter().filter(|c| c.card_type == "CURSE").count(), 1);
    let Screen::CombatRewards { rewards, .. } = state.current_screen() else {
        panic!("{:?}", state.current_screen());
    };
    let offered: Vec<String> = rewards.iter().flat_map(|r| ids(&r.cards)).collect();
    assert_eq!((rewards.len(), offered.len()), (2, 6));
    assert!(offered.iter().all(|id| card_db::lookup(id).unwrap().colorless));
    let before = state.deck.len();
    let take = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::TakeRewardCard { .. }))
        .unwrap();
    state.apply(&take);
    state.apply(&Action::Proceed);
    assert!(matches!(state.current_screen(), Screen::Map { .. }));
    assert_eq!(state.deck.len(), before + 1);
}

/// `dungeons/AbstractBGDungeon.java:478-500`: a transformed colorless card becomes a class card.
#[test]
fn a_transformed_colorless_card_becomes_a_class_card() {
    let mut state = GameState::new_ironclad_game(5);
    state.screen.truncate(1);
    state.deck = vec![card("BGThe Bomb")];
    state.push_screen(Screen::Neow {
        options: vec![sts_simulator::EventOption {
            label: "Transform".into(), disabled: false,
            reward_type: Some("TRANSFORM_CARD".into()), drawback: Some("NONE".into()),
        }],
    });
    state.apply(&state.available_actions()[0].clone());
    let pick = state.available_actions().into_iter().find(|a| matches!(a, Action::PickGridCard { .. })).unwrap();
    state.apply(&pick);
    assert_eq!(state.deck.len(), 1);
    let info = card_db::lookup(&state.deck[0].id).unwrap();
    assert!(!info.colorless && info.id != "BGThe Bomb", "{}", info.id);
}
