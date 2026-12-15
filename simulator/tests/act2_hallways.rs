//! Batch 3 integration tests: Act 2 hallway monsters, encounters, rewards,
//! Flight, Centurion Fury, Confusion, Barricade on monsters, Dazed placement,
//! Healer/Byrd move-order decks, and Act 2 map pool integration.

use std::collections::BTreeSet;

use sts_simulator::card_db::{self, CardType};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::monster_db::{self, MovePattern};
use sts_simulator::power_db;
use sts_simulator::{ActMap, Action, Card, GameState, MapNode, MapNodeKind, Monster, MonsterState, Potion, Relic, Rng, Screen};

fn make_card(id: &str, upgraded: bool) -> Card {
    let info = card_db::lookup(id).unwrap_or_else(|| panic!("unknown card {id}"));
    let card_type = match info.card_type {
        CardType::Attack => "ATTACK",
        CardType::Skill => "SKILL",
        CardType::Power => "POWER",
        CardType::Status => "STATUS",
        CardType::Curse => "CURSE",
    };
    Card {
        id: id.to_string(),
        name: id.to_string(),
        cost: info.effective_cost(upgraded),
        card_type: card_type.to_string(),
        upgraded,
    }
}

fn make_relic(id: &str) -> Relic {
    Relic {
        id: id.to_string(),
        name: id.to_string(),
        counter: -1,
        clickable: false,
        pulsing: false,
    }
}

fn make_potion(id: &str) -> Potion {
    Potion {
        id: id.to_string(),
        name: id.to_string(),
    }
}

