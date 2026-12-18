"""The outcome head only covers floors a run can still end on, and runs can start from a
checkpoint."""

import random

import pytest
import torch
from sts_simulator import MctsWorker

from training.model import ModelOutput, StateEncoder, StateEncoderConfig, utility, win_class
from training.train import (
    checkpoint_config, compute_losses, compute_targets, parse_boss_hp_scales,
)

PW = 0.5


def _output(logits: torch.Tensor, lowest: list[int], final_act: int = 1) -> ModelOutput:
    wins = win_class(final_act)
    return ModelOutput(outcome_logits=logits, fight_progress_logits=torch.zeros(logits.shape[0], wins),
                       final_act=final_act, min_outcome_floor=torch.tensor(lowest))


def test_floors_below_min_outcome_floor_get_no_probability():
    logits = torch.zeros(2, win_class(1) + 1)
    out = _output(logits, [0, 5])
    probs = out.reachable_outcome_logits().softmax(-1)
    assert torch.allclose(probs[0], torch.full_like(probs[0], 1 / logits.shape[1]))
    assert probs[1, :5].sum() == 0
    assert torch.allclose(probs[1, 5:], torch.full_like(probs[1, 5:], 1 / (logits.shape[1] - 5)))
    # Dropping the low floors can only raise the value.
    assert out.value(PW)[1] > utility(logits, out.fight_progress_logits, PW)[1]


def test_past_every_loss_floor_only_the_win_is_left():
    out = _output(torch.randn(1, win_class(1) + 1), [win_class(1)])
    assert out.p_win().item() == pytest.approx(1.0)
    assert out.value(PW).item() == pytest.approx(1.0)


def test_a_target_below_the_floor_is_left_unmasked_and_counted():
    logits = torch.zeros(1, win_class(1) + 1)
    allowed = _output(logits, [5]).reachable_outcome_logits(allow=torch.tensor([3]))
    assert torch.isfinite(allowed[0, 3:]).all() and not torch.isfinite(allowed[0, :3]).any()


def _config(final_act: int = 3) -> StateEncoderConfig:
    return StateEncoderConfig(model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
                              policy_head=True, final_act=final_act)


def test_the_model_reads_each_states_floor_and_no_target_falls_below_it():
    worker = MctsWorker(num_games=4, num_roots=1, exploration_constant=1.41, seed=11,
                        combat_only=False, value_head="outcome", final_act=3)
    rng = random.Random(0)
    while worker.active_game_count() > 0:
        for _ in range(3):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([rng.random() for _ in leaves])
        worker.step_games()
    states, actions, results = worker.get_training_data()
    targets = compute_targets(states, actions, results, worker.get_search_values(),
                              worker.get_policy_targets(), final_act=3)
    torch.manual_seed(0)
    model = StateEncoder(_config()).train()
    out = model(states[:256])
    assert out.min_outcome_floor.tolist() == [min(s.min_outcome_floor, win_class(3)) for s in states[:256]]
    # Out of a fight room's fight the floor is ruled out: the rule kicks in somewhere.
    assert any(s.min_outcome_floor > s.progress_floor for s in states)
    losses = compute_losses(out, targets[:256], 0.25, 1.0, 1.0, 0.0, out.value(PW), model.device, 1.0)
    assert losses["unreachable_target_rate"].item() == 0.0
    assert torch.isfinite(losses["loss"])
    losses["loss"].backward()


def test_a_checkpoint_keeps_its_own_model_size_but_not_a_different_game():
    saved = _config()
    asked = StateEncoderConfig(model_dim=256, num_heads=8, num_layers=6, value_head="outcome",
                               policy_head=True, final_act=3)
    assert checkpoint_config(saved, asked) == saved
    with pytest.raises(ValueError, match="final_act"):
        checkpoint_config(saved, _config(final_act=2))


def test_boss_hp_scales_need_one_multiplier_per_act():
    assert parse_boss_hp_scales("1.0,1,0.9", 3) == [1.0, 1.0, 0.9]
    for bad in ("1.0,0.9", "1.0,1.0,1.5", "1.0,1.0,0"):
        with pytest.raises(ValueError):
            parse_boss_hp_scales(bad, 3)
