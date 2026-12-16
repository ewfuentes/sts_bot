//! Batch 4 integration tests: Act 2 elites, Act 2 bosses, Painful Stabs, RemovePower,
//! Champ's phase 2 + fight_progress + boss_hp_scale, Collector slots, Gremlin Leader's
//! rally bug, minion-keeps-fight-alive, and `final_act = 2` runs.

use sts_simulator::effects::Effect;
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::monster_db::{self, MovePattern};
use sts_simulator::{
    monster_turn_order, Action, Card, GameState, MapNodeKind, Monster, MonsterState, Potion,
    Power, Rng, Screen,
};

fn card(id: &str, cost: i8, card_type: &str) -> Card {
    Card {
        id: id.to_string(),
        name: id.to_string(),
        cost,
        card_type: card_type.to_string(),
        upgraded: false,
    }
}

fn strike_card() -> Card {
    card("BGStrike_R", 1, "ATTACK")
}

fn defend_card() -> Card {
    card("BGDefend_R", 1, "SKILL")
}

fn flame_barrier_card() -> Card {
    card("BGFlame Barrier", 2, "SKILL")
}

fn start_encounter(
    encounter_id: &str,
    seed: u64,
    hp: u16,
    deck: Vec<Card>,
    potions: Vec<Option<Potion>>,
    boss_hp_scale: f32,
) -> GameState {
    let json = serde_json::json!({
        "hp": hp,
        "max_hp": hp,
        "gold": 0,
        "floor": 1,
        "act": 2,
        "ascension": 0,
        "deck": deck,
        "relics": [],
        "potions": potions,
        "actions": [],
        "screen": {
            "type": "combat",
            "encounter": encounter_id,
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    state.boss_hp_scales = [boss_hp_scale; 4];
    state.move_order_decks.determinize(seed);
    let enc = encounter_db::lookup(encounter_id).expect("known encounter");
    let scale = state.hp_scale_for(encounter_id);
    if let Screen::Combat { monsters, rng, .. } = state.current_screen_mut() {
        *rng = Rng::from_seed(seed);
        for em in enc.monsters {
            let mhp = sts_simulator::scale_hp(em.hp, scale);
            monsters.push(Monster {
                id: em.id.to_string(),
                name: em.id.to_string(),
                hp: mhp,
                max_hp: mhp,
                block: 0,
                intent: "UNKNOWN".to_string(),
                damage: None,
                hits: 1,
                powers: vec![],
                state: MonsterState::Alive,
                move_index: em.move_index,
                pattern: em.pattern.unwrap_or_default(),
                lethal_response_used: false,
                cannot_lose: false,
                x: em.x,
            });
        }
    }
    state.start_combat();
    state
}

fn gamblers_brew() -> Option<Potion> {
    Some(Potion {
        id: "BoardGame:BGGamblersBrew".to_string(),
        name: "Gambler's Brew".to_string(),
    })
}

fn lock_die_if_needed(state: &mut GameState, roll: u8) {
    let action = state
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::LockInDie { roll: r } if *r == roll));
    if let Some(a) = action {
        state.apply(&a);
    }
}

fn count_card_in_pile(state: &GameState, pile_name: &str, card_id: &str) -> usize {
    match state.current_screen() {
        Screen::Combat {
            hand,
            draw_pile,
            discard_pile,
            exhaust_pile,
            ..
        } => match pile_name {
            "draw" => draw_pile.iter().filter(|c| c.id == card_id).count(),
            "discard" => discard_pile.iter().filter(|c| c.id == card_id).count(),
            "hand" => hand.iter().filter(|hc| hc.card.id == card_id).count(),
            "all" => {
                hand.iter().filter(|hc| hc.card.id == card_id).count()
                    + draw_pile.iter().filter(|c| c.id == card_id).count()
                    + discard_pile.iter().filter(|c| c.id == card_id).count()
                    + exhaust_pile.iter().filter(|c| c.id == card_id).count()
            }
            _ => panic!("unknown pile {pile_name}"),
        },
        _ => panic!("expected Combat"),
    }
}

fn monster_power(state: &GameState, idx: usize, power_id: &str) -> i32 {
    match state.current_screen() {
        Screen::Combat { monsters, .. } => monsters[idx]
            .powers
            .iter()
            .find(|p| p.id == power_id)
            .map(|p| p.amount)
            .unwrap_or(0),
        _ => panic!("expected Combat"),
    }
}

fn player_power(state: &GameState, power_id: &str) -> i32 {
    match state.current_screen() {
        Screen::Combat { player_powers, .. } => player_powers
            .iter()
            .find(|p| p.id == power_id)
            .map(|p| p.amount)
            .unwrap_or(0),
        _ => panic!("expected Combat"),
    }
}

fn run_effects(state: &mut GameState, effects: Vec<Effect>, target_index: Option<u8>) {
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("run".to_string(), effects)],
        target_index,
    });
    state.apply(&Action::PickChoice {
        choice_index: 0,
        label: "run".to_string(),
    });
}

