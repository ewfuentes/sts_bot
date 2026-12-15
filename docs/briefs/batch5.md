# Batch 5: Act 2 events

Replaces `act2_standin_event_pool` in `dungeon.rs` with the real Act 2 pool. Act 3's stand-ins stay.
Ascension 0 only.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`; events are in `events/`,
option texts in `src/main/resources/**/eng/` event strings. **Read each event's Java in full and check
every number below against it**; where they differ, the Java wins and you report it.

## Pool (`BoardGame.java:772-785`)

14 events, once each: Gremlin Wheel Game (already in `event_db.rs`, shared with Act 1) and the 13 below.
The other Act 2 registrations are Ascension 3 only (`BGTheMausoleum`, `BGForgottenAltar`,
`BGHallwayEncounter` twice, `BGMerchantEncounter`): leave them out and list them in a comment.
Use each Java class's `ID` string as the event ID. Put these events in an `ACT2_EVENTS` table.

## Events

Costs are paid before the reward. "Locked" options are not offered.

| Event | Options |
|---|---|
| `BGGoldShrine` | Gain 2 gold. / Gain 7 gold and a random curse. (Only two buttons exist; the third case is unreachable.) |
| `BGCursedTome` | Curse, then choose 1 of 3 rare cards. / Lose 2 HP, gain a random rare card. / Lose 1 HP, normal card choice. |
| `BGBackToBasics` | Remove a card. / Upgrade the first upgradable starter Strike and the first upgradable starter Defend. |
| `BGDrugDealer` | Lose 1 HP, upgrade a card. / Lose 2 HP, transform 2 cards. / Leave. |
| `BGDesigner` | 2 gold (needs an upgradable card): upgrade. / 3 gold: remove. / 5 gold (needs an upgradable card): remove, then upgrade. / Lose 1 HP. |
| `BGWomanInBlue` | 2 gold: 1 potion reward. / 3 gold: 2 potion rewards. / Lose 1 HP. |
| `BGBeggar` | 2 gold: remove a card. / Leave. |
| `BGKnowingSkull` | See below. |
| `BGANoteForYourself` | See below. |
| `BGColosseum` | See below. |
| `BGNloth` | Lose a random tradeable relic, choose 1 of 3 rare cards. / Give a potion of your choice, gain a random rare card. / Leave. |
| `BGWeMeetAgain` | 4 gold, or a tradeable relic of your choice, or an Uncommon or Rare card of your choice: gain a relic. / Attack (nothing happens). |
| `BGTheJoust` | Bet 2 gold, or a tradeable relic of your choice, or a potion of your choice: die roll, 4+ gains 6 gold. / Leave. |

Details:

- **Potion rewards** (Woman in Blue) are a reward screen: each can be taken or left, and
  `noCardsInRewards` means no card pack is drawn. The existing `OpenThreePotionsReward` also draws and
  throws away a card pack, which is right only for Neow. Add a general `OpenPotionRewards { count }`
  without changing Neow.
- **Knowing Skull**: potion, 3 gold, or a normal card choice, each costing 1 HP. Pick one; then pick one
  of the other two or leave; then it is over. There is no leaving before the first pick. HP is lost
  before the reward. The potion is drawn from the deck even when the belt is full, and then lost
  (`PotionHelper.getRandomPotion` runs before `obtainPotion`); with Sozu nothing is drawn. Compare
  `Effect::GainRandomPotion`, which skips the draw when full, and check whether it has other callers
  before changing it: if you can't keep them exact, add a separate effect.
- **A Note For Yourself** offers a card choice from each *other* character's deck (and the Defect's adds
  Prismatic Shard). None of those cards exist in the simulator. Each card choice can be skipped, so
  implement the event as a single "take nothing" option, which is a result the mod allows. Keep it in the
  pool so the other events keep their true frequency. Say in a comment what is missing.
- **The Joust** uses the existing `EventDieRoll` with `auto_apply_relics: true` (Abacus turns 3 into a
  win, Toolbox turns 1 into a win, Gambling Chip rerolls once, Gambler's Brew turns a loss into a win).
  Check `BGTheJoust.java` against that path. The brew is looked for *after* the bet is paid, so a bet
  brew can't be used.

## Tradeable relics

`AbstractBGRelic.usableAsPayment`: not Boss, Starter or Special tier, with overrides in `BGWarPaint`,
`BGWhetstone`, `BGMoltenEgg2`, `BGToxicEgg2`, `BGWingBoots`, `BGOldCoin` and the `BGDiscarded*` relics.
Read the tier from each relic's constructor; don't guess it from the name. Put this in `relic_db.rs` as
data plus one function (`is_tradeable(&Relic)`), not as name checks in `state.rs`. Test every relic the
simulator has against a table you build from the Java.

Losing a relic is `Effect::LoseRelic`, which removes the last relic with that ID, as
`AbstractPlayer.loseRelic` does. Check whether any tradeable relic has an `onUnequip` that matters. The
lost relic does not go back into the relic deck.

`BGNloth`, `BGWeMeetAgain` and `BGTheJoust` implement `LockRelicsEvent`: while they are open, clickable
relics can't be used. Check exactly when each event releases the lock, and that the simulator offers no
`UseRelic` in that window. For other events, the mod does allow it: check that the simulator agrees, and
report it if not rather than changing it.

## Colosseum

Warm Up: a hallway fight. Main Event: an elite fight. No leaving.

- The mod takes the next encounter from `monsterList` or `eliteMonsterList`. In the simulator the map
  assigns encounters up front. After assigning every node, `generate_act_map` takes one more encounter
  from the hallway and the elite iterators and stores both on `ActMap` as spare encounters, hidden and
  `#[serde(skip)]` like `MapNode::encounter`. This must not consume any extra random numbers.
