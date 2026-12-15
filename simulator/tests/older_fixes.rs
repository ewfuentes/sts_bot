//! Rules that older batches got wrong: X = 0 attacks, Explosive Potion and Vulnerable,
//! Juggernaut's timing, statuses that vanish when exhausted, and the Wheel of Change. Paths are
//! under `BoardGame/` in the mod.

use sts_simulator::{
    card_db, relic_db, ActMap, Action, Card, GameState, HandCard, MapNode, MapNodeKind,
    Monster, Potion, Power, Relic, Reward, Rng, Screen,
};

const BREW: &str = "BoardGame:BGGamblersBrew";
const EXPLOSIVE: &str = "BoardGame:BGExplosive Potion";
const HP: u16 = 50;

/// The current combat's fields.
macro_rules! combat {
    ($state:expr, $($field:ident),+) => {
        match $state.screen.iter_mut().rev().find(|s| matches!(s, Screen::Combat { .. })) {
            Some(Screen::Combat { $($field),+, .. }) => ($($field),+),
            _ => panic!("not in combat"),
        }
    };
}

fn card(id: &str, upgraded: bool) -> Card {
    let info = card_db::lookup(id).unwrap_or_else(|| panic!("unknown card {id}"));
    let card_type = format!("{:?}", info.card_type).to_uppercase();
    Card { id: id.into(), name: id.into(), cost: info.effective_cost(upgraded), card_type, upgraded }
}

fn potion(id: &str) -> Potion {
    Potion { id: id.into(), name: id.into() }
}

fn relic(id: &str) -> Relic {
    let counter = relic_db::lookup(id).and_then(|r| r.initial_counter).unwrap_or(-1);
    Relic { id: id.into(), name: id.into(), counter, clickable: false, pulsing: false }
}

fn powers(list: &[(&str, i32)]) -> Vec<Power> {
    list.iter().map(|&(id, amount)| Power { id: id.into(), amount }).collect()
}

/// A fight on its first turn, with the die locked at 6, against `monsters` at 20 HP with these
/// powers (the encounter's own monsters, stripped of theirs), and a deck of Defends.
fn fight_with(encounter: &str, relics: &[&str], monsters_powers: &[&[(&str, i32)]]) -> GameState {
    let mut state = GameState::new_ironclad_game(5);
    state.effect_queue.clear();
    state.waiting_effects.clear();
    (state.hp, state.max_hp) = (HP, HP);
    state.relics = relics.iter().map(|id| relic(id)).collect();
    state.deck = vec![card("BGDefend_R", false); 12];
    state.potions = vec![Some(potion(BREW)), None];
    let node = |y, encounter: &str, edges| MapNode {
        x: 3,
        y,
        kind: MapNodeKind::Monster,
        edges,
        encounter: Some(encounter.into()),
        seed: 5,
    };
    let map = ActMap::new(vec![node(0, encounter, vec![1]), node(1, "BoardGame:Cultist", vec![])]);
    state.map = Some(map.clone());
    state.screen.clear();
    state.push_screen(Screen::new_map(&map, 0));
    let travel = state.available_actions().into_iter().find(|a| matches!(a, Action::TravelTo { .. })).unwrap();
    state.apply(&travel);
    state.apply(&Action::LockInDie { roll: 6 });
    state.potions[0] = None;
    let monsters = combat!(state, monsters);
    assert_eq!(monsters.len(), monsters_powers.len());
    for (monster, list) in monsters.iter_mut().zip(monsters_powers) {
        (monster.hp, monster.max_hp, monster.block) = (20, 20, 0);
        monster.powers = powers(list);
    }
    state
}

/// `fight_with` against three monsters.
fn fight(monsters_powers: [&[(&str, i32)]; 3]) -> GameState {
    fight_with("BoardGame:3 Louse (Hard)", &[], &monsters_powers)
}

fn monsters(state: &GameState) -> &[Monster] {
    match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => monsters,
        other => panic!("not in combat: {other:?}"),
    }
}

fn hp(state: &GameState) -> Vec<u16> {
    monsters(state).iter().map(|m| m.hp).collect()
}

/// Each monster's amount of a power.
fn amounts(state: &GameState, id: &str) -> Vec<i32> {
    monsters(state)
        .iter()
        .map(|m| m.powers.iter().find(|p| p.id == id).map_or(0, |p| p.amount))
        .collect()
}

