use serde::{Deserialize, Serialize};

use crate::effects::{Effect, EffectTarget, Pile};
use crate::static_data::{self, StaticBytes};

/// A single monster move (one entry in the move table).
#[derive(Debug, Clone)]
pub struct MonsterMove {
    pub name: &'static str,
    /// Effects use the same Effect enum as cards. At execution time:
    /// - Damage(n): calculated with monster as attacker, player as defender,
    ///   then queued as DamageToPlayer
    /// - Block(n): applied to the monster
    /// - ApplyPower with _Self: applied to the monster
    /// - ApplyPower with Player: applied to the player (`TargetEnemy` is for the player's
    ///   cards; here it would be the monster itself)
    pub effects: &'static [Effect],
}

/// Triggers that can override a state machine transition.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SmTrigger {
    /// When this monster's block reaches 0 from damage, transition to next_state.
    OnBlockBreak { next_state: u8 },
}

/// A single state in a monster state machine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SmState {
    pub move_index: u8,
    pub next_state: u8,
    /// Triggers that can override next_state while in this state.
    #[serde(deserialize_with = "static_data::slice")]
    pub triggers: &'static [SmTrigger],
}

/// How a monster selects its next move.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum MovePattern {
    /// Die roll mapping: 1-3 → indices[0], 4-6 → indices[1]
    DieRoll2([u8; 2]),
    /// Die roll mapping: 1-2 → indices[0], 3-4 → indices[1], 5-6 → indices[2]
    DieRoll3([u8; 3]),
    /// First turn uses `first`, all subsequent turns use `repeat`.
    FirstThenRepeat { first: u8, repeat: u8 },
    /// Always the same move.
    Fixed(u8),
    /// Cycle through a fixed sequence of move indices, repeating from the start.
    Sequence(#[serde(deserialize_with = "static_data::slice")] StaticBytes),
    /// State machine: each state maps to a move index and a default next state.
    /// The monster's `move_index` field tracks the current state.
    StateMachine {
        #[serde(deserialize_with = "static_data::slice")]
        states: &'static [SmState],
    },
    /// Like DieRoll3, with the move order dealt without replacement from a per-run deck
    /// (`GameState.move_order_decks`, matching `BGExordium.getSummon*` and later-act
    /// `getSummon*` decks). Only appears in `monster_db`; instances hold the dealt `DieRoll3`.
    DieRoll3Pool(#[serde(deserialize_with = "static_data::slice")] &'static [[u8; 3]]),
    /// `DieRoll3Pool` for two-way orders; instances hold the dealt `DieRoll2`.
    DieRoll2Pool(#[serde(deserialize_with = "static_data::slice")] &'static [[u8; 2]]),
    /// Die roll mapping with one move per face: n → indices[n - 1].
    DieRoll6([u8; 6]),
    /// `first` on the first turn whatever the roll, then `DieRoll2(rest)`.
    FirstThenDieRoll2 { first: u8, rest: [u8; 2] },
}

const MOVE_ORDER_DECK_SALT: u64 = 0x4D4F_5645_4445_434B;

fn encode_order<const N: usize>(order: &[u8; N]) -> String {
    order.map(|i| i.to_string()).join(",")
}

fn decode_order<const N: usize>(s: &str) -> [u8; N] {
    let mut parts = s.split(',');
    std::array::from_fn(|_| parts.next().and_then(|p| p.parse().ok()).unwrap_or(0))
}

/// Per-run draw-without-replacement move-order decks for every monster whose
/// `MonsterInfo.pattern` is a pool (`BGExordium.getSummon*`, `BGTheCity.getSummon*`,
/// `BGTheBeyond.getSummon*`). Carries over across fights and acts, refilling and
/// reshuffling only when empty.
///
/// Decks and refill RNGs are partitioned by act (mirroring the per-act dungeon classes that
/// own these pools in the mod) so adding later-act decks never perturbs earlier-act shuffles
/// or refills.
///
/// Note: In the mod, these pools are static fields on the dungeon classes and survive
/// into the next run. We intentionally ignore that bug and start every new run with
/// full decks.
#[derive(Debug, Clone)]
pub struct MoveOrderDecks {
    /// One `Pool` per `(act, deck_order, monster_id)` with a pool pattern. Sorted (`BTreeMap`)
    /// so `determinize` iterates decks in a deterministic order without later-added decks
    /// perturbing earlier decks' RNG streams.
    decks: std::collections::BTreeMap<(u8, u8, &'static str), crate::pool::Pool>,
    /// Per-act RNG used to shuffle and refill that act's decks; reseeded by `determinize`.
    rngs: std::collections::BTreeMap<u8, crate::rng::Rng>,
}

impl MoveOrderDecks {
    fn act_rng_seed(seed: u64, act: u8) -> u64 {
        seed.wrapping_add(MOVE_ORDER_DECK_SALT)
            .wrapping_add((act.saturating_sub(1)) as u64)
    }

    /// Build full move-order decks for every pool-based monster in `MONSTERS`,
    /// shuffled from `seed`.
    pub fn new(seed: u64) -> Self {
        let mut rngs = std::collections::BTreeMap::new();
        let mut decks = std::collections::BTreeMap::new();
        for info in MONSTERS {
            if let Some(items) = Self::full_deck(info.pattern) {
                let rng = rngs
                    .entry(info.act)
                    .or_insert_with(|| crate::rng::Rng::from_seed(Self::act_rng_seed(seed, info.act)));
                decks.insert((info.act, info.deck_order, info.id), Self::build_full_pool(items, rng));
            }
        }
        Self { decks, rngs }
    }

    /// Every order in a pool pattern's deck, or `None` for other patterns.
    fn full_deck(pattern: MovePattern) -> Option<Vec<String>> {
        match pattern {
            MovePattern::DieRoll3Pool(orders) => Some(orders.iter().map(encode_order).collect()),
            MovePattern::DieRoll2Pool(orders) => Some(orders.iter().map(encode_order).collect()),
            _ => None,
        }
    }

    fn build_full_pool(mut items: Vec<String>, rng: &mut crate::rng::Rng) -> crate::pool::Pool {
        rng.shuffle(&mut items);
        crate::pool::Pool::ordered(items)
    }

    /// Reshuffle the remaining cards in every deck and reseed each act's refill RNG.
    /// Which cards remain is preserved (including duplicates); their order is hidden.
    pub fn determinize(&mut self, seed: u64) {
        self.rngs.clear();
        for (&(act, _, _), pool) in &mut self.decks {
            let rng = self
                .rngs
                .entry(act)
                .or_insert_with(|| crate::rng::Rng::from_seed(Self::act_rng_seed(seed, act)));
            if pool.is_ordered() {
                pool.shuffle(&mut |items| rng.shuffle(items));
            } else {
                pool.determinize(&mut |items| rng.shuffle(items));
            }
        }
    }

    /// Resolve `info.pattern` to a concrete `MovePattern` for a new monster instance.
    /// Pool patterns deal without replacement from `info.id`'s deck, refilling and
    /// reshuffling only when empty. Other patterns are returned unchanged.
    pub fn draw(&mut self, info: &MonsterInfo) -> MovePattern {
        let Some(orders) = Self::full_deck(info.pattern) else {
            return info.pattern;
        };
        if orders.is_empty() {
            return MovePattern::Fixed(0);
        }
        let rng = self
            .rngs
            .entry(info.act)
            .or_insert_with(|| crate::rng::Rng::from_seed(Self::act_rng_seed(0, info.act)));
        let deck = self
            .decks
            .entry((info.act, info.deck_order, info.id))
            .or_insert_with(|| Self::build_full_pool(orders.clone(), rng));
        let card = match deck.draw_without_replacement() {
            Some(c) => c,
            None => {
                *deck = Self::build_full_pool(orders, rng);
                deck.draw_without_replacement().expect("non-empty refilled deck")
            }
        };
        match info.pattern {
            MovePattern::DieRoll2Pool(_) => MovePattern::DieRoll2(decode_order(&card)),
            _ => MovePattern::DieRoll3(decode_order(&card)),
        }
    }

    /// Remaining move orders in `monster_id`'s deck (in current draw order), if it uses a pool.
    pub fn remaining_orders(&self, monster_id: &str) -> Option<Vec<[u8; 3]>> {
        self.remaining(monster_id)
    }

    /// `remaining_orders` for a monster with two-way orders (`DieRoll2Pool`).
    pub fn remaining_orders_2(&self, monster_id: &str) -> Option<Vec<[u8; 2]>> {
        self.remaining(monster_id)
    }

    fn remaining<const N: usize>(&self, monster_id: &str) -> Option<Vec<[u8; N]>> {
        self.decks
            .iter()
            .find(|&(&(_, _, id), _)| id == monster_id)
            .map(|(_, pool)| pool.contents().into_iter().map(decode_order).collect())
    }
}

impl Default for MoveOrderDecks {
    fn default() -> Self {
        Self::new(0)
    }
}

impl MovePattern {
    /// Whether a monster with this pattern takes its move from the die roll (the mod's
    /// `DieControlledMoves`).
    pub fn is_die_controlled(&self) -> bool {
        matches!(
            self,
            MovePattern::DieRoll2(_)
                | MovePattern::DieRoll3(_)
                | MovePattern::DieRoll6(_)
                | MovePattern::FirstThenDieRoll2 { .. }
        )
    }

    /// Notify the state machine that block was broken. Returns the new state
    /// if a trigger fired, or None if no transition occurred.
    pub fn on_block_broken(&self, current_state: u8) -> Option<u8> {
        if let MovePattern::StateMachine { states, .. } = self {
            if let Some(state) = states.get(current_state as usize) {
                for trigger in state.triggers {
                    match trigger {
                        SmTrigger::OnBlockBreak { next_state } => return Some(*next_state),
                    }
                }
            }
        }
        None
    }
}

impl Default for MovePattern {
    fn default() -> Self {
        MovePattern::Fixed(0)
    }
}

/// Condition for a monster's lethal response to trigger when reaching 0 HP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LethalCondition {
    /// Always triggers (subject to `once`).
    Always,
    /// Triggers only while another monster with the same `id` is `Alive` (neither `Dead`
    /// nor `HalfDead`). When this fails, this monster and all `HalfDead` monsters of the
    /// same `id` die for real (`BGDarkling.damage`).
    WhileOtherAliveSameId,
}

/// State behavior when a monster's lethal response triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LethalMode {
    /// Transitions to `MonsterState::HalfDead` (not targetable; combat doesn't end;
    /// takes its turn using whatever move is set). Used by Slime Boss, Awakened One, Darkling.
    HalfDead,
    /// Stays `MonsterState::Alive` (targetable) at 0 HP with `cannot_lose = true` until
    /// `Effect::ClearMonsterCannotLose` resolves. Further hits while at 0 HP do nothing
    /// and must not kill it (`cannotLose` until `CanLoseAction`). Used by Champ, Time Eater.
    StillUp,
}

/// What happens when a monster reaches 0 HP instead of dying immediately.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LethalResponse {
    pub condition: LethalCondition,
    /// If true, fires at most once per monster instance; a second lethal hit kills normally.
    pub once: bool,
    pub mode: LethalMode,
    /// Whether all powers on the monster are cleared when the response triggers
    /// (`BGAwakenedOne.damage`, `BGDarkling.damage`).
    pub clears_powers: bool,
    /// Whether reaching 0 HP via this response counts as a kill for Feed (`BGFeedAction`:
    /// true for Darkling, Awakened One, Champ, Time Eater; false for Slime Boss).
    pub counts_as_kill: bool,
    /// Effects queued (targeting this monster) when the response triggers.
    pub effects: &'static [Effect],
}

