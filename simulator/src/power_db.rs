use crate::effects::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    StartOfCombat,
    /// Fires at combat victory BEFORE EndOfCombat (e.g. BGMeatOnTheBone.endBattleMotBPatch).
    PreEndOfCombat,
    EndOfCombat,
    OnExhaust,
    OnDraw { card_type: crate::card_db::CardType },
    OnShuffle,
    /// Fires at end of player turn BEFORE in-hand end-of-turn cards (Metallicize).
    PlayerEndOfTurnPreCards,
    /// Fires at end of player turn AFTER in-hand end-of-turn cards (Combust, wildcard fallbacks, etc.).
    PlayerEndOfTurn,
    PlayerStartOfTurn,
    /// Fires at the start of a monster's turn, before its move (`BGBeatOfDeathPower.atStartOfTurn`).
    MonsterStartOfTurn,
    MonsterEndOfTurn,
    /// Fires after all monsters act and before the player's next turn (`atEndOfRound`,
    /// e.g. `BGZeroDamagePower`, `BGOrbWalkerPower`). Player and monster powers.
    EndOfRound,
    OnGainBlock,
    /// Monster took HP damage from any source (CurlUp, Shifting). Carries unblocked damage as event value.
    MonsterOnDamaged,
    /// Monster was hit by a player Attack (NORMAL damage), even if fully blocked (`BGSpikerPower.onAttacked`).
    MonsterOnHit,
    /// Monster was hit by a player Attack card and lost HP (Angry).
    MonsterOnAttacked,
    /// Monster took unblocked attack damage and still has > 0 HP (`BGReactivePower.onAttacked`).
    MonsterOnAttackedSurvived,
    /// Monster dealt unblocked non-thorns damage to the player (`BGPainfulStabsPower.onInflictDamage`).
    MonsterDealtDamage,
    MonsterOnDeath,
    /// Player played a card of the given type (`AbstractPower.onUseCard` / `AbstractRelic.onUseCard`
    /// in `UseCardAction.<init>`, e.g. `SharpHidePower`, `BGCuriosityPower`, `BGBirdFacedUrn`).
    /// Fires on every played card including auto-played cards and once per copy of a repeated card.
    PlayerOnPlay { card_type: crate::card_db::CardType },
    /// Player completely resolved a non-purged card (`AfterCompletelyResolveCardPower.onAfterCompletelyResolveCard`
    /// in `UseCardAction.update` after `if (purgeOnUse) return;`, e.g. `BGAngerPower`).
    /// Fires once per card (including auto-played cards, NOT on purged repeat copies).
    PlayerAfterResolve { card_type: crate::card_db::CardType },
    /// Player played any card (`AbstractPower.onAfterCardPlayed`, called from
    /// `CardGroup.triggerOnOtherCardPlayed` inside `AbstractPlayer.useCard`).
    /// Runs before the card's own queued effects. Player powers only.
    PlayerOnPlayAny,
    /// Fires after a played card's effects resolve (`AbstractPower.onAfterUseCard` in
    /// `UseCardAction.update`). Player and monster powers.
    PlayerAfterPlay,
}

