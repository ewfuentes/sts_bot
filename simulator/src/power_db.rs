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
    /// Monster took HP damage from any source (Shifting). Carries unblocked damage as event value.
    MonsterOnDamaged,
    /// Monster took HP damage of type NORMAL or THORNS, so not from an attack that hit zero times
    /// (`BGCurlUpPower.onAttacked`).
    MonsterOnNormalOrThornsDamage,
    /// Monster was hit by a player Attack (NORMAL damage), even if fully blocked (`BGSpikerPower.onAttacked`).
    MonsterOnHit,
    /// Monster was hit by NORMAL damage that no card dealt (Explosive Potion), even if fully
    /// blocked. Fires after `MonsterOnHit`.
    MonsterOnHitWithoutCard,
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
    /// `UseCardAction.update`), and after a Shiv that isn't a card (`CheckAfterUseCardAction`).
    /// Player and monster powers.
    PlayerAfterPlay,
    /// Like `PlayerAfterPlay`, for powers that don't count such a Shiv (`onAfterUseCard` with a
    /// `card instanceof BGShivSurrogate` check, as in `BGTimeWarpPower`).
    PlayerAfterPlayRealCard,
    /// Player used a card of any type that is not purged on use (`AbstractPower.onUseCard` with
    /// a `!card.purgeOnUse` check, as in `BGFreeCardPower`). Fires for auto-played cards, and
    /// once per repeated card (the purged first copy doesn't count; nor does Anger, which
    /// purges itself). Player powers only.
    PlayerOnUseUnpurged,
    /// The player applied `power_id` to a monster (`AbstractPower.onApplyPower` with the player
    /// as source), from a card, potion or relic. Collected before the power is applied, so the
    /// event value is the amount applied, not the stack's growth. Player powers only;
    /// `TargetEnemy` in its effects is the monster.
    PlayerAppliedPower { power_id: &'static str },
    /// The player lost a Power card they had played: its power ended and the card was exhausted
    /// (The Bomb going off). Player and monster powers.
    PlayerLostPowerCard,
}

/// Condition on a triggered effect, checked when the trigger fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerCondition {
    /// The player's hand is empty.
    HandEmpty,
    /// The power's amount is exactly this.
    AmountIs(i32),
    /// The power's amount is more than this.
    AmountAbove(i32),
    /// Whether the hand is being discarded at the end of the turn
    /// (`BGToggleDiscardingAtEndOfTurnFlagAction`).
    DiscardingHand(bool),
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
    /// Every card is free to play (`BGFreeCardPower`'s `freeToPlay` patch).
    AllCardsFree,
    /// The player's starter Strikes and Defends get this power's amount as extra base damage or
    /// Block (`BGApotheosisPower`).
    StarterCardBonus,
    /// Adds this power's amount to the owner's NORMAL attack damage, like Strength
    /// (`StrengthPower.atDamageGive` in `BGUncappedStrengthPower`).
    AttackDamageDealtBonus,
    /// Adds this power's amount to the NORMAL attack damage the owner takes, before Vulnerable
    /// doubles it (`BGSlowPower.atDamageReceive`).
    AttackDamageTakenBonus,
    /// All damage to the owner becomes 0, before Block: attacks, fixed damage and HP loss
    /// (`BGIntangiblePower`). The hits still count as hits.
    TakesNoDamage,
    /// Damage of any kind left after the owner's Block is capped at this power's amount, which
    /// goes down by what gets through (`BGInvinciblePower`'s `decrementBlock` patch).
    DamagePoolFromAmount,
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
    /// Every application is its own instance (powers the mod gives a fresh ID each time).
    Separate,
}