/// Play one card from a hand with nothing else in it.
fn play(state: &mut GameState, id: &str, target: Option<u8>) {
    *combat!(state, hand) = vec![HandCard { card: card(id, false), cost_override: None }];
    play_from_hand(state, id, target);
}

fn play_from_hand(state: &mut GameState, id: &str, target: Option<u8>) {
    *combat!(state, player_energy) = 3;
    let action = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, target_index, .. } if card.id == id && *target_index == target))
        .unwrap_or_else(|| panic!("can't play {id}"));
    state.apply(&action);
}

/// Play Whirlwind with this X.
fn whirlwind(state: &mut GameState, x: usize) {
    play(state, "BGWhirlwind", None);
    assert!(matches!(state.current_screen(), Screen::XCostSelect { .. }));
    let action = state.available_actions().remove(x);
    state.apply(&action);
    assert_eq!(*combat!(state, player_energy), 3 - x as u8);
}

fn drink(state: &mut GameState, id: &str) {
    state.potions[0] = Some(potion(id));
    let action = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::UsePotion { slot: 0, .. }))
        .unwrap();
    state.apply(&action);
}

fn pile_ids(pile: &[Card]) -> Vec<&str> {
    pile.iter().map(|c| c.id.as_str()).collect()
}

// ── 1. Whirlwind with X = 0 ──

/// `actions/BGWhirlwindAction.java:76-78`: 0 damage from `DamageAllEnemiesAction(AbstractPlayer,
/// int, ..)`, which builds its damages with `DamageInfo.createDamageMatrix(0)`. That runs
/// `applyPowers` for NORMAL damage against each monster.
#[test]
fn whirlwind_for_zero_deals_what_the_powers_add() {
    let cases: [(&[(&str, i32)], &[(&str, i32)], u16); 9] = [
        (&[], &[], 0),
        (&[], &[("BGVulnerable", 1)], 0),
        (&[("Strength", 2)], &[], 2),
        (&[("Strength", 2)], &[("BGVulnerable", 1)], 4),
        (&[("Strength", 2), ("BGWeakened", 1)], &[], 1),
        (&[("Strength", 2), ("BGWeakened", 1)], &[("BGVulnerable", 1)], 2),
        (&[("BGWeakened", 1)], &[], 0),
        // powers/BGSlowPower.java, atDamageReceive: Giant Head.
        (&[], &[("BGSlowPower", 1)], 1),
        // powers/BGFlightPower.java, atDamageFinalReceive.
        (&[("Strength", 3)], &[("BGFlight", 1)], 1),
    ];
    for (player, monster, damage) in cases {
        let mut s = fight([monster, &[], monster]);
        *combat!(s, player_powers) = powers(player);
        combat!(s, monsters)[2].block = 1;
        whirlwind(&mut s, 0);
        let case = format!("{player:?} against {monster:?}");
        assert_eq!(hp(&s)[0], 20 - damage, "{case}");
        assert_eq!((hp(&s)[2], monsters(&s)[2].block), (20 - damage.saturating_sub(1), (damage == 0) as u16), "{case}");
        // Still an attack: it uses up Weak and Vulnerable.
        assert_eq!(amounts(&s, "BGVulnerable"), [0, 0, 0], "{case}");
        assert!(!combat!(s, player_powers).iter().any(|p| p.id == "BGWeakened"), "{case}");
    }
}

/// The same for a Whirlwind that can't ask for X (`BGXCostCardAction`), with the relic that
/// changes the card's own damage, not the 0 (`relics/BGWristBlade.java`, `atDamageModify`).
/// Akabeko is real Strength until the card is done (`powers/BGAkabekoPower.java`).
#[test]
fn relics_and_a_free_whirlwind_for_zero() {
    for (player, damage) in [(&[][..], 0), (&[("Strength", 1)], 1), (&[("Strength", 1), ("BGAkabeko", 1)], 1)] {
        let mut s = fight_with("BoardGame:3 Louse (Hard)", &["BGWristBlade"], &[&[], &[], &[]]);
        *combat!(s, player_powers) = powers(player);
        *combat!(s, hand) = vec![HandCard { card: card("BGWhirlwind", false), cost_override: Some(0) }];
        play_from_hand(&mut s, "BGWhirlwind", None);
        assert_eq!(hp(&s), [20 - damage; 3], "{player:?}");
        let akabeko = player.len() == 2;
        assert_eq!(combat!(s, player_powers).is_empty(), akabeko || player.is_empty());
    }
}

