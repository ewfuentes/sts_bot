# Batch 9: Act 3 events

Branch `acts-9-beyond-events`. Replace `act3_standin_event_pool`, the last stand-in, with Act 3's
real events. Afterwards no `act3_standin_*` is left.

Java is under `~/code/StSBoardGameMod/src/main/java/BoardGame/`: `BoardGame.java:794-809` (which
events), `events/`, `relics/BGWingBoots.java` (the portal's map patches),
`dungeons/AbstractBGDungeon.java:300-660` (rewards). **Where this brief and the Java disagree, the
Java wins; say so in the report.** Leave out the A3+ events (`BGHallwayEncounter` twice,
`BGMerchantEncounter`).

## Rules
Same as batches 7 and 8: state changes go through the effect queue; no checks for a specific power,
monster, relic or event in `state.rs` where a data field or effect would do; existing replay hashes
must not change. Follow the style of `ACT2_EVENTS`: no single-button intro screens, and locked
options are not offered.

## Events
Already in the simulator, so add them to the Act 3 pool and check them against the Java:
`BGGremlinWheelGame` ("BGWheel of Change"), `BGBonfire` ("BGBonfire Elementals"),
`BGANoteForYourself` (still only "Take Nothing") and `BGTombRedMask` (in `OTHER_EVENTS`).

New:
- **Purification Shrine:** remove a card; or remove all curses except the four listed IDs; or leave.
  Check what the first option does with nothing to remove.
- **Mind Bloom:**
  - War: fight a random **Act 1** boss (The Guardian, Hexaghost, Slime Boss, shuffled with
    `miscRng`). Rewards are cleared and a relic is added when the fight starts. Work out from the
    reward patches what gold, cards and potion this fight gives in an event room, in Act 3.
    `StartEventCombat` with the Boss pool currently uses the current act, so it needs a way to name
    the act. It is not the Act 3 boss: winning must not end the run, and `boss_hp_scale` needs a
    decision (say what you did).
  - Awake: upgrade 2 cards, lose 3 HP. Check the order, and what happens with 0 or 1 upgradable.
  - Rich: 5 gold.
  - Healthy: heal to full, gain a random curse.
- **Falling:** three random cards from the deck are shown when the event starts; choose one to lose.
  The cards shown are visible to the player, so they belong in the state. Handle decks with fewer
  than 3 cards, duplicates, and cards that can't normally be removed (nothing checks for that;
  `BGAscendersBane` is the only locked one).
- **Secret Portal:** gain `BGSecretPortalRelic`; there is no way to refuse. Per
  `BGWingBoots.wingedIsConnectedToPatch`, the next move can go to any node in the next row **or
  any later row**. The relic is lost on that move even along a normal path, and Wing Boots don't
  lose a charge then. Check whether the boss node can be reached this way
  (`DungeonMap`/`DungeonMapScreen` in the base game), what floor number results, and whether the
  relic can be traded (price 9999).
- **Winding Halls:** 2 random Common-tier cards, taken from the reward deck; or heal 3 and gain a
  random curse; or lose 2 HP.
- **Sensory Stone:** one colorless card reward; or two of them and lose 2 HP. Check the order of
  the damage and the rewards.
- **The Moai Head:** give a relic for gold equal to its `getPrice()`; or heal to full and then take
  2 damage (`DamageType.NORMAL`, no owner). Locks relics while open (`LockRelicsEvent`).
- **Face Trader:** only one option exists (the gold and leave buttons are never shown): gain a
  random relic, **then** choose a relic to lose, which can be the new one. If the new relic is
  `BGOld Coin` and nothing can be traded, nothing is lost.

Check for every event: whether it locks potions or relic clicks, and what `isBottled`-style filters
apply.

## Tests
New file `simulator/tests/act3_events.rs`: each option of each event, locked and edge cases, Mind
Bloom's fight and rewards for all three bosses, and the portal's reachable nodes (also with Wing
Boots, from the first and the last row).

Replays: everything except `full_act3:500hp` must stay byte-identical. Add a `full_act3` group
without extra HP at the end, in the style of `full_act2`.
