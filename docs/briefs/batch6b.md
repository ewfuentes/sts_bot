# Batch 6b: Act 1 fixes

Bugs that were already on `main`, found while writing batch 6. This batch changes existing games, on
purpose. Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`. The Java wins over
this brief.

| # | Bug | Java |
|---|---|---|
| 1 | Lagavulin's Siphon Soul puts 2 Weak on Lagavulin instead of the player | `monsters/bgexordium/BGLagavulin.java:120,176,203` |
| 2 | Weak and Vulnerable have no cap. The cap is 3, for the player and monsters | `powers/BGWeakPower.java`, `BGVulnerablePower.java`, `stackPower` |
| 3 | Clash is unplayable with a reward card in hand: those cards are stored with type "UNKNOWN" | `cards/BGRed/BGClash.java` |
| 4 | Combust can't be clicked. It is a clickable power with `autoActivate`, like Mayhem | `powers/BGCombustPower.java` |
| 5 | Havoc plays the last card in hand when its draw draws nothing | `actions/BGPlayDrawnCardAction.java` |
| 6 | Distilled Chaos doesn't use up trigger-die powers, and takes its cards out of the hand | `patches/BGAboutToUseCard.java` |
| 7 | Uppercut and Shockwave apply Weak and Vulnerable in the wrong order; Uppercut+ stacks Weak oddly | `cards/BGRed/BGUppercut.java`, `BGShockwave.java` |
| 8 | Exhaust triggers at the end of the turn run in the wrong order | find the Java |

Details:

- **1:** check every other monster move and player effect for the same mistake (a `TargetEnemy` in a
  monster's move).
- **2:** Vulnerable's cap is 4 while `VulnerableProcced` is up: the target is about to lose one. Work out
  when that power exists and whether the simulator's timing needs it. The first application is not capped
  by `stackPower`; check whether any single application exceeds 3. Cap as data in `power_db.rs`
  (`AddCapped` exists).
- **3:** fix the cause, not only Clash: cards made from an ID should carry their real type and cost. Find
  everything that reads `Card.card_type` or `cost` directly. Check whether the Python side or the
  network reads either.
- **4:** use batch 6's click ability. When clicked, the damage happens then; otherwise at the end of the
  turn, at the point `EndTurnPatch` fires, which may not be where it fires now. Look for other Ironclad
  powers with `clickable`.
- **7:** Uppercut passes a power with amount 1 and a stack amount of `magicNumber`, so Uppercut+ gives
  1 Weak to a target without any and adds 2 to one that has some. Shockwave goes monster by monster.
- Batch 6 removed a 10-card hand limit: `BGBurningBlood.java:41` sets `BaseMod.MAX_HAND_SIZE` to 999. Add
  a test that Mayhem and normal draws work with more than 10 cards in hand.

## Replays

Every group may change. For each changed game, find the first differing step and say which fix explains it.
Report the counts per fix and group; anything unexplained is a bug to find. Give one test per fix, which
fails on the old code.
