"""Tests for StateEncoder."""

import json
import pytest
import sts_simulator as sts
import torch
from sts_simulator import GameState
from training.model import (
    HP_CLASSES,
    StateEncoder, StateEncoderConfig, outcome_class, utility,
    loss_utility, max_floor, win_class,
)

MAX_FLOOR, WIN_CLASS = max_floor(1), win_class(1)
NUM_OUTCOMES = WIN_CLASS + 1
from training.replay_buffer import COMBAT_UNLABELED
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
    assert out.fight_progress_logits.shape == (2, WIN_CLASS)
    assert out.combat_win_logits.shape == (2,)
    assert out.combat_hp_logits.shape == (2, HP_CLASSES)
    u = out.value(0.5)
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


def _d_logits(d: float) -> torch.Tensor:
    """Fight-progress logits predicting E[d | f] = d for every loss floor."""
    return torch.full((1, WIN_CLASS), torch.logit(torch.tensor(d)).item())


def test_utility_matches_rust_formula():
    # Win = 1, loss on floor f with d removed = progress_weight * (f + d) / (MAX_FLOOR + 1).
    pw = 0.5
    d = _d_logits(0.25)
    assert utility(_one_hot_logits(WIN_CLASS), d, pw).item() == pytest.approx(1.0)
    assert utility(_one_hot_logits(MAX_FLOOR), d, pw).item() == pytest.approx(pw * 13.25 / 14)
    assert utility(_one_hot_logits(6), d, pw).item() == pytest.approx(pw * 6.25 / 14)
    # A boss loss now scores below a win even with the boss nearly dead.
    assert utility(_one_hot_logits(MAX_FLOOR), _d_logits(0.99), pw).item() < 1.0
    # Pure win-probability utility ignores progress.
    assert utility(_one_hot_logits(MAX_FLOOR), d, 0.0).item() == pytest.approx(0.0)


@pytest.mark.parametrize("final_act", [1, 2, 3])
def test_utility_matches_the_searchs_terminal_values(final_act):
    # One-hot predictions of a loss must be worth what Rust scores that loss.
    wins = win_class(final_act)
    per_act = 0.5 / final_act
    bosses = sts.BOSS_FLOORS[:final_act]
    for floor in range(wins):
        logits = torch.full((1, wins + 1), -1e9)
        logits[0, floor] = 0.0
        d = torch.zeros(1, wins)  # E[d] = 0.5
        expected = 0.5 * (floor + 0.5) / wins + per_act * sum(floor > b for b in bosses)
        assert utility(logits, d, 0.5, final_act).item() == pytest.approx(expected)
        assert loss_utility(torch.tensor(float(floor)), torch.tensor(0.5), 0.5, final_act).item() \
            == pytest.approx(expected)
    logits = torch.full((1, wins + 1), -1e9)
    logits[0, wins] = 0.0
    assert utility(logits, torch.zeros(1, wins), 0.5, final_act).item() == pytest.approx(1.0)


def test_utility_uses_per_floor_d():
    # Half the mass on dying at floor 2, half at the boss; d differs per floor.
    logits = torch.full((1, NUM_OUTCOMES), -1e9)
    logits[0, 2] = 0.0
    logits[0, MAX_FLOOR] = 0.0
    d_logits = torch.full((1, WIN_CLASS), -1e9)
    d_logits[0, 2] = torch.logit(torch.tensor(0.5))
    d_logits[0, MAX_FLOOR] = torch.logit(torch.tensor(0.1))
    expected = 0.5 * (2.5 + 13.1) / 14
    assert utility(logits, d_logits, 1.0).item() == pytest.approx(expected, rel=1e-5)


