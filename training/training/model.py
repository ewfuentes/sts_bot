"""Value network and state featurization for StS combat."""

import math
from typing import NamedTuple

import torch
import torch.nn as nn
import msgspec

import sts_simulator as sts


def fourier_encode(
    x: torch.Tensor, num_freqs: int, min_freq: float = 1e-3, max_freq: float = 1000.0,
) -> torch.Tensor:
    """Encode scalar values using sinusoidal features.

    One encoding for every number, integer or fractional. Frequencies are in
    cycles per unit: the lowest (one cycle per 1000 units) is nearly linear over
    the game's ranges, so nearby values get similar features and "more" has a
    direction the network can learn; the highest resolve fractional values.

    Args:
        x: Tensor of any shape (...,)
        num_freqs: Number of frequency bands. Output dim is 2 * num_freqs.
        min_freq, max_freq: Frequencies are log-spaced between these, in cycles per unit.

    Returns:
        Tensor of shape (..., 2 * num_freqs) with [sin, cos] pairs.
    """
    freqs = torch.logspace(math.log10(min_freq), math.log10(max_freq), num_freqs, device=x.device)
    angles = x.unsqueeze(-1) * freqs * (2 * math.pi)
    return torch.cat([angles.sin(), angles.cos()], dim=-1)


class StateEncoderConfig(msgspec.Struct):
    model_dim: int
    num_heads: int
    num_layers: int
    # "gaussian": legacy (mean, log_var) regression of floor + hp/max_hp.
    # "outcome": classification over outcome classes plus an auxiliary HP head.
    # Defaults to "gaussian" so checkpoints saved before this field existed still load.
    value_head: str = "gaussian"


VALUE_HEADS = ("gaussian", "outcome")


def _device(embedding: nn.Embedding) -> torch.device:
    return embedding.weight.device


def _embed(embedding: nn.Embedding, indices: torch.Tensor) -> torch.Tensor:
    """Look up embeddings, moving indices to the embedding's device."""
    return embedding(indices.to(_device(embedding)))


def _padding_mask(lengths, max_len: int, device: torch.device) -> torch.Tensor:
    """(batch, max_len) bool mask, True at padding: position >= that row's length.

    Built in one vectorized op; a per-row Python loop costs one GPU kernel per row.
    """
    lengths = torch.as_tensor(lengths, dtype=torch.long, device=device)
    return torch.arange(max_len, device=device).unsqueeze(0) >= lengths.unsqueeze(1)


# boss_hp_scale is the curriculum's boss-HP multiplier: the same state is worth
# more against a weaker boss, so the network has to see it.
PLAYER_FIELDS = ["hp", "max_hp", "gold", "floor", "boss_hp_scale"]

# Outcome classes: index f (0..=MAX_FLOOR) = lost on floor f, last index = win.
MAX_FLOOR = sts.MAX_FLOOR
WIN_CLASS = MAX_FLOOR + 1
NUM_OUTCOMES = MAX_FLOOR + 2

# Auxiliary HP head: classification over HP at the end of the current floor.
HP_CLASSES = 32

# Readout tokens: the run heads read RUN_READOUT, the combat heads COMBAT_READOUT.
RUN_READOUT, COMBAT_READOUT = 0, 1
NUM_READOUTS = 2


def outcome_class(victory: bool, floor: int) -> int:
    """Map a game result to its outcome class. Timeouts count as losses."""
    if victory:
        return WIN_CLASS
    return min(max(floor, 0), MAX_FLOOR)


def utility(
    outcome_logits: torch.Tensor,
    fight_progress_logits: torch.Tensor,
    progress_weight: float,
) -> torch.Tensor:
    """Expected utility in [0, 1].

    outcome_logits: (batch, NUM_OUTCOMES), over "lost on floor f" and win.
    fight_progress_logits: (batch, WIN_CLASS); sigmoid of entry f is
        E[d | lost on floor f], where d is the fraction of enemy HP removed in
        the fight the run died in.

    U = progress_weight * E[progress] + (1 - progress_weight) * P(win), where a
    loss on floor f has progress (f + d) / (MAX_FLOOR + 1) and a win has
    progress 1. Progress is linear in d, so the conditional means are enough:
    E[progress] = sum_f p_f (f + E[d | f]) / (MAX_FLOOR + 1) + P(win).
    Must match `outcome_utility` in simulator/src/mcts_adapter.rs.
    """
    probs = outcome_logits.softmax(dim=-1)
    loss_probs = probs[:, :WIN_CLASS]
    p_win = probs[:, WIN_CLASS]
    floors = torch.arange(WIN_CLASS, device=probs.device, dtype=probs.dtype)
    loss_progress = (floors + fight_progress_logits.sigmoid()) / (MAX_FLOOR + 1)
    expected_progress = (loss_probs * loss_progress).sum(dim=-1) + p_win
    return progress_weight * expected_progress + (1.0 - progress_weight) * p_win


