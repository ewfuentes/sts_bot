# Batch 9b: older differences from the mod

Branch `acts-9b-older-fixes`. Fixes found while writing batches 7 to 9 that change existing
games, so they get their own PR. **First confirm each one against the Java; if one is not real,
leave it and say so.** Match the mod exactly, including its bugs.

1. **Whirlwind with X = 0 and Strength:** the zero-damage hit goes through `applyPowers`, so
   Strength makes it deal damage (`BGWhirlwindAction`). Work out which modifiers apply (Weak,
   Vulnerable, damage relics, Curiosity's Strength, Slow) for the type `WEAKVULN_ZEROHITS`, and
   whether `WEAKVULN_ZEROHITS` damage triggers Reactive, Curl Up, Angry and Shifting.
2. **Explosive Potion:** its NORMAL damage should use up Vulnerable after the next card
   (`BGVulnerablePower.onAttacked` and `BGVulnerableProccedPower`).
3. **Juggernaut:** its damage goes to the front of the queue once the target is chosen. Check where
   the target choice itself goes.
4. **Burn, Dazed and Slimed** vanish when exhausted (`CardDisappearsOnExhaust`) instead of going to
   the exhaust pile. Use the `disappears_on_exhaust` flag. On-exhaust triggers still fire.
5. **Wheel of Change:** the relic is a reward that can be skipped; the curse result draws two
   curses, gives the second and removes the first from the deck. Trace `BGGremlinWheelGame` for
   all six results and compare each with the simulator.
6. **Shivs from relics and potions** (added in review): `CheckAfterUseCardAction` fires
   `onAfterUseCard`, so they use up Explosive Potion's Vulnerable and set off Spiker. Time Warp
   ignores them (`card instanceof BGShivSurrogate`).

## Rules
Same as before: effect queue for state changes, no checks for a specific power, monster, relic or
event in `state.rs` outside the damage functions, data flags and triggers instead.

## Tests and replays
- Tests for each fix, in a new file `simulator/tests/older_fixes.rs`. Show that they fail on the old
  code.
- Replays will change. Attribute every changed group: apply the fixes one at a time (in a temporary
  copy is fine) and report how many games each fix changes per group. A changed game that none of
  the five explains is a bug.
