use crate::effects::{Effect, EffectTarget, HandSelectAction, Pile};
use crate::power_db::{Trigger, TriggeredEffect};
use crate::screen::TargetReason;

/// A roll-face rule for a `DieControlledRelic` (matches `faces` on `final_roll`).
pub struct DieFaceRule {
    pub faces: &'static [u8],
    pub effects: &'static [Effect],
}

/// Specification for a `DieControlledRelic` (BoardGame/relics/DieControlledRelic.java).
pub struct DieRelicSpec {
    /// Die-face rules checked automatically on lock-in.
    pub face_rules: &'static [DieFaceRule],
    /// Optional faces that grant a wildcard/trigger power on lock-in
    /// (e.g. `(&[6], "BGTriggerAnyDieAbilityPower")`, `(&[4], "BGTrigger2DieAbilityPower")`,
    /// `(&[1, 2], "BGTriggerCharonsAshesPower")`).
    pub power_grant: Option<(&'static [u8], &'static str)>,
    /// Effects queued when activated via `BGTriggerAnyDieAbilityPower` (`activateDieAbility`).
    pub wildcard_effects: &'static [Effect],
    /// Effects queued when activated via `BGTrigger2DieAbilityPower` (`Trigger2Ability`).
    /// Non-empty iff the relic implements `NilrysCodexCompatible`.
    pub nilrys_effects: &'static [Effect],
    /// True if right-clicking this relic cannot consume wildcard powers (BGDollysMirror).
    pub cannot_copy: bool,
}

