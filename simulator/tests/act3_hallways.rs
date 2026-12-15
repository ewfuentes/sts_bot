//! Act 3 hallway fights (`BGTheBeyond.generateStrongEnemies`, `BoardGame.java:654-703`,
//! `monsters/bgbeyond/`): encounters, rewards, every monster's moves and special rules.

use std::collections::{BTreeMap, BTreeSet};

use sts_simulator::dungeon::generate_act_map;
use sts_simulator::effects::{Effect, ResolvedTarget};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::monster_db::{self, MoveOrderDecks, MovePattern};
use sts_simulator::{
    card_db, ActMap, Action, Card, GameState, HandCard, MapNode, MapNodeKind, Monster, MonsterState, Potion, Power,
    Rng, Screen,
};

const BREW: &str = "BoardGame:BGGamblersBrew";
const HP: u16 = 500;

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

/// Enter `encounter_id` from a one-room map, with a Defend deck and a Gambler's Brew that holds
/// the die until it is locked.
fn enter(encounter_id: &str, seed: u64) -> GameState {
    let mut state = GameState::new_ironclad_game(seed);
    state.waiting_effects.clear();
    state.hp = HP;
    state.max_hp = HP;
    state.relics.clear();
    state.deck = vec![card("BGDefend_R", false); 10];
    state.potions = vec![Some(potion(BREW)), None];
    let node = |y, encounter: &str, edges| MapNode {
        x: 3,
        y,
        kind: MapNodeKind::Monster,
        edges,
        encounter: Some(encounter.into()),
        seed,
    };
    let map = ActMap::new(vec![node(0, encounter_id, vec![1]), node(1, "BoardGame:Cultist", vec![])]);
    state.map = Some(map.clone());
    state.screen.clear();
    state.push_screen(Screen::new_map(&map, 0));
    let travel = state.available_actions().into_iter().find(|a| matches!(a, Action::TravelTo { .. })).unwrap();
    state.apply(&travel);
    state
}

/// `enter`, with the first turn's die locked at `roll`.
fn fight(encounter_id: &str, roll: u8) -> GameState {
    let mut state = enter(encounter_id, 5);
    state.apply(&Action::LockInDie { roll });
    state
}

/// End the turn; returns the HP lost. If the fight goes on, the next die is locked at `roll`.
fn end_turn(state: &mut GameState, roll: u8) -> u16 {
    let before = state.hp;
    *combat!(state, player_block) = 0;
    state.potions[0] = Some(potion(BREW));
    state.apply(&Action::EndTurn);
    if matches!(state.current_screen(), Screen::Combat { .. }) {
        state.apply(&Action::LockInDie { roll });
    }
    before - state.hp
}

/// Play one card, from a hand with nothing else in it. An X-cost card gets X = 0.
fn play(state: &mut GameState, id: &str, upgraded: bool, target: Option<u8>) {
    {
        let (hand, player_energy) = combat!(state, hand, player_energy);
        *hand = vec![HandCard { card: card(id, upgraded), cost_override: None }];
        *player_energy = 3;
    }
    let actions = state.available_actions();
    let action = actions
        .iter()
        .find(|a| matches!(a, Action::PlayCard { target_index, .. } if *target_index == target))
        .unwrap_or_else(|| panic!("can't play {id}: {actions:?}"));
    state.apply(action);
    if matches!(state.current_screen(), Screen::XCostSelect { .. }) {
        let zero = state.available_actions().remove(0);
        state.apply(&zero);
        assert_eq!(*combat!(state, player_energy), 3, "X = 0");
    }
}

/// Run one effect. The action is only there to drain the queue.
fn run(state: &mut GameState, effect: Effect, target: ResolvedTarget) {
    state.effect_queue.push_back((effect, target));
    state.potions.push(Some(potion(BREW)));
    state.apply(&Action::DiscardPotion { slot: state.potions.len() as u8 - 1 });
    state.potions.pop();
}

fn monsters(state: &GameState) -> &[Monster] {
    match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => monsters,
        other => panic!("not in combat: {other:?}"),
    }
}

fn amount(powers: &[Power], id: &str) -> i32 {
    powers.iter().find(|p| p.id == id).map_or(0, |p| p.amount)
}

fn strength(state: &GameState, idx: usize) -> i32 {
    amount(&monsters(state)[idx].powers, "Strength")
}

fn player_power(state: &mut GameState, id: &str) -> i32 {
    amount(combat!(state, player_powers), id)
}

fn give_player(state: &mut GameState, id: &str, amount: i32) {
    combat!(state, player_powers).push(Power { id: id.into(), amount });
}

fn dazed(state: &mut GameState) -> usize {
    let (hand, draw_pile, discard_pile, exhaust_pile) = combat!(state, hand, draw_pile, discard_pile, exhaust_pile);
    let piles = draw_pile.iter().chain(discard_pile.iter()).chain(exhaust_pile.iter());
    hand.iter().map(|h| &h.card).chain(piles).filter(|c| c.id == "Dazed").count()
}

/// The gold and number of potions offered after winning.
fn rewards(state: &GameState) -> (u16, usize) {
    let Screen::CombatRewards { rewards, .. } = state.current_screen() else {
        panic!("no rewards: {:?}", state.current_screen())
    };
    (
        rewards.iter().filter_map(|r| r.gold).sum(),
        rewards.iter().filter(|r| r.potion.is_some()).count(),
    )
}

