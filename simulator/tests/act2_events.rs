//! Act 2 events (`BoardGame.java`: events registered for `BGTheCity`). Each test cites the
//! Java it was derived from, under `BoardGame/events/` unless another path is given.

use std::collections::{BTreeMap, BTreeSet};

use sts_simulator::dungeon::generate_act_map;
use sts_simulator::effects::{Effect, ResolvedTarget};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::{
    card_db, event_db, pools, relic_db, ActMap, Action, Card, GameState, MapChoice, MapNodeKind,
    MonsterState, Potion, Relic, Reward, Rng, Screen,
};

const BREW: &str = "BoardGame:BGGamblersBrew";
const BLOCK: &str = "BoardGame:BGBlock Potion";
const FIRE: &str = "BoardGame:BGFire Potion";

fn relic(id: &str) -> Relic {
    let counter = relic_db::lookup(id).and_then(|r| r.initial_counter).unwrap_or(-1);
    Relic { id: id.into(), name: id.into(), counter, clickable: false, pulsing: false }
}

fn potion(id: &str) -> Option<Potion> {
    Some(Potion { id: id.into(), name: id.into() })
}

fn card(id: &str, upgraded: bool) -> Card {
    let info = card_db::lookup(id).unwrap();
    let card_type = format!("{:?}", info.card_type).to_uppercase();
    Card { id: id.into(), name: id.into(), cost: info.effective_cost(upgraded), card_type, upgraded }
}

/// A seed whose first die rolls are `rolls`.
fn seed_for_rolls(rolls: &[u8]) -> u64 {
    (0..).find(|&seed| {
        let mut rng = Rng::from_seed(seed);
        rolls.iter().all(|&r| rng.roll_die(6) == r)
    }).unwrap()
}

/// An Act 2 run about to enter `event_id`, with 8/10 HP, 10 Gold, a Burning Blood and no potions.
fn before_event(event_id: &str, node_seed: u64) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(7, 2).unwrap();
    state.screen.clear();
    state.effect_queue.clear();
    state.act = 2;
    state.hp = 8;
    state.max_hp = 10;
    state.gold = 10;
    state.relics = vec![relic("BoardGame:BurningBlood")];
    state.potions = vec![None, None];
    let (mut map, _) = generate_act_map(2, &mut Rng::from_seed(7));
    let nodes = std::sync::Arc::make_mut(&mut map.nodes);
    let idx = nodes.iter().position(|n| n.kind == MapNodeKind::Event).unwrap();
    nodes[idx].encounter = Some(event_id.into());
    nodes[idx].seed = node_seed;
    let available = MapChoice { label: "Event".into(), kind: MapNodeKind::Event, node_index: idx };
    state.map = Some(map);
    state.push_screen(Screen::Map { current_node: 0, available_nodes: vec![available] });
    state
}

fn enter(state: &mut GameState) {
    state.apply(&Action::TravelTo { kind: MapNodeKind::Event, label: "Event".into(), choice_index: 0 });
}

fn at_event(event_id: &str, setup: impl FnOnce(&mut GameState)) -> GameState {
    let mut state = before_event(event_id, 0);
    setup(&mut state);
    enter(&mut state);
    state
}

fn choices(state: &GameState) -> Vec<String> {
    match state.current_screen() {
        Screen::ChoiceSelect { choices, .. } => choices.iter().map(|(l, _)| l.clone()).collect(),
        other => panic!("expected a choice, got {other:?}"),
    }
}

/// Pick the one choice whose label starts with `prefix`.
fn pick(state: &mut GameState, prefix: &str) {
    let matching: Vec<Action> = state.available_actions().into_iter()
        .filter(|a| matches!(a, Action::PickChoice { label, .. } if label.starts_with(prefix)))
        .collect();
    assert_eq!(matching.len(), 1, "{prefix:?} among {:?}", choices(state));
    state.apply(&matching[0]);
}

/// The potion discards and uses on offer.
fn discards(state: &GameState) -> Vec<Action> {
    state.available_actions().into_iter()
        .filter(|a| matches!(a, Action::DiscardPotion { .. } | Action::UsePotion { .. }))
        .collect()
}

/// `potions/AbstractBGPotion.java:21-33`: potions are locked in the N'loth and Joust rooms and
/// nowhere else, until the player enters the next room.
#[test]
fn potions_are_locked_only_at_nloth_and_the_joust() {
    for id in event_db::act2_event_ids() {
        let mut state = at_event(id, |s| s.potions = vec![potion(FIRE), None]);
        let locked = ["BGNloth", "BGTheJoust"].contains(&id);
        assert_eq!(discards(&state).is_empty(), locked, "{id}");
        if locked {
            pick(&mut state, "Leave");
            assert_on_map(&state);
            assert!(discards(&state).is_empty(), "still in the room");
            let travel = state.available_actions().into_iter()
                .find(|a| matches!(a, Action::TravelTo { .. }))
                .unwrap();
            state.apply(&travel);
            assert!(!discards(&state).is_empty(), "in the next room");
        }
    }
}

/// A Gambler's Brew that is gone when its button is pressed changes nothing: the Wheel's roll
/// stands (`BGGremlinWheelGame.java:293-320`), and Lab, Accursed Blacksmith and the Joust are
/// lost (`slot>-1 && buttonPressed==1` in their `buttonEffect`).
#[test]
fn gamblers_brew_gone_when_picked() {
    let brew_choices = |id: &str, option: &str| {
        (0..200).find_map(|node_seed| {
            let mut state = before_event(id, node_seed);
            state.potions = vec![potion(BREW), None];
            state.misc_rng = Rng::from_seed(node_seed);
            enter(&mut state);
            pick(&mut state, option);
            let offered = state.available_actions().iter().any(|a| {
                matches!(a, Action::PickChoice { label, .. } if label.starts_with("Use Gambler's Brew"))
            });
            offered.then_some(state)
        }).unwrap_or_else(|| panic!("{id}: no roll offered the Brew"))
    };
    let summary = |s: &GameState| {
        (s.hp, s.max_hp, s.gold, s.deck.clone(), s.relics.clone(), s.screen.clone().into_iter().map(|s| format!("{s:?}")).collect::<Vec<_>>())
    };
    for (id, option, keep) in [
        ("BGTheJoust", "Bet 2 Gold", "Accept loss"),
        ("BGLab", "", "Accept loss"),
        ("BGAccursed Blacksmith", "Rummage", "Accept loss"),
        ("BGWheel of Change", "Spin", "Keep roll"),
    ] {
        let mut without = brew_choices(id, option);
        assert_eq!(without.potions[0], potion(BREW), "{id}: only spent when picked");
        without.potions = vec![None, None];
        let mut kept = without.clone();
        pick(&mut without, "Use Gambler's Brew");
        pick(&mut kept, keep);
        assert_eq!(summary(&without), summary(&kept), "{id}");
    }
}