impl DieRelicSpec {
    pub fn is_nilrys_compatible(&self) -> bool {
        !self.nilrys_effects.is_empty()
    }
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

macro_rules! die_relic {
    ($id:expr, $faces:expr, $effects:expr, $nilrys:expr) => {
        RelicInfo {
            id: $id,
            triggers: &[],
            initial_counter: None,
            on_equip: &[],
            combat_uses: 0,
            die_ability: Some(DieRelicSpec {
                face_rules: &[DieFaceRule { faces: $faces, effects: $effects }],
                power_grant: None,
                wildcard_effects: $effects,
                nilrys_effects: if $nilrys { $effects } else { &[] },
                cannot_copy: false,
            }),
        }
    };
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
            face_rules: &[DieFaceRule { faces: &[4, 5], effects: &[Effect::Block(1)] }],
            power_grant: Some((&[6], "BGTriggerAnyDieAbilityPower")),
            wildcard_effects: &[Effect::Block(1)],
            nilrys_effects: &[],
            cannot_copy: false,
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
    // Obtained only in the BGSecretPortal event; its counter is always -2. See `map_reach`.
    RelicInfo {
        id: "BGSecretPortalRelic",
        triggers: &[],
        initial_counter: Some(-2),
        on_equip: &[],
        combat_uses: 0,
        die_ability: None,
    },
    // ── Energy boss relics & damage modifiers (Batch 2) ──
    passive_relic("BGCoffee Dripper", &[]),
    passive_relic("BGFusion Hammer", &[]),
    RelicInfo {
        id: "BGCursed Key",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::GainRandomCurse, Effect::GainRandomCurse],
        combat_uses: 0,
        die_ability: None,
    },
    passive_relic("BGEctoplasm", &[]),
    RelicInfo {
        id: "BGMarkOfPain",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::SetMaxHp(6)],
        combat_uses: 0,
        die_ability: None,
    },
    passive_relic("BGSozu", &[]),
    passive_relic("BGStrikeDummy", &[]),
    passive_relic("BGWristBlade", &[]),
    // ── Die-modifier relics (once per combat; event integration in Batch 6) ──
    RelicInfo { id: "BGGambling Chip", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGTheAbacus", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGToolbox", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    // ── Single-mode die-controlled relics (Batch 3a) ──
    die_relic!("BGCaptainsWheel", &[3], &[Effect::Block(3)], false),
    die_relic!("BGHappy Flower", &[3, 4], &[Effect::GainEnergy(1)], false),
    die_relic!("BGHornCleat", &[1, 2], &[Effect::Block(1)], true),
    die_relic!(
        "BGIncense Burner",
        &[6],
        &[Effect::ApplyPower {
            target: EffectTarget::Player,
            power_id: "BGIntangible",
            amount: 1,
        }],
        false
    ),
    die_relic!("BGInkBottle", &[5, 6], &[Effect::Draw(1)], false),
    die_relic!("BGMercury Hourglass", &[1, 2], &[Effect::DamageFixedAll(1)], true),
    die_relic!(
        "BGNecronomicon",
        &[1],
        &[Effect::ApplyPower {
            target: EffectTarget::Player,
            power_id: "BGDoubleAttack",
            amount: 1,
        }],
        false
    ),
    die_relic!("BGOddly Smooth Stone", &[4], &[Effect::Block(2)], false),
    die_relic!(
        "BGPen Nib",
        &[5],
        &[Effect::ApplyPowerTargetSelect { power_id: "BGVulnerable", amount: 1 }],
        false
    ),
    die_relic!("BGPocketwatch", &[3], &[Effect::Draw(3)], false),
    die_relic!(
        "BGRedMask",
        &[5, 6],
        &[Effect::ApplyPowerTargetSelect { power_id: "BGWeakened", amount: 1 }],
        false
    ),
    die_relic!(
        "BGStoneCalendar",
        &[4],
        &[Effect::DamageFixedTargetSelect { amount: 4, reason: TargetReason::Pending }],
        false
    ),
    die_relic!("BGSundial", &[2], &[Effect::GainEnergy(2)], true),
    die_relic!(
        "BGTheBoot",
        &[4, 5, 6],
        &[Effect::DamageFixedTargetSelect { amount: 1, reason: TargetReason::Pending }],
        false
    ),
    die_relic!("BGTungstenRod", &[5], &[Effect::Block(3)], false),
    die_relic!("BGVajra", &[2], &[Effect::GainTemporaryStrength(1)], true),
    // ── Wildcard & multi-mode die-controlled relics (Batch 3b) ──
    RelicInfo {
        id: "BGDollysMirror",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[],
            power_grant: Some((&[1], "BGTriggerAnyDieAbilityPower")),
            wildcard_effects: &[],
            nilrys_effects: &[],
            cannot_copy: true,
        }),
    },
    RelicInfo {
        id: "BGNilry's Codex",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[DieFaceRule { faces: &[2], effects: &[Effect::Draw(1)] }],
            power_grant: Some((&[4], "BGTrigger2DieAbilityPower")),
            wildcard_effects: &[Effect::Draw(1)],
            nilrys_effects: &[Effect::Draw(1)],
            cannot_copy: false,
        }),
    },
    RelicInfo {
        id: "BGDuality",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[
                DieFaceRule { faces: &[2], effects: &[Effect::Block(2)] },
                DieFaceRule {
                    faces: &[4],
                    effects: &[Effect::DamageFixedTargetSelect { amount: 2, reason: TargetReason::Pending }],
                },
            ],
            power_grant: None,
            wildcard_effects: &[Effect::ChooseOne(&[
                ("2 Block", &[Effect::Block(2)]),
                ("2 Damage", &[Effect::DamageFixedTargetSelect { amount: 2, reason: TargetReason::Pending }]),
            ])],
            nilrys_effects: &[Effect::Block(2)],
            cannot_copy: false,
        }),
    },
    RelicInfo {
        id: "BGGremlin Horn",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[
                DieFaceRule { faces: &[4], effects: &[Effect::Draw(1)] },
                DieFaceRule { faces: &[5], effects: &[Effect::GainEnergy(1)] },
            ],
            power_grant: None,
            wildcard_effects: &[Effect::ChooseOne(&[
                ("Draw 1", &[Effect::Draw(1)]),
                ("Gain 1 Energy", &[Effect::GainEnergy(1)]),
            ])],
            nilrys_effects: &[],
            cannot_copy: false,
        }),
    },
    RelicInfo {
        id: "BGSnecko Eye",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[
                DieFaceRule { faces: &[1, 2], effects: &[Effect::Draw(2)] },
                DieFaceRule { faces: &[3, 4], effects: &[Effect::GainEnergy(1)] },
                DieFaceRule {
                    faces: &[5, 6],
                    effects: &[Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 }],
                },
            ],
            power_grant: None,
            wildcard_effects: &[Effect::ChooseOne(&[
                ("Draw 2", &[Effect::Draw(2)]),
                ("Gain 1 Energy", &[Effect::GainEnergy(1)]),
                ("1 Dazed", &[Effect::AddCardToPile { card_id: "Dazed", pile: Pile::Draw, count: 1 }]),
            ])],
            nilrys_effects: &[Effect::Draw(2)],
            cannot_copy: false,
        }),
    },
    RelicInfo {
        id: "BGCharonsAshes",
        triggers: &[],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 0,
        die_ability: Some(DieRelicSpec {
            face_rules: &[],
            power_grant: Some((&[1, 2], "BGTriggerCharonsAshesPower")),
            wildcard_effects: &[
                Effect::SelectFromHand { min: 1, max: 1, action: HandSelectAction::Exhaust },
                Effect::DamageFixedTargetSelect { amount: 2, reason: TargetReason::Pending },
            ],
            nilrys_effects: &[
                Effect::SelectFromHand { min: 1, max: 1, action: HandSelectAction::Exhaust },
                Effect::DamageFixedTargetSelect { amount: 2, reason: TargetReason::Pending },
            ],
            cannot_copy: false,
        }),
    },
    // ── Combat clickable relics (Batch 4) ──
    RelicInfo { id: "BGAkabeko", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGBlue Candle", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGCalipers", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGCentennialPuzzle", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGDead Branch", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGHolyWater", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 2, die_ability: None },
    RelicInfo {
        id: "BGMummified Hand",
        triggers: &[TriggeredEffect {
            trigger: Trigger::PlayerOnPlay { card_type: crate::card_db::CardType::Power },
            effects: &[Effect::MarkPowerPlayedThisTurn],
            front_effects: &[],
        }],
        initial_counter: None,
        on_equip: &[],
        combat_uses: 1,
        die_ability: None,
    },
    RelicInfo { id: "BGNinjaScroll", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGRunic Pyramid", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGSelf Forming Clay", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    // ── Consumable boss relics & out-of-combat clickables (Batch 5) ──
    RelicInfo {
        id: "BGAstrolabe",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::UpgradeFromDeckCount(3)],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGEmpty Cage",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::PurgeFromDeckCount(2)],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGPandora's Box",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::TransformFromDeckCount(3)],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGEnchiridion",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::OpenEnchiridionReward],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGOrrery",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::OpenOrreryRewards],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGCalling Bell",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::OpenCallingBellRewards],
        combat_uses: 0,
        die_ability: None,
    },
    RelicInfo {
        id: "BGTiny House",
        triggers: &[],
        initial_counter: None,
        on_equip: &[Effect::OpenTinyHouseRewards],
        combat_uses: 0,
        die_ability: None,
    },
    passive_relic("BGWar Paint", &[]),
    passive_relic("BGWhetstone", &[]),
    // ── Scry & Courier (Batch 6) ──
    RelicInfo { id: "BGGoldenEye", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
    RelicInfo { id: "BGTheCourier", triggers: &[], initial_counter: None, on_equip: &[], combat_uses: 1, die_ability: None },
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

/// True if this relic is a combat-scoped clickable relic activated via `Action::UseRelic`
/// (Batch 4 + Batch 6: BGGoldenEye, BGTheCourier).
pub fn is_combat_clickable(id: &str) -> bool {
    matches!(
        id,
        "BGAkabeko"
            | "BGBlue Candle"
            | "BGCalipers"
            | "BGCentennialPuzzle"
            | "BGDead Branch"
            | "BGGoldenEye"
            | "BGHolyWater"
            | "BGMummified Hand"
            | "BGNinjaScroll"
            | "BGRunic Pyramid"
            | "BGSelf Forming Clay"
            | "BGTheCourier"
    )
}

/// Board Game mod shop/Courier gold price (`getPrice()` in `BoardGame/relics/*.java`).
pub fn price_of(id: &str) -> u16 {
    match id {
        "BGGolden Idol" => 4,
        "BGOmamori" | "BGOrichalcum" | "BGTheBoot" => 5,
        "BGAkabeko"
        | "BGAnchor"
        | "BGBlood Vial"
        | "BGCalipers"
        | "BGGambling Chip"
        | "BGHappy Flower"
        | "BGHornCleat"
        | "BGInkBottle"
        | "BGLantern"
        | "BGMercury Hourglass"
        | "BGMutagenicStrength"
        | "BGNinjaScroll"
        | "BGRegal Pillow"
        | "BGRunic Pyramid"
        | "BGSsserpentHead"
        | "BGTheAbacus"
        | "BGTheCourier" => 6,
        "BGBag of Preparation"
        | "BGBlue Candle"
        | "BGCharonsAshes"
        | "BGDollysMirror"
        | "BGDu-Vu Doll"
        | "BGGoldenEye"
        | "BGIce Cream"
        | "BGNilry's Codex"
        | "BGOddly Smooth Stone"
        | "BGRedMask"
        | "BGStoneCalendar"
        | "BGToolbox"
        | "BGVajra"
        | "BGWhetstone"
        | "BGWingedGreaves" => 7,
        "BGCaptainsWheel"
        | "BGCentennialPuzzle"
        | "BGDuality"
        | "BGGremlin Horn"
        | "BGMeat on the Bone"
        | "BGMolten Egg 2"
        | "BGPeace Pipe"
        | "BGPen Nib"
        | "BGRed Skull"
        | "BGSelf Forming Clay"
        | "BGSnecko Eye"
        | "BGStrikeDummy"
        | "BGSundial"
        | "BGToxic Egg 2"
        | "BGTungstenRod"
        | "BGWar Paint" => 8,
        "BGBird Faced Urn" | "BGDead Branch" | "BGNecronomicon" | "BGPocketwatch" => 9,
        "BGMummified Hand" => 10,
        "BGIncense Burner" => 11,
        "BGSecretPortalRelic" => 9999,
        _ => 7,
    }
}

/// True if this relic implements `ClickableRelic` (including `DieControlledRelic`)
/// in the Board Game mod (`CommandExecutor.executeRelicCommand` indexes only these).
pub fn is_clickable_relic_in_mod(id: &str) -> bool {
    if lookup(id).is_some_and(|r| r.die_ability.is_some()) {
        return true;
    }
    is_combat_clickable(id)
        || is_out_of_combat_clickable(id)
        || matches!(
            id,
            "BGGoldenEye"
                | "BGRed Skull"
                | "BGTheCourier"
                | "BoardGame:BGMiracles"
                | "BoardGame:BGShivs"
        )
}

/// True if this relic is a one-time out-of-combat clickable relic (`BGWar Paint` / `BGWhetstone`).
pub fn is_out_of_combat_clickable(id: &str) -> bool {
    matches!(id, "BGWar Paint" | "BGWhetstone")
}

/// True if this relic grants +1 base energy per turn (the 6 BG energy boss relics).
pub fn is_energy_boss_relic(id: &str) -> bool {
    matches!(
        id,
        "BGCoffee Dripper"
            | "BGFusion Hammer"
            | "BGCursed Key"
            | "BGEctoplasm"
            | "BGMarkOfPain"
            | "BGSozu"
    )
}

/// Map nodes a relic lets the player move to without a path (`BGWingBoots.java:55-78`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapReach {
    /// Any node in the next row, for one charge of the relic's counter.
    NextRow,
    /// Any node in the next row or a later one. The next move loses the relic, even along a
    /// path, and costs no other relic a charge (`BGWingBoots.java:85-89`).
    AnyLaterRow,
}

