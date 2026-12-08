"""Self-play training loop: MCTS with batched neural network leaf evaluation."""

import argparse
import os
import random
import time

import torch
import torch.nn.functional as F
from torch.utils.tensorboard import SummaryWriter

from sts_simulator import MctsWorker

from .model import (
    HP_CLASSES, MAX_FLOOR, VALUE_HEADS, WIN_CLASS, ModelOutput, StateEncoder, StateEncoderConfig,
    outcome_class,
)
from .replay_buffer import ReplayBuffer, Target

import tqdm


def compute_targets(
    states: list, actions: list, game_results: list,
) -> list[Target]:
    """Map raw game results to per-state training targets.

    Each state gets its game's outcome class, plus the HP at the end of the
    floor the state is on (the HP of the last state on that floor).
    A trajectory ends at the state whose action is None.
    """
    targets: list[Target] = []
    start = 0
    result_idx = 0
    for end in range(len(states)):
        if actions[end] is not None:
            continue
        r = game_results[result_idx]
        cls = outcome_class(r["victory"], r["floor"])
        fight_progress = r["fight_progress"]
        hp_frac = r["hp"] / r["max_hp"] if r["max_hp"] > 0 else 0.0
        legacy_value = r["floor"] + hp_frac

        # Walk the game backwards to find HP at the end of each floor.
        game_targets = []
        cur_floor = None
        floor_end_hp = 0
        for i in range(end, start - 1, -1):
            if states[i].floor != cur_floor:
                cur_floor = states[i].floor
                floor_end_hp = states[i].hp
            game_targets.append(
                Target(cls, min(floor_end_hp, HP_CLASSES - 1), fight_progress, legacy_value))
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


class BossCurriculum:
    """Boss-HP multiplier that starts low and steps up toward 1.0 whenever the
    self-play win rate reaches `win_rate_threshold`."""

    def __init__(self, start: float, step: float, win_rate_threshold: float):
        self.scale = min(start, 1.0)
        self.step = step
        self.win_rate_threshold = win_rate_threshold

    def update(self, win_rate: float) -> bool:
        """Record an epoch's win rate; returns whether the scale went up."""
        if self.scale >= 1.0 or win_rate < self.win_rate_threshold:
            return False
        self.scale = min(1.0, round(self.scale + self.step, 6))
        return True


@torch.no_grad()
def evaluate_losses(
    model: StateEncoder,
    buffer: ReplayBuffer,
    batch_size: int,
    hp_loss_weight: float,
    fight_progress_loss_weight: float,
    device: torch.device,
) -> dict[str, float]:
    """Mean losses over every state in `buffer` (no gradient)."""
    totals: dict[str, float] = {}
    n = len(buffer)
    for start in range(0, n, batch_size):
        batch_states = buffer.states[start:start + batch_size]
        batch_targets = buffer.targets[start:start + batch_size]
        losses = compute_losses(
            model(batch_states), batch_targets, hp_loss_weight, fight_progress_loss_weight, device)
        for k, v in losses.items():
            totals[k] = totals.get(k, 0.0) + v.item() * len(batch_states)
    return {k: v / n for k, v in totals.items()}


def self_play_epoch(
    worker: MctsWorker,
    model: StateEncoder,
    num_iterations_per_step: int,
    num_games: int,
    progress_weight: float,
) -> tuple[list, list, list]:
    """Run all games to completion using NN leaf evaluation."""
    step = 0
    pbar = tqdm.tqdm(total=num_games, desc="Self-play", unit="game")
    prev_active = num_games
    while worker.active_game_count() > 0:
        for _ in range(num_iterations_per_step):
            leaf_states = worker.select_leaves()
            if leaf_states:
                with torch.no_grad():
                    out = model(leaf_states)
                    values = out.value(progress_weight).cpu().tolist()
                worker.backprop(values)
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
    return worker.get_training_data()


def gaussian_nll_loss(mean: torch.Tensor, log_var: torch.Tensor, target: torch.Tensor) -> torch.Tensor:
    """Gaussian negative log-likelihood loss."""
    return 0.5 * (log_var + (target - mean) ** 2 / log_var.exp()).mean()


def fight_progress_loss(
    fight_progress_logits: torch.Tensor, outcome_target: torch.Tensor, d_target: torch.Tensor,
) -> torch.Tensor:
    """BCE on E[d | observed loss floor]: each lost game trains only the entry for
    the floor it died on; wins train nothing (a win's progress doesn't use d).
    BCE with a soft target in [0, 1] is minimized at the conditional mean."""
    lost = outcome_target != WIN_CLASS
    if not lost.any():
        return fight_progress_logits.sum() * 0.0
    logits = fight_progress_logits[lost].gather(1, outcome_target[lost].unsqueeze(1)).squeeze(1)
    return F.binary_cross_entropy_with_logits(logits, d_target[lost])


