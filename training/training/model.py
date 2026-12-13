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
    # Policy head over legal actions (prior for the search). Defaults to False
    # so checkpoints saved before this field existed still load.
    policy_head: bool = False
    # Card vocabulary: card_id_embedding's row order. None means LEGACY_CARD_IDS,
    # the vocabulary of checkpoints saved before it was recorded: they unpickle
    # with this default, so it can't be the current vocabulary. New models
    # should pass card_ids=sts.all_card_ids(), or new cards read as stand-ins.
    card_ids: list[str] | None = None
    # Relic vocabulary: id_embeddings["relic"]'s row order. None means LEGACY_RELIC_IDS
    # (pre-canonicalization 86-entry vocab) so existing checkpoints keep loading.
    relic_ids: list[str] | None = None
    # Power vocabulary: power_id_embedding's row order. None means LEGACY_POWER_IDS.
    power_ids: list[str] | None = None
    # Policy action_kind_embedding rows. None means LEGACY_NUM_ACTION_KINDS (31).
    num_action_kinds: int | None = None
    # Encode relic counters/charges via Fourier features added to relic tokens
    # (mirrors power amounts). Defaults to False so older checkpoints keep exact outputs.
    relic_state_features: bool = False



VALUE_HEADS = ("gaussian", "outcome")

# Cards added to the simulator after a model's vocabulary was fixed, and the
# card each reads as for a model that doesn't know it.
CARD_STAND_INS = {
    curse: "AscendersBane"
    for curse in ["BGInjury", "BGClumsy", "BGParasite", "BGRegret", "BGWrithe",
                  "BGDoubt", "BGPain", "BGShame", "BGDecay"]
}
# The card vocabulary before it was recorded in checkpoints.
LEGACY_CARD_IDS = sorted(set(sts.all_card_ids()) - set(CARD_STAND_INS))

# Relic vocabulary before ID canonicalization (commit 5056419, 86 entries).
LEGACY_RELIC_IDS = [
    "BGAkabeko", "BGAnchor", "BGAstrolabe", "BGBag of Preparation", "BGBagOfPreparation",
    "BGBirdFacedUrn", "BGBlack Blood", "BGBlackBlood", "BGBlood Vial", "BGBloodVial",
    "BGBlueCandle", "BGCalipers", "BGCallingBell", "BGCaptainsWheel", "BGCentennialPuzzle",
    "BGCharonsAshes", "BGCoffeeDripper", "BGCursedKey", "BGDeadBranch", "BGDollysMirror",
    "BGDuVuDoll", "BGDuality", "BGEctoplasm", "BGEmptyCage", "BGEnchiridion",
    "BGEternalFeather", "BGFrozenCore", "BGFusionHammer", "BGGamblingChip", "BGGolden Idol",
    "BGGoldenEye", "BGGoldenIdol", "BGGremlinHorn", "BGHappyFlower", "BGHolyWater",
    "BGHornCleat", "BGIceCream", "BGIncenseBurner", "BGInkBottle", "BGLantern",
    "BGMarkOfPain", "BGMeat on the Bone", "BGMeatOnTheBone", "BGMercuryHourglass", "BGMoltenEgg2",
    "BGMummifiedHand", "BGMutagenic Strength", "BGMutagenicStrength", "BGNecronomicon",
    "BGNilrysCodex", "BGNinjaScroll", "BGOddlySmoothStone", "BGOldCoin", "BGOmamori",
    "BGOrichalcum", "BGOrrery", "BGPandorasBox", "BGPeacePipe", "BGPenNib",
    "BGPocketwatch", "BGRedMask", "BGRedSkull", "BGRegalPillow", "BGRingOfTheSerpent",
    "BGRunicPyramid", "BGSelfFormingClay", "BGSneckoEye", "BGSozu", "BGSsserpentHead",
    "BGStoneCalendar", "BGStrikeDummy", "BGSundial", "BGTheAbacus", "BGTheBoot",
    "BGTheCourier", "BGTinyHouse", "BGToolbox", "BGToxicEgg2", "BGTungstenRod",
    "BGVajra", "BGWarPaint", "BGWhetstone", "BGWhiteBeast", "BGWingBoots",
    "BGWristBlade", "BoardGame:BurningBlood",
]

