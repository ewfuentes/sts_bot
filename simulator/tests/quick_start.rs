//! `BGNeowQuickStart`: after the Neow blessing, start the game or skip ahead to Act 2, 3 or 4
//! through a fixed run of rewards and a merchant.

use sts_simulator::mcts_adapter::{min_outcome_floor, progress_floor, BOSS_FLOORS};
use sts_simulator::{Action, GameState, Screen};

/// A new run, past the guaranteed card reward and the blessing, on the quick start offer.
fn at_offer(seed: u64, final_act: u8) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act).unwrap();
    for _ in 0..50 {
        if matches!(state.current_screen(), Screen::QuickStart { .. }) {
            return state;
        }
        let action = state.available_actions().into_iter().next().unwrap();
        state.apply(&action);
    }
    panic!("seed {seed}: no quick start offer");
}

fn quick_start_labels(state: &GameState) -> Vec<String> {
    // Potions can be used or discarded on any screen.
    state.available_actions().into_iter().filter_map(|a| match a {
        Action::PickQuickStartOption { label, .. } => Some(label),
        Action::UsePotion { .. } | Action::DiscardPotion { .. } => None,
        other => panic!("not a quick start button: {other:?}"),
    }).collect()
}

fn press(state: &mut GameState, label: &str) {
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickQuickStartOption { label: l, .. } if l == label))
        .unwrap_or_else(|| panic!("no button {label:?} in {:?}", quick_start_labels(state)));
    state.apply(&action);
}

/// What one press put on screen before the quick start screen came back.
#[derive(Debug, Default)]
struct Opened {
    card_rewards: usize,
    rare_card_rewards: usize,
    potions: usize,
    boss_relic_choices: usize,
    grids: Vec<(String, u8)>,
}

/// Answer every screen above the quick start screen: take the first card, relic, potion or
/// grid card on offer.
fn resolve(state: &mut GameState) -> Opened {
    let mut opened = Opened::default();
    let mut seen_height = state.screen.len();
    for _ in 0..200 {
        let top = state.current_screen().clone();
        if matches!(top, Screen::QuickStart { .. } | Screen::Shop { .. } | Screen::Map { .. }) {
            return opened;
        }
        if state.screen.len() >= seen_height {
            match &top {
                Screen::CardReward { cards, .. } => {
                    let rares = cards.iter().all(|c| {
                        sts_simulator::card_db::lookup(&c.id).is_some_and(|i| i.rarity == sts_simulator::card_db::CardRarity::Rare)
                    });
                    if rares { opened.rare_card_rewards += 1 } else { opened.card_rewards += 1 }
                }
                Screen::CombatRewards { rewards, .. } => {
                    opened.potions += rewards.iter().filter(|r| r.potion.is_some()).count();
                }
                Screen::BossRelic { relics, cards } => {
                    assert_eq!((relics.len(), cards.len()), (3, 0));
                    opened.boss_relic_choices += 1;
                }
                Screen::Grid { purpose, remaining, picked, .. } if picked.is_empty() => {
                    opened.grids.push((purpose.clone(), *remaining));
                }
                _ => {}
            }
        }
        seen_height = state.screen.len();
        let actions = state.available_actions();
        let action = actions.iter()
            .find(|a| !matches!(a, Action::SkipCardReward | Action::SkipBossRelic | Action::Proceed
                | Action::DiscardPotion { .. } | Action::UsePotion { .. }))
            .or_else(|| actions.iter().find(|a| matches!(a, Action::Proceed | Action::SkipCardReward)))
            .unwrap_or(&actions[0])
            .clone();
        state.apply(&action);
    }
    panic!("screens never closed: {:?}", state.current_screen());
}

#[test]
fn the_offer_follows_the_blessing_and_lists_the_acts_the_run_reaches() {
    let state = at_offer(1, 3);
    assert_eq!(quick_start_labels(&state), [
        "Start Game", "Quick Start (skip to the City)", "Quick Start (skip to the Beyond)",
    ]);
    assert_eq!(quick_start_labels(&at_offer(1, 4)).len(), 4);
    // Runs that end after Act 1 have nothing to skip to: no offer.
    let mut state = GameState::new_ironclad_game_with_final_act(1, 1).unwrap();
    for _ in 0..50 {
        assert!(!matches!(state.current_screen(), Screen::QuickStart { .. }));
        if matches!(state.current_screen(), Screen::Map { .. }) {
            break;
        }
        let action = state.available_actions().into_iter().next().unwrap();
        state.apply(&action);
    }
}