/// Book of Stabbing full cycle & Painful Stabs (`BGBookOfStabbing.java:57-128`,
/// `BGPainfulStabsPower.java:14-38`):
/// - 30 HP, starts with `BGPainful Stabs`.
/// - Move A: removes `BGPainful Stabs` before hit 1 (1 dmg, no Dazed), regains it before
///   hit 2 (1 dmg, adds 1 Dazed iff unblocked), +1 Strength.
/// - Move B: 3 dmg (+Str, adds 1 Dazed iff unblocked), +1 Strength.
/// - Repeats A, B, A, B...
#[test]
fn book_of_stabbing_full_cycle_and_painful_stabs() {
    let mut state = start_encounter(
        "BoardGame:Book of Stabbing",
        1,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].id, "BGBookOfStabbing");
        assert_eq!(monsters[0].hp, 30);
        assert_eq!(monsters[0].hits, 2);
    }
    assert_eq!(monster_power(&state, 0, "BGPainful Stabs"), 1);

    // Turn 1 (Move A, 0 block): hit 1 deals 1 (no Dazed because Painful Stabs removed),
    // hit 2 deals 1 (adds 1 Dazed to draw pile), then +1 Strength.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 98, "Move A deals 1 + 1 = 2 damage");
    assert_eq!(
        count_card_in_pile(&state, "all", "Dazed"),
        1,
        "only the second hit of Move A may add a Dazed (BGBookOfStabbing.java:89-104)"
    );
    assert_eq!(monster_power(&state, 0, "Strength"), 1);
    assert_eq!(monster_power(&state, 0, "BGPainful Stabs"), 1);

    // Turn 2 (Move B, 0 block): 3 + 1 Str = 4 damage, +1 Dazed, +1 Strength (now 2).
    state.apply(&Action::EndTurn);
    // The first Dazed was drawn and is Ethereal, so it has vanished (CardDisappearsOnExhaust).
    assert_eq!(state.hp, 94, "Move B deals 3 + 1 Str = 4 damage");
    assert_eq!(count_card_in_pile(&state, "all", "Dazed"), 1);
    assert_eq!(monster_power(&state, 0, "Strength"), 2);

    // Turn 3 (Move A again, fully blocked with 6 block): 1+2 = 3 per hit -> 6 total blocked -> 0 Dazed added!
    if let Screen::Combat { player_block, .. } = state.current_screen_mut() {
        *player_block = 6;
    }
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 94, "6 block absorbs both 3-damage hits");
    assert_eq!(
        count_card_in_pile(&state, "all", "Dazed"),
        0,
        "fully blocked hits must not trigger Painful Stabs (BGPainfulStabsPower.java:35)"
    );
    assert_eq!(monster_power(&state, 0, "Strength"), 3);

    // Turn 4 (Move B again, 10 block -> blocked): 3 + 3 Str = 6 dmg absorbed -> no Dazed, Str -> 4.
    if let Screen::Combat { player_block, .. } = state.current_screen_mut() {
        *player_block = 10;
    }
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 94);
    assert_eq!(count_card_in_pile(&state, "all", "Dazed"), 0);
    assert_eq!(monster_power(&state, 0, "Strength"), 4);
}

/// Gremlin Leader full move cycle & summoned gremlins starting their own cycle
/// (`BGGremlinLeader.java:66-166`, `BGGremlinWizard.java:65-160`).
#[test]
fn gremlin_leader_full_cycle_and_summoned_gremlin_starts_fresh_cycle() {
    let mut state = start_encounter(
        "BoardGame:Gremlin Leader",
        42,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    // Pre-battle summons 2 gremlins at -366 and -170 in front of Leader at 35.
    if let Screen::Combat {
        monsters,
        turn_order,
        ..
    } = state.current_screen()
    {
        assert_eq!(monsters.len(), 3);
        assert_eq!(monsters[0].id, "BGGremlinLeader");
        assert_eq!(monsters[0].hp, 30);
        assert_eq!(monsters[0].x, Some(35));
        // addToTop inserts slot 1 (-170) at storage idx 1, then slot 0 (-366) at storage idx 2.
        assert_eq!(monsters[1].x, Some(-170));
        assert_eq!(monsters[2].x, Some(-366));
        assert_eq!(turn_order, &vec![2, 1, 0]);
    } else {
        panic!("expected Combat");
    }

    // Make slot 0 a BGGremlinWizard (so we also verify its Charging -> Ultimate Blast cycle
    // when resummoned) and slot 1 a BGGremlinFat (1 dmg).
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[2].id = "BGGremlinWizard".to_string();
        monsters[2].name = "BGGremlinWizard".to_string();
        monsters[2].hp = 4;
        monsters[2].max_hp = 4;
        monsters[2].pattern = MovePattern::FirstThenRepeat { first: 0, repeat: 1 };
        monsters[2].move_index = 0;

        monsters[1].id = "BGGremlinFat".to_string();
        monsters[1].name = "BGGremlinFat".to_string();
        monsters[1].hp = 3;
        monsters[1].max_hp = 3;
        monsters[1].pattern = MovePattern::Fixed(0);
        monsters[1].move_index = 0;
    }

    // Turn 1 (Leader Move A: Encourage — 2 dmg, then +1 Str and +1 Block to all living monsters).
    // Gremlins act BEFORE Leader: Wizard charges (0), Fat deals 1, Leader deals 2 -> 3 total dmg.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 97, "Wizard(0) + Fat(1) + Leader(2) = 3 damage");
    for idx in 0..3 {
        assert_eq!(monster_power(&state, idx, "Strength"), 1, "all 3 monsters get +1 Str");
        if let Screen::Combat { monsters, .. } = state.current_screen() {
            assert_eq!(monsters[idx].block, 1, "all 3 monsters get +1 Block");
        }
    }

    // Turn 2 (Leader Move B: Stab — 5 + 1 Str = 6 dmg).
    // Wizard blasts (3+1=4), Fat deals (1+1=2), Leader deals (5+1=6) -> 12 total dmg.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 85, "Wizard(4) + Fat(2) + Leader(6) = 12 damage");

    // Kill Wizard (idx 2, slot 0 at -366) before Turn 3 (Leader Move C: Rally).
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[2].hp = 0;
        monsters[2].state = MonsterState::Dead;
    }

    // Turn 3 (Leader Move C: Rally): Fat acts (1+1=2 dmg), Leader rallies slot 0 (Wizard at -366).
    // The newly summoned Wizard must NOT act or advance its move on Turn 3!
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 83, "only Fat(2) acts on Turn 3; summoned Wizard must not act");
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 4);
        assert_eq!(monsters[3].id, "BGGremlinWizard");
        assert_eq!(monsters[3].x, Some(-366));
        assert_eq!(
            monsters[3].move_index, 0,
            "summoned Wizard must still be on Charging (move 0), not advanced"
        );
    }

    // Turn 4 (Leader back to Move A: Encourage):
    // New Wizard executes Charging (0 dmg, advances to move 1), Fat deals 2, Leader deals 2+1=3 -> 5 dmg.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 78, "new Wizard charges (0) + Fat(2) + Leader(3) = 5 damage");
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[3].move_index, 1, "Wizard now primed for Ultimate Blast");
    }
}