/// Start a combat against `encounter_id` with custom HP, gold, deck, relics, potions, and RNG seed.
fn start_encounter(
    encounter_id: &str,
    hp: u16,
    gold: u16,
    deck: Vec<Card>,
    relics: Vec<Relic>,
    potions: Vec<Option<Potion>>,
    seed: u64,
) -> GameState {
    let json = serde_json::json!({
        "hp": hp,
        "max_hp": hp,
        "gold": gold,
        "floor": 15,
        "act": 2,
        "ascension": 0,
        "deck": deck,
        "relics": relics,
        "potions": potions,
        "actions": [],
        "screen": {
            "type": "combat",
            "encounter": encounter_id,
        }
    });
    let mut state = GameState::from_json(&json.to_string()).expect("valid combat json");
    state.move_order_decks.determinize(seed);
    let enc = encounter_db::lookup(encounter_id)
        .unwrap_or_else(|| panic!("encounter not found: {encounter_id}"));
    if let Screen::Combat { monsters, rng, .. } = state.current_screen_mut() {
        *rng = Rng::from_seed(seed);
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
    state.start_combat();
    state
}

/// Start a combat with `BGGamblersBrew` so we can lock the die to any desired face (1..=6),
/// then lock to `roll` and return the state.
fn start_encounter_with_roll(
    encounter_id: &str,
    hp: u16,
    deck: Vec<Card>,
    relics: Vec<Relic>,
    roll: u8,
    seed: u64,
) -> GameState {
    let mut state = start_encounter(
        encounter_id,
        hp,
        10,
        deck,
        relics,
        vec![Some(make_potion("BoardGame:BGGamblersBrew")), None],
        seed,
    );
    state.apply(&Action::LockInDie { roll });
    state
}

fn combat_monsters(state: &GameState) -> &[Monster] {
    match state.active_combat() {
        Some(Screen::Combat { monsters, .. }) => monsters,
        other => panic!("expected Combat, got {other:?}"),
    }
}

fn combat_player_powers(state: &GameState) -> &[sts_simulator::Power] {
    match state.active_combat() {
        Some(Screen::Combat { player_powers, .. }) => player_powers,
        other => panic!("expected Combat, got {other:?}"),
    }
}

fn power_amount(powers: &[sts_simulator::Power], id: &str) -> Option<i32> {
    powers.iter().find(|p| p.id == id).map(|p| p.amount)
}

fn reach_map(state: &mut GameState) {
    for _ in 0..50 {
        if matches!(state.current_screen(), Screen::Map { .. }) {
            return;
        }
        let action = state.available_actions().into_iter().next().expect("no actions");
        state.apply(&action);
    }
    panic!("did not reach Map screen");
}

fn travel_to_encounter(state: &mut GameState, encounter_id: &str, seed: u64) {
    let map = ActMap::new(vec![MapNode {
        x: 3,
        y: 0,
        kind: MapNodeKind::Monster,
        edges: vec![],
        encounter: Some(encounter_id.to_string()),
        seed,
    }]);
    state.map = Some(map.clone());
    state.set_screen(Screen::new_map(&map, 0));
    state.apply(&Action::TravelTo {
        kind: MapNodeKind::Monster,
        choice_index: 0,
        label: "Monster (3,0)".to_string(),
    });
}

/// 1. Centurion & Healer: moves, Protect blocking Healer across turn boundary,
/// Healer's 3 moves (Magic, Heal All, Buff All) + move-order deck, and Centurion's Fury on Healer death.
/// Cites: `BGCenturion.java:49-88, 123-156`, `BGHealer.java:48-102, 140-183`,
/// `BGTheCity.java:70-79`, `BoardGame.java:581-588`.
#[test]
fn centurion_and_healer_moves_block_heal_buff_and_fury_on_healer_death() {
    // Centurion A ("B3"): die 1-3 Protect (gives 3 Block to Healer), die 4-6 Slash (3 dmg).
    // Centurion B ("3B"): die 1-3 Slash (3 dmg), die 4-6 Protect (gives 3 Block to Healer).
    let mut sa = start_encounter_with_roll(
        "BoardGame:Centurion A",
        40,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        1, // Centurion A -> Protect (1); Healer -> bucket 0
        10,
    );
    assert_eq!(combat_monsters(&sa)[0].id, "BGCenturion");
    assert_eq!(combat_monsters(&sa)[0].hp, 15);
    assert_eq!(combat_monsters(&sa)[1].id, "BGHealer");
    assert_eq!(combat_monsters(&sa)[1].hp, 12);
    assert_eq!(combat_monsters(&sa)[0].intent, "BUFF"); // Protect

    // Force Healer to have known pattern [0, 1, 2] (1-2 Magic, 3-4 Heal, 5-6 Buff) and test all 3 moves.
    if let Some(Screen::Combat { monsters, .. }) = sa.active_combat_mut_for_test() {
        monsters[1].pattern = MovePattern::DieRoll3([0, 1, 2]);
        monsters[1].move_index = 0; // Magic: 2 dmg + 1 Weak
    }
    let hp_before = sa.hp;
    sa.apply(&Action::EndTurn);
    // Centurion A used Protect -> Healer gained 3 Block AND kept it past Healer's turn (applyPreTurnLogic before takeTurn).
    // Centurion itself has 0 Block.
    assert_eq!(combat_monsters(&sa)[0].block, 0, "BGCenturion Protect blocks Healer, not itself (BGCenturion.java:80)");
    assert_eq!(combat_monsters(&sa)[1].block, 3, "BGHealer must keep Centurion's 3 Block into next turn");
    // Healer used Magic (BGHealer.java:70-76): 2 dmg + 1 Weak.
    assert_eq!(sa.hp, hp_before - 2);
    assert_eq!(power_amount(combat_player_powers(&sa), "BGWeakened"), Some(1));

    // Test Healer Heal All (move 1) & Buff All (move 2) + Centurion B Slash (die 1-3).
    let mut sb = start_encounter_with_roll(
        "BoardGame:Centurion B",
        40,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        3, // Centurion B ("3B") -> Slash (3 dmg)
        20,
    );
    if let Some(Screen::Combat { monsters, .. }) = sb.active_combat_mut_for_test() {
        monsters[0].hp = 10; // damaged by 5
        monsters[1].hp = 11; // damaged by 1 (cap test: 11 + 3 -> 12)
        monsters[1].pattern = MovePattern::DieRoll3([0, 1, 2]);
        monsters[1].move_index = 1; // Heal All (+3 HP each, BGHealer.java:78-87)
    }
    let hp_before = sb.hp;
    sb.apply(&Action::EndTurn);
    assert_eq!(sb.hp, hp_before - 3, "Centurion B Slash deals 3 dmg on roll 1-3 (BGCenturion.java:70-76, 132-138)");
    assert_eq!(combat_monsters(&sb)[0].hp, 13, "Healer Heal restores 3 HP to Centurion (10 -> 13)");
    assert_eq!(combat_monsters(&sb)[1].hp, 12, "Healer Heal caps at Healer max_hp (11 + 3 -> 12)");

    // Test Healer Buff All (move 2): +1 Strength to both living monsters (BGHealer.java:88-98).
    let mut sc = start_encounter_with_roll(
        "BoardGame:Centurion A",
        40,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        5, // Centurion A ("B3") -> Slash (3 dmg)
        30,
    );
    if let Some(Screen::Combat { monsters, .. }) = sc.active_combat_mut_for_test() {
        monsters[1].pattern = MovePattern::DieRoll3([0, 1, 2]);
        monsters[1].move_index = 2; // Buff All (+1 Strength)
    }
    sc.apply(&Action::EndTurn);
    assert_eq!(power_amount(&combat_monsters(&sc)[0].powers, "Strength"), Some(1));
    assert_eq!(power_amount(&combat_monsters(&sc)[1].powers, "Strength"), Some(1));

    // Test Centurion Fury when Healer dies (`BGHealer.java:172-183` -> `BGCenturion.java:146-156`):
    // Start Centurion A on roll 1 (Protect intent). Kill Healer on Turn 1.
    // Centurion immediately gains +1 Strength and switches to Fury (3 + 1 = 4 dmg) THIS turn AND
    // stays Fury on all future turns regardless of die roll.
    let mut sf = start_encounter_with_roll(
        "BoardGame:Centurion A",
        40,
        vec![make_card("BGBludgeon", true); 5], // 10 dmg each -> kills 12-HP Healer in 2 hits
        vec![],
        1, // Roll 1 -> Centurion A starts intending Protect
        40,
    );
    assert_eq!(combat_monsters(&sf)[0].intent, "BUFF");
    // Give enough energy to play 2 Bludgeons on Healer (slot 1).
    if let Some(Screen::Combat { player_energy, .. }) = sf.active_combat_mut_for_test() {
        *player_energy = 6;
    }
    for _ in 0..2 {
        let play = sf.available_actions().into_iter().find(|a| {
            matches!(a, Action::PlayCard { card, target_index: Some(1), .. } if card.id == "BGBludgeon")
        }).expect("Bludgeon targeting Healer");
        sf.apply(&play);
    }
    assert_eq!(combat_monsters(&sf)[1].state, MonsterState::Dead);
    assert_eq!(
        power_amount(&combat_monsters(&sf)[0].powers, "Strength"),
        Some(1),
        "Healer death grants living Centurion +1 Strength (BGCenturion.java:151)"
    );
    assert_eq!(
        combat_monsters(&sf)[0].pattern,
        MovePattern::Fixed(2),
        "Healer death switches Centurion permanently to Fury (BGCenturion.java:126-128, 149-152)"
    );
    assert_eq!(combat_monsters(&sf)[0].intent, "ATTACK");
    assert_eq!(combat_monsters(&sf)[0].damage, Some(3));

    // Ending this turn deals Fury damage (3 base + 1 Strength = 4) immediately!
    let hp_before = sf.hp;
    sf.apply(&Action::EndTurn);
    assert_eq!(sf.hp, hp_before - 4, "Centurion executes Fury (3+1=4 dmg) on the same turn Healer died");

    // Next turn, regardless of die roll, Centurion STILL intends Fury and deals 4 damage.
    for _ in 0..3 {
        assert_eq!(combat_monsters(&sf)[0].pattern, MovePattern::Fixed(2));
        assert_eq!(combat_monsters(&sf)[0].intent, "ATTACK");
        let hp_pre = sf.hp;
        sf.apply(&Action::EndTurn);
        assert_eq!(sf.hp, hp_pre - 4, "Centurion keeps using Fury (4 dmg) regardless of die roll");
    }

    // Healer move-order deck (`BGTheCity.java:70-79`): 2 distinct orders ("H2S"=[1,0,2], "2SH"=[0,2,1]), 3rd refills.
    let mut run = GameState::new_ironclad_game(101);
    reach_map(&mut run);
    let mut seen = Vec::new();
    for i in 0..2u64 {
        travel_to_encounter(&mut run, "BoardGame:Centurion A", 100 + i);
        let pat = match combat_monsters(&run)[1].pattern {
            MovePattern::DieRoll3(arr) => arr,
            other => panic!("expected DieRoll3 for BGHealer, got {other:?}"),
        };
        seen.push(pat);
        run.apply(&Action::Skip);
        run.apply(&Action::Proceed);
    }
    let set: BTreeSet<[u8; 3]> = seen.iter().copied().collect();
    let expected: BTreeSet<[u8; 3]> = monster_db::HEALER_ORDERS.iter().copied().collect();
    assert_eq!(set, expected, "first 2 BGHealers must deal both distinct orders without replacement");
    assert!(run.move_order_decks.remaining_orders("BGHealer").unwrap().is_empty());
    travel_to_encounter(&mut run, "BoardGame:Centurion B", 102);
    assert_eq!(run.move_order_decks.remaining_orders("BGHealer").unwrap().len(), 1);
}

/// 2. Byrd: Peck (1x2), Swoop (3), Caw (+1 Str), Flight damage cap, and 3 Byrds deck.
/// Cites: `BGByrd.java:60-170`, `BGFlightPower.java:40-50`, `BGTheCity.java:81-91`, `BoardGame.java:618-622`.
#[test]
fn byrd_moves_flight_damage_cap_and_three_byrds_deck() {
    // 3 Byrds: slot 0 has 5 HP & fixed "1S3" ([0, 2, 1]); slots 1 & 2 have 4 HP from BYRD_ORDERS deck.
    let mut s = start_encounter_with_roll(
        "BoardGame:3 Byrds",
        40,
        vec![
            make_card("BGBludgeon", true),    // 10 dmg attack -> capped to 1 by Flight
            make_card("BGBash", false),       // 2 dmg + 1 Vuln -> capped to 1 by Flight
            make_card("BGStrike_R", false),   // 1 dmg (0 when Weak -> stays 0)
            make_card("BGCombust", false),    // 1 fixed damage at EOT -> bypasses Flight (Wait: Combust+ is 2!)
            make_card("BGCombust", true),     // 2 fixed damage at EOT -> bypasses Flight!
        ],
        vec![],
        1, // Roll 1 -> slot 0 ("1S3") uses Peck (1x2)
        50,
    );
    assert_eq!(combat_monsters(&s).len(), 3);
    assert_eq!(combat_monsters(&s)[0].hp, 5);
    assert_eq!(combat_monsters(&s)[0].pattern, MovePattern::DieRoll3([0, 2, 1]));
    assert_eq!(combat_monsters(&s)[1].hp, 4);
    assert_eq!(combat_monsters(&s)[2].hp, 4);
    assert_ne!(combat_monsters(&s)[1].pattern, combat_monsters(&s)[2].pattern, "slots 1 & 2 deal without replacement");
    for m in combat_monsters(&s) {
        assert_eq!(power_amount(&m.powers, "BGFlight"), Some(1), "BGByrd starts with BGFlight (BGByrd.java:83-85)");
    }

    // Verify Flight caps attack damage > 1 to 1 (after Strength, Weak, Vulnerable and before Block),
    // never wears off, and does not affect non-attack damage (BGFlightPower.java:40-50).
    if let Some(Screen::Combat { player_energy, player_powers, monsters, .. }) = s.active_combat_mut_for_test() {
        *player_energy = 6;
        player_powers.push(sts_simulator::Power { id: "Strength".into(), amount: 3 });
        // Give Byrd 1 block = 1 to verify Flight caps before Block.
        monsters[1].block = 1;
    }
    // 1) Bludgeon+ (10 + 3 Str = 13 dmg) on Byrd 0 -> capped to 1 (5 -> 4 HP), Flight stays!
    let bludgeon = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index: Some(0), .. } if card.id == "BGBludgeon")
    }).unwrap();
    s.apply(&bludgeon);
    assert_eq!(combat_monsters(&s)[0].hp, 4, "Bludgeon+ with +3 Str capped to 1 by BGFlight");
    assert_eq!(power_amount(&combat_monsters(&s)[0].powers, "BGFlight"), Some(1), "BGFlight never wears off");

    // 2) Bash (2 + 3 Str = 5) on Byrd 1 (1 Block) -> capped to 1 BEFORE Block -> 1 Block absorbs it, 0 HP lost!
    let bash = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index: Some(1), .. } if card.id == "BGBash")
    }).unwrap();
    s.apply(&bash);
    assert_eq!(combat_monsters(&s)[1].block, 0);
    assert_eq!(combat_monsters(&s)[1].hp, 4, "Flight caps to 1 before Block, so 1 Block absorbs the hit");
    assert_eq!(power_amount(&combat_monsters(&s)[1].powers, "BGVulnerable"), Some(1));

    // 3) Strike on Vulnerable Byrd 1 with +3 Str ((1+3)*2 = 8) -> still capped to 1 (4 -> 3 HP)!
    let strike_vuln = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index: Some(1), .. } if card.id == "BGStrike_R")
    }).unwrap();
    s.apply(&strike_vuln);
    assert_eq!(combat_monsters(&s)[1].hp, 3, "Flight caps after Vulnerable *2 (8 -> 1)");

    // 4) Non-attack damage (Combust+ deals 2 fixed AoE damage at EOT) bypasses Flight!
    if let Some(Screen::Combat { player_energy, .. }) = s.active_combat_mut_for_test() {
        *player_energy = 2;
    }
    let combust_plus = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, .. } if card.id == "BGCombust" && card.upgraded)
    }).unwrap();
    s.apply(&combust_plus);
    // Kill Byrds 1 & 2 first or just check Byrd 0 HP drop after EOT (Byrd 0 at 4 HP -> 2 HP!).
    // Set Byrds 1 & 2 to non-attacking Caw so we can also check Byrd 0's Peck (1+1 = 2 dmg).
    if let Some(Screen::Combat { monsters, .. }) = s.active_combat_mut_for_test() {
        monsters[1].move_index = 2; // Caw
        monsters[2].move_index = 2; // Caw
    }
    let hp_before = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(combat_monsters(&s)[0].hp, 2, "Combust+ (2 THORNS/fixed dmg) bypasses Flight (4 -> 2 HP)");
    assert_eq!(s.hp, hp_before - 2, "Byrd 0 Peck deals 1+1 = 2 dmg (BGByrd.java:90-97)");

    // 5) Weak 1-damage Strike with 0 Str deals 0 damage (does not become 1 under Flight).
    let mut sw = start_encounter_with_roll(
        "BoardGame:3 Byrds",
        40,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        3, // Roll 3 -> Byrd 0 ("1S3") uses Caw (+1 Str)
        51,
    );
    if let Some(Screen::Combat { player_powers, .. }) = sw.active_combat_mut_for_test() {
        player_powers.push(sts_simulator::Power { id: "BGWeakened".into(), amount: 1 });
    }
    let strike_weak = sw.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index: Some(0), .. } if card.id == "BGStrike_R")
    }).unwrap();
    sw.apply(&strike_weak);
    assert_eq!(combat_monsters(&sw)[0].hp, 5, "0-damage Weak Strike stays 0 under Flight");

    // Verify Byrd 0 Caw (+1 Str on roll 3-4) and Swoop (3 dmg on roll 5-6).
    let mut s_moves = start_encounter_with_roll(
        "BoardGame:3 Byrds",
        40,
        vec![make_card("BGDefend_R", false); 5],
        vec![],
        3, // Roll 3 -> Byrd 0 ("1S3") Caw
        52,
    );
    if let Some(Screen::Combat { monsters, .. }) = s_moves.active_combat_mut_for_test() {
        monsters[1].state = MonsterState::Dead;
        monsters[2].state = MonsterState::Dead;
    }
    let hp_pre = s_moves.hp;
    s_moves.apply(&Action::EndTurn);
    assert_eq!(s_moves.hp, hp_pre);
    assert_eq!(power_amount(&combat_monsters(&s_moves)[0].powers, "Strength"), Some(1), "Byrd Caw gives +1 Str (BGByrd.java:103-107)");

    // Roll 5 -> Swoop (3 base + 1 Str = 4 dmg, BGByrd.java:98-102).
    let mut s_swoop = start_encounter_with_roll(
        "BoardGame:3 Byrds",
        40,
        vec![make_card("BGDefend_R", false); 5],
        vec![],
        5, // Roll 5 -> Byrd 0 ("1S3") Swoop
        53,
    );
    if let Some(Screen::Combat { monsters, .. }) = s_swoop.active_combat_mut_for_test() {
        monsters[1].state = MonsterState::Dead;
        monsters[2].state = MonsterState::Dead;
    }
    let hp_pre = s_swoop.hp;
    s_swoop.apply(&Action::EndTurn);
    assert_eq!(s_swoop.hp, hp_pre - 3, "Byrd Swoop deals 3 dmg (BGByrd.java:98-102)");

    // Byrd move-order deck (`BGTheCity.java:81-91`): 3 distinct orders without repeat, 4th refills.
    let mut run = GameState::new_ironclad_game(202);
    reach_map(&mut run);
    let mut dealt = Vec::new();
    // Fight 1: Chosen and Byrd (deals 1 Byrd).
    travel_to_encounter(&mut run, "BoardGame:Chosen and Byrd", 200);
    if let MovePattern::DieRoll3(arr) = combat_monsters(&run)[1].pattern {
        dealt.push(arr);
    } else {
        panic!("expected DieRoll3 for BGByrd");
    }
    run.apply(&Action::Skip);
    run.apply(&Action::Proceed);
    // Fight 2: 3 Byrds (deals 2 Byrds in slots 1 and 2; slot 0 is fixed "1S3").
    travel_to_encounter(&mut run, "BoardGame:3 Byrds", 201);
    for slot in [1usize, 2] {
        if let MovePattern::DieRoll3(arr) = combat_monsters(&run)[slot].pattern {
            dealt.push(arr);
        } else {
            panic!("expected DieRoll3 for BGByrd slot {slot}");
        }
    }
    let dealt_set: BTreeSet<[u8; 3]> = dealt.iter().copied().collect();
    let expected_set: BTreeSet<[u8; 3]> = monster_db::BYRD_ORDERS.iter().copied().collect();
    assert_eq!(dealt_set, expected_set, "first 3 deck Byrds must deal all 3 distinct BYRD_ORDERS");
    assert!(run.move_order_decks.remaining_orders("BGByrd").unwrap().is_empty());
    run.apply(&Action::Skip);
    run.apply(&Action::Proceed);
    // 4th deck Byrd refills deck (leaving 2 remaining).
    travel_to_encounter(&mut run, "BoardGame:Chosen and Byrd", 202);
    assert_eq!(run.move_order_decks.remaining_orders("BGByrd").unwrap().len(), 2);
}

