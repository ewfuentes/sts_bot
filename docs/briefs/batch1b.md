# Card-play fixes: auto-played, repeated and free X-cost cards

You are implementing a follow-up to batch 1 of `docs/acts_2_4_plan.md` in this worktree. The
plan's Rules section is binding. Claude will review your diff against the mod at
`~/code/StSBoardGameMod/` and the base game.

Unlike batches 0 and 1, this **does** change Act 1 behaviour: it fixes places where the
simulator plays cards differently from the mod. Later acts rely on them (Time Warp counts
cards, Spiker and Sharp Hide punish attacks). Do not commit, push, or touch files outside
this worktree.

## Known differences

Claude has confirmed the first three in the source. Check each yourself before changing it.

1. **Auto-played X-cost cards.** `BGXCostCardAction.preProcessCard`: `isInAutoplay` sets
   `exactEnergyCost = 0` and `dontExpendResources = true`, so Havoc or Distilled Chaos plays
   Whirlwind with X = 0 and no choice (Whirlwind+ still gets its bonus hit). If Confusion
   is active at that moment, the constructor overrides this with the Confusion amount and
   does spend energy. The simulator offers an energy choice.
2. **Liquid Memories on an X-cost card.** `BetterDiscardPileToHandAction` calls
   `setCostForTurn(0)`, so `isCostModifiedForTurn` fixes X at 0. The simulator offers a choice.
3. **On-play powers.** `SharpHidePower.onUseCard` runs in the `UseCardAction` constructor, so it
   fires for auto-played cards and once per copy of a repeated card. `BGAngerPower` uses
   `onAfterCompletelyResolveCard`, which a `purgeOnUse` copy returns before reaching: once per
   card, and for auto-played cards too. In the simulator `PlayerOnPlay` fires once per card
   from hand and never for auto-played cards. These are two different events, so they need
   two triggers; don't special-case either power.
4. **To check: does a repeat power apply to auto-played cards?** `onAboutToUseCard` is called from
   the `CardQueueItem` constructor patch (`BGAboutToUseCard`). If Havoc plays an Attack while
   Double Tap is active, is it doubled? The simulator never repeats auto-played cards.
5. **To check: the second copy's target.** `followUpCardChain` replays the original card after the
   copy. Does the player choose a new target for it? What happens when the first copy
   killed the target? Compare with what `play_card_effects` does.
6. **To check: relic `onUseCard` triggers** (`BGBirdFacedUrn`) under the same rules.

Also look for anything else on these paths (exhaust, discard, Rebound, Corruption making an
auto-played Skill exhaust, Akabeko, the Wrist Blade bonus) that differs. Fix what you can show
from the source. Report anything uncertain instead of changing it.

## Tests

One test per item, with expected values worked out from the Java and the method named. If an
existing test asserts the old behaviour, change it only with the source to back it up and
list it in the report.

## Commands

Same as batch 1: one command per line, in the foreground; `cargo`, read-only `git`, `grep`,
`rg`, `ls`, `cat`, `head`, `tail`, `sed -n`, `wc`, `sort`, `diff` only. You can't run `javap`; for
base-game behaviour you can't see, say what you need and Claude will look it up.

`replay_trace` is expected to change here. Report roughly how many games change and why.

## Round 2: corrections after review

Checked against the mod and the decompiled base game (`javap` on `desktop-1.0.jar`).

### A. Auto-played and repeated cards are queued, not played at once

`NewQueueCardAction` puts the card on `cardQueue`. `GameActionManager.getNextAction` only reads
`cardQueue` once `actions` is empty. So a Havoc, Distilled Chaos or follow-up card starts only
after everything already queued has finished: the rest of Havoc itself (including its trip to the
discard or exhaust pile) and every `addToBot` reaction from copy 1 (Curl Up's block, Spore Cloud's
Vulnerable, Juggernaut, Feel No Pain).

Round 1 pushes these cards to the front of the queue, so copy 2 hits a louse before copy 1's Curl
Up block arrives. Model it in two steps:

1. Choose the target (at the point where the mod queues `TargetSelectScreenAction`). Then run the
   `CardQueueItem` constructor step: consume the repeat power.
2. Put one "play this queued card" effect, carrying the card, the mode and the resolved target,
   behind all pending effects but ahead of the turn barriers (`push_before_turn_barrier`). When it
   runs, it checks playability (B), then builds the card's effects from the state at that moment
   and pushes them to the front.

### B. Auto-played cards that cannot be used

`getNextAction` calls `card.canUse(player, monster)` when the queued card comes up, for auto-played
cards and for both copies of a repeated card. If it returns false and the card is in autoplay, the
card sets `dontTriggerOnUseCard` and goes straight to `UseCardAction`. The card has no effects and
fires no `onUseCard`, `onAfterUseCard` or `onAfterCardPlayed` triggers (Confusion does not reset).
It is still disposed of: exhausted if Havoc played it, discarded if Distilled Chaos did. Exhaust
triggers still fire. A follow-up card still follows.

`canUse` is false when:

- the card costs -2 (Status and Curse cards such as Wound);
- the card's own condition fails (`BGClash.canUse`);
- a power forbids it (`can_play_cards`);
- the card needs a target and has none, or its target is dead or half-dead
  (`AbstractBGCard.canUse`, the `isInAutoplay` branch).

Energy is not checked in autoplay. The last case corrects round 1, which still ran the untargeted
effects and triggers when no monster was alive. Share one playability function with
`combat_actions` instead of writing the conditions twice.

### C. Havoc playing Anger

`UseCardAction.update` tests `purgeOnUse` before `exhaustCard`. Anger sets `purgeOnUse` and puts a
copy on the draw pile, so under Havoc it goes to the draw pile and is not exhausted (no exhaust
triggers). Rebound wins over exhaust. A purged card also returns before
`onAfterCompletelyResolveCard`, so that trigger must not fire for a rebounding card.

### D. Liquid Memories and Confusion on an X-cost card

The mod charges twice. `ConfusionUseCardPatch` spends the Confusion amount because
`costForTurn` (0) is above -1, and `BGWhirlwindAction` spends it again. Energy stops at 0. Match the
mod: round 1 avoided this on purpose.

### E. When Sharp Hide's damage lands

`onUseCard` runs in the `UseCardAction` constructor, before that action is queued. Its `addToBot`
effects therefore land after the card's own effects and **before** `UseCardAction.update`, which
ticks down Weak/Vulnerable, fires `onAfterUseCard` and disposes of the card. Round 1 puts them after
all of that. With Feel No Pain, an exhausting attack then gains its block before Sharp Hide hits; in
the mod the block comes after.

### F. Check this

`AbstractBGCard.setCostForTurn` ignores cards with `costForTurn` below -1. Make sure Liquid Memories
returning a Wound or Curse does not make it playable.

### Tests

One per item, each failing on round 1's code: copy 2 against Curl Up block; Havoc drawing a card
that reshuffles (Havoc is already in the discard pile); Havoc on a Wound (exhausted, no play
triggers, Confusion kept); Distilled Chaos on a Wound (discarded); Clash by Havoc with a Skill in
hand; repeated targeted attack with no living target left; Havoc on Anger; Liquid Memories with
Confusion on Whirlwind; Sharp Hide with Feel No Pain on an exhausting attack; Liquid Memories on a
Wound. Update round 1 tests that assert the old behaviour, and say which.