def test_fight_progress_loss_trains_only_observed_loss_floor():
    from training.train import fight_progress_loss
    logits = torch.zeros(3, WIN_CLASS, requires_grad=True)
    outcome = torch.tensor([4, WIN_CLASS, MAX_FLOOR])
    d = torch.tensor([0.7, 0.0, 0.2])
    fight_progress_loss(logits, outcome, d).backward()
    nonzero = (logits.grad != 0).nonzero().tolist()
    assert nonzero == [[0, 4], [2, MAX_FLOOR]]
    # Gradient pushes sigmoid(logit) toward the target: 0.5 -> 0.7 up, 0.5 -> 0.2 down.
    assert logits.grad[0, 4] < 0 and logits.grad[2, MAX_FLOOR] > 0


def test_compute_targets_hp_at_floor_end():
    # Game 1: floor 1 at hp 8 -> 6, floor 2 at hp 5 -> dies (hp 0).
    # Game 2: floor 1 at hp 7, wins on floor 13 with hp 4.
    floors_hps = [(1, 8), (1, 6), (2, 5), (2, 0), (1, 7), (13, 4)]
    states = [make_map_state(floor=f, hp=h) for f, h in floors_hps]
    actions = ["a", "a", "a", None, "a", None]
    results = [
        {"victory": False, "floor": 2, "hp": 0, "max_hp": 8, "fight_progress": 0.4},
        {"victory": True, "floor": 13, "hp": 4, "max_hp": 8, "fight_progress": 0.0},
    ]
    targets = compute_targets(states, actions, results)
    assert [t.outcome_class for t in targets] == [2, 2, 2, 2, WIN_CLASS, WIN_CLASS]
    assert [t.fight_progress for t in targets] == [0.4] * 4 + [0.0] * 2
    assert [t.hp_at_floor_end for t in targets] == [6, 6, 0, 0, 7, 4]
    assert [t.legacy_value for t in targets] == [2.0] * 4 + [13.5] * 2


def test_combat_end_labels():
    from training.train import combat_end_labels
    from training.replay_buffer import COMBAT_UNLABELED as U
    # map, fight (8 -> 5 HP, won), rewards, fight (died), game over.
    in_combat = [False, True, True, False, True, True, False]
    hps = [8, 8, 6, 5, 5, 2, 0]
    assert combat_end_labels(in_combat, hps) == [
        (U, U), (1.0, 5), (1.0, 5), (U, U), (0.0, 0), (0.0, 0), (U, U)]
    # A trajectory that stops mid-fight without a timeout leaves the fight unlabeled.
    assert combat_end_labels([False, True, True], [8, 7, 6]) == [(U, U)] * 3
    # A fight cut off by a timeout is lost; earlier fights keep their real result.
    assert combat_end_labels([True, False, True, True], [8, 7, 7, 6], timed_out=True) == [
        (1.0, 7), (U, U), (0.0, 0), (0.0, 0)]


def _random_combat_games(encounter: str, num_games: int = 16):
    import random
    from sts_simulator import MctsWorker
    worker = MctsWorker(num_games=num_games, num_roots=1, exploration_constant=1.41, seed=3,
                        combat_only=True, encounter=encounter, value_head="outcome")
    rng = random.Random(0)
    while worker.active_game_count() > 0:
        for _ in range(5):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([rng.random() for _ in leaves])
        worker.step_games()
    return worker.get_training_data()


def test_combat_targets_match_fight_result():
    states, actions, results = _random_combat_games("BoardGame:2 Louse")
    targets = compute_targets(states, actions, results)
    game = 0
    for state, action, target in zip(states, actions, targets):
        if state.in_combat:
            assert target.combat_won == (1.0 if results[game]["victory"] else 0.0)
            assert target.combat_end_hp == results[game]["hp"]
        else:
            assert target.combat_won == COMBAT_UNLABELED
        if action is None:
            game += 1


