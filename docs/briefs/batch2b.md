# Batch 2b: Looter HP and move-order decks

Two places where Act 1 monsters differ from the mod. Both change Act 1 play on purpose. Mod paths
are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`.

## 1. Looter

`monsters/bgexordium/BGLooter.java:60`: a Looter that is not in hard mode has 9 HP below
Ascension 7 and 7 HP from Ascension 7. The `BoardGame:Looter` encounter uses 7. The simulator
plays Ascension 0, so it should be 9.

Check every other Act 1 encounter's HP and move order against `BoardGame.java` (the `addMonster`
calls) and the monster constructors at Ascension 0. Report any other difference; fix it if it is
the same kind of data error.

## 2. Move-order decks

Some monsters get their die-roll order from a small deck: `BGExordium.getSummonAcidSlime`,
`getSummonGreenLouse`, `getSummonSpikeSlime`, `getSummonLargeSlime`, and in later acts the
`getSummon*` methods in `BGTheCity` and `BGTheBeyond`. An order is dealt from the shuffled deck
without replacement, and the deck is refilled and shuffled only when it is empty. It carries over
between fights and acts.

The simulator draws one at random each time (`draw_from_pool`), so it can repeat an order while
others are still in the deck. Replace that with decks on `GameState`:

- One deck per monster ID that uses a pool. Keep the pool definition on `MonsterInfo`, as now.
  Batches 3, 4 and 7 only add entries.
- A new run starts with full decks. (The mod's decks are static and survive into the next run.
  Ignore that and say so in a comment.)
- The order of the cards left is hidden, but which cards are left is known. Use the existing
  `Pool` type and reshuffle the remainder in `determinize`.
- A deck may hold the same order twice (`getSummonLargeSlime` has "W4S" twice). Keep that.
- Every place that creates a monster uses the deck: encounters, splits, summons, and monsters
  added by effects. Combat-only states loaded from JSON without decks start with full ones.
- Old JSON must still load.

## Tests

- Looter's HP.
- Four medium Acid Slimes created in one run get four different orders, and the fifth comes from a
  refilled deck.
- Decks survive from one fight to the next and from one act to the next.
- Two copies of a state determinized with different seeds can deal different orders, but both deal
  only orders still in the deck.

Report which kinds of replay trace should change and why.