def compute_losses(
    out: ModelOutput,
    targets: list[Target],
    hp_loss_weight: float,
    fight_progress_loss_weight: float,
    device: torch.device,
) -> dict[str, torch.Tensor]:
    """Losses for whichever value head produced `out`. The "loss" key is the total."""
    if out.mean is not None:
        legacy = torch.tensor([t.legacy_value for t in targets], dtype=torch.float32, device=device)
        return {"loss": gaussian_nll_loss(out.mean, out.log_var, legacy)}

    outcome_target = torch.tensor([t.outcome_class for t in targets], dtype=torch.long, device=device)
    hp_target = torch.tensor([t.hp_at_floor_end for t in targets], dtype=torch.long, device=device)
    d_target = torch.tensor([t.fight_progress for t in targets], dtype=torch.float32, device=device)
    outcome_loss = F.cross_entropy(out.outcome_logits, outcome_target)
    hp_loss = F.cross_entropy(out.hp_logits, hp_target)
    d_loss = fight_progress_loss(out.fight_progress_logits, outcome_target, d_target)
    return {
        "loss": outcome_loss + hp_loss_weight * hp_loss + fight_progress_loss_weight * d_loss,
        "outcome_loss": outcome_loss,
        "hp_loss": hp_loss,
        "fight_progress_loss": d_loss,
        "mean_pred_win_prob": out.p_win().mean(),
    }