/// Gremlin Leader rally bug (`BGSpawnTwoGremlinsForGremlinLeaderAction.java:30-66`):
/// - Slot 0 is checked at monster-list index 0 and slot 1 at monster-list index 1 (dead included).
/// - After slot 0 dies and is replaced, index 1 holds the dead slot-0 gremlin, so every
///   subsequent rally summons another slot-1 gremlin even while the previous one lives -> 3+ living gremlins.
/// - Both checks run before spawning, and `addToTop` inserts slot 1 before slot 0.
#[test]
fn gremlin_leader_rally_bug_reaches_three_living_gremlins() {
    let mut state = start_encounter(
        "BoardGame:Gremlin Leader",
        9,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );

    let (slot0_type, slot1_type) = match state.current_screen() {
        Screen::Combat { monsters, turn_order, .. } => {
            assert_eq!(turn_order, &vec![2, 1, 0]);
            (monsters[2].id.clone(), monsters[1].id.clone())
        }
        _ => panic!("expected Combat"),
    };

    // Kill slot 0 (storage idx 2, turn_order[0]).
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[2].hp = 0;
        monsters[2].state = MonsterState::Dead;
        // Fast-forward Leader to Move 2 (Rally).
        monsters[0].move_index = 2;
    }

    // Rally #1: turn_order[0] (idx 2) is dead -> spawns slot0_type at -366 (storage idx 3).
    // New turn_order: [3 (alive, -366), 2 (dead, -366), 1 (alive, -170), 0 (Leader, 35)].
    run_effects(
        &mut state,
        vec![Effect::RallyPoolSlots {
            pool: encounter_db::GREMLIN_POOL,
            slots: &[-366, -170],
            initial: false,
        }],
        Some(0),
    );
    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 4);
        assert_eq!(monsters[3].id, slot0_type);
        assert_eq!(monsters[3].x, Some(-366));
        assert_eq!(turn_order, &vec![3, 2, 1, 0]);
    }

    // Rally #2: turn_order[0] is idx 3 (alive), turn_order[1] is idx 2 (DEAD!).
    // The mod bug sees index 1 as dying and spawns a SECOND living slot-1 gremlin at -170!
    run_effects(
        &mut state,
        vec![Effect::RallyPoolSlots {
            pool: encounter_db::GREMLIN_POOL,
            slots: &[-366, -170],
            initial: false,
        }],
        Some(0),
    );
    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 5);
        assert_eq!(monsters[4].id, slot1_type);
        assert_eq!(monsters[4].x, Some(-170));
        // Inserted at position 2 (after idx 3 and dead idx 2 at -366, before existing idx 1 at -170).
        assert_eq!(turn_order, &vec![3, 2, 4, 1, 0]);
        let alive_gremlins = monsters
            .iter()
            .filter(|m| m.id != "BGGremlinLeader" && m.state == MonsterState::Alive)
            .count();
        assert_eq!(
            alive_gremlins, 3,
            "rally bug must reach 3 living gremlins alongside Gremlin Leader"
        );
    }

    // Also verify `addToTop` insertion order when BOTH slots are dead at the start of Rally:
    let mut both = start_encounter(
        "BoardGame:Gremlin Leader",
        9,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = both.current_screen_mut() {
        monsters[1].hp = 0;
        monsters[1].state = MonsterState::Dead;
        monsters[2].hp = 0;
        monsters[2].state = MonsterState::Dead;
    }
    run_effects(
        &mut both,
        vec![Effect::RallyPoolSlots {
            pool: encounter_db::GREMLIN_POOL,
            slots: &[-366, -170],
            initial: false,
        }],
        Some(0),
    );
    if let Screen::Combat { monsters, turn_order, .. } = both.current_screen() {
        assert_eq!(monsters.len(), 5);
        // addToTop inserts slot 1 (-170) first -> storage idx 3, then slot 0 (-366) -> storage idx 4.
        assert_eq!(monsters[3].x, Some(-170));
        assert_eq!(monsters[4].x, Some(-366));
        assert_eq!(turn_order, &vec![4, 2, 3, 1, 0]);
    }
}

