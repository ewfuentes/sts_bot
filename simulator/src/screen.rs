use serde::{Deserialize, Serialize};

use crate::effects::{Effect, HandSelectAction};
use crate::map::MapNodeKind;
use crate::types::{Card, Key, Monster, Power};

pub(crate) fn default_true() -> bool {
    true
}

fn default_one() -> u8 {
    1
}

/// True when `turn_order` is empty or identical to storage order `0..len`.
fn is_default_turn_order(order: &[usize]) -> bool {
    order.is_empty() || order.iter().enumerate().all(|(i, &idx)| i == idx)
}

/// Maximum number of living/half-dead monsters encoded for the neural network.
pub const MAX_ENCODED_MONSTERS: usize = 8;

/// Whether a monster is included in the network's monster tokens: living ones plus
/// half-dead ones (Slime Boss waiting to split, Awakened One rebirth, Darklings).
pub fn is_encoded_monster(m: &Monster) -> bool {
    matches!(
        m.state,
        crate::types::MonsterState::Alive | crate::types::MonsterState::HalfDead
    )
}

/// Return every monster's storage index in the mod's `MonsterGroup.monsters` order
/// (dead ones included). An empty `turn_order` means storage order (`0..monsters.len()`).
/// Out-of-range or duplicate entries are ignored and any missing indices are appended
/// in storage order so hand-edited or partial JSON never panics.
pub fn monster_turn_order(monsters: &[Monster], turn_order: &[usize]) -> Vec<usize> {
    let n = monsters.len();
    if turn_order.is_empty() {
        return (0..n).collect();
    }
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for &idx in turn_order {
        if idx < n && !seen[idx] {
            seen[idx] = true;
            order.push(idx);
        }
    }
    for (idx, was_seen) in seen.into_iter().enumerate() {
        if !was_seen {
            order.push(idx);
        }
    }
    order
}

/// Returns `(storage_index, encoded_rank)` pairs for living and half-dead monsters
/// in turn order, capped at `MAX_ENCODED_MONSTERS`.
///
/// `encoded_rank` (`0..MAX_ENCODED_MONSTERS`) is the monster's position embedding
/// index, and `encoded_rank + 1` is the 1-based `target_ptr` used by actions targeting
/// `storage_index`.
pub fn encoded_monster_order(monsters: &[Monster], turn_order: &[usize]) -> Vec<(usize, u32)> {
    monster_turn_order(monsters, turn_order)
        .into_iter()
        .filter(|&m_idx| is_encoded_monster(&monsters[m_idx]))
        .take(MAX_ENCODED_MONSTERS)
        .enumerate()
        .map(|(rank, m_idx)| (m_idx, rank as u32))
        .collect()
}

/// Maps storage monster index -> 1-based encoded monster target pointer (`0` if dead or
/// past `MAX_ENCODED_MONSTERS`).
pub fn monster_target_ptrs(monsters: &[Monster], turn_order: &[usize]) -> Vec<u32> {
    let mut ptrs = vec![0u32; monsters.len()];
    for (m_idx, rank) in encoded_monster_order(monsters, turn_order) {
        ptrs[m_idx] = rank + 1;
    }
    ptrs
}

/// Per-relic combat-scoped state (parallel to `GameState.relics`), stored inside
/// `Screen::Combat` so combat uses never mutate `GameState.relics` and
/// `post_combat_key()` stays invariant across a fight.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatRelicState {
    /// Remaining uses this combat (e.g. 1 for Abacus/Toolbox/Gambling Chip/once-per-combat clickables, 2 for Holy Water).
    pub uses_left: u8,
    /// Per-relic HP loss tracker (BGCentennialPuzzle, BGSelf Forming Clay).
    #[serde(default)]
    pub lost_hp_seen: bool,
    /// Per-relic power-played-this-turn tracker (BGMummified Hand).
    #[serde(default)]
    pub played_power_this_turn: bool,
    /// True for a `BGLantern` obtained mid-combat (`firstTurn = true` in constructor),
    /// granting +1 Energy at the start of the next player turn (`BGLantern.atTurnStart`).
    #[serde(default)]
    pub lantern_ready: bool,
}