class ModelOutput(NamedTuple):
    # Set when value_head == "outcome".
    outcome_logits: torch.Tensor | None = None  # (batch, NUM_OUTCOMES)
    fight_progress_logits: torch.Tensor | None = None  # (batch, WIN_CLASS); see utility()
    hp_logits: torch.Tensor | None = None  # (batch, HP_CLASSES)
    combat_win_logits: torch.Tensor | None = None  # (batch,); meaningful only in combat
    combat_hp_logits: torch.Tensor | None = None  # (batch, HP_CLASSES); HP when the fight ends
    # Set when value_head == "gaussian".
    mean: torch.Tensor | None = None  # (batch,)
    log_var: torch.Tensor | None = None  # (batch,)

    def value(self, progress_weight: float) -> torch.Tensor:
        """Scalar value used by the search, on the same scale as the Rust terminal values."""
        if self.outcome_logits is not None:
            return utility(self.outcome_logits, self.fight_progress_logits, progress_weight)
        return self.mean

    def p_win(self) -> torch.Tensor | None:
        if self.outcome_logits is None:
            return None
        return self.outcome_logits.softmax(dim=-1)[:, WIN_CLASS]


class StateEncoder(nn.Module):
    def __init__(self, config):
        super().__init__()
        encoder_layer = nn.TransformerEncoderLayer(
            d_model=config.model_dim,
            nhead=config.num_heads,
            dim_feedforward=config.model_dim * 4,
            batch_first=True,
            norm_first=True)
        self.encoder = nn.TransformerEncoder(encoder_layer, config.num_layers)
        self.model_dim = config.model_dim

        if config.value_head not in VALUE_HEADS:
            raise ValueError(f"Unknown value_head {config.value_head!r}; expected one of {VALUE_HEADS}")
        self.value_head_type = config.value_head

        def mlp_head(out_dim: int) -> nn.Sequential:
            return nn.Sequential(
                nn.Linear(config.model_dim, config.model_dim),
                nn.ReLU(),
                nn.Linear(config.model_dim, out_dim),
            )

        if config.value_head == "gaussian":
            self.value_head = mlp_head(2)  # [mean, log_variance]
        else:
            self.outcome_head = mlp_head(NUM_OUTCOMES)
            # E[d | lost on floor f] per loss class, as logits. Used by search via utility().
            self.fight_progress_head = mlp_head(WIN_CLASS)
            # Auxiliary head: trained for representation learning, not used by search.
            self.hp_head = mlp_head(HP_CLASSES)
            # Combat readout heads (trained, not yet used by search): whether the
            # fight in progress is won, and HP when it ends (0 if lost).
            self.combat_win_head = mlp_head(1)
            self.combat_hp_head = mlp_head(HP_CLASSES)

        # Learned readout tokens prepended to every sequence; the heads read
        # their encoder outputs instead of a mean over all tokens. Index 0 feeds
        # the run heads, index 1 the combat heads.
        self.readout_tokens = nn.Parameter(torch.randn(NUM_READOUTS, config.model_dim) * 0.02)

        COMBAT_SCALAR_FIELDS = ["block", "energy", "die_roll", "turn"]
        self.combat_scalar_fields = COMBAT_SCALAR_FIELDS
        MONSTER_SCALAR_FIELDS = ["monster_hp", "monster_max_hp", "monster_block", "monster_damage", "monster_hits"]
        self.monster_scalar_fields = MONSTER_SCALAR_FIELDS
        MAX_MONSTERS = 4
        self.max_monsters = MAX_MONSTERS
        TOKEN_TYPES = (PLAYER_FIELDS
                       + ["deck", "hand", "draw", "discard", "exhaust"]
                       + COMBAT_SCALAR_FIELDS
                       + MONSTER_SCALAR_FIELDS
                       + ["monster_id", "monster_intent"]
                       + [f"monster_{i}" for i in range(MAX_MONSTERS)]
                       + ["player_power", "monster_power"]
                       + ["potion", "relic"])
        self.idx_from_token_type = {x: i for i, x in enumerate(TOKEN_TYPES)}
        self.token_type_embedding = nn.Embedding(len(TOKEN_TYPES), self.model_dim)

        self.idx_from_card_id = {x: i for i, x in enumerate(sts.all_card_ids())}
        self.card_id_embedding = nn.Embedding(len(self.idx_from_card_id), self.model_dim)

        self.idx_from_monster_id = {x: i for i, x in enumerate(sts.all_monster_ids())}
        self.monster_id_embedding = nn.Embedding(len(self.idx_from_monster_id), self.model_dim)

        self.idx_from_power_id = {x: i for i, x in enumerate(sts.all_power_ids())}
        self.power_id_embedding = nn.Embedding(len(self.idx_from_power_id), self.model_dim)

        self.idx_from_potion_id = {x: i for i, x in enumerate(sts.all_potion_ids())}
        self.idx_from_relic_id = {x: i for i, x in enumerate(sts.all_relic_ids())}
        self.id_embeddings = nn.ModuleDict({
            "potion": nn.Embedding(len(self.idx_from_potion_id), self.model_dim),
            "relic": nn.Embedding(len(self.idx_from_relic_id), self.model_dim),
        })

        # 4 intent types: UNKNOWN=0, ATTACK=1, ATTACK_BUFF=2, BUFF=3
        self.intent_embedding = nn.Embedding(4, self.model_dim)

    @property
    def device(self) -> torch.device:
        return self.token_type_embedding.weight.device

    def _featurize_player_scalars(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor]:
        """Player scalar fields -> (batch, len(PLAYER_FIELDS), model_dim) tokens, all unmasked."""
        num_freqs = self.model_dim // 2
        dev = self.device
        player_vals = torch.tensor(td.player_scalars)
        player_encoded = fourier_encode(player_vals, num_freqs).to(dev)
        player_type_indices = torch.tensor([self.idx_from_token_type[f] for f in PLAYER_FIELDS])
        tokens = player_encoded + _embed(self.token_type_embedding, player_type_indices).unsqueeze(0)
        mask = torch.zeros(batch, len(PLAYER_FIELDS), dtype=torch.bool, device=dev)
        return tokens, mask

    def _featurize_id_set(
        self, ids: list[list[int]], lengths: list[int], token_type: str,
    ) -> tuple[torch.Tensor, torch.Tensor] | None:
        """A padded set of IDs (potions or relics) -> (batch, max_len, model_dim)
        tokens: ID embedding + token-type embedding. None if every set is empty."""
        dev = self.device
        indices = torch.tensor(ids, dtype=torch.long)
        if indices.ndim < 2 or indices.shape[1] == 0:
            return None
        tokens = (_embed(self.id_embeddings[token_type], indices)
                  + _embed(self.token_type_embedding,
                           torch.tensor(self.idx_from_token_type[token_type])).unsqueeze(0).unsqueeze(0))
        mask = _padding_mask(lengths, indices.shape[1], dev)
        return tokens, mask

    def _featurize_deck(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Deck cards -> (batch, max_deck, model_dim) tokens, or None if empty."""
        dev = self.device
        deck_indices = torch.tensor(td.deck_card_indices, dtype=torch.long)
        if deck_indices.shape[1] == 0:
            return None
        tokens = (_embed(self.card_id_embedding, deck_indices)
                  + _embed(self.token_type_embedding,
                           torch.tensor(self.idx_from_token_type["deck"])).unsqueeze(0).unsqueeze(0))
        mask = _padding_mask(td.deck_lengths, deck_indices.shape[1], dev)
        return tokens, mask

    def _featurize_combat_scalars(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor]:
        """Combat scalars (block, energy, die_roll, turn) -> (batch, 4, model_dim) tokens.
        Masked for non-combat states."""
        num_freqs = self.model_dim // 2
        dev = self.device
        combat_vals = torch.tensor(td.combat_scalars)
        combat_encoded = fourier_encode(combat_vals, num_freqs).to(dev)
        combat_type_indices = torch.tensor([self.idx_from_token_type[f] for f in self.combat_scalar_fields])
        tokens = combat_encoded + _embed(self.token_type_embedding, combat_type_indices).unsqueeze(0)
        mask = torch.tensor([[not ic] * 4 for ic in td.in_combat], dtype=torch.bool, device=dev)
        return tokens, mask

    def _featurize_card_piles(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Card piles (hand/draw/discard/exhaust) -> tokens, or None if empty."""
        dev = self.device
        pile_card_idx = torch.tensor(td.pile_card_indices, dtype=torch.long)
        if pile_card_idx.shape[1] == 0:
            return None
        pile_type_map = torch.tensor([
            self.idx_from_token_type["hand"],
            self.idx_from_token_type["draw"],
            self.idx_from_token_type["discard"],
            self.idx_from_token_type["exhaust"],
        ], dtype=torch.long)
        pile_type_idx = pile_type_map[torch.tensor(td.pile_type_indices, dtype=torch.long)]
        tokens = (_embed(self.card_id_embedding, pile_card_idx)
                  + _embed(self.token_type_embedding, pile_type_idx))
        mask = _padding_mask(td.pile_lengths, pile_card_idx.shape[1], dev)
        return tokens, mask

    def _featurize_monsters(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Alive monsters -> 1 ID token + scalar tokens per monster, or None if empty."""
        num_freqs = self.model_dim // 2
        dev = self.device
        max_m = max(td.monster_counts) if td.monster_counts else 0
        if max_m == 0:
            return None

        num_scalars = len(self.monster_scalar_fields)
        tokens_per_m = 1 + num_scalars
        max_monster_tokens = int(max_m) * tokens_per_m

        monster_pos_type_indices = [self.idx_from_token_type[f"monster_{p}"] for p in range(self.max_monsters)]
        monster_id_type_idx = self.idx_from_token_type["monster_id"]
        scalar_type_indices = [self.idx_from_token_type[f] for f in self.monster_scalar_fields]

        m_id_idx = torch.tensor(td.monster_id_indices, dtype=torch.long)
        m_pos_idx = torch.tensor(td.monster_position_indices, dtype=torch.long)
        m_scalars = torch.tensor(td.monster_scalars)

        id_embeds = _embed(self.monster_id_embedding, m_id_idx)
        id_type_embed = _embed(self.token_type_embedding, torch.tensor(monster_id_type_idx))
        pos_type_lut = torch.tensor(monster_pos_type_indices, dtype=torch.long)
        pos_embeds = _embed(self.token_type_embedding, pos_type_lut[m_pos_idx])

        scalar_type_embeds = _embed(self.token_type_embedding,
                                    torch.tensor(scalar_type_indices, dtype=torch.long))
        scalar_encoded = fourier_encode(m_scalars, num_freqs).to(dev)

        m_tokens = torch.zeros(batch, max_monster_tokens, self.model_dim, device=dev)

        for j in range(int(max_m)):
            offset = j * tokens_per_m
            m_tokens[:, offset] = id_embeds[:, j] + id_type_embed + pos_embeds[:, j]
            for k in range(num_scalars):
                m_tokens[:, offset + 1 + k] = (scalar_encoded[:, j, k]
                                                + scalar_type_embeds[k]
                                                + pos_embeds[:, j])

        m_mask = _padding_mask([int(n) * tokens_per_m for n in td.monster_counts],
                               max_monster_tokens, dev)
        return m_tokens, m_mask

    def _featurize_monster_intents(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Monster intents -> 1 token per alive monster, or None if empty."""
        dev = self.device
        max_m = max(td.monster_counts) if td.monster_counts else 0
        if max_m == 0:
            return None

        intent_idx = torch.tensor(td.monster_intent_indices, dtype=torch.long)  # (batch, max_m)
        m_pos_idx = torch.tensor(td.monster_position_indices, dtype=torch.long)
        pos_type_lut = torch.tensor(
            [self.idx_from_token_type[f"monster_{p}"] for p in range(self.max_monsters)],
            dtype=torch.long)
        intent_type_embed = _embed(self.token_type_embedding,
                                   torch.tensor(self.idx_from_token_type["monster_intent"]))

        tokens = (_embed(self.intent_embedding, intent_idx)
                  + intent_type_embed
                  + _embed(self.token_type_embedding, pos_type_lut[m_pos_idx]))
        mask = _padding_mask(td.monster_counts, int(max_m), dev)
        return tokens, mask

    def _featurize_player_powers(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Player powers -> 1 token per active power. Only present powers are included."""
        num_freqs = self.model_dim // 2
        dev = self.device
        max_pp = max(td.player_power_counts) if td.player_power_counts else 0
        if max_pp == 0:
            return None

        power_idx = torch.tensor(td.player_power_indices, dtype=torch.long)  # (batch, max_pp)
        amounts = torch.tensor(td.player_power_amounts)  # (batch, max_pp)
        encoded = fourier_encode(amounts, num_freqs).to(dev)  # (batch, max_pp, dim)

        tokens = (encoded
                  + _embed(self.power_id_embedding, power_idx)
                  + _embed(self.token_type_embedding,
                           torch.tensor(self.idx_from_token_type["player_power"])))
        mask = _padding_mask(td.player_power_counts, int(max_pp), dev)
        return tokens, mask

    def _featurize_monster_powers(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Monster powers -> 1 token per active power per monster. Sparse representation."""
        num_freqs = self.model_dim // 2
        dev = self.device
        max_mp = max(td.monster_power_counts) if td.monster_power_counts else 0
        if max_mp == 0:
            return None

        power_idx = torch.tensor(td.monster_power_indices, dtype=torch.long)  # (batch, max_mp)
        amounts = torch.tensor(td.monster_power_amounts)  # (batch, max_mp)
        pos_idx = torch.tensor(td.monster_power_positions, dtype=torch.long)  # (batch, max_mp)
        encoded = fourier_encode(amounts, num_freqs).to(dev)  # (batch, max_mp, dim)

        pos_type_lut = torch.tensor(
            [self.idx_from_token_type[f"monster_{p}"] for p in range(self.max_monsters)],
            dtype=torch.long)

        tokens = (encoded
                  + _embed(self.power_id_embedding, power_idx)
                  + _embed(self.token_type_embedding, pos_type_lut[pos_idx])
                  + _embed(self.token_type_embedding,
                           torch.tensor(self.idx_from_token_type["monster_power"])))
        mask = _padding_mask(td.monster_power_counts, int(max_mp), dev)
        return tokens, mask

    def featurize_game_state(self, states: list[sts.GameState]) -> tuple[torch.Tensor, torch.Tensor]:
        """Extract token features from a batch of game states.

        Returns (tokens, mask) where tokens is (batch, seq_len, model_dim)
        and mask is (batch, seq_len) with True for padding positions.
        """
        td = sts.extract_token_data(states, list(self.idx_from_card_id.keys()),
                                    list(self.idx_from_monster_id.keys()),
                                    list(self.idx_from_power_id.keys()),
                                    list(self.idx_from_potion_id.keys()),
                                    list(self.idx_from_relic_id.keys()))
        batch = len(states)
        all_tokens = []
        all_masks = []

        # Player scalars
        tokens, mask = self._featurize_player_scalars(td, batch)
        all_tokens.append(tokens)
        all_masks.append(mask)

        # Deck cards
        result = self._featurize_deck(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        # Potions and relics
        for ids, lengths, token_type in [
            (td.potion_indices, td.potion_lengths, "potion"),
            (td.relic_indices, td.relic_lengths, "relic"),
        ]:
            result = self._featurize_id_set(ids, lengths, token_type)
            if result is not None:
                all_tokens.append(result[0])
                all_masks.append(result[1])

        # Combat scalars
        tokens, mask = self._featurize_combat_scalars(td, batch)
        all_tokens.append(tokens)
        all_masks.append(mask)

        # Card piles
        result = self._featurize_card_piles(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        # Monsters (ID + scalars)
        result = self._featurize_monsters(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        # Monster intents
        result = self._featurize_monster_intents(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        # Player powers
        result = self._featurize_player_powers(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        # Monster powers
        result = self._featurize_monster_powers(td, batch)
        if result is not None:
            all_tokens.append(result[0])
            all_masks.append(result[1])

        tokens = torch.cat(all_tokens, dim=1)
        mask = torch.cat(all_masks, dim=1)
        return tokens, mask

    def forward(self, states: list[sts.GameState]) -> ModelOutput:
        """Returns the head outputs for this model's value_head type (see ModelOutput)."""
        features, mask = self.featurize_game_state(states)
        batch = features.shape[0]

        readouts = self.readout_tokens.unsqueeze(0).expand(batch, -1, -1)
        features = torch.cat([readouts, features], dim=1)
        mask = torch.cat([torch.zeros(batch, NUM_READOUTS, dtype=torch.bool, device=mask.device), mask], dim=1)

        encoded = self.encoder(features, src_key_padding_mask=mask, is_causal=False)
        run = encoded[:, RUN_READOUT]
        combat = encoded[:, COMBAT_READOUT]

        if self.value_head_type == "gaussian":
            out = self.value_head(run)  # (batch, 2)
            return ModelOutput(mean=out[:, 0], log_var=out[:, 1])
        return ModelOutput(
            outcome_logits=self.outcome_head(run),
            fight_progress_logits=self.fight_progress_head(run),
            hp_logits=self.hp_head(run),
            combat_win_logits=self.combat_win_head(combat).squeeze(-1),
            combat_hp_logits=self.combat_hp_head(combat),
        )