- Add `Effect::StartEventCombat { pool: EncounterPool }` (or similar). Move the code that builds a combat
  from an encounter ID out of the `TravelTo` handler into one helper both use. The fight goes on top of
  the map, and when it ends the player is back on the map.
- Rewards are the encounter's own gold and potion plus a card choice. The elite also gives a relic, and
  its cards are upgraded (`AbstractBGDungeon.java:342-346`).
- The room is not a `MonsterRoomElite`. The Eggs therefore *do* spend a charge here
  (`BGMoltenEgg2.java:73`, `BGToxicEgg2.java:68`), unlike a normal Act 2 elite. That is `from_elite` on
  `CombatRewards`. Check everything else that depends on the room type.
- Act 3's Mind Bloom will start a boss fight the same way, so the effect should make that possible without
  a rewrite.

## Design rules

- Every change goes through the effect queue. The choice screens pause the queue and the remaining effects
  run afterwards: "bet a relic" is `[choose a relic to lose, EventDieRoll]`.
- No event IDs in `state.rs`. Events are data in `event_db.rs`; what they need becomes general effects
  (choose a relic to lose, choose a potion to lose, lose a random tradeable relic, upgrade a starter
  Defend, remove a card of given rarities, open a follow-up set of options).
- Conditions become data too. Add what is needed (`HasUpgradableCard`, `HasPurgeableCard`, `HasPotion`,
  `HasTradeableRelic`, `HasPurgeableCardOfRarity`, and a way to require several).
- The follow-up options (Knowing Skull) are an effect holding more `EventOptionInfo`s, filtered by the same
  conditions as the first screen. An `EventDieRoll` inside follow-up options must get the node's seed too.
- Choosing a relic or potion: reuse `ChoiceSelect`, with a label holding the relic or potion ID. The
  network sees a hash of the label (`label_bucket` in `py.rs`, 256 buckets). Test that no two options of
  one event share a bucket, and change a label if they do.
- All new states must survive JSON: choice screens reached through the new effects, with effects left in the
  queue. Test a round trip in the middle of Joust (relic choice open, die roll queued).

## Must not change

- Act 1, and all 243,000 existing `replay_trace 3000` lines.
- Card, monster, power and relic vocabularies, unless an item really is new.

## Tests

One test per option of every event, with the Java line it comes from, plus locked options, the pool's
contents, Joust with each die relic and with the brew (bet and kept), the Nloth relic choice varying with
the random state, Colosseum both ways (rewards, egg charges, back on the map, death in the fight), the
spare encounters leaving generated maps unchanged, and the JSON round trip.

Also extend `replay_trace` with full runs through Act 2 (`--final-act 2` behaviour, 3,000 seeds), appended
after the existing lines, so events are exercised. Report how often each Act 2 event was entered and each
option chosen, and any panics.
