use crate::encounter_db::{self, EncounterPool};
use crate::map::{ActMap, MapNode, MapNodeKind, SpareEncounters};
use crate::rng::Rng;

pub const COLS: usize = 7;

/// One fixed board-game map layout (rows listed top-to-bottom: index 0 = boss row,
/// last index = row 0 start node). Reversed during generation so row 0 = bottom.
struct MapLayout {
    rows: &'static [&'static str],
    /// Connections: (source "row-col", destinations ["row-col", ...]).
    /// Includes the 4 rest->boss edges (`rest_row-{1,2,4,5}` -> `boss_row-3`) that
    /// Java lists in both `connections` and its trailing boss-edge loop (deduplicated
    /// here so each rest node has a single edge to the boss).
    connections: &'static [(&'static str, &'static [&'static str])],
}

/// Per-act map specification driving `generate_act_map`.
struct ActMapSpec {
    layouts: &'static [MapLayout],
    /// Encounter/event pool providers. `weak_pool` is empty for Acts 2 and 3
    /// (`generateWeakEnemies(0)` in `BGTheCity.java:204` and `BGTheBeyond.java:150`).
    weak_pool: fn() -> Vec<&'static str>,
    strong_pool: fn() -> Vec<&'static str>,
    elite_pool: fn() -> Vec<&'static str>,
    boss_pool: fn() -> Vec<&'static str>,
    event_pool: fn() -> Vec<&'static str>,
}

// ── Act 1: Exordium (`dungeons/BGExordium.java`, 13 rows, 2 layouts) ──

static ACT1_LAYOUT_A_ROWS: &[&str] = &[
    "...B...",
    ".RR.RR.",
    "D.$.D.?",
    "L.M.?.L",
    ".D..L.D",
    "M.?.D.M",
    "T..T.T.",
    ".L..L.D",
    "D.M.D.L",
    "M.L.?.?",
    "?..M..M",
    ".?.?.?.",
    "...M...",
];

static ACT1_LAYOUT_B_ROWS: &[&str] = &[
    "...B...",
    ".RR.RR.",
    "?.D.D.?",
    "E.L.?.D",
    "L.?.L.L",
    ".M.D.D.",
    ".T.TT.T",
    "?.D.M.D",
    "D.M.L.L",
    "$.L.?.M",
    "M..M..?",
    ".?.?.?.",
    "...M...",
];

static ACT1_CONNECTIONS_A: &[(&str, &[&str])] = &[
    ("0-3", &["1-1", "1-3", "1-5"]),
    ("1-1", &["2-0"]),
    ("1-3", &["2-3"]),
    ("1-5", &["2-6"]),
    ("2-0", &["3-0"]),
    ("2-3", &["3-2"]),
    ("2-3", &["3-4"]),
    ("2-6", &["3-6"]),
    ("3-0", &["4-0", "4-2"]),
    ("3-2", &["4-2", "4-4"]),
    ("3-4", &["4-4"]),
    ("3-6", &["4-6"]),
    ("4-0", &["5-1"]),
    ("4-2", &["5-4"]),
    ("4-4", &["5-4"]),
    ("4-6", &["5-6"]),
    ("5-1", &["6-0", "6-3"]),
    ("5-4", &["6-3", "6-5"]),
    ("5-6", &["6-5"]),
    ("6-0", &["7-0"]),
    ("6-3", &["7-2", "7-4"]),
    ("6-5", &["7-4", "7-6"]),
    ("7-0", &["8-1"]),
    ("7-2", &["8-1"]),
    ("7-4", &["8-4"]),
    ("7-6", &["8-6"]),
    ("8-1", &["9-0", "9-2"]),
    ("8-4", &["9-2", "9-4"]),
    ("8-6", &["9-6"]),
    ("9-0", &["10-0"]),
    ("9-2", &["10-2"]),
    ("9-4", &["10-4"]),
    ("9-6", &["10-4", "10-6"]),
    ("10-0", &["11-1"]),
    ("10-2", &["11-2"]),
    ("10-4", &["11-4"]),
    ("10-6", &["11-5"]),
    ("11-1", &["12-3"]),
    ("11-2", &["12-3"]),
    ("11-4", &["12-3"]),
    ("11-5", &["12-3"]),
];