/// Who reacts to damage of type `WEAKVULN_ZEROHITS`. `powers/BGCurlUpPower.java:35` wants NORMAL
/// or THORNS; `BGShiftingPower` takes any type, and `BGReactivePower` any but HP_LOSS and THORNS.
#[test]
fn powers_that_react_to_zero_hit_damage() {
    let list: &[(&str, i32)] = &[("BGCurlUp", 2)];
    for (x, block, curl_up) in [(0, 0, 2), (1, 2, 0)] {
        let mut s = fight([list, &[], &[]]);
        *combat!(s, player_powers) = powers(&[("Strength", 1)]);
        whirlwind(&mut s, x);
        assert_eq!(hp(&s), [19 - x as u16; 3]);
        assert_eq!((monsters(&s)[0].block, amounts(&s, "BGCurlUp")[0]), (block, curl_up), "X = {x}");
    }

    let mut s = fight([&[("BGShiftingPower", 1)], &[], &[]]);
    *combat!(s, player_powers) = powers(&[("Strength", 3)]);
    whirlwind(&mut s, 0);
    assert_eq!(*combat!(s, player_block), 3);

    // Reactive rolls the monsters' die again, so some seeds change it; without damage none do.
    for (strength, rerolls) in [(0, false), (1, true)] {
        let changed = (0..20).any(|seed| {
            let mut s = fight([&[("BGReactivePower", 1)], &[], &[]]);
            *combat!(s, rng) = Rng::from_seed(seed);
            *combat!(s, player_powers) = powers(&[("Strength", strength)]);
            whirlwind(&mut s, 0);
            *combat!(s, die_roll) != Some(6)
        });
        assert_eq!(changed, rerolls, "Strength {strength}");
    }
}

// ── 2. Explosive Potion uses up Vulnerable ──

/// `potions/BGExplosivePotion.java:49`: NORMAL damage, not changed by any power. It puts
/// `BGVulnerableProccedPower` on the Vulnerable monsters (`BGVulnerablePower.onAttacked`), and
/// the next card, whatever it is, takes one Vulnerable away (`onAfterUseCard`).
#[test]
fn explosive_potion_uses_up_vulnerable_with_the_next_card() {
    let mut s = fight([&[("BGVulnerable", 2)], &[("BGVulnerable", 1)], &[]]);
    drink(&mut s, EXPLOSIVE);
    assert_eq!(hp(&s), [18; 3], "Vulnerable doesn't double it");
    assert_eq!(amounts(&s, "BGVulnerable"), [2, 1, 0], "not yet");

    // It survives JSON, and the end of the turn.
    let mut s = GameState::from_json(&s.to_json_with_stack().unwrap()).unwrap();
    s.potions[0] = Some(potion(BREW));
    s.apply(&Action::EndTurn);
    s.apply(&Action::LockInDie { roll: 6 });
    assert_eq!(amounts(&s, "BGVulnerable"), [2, 1, 0]);

    play(&mut s, "BGDefend_R", None);
    assert_eq!(amounts(&s, "BGVulnerable"), [1, 0, 0]);
    play(&mut s, "BGDefend_R", None);
    assert_eq!(amounts(&s, "BGVulnerable"), [1, 0, 0], "only one card");
    assert_eq!(amounts(&s, "BGVulnerableProcced"), [0; 3]);
}

#[test]
fn the_attack_after_an_explosive_potion_takes_one_vulnerable() {
    let start = || fight([&[("BGVulnerable", 3)], &[("BGVulnerable", 3)], &[]]);

    // The Strike still gets Vulnerable's double damage, on 0. Both lose one.
    let mut s = start();
    drink(&mut s, EXPLOSIVE);
    play(&mut s, "BGStrike_R", Some(0));
    assert_eq!((hp(&s), amounts(&s, "BGVulnerable")), (vec![16, 18, 18], vec![2, 2, 0]));
    // And there is nothing left over for the card after it.
    play(&mut s, "BGDefend_R", None);
    assert_eq!(amounts(&s, "BGVulnerable"), [2, 2, 0]);

    // On all enemies, and after two potions (stackPower: the amount stays 1).
    let mut s = start();
    drink(&mut s, EXPLOSIVE);
    drink(&mut s, EXPLOSIVE);
    play(&mut s, "BGCleave", None);
    play(&mut s, "BGDefend_R", None);
    assert_eq!(amounts(&s, "BGVulnerable"), [2, 2, 0]);
}