/// Taskmaster encounter: BGBlueSlaver ("W2d"), BGSlaverBoss (13 HP), BGRedSlaver ("DV3")
/// (`BoardGame.java:642-646`, `BGTaskmaster.java:39-81`, `BGBlueSlaver.java:53-110, 161-171`,
/// `BGRedSlaver.java:53-100`).
#[test]
fn taskmaster_and_blue_slaver_w2d_full_move_cycles() {
    // Verify BGSlaverBoss full cycle (1 dmg + 1 Str every turn) with Slavers dead.
    let mut state = start_encounter(
        "BoardGame:Taskmaster",
        3,
        100,
        vec![defend_card(); 10],
        vec![gamblers_brew(), None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        assert_eq!(monsters.len(), 3);
        assert_eq!(monsters[0].id, "BGBlueSlaver");
        assert_eq!(monsters[0].hp, 10);
        assert_eq!(monsters[1].id, "BGSlaverBoss");
        assert_eq!(monsters[1].hp, 13);
        assert_eq!(monsters[2].id, "BGRedSlaver");
        assert_eq!(monsters[2].hp, 10);
        // Kill Slavers to isolate Taskmaster.
        monsters[0].hp = 0;
        monsters[0].state = MonsterState::Dead;
        monsters[2].hp = 0;
        monsters[2].state = MonsterState::Dead;
    }
    lock_die_if_needed(&mut state, 1);
    state.apply(&Action::EndTurn); // 1 dmg, Str -> 1
    assert_eq!(state.hp, 99);
    assert_eq!(monster_power(&state, 1, "Strength"), 1);
    lock_die_if_needed(&mut state, 1);
    state.apply(&Action::EndTurn); // 2 dmg, Str -> 2
    assert_eq!(state.hp, 97);
    assert_eq!(monster_power(&state, 1, "Strength"), 2);

    // Verify BGBlueSlaver "W2d" on all 3 die buckets (1-2: Rake 2+1 Weak, 3-4: Sweep 2, 5-6: Stab 2+1 Dazed).
    for (roll, expected_dmg, expected_weak, expected_dazed) in [
        (1u8, 2u16, 1i32, 0usize),
        (3u8, 2u16, 0i32, 0usize),
        (5u8, 2u16, 0i32, 1usize),
    ] {
        let mut s = start_encounter(
            "BoardGame:Taskmaster",
            5,
            50,
            vec![defend_card(); 10],
            vec![gamblers_brew(), None],
            1.0,
        );
        if let Screen::Combat { monsters, .. } = s.current_screen_mut() {
            monsters[1].hp = 0;
            monsters[1].state = MonsterState::Dead;
            monsters[2].hp = 0;
            monsters[2].state = MonsterState::Dead;
        }
        lock_die_if_needed(&mut s, roll);
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, 50 - expected_dmg, "Blue Slaver W2d roll {roll} damage");
        assert_eq!(player_power(&s, "BGWeakened"), expected_weak, "Blue Slaver W2d roll {roll} Weak");
        assert_eq!(
            count_card_in_pile(&s, "all", "Dazed"),
            expected_dazed,
            "Blue Slaver W2d roll {roll} Dazed"
        );
    }
}

