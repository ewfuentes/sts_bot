# Batch 3b: summon slots and turn order

Act 2's Gremlin Leader, Automaton and Collector, and Act 3's Reptomancer, summon monsters that
stand in front of them and act before them. The simulator always puts a summoned monster last.
This batch fixes that with no new monsters. It changes two Act 1 fights slightly, on purpose.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`.

## How the mod does it

The base game's `SpawnMonsterAction(m, false)`, decompiled:

```java
int position = 0;
for (AbstractMonster mo : monsters) if (m.drawX > mo.drawX) position++;
monsters.add(position, m);
```

- The list includes dead monsters, which are never removed.
- The comparison is strict, so a monster summoned where a dead one stood goes just before it.
- Monsters act in list order. The turn's monster queue is built before any monster acts, so a
  monster summoned during the monsters' turn does not act until the next turn.
- `drawX` is a constant plus the monster's `x` constructor argument, so comparing `x` is enough.

## Engine changes

1. **Position.** Give each monster instance an optional `x`. Add it to `EncounterMonster` and to the
   summon effects. Starting monsters keep the encounter's list order whatever their `x`.
2. **Turn order.** Keep `monsters` append-only, so every queued effect and target that holds a
   monster index stays valid. Add `turn_order` (monster indices, dead ones included) to
   `Screen::Combat` and update it when a monster is summoned, using the rule above. An empty
   `turn_order` means storage order. Omit it from JSON when it is the same as storage order.
   Add one helper that returns monster indices in turn order, and use it everywhere the mod walks
   the monster list and order can matter: block decay, start-of-turn powers, monster turns,
   end-of-turn and end-of-round powers, die selection, and effects on all monsters.
3. **Summon slots.** Replace `SpawnMonster`'s `max_alive` with two effects:
   - `SpawnMonster { id, hp, x }` always summons.
   - `SummonIntoFreeSlots { id, hp, slots, max }` goes through the `x` values in `slots` in order
     and summons at each one with no living monster standing there, up to `max` per use.
4. **More than eight monsters.** `TickDownAttackPowers.vuln_mask` is a `u8`, and dead monsters count.
   Widen it or replace it with something without that limit, and look for other such limits.
5. **Network.** `py.rs` encodes only the first four monsters in storage, dead ones included. Encode
   living and half-dead monsters in turn order instead, up to a named constant of 8, with the
   position being the rank in that order. The target pointer of actions must agree with it, and a
   target past the limit must not panic. Check `training/` and `glue/` for the old limit of 4. The
   TUI should list monsters in turn order while still targeting the right index.

## Act 1 monsters that summon

| Monster | x | Summons |
|---|---|---|
| Large Slime encounter, `BGAcidSlime_L` | −480 | `BGAcidSlime_M` into slots −240, −80, 90, 280, one per use |
| Slime Boss | 0 | `BGAcidSlime_L` at −385, `BGAcidSlime_M` at −132, `BGSpikeSlime_M` at 120 |
| `BGAcidSlime_L` from the Slime Boss | −385 | Nothing: its move orders never include the summon |
| Gremlin teams' first gremlin | −220 | Two gremlins at −10 and 200 |

Correction after implementation: the first version of this brief said the Slime Boss's large slime
also summons. It does not (`BGExordium.getSummonLargeSlime` has no `X`), so the limit of four
slimes is unchanged in every real fight.

## States from the live game

CommunicationMod lists monsters in the game's own order but does not give `x`. Leave `x` empty for
those, say in a comment what a summon then does, and make sure nothing panics.

## Done when

- Tests: a slime summoned into an earlier slot acts before later slots; the summoned monster does
  not act in the turn it appears; a monster standing outside the slots does not fill one;
  turn order survives a JSON round trip; network positions and action targets agree after a
  summon in front, including with dead monsters earlier in the list.
- `cargo test --workspace` passes with no warnings.
- `replay_trace 3000`: only `Large Slime`, `SlimeBoss` and `full` lines may change. Say how
  you would explain any other change.
