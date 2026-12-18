use serde::{Deserialize, Serialize};

use crate::static_data::{self, LabelledEffects, StaticStr};

/// An outcome range for event die rolls.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DieOutcome {
    pub min: u8,
    pub max: u8,
    #[serde(deserialize_with = "static_data::slice")]
    pub effects: &'static [Effect],
}

/// What the damage amount is derived from at resolution time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DamageSource {
    /// Number of cards in the exhaust pile.
    ExhaustPileSize,
    /// Player's current block.
    CurrentBlock,
    /// Base damage + per_strike bonus for each other "Strike" card in hand.
    StrikesInHand { base: i16, per_strike: i16 },
    /// Base damage + multiplier * current Strength. The result is then passed
    /// through calculate_damage which adds 1x Strength, so multiplier should be
    /// the desired total minus 1 (e.g. 2 for Heavy Blade's 3x scaling).
    StrengthMultiplier { base: i16, multiplier: i16 },
    /// `bonus` + the number of cards in hand, not counting the card itself
    /// (`BGMindBlast.applyPowers`). A played card has left the hand by the time this is read.
    HandSize { bonus: i16 },
    /// `base`, plus `bonus` on the first turn of combat (`BGDramaticEntrance`).
    FirstTurn { base: i16, bonus: i16 },
    /// `base`, plus `bonus` while the player has at least `min_gold` (`BGHandOfGreed`).
    MinGold { base: i16, bonus: i16, min_gold: u16 },
}

/// How a queued card (`GameActionManager.cardQueue`) was scheduled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueuedCardMode {
    /// Card played for free right after it was drawn (Havoc, Mayhem, Distilled Chaos).
    AutoPlay {
        /// Exhaust it afterwards (`exhaustOnUseOnce`, Havoc).
        exhaust: bool,
        /// Is it still in hand? The mod only removes it in `AbstractPlayer.useCard`, so cards
        /// played before it see it there. A repeat power takes it out when it queues the copy.
        in_hand: bool,
        /// Cards to play after it, in order (`AbstractBGCard.followUpCardChain`).
        then: Vec<crate::types::Card>,
    },
    /// Second (original) copy replayed after a `BGDoubleAttackPower` / `BGBurstPower` copy
    /// (`AbstractBGCard.FollowUpCardChainPatch` -> `NewQueueCardAction(..., true, true)`).
    FollowUp {
        cost_for_turn: i8,
        cost_override: Option<i8>,
        /// Base exhaust flag (`force_exhaust || card.exhaust`), before `BGCorruptionPower`.
        exhaust: bool,
        /// For repeated X-cost cards: replay with copy 1's X value without spending energy
        /// (`BGXCostCardAction` lines 97-102).
        xcost_energy: Option<u8>,
    },
}

