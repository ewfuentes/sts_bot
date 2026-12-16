"""Tests for continuous self-play refill, take_finished_games, boss_hp_scale, and replay ratio."""

import json
import math

import pytest
import torch
from sts_simulator import MctsWorker

from training.train import (
    BossCurriculum, compute_targets, format_epoch_game_stats, self_play_epoch,
    stats_at_scale, train_steps_for_epoch,
)


class _ConstEvaluator:
    """Deterministic stand-in for LeafEvaluator: constant leaf value and optional uniform priors."""

    def __init__(self, value: float = 0.5, with_priors: bool = False):
        self.value = value
        self.with_priors = with_priors

    def evaluate(self, states: list):
        values = torch.full((len(states),), self.value, dtype=torch.float32)
        if not self.with_priors:
            return values, None
        priors = []
        for s in states:
            n = len(json.loads(s.available_actions_json()))
            priors.append([1.0 / n] * n)
        return values, priors


def _assert_aligned(states, actions, results, search_values, policy_targets):
    assert len(states) == len(actions) == len(search_values) == len(policy_targets)
    assert sum(a is None for a in actions) == len(results)
    assert [sv is None for sv in search_values] == [a is None for a in actions]
    assert [pt is None for pt in policy_targets] == [a is None for a in actions]

    # Every trajectory ends at a None action and its length matches num_steps.
    start = 0
    for r in results:
        end = actions.index(None, start)
        assert end - start + 1 == r["num_steps"]
        start = end + 1
    assert start == len(actions)

    # compute_targets accepts the returned 5-tuple without error.
    targets = compute_targets(states, actions, results, search_values, policy_targets)
    assert len(targets) == len(states)