# Canonical mod relic IDs missing from LEGACY_RELIC_IDS mapped to their old pool ID
# (or a neutral stand-in for BoardGame:BGTheDieRelic).
RELIC_STAND_INS = {
    "BGBird Faced Urn": "BGBirdFacedUrn",
    "BGBlue Candle": "BGBlueCandle",
    "BGDead Branch": "BGDeadBranch",
    "BGDu-Vu Doll": "BGDuVuDoll",
    "BGGambling Chip": "BGGamblingChip",
    "BGGremlin Horn": "BGGremlinHorn",
    "BGHappy Flower": "BGHappyFlower",
    "BGIce Cream": "BGIceCream",
    "BGIncense Burner": "BGIncenseBurner",
    "BGMercury Hourglass": "BGMercuryHourglass",
    "BGMolten Egg 2": "BGMoltenEgg2",
    "BGMummified Hand": "BGMummifiedHand",
    "BGNilry's Codex": "BGNilrysCodex",
    "BGOddly Smooth Stone": "BGOddlySmoothStone",
    "BGOld Coin": "BGOldCoin",
    "BGPeace Pipe": "BGPeacePipe",
    "BGPen Nib": "BGPenNib",
    "BGRed Skull": "BGRedSkull",
    "BGRegal Pillow": "BGRegalPillow",
    "BGRunic Pyramid": "BGRunicPyramid",
    "BGSelf Forming Clay": "BGSelfFormingClay",
    "BGToxic Egg 2": "BGToxicEgg2",
    "BGWar Paint": "BGWarPaint",
    "BGWingedGreaves": "BGWingBoots",
    "BGCalling Bell": "BGCallingBell",
    "BGCoffee Dripper": "BGCoffeeDripper",
    "BGCursed Key": "BGCursedKey",
    "BGEmpty Cage": "BGEmptyCage",
    "BGFusion Hammer": "BGFusionHammer",
    "BGPandora's Box": "BGPandorasBox",
    "BGRing of the Serpent": "BGRingOfTheSerpent",
    "BGSnecko Eye": "BGSneckoEye",
    "BGTiny House": "BGTinyHouse",
    "BGWhite Beast Statue": "BGWhiteBeast",
    # Every Ironclad run already holds BurningBlood, so mapping Loaded Die to it
    # adds no false block/effect signal for legacy checkpoints.
    "BoardGame:BGTheDieRelic": "BoardGame:BurningBlood",
}

# Power vocabulary before it was recorded in checkpoints (commit 5056419, 24 entries).
LEGACY_POWER_IDS = [
    "Angry", "BGAnger", "BGBerserk", "BGBurst", "BGCombust", "BGCorruption",
    "BGCurlUp", "BGDarkEmbrace", "BGDoubleAttack", "BGIntangible", "BGJuggernaut",
    "BGSharpHide", "BGSplit", "BGSporeCloud", "BGWeakened", "Barricade",
    "DemonForm", "Evolve", "FeelNoPain", "FireBreathing", "LoseStrength",
    "Metallicize", "NoDrawPower", "Ritual",
]

# Powers added after LEGACY_POWER_IDS, mapped to a stand-in in LEGACY_POWER_IDS.
POWER_STAND_INS: dict[str, str] = {}

