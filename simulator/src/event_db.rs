use serde::{Deserialize, Serialize};

use crate::card_db::{CardRarity, CardType};
use crate::effects::{DieOutcome, Effect};
use crate::encounter_db::EncounterPool;
use crate::static_data::{self, StaticStr};

pub struct EventInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub options: &'static [EventOptionInfo],
}

/// What an option needs to be offered (checked by `GameState::meets_event_condition`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum EventCondition {
    MinGold(u16),
    HasRelic(#[serde(deserialize_with = "static_data::str")] StaticStr),
    /// `CardGroup.hasUpgradableCards`.
    HasUpgradableCard,
    /// `CardGroup.getPurgeableCards` is not empty.
    HasPurgeableCard,
    /// A purgeable card of one of these rarities.
    HasPurgeableCardOfRarity(
        #[serde(deserialize_with = "static_data::slice")] &'static [CardRarity],
    ),
    /// `AbstractPlayer.hasAnyPotions`.
    HasPotion,
    /// `AbstractBGRelic.getAllPayableRelics` is not empty.
    HasTradeableRelic,
    /// Every one of these.
    All(#[serde(deserialize_with = "static_data::slice")] &'static [EventCondition]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventOptionInfo {
    #[serde(deserialize_with = "static_data::str")]
    pub label: StaticStr,
    #[serde(deserialize_with = "static_data::slice")]
    pub effects: &'static [Effect],
    pub condition: Option<EventCondition>,
}

static ACT1_EVENTS: &[EventInfo] = &[
    EventInfo {
        id: "BGThe Library",
        name: "The Library",
        options: &[
            EventOptionInfo { label: "Read", effects: &[Effect::ChooseCardReward], condition: None },
            EventOptionInfo { label: "Sleep", effects: &[Effect::Heal(3)], condition: None },
        ],
    },
    EventInfo {
        id: "BGGolden Idol",
        name: "Golden Idol",
        options: &[
            EventOptionInfo { label: "Take the Idol", effects: &[Effect::GainRandomRelic, Effect::LoseHP(1)], condition: None },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    EventInfo {
        id: "BGGolden Wing",
        name: "Golden Wing",
        options: &[
            EventOptionInfo { label: "Pray", effects: &[Effect::LoseHP(2), Effect::PurgeFromDeck], condition: None },
            EventOptionInfo { label: "Steal", effects: &[Effect::GainGold(2)], condition: None },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    EventInfo {
        id: "BGBig Fish",
        name: "Big Fish",
        options: &[
            EventOptionInfo { label: "Banana (Heal 2 HP)", effects: &[Effect::Heal(2)], condition: None },
            EventOptionInfo { label: "Donut (Upgrade a Strike)", effects: &[Effect::UpgradeStrike], condition: None },
            EventOptionInfo { label: "Box (Relic + Curse)", effects: &[Effect::GainRandomRelic, Effect::GainRandomCurse], condition: None },
            EventOptionInfo { label: "Remove a Strike", effects: &[Effect::RemoveStrike], condition: None },
        ],
    },
    EventInfo {
        id: "BGThe Cleric",
        name: "The Cleric",
        options: &[
            EventOptionInfo { label: "Heal (1 gold)", effects: &[Effect::LoseGold(1), Effect::Heal(3)], condition: Some(EventCondition::MinGold(1)) },
            EventOptionInfo { label: "Upgrade (2 gold)", effects: &[Effect::LoseGold(2), Effect::UpgradeFromDeck], condition: Some(EventCondition::MinGold(2)) },
            EventOptionInfo { label: "Purify (3 gold)", effects: &[Effect::LoseGold(3), Effect::PurgeFromDeck], condition: Some(EventCondition::MinGold(3)) },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    EventInfo {
        id: "BGBonfire Elementals",
        name: "Bonfire Elementals",
        options: &[
            EventOptionInfo { label: "Offer a Card", effects: &[Effect::BonfireOffer], condition: None },
        ],
    },
    // ── Medium events ──
    EventInfo {
        id: "BGLiving Wall",
        name: "Living Wall",
        options: &[
            EventOptionInfo { label: "Forget (Purge)", effects: &[Effect::PurgeFromDeck], condition: None },
            EventOptionInfo { label: "Change (Transform)", effects: &[Effect::TransformFromDeck], condition: None },
            EventOptionInfo { label: "Grow (Upgrade)", effects: &[Effect::UpgradeFromDeck], condition: None },
        ],
    },
    EventInfo {
        id: "BGTransmorgrifier",
        name: "Transmogrifier",
        options: &[
            EventOptionInfo { label: "Transform 1 Card", effects: &[Effect::TransformFromDeck], condition: None },
            EventOptionInfo { label: "Tempt Fate (Transform 2 + Curse)", effects: &[Effect::TransformFromDeck, Effect::TransformFromDeck, Effect::GainRandomCurse], condition: None },
        ],
    },
    EventInfo {
        id: "BGUpgrade Shrine",
        name: "Upgrade Shrine",
        options: &[
            EventOptionInfo { label: "Upgrade a Card", effects: &[Effect::UpgradeFromDeck], condition: None },
            EventOptionInfo { label: "Gamble (2 dmg, upgrade 1-2 random)", effects: &[Effect::LoseHP(2), Effect::UpgradeRandomCards], condition: None },
        ],
    },
    // ── Die roll events ──
    EventInfo {
        id: "BGAccursed Blacksmith",
        name: "Accursed Blacksmith",
        options: &[
            EventOptionInfo {
                label: "Forge (Upgrade + 2 dmg)",
                effects: &[Effect::LoseHP(2), Effect::UpgradeFromDeck],
                condition: None,
            },
            EventOptionInfo {
                label: "Rummage (Roll for relic)",
                effects: &[
                    Effect::GainRandomRelic,
                    Effect::EventDieRoll { seed: 0, auto_apply_relics: true, outcomes: &[
                        DieOutcome { min: 1, max: 3, effects: &[Effect::GainRandomCurse] },
                        DieOutcome { min: 4, max: 6, effects: &[] },
                    ] },
                ],
                condition: None,
            },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGGremlinWheelGame.applyResult. The relic is on a reward screen; the rest just happens.
    EventInfo {
        id: "BGWheel of Change",
        name: "Wheel of Change",
        options: &[
            EventOptionInfo {
                label: "Spin the Wheel",
                effects: &[Effect::EventDieRoll { seed: 0, auto_apply_relics: false, outcomes: &[
                    DieOutcome { min: 1, max: 1, effects: &[Effect::GainGold(4)] },
                    DieOutcome { min: 2, max: 2, effects: &[Effect::OpenRelicReward] },
                    DieOutcome { min: 3, max: 3, effects: &[Effect::FullHeal] },
                    DieOutcome { min: 4, max: 4, effects: &[Effect::GainSecondRandomCurse] },
                    DieOutcome { min: 5, max: 5, effects: &[Effect::PurgeFromDeck] },
                    DieOutcome { min: 6, max: 6, effects: &[Effect::LoseHP(2)] },
                ] }],
                condition: None,
            },
        ],
    },
    EventInfo {
        id: "BGLab",
        name: "Lab",
        options: &[
            EventOptionInfo {
                label: "Search",
                effects: &[Effect::EventDieRoll { seed: 0, auto_apply_relics: true, outcomes: &[
                    DieOutcome { min: 1, max: 3, effects: &[Effect::GainRandomPotion] },
                    DieOutcome { min: 4, max: 6, effects: &[Effect::GainRandomPotion, Effect::GainRandomPotion] },
                ] }],
                condition: None,
            },
        ],
    },
];

/// Events the mod registers for `BGTheCity` at A0-A2, apart from `BGWheel of Change`
/// (`BGGremlinWheelGame`, shared with Act 1). `BoardGame.java` also registers these for Act 2
/// at A3 and above: `BGTheMausoleum`, `BGForgottenAltar`, `BGHallwayEncounter` (twice) and
/// `BGMerchantEncounter`.
///
/// Introductory and closing screens with a single button are left out. Options that the mod
/// shows locked are not offered.
static ACT2_EVENTS: &[EventInfo] = &[
    // BGGoldShrine.java:65-88. There is no leave option (line 45 is commented out).
    EventInfo {
        id: "BGGolden Shrine",
        name: "Golden Shrine",
        options: &[
            EventOptionInfo { label: "Pray (Gain 2 Gold)", effects: &[Effect::GainGold(2)], condition: None },
            EventOptionInfo { label: "Desecrate (Gain 7 Gold + Curse)", effects: &[Effect::GainGold(7), Effect::GainRandomCurse], condition: None },
        ],
    },
    // BGCursedTome.java:102-139.
    EventInfo {
        id: "BGCursed Tome",
        name: "Cursed Tome",
        options: &[
            EventOptionInfo { label: "Curse (Choose a Rare Card)", effects: &[Effect::GainRandomCurse, Effect::ChooseRareCardReward], condition: None },
            EventOptionInfo { label: "Lose 2 HP (Random Rare Card)", effects: &[Effect::LoseHP(2), Effect::GainRandomRareCard], condition: None },
            EventOptionInfo { label: "Lose 1 HP (Choose a Card)", effects: &[Effect::LoseHP(1), Effect::ChooseCardReward], condition: None },
        ],
    },
    // BGBackToBasics.java:71-118.
    EventInfo {
        id: "BGBack to Basics",
        name: "Ancient Writing",
        options: &[
            EventOptionInfo { label: "Elegance (Remove a Card)", effects: &[Effect::PurgeFromDeck], condition: None },
            EventOptionInfo { label: "Simplicity (Upgrade a Strike and a Defend)", effects: &[Effect::UpgradeStrike, Effect::UpgradeStarterDefend], condition: None },
        ],
    },
    // BGDrugDealer.java:50-80. No option is ever locked; with nothing to upgrade, or fewer
    // than 2 cards to transform, the mod gets stuck (its own TODO, line 42).
    EventInfo {
        id: "BGDrug Dealer",
        name: "Augmenter",
        options: &[
            EventOptionInfo { label: "Lose 1 HP (Upgrade a Card)", effects: &[Effect::LoseHP(1), Effect::UpgradeFromDeck], condition: None },
            EventOptionInfo { label: "Lose 2 HP (Transform 2 Cards)", effects: &[Effect::LoseHP(2), Effect::TransformFromDeckCount(2)], condition: None },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGDesigner.java:161-230. The removal checks the whole deck, not its purgeable cards
    // (line 171); the two only differ above A0.
    EventInfo {
        id: "BGDesigner",
        name: "Designer In-Spire",
        options: &[
            EventOptionInfo {
                label: "Adjustments (2 Gold: Upgrade)",
                effects: &[Effect::LoseGold(2), Effect::UpgradeFromDeck],
                condition: Some(EventCondition::All(&[EventCondition::MinGold(2), EventCondition::HasUpgradableCard])),
            },
            EventOptionInfo {
                label: "Clean Up (3 Gold: Remove)",
                effects: &[Effect::LoseGold(3), Effect::PurgeFromDeck],
                condition: Some(EventCondition::All(&[EventCondition::MinGold(3), EventCondition::HasPurgeableCard])),
            },
            EventOptionInfo {
                label: "Full Service (5 Gold: Remove and Upgrade)",
                effects: &[Effect::LoseGold(5), Effect::PurgeFromDeck, Effect::UpgradeFromDeck],
                condition: Some(EventCondition::All(&[EventCondition::MinGold(5), EventCondition::HasUpgradableCard])),
            },
            EventOptionInfo { label: "Punch (Lose 1 HP)", effects: &[Effect::LoseHP(1)], condition: None },
        ],
    },
    // BGWomanInBlue.java:38-86.
    EventInfo {
        id: "BGThe Woman in Blue",
        name: "The Woman in Blue",
        options: &[
            EventOptionInfo { label: "Buy 1 Potion (2 Gold)", effects: &[Effect::LoseGold(2), Effect::OpenPotionRewards { count: 1 }], condition: Some(EventCondition::MinGold(2)) },
            EventOptionInfo { label: "Buy 2 Potions (3 Gold)", effects: &[Effect::LoseGold(3), Effect::OpenPotionRewards { count: 2 }], condition: Some(EventCondition::MinGold(3)) },
            EventOptionInfo { label: "Leave (Lose 1 HP)", effects: &[Effect::LoseHP(1)], condition: None },
        ],
    },
    // BGBeggar.java:33-110.
    EventInfo {
        id: "BGBeggar",
        name: "Old Beggar",
        options: &[
            EventOptionInfo { label: "Offer Gold (2 Gold: Remove a Card)", effects: &[Effect::LoseGold(2), Effect::PurgeFromDeck], condition: Some(EventCondition::MinGold(2)) },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGKnowingSkull.java:107-223: one or two of the three rewards, 1 HP each.
    EventInfo {
        id: "BGKnowing Skull",
        name: "Knowing Skull",
        options: &[
            EventOptionInfo {
                label: SKULL_POTION.label,
                effects: &[Effect::LoseHP(1), Effect::DrawAndGainPotion, Effect::OfferEventOptions { seed: 0, options: &[SKULL_GOLD, SKULL_CARD, LEAVE] }],
                condition: None,
            },
            EventOptionInfo {
                label: SKULL_GOLD.label,
                effects: &[Effect::LoseHP(1), Effect::GainGold(3), Effect::OfferEventOptions { seed: 0, options: &[SKULL_POTION, SKULL_CARD, LEAVE] }],
                condition: None,
            },
            EventOptionInfo {
                label: SKULL_CARD.label,
                effects: &[Effect::LoseHP(1), Effect::ChooseCardReward, Effect::OfferEventOptions { seed: 0, options: &[SKULL_POTION, SKULL_GOLD, LEAVE] }],
                condition: None,
            },
        ],
    },
    // BGANoteForYourself.java:57-100. The mod offers one 3-card reward from another
    // character's reward deck (Silent, Defect or Watcher), and the Defect's also gives a
    // `BGPrismaticShard`. None of those cards exist here, so the only option is to take nothing.
    EventInfo {
        id: "BGANoteForYourself",
        name: "A Note for Yourself",
        options: &[
            EventOptionInfo { label: "Take Nothing", effects: &[], condition: None },
        ],
    },
    // BGColosseum.java:48-74. There is no way to avoid the fight.
    EventInfo {
        id: "BGColosseum",
        name: "The Colosseum",
        options: &[
            EventOptionInfo {
                label: "Fight an Encounter",
                effects: &[Effect::StartEventCombat { pool: EncounterPool::Strong, relic: false, upgraded_cards: false, act: None, encounter_rewards: true }],
                condition: None,
            },
            EventOptionInfo {
                label: "Fight an Elite",
                effects: &[Effect::StartEventCombat { pool: EncounterPool::Elite, relic: true, upgraded_cards: true, act: None, encounter_rewards: true }],
                condition: None,
            },
        ],
    },
    // BGNloth.java:52-151. The relic is picked in the constructor and not shown to the player.
    EventInfo {
        id: "BGNloth",
        name: "N'loth",
        options: &[
            EventOptionInfo {
                label: "Give a Random Relic (Choose a Rare Card)",
                effects: &[Effect::LoseRandomTradeableRelic, Effect::ChooseRareCardReward],
                condition: Some(EventCondition::HasTradeableRelic),
            },
            EventOptionInfo {
                label: "Give a Potion (Random Rare Card)",
                effects: &[Effect::ChoosePotionToLose { then: &[Effect::GainRandomRareCard] }],
                condition: Some(EventCondition::HasPotion),
            },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGWeMeetAgain.java:55-170. Attacking has no effect on the player.
    EventInfo {
        id: "BGWeMeetAgain",
        name: "We Meet Again!",
        options: &[
            EventOptionInfo { label: "Give 4 Gold (Relic)", effects: &[Effect::LoseGold(4), Effect::GainRandomRelic], condition: Some(EventCondition::MinGold(4)) },
            EventOptionInfo { label: "Give a Relic (Relic)", effects: &[Effect::ChooseRelicToLose, Effect::GainRandomRelic], condition: Some(EventCondition::HasTradeableRelic) },
            EventOptionInfo {
                label: "Give a Card (Relic)",
                effects: &[Effect::PurgeFromDeckOfRarity(UNCOMMON_OR_RARE), Effect::GainRandomRelic],
                condition: Some(EventCondition::HasPurgeableCardOfRarity(UNCOMMON_OR_RARE)),
            },
            EventOptionInfo { label: "Attack", effects: &[], condition: None },
        ],
    },
    // BGTheJoust.java:108-283. Any wager wins 6 Gold on a 4 or more. A wagered die relic or
    // brew is gone before the roll.
    EventInfo {
        id: "BGTheJoust",
        name: "The Joust",
        options: &[
            EventOptionInfo { label: "Bet 2 Gold (Win 6)", effects: &[Effect::LoseGold(2), JOUST_ROLL], condition: Some(EventCondition::MinGold(2)) },
            EventOptionInfo { label: "Bet a Relic (Win 6 Gold)", effects: &[Effect::ChooseRelicToLose, JOUST_ROLL], condition: Some(EventCondition::HasTradeableRelic) },
            EventOptionInfo { label: "Bet a Potion (Win 6 Gold)", effects: &[Effect::ChoosePotionToLose { then: &[] }, JOUST_ROLL], condition: Some(EventCondition::HasPotion) },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
];

const UNCOMMON_OR_RARE: &[CardRarity] = &[CardRarity::Uncommon, CardRarity::Rare];
const LEAVE: EventOptionInfo = EventOptionInfo { label: "Leave", effects: &[], condition: None };
// The second question still charges 1 HP each: only the cost of the reward already taken went up.
const SKULL_POTION: EventOptionInfo = EventOptionInfo { label: "A Pick Me Up? (Lose 1 HP, Potion)", effects: &[Effect::LoseHP(1), Effect::DrawAndGainPotion], condition: None };
const SKULL_GOLD: EventOptionInfo = EventOptionInfo { label: "Riches? (Lose 1 HP, 3 Gold)", effects: &[Effect::LoseHP(1), Effect::GainGold(3)], condition: None };
const SKULL_CARD: EventOptionInfo = EventOptionInfo { label: "Success? (Lose 1 HP, Choose a Card)", effects: &[Effect::LoseHP(1), Effect::ChooseCardReward], condition: None };
const JOUST_ROLL: Effect = Effect::EventDieRoll { seed: 0, auto_apply_relics: true, outcomes: &[
    DieOutcome { min: 1, max: 3, effects: &[] },
    DieOutcome { min: 4, max: 6, effects: &[Effect::GainGold(6)] },
] };

/// Events the mod registers for `BGTheBeyond` at A0-A2 (`BoardGame.java:794-805`), apart from
/// `ACT3_SHARED_EVENTS`. At A3 and above it also registers `BGHallwayEncounter` (twice) and
/// `BGMerchantEncounter`. Screens and options are left out as for `ACT2_EVENTS`.
static ACT3_EVENTS: &[EventInfo] = &[
    // BGPurificationShrine.java:34-110. No option is ever locked: with no curses, the second one
    // does nothing. With nothing to remove, the first one gets the mod stuck on an empty grid.
    EventInfo {
        id: "BGPurificationShrine",
        name: "Purifier",
        options: &[
            EventOptionInfo { label: "Pray (Remove a Card)", effects: &[Effect::PurgeFromDeck], condition: None },
            EventOptionInfo { label: "Cleanse (Remove All Curses)", effects: &[Effect::PurgeAllOfType(CardType::Curse)], condition: None },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGMindBloom.java:48-140.
    EventInfo {
        id: "BGMindBloom",
        name: "Mind Bloom",
        options: &[
            // The event isn't on the list of those whose fights give the encounter's own rewards
            // (AbstractBGDungeon.addGoldToRewardsPatch, addPotionToRewardsPatch).
            EventOptionInfo {
                label: "I am War (Fight an Act 1 Boss, Relic)",
                effects: &[Effect::StartEventCombat { pool: EncounterPool::Boss, relic: true, upgraded_cards: false, act: Some(1), encounter_rewards: false }],
                condition: None,
            },
            // The grid opens first, but the HP is lost before a card can be picked. With fewer
            // than 2 cards to upgrade, the mod gets stuck on the grid.
            EventOptionInfo { label: "I am Awake (Lose 3 HP, Upgrade 2 Cards)", effects: &[Effect::LoseHP(3), Effect::UpgradeFromDeckCount(2)], condition: None },
            EventOptionInfo { label: "I am Rich (Gain 5 Gold)", effects: &[Effect::GainGold(5)], condition: None },
            // Unlike other events, this one doesn't call removeCardFromRewardDeck.
            EventOptionInfo { label: "I am Healthy (Full Heal + Curse)", effects: &[Effect::FullHeal, Effect::GainRandomCurseKeepInPool], condition: None },
        ],
    },
    // BGTombRedMask.java: wearing BGRedMask grants 6 Gold; paying all gold grants a random relic.
    EventInfo {
        id: "BGTombRedMask",
        name: "Tomb of Lord Red Mask",
        options: &[
            EventOptionInfo {
                label: "Pay all Gold (Gain Relic)",
                effects: &[Effect::LoseAllGold, Effect::GainRandomRelic],
                condition: None,
            },
            EventOptionInfo {
                label: "Don the Red Mask (Gain 6 Gold)",
                effects: &[Effect::GainGold(6)],
                condition: Some(EventCondition::HasRelic("BGRedMask")),
            },
            EventOptionInfo { label: "Leave", effects: &[], condition: None },
        ],
    },
    // BGFalling.java:46-177. The introduction doesn't show the three cards yet.
    EventInfo {
        id: "BGFalling",
        name: "Falling",
        options: &[
            EventOptionInfo { label: "Continue (Lose 1 of 3 Random Cards)", effects: &[Effect::PurgeOneOfRandomCards(3)], condition: None },
        ],
    },
    // BGSecretPortal.java:33-82. There is no way to refuse (line 34 is commented out).
    EventInfo {
        id: "BGSecretPortal",
        name: "Secret Portal",
        options: &[
            EventOptionInfo { label: "Enter the Portal", effects: &[Effect::GainRelicById("BGSecretPortalRelic")], condition: None },
        ],
    },
    // BGWindingHalls.java:58-115.
    EventInfo {
        id: "BGWindingHalls",
        name: "Winding Halls",
        options: &[
            EventOptionInfo { label: "Embrace Madness (2 Random Cards)", effects: &[Effect::GainRandomCards(2)], condition: None },
            EventOptionInfo { label: "Focus (Heal 3 HP + Curse)", effects: &[Effect::Heal(3), Effect::GainRandomCurse], condition: None },
            EventOptionInfo { label: "Retrace Your Steps (Lose 2 HP)", effects: &[Effect::LoseHP(2)], condition: None },
        ],
    },
    // BGSensoryStone.java:53-110. The HP is lost as the rewards open, before any is taken.
    EventInfo {
        id: "BGSensoryStone",
        name: "Sensory Stone",
        options: &[
            EventOptionInfo { label: "Recall (Choose a Colorless Card)", effects: &[Effect::OpenNeowCardRewards { count: 1, colorless: true }], condition: None },
            EventOptionInfo {
                label: "Recall 2 (Lose 2 HP, Choose 2 Colorless Cards)",
                effects: &[Effect::LoseHP(2), Effect::OpenNeowCardRewards { count: 2, colorless: true }],
                condition: None,
            },
        ],
    },
    // BGTheMoaiHead.java:49-101. The damage is NORMAL without an owner; nothing outside combat
    // tells it apart from HP loss.
    EventInfo {
        id: "BGTheMoaiHead",
        name: "The Moai Head",
        options: &[
            EventOptionInfo { label: "Offer a Relic (Gain its Price)", effects: &[Effect::SellChosenRelic], condition: Some(EventCondition::HasTradeableRelic) },
            EventOptionInfo { label: "Jump Inside (Full Heal, Lose 2 HP)", effects: &[Effect::FullHeal, Effect::LoseHP(2)], condition: None },
        ],
    },
    // BGFaceTrader.java:56-131. The gold and leave buttons are never shown. The new relic can be
    // given right back. If none can be given, none is lost; the mod only checks for that when
    // the new relic is BGOld Coin, and gets stuck if it is BGNinjaScroll.
    EventInfo {
        id: "BGFaceTrader",
        name: "Face Trader",
        options: &[
            EventOptionInfo { label: "Take and Give (Gain a Relic, then Lose One)", effects: &[Effect::GainRandomRelic, Effect::ChooseRelicToLose], condition: None },
        ],
    },
];

/// Act 3 events that are also in an earlier act's table.
static ACT3_SHARED_EVENTS: &[&str] = &["BGWheel of Change", "BGBonfire Elementals", "BGANoteForYourself"];

/// Act 4's only event (`dungeons/BGTheEnding.java`), where Shield and Spear would be at
/// Ascension 11. The real one has no buttons: after a thought bubble the player can walk on.
static ACT4_EVENTS: &[EventInfo] = &[EventInfo {
    id: "FakeMonsterRoomEvent",
    name: "Empty Room",
    options: &[EventOptionInfo { label: "Proceed", effects: &[], condition: None }],
}];

pub fn lookup(id: &str) -> Option<&'static EventInfo> {
    ACT1_EVENTS
        .iter()
        .chain(ACT2_EVENTS)
        .chain(ACT3_EVENTS)
        .chain(ACT4_EVENTS)
        .find(|e| e.id == id)
}

/// Events whose room keeps the potion popup closed, so potions can't be used or discarded
/// (`AbstractBGPotion.java:21-33` checks `getCurrRoom().event`). That lasts until the player
/// enters the next room, not just until the event is over.
static POTION_LOCKING_EVENTS: &[&str] = &["BGNloth", "BGTheJoust"];

/// Whether potions are locked in this event's room.
pub fn locks_potions(id: &str) -> bool {
    POTION_LOCKING_EVENTS.contains(&id)
}

/// Get all Act 1 event IDs.
pub fn act1_event_ids() -> Vec<&'static str> {
    ACT1_EVENTS.iter().map(|e| e.id).collect()
}

/// Get all Act 2 event IDs (`BoardGame.java`: events registered for `BGTheCity`).
pub fn act2_event_ids() -> Vec<&'static str> {
    std::iter::once("BGWheel of Change").chain(ACT2_EVENTS.iter().map(|e| e.id)).collect()
}

/// Get all Act 3 event IDs (`BoardGame.java`: events registered for `BGTheBeyond`).
pub fn act3_event_ids() -> Vec<&'static str> {
    ACT3_SHARED_EVENTS.iter().copied().chain(ACT3_EVENTS.iter().map(|e| e.id)).collect()
}

/// Get all Act 4 event IDs.
pub fn act4_event_ids() -> Vec<&'static str> {
    ACT4_EVENTS.iter().map(|e| e.id).collect()
}