/// Bronze Automaton full 4-move cycle + pre-battle Bronze Orb in front
/// (`BGBronzeAutomaton.java:51-126`, `BGBronzeOrb.java:48-119`, `BGTheCity.java:119-130`).
#[test]
fn bronze_automaton_and_bronze_orb_full_cycles_and_deck() {
    let mut state = start_encounter(
        "Automaton",
        7,
        100,
        vec![defend_card(); 10],
        vec![gamblers_brew(), None],
        1.0,
    );

    if let Screen::Combat {
        monsters,
        turn_order,
        ..
    } = state.current_screen()
    {
        assert_eq!(monsters.len(), 2);
        assert_eq!(monsters[0].id, "BGBronzeAutomaton");
        assert_eq!(monsters[0].hp, 55);
        assert_eq!(monsters[0].x, Some(-50));
        assert_eq!(monsters[1].id, "BGBronzeOrb");
        assert_eq!(monsters[1].hp, 19);
        assert_eq!(monsters[1].x, Some(-300));
        // Orb (-300) acts before Automaton (-50).
        assert_eq!(turn_order, &vec![1, 0]);
        assert!(matches!(monsters[1].pattern, MovePattern::DieRoll3(_)));
    } else {
        panic!("expected Combat");
    }

    // Verify Bronze Orb deck draws all 4 exact orders without replacement (`BGTheCity.java:119-130`).
    let mut decks = monster_db::MoveOrderDecks::new(123);
    let orb_info = monster_db::lookup("BGBronzeOrb").unwrap();
    let mut drawn = Vec::new();
    for _ in 0..4 {
        let MovePattern::DieRoll3(ord) = decks.draw(orb_info) else {
            panic!("expected DieRoll3");
        };
        drawn.push(ord);
    }
    drawn.sort();
    let mut expected = monster_db::BRONZE_ORB_ORDERS.to_vec();
    expected.sort();
    assert_eq!(drawn, expected, "Bronze Orb deck must contain exact 4 orders: 3DB, 3BD, DB3, B3D");

    // Test Bronze Orb's 3 moves with Automaton alive (Force pattern [0, 1, 2] -> Beam 3, Daze 2+Dazed, Block 3):
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[1].pattern = MovePattern::DieRoll3([0, 1, 2]);
    }
    // Roll 5 (Support Beam): Orb grants 3 Block to Automaton; Automaton Move 0 (+1 Str).
    lock_die_if_needed(&mut state, 5);
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 100);
    assert_eq!(monster_power(&state, 0, "Strength"), 1);
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].block, 3, "Orb Support Beam grants 3 Block to Automaton");
    }

    // Roll 3 (Daze Beam: 2 dmg + 1 Dazed); Automaton Move 1 (Flail: (1+1) x 2 = 4 dmg).
    // Automaton's 3 Block decays before moves.
    state.potions[0] = gamblers_brew();
    lock_die_if_needed(&mut state, 3);
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 94, "Orb(2) + Automaton Flail(2+2=4) = 6 damage");
    assert_eq!(count_card_in_pile(&state, "all", "Dazed"), 1);

    // Apply Weak & Vulnerable to Automaton before Move 2 (+1 Str, remove own Weak & Vulnerable).
    // Roll 1 (Orb Beam: 3 dmg).
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[0].powers.push(Power { id: "BGWeakened".into(), amount: 2 });
        monsters[0].powers.push(Power { id: "BGVulnerable".into(), amount: 2 });
    }
    state.potions[0] = gamblers_brew();
    lock_die_if_needed(&mut state, 1);
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 91, "Orb Beam deals 3 damage");
    assert_eq!(monster_power(&state, 0, "Strength"), 2);
    assert_eq!(
        monster_power(&state, 0, "BGWeakened"),
        0,
        "Automaton Move 2 removes own Weak (BGBronzeAutomaton.java:113)"
    );
    assert_eq!(
        monster_power(&state, 0, "BGVulnerable"),
        0,
        "Automaton Move 2 removes own Vulnerable (BGBronzeAutomaton.java:114)"
    );

    // Kill Orb so we can cleanly check Automaton Move 3 (HYPER BEAM: 7 + 2 Str = 9 dmg) and wrap to Move 0.
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[1].hp = 0;
        monsters[1].state = MonsterState::Dead;
    }
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 82, "Automaton Hyper Beam deals 7 + 2 Str = 9 damage");

    // Next turn wraps to Move 0 (+1 Str -> 3, no damage).
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 82);
    assert_eq!(monster_power(&state, 0, "Strength"), 3);
}