/// Static definition of a monster type.
pub struct MonsterInfo {
    pub id: &'static str,
    /// Act that owns this monster (and any move-order pool it draws from: 1 = BGExordium,
    /// 2 = BGTheCity, 3 = BGTheBeyond).
    pub act: u8,
    /// Ordering tier within `act` for `MoveOrderDecks::determinize` so later-added decks
    /// sort after earlier ones instead of shifting earlier decks' RNG streams.
    pub deck_order: u8,
    pub moves: &'static [MonsterMove],
    pub pattern: MovePattern,
    /// Effects applied at the start of combat (pre-battle).
    pub starting_effects: &'static [Effect],
    /// Optional response when this monster reaches 0 HP instead of dying normally.
    pub lethal_response: Option<LethalResponse>,
    /// Effects queued to the front (`addToTop`) when the die selects a given move index
    /// (`BGSnecko.dieMove`). Pairs of `(move_index, effects)`.
    pub die_select_effects: &'static [(u8, &'static [Effect])],
    /// Effects queued (targeting this living monster) when another monster with the
    /// given `ally_id` dies (`BGHealer.die` -> `BGCenturion.furyBuff`). Pairs of `(ally_id, effects)`.
    pub on_ally_death: &'static [(&'static str, &'static [Effect])],
    /// Effects queued (targeting this monster) at the end of each round it spends `HalfDead`,
    /// after the powers' `EndOfRound` effects (`BGDarkling.regrowthCheck`).
    pub half_dead_end_of_round: &'static [Effect],
    /// Effects queued to the front (`addToTop`) when this monster dies from damage, not counting
    /// a `lethal_response` (`BGAwakenedOne.damage`).
    pub on_killed: &'static [Effect],
    /// Pairs of `(move_index, hits)` for moves whose intent shows a different number of hits
    /// than they deal. Anything that counts the intent's hits (Flame Barrier) uses these.
    pub intent_hits: &'static [(u8, u8)],
}

impl MonsterInfo {
    pub const DEFAULT: Self = Self {
        id: "",
        act: 1,
        deck_order: 0,
        moves: &[],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[],
        lethal_response: None,
        die_select_effects: &[],
        on_ally_death: &[],
        half_dead_end_of_round: &[],
        on_killed: &[],
        intent_hits: &[],
    };
}

// ── Monster definitions ──

