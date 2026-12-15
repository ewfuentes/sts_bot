use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use rayon::prelude::*;
use sts_simulator::card_db::{self, CardType};
use sts_simulator::encounter_db::{self, EncounterPool};
use sts_simulator::event_db;
use sts_simulator::potion_db;
use sts_simulator::power_db;
use sts_simulator::relic_db;
use sts_simulator::reward_deck::Character;
use sts_simulator::{Action, Card, GameState, Keys, MapNodeKind, Monster, Potion, Relic, RewardPools, Rng, Screen};

/// Fixed 64-bit FNV-1a hasher (independent of Rust stdlib DefaultHasher).
struct Fnv1a64(u64);

impl Fnv1a64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl fmt::Write for Fnv1a64 {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.write_bytes(s.as_bytes());
        Ok(())
    }
}

fn strip_some_x(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(", x: Some(") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + ", x: Some(".len()..];
        let mut chars = after.as_bytes();
        let mut consumed = 0;
        if chars.first() == Some(&b'-') {
            consumed += 1;
            chars = &chars[1..];
        }
        let digits = chars.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && after.as_bytes().get(consumed + digits) == Some(&b')') {
            rest = &after[consumed + digits + 1..];
        } else {
            out.push_str(", x: Some(");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn normalize_vuln_indices(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("vuln_indices: [") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + "vuln_indices: [".len()..];
        let Some(end) = after.find(']') else {
            out.push_str("vuln_indices: [");
            rest = after;
            break;
        };
        let body = &after[..end];
        let mut mask: u8 = 0;
        let mut ok = true;
        if !body.is_empty() {
            for part in body.split(", ") {
                match part.parse::<usize>() {
                    Ok(idx) if idx < 8 => mask |= 1 << idx,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        if ok {
            let _ = write!(out, "vuln_mask: {}", mask);
        } else {
            out.push_str("vuln_indices: [");
            out.push_str(body);
            out.push(']');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Remove `, spares: SpareEncounters { .. }` (an `ActMap`'s encounters for event fights).
fn strip_spare_encounters(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(", spares: SpareEncounters {") {
        out.push_str(&rest[..pos]);
        rest = rest[pos..].split_once(" }").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

fn normalize_trace_text(raw: &str) -> String {
    let s = strip_spare_encounters(raw)
        .replace(", emerald_node: None", "")
        .replace(", link_group: None", "")
        .replace(", event_rewards: None", "")
        .replace(", act: None, encounter_rewards: true", "")
        .replace(", encounter_rewards: true", "")
        .replace(", used_powers: []", "")
        .replace("DeadPendingSummon", "HalfDead")
        .replace(", lethal_response_used: false", "")
        .replace(", cannot_lose: false", "")
        .replace(", turn_order: []", "")
        .replace(", x: None", "")
        .replace(", fixed_cost: None", "")
        .replace("TriggerPlayerOnPlayAny, ", "")
        .replace(", TriggerPlayerOnPlayAny", "")
        .replace("TriggerPlayerOnPlayAny", "")
        .replace("TriggerPlayerAfterPlay, ", "")
        .replace(", TriggerPlayerAfterPlay", "")
        .replace("TriggerPlayerAfterPlay", "");
    let s = strip_some_x(&s);
    let s = normalize_vuln_indices(&s);

    // Strip `move_index: <n>, ` right after `state: HalfDead, ` or `state: Dead, `
    // (Slime Boss's lethal response changes its move_index to the Split move when it
    // goes HalfDead, and keeps that move_index after splitting into Dead).
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while !rest.is_empty() {
        let next_pos = [
            rest.find("state: HalfDead, move_index: ")
                .map(|p| (p, "state: HalfDead, ")),
            rest.find("state: Dead, move_index: ")
                .map(|p| (p, "state: Dead, ")),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|&(p, _)| p);

        let Some((pos, keep_prefix)) = next_pos else {
            out.push_str(rest);
            break;
        };

        out.push_str(&rest[..pos]);
        out.push_str(keep_prefix);
        let after_label = &rest[pos + keep_prefix.len() + "move_index: ".len()..];
        let digits = after_label
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let after_digits = &after_label[digits..];
        rest = after_digits.strip_prefix(", ").unwrap_or(after_digits);
    }
    out
}

fn fold_state(hasher: &mut Fnv1a64, state: &GameState, actions: &[sts_simulator::Action]) {
    let raw = format!(
        "hp={}/{} gold={} floor={} act={} asc={} deck={:?} relics={:?} potions={:?} map={:?} screen={:?} actions={:?}\n",
        state.hp,
        state.max_hp,
        state.gold,
        state.floor,
        state.act,
        state.ascension,
        state.deck,
        state.relics,
        state.potions,
        state.map,
        state.screen,
        actions,
    );
    let normalized = normalize_trace_text(&raw);
    let _ = hasher.write_str(&normalized);
    // Only runs with `final_act` 4 can have keys.
    if !state.keys.is_empty() {
        let _ = write!(hasher, "keys={:?}\n", state.keys);
    }
}

fn record_powers(
    state: &GameState,
    player_powers_seen: &mut BTreeSet<String>,
    monster_powers_seen: &mut BTreeSet<String>,
) {
    for scr in &state.screen {
        if let Screen::Combat {
            player_powers,
            monsters,
            ..
        } = scr
        {
            for p in player_powers {
                player_powers_seen.insert(p.id.clone());
            }
            for m in monsters {
                for p in &m.powers {
                    monster_powers_seen.insert(p.id.clone());
                }
            }
        }
    }
}

fn card_type_str(ct: CardType) -> &'static str {
    match ct {
        CardType::Attack => "ATTACK",
        CardType::Skill => "SKILL",
        CardType::Power => "POWER",
        CardType::Status => "STATUS",
        CardType::Curse => "CURSE",
    }
}

fn make_card(id: &str, upgraded: bool) -> Card {
    let info = card_db::lookup(id).unwrap_or_else(|| panic!("unknown card: {}", id));
    Card {
        id: id.to_string(),
        name: id.to_string(),
        cost: info.effective_cost(upgraded),
        card_type: card_type_str(info.card_type).to_string(),
        upgraded,
    }
}

fn starter_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(10);
    for _ in 0..5 {
        deck.push(make_card("BGStrike_R", false));
    }
    for _ in 0..4 {
        deck.push(make_card("BGDefend_R", false));
    }
    deck.push(make_card("BGBash", false));
    deck
}

fn make_encounter_state(
    seed: u64,
    encounter_id: &str,
    hp: u16,
    deck: Vec<Card>,
    relics: Vec<Relic>,
    potions: Vec<Option<Potion>>,
) -> GameState {
    let json = serde_json::json!({
        "hp": hp,
        "max_hp": hp,
        "gold": 5,
        "floor": 1,
        "act": 1,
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
    state.misc_rng = Rng::from_seed(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
    state.move_order_decks.determinize(seed);
    state.reward_pools = Some(RewardPools::new(
        Character::Ironclad,
        seed.wrapping_add(0x517c_c1b7_2722_0a95),
    ));

    if let Some(enc) = encounter_db::lookup(encounter_id) {
        if let Screen::Combat { monsters, rng, .. } = state.current_screen_mut() {
            *rng = Rng::from_seed(seed);
            for em in enc.monsters {
                let mut m: Monster = serde_json::from_value(serde_json::json!({
                    "id": em.id,
                    "name": em.id,
                    "hp": em.hp,
                    "max_hp": em.hp,
                    "intent": "UNKNOWN",
                    "damage": null,
                    "move_index": em.move_index,
                }))
                .expect("valid monster json");
                m.pattern = em.pattern.unwrap_or_default();
                m.x = em.x;
                monsters.push(m);
            }
        }
    }

    state.start_combat();
    state
}

fn make_random_deck_encounter(
    seed: u64,
    encounter_id: &str,
    all_cards: &[&str],
    all_relics: &[&str],
    all_potions: &[&str],
) -> GameState {
    let mut rng = Rng::from_seed(seed.wrapping_add(0xfeed_face_cafe_babe));

    // Random deck of 18 cards from all implemented cards, ~35% upgraded.
    let mut deck = Vec::with_capacity(18);
    for _ in 0..18 {
        let card_id = all_cards[rng.gen_range(all_cards.len() as u64) as usize];
        let info = card_db::lookup(card_id).expect("card in card_db");
        let can_upgrade = !matches!(info.card_type, CardType::Status | CardType::Curse);
        let upgraded = can_upgrade && rng.gen_range(100) < 35;
        deck.push(make_card(card_id, upgraded));
    }

    // 5 distinct random relics from all implemented relics.
    let mut relic_indices: Vec<usize> = (0..all_relics.len()).collect();
    rng.shuffle(&mut relic_indices);
    let relics: Vec<Relic> = relic_indices
        .into_iter()
        .take(5)
        .map(|i| Relic {
            id: all_relics[i].to_string(),
            name: all_relics[i].to_string(),
            counter: -1,
            clickable: false,
            pulsing: false,
        })
        .collect();

    // 3 random potions from all potions.
    let mut potions = Vec::with_capacity(3);
    for _ in 0..3 {
        let pid = all_potions[rng.gen_range(all_potions.len() as u64) as usize];
        potions.push(Some(Potion {
            id: pid.to_string(),
            name: pid.to_string(),
        }));
    }

    // Generous HP so fights last long enough to exercise powers.
    make_encounter_state(seed, encounter_id, 40, deck, relics, potions)
}

struct TraceResult {
    kind: String,
    seed: u64,
    steps: u32,
    hash: u64,
    player_powers: BTreeSet<String>,
    monster_powers: BTreeSet<String>,
    events: Vec<EventVisit>,
    end: RunEnd,
}

/// How a run ended.
#[derive(Clone, Copy)]
struct RunEnd {
    act: u8,
    keys: Keys,
    /// The last fight was the Heart's.
    met_heart: bool,
    /// False if the step limit came first.
    over: bool,
    won: bool,
}

/// An Act 2 or 3 event that was entered: its ID and the choices made in it.
struct EventVisit {
    act: u8,
    event_id: String,
    choices: Vec<String>,
}

/// The event in the current map node, if the player is on an event node of Act 2 or later.
fn current_late_event(state: &GameState) -> Option<&str> {
    if state.act < 2 || matches!(state.current_screen(), Screen::Map { .. }) {
        return None;
    }
    let node = state.screen.iter().rev().find_map(|s| match s {
        Screen::Map { current_node, .. } => Some(*current_node),
        _ => None,
    })?;
    let node = &state.map.as_ref()?.nodes[node];
    (node.kind == MapNodeKind::Event).then_some(node.encounter.as_deref())?
}

fn run_trace(kind: String, seed: u64, mut state: GameState, step_limit: u32) -> TraceResult {
    let mut rng = Rng::from_seed(seed.wrapping_add(1_000_000));
    let mut hasher = Fnv1a64::new();
    let mut player_powers = BTreeSet::new();
    let mut monster_powers = BTreeSet::new();
    let mut steps: u32 = 0;
    let mut events: Vec<EventVisit> = Vec::new();
    let mut met_heart = false;

    record_powers(&state, &mut player_powers, &mut monster_powers);
    let mut actions = state.available_actions();
    fold_state(&mut hasher, &state, &actions);

    while steps < step_limit {
        match state.current_screen() {
            Screen::GameOver { .. } | Screen::Complete => break,
            _ => {}
        }
        if actions.is_empty() {
            break;
        }

        let idx = rng.gen_range(actions.len() as u64) as usize;
        if let (Action::PickChoice { label, .. }, None, Some(visit)) =
            (&actions[idx], state.active_combat(), events.last_mut())
        {
            if current_late_event(&state).is_some() {
                visit.choices.push(label.clone());
            }
        }
        state.apply(&actions[idx]);
        steps += 1;
        if matches!(actions[idx], Action::TravelTo { .. }) {
            if let Some(event_id) = current_late_event(&state) {
                events.push(EventVisit { act: state.act, event_id: event_id.to_string(), choices: vec![] });
            }
        }

        met_heart |= matches!(state.active_combat(), Some(Screen::Combat { encounter, .. }) if encounter == "The Heart");
        record_powers(&state, &mut player_powers, &mut monster_powers);
        actions = state.available_actions();
        fold_state(&mut hasher, &state, &actions);
    }

    TraceResult {
        kind,
        seed,
        steps,
        hash: hasher.finish(),
        player_powers,
        monster_powers,
        events,
        end: RunEnd {
            act: state.act,
            keys: state.keys,
            met_heart,
            over: matches!(state.current_screen(), Screen::GameOver { .. }),
            won: matches!(state.current_screen(), Screen::GameOver { victory: true }),
        },
    }
}

/// For each group of runs that can reach Act 4: how many got each key, met the Heart and beat it.
fn print_key_coverage(results: &[TraceResult]) {
    let mut groups: BTreeMap<&str, Vec<RunEnd>> = BTreeMap::new();
    for r in results.iter().filter(|r| r.kind.starts_with("full_act4")) {
        groups.entry(&r.kind).or_default().push(r.end);
    }
    eprintln!("=== Keys and the Heart ===");
    for (kind, ends) in groups {
        let count = |test: &dyn Fn(&RunEnd) -> bool| ends.iter().filter(|e| test(e)).count();
        eprintln!(
            "{kind}: {} runs ({} unfinished), ruby {}, emerald {}, sapphire {}, all three {}; \
             left Act 2 alive {}, won after Act 3 {}, met the Heart {}, beat it {}",
            ends.len(),
            count(&|e| !e.over),
            count(&|e| e.keys.ruby),
            count(&|e| e.keys.emerald),
            count(&|e| e.keys.sapphire),
            count(&|e| e.keys.all()),
            count(&|e| e.act >= 3),
            count(&|e| e.act == 3 && e.won),
            count(&|e| e.met_heart),
            count(&|e| e.met_heart && e.won),
        );
    }
}

/// How often each of an act's events was entered and each of its choices taken.
fn print_event_coverage(results: &[TraceResult], act: u8, event_ids: Vec<&str>) {
    let mut events: BTreeMap<&str, (u32, BTreeMap<&str, u32>)> =
        event_ids.into_iter().map(|id| (id, Default::default())).collect();
    for visit in results.iter().flat_map(|r| &r.events).filter(|v| v.act == act) {
        let (entered, choices) = events.entry(&visit.event_id).or_default();
        *entered += 1;
        for label in &visit.choices {
            // Which relic or potion was given doesn't matter here.
            let label = ["Pay usable relic", "Pay", "Give potion"]
                .into_iter()
                .find(|kind| label.strip_prefix(kind).is_some_and(|rest| rest.starts_with(": ")))
                .unwrap_or(label);
            *choices.entry(label).or_insert(0) += 1;
        }
    }
    eprintln!("=== Act {act} event coverage ===");
    for (id, (entered, choices)) in events {
        eprintln!("{id}: entered {entered}, chosen {choices:?}");
    }
}

enum Job {
    Full { seed: u64 },
    /// A run through several acts. A random player rarely survives Act 1 with the normal HP,
    /// so `hp` can replace it.
    FullActs { final_act: u8, seed: u64, hp: Option<u16> },
    /// A run that can go on to Act 4, with all three keys from the start if `keys`.
    Ending { seed: u64, hp: u16, keys: bool },
    Encounter { enc_id: &'static str, seed: u64 },
    RandomDeck { enc_id: &'static str, seed: u64 },
    /// `RandomDeck` with colorless cards mixed into the deck.
    ColorlessDeck { enc_id: &'static str, seed: u64 },
}

fn act1_encounters() -> Vec<&'static str> {
    let mut encs = Vec::new();
    for pool in [
        EncounterPool::Weak,
        EncounterPool::Strong,
        EncounterPool::Elite,
        EncounterPool::Boss,
    ] {
        encs.extend(encounter_db::encounter_pool(1, pool));
    }
    encs
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut final_act: u8 = 1;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--final-act" {
            let val = args.get(i + 1).unwrap_or_else(|| {
                eprintln!("--final-act requires a value (1..=4)");
                std::process::exit(2);
            });
            final_act = val.parse().unwrap_or_else(|_| {
                eprintln!("--final-act must be an integer in 1..=4, got {val:?}");
                std::process::exit(2);
            });
            if !(1..=4).contains(&final_act) {
                eprintln!("--final-act must be in 1..=4, got {final_act}");
                std::process::exit(2);
            }
            i += 2;
        } else if let Some(val) = args[i].strip_prefix("--final-act=") {
            final_act = val.parse().unwrap_or_else(|_| {
                eprintln!("--final-act must be an integer in 1..=4, got {val:?}");
                std::process::exit(2);
            });
            if !(1..=4).contains(&final_act) {
                eprintln!("--final-act must be in 1..=4, got {final_act}");
                std::process::exit(2);
            }
            i += 1;
        } else {
            positional.push(args[i].clone());
            i += 1;
        }
    }
    let games_per_kind: u64 = positional.first().and_then(|s| s.parse().ok()).unwrap_or(10);
    let step_limit: u32 = positional.get(1).and_then(|s| s.parse().ok()).unwrap_or(2000);

    let encounters = act1_encounters();
    // The "random_deck" groups keep to the class cards, so their hashes stay comparable with
    // those from before the colorless cards. "colorless_deck" decks mix in colorless cards,
    // about half of each deck. Void is left out of both for the same reason: only the Awakened
    // One gives it.
    let colorless_cards = card_db::colorless_card_ids();
    let class_cards: Vec<&str> = card_db::all_card_ids()
        .into_iter()
        .filter(|id| !colorless_cards.contains(id) && *id != "BGVoidCard")
        .collect();
    let mixed_cards = [&class_cards[..], &colorless_cards.repeat(class_cards.len() / colorless_cards.len())].concat();
    // Without the Secret Portal's relic: it does nothing in combat, and the random decks' hashes
    // stay comparable with earlier versions.
    let all_relics: Vec<&str> = relic_db::implemented_relic_ids()
        .into_iter()
        .filter(|&id| id != "BGSecretPortalRelic")
        .collect();
    let all_potions = potion_db::all_potion_ids();

    let mut jobs = Vec::new();
    for seed in 0..games_per_kind {
        jobs.push(Job::Full { seed });
    }
    for &enc_id in &encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::Encounter { enc_id, seed });
        }
    }
    for &enc_id in &encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::RandomDeck { enc_id, seed });
        }
    }
    let act2_encounters = encounter_db::encounter_pool(2, EncounterPool::Strong);
    for &enc_id in &act2_encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::Encounter { enc_id, seed });
        }
    }
    for &enc_id in &act2_encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::RandomDeck { enc_id, seed });
        }
    }
    let mut act2_elites_and_bosses = encounter_db::encounter_pool(2, EncounterPool::Elite);
    act2_elites_and_bosses.extend(encounter_db::encounter_pool(2, EncounterPool::Boss));
    for &enc_id in &act2_elites_and_bosses {
        for seed in 0..games_per_kind {
            jobs.push(Job::Encounter { enc_id, seed });
        }
    }
    for &enc_id in &act2_elites_and_bosses {
        for seed in 0..games_per_kind {
            jobs.push(Job::RandomDeck { enc_id, seed });
        }
    }
    for hp in [None, Some(500)] {
        for seed in 0..games_per_kind {
            jobs.push(Job::FullActs { final_act: 2, seed, hp });
        }
    }
    for &enc_id in encounters.iter().chain(&act2_encounters).chain(&act2_elites_and_bosses) {
        for seed in 0..games_per_kind {
            jobs.push(Job::ColorlessDeck { enc_id, seed });
        }
    }
    let act3_encounters = encounter_db::encounter_pool(3, EncounterPool::Strong);
    for &enc_id in &act3_encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::Encounter { enc_id, seed });
        }
    }
    for &enc_id in &act3_encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::RandomDeck { enc_id, seed });
        }
    }
    for &enc_id in &act3_encounters {
        for seed in 0..games_per_kind {
            jobs.push(Job::ColorlessDeck { enc_id, seed });
        }
    }
    for seed in 0..games_per_kind {
        jobs.push(Job::FullActs { final_act: 3, seed, hp: Some(500) });
    }
    let mut act3_elites_and_bosses = encounter_db::encounter_pool(3, EncounterPool::Elite);
    act3_elites_and_bosses.extend(encounter_db::encounter_pool(3, EncounterPool::Boss));
    for &enc_id in &act3_elites_and_bosses {
        for seed in 0..games_per_kind {
            jobs.push(Job::Encounter { enc_id, seed });
        }
    }
    for &enc_id in &act3_elites_and_bosses {
        for seed in 0..games_per_kind {
            jobs.push(Job::RandomDeck { enc_id, seed });
        }
    }
    for &enc_id in &act3_elites_and_bosses {
        for seed in 0..games_per_kind {
            jobs.push(Job::ColorlessDeck { enc_id, seed });
        }
    }
    for seed in 0..games_per_kind {
        jobs.push(Job::FullActs { final_act: 3, seed, hp: None });
    }
    // Few random runs get all three keys, so one group starts with them. With 500 HP some of
    // those lose to the Heart.
    for (hp, keys) in [(1000, false), (500, true)] {
        for seed in 0..games_per_kind {
            jobs.push(Job::Ending { seed, hp, keys });
        }
    }
    let heart = "The Heart";
    for seed in 0..games_per_kind {
        jobs.push(Job::Encounter { enc_id: heart, seed });
    }
    for seed in 0..games_per_kind {
        jobs.push(Job::RandomDeck { enc_id: heart, seed });
    }
    for seed in 0..games_per_kind {
        jobs.push(Job::ColorlessDeck { enc_id: heart, seed });
    }

    // Parallel execution with deterministic output order (Rayon preserves input order on collect).
    let results: Vec<TraceResult> = jobs
        .par_iter()
        .map(|job| match *job {
            Job::Full { seed } => {
                let state = GameState::new_ironclad_game_with_final_act(seed, final_act)
                    .expect("validated final_act");
                run_trace("full".to_string(), seed, state, step_limit)
            }
            Job::FullActs { final_act, seed, hp } => {
                let mut state = GameState::new_ironclad_game_with_final_act(seed, final_act)
                    .expect("valid final_act");
                let kind = format!("full_act{final_act}");
                match hp {
                    None => run_trace(kind, seed, state, step_limit),
                    Some(hp) => {
                        state.hp = hp;
                        state.max_hp = hp;
                        run_trace(format!("{kind}:{hp}hp"), seed, state, step_limit.max(10_000))
                    }
                }
            }
            Job::Ending { seed, hp, keys } => {
                let mut state = GameState::new_ironclad_game_with_final_act(seed, 4).expect("valid final_act");
                state.hp = hp;
                state.max_hp = hp;
                let mut kind = format!("full_act4:{hp}hp");
                if keys {
                    state.keys = Keys { ruby: true, emerald: true, sapphire: true };
                    kind.push_str(":keys");
                }
                run_trace(kind, seed, state, step_limit.max(20_000))
            }
            Job::Encounter { enc_id, seed } => {
                let relics = vec![Relic {
                    id: "BoardGame:BurningBlood".to_string(),
                    name: "Burning Blood".to_string(),
                    counter: -1,
                    clickable: false,
                    pulsing: false,
                }];
                let state = make_encounter_state(
                    seed,
                    enc_id,
                    8,
                    starter_deck(),
                    relics,
                    vec![None, None],
                );
                run_trace(format!("encounter:{}", enc_id), seed, state, step_limit)
            }
            Job::RandomDeck { enc_id, seed } => {
                let state = make_random_deck_encounter(
                    seed,
                    enc_id,
                    &class_cards,
                    &all_relics,
                    &all_potions,
                );
                run_trace(format!("random_deck:{}", enc_id), seed, state, step_limit)
            }
            Job::ColorlessDeck { enc_id, seed } => {
                let state = make_random_deck_encounter(
                    seed,
                    enc_id,
                    &mixed_cards,
                    &all_relics,
                    &all_potions,
                );
                run_trace(format!("colorless_deck:{}", enc_id), seed, state, step_limit)
            }
        })
        .collect();

    let mut all_player_powers = BTreeSet::new();
    let mut all_monster_powers = BTreeSet::new();

    for r in &results {
        println!("{}\t{}\t{}\t{:016x}", r.kind, r.seed, r.steps, r.hash);
        all_player_powers.extend(r.player_powers.iter().cloned());
        all_monster_powers.extend(r.monster_powers.iter().cloned());
    }

    let mut known_powers: BTreeSet<String> = power_db::all_power_ids()
        .into_iter()
        .map(String::from)
        .collect();
    known_powers.insert("Strength".to_string());
    known_powers.insert("BGVulnerable".to_string());

    let mut all_seen = BTreeSet::new();
    all_seen.extend(all_player_powers.iter().cloned());
    all_seen.extend(all_monster_powers.iter().cloned());

    let unseen: Vec<&String> = known_powers.difference(&all_seen).collect();

    eprintln!(
        "=== Power coverage ({} games, {} per kind/encounter, step_limit={}) ===",
        results.len(),
        games_per_kind,
        step_limit
    );
    eprintln!(
        "Player powers seen ({}): {:?}",
        all_player_powers.len(),
        all_player_powers
    );
    eprintln!(
        "Monster powers seen ({}): {:?}",
        all_monster_powers.len(),
        all_monster_powers
    );
    eprintln!("Known powers never seen ({}): {:?}", unseen.len(), unseen);
    print_event_coverage(&results, 2, event_db::act2_event_ids());
    print_event_coverage(&results, 3, event_db::act3_event_ids());
    print_event_coverage(&results, 4, event_db::act4_event_ids());
    print_key_coverage(&results);
}