/// Champ full phase 1 & phase 2 cycles, `BGChampPhase2WarningPower`, `boss_hp_scale`,
/// `fight_progress` monotonicity across phase 2, and Flame Barrier / mid-attack lethal transition
/// (`BGChamp.java:62-169, 283-312`, `BGChampPhase2WarningPower.java:7-26`).
#[test]
fn champ_full_cycle_phase2_boss_scale_fight_progress_and_flame_barrier() {
    let mut state = start_encounter(
        "Champ",
        11,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].id, "BGChamp");
        assert_eq!(monsters[0].hp, 40);
    }
    assert_eq!(monster_power(&state, 0, "BGChampPhase2WarningPower"), 1);
    assert!((state.fight_progress() - 0.0).abs() < 1e-6);

    // Phase 1 cycle: Move 0 (4 dmg), Move 1 (1 Weak, +1 Str), Move 2 (5+1=6 dmg, 3 Block), back to Move 0.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 96, "Champ Move 0: 4 dmg");

    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 96, "Champ Move 1: no dmg");
    assert_eq!(player_power(&state, "BGWeakened"), 1);
    assert_eq!(monster_power(&state, 0, "Strength"), 1);

    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 90, "Champ Move 2: 5 + 1 Str = 6 dmg");
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].block, 3, "Champ Move 2 gains 3 Block");
        assert_eq!(monsters[0].move_index, 0, "Phase 1 wraps back to Move 0");
    }

    // Test fight_progress & boss_hp_scale = 0.5 (20 HP per phase, 40 total):
    let mut scaled = start_encounter(
        "Champ",
        12,
        100,
        vec![flame_barrier_card(), strike_card(), defend_card(), defend_card(), defend_card()],
        vec![None, None],
        0.5,
    );
    if let Screen::Combat { monsters, .. } = scaled.current_screen_mut() {
        assert_eq!(monsters[0].max_hp, 20, "boss_hp_scale 0.5 halves Champ HP to 20");
        monsters[0].hp = 1;
        monsters[0].powers.push(Power { id: "BGWeakened".into(), amount: 2 });
        monsters[0].powers.push(Power { id: "BGVulnerable".into(), amount: 2 });
    }
    // At 1/20 in phase 1: remaining = 1 + 20 = 21, total = 40 -> progress = 19/40 = 0.475.
    let progress_before = scaled.fight_progress();
    assert!(
        (progress_before - 19.0 / 40.0).abs() < 1e-6,
        "expected 0.475 before phase 2, got {progress_before}"
    );

    // Bring 1-HP Champ (intending Move 0, 4 dmg) to 0 via BGFlameBarrier:
    // triggers phase 2, removes warning power, heals to max_hp (20, NOT 40), sets Move 3 (Anger).
    let play_fb = scaled
        .available_actions()
        .into_iter()
        .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGFlame Barrier"))
        .expect("Flame Barrier playable");
    scaled.apply(&play_fb);

    assert_eq!(monster_power(&scaled, 0, "BGChampPhase2WarningPower"), 0);
    if let Screen::Combat { monsters, .. } = scaled.current_screen() {
        assert_eq!(monsters[0].state, MonsterState::Alive);
        assert_eq!(monsters[0].hp, 20, "Champ phase 2 heal respects boss_hp_scale");
        assert!(!monsters[0].cannot_lose);
        assert!(monsters[0].lethal_response_used);
        assert_eq!(monsters[0].move_index, 3, "next move must be phase 2 Anger (move 3)");
    }
    let progress_after = scaled.fight_progress();
    assert!(
        (progress_after - 0.5).abs() < 1e-6 && progress_after >= progress_before,
        "fight_progress must not drop at phase 2 start (got {progress_after})"
    );

    // End turn: Champ executes Move 3 (Anger: removes own Weak & Vuln, 0 dmg) -> next is Move 4 (Execute).
    let hp_before_anger = scaled.hp;
    scaled.apply(&Action::EndTurn);
    assert_eq!(scaled.hp, hp_before_anger);
    assert_eq!(monster_power(&scaled, 0, "BGWeakened"), 0);
    assert_eq!(monster_power(&scaled, 0, "BGVulnerable"), 0);

    // Next turn: Move 4 (Execute: 4 x 2 = 8 dmg; clear player block first).
    if let Screen::Combat { player_block, .. } = scaled.current_screen_mut() {
        *player_block = 0;
    }
    scaled.apply(&Action::EndTurn);
    assert_eq!(scaled.hp, hp_before_anger - 8, "Phase 2 Execute deals 4 x 2 = 8 dmg");

    // Next turn: Move 5 (Gloat: +1 Str, 0 dmg).
    scaled.apply(&Action::EndTurn);
    assert_eq!(scaled.hp, hp_before_anger - 8);
    assert_eq!(monster_power(&scaled, 0, "Strength"), 1);

    // Next turn: back to Move 4 (Execute: (4 + 1) x 2 = 10 dmg).
    scaled.apply(&Action::EndTurn);
    assert_eq!(scaled.hp, hp_before_anger - 18, "Phase 2 alternates Execute (5x2=10) and Gloat");

    // Second lethal hit kills Champ for real (combat ends).
    if let Screen::Combat { monsters, .. } = scaled.current_screen_mut() {
        monsters[0].hp = 1;
    }
    run_effects(&mut scaled, vec![Effect::DamageFixed(1)], Some(0));
    assert!(
        !matches!(scaled.current_screen(), Screen::Combat { .. }),
        "second lethal hit kills Champ and ends combat"
    );

    // Also test Champ brought to 0 HP *in the middle of its own attack* (simulating thorns/Flame Barrier
    // damage resolving right after `queue_monster_turns` has already advanced `move_index` to Phase 1 Move 1):
    let mut mid_attack = start_encounter(
        "Champ",
        13,
        100,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = mid_attack.current_screen_mut() {
        monsters[0].hp = 1;
        // Phase 1 Move 0 has just been queued and advanced move_index to 1 (Face Slap).
        monsters[0].move_index = 1;
    }
    // Mid-attack Flame Barrier / thorns kills Champ while move_index is already 1:
    run_effects(&mut mid_attack, vec![Effect::DamageFixed(1)], Some(0));
    if let Screen::Combat { monsters, .. } = mid_attack.current_screen() {
        assert_eq!(monsters[0].hp, 40);
        assert_eq!(
            monsters[0].move_index, 3,
            "mid-attack lethal hit must override Phase 1 Move 1 with Phase 2 Move 3 (BGChamp.java:307)"
        );
    } else {
        panic!("expected Combat");
    }
}