/// Pick a card of the open grid with this purpose.
fn pick_grid(state: &mut GameState, purpose: &str, card_id: &str) {
    match state.current_screen() {
        Screen::Grid { purpose: p, .. } => assert_eq!(p, purpose),
        other => panic!("expected a grid, got {other:?}"),
    }
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == card_id))
        .unwrap_or_else(|| panic!("{card_id} is not on the grid"));
    state.apply(&action);
}

fn assert_on_map(state: &GameState) {
    assert!(matches!(state.current_screen(), Screen::Map { .. }), "{:?}", state.current_screen());
    assert!(state.effect_queue.is_empty() && state.waiting_effects.is_empty());
}

fn count(state: &GameState, id: &str) -> usize {
    state.deck.iter().filter(|c| c.id == id).count()
}

fn curses(state: &GameState) -> usize {
    state.deck.iter().filter(|c| c.card_type == "CURSE").count()
}

fn is_rare(id: &str) -> bool {
    pools::IRONCLAD_RARES.contains(&id)
}

fn card_reward(state: &GameState) -> &[Card] {
    match state.current_screen() {
        Screen::CardReward { cards, .. } => cards,
        other => panic!("expected a card reward, got {other:?}"),
    }
}

fn rewards(state: &GameState) -> &[Reward] {
    match state.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards,
        other => panic!("expected rewards, got {other:?}"),
    }
}

fn round_trip(state: &GameState) -> GameState {
    let mut restored = GameState::from_json(&state.to_json_with_stack().unwrap()).unwrap();
    // The nodes' events aren't serialized, and some of them lock the potions.
    restored.map = state.map.clone();
    assert_eq!(restored.available_actions(), state.available_actions());
    assert_eq!(restored.effect_queue, state.effect_queue);
    assert_eq!(restored.waiting_effects, state.waiting_effects);
    restored
}

// ── The pool ──

/// `BoardGame.java` registrations for `BGTheCity.ID` without an ascension condition; IDs are
/// each class's `ID`.
#[test]
fn act2_pool_is_the_mods_14_events() {
    let expected = BTreeSet::from([
        "BGWheel of Change", "BGGolden Shrine", "BGCursed Tome", "BGBack to Basics", "BGDrug Dealer",
        "BGDesigner", "BGThe Woman in Blue", "BGBeggar", "BGKnowing Skull", "BGANoteForYourself",
        "BGColosseum", "BGNloth", "BGWeMeetAgain", "BGTheJoust",
    ]);
    let ids = event_db::act2_event_ids();
    assert_eq!(ids.len(), 14);
    assert_eq!(ids.iter().copied().collect::<BTreeSet<_>>(), expected);

    let mut seen = BTreeSet::new();
    for seed in 0..200 {
        let (map, _) = generate_act_map(2, &mut Rng::from_seed(seed));
        let events: Vec<&str> = map.nodes.iter()
            .filter(|n| n.kind == MapNodeKind::Event)
            .map(|n| n.encounter.as_deref().unwrap())
            .collect();
        assert_eq!(events.iter().collect::<BTreeSet<_>>().len(), events.len(), "an event repeats");
        seen.extend(events.into_iter().map(|e| event_db::lookup(e).unwrap().id));
    }
    assert_eq!(seen, expected);
}

// ── Events without follow-ups ──

/// `BGGoldShrine.java:65-88`.
#[test]
fn golden_shrine() {
    let start = at_event("BGGolden Shrine", |_| {});
    assert_eq!(choices(&start).len(), 2, "no leave option (line 45)");

    let mut pray = start.clone();
    pick(&mut pray, "Pray");
    assert_eq!((pray.gold, curses(&pray)), (12, 0));
    assert_on_map(&pray);

    let mut desecrate = start.clone();
    pick(&mut desecrate, "Desecrate");
    assert_eq!((desecrate.gold, curses(&desecrate)), (17, 1));
    let curse = desecrate.deck.last().unwrap().id.clone();
    assert!(!desecrate.reward_pools.as_ref().unwrap().curse_deck.contents().contains(&curse.as_str()),
            "removeCardFromRewardDeck (line 80)");
    assert_on_map(&desecrate);
}

/// `BGCursedTome.java:107-117`: a curse, then a choice of 3 rare cards.
#[test]
fn cursed_tome_curse_for_a_chosen_rare() {
    let mut state = at_event("BGCursed Tome", |_| {});
    assert_eq!(choices(&state).len(), 3, "no leave option (lines 79-81)");
    let deck = state.deck.len();
    pick(&mut state, "Curse");
    assert_eq!((state.hp, curses(&state)), (8, 1));
    assert_eq!(card_reward(&state).len(), 3);
    assert!(card_reward(&state).iter().all(|c| is_rare(&c.id)), "forceRareRewards (line 112)");
    state.apply(&state.available_actions()[0].clone());
    assert_eq!(state.deck.len(), deck + 2);
    assert_on_map(&state);
}

/// `BGCursedTome.java:118-129`: 2 HP for a random rare card, which leaves the rare deck.
#[test]
fn cursed_tome_2_hp_for_a_random_rare() {
    let mut state = at_event("BGCursed Tome", |_| {});
    pick(&mut state, "Lose 2 HP");
    assert_eq!(state.hp, 6);
    let gained = state.deck.last().unwrap().id.clone();
    assert!(is_rare(&gained));
    assert!(!state.reward_pools.as_ref().unwrap().rare_deck.contents().contains(&gained.as_str()));
    assert_on_map(&state);
}

/// `BGCursedTome.java:130-137`: 1 HP for a normal card reward, which can be skipped.
#[test]
fn cursed_tome_1_hp_for_a_card() {
    let mut state = at_event("BGCursed Tome", |_| {});
    let deck = state.deck.len();
    pick(&mut state, "Lose 1 HP");
    assert_eq!(state.hp, 7);
    assert_eq!(card_reward(&state).len(), 3);
    state.apply(&Action::SkipCardReward);
    assert_eq!(state.deck.len(), deck);
    assert_on_map(&state);
}

/// HP loss in an event kills, and nothing after it happens.
#[test]
fn dying_to_an_option_ends_the_run() {
    let mut state = at_event("BGCursed Tome", |s| s.hp = 2);
    let deck = state.deck.len();
    pick(&mut state, "Lose 2 HP");
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
    assert_eq!(state.deck.len(), deck);
}

/// `BGBackToBasics.java:72-79`.
#[test]
fn back_to_basics_removes_a_card() {
    let mut state = at_event("BGBack to Basics", |_| {});
    let strikes = count(&state, "BGStrike_R");
    pick(&mut state, "Elegance");
    pick_grid(&mut state, "purge", "BGStrike_R");
    assert_eq!(count(&state, "BGStrike_R"), strikes - 1);
    assert_on_map(&state);
}