static MONSTERS: &[MonsterInfo] = &[
    MonsterInfo {
        id: "BGSpikeSlime_S",
        moves: &[
            MonsterMove {
                name: "Tackle",
                effects: &[Effect::Damage(1)],
            },
        ],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGCultist",
        moves: &[
            // Move 0: Incantation (attack only — Ritual handles all Strength gain)
            MonsterMove {
                name: "Incantation",
                effects: &[Effect::Damage(1)],
            },
            // Move 1: Dark Strike (attack only — Ritual handles Strength gain)
            MonsterMove {
                name: "Dark Strike",
                effects: &[Effect::Damage(1)],
            },
        ],
        pattern: MovePattern::FirstThenRepeat { first: 0, repeat: 1 },
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Ritual", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGJawWorm",
        moves: &[
            // Move 0: Chomp (attack)
            MonsterMove {
                name: "Chomp",
                effects: &[Effect::Damage(3)],
            },
            // Move 1: Thrash (attack + block)
            MonsterMove {
                name: "Thrash",
                effects: &[
                    Effect::Damage(2),
                    Effect::MonsterBlock(1),
                ],
            },
            // Move 2: Bellow (block + Strength)
            MonsterMove {
                name: "Bellow",
                effects: &[
                    Effect::MonsterBlock(2),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            // Moves 3-4: the Medium Jaw Worm's stronger Chomp and Thrash
            MonsterMove {
                name: "Chomp",
                effects: &[Effect::Damage(4)],
            },
            MonsterMove {
                name: "Thrash",
                effects: &[
                    Effect::Damage(3),
                    Effect::MonsterBlock(1),
                ],
            },
            // Move 5: the Act 3 Jaw Worms' Bellow (they share moves 3-4 with the Medium one)
            MonsterMove {
                name: "Bellow",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                    Effect::MonsterBlock(3),
                ],
            },
        ],
        // The Easy Jaw Worm's behavior "sda": rolls 1-2 → Bellow, 3-4 → Thrash, 5-6 → Chomp.
        // Encounters set each Jaw Worm's own order (encounter_db).
        pattern: MovePattern::DieRoll3([2, 1, 0]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    // ── Phase 1: Die-controlled monsters ──
    MonsterInfo {
        id: "BGAcidSlime_M",
        moves: &[
            MonsterMove {
                name: "Corrosive Spit",
                effects: &[
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            MonsterMove {
                name: "Tackle",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Lick",
                effects: &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 }],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(ACID_SLIME_M_ORDERS),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSpikeSlime_M",
        moves: &[
            MonsterMove {
                name: "Flame Tackle",
                effects: &[
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 },
                ],
            },
            MonsterMove {
                name: "Lick",
                effects: &[
                    Effect::Damage(1),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            MonsterMove {
                name: "Tackle",
                effects: &[Effect::Damage(2)],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(SPIKE_SLIME_M_ORDERS),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGRedLouse",
        moves: &[
            MonsterMove {
                name: "Bite",
                effects: &[Effect::Damage(1)],
            },
            MonsterMove {
                name: "Strengthen",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 }],
            },
            MonsterMove {
                name: "Chomp",
                effects: &[Effect::Damage(2)],
            },
        ],
        // Behavior "S21" (Strengthen, Chomp, Bite); encounters set each Red Louse's order.
        pattern: MovePattern::DieRoll3([1, 2, 0]),
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGCurlUp", amount: 2 }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGGreenLouse",
        moves: &[
            MonsterMove {
                name: "Bite",
                effects: &[Effect::Damage(1)],
            },
            MonsterMove {
                name: "Spit Web",
                effects: &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 }],
            },
            MonsterMove {
                name: "Chomp",
                effects: &[Effect::Damage(2)],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(GREEN_LOUSE_ORDERS),
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGCurlUp", amount: 2 }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGFungiBeast",
        moves: &[
            MonsterMove {
                name: "Bite",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Grow",
                effects: &[
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            MonsterMove {
                name: "Strengthen",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 2 }],
            },
        ],
        // Behavior "21S" (Bite, Grow, Strengthen); encounters set each Fungi Beast's order.
        pattern: MovePattern::DieRoll3([0, 1, 2]),
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSporeCloud", amount: 1 }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGBlueSlaver",
        moves: &[
            MonsterMove {
                name: "Rake",
                effects: &[
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 },
                ],
            },
            MonsterMove {
                name: "Sweep",
                effects: &[Effect::Damage(3)],
            },
            MonsterMove {
                name: "Stab",
                effects: &[
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            // Move 3 ('2', BGBlueSlaver.java:100-104, 167-168): used by Act 2 "W2d".
            MonsterMove {
                name: "Sweep",
                effects: &[Effect::Damage(2)],
            },
            // Move 4 ('d', BGBlueSlaver.java:78-84, 161-162): used by Act 2 "W2d".
            MonsterMove {
                name: "Stab",
                effects: &[
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
        ],
        // Default "W3D" (Act 1); Act 2 Taskmaster overrides with "W2d" ([0, 3, 4]).
        pattern: MovePattern::DieRoll3([0, 1, 2]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGRedSlaver",
        moves: &[
            MonsterMove {
                name: "Entangle",
                // BGRedSlaver.takeTurn case 2 queues the Dazed before the damage.
                effects: &[
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                    Effect::Damage(2),
                ],
            },
            MonsterMove {
                name: "Scrape",
                effects: &[
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 },
                ],
            },
            MonsterMove {
                name: "Stab",
                effects: &[Effect::Damage(3)],
            },
        ],
        // Behavior "DV3": Entangle, Scrape, Stab
        pattern: MovePattern::DieRoll3([0, 1, 2]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    // ── Phase 2: Sequence/StateMachine/Escape monsters ──
    MonsterInfo {
        id: "BGGremlinNob",
        moves: &[
            MonsterMove {
                name: "Bellow",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGAnger", amount: 1 }],
            },
            MonsterMove {
                name: "Skull Bash",
                effects: &[Effect::Damage(3)],
            },
        ],
        pattern: MovePattern::FirstThenRepeat { first: 0, repeat: 1 },
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGLooter",
        moves: &[
            MonsterMove {
                name: "Mug",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Smoke Bomb",
                effects: &[
                    Effect::Damage(3),
                    Effect::MonsterBlock(1),
                ],
            },
            MonsterMove {
                name: "Escape",
                effects: &[Effect::StealGold(2), Effect::MonsterEscape],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGGremlinSneaky",
        moves: &[
            MonsterMove {
                name: "Puncture",
                effects: &[Effect::Damage(2)],
            },
        ],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGGremlinAngry",
        moves: &[
            MonsterMove {
                name: "Scratch",
                effects: &[Effect::Damage(1)],
            },
        ],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Angry", amount: 1 }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGGremlinFat",
        moves: &[
            MonsterMove {
                name: "Smash",
                effects: &[Effect::Damage(1)],
            },
        ],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGGremlinWizard",
        moves: &[
            MonsterMove {
                name: "Charging",
                effects: &[],
            },
            MonsterMove {
                name: "Ultimate Blast",
                effects: &[Effect::Damage(3)],
            },
        ],
        pattern: MovePattern::FirstThenRepeat { first: 0, repeat: 1 },
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSentry",
        moves: &[
            MonsterMove {
                name: "Daze",
                effects: &[Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 }],
            },
            MonsterMove {
                name: "Beam",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Beam",
                effects: &[Effect::Damage(3)],
            },
        ],
        // Each Sentry's order comes from its encounter (behaviors "3D", "D3", "2D").
        pattern: MovePattern::DieRoll2([2, 0]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGLagavulin",
        moves: &[
            // Move 0: Sleep (no effects — waking up)
            MonsterMove {
                name: "Sleep",
                effects: &[],
            },
            // Move 1: Strong Attack
            MonsterMove {
                name: "Strong Attack",
                effects: &[Effect::Damage(4)],
            },
            // Move 2: Siphon Soul — Weak(2) to player + Strength(1) to self
            MonsterMove {
                name: "Siphon Soul",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 2 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        // State machine: Sleep(0) → Attack(1) → Attack(2) → Debuff(3) → Attack(1) ...
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] }, // State 0: Sleep → state 1
                SmState { move_index: 1, next_state: 2, triggers: &[] }, // State 1: Attack → state 2
                SmState { move_index: 1, next_state: 3, triggers: &[] }, // State 2: Attack → state 3
                SmState { move_index: 2, next_state: 1, triggers: &[] }, // State 3: Debuff → state 1
            ],
        },
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    // ── Phase 3: Bosses ──
    MonsterInfo {
        id: "BGHexaghost",
        moves: &[
            // Phase 1: Sear — 1 dmg + 1 Burn
            MonsterMove {
                name: "Sear",
                effects: &[
                    Effect::Damage(1),
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 1 },
                ],
            },
            // Phase 2: Tackle — 2 dmg x2 + 1 Burn
            MonsterMove {
                name: "Tackle",
                effects: &[
                    Effect::Damage(2),
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 1 },
                ],
            },
            // Phase 3: Inflame — 2 Burns (no damage)
            MonsterMove {
                name: "Inflame",
                effects: &[
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 2 },
                ],
            },
            // Phase 4: Strengthen — 3 dmg + 5 block
            MonsterMove {
                name: "Strengthen",
                effects: &[
                    Effect::Damage(3),
                    Effect::MonsterBlock(5),
                ],
            },
            // Phase 5: Sear — 2 dmg + 1 Burn
            MonsterMove {
                name: "Sear",
                effects: &[
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 1 },
                ],
            },
            // Phase 6: Inferno — 3 dmg x2 + 2 Burns + Strength
            MonsterMove {
                name: "Inferno",
                effects: &[
                    Effect::Damage(3),
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 2 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2, 3, 4, 5]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGTheGuardian",
        moves: &[
            // Move 0: Whirlwind + Charge Up — 2 dmg + 5 block
            MonsterMove {
                name: "Whirlwind",
                effects: &[
                    Effect::Damage(2),
                    Effect::MonsterBlock(5),
                ],
            },
            // Move 1: Fierce Bash — 6 dmg
            MonsterMove {
                name: "Fierce Bash",
                effects: &[Effect::Damage(6)],
            },
            // Move 2: Close Up — apply Sharp Hide
            MonsterMove {
                name: "Close Up",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSharpHide", amount: 1 }],
            },
            // Move 3: Roll Attack — 2 dmg
            MonsterMove {
                name: "Roll Attack",
                effects: &[Effect::Damage(2)],
            },
            // Move 4: Twin Slam — 4 dmg + Strength, remove Sharp Hide
            MonsterMove {
                name: "Twin Slam",
                effects: &[
                    Effect::Damage(4),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSharpHide", amount: i16::MIN },
                ],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                // Attack Mode
                SmState { move_index: 0, next_state: 1, triggers: &[] },                                          // 0: Whirlwind → Fierce Bash
                SmState { move_index: 1, next_state: 0, triggers: &[SmTrigger::OnBlockBreak { next_state: 2 }] },  // 1: Fierce Bash → Whirlwind (or Close Up on block break)
                // Defensive Mode
                SmState { move_index: 2, next_state: 3, triggers: &[] },                                           // 2: Close Up → Roll Attack
                SmState { move_index: 3, next_state: 4, triggers: &[] },                                           // 3: Roll Attack → Twin Slam
                SmState { move_index: 4, next_state: 0, triggers: &[] },                                           // 4: Twin Slam → Whirlwind (back to Attack Mode)
            ],
        },
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSlimeBoss",
        moves: &[
            MonsterMove {
                name: "Sticky",
                effects: &[
                    Effect::AddCardToPile { card_id: "BGSlimed", pile: Pile::Discard, count: 3 },
                ],
            },
            MonsterMove {
                name: "Tackle",
                effects: &[
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "BGSlimed", pile: Pile::Discard, count: 2 },
                ],
            },
            MonsterMove {
                name: "Slam",
                effects: &[Effect::Damage(6)],
            },
            // Move 3: Split (chosen by lethal_response when Slime Boss reaches 0 HP; BGSlimeBoss.takeTurn case 4)
            MonsterMove {
                name: "Split",
                effects: &[
                    Effect::SpawnMonster { id: "BGAcidSlime_L_Split", hp: 12, x: Some(-385) },
                    Effect::SpawnMonster { id: "BGAcidSlime_M", hp: 5, x: Some(-132) },
                    Effect::SpawnMonster { id: "BGSpikeSlime_M", hp: 5, x: Some(120) },
                    Effect::MonsterEscape,
                ],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSplit", amount: 1 }],
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: false,
            mode: LethalMode::HalfDead,
            clears_powers: false,
            counts_as_kill: false,
            effects: &[Effect::SetMonsterMove(3)],
        }),
        ..MonsterInfo::DEFAULT
    },
    // The mod's BGAcidSlime_L has two versions, selected by its `hard` constructor flag.
    // Here they are separate monsters: BGAcidSlime_L (the Large Slime encounter) and
    // BGAcidSlime_L_Split (spawned by Slime Boss's split). Both are BGAcidSlime_L in the
    // live game; the split version is the one with 12 max HP.
    MonsterInfo {
        id: "BGAcidSlime_L",
        moves: &[
            MonsterMove {
                name: "Splash",
                effects: &[Effect::Damage(1)],
            },
            MonsterMove {
                name: "Wound",
                effects: &[
                    Effect::Damage(4),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            MonsterMove {
                name: "Summon",
                // BGAcidSlime_L.POSX = { -240, -80, 90, 280 }, slimesPerSpawn = 1 (BGAcidSlime_L.java:55, 182-191).
                effects: &[Effect::SummonIntoFreeSlots {
                    id: "BGAcidSlime_M",
                    hp: 5,
                    slots: &[-240, -80, 90, 280],
                    max: 1,
                }],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGAcidSlime_L_Split",
        moves: &[
            // '4', 'S', 'W' in the mod's behavior strings.
            MonsterMove {
                name: "Tackle",
                effects: &[Effect::Damage(4)],
            },
            MonsterMove {
                name: "Slime Tackle",
                effects: &[
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "BGSlimed", pile: Pile::Discard, count: 2 },
                ],
            },
            MonsterMove {
                name: "Lick",
                effects: &[
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 2 },
                ],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(ACID_SLIME_L_SPLIT_ORDERS),
        starting_effects: &[],
        ..MonsterInfo::DEFAULT
    },
    // ── Act 2: The City hallways ──
    MonsterInfo {
        id: "BGCenturion",
        act: 2,
        moves: &[
            // Move 0: Slash ('3', BGCenturion.java:70-76)
            MonsterMove {
                name: "Slash",
                effects: &[Effect::Damage(3)],
            },
            // Move 1: Protect ('B', BGCenturion.java:77-81): always blocks Healer (slot 1).
            MonsterMove {
                name: "Protect",
                effects: &[Effect::MonsterBlockById { monster_id: "BGHealer", amount: 3 }],
            },
            // Move 2: Fury (BGCenturion.java:82-88): single 3-damage hit used once Healer dies.
            MonsterMove {
                name: "Fury",
                effects: &[Effect::Damage(3)],
            },
        ],
        // Default behavior "B3" (Centurion A); encounters set each Centurion's order.
        pattern: MovePattern::DieRoll2([1, 0]),
        // BGHealer.die -> BGCenturion.furyBuff (BGCenturion.java:146-156): +1 Strength and
        // switch permanently to Fury (Move 2) immediately, including the current turn.
        on_ally_death: &[
            (
                "BGHealer",
                &[
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                    Effect::SetMonsterPattern(MovePattern::Fixed(2)),
                ],
            ),
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGHealer",
        act: 2,
        moves: &[
            // Move 0: Magic ('2', BGHealer.java:70-76): 2 damage, then 1 Weak.
            MonsterMove {
                name: "Magic",
                effects: &[
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 },
                ],
            },
            // Move 1: Heal ('H', BGHealer.java:78-87): heal every living monster by 3.
            MonsterMove {
                name: "Heal",
                effects: &[Effect::MonsterHealAll(3)],
            },
            // Move 2: Buff ('S', BGHealer.java:88-98): +1 Strength to every living monster.
            MonsterMove {
                name: "Buff",
                effects: &[Effect::ApplyPower { target: EffectTarget::AllEnemies, power_id: "Strength", amount: 1 }],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(HEALER_ORDERS),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGByrd",
        act: 2,
        moves: &[
            // Move 0: Peck ('1', BGByrd.java:90-97): 1 damage twice.
            MonsterMove {
                name: "Peck",
                effects: &[Effect::Damage(1), Effect::Damage(1)],
            },
            // Move 1: Swoop ('3', BGByrd.java:98-102): 3 damage.
            MonsterMove {
                name: "Swoop",
                effects: &[Effect::Damage(3)],
            },
            // Move 2: Caw ('S', BGByrd.java:103-107): +1 Strength.
            MonsterMove {
                name: "Caw",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 }],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(BYRD_ORDERS),
        // BGByrd.usePreBattleAction (BGByrd.java:83-85)
        starting_effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGFlight", amount: 1 }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGChosen",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGChosen.java:87-96): 1 damage + 1 Dazed on top of draw pile.
            MonsterMove {
                name: "Hex",
                effects: &[
                    Effect::Damage(1),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            // Move 1 (case 2, BGChosen.java:98-105): 3 damage + 2 Dazed on top of draw pile.
            MonsterMove {
                name: "Debilitate",
                effects: &[
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 2 },
                ],
            },
            // Move 2 (case 3, BGChosen.java:107-113): 5 damage + 1 Strength.
            MonsterMove {
                name: "Zap",
                effects: &[
                    Effect::Damage(5),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        // A -> B -> C -> B -> C... (BGChosen.java:95, 103, 112, 134)
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 1, triggers: &[] },
            ],
        },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // Runtime AbstractMonster.id from `super(NAME, "BGMugger", ...)` (`BGMugger.java:50`;
        // static `BGMugger.ID` on line 30 is "Mugger" but unused by the constructor).
        // `BGThieveryPower` (`BGMugger.java:73`) is cosmetic-only, omitted as in `BGLooter`.
        id: "BGMugger",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGMugger.java:80-95): 2 damage + 1 block.
            MonsterMove {
                name: "Mug",
                effects: &[
                    Effect::Damage(2),
                    Effect::MonsterBlock(1),
                ],
            },
            // Move 1 (case 2, BGMugger.java:96-107): 2 damage.
            MonsterMove {
                name: "Mug",
                effects: &[Effect::Damage(2)],
            },
            // Move 2 (case 3, BGMugger.java:108-119): 4 damage + 2 block.
            MonsterMove {
                name: "Lunge",
                effects: &[
                    Effect::Damage(4),
                    Effect::MonsterBlock(2),
                ],
            },
            // Move 3 (case 4, BGMugger.java:120-141): steal 2 gold and escape.
            MonsterMove {
                name: "Escape",
                effects: &[Effect::StealGold(2), Effect::MonsterEscape],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2, 3]),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // Ascension 7+ special cases omitted at A0:
        // - `BGShelledParasite.java:70-73`: 16 HP at A7+ (18 HP below A7).
        // - `BGShelledParasite.java:108-114`: in `BoardGame:A7 Shelled Parasite and Fungi Beast`,
        //   case 2 applies `BGVulnerableWatchPlayerPower` to a living attacking `BGFungiBeast`.
        // - `BGVulnerablePower.java:173`: `getEffectiveIndex` returns 0 for that A7 encounter.
        id: "BGShelled Parasite",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGShelledParasite.java:92-99): 4 damage + 2 block.
            MonsterMove {
                name: "Fell",
                effects: &[
                    Effect::Damage(4),
                    Effect::MonsterBlock(2),
                ],
            },
            // Move 1 (case 2, BGShelledParasite.java:100-117): 3 damage + 1 Vulnerable + 2 block.
            MonsterMove {
                name: "Double Strike",
                effects: &[
                    Effect::Damage(3),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 },
                    Effect::MonsterBlock(2),
                ],
            },
            // Move 2 (case 3, BGShelledParasite.java:118-129): 2 damage + 2 block.
            MonsterMove {
                name: "Life Suck",
                effects: &[
                    Effect::Damage(2),
                    Effect::MonsterBlock(2),
                ],
            },
        ],
        // A -> B -> C -> B -> C... (BGShelledParasite.java:98, 116, 128, 165)
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 1, triggers: &[] },
            ],
        },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSphericGuardian",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGSphericGuardian.java:73-79): 2 damage + 5 block.
            MonsterMove {
                name: "Harden",
                effects: &[
                    Effect::Damage(2),
                    Effect::MonsterBlock(5),
                ],
            },
            // Move 1 (case 2, BGSphericGuardian.java:80-86): 5 damage.
            MonsterMove {
                name: "Slam",
                effects: &[Effect::Damage(5)],
            },
        ],
        // Alternates Move 0 and Move 1 (BGSphericGuardian.java:78, 85, 118).
        pattern: MovePattern::Sequence(&[0, 1]),
        // BGSphericGuardian.usePreBattleAction (BGSphericGuardian.java:64-68)
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Barricade", amount: 1 },
            Effect::MonsterBlock(10),
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSnakePlant",
        act: 2,
        moves: &[
            // Move 0 (case 1, 'M', BGSnakePlant.java:108-120): 3 damage, then 2 damage.
            MonsterMove {
                name: "Chompy Chomps",
                effects: &[Effect::Damage(3), Effect::Damage(2)],
            },
            // Move 1 (case 2, 'W', BGSnakePlant.java:121-123): 2 Weak.
            MonsterMove {
                name: "Enfeebling Spores",
                effects: &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 2 }],
            },
        ],
        // Behavior "MMW": die 1-4 -> Move 0, die 5-6 -> Move 1 (BGSnakePlant.java:65, 131-146).
        pattern: MovePattern::DieRoll3([0, 0, 1]),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        id: "BGSnecko",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGSnecko.java:90-101): 3 damage (die 1-2).
            MonsterMove {
                name: "Bite",
                effects: &[Effect::Damage(3)],
            },
            // Move 1 (case 2, BGSnecko.java:103-114): 5 damage (die 3-4).
            MonsterMove {
                name: "Bite",
                effects: &[Effect::Damage(5)],
            },
            // Move 2 (case 3, BGSnecko.java:116-127): 2 damage (die 5-6).
            MonsterMove {
                name: "Tail Whip",
                effects: &[Effect::Damage(2)],
            },
        ],
        // BGSnecko.dieMove (BGSnecko.java:160-179): 1-2 -> Move 0 (Conf 2), 3-4 -> Move 1 (Conf 1), 5-6 -> Move 2 (Conf 3).
        pattern: MovePattern::DieRoll3([0, 1, 2]),
        // BGSnecko.usePreBattleAction (BGSnecko.java:79-86): player starts with BGConfusion(-1).
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGConfusion", amount: -1 },
        ],
        die_select_effects: &[
            (0, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGConfusion", amount: 2 }]),
            (1, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGConfusion", amount: 1 }]),
            (2, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGConfusion", amount: 3 }]),
        ],
        ..MonsterInfo::DEFAULT
    },
    // ── Act 2: The City elites & bosses ──
    MonsterInfo {
        // BGBookOfStabbing.java:24-128.
        // Skipped Ascension cases: A1-A11 has 35 HP and opens on move 1 (Big Stab);
        // A12+ has 36 HP and Big Stab deals 4 damage.
        id: "BGBookOfStabbing",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGBookOfStabbing.java:88-110): remove Painful Stabs, 1 dmg,
            // regain Painful Stabs, 1 dmg, +1 Strength. Only hit 2 triggers Painful Stabs.
            MonsterMove {
                name: "Multi-Stab",
                effects: &[
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGPainful Stabs" },
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGPainful Stabs", amount: 1 },
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            // Move 1 (case 2, BGBookOfStabbing.java:113-123): 3 dmg, +1 Strength.
            MonsterMove {
                name: "Single Stab",
                effects: &[
                    Effect::Damage(3),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGPainful Stabs", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGGremlinLeader.java:32-166.
        // Skipped Ascension cases: A1-A11 has 35 HP and Encourage deals 3 dmg;
        // A12+ has 40 HP and Rally also queues BGBuffAllEnemiesAction.
        id: "BGGremlinLeader",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGGremlinLeader.java:114-127): 2 dmg, then +1 Str and 1 Block
            // to every living monster including itself.
            MonsterMove {
                name: "Encourage",
                effects: &[
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::AllEnemies, power_id: "Strength", amount: 1 },
                    Effect::MonsterBlockAll(1),
                ],
            },
            // Move 1 (case 2, BGGremlinLeader.java:131-137): 5 dmg.
            MonsterMove {
                name: "Stab",
                effects: &[Effect::Damage(5)],
            },
            // Move 2 (case 3, BGGremlinLeader.java:139-146): Rally via BGSpawnTwoGremlinsForGremlinLeaderAction.
            MonsterMove {
                name: "Rally",
                effects: &[Effect::RallyPoolSlots {
                    pool: crate::encounter_db::GREMLIN_POOL,
                    slots: &[-366, -170],
                    initial: false,
                }],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        // usePreBattleAction (BGGremlinLeader.java:102-105): initial 2 gremlins at -366, -170.
        starting_effects: &[Effect::RallyPoolSlots {
            pool: crate::encounter_db::GREMLIN_POOL,
            slots: &[-366, -170],
            initial: true,
        }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGTaskmaster.java:24-113 (ID = "BGSlaverBoss").
        // Skipped Ascension cases: A1-A11 deals 1 dmg turn 1 then repeats 2 dmg + 1 Dazed + 1 Str
        // (and 15 HP at A2+ via `ascensionLevel > 1`); A12+ has 16 HP and repeats 1 dmg + 1 Dazed + 1 Str.
        id: "BGSlaverBoss",
        act: 2,
        moves: &[
            // Move 0 (case 0, BGTaskmaster.java:74-81): 1 dmg, +1 Strength.
            MonsterMove {
                name: "Scouring Whip",
                effects: &[
                    Effect::Damage(1),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::Fixed(0),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGBronzeAutomaton.java:28-132.
        // Skipped Ascension cases: A10+ has 60 HP, Hyper Beam deals 9 dmg, and Move 0 (Boost)
        // also removes BGWeakened and BGVulnerable.
        id: "BGBronzeAutomaton",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGBronzeAutomaton.java:95-102): +1 Strength.
            MonsterMove {
                name: "Boost",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 }],
            },
            // Move 1 (case 2, BGBronzeAutomaton.java:103-110): 1 damage twice.
            MonsterMove {
                name: "Flail",
                effects: &[Effect::Damage(1), Effect::Damage(1)],
            },
            // Move 2 (case 3, BGBronzeAutomaton.java:111-116): +1 Strength, remove own Weak & Vulnerable.
            MonsterMove {
                name: "Boost",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGWeakened" },
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGVulnerable" },
                ],
            },
            // Move 3 (case 4, BGBronzeAutomaton.java:118-123): 7 damage.
            MonsterMove {
                name: "HYPER BEAM",
                effects: &[Effect::Damage(7)],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2, 3]),
        // usePreBattleAction (BGBronzeAutomaton.java:89): spawns BGBronzeOrb at x = -300.
        starting_effects: &[Effect::SpawnMonster {
            id: "BGBronzeOrb",
            hp: 19,
            x: Some(-300),
        }],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGBronzeOrb.java:33-119; deck in BGTheCity.getSummonBronzeOrb (BGTheCity.java:119-130).
        id: "BGBronzeOrb",
        act: 2,
        deck_order: 1,
        moves: &[
            // Move 0 ('3', case 1, BGBronzeOrb.java:65-71): 3 damage.
            MonsterMove {
                name: "Beam",
                effects: &[Effect::Damage(3)],
            },
            // Move 1 ('D', case 2, BGBronzeOrb.java:72-79): 2 damage + 1 Dazed to draw pile.
            MonsterMove {
                name: "Daze Beam",
                effects: &[
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
            // Move 2 ('B', case 3, BGBronzeOrb.java:80-84): Automaton gains 3 Block.
            MonsterMove {
                name: "Support Beam",
                effects: &[Effect::MonsterBlockById {
                    monster_id: "BGBronzeAutomaton",
                    amount: 3,
                }],
            },
        ],
        pattern: MovePattern::DieRoll3Pool(BRONZE_ORB_ORDERS),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGChamp.java:32-312.
        // Skipped Ascension cases: A10+ has 45 HP, Move 2 deals 6 dmg, and Phase 2 Move 5 grants +2 Str.
        id: "BGChamp",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGChamp.java:113-120): 4 damage.
            MonsterMove {
                name: "Heavy Slash",
                effects: &[Effect::Damage(4)],
            },
            // Move 1 (case 2, BGChamp.java:122-129): 1 Weak, +1 Strength.
            MonsterMove {
                name: "Face Slap",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            // Move 2 (case 3, BGChamp.java:130-139): 5 damage, 3 block (`this.blockAmt` on line 131 is 0).
            MonsterMove {
                name: "Defensive Stance",
                effects: &[
                    Effect::Damage(5),
                    Effect::MonsterBlock(3),
                ],
            },
            // Move 3 (case 4, BGChamp.java:140-149): Phase 2 opener — remove own Weak & Vulnerable.
            MonsterMove {
                name: "Anger",
                effects: &[
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGWeakened" },
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGVulnerable" },
                ],
            },
            // Move 4 (case 5, BGChamp.java:150-162): Execute — 4 damage twice.
            MonsterMove {
                name: "Execute",
                effects: &[Effect::Damage(4), Effect::Damage(4)],
            },
            // Move 5 (case 6, BGChamp.java:163-166): Gloat — +1 Strength.
            MonsterMove {
                name: "Gloat",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 }],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                // Phase 1 cycle: 0 -> 1 -> 2 -> 0
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 0, triggers: &[] },
                // Phase 2: 3 (once) -> 4 <-> 5
                SmState { move_index: 3, next_state: 4, triggers: &[] },
                SmState { move_index: 4, next_state: 5, triggers: &[] },
                SmState { move_index: 5, next_state: 4, triggers: &[] },
            ],
        },
        // usePreBattleAction (BGChamp.java:94): BGChampPhase2WarningPower.
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGChampPhase2WarningPower", amount: 1 },
        ],
        // BGChamp.die (BGChamp.java:298-310): StillUp once, remove warning, full heal, allow death, set move 3.
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: true,
            mode: LethalMode::StillUp,
            clears_powers: false,
            counts_as_kill: true,
            effects: &[
                Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGChampPhase2WarningPower" },
                Effect::MonsterHealFull,
                Effect::ClearMonsterCannotLose,
                Effect::SetMonsterMove(3),
            ],
        }),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGTheCollector.java:42-180 (runtime ID in super() line 71 is "BGTheCollector").
        // Skipped Ascension cases: A10+ has 60 HP, Move 2 deals 6 dmg, Move 3 adds 3 Burns.
        id: "BGTheCollector",
        act: 2,
        moves: &[
            // Move 0 (case 1, BGTheCollector.java:113-133): summon Torch Heads at -285, -470.
            MonsterMove {
                name: "Summon",
                effects: &[Effect::SummonIntoFreeSlots {
                    id: "BGTorchHead",
                    hp: 9,
                    slots: &[-285, -470],
                    max: 2,
                }],
            },
            // Move 1 (case 2, BGTheCollector.java:136-145): 3 damage, +1 Str to every living monster.
            MonsterMove {
                name: "Fireball Buff",
                effects: &[
                    Effect::Damage(3),
                    Effect::ApplyPower { target: EffectTarget::AllEnemies, power_id: "Strength", amount: 1 },
                ],
            },
            // Move 2 (case 3, BGTheCollector.java:146-154): 5 damage.
            MonsterMove {
                name: "Fireball",
                effects: &[Effect::Damage(5)],
            },
            // Move 3 (case 4, BGTheCollector.java:156-166): once per fight — 2 Weak, 2 Dazed to draw, 2 Burn to discard.
            MonsterMove {
                name: "You Are Mine!",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 2 },
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 2 },
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 2 },
                ],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                // First cycle includes Move 3 (Mega Debuff) once: 0 -> 1 -> 2 -> 3 -> 4
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 3, triggers: &[] },
                SmState { move_index: 3, next_state: 4, triggers: &[] },
                // Subsequent cycles skip Move 3: 4 (Summon) -> 5 (Buff) -> 6 (Fireball) -> 4
                SmState { move_index: 0, next_state: 5, triggers: &[] },
                SmState { move_index: 1, next_state: 6, triggers: &[] },
                SmState { move_index: 2, next_state: 4, triggers: &[] },
            ],
        },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGTorchHead.java:22-86: 9 HP, 1 damage every turn.
        id: "BGTorchHead",
        act: 2,
        moves: &[
            MonsterMove {
                name: "Tackle",
                effects: &[Effect::Damage(1)],
            },
        ],
        pattern: MovePattern::Fixed(0),
        ..MonsterInfo::DEFAULT
    },
    // ── Act 3 (The Beyond) hallway monsters ──
    MonsterInfo {
        // BGSpireGrowth.java:77-120; the runtime ID in super() is "BGSerpent".
        id: "BGSerpent",
        act: 3,
        moves: &[
            // Move 0 (case 0): Stunned; takeTurn clears firstMove.
            MonsterMove { name: "Stunned", effects: &[] },
            // Move 1 (case 1): 2 then 3 damage.
            MonsterMove { name: "Quick Tackle", effects: &[Effect::Damage(2), Effect::Damage(3)] },
            // Move 2 (case 2): 4 then 2 damage.
            MonsterMove { name: "Smash", effects: &[Effect::Damage(4), Effect::Damage(2)] },
        ],
        pattern: MovePattern::FirstThenDieRoll2 { first: 0, rest: [1, 2] },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGOrbWalker.java:79-122. The encounters give its order ("23" or "32").
        id: "BGOrb Walker",
        act: 3,
        moves: &[
            // Move 0 (case 1, '2')
            MonsterMove {
                name: "Laser",
                effects: &[
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            // Move 1 (case 2, '3')
            MonsterMove {
                name: "Claw",
                effects: &[
                    Effect::Damage(3),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                ],
            },
        ],
        pattern: MovePattern::DieRoll2([0, 1]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGOrbWalkerPower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGTransient.java:59-90: Fading kills it after the fourth attack.
        id: "BGTransient",
        act: 3,
        moves: &[
            MonsterMove { name: "Attack", effects: &[Effect::Damage(6)] },
            MonsterMove { name: "Attack", effects: &[Effect::Damage(9)] },
            MonsterMove { name: "Attack", effects: &[Effect::Damage(12)] },
            MonsterMove { name: "Attack", effects: &[Effect::Damage(15)] },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2, 3]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Fading", amount: 4 },
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGShiftingPower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGMaw.java:69-145 (below A7).
        id: "BGMaw",
        act: 3,
        moves: &[
            // Move 0 (case 1)
            MonsterMove {
                name: "Roar",
                effects: &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 }],
            },
            // Move 1 (case 2)
            MonsterMove { name: "Nom", effects: &[Effect::Damage(2), Effect::Damage(2)] },
            // Move 2 (case 3)
            MonsterMove {
                name: "Drool",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 2 }],
            },
            // Move 3 (case 4)
            MonsterMove { name: "Slam", effects: &[Effect::Damage(6)] },
            // Move 4: Nom after a Slam, see `intent_hits`.
            MonsterMove { name: "Nom", effects: &[Effect::Damage(2), Effect::Damage(2)] },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 3, triggers: &[] },
                SmState { move_index: 3, next_state: 4, triggers: &[] },
                SmState { move_index: 4, next_state: 2, triggers: &[] },
            ],
        },
        // Case 4 sets the next Nom's intent to 3 hits, but it deals multiCount = 2. Flame
        // Barrier counts the intent's (`BGFlameBarrierAction` reads `EnemyMoveInfo.multiplier`).
        intent_hits: &[(4, 3)],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGWrithingMass.java:75-180; move indices are takeTurn's cases.
        id: "BGWrithingMass",
        act: 3,
        moves: &[
            MonsterMove { name: "Flail", effects: &[Effect::Damage(5), Effect::MonsterBlock(5)] },
            MonsterMove {
                name: "Implant",
                effects: &[Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 2 }],
            },
            MonsterMove { name: "Multi-Strike", effects: &[Effect::Damage(3), Effect::Damage(3)] },
            MonsterMove {
                name: "Debuff",
                effects: &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 }],
            },
            MonsterMove { name: "Strong Strike", effects: &[Effect::Damage(7)] },
            MonsterMove {
                name: "Wither",
                effects: &[
                    Effect::Damage(4),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::DieRoll6([3, 1, 2, 0, 4, 5]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGReactivePower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGExploder.java:71-121.
        id: "BGExploder",
        act: 3,
        moves: &[
            MonsterMove { name: "Slam", effects: &[Effect::Damage(3)] },
            MonsterMove { name: "Stunned", effects: &[] },
            MonsterMove { name: "Explode", effects: &[Effect::Damage(10), Effect::MonsterSuicide] },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Explosive", amount: 3 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGRepulsor.java:66-108. The encounters give its order ("3D" or "D3").
        id: "BGRepulsor",
        act: 3,
        moves: &[
            // Move 0 (case 1, 'D')
            MonsterMove {
                name: "Repulse",
                effects: &[
                    Effect::Damage(1),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 2 },
                ],
            },
            // Move 1 (case 2, '3')
            MonsterMove { name: "Bash", effects: &[Effect::Damage(3)] },
        ],
        pattern: MovePattern::DieRoll2([1, 0]),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGSpiker.java:83-139.
        id: "BGSpiker",
        act: 3,
        moves: &[
            // Move 0 (case 1, '2')
            MonsterMove { name: "Cut", effects: &[Effect::Damage(2)] },
            // Move 1 (case 2, 'T')
            MonsterMove {
                name: "Spike",
                effects: &[Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSpiker", amount: 1 }],
            },
        ],
        pattern: MovePattern::DieRoll2Pool(SPIKER_ORDERS),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSpiker", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGDarkling.java:80-267. The encounter gives each one its order.
        id: "BGDarkling",
        act: 3,
        moves: &[
            // Move 0 (case 3, 'S')
            MonsterMove {
                name: "Harden",
                effects: &[
                    Effect::MonsterBlock(3),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
            // Move 1 (case 4, '2')
            MonsterMove { name: "Chomp", effects: &[Effect::Damage(2), Effect::Damage(2)] },
            // Move 2 (case 5, '3')
            MonsterMove { name: "Nip", effects: &[Effect::Damage(3), Effect::MonsterHeal(2)] },
            // Move 3 (case 6): Reincarnate, does nothing. The revival is regrowthCheck's.
            MonsterMove { name: "Reincarnate", effects: &[] },
        ],
        pattern: MovePattern::DieRoll3([1, 0, 2]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGRegrowPower", amount: 1 },
        ],
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::WhileOtherAliveSameId,
            once: false,
            mode: LethalMode::HalfDead,
            clears_powers: true,
            counts_as_kill: true,
            effects: &[Effect::SetMonsterMove(3)],
        }),
        half_dead_end_of_round: &[
            Effect::ReviveMonster(4),
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGRegrowPower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    // ── Act 3 elites and bosses (Ascension 0) ──
    MonsterInfo {
        // BGGiantHead.java. `count` starts at 5, and getMove (in `init`) and usePreBattleAction
        // each lower it before turn 1, so it waits three turns and attacks from turn 4.
        id: "BGGiantHead",
        act: 3,
        moves: &[
            // Move 0 (case 1)
            MonsterMove { name: "Count", effects: &[] },
            // Move 1 (case 2): 7 damage, then +1 Strength, so 7, 8, 9, ...
            MonsterMove {
                name: "It Is Time",
                effects: &[
                    Effect::Damage(7),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 0, next_state: 2, triggers: &[] },
                SmState { move_index: 0, next_state: 3, triggers: &[] },
                SmState { move_index: 1, next_state: 3, triggers: &[] },
            ],
        },
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGSlowPower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGNemesis.java. Every move ends with BGIntangiblePower: 2 ends of round if it is gone.
        // If it is still there, this adds nothing (takeTurn checks for "Intangible", an ID
        // nothing has, so it always applies it). So it is untouchable every other player turn,
        // from turn 2.
        id: "BGNemesis",
        act: 3,
        moves: &[
            // Move 0 (case 0)
            MonsterMove {
                name: "Debuff",
                effects: &[
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 4 },
                    NEMESIS_INTANGIBLE,
                ],
            },
            // Move 1 (case 1)
            MonsterMove { name: "Scythe", effects: &[Effect::Damage(4), NEMESIS_INTANGIBLE] },
            // Move 2 (case 2)
            MonsterMove {
                name: "Fire",
                effects: &[
                    Effect::Damage(2),
                    Effect::Damage(2),
                    Effect::AddCardToPile { card_id: "BGBurn", pile: Pile::Discard, count: 1 },
                    NEMESIS_INTANGIBLE,
                ],
            },
            // Move 3 (case 3)
            MonsterMove { name: "Big Scythe", effects: &[Effect::Damage(7), NEMESIS_INTANGIBLE] },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 3, triggers: &[] },
                SmState { move_index: 3, next_state: 2, triggers: &[] },
            ],
        },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGReptomancer.java. The daggers keep fighting when it dies (`die` is commented out).
        id: "BGReptomancer",
        act: 3,
        moves: &[
            // Move 0 (case 0): daggers in the empty places of POSX, up to daggersPerSpawn.
            MonsterMove {
                name: "Summon",
                effects: &[Effect::SummonIntoFreeSlots {
                    id: "BGSnakeDagger",
                    hp: 5,
                    slots: &[210, -220],
                    max: 2,
                }],
            },
            // Move 1 (case 1): then move 2 if a dagger was alive when the turn started, else 0.
            MonsterMove {
                name: "Snake Strike",
                effects: &[
                    Effect::IfMonsterAlive {
                        monster_id: "BGSnakeDagger",
                        then: &[],
                        otherwise: &[Effect::SetMonsterMove(0)],
                    },
                    Effect::Damage(3),
                    Effect::Damage(3),
                ],
            },
            // Move 2 (case 2)
            MonsterMove { name: "Big Bite", effects: &[Effect::Damage(7)] },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 0, triggers: &[] },
            ],
        },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGSnakeDagger.java.
        id: "BGSnakeDagger",
        act: 3,
        moves: &[
            // Move 0 (case 1)
            MonsterMove { name: "Wound", effects: &[Effect::Damage(2)] },
            // Move 1 (case 2): 5 damage, then it loses all its HP.
            MonsterMove { name: "Explode", effects: &[Effect::Damage(5), Effect::MonsterSuicide] },
        ],
        pattern: MovePattern::FirstThenRepeat { first: 0, repeat: 1 },
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGTimeEater.java. The second life doesn't change its place in the cycle.
        id: "BGTimeEater",
        act: 3,
        moves: &[
            // Move 0 (case 0)
            MonsterMove {
                name: "Reverberate",
                effects: &[
                    Effect::Damage(2),
                    Effect::Damage(2),
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGTimeWarpPower", amount: 4 },
                ],
            },
            // Move 1 (case 1)
            MonsterMove {
                name: "Ripple",
                effects: &[
                    Effect::AddCardToPile { card_id: "BGSlimed", pile: Pile::Discard, count: 3 },
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGTimeWarpPower", amount: 3 },
                ],
            },
            // Move 2 (case 2)
            MonsterMove {
                name: "Head Slam",
                effects: &[
                    Effect::Damage(6),
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGTimeWarpPower", amount: 5 },
                ],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1, 2]),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGTimeEaterPhase2WarningPower", amount: 1 },
            Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGTimeWarpPower", amount: 5 },
        ],
        // BGTimeEater.die
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: true,
            mode: LethalMode::StillUp,
            clears_powers: false,
            counts_as_kill: true,
            effects: &[
                Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGTimeEaterPhase2WarningPower" },
                Effect::MonsterHeal(30),
                Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGVulnerable" },
                Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGWeakened" },
                Effect::ClearMonsterCannotLose,
            ],
        }),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGAwakenedOne.java.
        id: "BGAwakenedOne",
        act: 3,
        moves: &[
            // Form 1: moves 0-2 (cases 0-2)
            MonsterMove { name: "Slash", effects: &[Effect::Damage(3)] },
            MonsterMove { name: "Big Slash", effects: &[Effect::Damage(5)] },
            MonsterMove { name: "Soul Strike", effects: &[Effect::Damage(2), Effect::Damage(2)] },
            // Move 3 (case 3, changeState "REBIRTH"): back with full HP, as form 2.
            MonsterMove { name: "Rebirth", effects: &[Effect::ReviveMonster(u16::MAX), Effect::SetMonsterMove(4)] },
            // Form 2: moves 4-6 (cases 4-6)
            MonsterMove { name: "Dark Echo", effects: &[Effect::Damage(7)] },
            MonsterMove {
                name: "Sludge",
                effects: &[
                    Effect::Damage(4),
                    Effect::AddCardToPile { card_id: "BGVoidCard", pile: Pile::Discard, count: 2 },
                ],
            },
            MonsterMove {
                name: "Tackle",
                effects: &[
                    Effect::Damage(3),
                    Effect::Damage(3),
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                ],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 0, triggers: &[] },
                SmState { move_index: 3, next_state: 4, triggers: &[] },
                SmState { move_index: 4, next_state: 5, triggers: &[] },
                SmState { move_index: 5, next_state: 6, triggers: &[] },
                SmState { move_index: 6, next_state: 4, triggers: &[] },
            ],
        },
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGCuriosityPower", amount: 1 },
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Unawakened", amount: 1 },
        ],
        // BGAwakenedOne.damage. Both deaths empty the card queue.
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: true,
            mode: LethalMode::HalfDead,
            clears_powers: true,
            counts_as_kill: true,
            effects: &[Effect::ClearCardQueue, Effect::SetMonsterMove(3)],
        }),
        on_killed: &[Effect::ClearCardQueue],
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGDeca.java. Attacks first (`isAttacking = true`).
        id: "BGDeca",
        act: 3,
        moves: &[
            // Move 0 (case 0)
            MonsterMove { name: "Beam", effects: &[Effect::Damage(3), Effect::Damage(3)] },
            // Move 1 (case 2)
            MonsterMove {
                name: "Debuff",
                effects: &[
                    Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 },
                    Effect::AddCardToPile { card_id: "BGSlimed", pile: Pile::Discard, count: 1 },
                ],
            },
        ],
        pattern: MovePattern::Sequence(&[0, 1]),
        ..MonsterInfo::DEFAULT
    },
    MonsterInfo {
        // BGDonu.java. Buffs first.
        id: "BGDonu",
        act: 3,
        moves: &[
            // Move 0 (case 2)
            MonsterMove {
                name: "Circle of Power",
                effects: &[Effect::ApplyPower { target: EffectTarget::AllEnemies, power_id: "Strength", amount: 1 }],
            },
            // Move 1 (case 0)
            MonsterMove { name: "Beam", effects: &[Effect::Damage(3), Effect::Damage(3)] },
        ],
        pattern: MovePattern::Sequence(&[0, 1]),
        ..MonsterInfo::DEFAULT
    },
    // ── Act 4 ──
    MonsterInfo {
        // BGCorruptHeart.java below Ascension 11.
        id: "BGCorruptHeart",
        act: 4,
        moves: &[
            // Move 0 (case 0)
            MonsterMove {
                name: "Debilitate",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGWeakened", amount: 1 },
                    Effect::ApplyPower { target: EffectTarget::Player, power_id: "BGVulnerable", amount: 1 },
                    Effect::AddCardToDrawPileAtRandom { card_id: "BGSlimed", count: 5 },
                    Effect::ShuffleDrawPile,
                ],
            },
            // Move 1 (case 1)
            MonsterMove { name: "Echo", effects: &[Effect::Damage(5)] },
            // Move 2 (case 2)
            MonsterMove {
                name: "Blood Shots",
                effects: &[Effect::Damage(2), Effect::Damage(2), Effect::Damage(2)],
            },
            // Move 3 (case 3)
            MonsterMove {
                name: "Buff",
                effects: &[
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 2 },
                    Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGBeatOfDeathPower", amount: 1 },
                    Effect::RemovePower { target: EffectTarget::_Self, power_id: "BGInvinciblePower" },
                ],
            },
        ],
        // getMove: move 0 once, then 1, 2, 3 over and over.
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 1, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 3, triggers: &[] },
                SmState { move_index: 3, next_state: 1, triggers: &[] },
            ],
        },
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGInvinciblePower", amount: 50 },
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "BGBeatOfDeathPower", amount: 1 },
        ],
        ..MonsterInfo::DEFAULT
    },
];