/// Collector & Torch Head full cycles, slot order (-285 then -470), and once-per-fight
/// Mega Debuff (`BGTheCollector.java:70-180`, `BGTorchHead.java:39-86`).
#[test]
fn collector_and_torch_head_full_cycle_slots_and_once_mega_debuff() {
    let mut state = start_encounter(
        "Collector",
        17,
        150,
        vec![defend_card(); 10],
        vec![None, None],
        1.0,
    );
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(monsters[0].id, "BGTheCollector");
        assert_eq!(monsters[0].hp, 57);
        assert_eq!(monsters[0].x, Some(60));
    }

    // Turn 1: Move 0 (Summon) fills -285 (idx 1) then -470 (idx 2); neither Torch Head acts turn 1.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 150, "summoned Torch Heads must not act on the turn they appear");
    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 3);
        assert_eq!(monsters[1].id, "BGTorchHead");
        assert_eq!(monsters[1].hp, 9);
        assert_eq!(monsters[1].x, Some(-285));
        assert_eq!(monsters[2].id, "BGTorchHead");
        assert_eq!(monsters[2].hp, 9);
        assert_eq!(monsters[2].x, Some(-470));
        // Order by x: -470 (2), -285 (1), 60 (0).
        assert_eq!(turn_order, &vec![2, 1, 0]);
    }

    // Turn 2: Torch Heads act first (1 + 1 = 2 dmg), Collector Move 1 (3 dmg, +1 Str to all 3).
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 145, "TorchHead(1) + TorchHead(1) + Collector(3) = 5 dmg");
    for idx in 0..3 {
        assert_eq!(monster_power(&state, idx, "Strength"), 1);
    }

    // Turn 3: Torch Heads deal 2 + 2 = 4, Collector Move 2 (5 + 1 = 6) -> 10 dmg.
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 135, "TorchHead(2) + TorchHead(2) + Collector(6) = 10 dmg");

    // Turn 4: Torch Heads deal 2 + 2 = 4, Collector Move 3 (You Are Mine!: 2 Weak, 2 Dazed to draw, 2 BGBurn to discard).
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 131);
    assert_eq!(player_power(&state, "BGWeakened"), 2);
    assert_eq!(count_card_in_pile(&state, "all", "Dazed"), 2);
    assert_eq!(count_card_in_pile(&state, "all", "BGBurn"), 2);

    // Kill only the -285 Torch Head (idx 1) before Turn 5 (Summon again).
    if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
        monsters[1].hp = 0;
        monsters[1].state = MonsterState::Dead;
    }

    // Turn 5: Living -470 Torch Head deals 2; Collector refills ONLY the empty -285 slot!
    state.apply(&Action::EndTurn);
    assert_eq!(state.hp, 129);
    if let Screen::Combat { monsters, turn_order, .. } = state.current_screen() {
        assert_eq!(monsters.len(), 4, "only the empty -285 slot is refilled");
        assert_eq!(monsters[3].id, "BGTorchHead");
        assert_eq!(monsters[3].x, Some(-285));
        assert_eq!(turn_order, &vec![2, 3, 1, 0]);
    }

    // Turns 6 & 7: Fireball Buff (state 5) -> Fireball (state 6) -> wraps to Summon (state 4),
    // SKIPPING You Are Mine! on the second cycle!
    let dazed_before = count_card_in_pile(&state, "all", "Dazed");
    let burns_before = count_card_in_pile(&state, "all", "BGBurn");
    state.apply(&Action::EndTurn); // Turn 6: Fireball Buff
    state.apply(&Action::EndTurn); // Turn 7: Fireball
    if let Screen::Combat { monsters, .. } = state.current_screen() {
        assert_eq!(
            monsters[0].move_index, 4,
            "second cycle must go back to Summon (state 4) instead of repeating Mega Debuff (BGTheCollector.java:149-153)"
        );
    }
    state.apply(&Action::EndTurn); // Turn 8: Summon (no Mega Debuff)
    assert_eq!(count_card_in_pile(&state, "all", "Dazed"), dazed_before);
    assert_eq!(count_card_in_pile(&state, "all", "BGBurn"), burns_before);
}

/// Killing Gremlin Leader, Bronze Automaton, or Collector while minions remain does NOT end combat;
/// combat ends only when every monster is dead (`BGBronzeAutomaton.java:135-151`, `BGTheCollector.java:218-234`).
#[test]
fn killing_boss_or_leader_leaves_minions_fighting_until_all_dead() {
    for encounter_id in ["BoardGame:Gremlin Leader", "Automaton", "Collector"] {
        let mut state = start_encounter(
            encounter_id,
            19,
            100,
            vec![defend_card(); 10],
            vec![None, None],
            1.0,
        );
        // Collector summons on Turn 1; Gremlin Leader and Automaton summon pre-battle.
        if encounter_id == "Collector" {
            state.apply(&Action::EndTurn);
        }
        // Kill storage index 0 (the boss/leader).
        run_effects(&mut state, vec![Effect::DamageFixed(999)], Some(0));
        assert!(
            matches!(state.current_screen(), Screen::Combat { .. }),
            "{encounter_id}: combat must continue while minions are alive"
        );

        // Kill all remaining living minions -> combat ends!
        let remaining_indices: Vec<u8> = match state.current_screen() {
            Screen::Combat { monsters, turn_order, .. } => monster_turn_order(monsters, turn_order)
                .into_iter()
                .filter(|&i| monsters[i].state == MonsterState::Alive)
                .map(|i| i as u8)
                .collect(),
            _ => panic!("expected Combat"),
        };
        assert!(!remaining_indices.is_empty());
        for idx in remaining_indices {
            run_effects(&mut state, vec![Effect::DamageFixed(999)], Some(idx));
        }
        assert!(
            !matches!(state.current_screen(), Screen::Combat { .. }),
            "{encounter_id}: combat must end once every minion is dead"
        );
    }
}