#[derive(Debug, Clone)]
pub struct TriggeredEffect {
    pub trigger: Trigger,
    /// Effects queued to the back. The power's `amount` is substituted for any
    /// effect that uses it (e.g. Block(0) becomes Block(amount)).
    pub effects: &'static [Effect],
    /// Effects pushed to the front of the queue (execute before next trigger collection).
    /// Used for self-removal so multi-hit attacks don't double-trigger.
    pub front_effects: &'static [Effect],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerModifier {
    PreventBlockDecay,
    PreventDraw,
    RepeatAttack,
    RepeatSkill,
    SkillsCostZero,
    SkillsExhaust,
    /// While this power's amount > -1, overrides card play cost to `amount` (BGConfusionPower).
    CostOverrideFromAmount,
    /// While this power's amount <= 0, no card can be played (BGTimeWarpPower.canPlayCard).
    PlayLimitFromAmount,
    /// Caps NORMAL attack damage received above 1 to 1 after Strength, Weak, and Vulnerable
    /// and before Block (`BGFlightPower.atDamageFinalReceive`). Thorns and HP loss unaffected.
    CapAttackDamageAtOne,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackingRule {
    /// Add `amount` to existing power's amount (default).
    Add,
    /// Add `amount` to existing power's amount, capped at `max` (also caps initial application).
    AddCapped(i32),
    /// Replace existing power's amount with `amount`.
    Replace,
    /// Keep existing power unchanged (no-op if already present).
    KeepExisting,
}

pub struct PowerInfo {
    pub id: &'static str,
    pub triggers: &'static [TriggeredEffect],
    pub modifiers: &'static [PowerModifier],
    pub stacking: StackingRule,
    /// If true, the power is not removed when its amount is 0 or below.
    /// Explicit removal with `i16::MIN` still removes it.
    pub keep_non_positive: bool,
}

impl PowerInfo {
    const DEFAULT: Self = Self {
        id: "",
        triggers: &[],
        modifiers: &[],
        stacking: StackingRule::Add,
        keep_non_positive: false,
    };
}

/// Maximum Strength in the Board Game.
pub const MAX_STRENGTH: i32 = 8;

/// In a triggered `ApplyPower`, an amount replaced by minus the triggering
/// power's amount (as 0 is replaced by its amount; `i16::MIN` removes the power).
const NEGATED_AMOUNT: i16 = i16::MIN + 1;

/// In a triggered effect, an amount replaced by the trigger's event value (e.g.
/// damage dealt, for `BGShiftingPower` granting Block equal to damage taken).
pub const EVENT_VALUE: i16 = i16::MIN + 2;

/// Same as `EVENT_VALUE` for `u16`-parameterized effects (`MonsterBlock`).
pub const EVENT_VALUE_U16: u16 = u16::MAX;

static POWERS: &[PowerInfo] = &[
    PowerInfo {
        id: "FeelNoPain",
        triggers: &[TriggeredEffect {
            trigger: Trigger::OnExhaust,
            effects: &[Effect::Block(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGDarkEmbrace",
        triggers: &[TriggeredEffect {
            trigger: Trigger::OnExhaust,
            effects: &[Effect::Draw(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Evolve",
        triggers: &[TriggeredEffect {
            trigger: Trigger::OnDraw { card_type: crate::card_db::CardType::Status },
            effects: &[Effect::Draw(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "FireBreathing",
        triggers: &[
            TriggeredEffect {
                trigger: Trigger::OnDraw { card_type: crate::card_db::CardType::Status },
                effects: &[Effect::DamageFixedAll(0)],
                front_effects: &[],
            },
            TriggeredEffect {
                trigger: Trigger::OnDraw { card_type: crate::card_db::CardType::Curse },
                effects: &[Effect::DamageFixedAll(0)],
                front_effects: &[],
            },
        ],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Metallicize",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurnPreCards,
            effects: &[Effect::Block(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGCombust",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::DamageFixedAll(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGBerserk",
        triggers: &[TriggeredEffect {
            trigger: Trigger::OnExhaust,
            effects: &[Effect::DamageFixedAll(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "DemonForm",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerStartOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "Strength", amount: 0 }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Barricade",
        triggers: &[],
        modifiers: &[PowerModifier::PreventBlockDecay],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Blur",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerStartOfTurn,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "Blur",
                amount: -1,
            }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::PreventBlockDecay],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGAkabeko",
        triggers: &[],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGOneTurnRetain Cards",
        triggers: &[],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGJuggernaut",
        triggers: &[TriggeredEffect {
            trigger: Trigger::OnGainBlock,
            effects: &[Effect::DamageFixedTargetSelect { amount: 0, reason: crate::screen::TargetReason::Pending }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGDoubleAttack",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "BGDoubleAttack", amount: i16::MIN }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::RepeatAttack],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGBurst",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "BGBurst", amount: i16::MIN }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::RepeatSkill],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGIntangible",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerStartOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "BGIntangible", amount: i16::MIN }],
            front_effects: &[],
        }],
        modifiers: &[],
        stacking: StackingRule::KeepExisting,
        keep_non_positive: true,
    },
    PowerInfo {
        id: "BGTriggerAnyDieAbilityPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::RemoveTriggerDiePower {
                power_id: "BGTriggerAnyDieAbilityPower",
                activate_fallback: true,
            }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGTrigger2DieAbilityPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::RemoveTriggerDiePower {
                power_id: "BGTrigger2DieAbilityPower",
                activate_fallback: true,
            }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGTriggerCharonsAshesPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::RemoveTriggerDiePower {
                power_id: "BGTriggerCharonsAshesPower",
                activate_fallback: false,
            }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGCorruption",
        triggers: &[],
        modifiers: &[PowerModifier::SkillsCostZero, PowerModifier::SkillsExhaust],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Ritual",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterEndOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "Strength", amount: 0 }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    // Temporary Strength (Flex): at the end of the player's turn, lose the
    // Strength gained, then remove this power (the base game's LoseStrengthPower,
    // which the mod's GainTemporaryStrengthIfNotCappedAction applies).
    PowerInfo {
        id: "LoseStrength",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[
                Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "Strength", amount: NEGATED_AMOUNT },
                Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "LoseStrength", amount: i16::MIN },
            ],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "NoDrawPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerEndOfTurn,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "NoDrawPower", amount: -1 }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::PreventDraw],
        ..PowerInfo::DEFAULT
    },
    // Monster reactive powers
    PowerInfo {
        id: "BGCurlUp",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnDamaged,
            effects: &[Effect::MonsterBlock(0)],
            front_effects: &[
                Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "BGCurlUp", amount: i16::MIN },
            ],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGSporeCloud",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnDeath,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::Player, power_id: "BGVulnerable", amount: 0 }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Angry",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnAttacked,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "Strength", amount: 0 }],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGSharpHide",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlay { card_type: crate::card_db::CardType::Attack },
            effects: &[Effect::ThornsToPlayer(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGAnger",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterResolve { card_type: crate::card_db::CardType::Skill },
            effects: &[Effect::ThornsToPlayer(0)],
            front_effects: &[],
        }],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGSplit",
        triggers: &[],
        modifiers: &[],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "Strength",
        triggers: &[],
        modifiers: &[],
        stacking: StackingRule::AddCapped(MAX_STRENGTH),
        keep_non_positive: false,
    },
    // Act 2 hallway powers
    PowerInfo {
        id: "BGFlight",
        triggers: &[],
        modifiers: &[PowerModifier::CapAttackDamageAtOne],
        stacking: StackingRule::KeepExisting,
        ..PowerInfo::DEFAULT
    },
    // Act 2 elite & boss powers
    PowerInfo {
        // BGPainfulStabsPower (powers/BGPainfulStabsPower.java:14-38):
        // unblocked non-thorns attack damage to the player adds 1 Dazed to the draw pile.
        id: "BGPainful Stabs",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterDealtDamage,
            effects: &[Effect::AddCardToPile { card_id: "Dazed", pile: crate::effects::Pile::Draw, count: 1 }],
            front_effects: &[],
        }],
        modifiers: &[],
        stacking: StackingRule::KeepExisting,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGChampPhase2WarningPower (powers/BGChampPhase2WarningPower.java:7-26):
        // marker power indicating Champ is still in phase 1 (removed on phase 2 transition).
        id: "BGChampPhase2WarningPower",
        triggers: &[],
        modifiers: &[],
        stacking: StackingRule::KeepExisting,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGConfusion",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlayAny,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "BGConfusion",
                amount: -1,
            }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::CostOverrideFromAmount],
        stacking: StackingRule::Replace,
        keep_non_positive: true,
    },
];

#[cfg(test)]
static TEST_POWERS: &[PowerInfo] = &[
    PowerInfo {
        id: "__test_add_capped",
        stacking: StackingRule::AddCapped(5),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_replace",
        stacking: StackingRule::Replace,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_keep_existing",
        stacking: StackingRule::KeepExisting,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_keep_non_positive",
        stacking: StackingRule::Add,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_cost_override",
        modifiers: &[PowerModifier::CostOverrideFromAmount],
        stacking: StackingRule::Replace,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_play_limit",
        modifiers: &[PowerModifier::PlayLimitFromAmount],
        stacking: StackingRule::Replace,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_confusion",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlayAny,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "__test_confusion",
                amount: -1,
            }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::CostOverrideFromAmount],
        stacking: StackingRule::Replace,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_on_play_any_block",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlayAny,
            effects: &[Effect::Block(0)],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_after_play_block",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[Effect::Block(0)],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_after_play_countdown",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "__test_after_play_countdown",
                amount: -1,
            }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::PlayLimitFromAmount],
        stacking: StackingRule::Add,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_after_play_monster_str",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "Strength",
                amount: 0,
            }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_spiker",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnHit,
            effects: &[],
            front_effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::Player,
                power_id: "__test_spiker_procced",
                amount: 0,
            }],
        }],
        stacking: StackingRule::AddCapped(5),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_spiker_procced",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[
                Effect::ThornsToPlayer(0),
                Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "__test_spiker_procced",
                    amount: i16::MIN,
                },
            ],
            front_effects: &[],
        }],
        stacking: StackingRule::Replace,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_reactive",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnAttackedSurvived,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "Strength",
                amount: 1,
            }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_shifting",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnDamaged,
            effects: &[],
            front_effects: &[Effect::Block(EVENT_VALUE)],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_painful_stabs",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterDealtDamage,
            effects: &[Effect::AddCardToPile {
                card_id: "Dazed",
                pile: crate::effects::Pile::Draw,
                count: 1,
            }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_beat_of_death",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterStartOfTurn,
            effects: &[Effect::ThornsToPlayer(0)],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_monster_sot_str",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterStartOfTurn,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "Strength",
                amount: 0,
            }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_zero_damage_eor",
        triggers: &[TriggeredEffect {
            trigger: Trigger::EndOfRound,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "__test_zero_damage_eor",
                amount: i16::MIN,
            }],
            front_effects: &[],
        }],
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_orb_walker_eor",
        triggers: &[TriggeredEffect {
            trigger: Trigger::EndOfRound,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "Strength",
                amount: 0,
            }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "__test_after_resolve_attack",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterResolve { card_type: crate::card_db::CardType::Attack },
            effects: &[Effect::Block(0)],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
];