static ACT1_CONNECTIONS_B: &[(&str, &[&str])] = &[
    ("0-3", &["1-1", "1-3", "1-5"]),
    ("1-1", &["2-0"]),
    ("1-3", &["2-3"]),
    ("1-5", &["2-6"]),
    ("2-0", &["3-0", "3-2"]),
    ("2-3", &["3-2", "3-4"]),
    ("2-6", &["3-6"]),
    ("3-0", &["4-0"]),
    ("3-2", &["4-2"]),
    ("3-4", &["4-4"]),
    ("3-6", &["4-6"]),
    ("4-0", &["5-0"]),
    ("4-2", &["5-0", "5-2"]),
    ("4-4", &["5-2", "5-4"]),
    ("4-6", &["5-4", "5-6"]),
    ("5-0", &["6-1"]),
    ("5-2", &["6-1"]),
    ("5-4", &["6-3", "6-4"]),
    ("5-6", &["6-6"]),
    ("6-1", &["7-1", "7-3"]),
    ("6-3", &["7-3"]),
    ("6-4", &["7-5"]),
    ("6-6", &["7-5"]),
    ("7-1", &["8-0", "8-2"]),
    ("7-3", &["8-2", "8-4"]),
    ("7-5", &["8-4", "8-6"]),
    ("8-0", &["9-0"]),
    ("8-2", &["9-2"]),
    ("8-4", &["9-4"]),
    ("8-6", &["9-6"]),
    ("9-0", &["10-0"]),
    ("9-2", &["10-2", "10-4"]),
    ("9-4", &["10-4"]),
    ("9-6", &["10-6"]),
    ("10-0", &["11-1"]),
    ("10-2", &["11-2"]),
    ("10-4", &["11-4"]),
    ("10-6", &["11-5"]),
    ("11-1", &["12-3"]),
    ("11-2", &["12-3"]),
    ("11-4", &["12-3"]),
    ("11-5", &["12-3"]),
];

static ACT1_LAYOUTS: &[MapLayout] = &[
    MapLayout { rows: ACT1_LAYOUT_A_ROWS, connections: ACT1_CONNECTIONS_A },
    MapLayout { rows: ACT1_LAYOUT_B_ROWS, connections: ACT1_CONNECTIONS_B },
];

// ── Act 2: The City (`dungeons/BGTheCity.java:351-413`, 10 rows, 1 layout) ──

static ACT2_LAYOUT_ROWS: &[&str] = &[
    "...B...",
    ".RR.RR.",
    "D.M.?.E",
    "?.L.?.?",
    "DD.D.LL",
    "L.L.D.D",
    "D.D.M.L",
    ".$.L.M.",
    ".M.?.?.",
    "...M...",
];

static ACT2_CONNECTIONS: &[(&str, &[&str])] = &[
    ("0-3", &["1-1", "1-3", "1-5"]),
    ("1-1", &["2-1"]),
    ("1-3", &["2-3"]),
    ("1-5", &["2-5"]),
    ("2-1", &["3-0"]),
    ("2-3", &["3-2", "3-4"]),
    ("2-5", &["3-4", "3-6"]),
    ("3-0", &["4-0", "4-2"]),
    ("3-2", &["4-2"]),
    ("3-4", &["4-2", "4-4"]),
    ("3-6", &["4-6"]),
    ("4-0", &["5-0", "5-1"]),
    ("4-2", &["5-1", "5-3"]),
    ("4-4", &["5-5"]),
    ("4-6", &["5-5", "5-6"]),
    ("5-0", &["6-0"]),
    ("5-1", &["6-2"]),
    ("5-3", &["6-2", "6-4"]),
    ("5-5", &["6-4"]),
    ("5-6", &["6-6"]),
    ("6-0", &["7-0"]),
    ("6-2", &["7-0", "7-2"]),
    ("6-4", &["7-4", "7-6"]),
    ("6-6", &["7-6"]),
    ("7-0", &["8-1"]),
    ("7-2", &["8-2"]),
    ("7-4", &["8-4"]),
    ("7-6", &["8-5"]),
    ("8-1", &["9-3"]),
    ("8-2", &["9-3"]),
    ("8-4", &["9-3"]),
    ("8-5", &["9-3"]),
];

static ACT2_LAYOUTS: &[MapLayout] = &[
    MapLayout { rows: ACT2_LAYOUT_ROWS, connections: ACT2_CONNECTIONS },
];

// ── Act 3: The Beyond (`dungeons/BGTheBeyond.java:296-354`, 9 rows, 1 layout) ──

