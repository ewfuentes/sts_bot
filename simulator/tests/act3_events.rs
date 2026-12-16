//! Act 3 events (`BoardGame.java:794-805`: events registered for `BGTheBeyond`). Each test cites
//! the Java it was derived from, under `BoardGame/events/` unless another path is given.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sts_simulator::dungeon::generate_act_map;
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::{
    card_db, event_db, pools, relic_db, Action, Card, GameState, MapChoice, MapNodeKind,
    MonsterState, Potion, Relic, Reward, Rng, Screen,
};

const FIRE: &str = "BoardGame:BGFire Potion";
const PORTAL: &str = "BGSecretPortalRelic";
const BOOTS: &str = "BGWingedGreaves";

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

fn deck(ids: &[&str]) -> Vec<Card> {
    ids.iter().map(|id| card(id, false)).collect()
}

/// An Act 3 run about to enter `event_id` on the map node `node` (its index), with 8/10 HP,
/// 10 Gold, a Burning Blood and no potions.
fn before_event_at(event_id: &str, node: usize) -> GameState {
    let mut state = GameState::new_ironclad_game_with_final_act(7, 3).unwrap();
    state.screen.clear();
    state.effect_queue.clear();
    state.act = 3;
    state.floor = 25;
    state.hp = 8;
    state.max_hp = 10;
    state.gold = 10;
    state.relics = vec![relic("BoardGame:BurningBlood")];
    state.potions = vec![None, None];
    let (mut map, _) = generate_act_map(3, &mut Rng::from_seed(7));
    let nodes = Arc::make_mut(&mut map.nodes);
    nodes[node].kind = MapNodeKind::Event;
    nodes[node].encounter = Some(event_id.into());
    let available = MapChoice { label: "Event".into(), kind: MapNodeKind::Event, node_index: node };
    state.map = Some(map);
    state.push_screen(Screen::Map { current_node: 0, available_nodes: vec![available] });
    state
}

/// Index of the map node at this row and column.
fn at(row: usize, col: usize) -> usize {
    row * 7 + col
}

fn at_event(event_id: &str, setup: impl FnOnce(&mut GameState)) -> GameState {
    let mut state = before_event_at(event_id, at(3, 3));
    setup(&mut state);
    state.apply(&Action::TravelTo { kind: MapNodeKind::Event, label: "Event".into(), choice_index: 0 });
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

fn grid<'a>(state: &'a GameState, purpose: &str) -> &'a [Card] {
    match state.current_screen() {
        Screen::Grid { purpose: p, cards, skippable: false, .. } if p == purpose => cards,
        other => panic!("expected a {purpose} grid, got {other:?}"),
    }
}

/// Pick a card of the open grid with this purpose.
fn pick_grid(state: &mut GameState, purpose: &str, card_id: &str) {
    assert!(grid(state, purpose).iter().any(|c| c.id == card_id), "{card_id} is not on the grid");
    let action = state.available_actions().into_iter()
        .find(|a| matches!(a, Action::PickGridCard { card, .. } if card.id == card_id))
        .unwrap();
    state.apply(&action);
}

fn assert_on_map(state: &GameState) {
    assert!(matches!(state.current_screen(), Screen::Map { .. }), "{:?}", state.current_screen());
    assert!(state.effect_queue.is_empty() && state.waiting_effects.is_empty());
}

fn ids(cards: &[Card]) -> Vec<&str> {
    cards.iter().map(|c| c.id.as_str()).collect()
}

fn relic_ids(state: &GameState) -> Vec<&str> {
    state.relics.iter().map(|r| r.id.as_str()).collect()
}

fn curses(state: &GameState) -> usize {
    state.deck.iter().filter(|c| c.card_type == "CURSE").count()
}

fn rewards(state: &GameState) -> &[Reward] {
    match state.current_screen() {
        Screen::CombatRewards { rewards, .. } => rewards,
        other => panic!("expected rewards, got {other:?}"),
    }
}

fn curse_pool(state: &GameState) -> Vec<String> {
    state.reward_pools.as_ref().unwrap().curse_deck.contents().iter().map(|s| s.to_string()).collect()
}

/// Put this relic on top of the relic deck.
fn stack_relic(state: &mut GameState, id: &str) {
    let pools = state.reward_pools.as_mut().unwrap();
    for _ in 0..pools::RELICS.len() {
        if pools.relic_deck.contents()[0] == id {
            return;
        }
        pools.relic_deck.draw();
    }
    panic!("{id} is not in the relic deck");
}

// ── The pool ──

