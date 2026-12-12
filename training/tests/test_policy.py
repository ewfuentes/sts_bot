"""Tests for the policy head: action features, pointer gathering, targets, and loss."""

import json

import pytest
import sts_simulator as sts
import torch
from sts_simulator import MctsWorker

from training.model import COMBAT_READOUT, NUM_READOUTS, StateEncoder, StateEncoderConfig
from training.train import compute_losses, compute_targets, policy_losses


def _policy_model(**overrides) -> StateEncoder:
    torch.manual_seed(0)
    config = dict(model_dim=32, num_heads=2, num_layers=1, value_head="outcome", policy_head=True,
                  card_ids=sts.all_card_ids())
    config.update(overrides)
    return StateEncoder(StateEncoderConfig(**config))


def _play_games(num_games: int = 4, encounter: str = "BoardGame:2 Louse", iterations: int = 30):
    """Combat games searched with a constant leaf value. Returns the worker after
    all games finish."""
    worker = MctsWorker(num_games=num_games, num_roots=1, exploration_constant=1.41, seed=3,
                        combat_only=True, encounter=encounter, value_head="outcome")
    while worker.active_game_count() > 0:
        for _ in range(iterations):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([0.5] * len(leaves))
        worker.step_games()
    return worker


def _token_data(states: list):
    """TokenData with action_features unflattened to (batch, max_actions, 6) lists."""
    td = sts.extract_token_data(states, sts.all_card_ids(), sts.all_monster_ids(),
                                sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids(),
                                with_actions=True)
    max_a = max(td.action_counts)
    flat = td.action_features
    rows = [[flat[(b * max_a + i) * 6:(b * max_a + i + 1) * 6] for i in range(max_a)]
            for b in range(len(states))]
    return td, rows


def _decision_states():
    states, actions, _ = _play_games().get_training_data()
    return [s for s, a in zip(states, actions) if a is not None]


def test_action_features_follow_available_actions():
    states = _decision_states()
    td, features = _token_data(states)
    num_kinds, _, _ = sts.action_vocab_sizes()
    obj = sts.ActionObject
    object_types = {int(o) for o in (obj.NoObject, obj.Card, obj.Potion, obj.Relic, obj.Map, obj.Label)}
    for i, s in enumerate(states):
        actions = json.loads(s.available_actions_json())
        assert td.action_counts[i] == len(actions)
        for a, (kind, obj_type, _, hand, potion, target) in zip(actions, features[i]):
            assert 0 <= kind < num_kinds
            assert obj_type in object_types
            if a["type"] == "play_card":
                assert hand == a["hand_index"] + 1
                assert (target > 0) == (a.get("target_index") is not None)
                assert obj_type == int(obj.NoObject)  # the hand pointer identifies the card
            else:
                assert hand == 0
            assert potion == 0  # no potions in these games
    # Without with_actions nothing is extracted.
    plain = sts.extract_token_data(states, sts.all_card_ids(), sts.all_monster_ids(),
                                   sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids())
    assert set(plain.action_counts) == {0}


def test_target_pointer_counts_only_encoded_monsters():
    # A target's pointer is its position among the monsters the network sees, so
    # once the first louse dies, the second one is the first monster token.
    states = _decision_states()
    td, features = _token_data(states)
    saw_dead_first = False
    for i, s in enumerate(states):
        monsters = json.loads(s.to_json())["screen"]["monsters"]
        encoded = [m["state"] in ("alive", "dead_pending_summon") for m in monsters]
        saw_dead_first |= not encoded[0]
        for a, f in zip(json.loads(s.available_actions_json()), features[i]):
            if a.get("target_index") is not None:
                assert f[5] == sum(encoded[:a["target_index"] + 1])
    assert saw_dead_first


def test_policy_logits_cover_exactly_the_legal_actions():
    from test_state_encoder import make_map_state
    states = _decision_states()[:3] + [make_map_state()]
    out = _policy_model()(states)
    counts = [len(json.loads(s.available_actions_json())) for s in states]
    assert out.policy_logits.shape == (len(states), max(counts))
    for row, n in zip(out.policy_logits, counts):
        assert torch.isfinite(row[:n]).all()
        assert torch.isinf(row[n:]).all()


