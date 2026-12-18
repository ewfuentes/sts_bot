"""Self-play training loop: MCTS with batched neural network leaf evaluation."""

import argparse
import math
import os
import random
import time

import torch
import torch.nn.functional as F
from torch.utils.tensorboard import SummaryWriter

import sts_simulator as sts
from sts_simulator import MctsWorker

from .model import (
    HP_CLASSES, VALUE_HEADS, ModelOutput, StateEncoder, StateEncoderConfig, outcome_class,
)
from .replay_buffer import COMBAT_UNLABELED, SEARCH_VALUE_UNLABELED, ReplayBuffer, Target
from .search_value import LeafEvaluator, combined_values

import tqdm


def combat_end_labels(
    in_combat: list[bool], hps: list[int], timed_out: bool = False,
) -> list[tuple[float, int]]:
    """(won, HP when the fight ended) for each state of one game.

    A fight ends at the first state after it that isn't in combat: its HP is
    the fight's end HP, and the fight was won if that HP is above 0 (escaping
    with Smoke Bomb counts as won). States outside combat get
    (COMBAT_UNLABELED, COMBAT_UNLABELED) and are left out of the combat losses.

    A fight still going when the trajectory stops is lost (0, 0) if the game
    timed out: the game counts as a death on that floor, and the combat head
    must learn that a fight that never ends is lost, or the search keeps
    stalling. Otherwise it is unlabeled.
    """
    labels = []
    # HP at the next out-of-combat state, walking backwards; a timeout ends the
    # last fight at 0 HP.
    end_hp = 0 if timed_out else None
    for fighting, hp in zip(reversed(in_combat), reversed(hps)):
        if not fighting:
            end_hp = hp
            labels.append((COMBAT_UNLABELED, COMBAT_UNLABELED))
        elif end_hp is None:
            labels.append((COMBAT_UNLABELED, COMBAT_UNLABELED))
        else:
            labels.append((1.0 if end_hp > 0 else 0.0, end_hp))
    return labels[::-1]


def compute_targets(
    states: list, actions: list, game_results: list, search_values: list | None = None,
    policy_targets: list | None = None, final_act: int = 1,
) -> list[Target]:
    """Map raw game results to per-state training targets, for runs ending after `final_act`.

    Each state gets its game's outcome class, plus the HP at the end of the
    floor the state is on (the HP of the last state on that floor), and its
    search value from `search_values` (aligned with `states`; None entries and
    a missing list give SEARCH_VALUE_UNLABELED), and its root visit counts from
    `policy_targets` (aligned likewise), normalized to a distribution.
    A trajectory ends at the state whose action is None.
    """
    targets: list[Target] = []
    start = 0
    result_idx = 0
    for end in range(len(states)):
        if actions[end] is not None:
            continue
        r = game_results[result_idx]
        cls = outcome_class(r["victory"], r["floor"], final_act)
        fight_progress = r["fight_progress"]
        hp_frac = r["hp"] / r["max_hp"] if r["max_hp"] > 0 else 0.0
        legacy_value = r["floor"] + hp_frac

        game_states = states[start:end + 1]
        combat_labels = combat_end_labels(
            [s.in_combat for s in game_states], [s.hp for s in game_states], r.get("timed_out", False))

        # Walk the game backwards to find HP at the end of each floor. A game cut
        # off mid-fight counts as dying in that fight, as in its outcome class and
        # combat labels, so its last floor ends at 0 HP.
        timed_out_in_fight = r.get("timed_out", False) and states[end].in_combat
        game_targets = []
        cur_floor = None
        floor_end_hp = 0
        for i in range(end, start - 1, -1):
            if states[i].floor != cur_floor:
                cur_floor = states[i].floor
                floor_end_hp = 0 if i == end and timed_out_in_fight else states[i].hp
            combat_won, combat_end_hp = combat_labels[i - start]
            search_value = search_values[i] if search_values is not None else None
            visits = policy_targets[i] if policy_targets is not None else None
            total_visits = sum(visits) if visits else 0
            policy = tuple(v / total_visits for v in visits) if visits else None
            game_targets.append(Target(
                cls, min(floor_end_hp, HP_CLASSES - 1), fight_progress, legacy_value,
                combat_won, min(combat_end_hp, HP_CLASSES - 1),
                SEARCH_VALUE_UNLABELED if search_value is None else search_value, policy))
        targets.extend(reversed(game_targets))

        start = end + 1
        result_idx += 1
    assert len(targets) == len(states), "trajectory boundaries don't match game results"
    return targets


def split_by_game(
    states: list, actions: list, targets: list[Target], val_fraction: float, rng: random.Random,
) -> tuple[tuple[list, list[Target]], tuple[list, list[Target]]]:
    """Split states into (train, val) by whole game, holding out each game with
    probability `val_fraction`. States in a game share a label, so a per-state
    split would leak the label into validation.
    A trajectory ends at the state whose action is None."""
    train_s, train_t, val_s, val_t = [], [], [], []
    held_out = rng.random() < val_fraction
    for state, action, target in zip(states, actions, targets):
        if held_out:
            val_s.append(state)
            val_t.append(target)
        else:
            train_s.append(state)
            train_t.append(target)
        if action is None:
            held_out = rng.random() < val_fraction
    return (train_s, train_t), (val_s, val_t)


def subsample(
    states: list, targets: list[Target], keep_fraction: float, rng: random.Random,
) -> tuple[list, list[Target]]:
    """Keep each state independently with probability `keep_fraction`. States in a
    game are near-duplicates sharing one label, so keeping fewer per game cuts how
    often the network sees each game's label without losing many distinct games."""
    if keep_fraction >= 1.0:
        return states, targets
    kept = [(s, t) for s, t in zip(states, targets) if rng.random() < keep_fraction]
    return [s for s, _ in kept], [t for _, t in kept]