/// `BoardGame.java:794-805`, without the A3 events of lines 807-809; IDs are each class's `ID`.
#[test]
fn act3_pool_is_the_mods_12_events() {
    let expected = BTreeSet::from([
        "BGWheel of Change", "BGBonfire Elementals", "BGPurificationShrine", "BGMindBloom",
        "BGTombRedMask", "BGFalling", "BGSecretPortal", "BGWindingHalls", "BGSensoryStone",
        "BGANoteForYourself", "BGTheMoaiHead", "BGFaceTrader",
    ]);
    let ids = event_db::act3_event_ids();
    assert_eq!(ids.len(), 12);
    assert_eq!(ids.into_iter().collect::<BTreeSet<_>>(), expected);

    let mut seen = BTreeSet::new();
    for seed in 0..200 {
        let (map, _) = generate_act_map(3, &mut Rng::from_seed(seed));
        let events: Vec<&str> = map.nodes.iter()
            .filter(|n| n.kind == MapNodeKind::Event)
            .map(|n| n.encounter.as_deref().unwrap())
            .collect();
        assert_eq!(events.iter().collect::<BTreeSet<_>>().len(), events.len(), "an event repeats");
        seen.extend(events.into_iter().map(|e| event_db::lookup(e).unwrap().id));
    }
    assert_eq!(seen, expected);
}

/// The options of the events shared with earlier acts, and of `BGTombRedMask.java:33-40`.
#[test]
fn events_from_before() {
    for (id, offered) in [
        ("BGWheel of Change", vec!["Spin the Wheel"]),
        ("BGBonfire Elementals", vec!["Offer a Card"]),
        ("BGANoteForYourself", vec!["Take Nothing"]),
        ("BGTombRedMask", vec!["Pay all Gold (Gain Relic)", "Leave"]),
    ] {
        assert_eq!(choices(&at_event(id, |_| {})), offered, "{id}");
    }
    let mut masked = at_event("BGTombRedMask", |s| s.relics.push(relic("BGRedMask")));
    assert_eq!(choices(&masked).len(), 3);
    pick(&mut masked, "Don the Red Mask");
    assert_eq!(masked.gold, 16);
    assert_on_map(&masked);
}

/// `potions/AbstractBGPotion.java:21-33` names no Act 3 event, so none locks potions.
#[test]
fn no_event_locks_potions() {
    for id in event_db::act3_event_ids() {
        let state = at_event(id, |s| s.potions[0] = potion(FIRE));
        let discard = |a: &Action| matches!(a, Action::DiscardPotion { .. });
        assert!(state.available_actions().iter().any(discard), "{id}");
    }
}

// ── Purification Shrine ──

/// `BGPurificationShrine.java:63-72`: `getPurgeableCards`, which curses are part of.
#[test]
fn purification_shrine_removes_a_card() {
    let mut state = at_event("BGPurificationShrine", |s| {
        s.deck = deck(&["BGStrike_R", "BGRegret", "AscendersBane"]);
    });
    assert_eq!(choices(&state).len(), 3);
    pick(&mut state, "Pray");
    assert_eq!(ids(grid(&state, "purge")), ["BGStrike_R", "BGRegret"]);
    pick_grid(&mut state, "purge", "BGRegret");
    assert_eq!(ids(&state.deck), ["BGStrike_R", "AscendersBane"]);
    assert_on_map(&state);

    // The mod gets stuck on the empty grid; here nothing is removed.
    let mut nothing = at_event("BGPurificationShrine", |s| s.deck = deck(&["AscendersBane"]));
    pick(&mut nothing, "Pray");
    assert_eq!(ids(&nothing.deck), ["AscendersBane"]);
    assert_on_map(&nothing);
}

/// `BGPurificationShrine.java:74-100`: every curse but the listed ones, through
/// `masterDeck.removeCard`, so `BGParasite.onRemoveFromMasterDeck` costs 2 HP each.
#[test]
fn purification_shrine_removes_all_curses() {
    let mut state = at_event("BGPurificationShrine", |s| {
        s.deck = deck(&[
            "BGParasite", "BGStrike_R", "BGRegret", "AscendersBane", "BGRegret", "BGParasite", "BGBash",
        ]);
    });
    pick(&mut state, "Cleanse");
    assert_eq!(ids(&state.deck), ["BGStrike_R", "AscendersBane", "BGBash"]);
    assert_eq!(state.hp, 4);
    assert_on_map(&state);

    // Not locked without curses (line 35's TODO).
    let start = at_event("BGPurificationShrine", |_| {});
    for option in ["Cleanse", "Leave"] {
        let mut state = start.clone();
        pick(&mut state, option);
        assert_eq!((state.hp, &state.deck), (8, &start.deck));
        assert_on_map(&state);
    }
}

// ── Mind Bloom ──

