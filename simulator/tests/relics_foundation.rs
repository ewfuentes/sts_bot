//! Batch 0a tests: canonical relic IDs, exhaustive allowlist, Effect::GainRelic,
//! global 6-energy cap, and draw-before-roll turn-start order.

use std::collections::HashSet;
use sts_simulator::{pools, relic_db, Action, Card, GameState, HandCard, Screen};

/// Relics in `pools::RELICS`, `pools::BOSS_RELICS`, or `relic_db::STARTER_RELICS`
/// that do not yet have `relic_db::RELICS` entries (or are handled outside `relic_db`
/// like `BGRegal Pillow` in Action::Rest). Shrinks with every batch until empty.
const UNIMPLEMENTED_RELICS: &[&str] = &[
    // Starter
    "BoardGame:BGTheDieRelic",
    // Regular pool
    "BGAkabeko",
    "BGBird Faced Urn",
    "BGBlue Candle",
    "BGCalipers",
    "BGCaptainsWheel",
    "BGCentennialPuzzle",
    "BGCharonsAshes",
    "BGDead Branch",
    "BGDollysMirror",
    "BGDu-Vu Doll",
    "BGDuality",
    "BGGambling Chip",
    "BGGoldenEye",
    "BGGremlin Horn",
    "BGHappy Flower",
    "BGHornCleat",
    "BGIce Cream",
    "BGIncense Burner",
    "BGInkBottle",
    "BGMercury Hourglass",
    "BGMolten Egg 2",
    "BGMummified Hand",
    "BGNecronomicon",
    "BGNilry's Codex",
    "BGNinjaScroll",
    "BGOddly Smooth Stone",
    "BGOld Coin",
    "BGOmamori",
    "BGPeace Pipe",
    "BGPen Nib",
    "BGPocketwatch",
    "BGRedMask",
    "BGRed Skull",
    "BGRegal Pillow",
    "BGRunic Pyramid",
    "BGSelf Forming Clay",
    "BGSsserpentHead",
    "BGStoneCalendar",
    "BGStrikeDummy",
    "BGSundial",
    "BGTheAbacus",
    "BGTheBoot",
    "BGTheCourier",
    "BGToolbox",
    "BGToxic Egg 2",
    "BGTungstenRod",
    "BGVajra",
    "BGWar Paint",
    "BGWhetstone",
    "BGWingedGreaves",
    // Boss pool
    "BGAstrolabe",
    "BGCalling Bell",
    "BGCoffee Dripper",
    "BGCursed Key",
    "BGEctoplasm",
    "BGEmpty Cage",
    "BGEnchiridion",
    "BGFrozenCore",
    "BGFusion Hammer",
    "BGHolyWater",
    "BGMarkOfPain",
    "BGOrrery",
    "BGPandora's Box",
    "BGRing of the Serpent",
    "BGSnecko Eye",
    "BGSozu",
    "BGTiny House",
    "BGWhite Beast Statue",
    "BGWristBlade",
];

#[test]
fn every_pool_and_starter_relic_is_accounted_for_with_canonical_ids() {
    // Mod pool sizes: 58 regular relics, 20 boss relics (BGEternalFeather removed
    // in AbstractBGRelic.initializeBossRelics), 2 starters = 80 unique IDs.
    assert_eq!(pools::RELICS.len(), 58);
    assert_eq!(pools::BOSS_RELICS.len(), 20);
    assert_eq!(relic_db::STARTER_RELICS.len(), 2);
    assert!(!pools::BOSS_RELICS.contains(&"BGEternalFeather"));
    assert!(!pools::BOSS_RELICS.contains(&"BGEternal Feather"));

    let all_pool_and_starter: HashSet<&str> = pools::RELICS.iter().copied()
        .chain(pools::BOSS_RELICS.iter().copied())
        .chain(relic_db::STARTER_RELICS.iter().copied())
        .collect();
    assert_eq!(all_pool_and_starter.len(), 80);

    let implemented: HashSet<&str> = relic_db::implemented_relic_ids().into_iter().collect();
    let unimplemented: HashSet<&str> = UNIMPLEMENTED_RELICS.iter().copied().collect();

    // No typo in relic_db::RELICS (every implemented relic must exist in pools or starters).
    let unknown_implemented: Vec<&&str> = implemented.difference(&all_pool_and_starter).collect();
    assert!(unknown_implemented.is_empty(), "relic_db IDs missing from pools/starters: {:?}", unknown_implemented);

    // No overlap between implemented and UNIMPLEMENTED_RELICS.
    let overlap: Vec<&&str> = implemented.intersection(&unimplemented).collect();
    assert!(overlap.is_empty(), "relics listed in both relic_db and UNIMPLEMENTED_RELICS: {:?}", overlap);

    // Disjoint union must cover every pool & starter relic exactly.
    let covered: HashSet<&str> = implemented.union(&unimplemented).copied().collect();
    assert_eq!(covered, all_pool_and_starter);

    // all_relic_ids() matches the exact 80 canonical IDs.
    let all_ids: HashSet<&str> = relic_db::all_relic_ids().into_iter().collect();
    assert_eq!(all_ids, all_pool_and_starter);
}

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card { id: id.into(), name: id.into(), cost, card_type: card_type.into(), upgraded: false }
}