static ACT3_LAYOUT_ROWS: &[&str] = &[
    "...B...",
    ".RR.RR.",
    "D.D.$D.",
    ".LL.L.?",
    "D.MDD.D",
    "?D.?.LL",
    ".L.L.M.",
    ".?.M.?.",
    "...M...",
];

static ACT3_CONNECTIONS: &[(&str, &[&str])] = &[
    ("0-3", &["1-1", "1-3", "1-5"]),
    ("1-1", &["2-1"]),
    ("1-3", &["2-3"]),
    ("1-5", &["2-5"]),
    ("2-1", &["3-0", "3-1", "3-3"]),
    ("2-3", &["3-3"]),
    ("2-5", &["3-5", "3-6"]),
    ("3-0", &["4-0"]),
    ("3-1", &["4-2"]),
    ("3-3", &["4-2", "4-3"]),
    ("3-5", &["4-3", "4-4"]),
    ("3-6", &["4-6"]),
    ("4-0", &["5-1"]),
    ("4-2", &["5-1"]),
    ("4-3", &["5-2", "5-4"]),
    ("4-4", &["5-4"]),
    ("4-6", &["5-6"]),
    ("5-1", &["6-0", "6-2"]),
    ("5-2", &["6-2"]),
    ("5-4", &["6-4", "6-5"]),
    ("5-6", &["6-5"]),
    ("6-0", &["7-1"]),
    ("6-2", &["7-2"]),
    ("6-4", &["7-4"]),
    ("6-5", &["7-5"]),
    ("7-1", &["8-3"]),
    ("7-2", &["8-3"]),
    ("7-4", &["8-3"]),
    ("7-5", &["8-3"]),
];

static ACT3_LAYOUTS: &[MapLayout] = &[
    MapLayout { rows: ACT3_LAYOUT_ROWS, connections: ACT3_CONNECTIONS },
];

// ── Act 4: The Ending (`dungeons/BGTheEnding.java`, `generateSpecialMap`, below Ascension 11) ──
//
// The mod's fifth row is the room the run ends in, which has no edge to it.

static ACT4_LAYOUT_ROWS: &[&str] = &[
    "...B...",
    "...?...",
    "...$...",
    "...R...",
];

static ACT4_CONNECTIONS: &[(&str, &[&str])] = &[
    ("0-3", &["1-3"]),
    ("1-3", &["2-3"]),
    ("2-3", &["3-3"]),
];

static ACT4_LAYOUTS: &[MapLayout] = &[
    MapLayout { rows: ACT4_LAYOUT_ROWS, connections: ACT4_CONNECTIONS },
];

// ── Per-act encounter/event pool providers ──
//
// Weak pools are intentionally empty for Acts 2 and 3 (`generateWeakEnemies(0)`).

fn no_weak_pool() -> Vec<&'static str> { Vec::new() }
fn act1_weak_pool() -> Vec<&'static str> { encounter_db::encounter_pool(1, EncounterPool::Weak) }
fn act1_strong_pool() -> Vec<&'static str> { encounter_db::encounter_pool(1, EncounterPool::Strong) }
fn act1_elite_pool() -> Vec<&'static str> { encounter_db::encounter_pool(1, EncounterPool::Elite) }
fn act1_boss_pool() -> Vec<&'static str> { encounter_db::encounter_pool(1, EncounterPool::Boss) }
fn act1_event_pool() -> Vec<&'static str> { crate::event_db::act1_event_ids() }

fn act2_strong_pool() -> Vec<&'static str> { encounter_db::encounter_pool(2, EncounterPool::Strong) }
fn act2_elite_pool() -> Vec<&'static str> { encounter_db::encounter_pool(2, EncounterPool::Elite) }
fn act2_boss_pool() -> Vec<&'static str> { encounter_db::encounter_pool(2, EncounterPool::Boss) }

fn act2_event_pool() -> Vec<&'static str> { crate::event_db::act2_event_ids() }

fn act3_strong_pool() -> Vec<&'static str> { encounter_db::encounter_pool(3, EncounterPool::Strong) }
fn act3_elite_pool() -> Vec<&'static str> { encounter_db::encounter_pool(3, EncounterPool::Elite) }
fn act3_boss_pool() -> Vec<&'static str> { encounter_db::encounter_pool(3, EncounterPool::Boss) }
fn act3_event_pool() -> Vec<&'static str> { crate::event_db::act3_event_ids() }