fn encounter(state: &GameState) -> String {
    match state.active_combat() {
        Some(Screen::Combat { encounter, .. }) => encounter.clone(),
        _ => panic!("no fight: {:?}", state.current_screen()),
    }
}

/// Win the fight by killing everything with an attack. Slimes split on their turn, so ending
/// turns is part of it.
fn win_fight(state: &mut GameState) {
    while let Some(i) = state.screen.iter().rposition(|s| matches!(s, Screen::Combat { .. })) {
        state.screen.truncate(i + 1);
        state.effect_queue.clear();
        state.hp = state.max_hp;
        let Screen::Combat { monsters, die_locked, player_energy, hand, .. } = state.current_screen_mut() else { panic!() };
        *die_locked = true;
        *player_energy = 3;
        let mut alive = monsters.iter_mut().filter(|m| m.state == MonsterState::Alive);
        let Some(target) = alive.next() else {
            state.apply(&Action::EndTurn);
            continue;
        };
        target.powers.clear();
        target.block = 0;
        target.hp = 1;
        for other in alive {
            other.state = MonsterState::Dead;
            other.hp = 0;
        }
        hand.clear();
        hand.push(serde_json::from_value(serde_json::to_value(card("BGStrike_R", false)).unwrap()).unwrap());
        let play = state.available_actions().into_iter()
            .find(|a| matches!(a, Action::PlayCard { .. }))
            .unwrap();
        state.apply(&play);
    }
}

/// Mind Bloom's fight against each Act 1 boss, after `setup`.
fn wars(setup: impl Fn(&mut GameState)) -> BTreeMap<String, GameState> {
    let start = at_event("BGMindBloom", setup);
    (0..40).map(|seed| {
        let mut state = start.clone();
        state.misc_rng = Rng::from_seed(seed);
        pick(&mut state, "I am War");
        (encounter(&state), state)
    }).collect()
}

/// `BGMindBloom.java:82-96`: an Act 1 boss picked with `miscRng`, and a relic drawn as the fight
/// starts. The room is an event room with an event that `addGoldToRewardsPatch` and
/// `addPotionToRewardsPatch` (`dungeons/AbstractBGDungeon.java:558-665`) don't name, and
/// `AbstractRoom.update` only adds gold in monster rooms: no gold and no potion, but the
/// normal, not upgraded, card reward of `CombatRewardScreen.setupItemReward`.
#[test]
fn mind_bloom_fights_an_act_1_boss_for_a_relic_and_cards() {
    let wars = wars(|_| {});
    let bosses: BTreeSet<&str> = encounter_db::encounter_pool(1, EncounterPool::Boss).into_iter().collect();
    assert_eq!(wars.keys().map(String::as_str).collect::<BTreeSet<_>>(), bosses);
    assert_eq!(bosses.len(), 3);

    let top = at_event("BGMindBloom", |_| {}).reward_pools.unwrap().relic_deck.contents()[0].to_string();
    for (id, fight) in &wars {
        let hp = encounter_db::lookup(id).unwrap().monsters[0].hp;
        let Some(Screen::Combat { monsters, .. }) = fight.active_combat() else { panic!() };
        assert_eq!((monsters.len(), monsters[0].hp), (1, hp), "{id}");
        let pool = fight.reward_pools.as_ref().unwrap();
        assert_ne!(pool.relic_deck.contents()[0], top, "{id}: drawn when the fight starts");

        let mut won = fight.clone();
        win_fight(&mut won);
        let kinds: Vec<&str> = rewards(&won).iter().map(|r| r.reward_type.as_str()).collect();
        assert_eq!(kinds, ["RELIC", "CARD"], "{id}");
        assert_eq!(rewards(&won)[0].relic.as_ref().unwrap().id, top, "{id}");
        let cards = &rewards(&won)[1].cards;
        assert_eq!(cards.len(), 3, "{id}");
        assert!(cards.iter().all(|c| !c.upgraded), "{id}");

        // The run goes on from the same map node: no boss relic, no next act, no victory.
        won.apply(&Action::Proceed);
        assert_on_map(&won);
        assert_eq!((won.act, won.floor, won.gold), (3, 26, 10), "{id}");
        let next = won.available_actions();
        assert!(next.iter().any(|a| matches!(a, Action::TravelTo { .. })), "{id}: {next:?}");
    }
}

