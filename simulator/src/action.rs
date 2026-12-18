use serde::{Deserialize, Serialize};

use crate::map::MapNodeKind;
use crate::types::Card;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    TravelTo {
        kind: MapNodeKind,
        label: String,
        choice_index: u8,
    },
    PickNeowBlessing {
        label: String,
        choice_index: u8,
        #[serde(default)]
        reward_type: Option<String>,
        #[serde(default)]
        drawback: Option<String>,
    },
    /// A button on the quick start screen (`Screen::QuickStart`); `choice_index` is its
    /// position among the screen's buttons.
    PickQuickStartOption {
        label: String,
        choice_index: u8,
    },
    PickEventOption {
        label: String,
        choice_index: u8,
        #[serde(default)]
        reward_type: Option<String>,
        #[serde(default)]
        drawback: Option<String>,
    },
    TakeCard {
        card: Card,
        choice_index: u8,
    },
    SkipCardReward,
    TakeReward {
        choice_index: u8,
    },
    /// Take a card from a combat card reward without opening a sub-screen.
    /// Offered only when the reward's cards are known (offline simulation).
    TakeRewardCard {
        card: Card,
        reward_index: u8,
        card_index: u8,
    },
    PickBossRelic {
        choice_index: u8,
    },
    SkipBossRelic,
    BuyCard {
        card: Card,
        price: u16,
        choice_index: u8,
    },
    BuyRelic {
        relic: String,
        price: u16,
        choice_index: u8,
    },
    BuyPotion {
        potion: String,
        price: u16,
        choice_index: u8,
    },
    Purge {
        price: u16,
        choice_index: u8,
    },
    LeaveShop,
    Rest {
        choice_index: u8,
    },
    Smith {
        choice_index: u8,
    },
    /// Take the Ruby Key at a rest site (`RecallOption`).
    Recall {
        choice_index: u8,
    },
    OpenChest {
        choice_index: u8,
    },
    PickGridCard {
        card: Card,
        choice_index: u8,
    },
    PickHandCard {
        card: Card,
        choice_index: u8,
    },
    PickChoice {
        label: String,
        choice_index: u8,
    },
    PickDiscard {
        card: Card,
        choice_index: u8,
    },
    PickExhaust {
        card: Card,
        choice_index: u8,
    },
    PickTarget {
        reason: crate::screen::TargetReason,
        target_index: u8,
        target_name: String,
    },
    PickAutoPlay {
        card: Card,
        choice_index: u8,
    },
    PickCustomScreenOption {
        label: String,
        choice_index: u8,
    },
    PlayCard {
        card: Card,
        hand_index: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        target_index: Option<u8>,
        #[serde(skip_serializing_if = "Option::is_none")]
        target_name: Option<String>,
    },
    EndTurn,
    UsePotion {
        slot: u8,
        label: String,
    },
    DiscardPotion {
        slot: u8,
    },
    /// Activate a clickable relic, die modifier (Gambling Chip), or wildcard die relic.
    UseRelic {
        relic_index: u8,
        relic_id: String,
        #[serde(default)]
        clickable_index: u8,
    },
    /// Right-click a clickable power (`AbstractBGPower.onRightClick`, e.g. Mayhem).
    /// `power_index` is its position among the player's powers.
    UsePower {
        power_index: u8,
        power_id: String,
    },
    /// Explicitly lock in the tentative combat die roll to `roll` (1..=6),
    /// consuming The Abacus, Toolbox, or Gambler's Brew if `roll != initial_die_roll`.
    LockInDie {
        roll: u8,
    },
    Proceed,
    Skip,
}

impl Action {
    pub fn to_commod_command(&self) -> String {
        match self {
            Action::TravelTo { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickNeowBlessing { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickQuickStartOption { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickEventOption { choice_index, .. } => format!("choose {}", choice_index),
            Action::TakeCard { choice_index, .. } => format!("choose {}", choice_index),
            Action::SkipCardReward => "skip".to_string(),
            Action::TakeReward { choice_index, .. } => format!("choose {}", choice_index),
            // Two steps in the live game (open the reward, then pick the card). The live
            // game hides reward cards until opened, so translated states never offer this.
            Action::TakeRewardCard { reward_index, card_index, .. } => {
                format!("choose {}\nchoose {}", reward_index, card_index)
            }
            Action::PickBossRelic { choice_index, .. } => format!("choose {}", choice_index),
            Action::SkipBossRelic => "skip".to_string(),
            Action::BuyCard { choice_index, .. } => format!("choose {}", choice_index),
            Action::BuyRelic { choice_index, .. } => format!("choose {}", choice_index),
            Action::BuyPotion { choice_index, .. } => format!("choose {}", choice_index),
            Action::Purge { choice_index, .. } => format!("choose {}", choice_index),
            Action::LeaveShop => "return".to_string(),
            Action::Rest { choice_index, .. } => format!("choose {}", choice_index),
            Action::Smith { choice_index, .. } => format!("choose {}", choice_index),
            Action::Recall { choice_index } => format!("choose {}", choice_index),
            Action::OpenChest { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickGridCard { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickHandCard { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickChoice { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickDiscard { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickExhaust { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickTarget { target_index, .. } => format!("choose {}", target_index),
            Action::PickAutoPlay { choice_index, .. } => format!("choose {}", choice_index),
            Action::PickCustomScreenOption { choice_index, .. } => format!("choose {}", choice_index),
            Action::PlayCard { hand_index, target_index, .. } => match target_index {
                Some(t) => format!("play {} {}", hand_index + 1, t),
                None => format!("play {}", hand_index + 1),
            },
            Action::EndTurn => "end".to_string(),
            Action::UsePotion { slot, .. } => format!("potion use {}", slot),
            Action::DiscardPotion { slot } => format!("potion discard {}", slot),
            Action::UseRelic { clickable_index, .. } => format!("relic {}", clickable_index),
            // CommunicationMod needs a "power" command for this, like "relic" and "lock_die".
            Action::UsePower { power_index, .. } => format!("power {}", power_index),
            Action::LockInDie { roll } => format!("lock_die {}", roll),
            Action::Proceed => "proceed".to_string(),
            Action::Skip => "skip".to_string(),
        }
    }
}