const ENCOUNTERS: &[(&str, &[(&str, u16)], u16, bool)] = &[
    ("BoardGame:Jaw Worms (Hard)", &[("BGJawWorm", 10), ("BGJawWorm", 10), ("BGJawWorm", 10)], 2, false),
    ("BoardGame:Spire Growth", &[("BGSerpent", 28)], 1, true),
    ("BoardGame:Exploder and Friends", &[("BGExploder", 8), ("BGRepulsor", 7), ("BGSpiker", 10)], 1, false),
    ("BoardGame:Repulsor and Friends", &[("BGRepulsor", 7), ("BGExploder", 8), ("BGSpiker", 10)], 0, true),
    ("BoardGame:Orb Walker v2.3", &[("BGOrb Walker", 22)], 1, false),
    ("BoardGame:Orb Walker v3.2", &[("BGOrb Walker", 22)], 1, false),
    ("BoardGame:Transient", &[("BGTransient", 99)], 2, false),
    ("BoardGame:Maw", &[("BGMaw", 28)], 1, false),
    ("BoardGame:Writhing Mass", &[("BGWrithingMass", 27)], 0, true),
    ("BoardGame:3 Darklings", &[("BGDarkling", 8), ("BGDarkling", 8), ("BGDarkling", 8)], 0, true),
];

#[test]
fn encounters_monsters_hp_and_rewards() {
    let pool = encounter_db::encounter_pool(3, EncounterPool::Strong);
    assert_eq!(pool, ENCOUNTERS.iter().map(|e| e.0).collect::<Vec<_>>());
    for &(id, expected, gold, has_potion) in ENCOUNTERS {
        let mut state = enter(id, 3);
        let found: Vec<_> = monsters(&state).iter().map(|m| (m.id.as_str(), m.hp)).collect();
        assert_eq!(found, expected, "{id}");
        state.potions = vec![None, None];
        // Kill each in turn; the Spiker's and Darklings' rules don't stop that.
        for idx in 0..expected.len() as u8 {
            run(&mut state, Effect::DamageFixed(200), ResolvedTarget::Monster(idx));
        }
        assert_eq!(rewards(&state), (gold, has_potion as usize), "{id}");
    }
}

#[test]
fn act_3_maps_use_all_ten_encounters_and_only_those() {
    let mut seen = BTreeSet::new();
    for seed in 0..60 {
        let (map, _) = generate_act_map(3, &mut Rng::from_seed(seed));
        for node in map.nodes.iter().filter(|n| n.kind == MapNodeKind::Monster) {
            seen.insert(node.encounter.clone().unwrap());
        }
    }
    assert_eq!(seen, ENCOUNTERS.iter().map(|e| e.0.to_string()).collect());
}

#[test]
fn jaw_worms_follow_their_own_orders_with_the_stronger_moves() {
    // "SDA", "DAS", "ASD" (BoardGame.java:654-658), difficulty 2: 4 / 3 + 1 Block /
    // 1 Strength + 3 Block (BGJawWorm.java:94-104).
    let mut s = fight("BoardGame:Jaw Worms (Hard)", 1);
    let blocks = |s: &GameState| monsters(s).iter().map(|m| m.block).collect::<Vec<_>>();
    let strengths = |s: &GameState| (0..3).map(|i| strength(s, i)).collect::<Vec<_>>();

    assert_eq!(end_turn(&mut s, 3), 3 + 4);
    assert_eq!((blocks(&s), strengths(&s)), (vec![3, 1, 0], vec![1, 0, 0]));
    assert_eq!(end_turn(&mut s, 6), (3 + 1) + 4);
    assert_eq!((blocks(&s), strengths(&s)), (vec![1, 0, 3], vec![1, 0, 1]));
    assert_eq!(end_turn(&mut s, 1), (4 + 1) + (3 + 1));
    assert_eq!((blocks(&s), strengths(&s)), (vec![0, 3, 1], vec![1, 1, 1]));
}

#[test]
fn spire_growth_is_stunned_on_turn_1_whatever_the_roll() {
    for roll in 1..=6 {
        let mut s = fight("BoardGame:Spire Growth", 7 - roll);
        assert_eq!((monsters(&s)[0].damage, monsters(&s)[0].intent.as_str()), (None, "UNKNOWN"), "roll {roll}");
        assert_eq!(end_turn(&mut s, roll), 0);
        let (first, total) = if roll <= 3 { (2, 2 + 3) } else { (4, 4 + 2) };
        assert_eq!((monsters(&s)[0].damage, monsters(&s)[0].hits), (Some(first), 2), "roll {roll}");
        assert_eq!(end_turn(&mut s, 1), total, "roll {roll}");
        assert_eq!(end_turn(&mut s, 1), 5, "the stun is only once");
    }
}

