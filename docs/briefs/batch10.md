# Batch 10: Act 4, the keys and the Corrupt Heart

Branch `acts-10-ending`. This is the last content batch. Runs with `final_act` 1 to 3 must stay
exactly as they are: every replay line of the baseline must be identical.

## Scope
Normal difficulty (Ascension 0), like the rest of the project. **Shield and Spear is out of
scope:** below Ascension 11 its room is an `EventRoom` with `FakeMonsterRoomEvent` ("Empty Room"),
which only lets the player walk on (`dungeons/BGTheEnding.java`, `generateSpecialMap`). Leave the
existing reward entry for it alone.

## 1. Turning it on
- `final_act = 4` means `Settings.isFinalActAvailable`. Allow 4 in
  `new_ironclad_game_with_final_act` and in `py.rs`. All key rules below apply only then.
- With `final_act = 4`, the end of Act 3 leads to Act 4 only with all three keys. Otherwise the
  run ends there as a win, as in the game (`ProceedButton.goToVictoryRoomOrTheDoor`, then the
  `VictoryRoom` / `SpireHeart` event in the base jar: check its key test).
- Check whether the act change to Act 4 heals, costs a floor, or shuffles the card deck like the
  earlier ones do. There is no boss chest after Act 3.

## 2. Keys
Read the base jar with `javap` as well as the mod. Key state belongs on `GameState`, gained
through effects.
- **Ruby:** a Recall option at rest sites while it is missing. Check which relics or rules affect
  it, and that it uses up the rest site.
- **Emerald:** while it is missing, each act's dark map tokens are `E E E É M M ? ?` instead of
  `E E E M M M ? ?` (`shuffleMapTokens` in Acts 1 to 3). `É` is an elite with the key. Its fight
  starts with 2 Burns added to the draw pile (`BurningEliteBuffPatch`; check when this happens
  relative to other start-of-combat effects) and its rewards include the key. The check is made
  when the act's map is built.
- **Sapphire:** linked to a relic reward: taking one removes the other (`RewardItem.relicLink`).
  It is offered on elite relics (`EliteSapphireKeyPatch`) and in chests
  (`AbstractChest.open`). Check how the two-relic elite reward (Black Star) links, what happens
  for relics added by events or by a boss chest, and what skipping does.
- Use a general "linked reward" mechanism, not a special case for this key.

## 3. Act 4's map
Fixed: rest, shop, empty room, boss. Check what the shop and rest rules depend on the act for
(`BGMerchant`, `BGSsserpentHead`). The empty room can be an event with a single option.

## 4. The Corrupt Heart
`monsters/bgending/BGCorruptHeart.java`; powers `BGInvinciblePower`, `BGBeatOfDeathPower`.
- **Invincible** caps the damage left after Block and counts down by it
  (`decrementBlock`). Check which damage goes through `decrementBlock` (HP loss too?), and whether
  it can reset. It is removed by the Buff move. It belongs in the damage functions as a
  `PowerModifier`.
- **Weak on an Invincible monster** removes itself (`BGWeakPower.onInitialApplication`). Vulnerable
  has no such rule; confirm. Make it a data flag, not a name check.
- **Beat of Death:** THORNS damage at the start of the monster's turn, capped at 3 stacks.
- **Move order:** debuff once, then 5 damage, 2 damage three times, buff, repeating. Reuse an
  existing pattern if one fits.
- The Heart gives no rewards and killing it wins the run. Check how `rewardAllowed = false` and
  White Beast Statue interact.
- `boss_hp_scale` applies to it.

## 5. Other places
- The shared ID lists, `glue/` (key state, the new rest option, the map marker and linked rewards
  as CommunicationMod reports them, if it does), the TUI if a new match arm is needed.
- The state JSON must carry the keys and the marker, with defaults so old JSON still loads.
- Search strategies need hidden information handled: check `determinize` with the new state.
- Don't add new network input features. List what the network can't see.

## 6. Tests and replays
- New file `simulator/tests/act4.rs`: each key's rules, the gate after Act 3, the fixed map, every
  Heart move and power, and a run that goes from Act 1 to a win over the Heart.
- Replays: baseline lines identical. Append a group with `final_act` 4 at a high HP, choosing HP
  so that many runs reach and beat the Heart, plus the Heart as a single encounter. If random
  play rarely collects all three keys, add a group that starts with them, and say so.
- Break each new rule in a temporary copy and confirm that a test fails.

## Rules
Effect queue for state changes, no checks for a specific power, monster, relic or event in
`state.rs` outside the damage functions, data flags and triggers instead. The Java wins over this
brief: if they disagree, follow the Java and report it.