fn combat_state_with_relics(relics: &[&str], hp: u16, max_hp: u16) -> GameState {
    let relic_json: Vec<_> = relics.iter().map(|id| serde_json::json!({
        "id": id, "name": id, "counter": -1, "clickable": false, "pulsing": false
    })).collect();
    let deck: Vec<_> = (0..8).map(|_| serde_json::json!({
        "id": "BGStrike_R", "name": "BGStrike_R", "cost": 1, "type": "ATTACK", "upgraded": false
    })).collect();
    let json = serde_json::json!({
        "hp": hp, "max_hp": max_hp, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": deck,
        "relics": relic_json,
        "potions": [null, null],
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 1, "max_hp": 8,
                "block": 0, "intent": "ATTACK", "damage": 3, "hits": 1,
                "powers": [], "state": "alive"
            }],
            "hand": [], "draw_pile": [], "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 0, "player_powers": [],
            "die_roll": null, "turn": 0
        }
    });
    GameState::from_json(&json.to_string()).unwrap()
}

#[test]
fn canonicalized_start_and_end_of_combat_relics_trigger() {
    // Bag of Preparation (+2 draw), Blood Vial (+1 heal), Mutagenic Strength (+1 temp Str)
    let mut state = combat_state_with_relics(
        &["BGBag of Preparation", "BGBlood Vial", "BGMutagenicStrength"],
        6,
        10,
    );
    state.start_combat();
    assert_eq!(state.hp, 7, "Blood Vial should heal 1 at start of combat");
    let Screen::Combat { hand, player_powers, .. } = state.current_screen() else { panic!() };
    assert_eq!(hand.len(), 7, "Bag of Preparation (+2) + opening draw (5) = 7");
    assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1));
    assert_eq!(player_powers.iter().find(|p| p.id == "LoseStrength").map(|p| p.amount), Some(1));

    // Golden Idol (+1 gold) and Black Blood (+2 heal) on combat end
    let mut state = combat_state_with_relics(&["BGGolden Idol", "BGBlack Blood"], 5, 10);
    state.start_combat();
    // Kill the 1-HP Jaw Worm with a Strike
    state.apply(&Action::PlayCard {
        card: make_card("BGStrike_R", 1, "ATTACK"),
        hand_index: 0,
        target_index: Some(0),
        target_name: Some("Jaw Worm".into()),
    });
    assert_eq!(state.hp, 7, "Black Blood heals 2 on combat end");
    assert_eq!(state.gold, 1, "Golden Idol grants 1 gold on combat end");
}

#[test]
fn gain_relic_routes_shop_reward_boss_and_chest_acquisitions() {
    // 1. BuyRelic
    let shop_json = serde_json::json!({
        "hp": 4, "max_hp": 10, "gold": 10, "floor": 2, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [null, null],
        "screen": {
            "type": "shop", "cards": [], "potions": [], "purge_cost": null,
            "relics": [{"id": "BGRegal Pillow", "name": "Regal Pillow", "price": 6}]
        }
    });
    let mut state = GameState::from_json(&shop_json.to_string()).unwrap();
    state.apply(&Action::BuyRelic { relic: "BGRegal Pillow".into(), price: 6, choice_index: 0 });
    assert_eq!(state.gold, 4);
    assert!(state.has_relic("BGRegal Pillow"));
    // Verify Regal Pillow works at Rest
    state.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.hp, 10, "Rest (3) + Regal Pillow (+3) = 6 -> 10 HP");

    // 2. TakeReward("RELIC")
    let reward_json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 0, "floor": 2, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [null, null],
        "screen": {
            "type": "combat_rewards",
            "rewards": [{"type": "RELIC", "relic": {"id": "BGBlood Vial", "name": "Blood Vial", "counter": -1}}]
        }
    });
    let mut state = GameState::from_json(&reward_json.to_string()).unwrap();
    state.apply(&Action::TakeReward { choice_index: 0 });
    assert!(state.has_relic("BGBlood Vial"));

    // 3. PickBossRelic
    let boss_json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 0, "floor": 13, "act": 1, "ascension": 0,
        "deck": [], "relics": [], "potions": [null, null],
        "screen": {
            "type": "boss_relic",
            "relics": [{"id": "BGBlack Blood", "name": "Black Blood", "counter": -1}]
        }
    });
    let mut state = GameState::from_json(&boss_json.to_string()).unwrap();
    state.apply(&Action::PickBossRelic { choice_index: 0 });
    assert!(state.has_relic("BGBlack Blood"));

    // 4. OpenChest (uses canonical IDs from pools::RELICS)
    let mut state = GameState::new_ironclad_game(42);
    state.push_screen(Screen::Treasure);
    let before = state.relics.len();
    state.apply(&Action::OpenChest { choice_index: 0 });
    assert_eq!(state.relics.len(), before + 1);
    let gained = &state.relics.last().unwrap().id;
    assert!(pools::RELICS.contains(&gained.as_str()));
}

