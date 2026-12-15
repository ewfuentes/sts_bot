# Batch 8: Act 3 elites and bosses

Branch `acts-8-beyond-elites-bosses`. Replace `act3_standin_elite_pool` and
`act3_standin_boss_pool` with the real ones. Events stay a stand-in (batch 9). The run still ends
after the Act 3 boss (Act 4 is batch 10).

Java is under `~/code/StSBoardGameMod/src/main/java/BoardGame/`: `monsters/bgbeyond/`, `powers/`,
`dungeons/BGTheBeyond.java` (`generateElites`, `initializeBoss`), `BoardGame.java:704-728`,
`monsters/MonsterGroupRewardsList.java:91-101`. **Where this brief and the Java disagree, the Java
wins; say so in the report.** Use Ascension 0 numbers; A1+ variants are out of scope.

## Rules
Same as batch 7: state changes go through the effect queue; no checks for a specific power,
monster or relic in `state.rs` outside the damage functions; extend triggers, patterns or data
fields so later monsters can reuse them; existing replay hashes must not change.

## Elites (3 gold + relic)
- **Giant Head (80 HP):** `count` starts at 5 and drops in `usePreBattleAction` and `getMove`.
  Work out exactly how many turns it does nothing. After that, every turn: 7 damage + 1 Strength.
  `BGSlowPower` (amount is always 1): +1 to each NORMAL hit on it, in `atDamageReceive`. Get the
  order with Vulnerable's doubling right from the order of its powers.
- **Nemesis (30 HP):** 4 Burns to discard; 4 damage; then alternates 2 damage twice + 1 Burn, and
  7 damage. After each of its turns it gains `BGIntangible`, which sets **every** damage type to
  0. `BGIntangiblePower.atEndOfTurn` skips its first call (`justApplied`), and applying it again
  only stacks. Trace which player turns it covers. This is not the player's Intangible
  (`BGInvinciblePlayerPower`, same ID, limited by amount): keep the two apart.
  Check what still triggers on a hit that does 0.
- **Reptomancer (35 HP):** summons up to 2 Snake Daggers (empty slots only); then 3 damage twice;
  then 7 damage if a Dagger is alive **when that turn starts resolving**, else summons again;
  after the 7 it summons again. Daggers use `SpawnMonsterAction` with `x` 210 and -220. `die()` is
  commented out, so Daggers fight on after it dies.
- **Snake Dagger (5 HP):** 2 damage; then 5 damage and it loses all its HP (`LoseHPAction`, the
  HP it had when the turn began).

## Bosses (no card, gold or relic; White Beast Statue still gives its potion)
- **Time Eater (60 HP):** cycle: 2 damage twice; 3 Slimed to discard; 6 damage + 1 Dazed in the
  draw pile + 1 Strength. `BGTimeWarpPower` is on the **player**: starts at 5; the three moves
  reset it to 4, 3 and 5. Each card used takes 1 off; at 0 no card can be played. Find out whether
  that also blocks auto-played, copied and queued cards (Havoc, Mayhem, Distilled Chaos, Double
  Tap), and what happens to them. Resetting replaces the amount, so it needs a separate way to
  count down. At 0 HP the first time: `LethalMode::StillUp`, heal 30, 1 Strength, lose Vulnerable
  and Weak.
- **Awakened One (50 HP)** with two Cultists (9 HP). Moves: 3; 5; 2 twice; repeat. Curiosity:
  each Power card played gives it `BGUncappedStrengthPower`, a **separate** power from Strength.
  At 0 HP the first time: half dead, powers cleared, waiting cards cleared, its turn then revives
  it at 50 HP. Second form: 7; 4 damage + 2 Voids to discard; 3 twice + 1 Strength; repeat.
  Killing it for good doesn't end the fight while a Cultist is alive. See the note on The Bomb in
  `power_db.rs` about Curiosity. `powersPlayedThisCombat` only matters at A10+.
- **Void (`BGVoidCard`):** new status card. Check `triggerWhenDrawn` and
  `AttemptAutoplayCardAction`: how it plays itself, what it costs, and what happens without energy.
- **Donu and Deca (50 HP each, Deca first):** Deca: 3 damage twice, then 1 Dazed in the draw pile +
  1 Slimed to discard. Donu: 1 Strength to every monster, then 3 damage twice.

## Check across the batch
- `bossList` uses "Time Eater" while `BoardGame.java` registers "BoardGame:Time Eater". Pick the
  ID the way Act 2's bosses do; `encounter_rewards`, `is_elite`, `is_boss` and the glue must agree.
- `fight_progress`, `boss_hp_scale` and JSON round trips with second lives and summons.
- Feed counts Awakened One and Time Eater reaching 0 HP, even the first time.
- A run that wins Act 3 ends in victory.

## Tests
New file `simulator/tests/act3_elites_bosses.rs`: for each fight the monsters, HP and reward; for
each monster its moves over enough turns to repeat; and every special rule above.

Replays: all 462,000 existing lines except `full_act3:500hp` must stay byte-identical. That group
should now meet the real elites and bosses.