LEGACY_NUM_ACTION_KINDS = 31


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
    # Set when policy_head: one logit per legal action, in available_actions()
    # order, -inf at padding. (batch, max_actions)
    policy_logits: torch.Tensor | None = None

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

        card_ids = config.card_ids if config.card_ids is not None else LEGACY_CARD_IDS
        self.idx_from_card_id = {x: i for i, x in enumerate(card_ids)}
        self.card_id_embedding = nn.Embedding(len(self.idx_from_card_id), self.model_dim)
        # Simulator cards this vocabulary lacks, read as a stand-in it has.
        self.card_aliases = {card: stand_in for card, stand_in in CARD_STAND_INS.items()
                             if card not in self.idx_from_card_id and stand_in in self.idx_from_card_id}

        self.idx_from_monster_id = {x: i for i, x in enumerate(sts.all_monster_ids())}
        self.monster_id_embedding = nn.Embedding(len(self.idx_from_monster_id), self.model_dim)

        power_ids = config.power_ids if config.power_ids is not None else LEGACY_POWER_IDS
        self.idx_from_power_id = {x: i for i, x in enumerate(power_ids)}
        self.power_id_embedding = nn.Embedding(len(self.idx_from_power_id), self.model_dim)
        self.power_aliases = {power: stand_in for power, stand_in in POWER_STAND_INS.items()
                              if power not in self.idx_from_power_id and stand_in in self.idx_from_power_id}

        self.idx_from_potion_id = {x: i for i, x in enumerate(sts.all_potion_ids())}
        relic_ids = config.relic_ids if config.relic_ids is not None else LEGACY_RELIC_IDS
        self.idx_from_relic_id = {x: i for i, x in enumerate(relic_ids)}
        self.relic_aliases = {relic: stand_in for relic, stand_in in RELIC_STAND_INS.items()
                              if relic not in self.idx_from_relic_id and stand_in in self.idx_from_relic_id}
        self.relic_state_features = config.relic_state_features
        self.id_embeddings = nn.ModuleDict({
            "potion": nn.Embedding(len(self.idx_from_potion_id), self.model_dim),
            "relic": nn.Embedding(len(self.idx_from_relic_id), self.model_dim),
        })

        # 4 intent types: UNKNOWN=0, ATTACK=1, ATTACK_BUFF=2, BUFF=3
        self.intent_embedding = nn.Embedding(4, self.model_dim)

        # Policy head (see _policy_logits). Actions on a screen of options (rewards,
        # map, events, sub-screen picks, End Turn) are tokens in the sequence;
        # playing a card or using/discarding a potion points at that card's or
        # potion's token instead.
        self.has_policy_head = config.policy_head
        self.num_action_kinds = (config.num_action_kinds if config.num_action_kinds is not None
                                 else LEGACY_NUM_ACTION_KINDS)
        if config.policy_head:
            _, num_labels, num_map_kinds = sts.action_vocab_sizes()
            self.action_kind_embedding = nn.Embedding(self.num_action_kinds, self.model_dim)
            self.action_label_embedding = nn.Embedding(num_labels, self.model_dim)
            self.action_map_embedding = nn.Embedding(num_map_kinds, self.model_dim)
            self.policy_head = mlp_head(1)

    @property
    def device(self) -> torch.device:
        return self.token_type_embedding.weight.device

    def _type_embed(self, *names: str) -> torch.Tensor:
        """(len(names), model_dim) token-type embeddings. The index tensor is
        cached on the device: building it per call costs a host-to-device copy."""
        cache = self.__dict__.setdefault("_type_idx_cache", {})
        idx = cache.get(names)
        if idx is None or idx.device != self.device:
            idx = torch.tensor([self.idx_from_token_type[n] for n in names], device=self.device)
            cache[names] = idx
        return self.token_type_embedding(idx)

    def _monster_pos_embed(self) -> torch.Tensor:
        """(max_monsters, model_dim): the monster_{p} position embeddings."""
        return self._type_embed(*(f"monster_{p}" for p in range(self.max_monsters)))

    def _featurize_player_scalars(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor]:
        """Player scalar fields -> (batch, len(PLAYER_FIELDS), model_dim) tokens, all unmasked."""
        num_freqs = self.model_dim // 2
        dev = self.device
        player_vals = torch.tensor(td.player_scalars, device=dev)
        tokens = fourier_encode(player_vals, num_freqs) + self._type_embed(*PLAYER_FIELDS).unsqueeze(0)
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
        tokens = _embed(self.id_embeddings[token_type], indices) + self._type_embed(token_type)
        mask = _padding_mask(lengths, indices.shape[1], dev)
        return tokens, mask

    def _featurize_relics(self, td: sts.TokenData) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Relic tokens: ID + type embedding, plus Fourier-encoded counter/charge when enabled."""
        if not self.relic_state_features:
            return self._featurize_id_set(td.relic_indices, td.relic_lengths, "relic")
        dev = self.device
        indices = torch.tensor(td.relic_indices, dtype=torch.long)
        if indices.ndim < 2 or indices.shape[1] == 0:
            return None
        scalars = torch.tensor(td.relic_scalars, device=dev)
        tokens = (fourier_encode(scalars, self.model_dim // 2)
                  + _embed(self.id_embeddings["relic"], indices)
                  + self._type_embed("relic"))
        mask = _padding_mask(td.relic_lengths, indices.shape[1], dev)
        return tokens, mask

    def _featurize_deck(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Deck cards -> (batch, max_deck, model_dim) tokens, or None if empty."""
        dev = self.device
        deck_indices = torch.tensor(td.deck_card_indices, dtype=torch.long)
        if deck_indices.shape[1] == 0:
            return None
        tokens = _embed(self.card_id_embedding, deck_indices) + self._type_embed("deck")
        mask = _padding_mask(td.deck_lengths, deck_indices.shape[1], dev)
        return tokens, mask

    def _featurize_combat_scalars(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor]:
        """Combat scalars (block, energy, die_roll, turn) -> (batch, 4, model_dim) tokens.
        Masked for non-combat states."""
        num_freqs = self.model_dim // 2
        dev = self.device
        combat_vals = torch.tensor(td.combat_scalars, device=dev)
        tokens = (fourier_encode(combat_vals, num_freqs)
                  + self._type_embed(*self.combat_scalar_fields).unsqueeze(0))
        not_in_combat = ~torch.tensor(td.in_combat, dtype=torch.bool, device=dev)
        mask = not_in_combat.unsqueeze(1).expand(-1, len(self.combat_scalar_fields))
        return tokens, mask

    def _featurize_card_piles(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Card piles (hand/draw/discard/exhaust) -> tokens, or None if empty."""
        dev = self.device
        pile_card_idx = torch.tensor(td.pile_card_indices, dtype=torch.long)
        if pile_card_idx.shape[1] == 0:
            return None
        pile_type = torch.tensor(td.pile_type_indices, dtype=torch.long, device=dev)
        tokens = (_embed(self.card_id_embedding, pile_card_idx)
                  + self._type_embed("hand", "draw", "discard", "exhaust")[pile_type])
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

        max_m = int(max_m)
        m_id_idx = torch.tensor(td.monster_id_indices, dtype=torch.long, device=dev)[:, :max_m]
        m_pos_idx = torch.tensor(td.monster_position_indices, dtype=torch.long, device=dev)[:, :max_m]
        m_scalars = torch.tensor(td.monster_scalars, device=dev)[:, :max_m]  # (batch, max_m, num_scalars)

        pos_embeds = self._monster_pos_embed()[m_pos_idx]  # (batch, max_m, dim)
        # Per monster: its ID token, then one token per scalar; each gets the
        # monster's position embedding.
        id_tokens = _embed(self.monster_id_embedding, m_id_idx) + self._type_embed("monster_id")
        scalar_tokens = (fourier_encode(m_scalars, num_freqs)
                         + self._type_embed(*self.monster_scalar_fields))
        m_tokens = torch.cat([id_tokens.unsqueeze(2), scalar_tokens], dim=2) + pos_embeds.unsqueeze(2)
        m_tokens = m_tokens.reshape(batch, max_monster_tokens, self.model_dim)

        m_mask = _padding_mask([int(n) * tokens_per_m for n in td.monster_counts],
                               max_monster_tokens, dev)
        return m_tokens, m_mask

    def _featurize_monster_intents(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Monster intents -> 1 token per alive monster, or None if empty."""
        dev = self.device
        max_m = max(td.monster_counts) if td.monster_counts else 0
        if max_m == 0:
            return None

        intent_idx = torch.tensor(td.monster_intent_indices, dtype=torch.long, device=dev)  # (batch, max_m)
        m_pos_idx = torch.tensor(td.monster_position_indices, dtype=torch.long, device=dev)

        tokens = (_embed(self.intent_embedding, intent_idx)
                  + self._type_embed("monster_intent")
                  + self._monster_pos_embed()[m_pos_idx])
        mask = _padding_mask(td.monster_counts, int(max_m), dev)
        return tokens, mask

    def _featurize_player_powers(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Player powers -> 1 token per active power. Only present powers are included."""
        num_freqs = self.model_dim // 2
        dev = self.device
        max_pp = max(td.player_power_counts) if td.player_power_counts else 0
        if max_pp == 0:
            return None

        power_idx = torch.tensor(td.player_power_indices, dtype=torch.long, device=dev)  # (batch, max_pp)
        amounts = torch.tensor(td.player_power_amounts, device=dev)  # (batch, max_pp)

        tokens = (fourier_encode(amounts, num_freqs)
                  + _embed(self.power_id_embedding, power_idx)
                  + self._type_embed("player_power"))
        mask = _padding_mask(td.player_power_counts, int(max_pp), dev)
        return tokens, mask

    def _featurize_monster_powers(self, td: sts.TokenData, batch: int) -> tuple[torch.Tensor, torch.Tensor] | None:
        """Monster powers -> 1 token per active power per monster. Sparse representation."""
        num_freqs = self.model_dim // 2
        dev = self.device
        max_mp = max(td.monster_power_counts) if td.monster_power_counts else 0
        if max_mp == 0:
            return None

        power_idx = torch.tensor(td.monster_power_indices, dtype=torch.long, device=dev)  # (batch, max_mp)
        amounts = torch.tensor(td.monster_power_amounts, device=dev)  # (batch, max_mp)
        pos_idx = torch.tensor(td.monster_power_positions, dtype=torch.long, device=dev)  # (batch, max_mp)

        tokens = (fourier_encode(amounts, num_freqs)
                  + _embed(self.power_id_embedding, power_idx)
                  + self._monster_pos_embed()[pos_idx]
                  + self._type_embed("monster_power"))
        mask = _padding_mask(td.monster_power_counts, int(max_mp), dev)
        return tokens, mask

    def featurize_game_state(
        self, states: list[sts.GameState],
    ) -> tuple[torch.Tensor, torch.Tensor, tuple[torch.Tensor, torch.Tensor] | None, dict[str, int]]:
        """Extract token features from a batch of game states.

        Returns (tokens, mask, actions, offsets): tokens is (batch, seq_len,
        model_dim), mask is (batch, seq_len) with True for padding positions,
        actions is (features, padding) from _action_tensors (None without a
        policy head), and offsets maps segment names ("potion", "piles",
        "monsters", "actions") to where that segment starts in the sequence, for
        segments present.
        """
        td = sts.extract_token_data(states, list(self.idx_from_card_id.keys()),
                                    list(self.idx_from_monster_id.keys()),
                                    list(self.idx_from_power_id.keys()),
                                    list(self.idx_from_potion_id.keys()),
                                    list(self.idx_from_relic_id.keys()),
                                    with_actions=self.has_policy_head,
                                    card_aliases=self.card_aliases,
                                    relic_aliases=self.relic_aliases,
                                    power_aliases=self.power_aliases,
                                    num_action_kinds=self.num_action_kinds)
        batch = len(states)
        all_tokens = []
        all_masks = []
        offsets = {}
        seq_len = 0

        def add(name: str, result) -> None:
            nonlocal seq_len
            if result is None:
                return
            offsets[name] = seq_len
            seq_len += result[0].shape[1]
            all_tokens.append(result[0])
            all_masks.append(result[1])

        add("player", self._featurize_player_scalars(td, batch))
        add("deck", self._featurize_deck(td, batch))
        add("potion", self._featurize_id_set(td.potion_indices, td.potion_lengths, "potion"))
        add("relic", self._featurize_relics(td))
        add("combat", self._featurize_combat_scalars(td, batch))
        add("piles", self._featurize_card_piles(td, batch))  # hand cards first
        add("monsters", self._featurize_monsters(td, batch))
        add("intents", self._featurize_monster_intents(td, batch))
        add("player_powers", self._featurize_player_powers(td, batch))
        add("monster_powers", self._featurize_monster_powers(td, batch))
        actions = None
        if self.has_policy_head:
            actions = self._action_tensors(td)
            add("actions", self._featurize_actions(*actions))

        tokens = torch.cat(all_tokens, dim=1)
        mask = torch.cat(all_masks, dim=1)
        return tokens, mask, actions, offsets

    def _action_tensors(self, td: sts.TokenData) -> tuple[torch.Tensor, torch.Tensor]:
        """(features (batch, max_actions, 6) long, padding mask (batch, max_actions))."""
        dev = self.device
        max_a = max(td.action_counts) if td.action_counts else 0
        feats = torch.tensor(td.action_features, dtype=torch.long).reshape(
            len(td.action_counts), max_a, 6).to(dev)
        return feats, _padding_mask(td.action_counts, max_a, dev)

    def _featurize_actions(
        self, feats: torch.Tensor, padding: torch.Tensor,
    ) -> tuple[torch.Tensor, torch.Tensor] | None:
        """One token per legal action, or None if no state has one. Actions that
        point at a hand card or potion are masked out: their token already exists."""
        if feats.shape[1] == 0:
            return None
        kind, obj_type, obj_idx, hand_ptr, potion_ptr = feats.unbind(-1)[:5]
        tokens = _embed(self.action_kind_embedding, kind)
        for obj, table in [
            (sts.ActionObject.Card, self.card_id_embedding),
            (sts.ActionObject.Potion, self.id_embeddings["potion"]),
            (sts.ActionObject.Relic, self.id_embeddings["relic"]),
            (sts.ActionObject.Map, self.action_map_embedding),
            (sts.ActionObject.Label, self.action_label_embedding),
        ]:
            obj = int(obj)
            is_obj = (obj_type == obj).unsqueeze(-1)
            idx = torch.where(obj_type == obj, obj_idx, 0)
            tokens = tokens + is_obj * _embed(table, idx)
        is_pointer = (hand_ptr > 0) | (potion_ptr > 0)
        return tokens, padding | is_pointer

    def _policy_logits(
        self, encoded: torch.Tensor, actions: tuple[torch.Tensor, torch.Tensor], offsets: dict[str, int],
    ) -> torch.Tensor:
        """(batch, max_actions) logits, -inf at padding. An option action is read
        from its own token's output; a pointer action from its action-kind
        embedding plus the combat readout. Either way, the outputs of the hand
        card, potion, and target monster it refers to are added."""
        feats, padding = actions
        if feats.shape[1] == 0:
            return torch.zeros(feats.shape[:2], device=encoded.device)
        kind, _, _, hand_ptr, potion_ptr, target_ptr = feats.unbind(-1)
        is_pointer = (hand_ptr > 0) | (potion_ptr > 0)

        def gather(ptr: torch.Tensor, segment: str, stride: int) -> torch.Tensor | int:
            if segment not in offsets:
                return 0
            pos = NUM_READOUTS + offsets[segment] + (ptr - 1).clamp(min=0) * stride
            out = encoded.gather(1, pos.unsqueeze(-1).expand(-1, -1, encoded.shape[-1]))
            return out * (ptr > 0).unsqueeze(-1)

        own = gather(torch.ones_like(kind).cumsum(1), "actions", 1)
        pointer_base = (_embed(self.action_kind_embedding, kind)
                        + encoded[:, COMBAT_READOUT].unsqueeze(1))
        h = torch.where(is_pointer.unsqueeze(-1), pointer_base, own)
        h = (h + gather(hand_ptr, "piles", 1) + gather(potion_ptr, "potion", 1)
             + gather(target_ptr, "monsters", 1 + len(self.monster_scalar_fields)))
        return self.policy_head(h).squeeze(-1).masked_fill(padding, float("-inf"))

    def forward(self, states: list[sts.GameState]) -> ModelOutput:
        """Returns the head outputs for this model's value_head type (see ModelOutput)."""
        features, mask, actions, offsets = self.featurize_game_state(states)
        batch = features.shape[0]

        readouts = self.readout_tokens.unsqueeze(0).expand(batch, -1, -1)
        features = torch.cat([readouts, features], dim=1)
        mask = torch.cat([torch.zeros(batch, NUM_READOUTS, dtype=torch.bool, device=mask.device), mask], dim=1)

        encoded = self.encoder(features, src_key_padding_mask=mask, is_causal=False)
        run = encoded[:, RUN_READOUT]
        combat = encoded[:, COMBAT_READOUT]
        policy_logits = self._policy_logits(encoded, actions, offsets) if self.has_policy_head else None

        if self.value_head_type == "gaussian":
            out = self.value_head(run)  # (batch, 2)
            return ModelOutput(mean=out[:, 0], log_var=out[:, 1], policy_logits=policy_logits)
        return ModelOutput(
            outcome_logits=self.outcome_head(run),
            fight_progress_logits=self.fight_progress_head(run),
            hp_logits=self.hp_head(run),
            combat_win_logits=self.combat_win_head(combat).squeeze(-1),
            combat_hp_logits=self.combat_hp_head(combat),
            policy_logits=policy_logits,
        )
