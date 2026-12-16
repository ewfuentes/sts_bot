"""Runs that end after Act 2 or 3: labels, leaf values, curriculum and limits."""

import json
import random

import sts_simulator as sts
import torch
from sts_simulator import MctsWorker

from training.model import StateEncoder, StateEncoderConfig, win_class
from training.train import BossCurriculum, act_stats, compute_losses, compute_targets, predicted_leaf_values, stats_at_scale

PW = 0.5


def _config(final_act: int) -> StateEncoderConfig:
    return StateEncoderConfig(model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
                              policy_head=True, final_act=final_act)


def _model(final_act: int, seed: int = 0) -> StateEncoder:
    torch.manual_seed(seed)
    return StateEncoder(_config(final_act)).eval()


def _play(worker: MctsWorker) -> None:
    rng = random.Random(0)
    while worker.active_game_count() > 0:
        for _ in range(3):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([rng.random() for _ in leaves])
        worker.step_games()


def test_a_three_act_training_step_runs():
    worker = MctsWorker(num_games=4, num_roots=1, exploration_constant=1.41, seed=5,
                        combat_only=False, value_head="outcome", final_act=3)
    _play(worker)
    states, actions, results = worker.get_training_data()
    targets = compute_targets(states, actions, results, worker.get_search_values(),
                              worker.get_policy_targets(), final_act=3)
    model = _model(3).train()
    batch, batch_targets = states[:32], targets[:32]
    out = model(batch)
    assert out.outcome_logits.shape[1] == win_class(3) + 1 == 36
    leaves = predicted_leaf_values(model, out, batch, PW, True)
    assert ((0 <= leaves) & (leaves <= 1)).all()
    losses = compute_losses(out, batch_targets, 0.25, 1.0, 1.0, 1.0, leaves, model.device, 1.0)
    losses["loss"].backward()
    assert all(torch.isfinite(v) for v in losses.values())


def test_later_acts_have_their_own_outcome_classes():
    class S:
        in_combat, hp, floor = False, 5, 20
    result = {"victory": False, "floor": 20, "hp": 5, "max_hp": 8, "fight_progress": 0.5}
    (target,) = compute_targets([S()], [None], [result], final_act=3)
    assert target.outcome_class == 20
    won = dict(result, victory=True, floor=34)
    assert compute_targets([S()], [None], [won], final_act=3)[0].outcome_class == win_class(3)


def test_act_stats_and_curriculum_count_bosses_beaten():
    floors = [5, 13, 14, 24, 30, 34]
    results = [{"victory": False, "floor": f, "boss_hp_scales": [1.0] * 3} for f in floors]
    results.append({"victory": True, "floor": 34, "boss_hp_scales": [1.0] * 3})
    assert act_stats(results, 3) == [(6, 5), (4, 3), (2, 1)]
    assert stats_at_scale(results, 1.0) == (5, 7)
    # Later acts are judged on the games that reach their boss.
    assert stats_at_scale(results, 1.0, act=2) == (3, 4)


def _games(floor: int, count: int, act2_scale: float) -> list[dict]:
    return [{"victory": False, "floor": floor, "boss_hp_scales": [1.0, act2_scale, 0.2]}] * count


def test_each_act_steps_up_on_its_own_boss():
    act2 = BossCurriculum(start=0.2, step=0.1, win_rate_threshold=0.3, act=2)
    # Games that never reach the Act 2 boss say nothing about it.
    assert act2.update_from_results(_games(13, 200, 0.2), min_games=10) == (False, 0, 0)
    # Boss fights add up over epochs until there are enough to judge.
    assert act2.update_from_results(_games(24, 4, 0.2) + _games(25, 2, 0.2), 10) == (False, 2, 6)
    assert act2.update_from_results(_games(24, 2, 0.2) + _games(30, 2, 0.2), 10) == (True, 4, 10)
    assert act2.scale == 0.3
    # Games still running at the old scale don't count toward the new one.
    assert act2.update_from_results(_games(30, 50, 0.2), 10) == (False, 0, 0)
    # A failed check starts over rather than averaging in old, weaker play.
    assert act2.update_from_results(_games(24, 10, 0.3), 10) == (False, 0, 10)
    assert act2.update_from_results(_games(30, 10, 0.3), 10) == (True, 10, 10)


def test_boss_hp_scale_can_be_set_per_act():
    worker = MctsWorker(num_games=1, num_roots=1, exploration_constant=1.41, seed=1, combat_only=False,
                        value_head="outcome", final_act=3, boss_hp_scale=[0.25, 0.5, 0.75])
    worker.set_boss_hp_scale([0.5, 0.25])
    worker.start_games(1)
    scales = [json.loads(s["state"].to_json())["boss_hp_scales"] for s in worker.root_stats()]
    assert scales == [[0.25, 0.5, 0.75, 1.0], [0.5, 0.25, 1.0, 1.0]]


def test_step_limit_per_floor_counts_as_a_loss_on_that_floor():
    worker = MctsWorker(num_games=4, num_roots=1, exploration_constant=1.41, seed=5,
                        combat_only=False, value_head="outcome", final_act=3)
    worker.set_max_steps_per_floor(4)
    _play(worker)
    states, _, results = worker.get_training_data()
    assert any(r["timed_out"] for r in results)
    start = 0
    for r in results:
        floors = [s.floor for s in states[start:start + r["num_steps"]]]
        start += r["num_steps"]
        assert max(floors.count(f) for f in set(floors)) <= 6