/// `BGBackToBasics.java:99-118`: the first Strike and the first Defend that can be upgraded.
#[test]
fn back_to_basics_upgrades_a_strike_and_a_defend() {
    let mut state = at_event("BGBack to Basics", |s| {
        let first = s.deck.iter_mut().find(|c| c.id == "BGStrike_R").unwrap();
        first.upgraded = true;
    });
    pick(&mut state, "Simplicity");
    let upgraded = |id: &str| state.deck.iter().filter(|c| c.id == id && c.upgraded).count();
    assert_eq!((upgraded("BGStrike_R"), upgraded("BGDefend_R")), (2, 1));
    assert_eq!(state.deck.iter().filter(|c| c.upgraded).count(), 3);
    assert_on_map(&state);
}

/// `BGDrugDealer.java:52-80`.
#[test]
fn drug_dealer() {
    let start = at_event("BGDrug Dealer", |_| {});
    assert_eq!(choices(&start).len(), 3);

    let mut upgrade = start.clone();
    pick(&mut upgrade, "Lose 1 HP");
    assert_eq!(upgrade.hp, 7);
    pick_grid(&mut upgrade, "upgrade", "BGBash");
    assert!(upgrade.deck.iter().any(|c| c.id == "BGBash" && c.upgraded));
    assert_on_map(&upgrade);

    let mut transform = start.clone();
    let deck = transform.deck.len();
    let strikes = count(&transform, "BGStrike_R");
    pick(&mut transform, "Lose 2 HP");
    assert_eq!(transform.hp, 6);
    pick_grid(&mut transform, "transform", "BGStrike_R");
    pick_grid(&mut transform, "transform", "BGStrike_R");
    assert_eq!((transform.deck.len(), count(&transform, "BGStrike_R")), (deck, strikes - 2));
    assert_on_map(&transform);

    let mut leave = start.clone();
    pick(&mut leave, "Leave");
    assert_eq!((leave.hp, leave.deck.len()), (8, deck));
    assert_on_map(&leave);
}

/// `BGDesigner.java:187-230`.
#[test]
fn designer_options() {
    let start = at_event("BGDesigner", |_| {});
    assert_eq!(choices(&start).len(), 4);
    let deck = start.deck.len();

    let mut adjust = start.clone();
    pick(&mut adjust, "Adjustments");
    pick_grid(&mut adjust, "upgrade", "BGBash");
    assert_eq!((adjust.gold, adjust.deck.len()), (8, deck));
    assert!(adjust.deck.iter().any(|c| c.id == "BGBash" && c.upgraded));
    assert_on_map(&adjust);

    let mut clean = start.clone();
    pick(&mut clean, "Clean Up");
    pick_grid(&mut clean, "purge", "BGDefend_R");
    assert_eq!((clean.gold, clean.deck.len()), (7, deck - 1));
    assert_on_map(&clean);

    // The removal comes first, then the upgrade from what is left (lines 77-92).
    let mut full = start.clone();
    pick(&mut full, "Full Service");
    pick_grid(&mut full, "purge", "BGBash");
    let Screen::Grid { cards, .. } = full.current_screen() else { panic!() };
    assert!(cards.iter().all(|c| c.id != "BGBash"));
    pick_grid(&mut full, "upgrade", "BGStrike_R");
    assert_eq!((full.gold, full.deck.len()), (5, deck - 1));
    assert_on_map(&full);

    let mut punch = start.clone();
    pick(&mut punch, "Punch");
    assert_eq!((punch.hp, punch.gold), (7, 10));
    assert_on_map(&punch);
}