def played_act(result: dict, act: int) -> bool:
    """Whether the game played `act`: a quick start skips the acts before its own."""
    return result.get("start_act", 1) <= act


def reached_boss(result: dict, act: int) -> bool:
    """Whether the game got to `act`'s boss."""
    return played_act(result, act) and (result["victory"] or result["floor"] >= sts.BOSS_FLOORS[act - 1])


def beat_boss(result: dict, act: int) -> bool:
    """Whether the game got past `act`'s boss."""
    return played_act(result, act) and (result["victory"] or result["floor"] > sts.BOSS_FLOORS[act - 1])


def act_stats(game_results: list[dict], final_act: int) -> list[tuple[int, int]]:
    """(games that reached the boss, games that beat it) for each act of the run."""
    return [
        (sum(reached_boss(r, act) for r in game_results),
         sum(beat_boss(r, act) for r in game_results))
        for act in range(1, final_act + 1)
    ]


def stats_at_scale(game_results: list[dict], scale: float, act: int = 1) -> tuple[int, int]:
    """(games that beat `act`'s boss, count) among the games started with that boss at
    `scale` (within f32 tolerance). Act 1 counts every game that started in it (so in a
    one-act run these are the wins), later acts the games that reached their boss."""
    at_scale = [
        r for r in game_results
        if math.isclose(r["boss_hp_scales"][act - 1], scale, abs_tol=1e-4)
        and played_act(r, act) and (act == 1 or reached_boss(r, act))
    ]
    return sum(beat_boss(r, act) for r in at_scale), len(at_scale)


def format_epoch_game_stats(
    game_results: list[dict], scales: list[float],
) -> str:
    """The per-epoch self-play summary: wins, then each act's boss, with its HP scale and the
    games that count toward raising it (see stats_at_scale)."""
    n = len(game_results)
    floors = [r["floor"] for r in game_results]
    lines = [
        f"  games={n}, wins={sum(r['victory'] for r in game_results)}/{n}, "
        f"timed_out={sum(r['timed_out'] for r in game_results)}, "
        f"avg_floor={sum(floors) / n:.1f}, floors={floors}"
    ]
    for act, ((reached, beat), scale) in enumerate(
            zip(act_stats(game_results, len(scales)), scales), start=1):
        at_scale, count = stats_at_scale(game_results, scale, act)
        lines.append(f"  act {act} boss: beaten {beat}/{reached} reached, boss_hp_scale={scale} "
                     f"(at this scale: {at_scale}/{count})")
    starts = sorted({r.get("start_act", 1) for r in game_results})
    if starts != [1]:
        parts = []
        for start in starts:
            games = [r for r in game_results if r.get("start_act", 1) == start]
            parts.append(f"act {start}: {len(games)} games, {sum(r['victory'] for r in games)} won")
        lines.append("  started in " + "; ".join(parts))
    return "\n".join(lines)


def quick_start_prelude_mask(states: list, actions: list, game_results: list[dict]) -> list[bool]:
    """Which states to keep: all but those of a quick-started game from before its quick start
    was chosen (Neow and the blessing). Those look like any game's start, but their outcome
    comes from a run that skipped acts, so they'd teach every new game the wrong value.
    A trajectory ends at the state whose action is None."""
    keep = []
    result_idx = 0
    game_start = 0
    for end, action in enumerate(actions):
        if action is not None:
            continue
        skipped = game_results[result_idx].get("start_act", 1) > 1
        keep.extend(not (skipped and states[i].start_act == 1) for i in range(game_start, end + 1))
        game_start = end + 1
        result_idx += 1
    assert len(keep) == len(states), "trajectory boundaries don't match game results"
    return keep


def parse_start_act_weights(text: str, final_act: int) -> list[float]:
    """--start-act-weights: relative weights of starting in Act 1, 2, ... (at most final_act)."""
    weights = [float(w) for w in text.split(",")]
    if not 1 <= len(weights) <= final_act or any(w < 0 for w in weights) or sum(weights) <= 0:
        raise ValueError(f"--start-act-weights needs 1 to {final_act} non-negative weights "
                         f"with a positive sum, got {text!r}")
    return weights


def checkpoint_config(saved: StateEncoderConfig, requested: StateEncoderConfig) -> StateEncoderConfig:
    """The model config to use with a checkpoint saved with `saved`: its own, since its
    weights only fit it. The fields that change what the games score or how they're played
    must match the run's (`requested`)."""
    for field in ("value_head", "policy_head", "final_act"):
        if getattr(saved, field) != getattr(requested, field):
            raise ValueError(f"checkpoint has {field}={getattr(saved, field)!r}, "
                             f"but this run asks for {getattr(requested, field)!r}")
    return saved


def parse_boss_hp_scales(text: str, final_act: int) -> list[float]:
    """--boss-hp-scales: one multiplier in (0, 1] per act of the run."""
    scales = [float(s) for s in text.split(",")]
    if len(scales) != final_act or not all(0.0 < s <= 1.0 for s in scales):
        raise ValueError(f"--boss-hp-scales needs {final_act} multipliers in (0, 1], got {text!r}")
    return scales