/// 3. Chosen: A (1 dmg + 1 Dazed) -> B (3 dmg + 2 Dazed) -> C (5 dmg + 1 Str) -> B -> C...,
/// with Dazed placed on TOP of draw pile (matching `BGSentry.java:97` / `BGChosen.java:94, 102`).
/// Cites: `BGChosen.java:61-135`, `BoardGame.java:597-604`.
#[test]
fn chosen_full_move_cycle_and_dazed_on_top_of_draw_pile() {
    // Verify encounter HP in both Chosen encounters.
    let s_byrd = start_encounter(
        "BoardGame:Chosen and Byrd",
        40,
        0,
        vec![make_card("BGDefend_R", false); 10],
        vec![],
        vec![None, None],
        60,
    );
    assert_eq!(combat_monsters(&s_byrd)[0].id, "BGChosen");
    assert_eq!(combat_monsters(&s_byrd)[0].hp, 16, "Chosen in Chosen and Byrd has 16 HP (BoardGame.java:602)");
    assert_eq!(combat_monsters(&s_byrd)[1].id, "BGByrd");
    assert_eq!(combat_monsters(&s_byrd)[1].hp, 4);

    // Full cycle in Chosen and Cultist (Chosen 14 HP, Cultist 9 HP). Kill Cultist first to isolate Chosen.
    let mut s = start_encounter(
        "BoardGame:Chosen and Cultist",
        60,
        0,
        vec![make_card("BGDefend_R", false); 10],
        vec![],
        vec![None, None],
        61,
    );
    assert_eq!(combat_monsters(&s)[0].id, "BGChosen");
    assert_eq!(combat_monsters(&s)[0].hp, 14, "Chosen in Chosen and Cultist has 14 HP (BoardGame.java:598)");
    assert_eq!(combat_monsters(&s)[1].id, "BGCultist");
    assert_eq!(combat_monsters(&s)[1].hp, 9);
    if let Some(Screen::Combat { monsters, .. }) = s.active_combat_mut_for_test() {
        monsters[1].state = MonsterState::Dead;
    }

    // Turn 1 (Move A, BGChosen.java:87-96): 1 dmg + 1 Dazed on TOP of draw pile -> drawn on Turn 2!
    let hp_t1 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t1 - 1, "Chosen Move A deals 1 dmg");
    let dazed_in_hand_t2 = match s.active_combat() {
        Some(Screen::Combat { hand, .. }) => hand.iter().filter(|hc| hc.card.id == "Dazed").count(),
        _ => unreachable!(),
    };
    assert_eq!(dazed_in_hand_t2, 1, "Chosen Move A puts 1 Dazed on top of draw pile so it is drawn next turn");

    // Turn 2 (Move B, BGChosen.java:98-105): 3 dmg + 2 Dazed on TOP of draw pile -> drawn on Turn 3!
    let hp_t2 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t2 - 3, "Chosen Move B deals 3 dmg");
    let dazed_in_hand_t3 = match s.active_combat() {
        Some(Screen::Combat { hand, .. }) => hand.iter().filter(|hc| hc.card.id == "Dazed").count(),
        _ => unreachable!(),
    };
    assert_eq!(dazed_in_hand_t3, 2, "Chosen Move B puts 2 Dazed on top of draw pile");

    // Turn 3 (Move C, BGChosen.java:107-113): 5 dmg + 1 Strength.
    let hp_t3 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t3 - 5, "Chosen Move C deals 5 dmg");
    assert_eq!(power_amount(&combat_monsters(&s)[0].powers, "Strength"), Some(1), "Chosen Move C gains 1 Strength");

    // Turn 4 (repeats Move B): 3 + 1 Str = 4 dmg + 2 Dazed.
    let hp_t4 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t4 - 4, "Chosen repeats Move B (3+1=4 dmg)");
    let dazed_in_hand_t5 = match s.active_combat() {
        Some(Screen::Combat { hand, .. }) => hand.iter().filter(|hc| hc.card.id == "Dazed").count(),
        _ => unreachable!(),
    };
    assert_eq!(dazed_in_hand_t5, 2, "Chosen repeat Move B puts 2 Dazed on top of draw pile");

    // Turn 5 (repeats Move C): 5 + 1 Str = 6 dmg + 1 Strength (now 2).
    let hp_t5 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t5 - 6, "Chosen repeats Move C (5+1=6 dmg)");
    assert_eq!(power_amount(&combat_monsters(&s)[0].powers, "Strength"), Some(2));
}