/// Rewards of a fight started by an event (`Effect::StartEventCombat`). The room stays an event
/// room, so these replace the elite and boss rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCombatRewards {
    /// The rewards include a relic.
    pub has_relic: bool,
    /// That relic, drawn when the fight starts (`BGColosseum.java:70`). Hidden from the player
    /// until the fight ends, so not serialized; a missing one is drawn at the end instead.
    #[serde(skip)]
    pub relic: Option<String>,
    /// The card reward is upgraded (`AbstractBGDungeon.java:344`).
    pub upgraded_cards: bool,
    /// The encounter's own gold and potion are given too. `addGoldToRewardsPatch` and
    /// `addPotionToRewardsPatch` only look the encounter up for the events they name.
    #[serde(default = "default_true")]
    pub encounter_rewards: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TargetReason {
    Card(Card),
    Power(Power),
    Relic(String),
    /// Placeholder used in static power_db/relic_db templates; resolved to a
    /// concrete variant before the effect executes.
    Pending,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Screen {
    Neow {
        options: Vec<EventOption>,
    },
    /// `BGNeowQuickStart`, after the Neow blessing. With `act` 0 it offers to start the game or
    /// skip ahead to Act 2, 3 or 4 (`BGNeowEvent` screen 99). With `act` set, it is the fixed
    /// run of rewards for that act (screen 100): `step` is `BGNeowQuickStart.rewardIndex`,
    /// `counter` its `rewardCounter` and `die` its `rollTheDieReward` (None for -1).
    QuickStart {
        act: u8,
        step: u8,
        #[serde(default)]
        counter: u8,
        #[serde(default)]
        die: Option<u8>,
    },
    Event {
        event_id: String,
        event_name: String,
        options: Vec<EventOption>,
    },
    Map {
        #[serde(default)]
        current_node: usize,
        available_nodes: Vec<MapChoice>,
    },
    Combat {
        #[serde(default)]
        encounter: String,
        #[serde(default)]
        monsters: Vec<Monster>,
        /// Monster indices in the mod's `MonsterGroup.monsters` order (dead ones included).
        /// Empty means storage order (`0..monsters.len()`). Omitted from JSON when equal
        /// to storage order.
        #[serde(default, skip_serializing_if = "is_default_turn_order")]
        turn_order: Vec<usize>,
        #[serde(default)]
        hand: Vec<HandCard>,
        #[serde(default)]
        draw_pile: Vec<Card>,
        #[serde(default)]
        discard_pile: Vec<Card>,
        #[serde(default)]
        exhaust_pile: Vec<Card>,
        #[serde(default)]
        player_block: u16,
        #[serde(default)]
        player_energy: u8,
        #[serde(default)]
        player_powers: Vec<Power>,
        #[serde(default)]
        turn: u16,
        /// The die roll for this turn (1-6). None if not yet rolled.
        #[serde(default)]
        die_roll: Option<u8>,
        /// The initial die roll before Abacus/Toolbox/Gambler's Brew (updated by Gambling Chip).
        #[serde(default)]
        initial_die_roll: Option<u8>,
        /// True once the die roll has been locked in and die relics have triggered this turn.
        /// Defaults to true when deserializing legacy combat fixtures without this field.
        #[serde(default = "default_true")]
        die_locked: bool,
        /// True if the player lost HP this turn (checked by BGInvinciblePlayerPower / Incense Burner).
        #[serde(default)]
        took_damage_this_turn: bool,
        /// Per-relic combat state (parallel to `GameState.relics`).
        #[serde(default)]
        relic_states: Vec<CombatRelicState>,
        /// IDs of the clickable powers already used this turn (`AbstractBGPower.onCooldown`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        used_powers: Vec<String>,
        /// Set for a fight inside an event room.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_rewards: Option<EventCombatRewards>,
        /// Per-combat RNG, seeded from the map node's seed.
        #[serde(skip)]
        rng: crate::rng::Rng,
    },
    CardReward {
        cards: Vec<Card>,
        #[serde(default = "default_true")]
        skippable: bool,
    },
    CombatRewards {
        rewards: Vec<Reward>,
        /// True when these rewards came from an Elite combat (used by Eggs' Act 2+ Elite check).
        #[serde(default)]
        from_elite: bool,
        /// True when closing this reward screen grants a random Curse (BGCalling Bell).
        #[serde(default)]
        curse_on_close: bool,
    },
    BossRelic {
        relics: Vec<crate::types::Relic>,
        #[serde(default)]
        cards: Vec<Card>,
    },
    Shop {
        cards: Vec<ShopCard>,
        relics: Vec<ShopRelic>,
        potions: Vec<ShopPotion>,
        purge_cost: Option<u16>,
    },
    Rest {
        options: Vec<String>,
    },
    Treasure,
    Grid {
        purpose: String,
        cards: Vec<Card>,
        #[serde(default)]
        skippable: bool,
        #[serde(default = "default_one")]
        remaining: u8,
        #[serde(default)]
        picked: Vec<Card>,
    },
    HandSelect {
        min_cards: u8,
        max_cards: u8,
        /// Each entry is (hand_index, card) — the hand_index refers to
        /// the card's position in the combat hand.
        cards: Vec<(u8, Card)>,
        /// Hand indices selected so far (applied when screen resolves).
        #[serde(default)]
        picked_indices: Vec<u8>,
        #[serde(default)]
        action: HandSelectAction,
    },
    DiscardSelect {
        cards: Vec<(u8, Card)>,
        #[serde(default)]
        destination: DiscardSelectDestination,
    },
    ExhaustSelect {
        cards: Vec<(u8, Card)>,
    },
    /// Scry screen (`BGGoldenEye` / `ScryAction(3)`): player chooses cards to discard
    /// in canonical increasing order via `PickGridCard` (using each card's original
    /// 0-based grid index to match CommunicationMod's live GRID), or `Proceed` to keep
    /// the rest on top of the draw pile in their original relative order.
    ScrySelect {
        cards: Vec<(u8, Card)>,
        #[serde(default)]
        kept: Vec<Card>,
    },
    TargetSelect {
        reason: TargetReason,
        #[serde(default)]
        effects: Vec<Effect>,
    },
    ChoiceSelect {
        #[serde(default)]
        choices: Vec<(String, Vec<Effect>)>,
        #[serde(default)]
        target_index: Option<u8>,
    },
    /// Energy selection screen for X-cost cards. The player chooses how much
    /// energy to spend; the resolved effects are then played via play_card_effects.
    /// This screen is only created at runtime — never deserialized.
    #[serde(skip)]
    XCostSelect {
        per_energy: Vec<Effect>,
        bonus: i16,
        card_type: crate::card_db::CardType,
        target: Option<u8>,
        max_energy: u8,
        damage_bonus: i16,
    },
    /// Cards drawn by Distilled Chaos, to be played for free: the player picks the order, and
    /// nothing is played until it is complete (`BGDistilledChaosChoice` offers every order as
    /// one choice; here it is one card per pick). The last card left needs no pick. The cards
    /// are still in hand.
    AutoPlaySelect {
        cards: Vec<Card>,
        /// Already picked, first to play first.
        order: Vec<Card>,
    },
    CustomScreen {
        screen_enum: String,
        options: Vec<String>,
    },
    GameOver {
        victory: bool,
    },
    Complete,
    ShopRoom,
    #[serde(rename = "main_menu")]
    MainMenu,
    Error {
        message: String,
    },
    Unknown {
        raw_screen_type: String,
    },
}

impl Screen {
    /// Create a Map screen from a map and a starting node index.
    /// Computes available_nodes from the start node's edges.
    pub fn new_map(map: &crate::map::ActMap, start_node: usize) -> Self {
        let start = &map.nodes[start_node];
        let available_nodes = vec![MapChoice {
            label: format!("{:?} ({},{})", start.kind, start.x, start.y),
            kind: start.kind,
            node_index: start_node,
        }];
        Screen::Map {
            current_node: start_node,
            available_nodes,
        }
    }

    /// Serialize this screen to a JSON value for training/summary use.
    /// Unlike serde Serialize, this handles all variants including those
    /// with non-serializable Effect fields.
    pub fn to_summary_json(&self) -> serde_json::Value {
        match self {
            Screen::XCostSelect { bonus, card_type, target, max_energy, .. } => {
                serde_json::json!({
                    "type": "x_cost_select",
                    "bonus": bonus,
                    "card_type": format!("{:?}", card_type),
                    "target": target,
                    "max_energy": max_energy,
                })
            }
            Screen::AutoPlaySelect { cards, order } => {
                serde_json::json!({
                    "type": "auto_play_select",
                    "cards": cards,
                    "order": order,
                })
            }
            Screen::TargetSelect { reason, .. } => {
                serde_json::json!({
                    "type": "target_select",
                    "reason": reason,
                })
            }
            Screen::ChoiceSelect { choices, target_index } => {
                let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
                serde_json::json!({
                    "type": "choice_select",
                    "choices": labels,
                    "target_index": target_index,
                })
            }
            Screen::HandSelect { min_cards, max_cards, cards, picked_indices, .. } => {
                serde_json::json!({
                    "type": "hand_select",
                    "min_cards": min_cards,
                    "max_cards": max_cards,
                    "cards": cards,
                    "picked_indices": picked_indices,
                })
            }
            // All other variants serialize fine with serde
            other => serde_json::to_value(other).unwrap_or_else(|e| {
                serde_json::json!({"type": "unknown", "error": e.to_string()})
            }),
        }
    }

    pub fn new_combat(encounter: impl Into<String>, seed: u64) -> Self {
        Screen::Combat {
            encounter: encounter.into(),
            monsters: vec![],
            turn_order: vec![],
            hand: vec![],
            draw_pile: vec![],
            discard_pile: vec![],
            exhaust_pile: vec![],
            player_block: 0,
            player_energy: 0,
            player_powers: vec![],
            turn: 0,
            die_roll: None,
            initial_die_roll: None,
            die_locked: true,
            took_damage_this_turn: false,
            relic_states: vec![],
            used_powers: vec![],
            event_rewards: None,
            rng: crate::rng::Rng::from_seed(seed),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventOption {
    pub label: String,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub reward_type: Option<String>,
    #[serde(default)]
    pub drawback: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapChoice {
    pub label: String,
    pub kind: MapNodeKind,
    #[serde(default)]
    pub node_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reward {
    #[serde(rename = "type")]
    pub reward_type: String,
    pub gold: Option<u16>,
    pub relic: Option<crate::types::Relic>,
    pub potion: Option<crate::types::Potion>,
    /// Cards offered by a CARD / UPGRADED_CARD / RARE_CARD reward. Drawn when the
    /// rewards screen is created, so skipping and reopening shows the same cards.
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Rewards of one screen with the same number are alternatives: taking one removes the
    /// others (`RewardItem.relicLink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group: Option<u8>,
}

impl Reward {
    fn new(reward_type: &str) -> Self {
        Reward {
            reward_type: reward_type.into(), gold: None, relic: None, potion: None, cards: Vec::new(),
            link_group: None,
        }
    }
    pub fn key(key: Key) -> Self {
        Reward::new(key.reward_type())
    }
    /// This reward as one of the alternatives of `group`.
    pub fn linked(self, group: u8) -> Self {
        Reward { link_group: Some(group), ..self }
    }
    pub fn gold(amount: u16) -> Self {
        Reward { gold: Some(amount), ..Reward::new("GOLD") }
    }
    pub fn card(cards: Vec<Card>) -> Self {
        Reward { cards, ..Reward::new("CARD") }
    }
    pub fn upgraded_card(cards: Vec<Card>) -> Self {
        Reward { cards, ..Reward::new("UPGRADED_CARD") }
    }
    pub fn rare_card(cards: Vec<Card>) -> Self {
        Reward { cards, ..Reward::new("RARE_CARD") }
    }
    pub fn potion(p: crate::types::Potion) -> Self {
        Reward { potion: Some(p), ..Reward::new("POTION") }
    }
    pub fn relic(r: crate::types::Relic) -> Self {
        Reward { relic: Some(r), ..Reward::new("RELIC") }
    }
    pub fn upgrade_card() -> Self {
        Reward::new("UPGRADE_CARD")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopCard {
    #[serde(flatten)]
    pub card: Card,
    pub price: Option<u16>,
    /// The third colorless card, which the mod keeps in its own list
    /// (`shopScreen.colorlessCards`); the other five are all in `coloredCards`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub second_row: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopRelic {
    pub id: String,
    pub name: String,
    pub price: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopPotion {
    pub id: String,
    pub name: String,
    pub price: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscardSelectDestination {
    #[default]
    DrawPile,
    Hand { cost_override: Option<i8> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandCard {
    #[serde(flatten)]
    pub card: Card,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_override: Option<i8>,
}