fn act4_strong_pool() -> Vec<&'static str> { encounter_db::encounter_pool(4, EncounterPool::Strong) }
fn act4_elite_pool() -> Vec<&'static str> { encounter_db::encounter_pool(4, EncounterPool::Elite) }
fn act4_boss_pool() -> Vec<&'static str> { encounter_db::encounter_pool(4, EncounterPool::Boss) }
fn act4_event_pool() -> Vec<&'static str> { crate::event_db::act4_event_ids() }

static ACT_SPECS: [(u8, ActMapSpec); 4] = [
    (1, ActMapSpec {
        layouts: ACT1_LAYOUTS,
        weak_pool: act1_weak_pool,
        strong_pool: act1_strong_pool,
        elite_pool: act1_elite_pool,
        boss_pool: act1_boss_pool,
        event_pool: act1_event_pool,
    }),
    (2, ActMapSpec {
        layouts: ACT2_LAYOUTS,
        weak_pool: no_weak_pool,
        strong_pool: act2_strong_pool,
        elite_pool: act2_elite_pool,
        boss_pool: act2_boss_pool,
        event_pool: act2_event_pool,
    }),
    (3, ActMapSpec {
        layouts: ACT3_LAYOUTS,
        weak_pool: no_weak_pool,
        strong_pool: act3_strong_pool,
        elite_pool: act3_elite_pool,
        boss_pool: act3_boss_pool,
        event_pool: act3_event_pool,
    }),
    (4, ActMapSpec {
        layouts: ACT4_LAYOUTS,
        weak_pool: no_weak_pool,
        strong_pool: act4_strong_pool,
        elite_pool: act4_elite_pool,
        boss_pool: act4_boss_pool,
        event_pool: act4_event_pool,
    }),
];

fn spec_for_act(act: u8) -> &'static ActMapSpec {
    ACT_SPECS
        .iter()
        .find(|(a, _)| *a == act)
        .map(|(_, spec)| spec)
        .unwrap_or_else(|| panic!("unsupported act {act}; only acts 1..=4 exist"))
}

/// The map symbol of the elite with the Emerald Key.
const EMERALD_ELITE: char = 'É';
/// Dark token pool for A0. Same in Acts 1 to 3.
const DARK_TOKENS: &[char] = &['E', 'E', 'E', 'M', 'M', 'M', '?', '?'];
/// `DARK_TOKENS` while the Emerald Key can still be gained (`shuffleMapTokens`).
const DARK_TOKENS_WITH_EMERALD: &[char] = &['E', 'E', 'E', EMERALD_ELITE, 'M', 'M', '?', '?'];
/// Light token pool for A0. Same in Acts 1 to 3.
const LIGHT_TOKENS: &[char] = &['M', '?', '$', '$', 'R', 'R', 'R'];

fn parse_coord(s: &str) -> (usize, usize) {
    let mut parts = s.split('-');
    let row: usize = parts.next().unwrap().parse().unwrap();
    let col: usize = parts.next().unwrap().parse().unwrap();
    (row, col)
}

fn node_index(row: usize, col: usize) -> usize {
    row * COLS + col
}

fn symbol_to_kind(ch: char) -> Option<MapNodeKind> {
    match ch {
        'M' => Some(MapNodeKind::Monster),
        'E' | EMERALD_ELITE => Some(MapNodeKind::Elite),
        'B' => Some(MapNodeKind::Boss),
        'R' => Some(MapNodeKind::Rest),
        '$' => Some(MapNodeKind::Shop),
        '?' => Some(MapNodeKind::Event),
        'T' => Some(MapNodeKind::Treasure),
        _ => None,
    }
}

/// Generate the board game map for `act` (1 to 4), without an Emerald Key.
/// Returns an ActMap laid out in a 7×rows grid, and the index of the starting node.
pub fn generate_act_map(act: u8, rng: &mut Rng) -> (ActMap, usize) {
    generate_act_map_with_key(act, false, rng)
}