#[test]
fn orb_walkers_gain_strength_every_round() {
    let mut s = fight("BoardGame:Orb Walker v2.3", 3);
    assert_eq!(end_turn(&mut s, 1), 2);
    assert_eq!(strength(&s, 0), 1 + 1, "its move's, then BGOrbWalkerPower's at the end of the round");
    assert_eq!(end_turn(&mut s, 4), 2 + 2);
    assert_eq!((strength(&s, 0), dazed(&mut s)), (4, 0));
    assert_eq!(end_turn(&mut s, 4), 3 + 4);
    assert_eq!((strength(&s, 0), dazed(&mut s)), (5, 1));
    assert_eq!(monsters(&s)[0].powers.iter().filter(|p| p.id == "BGOrbWalkerPower" && p.amount == 1).count(), 1);

    let mut s = fight("BoardGame:Orb Walker v3.2", 1);
    assert_eq!(end_turn(&mut s, 4), 3);
    assert_eq!((strength(&s, 0), dazed(&mut s)), (1, 1));
    assert_eq!(end_turn(&mut s, 1), 2 + 1);
}

#[test]
fn transient_fades_after_its_fourth_attack() {
    let mut s = fight("BoardGame:Transient", 1);
    for (fading, damage) in [(4, 6), (3, 9), (2, 12)] {
        assert_eq!(amount(&monsters(&s)[0].powers, "Fading"), fading);
        assert_eq!(end_turn(&mut s, 1), damage);
    }
    assert_eq!(amount(&monsters(&s)[0].powers, "Fading"), 1);
    s.potions = vec![None, None];
    let before = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(before - s.hp, 15, "it still attacks first");
    assert_eq!(rewards(&s), (2, 0), "fading away is a normal win");
}

#[test]
fn killing_the_transient_gives_the_same_reward() {
    let mut s = fight("BoardGame:Transient", 1);
    combat!(s, monsters)[0].hp = 7;
    play(&mut s, "BGBludgeon", false, Some(0));
    assert_eq!(rewards(&s), (2, 0));
}

/// Give the fight a second, idle copy of its first monster, so it goes on when that dies.
fn add_bystander(state: &mut GameState) {
    let monsters = combat!(state, monsters);
    let copy = Monster { powers: vec![], ..monsters[0].clone() };
    monsters.push(copy);
}

#[test]
fn shifting_gives_block_for_any_damage_and_the_full_killing_blow() {
    let mut s = fight("BoardGame:Transient", 1);
    add_bystander(&mut s);
    play(&mut s, "BGTwin Strike", false, Some(0));
    assert_eq!(*combat!(s, player_block), 2);
    run(&mut s, Effect::DamageFixed(3), ResolvedTarget::Monster(0)); // THORNS
    assert_eq!(*combat!(s, player_block), 5);
    combat!(s, monsters)[0].block = 2;
    run(&mut s, Effect::DamageFixed(3), ResolvedTarget::Monster(0));
    assert_eq!(*combat!(s, player_block), 6, "only what gets past its Block");
    // AbstractMonster.damage calls onAttacked before it limits the damage to the HP left.
    combat!(s, monsters)[0].hp = 3;
    play(&mut s, "BGBludgeon", false, Some(0));
    assert_eq!(monsters(&s)[0].state, MonsterState::Dead);
    assert_eq!(*combat!(s, player_block), 6 + 7);
}

#[test]
fn shifting_and_juggernaut_chain_stops_at_20_block() {
    let mut s = fight("BoardGame:Transient", 1);
    give_player(&mut s, "BGJuggernaut", 1);
    play(&mut s, "BGStrike_R", false, Some(0));
    assert_eq!(*combat!(s, player_block), 20);
    // The Strike and one hit for each point of Block gained. The last hit gains none.
    assert_eq!(monsters(&s)[0].hp, 99 - 1 - 20);

    // With 2 stacks, and killing it on the way.
    let mut s = fight("BoardGame:Transient", 1);
    give_player(&mut s, "BGJuggernaut", 2);
    combat!(s, monsters)[0].hp = 6;
    play(&mut s, "BGStrike_R", false, Some(0));
    assert_eq!(rewards(&s), (2, 0));
}

#[test]
fn maw_cycle_and_its_three_hit_intent() {
    let mut s = fight("BoardGame:Maw", 1);
    assert_eq!(end_turn(&mut s, 1), 0);
    assert_eq!(player_power(&mut s, "BGVulnerable"), 1);
    combat!(s, player_powers).clear();

    // First Nom: the intent says 2 hits. BGFlameBarrierAction hits back once for each.
    assert_eq!((monsters(&s)[0].damage, monsters(&s)[0].hits), (Some(2), 2));
    play(&mut s, "BGFlame Barrier", false, None);
    assert_eq!(monsters(&s)[0].hp, 28 - 2);
    assert_eq!(end_turn(&mut s, 1), 2 * 2);
    assert_eq!(end_turn(&mut s, 1), 0);
    assert_eq!(strength(&s, 0), 2);
    assert_eq!((monsters(&s)[0].damage, monsters(&s)[0].hits), (Some(6), 1));
    assert_eq!(end_turn(&mut s, 1), 6 + 2);

    // After a Slam the intent says 3 (BGMaw.java:123), but it deals multiCount = 2.
    assert_eq!((monsters(&s)[0].damage, monsters(&s)[0].hits), (Some(2), 3));
    play(&mut s, "BGFlame Barrier", false, None);
    assert_eq!(monsters(&s)[0].hp, 28 - 2 - 3);
    assert_eq!(end_turn(&mut s, 1), 2 * (2 + 2));
    assert_eq!(end_turn(&mut s, 1), 0);
    assert_eq!(strength(&s, 0), 4);
    assert_eq!(end_turn(&mut s, 1), 6 + 4);
    assert_eq!(monsters(&s)[0].hits, 3);
}

