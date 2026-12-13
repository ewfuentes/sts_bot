use crate::effects::{Effect, EffectTarget};
use crate::power_db::{Trigger, TriggeredEffect};
use crate::screen::TargetReason;

/// Specification for a `DieControlledRelic` (BoardGame/relics/DieControlledRelic.java).
pub struct DieRelicSpec {
    /// Die faces (1..=6) that trigger `effects` automatically on lock-in.
    pub faces: &'static [u8],
    /// Effects queued when `faces` matches `final_roll`.
    pub effects: &'static [Effect],
    /// Effects queued when activated via a wildcard (`activateDieAbility`).
    pub wildcard_effects: &'static [Effect],
    /// True if the relic implements `NilrysCodexCompatible` (eligible for `[2]`-wildcard).
    pub nilrys_codex_compatible: bool,
    /// Optional special face that grants a wildcard power on lock-in (e.g. `(6, "BGTriggerAnyDieAbilityPower")`).
    pub wildcard_grant: Option<(u8, &'static str)>,
}

pub struct RelicInfo {
    pub id: &'static str,
    pub triggers: &'static [TriggeredEffect],
    /// Persistent counter set on acquisition (e.g. Some(3) for Eggs & Wing Boots; None => -1).
    pub initial_counter: Option<i32>,
    /// Immediate effects queued when the relic is gained via Effect::GainRelic.
    pub on_equip: &'static [Effect],
    /// Number of combat-scoped uses initialized at battle start (e.g. 1 for Abacus/Toolbox/Gambling Chip/Red Skull).
    pub combat_uses: u8,
    pub die_ability: Option<DieRelicSpec>,
}

const fn passive_relic(id: &'static str, triggers: &'static [TriggeredEffect]) -> RelicInfo {
    RelicInfo { id, triggers, initial_counter: None, on_equip: &[], combat_uses: 0, die_ability: None }
}

const fn die_relic(
    id: &'static str,
    faces: &'static [u8],
    effects: &'static [Effect],
    nilrys_codex_compatible: bool,
) -> RelicInfo {
    RelicInfo {
        id,
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            faces,
            effects,
            wildcard_effects: effects,
            nilrys_codex_compatible,
            wildcard_grant: None,
        }),
    }
}