/// `BGDesigner.java:162-181`.
#[test]
fn designer_locks() {
    let offered = |gold: u16, upgraded: bool| {
        let state = at_event("BGDesigner", |s| {
            s.gold = gold;
            s.deck.iter_mut().for_each(|c| c.upgraded = upgraded);
        });
        choices(&state).iter().map(|l| l.split(" (").next().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(offered(1, false), ["Punch"]);
    assert_eq!(offered(2, false), ["Adjustments", "Punch"]);
    assert_eq!(offered(4, false), ["Adjustments", "Clean Up", "Punch"]);
    assert_eq!(offered(5, false), ["Adjustments", "Clean Up", "Full Service", "Punch"]);
    assert_eq!(offered(5, true), ["Clean Up", "Punch"]);
}

/// `BGWomanInBlue.java:38-86`. `noCardsInRewards`: the rewards are potions only.
#[test]
fn woman_in_blue() {
    let start = at_event("BGThe Woman in Blue", |_| {});
    let card_deck = start.reward_pools.as_ref().unwrap().card_deck.contents();
    for (option, gold, potions) in [("Buy 1 Potion", 8, 1), ("Buy 2 Potions", 7, 2)] {
        let mut state = start.clone();
        pick(&mut state, option);
        assert_eq!(state.gold, gold);
        assert_eq!(rewards(&state).len(), potions);
        assert!(rewards(&state).iter().all(|r| r.potion.is_some()));
        assert_eq!(state.reward_pools.as_ref().unwrap().card_deck.contents(), card_deck, "no cards drawn");
        for _ in 0..potions {
            state.apply(&Action::TakeReward { choice_index: 0 });
        }
        assert_eq!(state.potions.iter().flatten().count(), potions);
        if !matches!(state.current_screen(), Screen::Map { .. }) {
            state.apply(&Action::Proceed);
        }
        assert_on_map(&state);
    }
    let mut leave = start.clone();
    pick(&mut leave, "Leave");
    assert_eq!((leave.hp, leave.gold), (7, 10));
    assert_on_map(&leave);

    assert_eq!(choices(&at_event("BGThe Woman in Blue", |s| s.gold = 1)).len(), 1);
    assert_eq!(choices(&at_event("BGThe Woman in Blue", |s| s.gold = 2)).len(), 2);
}

/// `BGBeggar.java:33-110`.
#[test]
fn beggar() {
    let start = at_event("BGBeggar", |_| {});
    let deck = start.deck.len();
    let mut give = start.clone();
    pick(&mut give, "Offer Gold");
    pick_grid(&mut give, "purge", "BGStrike_R");
    assert_eq!((give.gold, give.deck.len()), (8, deck - 1));
    assert_on_map(&give);

    let mut leave = start.clone();
    pick(&mut leave, "Leave");
    assert_eq!((leave.gold, leave.deck.len()), (10, deck));
    assert_on_map(&leave);

    assert_eq!(choices(&at_event("BGBeggar", |s| s.gold = 1)), ["Leave"]);
}

/// `BGANoteForYourself.java`: the mod's options give other characters' cards.
#[test]
fn note_for_yourself_does_nothing() {
    let mut state = at_event("BGANoteForYourself", |_| {});
    assert_eq!(choices(&state).len(), 1);
    let before = (state.hp, state.gold, state.deck.clone(), state.relics.clone());
    pick(&mut state, "Take Nothing");
    assert_eq!((state.hp, state.gold, state.deck.clone(), state.relics.clone()), before);
    assert_on_map(&state);
}

// ── Knowing Skull ──

/// `BGKnowingSkull.java:107-223`: two different rewards, 1 HP each, then it is over.
#[test]
fn knowing_skull_every_order() {
    let names = ["A Pick Me Up?", "Riches?", "Success?"];
    let start = at_event("BGKnowing Skull", |_| {});
    assert_eq!(choices(&start).len(), 3, "no leaving before the first reward (lines 101-104)");
    let deck = start.deck.len();
    for first in names {
        for second in names.into_iter().filter(|&n| n != first) {
            let mut state = start.clone();
            for (i, name) in [first, second].into_iter().enumerate() {
                pick(&mut state, name);
                assert_eq!(state.hp, 7 - i as u16, "1 HP before the reward");
                if name == "Success?" {
                    assert_eq!(card_reward(&state).len(), 3);
                    state.apply(&state.available_actions()[0].clone());
                }
                if i == 0 {
                    let options = choices(&state);
                    assert_eq!(options.len(), 3);
                    assert!(options.iter().all(|l| !l.starts_with(first)));
                    assert_eq!(options[2], "Leave");
                }
            }
            let took = |name| u16::from([first, second].contains(&name));
            assert_eq!(state.potions.iter().flatten().count() as u16, took(names[0]));
            assert_eq!(state.gold, 10 + 3 * took(names[1]));
            assert_eq!(state.deck.len() as u16, deck as u16 + took(names[2]));
            assert_on_map(&state);
        }
        let mut leave = start.clone();
        pick(&mut leave, first);
        if first == "Success?" {
            leave.apply(&Action::SkipCardReward);
        }
        pick(&mut leave, "Leave");
        assert_eq!(leave.hp, 7);
        assert_on_map(&leave);
    }
}

/// `BGKnowingSkull.java:171-183`: no draw with Sozu; with full slots the potion is drawn and lost.
#[test]
fn knowing_skull_potion_without_room() {
    let top = |s: &GameState| s.reward_pools.as_ref().unwrap().potion_deck.contents()[0].to_string();
    let mut sozu = at_event("BGKnowing Skull", |s| s.relics.push(relic("BGSozu")));
    let next = top(&sozu);
    pick(&mut sozu, "A Pick Me Up?");
    assert_eq!((sozu.hp, sozu.potions.iter().flatten().count()), (7, 0));
    assert_eq!(top(&sozu), next);

    let mut full = at_event("BGKnowing Skull", |s| s.potions = vec![potion(BLOCK), potion(FIRE)]);
    let next = top(&full);
    pick(&mut full, "A Pick Me Up?");
    assert_eq!(full.potions, [potion(BLOCK), potion(FIRE)]);
    assert_eq!(full.reward_pools.as_ref().unwrap().potion_deck.contents().last(), Some(&next.as_str()));
}

/// A player killed by the first reward isn't asked again.
#[test]
fn knowing_skull_death() {
    let mut state = at_event("BGKnowing Skull", |s| s.hp = 1);
    pick(&mut state, "Riches?");
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
    assert_eq!(state.gold, 10);
}

// ── Tradeable relics ──

/// Every relic with the tier in its constructor, and `usableAsPayment` overrides, from
/// `relics/*.java`. `AbstractBGRelic.java:35-37`: not BOSS, STARTER or SPECIAL.
#[test]
fn tradeable_relics_match_the_java() {
    let never = [
        // BOSS
        "BGAstrolabe", "BGBlack Blood", "BGCalling Bell", "BGCoffee Dripper", "BGCursed Key",
        "BGEctoplasm", "BGEmpty Cage", "BGEnchiridion", "BGFrozenCore", "BGFusion Hammer",
        "BGHolyWater", "BGMarkOfPain", "BGNinjaScroll", "BGOrrery", "BGPandora's Box",
        "BGRing of the Serpent", "BGSnecko Eye", "BGSozu", "BGTiny House",
        "BGWhite Beast Statue", "BGWristBlade",
        // STARTER, SPECIAL
        "BoardGame:BurningBlood", "BoardGame:BGTheDieRelic", "BGDiscardedOld Coin",
        // RARE, but BGOldCoin overrides usableAsPayment to return false
        "BGOld Coin",
    ];
    let always = [
        // COMMON
        "BGAkabeko", "BGAnchor", "BGBag of Preparation", "BGBlood Vial", "BGCaptainsWheel",
        "BGCentennialPuzzle", "BGDuality", "BGHappy Flower", "BGInkBottle", "BGLantern",
        "BGNilry's Codex", "BGOddly Smooth Stone", "BGOmamori", "BGOrichalcum", "BGPen Nib",
        "BGPocketwatch", "BGRedMask", "BGRed Skull", "BGRegal Pillow", "BGRunic Pyramid",
        "BGStoneCalendar", "BGSundial", "BGTheBoot", "BGTungstenRod", "BGVajra",
        // UNCOMMON
        "BGBlue Candle", "BGGolden Idol", "BGGremlin Horn", "BGHornCleat", "BGMeat on the Bone",
        "BGMercury Hourglass", "BGMummified Hand", "BGMutagenicStrength", "BGNecronomicon",
        "BGSelf Forming Clay", "BGSsserpentHead", "BGStrikeDummy", "BGTheCourier",
        // RARE
        "BGBird Faced Urn", "BGCalipers", "BGCharonsAshes", "BGDead Branch", "BGDu-Vu Doll",
        "BGGambling Chip", "BGGoldenEye", "BGIce Cream", "BGIncense Burner", "BGPeace Pipe",
        "BGSecretPortalRelic",
        // SHOP
        "BGDollysMirror", "BGTheAbacus", "BGToolbox",
    ];
    // BGMoltenEgg2.java:26-28, BGToxicEgg2.java:21-23, BGWingBoots.java: counter > 0;
    // BGWarPaint.java:37, BGWhetstone.java: counter > -2.
    let by_counter = [
        ("BGMolten Egg 2", 0), ("BGToxic Egg 2", 0), ("BGWingedGreaves", 0),
        ("BGWar Paint", -2), ("BGWhetstone", -2),
    ];

    let mut expected = BTreeMap::new();
    expected.extend(never.map(|id| (id, [false; 4])));
    expected.extend(always.map(|id| (id, [true; 4])));
    let counters = [-2, -1, 0, 1];
    expected.extend(by_counter.map(|(id, min)| (id, counters.map(|c| c > min))));

    let ids = relic_db::all_relic_ids();
    assert_eq!(ids.iter().copied().collect::<BTreeSet<_>>(), expected.keys().copied().collect());
    for id in ids {
        let actual = counters.map(|counter| relic_db::is_tradeable(&Relic { counter, ..relic(id) }));
        assert_eq!(actual, expected[id], "{id} with counters {counters:?}");
    }
}

/// `AbstractPlayer.loseRelic` (base game): the loop never breaks, so the last relic with the
/// ID is the one removed.
#[test]
fn losing_a_relic_removes_the_last_copy() {
    let mut state = at_event("BGTheJoust", |s| {
        s.relics = vec![
            Relic { counter: 3, ..relic("BGMolten Egg 2") },
            relic("BGAnchor"),
            Relic { counter: 1, ..relic("BGMolten Egg 2") },
            relic("BGVajra"),
        ];
    });
    pick(&mut state, "Bet a Relic");
    assert_eq!(choices(&state).len(), 3, "copies are one choice");
    pick(&mut state, "Pay: BGMolten Egg 2");
    let left: Vec<(&str, i32)> = state.relics.iter().map(|r| (r.id.as_str(), r.counter)).collect();
    assert_eq!(left, [("BGMolten Egg 2", 3), ("BGAnchor", -1), ("BGVajra", -1)]);
}

// ── N'loth ──

/// `BGNloth.java:88-100`: lose the picked relic, then choose one of 3 rare cards.
#[test]
fn nloth_takes_a_random_tradeable_relic() {
    let start = at_event("BGNloth", |s| {
        s.relics.extend(["BGAnchor", "BGVajra", "BGSozu", "BGLantern"].map(relic));
        s.relics.push(Relic { counter: -2, ..relic("BGWhetstone") });
    });
    let mut taken = BTreeSet::new();
    for seed in 0..60 {
        let mut state = start.clone();
        state.misc_rng = Rng::from_seed(seed);
        pick(&mut state, "Give a Random Relic");
        let lost: Vec<&str> = start.relics.iter().map(|r| r.id.as_str()).filter(|id| !state.has_relic(id)).collect();
        assert_eq!(lost.len(), 1);
        taken.insert(lost[0].to_string());
        assert!(card_reward(&state).iter().all(|c| is_rare(&c.id)));
        state.apply(&state.available_actions()[0].clone());
        assert_eq!(state.deck.len(), start.deck.len() + 1);
        assert_on_map(&state);
    }
    assert_eq!(taken, ["BGAnchor", "BGLantern", "BGVajra"].map(String::from).into());

    // Search reseeds misc_rng, so it can't see which relic goes.
    let picked: BTreeSet<Vec<String>> = (0..20).map(|seed| {
        let mut state = start.clone();
        state.determinize(seed);
        pick(&mut state, "Give a Random Relic");
        state.relics.iter().map(|r| r.id.clone()).collect()
    }).collect();
    assert!(picked.len() > 1);
}

/// `BGNloth.java:101-151`: the chosen potion for a random rare card.
#[test]
fn nloth_potion_and_leave() {
    let start = at_event("BGNloth", |s| s.potions = vec![potion(BLOCK), None, potion(FIRE)]);
    assert_eq!(choices(&start).len(), 2, "no tradeable relic (line 74)");
    let mut state = start.clone();
    pick(&mut state, "Give a Potion");
    assert_eq!(choices(&state).len(), 2);
    pick(&mut state, &format!("Give potion: {FIRE}"));
    assert_eq!(state.potions, [potion(BLOCK), None, None]);
    assert!(is_rare(&state.deck.last().unwrap().id));
    assert_on_map(&state);

    // Potions can't be discarded here, not even once the event is over
    // (potions/AbstractBGPotion.java:21-33 checks the room's event).
    let mut choosing = start.clone();
    pick(&mut choosing, "Give a Potion");
    for s in [&start, &choosing, &state] {
        assert!(discards(s).is_empty());
    }

    let mut leave = at_event("BGNloth", |_| {});
    assert_eq!(choices(&leave), ["Leave"]);
    pick(&mut leave, "Leave");
    assert_on_map(&leave);
}

// ── We Meet Again ──

/// `BGWeMeetAgain.java:123-155`.
#[test]
fn we_meet_again() {
    let start = at_event("BGWeMeetAgain", |s| {
        s.relics.push(relic("BGAnchor"));
        s.deck.push(card("BGInflame", false));
        s.deck.push(card("BGFeed", true));
        s.deck.push(card("BGAnger", false));
        s.deck.push(card("BGRegret", false));
    });
    assert_eq!(choices(&start).len(), 4);
    let top = start.reward_pools.as_ref().unwrap().relic_deck.contents()[0].to_string();

    let mut gold = start.clone();
    pick(&mut gold, "Give 4 Gold");
    assert_eq!(gold.gold, 6);
    assert_eq!((gold.relics.len(), &gold.relics[2].id), (3, &top));
    assert_on_map(&gold);

    let mut swap = start.clone();
    pick(&mut swap, "Give a Relic");
    assert_eq!(choices(&swap), ["Pay: BGAnchor"]);
    assert_eq!(swap.relics.len(), 2, "the new relic comes after the old one is gone");
    pick(&mut swap, "Pay: BGAnchor");
    assert_eq!((swap.relics.len(), &swap.relics[1].id), (2, &top));
    assert_on_map(&swap);

    // getRanwiddableCards (lines 85-95): rare and uncommon purgeable cards.
    let mut give = start.clone();
    pick(&mut give, "Give a Card");
    let Screen::Grid { cards, .. } = give.current_screen() else { panic!() };
    assert_eq!(cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["BGInflame", "BGFeed"]);
    pick_grid(&mut give, "purge", "BGFeed");
    assert_eq!((count(&give, "BGFeed"), &give.relics[2].id), (0, &top));
    assert_on_map(&give);

    let mut attack = start.clone();
    pick(&mut attack, "Attack");
    assert_eq!((attack.hp, attack.gold, attack.relics.len()), (8, 10, 2));
    assert_on_map(&attack);
}

/// `BGWeMeetAgain.java:58-82`.
#[test]
fn we_meet_again_locks() {
    let offered = |gold, extra: &dyn Fn(&mut GameState)| {
        choices(&at_event("BGWeMeetAgain", |s| { s.gold = gold; extra(s); }))
    };
    assert_eq!(offered(3, &|_| {}), ["Attack"]);
    assert_eq!(offered(3, &|s| s.deck.push(card("BGRegret", false))), ["Attack"], "curses have rarity CURSE");
    assert_eq!(offered(4, &|_| {}), ["Give 4 Gold (Relic)", "Attack"]);
    assert_eq!(offered(3, &|s| s.relics.push(relic("BGVajra"))), ["Give a Relic (Relic)", "Attack"]);
    assert_eq!(offered(3, &|s| s.deck.push(card("BGInflame", false))), ["Give a Card (Relic)", "Attack"]);
}

// ── The Joust ──

fn joust(rolls: &[u8], setup: impl FnOnce(&mut GameState)) -> GameState {
    let mut state = before_event("BGTheJoust", seed_for_rolls(rolls));
    setup(&mut state);
    enter(&mut state);
    state
}

/// `BGTheJoust.java:115-133`.
#[test]
fn joust_locks() {
    assert_eq!(choices(&joust(&[1], |s| s.gold = 1)), ["Leave"]);
    assert_eq!(choices(&joust(&[1], |s| s.gold = 2)), ["Bet 2 Gold (Win 6)", "Leave"]);
    let all = joust(&[1], |s| {
        s.relics.push(relic("BGAnchor"));
        s.potions[1] = potion(FIRE);
    });
    assert_eq!(choices(&all), ["Bet 2 Gold (Win 6)", "Bet a Relic (Win 6 Gold)", "Bet a Potion (Win 6 Gold)", "Leave"]);
    let mut leave = all.clone();
    pick(&mut leave, "Leave");
    assert_eq!((leave.gold, leave.relics.len()), (10, 2));
    assert_on_map(&leave);
}

/// `BGTheJoust.java:180-224`: 4 or more wins 6 Gold.
#[test]
fn joust_plain_rolls() {
    for roll in 1..=6 {
        let mut state = joust(&[roll], |_| {});
        pick(&mut state, "Bet 2 Gold");
        assert_eq!(state.gold, if roll >= 4 { 14 } else { 8 }, "rolled {roll}");
        assert_on_map(&state);
    }
}

/// `BGTheJoust.java:184-207`: Abacus wins on a 3, Toolbox on a 1, and Gambling Chip rerolls a
/// loss once, with the same two checks.
#[test]
fn joust_die_relics() {
    let gold = |relics: &[&str], rolls: &[u8]| {
        let mut state = joust(rolls, |s| s.relics.extend(relics.iter().map(|id| relic(id))));
        pick(&mut state, "Bet 2 Gold");
        assert_on_map(&state);
        state.gold
    };
    let (win, lose) = (14, 8);
    for roll in 1..=3 {
        assert_eq!(gold(&["BGTheAbacus"], &[roll]), if roll == 3 { win } else { lose });
        assert_eq!(gold(&["BGToolbox"], &[roll]), if roll == 1 { win } else { lose });
    }
    for second in 1..=6 {
        assert_eq!(gold(&["BGGambling Chip"], &[2, second]), if second >= 4 { win } else { lose });
    }
    assert_eq!(gold(&["BGGambling Chip"], &[5, 1]), win, "a win isn't rerolled");
    assert_eq!(gold(&["BGGambling Chip", "BGTheAbacus"], &[2, 3]), win);
    assert_eq!(gold(&["BGGambling Chip", "BGToolbox"], &[2, 1]), win);
    assert_eq!(gold(&["BGGambling Chip", "BGToolbox"], &[2, 3]), lose);
}

/// `BGTheJoust.java:153-160`: the wagered relic is gone before the roll checks for it.
#[test]
fn joust_bet_a_relic() {
    let start = joust(&[3], |s| s.relics.extend(["BGTheAbacus", "BGAnchor"].map(relic)));
    for (bet, gold) in [("Pay: BGTheAbacus", 10),("Pay: BGAnchor", 16)] {
        let start = start.clone();
        let mut state = start.clone();
        pick(&mut state, "Bet a Relic");
        assert_eq!(choices(&state).len(), 2);
        assert_eq!(state.gold, 10, "not rolled yet");
        pick(&mut state, bet);
        assert_eq!((state.gold, state.relics.len()), (gold, 2), "{bet}");
        assert_on_map(&state);
    }
}

/// `BGTheJoust.java:164-172, 246-265`.
#[test]
fn joust_bet_a_potion() {
    let mut state = joust(&[6], |s| s.potions = vec![potion(BLOCK), potion(FIRE)]);
    pick(&mut state, "Bet a Potion");
    // Potions can't be discarded here (potions/AbstractBGPotion.java:21-33).
    assert!(discards(&state).is_empty());

    pick(&mut state, &format!("Give potion: {BLOCK}"));
    assert_eq!((state.gold, &state.potions[..]), (16, &[None, potion(FIRE)][..]));
    assert_on_map(&state);
}

/// `BGTheJoust.java:228-234, 266-282`: after a loss, a Gambler's Brew still wins 6 Gold,
/// unless it was the wager.
#[test]
fn joust_gamblers_brew() {
    let start = joust(&[2], |s| s.potions = vec![potion(FIRE), potion(BREW)]);

    let mut kept = start.clone();
    pick(&mut kept, "Bet 2 Gold");
    assert_eq!((kept.gold, choices(&kept).len()), (8, 2));
    let mut accept = kept.clone();
    pick(&mut accept, "Accept loss");
    assert_eq!((accept.gold, &accept.potions[1]), (8, &potion(BREW)));
    assert_on_map(&accept);
    pick(&mut kept, "Use Gambler's Brew");
    assert_eq!((kept.gold, &kept.potions[..]), (14, &[potion(FIRE), None][..]));
    assert_on_map(&kept);

    let mut bet = start.clone();
    pick(&mut bet, "Bet a Potion");
    pick(&mut bet, &format!("Give potion: {BREW}"));
    assert_eq!((bet.gold, &bet.potions[..]), (10, &[potion(FIRE), None][..]));
    assert_on_map(&bet);
}

// ── The Colosseum ──

fn colosseum(option: &str, setup: impl FnOnce(&mut GameState)) -> GameState {
    let mut state = at_event("BGColosseum", setup);
    assert_eq!(choices(&state).len(), 2);
    pick(&mut state, option);
    state
}

/// The fight's encounter ID.
fn encounter(state: &GameState) -> String {
    match state.active_combat() {
        Some(Screen::Combat { encounter, .. }) => encounter.clone(),
        _ => panic!("no fight: {:?}", state.current_screen()),
    }
}

/// Kill everything in the fight with an effect, as a card would.
fn win_fight(state: &mut GameState) {
    let Some(i) = state.screen.iter().rposition(|s| matches!(s, Screen::Combat { .. })) else { panic!("no fight") };
    state.screen.truncate(i + 1);
    state.effect_queue.clear();
    let Screen::Combat { monsters, die_locked, player_energy, hand, .. } = state.current_screen_mut() else { panic!() };
    *die_locked = true;
    *player_energy = 3;
    for m in monsters.iter_mut() {
        m.powers.clear();
        m.block = 0;
        m.hp = 1;
    }
    let (first, rest) = monsters.split_first_mut().unwrap();
    for m in rest {
        m.state = MonsterState::Dead;
        m.hp = 0;
    }
    assert_eq!(first.state, MonsterState::Alive);
    hand.clear();
    hand.push(serde_json::from_value(serde_json::to_value(card("BGStrike_R", false)).unwrap()).unwrap());
    let play = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PlayCard { .. }))
        .unwrap();
    state.apply(&play);
}

