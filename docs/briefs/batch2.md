# Batch 2: more than one act

Read `docs/acts_2_4_plan.md` first (Rules, section D). This batch lets a run continue from
Act 1 into Act 2 and then Act 3. It adds **no** new monsters or events: later acts borrow
Act 1's until their own batches replace them.

Mod paths are relative to `~/code/StSBoardGameMod/src/main/java/BoardGame/`.

## 1. `GameState.final_act`

- `u8`, serde default 1. Beating that act's boss wins the run. With `final_act = 1` every game
  must play exactly as it does now.
- Add a constructor that takes it (`new_ironclad_game(seed)` keeps its meaning and calls it
  with 1), and an optional argument defaulting to 1 where `py.rs` creates games.
- Include it in `post_combat_key`. Report it in the Python summary next to `act`.

## 2. `Effect::AdvanceAct`

Queued when the player leaves the boss relic screen of an act before `final_act`. In order:

1. `act += 1`.
2. Heal (`patches/Ascension259Patch.java`, `MaxHPPatch`): to full below Ascension 6, otherwise 4.
   Use the existing heal effect so relics that change healing behave as they do elsewhere. Check
   in the mod and base game whether they apply here (`player.heal(amount, false)`).
3. Shuffle the card reward deck (`rewardDeck.shuffle(cardRng)` in the `BGTheCity` and
   `BGTheBeyond` constructors). Check whether the rare, potion, relic and other decks carry over
   as they are.
4. Generate the next map and replace the `Map` screen with one at its start node.

Deck, relics and their counters, potions, gold and max HP carry over. Check the base game's
`dungeonTransitionSetup` for anything else that resets.

**When is an act over?** Today an empty `available_nodes` means victory in `pop_screen`, and in
`post_combat_state`, and reaching it there returns `GameOver`. Put that decision in one function:
final act → victory; earlier act → `AdvanceAct`. `pop_screen` must not change state directly
beyond queueing. `post_combat_state` describes the state with rewards ignored, so for an earlier
act it should return the state at the start of the next act, healed. Explain how you handle its
"equal keys encode the same for every `h`" promise, since the heal makes HP the same for all `h`.

## 3. Floor count

`floor == 0` currently means "not on the map yet" in `effective_map_choices` and in
`Action::TravelTo`. That is false at the start of Act 2, so Wing Boots would offer jumps there.
Replace both checks with one that asks whether the player has entered the current map. Wing Boots
must not change the first step of any act (`relics/BGWingBoots.java`).

Check whether the boss chest room adds a floor in the base game (`ProceedButton`,
`nextRoomTransition`). If it does, add it only when the run continues, so `final_act = 1` is
unchanged.

## 4. Maps

Turn `dungeon.rs` into one generator driven by per-act data: layouts, edges, row count, encounter
and event pools. The code must not branch on the act number anywhere else.

- Act 1: unchanged, including the order of random draws.
- Act 2: `dungeons/BGTheCity.java`, 10 rows, one layout.
- Act 3: `dungeons/BGTheBeyond.java`, 9 rows, one layout.
- Copy the edges from the Java exactly. Edges into the boss are added in a separate loop there.
- Token pools are the same in all three acts and are rebuilt for each act.
- Acts 2 and 3 have no weak encounters, so their first fight is a normal one.
- A one-layout act makes no layout roll.

Act 4 is batch 10. `final_act` above 3 is an error at construction.

Until batches 3 to 9, Acts 2 and 3 take Act 1's strong, elite and boss encounters and events.
Make this one visible stand-in table, marked as such, not a silent fallback.

## 5. Hidden information

The next act's map, encounters and events are unknown to the player, and search must not see
them. Nothing about the next map may be stored in the state before `AdvanceAct` runs. Generate it
from a random stream that `determinize` reseeds. Test it: two copies of one state determinized
with different seeds get different Act 2 maps; with the same seed, the same map.

## 6. Act-dependent rules already in the code

`state.rs` already checks `act >= 2` (upgraded cards from elites, the Egg relics) and `act < 4`
(Ssserpent Head). Check each against the mod now that those acts can be reached, and add a test
for each. Search the mod for other uses of `actNum` and report any that affect Acts 2 or 3.

Act 3's boss gives no boss relic, gold or cards. Check what it does give, including with White
Beast Statue, and implement it. `final_act = 1` must keep Act 1's current ending.

## 7. Tools

- `replay_trace`: add `--final-act N` (default 1) that applies to the `full` games. The default
  output must be byte-identical to before.
- `tui`: show the act and allow choosing `final_act` from the command line.

## Done when

- `cargo test --workspace` passes with no warnings.
- `replay_trace 3000` matches the previous batch exactly.
- `replay_trace 3000 --final-act 3` finishes with no panic. Random play rarely gets past Act 1,
  so also add a test that drives many seeds through all three acts (for example by giving the
  player very high HP) and asserts: the act number goes 1, 2, 3; HP is full at each start; every
  map node can reach its boss; the run ends in victory after Act 3's boss.
- In the report, list what you checked in the mod or base game with file and line, and anything
  you are unsure about.
