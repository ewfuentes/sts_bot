# Batch 5b: effects waiting for a decision

A card, potion or event that asks a question leaves the rest of its effects waiting for the answer.
The simulator kept them in the same queue as everything else, so any action taken without answering
ran them too early. Discarding a potion was the common case. This batch changes existing games, on
purpose.

## How the mod does it

- `AbstractDungeon.update` updates the top panel before the open screen, so the potion popup works
  on every select screen. `TopPanel.update` skips it only on the `UNLOCK` and `NO_INTERACT` screens,
  which no decision uses.
- Discarding (`PotionPopUp.updateInput`) needs only `canDiscard()`, which is false only in the
  vanilla `WeMeetAgain` event. It empties the slot (`TopPanel.destroyPotion`) and touches nothing
  else: the action manager stays on the action that opened the screen.
- The mod never opens the popup in the `BGNloth` and `BGTheJoust` event rooms
  (`potions/AbstractBGPotion.java:21-33`).

## Engine change

`GameState.waiting_effects` is a stack of paused queues, each with the height of the screen it waits
for.

- When an effect asks a question, the rest of the queue moves there. `effect_queue` is therefore
  empty between actions, and an action's own effects (including those added at the back) can't run
  or land behind anything that waits.
- `pop_screen` puts the effects waiting for that screen back in the queue. No action needs its own
  handling, and a question asked on top of another open screen resumes only its own effects.
- Distilled Chaos is the one question that is answered before its screen closes: the mod asks for
  the whole order at once, so the first pick resumes the effects.
- The end of a fight and the player's death drop waiting effects along with the queue.
- `to_json_with_stack` and `from_json` carry `waiting_effects`.

## Actions that resumed too early

- `DiscardPotion` on every select screen.
- `UsePotion` while a potion bought from The Courier is pending.
- `TakeReward` while other rewards are left, and the question a reward asks (Tiny House's upgrade).
- Choosing one card to discard while scrying.

`UseRelic`, buying and `LockInDie` are only offered on screens nothing waits for.

## Known differences left alone

- The simulator lets the player discard potions in N'loth's and The Joust's rooms.
- After a Gambler's Brew is discarded while the Gremlin Wheel Game asks about the roll, the
  simulator still offers the brew's option and honours it. In the mod the button then only keeps the
  roll (`BGGremlinWheelGame.java:293-309`).
- The mod also allows untargeted potions and in-combat relics to be used while a select screen is
  open, and Blood Potion and Entropic Brew outside combat. The simulator doesn't offer these.