/// `BGColosseum.java:53-62`: the next encounter of the act's list, with its own rewards.
#[test]
fn colosseum_encounter() {
    for id in encounter_db::encounter_pool(2, EncounterPool::Strong) {
        let mut state = colosseum("Fight an Encounter", |s| {
            let map = s.map.as_mut().unwrap();
            std::sync::Arc::make_mut(&mut map.spares).hallway = Some(id.into());
        });
        assert_eq!(encounter(&state), id);
        win_fight(&mut state);
        let spec = encounter_db::rewards_for(id).unwrap();
        let mut expected = Vec::new();
        if spec.gold > 0 { expected.push("GOLD"); }
        if spec.potion { expected.push("POTION"); }
        expected.push("CARD");
        assert_eq!(rewards(&state).iter().map(|r| r.reward_type.as_str()).collect::<Vec<_>>(), expected, "{id}");
        if spec.gold > 0 {
            assert_eq!(rewards(&state)[0].gold, Some(spec.gold));
        }
        assert_eq!(rewards(&state).last().unwrap().cards.len(), 3);
        state.apply(&Action::Proceed);
        assert_on_map(&state);
        let Screen::Map { available_nodes, .. } = state.current_screen() else { panic!() };
        assert!(!available_nodes.is_empty(), "the run goes on from the event's node");
    }
}