/// A power the player can right-click (`AbstractBGPower.clickable`), once per turn.
#[derive(Debug, Clone, Copy)]
pub struct ClickAbility {
    /// Effects to queue. The power's amount is substituted as in `TriggeredEffect::effects`.
    pub effects: &'static [Effect],
    /// Queue the effects once per stack instead of once.
    pub per_stack: bool,
    /// Uses itself when the player ends the turn, if not used yet (`autoActivate`).
    pub auto_activate: bool,
}

pub struct PowerInfo {
    pub id: &'static str,
    pub triggers: &'static [TriggeredEffect],
    /// Like `triggers`, but only if the condition holds when the trigger fires. Collected
    /// after this power's `triggers`.
    pub conditional_triggers: &'static [(TriggerCondition, TriggeredEffect)],
    pub modifiers: &'static [PowerModifier],
    pub stacking: StackingRule,
    /// How much higher an `AddCapped` cap is on a monster that is about to lose one stack to
    /// the attack being played (`BGVulnerablePower.stackPower` with `BGVulnerableProccedPower`).
    pub extra_cap_before_tick: i32,
    /// The power that marks a monster about to lose one stack of this one for a hit that no
    /// card dealt.
    pub tick_marker: Option<&'static str>,
    /// If true, the power is not removed when its amount is 0 or below.
    /// Explicit removal with `i16::MIN` still removes it.
    pub keep_non_positive: bool,
    /// If true, the power starts at 0 when the player already took damage this turn.
    pub zero_if_damaged_this_turn: bool,
    /// While the owner has this other power, a new application of this one doesn't stick
    /// (`BGWeakPower.onInitialApplication`).
    pub blocked_by: Option<&'static str>,
    pub click: Option<ClickAbility>,
}

impl PowerInfo {
    const DEFAULT: Self = Self {
        id: "",
        triggers: &[],
        conditional_triggers: &[],
        modifiers: &[],
        stacking: StackingRule::Add,
        extra_cap_before_tick: 0,
        tick_marker: None,
        keep_non_positive: false,
        zero_if_damaged_this_turn: false,
        blocked_by: None,
        click: None,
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

/// In a triggered effect, an amount replaced by the power's amount times the event value
/// (`BGSadisticPower`).
const AMOUNT_TIMES_EVENT: i16 = i16::MIN + 3;

/// Same as `EVENT_VALUE` for `u16`-parameterized effects (`MonsterBlock`).
pub const EVENT_VALUE_U16: u16 = u16::MAX;

/// A monster's power that loses 1 stack at the end of its turn, stopping at 1.
macro_rules! countdown_above_one {
    ($id:literal) => {
        (TriggerCondition::AmountAbove(1), TriggeredEffect {
            trigger: Trigger::MonsterEndOfTurn,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: $id,
                amount: -1,
            }],
            front_effects: &[],
        })
    };
}

/// `BGTheBombPower.atEndOfTurnPreEndTurnCards`: count down; on the last turn also damage every
/// enemy, and exhaust a copy of the card, which goes into the discard pile at once. That counts
/// as losing a Power card (the Awakened One's Curiosity).
macro_rules! bomb_power {
    ($id:literal, damage: $damage:literal, upgraded: $upgraded:literal) => {
        PowerInfo {
            id: $id,
            triggers: &[TriggeredEffect {
                trigger: Trigger::PlayerEndOfTurnPreCards,
                effects: &[Effect::ReducePowerInstance { power_id: $id, amount: 0 }],
                front_effects: &[],
            }],
            conditional_triggers: &[(
                TriggerCondition::AmountIs(1),
                TriggeredEffect {
                    trigger: Trigger::PlayerEndOfTurnPreCards,
                    effects: &[
                        Effect::DamageFixedAll($damage),
                        Effect::ExhaustFromPile {
                            card_id: "BGThe Bomb",
                            upgraded: $upgraded,
                            pile: crate::effects::Pile::Discard,
                        },
                        Effect::TriggerPlayerLostPowerCard,
                    ],
                    front_effects: &[Effect::PutCardAtBottom {
                        card_id: "BGThe Bomb",
                        upgraded: $upgraded,
                        pile: crate::effects::Pile::Discard,
                    }],
                },
            )],
            stacking: StackingRule::Separate,
            ..PowerInfo::DEFAULT
        }
    };
}