#[test]
fn writhing_mass_has_a_move_for_each_face() {
    let outcome = |roll| {
        let mut s = fight("BoardGame:Writhing Mass", roll);
        let lost = end_turn(&mut s, 1);
        let block = monsters(&s)[0].block;
        (lost, block, dazed(&mut s), player_power(&mut s, "BGVulnerable"), player_power(&mut s, "BGWeakened"))
    };
    assert_eq!(outcome(1), (0, 0, 0, 1, 0));
    assert_eq!(outcome(2), (0, 0, 2, 0, 0));
    assert_eq!(outcome(3), (6, 0, 0, 0, 0));
    assert_eq!(outcome(4), (5, 5, 0, 0, 0));
    assert_eq!(outcome(5), (7, 0, 0, 0, 0));
    assert_eq!(outcome(6), (4, 0, 0, 0, 1));
    assert_eq!(monsters(&fight("BoardGame:Writhing Mass", 3))[0].hits, 2);
}

/// The die, the combat RNG's next rolls, and the Writhing Mass's move.
fn die_and_rng(state: &mut GameState) -> (u8, [u8; 8], u8) {
    let (die_roll, rng, monsters) = combat!(state, die_roll, rng, monsters);
    let mut rng = rng.clone();
    (die_roll.unwrap(), std::array::from_fn(|_| rng.roll_die(6)), monsters[0].move_index)
}

#[test]
fn reactive_rerolls_the_monster_die_once_for_each_damaging_hit() {
    const MOVES: [u8; 6] = [3, 1, 2, 0, 4, 5];
    for seed in 0..20 {
        for (id, hits) in [("BGStrike_R", 1), ("BGTwin Strike", 2)] {
            let mut s = fight("BoardGame:Writhing Mass", 3);
            *combat!(s, rng) = Rng::from_seed(seed);
            let (_, rolls, _) = die_and_rng(&mut s);
            let initial = *combat!(s, initial_die_roll);
            play(&mut s, id, false, Some(0));
            let (die, _, move_index) = die_and_rng(&mut s);
            assert_eq!(die, rolls[hits - 1], "{id}, seed {seed}");
            assert_eq!(move_index, MOVES[die as usize - 1]);
            // Only monsterRoll changes: the relics' roll is settled and lock-in stays closed.
            assert_eq!((*combat!(s, initial_die_roll), *combat!(s, die_locked)), (initial, true));
            // Spot Weakness (1-3: 1 Strength) reads the new roll.
            play(&mut s, "BGSpot Weakness", false, None);
            assert_eq!(player_power(&mut s, "Strength"), (die <= 3) as i32, "die {die}");
        }
    }
}

#[test]
fn reactive_does_not_refire_die_relics() {
    for seed in 0..20 {
        let mut s = enter("BoardGame:Writhing Mass", 5);
        let relic = |id: &str| serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "counter": -1, "clickable": false, "pulsing": false,
        })).unwrap();
        s.relics = vec![relic("BGMercury Hourglass")];
        s.apply(&Action::LockInDie { roll: 6 });
        *combat!(s, rng) = Rng::from_seed(seed);
        play(&mut s, "BGStrike_R", false, Some(0));
        assert_eq!(monsters(&s)[0].hp, 27 - 1, "no 1 damage from a new roll of 1 or 2");
    }
}

#[test]
fn reactive_ignores_thorns_blocked_hits_kills_and_ownerless_damage() {
    let unchanged = |set_up: fn(&mut Monster), act: fn(&mut GameState)| {
        let mut s = fight("BoardGame:Writhing Mass", 3);
        add_bystander(&mut s);
        set_up(&mut combat!(s, monsters)[0]);
        let before = die_and_rng(&mut s);
        act(&mut s);
        assert_eq!(die_and_rng(&mut s), before);
        monsters(&s)[0].hp
    };
    let strike: fn(&mut GameState) = |s| play(s, "BGStrike_R", false, Some(0));
    assert_eq!(unchanged(|_| (), |s| run(s, Effect::DamageFixedAll(1), ResolvedTarget::NoTarget)), 26, "Combust");
    assert_eq!(unchanged(|m| m.block = 1, strike), 27, "blocked");
    assert_eq!(unchanged(|m| m.hp = 1, strike), 0, "killed");
    let explosive: fn(&mut GameState) = |s| {
        s.potions[0] = Some(potion("BoardGame:BGExplosive Potion"));
        let use_it = s.available_actions().into_iter().find(|a| matches!(a, Action::UsePotion { .. })).unwrap();
        s.apply(&use_it);
    };
    assert_eq!(unchanged(|_| (), explosive), 25, "BGReactivePower needs info.owner");
}