/// `BGColosseum.java:63-74`: the next elite, a relic drawn when the fight starts, and upgraded
/// cards (`dungeons/AbstractBGDungeon.java:344`). A White Beast Statue adds a potion between
/// them (lines 640-645).
#[test]
fn colosseum_elite() {
    for id in encounter_db::encounter_pool(2, EncounterPool::Elite) {
        for statue in [false, true] {
            let mut top = String::new();
            let mut state = colosseum("Fight an Elite", |s| {
                let map = s.map.as_mut().unwrap();
                std::sync::Arc::make_mut(&mut map.spares).elite = Some(id.into());
                if statue {
                    s.relics.push(relic("BGWhite Beast Statue"));
                }
                top = s.reward_pools.as_ref().unwrap().relic_deck.contents()[0].to_string();
            });
            assert_eq!(encounter(&state), id);
            assert_eq!(state.reward_pools.as_ref().unwrap().relic_deck.contents().last(), Some(&top.as_str()),
                       "drawn at the start of the fight");
            win_fight(&mut state);
            let types: Vec<&str> = rewards(&state).iter().map(|r| r.reward_type.as_str()).collect();
            let expected: &[&str] = if statue {
                &["GOLD", "RELIC", "POTION", "UPGRADED_CARD"]
            } else {
                &["GOLD", "RELIC", "UPGRADED_CARD"]
            };
            assert_eq!(types, expected);
            assert_eq!(rewards(&state)[0].gold, Some(2));
            assert_eq!(rewards(&state)[1].relic.as_ref().unwrap().id, top);
            assert!(rewards(&state).last().unwrap().cards.iter().all(|c| c.upgraded));
            state.apply(&Action::TakeReward { choice_index: 1 });
            assert!(state.has_relic(&top) || top == "BGOld Coin");
            state.apply(&Action::Proceed);
            assert_on_map(&state);
        }
    }
}

