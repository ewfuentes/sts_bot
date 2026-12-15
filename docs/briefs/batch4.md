# Batch 4: Act 2 elites and bosses

Replaces Act 2's elite and boss stand-ins. Events stay stand-ins. Ascension 0 only; list the skipped
Ascension cases in comments.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`. Monsters are in
`monsters/bgcity/`, encounters in `BoardGame.java`, pools in `BGTheCity.generateElites` and
`initializeBoss`. **Check every number against the Java**; where they differ, the Java wins and you
report it.

## Encounters

| Encounter | Monsters, in list order | x |
|---|---|---|
| `BoardGame:Book of Stabbing` | Book of Stabbing | – |
| `BoardGame:Gremlin Leader` | Gremlin Leader, with two gremlins summoned in front | 35; −366, −170 |
| `BoardGame:Taskmaster` | Blue Slaver "W2d", Taskmaster, Red Slaver "DV3" | – |
| `Automaton` | Bronze Automaton, with one Bronze Orb summoned in front | −50; −300 |
| `Champ` | Champ | – |
| `Collector` | Collector, summons Torch Heads | 60; −285, −470 |

## Monsters

| Monster | HP | Moves, with effects in queue order |
|---|---|---|
| `BGBookOfStabbing` | 30 | A: remove own Painful Stabs, 1 damage, gain Painful Stabs, 1 damage, +1 Strength. B: 3 damage, +1 Strength. A, B, A, B… |
| `BGGremlinLeader` | 30 | A: 2 damage, then +1 Strength and 1 block to every living monster including itself. B: 5 damage. C: rally. A, B, C… |
| `BGSlaverBoss` (Taskmaster) | 13 | 1 damage, +1 Strength, every turn |
| `BGBlueSlaver` "W2d" | 10 | Rake 2 + 1 Weak. Sweep 2. Stab 2 + 1 Dazed. |
| `BGBronzeAutomaton` | 55 | +1 Strength. 1 damage twice. +1 Strength, then remove own Weak and Vulnerable. 7 damage. Repeat. |
| `BGBronzeOrb` | 19 | 3 damage. 2 damage + 1 Dazed. Automaton gains 3 block. Deck: "3DB", "3BD", "DB3", "B3D" |
| `BGChamp` | 40 | Phase 1: 4 damage. 1 Weak, +1 Strength. 5 damage, 3 block. Repeat. Phase 2 below. |
| `BGTheCollector` | 57 | Summon. 3 damage, +1 Strength to every living monster. 5 damage. Then, once per fight: 2 Weak, 2 Dazed to draw pile, 2 Burn to discard. Back to summon. |
| `BGTorchHead` | 9 | 1 damage, every turn |

## Mechanics

- **Painful Stabs** (`powers/BGPainfulStabsPower.java`): unblocked attack damage to the player adds
  1 Dazed to the draw pile. The trigger exists (`MonsterDealtDamage`). The Book removes it before
  its first hit and regains it before the second, so only the second hit of A can add a Dazed, and
  B can too.
- **Removing a power** needs a general effect, used by the Book, the Automaton and the Champ.
- **Champ's second phase** (`BGChamp.die`): use the `StillUp` lethal response, once. When it would
  die: remove the warning power, heal to full, then allow it to die again, with its next move set
  to: remove own Weak and Vulnerable. After that it alternates 4 damage twice and +1 Strength.
  `BGChampPhase2WarningPower` has no rules of its own, but add it, since it tells the network which
  phase the Champ is in. The heal must respect `boss_hp_scale`. Test the Champ being brought to 0
  after its move has already advanced: its next move must be the phase 2 one, not the next phase 1
  move. (The first version of this brief had Flame Barrier do this during the Champ's attack. In
  this mod Flame Barrier deals its damage at once, on the player's turn.)
- **Collector's slots**: the first summon fills −285, then −470. Later ones refill only empty slots
  in the same order. Use `SummonIntoFreeSlots`.
- **Gremlin Leader's rally** (`actions/BGSpawnTwoGremlinsForGremlinLeaderAction.java`), bug included:
  - `pickTwoGremlins` deals two types from the eight-gremlin pool when the fight starts. Slot 0
    always respawns the first type and slot 1 the second.
  - A slot is "empty" when the monster at **that index in the monster list**, dead ones included,
    is dying. It does not check who is standing there. Once slot 0's gremlin has died and been
    replaced, index 1 holds the dead one. From then on every rally summons another slot 1 gremlin,
    even while the previous one lives.
  - Both checks happen first. The summons are queued with `addToTop`, so slot 1's gremlin is
    inserted before slot 0's.
  - The encounter lists two `BGGremlinPlaceholder`s, dead from the start, so that the first call
    sees both slots empty. You can skip them if the first call always summons both, but say how you
    know nothing else depends on them.
  - Slot types need no new state: a slot's type is that of any monster that has stood at that `x`.
  - Share the gremlin pool with the Act 1 gremlin teams instead of copying it, and move that
    encounter-name check out of `state.rs` if it can become encounter data. Act 1 traces must not
    change.
- **The fight ends only when every monster is dead.** Killing the Leader, the Collector or the
  Automaton leaves its minions fighting.
- **Second slots**: each summoned gremlin starts its own move cycle. It must not act, or advance
  its move, in the turn it appears.
- **Fight progress** (`GameState::fight_progress`): the Champ's second life must count as both total
  and remaining HP until it is used, as the Slime Boss's pending summons do, so the value does not
  fall when phase 2 begins.

## Network and tools

Keep all new monster and power IDs in this batch. Add the six encounters to `replay_trace` as new
kinds at the end. Simplify `is_elite` and `is_boss` if the new lists cover their literal names.

## Done when

- One test per monster covering its full move cycle, plus a test for each mechanic above, each
  citing the Java line it comes from. The rally bug gets its own test that reaches three living
  gremlins.
- `cargo test --workspace` passes with no warnings. All 207,000 existing `replay_trace` lines are
  unchanged.
- A run with `final_act = 2` meets only Act 2 elites and bosses in Act 2, and beating the boss wins.