pub fn lookup(id: &str) -> Option<&'static PowerInfo> {
    if let Some(info) = POWERS.iter().find(|p| p.id == id) {
        return Some(info);
    }
    #[cfg(test)]
    if let Some(info) = TEST_POWERS.iter().find(|p| p.id == id) {
        return Some(info);
    }
    None
}

/// Stacking rule and non-positive retention for `id` (defaults: Add, remove at <= 0).
pub fn stacking_rule(id: &str) -> (StackingRule, bool) {
    lookup(id)
        .map(|info| (info.stacking, info.keep_non_positive))
        .unwrap_or((StackingRule::Add, false))
}

/// Check whether any active power has the given modifier.
pub fn has_modifier(modifier: PowerModifier, powers: &[crate::types::Power]) -> bool {
    powers.iter().any(|power| {
        lookup(&power.id)
            .map(|info| info.modifiers.contains(&modifier))
            .unwrap_or(false)
    })
}

/// Find the first active power (amount > 0) that has the given modifier,
/// returning its id.
pub fn find_active_modifier(modifier: PowerModifier, powers: &[crate::types::Power]) -> Option<String> {
    powers.iter().find(|power| {
        power.amount > 0
            && lookup(&power.id)
                .map(|info| info.modifiers.contains(&modifier))
                .unwrap_or(false)
    }).map(|p| p.id.clone())
}