/// `relics/BGMoltenEgg2.java:73`, `BGToxicEgg2.java:68`: an egg keeps its charge only in a
/// `MonsterRoomElite`, and the Colosseum is an `EventRoom`.
#[test]
fn colosseum_elite_cards_use_egg_charges() {
    let mut state = colosseum("Fight an Elite", |s| {
        s.relics.extend(["BGMolten Egg 2", "BGToxic Egg 2"].map(relic));
        let pools = s.reward_pools.as_mut().unwrap();
        while !matches!(card_db::lookup(pools.card_deck.contents()[0]).map(|i| i.card_type), Some(card_db::CardType::Attack)) {
            pools.card_deck.draw();
        }
    });
    win_fight(&mut state);
    let reward_index = rewards(&state).len() as u8 - 1;
    let attack = rewards(&state)[reward_index as usize].cards[0].clone();
    state.apply(&Action::TakeRewardCard { card: attack.clone(), reward_index, card_index: 0 });
    assert!(state.deck.iter().any(|c| c.id == attack.id && c.upgraded));
    let egg = |id: &str| state.relics.iter().find(|r| r.id == id).unwrap().counter;
    assert_eq!((egg("BGMolten Egg 2"), egg("BGToxic Egg 2")), (2, 3));
}

#[test]
fn colosseum_death_ends_the_run() {
    let mut state = colosseum("Fight an Elite", |s| s.hp = 1);
    for _ in 0..200 {
        if matches!(state.current_screen(), Screen::GameOver { .. }) {
            break;
        }
        let actions = state.available_actions();
        let end = actions.iter().find(|a| matches!(a, Action::EndTurn)).unwrap_or(&actions[0]).clone();
        state.apply(&end);
    }
    assert!(matches!(state.current_screen(), Screen::GameOver { victory: false }));
}

/// The relic is hidden until the fight ends, so a state read from JSON mid-fight draws one
/// from its own relic deck. The fight keeps its event rewards.
#[test]
fn colosseum_relic_is_redrawn_after_json() {
    let start = round_trip(&colosseum("Fight an Elite", |_| {}));
    let relics: BTreeSet<String> = (0..20).map(|seed| {
        let mut state = start.clone();
        state.determinize(seed);
        win_fight(&mut state);
        let types: Vec<&str> = rewards(&state).iter().map(|r| r.reward_type.as_str()).collect();
        assert_eq!(types, ["GOLD", "RELIC", "UPGRADED_CARD"]);
        rewards(&state)[1].relic.as_ref().unwrap().id.clone()
    }).collect();
    assert!(relics.len() > 5, "{relics:?}");
}

/// Entering the fight with a relic deck of unknown order.
#[test]
fn colosseum_relic_waits_for_the_deck_order() {
    let mut state = round_trip(&at_event("BGColosseum", |_| {}));
    pick(&mut state, "Fight an Elite");
    state.determinize(1);
    win_fight(&mut state);
    let id = &rewards(&state)[1].relic.as_ref().unwrap().id;
    assert!(pools::RELICS.contains(&id.as_str()), "{id}");
}

// ── Spare encounters ──

