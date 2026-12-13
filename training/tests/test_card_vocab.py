"""Card vocabularies: recorded in the config, and stand-ins for cards a model doesn't know."""

import pytest
import torch
import sts_simulator as sts

from training.model import (
    CARD_STAND_INS, LEGACY_CARD_IDS,
    LEGACY_POWER_IDS, POWER_STAND_INS,
    LEGACY_RELIC_IDS, RELIC_STAND_INS,
    StateEncoder, StateEncoderConfig,
)
from tests.test_state_encoder import make_combat_state


def _model(card_ids=None, relic_ids=None, power_ids=None, num_action_kinds=None) -> StateEncoder:
    torch.manual_seed(0)
    config = StateEncoderConfig(model_dim=32, num_heads=2, num_layers=1, value_head="outcome",
                                policy_head=True, card_ids=card_ids, relic_ids=relic_ids,
                                power_ids=power_ids, num_action_kinds=num_action_kinds)
    return StateEncoder(config).eval()


def _deck_with(card_id: str) -> list[dict]:
    strike = {"id": "BGStrike_R", "name": "BGStrike_R", "cost": 1, "type": "ATTACK", "upgraded": False}
    curse = {"id": card_id, "name": card_id, "cost": -2, "type": "CURSE", "upgraded": False}
    return [strike, strike, curse]


def test_every_simulator_card_is_in_a_new_vocabulary():
    model = _model(card_ids=sts.all_card_ids(), relic_ids=sts.all_relic_ids(),
                   power_ids=sts.all_power_ids(), num_action_kinds=sts.action_vocab_sizes()[0])
    assert set(model.idx_from_card_id) == set(sts.all_card_ids())
    assert set(model.idx_from_relic_id) == set(sts.all_relic_ids())
    assert set(model.idx_from_power_id) == set(sts.all_power_ids())
    assert model.card_aliases == {}
    assert model.relic_aliases == {}
    assert model.power_aliases == {}
    with torch.no_grad():
        model([make_combat_state(deck=_deck_with("BGPain"))])


def test_a_legacy_model_reads_new_curses_as_ascenders_bane():
    model = _model()
    assert list(model.idx_from_card_id) == LEGACY_CARD_IDS
    assert set(model.card_aliases) == set(CARD_STAND_INS)
    with torch.no_grad():
        pain = model([make_combat_state(deck=_deck_with("BGPain"))])
        bane = model([make_combat_state(deck=_deck_with("AscendersBane"))])
    assert torch.equal(pain.outcome_logits, bane.outcome_logits)


def test_a_legacy_model_reads_canonical_relics_via_stand_ins():
    model = _model()
    assert list(model.idx_from_relic_id) == LEGACY_RELIC_IDS
    assert set(model.relic_aliases) == set(RELIC_STAND_INS)
    with torch.no_grad():
        canonical = model([make_combat_state(relics=[
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
            {"id": "BGWingedGreaves", "name": "Wing Boots", "counter": 3},
            {"id": "BoardGame:BGTheDieRelic", "name": "Loaded Die", "counter": -1},
        ])])
        legacy = model([make_combat_state(relics=[
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
            {"id": "BGWingBoots", "name": "Wing Boots", "counter": 3},
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
        ])])
    assert torch.equal(canonical.outcome_logits, legacy.outcome_logits)


def test_every_new_card_relic_and_power_has_a_stand_in_for_legacy_models():
    assert set(sts.all_card_ids()) - set(LEGACY_CARD_IDS) == set(CARD_STAND_INS)
    assert set(sts.all_relic_ids()) - set(LEGACY_RELIC_IDS) == set(RELIC_STAND_INS)
    assert set(RELIC_STAND_INS.values()) <= set(LEGACY_RELIC_IDS)
    assert set(sts.all_power_ids()) - set(LEGACY_POWER_IDS) == set(POWER_STAND_INS)
    assert set(POWER_STAND_INS.values()) <= set(LEGACY_POWER_IDS)


def test_an_alias_for_a_card_in_the_vocabulary_is_rejected():
    ids = sts.all_card_ids()
    with pytest.raises(ValueError, match="already in card_ids"):
        sts.extract_token_data([make_combat_state()], ids, sts.all_monster_ids(), sts.all_power_ids(),
                               sts.all_potion_ids(), sts.all_relic_ids(),
                               card_aliases={"BGStrike_R": "BGDefend_R"})