/// 4. Looter (Hard) & Mugger: 10 HP each, runtime ID "BGMugger", full 3-turn and 4-turn sequences + escape.
/// Cites: `BGMugger.java:49-180`, `BGLooter.java:51-149`, `BoardGame.java:589-596`.
#[test]
fn looter_hard_and_mugger_full_sequence_and_escape() {
    for enc_id in ["BoardGame:Looter (Hard)", "BoardGame:Another Looter (Hard)"] {
        let mut s = start_encounter(
            enc_id,
            40,
            5, // start with 5 gold
            vec![make_card("BGDefend_R", false); 5],
            vec![],
            vec![None, None],
            70,
        );
        assert_eq!(combat_monsters(&s)[0].id, "BGLooter");
        assert_eq!(combat_monsters(&s)[0].hp, 10, "Hardmode Looter has 10 HP (BGLooter.java:65-67)");
        assert_eq!(combat_monsters(&s)[1].id, "BGMugger", "Mugger runtime ID is BGMugger (BGMugger.java:50)");
        assert_eq!(combat_monsters(&s)[1].hp, 10, "BGMugger has 10 HP (BGMugger.java:56)");

        // Turn 1: Looter 2 dmg (0 blk), Mugger 2 dmg + 1 blk (BGMugger.java:80-95).
        let hp_t1 = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_t1 - 4);
        assert_eq!(combat_monsters(&s)[0].block, 0);
        assert_eq!(combat_monsters(&s)[1].block, 1);
        assert_eq!(s.gold, 5);

        // Turn 2: Looter 3 dmg + 1 blk, Mugger 2 dmg (0 blk) (BGMugger.java:96-107).
        let hp_t2 = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_t2 - 5);
        assert_eq!(combat_monsters(&s)[0].block, 1);
        assert_eq!(combat_monsters(&s)[1].block, 0);

        // Turn 3: Looter steals 2 gold and escapes (5 -> 3); Mugger 4 dmg + 2 blk (BGMugger.java:108-119).
        let hp_t3 = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_t3 - 4);
        assert_eq!(s.gold, 3, "Looter steals 2 gold on turn 3 (BGLooter.java:127-139)");
        assert_eq!(combat_monsters(&s)[0].state, MonsterState::Dead, "Looter escapes on turn 3");
        assert_eq!(combat_monsters(&s)[1].state, MonsterState::Alive);
        assert_eq!(combat_monsters(&s)[1].block, 2);

        // Turn 4: Mugger steals 2 gold (3 -> 1) and escapes (BGMugger.java:120-141), ending combat!
        let hp_t4 = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_t4, "Mugger escape deals 0 dmg");
        assert_eq!(s.gold, 1, "Mugger steals 2 gold on turn 4 (3 -> 1)");
        assert!(matches!(s.current_screen(), Screen::GameOver { victory: true }));
    }

    // Gold clamping when player has < 2 gold (`BGMugger.java:126-130`).
    let mut s_poor = start_encounter(
        "BoardGame:Looter (Hard)",
        40,
        1,
        vec![make_card("BGDefend_R", false); 5],
        vec![],
        vec![None, None],
        71,
    );
    if let Some(Screen::Combat { monsters, .. }) = s_poor.active_combat_mut_for_test() {
        monsters[0].state = MonsterState::Dead;
    }
    for _ in 0..4 {
        s_poor.apply(&Action::EndTurn);
    }
    assert_eq!(s_poor.gold, 0, "Mugger gold steal saturates at 0 (BGMugger.java:129)");
}

