# Acts 2–4: simulator plan

Gemini (`agy`) implements, Claude reviews. Scope is the simulator only. Training
changes (value classes, `act` feature, warm start) come later.

The authority for every number and ordering is `~/code/StSBoardGameMod/`.
Where this plan and the mod disagree, the mod wins: report it, don't guess.
Target ascension is 0. Keep the existing `ascension` checks' style where a value
differs by ascension, but A1+ content is out of scope.

## Rules (a violation blocks the batch)

1. **State changes go through the effect queue.** Code outside an `execute_effect`
   handler may read state and queue effects. It may not change HP, block, powers,
   gold, piles, monsters, moves or the map. Handlers queue follow-up effects
   rather than doing a second thing inline.
2. **No checks for specific powers.** No new `power.id == "..."` outside
   `power_db.rs`. The same goes for monster IDs outside `monster_db.rs` /
   `encounter_db.rs`. If a power needs new behaviour, add a trigger, modifier or
   data field that describes the *event*, not the power, and declare it in the
   power's table entry. **Exception: the damage pipeline** (`calculate_damage` and
   the HP-loss step after Block). Name checks are fine there, for the existing
   powers and for new ones that only change a damage number (Slow, Flight,
   Invincible, Zero Damage). Keep them inside those functions.
3. **Match the mod exactly, including its bugs.** If something can't be
   represented, stop and say so.
4. **Cite the mod** (`BGFlightPower.atDamageFinalReceive`) where order or numbers
   aren't obvious.
5. **Tests come from the mod, not from the implementation.** Expected values are
   worked out from the Java and the test says which method they come from.
6. No edits to existing test expectations unless the mod shows the old value was
   wrong. List each one in the batch report.

## Engine pieces to add

Names are suggestions; the shape matters.

### A. Powers as data (`PowerInfo`)

| Field | Replaces / enables |
|---|---|
| Stacking rule: add (optional cap), replace, or keep existing | Confusion and Time Warp (replace), Beat of Death (cap 3), Spiker (cap 5) |
| Whether the power survives at amount <= 0 | Confusion sits at -1, Time Warp at 0; today `apply_power` removes both |
| Card-play modifiers: cost override from amount, play limit from amount | Confusion, Time Warp |

The damage pipeline stays as it is, with name checks. When adding Slow and Flight,
take their position relative to Strength, Weak and Vulnerable from the Java.

### B. Triggers

| Trigger | Batch | First users |
|---|---|---|
| `PlayerOnPlayAny` (as a card is played, before its effects resolve) | 1 | Confusion's reset |
| `PlayerAfterPlay` (after a card's effects resolve) | 1 | Time Warp |
| `MonsterOnHit` (attack landed, even if fully blocked) | 1 | Spiker |
| `MonsterOnAttackedSurvived` (unblocked attack damage, not lethal) | 1 | Reactive |
| `MonsterDealtDamage` (unblocked attack damage to the player) | 1 | Painful Stabs |
| `MonsterStartOfTurn` | 1 | Beat of Death |
| `EndOfRound` | 1 | Zero Damage, Darkling regrowth |
| `PlayerTurnReady` (after draw and die lock-in) | 10 | Surrounded |

Triggers carry an event value (e.g. damage dealt) that effects can use the same
way they use the power's amount today. Shifting needs it: player Block = damage taken.

### C. Monsters as data (`MonsterInfo`)

- **Lethal response**: what happens at 0 HP instead of dying. Slime Boss, Awakened One and
  Darklings go half-dead; Champ and Time Eater stay targetable at 0 HP until a queued heal.
  The Slime Boss's `DeadPendingSummon` becomes `HalfDead` and all of them share it.
- **No separate phases.** `MovePattern::StateMachine` plus `Effect::SetMonsterMove(n)`
  covers Champ, Awakened One and the Collector.
- **Die-select effects**, queued when the die picks a move. Snecko applies Confusion from
  `dieMove`, so it must re-fire whenever the die changes.
- **Move effects are routed generically.** Remove the per-effect match that panics
  in `queue_monster_turns`.
- Monsters' Block decay respects `PreventBlockDecay` (Spheric Guardian's Barricade).
- **Summon slots (batch 4).** Reptomancer, Collector and Gremlin Leader summon repeatedly;
  appending forever would overflow `vuln_mask: u8` and the 4 monsters the network reads
  (`take(4)` counts dead ones). A summon should refill a dead monster's slot, which also
  keeps indices in queued effects valid. Turn order must match the mod's monster list order.

### D. Acts

- `Effect::AdvanceAct`: act + 1, heal (full below A6, else 4; `Ascension259Patch`),
  new map, reset to the start node.