#[test]
fn exploder_counts_down_and_blows_up() {
    // Not the last monster: the fight goes on without it.
    let mut s = fight("BoardGame:Exploder and Friends", 1);
    for m in &mut combat!(s, monsters)[1..] {
        m.pattern = MovePattern::Fixed(0);
        m.move_index = 0;
        m.state = MonsterState::Dead;
        m.hp = 0;
    }
    let spiker = &mut combat!(s, monsters)[2];
    (spiker.hp, spiker.state) = (10, MonsterState::Alive);
    let explosive = |s: &GameState| amount(&monsters(s)[0].powers, "Explosive");
    assert_eq!((explosive(&s), monsters(&s)[0].damage), (3, Some(3)));
    assert_eq!(end_turn(&mut s, 1), 3 + 2);
    assert_eq!((explosive(&s), monsters(&s)[0].damage), (2, None));
    assert_eq!(end_turn(&mut s, 1), 2);
    assert_eq!((explosive(&s), monsters(&s)[0].damage), (1, Some(10)));
    let progress = s.fight_progress();
    assert_eq!(end_turn(&mut s, 1), 10 + 2);
    assert_eq!((monsters(&s)[0].state, monsters(&s)[0].hp), (MonsterState::Dead, 0));
    assert!((s.fight_progress() - progress - 8.0 / 25.0).abs() < 1e-6, "its HP counts as removed");
    assert_eq!(end_turn(&mut s, 1), 2, "only the Spiker is left");

    // The last monster: a normal win.
    let mut s = fight("BoardGame:Exploder and Friends", 1);
    for m in &mut combat!(s, monsters)[1..] {
        (m.hp, m.state) = (0, MonsterState::Dead);
    }
    assert_eq!(end_turn(&mut s, 1), 3);
    assert_eq!(end_turn(&mut s, 1), 0);
    // Block doesn't stop it from killing itself.
    combat!(s, monsters)[0].block = 50;
    assert_eq!(end_turn(&mut s, 1), 10);
    assert_eq!(rewards(&s), (1, 0));
}

#[test]
fn repulsor_orders() {
    for (encounter, idx, low, high) in [
        ("BoardGame:Exploder and Friends", 1, 3, 1),
        ("BoardGame:Repulsor and Friends", 0, 1, 3),
    ] {
        for roll in 1..=6 {
            let mut s = fight(encounter, roll);
            for (i, m) in combat!(s, monsters).iter_mut().enumerate().filter(|(i, _)| *i != idx) {
                (m.hp, m.state) = (0, MonsterState::Dead);
                assert_ne!(i, idx);
            }
            let damage = if roll <= 3 { low } else { high };
            assert_eq!(end_turn(&mut s, 1), damage, "{encounter}, roll {roll}");
            assert_eq!(dazed(&mut s), if damage == 1 { 2 } else { 0 });
        }
    }
}

/// Exploder and Friends with the Spiker (2) holding `spikes`.
fn spiker_fight(spikes: i32) -> GameState {
    let mut s = fight("BoardGame:Exploder and Friends", 1);
    let spiker = &mut combat!(s, monsters)[2];
    assert_eq!(spiker.powers, [Power { id: "BGSpiker".into(), amount: 1 }]);
    spiker.powers[0].amount = spikes;
    s
}

#[test]
fn spiker_moves_and_spikes_cap() {
    let mut s = fight("BoardGame:Exploder and Friends", 1);
    for m in &mut combat!(s, monsters)[..2] {
        (m.hp, m.state) = (0, MonsterState::Dead);
    }
    let pattern = monsters(&s)[2].pattern;
    let (spike, cut) = match pattern {
        MovePattern::DieRoll2([1, 0]) => (1, 4),
        MovePattern::DieRoll2([0, 1]) => (4, 1),
        other => panic!("{other:?}"),
    };
    end_turn(&mut s, spike);
    let start = amount(&monsters(&s)[2].powers, "BGSpiker");
    for expected in start + 1..=8 {
        assert_eq!(end_turn(&mut s, spike), 0);
        assert_eq!(amount(&monsters(&s)[2].powers, "BGSpiker"), expected.min(5));
    }
    end_turn(&mut s, cut);
    assert_eq!(monsters(&s)[2].damage, Some(2));
    assert_eq!(end_turn(&mut s, cut), 2);
}

#[test]
fn spikes_hurt_once_for_each_card_after_it() {
    let mut s = spiker_fight(3);
    play(&mut s, "BGTwin Strike", false, Some(2));
    assert_eq!((s.hp, monsters(&s)[2].hp), (HP - 3, 8), "two hits, spiked once");
    assert_eq!(player_power(&mut s, "BGSpikerProcced"), 0);
    play(&mut s, "BGDefend_R", false, None);
    play(&mut s, "BGStrike_R", false, Some(1));
    assert_eq!(s.hp, HP - 3, "other cards don't");

    // THORNS damage: the player's Block takes it, including Block from the same card.
    *combat!(s, player_block) = 2;
    play(&mut s, "BGStrike_R", false, Some(2));
    assert_eq!((s.hp, *combat!(s, player_block)), (HP - 4, 0));

    // Double Tap's copy is its own card.
    give_player(&mut s, "BGDoubleAttack", 1);
    play(&mut s, "BGStrike_R", false, Some(2));
    assert_eq!(s.hp, HP - 4 - 3);
    let again = s.available_actions().into_iter().find(|a| matches!(a, Action::PickTarget { target_index: 2, .. })).unwrap();
    s.apply(&again);
    assert_eq!(s.hp, HP - 4 - 3 - 3);
}