/// If any power with `CostOverrideFromAmount` has `amount > -1`, return that cost
/// (`BGConfusionPower.hasEnoughEnergyPatch`, `BGConfusionPower.ConfusionUseCardPatch`,
/// `BGXCostCardAction` constructor).
pub fn cost_override(powers: &[crate::types::Power]) -> Option<i8> {
    powers.iter().find_map(|power| {
        if power.amount > -1
            && lookup(&power.id)
                .map(|info| info.modifiers.contains(&PowerModifier::CostOverrideFromAmount))
                .unwrap_or(false)
        {
            Some(power.amount.clamp(0, i8::MAX as i32) as i8)
        } else {
            None
        }
    })
}

/// Check whether card play is currently allowed by all `PlayLimitFromAmount` powers
/// (`BGTimeWarpPower.canPlayCard`: returns false when `amount <= 0`).
pub fn can_play_cards(powers: &[crate::types::Power]) -> bool {
    !powers.iter().any(|power| {
        power.amount <= 0
            && lookup(&power.id)
                .map(|info| info.modifiers.contains(&PowerModifier::PlayLimitFromAmount))
                .unwrap_or(false)
    })
}

/// Check whether the player can afford to play a card with `base_cost` and `card_type`
/// given `powers` and current `energy`.
///
/// Matches `AbstractCard.hasEnoughEnergy` + `BGConfusionPower.hasEnoughEnergyPatch`:
/// - `base_cost < -1` (unplayable Status/Curse) is never affordable.
/// - `SkillsCostZero` (`BGCorruptionPower.freeToPlayPatch`) makes Skills free.
/// - `base_cost == -1` (X-cost) has `costForTurn == -1 <= energy`, so always affordable.
/// - If `CostOverrideFromAmount` has `amount > 0` and `energy >= amount`, returns `true`
///   (`BGConfusionPower.hasEnoughEnergyPatch`); otherwise continues to `energy >= base_cost`.
///   (`BGConfusionPower.canPlay` does not override `AbstractPower.canPlayCard`, so an active
///   cost override never rejects a card that `energy >= base_cost` would allow.)
pub fn can_afford(
    base_cost: i8,
    card_type: crate::card_db::CardType,
    powers: &[crate::types::Power],
    energy: u8,
) -> bool {
    if base_cost < -1 {
        return false;
    }
    if card_type == crate::card_db::CardType::Skill
        && has_modifier(PowerModifier::SkillsCostZero, powers)
    {
        return true;
    }
    if base_cost == -1 {
        return true;
    }
    if let Some(override_cost) = cost_override(powers) {
        if override_cost > 0 && energy as i8 >= override_cost {
            return true;
        }
    }
    energy as i8 >= base_cost
}