- `GameState.final_act`: beating that act's boss wins the run. **Default 1**, so
  current training and checkpoints behave exactly as they do now.
- `pop_screen` and `post_combat_state` stop treating "map is empty" as a win in
  earlier acts.
- One map generator driven by per-act data (layouts, edges, pools, row count).
  Act 2 is 10 rows, Act 3 is 9, Act 4 is a fixed rest → shop → empty room (Shield and Spear at Ascension 11+) →
  Heart path.
- Acts 2–3 have no weak encounters (`generateWeakEnemies(0)`).
- Act 3's boss gives no gold, cards or boss relic. White Beast Statue interacts
  with this (`rewardAllowed`); check it.
- The next act's map must not be predictable from a searched state: `determinize`
  reseeds it.
- Check whether the boss chest room counts as a floor.

## Batches

Each is one branch stacked on the previous one, as with Relics 1–4.

| # | Batch | Done when |
|---|---|---|
| 0 | **Replay trace tool**, then power stacking and card-play modifiers (A). No behaviour change. | Replay traces identical before and after (below) |
| 1 | **Triggers and monster data** (B, C). Slime Boss's split moves onto the shared half-dead path. | Replay traces identical; no new power names outside the damage pipeline |
| 1b | **Card-play fixes**: auto-played, repeated and X-cost cards follow the mod. Changes Act 1. | Per-fix tests; starter-deck traces identical |
| 2 | **Acts** (D), with Act 1 encounters standing in for Act 2 | A random run passes from Act 1 to Act 2; `final_act = 1` traces identical |
| 2b | **Act 1 monster fixes**: solo Looter HP, move orders dealt from decks. Changes Act 1. | Per-fix tests; only Looter, slime and louse traces change |
| 3 | **Act 2 hallways**: Centurion/Healer, Byrds, Cultists, Chosen, Looter/Mugger, Shelled Parasite, Spheric Guardian, Snake Plant, Snecko | Per-monster tests |
| 3b | **Summon slots and turn order**: summoned monsters take their place in line. Changes two Act 1 fights slightly. | Only Large Slime, Slime Boss and full-run traces change |
| 4 | **Act 2 elites and bosses**: Book of Stabbing, Gremlin Leader, Taskmaster; Automaton, Champ, Collector | Per-monster tests |
| 5 | **Act 2 events** (13 new) | Per-option tests |
| 5b | **Waiting effects**: an action that doesn't answer an open question, such as discarding a potion, no longer resumes what waits for the answer. Changes Act 1. | A test per kind of screen; every changed trace first differs at such an action |
| 6 | **Colorless cards** (22 in the deck), shop slots, the 6 omitted Neow cards | Per-card tests |
| 6b | **Act 1 fixes**: Siphon Soul, the cap on Weak and Vulnerable, card types, clickable Combust, Havoc and Distilled Chaos, Uppercut and Shockwave, the order at the end of the turn. Changes Act 1. | Per-fix tests; every changed trace first differs where one of the fixes applies |
| 7 | **Act 3 hallways** (brief: `docs/briefs/batch7.md`): Jaw Worms, Spire Growth, Orb Walker, Transient, Maw, Writhing Mass, Darklings, Exploder/Repulsor/Spiker | Per-monster tests |
| 8 | **Act 3 elites and bosses** (brief: `docs/briefs/batch8.md`): Giant Head, Nemesis, Reptomancer; Time Eater, Awakened One, Donu and Deca | Per-monster tests |
| 9 | **Act 3 events** (brief: `docs/briefs/batch9.md`) (8 new) | Per-option tests |
| 10 | **Act 4**: keys, Heart; Shield and Spear is Ascension 11+ only (brief: `docs/briefs/batch10.md`) | Per-monster tests; full run completes |

Batch 1 carries the design risk and gets the closest review. 3 onward should
be mostly table entries; if a later batch needs engine changes, that is a sign the
trigger design missed something and is worth a pause.

### Replay traces

Before batch 0 changes anything, add a tool that plays N seeded random games and
writes a hash of the serialized state after every action. Record the traces on
`main`, then require identical output after batches 0–2. It also has to cover
fights the random player rarely reaches, so run it on each Act 1 encounter directly
as well as on full runs.

## Review loop

1. Claude writes a batch brief: scope, mod files to read, hooks to use, tests expected.
2. `agy` implements it in a separate worktree and reports what it did, what it
   couldn't represent, and any test expectation it changed.
3. Claude reviews the diff against the mod source and the rules above, and runs
   tests, traces and random-play runs itself rather than relying on the report.
4. Findings go back to the same `agy` conversation. Repeat until none are left.
5. Each batch becomes its own PR, stacked on the previous one. The user reviews them all at
   the end, so nothing is merged before then.