/// The end of each of Nemesis's moves.
const NEMESIS_INTANGIBLE: Effect = Effect::ApplyPowerOrStack {
    target: EffectTarget::_Self,
    power_id: "BGIntangiblePower",
    amount: 2,
    stack_amount: 0,
};

#[cfg(test)]
static TEST_MONSTERS: &[MonsterInfo] = &[
    // Models BGChamp / BGTimeEater: once-only "still up" lethal response that heals,
    // buffs, clears cannot_lose, and switches move.
    MonsterInfo {
        id: "__test_still_up_once",
        moves: &[
            MonsterMove {
                name: "Phase 1 Hit",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Phase 2 Hit",
                effects: &[Effect::Damage(5)],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 0, triggers: &[] },
                SmState { move_index: 1, next_state: 1, triggers: &[] },
            ],
        },
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: true,
            mode: LethalMode::StillUp,
            clears_powers: false,
            counts_as_kill: true,
            effects: &[
                Effect::MonsterHeal(10),
                Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Strength", amount: 1 },
                Effect::ClearMonsterCannotLose,
                Effect::SetMonsterMove(1),
            ],
        }),
        ..MonsterInfo::DEFAULT
    },
    // Models BGAwakenedOne: once-only HalfDead lethal response that clears powers and
    // transitions to a Rebirth move which revives and enters Form 2.
    MonsterInfo {
        id: "__test_half_dead_once",
        moves: &[
            MonsterMove {
                name: "Form 1",
                effects: &[Effect::Damage(3)],
            },
            MonsterMove {
                name: "Rebirth",
                effects: &[
                    Effect::ReviveMonster(10),
                    Effect::SetMonsterMove(2),
                ],
            },
            MonsterMove {
                name: "Form 2",
                effects: &[Effect::Damage(7)],
            },
        ],
        pattern: MovePattern::StateMachine {
            states: &[
                SmState { move_index: 0, next_state: 0, triggers: &[] },
                SmState { move_index: 1, next_state: 2, triggers: &[] },
                SmState { move_index: 2, next_state: 2, triggers: &[] },
            ],
        },
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::Always,
            once: true,
            mode: LethalMode::HalfDead,
            clears_powers: true,
            counts_as_kill: true,
            effects: &[Effect::SetMonsterMove(1)],
        }),
        ..MonsterInfo::DEFAULT
    },
    // Models BGDarkling: repeatable HalfDead response while another same-ID monster is Alive.
    MonsterInfo {
        id: "__test_darkling",
        moves: &[
            MonsterMove {
                name: "Attack",
                effects: &[Effect::Damage(2)],
            },
            MonsterMove {
                name: "Regrow",
                effects: &[
                    Effect::ReviveMonster(4),
                    Effect::SetMonsterMove(0),
                ],
            },
        ],
        pattern: MovePattern::Fixed(0),
        lethal_response: Some(LethalResponse {
            condition: LethalCondition::WhileOtherAliveSameId,
            once: false,
            mode: LethalMode::HalfDead,
            clears_powers: true,
            counts_as_kill: true,
            effects: &[Effect::SetMonsterMove(1)],
        }),
        ..MonsterInfo::DEFAULT
    },
    // Models BGSnecko: die-select effects queued via addToTop whenever die sets/changes move.
    MonsterInfo {
        id: "__test_snecko",
        moves: &[
            MonsterMove { name: "Bite 3", effects: &[Effect::Damage(3)] },
            MonsterMove { name: "Bite 5", effects: &[Effect::Damage(5)] },
            MonsterMove { name: "Bite 2", effects: &[Effect::Damage(2)] },
        ],
        pattern: MovePattern::DieRoll3([0, 1, 2]),
        die_select_effects: &[
            (0, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "__test_confusion", amount: 2 }]),
            (1, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "__test_confusion", amount: 1 }]),
            (2, &[Effect::ApplyPower { target: EffectTarget::Player, power_id: "__test_confusion", amount: 3 }]),
        ],
        ..MonsterInfo::DEFAULT
    },
    // Models BGSphericGuardian + generic move effect routing (MonsterHeal in a move, Barricade).
    MonsterInfo {
        id: "__test_barricade_healer",
        moves: &[
            MonsterMove {
                name: "Defend And Heal",
                effects: &[
                    Effect::MonsterBlock(3),
                    Effect::MonsterHeal(2),
                ],
            },
        ],
        pattern: MovePattern::Fixed(0),
        starting_effects: &[
            Effect::ApplyPower { target: EffectTarget::_Self, power_id: "Barricade", amount: 1 },
            Effect::MonsterBlock(5),
        ],
        ..MonsterInfo::DEFAULT
    },
];