def test_search_values_are_the_played_actions_mean_value():
    from sts_simulator import MctsWorker
    from training.replay_buffer import SEARCH_VALUE_UNLABELED
    worker = MctsWorker(num_games=4, num_roots=2, exploration_constant=1.41, seed=3,
                        combat_only=True, encounter="BoardGame:2 Louse", value_head="outcome")
    while worker.active_game_count() > 0:
        for _ in range(5):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([0.3] * len(leaves))
        worker.step_games()
    states, actions, results = worker.get_training_data()
    values = worker.get_search_values()
    assert len(values) == len(states)
    # Terminal states (action None) have no search; every other state has a value in [0, 1].
    assert [v is None for v in values] == [a is None for a in actions]
    assert all(0.0 <= v <= 1.0 for v in values if v is not None)
    # Five iterations from the start of a fight can't reach a terminal state, so the
    # first move's value is the constant leaf value.
    starts = [0] + [i + 1 for i, a in enumerate(actions[:-1]) if a is None]
    assert [values[i] for i in starts] == pytest.approx([0.3] * 4)

    targets = compute_targets(states, actions, results, values)
    assert [t.search_value for t in targets] == [
        SEARCH_VALUE_UNLABELED if v is None else v for v in values]


def test_encoder_sees_combat_under_sub_screens():
    # Playing Whirlwind opens an X-cost select on top of the combat screen; the
    # encoder must still see the fight (it used to see only the top screen).
    import sts_simulator as sts
    states, _, _ = _random_combat_games("BoardGame:2 Louse", num_games=1)
    d = json.loads(states[1].to_json())
    d["screen"]["hand"] = [{"id": "BGWhirlwind", "name": "Whirlwind", "cost": -1, "type": "ATTACK", "upgraded": False}]
    d["screen"]["player_energy"] = 3
    state = GameState.from_json(json.dumps(d))
    play = next(a for a in json.loads(state.available_actions_json()) if a["type"] == "play_card")
    state.apply(json.dumps(play))
    assert json.loads(state.summary())["screen"]["type"] == "x_cost_select"
    assert state.in_combat
    td = sts.extract_token_data(
        [state], sts.all_card_ids(), sts.all_monster_ids(), sts.all_power_ids(),
        sts.all_potion_ids(), sts.all_relic_ids())
    assert td.in_combat == [True]
    assert td.monster_counts == [2]


def test_readout_heads_read_different_tokens():
    # The run and combat readouts are separate tokens, so their heads get
    # different inputs even for the same state.
    from training.model import COMBAT_READOUT, RUN_READOUT
    model = _outcome_model()
    with torch.no_grad():
        model.readout_tokens[COMBAT_READOUT] = model.readout_tokens[RUN_READOUT] + 1.0
        model.combat_hp_head.load_state_dict(model.hp_head.state_dict())
        out = model([make_combat_state(), make_map_state()])
    assert not torch.allclose(out.hp_logits, out.combat_hp_logits)


def test_split_by_game_keeps_games_whole():
    import random
    from training.train import split_by_game
    # 50 games of 3 states each; the action None marks each game's last state.
    states = [(g, i) for g in range(50) for i in range(3)]
    actions = ["a" if i < 2 else None for g in range(50) for i in range(3)]
    targets = list(range(len(states)))
    (train_s, train_t), (val_s, val_t) = split_by_game(
        states, actions, targets, 0.3, random.Random(1))
    assert len(train_s) + len(val_s) == len(states)
    train_games = {g for g, _ in train_s}
    val_games = {g for g, _ in val_s}
    assert train_games.isdisjoint(val_games)
    assert all(sum(1 for g2, _ in val_s if g2 == g) == 3 for g in val_games)
    assert 0 < len(val_games) < 50
    # Targets stay aligned with their states.
    assert [states.index(s) for s in val_s] == val_t


def test_subsample_keeps_states_aligned_with_targets():
    import random
    from training.train import subsample
    states = list(range(1000))
    targets = [s * 10 for s in states]
    kept_s, kept_t = subsample(states, targets, 0.25, random.Random(0))
    assert 150 < len(kept_s) < 350
    assert kept_t == [s * 10 for s in kept_s]
    assert subsample(states, targets, 1.0, random.Random(0)) == (states, targets)