def test_refill_keeps_concurrency_full_until_budget_runs_out():
    concurrent = 4
    total_budget = 10
    worker = MctsWorker(
        num_games=concurrent, num_roots=1, exploration_constant=1.41, seed=7,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    evaluator = _ConstEvaluator(0.5)
    remaining_budget = total_budget - concurrent
    active_before_step = []

    while worker.active_game_count() > 0 or remaining_budget > 0:
        need = min(concurrent - worker.active_game_count(), remaining_budget)
        if need > 0:
            worker.start_games(need)
            remaining_budget -= need
        active_before_step.append((worker.active_game_count(), remaining_budget))
        for _ in range(10):
            leaves = worker.select_leaves()
            if leaves:
                values, priors = evaluator.evaluate(leaves)
                worker.backprop(values.cpu().tolist(), priors)
        worker.step_games()

    # While budget remained, every step ran at full concurrency.
    for active, rem in active_before_step:
        if rem > 0:
            assert active == concurrent
    assert worker.games_started() == total_budget
    assert worker.active_game_count() == 0
    assert worker.finished_game_count() == total_budget

    states, actions, results, search_values, policy_targets = worker.take_finished_games()
    assert len(results) == total_budget
    _assert_aligned(states, actions, results, search_values, policy_targets)
    # Taking again yields nothing: every game comes out exactly once.
    assert worker.take_finished_games() == ([], [], [], [], [])
    assert worker.finished_game_count() == 0


def test_take_finished_games_across_epochs_returns_each_game_once():
    concurrent = 4
    games_per_epoch = 3
    total_budget = 10
    worker = MctsWorker(
        num_games=concurrent, num_roots=1, exploration_constant=1.41, seed=11,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    evaluator = _ConstEvaluator(0.5)

    all_results = []
    all_actions_by_game = []
    remaining_starts = total_budget - concurrent
    while len(all_results) < total_budget:
        started_before = worker.games_started()
        states, actions, results, search_values, policy_targets = self_play_epoch(
            worker, evaluator, num_iterations_per_step=10, num_games=games_per_epoch,
            concurrent_games=concurrent, max_starts=remaining_starts,
        )
        remaining_starts -= worker.games_started() - started_before
        _assert_aligned(states, actions, results, search_values, policy_targets)
        assert worker.finished_game_count() == 0
        all_results.extend(results)

        start = 0
        for r in results:
            end = actions.index(None, start)
            all_actions_by_game.append(actions[start:end + 1])
            start = end + 1

    assert len(all_results) == total_budget
    assert worker.games_started() == total_budget
    assert worker.active_game_count() == 0
    assert len(all_actions_by_game) == total_budget


def test_refill_is_reproducible_and_uses_seed_plus_k():
    def run_refill(use_priors: bool, dirichlet_epsilon: float):
        worker = MctsWorker(
            num_games=3, num_roots=1, exploration_constant=1.41, seed=100,
            combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
            use_priors=use_priors, dirichlet_alpha=0.3, dirichlet_epsilon=dirichlet_epsilon,
        )
        ev = _ConstEvaluator(0.5, with_priors=use_priors)
        chunks = []
        remaining = 5  # 3 initial + 5 refilled = 8 total
        for _ in range(3):
            started_before = worker.games_started()
            _, actions, results, sv, pt = self_play_epoch(
                worker, ev, num_iterations_per_step=10, num_games=3,
                concurrent_games=3, max_starts=remaining,
            )
            remaining -= worker.games_started() - started_before
            chunks.append((actions, results, sv, pt))
        return chunks

    assert run_refill(False, 0.0) == run_refill(False, 0.0)
    assert run_refill(True, 0.25) == run_refill(True, 0.25)

    # Game k started via start_games gets seed = base_seed + k: verify against a
    # standalone 1-game worker with that exact seed.
    base_seed = 42
    worker = MctsWorker(
        num_games=2, num_roots=1, exploration_constant=1.41, seed=base_seed,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    ev = _ConstEvaluator(0.5)
    # Finish initial 2 games, drain them, then start game k=2.
    self_play_epoch(worker, ev, num_iterations_per_step=10, num_games=2)
    worker.take_finished_games()
    worker.start_games(1)
    assert worker.games_started() == 3
    while worker.active_game_count() > 0:
        for _ in range(10):
            leaves = worker.select_leaves()
            if leaves:
                values, _ = ev.evaluate(leaves)
                worker.backprop(values.cpu().tolist())
        worker.step_games()
    _, refilled_actions, refilled_results, refilled_sv, refilled_pt = worker.take_finished_games()

    standalone = MctsWorker(
        num_games=1, num_roots=1, exploration_constant=1.41, seed=base_seed + 2,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    _, solo_actions, solo_results, solo_sv, solo_pt = self_play_epoch(
        standalone, ev, num_iterations_per_step=10, num_games=1,
    )
    assert (refilled_actions, refilled_results, refilled_sv, refilled_pt) == (
        solo_actions, solo_results, solo_sv, solo_pt
    )


def test_unfinished_games_continue_with_new_evaluator_values():
    worker = MctsWorker(
        num_games=4, num_roots=1, exploration_constant=1.41, seed=5,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    ev_low = _ConstEvaluator(0.2)
    # Run until at least 1 game finishes, leaving others in progress.
    while worker.finished_game_count() == 0:
        for _ in range(6):
            leaves = worker.select_leaves()
            if leaves:
                values, _ = ev_low.evaluate(leaves)
                worker.backprop(values.cpu().tolist())
        worker.step_games()

    still_active = worker.active_game_count()
    assert still_active > 0
    _, _, first_results, _, _ = worker.take_finished_games()
    assert len(first_results) == 4 - still_active
    assert worker.active_game_count() == still_active

    # Finish the carried-over games with a higher evaluator value.
    ev_high = _ConstEvaluator(0.8)
    while worker.active_game_count() > 0:
        for _ in range(6):
            leaves = worker.select_leaves()
            if leaves:
                values, _ = ev_high.evaluate(leaves)
                worker.backprop(values.cpu().tolist())
        worker.step_games()

    states, actions, second_results, sv, pt = worker.take_finished_games()
    assert len(second_results) == still_active
    _assert_aligned(states, actions, second_results, sv, pt)
    # Later steps of carried-over games were searched with 0.8 (unless terminal).
    assert any(v is not None and abs(v - 0.8) < 1e-6 for v in sv)


def test_set_boss_hp_scale_applies_to_newly_started_games():
    worker = MctsWorker(
        num_games=2, num_roots=1, exploration_constant=1.41, seed=1,
        combat_only=False, value_head="outcome", boss_hp_scale=0.3,
    )
    worker.set_boss_hp_scale(0.8)
    worker.start_games(2)
    scales = [json.loads(s["state"].to_json())["boss_hp_scales"] for s in worker.root_stats()]
    assert [x for scale in scales for x in scale] == pytest.approx([0.3] * 8 + [0.8] * 8)

    for bad in [0.0, -0.5, float("nan"), float("inf")]:
        with pytest.raises(ValueError, match="boss_hp_scale"):
            worker.set_boss_hp_scale(bad)


def test_max_steps_is_counted_per_game():
    # With max_steps=3, a game times out on its 4th step (turn == 3).
    # A game started after 2 worker steps must still get its own full budget.
    worker = MctsWorker(
        num_games=2, num_roots=1, exploration_constant=1.41, seed=1,
        combat_only=False, max_steps=3, value_head="outcome",
    )
    ev = _ConstEvaluator(0.5)

    def one_step():
        for _ in range(4):
            leaves = worker.select_leaves()
            if leaves:
                values, _ = ev.evaluate(leaves)
                worker.backprop(values.cpu().tolist())
        worker.step_games()

    one_step()
    one_step()
    assert worker.active_game_count() == 2
    # Start a third game at worker step 2.
    worker.start_games(1)
    assert worker.active_game_count() == 3

    one_step()
    one_step()
    # Games 0 and 1 hit max_steps on step 4; game 2 has only taken 2 steps.
    assert worker.finished_game_count() == 2
    assert worker.active_game_count() == 1
    _, _, first_results, _, _ = worker.take_finished_games()
    assert all(r["timed_out"] for r in first_results)

    one_step()
    assert worker.active_game_count() == 1
    one_step()
    assert worker.active_game_count() == 0
    assert worker.finished_game_count() == 1
    _, _, late_results, _, _ = worker.take_finished_games()
    assert late_results[0]["timed_out"]
    assert late_results[0]["num_steps"] == first_results[0]["num_steps"]


def test_defaults_reproduce_single_batch_behavior():
    def run_single_batch(use_epoch_helper: bool):
        worker = MctsWorker(
            num_games=4, num_roots=1, exploration_constant=1.41, seed=9,
            combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
        )
        ev = _ConstEvaluator(0.5)
        if use_epoch_helper:
            _, actions, results, sv, pt = self_play_epoch(
                worker, ev, num_iterations_per_step=10, num_games=4,
            )
            assert worker.active_game_count() == 0
            assert worker.games_started() == 4
            return actions, results, sv, pt
        while worker.active_game_count() > 0:
            for _ in range(10):
                leaves = worker.select_leaves()
                if leaves:
                    values, _ = ev.evaluate(leaves)
                    worker.backprop(values.cpu().tolist())
            worker.step_games()
        _, actions, results = worker.get_training_data()
        return actions, results, worker.get_search_values(), worker.get_policy_targets()

    assert run_single_batch(True) == run_single_batch(False)


def test_start_games_guards_pending_leaves_and_from_states():
    worker = MctsWorker(
        num_games=2, num_roots=1, exploration_constant=1.41, seed=1,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
    )
    leaves = worker.select_leaves()
    assert leaves
    with pytest.raises(ValueError, match="pending"):
        worker.start_games(1)
    worker.backprop([0.5] * len(leaves))
    worker.start_games(1)
    assert worker.active_game_count() == 3

    from_states_worker = MctsWorker.from_states(
        [leaves[0]], num_roots=1, exploration_constant=1.41, seed=10, value_head="outcome",
    )
    with pytest.raises(ValueError, match="from_states"):
        from_states_worker.start_games(1)
    with pytest.raises(ValueError, match="from_states"):
        from_states_worker.set_boss_hp_scale(0.5)


def test_train_steps_for_epoch_scales_with_replay_ratio():
    # Default (no replay ratio) keeps fixed train_steps_per_epoch.
    assert train_steps_for_epoch(1000, 256, 100, None) == 100
    assert train_steps_for_epoch(0, 256, 100, None) == 100
    # With replay_ratio, steps = ceil(new_kept_states * ratio / batch_size).
    assert train_steps_for_epoch(256, 256, 100, 4.0) == 4
    assert train_steps_for_epoch(257, 256, 100, 4.0) == math.ceil(257 * 4.0 / 256)
    assert train_steps_for_epoch(0, 256, 100, 4.0) == 0


def test_finished_results_record_each_games_boss_hp_scale():
    worker = MctsWorker(
        num_games=2, num_roots=1, exploration_constant=1.41, seed=1,
        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
        boss_hp_scale=0.3,
    )
    worker.set_boss_hp_scale(0.8)
    worker.start_games(2)
    ev = _ConstEvaluator(0.5)
    while worker.active_game_count() > 0:
        for _ in range(6):
            leaves = worker.select_leaves()
            if leaves:
                values, _ = ev.evaluate(leaves)
                worker.backprop(values.cpu().tolist())
        worker.step_games()
    _, _, results, _, _ = worker.take_finished_games()
    assert [r["boss_hp_scales"][0] for r in results] == pytest.approx([0.3, 0.3, 0.8, 0.8])


def test_curriculum_ignores_older_scale_games_and_respects_min_games():
    cur = BossCurriculum(start=0.3, step=0.1, win_rate_threshold=0.3)
    # Represent f32 rounding of 0.3 as returned from Rust.
    scale_03_f32 = float(torch.tensor(0.3, dtype=torch.float32).item())
    old_wins = [{"victory": True, "floor": 13, "boss_hp_scales": [0.2]}] * 100

    # Zero games at current scale: old wins cannot advance curriculum.
    assert cur.update_from_results(old_wins, min_games=10) == (False, 0, 0)
    assert cur.scale == 0.3

    # Too few games at current scale (even at 100% win rate): wait for min_games.
    few_new_wins = old_wins + [{"victory": True, "floor": 13, "boss_hp_scales": [scale_03_f32]}] * 5
    assert cur.update_from_results(few_new_wins, min_games=10) == (False, 5, 5)
    assert cur.scale == 0.3

    # Enough games at current scale, but losing at current scale despite old wins: don't advance.
    new_losses = old_wins + [{"victory": False, "floor": 13, "boss_hp_scales": [scale_03_f32]}] * 10
    assert cur.update_from_results(new_losses, min_games=10) == (False, 0, 10)
    assert cur.scale == 0.3

    # Enough games at current scale reaching threshold: advance once.
    mixed = (
        old_wins
        + [{"victory": True, "floor": 13, "boss_hp_scales": [scale_03_f32]}] * 3
        + [{"victory": False, "floor": 13, "boss_hp_scales": [scale_03_f32]}] * 7
    )
    assert stats_at_scale(mixed, 0.3) == (3, 10)
    assert cur.update_from_results(mixed, min_games=10) == (True, 3, 10)
    assert cur.scale == 0.4


def test_format_epoch_game_stats_shows_each_acts_boss():
    results = [
        {"victory": True, "floor": 24, "timed_out": False, "boss_hp_scales": [0.5, 0.2]},
        {"victory": False, "floor": 24, "timed_out": True, "boss_hp_scales": [0.4, 0.2]},
        {"victory": False, "floor": 9, "timed_out": False, "boss_hp_scales": [0.5, 0.2]},
    ]
    assert format_epoch_game_stats(results, [0.5, 0.2]) == (
        "  games=3, wins=1/3, timed_out=1, avg_floor=19.0, floors=[24, 24, 9]\n"
        "  act 1 boss: beaten 2/2 reached, boss_hp_scale=0.5 (at this scale: 1/2)\n"
        "  act 2 boss: beaten 1/2 reached, boss_hp_scale=0.2 (at this scale: 1/2)"
    )
