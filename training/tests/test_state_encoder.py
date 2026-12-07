"""Tests for StateEncoder."""

import json
import pytest
import torch
from sts_simulator import GameState
from training.model import (
    HP_CLASSES, MAX_FLOOR, NUM_OUTCOMES, WIN_CLASS,
    StateEncoder, StateEncoderConfig, outcome_class, utility,
)
from training.train import compute_targets


def make_combat_state(**overrides) -> GameState:
    """Create a combat GameState. Override any top-level or screen fields."""
    state = {
        "hp": 6, "max_hp": 8, "gold": 15, "floor": 3, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": False},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": False},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": False},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": False},
            {"id": "BGBash", "name": "Bash", "cost": 2, "type": "ATTACK", "upgraded": False},
        ],
        "relics": [
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
        ],
        "potions": [None, None],
        "screen": {
            "type": "combat",
            "encounter": "BoardGame:Jaw Worm (Easy)",
        },
    }
    state.update(overrides)
    return GameState.from_json(json.dumps(state))


def make_map_state(**overrides) -> GameState:
    """Create a map GameState."""
    state = {
        "hp": 7, "max_hp": 8, "gold": 30, "floor": 2, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": False},
        ],
        "relics": [],
        "potions": [None, None],
        "screen": {
            "type": "map",
            "current_node": 0,
            "available_nodes": [
                {"label": "Monster (3,0)", "kind": "monster", "node_index": 1},
            ],
        },
    }
    state.update(overrides)
    return GameState.from_json(json.dumps(state))


def _check_output(out):
    assert out.outcome_logits.shape == (2, NUM_OUTCOMES)
    assert out.hp_logits.shape == (2, HP_CLASSES)
    u = utility(out.outcome_logits, 0.5)
    assert u.shape == (2,)
    assert ((u >= 0) & (u <= 1)).all()


def _outcome_model() -> StateEncoder:
    return StateEncoder(StateEncoderConfig(model_dim=32, num_heads=4, num_layers=2, value_head="outcome"))


def test_forward_combat():
    _check_output(_outcome_model()([make_combat_state(), make_combat_state(hp=3)]))


def test_forward_map():
    _check_output(_outcome_model()([make_map_state(), make_map_state(gold=50)]))


def test_forward_mixed():
    _check_output(_outcome_model()([make_combat_state(), make_map_state()]))


def test_gaussian_head_is_default_and_legacy_compatible():
    # Configs saved before value_head existed must still build the legacy head,
    # with the same parameter names so old state dicts load.
    config = StateEncoderConfig(model_dim=32, num_heads=4, num_layers=2)
    assert config.value_head == "gaussian"
    model = StateEncoder(config)
    assert "value_head.2.weight" in model.state_dict()
    out = model([make_combat_state(), make_map_state()])
    assert out.mean.shape == (2,)
    assert out.log_var.shape == (2,)
    assert out.outcome_logits is None
    assert out.p_win() is None
    assert torch.equal(out.value(0.5), out.mean)


def test_unknown_value_head_rejected():
    with pytest.raises(ValueError):
        StateEncoder(StateEncoderConfig(model_dim=32, num_heads=4, num_layers=2, value_head="nope"))


def _one_hot_logits(cls: int) -> torch.Tensor:
    logits = torch.full((1, NUM_OUTCOMES), -1e9)
    logits[0, cls] = 0.0
    return logits


def test_outcome_class():
    assert outcome_class(True, MAX_FLOOR) == WIN_CLASS
    assert outcome_class(False, 5) == 5
    assert outcome_class(False, MAX_FLOOR + 3) == MAX_FLOOR


def test_utility_matches_rust_formula():
    # Win = 1, loss on floor f = progress_weight * f / MAX_FLOOR.
    pw = 0.5
    assert utility(_one_hot_logits(WIN_CLASS), pw).item() == pytest.approx(1.0)
    assert utility(_one_hot_logits(MAX_FLOOR), pw).item() == pytest.approx(0.5)
    assert utility(_one_hot_logits(0), pw).item() == pytest.approx(0.0)
    assert utility(_one_hot_logits(6), pw).item() == pytest.approx(pw * 6 / MAX_FLOOR)
    # Pure win-probability utility ignores progress.
    assert utility(_one_hot_logits(MAX_FLOOR), 0.0).item() == pytest.approx(0.0)


def test_compute_targets_hp_at_floor_end():
    # Game 1: floor 1 at hp 8 -> 6, floor 2 at hp 5 -> dies (hp 0).
    # Game 2: floor 1 at hp 7, wins on floor 13 with hp 4.
    floors_hps = [(1, 8), (1, 6), (2, 5), (2, 0), (1, 7), (13, 4)]
    states = [make_map_state(floor=f, hp=h) for f, h in floors_hps]
    actions = ["a", "a", "a", None, "a", None]
    results = [
        {"victory": False, "floor": 2, "hp": 0, "max_hp": 8},
        {"victory": True, "floor": 13, "hp": 4, "max_hp": 8},
    ]
    targets = compute_targets(states, actions, results)
    assert [t.outcome_class for t in targets] == [2, 2, 2, 2, WIN_CLASS, WIN_CLASS]
    assert [t.hp_at_floor_end for t in targets] == [6, 6, 0, 0, 7, 4]
    assert [t.legacy_value for t in targets] == [2.0] * 4 + [13.5] * 2