/// `generate_act_map`, where one of the elites has the Emerald Key if `emerald_key`.
pub fn generate_act_map_with_key(act: u8, emerald_key: bool, rng: &mut Rng) -> (ActMap, usize) {
    let spec = spec_for_act(act);

    // Pick layout (a one-layout act makes no layout roll).
    let layout = if spec.layouts.len() == 1 {
        &spec.layouts[0]
    } else {
        let idx = (rng.roll_die(spec.layouts.len() as u8) - 1) as usize;
        &spec.layouts[idx]
    };

    let rows = layout.rows.len();

    // Shuffle token pools (rebuilt fresh for each act).
    let mut dark_tokens: Vec<char> = if emerald_key { DARK_TOKENS_WITH_EMERALD } else { DARK_TOKENS }.to_vec();
    let mut light_tokens: Vec<char> = LIGHT_TOKENS.to_vec();
    rng.shuffle(&mut dark_tokens);
    rng.shuffle(&mut light_tokens);
    let mut dark_iter = dark_tokens.into_iter();
    let mut light_iter = light_tokens.into_iter();

    // Build nodes — layout is top-to-bottom, reverse to make row 0 = bottom.
    let mut nodes: Vec<MapNode> = Vec::with_capacity(rows * COLS);
    let mut emerald_node = None;
    for row in 0..rows {
        let layout_row = rows - 1 - row;
        let line = layout.rows[layout_row];
        for (col, ch) in line.chars().enumerate() {
            let resolved = match ch {
                'D' => dark_iter.next().unwrap_or('M'),
                'L' => light_iter.next().unwrap_or('M'),
                other => other,
            };
            let kind = symbol_to_kind(resolved).unwrap_or(MapNodeKind::Unknown);
            if resolved == EMERALD_ELITE {
                emerald_node = Some(nodes.len());
            }
            nodes.push(MapNode {
                x: col as u8,
                y: row as u8,
                kind,
                edges: vec![],
                encounter: None,
                seed: rng.derive_seed(),
            });
        }
    }

    // Build edges from connections.
    for (src_str, dst_strs) in layout.connections {
        let (src_row, src_col) = parse_coord(src_str);
        let src_idx = node_index(src_row, src_col);
        for dst_str in *dst_strs {
            let (dst_row, dst_col) = parse_coord(dst_str);
            let dst_idx = node_index(dst_row, dst_col);
            nodes[src_idx].edges.push(dst_idx);
        }
    }

    // Assign encounters and events from per-act pools.
    let mut weak_pool = (spec.weak_pool)();
    let mut strong_pool = (spec.strong_pool)();
    let mut elite_pool = (spec.elite_pool)();
    let mut boss_pool = (spec.boss_pool)();
    rng.shuffle(&mut weak_pool);
    rng.shuffle(&mut strong_pool);
    rng.shuffle(&mut elite_pool);
    rng.shuffle(&mut boss_pool);

    let mut event_pool = (spec.event_pool)();
    rng.shuffle(&mut event_pool);

    let mut weak_iter = weak_pool.into_iter();
    let mut strong_iter = strong_pool.into_iter().cycle();
    let mut elite_iter = elite_pool.into_iter().cycle();
    let mut boss_iter = boss_pool.into_iter().cycle();
    let mut event_iter = event_pool.into_iter().cycle();
    let mut first_monster = true;

    for node in &mut nodes {
        if node.kind == MapNodeKind::Unknown {
            continue;
        }
        node.encounter = match node.kind {
            MapNodeKind::Monster => {
                if first_monster {
                    first_monster = false;
                    weak_iter.next().or_else(|| strong_iter.next()).map(str::to_string)
                } else {
                    Some(strong_iter.next().unwrap().to_string())
                }
            }
            MapNodeKind::Elite => Some(elite_iter.next().unwrap().to_string()),
            MapNodeKind::Boss => Some(boss_iter.next().unwrap().to_string()),
            MapNodeKind::Event => Some(event_iter.next().unwrap().to_string()),
            _ => None,
        };
    }

    // The pools repeat once they run out, so the spare elite can be one that is also on the
    // map (Act 2 has 3 elites for 4 elite nodes). No RNG is used here: maps must not change.
    let spares = SpareEncounters {
        hallway: strong_iter.next().map(str::to_string),
        elite: elite_iter.next().map(str::to_string),
    };

    let start_node = node_index(0, 3); // Row 0, col 3 — the first monster (Act 4: the rest site)
    (ActMap { emerald_node, ..ActMap::with_spares(nodes, spares) }, start_node)
}

/// Generate the Act 1 board game map.
pub fn generate_act1_map(rng: &mut Rng) -> (ActMap, usize) {
    generate_act_map(1, rng)
}