/// What this relic adds to the player's next move on the map, if anything.
pub fn map_reach(relic: &crate::types::Relic) -> Option<MapReach> {
    match relic.id.as_str() {
        "BGWingedGreaves" if relic.counter > 0 => Some(MapReach::NextRow),
        "BGSecretPortalRelic" => Some(MapReach::AnyLaterRow),
        _ => None,
    }
}

/// When a relic can be given away (`AbstractBGRelic.usableAsPayment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tradeable {
    Always,
    /// BOSS, STARTER and SPECIAL tier relics (`AbstractBGRelic.java:35-37`), and `BGOld Coin`.
    Never,
    /// Only while the counter is above this: relics with charges or a single use.
    CounterAbove(i32),
}

/// `BGNinjaScroll` is in the normal relic deck but has tier BOSS in the mod. Relics the mod
/// doesn't define are tradeable (`getAllPayableRelics`: `!(r instanceof AbstractBGRelic)`).
pub fn tradeable(id: &str) -> Tradeable {
    match id {
        "BGMolten Egg 2" | "BGToxic Egg 2" | "BGWingedGreaves" => Tradeable::CounterAbove(0),
        "BGWar Paint" | "BGWhetstone" => Tradeable::CounterAbove(-2),
        "BGNinjaScroll" | "BGOld Coin" => Tradeable::Never,
        _ if STARTER_RELICS.contains(&id)
            || SPECIAL_RELICS.contains(&id)
            || crate::pools::BOSS_RELICS.contains(&id) =>
        {
            Tradeable::Never
        }
        // Relics the simulator doesn't have, which live-game states can hold.
        "BGCrackedCore" | "BoardGame:BGMiracles" | "BoardGame:BGShivs" | "BGRing of the Snake"
        | "BGDiscardedHallwayEvent" | "BGDiscardedMerchantEvent" | "BGEternal Feather"
        | "BGPrismaticShard" | "BGUpgrade1Card" => Tradeable::Never,
        _ => Tradeable::Always,
    }
}

/// True if the player can give this relic away (`AbstractBGRelic.getAllPayableRelics`).
pub fn is_tradeable(relic: &crate::types::Relic) -> bool {
    match tradeable(&relic.id) {
        Tradeable::Always => true,
        Tradeable::Never => false,
        Tradeable::CounterAbove(min) => relic.counter > min,
    }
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