#[test]
fn spikes_react_to_blocked_zero_damage_and_zero_hit_attacks() {
    let mut s = spiker_fight(2);
    combat!(s, monsters)[2].block = 5;
    play(&mut s, "BGStrike_R", false, Some(2));
    assert_eq!((s.hp, monsters(&s)[2].hp), (HP - 2, 10), "fully blocked");

    give_player(&mut s, "BGWeakened", 1);
    combat!(s, monsters)[2].block = 0;
    play(&mut s, "BGStrike_R", false, Some(2));
    assert_eq!((s.hp, monsters(&s)[2].hp), (HP - 4, 10), "hit for 0");

    // BGWhirlwindAction at X = 0: WEAKVULN_ZEROHITS.
    play(&mut s, "BGWhirlwind", false, None);
    assert_eq!((s.hp, monsters(&s)[2].hp), (HP - 6, 10), "zero hits");
    assert_eq!((monsters(&s)[0].hp, monsters(&s)[1].hp), (8, 7));

    // The same when it's played for free, at a fixed X of 0.
    give_player(&mut s, "BGFreeCardPower", 1);
    play(&mut s, "BGWhirlwind", false, None);
    assert_eq!(s.hp, HP - 8);

    run(&mut s, Effect::DamageFixedAll(1), ResolvedTarget::NoTarget);
    run(&mut s, Effect::DamageFixed(1), ResolvedTarget::Monster(2));
    assert_eq!((player_power(&mut s, "BGSpikerProcced"), monsters(&s)[2].hp), (0, 8), "not to THORNS");
}

#[test]
fn explosive_potion_sets_off_spikes_for_the_next_card() {
    // BGExplosivePotion deals NORMAL damage, and no card ends with it.
    let mut s = spiker_fight(2);
    s.potions[0] = Some(potion("BoardGame:BGExplosive Potion"));
    let use_it = s.available_actions().into_iter().find(|a| matches!(a, Action::UsePotion { .. })).unwrap();
    s.apply(&use_it);
    assert_eq!((s.hp, player_power(&mut s, "BGSpikerProcced"), monsters(&s)[2].hp), (HP, 2, 8));
    play(&mut s, "BGFlex", false, None);
    assert_eq!((s.hp, player_power(&mut s, "BGSpikerProcced")), (HP - 2, 0));
}

#[test]
fn spikes_after_the_spiker_dies() {
    // Others are alive: the player already has BGSpikerProcced, so it still hurts.
    let mut s = spiker_fight(2);
    play(&mut s, "BGBludgeon", true, Some(2));
    assert_eq!((monsters(&s)[2].state, s.hp), (MonsterState::Dead, HP - 2));

    let last_spiker = |hp| {
        let mut s = spiker_fight(2);
        for m in &mut combat!(s, monsters)[..2] {
            (m.hp, m.state) = (0, MonsterState::Dead);
        }
        combat!(s, monsters)[2].hp = hp;
        s
    };
    // The hit that wins the fight: clearPostCombatActions drops SpikerReflectAction.
    let mut s = last_spiker(1);
    play(&mut s, "BGTwin Strike", false, Some(2));
    assert_eq!((rewards(&s), s.hp), ((1, 0), HP));
    // An earlier hit had already given the power, and UseCardAction isn't dropped.
    let mut s = last_spiker(2);
    play(&mut s, "BGTwin Strike", false, Some(2));
    assert_eq!((rewards(&s), s.hp), ((1, 0), HP - 2));
}

#[test]
fn spiker_orders_are_dealt_without_replacement_from_their_own_deck() {
    let spiker = monster_db::lookup("BGSpiker").unwrap();
    let mut firsts = BTreeSet::new();
    for seed in 0..20 {
        let mut decks = MoveOrderDecks::new(seed);
        for _ in 0..3 {
            assert_eq!(decks.remaining_orders_2("BGSpiker").unwrap().len() % 2, 0);
            let mut pair = [decks.draw(spiker), decks.draw(spiker)];
            firsts.insert(format!("{:?}", pair[0]));
            pair.sort_by_key(|p| format!("{p:?}"));
            assert_eq!(pair, [MovePattern::DieRoll2([0, 1]), MovePattern::DieRoll2([1, 0])]);
        }
        // A dealt order stays dealt when the rest is hidden.
        let first = decks.draw(spiker);
        decks.determinize(seed + 1);
        assert_ne!(decks.draw(spiker), first);
    }
    assert_eq!(firsts.len(), 2);
}