// Behavior pools (the mod's BGExordium.getSummon*, used whenever these monsters are
// created, not only when summoned): the die-roll move orders dealt without replacement
// from `GameState.move_order_decks`, as indices into each monster's move table.

/// Acid Slime L (split): "4SW", "SW4", "W4S", "W4S" (4=Tackle 0, S=Slime Tackle 1, W=Lick 2).
pub const ACID_SLIME_L_SPLIT_ORDERS: &[[u8; 3]] = &[[0, 1, 2], [1, 2, 0], [2, 0, 1], [2, 0, 1]];
/// Acid Slime M: "CAL", "LCA", "ALC", "LAC" (C=Corrosive Spit 0, A=Tackle 1, L=Lick 2).
pub const ACID_SLIME_M_ORDERS: &[[u8; 3]] = &[[0, 1, 2], [2, 0, 1], [1, 2, 0], [2, 1, 0]];
/// Spike Slime M: "2DV", "V2D", "DV2", "VD2" (V=1 damage + Vulnerable 0, D=1 damage + Dazed 1, 2=2 damage 2).
pub const SPIKE_SLIME_M_ORDERS: &[[u8; 3]] = &[[2, 1, 0], [0, 2, 1], [1, 0, 2], [0, 1, 2]];
/// Green Louse: "1W2", "21W" (1=Bite 0, W=Spit Web 1, 2=Chomp 2).
pub const GREEN_LOUSE_ORDERS: &[[u8; 3]] = &[[0, 1, 2], [2, 0, 1]];
/// Healer (`BGTheCity.getSummonHealer`, BGTheCity.java:71-79): "H2S", "2SH" (2=Magic 0, H=Heal 1, S=Buff 2).
pub const HEALER_ORDERS: &[[u8; 3]] = &[[1, 0, 2], [0, 2, 1]];
/// Byrd (`BGTheCity.getSummonByrd`, BGTheCity.java:82-91): "S13", "S31", "31S" (1=Peck 0, 3=Swoop 1, S=Caw 2).
pub const BYRD_ORDERS: &[[u8; 3]] = &[[2, 0, 1], [2, 1, 0], [1, 0, 2]];
/// Bronze Orb (`BGTheCity.getSummonBronzeOrb`, BGTheCity.java:119-130): "3DB", "3BD", "DB3", "B3D" (3=Beam 0, D=Daze 1, B=Block 2).
pub const BRONZE_ORB_ORDERS: &[[u8; 3]] = &[[0, 1, 2], [0, 2, 1], [1, 2, 0], [2, 0, 1]];
/// Spiker (`BGTheBeyond.getSummonSpiker`): "2T", "T2" (2=Cut 0, T=Spike 1).
pub const SPIKER_ORDERS: &[[u8; 2]] = &[[0, 1], [1, 0]];