class BossCurriculum:
    """One act's boss-HP multiplier, which starts low and steps up toward 1.0 whenever the
    boss is beaten often enough at the current scale: in `win_rate_threshold` of all games
    for Act 1, and of the games that reach the boss for later acts (few do at first, so a
    share of all games would hold their bosses back for how the earlier acts went)."""

    def __init__(self, start: float, step: float, win_rate_threshold: float, act: int = 1):
        self.scale = min(start, 1.0)
        self.step = step
        self.win_rate_threshold = win_rate_threshold
        self.act = act
        # Later acts: (beaten, boss fights) at the current scale since the last check.
        self.pending = (0, 0)

    def update(self, win_rate: float) -> bool:
        """Record a win rate at the current scale; returns whether the scale went up."""
        if self.scale >= 1.0 or win_rate < self.win_rate_threshold:
            return False
        self.scale = min(1.0, round(self.scale + self.step, 6))
        return True

    def update_from_results(
        self, game_results: list[dict], min_games: int = 1,
    ) -> tuple[bool, int, int]:
        """Advance `self.scale` using only finished games started at the current scale, once
        there are at least `min_games` of them: in this epoch for Act 1, and summed over
        epochs for later acts, whose boss only some games reach.
        Returns `(advanced, bosses beaten, games counted)`."""
        wins, n = stats_at_scale(game_results, self.scale, self.act)
        if self.act > 1:
            wins, n = wins + self.pending[0], n + self.pending[1]
            self.pending = (wins, n) if n < min_games else (0, 0)
        if n < min_games:
            return False, wins, n
        return self.update(wins / n), wins, n


@torch.no_grad()
def evaluate_losses(
    model: StateEncoder,
    buffer: ReplayBuffer,
    batch_size: int,
    hp_loss_weight: float,
    fight_progress_loss_weight: float,
    combat_loss_weight: float,
    search_value_loss_weight: float,
    progress_weight: float,
    combine_combat: bool,
    device: torch.device,
    policy_loss_weight: float = 0.0,
) -> dict[str, float]:
    """Mean losses over `buffer` (no gradient). Each metric is averaged over
    the states it's defined on (see metric_counts), not over every state."""
    totals: dict[str, float] = {}
    counts: dict[str, int] = {}
    n = len(buffer)
    for start in range(0, n, batch_size):
        batch_states = buffer.states[start:start + batch_size]
        batch_targets = buffer.targets[start:start + batch_size]
        out = model(batch_states)
        leaf_values = predicted_leaf_values(model, out, batch_states, progress_weight, combine_combat)
        losses = compute_losses(
            out, batch_targets, hp_loss_weight, fight_progress_loss_weight,
            combat_loss_weight, search_value_loss_weight, leaf_values, device, policy_loss_weight)
        batch_counts = metric_counts(batch_targets)
        for k, v in losses.items():
            c = batch_counts.get(k, len(batch_states))
            totals[k] = totals.get(k, 0.0) + v.item() * c
            counts[k] = counts.get(k, 0) + c
    return {k: totals[k] / counts[k] for k in totals if counts[k]}


def metric_counts(targets: list[Target]) -> dict[str, int]:
    """How many states in `targets` each subset-averaged metric is a mean over:
    policy metrics over states with a usable policy target, combat losses over
    states in a fight, the search value loss over states with a search value.
    Metrics not listed are means over every state."""
    policy = sum(t.policy is not None and len(t.policy) >= 2 for t in targets)
    fighting = sum(t.combat_won != COMBAT_UNLABELED for t in targets)
    searched = sum(t.search_value != SEARCH_VALUE_UNLABELED for t in targets)
    return {"policy_loss": policy, "policy_kl": policy, "policy_top1": policy,
            "combat_win_loss": fighting, "combat_hp_loss": fighting,
            "search_value_loss": searched}


def train_steps_for_epoch(
    new_kept_states: int, batch_size: int, train_steps_per_epoch: int,
    replay_ratio: float | None,
) -> int:
    """Gradient steps for one epoch: fixed `train_steps_per_epoch`, or
    ceil(new_kept_states * replay_ratio / batch_size) when `replay_ratio` is set."""
    if replay_ratio is None:
        return train_steps_per_epoch
    return math.ceil(new_kept_states * replay_ratio / batch_size)


def self_play_epoch(
    worker: MctsWorker,
    evaluator: LeafEvaluator,
    num_iterations_per_step: int,
    num_games: int,
    concurrent_games: int | None = None,
    max_starts: int | None = None,
) -> tuple[list, list, list, list, list]:
    """Run self-play until `num_games` games finish (or no games remain).

    With `concurrent_games=None` (default), runs the worker's existing games to
    completion without refilling and returns their data via `get_training_data` /
    `get_search_values` / `get_policy_targets`.

    With `concurrent_games` set, refills free slots up to `concurrent_games`
    before each step (capped at `max_starts` new starts if given) until at least
    `num_games` games have finished, then drains them with `take_finished_games()`
    while leaving unfinished games in progress.

    Returns (states, actions, game results, search values, root visit counts).
    """
    step = 0
    if concurrent_games is None:
        pbar = tqdm.tqdm(total=num_games, desc="Self-play", unit="game")
        prev_active = worker.active_game_count()
        while worker.active_game_count() > 0:
            for _ in range(num_iterations_per_step):
                leaf_states = worker.select_leaves()
                if leaf_states:
                    values, priors = evaluator.evaluate(leaf_states)
                    worker.backprop(values.cpu().tolist(), priors)
            worker.step_games()
            step += 1
            active = worker.active_game_count()
            finished = prev_active - active
            if finished > 0:
                pbar.update(finished)
                prev_active = active
            pbar.set_postfix(active=active, step=step)
        pbar.update(prev_active)  # flush any remaining
        pbar.close()
        states, actions, results = worker.get_training_data()
        return states, actions, results, worker.get_search_values(), worker.get_policy_targets()

    started = 0
    prev_finished = worker.finished_game_count()
    pbar = tqdm.tqdm(total=num_games, initial=min(prev_finished, num_games),
                     desc="Self-play", unit="game")
    while worker.finished_game_count() < num_games:
        need = max(0, concurrent_games - worker.active_game_count())
        if max_starts is not None:
            need = min(need, max(0, max_starts - started))
        if need > 0:
            worker.start_games(need)
            started += need
        if worker.active_game_count() == 0:
            break
        for _ in range(num_iterations_per_step):
            leaf_states = worker.select_leaves()
            if leaf_states:
                values, priors = evaluator.evaluate(leaf_states)
                worker.backprop(values.cpu().tolist(), priors)
        worker.step_games()
        step += 1
        finished = worker.finished_game_count()
        if finished > prev_finished:
            pbar.update(min(finished, num_games) - min(prev_finished, num_games))
            prev_finished = finished
        pbar.set_postfix(active=worker.active_game_count(), finished=finished, step=step)
    pbar.close()
    return worker.take_finished_games()