/// 5. Shelled Parasite: 18 HP at A0, A -> B -> C -> B -> C cycle with Block and Vulnerable.
/// Cites: `BGShelledParasite.java:56-166`, `BoardGame.java:605-607`.
#[test]
fn shelled_parasite_full_move_cycle_and_vulnerable() {
    let mut s = start_encounter(
        "BoardGame:Shelled Parasite",
        50,
        0,
        vec![make_card("BGDefend_R", false); 5],
        vec![],
        vec![None, None],
        80,
    );
    assert_eq!(combat_monsters(&s)[0].id, "BGShelled Parasite");
    assert_eq!(combat_monsters(&s)[0].hp, 18, "Shelled Parasite has 18 HP below A7 (BGShelledParasite.java:70-71)");

    // Turn 1 (Move A, case 1): 4 dmg + 2 block.
    let hp_t1 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t1 - 4);
    assert_eq!(combat_monsters(&s)[0].block, 2);

    // Turn 2 (Move B, case 2): 3 dmg + 1 Vulnerable + 2 block.
    let hp_t2 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t2 - 3);
    assert_eq!(combat_monsters(&s)[0].block, 2, "previous block decayed, then +2 block gained");
    assert_eq!(power_amount(combat_player_powers(&s), "BGVulnerable"), Some(1));

    // Turn 3 (Move C, case 3): 2 dmg * 2 (Vulnerable) = 4 dmg (ticks Vuln down to 0) + 2 block.
    let hp_t3 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t3 - 4, "Move C (2 base) doubled by Vulnerable to 4 dmg");
    assert_eq!(power_amount(combat_player_powers(&s), "BGVulnerable"), None, "Vulnerable ticked down");
    assert_eq!(combat_monsters(&s)[0].block, 2);

    // Turn 4 (repeats Move B): 3 dmg + 1 Vulnerable + 2 block.
    let hp_t4 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t4 - 3);
    assert_eq!(power_amount(combat_player_powers(&s), "BGVulnerable"), Some(1));
    assert_eq!(combat_monsters(&s)[0].block, 2);

    // Turn 5 (repeats Move C): 4 dmg (doubled by Vulnerable) + 2 block.
    let hp_t5 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t5 - 4);
    assert_eq!(combat_monsters(&s)[0].block, 2);
}

/// 6. Spheric Guardian: 5 HP, starts with Barricade + 10 Block, alternates (2 dmg + 5 Block) and (5 dmg),
/// retaining Block across turns.
/// Cites: `BGSphericGuardian.java:43-120`, `BoardGame.java:623-625`.
#[test]
fn spheric_guardian_barricade_and_alternating_moves() {
    let mut s = start_encounter(
        "BoardGame:SphericGuardian",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        vec![None, None],
        90,
    );
    assert_eq!(combat_monsters(&s)[0].id, "BGSphericGuardian");
    assert_eq!(combat_monsters(&s)[0].hp, 5, "Spheric Guardian has 5 HP (BGSphericGuardian.java:46)");
    assert_eq!(power_amount(&combat_monsters(&s)[0].powers, "Barricade"), Some(1), "starts with Barricade (BGSphericGuardian.java:65)");
    assert_eq!(combat_monsters(&s)[0].block, 10, "starts with 10 Block (BGSphericGuardian.java:67)");

    // Deal 1 damage with Strike -> Block drops 10 -> 9, HP stays 5.
    let strike = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, target_index: Some(0), .. } if card.id == "BGStrike_R")
    }).unwrap();
    s.apply(&strike);
    assert_eq!(combat_monsters(&s)[0].block, 9);
    assert_eq!(combat_monsters(&s)[0].hp, 5);

    // Turn 1 (case 1): 2 dmg + 5 Block -> Barricade retains 9 Block, +5 = 14 Block!
    let hp_t1 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t1 - 2, "Spheric Guardian Turn 1 deals 2 dmg (BGSphericGuardian.java:75-76)");
    assert_eq!(combat_monsters(&s)[0].block, 14, "Barricade preserves 9 Block and Move 0 adds 5 -> 14");

    // Turn 2 (case 2): 5 dmg, Block stays 14!
    let hp_t2 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t2 - 5, "Spheric Guardian Turn 2 deals 5 dmg (BGSphericGuardian.java:83-84)");
    assert_eq!(combat_monsters(&s)[0].block, 14, "Barricade preserves 14 Block across Turn 2");

    // Turn 3 (repeats case 1): 2 dmg + 5 Block -> 19 Block!
    let hp_t3 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t3 - 2);
    assert_eq!(combat_monsters(&s)[0].block, 19);

    // Turn 4 (repeats case 2): 5 dmg, Block stays 19!
    let hp_t4 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t4 - 5);
    assert_eq!(combat_monsters(&s)[0].block, 19);
}

/// 7. Snake Plant: 17 HP, die 1-4 deals 3 dmg then 2 dmg (2 hits, triggers Flame Barrier twice),
/// die 5-6 applies 2 Weak.
/// Cites: `BGSnakePlant.java:61-160`, `BGFlameBarrierAction.java:44-48`, `BoardGame.java:630-632`.
#[test]
fn snake_plant_mixed_attack_and_enfeebling_spores() {
    // Test rolls 1..=4: 3 dmg then 2 dmg (2 hits).
    for roll in 1..=4u8 {
        let mut s = start_encounter_with_roll(
            "BoardGame:SnakePlant",
            40,
            vec![make_card("BGFlame Barrier", false); 5],
            vec![],
            roll,
            100 + roll as u64,
        );
        assert_eq!(combat_monsters(&s)[0].id, "BGSnakePlant");
        assert_eq!(combat_monsters(&s)[0].hp, 17, "Snake Plant has 17 HP (BGSnakePlant.java:73)");
        assert_eq!(combat_monsters(&s)[0].intent, "ATTACK");
        assert_eq!(combat_monsters(&s)[0].damage, Some(3));
        assert_eq!(combat_monsters(&s)[0].hits, 2, "Mixed attack 3+2 has 2 hits");

        // Playing Flame Barrier (3 Block, 1 thorns per hit) hits Snake Plant TWICE (BGFlameBarrierAction.java:44-48).
        let fb = s.available_actions().into_iter().find(|a| {
            matches!(a, Action::PlayCard { card, .. } if card.id == "BGFlame Barrier")
        }).unwrap();
        s.apply(&fb);
        assert_eq!(combat_monsters(&s)[0].hp, 15, "Flame Barrier deals 1x2 = 2 damage to mixed-attacking Snake Plant");

        // Give Snake Plant +1 Strength to confirm BOTH hits scale independently: (3+1)=4 then (2+1)=3 = 7 total;
        // minus 3 Block from Flame Barrier = 4 HP lost!
        if let Some(Screen::Combat { monsters, .. }) = s.active_combat_mut_for_test() {
            monsters[0].powers.push(sts_simulator::Power { id: "Strength".into(), amount: 1 });
        }
        let hp_pre = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_pre - 4, "roll {roll}: (3+1)+(2+1)=7 dmg minus 3 block = 4 HP lost");
    }

    // Test rolls 5..=6: 2 Weak, 0 damage (BGSnakePlant.java:121-123).
    for roll in 5..=6u8 {
        let mut s = start_encounter_with_roll(
            "BoardGame:SnakePlant",
            40,
            vec![make_card("BGDefend_R", false); 5],
            vec![],
            roll,
            110 + roll as u64,
        );
        assert_eq!(combat_monsters(&s)[0].intent, "BUFF");
        let hp_pre = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_pre, "roll {roll}: Enfeebling Spores deals 0 dmg");
        assert_eq!(power_amount(combat_player_powers(&s), "BGWeakened"), Some(2));
    }
}