def test_no_policy_head_by_default():
    model = StateEncoder(StateEncoderConfig(model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
                                               card_ids=sts.all_card_ids()))
    assert model(_decision_states()[:2]).policy_logits is None


class _Capture(torch.nn.Module):
    """Stands in for the policy MLP: records its input, returns a dummy logit."""

    def forward(self, h):
        self.h = h
        return h[..., :1]


def test_policy_reads_the_referenced_tokens():
    # With one-hot encoder outputs (position p -> e_p) and zero kind embeddings,
    # each action's input to the policy MLP is the sum of the one-hot vectors of
    # the tokens it reads, so we can see exactly which ones.
    model = _policy_model(model_dim=256, num_heads=1)
    states = _decision_states()[:1]
    tokens, _, actions, offsets = model.featurize_game_state(states)
    encoded = torch.eye(256)[:NUM_READOUTS + tokens.shape[1]].unsqueeze(0)
    with torch.no_grad():
        model.action_kind_embedding.weight.zero_()
    model.policy_head = _Capture()
    model._policy_logits(encoded, actions, offsets)
    h = model.policy_head.h[0]

    monster_stride = 1 + len(model.monster_scalar_fields)
    for a, row in zip(json.loads(states[0].available_actions_json()), h):
        read = set(row.nonzero().flatten().tolist())
        if a["type"] == "play_card":
            expected = {COMBAT_READOUT, NUM_READOUTS + offsets["piles"] + a["hand_index"]}
            if a.get("target_index") is not None:
                expected.add(NUM_READOUTS + offsets["monsters"] + a["target_index"] * monster_stride)
        else:  # End Turn: its own option token
            index = json.loads(states[0].available_actions_json()).index(a)
            expected = {NUM_READOUTS + offsets["actions"] + index}
        assert read == expected, a


def test_self_play_is_reproducible_from_the_seed():
    # A constant leaf value makes ties in visits and value everywhere, so this
    # checks the tie-break doesn't depend on HashMap iteration order.
    runs = [_play_games(num_games=4, iterations=10) for _ in range(3)]
    data = [(w.get_training_data()[1], w.get_policy_targets()) for w in runs]
    assert data[0] == data[1] == data[2]


def test_policy_targets_are_root_visits_in_action_order():
    worker = _play_games()
    states, actions, results = worker.get_training_data()
    visits = worker.get_policy_targets()
    assert len(visits) == len(states)
    assert [v is None for v in visits] == [a is None for a in actions]
    for s, a, v in zip(states, actions, visits):
        if v is None:
            continue
        legal = json.loads(s.available_actions_json())
        assert len(v) == len(legal)
        # The played action is a most-visited one (ties are broken by value).
        assert v[legal.index(json.loads(a))] == max(v)

    targets = compute_targets(states, actions, results, worker.get_search_values(), visits)
    for t, v in zip(targets, visits):
        if v is None:
            assert t.policy is None
        else:
            assert t.policy == pytest.approx([x / sum(v) for x in v])


def test_policy_loss_trains_toward_the_visit_distribution():
    worker = _play_games(num_games=2)
    states, actions, results = worker.get_training_data()
    targets = compute_targets(states, actions, results, worker.get_search_values(),
                              worker.get_policy_targets())
    model = _policy_model()
    opt = torch.optim.Adam(model.parameters(), lr=3e-3)
    first = None
    for _ in range(150):
        out = model(states)
        losses = compute_losses(out, targets, 0.0, 0.0, 0.0, 0.0, out.value(0.5), torch.device("cpu"),
                                policy_loss_weight=1.0)
        first = first if first is not None else losses["policy_kl"].item()
        opt.zero_grad()
        losses["policy_loss"].backward()
        opt.step()
    final = policy_losses(model(states).policy_logits, targets, torch.device("cpu"))
    assert final["policy_kl"].item() < 0.5 * first
    assert final["policy_top1"].item() > 0.8


def _puct_worker(**kwargs) -> MctsWorker:
    return MctsWorker(num_games=4, num_roots=1, exploration_constant=1.41, seed=3,
                      combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome",
                      use_priors=True, **kwargs)