def main():
    parser = argparse.ArgumentParser(description="StS MCTS Training")
    parser.add_argument("--num-games", type=int, default=32)
    parser.add_argument("--num-roots", type=int, default=10)
    parser.add_argument("--exploration-constant", type=float, default=1.41)
    parser.add_argument("--iterations-per-step", type=int, default=100)
    parser.add_argument("--num-epochs", type=int, default=100)
    parser.add_argument("--train-steps-per-epoch", type=int, default=100)
    parser.add_argument("--batch-size", type=int, default=256)
    parser.add_argument("--lr", type=float, default=1e-3)
    parser.add_argument("--buffer-capacity", type=int, default=100_000)
    parser.add_argument("--keep-fraction", type=float, default=0.25,
                        help="Fraction of each game's states added to the replay buffer")
    parser.add_argument("--combat-only", action="store_true", default=False)
    parser.add_argument("--encounter", type=str, default="BoardGame:Jaw Worm (Easy)")
    parser.add_argument("--max-steps", type=int, default=500)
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
    parser.add_argument("--normalize-q", action=argparse.BooleanOptionalAction, default=True,
                        help="Rescale Q to each search tree's observed value range during selection")
    parser.add_argument("--val-fraction", type=float, default=0.1,
                        help="Fraction of self-play games held out of training to measure overfitting")
    parser.add_argument("--max-combat-turns", type=int, default=30,
                        help="A fight still going after this many turns ends the run as a loss (0: no cap)")
    parser.add_argument("--boss-hp-scale-start", type=float, default=0.2,
                        help="Curriculum: initial boss HP multiplier (1.0 disables the curriculum)")
    parser.add_argument("--boss-hp-scale-step", type=float, default=0.1,
                        help="Curriculum: how much the boss HP multiplier rises per step")
    parser.add_argument("--curriculum-win-rate", type=float, default=0.3,
                        help="Curriculum: self-play win rate at which the boss HP multiplier rises")
    args = parser.parse_args()

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    print(f"Using device: {device}")

    # Create a unique run directory with timestamp and key hyperparams
    timestamp = time.strftime("%Y-%m-%d_%H%M%S")
    run_name = f"{timestamp}_dim{args.model_dim}_lr{args.lr}"
    run_dir = os.path.join(args.runs_dir, run_name)
    checkpoint_dir = os.path.join(run_dir, "checkpoints")
    os.makedirs(checkpoint_dir, exist_ok=True)

    writer = SummaryWriter(log_dir=run_dir)
    print(f"Run directory: {run_dir}")

    config = StateEncoderConfig(
        model_dim=args.model_dim,
        num_heads=args.num_heads,
        num_layers=args.num_layers,
        value_head=args.value_head,
    )
    model = StateEncoder(config).to(device)
    optimizer = torch.optim.Adam(model.parameters(), lr=args.lr)
    replay_buffer = ReplayBuffer(capacity=args.buffer_capacity)
    # Held-out games from recent epochs, never trained on.
    val_buffer = ReplayBuffer(capacity=max(1, int(args.buffer_capacity * args.val_fraction)))
    split_rng = random.Random(0)
    curriculum = BossCurriculum(
        args.boss_hp_scale_start, args.boss_hp_scale_step, args.curriculum_win_rate)
    grad_steps = 0
    samples_trained = 0
    samples_added = 0
    games_added = 0

    num_params = sum(p.numel() for p in model.parameters())
    print(f"Model: {num_params} parameters, dim={args.model_dim}, "
          f"heads={args.num_heads}, layers={args.num_layers}")

    for epoch in tqdm.tqdm(range(args.num_epochs), desc="Epoch Idx"):
        t0 = time.time()

        # Self-play phase
        worker = MctsWorker(
            num_games=args.num_games,
            num_roots=args.num_roots,
            exploration_constant=args.exploration_constant,
            seed=epoch * 10000,
            combat_only=args.combat_only,
            encounter=args.encounter,
            max_steps=args.max_steps,
            value_head=args.value_head,
            progress_weight=args.progress_weight,
            normalize_q=args.normalize_q,
            boss_hp_scale=curriculum.scale,
            max_combat_turns=args.max_combat_turns,
        )
        boss_hp_scale = curriculum.scale

        model.eval()
        states, actions, game_results = self_play_epoch(
            worker, model, args.iterations_per_step, args.num_games, args.progress_weight)

        # Compute training targets from raw game results
        targets = compute_targets(states, actions, game_results)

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
            # A loss with HP left that didn't hit the step limit ended at the turn cap.
            turn_capped = sum(1 for r in game_results
                              if not r["victory"] and r["hp"] > 0 and not r["timed_out"])
            floors = [r["floor"] for r in game_results]
            avg_floor = sum(floors) / n
            max_floor = max(floors)
            avg_hp = sum(r["hp"] for r in game_results) / n
            avg_steps = sum(r["num_steps"] for r in game_results) / n

            reached_boss = sum(1 for r in game_results if r["floor"] >= MAX_FLOOR)
            losses_d = [r["fight_progress"] for r in game_results if not r["victory"]]
            if losses_d:
                writer.add_scalar("selfplay/death_fight_progress", sum(losses_d) / len(losses_d), epoch)
            boss_d = [r["fight_progress"] for r in game_results
                      if not r["victory"] and r["floor"] >= MAX_FLOOR]
            if boss_d:
                writer.add_scalar("selfplay/boss_death_fight_progress", sum(boss_d) / len(boss_d), epoch)

            writer.add_scalar("selfplay/win_rate", wins / n, epoch)
            writer.add_scalar("selfplay/reached_boss_rate", reached_boss / n, epoch)
            writer.add_scalar("selfplay/boss_win_rate", wins / reached_boss if reached_boss else 0.0, epoch)
            writer.add_scalar("selfplay/avg_floor", avg_floor, epoch)
            writer.add_scalar("selfplay/max_floor", max_floor, epoch)
            writer.add_scalar("selfplay/avg_hp_at_end", avg_hp, epoch)
            writer.add_scalar("selfplay/avg_steps", avg_steps, epoch)
            writer.add_scalar("selfplay/timed_out", timed_out, epoch)
            writer.add_scalar("selfplay/turn_capped", turn_capped, epoch)
            writer.add_histogram("selfplay/floor_distribution", torch.tensor(floors, dtype=torch.float32), epoch)

            writer.add_scalar("curriculum/boss_hp_scale", boss_hp_scale, epoch)
            if curriculum.update(wins / n):
                print(f"  curriculum: boss HP scale {boss_hp_scale} -> {curriculum.scale}")

            print(f"  games={n}, wins={wins}/{n}, boss_hp_scale={boss_hp_scale}, "
                  f"timed_out={timed_out}, turn_capped={turn_capped}, avg_floor={avg_floor:.1f}, "
                  f"floors={floors}")

        selfplay_time = time.time() - t0

        # Training phase
        if len(replay_buffer) < args.batch_size:
            print(f"Epoch {epoch}: {len(states)} states, buffer={len(replay_buffer)}, "
                  f"selfplay={selfplay_time:.1f}s (skipping training, buffer too small)")
            continue

        model.train()
        t1 = time.time()
        totals: dict[str, float] = {}
        for _ in range(args.train_steps_per_epoch):
            batch_states, batch_targets = replay_buffer.sample(args.batch_size)

            out = model(batch_states)
            losses = compute_losses(
                out, batch_targets, args.hp_loss_weight, args.fight_progress_loss_weight, device)

            optimizer.zero_grad()
            losses["loss"].backward()
            optimizer.step()
            grad_steps += 1
            samples_trained += len(batch_states)
            for k, v in losses.items():
                totals[k] = totals.get(k, 0.0) + v.item()

        steps = args.train_steps_per_epoch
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
                args.fight_progress_loss_weight, device)
            train_sample = ReplayBuffer(capacity=len(val_buffer))
            train_sample.add_batch(*replay_buffer.sample(len(val_buffer)))
            train_eval_losses = evaluate_losses(
                model, train_sample, args.batch_size, args.hp_loss_weight,
                args.fight_progress_loss_weight, device)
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
              f"buffer={len(replay_buffer)}, selfplay={selfplay_time:.1f}s, train={train_time:.1f}s")

        # Checkpoint every 10 epochs
        if (epoch + 1) % 10 == 0:
            path = os.path.join(checkpoint_dir, f"model_epoch{epoch+1}.pt")
            torch.save({"config": config, "state_dict": model.state_dict()}, path)
            print(f"  Saved checkpoint: {path}")

    writer.close()


if __name__ == "__main__":
    main()