/// `addPotionToRewardsPatch` (`AbstractBGDungeon.java:640-645`): `BGWhite Beast Statue` adds a
/// potion whatever the room is. Golden Idol's Gold comes from `onVictory`, not the rewards.
#[test]
fn mind_bloom_rewards_with_relics() {
    for (id, mut fight) in wars(|s| s.relics.extend(["BGWhite Beast Statue", "BGGolden Idol"].map(relic))) {
        win_fight(&mut fight);
        let kinds: Vec<&str> = rewards(&fight).iter().map(|r| r.reward_type.as_str()).collect();
        assert_eq!(kinds, ["RELIC", "POTION", "CARD"], "{id}");
        assert_eq!(fight.gold, 11, "{id}");
    }
}

/// The curriculum's `boss_hp_scale` applies to this boss as to any other.
#[test]
fn mind_bloom_boss_is_scaled() {
    for (id, fight) in wars(|s| s.boss_hp_scales = [0.5; 4]) {
        let hp = encounter_db::lookup(&id).unwrap().monsters[0].hp;
        let Some(Screen::Combat { monsters, .. }) = fight.active_combat() else { panic!() };
        assert_eq!((monsters[0].hp, monsters[0].max_hp), (hp / 2, hp / 2), "{id}");
    }
}

/// The fight's reward rules survive JSON. JSON from before `encounter_rewards` and `act`
/// existed still reads as a Colosseum fight.
#[test]
fn mind_bloom_fight_survives_json() {
    for (id, fight) in wars(|_| {}) {
        let mut restored = GameState::from_json(&fight.to_json_with_stack().unwrap()).unwrap();
        restored.reward_pools = fight.reward_pools.clone();
        win_fight(&mut restored);
        let kinds: Vec<&str> = rewards(&restored).iter().map(|r| r.reward_type.as_str()).collect();
        assert_eq!(kinds, ["RELIC", "CARD"], "{id}");
    }
    let old = serde_json::json!({ "has_relic": false, "upgraded_cards": false });
    let old: sts_simulator::EventCombatRewards = serde_json::from_value(old).unwrap();
    assert!(old.encounter_rewards);
    let old = serde_json::json!({ "StartEventCombat": { "pool": "Elite", "relic": true, "upgraded_cards": true } });
    let old: sts_simulator::effects::Effect = serde_json::from_value(old).unwrap();
    assert_eq!(&old, &event_db::lookup("BGColosseum").unwrap().options[1].effects[0]);
}

/// `BGMindBloom.java:97-112`: 2 cards to upgrade, with the 3 HP lost before they are picked.
#[test]
fn mind_bloom_awake() {
    let awake = |ids: &[&str], hp: u16| {
        let mut state = at_event("BGMindBloom", |s| { s.deck = deck(ids); s.hp = hp; });
        assert_eq!(choices(&state).len(), 4);
        pick(&mut state, "I am Awake");
        state
    };
    let upgraded = |s: &GameState| s.deck.iter().filter(|c| c.upgraded).map(|c| c.id.clone()).collect::<Vec<_>>();

    let mut state = awake(&["BGStrike_R", "BGRegret", "BGDefend_R", "BGBash"], 8);
    assert_eq!(state.hp, 5, "lost before picking");
    assert_eq!(grid(&state, "upgrade").len(), 3);
    pick_grid(&mut state, "upgrade", "BGBash");
    assert!(upgraded(&state).is_empty());
    pick_grid(&mut state, "upgrade", "BGDefend_R");
    assert_eq!(upgraded(&state), ["BGDefend_R", "BGBash"]);
    assert_on_map(&state);

    // With fewer than 2 to upgrade, the mod gets stuck on the grid; here all of them are.
    for (ids, expected) in [(vec!["BGBash", "BGRegret"], vec!["BGBash"]), (vec!["BGRegret"], vec![])] {
        let state = awake(&ids, 8);
        assert_eq!((state.hp, upgraded(&state)), (5, expected.into_iter().map(String::from).collect()));
        assert_on_map(&state);
    }

    let dead = awake(&["BGStrike_R", "BGDefend_R", "BGBash"], 3);
    assert!(matches!(dead.current_screen(), Screen::GameOver { victory: false }));
}

/// `BGMindBloom.java:113-120`.
#[test]
fn mind_bloom_rich() {
    let mut state = at_event("BGMindBloom", |_| {});
    pick(&mut state, "I am Rich");
    assert_eq!(state.gold, 15);
    assert_on_map(&state);
}

/// `BGMindBloom.java:122-133`: the curse is drawn but, unlike in other events, never passed to
/// `removeCardFromRewardDeck`, so it goes to the bottom of the deck.
#[test]
fn mind_bloom_healthy() {
    let start = at_event("BGMindBloom", |_| {});
    let mut expected = curse_pool(&start);
    let mut state = start.clone();
    pick(&mut state, "I am Healthy");
    assert_eq!((state.hp, curses(&state)), (10, 1));
    assert_eq!(state.deck.last().unwrap().id, expected[0]);
    expected.rotate_left(1);
    assert_eq!(curse_pool(&state), expected);
    assert_on_map(&state);

    let mut omamori = at_event("BGMindBloom", |s| s.relics.push(relic("BGOmamori")));
    pick(&mut omamori, "I am Healthy");
    assert_eq!((omamori.hp, curses(&omamori)), (10, 0));
}