def test_boss_curriculum_steps_up_on_win_rate_and_caps_at_one():
    from training.train import BossCurriculum
    c = BossCurriculum(start=0.8, step=0.1, win_rate_threshold=0.3)
    assert not c.update(0.29)
    assert c.scale == 0.8
    assert c.update(0.3)
    assert c.scale == pytest.approx(0.9)
    assert c.update(0.5)
    assert c.scale == 1.0
    assert not c.update(1.0)
    assert c.scale == 1.0


def test_boss_hp_scale_is_a_network_input():
    # Two states that differ only in the curriculum's boss HP scale.
    torch.manual_seed(0)
    model = StateEncoder(StateEncoderConfig(
        model_dim=32, num_heads=2, num_layers=1, value_head="outcome"))
    model.eval()
    with torch.no_grad():
        out = model([make_combat_state(), make_combat_state(boss_hp_scales=[1.0, 1.0, 0.2, 1.0])])
    assert not torch.allclose(out.outcome_logits[0], out.outcome_logits[1])


def test_fourier_encoding_keeps_nearby_values_similar():
    from training.model import fourier_encode
    # Similarity to 10 falls off with distance (the old 1..1000 frequencies made
    # 10 and 11 nearly orthogonal).
    e = fourier_encode(torch.tensor([10.0, 11.0, 50.0, 300.0]), 32)
    sims = [torch.nn.functional.cosine_similarity(e[0], e[i], dim=0).item() for i in range(1, 4)]
    assert sims == sorted(sims, reverse=True)
    assert sims[0] > 0.3