static POWERS: &[PowerInfo] = &[
    PowerInfo {
        // BGWeakPower: the constructor and stackPower both cap it at 3. It takes itself off an
        // Invincible monster at once (addToTop), even one whose Invincible is used up.
        id: "BGWeakened",
        stacking: StackingRule::AddCapped(3),
        blocked_by: Some("BGInvinciblePower"),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGInvinciblePower: never comes back once used up, and then blocks all damage until
        // the Heart removes it. (stackPower would set it to 1, but nothing applies it twice.)
        id: "BGInvinciblePower",
        modifiers: &[PowerModifier::DamagePoolFromAmount],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGBeatOfDeathPower below Ascension 11.
        id: "BGBeatOfDeathPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterStartOfTurn,
            effects: &[Effect::ThornsToPlayer(0)],
            front_effects: &[],
        }],
        stacking: StackingRule::AddCapped(3),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGVulnerablePower.stackPower: at most 3, or 4 while BGVulnerableProccedPower is on the
        // owner. An attack puts that on a Vulnerable monster when it hits (`onAttacked`), and it
        // takes one Vulnerable away when the card is done, so Bash on 3 leaves 3. The player
        // never gets it. The constructor has no cap, but nothing applies more than 3 at once.
        // Attack cards tick it with `TickDownAttackPowers`; the marker is only for other hits.
        id: "BGVulnerable",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnHitWithoutCard,
            effects: &[],
            front_effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "BGVulnerableProcced",
                amount: 1,
            }],
        }],
        stacking: StackingRule::AddCapped(3),
        extra_cap_before_tick: 1,
        tick_marker: Some("BGVulnerableProcced"),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGVulnerableProccedPower.onAfterUseCard: the next card of any type takes one away.
        id: "BGVulnerableProcced",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[],
            front_effects: &[
                Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGVulnerable",
                    amount: -1,
                },
                Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGVulnerableProcced",
                    amount: i16::MIN,
                },
            ],
        }],
        stacking: StackingRule::Replace,
        ..PowerInfo::DEFAULT
    },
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
        // BGDarkEmbracePower.onExhaust: draws at once (addToTop), so before the card that
        // caused the exhaust reaches the discard pile. While the hand is being discarded at the
        // end of the turn it draws last (addToBot).
        id: "BGDarkEmbrace",
        conditional_triggers: &[
            (
                TriggerCondition::DiscardingHand(false),
                TriggeredEffect {
                    trigger: Trigger::OnExhaust,
                    effects: &[],
                    front_effects: &[Effect::Draw(0)],
                },
            ),
            (
                TriggerCondition::DiscardingHand(true),
                TriggeredEffect {
                    trigger: Trigger::OnExhaust,
                    effects: &[Effect::Draw(0)],
                    front_effects: &[],
                },
            ),
        ],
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
        // BGCombustPower.onRightClick: one hit for its whole amount.
        id: "BGCombust",
        click: Some(ClickAbility { effects: &[Effect::DamageFixedAll(0)], per_stack: false, auto_activate: true }),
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
            // BGJuggernautPower.onGainedBlock: both the target screen and its damage go to the
            // top, so they come before the rest of the card.
            trigger: Trigger::OnGainBlock,
            effects: &[],
            front_effects: &[Effect::DamageFixedTargetSelect { amount: 0, reason: crate::screen::TargetReason::Pending }],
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
        // BGInvinciblePlayerPower's constructor: amount 0 instead of 1.
        zero_if_damaged_this_turn: true,
        ..PowerInfo::DEFAULT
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
            trigger: Trigger::MonsterOnNormalOrThornsDamage,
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
        ..PowerInfo::DEFAULT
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
        ..PowerInfo::DEFAULT
    },
    // Powers of the colorless cards
    PowerInfo {
        // BGApotheosisPower: a second copy stacks 0 (cards/BGColorless/BGApotheosis.use).
        id: "BGApotheosisPower",
        modifiers: &[PowerModifier::StarterCardBonus],
        stacking: StackingRule::KeepExisting,
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGFreeCardPower (Madness): the next card is free. `onUseCard` removes it with
        // addToTop, so before the card's own effects.
        id: "BGFreeCardPower",
        triggers: &[
            TriggeredEffect {
                trigger: Trigger::PlayerOnUseUnpurged,
                effects: &[],
                front_effects: &[Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGFreeCardPower",
                    amount: i16::MIN,
                }],
            },
            TriggeredEffect {
                trigger: Trigger::PlayerEndOfTurn,
                effects: &[Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGFreeCardPower",
                    amount: i16::MIN,
                }],
                front_effects: &[],
            },
        ],
        modifiers: &[PowerModifier::AllCardsFree],
        stacking: StackingRule::AddCapped(1),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGSadisticPower.onApplyPower. (It also skips targets with Artifact, which no
        // implemented monster has.)
        id: "BGSadisticPower",
        triggers: &[
            TriggeredEffect {
                trigger: Trigger::PlayerAppliedPower { power_id: "BGWeakened" },
                effects: &[Effect::DamageFixed(AMOUNT_TIMES_EVENT)],
                front_effects: &[],
            },
            TriggeredEffect {
                trigger: Trigger::PlayerAppliedPower { power_id: "BGVulnerable" },
                effects: &[Effect::DamageFixed(AMOUNT_TIMES_EVENT)],
                front_effects: &[],
            },
            TriggeredEffect {
                trigger: Trigger::PlayerAppliedPower { power_id: "BGPoison" },
                effects: &[Effect::DamageFixed(AMOUNT_TIMES_EVENT)],
                front_effects: &[],
            },
        ],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGPanachePower. The amount here is its damage; the mod keeps that in a separate field
        // and shows an amount of 0.
        id: "BGPanachePower",
        conditional_triggers: &[(
            TriggerCondition::HandEmpty,
            TriggeredEffect {
                trigger: Trigger::PlayerEndOfTurnPreCards,
                effects: &[Effect::DamageFixedAll(0)],
                front_effects: &[],
            },
        )],
        ..PowerInfo::DEFAULT
    },
    // BGTheBombPower: the mod numbers the IDs ("BGTheBomb0", "BGTheBomb1", ...), so bombs never
    // stack. The amount is the turns left. The damage and the card it returns depend only on
    // whether the card was upgraded, so each has its own ID. Going off also lowers
    // BGTheDieRelic.powersPlayedThisCombat, which only matters from Ascension 10.
    bomb_power!("BGTheBomb", damage: 10, upgraded: false),
    bomb_power!("BGTheBomb+", damage: 12, upgraded: true),
    PowerInfo {
        id: "BGMayhemPower",
        click: Some(ClickAbility {
            effects: &[Effect::DrawThenPlay { count: 1, exhaust: false }],
            per_stack: true,
            auto_activate: true,
        }),
        ..PowerInfo::DEFAULT
    },
    // ── Act 3 hallway monsters ──
    PowerInfo {
        id: "BGOrbWalkerPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::EndOfRound,
            effects: &[Effect::ApplyPower { target: crate::effects::EffectTarget::_Self, power_id: "Strength", amount: 0 }],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // Base game FadingPower.duringTurn: SuicideAction at 1, else count down.
        id: "Fading",
        conditional_triggers: &[
            (TriggerCondition::AmountIs(1), TriggeredEffect {
                trigger: Trigger::MonsterEndOfTurn,
                effects: &[Effect::MonsterSuicide],
                front_effects: &[],
            }),
            countdown_above_one!("Fading"),
        ],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGExplosivePower.duringTurn only counts down, to 1. BGExploder kills itself.
        id: "Explosive",
        conditional_triggers: &[countdown_above_one!("Explosive")],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGShiftingPower.onAttacked: the damage left after Block, so a killing blow counts in full.
        id: "BGShiftingPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnDamaged,
            effects: &[],
            front_effects: &[Effect::Block(EVENT_VALUE)],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        id: "BGReactivePower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnAttackedSurvived,
            effects: &[Effect::RerollMonsterDie],
            front_effects: &[],
        }],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // The player takes the damage, so it happens even if the Spiker dies.
        id: "BGSpiker",
        triggers: &[TriggeredEffect {
            trigger: Trigger::MonsterOnHit,
            effects: &[],
            front_effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::Player,
                power_id: "BGSpikerProcced",
                amount: 0,
            }],
        }],
        stacking: StackingRule::AddCapped(5),
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGSpikerProccedPower.onAfterUseCard: once per card, however many hits.
        id: "BGSpikerProcced",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlay,
            effects: &[
                Effect::ThornsToPlayer(0),
                Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGSpikerProcced",
                    amount: i16::MIN,
                },
            ],
            front_effects: &[],
        }],
        stacking: StackingRule::Replace,
        ..PowerInfo::DEFAULT
    },
    PowerInfo { id: "BGRegrowPower", ..PowerInfo::DEFAULT }, // shown only
    // ── Act 3 elites and bosses ──
    PowerInfo {
        // Giant Head. The constructor ignores its argument: the amount is always 1.
        id: "BGSlowPower",
        modifiers: &[PowerModifier::AttackDamageTakenBonus],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGIntangiblePower on Nemesis. Its ID in the mod is "BGIntangible", the same as the
        // player's power (BGInvinciblePlayerPower), which works differently; this is its class's
        // POWER_ID. The amount is the number of ends of round left: `atEndOfTurn` only clears
        // `justApplied` the first time, and removes it the second time.
        id: "BGIntangiblePower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::EndOfRound,
            effects: &[Effect::ApplyPower {
                target: crate::effects::EffectTarget::_Self,
                power_id: "BGIntangiblePower",
                amount: -1,
            }],
            front_effects: &[],
        }],
        modifiers: &[PowerModifier::TakesNoDamage],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // BGTimeWarpPower: the amount is the number of cards the player can still play.
        // onAfterUseCard lowers it; stackPower replaces it; nothing removes it at 0.
        id: "BGTimeWarpPower",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerAfterPlayRealCard,
            effects: &[],
            front_effects: &[Effect::ReducePowerInstance { power_id: "BGTimeWarpPower", amount: 0 }],
        }],
        modifiers: &[PowerModifier::PlayLimitFromAmount],
        stacking: StackingRule::Replace,
        keep_non_positive: true,
        ..PowerInfo::DEFAULT
    },
    PowerInfo { id: "BGTimeEaterPhase2WarningPower", ..PowerInfo::DEFAULT }, // shown only
    PowerInfo { id: "Unawakened", ..PowerInfo::DEFAULT }, // UnawakenedPower: shown only
    PowerInfo {
        id: "BGCuriosityPower",
        triggers: &[
            TriggeredEffect {
                trigger: Trigger::PlayerOnPlay { card_type: crate::card_db::CardType::Power },
                effects: &[Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGUncappedStrengthPower",
                    amount: 0,
                }],
                front_effects: &[],
            },
            TriggeredEffect {
                // Always 1, whatever Curiosity's amount.
                trigger: Trigger::PlayerLostPowerCard,
                effects: &[Effect::ApplyPower {
                    target: crate::effects::EffectTarget::_Self,
                    power_id: "BGUncappedStrengthPower",
                    amount: -1,
                }],
                front_effects: &[],
            },
        ],
        ..PowerInfo::DEFAULT
    },
    PowerInfo {
        // Adds up separately from Strength, and without its cap of 8.
        id: "BGUncappedStrengthPower",
        modifiers: &[PowerModifier::AttackDamageDealtBonus],
        ..PowerInfo::DEFAULT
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

/// How much higher `id`'s cap is on a monster about to lose a stack to the current attack.
pub fn extra_cap_before_tick(id: &str) -> i32 {
    lookup(id).map_or(0, |info| info.extra_cap_before_tick)
}

/// The power that marks a monster about to lose a stack of `id` (`PowerInfo::tick_marker`).
pub fn tick_marker(id: &str) -> Option<&'static str> {
    lookup(id).and_then(|info| info.tick_marker)
}