/// `BGVulnerablePower.stackPower`: up to 4 while `BGVulnerableProccedPower` is there.
/// `cards/BGColorless/BGTrip.java` gives 2 and isn't an attack.
#[test]
fn vulnerable_goes_to_four_between_the_potion_and_the_end_of_the_card() {
    for (drinks, after) in [(false, 3), (true, 3)] {
        let mut s = fight([&[("BGVulnerable", 2)], &[], &[]]);
        if drinks {
            drink(&mut s, EXPLOSIVE);
        }
        play(&mut s, "BGTrip", Some(0));
        assert_eq!(amounts(&s, "BGVulnerable"), [after, 0, 0], "potion first: {drinks}");
    }
    // A monster without Vulnerable at the time of the potion gets no marker.
    let mut s = fight([&[], &[], &[]]);
    drink(&mut s, EXPLOSIVE);
    play(&mut s, "BGTrip", Some(0));
    assert_eq!(amounts(&s, "BGVulnerable"), [2, 0, 0]);
}

/// `actions/CheckAfterUseCardAction.java`: a Shiv from a potion counts as a used card, except for
/// `powers/BGTimeWarpPower.java:61`.
#[test]
fn a_shiv_counts_as_a_card_except_for_time_warp() {
    const CUNNING: &str = "BoardGame:BGCunningPotion";
    let throw_at_first = |s: &mut GameState| {
        drink(s, CUNNING);
        while matches!(s.current_screen(), Screen::TargetSelect { .. }) {
            let action = s.available_actions().remove(0);
            s.apply(&action);
        }
    };

    // Both monsters hit by the potion lose one Vulnerable, though the Shivs only hit the first.
    // Each Shiv takes one from the first; the second only had the potion's marker.
    let mut s = fight([&[("BGVulnerable", 3)], &[("BGVulnerable", 3)], &[]]);
    drink(&mut s, EXPLOSIVE);
    throw_at_first(&mut s);
    let left = amounts(&s, "BGVulnerable");
    assert!(left[0] < 3, "{left:?}");
    assert_eq!(left[1], 2);
    assert_eq!(amounts(&s, "BGVulnerableProcced"), [0; 3]);

    // Spiker hurts once for each Shiv; Time Warp doesn't count them.
    let mut s = fight([&[("BGSpiker", 2)], &[], &[]]);
    *combat!(s, player_powers) = powers(&[("BGTimeWarpPower", 5)]);
    throw_at_first(&mut s);
    let shivs = 20 - hp(&s)[0];
    assert!(shivs > 0);
    assert_eq!(s.hp, HP - 2 * shivs);
    assert_eq!(amounts(&s, "BGSpikerProcced"), [0; 3]);
    assert_eq!(*combat!(s, player_powers), powers(&[("BGTimeWarpPower", 5)]));
    play(&mut s, "BGDefend_R", None);
    assert_eq!(*combat!(s, player_powers), powers(&[("BGTimeWarpPower", 4)]));
}

// ── 3. Juggernaut ──

/// `powers/BGJuggernautPower.java:37-50`: `addToTop` for both the target screen and its damage,
/// so the rest of the card waits for them.
#[test]
fn juggernaut_comes_before_the_rest_of_the_card() {
    let mut s = fight([&[], &[], &[]]);
    *combat!(s, player_powers) = powers(&[("BGJuggernaut", 2)]);
    // Shrug It Off: Block, then draw a card.
    play(&mut s, "BGShrug It Off", None);
    assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }), "{:?}", s.current_screen());
    assert_eq!((*combat!(s, player_block), combat!(s, hand).len()), (2, 0), "no card drawn yet");
    let action = s.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickTarget { target_index: 1, .. }))
        .unwrap();
    s.apply(&action);
    assert_eq!((hp(&s), combat!(s, hand).len()), (vec![20, 18, 20], 1));
}

// ── 4. Statuses that vanish ──

