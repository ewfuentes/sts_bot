"""Ring buffer for training data, storing GameState objects and raw outcome targets.

Targets are stored as raw outcomes (outcome class, HP at end of floor), not as a
utility, so the utility can change during training without relabeling the buffer.
"""

import random
from typing import NamedTuple


# Combat label for states outside a fight, or in one cut off by a timeout.
COMBAT_UNLABELED = -1

# Search value for terminal states, which have no search.
SEARCH_VALUE_UNLABELED = -1.0


class Target(NamedTuple):
    outcome_class: int  # see model.outcome_class
    hp_at_floor_end: int  # HP when the state's floor ended (0 if the run died on it)
    fight_progress: float  # d: fraction of enemy HP removed in the fight the run died in (0 on a win)
    legacy_value: float  # final floor + hp/max_hp, for the "gaussian" value head
    combat_won: float  # 1/0: the fight in progress was won/lost; COMBAT_UNLABELED outside a fight
    combat_end_hp: int  # HP when the fight in progress ended (0 if lost); COMBAT_UNLABELED outside a fight
    # Mean search value of the action played (run-utility scale, with the progress
    # weight used in self-play); SEARCH_VALUE_UNLABELED for terminal states.
    search_value: float = SEARCH_VALUE_UNLABELED
    # Root visit distribution over the state's available_actions() (in that
    # order, summing to 1); None for terminal states and states not searched.
    policy: tuple[float, ...] | None = None


class ReplayBuffer:
    def __init__(self, capacity: int):
        self.capacity = capacity
        self.states: list = []
        self.targets: list[Target] = []
        self.pos = 0

    def add(self, state, target: Target):
        if len(self.states) < self.capacity:
            self.states.append(state)
            self.targets.append(target)
        else:
            self.states[self.pos] = state
            self.targets[self.pos] = target
        self.pos = (self.pos + 1) % self.capacity

    def add_batch(self, states: list, targets: list[Target]):
        for s, t in zip(states, targets):
            self.add(s, t)

    def sample(self, batch_size: int) -> tuple[list, list[Target]]:
        """Sample a random batch. Returns (states, targets)."""
        n = min(batch_size, len(self))
        indices = random.sample(range(len(self)), n)
        return [self.states[i] for i in indices], [self.targets[i] for i in indices]

    def __len__(self) -> int:
        return len(self.states)