// ── Falling ──

fn falling(ids: &[&str], seed: u64) -> GameState {
    let mut state = at_event("BGFalling", |s| {
        s.deck = deck(ids);
        s.misc_rng = Rng::from_seed(seed);
    });
    assert_eq!(choices(&state).len(), 1);
    pick(&mut state, "Continue");
    state
}

/// `BGFalling.java:46-66,140-170`: 3 cards of the shuffled deck, one of which is lost.
#[test]
fn falling_loses_one_of_three_random_cards() {
    let all = ["BGStrike_R", "BGDefend_R", "BGBash", "BGInflame", "BGRegret"];
    let mut shown = BTreeSet::new();
    for seed in 0..60 {
        let state = falling(&all, seed);
        let cards = grid(&state, "purge");
        assert_eq!(cards.len(), 3);
        shown.extend(cards.iter().map(|c| c.id.clone()));
        assert_eq!(state.available_actions().len(), 3, "no way out");
        for c in cards {
            let mut state = state.clone();
            pick_grid(&mut state, "purge", &c.id);
            assert_eq!(ids(&state.deck), all.into_iter().filter(|id| *id != c.id).collect::<Vec<_>>());
            assert_on_map(&state);
        }
    }
    assert_eq!(shown, all.map(String::from).into());

    // The shown cards are part of the visible state, not a future roll.
    let state = falling(&all, 0);
    let mut other = GameState::from_json(&state.to_json_with_stack().unwrap()).unwrap();
    other.determinize(99);
    assert_eq!(other.available_actions(), state.available_actions());
}

/// Lines 52-54 and 115-137: small decks show what they have. Nothing but the locked
/// `BGAscendersBane` is exempt, not even curses, and losing a card triggers its own reaction.
#[test]
fn falling_with_small_decks_and_special_cards() {
    for (deck_ids, shown) in [
        (vec!["BGBash"], vec!["BGBash"]),
        (vec!["BGBash", "BGRegret"], vec!["BGBash", "BGRegret"]),
        (vec!["BGBash", "AscendersBane", "BGRegret"], vec!["BGBash", "BGRegret"]),
    ] {
        let state = falling(&deck_ids, 1);
        assert_eq!(ids(grid(&state, "purge")).into_iter().collect::<BTreeSet<_>>(), shown.into_iter().collect());
    }
    for deck_ids in [vec![], vec!["AscendersBane"]] {
        let state = falling(&deck_ids, 1);
        assert_eq!(ids(&state.deck), deck_ids, "only \"Leave\" is offered");
        assert_on_map(&state);
    }

    let mut copies = falling(&["BGStrike_R", "BGStrike_R", "BGStrike_R", "BGStrike_R"], 1);
    pick_grid(&mut copies, "purge", "BGStrike_R");
    assert_eq!(copies.deck.len(), 3);

    let mut parasite = falling(&["BGParasite"], 1);
    pick_grid(&mut parasite, "purge", "BGParasite");
    assert_eq!((parasite.deck.len(), parasite.hp), (0, 6));
    assert_on_map(&parasite);
}

// ── Secret Portal ──

/// The map nodes (row, column) the player can travel to, with the action for each.
fn travels(state: &GameState) -> BTreeMap<(i32, i32), Action> {
    state.available_actions().into_iter()
        .filter_map(|a| match &a {
            Action::TravelTo { label, .. } => {
                let (_, pos) = label.trim_end_matches(')').split_once('(').unwrap();
                let (x, y) = pos.split_once(',').unwrap();
                Some(((y.parse().unwrap(), x.parse().unwrap()), a))
            }
            _ => None,
        })
        .collect()
}

/// After the Secret Portal event on node (row, col), with these other relics.
fn after_portal(row: usize, col: usize, relics: &[&str]) -> GameState {
    let mut state = before_event_at("BGSecretPortal", at(row, col));
    state.apply(&Action::TravelTo { kind: MapNodeKind::Event, label: "Event".into(), choice_index: 0 });
    state.relics.extend(relics.iter().map(|id| relic(id)));
    assert_eq!(choices(&state), ["Enter the Portal"], "no way to refuse (line 34)");
    pick(&mut state, "Enter the Portal");
    assert_on_map(&state);
    state
}