def gaussian_nll_loss(mean: torch.Tensor, log_var: torch.Tensor, target: torch.Tensor) -> torch.Tensor:
    """Gaussian negative log-likelihood loss."""
    return 0.5 * (log_var + (target - mean) ** 2 / log_var.exp()).mean()


def fight_progress_loss(
    fight_progress_logits: torch.Tensor, outcome_target: torch.Tensor, d_target: torch.Tensor,
) -> torch.Tensor:
    """BCE on E[d | observed loss floor]: each lost game trains only the entry for
    the floor it died on; wins train nothing (a win's progress doesn't use d).
    BCE with a soft target in [0, 1] is minimized at the conditional mean."""
    lost = outcome_target < fight_progress_logits.shape[1]  # the win class comes after the floors
    if not lost.any():
        return fight_progress_logits.sum() * 0.0
    logits = fight_progress_logits[lost].gather(1, outcome_target[lost].unsqueeze(1)).squeeze(1)
    return F.binary_cross_entropy_with_logits(logits, d_target[lost])


def compute_losses(
    out: ModelOutput,
    targets: list[Target],
    hp_loss_weight: float,
    fight_progress_loss_weight: float,
    combat_loss_weight: float,
    search_value_loss_weight: float,
    leaf_values: torch.Tensor | None,
    device: torch.device,
    policy_loss_weight: float = 0.0,
) -> dict[str, torch.Tensor]:
    """Losses for whichever value head produced `out`. The "loss" key is the total.
    `leaf_values` are the search's leaf values for the batch (predicted_leaf_values);
    the search value loss is always reported, but only added to the total when
    its weight is nonzero. With a policy head, the policy losses are added
    (weighted by `policy_loss_weight`)."""
    if out.mean is not None:
        legacy = torch.tensor([t.legacy_value for t in targets], dtype=torch.float32, device=device)
        losses = {"loss": gaussian_nll_loss(out.mean, out.log_var, legacy)}
    else:
        losses = outcome_losses(out, targets, hp_loss_weight, fight_progress_loss_weight,
                                combat_loss_weight, search_value_loss_weight, leaf_values, device)
    if out.policy_logits is not None:
        policy = policy_losses(out.policy_logits, targets, device)
        losses["loss"] = losses["loss"] + policy_loss_weight * policy["policy_loss"]
        losses.update(policy)
    return losses


def policy_losses(
    policy_logits: torch.Tensor, targets: list[Target], device: torch.device,
) -> dict[str, torch.Tensor]:
    """Cross-entropy between the root visit distribution and the policy, over
    states with a policy target and at least two legal actions. Also reports
    the KL (cross-entropy minus the target's entropy, its floor) and how often
    the policy's top action is a most-visited one."""
    rows = [i for i, t in enumerate(targets) if t.policy is not None and len(t.policy) >= 2]
    # A zero still connected to the graph; padded logits are -inf, and -inf * 0 is NaN.
    finite = policy_logits.masked_fill(~torch.isfinite(policy_logits), 0.0)
    zero = finite.sum() * 0.0 if policy_logits.numel() else torch.zeros((), device=device)
    if not rows:
        return {"policy_loss": zero, "policy_kl": zero, "policy_top1": zero}
    logits = policy_logits[rows]
    pi = torch.zeros_like(logits)
    for r, i in enumerate(rows):
        p = targets[i].policy
        assert int(torch.isfinite(logits[r]).sum()) == len(p), \
            "policy target doesn't match the state's legal actions"
        pi[r, :len(p)] = torch.tensor(p, dtype=pi.dtype, device=pi.device)
    log_p = logits.log_softmax(-1).masked_fill(~torch.isfinite(logits), 0.0)
    ce = -(pi * log_p).sum(-1)
    entropy = -(pi * pi.clamp_min(1e-12).log()).sum(-1)
    # Ties in visits are common, so any most-visited action counts.
    top1 = (pi.gather(1, logits.argmax(-1, keepdim=True)).squeeze(1) == pi.max(-1).values).float()
    return {"policy_loss": ce.mean(), "policy_kl": (ce - entropy).mean(), "policy_top1": top1.mean()}


def outcome_losses(
    out: ModelOutput,
    targets: list[Target],
    hp_loss_weight: float,
    fight_progress_loss_weight: float,
    combat_loss_weight: float,
    search_value_loss_weight: float,
    leaf_values: torch.Tensor | None,
    device: torch.device,
) -> dict[str, torch.Tensor]:
    """Losses for the "outcome" value head; see compute_losses."""

    outcome_target = torch.tensor([t.outcome_class for t in targets], dtype=torch.long, device=device)
    hp_target = torch.tensor([t.hp_at_floor_end for t in targets], dtype=torch.long, device=device)
    d_target = torch.tensor([t.fight_progress for t in targets], dtype=torch.float32, device=device)
    # Only over the floors each state's run can still end on (see ModelOutput.min_outcome_floor),
    # so no probability is learned for floors it has passed. A target below that floor would
    # mean the rule is wrong: it is left unmasked and counted.
    outcome_loss = F.cross_entropy(out.reachable_outcome_logits(allow=outcome_target), outcome_target)
    unreachable_target_rate = (
        (outcome_target < out.min_outcome_floor).float().mean()
        if out.min_outcome_floor is not None else torch.zeros((), device=device))
    hp_loss = F.cross_entropy(out.hp_logits, hp_target)
    d_loss = fight_progress_loss(out.fight_progress_logits, outcome_target, d_target)
    combat_win_loss, combat_hp_loss = combat_losses(out, targets, device)
    sv_loss = search_value_loss(leaf_values, targets, device)
    loss = (outcome_loss + hp_loss_weight * hp_loss + fight_progress_loss_weight * d_loss
            + combat_loss_weight * (combat_win_loss + combat_hp_loss))
    if search_value_loss_weight:
        loss = loss + search_value_loss_weight * sv_loss
    return {
        "loss": loss,
        "outcome_loss": outcome_loss,
        "hp_loss": hp_loss,
        "fight_progress_loss": d_loss,
        "combat_win_loss": combat_win_loss,
        "combat_hp_loss": combat_hp_loss,
        "search_value_loss": sv_loss,
        "mean_pred_win_prob": out.p_win().mean(),
        "unreachable_target_rate": unreachable_target_rate,
    }