/// 8. Snecko & BGConfusionPower: 23 HP, die 1-2/3-4/5-6 damage & Confusion (2/1/3),
/// cost override, X-cost override, PlayerOnPlayAny reset to -1, re-firing on Abacus/Toolbox/
/// Gambler's Brew/Gambling Chip, lockout after card play, and network power list visibility.
/// Cites: `BGSnecko.java:60-186`, `BGConfusionPower.java:43-206`,
/// `BGGamblingChip.java:34-51`, `BGTheAbacus.java:30-54`, `BGToolbox.java:30-50`,
/// `PotionButton.java:25-54`, `BGTheDieRelic.java:81-94`, `BoardGame.java:633-635`.
#[test]
fn snecko_moves_and_confusion_lifecycle_and_die_changes() {
    // 1. Both new powers are in the network's power list.
    let power_ids = power_db::all_power_ids();
    assert!(power_ids.contains(&"BGConfusion"), "BGConfusion must be in all_power_ids()");
    assert!(power_ids.contains(&"BGFlight"), "BGFlight must be in all_power_ids()");

    // 2. Verify all 3 die buckets:
    //    die 1-2 -> 3 dmg, Confusion = 2
    //    die 3-4 -> 5 dmg, Confusion = 1
    //    die 5-6 -> 2 dmg, Confusion = 3
    for (roll, expected_dmg, expected_conf) in [
        (1u8, 3u16, 2i32),
        (2, 3, 2),
        (3, 5, 1),
        (4, 5, 1),
        (5, 2, 3),
        (6, 2, 3),
    ] {
        let mut s = start_encounter_with_roll(
            "BoardGame:Snecko",
            40,
            vec![make_card("BGStrike_R", false); 5],
            vec![],
            roll,
            120 + roll as u64,
        );
        assert_eq!(combat_monsters(&s)[0].id, "BGSnecko");
        assert_eq!(combat_monsters(&s)[0].hp, 23, "Snecko has 23 HP (BGSnecko.java:71)");
        assert_eq!(
            power_amount(combat_player_powers(&s), "BGConfusion"),
            Some(expected_conf),
            "roll {roll} must set BGConfusion to {expected_conf} (BGSnecko.java:160-179)"
        );
        let hp_pre = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_pre - expected_dmg, "roll {roll} Snecko must deal {expected_dmg} dmg");
    }

    // 3. Cost override + reset to -1 on first card play + normal cost for 2nd card + die locked after play.
    let mut s = start_encounter_with_roll(
        "BoardGame:Snecko",
        40,
        vec![make_card("BGStrike_R", false); 5], // printed cost 1
        vec![make_relic("BGTheAbacus")],
        1, // Roll 1 -> Confusion = 2
        130,
    );
    assert_eq!(power_amount(combat_player_powers(&s), "BGConfusion"), Some(2));
    // Play 1st Strike: spends 2 energy (3 -> 1) and resets Confusion to -1!
    let strike1 = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R")
    }).unwrap();
    s.apply(&strike1);
    match s.active_combat() {
        Some(Screen::Combat { player_energy, .. }) => {
            assert_eq!(*player_energy, 1, "Strike under Confusion(2) costs 2 energy (3 -> 1)");
        }
        _ => unreachable!(),
    }
    assert_eq!(
        power_amount(combat_player_powers(&s), "BGConfusion"),
        Some(-1),
        "Playing first card resets BGConfusion to -1 (BGConfusionPower.java:65-69)"
    );
    // 2nd Strike costs its normal 1 energy (1 -> 0).
    let strike2 = s.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R")
    }).unwrap();
    s.apply(&strike2);
    match s.active_combat() {
        Some(Screen::Combat { player_energy, .. }) => {
            assert_eq!(*player_energy, 0, "2nd Strike after Confusion reset costs normal 1 energy");
        }
        _ => unreachable!(),
    }
    // Confusion remains -1 (distinct from 0 and from absent) and is NOT cleared!
    assert_eq!(power_amount(combat_player_powers(&s), "BGConfusion"), Some(-1));

    // 4. X-cost card (`BGWhirlwind`) under Confusion(2) executes with fixed X = 2 without XCostSelect.
    let mut sx = start_encounter_with_roll(
        "BoardGame:Snecko",
        40,
        vec![make_card("BGWhirlwind", false); 5],
        vec![],
        1, // Confusion = 2
        131,
    );
    let ww = sx.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, .. } if card.id == "BGWhirlwind")
    }).unwrap();
    sx.apply(&ww);
    assert!(matches!(sx.current_screen(), Screen::Combat { .. }), "Whirlwind under Confusion skips XCostSelect");
    assert_eq!(combat_monsters(&sx)[0].hp, 21, "Whirlwind under Confusion(2) deals 2 hits of 1 = 2 dmg (23 -> 21)");
    assert_eq!(power_amount(combat_player_powers(&sx), "BGConfusion"), Some(-1));

    // 5. Die modifiers re-fire `dieMove` and update BGConfusion when changing the die before any card is played:
    //    - BGTheAbacus (+1)
    //    - BGToolbox (-1)
    //    - BGGamblersBrew (any face)
    //    - BGGambling Chip (reroll)
    //    And once a card is played while unlocked, the die force-locks and die modifiers disappear.
    let expected_conf_for = |r: u8| match r {
        1 | 2 => 2,
        3 | 4 => 1,
        5 | 6 => 3,
        _ => unreachable!(),
    };

    // Abacus (+1) & Toolbox (-1) test: find a seed where initial roll is 2 (Conf=2),
    // so Abacus -> 3 (Conf=1) and Toolbox -> 1 (Conf=2) or seed with initial roll 4 (Conf=1) -> Abacus 5 (Conf=3), Toolbox 3 (Conf=1).
    let seed_roll_2 = (0..100u64).find(|&seed| {
        let st = start_encounter(
            "BoardGame:Snecko",
            40,
            0,
            vec![make_card("BGStrike_R", false); 5],
            vec![make_relic("BGTheAbacus")],
            vec![None, None],
            seed,
        );
        matches!(st.active_combat(), Some(Screen::Combat { die_roll: Some(2), .. }))
    }).expect("seed with initial roll 2");

    // 5a. Abacus shifts 2 -> 3: Confusion changes 2 -> 1!
    let mut s_abacus = start_encounter(
        "BoardGame:Snecko",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![make_relic("BGTheAbacus")],
        vec![None, None],
        seed_roll_2,
    );
    assert_eq!(power_amount(combat_player_powers(&s_abacus), "BGConfusion"), Some(2));
    s_abacus.apply(&Action::LockInDie { roll: 3 });
    assert_eq!(power_amount(combat_player_powers(&s_abacus), "BGConfusion"), Some(1), "Abacus 2->3 re-fires dieMove -> Confusion 1");
    assert_eq!(combat_monsters(&s_abacus)[0].damage, Some(5));

    // 5b. Toolbox shifts 3 -> 2: find a seed with initial roll 3 (Conf=1), Toolbox -> 2 (Conf=2)!
    let seed_roll_3 = (0..100u64).find(|&seed| {
        let st = start_encounter(
            "BoardGame:Snecko",
            40,
            0,
            vec![make_card("BGStrike_R", false); 5],
            vec![make_relic("BGToolbox")],
            vec![None, None],
            seed,
        );
        matches!(st.active_combat(), Some(Screen::Combat { die_roll: Some(3), .. }))
    }).expect("seed with initial roll 3");
    let mut s_toolbox = start_encounter(
        "BoardGame:Snecko",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![make_relic("BGToolbox")],
        vec![None, None],
        seed_roll_3,
    );
    assert_eq!(power_amount(combat_player_powers(&s_toolbox), "BGConfusion"), Some(1));
    s_toolbox.apply(&Action::LockInDie { roll: 2 });
    assert_eq!(power_amount(combat_player_powers(&s_toolbox), "BGConfusion"), Some(2), "Toolbox 3->2 re-fires dieMove -> Confusion 2");

    // 5c. Gambler's Brew shifts 2 -> 6: Confusion changes 2 -> 3!
    let mut s_brew = start_encounter(
        "BoardGame:Snecko",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        vec![Some(make_potion("BoardGame:BGGamblersBrew")), None],
        seed_roll_2,
    );
    assert_eq!(power_amount(combat_player_powers(&s_brew), "BGConfusion"), Some(2));
    s_brew.apply(&Action::LockInDie { roll: 6 });
    assert_eq!(power_amount(combat_player_powers(&s_brew), "BGConfusion"), Some(3), "Gambler's Brew 2->6 re-fires dieMove -> Confusion 3");

    // 5d. Gambling Chip reroll updates Confusion to match the newly rolled face!
    let mut s_chip = start_encounter(
        "BoardGame:Snecko",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![make_relic("BGGambling Chip")],
        vec![None, None],
        seed_roll_2,
    );
    let chip_action = s_chip.available_actions().into_iter().find(|a| {
        matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGGambling Chip")
    }).expect("Gambling Chip usable before card play");
    s_chip.apply(&chip_action);
    let new_roll = match s_chip.active_combat() {
        Some(Screen::Combat { die_roll: Some(r), .. }) => *r,
        _ => panic!("expected die roll after Gambling Chip"),
    };
    assert_eq!(
        power_amount(combat_player_powers(&s_chip), "BGConfusion"),
        Some(expected_conf_for(new_roll)),
        "Gambling Chip reroll to {new_roll} updates BGConfusion via dieMove"
    );

    // 5e. Playing a card while die is unlocked force-locks the die (`BGTheDieRelic.onAboutToUseCard`)
    //     so die modifiers (Abacus/Toolbox/Gambler's Brew/Gambling Chip) can no longer be used after card play.
    let mut s_locked = start_encounter(
        "BoardGame:Snecko",
        40,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![make_relic("BGGambling Chip"), make_relic("BGTheAbacus")],
        vec![Some(make_potion("BoardGame:BGGamblersBrew")), None],
        seed_roll_2,
    );
    let play = s_locked.available_actions().into_iter().find(|a| {
        matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R")
    }).unwrap();
    s_locked.apply(&play);
    assert_eq!(power_amount(combat_player_powers(&s_locked), "BGConfusion"), Some(-1));
    assert!(
        !s_locked.available_actions().iter().any(|a| matches!(a, Action::LockInDie { .. })),
        "LockInDie must not be available after a card has been played (BGTheDieRelic.java:81-94)"
    );
    assert!(
        !s_locked.available_actions().iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGGambling Chip")),
        "Gambling Chip must not be usable after a card has been played (BGGamblingChip.java:35)"
    );

    // 6. On next turn, Snecko's RollDie sets BGConfusion again to match the new turn's die roll.
    s_locked.apply(&Action::EndTurn);
    let turn2_roll = match s_locked.active_combat() {
        Some(Screen::Combat { die_roll: Some(r), .. }) => *r,
        _ => panic!("expected turn 2 roll"),
    };
    assert_eq!(
        power_amount(combat_player_powers(&s_locked), "BGConfusion"),
        Some(expected_conf_for(turn2_roll)),
        "Turn 2 RollDie re-applies BGConfusion for roll {turn2_roll}"
    );
}