#[test]
fn energy_is_capped_at_six() {
    // Mod rule: BGIceCream.EnergyPanelMaxEnergyPatch caps EnergyPanel.totalCount at 6 globally.
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [{"id": "BGLantern", "name": "Lantern", "counter": -1}],
        "potions": [
            {"id": "BoardGame:BGEnergy Potion", "name": "Energy Potion"},
            {"id": "BoardGame:BGEnergy Potion", "name": "Energy Potion"}
        ],
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 8, "max_hp": 8,
                "block": 0, "intent": "ATTACK", "damage": 3, "hits": 1,
                "powers": [], "state": "alive"
            }],
            "hand": [HandCard { card: make_card("BGSeeing Red", 1, "SKILL"), cost_override: None }],
            "draw_pile": [], "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 5, "player_powers": [],
            "die_roll": 1, "turn": 1
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    // 5 + 2 (Energy Potion) -> capped at 6
    state.apply(&Action::UsePotion { slot: 0, label: "Energy Potion".into() });
    let Screen::Combat { player_energy, .. } = state.current_screen() else { panic!() };
    assert_eq!(*player_energy, 6);
    // 6 + 2 (second Energy Potion) -> still capped at 6
    state.apply(&Action::UsePotion { slot: 1, label: "Energy Potion".into() });
    let Screen::Combat { player_energy, .. } = state.current_screen() else { panic!() };
    assert_eq!(*player_energy, 6);
}

#[test]
fn turn_two_runs_start_of_turn_powers_and_draw_before_die_roll() {
    // Matches the mod (atStartOfTurn -> draw -> BGTheDieRelic.atTurnStartPostDraw):
    // DemonForm grants Strength, prior-turn BGIntangible expires, and the 5-card
    // hand is drawn BEFORE ConfirmDieRoll pauses for Gambler's Brew.
    let draw_pile: Vec<_> = (0..5).map(|_| make_card("BGStrike_R", 1, "ATTACK")).collect();
    let json = serde_json::json!({
        "hp": 10, "max_hp": 10, "gold": 0, "floor": 1, "act": 1, "ascension": 0,
        "deck": [],
        "relics": [],
        "potions": [{"id": "BoardGame:BGGamblersBrew", "name": "Gambler's Brew"}, null],
        "screen": {
            "type": "combat", "encounter": "test",
            "monsters": [{
                "id": "BGJawWorm", "name": "Jaw Worm", "hp": 8, "max_hp": 8,
                "block": 0, "intent": "BUFF", "damage": null, "hits": 1,
                "powers": [], "state": "alive"
            }],
            "hand": [], "draw_pile": draw_pile, "discard_pile": [], "exhaust_pile": [],
            "player_block": 0, "player_energy": 3,
            "player_powers": [
                {"id": "DemonForm", "amount": 1},
                {"id": "BGIntangible", "amount": 1}
            ],
            "die_roll": 1, "turn": 1
        }
    });
    let mut state = GameState::from_json(&json.to_string()).unwrap();
    state.apply(&Action::EndTurn);

    assert!(matches!(state.current_screen(), Screen::ChoiceSelect { .. }),
        "expected Gambler's Brew choice screen");
    let Some(Screen::Combat { hand, player_powers, .. }) = state.screen.iter().rev().nth(1) else {
        panic!("expected Combat under ChoiceSelect");
    };
    assert_eq!(hand.len(), 5, "turn-2 hand must be drawn before die-roll choice");
    assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1),
        "DemonForm fires before die roll");
    assert!(!player_powers.iter().any(|p| p.id == "BGIntangible"),
        "prior-turn BGIntangible expires before turn-2 die roll");
}