/// Compute the energy cost paid when playing a card after applying cost-modifying powers.
/// Used by `Action::PlayCard`; affordability is checked separately by `can_afford`
/// (in the mod, `BGConfusionPower.hasEnoughEnergyPatch` and `ConfusionUseCardPatch` can
/// disagree when `energy < override_cost` but `energy >= base_cost`, clamping energy at 0).
pub fn get_modified_cost(
    base_cost: i8,
    card_type: crate::card_db::CardType,
    powers: &[crate::types::Power],
) -> i8 {
    // Unplayable cards (Status/Curse, cost -2) remain unplayable.
    if base_cost < -1 {
        return base_cost;
    }

    // X-cost cards (base_cost == -1): an active CostOverrideFromAmount power fixes
    // exactEnergyCost = power.amount (`BGXCostCardAction` constructor, lines 82-88).
    if base_cost == -1 {
        if let Some(override_cost) = cost_override(powers) {
            return override_cost;
        }
        return -1;
    }

    // Corruption (`SkillsCostZero` -> `BGCorruptionPower.freeToPlayPatch`) makes Skills
    // `freeToPlay() == true`, which skips energy spend in
    // `BGConfusionPower.ConfusionUseCardPatch` (line 186: `!c.freeToPlay()`).
    if card_type == crate::card_db::CardType::Skill
        && has_modifier(PowerModifier::SkillsCostZero, powers)
    {
        return 0;
    }

    // Active CostOverrideFromAmount (`BGConfusionPower`, amount > -1) overrides both
    // printed cost and per-turn cost overrides (`c.costForTurn > -1`).
    if let Some(override_cost) = cost_override(powers) {
        return override_cost;
    }

    base_cost
}

pub struct TriggeredEffects {
    /// Effects to push to the back of the queue (normal ordering).
    pub back: Vec<(Effect, crate::effects::ResolvedTarget)>,
    /// Effects to push to the front of the queue (execute before next trigger collection).
    pub front: Vec<(Effect, crate::effects::ResolvedTarget)>,
}

/// Collect all effects that should fire for the given trigger,
/// scanning both player powers and all living monsters' powers in turn order.
pub fn collect_all_triggered_effects(
    trigger: Trigger,
    player_powers: &[crate::types::Power],
    monsters: &[crate::types::Monster],
    turn_order: &[usize],
) -> TriggeredEffects {
    use crate::effects::ResolvedTarget;
    let mut result = TriggeredEffects { back: Vec::new(), front: Vec::new() };

    // Player powers
    collect_from_powers(trigger, player_powers, ResolvedTarget::Player, 0, &mut result);

    // Monster powers in turn order
    for i in crate::screen::monster_turn_order(monsters, turn_order) {
        let monster = &monsters[i];
        if monster.state == crate::types::MonsterState::Alive {
            collect_from_powers(trigger, &monster.powers, ResolvedTarget::Monster(i as u8), 0, &mut result);
        }
    }

    result
}