/// 9. 3 Cultists encounter and rewards for all 12 Act 2 hallway encounters.
/// Cites: `BGCultist.java:54-191`, `BoardGame.java:613-617`, `MonsterGroupRewardsList.java:58-69`.
#[test]
fn three_cultists_and_all_act2_hallway_rewards() {
    let mut s = start_encounter(
        "BoardGame:3 Cultists",
        40,
        0,
        vec![make_card("BGDefend_R", false); 5],
        vec![],
        vec![None, None],
        140,
    );
    assert_eq!(combat_monsters(&s).len(), 3);
    for m in combat_monsters(&s) {
        assert_eq!(m.id, "BGCultist");
        assert_eq!(m.hp, 9);
        assert_eq!(power_amount(&m.powers, "Ritual"), Some(1));
    }
    // Turn 1: 1+1+1 = 3 dmg, then each gains 1 Strength via Ritual.
    let hp_t1 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t1 - 3);
    for m in combat_monsters(&s) {
        assert_eq!(power_amount(&m.powers, "Strength"), Some(1));
    }
    // Turn 2: 2+2+2 = 6 dmg.
    let hp_t2 = s.hp;
    s.apply(&Action::EndTurn);
    assert_eq!(s.hp, hp_t2 - 6);

    // Verify all 12 Act 2 hallway encounters match `MonsterGroupRewardsList.java:58-69`.
    let expected_rewards: &[(&str, u16, bool, bool)] = &[
        ("BoardGame:Centurion A", 1, false, false),
        ("BoardGame:Centurion B", 1, true, false),
        ("BoardGame:Looter (Hard)", 0, true, false),
        ("BoardGame:Another Looter (Hard)", 0, true, false),
        ("BoardGame:Chosen and Cultist", 1, true, false),
        ("BoardGame:Chosen and Byrd", 2, false, false),
        ("BoardGame:Shelled Parasite", 0, true, false),
        ("BoardGame:3 Cultists", 2, false, false),
        ("BoardGame:3 Byrds", 1, false, false),
        ("BoardGame:SphericGuardian", 1, false, false),
        ("BoardGame:SnakePlant", 1, false, false),
        ("BoardGame:Snecko", 1, false, false),
    ];
    let pool = encounter_db::encounter_pool(2, EncounterPool::Strong);
    assert_eq!(pool.len(), 12);
    for &(enc_id, gold, potion, relic) in expected_rewards {
        assert!(pool.contains(&enc_id), "{enc_id} missing from Act 2 Strong pool");
        assert!(encounter_db::lookup(enc_id).is_some(), "{enc_id} missing from encounter_db::lookup");
        let r = encounter_db::rewards_for(enc_id).expect("rewards defined");
        assert_eq!((r.gold, r.potion, r.relic), (gold, potion, relic), "rewards mismatch for {enc_id}");
    }
}