/// `cards/CardDisappearsOnExhaust.java`, on `BGBurn`, `BGDazed` and `BGSlimed`: the powers'
/// `onExhaust` runs, but the card doesn't reach the exhaust pile. Curses do.
#[test]
fn burn_dazed_and_slimed_vanish_when_exhausted() {
    // cards/BGRed/BGTrueGrit.java: 1 Block, exhaust a card. Feel No Pain: 2 Block for it.
    for (id, pile) in [("BGBurn", 0), ("Dazed", 0), ("BGSlimed", 0), ("Wound", 1), ("BGInjury", 1)] {
        let mut s = fight([&[], &[], &[]]);
        *combat!(s, player_powers) = powers(&[("FeelNoPain", 2)]);
        *combat!(s, hand) = ["BGTrue Grit", id].iter()
            .map(|id| HandCard { card: card(id, false), cost_override: None })
            .collect();
        play_from_hand(&mut s, "BGTrue Grit", None);
        assert_eq!(*combat!(s, player_block), 1 + 2, "{id}");
        assert_eq!(combat!(s, exhaust_pile).len(), pile, "{id}");
        let (hand, draw_pile, discard_pile) = combat!(s, hand, draw_pile, discard_pile);
        assert!(hand.is_empty() && !pile_ids(draw_pile).contains(&id));
        assert_eq!(pile_ids(discard_pile), ["BGTrue Grit"]);
    }

    // Slimed exhausts itself when played; Dazed is Ethereal.
    let mut s = fight([&[], &[], &[]]);
    *combat!(s, player_powers) = powers(&[("FeelNoPain", 2)]);
    play(&mut s, "BGSlimed", None);
    assert_eq!((*combat!(s, player_block), combat!(s, exhaust_pile).len()), (2, 0));
    *combat!(s, hand) = vec![HandCard { card: card("Dazed", false), cost_override: None }];
    s.apply(&Action::EndTurn);
    let (draw_pile, discard_pile, exhaust_pile) = combat!(s, draw_pile, discard_pile, exhaust_pile);
    for pile in [draw_pile, discard_pile, exhaust_pile] {
        assert!(!pile.iter().any(|c| c.id == "Dazed" || c.id == "BGSlimed"));
    }
}

// ── 5. Wheel of Change ──

/// The Wheel of Change about to be spun, in Act 1 with 4/10 HP, whose spin is `result` (0-5 as
/// in `events/BGGremlinWheelGame.java`).
fn at_wheel(result: u8, setup: impl FnOnce(&mut GameState)) -> GameState {
    let seed = (0..).find(|&seed| Rng::from_seed(seed).roll_die(6) == result + 1).unwrap();
    let mut state = GameState::new_ironclad_game(7);
    state.screen.clear();
    state.effect_queue.clear();
    (state.hp, state.max_hp) = (4, 10);
    state.relics = vec![relic("BoardGame:BurningBlood")];
    state.potions = vec![None, None];
    let node = |y, kind, encounter: &str, edges| MapNode { x: 3, y, kind, edges, encounter: Some(encounter.into()), seed };
    let map = ActMap::new(vec![
        node(0, MapNodeKind::Event, "BGWheel of Change", vec![1]),
        node(1, MapNodeKind::Monster, "BoardGame:Cultist", vec![]),
    ]);
    state.map = Some(map.clone());
    state.push_screen(Screen::new_map(&map, 0));
    setup(&mut state);
    let travel = state.available_actions().remove(0);
    assert!(matches!(travel, Action::TravelTo { .. }));
    state.apply(&travel);
    state
}

fn spin(state: &mut GameState) {
    assert_eq!(state.available_actions().len(), 1);
    let action = state.available_actions().remove(0);
    assert!(matches!(&action, Action::PickChoice { label, .. } if label == "Spin the Wheel"));
    state.apply(&action);
}

fn assert_on_map(state: &GameState) {
    assert!(matches!(state.current_screen(), Screen::Map { .. }), "{:?}", state.current_screen());
    assert!(state.effect_queue.is_empty() && state.waiting_effects.is_empty());
}

fn curse_pool(state: &GameState) -> Vec<String> {
    let pools = state.reward_pools.as_ref().unwrap();
    pools.curse_deck.contents().iter().map(|id| id.to_string()).collect()
}