/// How `id` is used by clicking it, if it can be.
pub fn click_ability(id: &str) -> Option<ClickAbility> {
    lookup(id).and_then(|info| info.click)
}

/// The effects of clicking `power`.
pub fn click_effects(power: &crate::types::Power) -> Vec<Effect> {
    let Some(ability) = click_ability(&power.id) else { return Vec::new() };
    let times = if ability.per_stack { power.amount.max(0) as usize } else { 1 };
    let once = ability.effects.iter().map(|effect| substitute_amount(effect, power, 0));
    std::iter::repeat_n(once, times).flatten().collect()
}

/// Check whether any active power has the given modifier.
pub fn has_modifier(modifier: PowerModifier, powers: &[crate::types::Power]) -> bool {
    powers.iter().any(|power| {
        lookup(&power.id)
            .map(|info| info.modifiers.contains(&modifier))
            .unwrap_or(false)
    })
}

/// Cap `damage` left after Block by every `DamagePoolFromAmount` power, using their amounts up.
pub fn take_from_damage_pools(damage: u16, powers: &mut [crate::types::Power]) -> u16 {
    powers
        .iter_mut()
        .filter(|p| lookup(&p.id).is_some_and(|i| i.modifiers.contains(&PowerModifier::DamagePoolFromAmount)))
        .fold(damage, |damage, pool| {
            let taken = (damage as i32).min(pool.amount.max(0));
            pool.amount -= taken;
            taken as u16
        })
}

