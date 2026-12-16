"""Leaf values for MCTS: the run utility, combined with the combat readout in fights."""

import torch

from .model import HP_CLASSES, StateEncoder, loss_utility, max_floor

# Max states per forward pass when evaluating post-combat states.
_BATCH = 1024


class LeafEvaluator:
    """Values for search leaves, on the run-utility scale.

    Out of combat, or with `combine_combat=False`: the run utility.
    In a fight:

        U = P(end HP 0) * U_death + sum_{h>=1} P(end HP h) * V_run(post-combat state with HP h)

    P(end HP h) is the combat readout's end-HP distribution, renormalized over
    0..max_hp. The post-combat state is the current state with the fight
    removed and HP set to h; rewards are ignored, since they don't depend on
    how the fight is played. A death is terminal, so U_death is the loss
    utility on this floor (model.loss_utility), with d from the run readout's per-floor d head.

    V_run for a fight's post-combat states only depends on fields that rarely
    change mid-fight (deck, relics, potions, gold, max HP, floor), so it is
    cached by `GameState.post_combat_key()`. The cache holds the current
    model's values: make a new evaluator whenever the weights change.
    """

    def __init__(self, model: StateEncoder, progress_weight: float, combine_combat: bool = True):
        self.model = model
        self.progress_weight = progress_weight
        self.combine_combat = combine_combat
        # key -> V_run for h = 1..HP_CLASSES - 1, zero past max_hp
        self._post_combat_values: dict[int, torch.Tensor] = {}

    @torch.no_grad()
    def __call__(self, states: list) -> torch.Tensor:
        """(batch,) leaf values."""
        return self.evaluate(states)[0]

    @torch.no_grad()
    def evaluate(self, states: list) -> tuple[torch.Tensor, list[list[float]] | None]:
        """(batch,) leaf values, and each state's prior over its legal actions (in
        available_actions() order) if the model has a policy head, from one forward pass."""
        out = self.model(states)
        priors = policy_priors(out.policy_logits) if out.policy_logits is not None else None
        if not self.combine_combat or out.combat_hp_logits is None:
            return out.value(self.progress_weight), priors
        values = combined_values(out, states, self.post_combat_values(states), self.progress_weight)
        return values, priors

    @torch.no_grad()
    def post_combat_values(self, states: list) -> dict[int, torch.Tensor]:
        """For each state in a fight, by index into `states`: V_run of its
        post-combat states for HP h = 1..HP_CLASSES - 1, zero past max_hp."""
        keys = {i: s.post_combat_key() for i, s in enumerate(states) if s.in_combat}
        self._fill_cache({key: states[i] for i, key in keys.items()})
        return {i: self._post_combat_values[key] for i, key in keys.items()}

    def _fill_cache(self, fights: dict) -> None:
        """Compute V_run(post-combat state, HP h) for h = 1..max_hp for each
        uncached key; `fights` maps key -> any state of that fight."""
        missing = {k: s for k, s in fights.items() if k not in self._post_combat_values}
        if not missing:
            return
        post_states, spans = [], {}
        for key, s in missing.items():
            spans[key] = (len(post_states), len(post_states) + s.max_hp)
            post_states.extend(s.post_combat(h) for h in range(1, s.max_hp + 1))

        # A won final fight leaves nothing to play: the post-combat state is a
        # win, worth exactly 1 like the Rust terminal value (outcome_utility).
        values = torch.ones(len(post_states), device=self.model.device)
        live = [j for j, ps in enumerate(post_states) if ps.victory is None]
        for start in range(0, len(live), _BATCH):
            chunk = live[start:start + _BATCH]
            out = self.model([post_states[j] for j in chunk])
            values[chunk] = out.value(self.progress_weight).to(values.dtype)

        padded = torch.zeros(len(spans), HP_CLASSES - 1, device=values.device, dtype=values.dtype)
        for row, (key, (lo, hi)) in enumerate(spans.items()):
            n = min(hi - lo, HP_CLASSES - 1)
            padded[row, :n] = values[lo:lo + n]
            self._post_combat_values[key] = padded[row]


def policy_priors(policy_logits: torch.Tensor) -> list[list[float]]:
    """Softmax over each row's legal actions (its finite logits), as lists of
    the legal actions' probabilities."""
    counts = torch.isfinite(policy_logits).sum(-1).tolist()
    probs = policy_logits.softmax(-1).cpu().tolist() if policy_logits.shape[1] else [[]] * len(counts)
    return [row[:n] for row, n in zip(probs, counts)]


def combined_values(
    out, states: list, post_values: dict[int, torch.Tensor], progress_weight: float,
) -> torch.Tensor:
    """(batch,) leaf values from a forward pass `out` over `states`: the run
    utility, except for states in `post_values` (states in a fight), which get

        P(end HP 0) * U_death + sum_{h>=1} P(end HP h) * post_values[i][h - 1]

    (see LeafEvaluator). Each `post_values[i]` must have HP_CLASSES - 1 entries
    (end HP 1..HP_CLASSES - 1), as LeafEvaluator._fill_cache pads them: they're
    stacked into one tensor. Gradients flow into `out` (the run utility, the
    combat end-HP distribution and d), not into `post_values`."""
    values = out.value(progress_weight)
    if not post_values:
        return values
    rows = list(post_values)
    num_hp_classes = out.combat_hp_logits.shape[1]
    # One host-to-device copy for the per-row indices: (row, max_hp, floor).
    meta = torch.tensor(
        [(i, min(states[i].max_hp, num_hp_classes - 1), min(states[i].progress_floor, max_floor(out.final_act))) for i in rows],
        dtype=torch.long,
    ).to(values.device)
    idx, max_hp, floor = meta.unbind(1)
    # End-HP distribution renormalized over 0..max_hp.
    logits = out.combat_hp_logits[idx]
    beyond = torch.arange(num_hp_classes, device=logits.device) > max_hp.unsqueeze(1)
    p = logits.masked_fill(beyond, float("-inf")).softmax(dim=1)
    d = out.fight_progress_logits[idx, floor].sigmoid()
    death = loss_utility(floor, d, progress_weight, out.final_act)
    survive = torch.stack([post_values[i] for i in rows])[:, :num_hp_classes - 1].to(p.dtype)
    fight = p[:, 0] * death + (p[:, 1:] * survive).sum(dim=1)
    return values.index_put((idx,), fight.to(values.dtype))
