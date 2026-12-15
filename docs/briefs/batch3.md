# Batch 3: Act 2 hallway fights

Adds the Act 2 normal encounters and replaces Act 1's hallway stand-ins for Act 2. Elites, bosses
and events stay stand-ins. Ascension 0 only.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`. Monsters are in
`monsters/bgcity/`, encounters in `BoardGame.java` (`addMonster`), rewards in
`monsters/MonsterGroupRewardsList.java` (already in `rewards_for`; check them), and the pool in
`BGTheCity.generateStrongEnemies`.

The tables below are my reading of the Java. **Check every number against it**; where they differ,
the Java wins and you report it.

## Encounters

Order in the list is turn order.

| Encounter | Monsters |
|---|---|
| `BoardGame:Centurion A` | Centurion "B3", Healer |
| `BoardGame:Centurion B` | Centurion "3B", Healer |
| `BoardGame:Looter (Hard)` | Looter 10 HP, Mugger |
| `BoardGame:Another Looter (Hard)` | Same as above |
| `BoardGame:Chosen and Cultist` | Chosen 14 HP, Cultist |
| `BoardGame:Chosen and Byrd` | Chosen 16 HP, Byrd (deck order) |
| `BoardGame:Shelled Parasite` | Shelled Parasite |
| `BoardGame:3 Cultists` | Cultist × 3 |
| `BoardGame:3 Byrds` | Byrd "1S3" with 5 HP, then two Byrds (deck order, 4 HP) |
| `BoardGame:SphericGuardian` | Spheric Guardian |
| `BoardGame:SnakePlant` | Snake Plant |
| `BoardGame:Snecko` | Snecko |

## Monsters

| Monster | HP | Moves | Order |
|---|---|---|---|
| `BGCenturion` | 15 | Slash: 3 damage. Protect: Healer gains 3 block. Fury: 3 damage. | Die 1–3 / 4–6, per encounter |
| `BGHealer` | 12 | 2 damage + 1 Weak. Heal 3 to every living monster. 1 Strength to every living monster. | Deck: "H2S", "2SH" |
| `BGByrd` | 4 | Peck: 1 damage twice. Swoop: 3 damage. Caw: 1 Strength. | Deck: "S13", "S31", "31S" |
| `BGChosen` | 14 or 16 | A: 1 damage + 1 Dazed. B: 3 damage + 2 Dazed. C: 5 damage + 1 Strength. | A, then B, C, B, C… |
| `Mugger` | 10 | 2 damage + 1 block. 2 damage. 4 damage + 2 block. Steal 2 gold and escape. | In sequence |
| `BGLooter` (hard) | 10 | As in Act 1 | As in Act 1 |
| `BGShelled Parasite` | 18 | A: 4 damage + 2 block. B: 3 damage + 1 Vulnerable + 2 block. C: 2 damage + 2 block. | A, then B, C, B, C… |
| `BGSphericGuardian` | 5 | 2 damage + 5 block. 5 damage. | Alternate. Starts with Barricade and 10 block |
| `BGSnakePlant` | 17 | 3 damage, then 2 damage. 2 Weak. | Die 1–4 / 5–6 |
| `BGSnecko` | 23 | 3 damage. 5 damage. 2 damage. | Die 1–2 / 3–4 / 5–6 |

## Mechanics

- **Flight** (`powers/BGFlightPower.java`): attack damage above 1 becomes 1, after Vulnerable,
  Weak and Strength and before block. It never wears off. Thorns and HP loss are unaffected. This
  belongs in the damage pipeline; declare it as a `PowerModifier`.
- **Centurion's fury** (`BGHealer.die` → `BGCenturion.furyBuff`): when the Healer dies, a living
  Centurion gains 1 Strength and uses Fury for the rest of the fight, whatever the die shows, and
  including this turn if it has not acted. Build this as data that any monster can use ("when an
  ally with this ID dies, run these effects"), plus an effect that replaces a monster's move
  pattern. No monster names in `state.rs`.
- **Confusion** (`powers/BGConfusionPower.java`): the player starts at −1. When the die selects
  Snecko's move, Confusion becomes 2, 1 or 3 (die 1–2, 3–4, 5–6). Use `die_select_effects`,
  `CostOverrideFromAmount`, the `Replace` stacking rule and `PlayerOnPlayAny` from batches 0 and
  1. It must be set again whenever a relic or potion changes the die, as `dieMove` runs again.
  Check when each of those calls `dieMove`, and what happens if a card was already played.
  Confusion's value changes what cards cost, so it must reach the network: add it, and every other
  new power, to the power list, and check that −1 and 0 can be told apart.
- **Barricade on a monster**: its block stays between turns. Batch 1 added the routing; test it.
- **Dazed**: check where `MakeTempCardInDrawPileAction(card, n, false, true)` puts the card and use
  the same effect as the Sentry if it matches.
- **Act 2's other rules**: `BGVulnerablePower` and the parasite have Ascension 7 special cases.
  Leave them out and list them in a comment.

## Network and tools

New monster IDs change the observation and break existing checkpoints, as batch 1 did. Keep all
list changes in this batch together. Add every new encounter to `replay_trace` as new kinds at the
end, so existing lines do not move.

## Done when

- One test per monster covering its full move order, damage and side effects, plus a test per
  mechanic above, each citing the Java line it comes from.
- `cargo test --workspace` passes with no warnings. Existing `replay_trace` lines are unchanged.
- A run with `final_act = 2` meets only Act 2 hallway fights in Act 2's normal rooms.
