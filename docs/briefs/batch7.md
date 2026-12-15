# Batch 7: Act 3 hallway fights

Branch `acts-7-beyond-hallways`. Replace `act3_standin_strong_pool` with the ten real Act 3
hallway encounters. Elites, bosses and events stay stand-ins (batches 8 and 9).

Java is under `~/code/StSBoardGameMod/src/main/java/BoardGame/`: `monsters/bgbeyond/`,
`powers/`, `dungeons/BGTheBeyond.java`, `BoardGame.java:654-703` (encounters),
`monsters/MonsterGroupRewardsList.java:81-90` (rewards). **Where this brief and the Java
disagree, the Java wins; say so in the report.** Ascension variants (A7 encounters, A7 Maw) are
out of scope.

## Rules
- State changes go through the effect queue.
- No checks for a specific power, monster or relic in `state.rs` outside the damage functions.
  Add a trigger, a pattern or a data field that later monsters can reuse.
- Reuse what exists first: `LethalResponse`, `ReviveMonster`, `MonsterOnAttackedSurvived`,
  `MonsterOnHit`, `MonsterOnDamaged`, `EndOfRound`, `PlayerAfterPlay`, `MoveOrderDecks`.
- New `GameState`/`Monster` fields must not change existing replay hashes.

## Encounters (equal weight, no weak pool)
| Encounter | Monsters, left to right | Gold | Potion |
|---|---|---|---|
| Jaw Worms (Hard) | 3 Jaw Worms, 10 HP, orders `SDA`, `DAS`, `ASD` | 2 | no |
| Spire Growth | Spire Growth | 1 | yes |
| Exploder and Friends | Exploder, Repulsor `3D`, Spiker | 1 | no |
| Repulsor and Friends | Repulsor `D3`, Exploder, Spiker | 0 | yes |
| Orb Walker v2.3 / v3.2 | Orb Walker `23` / `32` | 1 | no |
| Transient | Transient | 2 | no |
| Maw | Maw | 1 | no |
| Writhing Mass | Writhing Mass | 0 | yes |
| 3 Darklings | Darklings `2S3`, `32S`, `S32` | 0 | yes |

## Monsters
- **Jaw Worm (difficulty 2):** 4 damage; 3 damage + 1 Block; 1 Strength then **3** Block.
- **Spire Growth (28 HP):** turn 1 does nothing whatever the roll; then 1-3: 2 + 3 damage,
  4-6: 4 + 2. Needs a "fixed first turn, then die" pattern.
- **Orb Walker (22 HP):** `2`: 2 damage + 1 Strength; `3`: 3 damage + 1 Dazed in the draw pile.
  It also starts with `BGOrbWalkerPower`: 1 Strength at the end of **every** round.
- **Transient (99 HP):** attacks for 6, 9, 12, 15. `FadingPower(4)` (base game, `duringTurn`)
  counts down after each of its turns and kills it after the fourth attack.
  `BGShiftingPower.onAttacked`: whenever it loses HP to **any** damage type, the player gains
  that much Block at once (`addToTop`). Check which number it uses on a killing blow.
  That Block can trigger Juggernaut, which hits again: `BGJuggernautPower.onGainedBlock` stops at
  20 Block. Test that chain and make sure it terminates.
- **Maw (28 HP):** 1 Vulnerable on the player; then repeats: 2 damage twice, 2 Strength, 6 damage.
  (Later intents show 3 hits but it deals 2, `multiCount`.)
- **Writhing Mass (27 HP):** six-way die, rolls 1-6: 1 Vulnerable / 2 Dazed / 3 damage twice /
  5 damage + 5 Block / 7 damage / 4 damage + 1 Weak. `BGReactivePower`: each normal attack hit
  that costs it HP and leaves it alive queues a new roll **at the back**
  (`SpaghettiRerollDieAction`). That changes `monsterRoll` and every monster's move, so Spot
  Weakness sees the new roll, but it does not touch `finalRelicRoll`: relics don't fire again and
  the lock-in phase doesn't reopen.
- **Exploder (8 HP):** 3 damage; nothing; 10 damage then `SuicideAction`. `BGExplosivePower(3)`
  only counts down; it does nothing at 1.
- **Repulsor (7 HP):** `D`: 1 damage + 2 Dazed; `3`: 3 damage.
- **Spiker (10 HP):** order dealt from `getSummonSpiker` (`2T`, `T2`, no replacement, refilled when
  empty). `2`: 2 damage; `T`: 1 more Spikes. `BGSpikerPower` starts at 1, capped at 5. When a
  normal hit lands (also a zero-hit attack, `WEAKVULN_ZEROHITS`, and a fully blocked one), the
  **player** gets `BGSpikerProcced` with the Spiker's amount at that moment, replacing any earlier
  amount. After the card is used it deals that much THORNS damage to the player once and goes
  away, even if the Spiker died. So once per card, not per hit. `BGSpiker.die` looks for the power
  under another ID, so it does nothing.
- **Darkling (8 HP):** `S`: 3 Block + 1 Strength; `2`: 2 damage twice; `3`: 3 damage + heal 2.
  At 0 HP while another Darkling is up it becomes half dead: powers cleared, move set to 6
  (does nothing). `regrowthCheck` revives it at 4 HP **at the end of the round**, after the
  `atEndOfRound` powers. When the last one falls they all die. `__test_darkling` revives on its
  own turn instead, so don't copy that part. Check what a die roll does to a half-dead Darkling's
  move, and which relics see each of the two deaths (`onMonsterDeath`).

## Engine notes
- `MoveOrderDecks` only deals `DieRoll3`. Adding two-way decks must leave every Act 1 and 2 deal
  unchanged, including after `determinize`.
- Compare the Dazed arguments (`randomSpot=false, autoPosition=true`) with how existing monsters'
  Dazed is placed.
- A monster that kills itself ends at 0 HP and, if it was the last, wins the fight with the normal
  reward. Check `fight_progress`.
- Every new pattern and effect must survive a JSON round trip.
- Update the live-game glue and `replay_trace` if they list monsters, powers or encounters.

## Tests
New file `simulator/tests/act3_hallways.rs`: for each encounter the monsters, HP and reward; for
each monster its moves over several turns and every special rule above. Include: Spiker hit by a
multi-hit card, hit for 0, killed, and a zero-hit Whirlwind; Writhing Mass not rerolling on
Combust damage or on a kill; Transient killed versus faded; two Darklings down at once, then
revived; all three down; Exploder killing itself last and not last.

Replays: existing single-fight and one-act lines must stay byte-identical. If `replay_trace` can
run three acts, add a `full_act3:500hp` group in the style of `full_act2:500hp` (stand-in elites,
bosses and events are fine).