def _search_step(worker: MctsWorker, iterations: int, prior_of) -> None:
    """`iterations` of search with leaf value 0.5 and priors from `prior_of(state)`."""
    for _ in range(iterations):
        leaves = worker.select_leaves()
        if leaves:
            worker.backprop([0.5] * len(leaves), [prior_of(s) for s in leaves])


def _first_action_prior(state) -> list[float]:
    n = len(json.loads(state.available_actions_json()))
    return [1.0] + [0.0] * (n - 1) if n > 1 else [1.0]


def test_puct_root_visits_follow_a_confident_prior():
    # All prior on the first action, equal values, no noise: after the root's own
    # evaluation every visit goes to the first action, and nothing else is expanded.
    worker = _puct_worker()
    while worker.active_game_count() > 0:
        _search_step(worker, 30, _first_action_prior)
        worker.step_games()
    for v in worker.get_policy_targets():
        if v is not None:
            assert v[0] == sum(v) == 29, v


def test_puct_needs_priors():
    worker = _puct_worker()
    leaves = worker.select_leaves()
    with pytest.raises(ValueError, match="priors"):
        worker.backprop([0.5] * len(leaves))


def test_root_noise_spreads_visits_reproducibly():
    def root_visits(epsilon):
        worker = _puct_worker(dirichlet_alpha=0.3, dirichlet_epsilon=epsilon)
        while worker.active_game_count() > 0:
            _search_step(worker, 30, _first_action_prior)
            worker.step_games()
        return [v for v in worker.get_policy_targets() if v is not None]

    quiet, noisy, noisy_again = root_visits(0.0), root_visits(0.5), root_visits(0.5)
    assert all(v[0] == sum(v) for v in quiet)
    assert any(v[0] < sum(v) for v in noisy)
    assert noisy == noisy_again


def test_evaluator_priors_cover_the_legal_actions():
    from training.search_value import LeafEvaluator
    states = _decision_states()[:5]
    values, priors = LeafEvaluator(_policy_model(), 0.5).evaluate(states)
    assert values.shape == (5,)
    for s, p in zip(states, priors):
        assert len(p) == len(json.loads(s.available_actions_json()))
        assert sum(p) == pytest.approx(1.0, abs=1e-5)


def test_self_play_with_the_policy_prior_runs_to_completion():
    from training.search_value import LeafEvaluator
    from training.train import self_play_epoch
    worker = _puct_worker(dirichlet_epsilon=0.25)
    evaluator = LeafEvaluator(_policy_model().eval(), 0.5)
    states, actions, results, _, visits = self_play_epoch(worker, evaluator, 20, 4)
    assert len(results) == 4
    assert all(v is None or sum(v) == 19 for v in visits)


def test_policy_loss_is_finite_without_policy_targets():
    # Padded logits are -inf; with no usable target the losses must be zero, not NaN.
    from types import SimpleNamespace
    logits = torch.tensor([[0.3, float("-inf")], [0.1, 0.2]], requires_grad=True)
    targets = [SimpleNamespace(policy=None), SimpleNamespace(policy=[1.0])]
    losses = policy_losses(logits, targets, torch.device("cpu"))
    assert all(v.item() == 0.0 for v in losses.values())
    losses["policy_loss"].backward()
    assert torch.isfinite(logits.grad).all()


def test_puct_one_iteration_is_an_error_not_a_crash():
    # The first iteration only evaluates the root, so there is no action to pick.
    worker = _puct_worker()
    _search_step(worker, 1, _first_action_prior)
    with pytest.raises(ValueError, match="at least 2"):
        worker.step_games()


def test_random_rollouts_need_a_worker_without_priors():
    with pytest.raises(ValueError, match="use_priors"):
        _puct_worker().run_random_rollouts(10)