/// `relics/BGSecretPortalRelic.java`: the counter is always -2, the price 9999.
#[test]
fn secret_portal_gives_its_relic() {
    let state = after_portal(3, 3, &[]);
    assert_eq!(relic_ids(&state), ["BoardGame:BurningBlood", PORTAL]);
    assert_eq!(state.relics[1].counter, -2);
    assert_eq!(relic_db::price_of(PORTAL), 9999);
    assert!(relic_db::all_relic_ids().contains(&PORTAL), "a network input");
    assert!(!pools::RELICS.contains(&PORTAL) && !pools::BOSS_RELICS.contains(&PORTAL));
}

/// `relics/BGWingBoots.java:55-76`: every node of the next row and all later ones, with or
/// without Wing Boots, but never the boss: `DungeonMapScreen.updateImage` only puts nodes with
/// edges in `visibleMapNodes`, and `BGTheBeyond.DungeonMapBossNodePatch` (line 415) opens the
/// boss icon from row 7 alone.
#[test]
fn portal_reaches_every_later_node_but_the_boss() {
    for (row, col) in [(0, 3), (1, 1), (3, 3), (5, 4), (6, 0)] {
        for relics in [&[][..], &[BOOTS][..]] {
            let state = after_portal(row, col, relics);
            let map = state.map.as_ref().unwrap();
            let later: BTreeSet<(i32, i32)> = map.nodes.iter()
                .filter(|n| n.y as usize > row && !matches!(n.kind, MapNodeKind::Unknown | MapNodeKind::Boss))
                .map(|n| (n.y as i32, n.x as i32))
                .collect();
            assert_eq!(travels(&state).keys().copied().collect::<BTreeSet<_>>(), later, "row {row}, {relics:?}");
            assert_eq!(later.iter().map(|(y, _)| *y as usize).collect::<BTreeSet<_>>(), (row + 1..=7).collect());
        }
    }
    // From the rest row, the path to the boss is the only way on, portal or not.
    for relics in [&[][..], &[BOOTS][..]] {
        let state = after_portal(7, 1, relics);
        assert_eq!(travels(&state).keys().copied().collect::<Vec<_>>(), [(8, 3)]);
    }
}

/// The same map without the portal: the edges, or the whole next row with Wing Boots.
#[test]
fn reach_without_the_portal() {
    let from = |relics: &[&str]| {
        let mut state = after_portal(3, 3, relics);
        state.relics.retain(|r| r.id != PORTAL);
        travels(&state).into_keys().collect::<Vec<_>>()
    };
    assert_eq!(from(&[]), [(4, 2), (4, 3)]);
    assert_eq!(from(&[BOOTS]), [(4, 0), (4, 2), (4, 3), (4, 4), (4, 6)]);
}

/// `relics/BGWingBoots.java:84-99`: the next move loses the relic, even along a path, and
/// leaves Wing Boots' charges alone. A jump counts as one floor
/// (`AbstractDungeon.nextRoomTransition`: `++floorNum`).
#[test]
fn portal_is_lost_on_the_next_move() {
    for relics in [&[][..], &[BOOTS][..]] {
        let start = after_portal(3, 3, relics);
        for (pos, what) in [((4, 3), "a path"), ((4, 0), "the next row"), ((7, 5), "a later row")] {
            let mut state = start.clone();
            let travel = &travels(&start)[&pos];
            state.apply(travel);
            assert!(!state.has_relic(PORTAL), "{what}");
            assert_eq!(state.relics.len(), 1 + relics.len(), "{what}");
            assert!(state.relics.iter().all(|r| r.id != BOOTS || r.counter == 3), "{what}");
            assert_eq!(state.floor, 27, "{what}");
            let Some(Screen::Map { current_node, .. }) = state.screen.first() else { panic!() };
            assert_eq!(*current_node, at(pos.0 as usize, pos.1 as usize), "{what}");
        }
    }

    // Wing Boots jump as before once the portal is gone.
    let mut state = after_portal(3, 3, &[BOOTS]);
    state.relics.retain(|r| r.id != PORTAL);
    let travel = travels(&state)[&(4, 0)].clone();
    state.apply(&travel);
    assert_eq!(state.relics.iter().find(|r| r.id == BOOTS).unwrap().counter, 2);
}

/// A jump to the last rest row leads on to the boss and the end of the run.
#[test]
fn portal_to_the_rest_row_and_on_to_the_boss() {
    let mut state = after_portal(1, 1, &[]);
    let travel = travels(&state)[&(7, 4)].clone();
    state.apply(&travel);
    assert!(matches!(state.current_screen(), Screen::Rest { .. }));
    let rest = state.available_actions()[0].clone();
    state.apply(&rest);
    while !matches!(state.current_screen(), Screen::Map { .. }) {
        let action = state.available_actions()[0].clone();
        state.apply(&action);
    }
    let onward = travels(&state);
    assert_eq!(onward.keys().copied().collect::<Vec<_>>(), [(8, 3)]);
    state.apply(&onward[&(8, 3)]);
    assert!(encounter_db::encounter_pool(3, EncounterPool::Boss).contains(&encounter(&state).as_str()));
}