/// Whether one of `powers` keeps `id` from being newly applied (`PowerInfo::blocked_by`).
pub fn is_blocked(id: &str, powers: &[crate::types::Power]) -> bool {
    lookup(id).and_then(|info| info.blocked_by).is_some_and(|by| powers.iter().any(|p| p.id == by))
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

/// Whether a power makes cards of this type free (`AbstractCard.freeToPlay` with the patches of
/// `BGCorruptionPower` and `BGFreeCardPower`).
pub fn is_free_to_play(card_type: crate::card_db::CardType, powers: &[crate::types::Power]) -> bool {
    has_modifier(PowerModifier::AllCardsFree, powers)
        || (card_type == crate::card_db::CardType::Skill
            && has_modifier(PowerModifier::SkillsCostZero, powers))
}

/// Extra base damage or Block of the player's starter Strikes and Defends.
pub fn starter_card_bonus(powers: &[crate::types::Power]) -> i16 {
    powers
        .iter()
        .filter(|p| lookup(&p.id).is_some_and(|i| i.modifiers.contains(&PowerModifier::StarterCardBonus)))
        .map(|p| p.amount as i16)
        .sum()
}

/// Total amount of the powers with the given modifier.
pub fn modifier_total(modifier: PowerModifier, powers: &[crate::types::Power]) -> i32 {
    powers
        .iter()
        .filter(|p| lookup(&p.id).is_some_and(|info| info.modifiers.contains(&modifier)))
        .map(|p| p.amount)
        .sum()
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
/// - `AllCardsFree` (`BGFreeCardPower.freeToPlayPatch`) makes every card free.
pub fn can_afford(
    base_cost: i8,
    card_type: crate::card_db::CardType,
    powers: &[crate::types::Power],
    energy: u8,
) -> bool {
    if base_cost < -1 {
        return false;
    }
    if is_free_to_play(card_type, powers) {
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
    // Madness (`AllCardsFree`) does the same for every card.
    if is_free_to_play(card_type, powers) {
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
    collect_all_triggered_effects_with_hand(trigger, player_powers, monsters, turn_order, None)
}

/// `collect_all_triggered_effects` for a trigger with `TriggerCondition::HandEmpty` effects.
pub fn collect_all_triggered_effects_with_hand(
    trigger: Trigger,
    player_powers: &[crate::types::Power],
    monsters: &[crate::types::Monster],
    turn_order: &[usize],
    hand_empty: Option<bool>,
) -> TriggeredEffects {
    use crate::effects::ResolvedTarget;
    let mut result = TriggeredEffects { back: Vec::new(), front: Vec::new() };
    let context = TriggerContext { hand_empty, ..TriggerContext::default() };

    // Player powers
    collect_from_powers(trigger, player_powers, ResolvedTarget::Player, context, &mut result);

    // Monster powers in turn order
    for i in crate::screen::monster_turn_order(monsters, turn_order) {
        let monster = &monsters[i];
        if monster.state == crate::types::MonsterState::Alive {
            collect_from_powers(trigger, &monster.powers, ResolvedTarget::Monster(i as u8), context, &mut result);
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
    let context = TriggerContext { event_value, ..TriggerContext::default() };
    collect_from_powers(trigger, powers, owner, context, &mut result);
    result
}

/// Collect the player's `Trigger::OnExhaust` effects. `discarding_hand`: for
/// `TriggerCondition::DiscardingHand`.
pub fn collect_exhaust_triggered_effects(
    player_powers: &[crate::types::Power],
    discarding_hand: bool,
) -> TriggeredEffects {
    let mut result = TriggeredEffects { back: Vec::new(), front: Vec::new() };
    let context = TriggerContext { discarding_hand, ..TriggerContext::default() };
    collect_from_powers(Trigger::OnExhaust, player_powers, crate::effects::ResolvedTarget::Player, context, &mut result);
    result
}

/// What happened when a trigger fired.
#[derive(Debug, Clone, Copy, Default)]
struct TriggerContext {
    event_value: i32,
    /// `None` for triggers that don't look at the hand.
    hand_empty: Option<bool>,
    discarding_hand: bool,
}

fn collect_from_powers(
    trigger: Trigger,
    powers: &[crate::types::Power],
    owner: crate::effects::ResolvedTarget,
    context: TriggerContext,
    result: &mut TriggeredEffects,
) {
    let TriggerContext { event_value, hand_empty, discarding_hand } = context;
    for power in powers {
        if let Some(info) = lookup(&power.id) {
            let conditional = info.conditional_triggers.iter().filter(|(condition, te)| {
                te.trigger == trigger
                    && match condition {
                        TriggerCondition::HandEmpty => {
                            hand_empty.expect("HandEmpty on a trigger collected without the hand")
                        }
                        TriggerCondition::AmountIs(amount) => power.amount == *amount,
                        TriggerCondition::AmountAbove(amount) => power.amount > *amount,
                        TriggerCondition::DiscardingHand(expected) => discarding_hand == *expected,
                    }
            });
            for te in info.triggers.iter().chain(conditional.map(|(_, te)| te)) {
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
        Effect::DamageFixed(AMOUNT_TIMES_EVENT) => Effect::DamageFixed((amt * event_value) as i16),
        Effect::ReducePowerInstance { power_id, amount: 0 } => {
            Effect::ReducePowerInstance { power_id, amount: amt }
        }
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
    for extra in &["LoseStrength"] {
        if !ids.contains(extra) {
            ids.push(extra);
        }
    }
    ids.sort();
    ids
}