#[test]
fn spiker_deck_leaves_the_act_1_and_2_decks_alone() {
    // The orders these seeds dealt before there were two-way decks.
    let ids = ["BGAcidSlime_M", "BGSpikeSlime_M", "BGGreenLouse", "BGHealer", "BGByrd", "BGBronzeOrb"];
    let orders = |decks: &MoveOrderDecks| ids.map(|id| decks.remaining_orders(id).unwrap());
    let mut decks = MoveOrderDecks::new(7);
    assert_eq!(orders(&decks), [
        vec![[2, 1, 0], [1, 2, 0], [0, 1, 2], [2, 0, 1]],
        vec![[1, 0, 2], [0, 1, 2], [2, 1, 0], [0, 2, 1]],
        vec![[0, 1, 2], [2, 0, 1]],
        vec![[0, 2, 1], [1, 0, 2]],
        vec![[1, 0, 2], [2, 0, 1], [2, 1, 0]],
        vec![[0, 1, 2], [1, 2, 0], [2, 0, 1], [0, 2, 1]],
    ]);
    let byrd = monster_db::lookup("BGByrd").unwrap();
    decks.draw(byrd);
    decks.determinize(9);
    assert_eq!(orders(&decks), [
        vec![[0, 1, 2], [2, 0, 1], [1, 2, 0], [2, 1, 0]],
        vec![[2, 1, 0], [0, 1, 2], [0, 2, 1], [1, 0, 2]],
        vec![[0, 1, 2], [2, 0, 1]],
        vec![[1, 0, 2], [0, 2, 1]],
        vec![[2, 1, 0], [2, 0, 1]],
        vec![[2, 0, 1], [0, 1, 2], [0, 2, 1], [1, 2, 0]],
    ]);
    // Refilled decks too.
    let byrds = [[2, 1, 0], [2, 0, 1], [2, 1, 0], [2, 0, 1], [1, 0, 2], [2, 1, 0]];
    assert_eq!(byrds.map(|_| decks.draw(byrd)), byrds.map(MovePattern::DieRoll3));
}

#[test]
fn darkling_moves() {
    // Orders "2S3", "32S", "S32" (BoardGame.java:698-703).
    let mut s = fight("BoardGame:3 Darklings", 1);
    let state = |s: &GameState| monsters(s).iter().map(|m| (m.hp, m.block, amount(&m.powers, "Strength"))).collect::<Vec<_>>();
    for m in combat!(s, monsters) {
        assert_eq!(m.powers, [Power { id: "BGRegrowPower".into(), amount: 1 }]);
        m.hp = 5;
    }
    assert_eq!(end_turn(&mut s, 3), 2 * 2 + 3);
    assert_eq!(state(&s), [(5, 0, 0), (7, 0, 0), (5, 3, 1)]);
    assert_eq!(end_turn(&mut s, 5), 2 * 2 + (3 + 1));
    assert_eq!(state(&s), [(5, 3, 1), (7, 0, 0), (7, 0, 1)]);
    assert_eq!(end_turn(&mut s, 1), (3 + 1) + 2 * (2 + 1));
    assert_eq!(state(&s), [(7, 0, 1), (7, 3, 1), (7, 0, 1)]);
}

#[test]
fn darklings_revive_at_the_end_of_the_round() {
    let mut s = fight("BoardGame:3 Darklings", 1);
    for m in combat!(s, monsters) {
        m.powers.push(Power { id: "BGVulnerable".into(), amount: 1 });
    }
    play(&mut s, "BGBludgeon", false, Some(0));
    let m = &monsters(&s)[0];
    assert_eq!((m.state, m.hp, m.powers.len(), m.damage), (MonsterState::HalfDead, 0, 0, None));
    // Not a target, and it counts as a kill for Feed.
    combat!(s, monsters)[1].hp = 3;
    play(&mut s, "BGFeed", false, Some(1));
    assert_eq!(player_power(&mut s, "Strength"), 1);
    assert_eq!(monsters(&s)[1].state, MonsterState::HalfDead);
    assert!(s.available_actions().iter().all(|a| !matches!(a, Action::PlayCard { target_index: Some(0 | 1), .. })));

    // Only the third acts (S). Both come back with 4 HP and their Regrow.
    assert_eq!(end_turn(&mut s, 1), 0);
    for m in &monsters(&s)[..2] {
        assert_eq!((m.state, m.hp, m.max_hp), (MonsterState::Alive, 4, 8));
        assert_eq!(m.powers, [Power { id: "BGRegrowPower".into(), amount: 1 }]);
    }
    assert_eq!(end_turn(&mut s, 1), 2 * 2 + 3, "with the moves for the new roll");
    // It can happen again.
    play(&mut s, "BGBludgeon", false, Some(0));
    assert_eq!(monsters(&s)[0].state, MonsterState::HalfDead);
}

#[test]
fn all_darklings_down_wins() {
    let mut s = fight("BoardGame:3 Darklings", 1);
    s.potions = vec![None, None];
    for idx in 0..3 {
        assert!(s.fight_progress() < 1.0);
        play(&mut s, "BGBludgeon", true, Some(idx));
    }
    assert_eq!(rewards(&s), (0, 1));
    // At once.
    let mut s = fight("BoardGame:3 Darklings", 1);
    run(&mut s, Effect::DamageFixedAll(8), ResolvedTarget::NoTarget);
    assert_eq!(rewards(&s).0, 0);
}

