"""Play full games with a checkpoint at several search budgets and compare outcomes.

Budget 0 means no search: every legal move is valued once by the network (the
same leaf value the search uses) and the best one is played. Every budget plays
the same seeds, so results are paired by game.

    uv run python -m training.eval_search --checkpoint runs/.../model_epoch300.pt
"""

import argparse
import json
import math
import time

import torch
import tqdm

from sts_simulator import BOSS_FLOORS, MctsWorker

from .model import StateEncoder
from .search_value import LeafEvaluator
from .train import act_stats


def play(worker: MctsWorker, evaluator: LeafEvaluator, iterations: int, num_games: int) -> list[dict]:
    pbar = tqdm.tqdm(total=num_games, desc=f"{iterations} iterations", unit="game")
    prev_active = num_games
    while worker.active_game_count() > 0:
        if iterations == 0:
            leaves = worker.expand_roots()
            if leaves:
                values, priors = evaluator.evaluate(leaves)
                worker.backprop(values.cpu().tolist(), priors)
            else:
                worker.backprop([])
        for _ in range(iterations):
            leaves = worker.select_leaves()
            if leaves:
                values, priors = evaluator.evaluate(leaves)
                worker.backprop(values.cpu().tolist(), priors)
        worker.step_games()
        active = worker.active_game_count()
        pbar.update(prev_active - active)
        prev_active = active
    pbar.close()
    _, _, results = worker.get_training_data()
    return results


def summarize(iterations: int, results: list[dict], seconds: float, final_act: int = 1) -> dict:
    n = len(results)
    wins = sum(r["victory"] for r in results)
    acts = act_stats(results, final_act)
    reached = acts[-1][0]
    p = wins / n
    return {
        "iterations": iterations,
        "games": n,
        "wins": wins,
        "win_rate": p,
        "win_rate_se": math.sqrt(p * (1 - p) / n),
        "acts": acts,  # (reached the boss, beat it) per act
        "reached_boss": reached,
        "boss_win_rate": wins / reached if reached else 0.0,
        "avg_floor": sum(r["floor"] for r in results) / n,
        "timed_out": sum(r["timed_out"] for r in results),
        "seconds": seconds,
        "victories": [bool(r["victory"]) for r in results],
        "floors": [r["floor"] for r in results],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--checkpoint", required=True)
    parser.add_argument("--iterations", type=int, nargs="+", default=[0, 10, 30, 100, 300, 1000])
    parser.add_argument("--num-games", type=int, default=256)
    parser.add_argument("--num-roots", type=int, default=1)
    parser.add_argument("--exploration-constant", type=float, default=1.41)
    parser.add_argument("--progress-weight", type=float, default=0.5)
    parser.add_argument("--boss-hp-scale", type=float, default=1.0)
    # Training seeds are epoch * 10000 + game, below 3M for 300 epochs.
    parser.add_argument("--seed", type=int, default=10_000_000)
    parser.add_argument("--output", type=str, default=None, help="JSON file for the results")
    parser.add_argument("--policy-prior", action=argparse.BooleanOptionalAction, default=None,
                        help="Search with PUCT over the policy head's priors (default: on if the "
                             "checkpoint has a policy head). Root noise: --dirichlet-epsilon.")
    parser.add_argument("--fpu-reduction", type=float, default=0.1)
    parser.add_argument("--dirichlet-epsilon", type=float, default=0.0,
                        help="Root prior noise weight (self-play uses 0.25)")
    parser.add_argument("--max-steps", type=int, default=500)
    parser.add_argument("--max-steps-per-floor", type=int, default=None)
    args = parser.parse_args()

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    ckpt = torch.load(args.checkpoint, map_location=device, weights_only=False)
    config = ckpt["config"]
    model = StateEncoder(config).to(device)
    model.load_state_dict(ckpt["state_dict"])
    model.eval()
    evaluator = LeafEvaluator(model, args.progress_weight)
    use_priors = config.policy_head if args.policy_prior is None else args.policy_prior
    if use_priors and not config.policy_head:
        parser.error("--policy-prior needs a checkpoint with a policy head")

    summaries = []
    for iterations in args.iterations:
        worker = MctsWorker(
            num_games=args.num_games,
            num_roots=args.num_roots,
            exploration_constant=args.exploration_constant,
            seed=args.seed,
            combat_only=False,
            value_head=config.value_head,
            progress_weight=args.progress_weight,
            boss_hp_scale=args.boss_hp_scale,
            use_priors=use_priors,
            fpu_reduction=args.fpu_reduction,
            dirichlet_epsilon=args.dirichlet_epsilon,
            max_steps=args.max_steps,
            final_act=config.final_act,
        )
        worker.set_max_steps_per_floor(args.max_steps_per_floor)
        t0 = time.time()
        results = play(worker, evaluator, iterations, args.num_games)
        s = summarize(iterations, results, time.time() - t0, config.final_act)
        summaries.append(s)
        print(f"iterations={iterations:5d}  wins={s['wins']}/{s['games']} "
              f"({s['win_rate']:.1%} ± {s['win_rate_se']:.1%})  "
              f"reached boss={s['reached_boss']}  boss win={s['boss_win_rate']:.1%}  "
              f"avg floor={s['avg_floor']:.2f}  timed out={s['timed_out']}  {s['seconds']:.0f}s",
              flush=True)
        if args.output:
            with open(args.output, "w") as f:
                json.dump({"args": vars(args), "results": summaries}, f, indent=1)


if __name__ == "__main__":
    main()
