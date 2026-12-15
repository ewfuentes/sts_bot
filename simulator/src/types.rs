use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub cost: i8,
    #[serde(rename = "type")]
    pub card_type: String,
    pub upgraded: bool,
}

fn default_relic_counter() -> i32 {
    -1
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Relic {
    pub id: String,
    pub name: String,
    #[serde(default = "default_relic_counter")]
    pub counter: i32,
    #[serde(default)]
    pub clickable: bool,
    #[serde(default)]
    pub pulsing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Potion {
    pub id: String,
    pub name: String,
}

/// One of the three keys that open Act 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Ruby,
    Emerald,
    Sapphire,
}

impl Key {
    pub const ALL: [Key; 3] = [Key::Ruby, Key::Emerald, Key::Sapphire];

    /// `RewardItem.RewardType` of the key as a reward. The Ruby Key never is one.
    pub fn reward_type(self) -> &'static str {
        match self {
            Key::Ruby => "RUBY_KEY",
            Key::Emerald => "EMERALD_KEY",
            Key::Sapphire => "SAPPHIRE_KEY",
        }
    }

    pub fn from_reward_type(reward_type: &str) -> Option<Key> {
        Self::ALL.into_iter().find(|k| k.reward_type() == reward_type)
    }
}

/// The keys the player has (`Settings.hasRubyKey` and so on).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub ruby: bool,
    pub emerald: bool,
    pub sapphire: bool,
}

impl Keys {
    pub fn has(&self, key: Key) -> bool {
        match key {
            Key::Ruby => self.ruby,
            Key::Emerald => self.emerald,
            Key::Sapphire => self.sapphire,
        }
    }

    pub fn add(&mut self, key: Key) {
        match key {
            Key::Ruby => self.ruby = true,
            Key::Emerald => self.emerald = true,
            Key::Sapphire => self.sapphire = true,
        }
    }

    pub fn all(&self) -> bool {
        Key::ALL.into_iter().all(|k| self.has(k))
    }

    pub fn is_empty(&self) -> bool {
        *self == Keys::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Power {
    pub id: String,
    pub amount: i32,
}

fn default_hits() -> u8 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonsterState {
    Alive,
    /// At 0 HP but still in combat until its next turn/revive (e.g. Slime Boss split,
    /// Awakened One rebirth, Darkling regrow). Not targetable; combat doesn't end.
    #[serde(alias = "dead_pending_summon")]
    HalfDead,
    /// Fully removed from combat (dead or escaped).
    Dead,
}

impl Default for MonsterState {
    fn default() -> Self {
        MonsterState::Alive
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Monster {
    pub id: String,
    pub name: String,
    pub hp: u16,
    pub max_hp: u16,
    #[serde(default)]
    pub block: u16,
    #[serde(default)]
    pub intent: String,
    pub damage: Option<i16>,
    #[serde(default = "default_hits")]
    pub hits: u8,
    #[serde(default)]
    pub powers: Vec<Power>,
    #[serde(default)]
    pub state: MonsterState,
    /// Current move index into the monster_db move table.
    #[serde(default)]
    pub move_index: u8,
    /// Per-instance move pattern, copied from monster_db at spawn time (or replaced at
    /// runtime by `Effect::SetMonsterPattern`, e.g. `BGCenturion` switching to Fury).
    /// Serialized as `move_order`: `DieRoll2`/`DieRoll3` as their 2- or 3-element index
    /// array, and a non-default `Fixed(n)` (`n != 0`) as a 1-element array `[n]`. Every
    /// other pattern (including table-fixed `Fixed(0)`) is omitted from JSON and restored
    /// from `monster_db` by `GameState::from_json`.
    #[serde(
        rename = "move_order",
        default,
        skip_serializing_if = "move_order::is_type_fixed",
        with = "move_order"
    )]
    pub pattern: crate::monster_db::MovePattern,
    /// True once a `once: true` lethal response (Champ, Time Eater, Awakened One) has fired.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lethal_response_used: bool,
    /// True while a "still up" lethal response is pending resolution (Champ, Time Eater:
    /// stays Alive/targetable at 0 HP until `ClearMonsterCannotLose` / `CanLoseAction`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_lose: bool,
    /// Horizontal position (`x` constructor argument in the mod; `drawX` is a constant plus `x`).
    /// Used by `SpawnMonsterAction` ordering and `SummonIntoFreeSlots`. `None` for live-game
    /// states from CommunicationMod (which does not report `x`) and non-summoning encounters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i16>,
}

/// Serde for `Monster.pattern`: `DieRoll2`/`DieRoll3` as their 2- or 3-element index array,
/// a non-default `Fixed(n)` (`n != 0`, set at runtime) as a 1-element array `[n]`, and
/// omitted otherwise so `GameState::from_json` restores the monster's table pattern.
mod move_order {
    use crate::monster_db::MovePattern;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn is_type_fixed(p: &MovePattern) -> bool {
        !matches!(
            p,
            MovePattern::DieRoll2(_) | MovePattern::DieRoll3(_) | MovePattern::Fixed(1..)
        )
    }

    pub fn serialize<S: Serializer>(p: &MovePattern, s: S) -> Result<S::Ok, S::Error> {
        match p {
            MovePattern::Fixed(idx) if *idx != 0 => s.collect_seq([idx]),
            MovePattern::DieRoll2(idx) => s.collect_seq(idx),
            MovePattern::DieRoll3(idx) => s.collect_seq(idx),
            _ => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<MovePattern, D::Error> {
        Ok(match Option::<Vec<u8>>::deserialize(d)?.as_deref() {
            Some(&[a]) => MovePattern::Fixed(a),
            Some(&[a, b]) => MovePattern::DieRoll2([a, b]),
            Some(&[a, b, c]) => MovePattern::DieRoll3([a, b, c]),
            // Absent/other: placeholder, restored from monster_db by GameState::from_json.
            _ => MovePattern::default(),
        })
    }
}