/// Collect triggered effects from a single power source.
/// `owner` identifies who holds these powers — used to resolve `_Self` effects
/// (e.g. `ResolvedTarget::Monster(idx)` for a monster's Ritual power,
/// `ResolvedTarget::Player` for a player's DemonForm power).
pub fn collect_triggered_effects(
    trigger: Trigger,
    powers: &[crate::types::Power],
    owner: crate::effects::ResolvedTarget,
) -> TriggeredEffects {
    collect_triggered_effects_with_value(trigger, powers, owner, 0)
}

/// Collect triggered effects from a single power source, passing a numeric
/// `event_value` (e.g. damage dealt) that replaces `EVENT_VALUE` / `EVENT_VALUE_U16`.
pub fn collect_triggered_effects_with_value(
    trigger: Trigger,
    powers: &[crate::types::Power],
    owner: crate::effects::ResolvedTarget,
    event_value: i32,
) -> TriggeredEffects {
    let mut result = TriggeredEffects { back: Vec::new(), front: Vec::new() };
    collect_from_powers(trigger, powers, owner, event_value, &mut result);
    result
}

fn collect_from_powers(
    trigger: Trigger,
    powers: &[crate::types::Power],
    owner: crate::effects::ResolvedTarget,
    event_value: i32,
    result: &mut TriggeredEffects,
) {
    for power in powers {
        if let Some(info) = lookup(&power.id) {
            for te in info.triggers {
                if te.trigger == trigger {
                    for effect in te.effects {
                        result.back.push((substitute_amount(effect, power, event_value), owner));
                    }
                    for effect in te.front_effects {
                        result.front.push((substitute_amount(effect, power, event_value), owner));
                    }
                }
            }
        }
    }
}


fn substitute_amount(effect: &Effect, power: &crate::types::Power, event_value: i32) -> Effect {
    let amt = power.amount;
    match effect {
        Effect::Block(0) => Effect::Block(amt as i16),
        Effect::Block(EVENT_VALUE) => Effect::Block(event_value as i16),
        Effect::MonsterBlock(0) => Effect::MonsterBlock(amt as u16),
        Effect::MonsterBlock(EVENT_VALUE_U16) => Effect::MonsterBlock(event_value.max(0) as u16),
        Effect::Draw(0) => Effect::Draw(amt as u8),
        Effect::DamageFixed(EVENT_VALUE) => Effect::DamageFixed(event_value as i16),
        Effect::DamageFixedAll(0) => Effect::DamageFixedAll(amt as i16),
        Effect::DamageFixedAll(EVENT_VALUE) => Effect::DamageFixedAll(event_value as i16),
        Effect::ThornsToPlayer(0) => Effect::ThornsToPlayer(amt as i16),
        Effect::ThornsToPlayer(EVENT_VALUE) => Effect::ThornsToPlayer(event_value as i16),
        Effect::DamageFixedTargetSelect { amount: 0, reason: crate::screen::TargetReason::Pending } => {
            Effect::DamageFixedTargetSelect {
                amount: amt as i16,
                reason: crate::screen::TargetReason::Power(power.clone()),
            }
        }
        Effect::ApplyPower { target, power_id, amount: 0 } => Effect::ApplyPower {
            target: *target, power_id, amount: amt as i16,
        },
        Effect::ApplyPower { target, power_id, amount: NEGATED_AMOUNT } => Effect::ApplyPower {
            target: *target, power_id, amount: -(amt as i16),
        },
        Effect::ApplyPower { target, power_id, amount: EVENT_VALUE } => Effect::ApplyPower {
            target: *target, power_id, amount: event_value as i16,
        },
        other => other.clone(),
    }
}

/// Return a sorted list of all known power IDs.
pub fn all_power_ids() -> Vec<&'static str> {
    let mut ids: Vec<&str> = POWERS
        .iter()
        .map(|p| p.id)
        .collect();
    // Powers used in code but not in the POWERS table
    for extra in &["BGVulnerable", "BGWeakened", "LoseStrength"] {
        if !ids.contains(extra) {
            ids.push(extra);
        }
    }
    ids.sort();
    ids
}