/// Spares are what the map's shuffled encounter lists hold next, take no RNG, and leave every
/// node as it was. The elite pool is smaller than the number of elite nodes, so it wraps.
#[test]
fn spare_encounters_follow_the_nodes() {
    for act in 1..=2 {
        let strong = encounter_db::encounter_pool(act, EncounterPool::Strong);
        let elite = encounter_db::encounter_pool(act, EncounterPool::Elite);
        for seed in 0..300 {
            let mut rng = Rng::from_seed(seed);
            let (map, _) = generate_act_map(act, &mut rng);
            let used = |pool: &[&str]| -> Vec<String> {
                map.nodes.iter().filter_map(|n| n.encounter.clone()).filter(|e| pool.contains(&e.as_str())).collect()
            };
            let hallway = map.spares.hallway.clone().unwrap();
            assert!(strong.contains(&hallway.as_str()) && !used(&strong).contains(&hallway));
            let elites = used(&elite);
            let spare = map.spares.elite.as_ref().unwrap();
            assert!(elite.contains(&spare.as_str()));
            if elites.len() >= elite.len() {
                assert_eq!(*spare, elites[elites.len() % elite.len()]);
            } else {
                assert!(!elites.contains(spare));
            }
        }
    }
}

#[test]
fn spare_encounters_stay_out_of_json() {
    let state = at_event("BGColosseum", |_| {});
    let map = state.map.as_ref().unwrap();
    let json = serde_json::to_string(map).unwrap();
    assert!(!json.contains("spare"));
    let restored: ActMap = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.spares.hallway, None);

    // Without them, the fight is some encounter of the act.
    for (option, pool) in [("Fight an Encounter", EncounterPool::Strong), ("Fight an Elite", EncounterPool::Elite)] {
        let mut restored = round_trip(&state);
        restored.determinize(3);
        pick(&mut restored, option);
        assert!(encounter_db::encounter_pool(2, pool).contains(&encounter(&restored).as_str()));
    }
}

// ── JSON ──

/// A choice of relic with the die roll still queued comes back whole and plays out the same.
#[test]
fn joust_survives_json_between_the_wager_and_the_roll() {
    let mut state = joust(&[5], |s| s.relics.extend(["BGAnchor", "BGVajra"].map(relic)));
    pick(&mut round_trip(&state), "Bet a Relic");
    pick(&mut state, "Bet a Relic");
    assert!(matches!(
        state.waiting_effects[0].effects.front(),
        Some((Effect::EventDieRoll { .. }, ResolvedTarget::NoTarget))
    ));
    let mut restored = round_trip(&state);
    for s in [&mut state, &mut restored] {
        pick(s, "Pay usable relic: BGVajra");
        assert_eq!((s.gold, s.relics.len()), (16, 2));
        assert_on_map(s);
    }
}

#[test]
fn every_paused_event_survives_json() {
    // Walk every path through every event, with everything on offer.
    fn explore(state: &GameState, depth: usize, paused: &mut usize) {
        if matches!(state.current_screen(), Screen::Map { .. } | Screen::GameOver { .. }) {
            return;
        }
        let restored = round_trip(state);
        *paused += usize::from(!state.waiting_effects.is_empty());
        if state.active_combat().is_some() || depth == 0 {
            return;
        }
        for action in state.available_actions().into_iter().take(6) {
            let (mut a, mut b) = (state.clone(), restored.clone());
            // Pools and RNGs aren't serialized.
            b.reward_pools = a.reward_pools.clone();
            b.misc_rng = a.misc_rng.clone();
            a.apply(&action);
            b.apply(&action);
            if a.active_combat().is_none() {
                assert_eq!(a.to_json_with_stack().unwrap(), b.to_json_with_stack().unwrap(), "{action:?}");
            }
            explore(&a, depth - 1, paused);
        }
    }
    let mut paused = 0;
    for id in event_db::act2_event_ids() {
        let state = at_event(id, |s| {
            s.relics.extend(["BGAnchor", "BGTheAbacus"].map(relic));
            s.potions = vec![potion(BREW), potion(FIRE), None];
            s.deck.push(card("BGInflame", false));
        });
        explore(&state, 5, &mut paused);
    }
    assert!(paused > 10, "{paused}");
}

/// The state without its sub-screens has no effects waiting for them.
#[test]
fn dropping_combat_subscreens_drops_their_queue() {
    let mut state = colosseum("Fight an Elite", |_| {});
    state.push_screen(Screen::ChoiceSelect { choices: vec![("A".into(), vec![])], target_index: None });
    state.effect_queue.push_back((Effect::Draw(1), ResolvedTarget::NoTarget));
    let fight = state.without_combat_subscreens();
    assert!(fight.effect_queue.is_empty());
    GameState::from_json(&fight.to_json_with_stack().unwrap()).unwrap().available_actions();
    assert_eq!(state.effect_queue.len(), 1);
}

// ── Labels ──

/// `py::label_bucket` (only built with the `python` feature): FNV-1a into 256 buckets. The
/// network can't tell apart two options of one screen that share a bucket.
fn label_bucket(label: &str) -> u64 {
    label.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) % 256
}

fn assert_distinct_buckets(what: &str, labels: &[String]) {
    let mut by_bucket: BTreeMap<u64, &str> = BTreeMap::new();
    for label in labels {
        if let Some(other) = by_bucket.insert(label_bucket(label), label) {
            panic!("{what}: {label:?} and {other:?} share a bucket");
        }
    }
}

#[test]
fn options_on_one_screen_have_distinct_label_buckets() {
    for id in event_db::act2_event_ids() {
        let info = event_db::lookup(id).unwrap();
        let labels: Vec<String> = info.options.iter().map(|o| o.label.to_string()).collect();
        assert_distinct_buckets(id, &labels);
        for option in info.options {
            for effect in option.effects {
                if let Effect::OfferEventOptions { options, .. } = effect {
                    let labels: Vec<String> = options.iter().map(|o| o.label.to_string()).collect();
                    assert_distinct_buckets(option.label, &labels);
                }
            }
        }
    }

    // Holding every tradeable relic, and every potion. BGSecretPortalRelic is always lost before
    // the next room, so it is never on this screen.
    let mut state = at_event("BGTheJoust", |s| {
        s.relics.push(relic("BGAnchor"));
        s.potions[0] = potion(FIRE);
    });
    state.relics = relic_db::all_relic_ids().into_iter()
        .filter(|&id| id != "BGSecretPortalRelic")
        .map(relic)
        .collect();
    state.potions = pools::POTIONS.iter().map(|id| potion(id)).collect();
    let mut potions = state.clone();
    pick(&mut state, "Bet a Relic");
    assert_eq!(choices(&state).len(), 56);
    assert_distinct_buckets("relics", &choices(&state));
    pick(&mut potions, "Bet a Potion");
    assert_eq!(choices(&potions).len(), pools::POTIONS.iter().collect::<BTreeSet<_>>().len());
    assert_distinct_buckets("potions", &choices(&potions));
}