#[test]
fn a_die_changed_after_a_darkling_falls_gives_it_a_move() {
    // DieMoveAction doesn't look at halfDead. Reachable with Fire Breathing in the turn's draw
    // and a die changed before it is locked in.
    let falls_before_lock_in = |roll: u8| {
        let mut s = enter("BoardGame:3 Darklings", 5);
        // "2S3" for the one that falls; the others do nothing.
        for m in &mut combat!(s, monsters)[1..] {
            (m.pattern, m.move_index) = (MovePattern::Fixed(3), 3);
        }
        *combat!(s, die_roll) = Some(1);
        *combat!(s, initial_die_roll) = Some(1);
        run(&mut s, Effect::DamageFixed(8), ResolvedTarget::Monster(0));
        assert_eq!((monsters(&s)[0].state, monsters(&s)[0].move_index), (MonsterState::HalfDead, 3));
        s.apply(&Action::LockInDie { roll });
        let lost = end_turn(&mut s, 1);
        let m = &monsters(&s)[0];
        assert_eq!(m.state, MonsterState::Alive);
        (lost, m.hp, m.block, amount(&m.powers, "Strength"))
    };
    assert_eq!(falls_before_lock_in(1), (0, 4, 0, 0), "not changed: Reincarnate");
    assert_eq!(falls_before_lock_in(2), (4, 4, 0, 0));
    assert_eq!(falls_before_lock_in(3), (0, 4, 3, 0), "no powers on a half-dead monster");
    assert_eq!(falls_before_lock_in(5), (3, 6, 0, 0), "HealAction works, so it's back with 2 + 4");
}

#[test]
fn patterns_effects_and_fights_survive_json() {
    for pattern in [
        MovePattern::DieRoll2Pool(monster_db::SPIKER_ORDERS),
        MovePattern::DieRoll6([3, 1, 2, 0, 4, 5]),
        MovePattern::FirstThenDieRoll2 { first: 0, rest: [1, 2] },
    ] {
        let json = serde_json::to_string(&pattern).unwrap();
        assert_eq!(serde_json::from_str::<MovePattern>(&json).unwrap(), pattern);
    }
    for effect in [
        Effect::MonsterSuicide,
        Effect::RerollMonsterDie,
        Effect::ZeroHitAttack,
        Effect::ZeroHitAttackAll,
        Effect::GainSecondRandomCurse,
        Effect::OpenRelicReward,
        Effect::DamageFixedAllOwnerless(2),
    ] {
        let json = serde_json::to_string(&effect).unwrap();
        assert_eq!(serde_json::from_str::<Effect>(&json).unwrap(), effect);
    }
    for &(id, ..) in ENCOUNTERS {
        for turns in 0..3 {
            let mut s = fight(id, 2);
            for _ in 0..turns {
                end_turn(&mut s, 5);
            }
            let mut back = GameState::from_json(&s.to_json_with_stack().unwrap()).unwrap();
            assert_eq!(monsters(&back), monsters(&s), "{id}");
            assert_eq!(end_turn(&mut back, 3), end_turn(&mut s, 3), "{id}, turn {turns}");
            let shown = |s: &GameState| monsters(s).iter().map(|m| (m.hp, m.move_index, m.damage, m.hits)).collect::<Vec<_>>();
            assert_eq!(shown(&back), shown(&s), "{id}, turn {turns}");
        }
    }
}

#[test]
fn a_half_dead_darkling_survives_json() {
    let mut s = fight("BoardGame:3 Darklings", 1);
    play(&mut s, "BGBludgeon", true, Some(1));
    let mut back = GameState::from_json(&s.to_json_with_stack().unwrap()).unwrap();
    assert_eq!(monsters(&back), monsters(&s));
    assert_eq!(monsters(&back)[1].state, MonsterState::HalfDead);
    assert_eq!(end_turn(&mut back, 1), 4);
    assert_eq!((monsters(&back)[1].state, monsters(&back)[1].hp), (MonsterState::Alive, 4));
}

#[test]
fn every_move_is_used() {
    // Each monster's table against what its pattern (or its encounters' orders) can select.
    let mut used: BTreeMap<&str, BTreeSet<u8>> = BTreeMap::new();
    for &(id, ..) in ENCOUNTERS {
        for em in encounter_db::lookup(id).unwrap().monsters {
            let pattern = em.pattern.unwrap_or(monster_db::lookup(em.id).unwrap().pattern);
            let moves: Vec<u8> = match pattern {
                MovePattern::DieRoll2(o) => o.to_vec(),
                MovePattern::DieRoll3(o) => o.to_vec(),
                MovePattern::DieRoll6(o) => o.to_vec(),
                MovePattern::DieRoll2Pool(o) => o.concat(),
                MovePattern::FirstThenDieRoll2 { first, rest } => vec![first, rest[0], rest[1]],
                MovePattern::Sequence(o) => o.to_vec(),
                MovePattern::StateMachine { states } => states.iter().map(|s| s.move_index).collect(),
                other => panic!("{other:?}"),
            };
            used.entry(em.id).or_default().extend(moves);
        }
    }
    for (id, moves) in used {
        let mut table: BTreeSet<u8> = (0..monster_db::lookup(id).unwrap().moves.len() as u8).collect();
        match id {
            "BGJawWorm" => table.retain(|&m| m > 2), // 0-2 are the Act 1 Jaw Worms'
            "BGDarkling" => assert!(table.remove(&3)), // Reincarnate, set when it falls
            _ => {}
        }
        assert_eq!(moves, table, "{id}");
    }
}
