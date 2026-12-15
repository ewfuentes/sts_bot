# Batch 0: replay trace tool, power stacking rules, card-play modifiers

You are implementing batch 0 of `docs/acts_2_4_plan.md` in this worktree. Read that plan and `CLAUDE.md` first; the plan's Rules
section is binding. Only batch 0 is in scope. Claude will review your diff against
the mod source at `~/code/StSBoardGameMod/` and re-run everything.

This batch must not change the behaviour of any existing game. It prepares the engine
for Confusion (Snecko) and Time Warp (Time Eater), which arrive in later batches.

Do not commit, push, or touch files outside this worktree.

## Part 1: replay trace tool

New binary `simulator/src/bin/replay_trace.rs`. Write this first, before changing the
engine, and keep it independent of the engine changes: the same file must compile
and run against unmodified `main`, because that is how it will be checked.

- Plays seeded random games and folds the state after **every** action into a hash,
  including the screen stack and `available_actions()`. Use a fixed hash algorithm
  written in the file (e.g. FNV-1a), not `DefaultHasher`.
- One output line per game: kind, seed, step count, final hash. Output must be
  identical between runs and not depend on thread order.
- Three kinds of game:
  1. full runs from `GameState::new_ironclad_game(seed)`;
  2. each Act 1 encounter directly;
  3. each Act 1 encounter with a random deck drawn from all implemented cards
     (some upgraded), random relics and random potions, and enough HP that fights
     last. Random play rarely reaches the powers this batch touches, so this kind
     matters most.
- Command-line argument for games per kind. Step limit per game.
- At the end, print to stderr which power IDs were seen on the player and on
  monsters, so coverage is visible.

## Part 2: stacking as data

In `power_db.rs`, give `PowerInfo`:

- a stacking rule: add, add with a cap, replace the amount, or keep the existing power
  unchanged;
- whether the power stays when its amount is 0 or below.

`apply_power` in `state.rs` reads these instead of special-casing. Today's behaviour is
the default (add; removed at <= 0).

- Strength's cap of 8 becomes its table rule. Strength, BGWeakened, BGVulnerable and
  any other power that is applied but missing from `POWERS` needs an entry only if it
  needs a non-default rule.
- Keep `i16::MIN` as "remove this power" working for every rule, including powers
  that stay at <= 0.
- BGIntangible's "keep existing" becomes its rule. Its starting amount (0 if damage was
  already taken this turn, else 1) depends on combat state, so that part may stay where
  it is. If you find a clean way to express it as data, propose it in your report
  rather than building it.
- `all_power_ids()` must return exactly the same list, in the same order, as before:
  it sets the network's embedding table. If a new `POWERS` entry would change it,
  stop and say so in the report.

## Part 3: card-play modifiers

Two generic hooks, declared in the power table and read through `power_db` functions:

1. **Cost override from amount.** While the power's amount is above -1, the amount is the cost
   of a card. Read `BGConfusionPower.java` in full, including the `hasEnoughEnergy` and
   `useCard` patches, for: X-cost cards, cards with a cost override, Corruption
   (`SkillsCostZero`), and free or auto-played cards.
2. **Play limit from amount.** While the amount is 0 or below, no card can be
   played. See `BGTimeWarpPower.canPlayCard`.

Affordability and the cost paid are **different** rules in the mod, because
`BGConfusionPower.canPlay` overrides nothing. `hasEnoughEnergyPatch` only adds a way to
afford a card (amount > 0 and energy >= amount); otherwise the card's normal cost decides.
The cost paid is always the amount, and `EnergyPanel.useEnergy` stops at 0. So a 1-cost card
is playable with 2 energy under Confusion 3, and leaves 0 energy.

**Do not** add Confusion or Time Warp to `POWERS`, and do not add the trigger that
changes their amounts after a card is played; that is batch 1. To test the hooks, use
`#[cfg(test)]` table entries with obviously fake IDs and unit tests inside the crate.

## Tests

- Stacking: each rule, the cap, staying at 0 and at -1, removal with `i16::MIN`.
- Cost override: cheaper and dearer than printed cost, unaffordable, X-cost, with
  Corruption. Derive expected values from the Java and name the method.
- Play limit: no PlayCard actions at 0, EndTurn still offered.
- `cargo test -p sts_simulator` and `cargo build --workspace` pass.

Don't change existing test expectations.

## Report

Finish with: files changed; how each Confusion case is handled, citing the Java; power
coverage from the trace tool and which powers were never seen; anything you could not
represent or were unsure about; any deviation from this brief.