/// A run with `final_act = 2` encounters only Act 2 elites and Act 2 bosses in Act 2,
/// and beating the Act 2 boss wins the run (`BGTheCity.java:248-270`).
#[test]
fn final_act_2_meets_only_act2_elites_and_bosses_and_beating_boss_wins() {
    let act2_elites = encounter_db::encounter_pool(2, EncounterPool::Elite);
    let act2_bosses = encounter_db::encounter_pool(2, EncounterPool::Boss);
    assert_eq!(
        act2_elites,
        vec![
            "BoardGame:Book of Stabbing",
            "BoardGame:Gremlin Leader",
            "BoardGame:Taskmaster"
        ]
    );
    assert_eq!(act2_bosses, vec!["Automaton", "Champ", "Collector"]);

    let mut seen_elites = std::collections::BTreeSet::new();
    let mut seen_bosses = std::collections::BTreeSet::new();

    for seed in 1..=30u64 {
        let mut s = GameState::new_ironclad_game_with_final_act(seed, 2).unwrap();
        // Fast-forward to Act 1 boss chest, then advance into Act 2.
        let boss_idx = s.map.as_ref().unwrap().nodes.len() - 4;
        s.floor = 13;
        s.screen = vec![
            Screen::Map {
                current_node: boss_idx,
                available_nodes: vec![],
            },
            Screen::BossRelic {
                relics: vec![],
                cards: vec![],
            },
        ];
        s.apply(&Action::SkipBossRelic);
        assert_eq!(s.act, 2);

        // Inspect every Elite and Boss node on the generated Act 2 map.
        let map = s.map.as_ref().unwrap();
        let mut act2_boss_enc = None;
        for node in map.nodes.iter() {
            match node.kind {
                MapNodeKind::Elite => {
                    let enc = node.encounter.as_deref().expect("elite node has encounter");
                    assert!(
                        act2_elites.contains(&enc),
                        "seed {seed}: Act 2 elite must be from ACT2_ELITE, got {enc}"
                    );
                    assert!(encounter_db::is_elite(enc));
                    seen_elites.insert(enc.to_string());
                }
                MapNodeKind::Boss => {
                    let enc = node.encounter.as_deref().expect("boss node has encounter");
                    assert!(
                        act2_bosses.contains(&enc),
                        "seed {seed}: Act 2 boss must be from ACT2_BOSS, got {enc}"
                    );
                    assert!(encounter_db::is_boss(enc));
                    seen_bosses.insert(enc.to_string());
                    act2_boss_enc = Some((enc.to_string(), node.seed));
                }
                _ => {}
            }
        }

        // Enter the Act 2 boss fight and defeat it -> must win the run (final_act == 2).
        let (boss_enc, boss_seed) = act2_boss_enc.expect("Act 2 map has boss");
        let a2_boss_idx = s.map.as_ref().unwrap().nodes.len() - 4;
        s.screen = vec![Screen::Map {
            current_node: a2_boss_idx,
            available_nodes: vec![],
        }];
        let mut combat = Screen::new_combat(&boss_enc, boss_seed);
        if let Some(enc) = encounter_db::lookup(&boss_enc) {
            if let Screen::Combat { monsters, .. } = &mut combat {
                for em in enc.monsters {
                    monsters.push(Monster {
                        id: em.id.to_string(),
                        name: em.id.to_string(),
                        hp: em.hp,
                        max_hp: em.hp,
                        block: 0,
                        intent: "UNKNOWN".to_string(),
                        damage: None,
                        hits: 1,
                        powers: vec![],
                        state: MonsterState::Alive,
                        move_index: em.move_index,
                        pattern: em.pattern.unwrap_or_default(),
                        lethal_response_used: false,
                        cannot_lose: false,
                        x: em.x,
                    });
                }
            }
        }
        s.push_screen(combat);
        s.start_combat();
        s.apply(&Action::Skip); // win Act 2 boss fight -> CombatRewards -> BossRelic -> Victory
        assert!(matches!(s.current_screen(), Screen::CombatRewards { .. }));
        s.apply(&Action::Proceed);
        assert!(matches!(s.current_screen(), Screen::BossRelic { .. }));
        s.apply(&Action::SkipBossRelic);
        assert!(
            matches!(s.current_screen(), Screen::GameOver { victory: true }),
            "seed {seed}: beating Act 2 boss ({boss_enc}) with final_act = 2 must win, got {:?}",
            s.current_screen()
        );
    }

    assert_eq!(seen_elites.len(), 3, "all 3 Act 2 elites should appear across 30 seeds");
    assert_eq!(seen_bosses.len(), 3, "all 3 Act 2 bosses should appear across 30 seeds");
}