@pytest.mark.parametrize("overrides", [
    {"potions": [{"id": "BoardGame:BGFire Potion", "name": "Fire Potion"}, None]},
    {"relics": [
        {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
        {"id": "BGAnchor", "name": "Anchor", "counter": -1},
    ]},
])
def test_potions_and_relics_are_network_inputs(overrides):
    torch.manual_seed(0)
    model = StateEncoder(StateEncoderConfig(
        model_dim=32, num_heads=2, num_layers=1, value_head="outcome"))
    model.eval()
    with torch.no_grad():
        out = model([make_combat_state(), make_combat_state(**overrides)])
    assert not torch.allclose(out.outcome_logits[0], out.outcome_logits[1])


def test_every_pool_potion_and_relic_has_an_embedding():
    import sts_simulator as sts
    potions, relics = set(sts.all_potion_ids()), set(sts.all_relic_ids())
    assert "BoardGame:BGFire Potion" in potions
    assert {"BoardGame:BurningBlood", "BoardGame:BGTheDieRelic", "BGAnchor", "BGBlood Vial"} <= relics
    assert "BGBloodVial" not in relics


def test_relic_counters_are_network_inputs_when_enabled():
    fresh = make_combat_state(relics=[
        {"id": "BoardGame:BurningBlood", "name": "Burning Blood"},  # defaults counter=-1
        {"id": "BGMolten Egg 2", "name": "Molten Egg", "counter": 3},
    ])
    spent = make_combat_state(relics=[
        {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
        {"id": "BGMolten Egg 2", "name": "Molten Egg", "counter": -2},
    ])
    td = sts.extract_token_data(
        [fresh, spent], sts.all_card_ids(), sts.all_monster_ids(),
        sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids(),
    )
    assert td.relic_scalars == [[[-1.0, 0.0], [3.0, 0.0]], [[-1.0, 0.0], [-2.0, 0.0]]]

    # Counter changes alter outputs.
    torch.manual_seed(0)
    modern = StateEncoder(StateEncoderConfig(
        model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
    )).eval()
    with torch.no_grad():
        out_modern = modern([fresh, spent])
    assert not torch.allclose(out_modern.outcome_logits[0], out_modern.outcome_logits[1])


def test_translator_forwards_relic_counter():
    import sys
    from pathlib import Path
    glue_dir = str(Path(__file__).resolve().parents[2] / "glue")
    if glue_dir not in sys.path:
        sys.path.insert(0, glue_dir)
    from translator import _extract_persistent
    out = _extract_persistent({
        "relics": [
            {"id": "BGMolten Egg 2", "name": "Molten Egg", "counter": 2},
            {"id": "BGAnchor", "name": "Anchor"},
        ],
    })
    assert out["relics"] == [
        {"id": "BGMolten Egg 2", "name": "Molten Egg", "counter": 2},
        {"id": "BGAnchor", "name": "Anchor", "counter": -1},
    ]


def test_combat_relic_counter_updates_after_use_and_resets_after_fight():
    # Follow-up from Batch 0b review: combat-scoped relic uses override Relic.counter
    # during combat, update when spent, and reset to persistent counter after the fight.
    s = make_combat_state(
        relics=[
            {"id": "BoardGame:BGTheDieRelic", "name": "Loaded Die", "counter": -1},
            {"id": "BGTheAbacus", "name": "The Abacus", "counter": -1},
        ],
    )
    # Put combat in unlocked die state at roll 5 so Abacus can shift 5 -> 6
    data = __import__("json").loads(s.to_json())
    data["screen"]["die_roll"] = 5
    data["screen"]["initial_die_roll"] = 5
    data["screen"]["die_locked"] = False
    s = sts.GameState.from_json(__import__("json").dumps(data))

    def scalars(st):
        td = sts.extract_token_data(
            [st], sts.all_card_ids(), sts.all_monster_ids(),
            sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids(),
        )
        return td.relic_scalars[0]

    assert scalars(s) == [[-1.0, 0.0], [1.0, 0.0]]
    s.apply(__import__("json").dumps({"type": "lock_in_die", "roll": 6}))
    # Locking to 6 grants BGTriggerAnyDieAbilityPower, making Loaded Die usable now (1.0),
    # while Abacus drops from 1.0 to 0.0 uses.
    assert scalars(s) == [[-1.0, 1.0], [0.0, 0.0]]
    post = s.post_combat(8)
    assert scalars(post) == [[-1.0, 0.0], [-1.0, 0.0]]


def test_relic_usable_now_scalar_exposes_conditional_clickables_and_translator_rules():
    # Batch 4 review fix #6: Centennial Puzzle / Self-Forming Clay / Mummified Hand have
    # uses_left == 1 both before and after their condition triggers, so relic_scalars includes
    # a second usable_now (0/1) scalar.
    base = make_combat_state(relics=[
        {"id": "BGCentennialPuzzle", "name": "Centennial Puzzle", "counter": -1},
        {"id": "BGSelf Forming Clay", "name": "Self-Forming Clay", "counter": -1},
        {"id": "BGMummified Hand", "name": "Mummified Hand", "counter": -1},
    ])
    d = __import__("json").loads(base.to_json())
    d["screen"]["draw_pile"] = [{"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": False}]
    d["screen"]["relic_states"] = [
        {"uses_left": 1, "lost_hp_seen": False, "played_power_this_turn": False},
        {"uses_left": 1, "lost_hp_seen": False, "played_power_this_turn": False},
        {"uses_left": 1, "lost_hp_seen": False, "played_power_this_turn": False},
    ]
    unready = sts.GameState.from_json(__import__("json").dumps(d))
    d["screen"]["relic_states"] = [
        {"uses_left": 1, "lost_hp_seen": True, "played_power_this_turn": False},
        {"uses_left": 1, "lost_hp_seen": True, "played_power_this_turn": False},
        {"uses_left": 1, "lost_hp_seen": False, "played_power_this_turn": True},
    ]
    ready = sts.GameState.from_json(__import__("json").dumps(d))

    td = sts.extract_token_data(
        [unready, ready], sts.all_card_ids(), sts.all_monster_ids(),
        sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids(),
    )
    assert td.relic_scalars == [
        [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0]],
        [[1.0, 1.0], [1.0, 1.0], [1.0, 1.0]],
    ]

    torch.manual_seed(0)
    modern = StateEncoder(StateEncoderConfig(
        model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
    )).eval()
    with torch.no_grad():
        out = modern([unready, ready])
    assert not torch.allclose(out.outcome_logits[0], out.outcome_logits[1])

    # Translator rules (Batch 4 review fix #8): Calipers offered even when not pulsing;
    # Dead Branch omitted when exhaust pile is empty.
    import sys
    from pathlib import Path
    glue_dir = str(Path(__file__).resolve().parents[2] / "glue")
    if glue_dir not in sys.path:
        sys.path.insert(0, glue_dir)
    from translator import _clickable_relic_actions
    acts = _clickable_relic_actions({
        "room_phase": "COMBAT",
        "relics": [
            {"id": "BGCalipers", "name": "Calipers", "counter": -1, "clickable": True, "pulsing": False},
            {"id": "BGDead Branch", "name": "Dead Branch", "counter": -1, "clickable": True, "pulsing": True},
        ],
        "combat_state": {
            "hand": [], "draw_pile": [{"id": "BGStrike_R"}], "discard_pile": [], "exhaust_pile": [],
            "player": {"block": 0, "energy": 3, "powers": []},
            "monsters": [{"is_gone": False}],
        },
    })
    assert [a["relic_id"] for a in acts] == ["BGCalipers"]
    assert acts[0]["clickable_index"] == 0


def test_a_game_cut_off_mid_fight_ends_its_last_floor_at_zero_hp():
    # Floor 1 ends at hp 6; floor 2 is cut off in a fight at hp 5. Its outcome
    # class and combat labels say it died there, so the floor's HP target is 0.
    states = [make_map_state(floor=1, hp=8), make_map_state(floor=1, hp=6),
              make_combat_state(floor=2, hp=5), make_combat_state(floor=2, hp=5)]
    actions = ["a", "a", "a", None]
    results = [{"victory": False, "floor": 2, "hp": 5, "max_hp": 8, "fight_progress": 0.3,
                "timed_out": True}]
    targets = compute_targets(states, actions, results)
    assert [t.hp_at_floor_end for t in targets] == [6, 6, 0, 0]
    # The same game ending outside a fight keeps its HP.
    states[-1] = make_map_state(floor=2, hp=5)
    targets = compute_targets(states, actions, results)
    assert [t.hp_at_floor_end for t in targets][-1] == 5


def test_translator_keys():
    import sys
    from pathlib import Path

    glue_dir = str(Path(__file__).resolve().parents[2] / "glue")
    if glue_dir not in sys.path:
        sys.path.insert(0, glue_dir)
    import translator

    # The Ruby Key at a rest site.
    screen, actions = translator._translate_rest({}, ["rest", "smith", "recall"], ["choose"])
    assert screen["options"] == ["rest", "smith", "recall"]
    assert actions[2] == {"type": "recall", "choice_index": 2}
    assert translator.to_commod_command(actions[2], {}) == "choose 2"

    # The Sapphire Key and its relic are alternatives; the Emerald Key is an extra.
    rewards = [
        {"reward_type": "GOLD", "gold": 3},
        {"reward_type": "RELIC", "relic": {"id": "BGAnchor"}},
        {"reward_type": "SAPPHIRE_KEY", "link": {"id": "BGAnchor"}},
        {"reward_type": "EMERALD_KEY"},
    ]
    screen, _ = translator._translate_combat_reward({"rewards": rewards}, {})
    groups = [r.get("link_group") for r in screen["rewards"]]
    assert groups[0] is None and groups[3] is None
    assert groups[1] is not None and groups[1] == groups[2]


def test_translator_scry_grid_and_courier_unconditional_click():
    import json
    import sys
    from pathlib import Path
    import sts_simulator as sts

    glue_dir = str(Path(__file__).resolve().parents[2] / "glue")
    if glue_dir not in sys.path:
        sys.path.insert(0, glue_dir)
    import translator

    # 1. Scry GRID screen (any_number=True): translates to scry_select with original indices
    #    and sends `choose {orig_idx}` for picks and `confirm` for Proceed.
    cards = [
        {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgrades": 0},
        {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgrades": 0},
        {"id": "BGBash", "name": "Bash", "cost": 2, "type": "ATTACK", "upgrades": 0},
    ]
    raw_mid = {
        "in_game": True,
        "available_commands": ["choose", "confirm"],
        "game_state": {
            "current_hp": 8,
            "max_hp": 8,
            "gold": 0,
            "floor": 1,
            "act": 1,
            "ascension_level": 0,
            "deck": cards,
            "relics": [{"id": "BGGoldenEye", "name": "Golden Eye", "counter": -1, "clickable": True, "pulsing": False}],
            "potions": [{"id": "Potion Slot", "name": "Potion Slot"}],
            "screen_type": "GRID",
            "screen_state": {
                "cards": cards,
                "selected_cards": [cards[1]],  # Defend (orig idx 1) already selected
                "any_number": True,
                "for_purge": False,
                "for_upgrade": False,
                "for_transform": False,
                "confirm_up": False,
            },
        },
    }
    translated = translator.translate_state(raw_mid)
    assert translated["screen"]["type"] == "scry_select"
    # Remaining card is Bash at original index 2; Strike(0) was skipped -> kept.
    assert [idx for idx, _ in translated["screen"]["cards"]] == [2]
    assert [c["id"] for c in translated["screen"]["kept"]] == ["BGStrike_R"]
    pick_act = next(a for a in translated["actions"] if a["type"] == "pick_grid_card")
    assert pick_act["choice_index"] == 2
    assert translator.to_commod_command(pick_act, raw_mid) == "choose 2"
    proceed_act = next(a for a in translated["actions"] if a["type"] == "proceed")
    assert translator.to_commod_command(proceed_act, raw_mid) == "confirm"

    # Parity with Rust GameState::from_json:
    sim_state = sts.GameState.from_json(json.dumps(translated))
    sim_actions = json.loads(sim_state.available_actions_json())
    assert len(sim_actions) == 2  # PickGridCard(2) + Proceed
    assert sim_actions[0]["type"] == "pick_grid_card"
    assert sim_actions[0]["choice_index"] == 2
    assert sim_actions[1]["type"] == "proceed"

    # 2. BGTheCourier clickable at 0 gold when pulsing=True (matching BGTheCourier.onRightClick).
    raw_courier = {
        "in_game": True,
        "available_commands": ["relic", "end"],
        "game_state": {
            "current_hp": 8,
            "max_hp": 8,
            "gold": 0,
            "floor": 1,
            "act": 1,
            "ascension_level": 0,
            "deck": cards,
            "relics": [{"id": "BGTheCourier", "name": "The Courier", "counter": -1, "clickable": True, "pulsing": True}],
            "potions": [{"id": "Potion Slot", "name": "Potion Slot"}],
            "room_phase": "COMBAT",
            "screen_type": "NONE",
            "combat_state": {
                "hand": [],
                "draw_pile": [],
                "discard_pile": [],
                "exhaust_pile": [],
                "player": {"block": 0, "energy": 3, "powers": []},
                "monsters": [],
                "turn": 1,
            },
        },
    }
    tr_courier = translator.translate_state(raw_courier)
    assert any(a["type"] == "use_relic" and a["relic_id"] == "BGTheCourier" for a in tr_courier["actions"])