def test_a_rejected_backprop_leaves_the_trees_unchanged():
    def value_of(s):
        return (len(s.to_json()) % 7) / 7

    def uniform(s):
        n = len(json.loads(s.available_actions_json()))
        return [1.0 / n] * n

    def play(fail_once: bool):
        worker = _puct_worker()
        first_move = True
        while worker.active_game_count() > 0:
            for it in range(20):
                leaves = worker.select_leaves()
                if not leaves:
                    continue
                values, priors = [value_of(s) for s in leaves], [uniform(s) for s in leaves]
                if fail_once and first_move and it == 5:
                    # Rejected: the last leaf's prior has the wrong length.
                    with pytest.raises(ValueError, match="priors"):
                        worker.backprop([1.0] * len(leaves), priors[:-1] + [priors[-1] + [0.0]])
                worker.backprop(values, priors)
            worker.step_games()
            first_move = False
        return worker.get_policy_targets()

    assert play(fail_once=True) == play(fail_once=False)


@pytest.mark.parametrize("alpha, epsilon", [(0.0, 0.25), (-1.0, 0.25), (0.3, 1.5), (0.3, -0.1)])
def test_bad_dirichlet_settings_are_rejected(alpha, epsilon):
    with pytest.raises(ValueError, match="dirichlet"):
        _puct_worker(dirichlet_alpha=alpha, dirichlet_epsilon=epsilon)


@pytest.mark.parametrize("bad", [float("nan"), float("inf"), -0.5])
def test_priors_must_be_finite_and_non_negative(bad):
    worker = _puct_worker()
    leaves = worker.select_leaves()
    sizes = [len(json.loads(s.available_actions_json())) for s in leaves]
    priors = [[1.0 / n] * n for n in sizes]
    priors[0][0] = bad
    with pytest.raises(ValueError, match="finite and non-negative"):
        worker.backprop([0.5] * len(leaves), priors)


def test_validation_metrics_average_over_the_states_they_cover():
    # policy_top1 is a mean over states with a policy target: a batch without
    # any mustn't pull it toward 0.
    from types import SimpleNamespace
    from training.train import evaluate_losses
    import training.train as train_mod

    def fake_compute_losses(out, targets, *args, **kwargs):
        with_policy = [t for t in targets if t.policy is not None]
        top1 = 1.0 if with_policy else 0.0
        return {"loss": torch.tensor(1.0), "policy_top1": torch.tensor(top1)}

    def target(policy):
        return SimpleNamespace(policy=policy, combat_won=train_mod.COMBAT_UNLABELED,
                               search_value=train_mod.SEARCH_VALUE_UNLABELED)

    buffer = _Sized(states=[0, 1, 2, 3],
                    targets=[target((0.5, 0.5)), target((1.0, 0.0)), target(None), target(None)])
    original = (train_mod.compute_losses, train_mod.predicted_leaf_values)
    train_mod.compute_losses = fake_compute_losses
    train_mod.predicted_leaf_values = lambda *a, **k: None
    try:
        metrics = evaluate_losses(lambda states: None, buffer, 2, 0, 0, 0, 0, 0.5, False,
                                  torch.device("cpu"))
    finally:
        train_mod.compute_losses, train_mod.predicted_leaf_values = original
    assert metrics["policy_top1"] == 1.0
    assert metrics["loss"] == 1.0


class _Sized:
    """A replay-buffer stand-in: states, targets and a length."""

    def __init__(self, states, targets):
        self.states, self.targets = states, targets

    def __len__(self):
        return len(self.states)


@pytest.mark.parametrize("discount", [0.0, -0.5, 1.5])
def test_a_discount_outside_zero_to_one_is_rejected(discount):
    with pytest.raises(ValueError, match="discount"):
        _puct_worker(discount=discount)


def test_root_stats_ends_fight_only_for_a_root_in_a_fight():
    worker = MctsWorker(num_games=1, num_roots=1, exploration_constant=1.41, seed=3,
                        combat_only=False, value_head="outcome")
    for _ in range(20):
        leaves = worker.select_leaves()
        if leaves:
            worker.backprop([0.5] * len(leaves))
    (stats,) = worker.root_stats()
    assert not stats["state"].in_combat
    assert any(a["ends_fight"] is not None for a in stats["actions"]), "no expanded child"
    assert all(a["ends_fight"] in (False, None) for a in stats["actions"])