/// 10. A run with `final_act = 2` meets ONLY Act 2 hallway fights in Act 2's normal rooms.
/// Cites: `BGTheCity.java:203-207, 224-246`.
#[test]
fn final_act_2_run_meets_only_act2_hallways_in_act2_normal_rooms() {
    let act2_pool: BTreeSet<&str> = encounter_db::encounter_pool(2, EncounterPool::Strong)
        .into_iter()
        .collect();
    let act1_pool: BTreeSet<&str> = encounter_db::encounter_pool(1, EncounterPool::Weak)
        .into_iter()
        .chain(encounter_db::encounter_pool(1, EncounterPool::Strong))
        .collect();
    let mut seen_in_act2: BTreeSet<String> = BTreeSet::new();

    for seed in 0..30u64 {
        let mut s = GameState::new_ironclad_game_with_final_act(seed, 2).unwrap();
        reach_map(&mut s);

        // Advance Act 1 -> Act 2 via BossRelic.
        let boss_idx = s.map.as_ref().unwrap().nodes.len() - 4;
        s.set_screen(Screen::Map {
            current_node: boss_idx,
            available_nodes: vec![],
        });
        s.push_screen(Screen::BossRelic { relics: vec![], cards: vec![] });
        s.apply(&Action::SkipBossRelic);
        assert_eq!(s.act, 2);

        // Every Monster node on Act 2's map must be an Act 2 hallway encounter (no Act 1 stand-ins).
        let map = s.map.as_ref().expect("Act 2 map");
        let mut monster_nodes = 0usize;
        for node in map.nodes.iter() {
            if node.kind == MapNodeKind::Monster {
                monster_nodes += 1;
                let enc = node.encounter.as_deref().expect("Monster node must have encounter");
                assert!(
                    act2_pool.contains(enc),
                    "seed {seed}: Act 2 normal room got non-Act-2 encounter {enc:?}"
                );
                assert!(
                    !act1_pool.contains(enc),
                    "seed {seed}: Act 2 normal room still has Act 1 stand-in {enc:?}"
                );
                seen_in_act2.insert(enc.to_string());
            }
        }
        assert!(monster_nodes > 0);

        // Enter the first Act 2 normal fight and verify combat starts cleanly with Act 2 monsters.
        let travel = s.available_actions().into_iter().next().expect("row 0 travel");
        s.apply(&travel);
        match s.active_combat() {
            Some(Screen::Combat { encounter, monsters, .. }) => {
                assert!(act2_pool.contains(encounter.as_str()));
                assert!(!monsters.is_empty());
            }
            other => panic!("seed {seed}: expected Combat on Act 2 start node, got {other:?}"),
        }
    }

    assert_eq!(
        seen_in_act2.len(),
        act2_pool.len(),
        "All 12 Act 2 hallway encounters should appear across 30 seeds, saw {seen_in_act2:?}"
    );
}

/// 11. Furious Centurion survives a JSON round-trip (serialized as `move_order: [2]`),
/// keeps using Fury on every die roll 1..=6, and table-fixed `Fixed(0)` monsters still
/// omit `move_order` and load back cleanly.
/// Cites: `BGCenturion.java:82-88, 123-156`, `BGHealer.java:172-183`.
#[test]
fn furious_centurion_survives_json_round_trip_and_fixed_table_monsters_unchanged() {
    // 1. Kill Healer in Centurion A ("B3") so Centurion enters Fury (`MovePattern::Fixed(2)`).
    let mut s = start_encounter_with_roll(
        "BoardGame:Centurion A",
        50,
        vec![make_card("BGBludgeon", true); 5],
        vec![],
        1, // roll 1 -> Protect before Healer dies
        210,
    );
    if let Some(Screen::Combat { player_energy, .. }) = s.active_combat_mut_for_test() {
        *player_energy = 6;
    }
    for _ in 0..2 {
        let play = s.available_actions().into_iter().find(|a| {
            matches!(a, Action::PlayCard { card, target_index: Some(1), .. } if card.id == "BGBludgeon")
        }).expect("Bludgeon targeting Healer");
        s.apply(&play);
    }
    assert_eq!(combat_monsters(&s)[1].state, MonsterState::Dead);
    assert_eq!(combat_monsters(&s)[0].pattern, MovePattern::Fixed(2));

    // 2. Round-trip through JSON: `move_order` must serialize as `[2]` and deserialize as `Fixed(2)`.
    let json = serde_json::to_string(&s).expect("serialize furious Centurion state");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let centurion_json = &v["screen"]["monsters"][0];
    assert_eq!(
        centurion_json["move_order"],
        serde_json::json!([2]),
        "Furious Centurion must serialize non-default Fixed(2) as 1-element array [2]"
    );

    let reloaded = GameState::from_json(&json).expect("reload furious Centurion state");
    assert_eq!(
        combat_monsters(&reloaded)[0].pattern,
        MovePattern::Fixed(2),
        "Reloaded Centurion must keep MovePattern::Fixed(2)"
    );
    assert_eq!(power_amount(&combat_monsters(&reloaded)[0].powers, "Strength"), Some(1));

    // 3. Test every die roll 1..=6 on the reloaded state: Centurion must use Fury (3+1=4 dmg)
    //    on every roll, never reverting to Protect or Slash.
    for roll in 1..=6u8 {
        let mut r = reloaded.clone();
        r.potions = vec![Some(make_potion("BoardGame:BGGamblersBrew")), None];
        // Finish the current turn (Fury deals 4 dmg) to reach next turn's RollDie with Gambler's Brew.
        let hp_t1 = r.hp;
        r.apply(&Action::EndTurn);
        assert_eq!(r.hp, hp_t1 - 4, "reloaded Centurion executes Fury (4 dmg) on turn 1");

        // Lock next turn's die to `roll` and verify Centurion STILL intends and deals Fury (4 dmg).
        r.apply(&Action::LockInDie { roll });
        assert_eq!(combat_monsters(&r)[0].pattern, MovePattern::Fixed(2));
        assert_eq!(combat_monsters(&r)[0].intent, "ATTACK");
        assert_eq!(combat_monsters(&r)[0].damage, Some(3));
        let hp_t2 = r.hp;
        r.apply(&Action::EndTurn);
        assert_eq!(
            r.hp,
            hp_t2 - 4,
            "reloaded Centurion must use Fury (4 dmg) on die roll {roll}"
        );
    }

    // 4. Monsters whose own table pattern is `Fixed(0)` (e.g. `BGSpikeSlime_S`) must still omit
    //    `move_order` from JSON and reload with `MovePattern::Fixed(0)`.
    let slime_state = start_encounter(
        "BoardGame:Easy Small Slimes",
        20,
        0,
        vec![make_card("BGStrike_R", false); 5],
        vec![],
        vec![None, None],
        211,
    );
    let slime_json = serde_json::to_string(&slime_state).expect("serialize Easy Small Slimes");
    let sv: serde_json::Value = serde_json::from_str(&slime_json).unwrap();
    assert!(
        sv["screen"]["monsters"][0].get("move_order").is_none(),
        "Table-fixed Fixed(0) monster (BGSpikeSlime_S) must omit move_order from JSON"
    );
    let slime_reloaded = GameState::from_json(&slime_json).expect("reload Easy Small Slimes");
    assert_eq!(combat_monsters(&slime_reloaded)[0].id, "BGSpikeSlime_S");
    assert_eq!(combat_monsters(&slime_reloaded)[0].pattern, MovePattern::Fixed(0));
}

/// Extension trait for tests to access mutable Combat screen cleanly without exposing extra API.
trait CombatMutExt {
    fn active_combat_mut_for_test(&mut self) -> Option<&mut Screen>;
}

impl CombatMutExt for GameState {
    fn active_combat_mut_for_test(&mut self) -> Option<&mut Screen> {
        self.screen.iter_mut().rev().find(|s| matches!(s, Screen::Combat { .. }))
    }
}