pub fn lookup(id: &str) -> Option<&'static MonsterInfo> {
    if let Some(info) = MONSTERS.iter().find(|m| m.id == id) {
        return Some(info);
    }
    #[cfg(test)]
    if let Some(info) = TEST_MONSTERS.iter().find(|m| m.id == id) {
        return Some(info);
    }
    None
}

/// Return a sorted list of all known monster IDs.
pub fn all_monster_ids() -> Vec<&'static str> {
    let mut ids: Vec<&str> = MONSTERS.iter().map(|m| m.id).collect();
    ids.sort();
    ids
}

/// Determine the next move index based on the monster's pattern and die roll.
/// For StateMachine, this returns the *next state* (not the move table index).
/// Use `resolve_move_index` to get the actual move table index from a state.
pub fn next_move(pattern: MovePattern, die_roll: u8, turn: u16, current_state: u8) -> u8 {
    match pattern {
        MovePattern::Fixed(idx) => idx,
        MovePattern::FirstThenRepeat { first, repeat } => {
            if turn == 1 { first } else { repeat }
        }
        MovePattern::DieRoll2(indices) => {
            let bucket = if die_roll <= 3 { 0 } else { 1 };
            indices[bucket]
        }
        // Instances hold a drawn DieRoll3; an undrawn pool falls back to its first order.
        MovePattern::DieRoll3(indices) | MovePattern::DieRoll3Pool(&[indices, ..]) => {
            let bucket = match die_roll {
                1..=2 => 0,
                3..=4 => 1,
                5..=6 => 2,
                _ => 0,
            };
            indices[bucket]
        }
        MovePattern::Sequence(indices) => {
            indices[((turn - 1) as usize) % indices.len()]
        }
        MovePattern::StateMachine { states, .. } => {
            // Turn 1 opens in the starting state (the Guardian's Whirlwind,
            // Lagavulin's Sleep); later turns advance to the next state.
            if turn == 1 {
                current_state
            } else if let Some(state) = states.get(current_state as usize) {
                state.next_state
            } else {
                0
            }
        }
        MovePattern::DieRoll2Pool(&[indices, ..]) => {
            next_move(MovePattern::DieRoll2(indices), die_roll, turn, current_state)
        }
        MovePattern::DieRoll6(indices) => indices[die_roll.clamp(1, 6) as usize - 1],
        MovePattern::FirstThenDieRoll2 { first, rest } => {
            if turn <= 1 { first } else { next_move(MovePattern::DieRoll2(rest), die_roll, turn, current_state) }
        }
        MovePattern::DieRoll3Pool(&[]) | MovePattern::DieRoll2Pool(&[]) => 0,
    }
}

/// For StateMachine patterns, resolve the actual move table index from a state.
/// For all other patterns, the move_index IS the move table index.
pub fn resolve_move_index(pattern: MovePattern, move_index: u8) -> u8 {
    match pattern {
        MovePattern::StateMachine { states, .. } => {
            states.get(move_index as usize)
                .map(|s| s.move_index)
                .unwrap_or(0)
        }
        _ => move_index,
    }
}