// ── Winding Halls ──

/// `BGWindingHalls.java:66-112`.
#[test]
fn winding_halls() {
    let start = at_event("BGWindingHalls", |s| s.hp = 4);
    assert_eq!(choices(&start).len(), 3);

    // Each card leaves the reward deck (lines 74 and 80).
    let mut cards = start.clone();
    pick(&mut cards, "Embrace Madness");
    assert_eq!((cards.deck.len(), cards.hp), (start.deck.len() + 2, 4));
    let size = |s: &GameState| {
        let pools = s.reward_pools.as_ref().unwrap();
        pools.card_deck.contents().len() + pools.rare_deck.contents().len()
    };
    assert_eq!(size(&cards), size(&start) - 2);
    assert_on_map(&cards);

    // So does the curse (line 96).
    let mut focus = start.clone();
    pick(&mut focus, "Focus");
    assert_eq!((focus.hp, curses(&focus)), (7, 1));
    assert_eq!(curse_pool(&focus).len(), curse_pool(&start).len() - 1);
    assert_on_map(&focus);

    let mut back = start.clone();
    pick(&mut back, "Retrace");
    assert_eq!((back.hp, &back.deck), (2, &start.deck));
    assert_on_map(&back);
}

// ── Sensory Stone ──

/// `BGSensoryStone.java:63-110`: colorless card rewards, without a normal one
/// (`noCardsInRewards`), opened before the second option's damage, which still comes before
/// anything is taken.
#[test]
fn sensory_stone() {
    let start = at_event("BGSensoryStone", |_| {});
    for (option, count, hp) in [("Recall (", 1, 8), ("Recall 2", 2, 6)] {
        let mut state = start.clone();
        pick(&mut state, option);
        assert_eq!(state.hp, hp, "{option}");
        assert_eq!(rewards(&state).len(), count, "{option}");
        for reward in rewards(&state) {
            assert_eq!(reward.cards.len(), 3);
            let colorless = [pools::COLORLESS_UNCOMMONS, pools::COLORLESS_RARES].concat();
            assert!(reward.cards.iter().all(|c| colorless.contains(&c.id.as_str()) && !c.upgraded));
        }
        for left in (0..count).rev() {
            let take = state.available_actions().into_iter()
                .find(|a| matches!(a, Action::TakeRewardCard { .. }))
                .unwrap();
            state.apply(&take);
            if left > 0 {
                assert_eq!(rewards(&state).len(), left);
            }
        }
        if matches!(state.current_screen(), Screen::CombatRewards { .. }) {
            state.apply(&Action::Proceed);
        }
        assert_eq!(state.deck.len(), start.deck.len() + count);
        assert_on_map(&state);

        let mut skip = start.clone();
        pick(&mut skip, option);
        skip.apply(&Action::Proceed);
        assert_eq!(skip.deck, start.deck);
        assert_on_map(&skip);
    }

    let mut dead = at_event("BGSensoryStone", |s| s.hp = 2);
    pick(&mut dead, "Recall 2");
    assert!(matches!(dead.current_screen(), Screen::GameOver { victory: false }));
}

// ── The Moai Head ──

/// `BGTheMoaiHead.java:49-97`: a relic for its price in Gold (`getPrice()` of `relics/*.java`).
#[test]
fn moai_head_buys_a_relic() {
    let start = at_event("BGTheMoaiHead", |s| {
        s.relics.extend(["BGAnchor", "BGSozu", "BGGolden Idol", "BGIncense Burner", "BGOld Coin", "BGBird Faced Urn"].map(relic));
        s.relics.push(Relic { counter: -2, ..relic(BOOTS) });
    });
    assert_eq!(choices(&start).len(), 2);
    let mut offer = start.clone();
    pick(&mut offer, "Offer");
    // Not BOSS or STARTER relics, BGOld Coin, or Wing Boots without charges.
    assert_eq!(choices(&offer).len(), 4);
    for (id, usable, price) in [("BGAnchor", false, 6), ("BGGolden Idol", false, 4), ("BGIncense Burner", true, 11), ("BGBird Faced Urn", false, 9)] {
        let mut state = offer.clone();
        pick(&mut state, &format!("Pay{}: {id}", if usable { " usable relic" } else { "" }));
        assert_eq!((state.gold, state.has_relic(id), state.relics.len()), (10 + price, false, start.relics.len() - 1), "{id}");
        assert_on_map(&state);
    }
}

