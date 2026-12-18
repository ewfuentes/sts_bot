"""Games started in Act 2 or 3 by the mod's Quick Start (--start-act-weights)."""

import random

import pytest
import sts_simulator as sts
from sts_simulator import MctsWorker

from training.train import (act_stats, parse_start_act_weights, quick_start_prelude_mask,
                            reached_boss, stats_at_scale)


def _play(worker: MctsWorker) -> None:
    rng = random.Random(0)
    while worker.active_game_count() > 0:
        for _ in range(2):
            leaves = worker.select_leaves()
            if leaves:
                worker.backprop([rng.random() for _ in leaves])
        worker.step_games()


def _result(start_act: int, floor: int, victory: bool = False) -> dict:
    return {"start_act": start_act, "floor": floor, "victory": victory,
            "boss_hp_scales": [1.0, 1.0, 1.0, 1.0]}


def test_games_start_in_the_acts_the_weights_allow():
    worker = MctsWorker(num_games=12, num_roots=1, exploration_constant=1.41, seed=3,
                        combat_only=False, value_head="outcome", final_act=3,
                        start_act_weights=[0, 1, 1], max_steps=60)
    _play(worker)
    _, _, results = worker.get_training_data()
    assert {r["start_act"] for r in results} == {2, 3}


def test_without_weights_every_game_starts_in_act_1():
    worker = MctsWorker(num_games=6, num_roots=1, exploration_constant=1.41, seed=3,
                        combat_only=False, value_head="outcome", final_act=3, max_steps=40)
    _play(worker)
    _, _, results = worker.get_training_data()
    assert [r["start_act"] for r in results] == [1] * 6


@pytest.mark.parametrize("bad", [[], [1, 1, 1, 1], [-1, 1], [0, 0]])
def test_bad_weights_are_refused(bad):
    with pytest.raises(ValueError):
        MctsWorker(num_games=1, num_roots=1, exploration_constant=1.41, seed=0,
                   combat_only=False, final_act=3, start_act_weights=bad)
    if bad:
        with pytest.raises(ValueError):
            parse_start_act_weights(",".join(map(str, bad)), 3)


def test_parse_start_act_weights():
    assert parse_start_act_weights("1,1,1", 3) == [1.0, 1.0, 1.0]
    assert parse_start_act_weights("2", 3) == [2.0]
    with pytest.raises(ValueError):
        parse_start_act_weights("1,1", 1)


def test_skipped_acts_count_toward_no_boss():
    # An Act 3 start that died on floor 30 skipped Acts 1 and 2, so it never reached
    # (or beat) their bosses, though its floor is past them.
    results = [_result(1, 14), _result(3, 30), _result(2, 24), _result(3, 0, victory=True)]
    assert not reached_boss(results[1], 1) and not reached_boss(results[1], 2)
    assert act_stats(results, 3) == [(1, 1), (1, 0), (1, 1)]
    # The Act 1 curriculum counts only the games that started in Act 1.
    assert stats_at_scale(results, 1.0, 1) == (1, 1)
    assert stats_at_scale(results, 1.0, 2) == (0, 1)


def test_quick_start_prelude_is_dropped_from_training():
    worker = MctsWorker(num_games=9, num_roots=1, exploration_constant=1.41, seed=11,
                        combat_only=False, value_head="outcome", final_act=3,
                        start_act_weights=[1, 1, 1], max_steps=80)
    _play(worker)
    states, actions, results = worker.get_training_data()
    keep = quick_start_prelude_mask(states, actions, results)
    assert len(keep) == len(states)
    game, start = 0, 0
    for end, action in enumerate(actions):
        if action is not None:
            continue
        skipped = results[game]["start_act"] > 1
        for i in range(start, end + 1):
            # Kept: every state of an Act 1 game, and a skipping game's states once its
            # quick start was chosen.
            assert keep[i] == (not skipped or states[i].start_act > 1)
        if skipped:
            assert not keep[start] and keep[end]
        game, start = game + 1, end + 1
    assert any(r["start_act"] > 1 for r in results) and any(r["start_act"] == 1 for r in results)


def test_the_network_sees_the_scored_floor_after_a_skip():
    # A skip restarts the room counter, but an Act 3 state must look like one to the network.
    worker = MctsWorker(num_games=6, num_roots=1, exploration_constant=1.41, seed=4,
                        combat_only=False, value_head="outcome", final_act=3,
                        start_act_weights=[0, 0, 1], max_steps=120)
    _play(worker)
    states, _, _ = worker.get_training_data()
    in_act_3 = [s for s in states if s.act == 3]
    assert in_act_3 and all(s.floor < sts.BOSS_FLOORS[1] for s in in_act_3)
    td = sts.extract_token_data(in_act_3, sts.all_card_ids(), sts.all_monster_ids(),
                                sts.all_power_ids(), sts.all_potion_ids(), sts.all_relic_ids())
    assert [round(p[3]) for p in td.player_scalars] == [s.progress_floor for s in in_act_3]
    assert all(s.progress_floor > sts.BOSS_FLOORS[1] for s in in_act_3)
