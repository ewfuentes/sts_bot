"""Tests for the search's leaf evaluator (run utility combined with the combat readout)."""

import random

import sts_simulator as sts
import torch
from sts_simulator import MctsWorker

from training.model import MAX_FLOOR, StateEncoder, StateEncoderConfig
from training.search_value import LeafEvaluator

PW = 0.5


def _model() -> StateEncoder:
    torch.manual_seed(0)
    model = StateEncoder(StateEncoderConfig(model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
                                               card_ids=sts.all_card_ids()))
    model.eval()
    return model


def _run_states(combat_only: bool = False) -> list:
    """States from a few short random-valued games (full screen stacks)."""
    worker = MctsWorker(num_games=4, num_roots=1, exploration_constant=1.41, seed=5,
                        combat_only=combat_only, encounter="BoardGame:2 Louse", value_head="outcome")
    rng = random.Random(0)
    while worker.active_game_count() > 0:
        for _ in range(3):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([rng.random() for _ in leaves])
        worker.step_games()
    states, _, _ = worker.get_training_data()
    return states


def _expected(model, state) -> float:
    """The combined value, recomputed from the heads without the cache."""
    with torch.no_grad():
        out = model([state])
        max_hp = state.max_hp
        p = out.combat_hp_logits[0, :max_hp + 1].softmax(0)
        floor = min(state.floor, MAX_FLOOR)
        death = PW * (floor + out.fight_progress_logits[0, floor].sigmoid()) / (MAX_FLOOR + 1)
        post = [state.post_combat(h) for h in range(1, max_hp + 1)]
        v = [1.0 if ps.victory else model([ps]).value(PW).item() for ps in post]
        return (p[0] * death + (p[1:] * torch.tensor(v)).sum()).item()


def test_out_of_combat_leaves_get_the_run_utility():
    model = _model()
    states = [s for s in _run_states() if not s.in_combat][:8]
    with torch.no_grad():
        expected = model(states).value(PW)
    assert torch.allclose(LeafEvaluator(model, PW)(states), expected)


def test_in_combat_leaves_combine_end_hp_with_post_combat_run_values():
    model = _model()
    fighting = [s for s in _run_states() if s.in_combat][:6]
    assert fighting
    got = LeafEvaluator(model, PW)(fighting)
    for s, v in zip(fighting, got.tolist()):
        assert abs(v - _expected(model, s)) < 1e-5


def test_combining_can_be_turned_off():
    model = _model()
    fighting = [s for s in _run_states() if s.in_combat][:4]
    with torch.no_grad():
        expected = model(fighting).value(PW)
    assert torch.allclose(LeafEvaluator(model, PW, combine_combat=False)(fighting), expected)


def test_post_combat_values_are_cached_per_fight():
    model = _model()
    fighting = [s for s in _run_states() if s.in_combat]
    evaluator = LeafEvaluator(model, PW)
    evaluator(fighting)
    keys = {s.post_combat_key() for s in fighting}
    assert set(evaluator._post_combat_values) == keys
    # Fewer cached fights than leaves: states of one fight share an entry.
    assert len(keys) < len(fighting)


def test_winning_the_last_fight_is_worth_a_win():
    # Combat-only game: nothing is left after the fight, so surviving is a win.
    model = _model()
    state = next(s for s in _run_states(combat_only=True) if s.in_combat)
    assert state.post_combat(1).victory is True
    with torch.no_grad():
        out = model([state])
    p = out.combat_hp_logits[0, :state.max_hp + 1].softmax(0)
    death = PW * (state.floor + out.fight_progress_logits[0, state.floor].sigmoid()) / (MAX_FLOOR + 1)
    expected = p[0] * death + p[1:].sum()
    assert abs(LeafEvaluator(model, PW)([state]).item() - expected.item()) < 1e-5


def test_training_leaf_values_match_the_search_and_train_the_combat_head():
    from training.train import predicted_leaf_values
    model = _model()
    states = _run_states()[:16]
    assert any(s.in_combat for s in states) and not all(s.in_combat for s in states)

    # Same weights and mode: exactly the search's leaf values. (Train mode differs
    # slightly even without dropout: eval mode uses PyTorch's fused fast path.)
    with torch.no_grad():
        values = predicted_leaf_values(model, model(states), states, PW, combine_combat=True)
    assert torch.equal(values, LeafEvaluator(model, PW)(states))

    # In a training step: train mode is restored, and the end-HP head gets a gradient.
    model.train()
    values = predicted_leaf_values(model, model(states), states, PW, combine_combat=True)
    assert model.training, "should restore train mode after the post-combat pass"
    values.sum().backward()
    grad = sum(p.grad.abs().sum() for p in model.combat_hp_head.parameters() if p.grad is not None)
    assert grad > 0, "the combat end-HP head should get a gradient"