#[test]
fn a_forced_start_act_leaves_one_button() {
    for (forced, label) in [(1, "Start Game"), (3, "Quick Start (skip to the Beyond)")] {
        let mut state = GameState::new_ironclad_game_with_final_act(2, 3).unwrap();
        state.forced_start_act = Some(forced);
        let mut state = {
            for _ in 0..50 {
                if matches!(state.current_screen(), Screen::QuickStart { .. }) {
                    break;
                }
                let action = state.available_actions().into_iter().next().unwrap();
                state.apply(&action);
            }
            state
        };
        assert_eq!(quick_start_labels(&state), [label]);
        press(&mut state, label);
        assert_eq!(state.start_act, forced);
    }
}

#[test]
fn starting_the_game_goes_to_the_act_1_map() {
    let mut state = at_offer(3, 3);
    let before = (state.gold, state.deck.len(), state.relics.len());
    press(&mut state, "Start Game");
    assert!(matches!(state.current_screen(), Screen::Map { .. }));
    assert_eq!((state.act, state.start_act, state.floor), (1, 1, 0));
    assert_eq!(before, (state.gold, state.deck.len(), state.relics.len()));
}

/// Press the first button of each step to the merchant, checking each step's label and what
/// it opens. Returns the state in the shop.
fn walk_to_merchant(seed: u64, final_act: u8, act: u8) -> GameState {
    let mut state = at_offer(seed, final_act);
    state.hp -= 1;
    let skip_to = ["", "", "Quick Start (skip to the City)", "Quick Start (skip to the Beyond)",
                   "Quick Start (skip to the Ending)"][act as usize];
    press(&mut state, skip_to);
    assert_eq!((state.start_act, state.act), (act, 1));

    // BGNeowQuickStart.quickStartQuantities, columns Act 2, 3, 4.
    let i = act as usize - 2;
    let q = |row: [u8; 3]| row[i];
    let plural = |n: u8| if n == 1 { "" } else { "s" };

    let gold = state.gold;
    press(&mut state, &format!("Obtain {} Gold", q([6, 7, 10])));
    assert_eq!(state.gold, gold + q([6, 7, 10]) as u16);

    press(&mut state, &format!("Choose {} Cards to obtain", q([4, 4, 5])));
    assert_eq!(resolve(&mut state).card_rewards, q([4, 4, 5]) as usize);

    press(&mut state, "Transform a Card");
    assert_eq!(resolve(&mut state).grids, [("transform".to_string(), 1)]);

    let rolls = q([1, 3, 5]);
    press(&mut state, &format!("Roll the Die. (Gain {rolls} random reward{})", plural(rolls)));
    for k in 1..=rolls {
        let labels = quick_start_labels(&state);
        let of = if rolls > 1 { format!(" ({k}/{rolls})") } else { String::new() };
        assert!(labels[0].ends_with(&of), "{labels:?}");
        let relics = state.relics.len();
        let Screen::QuickStart { die: Some(roll), .. } = *state.current_screen() else { panic!() };
        press(&mut state, &labels[0].clone());
        let opened = resolve(&mut state);
        match roll {
            1 => assert!(state.relics.len() > relics),
            2 => assert_eq!(opened.grids, [("transform".to_string(), 1)]),
            3 => assert_eq!(opened.card_rewards, 1),
            4 => assert_eq!(opened.potions, 1),
            5 => assert_eq!(opened.grids, [("upgrade".to_string(), 1)]),
            _ => assert_eq!(opened.grids, [("purge".to_string(), 1)]),
        }
    }

    press(&mut state, "Obtain a random Potion");
    assert_eq!(resolve(&mut state).potions, 1);

    let relics = state.relics.len();
    press(&mut state, &format!("Obtain {} random Relics", q([2, 4, 6])));
    resolve(&mut state);
    assert!(state.relics.len() >= relics + q([2, 4, 6]) as usize);

    let rares = q([1, 2, 2]);
    press(&mut state, &format!("Choose {rares} rare Card{} to obtain", plural(rares)));
    assert_eq!(resolve(&mut state).rare_card_rewards, rares as usize);

    press(&mut state, &format!("Choose {rares} boss Relic{}", plural(rares)));
    assert_eq!(resolve(&mut state).boss_relic_choices, q([1, 2, 2]) as usize);

    if act > 2 {
        press(&mut state, &format!("Choose {} Cards to obtain", q([0, 3, 5])));
        assert_eq!(resolve(&mut state).card_rewards, q([0, 3, 5]) as usize);
        let removes = q([0, 1, 2]);
        let expected: &[&str] = if removes == 1 {
            &["Remove a Card from your deck", "Skip"]
        } else {
            &["Remove 2 Cards from your deck", "Remove a Card from your deck", "Skip"]
        };
        assert_eq!(quick_start_labels(&state), expected);
        let deck = state.deck.len();
        press(&mut state, expected[0]);
        assert_eq!(resolve(&mut state).grids, [("purge".to_string(), removes)]);
        assert_eq!(state.deck.len(), deck - removes as usize);
    }

    let upgrades = q([2, 4, 6]);
    press(&mut state, &format!("Upgrade {upgrades} Cards"));
    let upgraded = state.deck.iter().filter(|c| c.upgraded).count();
    resolve(&mut state);
    assert_eq!(state.deck.iter().filter(|c| c.upgraded).count(), upgraded + upgrades as usize);

    // Nothing so far left Act 1's dungeon; the run is scored as one that beat the act before.
    assert_eq!((state.act, state.floor), (1, 0));
    assert_eq!(progress_floor(&state), BOSS_FLOORS[act as usize - 2] + 1);
    // Nothing here can kill, unless removing a card costs HP (Parasite, e.g. from a cursed
    // blessing) and the merchant could remove it.
    let parasite = state.deck.iter().any(|c| c.id == "BGParasite");
    assert_eq!(min_outcome_floor(&state), progress_floor(&state) + u8::from(!parasite));

    press(&mut state, "Visit the Merchant");
    assert!(matches!(state.current_screen(), Screen::Shop { .. }), "{:?}", state.current_screen());
    assert_eq!(state.floor, 1);
    state
}

