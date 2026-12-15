# Batch 1: triggers and monster data

You are implementing batch 1 of `docs/acts_2_4_plan.md` in this worktree. Read that plan and
`CLAUDE.md` first; the plan's Rules section is binding. Batch 0 is already committed here.
Claude will review your diff against the mod source at `~/code/StSBoardGameMod/` and re-run
everything.

This batch adds engine hooks for Act 2-4 monsters. **No existing game may change.** The
hooks have no real users yet except the Slime Boss: don't add Act 2-4 monsters or powers to
the tables. Test the hooks with `#[cfg(test)]` entries, as batch 0 did.

Do not commit, push, or touch files outside this worktree.

## Part 0: keep the traces comparable

`replay_trace` hashes `Debug` output, so renaming a state or adding a `Monster` field would
change every hash. Before touching the engine, make `fold_state` normalise the text it hashes:

- `DeadPendingSummon` and `HalfDead` hash the same;
- new `Monster` fields added by this batch are left out while at their default value;
- `move_index` of a half-dead monster is left out (Part 2 changes it).

The file must still compile against the engine as it is now, because Claude will record the
baseline that way. Don't change how games are generated.

## Part 1: triggers

Add to `power_db::Trigger`, firing at the point the mod's hook runs:

| Trigger | Mod hook to check | Notes |
|---|---|---|
| `PlayerOnPlayAny` | `AbstractPower.onAfterCardPlayed`, called from `CardGroup.triggerOnOtherCardPlayed` inside `AbstractPlayer.useCard` | Runs **before** the card's own queued effects. Player powers only. |
| `PlayerAfterPlay` | `onAfterUseCard` in `UseCardAction.update` | Runs **after** the card's effects. Player and monster powers. |
| `MonsterOnHit` | `onAttacked` for NORMAL damage (`BGSpikerPower`) | Fires even if fully blocked. |
| `MonsterOnAttackedSurvived` | `BGReactivePower.onAttacked` | Unblocked attack damage, monster still above 0 HP. |
| `MonsterDealtDamage` | `BGPainfulStabsPower.onInflictDamage` | Unblocked, not thorns. |
| `MonsterStartOfTurn` | `BGBeatOfDeathPower.atStartOfTurn` | Before the monster's move. |
| `EndOfRound` | `atEndOfRound` (`BGZeroDamagePower`) | After all monsters act, before the player's next turn. Player and monster powers. |

- The card-play triggers must fire for every way of playing a card: from hand, X-cost cards,
  Havoc and Distilled Chaos. One shared function, not a copy at each site.
- Read `BGDoubleAttackPower` and `BGBurstPower` for what a repeated card does with
  `onAfterUseCard`, and fire `PlayerAfterPlay` the right number of times. If existing
  `PlayerOnPlay` behaviour differs from the mod, report it; don't change it.
- **Event value**: a trigger can pass a number (damage dealt) that an effect picks up, next to
  how `NEGATED_AMOUNT` and amount 0 work today. Users to design for: Shifting (player gains
  Block equal to damage taken), which fires on *any* HP loss, so `MonsterOnDamaged` carries
  the value too.
- Confusion's amount must be read when an X-cost card is **played**, because
  `PlayerOnPlayAny` resets it before the card's effects resolve (the comment in the
  `BGXCostCardAction` constructor says the same). Batch 0 reads it when `Effect::XCost`
  resolves. Move that: the fixed cost is captured at play time and carried by the effect.

## Part 2: lethal responses

`MonsterInfo` gets an optional response to reaching 0 HP, replacing `has_summon_on_death`.
It has to express these, which arrive later, so read them first: `BGSlimeBoss`, `BGChamp`,
`BGTimeEater`, `BGAwakenedOne`, `BGDarkling` (`damage`, `die`, `changeState`, `regrowthCheck`).

- **Condition**: always, or only while another monster of the same ID is neither dead nor
  half-dead (Darkling). When the condition fails, the monster dies for real, and so do the
  half-dead monsters it was keeping in play.
- **Once or repeatable**: Champ, Time Eater and Awakened One respond once, then die normally.
  Darklings respond every time.
- **Half-dead or still up**: Slime Boss, Awakened One and Darkling go half-dead (not
  targetable; combat doesn't end). Champ and Time Eater stay targetable at 0 HP until their
  queued heal resolves; further hits before that do nothing and must not kill them
  (`cannotLose` until `CanLoseAction`).
- **Clears powers** or not.
- **Effects** to queue at that moment.

Also:

- Rename `DeadPendingSummon` to `HalfDead` (keep the old serialized name readable; check
  `glue/`, `tui/` and `training/`). A half-dead monster takes its turn with whatever
  move it has been set to, as in the mod.
- The Slime Boss's split becomes a move in its table, chosen by its lethal response, instead of
  an on-death trigger on `BGSplit`. Keep the `BGSplit` power itself.
  `fight_progress` must still count the pending summons.
- New effects: `SetMonsterMove(n)`, `MonsterHeal(n)` (capped at max HP),
  `ReviveMonster` (half-dead to alive, at a given HP), and one that ends a "still up"
  response.
- `StrengthIfTargetDead` (Feed): the mod counts a half-dead Darkling or Awakened One as a kill
  but not the Slime Boss (`BGFeedAction`). Make that part of the lethal response data.

## Part 3: monster turns

- `queue_monster_turns` routes every move effect the same way, with the acting monster as the
  target, and no panic for unlisted effects. `Damage` still becomes `DamageToPlayer`.
- `MonsterInfo` can list effects to queue when the **die** selects a given move
  (`BGSnecko.dieMove`, `addToTop`). They fire each time the die value is set or
  changed, not when the next move is predicted at the end of the monster's turn.
- `DecayMonsterBlock` respects `PowerModifier::PreventBlockDecay`.

To keep table diffs small, use a `DEFAULT` with struct update syntax, as `PowerInfo` does.

## Part 4: the network's power list

`all_power_ids()` leaves out `Strength` and `BGVulnerable`, so the network never sees them.
Include both and drop the filter batch 0 added. Update the batch 0 test that pins the
list. Existing checkpoints won't load after this; that is agreed.

## Tests

- One unit test per trigger, checking both that it fires and **when**, relative to the card's
  or monster's other effects. Include a card played by Havoc, and a fully blocked hit.
- Each lethal response shape above, including: multi-hit past 0 HP on a "still up" monster; a
  second kill after a once-only response; two and then zero same-ID monsters left.
- Expected values come from the Java, and each test names the method.
- All existing tests pass. Only the renamed state and the pinned power list may change in them.
- `cargo test --workspace` and `cargo build --workspace` without warnings.

## Commands

Run one command per line, in the foreground. Allowed: `cargo`, `git status/diff/log/show`,
`grep`, `rg`, `ls`, `cat`, `head`, `tail`, `sed -n`, `wc`, `sort`, `diff`. Anything else ends
your run. Use `cargo run --release -p sts_simulator --bin replay_trace -- 20 | tail -5` to
compare before and after.

## Report

Files changed; for each trigger, the mod method and call site you matched; how each of the
five monsters above would be written with your lethal response data (as a sketch, not code in
the tables); anything you couldn't represent or disagree with.