/// Lines 49-53 and 60-76: the relic option is locked with nothing to give, and the damage comes
/// after the healing.
#[test]
fn moai_head_heals_then_hurts() {
    let mut state = at_event("BGTheMoaiHead", |s| s.hp = 1);
    assert_eq!(choices(&state), ["Jump Inside (Full Heal, Lose 2 HP)"]);
    pick(&mut state, "Jump Inside");
    assert_eq!((state.hp, state.relics.len()), (8, 1));
    assert_on_map(&state);
}

// ── Face Trader ──

/// `BGFaceTrader.java:69-100,127-131`: the new relic comes first and can be given right back.
#[test]
fn face_trader_gives_then_takes() {
    let mut start = at_event("BGFaceTrader", |s| {
        s.relics.push(relic("BGAnchor"));
        stack_relic(s, "BGVajra");
    });
    assert_eq!(choices(&start).len(), 1, "the gold and leave buttons are never shown");
    pick(&mut start, "Take and Give");
    assert_eq!(relic_ids(&start), ["BoardGame:BurningBlood", "BGAnchor", "BGVajra"]);
    assert_eq!(choices(&start).len(), 2);
    for (give, kept) in [("Anchor", "BGVajra"), ("Vajra", "BGAnchor")] {
        let mut state = start.clone();
        let label = choices(&start).into_iter().find(|l| l.ends_with(give)).unwrap();
        pick(&mut state, &label);
        assert_eq!(relic_ids(&state), ["BoardGame:BurningBlood", kept]);
        assert_eq!(state.gold, 10);
        assert_on_map(&state);
    }
}

/// Lines 73-79: nothing is lost if the new relic is `BGOld Coin` and no other can be given.
/// The mod doesn't check for `BGNinjaScroll` (tier BOSS) and gets stuck; here it is the same.
#[test]
fn face_trader_with_nothing_to_give() {
    for (id, gold) in [("BGOld Coin", 20), ("BGNinjaScroll", 10)] {
        let mut state = at_event("BGFaceTrader", |s| stack_relic(s, id));
        pick(&mut state, "Take and Give");
        assert_eq!((relic_ids(&state), state.gold), (vec!["BoardGame:BurningBlood", id], gold));
        assert_on_map(&state);
    }
    let mut coin = at_event("BGFaceTrader", |s| {
        s.relics.push(relic("BGAnchor"));
        stack_relic(s, "BGOld Coin");
    });
    pick(&mut coin, "Take and Give");
    assert_eq!(choices(&coin), ["Pay: BGAnchor"]);
}

// ── All of them ──

/// Walk every path through every event, with everything on offer, also from JSON.
#[test]
fn every_path_ends_and_survives_json() {
    fn explore(state: &GameState, depth: usize) {
        if matches!(state.current_screen(), Screen::Map { .. } | Screen::GameOver { .. }) {
            return assert!(state.effect_queue.is_empty() && state.waiting_effects.is_empty());
        }
        assert!(depth > 0, "{:?}", state.current_screen());
        let restored = GameState::from_json(&state.to_json_with_stack().unwrap()).unwrap();
        assert_eq!(restored.available_actions(), state.available_actions());
        if state.active_combat().is_some() {
            return;
        }
        for action in state.available_actions().into_iter().take(8) {
            let (mut a, mut b) = (state.clone(), restored.clone());
            // Pools and RNGs aren't serialized.
            b.reward_pools = a.reward_pools.clone();
            b.misc_rng = a.misc_rng.clone();
            a.apply(&action);
            b.apply(&action);
            if a.active_combat().is_none() {
                assert_eq!(a.to_json_with_stack().unwrap(), b.to_json_with_stack().unwrap(), "{action:?}");
            }
            explore(&a, depth - 1);
        }
    }
    for id in event_db::act3_event_ids() {
        let state = at_event(id, |s| {
            s.relics.extend(["BGAnchor", "BGRedMask", "BGTheAbacus"].map(relic));
            s.deck.extend(deck(&["BGInflame", "BGRegret"]));
        });
        explore(&state, 8);
    }
}

/// The network tells choices apart by label hash bucket (`py.rs::label_bucket`).
#[test]
fn options_have_distinct_label_buckets() {
    let bucket = |label: &str| {
        label.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) % 256
    };
    for id in event_db::act3_event_ids() {
        let options = event_db::lookup(id).unwrap().options;
        let buckets: BTreeSet<u64> = options.iter().map(|o| bucket(o.label)).collect();
        assert_eq!(buckets.len(), options.len(), "{id}");
    }
}