fn curses(state: &GameState) -> Vec<&str> {
    state.deck.iter().filter(|c| c.card_type == "CURSE").map(|c| c.id.as_str()).collect()
}

/// `BGGremlinWheelGame.applyResult`, results 0, 2, 4 and 5.
#[test]
fn wheel_results_without_a_relic_or_curse() {
    for (result, hp, gold) in [(0, 4, 4), (2, 10, 0), (5, 2, 0)] {
        let mut s = at_wheel(result, |_| {});
        let before = s.clone();
        spin(&mut s);
        assert_eq!((s.hp, s.gold - before.gold), (hp, gold), "result {result}");
        assert_eq!((&s.deck, &s.relics), (&before.deck, &before.relics));
        assert_eq!(curse_pool(&s), curse_pool(&before));
        assert_on_map(&s);
    }
    let mut s = at_wheel(4, |_| {});
    let deck = s.deck.len();
    spin(&mut s);
    assert!(matches!(s.current_screen(), Screen::Grid { purpose, skippable: false, .. } if purpose == "purge"));
    let action = s.available_actions().remove(0);
    s.apply(&action);
    assert_eq!(s.deck.len(), deck - 1);
    assert_on_map(&s);
}

/// Result 1: `combatRewardScreen.open()` with the relic alone (`noCardsInRewards`), so it can be
/// left behind.
#[test]
fn wheel_relic_is_a_reward() {
    for takes in [true, false] {
        let mut s = at_wheel(1, |_| {});
        let pools = s.reward_pools.as_ref().unwrap();
        let top = pools.relic_deck.contents()[0].to_string();
        let cards: Vec<String> = pools.card_deck.contents().iter().map(|id| id.to_string()).collect();
        spin(&mut s);
        let Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false } = s.current_screen() else {
            panic!("{:?}", s.current_screen())
        };
        let [Reward { relic: Some(offered), .. }] = &rewards[..] else { panic!("{rewards:?}") };
        assert_eq!(offered.id, top);
        assert_eq!(s.relics.len(), 1, "not yet");
        assert_eq!(s.reward_pools.as_ref().unwrap().card_deck.contents(), cards, "no cards drawn");
        if takes {
            s.apply(&Action::TakeReward { choice_index: 0 });
            assert_eq!(s.relics[1].id, top);
        } else {
            s.apply(&Action::Proceed);
            assert_eq!(s.relics.len(), 1);
            assert_on_map(&s);
        }
    }
}

/// Result 3: `curse` is drawn, then another curse is drawn and obtained, then `curse` leaves the
/// pool. `DrawFromCursesRewardDeck` puts each at the bottom, and `CardGroup.removeCard` takes
/// the lowest copy. The obtained one stays in the pool.
#[test]
fn wheel_curse_is_the_second_one() {
    let mut copies_seen = false;
    for turns in 0..13 {
        let mut s = at_wheel(3, |s| {
            for _ in 0..turns {
                s.reward_pools.as_mut().unwrap().curse_deck.draw();
            }
        });
        let before = curse_pool(&s);
        copies_seen |= before[2..].contains(&before[0]);
        spin(&mut s);
        assert_eq!(curses(&s), [before[1].as_str()]);
        let after: Vec<String> = if before[0] == before[1] {
            before[2..].iter().chain(&before[..1]).cloned().collect()
        } else {
            before[2..].iter().chain(&before[1..2]).cloned().collect()
        };
        assert_eq!(curse_pool(&s), after);
        assert_on_map(&s);
    }
    assert!(copies_seen, "no pool with another copy of its first curse further down");

    // relics/BGOmamori.java stops the curse, but the first one still leaves the pool.
    let mut s = at_wheel(3, |s| s.relics.push(relic("BGOmamori")));
    let before = curse_pool(&s);
    spin(&mut s);
    assert!(curses(&s).is_empty());
    assert_eq!(curse_pool(&s).len(), before.len() - 1);

    // The last curse is both the first and the second.
    let mut s = at_wheel(3, |s| {
        let pool = &mut s.reward_pools.as_mut().unwrap().curse_deck;
        while pool.len() > 1 {
            pool.draw_without_replacement();
        }
    });
    let before = curse_pool(&s);
    spin(&mut s);
    assert_eq!(curses(&s), [before[0].as_str()]);
    assert!(curse_pool(&s).is_empty());
}