static RELICS: &[RelicInfo] = &[
    // ── Starter relics ──
    RelicInfo {
        id: "BoardGame:BGTheDieRelic",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            faces: &[4, 5],
            effects: &[Effect::Block(1)],
            wildcard_effects: &[Effect::Block(1)],
            nilrys_codex_compatible: false,
            wildcard_grant: Some((6, "BGTriggerAnyDieAbilityPower")),
        }),
    },
    passive_relic(
        "BoardGame:BurningBlood",
        &[TriggeredEffect {
            trigger: Trigger::EndOfCombat,
            effects: &[Effect::Heal(1)],
            front_effects: &[],
        }],
    ),
    // ── Start-of-combat relics ──
    passive_relic(
        "BGAnchor",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::Block(2)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGBag of Preparation",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::Draw(2)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGBlood Vial",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::Heal(1)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGLantern",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::GainEnergy(1)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGMutagenicStrength",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::GainTemporaryStrength(1)],
            front_effects: &[],
        }],
    ),
    // ── End-of-combat relics ──
    passive_relic(
        "BGBlack Blood",
        &[TriggeredEffect {
            trigger: Trigger::EndOfCombat,
            effects: &[Effect::Heal(2)],
            front_effects: &[],
        }],
    ),
    // BGMeatOnTheBone.endBattleMotBPatch.endBattle: fires BEFORE onVictory (Burning/Black Blood).
    passive_relic(
        "BGMeat on the Bone",
        &[TriggeredEffect {
            trigger: Trigger::PreEndOfCombat,
            effects: &[Effect::HealToMinHP(4)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGGolden Idol",
        &[TriggeredEffect {
            trigger: Trigger::EndOfCombat,
            effects: &[Effect::GainGold(1)],
            front_effects: &[],
        }],
    ),
    // ── End-of-turn relics ──
    passive_relic(
        "BGOrichalcum",
        &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::OrichalcumBlock],
            front_effects: &[],
        }],
    ),
    // ── Passive / trigger / counter relics (Batch 1) ──
    passive_relic(
        "BGFrozenCore",
        &[TriggeredEffect {
            trigger: Trigger::StartOfCombat,
            effects: &[Effect::ApplyPower {
                target: EffectTarget::Player,
                power_id: "Metallicize",
                amount: 1,
            }],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGBird Faced Urn",
        &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlay { card_type: crate::card_db::CardType::Power },
            effects: &[Effect::Block(1)],
            front_effects: &[],
        }],
    ),
    passive_relic(
        "BGDu-Vu Doll",
        &[TriggeredEffect {
            trigger: Trigger::OnDraw { card_type: crate::card_db::CardType::Curse },
            effects: &[Effect::GainTemporaryStrength(1)],
            front_effects: &[],
        }],
    ),
    // BGRedSkull.onShuffle: triggers once per combat on first shuffle (not clickable).
    RelicInfo {
        id: "BGRed Skull",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 1,
        die_ability: None,
    },
    passive_relic("BGIce Cream", &[]),
    passive_relic("BGRing of the Serpent", &[]),
    passive_relic("BGOmamori", &[]),
    RelicInfo {
        id: "BGOld Coin",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::GainGold(10)],
        combat_uses: 0,
        die_ability: None,
    },
    // BGDiscardedOldCoin (SPECIAL tier, no effect): obtained when BGOld Coin is drawn in a ShopRoom.
    passive_relic("BGDiscardedOld Coin", &[]),
    passive_relic("BGSsserpentHead", &[]),
    passive_relic("BGWhite Beast Statue", &[]),
    passive_relic("BGPeace Pipe", &[]),
    passive_relic("BGRegal Pillow", &[]),
    RelicInfo {
        id: "BGMolten Egg 2",
        triggers: &[],
        initial_counter: Some(3),
        on_equip: &[],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGToxic Egg 2",
        triggers: &[],
        initial_counter: Some(3),
        on_equip: &[],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGWingedGreaves",
        triggers: &[],
        initial_counter: Some(3),
        on_equip: &[],
        combat_uses: 0,
        die_ability: None,
    },
    // ── Die-modifier relics (once per combat; event integration in Batch 6) ──
    RelicInfo { id: "BGGambling Chip", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGTheAbacus", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGToolbox", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    // ── Single-mode die-controlled relics (Batch 3a) ──
    die_relic("BGCaptainsWheel", &[3], &[Effect::Block(3)], false),
    die_relic("BGHappy Flower", &[3, 4], &[Effect::GainEnergy(1)], false),
    die_relic("BGHornCleat", &[1, 2], &[Effect::Block(1)], true),
    die_relic(
        "BGIncense Burner",
        &[6],
        &[Effect::ApplyPower {
            target: EffectTarget::Player,
            power_id: "BGIntangible",
            amount: 1,
        }],
        false,
    ),
    die_relic("BGInkBottle", &[5, 6], &[Effect::Draw(1)], false),
    die_relic("BGMercury Hourglass", &[1, 2], &[Effect::DamageFixedAll(1)], true),
    die_relic(
        "BGNecronomicon",
        &[1],
        &[Effect::ApplyPower {
            target: EffectTarget::Player,
            power_id: "BGDoubleAttack",
            amount: 1,
        }],
        false,
    ),
    die_relic("BGOddly Smooth Stone", &[4], &[Effect::Block(2)], false),
    die_relic(
        "BGPen Nib",
        &[5],
        &[Effect::ApplyPowerTargetSelect { power_id: "BGVulnerable", amount: 1 }],
        false,
    ),
    die_relic("BGPocketwatch", &[3], &[Effect::Draw(3)], false),
    die_relic(
        "BGRedMask",
        &[5, 6],
        &[Effect::ApplyPowerTargetSelect { power_id: "BGWeakened", amount: 1 }],
        false,
    ),
    die_relic(
        "BGStoneCalendar",
        &[4],
        &[Effect::DamageFixedTargetSelect { amount: 4, reason: TargetReason::Pending }],
        false,
    ),
    die_relic("BGSundial", &[2], &[Effect::GainEnergy(2)], true),
    die_relic(
        "BGTheBoot",
        &[4, 5, 6],
        &[Effect::DamageFixedTargetSelect { amount: 1, reason: TargetReason::Pending }],
        false,
    ),
    die_relic("BGTungstenRod", &[5], &[Effect::Block(3)], false),
    die_relic("BGVajra", &[2], &[Effect::GainTemporaryStrength(1)], true),
];

/// Collect triggered effects from all relics the player owns.
pub fn collect_relic_triggered_effects(
    trigger: Trigger,
    relics: &[crate::types::Relic],
) -> Vec<(Effect, crate::effects::ResolvedTarget)> {
    let mut result = Vec::new();
    for relic in relics {
        if let Some(info) = lookup(&relic.id) {
            for te in info.triggers {
                if te.trigger == trigger {
                    for effect in te.effects {
                        result.push((effect.clone(), crate::effects::ResolvedTarget::NoTarget));
                    }
                }
            }
        }
    }
    result
}

pub fn lookup(id: &str) -> Option<&'static RelicInfo> {
    RELICS.iter().find(|r| r.id == id)
}

/// Initial combat-scoped uses for a relic at battle start (0 if not combat-use-limited).
pub fn combat_initial_uses(id: &str) -> u8 {
    lookup(id).map_or(0, |r| r.combat_uses)
}

/// Starter relics that every Ironclad run starts with (not in `pools::RELICS`).
pub const STARTER_RELICS: &[&str] = &[
    "BoardGame:BurningBlood",
    "BoardGame:BGTheDieRelic",
];

/// Special-tier relics obtained outside normal pools (e.g. BGDiscardedOld Coin in ShopRoom).
pub const SPECIAL_RELICS: &[&str] = &[
    "BGDiscardedOld Coin",
];

/// Sorted IDs of every relic a player can hold: starter relics, special relics,
/// implemented ones, plus everything in the relic and boss-relic pools.
pub fn all_relic_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = STARTER_RELICS.iter().copied()
        .chain(SPECIAL_RELICS.iter().copied())
        .chain(RELICS.iter().map(|r| r.id))
        .chain(crate::pools::RELICS.iter().copied())
        .chain(crate::pools::BOSS_RELICS.iter().copied())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// IDs of all relics currently defined in `relic_db::RELICS`.
pub fn implemented_relic_ids() -> Vec<&'static str> {
    RELICS.iter().map(|r| r.id).collect()
}