/// What happens when a card effect resolves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    Damage(i16),
    /// A monster gains block.
    MonsterBlock(u16),
    /// The first alive monster with `monster_id` gains `amount` block
    /// (`BGCenturion.takeTurn` Protect targeting `BGHealer`, `BGBronzeOrb` targeting `BGBronzeAutomaton`).
    MonsterBlockById {
        #[serde(deserialize_with = "static_data::str")]
        monster_id: StaticStr,
        amount: u16,
    },
    /// Every alive monster gains `amount` block in turn order (`BGGremlinLeader.takeTurn` case 1).
    MonsterBlockAll(u16),
    /// Reset a monster's block to 0 (end of monster turn).
    DecayMonsterBlock,
    /// Damage from a monster to the player. Base damage is modified by the
    /// monster's Strength/Weak and player's Vulnerable via calculate_damage.
    /// Reduces player block first, then HP.
    DamageToPlayer { base: i16, monster_index: u8 },
    /// Damage not affected by strength (thorns, Combust, orbs, etc.)
    DamageFixed(i16),
    /// THORNS damage to the player regardless of the resolved target (e.g. a
    /// monster's Sharp Hide or Anger). Reduces player block first, then HP.
    ThornsToPlayer(i16),
    DamageAll(i16),
    /// Deal damage to a single target equal to a value derived from game state.
    DamageBasedOn(DamageSource),
    /// Same as `DamageBasedOn` with an added relic attack bonus (Strike Dummy / Wrist Blade).
    DamageBasedOnWithBonus { source: DamageSource, bonus: i16 },
    /// Attack damage to every enemy derived from game state, plus `bonus` (0 in card data;
    /// Strike Dummy / Wrist Blade otherwise). The base is read once, before the first enemy is hit.
    DamageAllBasedOn { source: DamageSource, bonus: i16 },
    /// If the target monster is dead, gain Strength (capped).
    StrengthIfTargetDead(i16),
    Block(i16),
    /// Player loses this much Block (Shame).
    LoseBlock(u16),
    ApplyPower {
        target: EffectTarget,
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
        amount: i16,
    },
    /// `ApplyPower` for an `ApplyPowerAction` whose stack amount differs from its power's amount:
    /// the target gets `amount` if it doesn't have the power yet, else `stack_amount` more.
    /// `Trigger::PlayerAppliedPower` sees `amount` either way.
    ApplyPowerOrStack {
        target: EffectTarget,
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
        amount: i16,
        stack_amount: i16,
    },
    /// For each living monster in turn order, queue these effects with it as the target.
    ForEachEnemy(#[serde(deserialize_with = "static_data::slice")] &'static [Effect]),
    /// Remove a specific power from the target (`RemoveSpecificPowerAction`: Book of Stabbing,
    /// Bronze Automaton, Champ).
    RemovePower {
        target: EffectTarget,
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
    },
    /// Reduce by 1 the player's first instance of `power_id` whose amount is `amount`, and remove
    /// it at 0 (`ReducePowerAction` on one `BGTheBombPower`), unless it is `keep_non_positive`
    /// (`BGTimeWarpPower`). Finds the right one of several instances (`StackingRule::Separate`).
    /// In a trigger, `amount: 0` becomes the power's amount.
    ReducePowerInstance {
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
        amount: i32,
    },
    /// Use a clickable power (`AbstractBGPower.onRightClick`): it can't be used again this turn,
    /// and its effects are queued behind the actions already waiting.
    ActivatePower(String),
    /// Use every unused clickable power that activates itself at the end of the turn
    /// (`AbstractBGPower.EndTurnPatch`), once everything from `EndPlayerTurn` is done. Runs again
    /// after them, for any power they added.
    AutoActivatePowers,
    Draw(u8),
    /// Draw `count` cards, then play for free those that were drawn (`PlayDrawnCards`).
    DrawThenPlay { count: u8, exhaust: bool },
    /// Play for free the cards added to the hand since it held `hand_before`
    /// (`DrawCardAction.drawnCards`), so none if the draw found none. They stay in hand until
    /// they are played. For one draw this is `BGPlayDrawnCardAction`; for more,
    /// `BGPlayThreeDrawnCardsAction`, which asks for the order. Only created by `DrawThenPlay`.
    PlayDrawnCards { count: u8, exhaust: bool, hand_before: usize },
    /// Queue `effects` in front if no card in hand has this type (`ConditionalDrawAction`).
    IfNoneInHand {
        card_type: crate::card_db::CardType,
        #[serde(deserialize_with = "static_data::slice")]
        effects: &'static [Effect],
    },
    /// Effects a card only queues if the hand isn't empty while it is being used
    /// (`BGThinkingAhead.use`). The card itself counts, unless a power repeats it: its copies
    /// are played from outside the hand. `play_card_effects` replaces this when the card is played.
    IfHandNotEmptyInUse(
        #[serde(deserialize_with = "static_data::slice")] &'static [Effect],
    ),
    /// If a potion with this ID is held, destroy it and queue `then`, else queue `otherwise`.
    /// Only created at runtime (the Gambler's Brew choice of an event's die roll).
    SpendPotion {
        #[serde(deserialize_with = "static_data::str")]
        potion_id: StaticStr,
        then: Vec<Effect>,
        otherwise: Vec<Effect>,
    },
    GainEnergy(u8),
    /// Spend energy when playing a card (routes card-play energy deduction through Effects).
    SpendEnergy(u8),
    /// Refill player energy at start of turn (base energy + BGIce Cream carry-over, capped at MAX_ENERGY).
    RechargeEnergy,
    /// Reset player block to 0 at start of turn unless PreventBlockDecay (Barricade/Blur) is active.
    DecayPlayerBlock,
    Heal(u16),
    /// Set player max HP (clamping current HP <= max HP; used by BGMarkOfPain).
    SetMaxHp(u16),
    LoseHP(u16),
    GainGold(u16),
    LoseGold(u16),
    /// Lose all current gold (`BGTombRedMask`).
    LoseAllGold,
    /// Open a Grid screen to purge a card from the deck.
    PurgeFromDeck,
    /// Open a Grid screen to purge `count` cards from the deck (BGEmpty Cage); auto-purges if <= count.
    PurgeFromDeckCount(u8),
    /// Open a skippable Grid screen to purge a card from the deck (BGPeace Pipe).
    PurgeFromDeckOptional,
    /// Open a Grid screen to purge a card of one of these rarities from the deck
    /// (`BGWeMeetAgain.getRanwiddableCards`). Curses have their own rarity in the mod.
    PurgeFromDeckOfRarity(
        #[serde(deserialize_with = "static_data::slice")] &'static [crate::card_db::CardRarity],
    ),
    /// Pick this many random cards of the deck with `misc_rng` and open a Grid screen to purge
    /// one of them (`BGFalling.setCards`). Unpurgeable ones count, but can't be chosen.
    PurgeOneOfRandomCards(u8),
    /// Purge every purgeable card of this type from the deck (`BGPurificationShrine`).
    PurgeAllOfType(crate::card_db::CardType),
    /// Open a Grid screen to upgrade a card from the deck.
    UpgradeFromDeck,
    /// Open a Grid screen to upgrade `count` cards from the deck (BGAstrolabe); auto-upgrades if <= count.
    UpgradeFromDeckCount(u8),
    /// Open a Grid screen to upgrade 1 card of a specific type (BGWar Paint Skill / BGWhetstone Attack); auto-upgrades if <= 1.
    UpgradeFromDeckFiltered(crate::card_db::CardType),
    /// Upgrade the first non-upgraded starter Defend in the deck (BGWar Paint).
    UpgradeStarterDefend,
    /// Mark a persistent relic permanently used up (`counter = -2`; BGWar Paint / BGWhetstone).
    MarkRelicUsedUp(#[serde(deserialize_with = "static_data::str")] StaticStr),
    /// Activate an out-of-combat clickable relic (BGWar Paint / BGWhetstone) by index in `GameState.relics`.
    ActivateOutOfCombatRelic { relic_index: u8 },
    /// Open a Grid screen to transform `count` non-curse cards from the deck (BGPandora's Box); auto-transforms if <= count.
    TransformFromDeckCount(u8),
    /// Open BGEnchiridion's non-skippable 5-Rare card reward screen.
    OpenEnchiridionReward,
    /// Open BGOrrery's 3-pack card reward screen.
    OpenOrreryRewards,
    /// Open BGCalling Bell's 3-relic reward screen (grants 1 Curse on close).
    OpenCallingBellRewards,
    /// Open BGTiny House's 4-item reward screen (Card + Potion + 3 Gold + Upgrade 1).
    OpenTinyHouseRewards,
    /// Gain a specific relic by ID. Single funnel for every relic acquisition
    /// (sets initial_counter, initializes combat uses if in combat, queues on_equip).
    GainRelic(String),
    /// `GainRelic` for static tables, which can't hold a `String` (`BGSecretPortal`).
    GainRelicById(#[serde(deserialize_with = "static_data::str")] StaticStr),
    /// Decrement a finite-charge relic's counter (sets -2 when reaching 0, matching mod setCounter(-2)).
    DecrementRelicCounter(#[serde(deserialize_with = "static_data::str")] StaticStr),
    /// Lose the relic with this ID: the last one held, if there are several
    /// (`AbstractPlayer.loseRelic` keeps overwriting the relic it will remove).
    LoseRelic(String),
    /// Lose a tradeable relic picked at random with `misc_rng` (`BGNloth.<init>`:
    /// shuffle the relics, take the first with `usableAsPayment()`).
    LoseRandomTradeableRelic,
    /// The player chooses a tradeable relic to lose (`RelicTradingScreen`).
    ChooseRelicToLose,
    /// The player chooses a tradeable relic to lose for Gold equal to its price
    /// (`BGTheMoaiHead`).
    SellChosenRelic,
    /// The player chooses a held potion to lose; `then` is queued if it is destroyed
    /// (the potion buttons of `BGNloth` and `BGTheJoust`).
    ChoosePotionToLose {
        #[serde(deserialize_with = "static_data::slice")]
        then: &'static [Effect],
    },
    /// Destroy the `nth` held potion, counting only filled slots, then queue `then`.
    /// Does nothing if fewer potions are held.
    LoseHeldPotion {
        nth: u8,
        #[serde(deserialize_with = "static_data::slice")]
        then: &'static [Effect],
    },
    /// Gain a random relic from the relic pool (delegates to GainRelic).
    GainRandomRelic,
    /// Gain a random curse from the curse pool.
    GainRandomCurse,
    /// Gain a random curse that also stays in the curse pool, at the bottom: the event draws it
    /// without calling `removeCardFromRewardDeck` (`BGMindBloom`).
    GainRandomCurseKeepInPool,
    /// Draw two curses and gain the second, which stays in the curse pool; the first leaves it
    /// (`BGGremlinWheelGame.applyResult`, result 3).
    GainSecondRandomCurse,
    /// Pick one of N random cards to add to the deck.
    ChooseCardReward,
    /// Pick one of 3 random Rare cards to add to the deck (BGNeowReward CHOOSE_RARE_CARD).
    ChooseRareCardReward,
    /// Pick one of 3 random Colorless cards to add to the deck (BGNeowReward CHOOSE_COLORLESS_CARD).
    ChooseColorlessCardReward,
    /// Open CombatRewards with `count` card packs (BGNeowReward CHOOSE_TWO_CARDS /
    /// CHOOSE_TWO_COLORLESS_CARDS / CARD_GOLD_COMBO; `noCardsInRewards = true`).
    OpenNeowCardRewards { count: u8, colorless: bool },
    /// Draw `count` random cards from the reward deck, removing each from the deck, and add to master deck.
    GainRandomCards(u8),
    /// Draw `count` random colorless cards, removing each from the colorless deck, and add to master deck.
    GainRandomColorlessCards(u8),
    /// Draw 1 random rare card, removing it from the rare deck, and add to master deck.
    GainRandomRareCard,
    /// Open CombatRewards with 3 random potions (BGNeowReward THREE_POTIONS; also advances card_deck by 3).
    OpenThreePotionsReward,
    /// Quick start potion: like `OpenThreePotionsReward` with `count` potions (the reward
    /// screen draws and drops a card pack in the Neow room too).
    OpenNeowPotionRewards { count: u8 },
    /// `BGNeowEvent` screen 99: offer to start the game or skip ahead (`Screen::QuickStart`).
    OfferQuickStart,
    /// `BGNeowQuickStart.openBossRelicScreen`: pick one of 3 boss relics, or none.
    OpenQuickStartBossRelics,
    /// Leaving the quick start's merchant: the run goes on in this act.
    EnterQuickStartAct(u8),
    /// Open CombatRewards with `count` random potions and no cards (`BGWomanInBlue`,
    /// `event.noCardsInRewards = true`).
    OpenPotionRewards { count: u8 },
    /// Open CombatRewards with one random relic, which can be left behind, and no cards
    /// (`BGGremlinWheelGame.applyResult`, result 1; `event.noCardsInRewards = true`).
    OpenRelicReward,
    /// Upgrade the first non-upgraded starter strike in the deck.
    UpgradeStrike,
    /// Remove the first starter strike from the deck.
    RemoveStrike,
    /// Open a Grid screen to transform a card from the deck (remove + random replacement).
    TransformFromDeck,
    /// Add a card to the deck. Every deck addition goes through this effect.
    AddCardToDeck(crate::types::Card),
    /// Remove the first copy of a card from the deck. Every deck removal goes
    /// through this effect.
    RemoveCardFromDeck(crate::types::Card),
    /// Upgrade the first copy of a card in the deck.
    UpgradeDeckCard(crate::types::Card),
    /// Remove a card from the deck and add a random card from the reward pool.
    TransformDeckCard(crate::types::Card),
    /// Heal to full HP.
    FullHeal,
    /// Upgrade 1-2 random upgradeable cards in the deck.
    UpgradeRandomCards,
    /// Open a Grid screen to offer a card to the bonfire. Reward depends on rarity.
    BonfireOffer,
    /// Roll 1d6 and queue effects based on the result. Seed is injected at event setup.
    /// `auto_apply_relics`: true for events where the mod automatically applies Abacus/Toolbox/
    /// Gambling Chip (e.g. `BGLab`, `BGAccursedBlacksmith`), false for explicit-choice events
    /// (e.g. `BGWheel of Change`, `BGScrapOoze`, `BGDeadAdventurer`).
    EventDieRoll {
        seed: u64,
        #[serde(deserialize_with = "static_data::slice")]
        outcomes: &'static [DieOutcome],
        auto_apply_relics: bool,
    },
    /// Reroll an event die via `BGGambling Chip` (once per event roll, no further reroll).
    EventDieRollReroll {
        seed: u64,
        #[serde(deserialize_with = "static_data::slice")]
        outcomes: &'static [DieOutcome],
    },
    /// Choose any outcome on a multi-outcome event die roll after spending Gambler's Brew
    /// (`BGGremlinWheelGame` `CUR_SCREEN.POTION`).
    EventDieRollGamblersBrew {
        #[serde(deserialize_with = "static_data::slice")]
        outcomes: &'static [DieOutcome],
    },
    /// Offer further options in the same event (`BGKnowingSkull`'s second question), filtered
    /// by the same conditions as an event's first options. Seed is injected at event setup.
    OfferEventOptions {
        seed: u64,
        #[serde(deserialize_with = "static_data::slice")]
        options: &'static [crate::event_db::EventOptionInfo],
    },
    /// Fight an encounter from `pool` of `act` (the current one if None) inside the current
    /// event room (`enterCombatFromImage`: `BGColosseum`, `BGMindBloom`). The rewards are cards,
    /// the encounter's own gold and potion if `encounter_rewards`, and a relic if `relic`, with
    /// the cards upgraded if `upgraded_cards`.
    StartEventCombat {
        pool: crate::encounter_db::EncounterPool,
        relic: bool,
        upgraded_cards: bool,
        #[serde(default)]
        act: Option<u8>,
        #[serde(default = "crate::screen::default_true")]
        encounter_rewards: bool,
    },
    /// Scry up to `count` cards from the top of the draw pile (`BGGoldenEye`).
    Scry(u8),
    /// Discard a card during `Screen::ScrySelect`.
    ScryDiscard(crate::types::Card),
    /// Return kept cards to the top of the draw pile in original order when Scry finishes.
    ScryFinish { kept: Vec<crate::types::Card> },
    /// Open `BGTheCourier` Potion-vs-Relic selection menu.
    OpenCourierChoice,
    /// Reveal top of the relic deck for `BGTheCourier` (handling `BGOld Coin` -> `BGDiscardedOld Coin`).
    CourierRevealRelic,
    /// Reveal top of the potion deck for `BGTheCourier`.
    CourierRevealPotion,
    /// Hold a bought Courier potion while potion slots are full (`EntropicBrewPotionButton.SetupButton`)
    /// so the player can use or discard an existing potion and claim it before continuing combat.
    PendingCourierPotion(crate::types::Potion),
    /// Gain a specific potion into the first empty slot. Single funnel for every potion gain.
    GainPotion(crate::types::Potion),
    /// Gain a random potion from the potion pool into an empty slot (delegates to GainPotion).
    GainRandomPotion,
    /// Draw a random potion and try to gain it: it is drawn, then lost, when the slots are
    /// full, and not drawn with `BGSozu` (`BGKnowingSkull.obtainReward` case 0).
    DrawAndGainPotion,
    /// Heal up to a minimum HP (e.g. Meat on the Bone heals to 4 if below).
    HealToMinHP(u16),
    /// Gain 1 block if current block is 0 (Orichalcum).
    OrichalcumBlock,
    /// All monsters dead — queues end-of-combat relic effects, pops combat
    /// screen, and pushes reward screens.
    CombatOver,
    /// Transition to the next act when leaving the boss rewards of an act before `final_act`:
    /// increments act (and the floor, for the boss chest or, after Act 3, the Victory Room),
    /// shuffles `card_deck`, builds the next act's map, replaces the `Map` screen at row 0, and
    /// queues the between-act heal.
    AdvanceAct,
    /// End the run in victory once the last act's map has no nodes left (or a combat-only
    /// fight finishes).
    WinRun,
    /// Gain one of the keys that open Act 4 (`ObtainKeyEffect`).
    GainKey(crate::types::Key),
    /// Put `count` cards at random places in the draw pile, never on top unless it is empty
    /// (`MakeTempCardInDrawPileAction` with `randomSpot`, `CardGroup.addToRandomSpot`).
    AddCardToDrawPileAtRandom {
        #[serde(deserialize_with = "static_data::str")]
        card_id: StaticStr,
        count: u8,
    },
    /// Shuffle the draw pile itself, which counts as a shuffle for relics and powers
    /// (`ShuffleAction(drawPile, true)`).
    ShuffleDrawPile,
    AddCardToPile {
        #[serde(deserialize_with = "static_data::str")]
        card_id: StaticStr,
        pile: Pile,
        count: u8,
    },
    /// Put a card at the bottom of a pile (`CardGroup.addToBottom`).
    PutCardAtBottom {
        #[serde(deserialize_with = "static_data::str")]
        card_id: StaticStr,
        upgraded: bool,
        pile: Pile,
    },
    /// Exhaust the lowest copy of this card in `pile`, if it is still there
    /// (`ExhaustSpecificCardAction`).
    ExhaustFromPile {
        #[serde(deserialize_with = "static_data::str")]
        card_id: StaticStr,
        upgraded: bool,
        pile: Pile,
    },
    /// Player chooses card(s) from hand and applies an action to each.
    SelectFromHand { min: u8, max: u8, action: HandSelectAction },
    /// Player chooses a card from the discard pile to put on top of draw pile.
    SelectFromDiscardToDrawTop,
    /// Player chooses a card from the exhaust pile to put in hand.
    SelectFromExhaustToHand,
    /// Player chooses a card from the discard pile to put in hand with a cost override.
    SelectFromDiscardToHand { cost_override: Option<i8> },
    /// Deal damage to each attacking monster, once per hit in their intent.
    FlameBarrier(i16),
    /// Gain this much Block for each monster that intends to attack, each as its own
    /// Block gain (`BGDarkShacklesAction`).
    BlockPerAttacker(i16),
    /// Double the player's current block.
    DoubleBlock,
    /// Gain temporary strength (capped at MAX_STRENGTH). Applies both Strength
    /// and LoseStrength for the clamped amount.
    GainTemporaryStrength(i16),
    /// Double the player's current strength.
    DoubleStrength,
    /// For each card in hand matching the filter, push per_card effects into the queue.
    /// If exhaust_matched is true, exhaust the matched cards.
    ForEachInHand {
        filter: HandFilter,
        #[serde(deserialize_with = "static_data::slice")]
        per_card: &'static [Effect],
        exhaust_matched: bool,
    },
    /// Same as `ForEachInHand` with an added relic attack bonus (Strike Dummy / Wrist Blade).
    ForEachInHandWithBonus {
        filter: HandFilter,
        #[serde(deserialize_with = "static_data::slice")]
        per_card: &'static [Effect],
        exhaust_matched: bool,
        bonus: i16,
    },
    /// Present the player with a choice between N named effect lists.
    /// Each entry is (label, effects). The player picks one and those effects are queued.
    ChooseOne(#[serde(deserialize_with = "static_data::labelled_effects")] LabelledEffects),
    /// Same as `ChooseOne` with an added relic attack bonus applied to nested damage effects.
    ChooseOneWithBonus {
        #[serde(deserialize_with = "static_data::labelled_effects")]
        options: LabelledEffects,
        bonus: i16,
    },
    /// Same as `ChooseOne`, resolving `TargetReason::Pending` inside nested options to `TargetReason::Relic(relic_id)`.
    ChooseOneForRelic {
        #[serde(deserialize_with = "static_data::labelled_effects")]
        options: LabelledEffects,
        relic_id: String,
    },
    /// X-cost: present choices for spending 0..=current_energy. Per-energy effects are
    /// repeated (energy_spent + bonus) times. Energy is deducted unless `dont_expend_energy`.
    /// `fixed_cost` is captured at card-play time per `BGXCostCardAction` (follow-up copy >
    /// `BGConfusionPower` > `isInAutoplay` / `SkillsCostZero` > `isCostModifiedForTurn`).
    XCost {
        #[serde(deserialize_with = "static_data::slice")]
        per_energy: &'static [Effect],
        bonus: i16,
        card_type: crate::card_db::CardType,
        fixed_cost: Option<u8>,
        dont_expend_energy: bool,
        damage_bonus: i16,
    },
    /// If the current die roll is within [min, max] (inclusive), push effects to the queue.
    ConditionalOnDieRoll {
        min: u8,
        max: u8,
        #[serde(deserialize_with = "static_data::slice")]
        effects: &'static [Effect],
    },
    /// Dispose a played card to the appropriate pile. Only created dynamically
    /// at runtime (never in static CardInfo definitions).
    DisposeCard {
        card: crate::types::Card,
        exhaust: bool,
        rebound: bool,
    },
    /// Move a card to the exhaust pile and trigger on-exhaust power effects.
    ExhaustCard { card: crate::types::Card },
    /// `ExhaustCard` for an Ethereal card while the hand is discarded at the end of the turn
    /// (`TriggerCondition::DiscardingHand`).
    ExhaustEtherealCard { card: crate::types::Card },
    /// A drawn card plays itself if it is still in hand and the player has the energy for its
    /// printed cost (`AttemptAutoplayCardAction`, `CardInfo::autoplays_when_drawn`). The energy
    /// is lost even if the card is already queued by something else (Havoc).
    AttemptAutoplay { card: crate::types::Card },
    /// Draw exactly one card from the draw pile into hand.
    /// If the draw pile is empty, queues ShuffleDiscardIntoDraw + re-queues self.
    /// After drawing, checks for on-draw power triggers (Evolve, FireBreathing).
    DrawOneCard,
    /// Shuffle the discard pile into the draw pile. Fires on-shuffle power triggers.
    ShuffleDiscardIntoDraw,
    /// Deal fixed damage (no Strength scaling) to all non-gone enemies.
    DamageFixedAll(i16),
    /// Push a TargetSelect screen for the player to choose an enemy target,
    /// then deal fixed damage to the chosen target (used by BGJuggernaut).
    DamageFixedTargetSelect { amount: i16, reason: crate::screen::TargetReason },
    /// Push a TargetSelect screen for the player to choose an enemy target,
    /// then apply a power to the chosen target (used by Weak/Fear potions).
    ApplyPowerTargetSelect {
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
        amount: i16,
    },
    /// Push a TargetSelect screen for a shiv attack: ShivOnUseCard + Damage(1) + TickDownAttackPowers.
    /// Snapshots weak/vuln state when executed (used by Cunning Potion and BGNinjaScroll).
    ShivTargetSelect,
    /// Fire `UseCardAction.<init>` side effects for a Shiv attack (`BGShivSurrogate`, type ATTACK):
    /// queues `PlayerOnPlay { Attack }` monster powers (`BGSharpHide`) and `BGAkabekoPower.onUseCard`
    /// (`addToBot` Strength removal behind any already-queued subsequent Shivs).
    ShivOnUseCard,
    /// After an Attack card resolves: tick down player's BGWeakened and
    /// monsters' BGVulnerable. Only ticks powers that were present before
    /// the card was played. `vuln_indices` holds the storage indices of
    /// monsters that had Vulnerable at queue time (no fixed monster-count cap).
    /// Also removes `PowerInfo::tick_marker` from them, so a card takes one stack at most.
    TickDownAttackPowers { had_weak: bool, vuln_indices: Vec<usize> },
    /// After a monster attacks the player: tick down the monster's BGWeakened
    /// and the player's BGVulnerable.
    TickDownMonsterAttackPowers { monster_had_weak: bool, player_had_vuln: bool },
    /// Monster escapes from combat (set is_gone = true).
    MonsterEscape,
    /// Monster steals gold from the player.
    StealGold(u16),
    /// Spawn a new monster into the current combat at horizontal position `x`, always
    /// summoning and inserting it into `turn_order` per `SpawnMonsterAction(m, false)`.
    /// Gets its move pattern the same way as an encounter monster (drawing from
    /// `GameState.move_order_decks` when its `MonsterInfo.pattern` is a pool).
    SpawnMonster {
        #[serde(deserialize_with = "static_data::str")]
        id: StaticStr,
        hp: u16,
        x: Option<i16>,
    },
    /// Walk `slots` in order and spawn `id` with `hp` at each `x` coordinate where no
    /// living monster (`MonsterState::Alive`) currently stands, up to `max` summons per use.
    SummonIntoFreeSlots {
        #[serde(deserialize_with = "static_data::str")]
        id: StaticStr,
        hp: u16,
        #[serde(deserialize_with = "static_data::slice")]
        slots: &'static [i16],
        max: u8,
    },
    /// Spawn or rally monsters from a shared `(id, hp)` pool into fixed slot `x` coordinates
    /// (`BGSpawnTwoGremlinsForGremlinLeaderAction`):
    /// - `initial: true` (pre-battle): draw `slots.len()` distinct entries without replacement
    ///   from `pool` and spawn them in reverse slot order (`addToTop`).
    /// - `initial: false` (rally): check each slot `i` against `turn_order[i]` (matching the
    ///   mod's index-into-monster-list bug, dead ones included), look up slot `i`'s type from
    ///   any monster that has stood at `slots[i]`, and spawn all empty slots in reverse order.
    RallyPoolSlots {
        #[serde(deserialize_with = "static_data::pairs")]
        pool: &'static [(&'static str, u16)],
        #[serde(deserialize_with = "static_data::slice")]
        slots: &'static [i16],
        initial: bool,
    },
    /// Roll the die (1..=6), update monster moves, and immediately lock in if
    /// no die modifiers (Gambling Chip, The Abacus, Toolbox, Gambler's Brew) are available.
    RollDie,
    /// Consume Gambling Chip's once-per-combat use and roll a fresh die (Effect::RollDie).
    RerollDie,
    /// Lock in the combat die roll to `roll`, consume Abacus/Toolbox/Gambler's Brew
    /// per BGTheDieRelic.lockRollAndActivateDieRelics, and fire owned DieControlledRelics.
    /// When `forced` is true (triggered by PlayCard/UsePotion/EndTurn), wildcard die powers
    /// resolve immediately to their fallback (BGTriggerAnyDieAbilityPower.onInitialApplication).
    LockInDieRoll { roll: u8, forced: bool },
    /// Activate an owned DieControlledRelic via an active wildcard power (BGActivateDieAbilityAction).
    ActivateDieRelic { relic_index: u8 },
    /// Remove a wildcard die trigger power, optionally firing its onRemove fallback.
    RemoveTriggerDiePower {
        #[serde(deserialize_with = "static_data::str")]
        power_id: StaticStr,
        activate_fallback: bool,
    },
    /// First step of the end of the player's turn (`GameActionManager.callEndOfTurnActions`):
    /// relics, powers before cards, and cards in hand such as Burn.
    EndPlayerTurn,
    /// A card in hand plays itself at the end of the turn (`triggerOnEndOfTurnForPlayingCard`
    /// adds it to the card queue), then goes to the discard pile.
    PlayEndOfTurnCard {
        card: crate::types::Card,
        #[serde(deserialize_with = "static_data::slice")]
        effects: &'static [Effect],
    },
    /// Fire `Trigger::PlayerEndOfTurn` on the powers (`AbstractRoom.endTurn`), once everything
    /// from `EndPlayerTurn` is done.
    TriggerEndOfTurnPowers,
    /// End-of-turn hand processing (in-hand card triggers, retain, ethereal exhaust, discard).
    DiscardHandAtEndOfTurn,
    /// Finish end-of-turn hand discard after `HandSelectAction::Retain` chose hand indices to keep.
    DiscardUnretainedHand(Vec<u8>),
    /// Activate a combat-scoped clickable relic (Batch 4) by index in `GameState.relics`.
    ActivateCombatRelic { relic_index: u8 },
    /// Apply BGAkabekoPower (+1 real Strength if below MAX_STRENGTH, recording gain in power amount).
    ApplyAkabeko,
    /// Consume BGAkabekoPower after an Attack card or Shiv resolves (removes recorded Strength + power).
    ConsumeAkabeko,
    /// Draw 1 card per card currently in the exhaust pile (BGDead Branch).
    DrawPerExhausted,
    /// Record that a Power card was played this turn on owned BGMummified Hand relic states.
    MarkPowerPlayedThisTurn,
    /// Monster turn phase (block decay, monster moves, monster EOT, next-move update).
    RunMonsterTurns,
    /// Start-of-next-player-turn phase (block decay, turn++, RechargeEnergy, start powers, Draw, RollDie).
    StartPlayerTurn,
    /// Clear a potion slot (e.g. using a potion or consuming Gambler's Brew on lock-in).
    ConsumePotionSlot(u8),
    /// Revive player from lethal damage via Fairy Potion in `slot` (sets HP to 2, destroys slot).
    FairyRevive(u8),
    /// Presents a choice screen to keep or change the die roll (legacy; unused once RollDie uses LockInDie).
    ConfirmDieRoll,
    /// Set the combat die roll to a specific value (legacy; unused once RollDie uses LockInDie).
    SetDieRoll(u8),
    /// Fill all empty potion slots from the potion deck (Entropic Brew).
    FillPotionSlots,
    /// Fire `Trigger::PlayerOnPlayAny` on player powers (matching `AbstractPower.onAfterCardPlayed`,
    /// called from `CardGroup.triggerOnOtherCardPlayed` inside `AbstractPlayer.useCard`).
    /// Runs before the card's own queued effects.
    TriggerPlayerOnPlayAny,
    /// Fire `Trigger::PlayerOnPlay { card_type }` on player and alive monster powers
    /// (matching `AbstractPower.onUseCard` in `UseCardAction.<init>`, e.g. `SharpHidePower`,
    /// `BGCuriosityPower`). Collects triggers before the card's effects execute and queues
    /// `back` effects after this copy's effects (before any follow-up copy).
    TriggerPlayerOnPlay { card_type: crate::card_db::CardType },
    /// Fire `Trigger::PlayerAfterPlay` and `PlayerAfterPlayRealCard` on player and alive monster
    /// powers (matching `AbstractPower.onAfterUseCard` in `UseCardAction.update`). Runs after the
    /// card's effects.
    TriggerPlayerAfterPlay,
    /// Fire `Trigger::PlayerAfterPlay` after a Shiv from a relic or potion
    /// (`CheckAfterUseCardAction`). Unlike `TriggerPlayerAfterPlay`, it is lost if the Shiv wins
    /// the fight: `clearPostCombatActions` only keeps `UseCardAction`.
    TriggerAfterShiv,
    /// Fire `Trigger::PlayerAfterResolve { card_type }` on player and alive monster powers
    /// (matching `AfterCompletelyResolveCardPower.onAfterCompletelyResolveCard` in
    /// `UseCardAction.update` after `if (purgeOnUse) return;`, e.g. `BGAngerPower`).
    TriggerPlayerAfterResolve { card_type: crate::card_db::CardType },
    /// Schedule target selection + `CardQueueItem` enqueueing for a follow-up copy or an
    /// auto-played card (`AbstractBGCard.FollowUpCardChainPatch` -> `TargetSelectScreenAction` +
    /// `NewQueueCardAction`).
    ScheduleFollowUp {
        card: crate::types::Card,
        mode: QueuedCardMode,
    },
    /// `NewQueueCardAction` / `CardQueueItem` constructor step (`BGAboutToUseCard.Patch2`):
    /// consumes a repeat power (if `AutoPlay`), then appends `PlayQueuedCard` with `target`
    /// to the card-queue zone (behind all pending actions, ahead of turn barriers).
    EnqueueQueuedCard {
        card: crate::types::Card,
        mode: QueuedCardMode,
    },
    /// Execute a queued card (`GameActionManager.getNextAction` reading `cardQueue` once
    /// `actions` is empty): checks `canUse` against current state, then either builds the
    /// card's effects onto the front of the queue or disposes of it without effects/triggers.
    PlayQueuedCard {
        card: crate::types::Card,
        mode: QueuedCardMode,
        is_repeated: bool,
    },
    /// Fire `Trigger::EndOfRound` on player and alive monster powers (matching `atEndOfRound`
    /// in `MonsterGroup.applyEndOfTurnPowers`). Runs after all monsters act, before the player's
    /// next turn.
    EndOfRound,
    /// Set a monster's move (or state-machine state) index and update its displayed intent.
    SetMonsterMove(u8),
    /// Replace a monster's move pattern, update its move for the current die roll/turn,
    /// and refresh its displayed intent (`BGCenturion.furyBuff` -> `DieMoveAction`).
    SetMonsterPattern(crate::monster_db::MovePattern),
    /// Heal an alive monster by up to `amount`, capped at `max_hp`. In a boss fight the amount
    /// is scaled by `boss_hp_scales`, like the monsters' HP.
    MonsterHeal(u16),
    /// Heal an alive monster to full `max_hp` (respects `boss_hp_scales`;
    /// `BGChamp.die` -> `HealAction(this, this, this.maxHealth)`).
    MonsterHealFull,
    /// Heal every alive monster by up to `amount`, capped at each monster's `max_hp`
    /// (`BGHealer.takeTurn` case 2).
    MonsterHealAll(u16),
    /// Revive a `HalfDead` monster back to `Alive`, healing it by the given HP (capped at
    /// `max_hp`).
    ReviveMonster(u16),
    /// Queue `then` in front if a monster with this ID is `Alive`, else `otherwise`
    /// (`BGReptomancer.takeTurn` case 1).
    IfMonsterAlive {
        #[serde(deserialize_with = "static_data::str")]
        monster_id: StaticStr,
        #[serde(deserialize_with = "static_data::slice")]
        then: &'static [Effect],
        #[serde(deserialize_with = "static_data::slice")]
        otherwise: &'static [Effect],
    },
    /// Take every card out of the card queue without playing it (`ClearCardQueueAction`,
    /// `BGAwakenedOne.damage`). Cards still in hand stay there; the others are gone. A copy
    /// that is only scheduled (`ScheduleFollowUp`) isn't in the queue yet.
    ClearCardQueue,
    /// Fire `Trigger::PlayerLostPowerCard` (`BGTheBombPower.atEndOfTurnPreEndTurnCards`).
    TriggerPlayerLostPowerCard,
    /// The monster kills itself (`SuicideAction`): straight to 0 HP and `Dead`, past Block and
    /// any lethal response, with its on-death effects.
    MonsterSuicide,
    /// Roll the die again for the monsters only (`SpaghettiRerollDieAction`): changes
    /// `die_roll` and every die-controlled move. Die relics don't fire again and the lock-in
    /// phase doesn't reopen.
    RerollMonsterDie,
    /// A single-target attack card hit zero times (X = 0, `BGSkewerAction`): `DamageType`
    /// `WEAKVULN_ZEROHITS`. No damage, but `MonsterOnHit` fires on the target, or on every
    /// living enemy without a target.
    ZeroHitAttack,
    /// An attack card on all enemies hit zero times (X = 0, `BGWhirlwindAction`). Its hit of 0
    /// damage goes through `DamageInfo.createDamageMatrix`, so Strength, Weak, Vulnerable and
    /// the like can still make it hurt; relics that change a card's damage can't. Curl Up
    /// doesn't react to `WEAKVULN_ZEROHITS`; everything else treats it as an attack.
    ZeroHitAttackAll,
    /// NORMAL-type damage to every enemy without an owner (`BGExplosivePotion`): fixed like
    /// `DamageFixedAll`, and powers that react to any NORMAL hit see it (`MonsterOnHit`), but
    /// not the ones that need an attacker.
    DamageFixedAllOwnerless(i16),
    /// End a monster's "still up" lethal-response window (`cannot_lose = false`, matching
    /// `CanLoseAction`).
    ClearMonsterCannotLose,
    /// Fire a monster's on-death triggers (e.g. SporeCloud) and
    /// transition it to Dead. Queued when any monster reaches 0 HP.
    MonsterDeath(u8),
    Custom(#[serde(deserialize_with = "static_data::str")] StaticStr),
}

/// What to do with cards selected from hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum HandSelectAction {
    #[default]
    Exhaust,
    Discard,
    Upgrade,
    PutOnTopOfDraw,
    Retain,
}

/// Which pile to add a card to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pile {
    Draw,
    Discard,
    Exhaust,
}

/// Which cards in hand to match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandFilter {
    /// All cards in hand.
    AllCards,
    /// Only attack cards.
    Attacks,
    /// Only non-attack cards.
    NonAttacks,
}

/// Who an effect targets (used in static card/power definitions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectTarget {
    TargetEnemy,
    _Self,
    AllEnemies,
    Player,
}

/// Resolved target for effects in the effect queue at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolvedTarget {
    Monster(u8),
    Player,
    NoTarget,
}