fn leave_shop(state: &mut GameState) {
    state.apply(&Action::LeaveShop);
}

#[test]
fn a_quick_start_to_the_city_gives_its_rewards_then_starts_act_2_healed() {
    for seed in 0..10 {
        let mut state = walk_to_merchant(seed, 3, 2);
        leave_shop(&mut state);
        assert!(matches!(state.current_screen(), Screen::Map { .. }));
        assert_eq!((state.act, state.floor, state.hp), (2, 1, state.max_hp));
        assert_eq!(progress_floor(&state), BOSS_FLOORS[0] + 1);
        assert_eq!(min_outcome_floor(&state), BOSS_FLOORS[0] + 2);
        // Into Act 2's first room: mod floor 2, scored like any run's first Act 2 room.
        let travel = state.available_actions().into_iter().next().unwrap();
        state.apply(&travel);
        assert_eq!((state.act, state.floor, progress_floor(&state)), (2, 2, BOSS_FLOORS[0] + 2));
    }
}

#[test]
fn quick_starts_to_the_beyond_and_the_ending() {
    for seed in 0..5 {
        let mut state = walk_to_merchant(seed, 3, 3);
        leave_shop(&mut state);
        assert_eq!((state.act, state.hp), (3, state.max_hp));
        assert!(state.keys.is_empty());

        let mut state = walk_to_merchant(seed, 4, 4);
        leave_shop(&mut state);
        assert_eq!(state.act, 4);
        assert!(state.keys.ruby && state.keys.emerald && state.keys.sapphire);
    }
}

#[test]
fn skipping_the_transform_and_the_removal() {
    let mut state = at_offer(7, 3);
    press(&mut state, "Quick Start (skip to the Beyond)");
    press(&mut state, "Obtain 7 Gold");
    press(&mut state, "Choose 4 Cards to obtain");
    resolve(&mut state);
    let deck: Vec<_> = state.deck.iter().map(|c| c.id.clone()).collect();
    press(&mut state, "Skip");
    assert!(matches!(state.current_screen(), Screen::QuickStart { step: 4, .. }));
    assert_eq!(deck, state.deck.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
}

#[test]
fn boss_relic_and_potion_screens_use_up_a_card_pack() {
    // In the Neow room, combatRewardScreen.open() draws a card reward that the quick start
    // then drops (as for Neow's three potions).
    let mut state = at_offer(4, 3);
    press(&mut state, "Quick Start (skip to the City)");
    for label in ["Obtain 6 Gold", "Choose 4 Cards to obtain", "Skip"] {
        press(&mut state, label);
        resolve(&mut state);
    }
    while matches!(state.current_screen(), Screen::QuickStart { step: 4, .. }) {
        let label = quick_start_labels(&state)[0].clone();
        press(&mut state, &label);
        resolve(&mut state);
    }
    let deck_before: Vec<String> = state.reward_pools.as_ref().unwrap().card_deck.contents()
        .into_iter().map(String::from).collect();
    press(&mut state, "Obtain a random Potion");
    let deck_after: Vec<String> = state.reward_pools.as_ref().unwrap().card_deck.contents()
        .into_iter().map(String::from).collect();
    let mut rotated = deck_before.clone();
    rotated.rotate_left(3);
    assert_eq!(deck_after, rotated);
}
