# Batch 6: colorless cards

Adds the 22 colorless cards, the shop's 3 colorless slots and the 6 Neow cards that were left out.
Ascension 0 only.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`. Cards are in
`cards/BGColorless/`, powers in `powers/`. **Read each card, its power and any action it uses in full.**
Where this brief and the Java differ, the Java wins and you report it.

## The deck

`AbstractBGDungeon.java:229-240`: one copy of every `BGColorless` card that is not a Status and not
Special rarity. That is the 22 below. (The plan said 24: `BGXCostChoice` and `BGDistilledChaosChoice`
are Common but Status, so they are filtered out.) Drawing cycles a card to the bottom; obtaining one
removes it. `RewardPools::colorless_deck` and most of the reward effects already exist.

## Cards

Cost, then effects in queue order. `/` is base / upgraded. E = exhausts.

| Card | Cost | Type | Effect |
|---|---|---|---|
| Apotheosis | 2/1 | Power, E (check) | Starter Strikes and Defends get +1 (see below) |
| Apparition | 1 | Skill, E | Gain Intangible. Base is Ethereal |
| Blind | 0 | Skill, E | 1/2 Weak |
| Dark Shackles | 0 | Skill, E | 2/3 block for each living monster whose move deals damage |
| Dramatic Entrance | 0 | Attack, E | 2 damage to all, +1/+3 on turn 1 |
| Finesse | 0 | Skill, E/– | 1 block, draw 1 |
| Flash of Steel | 0 | Attack, E/– | 1 damage, draw 1 |
| Good Instincts | 0 | Skill | 1/2 block |
| Hand of Greed | 2 | Attack | 4 damage, +3/+5 with 10 or more gold |
| Impatience | 0 | Skill | Draw 2/3 if there is no Attack in hand |
| Madness | 0 | Skill, E | The next card this turn is free. Upgraded: Retain |
| Master of Strategy | 0 | Skill, E | Draw 3/4 |
| Mayhem | 2/1 | Power | Each turn, draw a card and play it |
| Mind Blast | 2 | Attack | Damage equal to the other cards in hand, +0/+1 |
| Panacea | 0 | Skill, E, Retain | Remove own Weak and Vulnerable. Check what the upgrade does |
| Panache | 0 | Power | 3/5 damage to all if the hand is empty at the end of the turn |
| Purity | 0 | Skill, E | Exhaust up to 3/5 cards from hand |
| Sadistic Nature | 0 | Power | Applying Weak, Vulnerable or Poison to a monster deals 1/2 damage per stack |
| Swift Strike | 0 | Attack | 1/2 damage |
| The Bomb | 2 | Power | 10/12 damage to all at the end of the third turn |
| Thinking Ahead | 0 | Skill, E | Draw 2/3, then put a card from hand on the draw pile |
| Trip | 2 | Skill, E | 2/3 Vulnerable. Check the upgrade |

## Places this is likely to go wrong

- **Self in hand:** a card is still in the hand while `use()` runs and leaves it afterwards
  (`AbstractPlayer.useCard`). Thinking Ahead therefore always puts a card back when played from hand,
  but not when auto-played with an empty hand. Mind Blast subtracts itself only if it is in the hand.
  Impatience checks when its action runs, not in `use()`.
- **Apotheosis** sets `baseDamage` and `baseBlock` of cards tagged `STARTER_STRIKE` / `STARTER_DEFEND`,
  and refreshes the hand on every draw or discard. Work out which of the simulator's cards have those tags
  (Swift Strike has `STRIKE` only), whether a card created mid-fight or put somewhere else can miss the
  bonus, and whether anything is left once the fight ends. If the result is the same as a flat modifier
  while the power is up, use a modifier and say why. Two copies stack.
- **Apparition** uses `BGInvinciblePlayerPower`, as Ghost in a Jar does: amount 0 if damage was already
  taken this turn, and a second copy does nothing. The existing name check in `Effect::ApplyPower` for the
  starting amount may now deserve to become data.
- **Madness** (`BGFreeCardPower`): capped at 1; used up by the next card that is not `purgeOnUse`; removed
  at the end of the turn. Work out what it does to Madness itself, to X-cost cards
  (`BGXCostCardAction.java:44`), to auto-played and Double Tap copies, and together with Confusion, where a
  card must be affordable. Corruption already makes cards free; share that path.
- **Sadistic Nature** needs a general "player applied a power to a monster" trigger. It fires when the
  application runs, before the cap, for `power.amount` as applied. The damage is Thorns type: not
  affected by Strength, Weak or Vulnerable. Check every way the player applies these powers (cards,
  potions, relics, all-enemy versions) and which count the player as source.
- **Panache and The Bomb** use `atEndOfTurnPreEndTurnCards`. Check where that falls against the end-of-turn
  phases from #115, and against Ethereal cards and Retain for "the hand is empty". Their damage is Thorns
  type, to all monsters.
- **The Bomb:** each copy is its own power with its own countdown. The power list must hold several with
  one ID, and the network must see something sensible. At the end, the original card is exhausted, so
  exhaust triggers fire. `BGTheDieRelic.powersPlayedThisCombat` and `BGCuriosityPower` matter only for the
  Awakened One: leave a comment for batch 8.
- **Mayhem** is a clickable power with `autoActivate`. Read `AbstractBGPower` and everything that handles
  `clickable`, `autoActivate` and `onCooldown`, to find when it fires, whether the player can choose the
  moment, and how several copies behave. The drawn card is played by `BGPlayDrawnCardAction(false)`; Havoc
  uses the same action with exhaust. If other Ironclad powers work this way, see how the simulator does
  them.
- **Dark Shackles** looks at the current move (`getIntentBaseDmg() >= 0`), so a 0-damage attack counts.

## Shop and Neow

- `shop/BGMerchant.java:58-70` and `shop/BGShopScreen.java:50-60`: three colorless cards, with their own
  prices. Check the order in which shop cards are drawn, the Courier's and Membership-type relics, egg
  previews in the shop (`BGMoltenEgg2.java:115`), and what happens to unsold cards.
- Enable the 6 Neow cards (`BGNeowEvent.java:872-900`). The codes are in `state.rs` near
  `'=' => ("CHOOSE_COLORLESS_CARD"`. Check how each reward may be skipped.
- Colorless cards have real rarities, so We Meet Again and other rarity rules apply to them. Transforming
  one gives a class card (`AbstractBGDungeon.java:482`): check that rule.

## Replays

The baseline is the output of the previous batch. Fights that use a fixed or random deck must not change:
keep colorless cards out of the existing random-deck groups and add new groups that include them. Full
runs do change, because shops and Neow change. Show that each changed full run differs first at a shop or
at Neow's options.

## Tests

One per card for base and upgraded, citing the Java, plus each item in the list above; shop slots and
prices; each of the 6 Neow cards; the deck's 22 cards. Update the card and power lists for the network, and
CLAUDE.md's "What's Missing" entry. Correct the 24 in `docs/acts_2_4_plan.md`.

## Also in this batch: two actions the mod forbids

- `potions/AbstractBGPotion.java:21-33`: the potion popup never opens in the N'loth and Joust rooms, so
  potions can't be used or discarded there. Find out when that ends (the next room, by the first reading)
  and stop offering those actions for that time. This is a property of the event in `event_db.rs`, not a
  name check in `state.rs`. Batch 5's tests that discard a potion there need changing.
- A Gambler's Brew choice must do nothing special if the brew is gone by the time it is picked
  (`BGGremlinWheelGame.java:293-309`: the roll is simply kept). Check the same case in the events that use
  `auto_apply_relics` (Lab, Accursed Blacksmith, Joust).