def predicted_leaf_values(
    model: StateEncoder, out: ModelOutput, states: list, progress_weight: float, combine_combat: bool,
) -> torch.Tensor:
    """The search's leaf value for each state (see LeafEvaluator), differentiable
    through `out`. In fights, the post-combat run values come from the current
    weights in eval mode, without gradient."""
    if not combine_combat or out.combat_hp_logits is None:
        return out.value(progress_weight)
    was_training = model.training
    model.eval()
    post_values = LeafEvaluator(model, progress_weight).post_combat_values(states)
    model.train(was_training)
    return combined_values(out, states, post_values, progress_weight)


def search_value_loss(
    leaf_values: torch.Tensor, targets: list[Target], device: torch.device,
) -> torch.Tensor:
    """BCE between the leaf value the search would use for each state and the
    search value of the action played, over states that have one. Both are in
    [0, 1]; BCE with a soft target is minimized at the conditional mean."""
    q = torch.tensor([t.search_value for t in targets], dtype=torch.float32, device=device)
    labeled = q != SEARCH_VALUE_UNLABELED
    if not labeled.any():
        return leaf_values.sum() * 0.0
    u = leaf_values[labeled].clamp(1e-6, 1 - 1e-6)
    return F.binary_cross_entropy(u, q[labeled].clamp(0.0, 1.0))


def combat_losses(
    out: ModelOutput, targets: list[Target], device: torch.device,
) -> tuple[torch.Tensor, torch.Tensor]:
    """(BCE on combat won, CE on HP when the fight ended), over the states that
    are in a fight; states outside one contribute nothing."""
    won = torch.tensor([t.combat_won for t in targets], dtype=torch.float32, device=device)
    end_hp = torch.tensor([t.combat_end_hp for t in targets], dtype=torch.long, device=device)
    fighting = won != COMBAT_UNLABELED
    if not fighting.any():
        zero = out.combat_win_logits.sum() * 0.0 + out.combat_hp_logits.sum() * 0.0
        return zero, zero
    win_loss = F.binary_cross_entropy_with_logits(out.combat_win_logits[fighting], won[fighting])
    hp_loss = F.cross_entropy(out.combat_hp_logits[fighting], end_hp[fighting])
    return win_loss, hp_loss


def main():
    parser = argparse.ArgumentParser(description="StS MCTS Training")
    parser.add_argument("--num-games", type=int, default=32)
    parser.add_argument("--concurrent-games", type=int, default=None,
                        help="Concurrent games in continuous-refill mode (default: --num-games, "
                             "single-batch with no carry-over)")
    parser.add_argument("--games-per-epoch", type=int, default=None,
                        help="Finished games per training round in continuous-refill mode "
                             "(default: --num-games)")
    parser.add_argument("--num-roots", type=int, default=10)
    parser.add_argument("--exploration-constant", type=float, default=1.41)
    parser.add_argument("--iterations-per-step", type=int, default=100)
    parser.add_argument("--num-epochs", type=int, default=100)
    parser.add_argument("--train-steps-per-epoch", type=int, default=100)
    parser.add_argument("--replay-ratio", type=float, default=None,
                        help="Training samples per newly kept state: scales train steps per epoch "
                             "to ceil(new_kept_states * replay_ratio / batch_size) "
                             "(default: fixed --train-steps-per-epoch)")
    parser.add_argument("--batch-size", type=int, default=256)
    parser.add_argument("--lr", type=float, default=1e-3)
    parser.add_argument("--buffer-capacity", type=int, default=100_000)
    parser.add_argument("--keep-fraction", type=float, default=0.25,
                        help="Fraction of each game's states added to the replay buffer")
    parser.add_argument("--combat-only", action="store_true", default=False)
    parser.add_argument("--encounter", type=str, default="BoardGame:Jaw Worm (Easy)")
    parser.add_argument("--max-steps", type=int, default=500,
                        help="Cut a game off, as a loss, after this many moves")
    parser.add_argument("--max-steps-per-floor", type=int, default=None,
                        help="Also cut it off after this many moves on one floor (default: no limit)")
    parser.add_argument("--final-act", type=int, default=1, choices=(1, 2, 3, 4),
                        help="Last act of the run: beating its boss wins")
    parser.add_argument("--model-dim", type=int, default=64)
    parser.add_argument("--num-heads", type=int, default=4)
    parser.add_argument("--num-layers", type=int, default=2)
    parser.add_argument("--runs-dir", type=str, default="runs")
    parser.add_argument("--value-head", choices=VALUE_HEADS, default="outcome",
                        help="'outcome' (win/death-floor classifier) or 'gaussian' (legacy floor + hp)")
    parser.add_argument("--progress-weight", type=float, default=0.5,
                        help="Outcome head only: utility weight on floor progress; the rest goes to P(win)")
    parser.add_argument("--hp-loss-weight", type=float, default=0.25,
                        help="Outcome head only: weight of the auxiliary HP-at-floor-end loss")
    parser.add_argument("--fight-progress-loss-weight", type=float, default=1.0,
                        help="Outcome head only: weight of the per-floor E[d] (enemy HP removed) loss")
    parser.add_argument("--search-value-loss-weight", type=float, default=0.0,
                        help="Weight of the loss between the predicted run utility and the "
                             "search value of the action played (0: outcome targets only)")
    parser.add_argument("--policy-head", action=argparse.BooleanOptionalAction, default=False,
                        help="Add a policy head over legal actions, trained on the root visit "
                             "distribution (the search uses it as priors with --policy-prior)")
    parser.add_argument("--policy-loss-weight", type=float, default=1.0,
                        help="Weight of the policy cross-entropy loss (with --policy-head)")
    parser.add_argument("--policy-prior", action=argparse.BooleanOptionalAction, default=None,
                        help="Search with PUCT over the policy head's priors (default: on with "
                             "--policy-head)")
    parser.add_argument("--fpu-reduction", type=float, default=0.1,
                        help="PUCT: an unvisited action's Q is its parent's (normalized) Q minus this")
    parser.add_argument("--dirichlet-alpha", type=float, default=0.3,
                        help="PUCT: Dirichlet noise concentration for root priors in self-play")
    parser.add_argument("--dirichlet-epsilon", type=float, default=0.25,
                        help="PUCT: weight of the Dirichlet noise in root priors (0: none)")
    parser.add_argument("--combat-loss-weight", type=float, default=1.0,
                        help="Outcome head only: weight of the combat readout's won + end-HP losses")
    parser.add_argument("--combine-combat-value", action=argparse.BooleanOptionalAction, default=True,
                        help="Outcome head only: value in-combat leaves by the combat readout's end-HP "
                             "distribution over post-combat run values (see search_value.LeafEvaluator)")
    parser.add_argument("--normalize-q", action=argparse.BooleanOptionalAction, default=True,
                        help="Rescale Q to each search tree's observed value range during selection")
    parser.add_argument("--val-fraction", type=float, default=0.1,
                        help="Fraction of self-play games held out of training to measure overfitting")
    parser.add_argument("--boss-hp-scale-start", type=float, default=0.2,
                        help="Curriculum: every act's initial boss HP multiplier (1.0 disables the curriculum)")
    parser.add_argument("--start-act-weights", type=str, default="1",
                        help="Relative weights of starting games in Act 1, 2, 3 (the mod's Quick "
                             "Start), comma-separated, e.g. 1,1,1; default: Act 1 only")
    parser.add_argument("--boss-hp-scales", type=str, default=None,
                        help="Curriculum: initial boss HP multipliers per act, comma-separated "
                             "(e.g. 1.0,1.0,0.9); overrides --boss-hp-scale-start and the "
                             "multipliers saved in --init-checkpoint")
    parser.add_argument("--init-checkpoint", type=str, default=None,
                        help="Start from this checkpoint's weights (and its optimizer state and "
                             "boss HP multipliers, if it saved them). Its model config is used; "
                             "--value-head, --policy-head and --final-act must match it")
    parser.add_argument("--boss-hp-scale-step", type=float, default=0.1,
                        help="Curriculum: how much the boss HP multiplier rises per step")
    parser.add_argument("--curriculum-win-rate", type=float, default=0.3,
                        help="Curriculum: an act's boss HP multiplier rises when its boss is beaten "
                             "in this share of games (Act 1) or of boss fights (later acts)")
    parser.add_argument("--curriculum-boss-fights", type=int, default=64,
                        help="Curriculum: boss fights at the current multiplier to judge a later "
                             "act's boss on")
    args = parser.parse_args()
    refill = args.concurrent_games is not None or args.games_per_epoch is not None
    concurrent_games = args.num_games if args.concurrent_games is None else args.concurrent_games
    games_per_epoch = args.num_games if args.games_per_epoch is None else args.games_per_epoch
    if concurrent_games < 1:
        parser.error("--concurrent-games / --num-games must be at least 1")
    if games_per_epoch < 1:
        parser.error("--games-per-epoch / --num-games must be at least 1")
    if args.replay_ratio is not None and not (args.replay_ratio > 0.0 and math.isfinite(args.replay_ratio)):
        parser.error("--replay-ratio must be positive")
    if args.policy_prior is None:
        args.policy_prior = args.policy_head
    if args.policy_prior and not args.policy_head:
        parser.error("--policy-prior needs --policy-head")

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    print(f"Using device: {device}")

    config = StateEncoderConfig(
        model_dim=args.model_dim,
        num_heads=args.num_heads,
        num_layers=args.num_layers,
        value_head=args.value_head,
        policy_head=args.policy_head,
        final_act=args.final_act,
    )
    init = None
    if args.init_checkpoint is not None:
        init = torch.load(args.init_checkpoint, map_location=device, weights_only=False)
        config = checkpoint_config(init["config"], config)
        print(f"Starting from {args.init_checkpoint}: {config}")

    # Create a unique run directory with timestamp and key hyperparams
    timestamp = time.strftime("%Y-%m-%d_%H%M%S")
    run_name = f"{timestamp}_dim{config.model_dim}_lr{args.lr}"
    run_dir = os.path.join(args.runs_dir, run_name)
    checkpoint_dir = os.path.join(run_dir, "checkpoints")
    os.makedirs(checkpoint_dir, exist_ok=True)

    writer = SummaryWriter(log_dir=run_dir)
    print(f"Run directory: {run_dir}")

    model = StateEncoder(config).to(device)
    optimizer = torch.optim.Adam(model.parameters(), lr=args.lr)
    if init is not None:
        model.load_state_dict(init["state_dict"])
        if "optimizer" in init:
            optimizer.load_state_dict(init["optimizer"])
            for group in optimizer.param_groups:
                group["lr"] = args.lr
    replay_buffer = ReplayBuffer(capacity=args.buffer_capacity)
    # Held-out games from recent epochs, never trained on.
    val_buffer = ReplayBuffer(capacity=max(1, int(args.buffer_capacity * args.val_fraction)))
    split_rng = random.Random(0)
    start_scales = [args.boss_hp_scale_start] * args.final_act
    if init is not None and "boss_hp_scales" in init:
        start_scales = list(init["boss_hp_scales"])[:args.final_act]
    if args.boss_hp_scales is not None:
        start_scales = parse_boss_hp_scales(args.boss_hp_scales, args.final_act)
    curricula = [
        BossCurriculum(scale, args.boss_hp_scale_step, args.curriculum_win_rate, act)
        for act, scale in enumerate(start_scales, start=1)
    ]
    print(f"Boss HP multipliers per act: {[c.scale for c in curricula]}")
    start_act_weights = parse_start_act_weights(args.start_act_weights, args.final_act)
    if len(start_act_weights) > 1:
        print(f"Start act weights (Act 1, 2, ...): {start_act_weights}")
    grad_steps = 0
    samples_trained = 0
    samples_added = 0
    games_added = 0

    num_params = sum(p.numel() for p in model.parameters())
    print(f"Model: {num_params} parameters, dim={config.model_dim}, "
          f"heads={config.num_heads}, layers={config.num_layers}")

    def make_worker(num_games: int, seed: int) -> MctsWorker:
        worker = MctsWorker(
            num_games=num_games,
            num_roots=args.num_roots,
            exploration_constant=args.exploration_constant,
            seed=seed,
            combat_only=args.combat_only,
            encounter=args.encounter,
            max_steps=args.max_steps,
            value_head=args.value_head,
            progress_weight=args.progress_weight,
            normalize_q=args.normalize_q,
            boss_hp_scale=[c.scale for c in curricula],
            use_priors=args.policy_prior,
            fpu_reduction=args.fpu_reduction,
            dirichlet_alpha=args.dirichlet_alpha,
            dirichlet_epsilon=args.dirichlet_epsilon,
            final_act=args.final_act,
            start_act_weights=start_act_weights,
        )
        worker.set_max_steps_per_floor(args.max_steps_per_floor)
        return worker

    # In continuous-refill mode one worker spans all epochs so unfinished games
    # keep running with updated weights and newly started games fill free slots.
    worker = make_worker(concurrent_games, seed=0) if refill else None

    for epoch in tqdm.tqdm(range(args.num_epochs), desc="Epoch Idx"):
        t0 = time.time()

        # Self-play phase
        if not refill:
            worker = make_worker(args.num_games, seed=epoch * 10000)
        scales = [c.scale for c in curricula]

        model.eval()
        # New evaluator each epoch: its post-combat cache is only valid for these weights.
        evaluator = LeafEvaluator(model, args.progress_weight, combine_combat=args.combine_combat_value)
        states, actions, game_results, search_values, policy_targets = self_play_epoch(
            worker, evaluator, args.iterations_per_step, games_per_epoch,
            concurrent_games=concurrent_games if refill else None)

        # Compute training targets from raw game results
        targets = compute_targets(
            states, actions, game_results, search_values, policy_targets, args.final_act)
        if any(r.get("start_act", 1) > 1 for r in game_results):
            keep = quick_start_prelude_mask(states, actions, game_results)
            states = [s for s, k in zip(states, keep) if k]
            actions = [a for a, k in zip(actions, keep) if k]
            targets = [t for t, k in zip(targets, keep) if k]

        # Add to the replay buffer, holding out whole games for validation
        (train_states, train_targets), (val_states, val_targets) = split_by_game(
            states, actions, targets, args.val_fraction, split_rng)
        train_states, train_targets = subsample(
            train_states, train_targets, args.keep_fraction, split_rng)
        val_states, val_targets = subsample(val_states, val_targets, args.keep_fraction, split_rng)
        replay_buffer.add_batch(train_states, train_targets)
        val_buffer.add_batch(val_states, val_targets)
        samples_added += len(train_states)
        games_added += round(len(game_results) * (1 - args.val_fraction))

        # Per-game stats
        if game_results:
            n = len(game_results)
            wins = sum(1 for r in game_results if r["victory"])
            timed_out = sum(1 for r in game_results if r["timed_out"])
            floors = [r["floor"] for r in game_results]
            avg_floor = sum(floors) / n
            max_floor = max(floors)
            avg_hp = sum(r["hp"] for r in game_results) / n
            avg_steps = sum(r["num_steps"] for r in game_results) / n

            acts = act_stats(game_results, args.final_act)
            reached_last = acts[-1][0]
            for act, (reached, beat) in enumerate(acts, start=1):
                writer.add_scalar(f"act{act}/reached_boss_rate", reached / n, epoch)
                writer.add_scalar(f"act{act}/cleared_rate", beat / n, epoch)
                if reached:
                    writer.add_scalar(f"act{act}/boss_win_rate", beat / reached, epoch)
            losses_d = [r["fight_progress"] for r in game_results if not r["victory"]]
            if losses_d:
                writer.add_scalar("selfplay/death_fight_progress", sum(losses_d) / len(losses_d), epoch)
            boss_d = [r["fight_progress"] for r in game_results
                      if not r["victory"] and r["floor"] >= sts.BOSS_FLOORS[args.final_act - 1]]
            if boss_d:
                writer.add_scalar("selfplay/boss_death_fight_progress", sum(boss_d) / len(boss_d), epoch)

            writer.add_scalar("selfplay/win_rate", wins / n, epoch)
            writer.add_scalar("selfplay/reached_boss_rate", reached_last / n, epoch)
            writer.add_scalar("selfplay/boss_win_rate", wins / reached_last if reached_last else 0.0, epoch)
            writer.add_scalar("selfplay/avg_floor", avg_floor, epoch)
            writer.add_scalar("selfplay/max_floor", max_floor, epoch)
            writer.add_scalar("selfplay/avg_hp_at_end", avg_hp, epoch)
            writer.add_scalar("selfplay/avg_steps", avg_steps, epoch)
            writer.add_scalar("selfplay/timed_out", timed_out, epoch)
            writer.add_histogram("selfplay/floor_distribution", torch.tensor(floors, dtype=torch.float32), epoch)

            print(format_epoch_game_stats(game_results, scales))
            for c, scale in zip(curricula, scales):
                if c.act == 1:
                    # Half of the epoch's games expected to start in Act 1.
                    act1_games = games_per_epoch * start_act_weights[0] / sum(start_act_weights)
                    min_games = max(1, math.ceil(act1_games / 2)) if refill else 1
                else:
                    min_games = args.curriculum_boss_fights
                mean_scale = sum(r["boss_hp_scales"][c.act - 1] for r in game_results) / n
                at_scale, n_at_scale = stats_at_scale(game_results, scale, c.act)
                writer.add_scalar(f"act{c.act}/boss_hp_scale", scale, epoch)
                writer.add_scalar(f"act{c.act}/mean_finished_boss_hp_scale", mean_scale, epoch)
                writer.add_scalar(f"act{c.act}/games_at_scale", n_at_scale, epoch)
                if n_at_scale:
                    writer.add_scalar(f"act{c.act}/win_rate_at_scale", at_scale / n_at_scale, epoch)
                advanced, beaten, counted = c.update_from_results(game_results, min_games)
                if advanced:
                    print(f"  curriculum: act {c.act} boss HP scale {scale} -> {c.scale} "
                          f"(beaten {beaten}/{counted})")
            if refill:
                worker.set_boss_hp_scale([c.scale for c in curricula])

        selfplay_time = time.time() - t0

        # Training phase
        steps = train_steps_for_epoch(
            len(train_states), args.batch_size, args.train_steps_per_epoch, args.replay_ratio)
        if len(replay_buffer) < args.batch_size or steps == 0:
            reason = "buffer too small" if len(replay_buffer) < args.batch_size else "no new states"
            print(f"Epoch {epoch}: {len(states)} states, buffer={len(replay_buffer)}, "
                  f"selfplay={selfplay_time:.1f}s (skipping training, {reason})")
            continue

        model.train()
        t1 = time.time()
        totals: dict[str, float] = {}
        for _ in range(steps):
            batch_states, batch_targets = replay_buffer.sample(args.batch_size)

            out = model(batch_states)
            leaf_values = predicted_leaf_values(
                model, out, batch_states, args.progress_weight, args.combine_combat_value)
            losses = compute_losses(
                out, batch_targets, args.hp_loss_weight, args.fight_progress_loss_weight,
                args.combat_loss_weight, args.search_value_loss_weight, leaf_values, device,
                args.policy_loss_weight)

            optimizer.zero_grad()
            losses["loss"].backward()
            optimizer.step()
            grad_steps += 1
            samples_trained += len(batch_states)
            for k, v in losses.items():
                totals[k] = totals.get(k, 0.0) + v.item()

        avg_loss = totals["loss"] / steps
        train_time = time.time() - t1

        for k, v in totals.items():
            writer.add_scalar(f"train/{k}", v / steps, epoch)
        writer.add_scalar("train/buffer_size", len(replay_buffer), epoch)
        writer.add_scalar("train/grad_steps", grad_steps, epoch)
        # Average number of times each generated training state has been sampled.
        writer.add_scalar("train/replay_ratio", samples_trained / max(samples_added, 1), epoch)
        # Times each game's (shared) label has been trained on, on average.
        writer.add_scalar("train/samples_per_game", samples_trained / max(games_added, 1), epoch)

        # Overfitting check: held-out games vs. an equal-size sample of training
        # states, both in eval mode (the train/* losses above include dropout).
        if len(val_buffer) > 0:
            model.eval()
            val_losses = evaluate_losses(
                model, val_buffer, args.batch_size, args.hp_loss_weight,
                args.fight_progress_loss_weight, args.combat_loss_weight,
                args.search_value_loss_weight, args.progress_weight, args.combine_combat_value, device,
                args.policy_loss_weight)
            train_sample = ReplayBuffer(capacity=len(val_buffer))
            train_sample.add_batch(*replay_buffer.sample(len(val_buffer)))
            train_eval_losses = evaluate_losses(
                model, train_sample, args.batch_size, args.hp_loss_weight,
                args.fight_progress_loss_weight, args.combat_loss_weight,
                args.search_value_loss_weight, args.progress_weight, args.combine_combat_value, device,
                args.policy_loss_weight)
            for k, v in val_losses.items():
                writer.add_scalar(f"val/{k}", v, epoch)
            for k, v in train_eval_losses.items():
                writer.add_scalar(f"train_eval/{k}", v, epoch)
            writer.add_scalar(
                "val/generalization_gap", val_losses["loss"] - train_eval_losses["loss"], epoch)
        writer.add_scalar("timing/selfplay_s", selfplay_time, epoch)
        writer.add_scalar("timing/train_s", train_time, epoch)
        writer.add_scalar("train/trajectory_states", len(states), epoch)

        print(f"Epoch {epoch}: {len(states)} states, loss={avg_loss:.4f}, "
              f"buffer={len(replay_buffer)}, selfplay={selfplay_time:.1f}s, train={train_time:.1f}s"
              + (f", policy_top1={totals['policy_top1'] / steps:.3f}" if "policy_top1" in totals else ""))

        # Checkpoint every 10 epochs
        if (epoch + 1) % 10 == 0:
            path = os.path.join(checkpoint_dir, f"model_epoch{epoch+1}.pt")
            torch.save({
                "config": config,
                "state_dict": model.state_dict(),
                "optimizer": optimizer.state_dict(),
                "epoch": epoch + 1,
                "boss_hp_scales": [c.scale for c in curricula],
            }, path)
            print(f"  Saved checkpoint: {path}")

    writer.close()


if __name__ == "__main__":
    main()
