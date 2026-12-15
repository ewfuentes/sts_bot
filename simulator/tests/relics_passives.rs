//! Batch 1 tests: 15 passive/trigger/counter relics + BGMeat on the Bone & BGOrichalcum
//! ordering fixes + Effect-rule refactors.

use sts_simulator::effects::Effect;
use sts_simulator::{
    ActMap, Action, Card, GameState, HandCard, MapNode, MapNodeKind, Monster, MonsterState, Relic,
    Reward, Screen, ShopCard,
};

fn make_card(id: &str, cost: i8, card_type: &str) -> Card {
    Card {
        id: id.into(),
        name: id.into(),
        cost,
        card_type: card_type.into(),
        upgraded: false,
    }
}

fn make_relic(id: &str, counter: i32) -> Relic {
    Relic {
        id: id.into(),
        name: id.into(),
        counter,
        clickable: false,
        pulsing: false,
    }
}

fn make_monster(id: &str, hp: u16) -> Monster {
    Monster {
        id: id.into(),
        name: id.into(),
        hp,
        max_hp: hp,
        block: 0,
        intent: "BUFF".into(),
        damage: None,
        hits: 1,
        powers: vec![],
        state: MonsterState::Alive,
        move_index: 0,
        pattern: Default::default(),
        lethal_response_used: false,
        cannot_lose: false,
        x: None,
    }
}

fn make_combat_state(deck: Vec<Card>, relics: Vec<Relic>, monsters: Vec<Monster>) -> GameState {
    let mut state = GameState::new_ironclad_game(42);
    state.deck = deck;
    state.relics = relics;
    let mut combat = Screen::new_combat("TestEncounter", 123);
    if let Screen::Combat { monsters: ref mut ms, .. } = combat {
        *ms = monsters;
    }
    state.set_screen(combat);
    state
}

fn run_effects(state: &mut GameState, effects: Vec<Effect>) {
    state.push_screen(Screen::ChoiceSelect {
        choices: vec![("run".into(), effects)],
        target_index: None,
    });
    state.apply(&Action::PickChoice { choice_index: 0, label: "run".into() });
}

fn play_card(state: &mut GameState, card: Card, hand_index: u8, target_index: Option<u8>) {
    state.apply(&Action::PlayCard {
        card,
        hand_index,
        target_index,
        target_name: None,
    });
}

#[test]
fn meat_on_the_bone_fires_before_burning_and_black_blood() {
    // BGMeatOnTheBone.java (endBattleMotBPatch.endBattle): runs BEFORE onVictory relics.
    // Starting at 2 HP with Meat + Burning Blood: 2 -> 4 (Meat) -> 5 (Burning Blood), NOT 2 -> 3 -> 4.
    let mut state = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK")],
        vec![
            make_relic("BoardGame:BurningBlood", -1),
            make_relic("BGMeat on the Bone", -1),
        ],
        vec![make_monster("BGCultist", 1)],
    );
    state.hp = 2;
    state.max_hp = 8;
    state.start_combat();
    play_card(&mut state, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    assert_eq!(state.hp, 5, "Meat on the Bone (2->4) must run before Burning Blood (4->5)");

    // With Black Blood as well: 1 -> 4 -> 5 -> 7.
    let mut state2 = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK")],
        vec![
            make_relic("BoardGame:BurningBlood", -1),
            make_relic("BGBlack Blood", -1),
            make_relic("BGMeat on the Bone", -1),
        ],
        vec![make_monster("BGCultist", 1)],
    );
    state2.hp = 1;
    state2.max_hp = 8;
    state2.start_combat();
    play_card(&mut state2, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    assert_eq!(state2.hp, 7, "1 -> 4 (Meat) -> 5 (Burning Blood) -> 7 (Black Blood)");
}

#[test]
fn orichalcum_runs_before_frozen_core_metallicize() {
    // BGOrichalcum.onPlayerEndTurn runs before MetallicizePower (BGFrozenCore) so 0 -> 1 -> 2 Block.
    // BGFrozenCore.atBattleStart applies Metallicize(1).
    let mut state = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 5],
        vec![make_relic("BGFrozenCore", -1), make_relic("BGOrichalcum", -1)],
        vec![make_monster("BGJawWorm", 20)],
    );
    state.start_combat();

    // Confirm BGFrozenCore applied Metallicize(1) at start of combat.
    if let Screen::Combat { player_powers, monsters, player_block, .. } = state.current_screen_mut() {
        assert_eq!(
            player_powers.iter().find(|p| p.id == "Metallicize").map(|p| p.amount),
            Some(1)
        );
        // Set Jaw Worm to deal 3 damage (move 0 is Chomp = 3 dmg) and player block to 0.
        *player_block = 0;
        monsters[0].move_index = 0;
        monsters[0].damage = Some(3);
    }

    let hp_before = state.hp;
    state.apply(&Action::EndTurn);
    // 2 Block (1 Orichalcum + 1 Metallicize) absorbs 2 of the 3 damage -> lose 1 HP.
    assert_eq!(state.hp, hp_before - 1, "Orichalcum + Frozen Core must total 2 Block");
}

#[test]
fn bird_faced_urn_blocks_on_power_play() {
    // BGBirdFacedUrn.onUseCard: playing a Power grants 1 Block (not HP in BG).
    let mut state = make_combat_state(
        vec![
            make_card("BGInflame", 2, "POWER"),
            make_card("BGStrike_R", 1, "ATTACK"),
        ],
        vec![make_relic("BGBird Faced Urn", -1)],
        vec![make_monster("BGCultist", 20)],
    );
    state.start_combat();
    if let Screen::Combat { player_block, .. } = state.current_screen_mut() {
        *player_block = 0;
    }

    // Play Strike -> no block
    let strike_idx = match state.current_screen() {
        Screen::Combat { hand, .. } => hand.iter().position(|hc| hc.card.id == "BGStrike_R").unwrap(),
        _ => panic!("expected combat"),
    };
    play_card(&mut state, make_card("BGStrike_R", 1, "ATTACK"), strike_idx as u8, Some(0));
    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 0);
    }

    // Play Inflame (Power) -> +1 Block
    let inflame_idx = match state.current_screen() {
        Screen::Combat { hand, .. } => hand.iter().position(|hc| hc.card.id == "BGInflame").unwrap(),
        _ => panic!("expected combat"),
    };
    play_card(&mut state, make_card("BGInflame", 2, "POWER"), inflame_idx as u8, None);
    if let Screen::Combat { player_block, .. } = state.current_screen() {
        assert_eq!(*player_block, 1);
    }
}

#[test]
fn bird_faced_urn_block_resolves_before_power_card_effects_on_all_play_paths() {
    // BGBirdFacedUrn.onUseCard uses addToTop(GainBlockAction(1)) inside UseCardAction,
    // so Urn's Block resolves BEFORE card.use() applies BGJuggernaut — dealing 0 Juggernaut dmg!
    // Path 1: Action::PlayCard
    let mut s1 = make_combat_state(
        vec![make_card("BGJuggernaut", 2, "POWER")],
        vec![make_relic("BGBird Faced Urn", -1)],
        vec![make_monster("BGCultist", 10)],
    );
    s1.start_combat();
    play_card(&mut s1, make_card("BGJuggernaut", 2, "POWER"), 0, None);
    let Screen::Combat { monsters, player_block, player_powers, .. } = s1.current_screen() else { panic!() };
    assert_eq!(*player_block, 1);
    assert_eq!(monsters[0].hp, 10, "Urn Block must resolve BEFORE Juggernaut is applied (0 dmg)");
    assert!(player_powers.iter().any(|p| p.id == "BGJuggernaut"));

    // Path 2: Havoc (Effect::DrawThenPlay -> PlayDrawnCards)
    let mut s2 = make_combat_state(
        vec![make_card("BGHavoc", 1, "SKILL")],
        vec![make_relic("BGBird Faced Urn", -1)],
        vec![make_monster("BGCultist", 10)],
    );
    s2.start_combat();
    if let Screen::Combat { draw_pile, .. } = s2.current_screen_mut() {
        draw_pile.push(make_card("BGJuggernaut", 2, "POWER"));
    }
    play_card(&mut s2, make_card("BGHavoc", 1, "SKILL"), 0, None);
    let Screen::Combat { monsters, player_block, player_powers, .. } = s2.current_screen() else { panic!() };
    assert_eq!(*player_block, 1);
    assert_eq!(monsters[0].hp, 10, "Havoc playing Juggernaut: Urn Block resolves BEFORE Juggernaut");
    assert!(player_powers.iter().any(|p| p.id == "BGJuggernaut"));

    // Path 3: Distilled Chaos (Action::PickAutoPlay)
    let mut s3 = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK")],
        vec![make_relic("BGBird Faced Urn", -1)],
        vec![make_monster("BGCultist", 10)],
    );
    s3.start_combat();
    s3.push_screen(Screen::AutoPlaySelect { cards: vec![make_card("BGJuggernaut", 2, "POWER")], order: vec![] });
    s3.apply(&Action::PickAutoPlay { card: make_card("BGJuggernaut", 2, "POWER"), choice_index: 0 });
    let Screen::Combat { monsters, player_block, player_powers, .. } = s3.current_screen() else { panic!() };
    assert_eq!(*player_block, 1);
    assert_eq!(monsters[0].hp, 10, "Distilled Chaos playing Juggernaut: Urn Block resolves BEFORE Juggernaut");
    assert!(player_powers.iter().any(|p| p.id == "BGJuggernaut"));
}

#[test]
fn orichalcum_goes_through_block_effect_and_triggers_juggernaut() {
    // BGOrichalcum.onPlayerEndTurn uses addToTop(GainBlockAction(1)) -> triggers BGJuggernaut!
    let mut s = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 5],
        vec![make_relic("BGOrichalcum", -1)],
        vec![make_monster("BGCultist", 10)],
    );
    s.start_combat();
    if let Screen::Combat { player_powers, player_block, .. } = s.current_screen_mut() {
        *player_block = 0;
        player_powers.push(sts_simulator::Power { id: "BGJuggernaut".into(), amount: 1 });
    }
    s.apply(&Action::EndTurn);
    let Screen::Combat { monsters, .. } = s.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 9, "Orichalcum gaining 1 Block must trigger Juggernaut for 1 dmg");
}

#[test]
fn du_vu_doll_grants_temp_strength_when_drawing_curse() {
    // BGDuVuDoll.onCardDraw: drawing a Curse grants 1 temporary Strength (lost at end of turn).
    let mut state = make_combat_state(
        vec![make_card("BGInjury", -2, "CURSE"), make_card("BGStrike_R", 1, "ATTACK")],
        vec![make_relic("BGDu-Vu Doll", -1)],
        vec![make_monster("BGCultist", 20)],
    );
    state.start_combat();

    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1));
        assert_eq!(player_powers.iter().find(|p| p.id == "LoseStrength").map(|p| p.amount), Some(1));
    }

    // Remove BGInjury from hand so Turn 2 doesn't re-draw it; temporary Strength wears off.
    if let Screen::Combat { hand, .. } = state.current_screen_mut() {
        hand.retain(|hc| hc.card.id != "BGInjury");
    }
    state.apply(&Action::EndTurn);
    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert!(player_powers.iter().all(|p| p.id != "Strength"));
    }

    // BGDuVuDoll.onCardDraw uses addToTop, so temporary Strength resolves IMMEDIATELY after the
    // draw (before any subsequent effect in the queue, e.g. Damage(1) deals 2 instead of 1).
    let mut s_top = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK")],
        vec![make_relic("BGDu-Vu Doll", -1)],
        vec![make_monster("BGCultist", 10)],
    );
    s_top.start_combat();
    if let Screen::Combat { draw_pile, .. } = s_top.current_screen_mut() {
        draw_pile.clear();
        draw_pile.push(make_card("BGInjury", -2, "CURSE"));
    }
    s_top.push_screen(Screen::ChoiceSelect {
        choices: vec![("draw_then_hit".into(), vec![Effect::Draw(1), Effect::Damage(1)])],
        target_index: Some(0),
    });
    s_top.apply(&Action::PickChoice { choice_index: 0, label: "draw_then_hit".into() });
    let Screen::Combat { monsters, .. } = s_top.current_screen() else { panic!() };
    assert_eq!(monsters[0].hp, 8, "Du-Vu Doll addToTop must apply +1 Strength before the next effect");
}

#[test]
fn red_skull_grants_strength_once_on_first_shuffle_only() {
    // BGRedSkull.onShuffle: first shuffle per combat grants 1 permanent Strength; not clickable.
    let mut state = make_combat_state(
        vec![make_card("BGShrug It Off", 1, "SKILL")],
        vec![make_relic("BGRed Skull", -1)],
        vec![make_monster("BGCultist", 20)],
    );
    state.start_combat();
    if let Screen::Combat { hand, draw_pile, discard_pile, .. } = state.current_screen_mut() {
        hand.clear();
        hand.push(HandCard { card: make_card("BGShrug It Off", 1, "SKILL"), cost_override: None });
        draw_pile.clear();
        discard_pile.clear();
        discard_pile.push(make_card("BGStrike_R", 1, "ATTACK"));
        discard_pile.push(make_card("BGDefend_R", 1, "SKILL"));
    }

    // Verify Red Skull is NOT offered as a clickable Action::UseRelic.
    assert!(
        !state.available_actions().iter().any(|a| matches!(a, Action::UseRelic { relic_id, .. } if relic_id == "BGRed Skull"))
    );

    // Playing Shrug It Off draws 1 -> triggers 1st shuffle -> +1 Strength.
    play_card(&mut state, make_card("BGShrug It Off", 1, "SKILL"), 0, None);
    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1));
    }

    // Force a 2nd shuffle -> Strength stays 1 (once per combat).
    if let Screen::Combat { draw_pile, discard_pile, hand, player_energy, .. } = state.current_screen_mut() {
        draw_pile.clear();
        discard_pile.push(make_card("BGStrike_R", 1, "ATTACK"));
        hand.push(HandCard { card: make_card("BGShrug It Off", 1, "SKILL"), cost_override: None });
        *player_energy = 3;
    }
    let idx = match state.current_screen() {
        Screen::Combat { hand, .. } => hand.len() - 1,
        _ => panic!("expected combat"),
    };
    play_card(&mut state, make_card("BGShrug It Off", 1, "SKILL"), idx as u8, None);
    if let Screen::Combat { player_powers, .. } = state.current_screen() {
        assert_eq!(player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount), Some(1));
    }
}

#[test]
fn ice_cream_preserves_leftover_energy_capped_at_six() {
    // BGIceCream.EnergyManagerIceCreamPatch & EnergyPanelMaxEnergyPatch:
    // leftover energy carries over and adds base energy, capped at 6.
    let mut state = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 6],
        vec![make_relic("BGIce Cream", -1)],
        vec![make_monster("BGCultist", 30)],
    );
    state.start_combat();
    // Spend 1 energy -> 2 left.
    play_card(&mut state, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
    state.apply(&Action::EndTurn);
    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 5, "2 leftover + 3 base = 5 energy");
    }
    // End turn without spending -> 5 + 3 = 8 -> capped at 6.
    state.apply(&Action::EndTurn);
    if let Screen::Combat { player_energy, .. } = state.current_screen() {
        assert_eq!(*player_energy, 6, "Ice Cream energy capped at MAX_ENERGY=6");
    }
}

#[test]
fn ring_of_the_serpent_draws_six_and_stacks_with_bag_of_prep() {
    // BGRingOfTheSerpent: +1 card per turn (6/turn; 8 on Turn 1 with Bag of Preparation).
    let mut state = make_combat_state(
        vec![make_card("BGStrike_R", 1, "ATTACK"); 12],
        vec![
            make_relic("BGRing of the Serpent", -1),
            make_relic("BGBag of Preparation", -1),
        ],
        vec![make_monster("BGCultist", 30)],
    );
    state.start_combat();
    if let Screen::Combat { hand, .. } = state.current_screen() {
        assert_eq!(hand.len(), 8, "Turn 1: 2 (Bag of Prep) + 6 (Ring of the Serpent) = 8");
    }
    state.apply(&Action::EndTurn);
    if let Screen::Combat { hand, .. } = state.current_screen() {
        assert_eq!(hand.len(), 6, "Turn 2: 6 cards drawn with Ring of the Serpent");
    }
}

#[test]
fn omamori_permanently_blocks_all_curses() {
    // BGOmamori: permanent in BG (infinite curses blocked).
    let mut state = GameState::new_ironclad_game(7);
    state.relics.push(make_relic("BGOmamori", -1));
    let deck_before = state.deck.len();
    run_effects(&mut state, vec![Effect::GainRandomCurse; 5]);
    assert_eq!(state.deck.len(), deck_before, "Omamori must block all 5 curses permanently");
}

#[test]
fn old_coin_grants_ten_gold_on_equip_and_shop_room_grants_discarded_old_coin() {
    // BGOldCoin.onEquip: +10 Gold via Effect::GainRelic; stays in relics with counter=-1.
    let mut state = GameState::new_ironclad_game(11);
    let gold_before = state.gold;
    run_effects(&mut state, vec![Effect::GainRelic("BGOld Coin".into())]);
    assert_eq!(state.gold, gold_before + 10);
    let oc = state.relics.iter().find(|r| r.id == "BGOld Coin").expect("Old Coin stays in relics");
    assert_eq!(oc.counter, -1);

    // AbstractBGRelic.AbstractDungeonReturnRelicPatch4: when BGOld Coin is drawn in a ShopRoom,
    // it is replaced by the next relic and the player receives BGDiscardedOld Coin (SPECIAL).
    // Find a seed where one of the first 3 relics drawn in a ShopRoom is BGOld Coin, then travel
    // into a ShopRoom and verify BGDiscardedOld Coin is granted and BGOld Coin is not for sale.
    let mut tested_shop_discard = false;
    for seed in 0..200u64 {
        let mut s = GameState::new_ironclad_game(seed);
        let map = ActMap::new(vec![MapNode {
            x: 0,
            y: 0,
            kind: MapNodeKind::Shop,
            edges: vec![],
            encounter: None,
            seed: 1,
        }]);
        s.map = Some(map.clone());
        s.set_screen(Screen::new_map(&map, 0));
        s.apply(&Action::TravelTo {
            kind: MapNodeKind::Shop,
            choice_index: 0,
            label: "Shop (0,0)".into(),
        });
        let Screen::Shop { relics, .. } = s.current_screen() else { panic!("expected Shop") };
        assert!(
            relics.iter().all(|r| r.id != "BGOld Coin"),
            "ShopRoom must never offer BGOld Coin for sale"
        );
        if s.has_relic("BGDiscardedOld Coin") {
            assert_eq!(relics.len(), 3, "Replacement relic must still fill all 3 shop slots");
            tested_shop_discard = true;
            break;
        }
    }
    assert!(tested_shop_discard, "expected to hit BGOld Coin in top 3 relics within 200 seeds");
}

#[test]
fn ssserpent_head_grants_two_gold_when_entering_event_before_gold_check() {
    // BGSsserpentHead.onEnterRoom: +2 Gold on entering `?` room (Act < 4), before event gold checks.
    let mut state = GameState::new_ironclad_game(1);
    state.relics.push(make_relic("BGSsserpentHead", -1));
    state.gold = 1; // Below 3 gold before entering `?`
    let map = ActMap::new(vec![MapNode {
        x: 0,
        y: 0,
        kind: MapNodeKind::Event,
        edges: vec![],
        encounter: Some("BGTheCleric".into()),
        seed: 99,
    }]);
    state.map = Some(map.clone());
    state.set_screen(Screen::new_map(&map, 0));

    state.apply(&Action::TravelTo {
        kind: MapNodeKind::Event,
        choice_index: 0,
        label: "Event (0,0)".into(),
    });
    assert_eq!(state.gold, 3, "Ssserpent Head grants +2 gold on entering Event room");
}

#[test]
fn combat_rewards_follow_monster_group_rewards_list_and_white_beast_statue_adds_potion() {
    // MonsterGroupRewardsList.java + AbstractBGDungeon.addPotionToRewardsPatch:
    // - BoardGame:Cultist: 1 gold, NO potion (0 -> 1 with White Beast)
    // - BoardGame:Easy Small Slimes: 0 gold, 1 potion (1 -> 2 with White Beast)
    // - BoardGame:Jaw Worm (Easy): 1 gold, 1 potion (1 -> 2 with White Beast)
    // - BoardGame:Gremlin Nob (Act 1 Elite): 2 gold, 0 potions, 1 relic, UN-upgraded card reward
    // - BoardGame:Gremlin Nob (Act 2 Elite): 2 gold, 0 potions, 1 relic, UPGRADED card reward
    // - White Beast + Sozu: still draws & adds the potion reward (Sozu discards on claim).
    let win_encounter = |encounter: &str, monster_id: &str, act: u8, relics: Vec<Relic>| -> Vec<Reward> {
        let mut s = GameState::new_ironclad_game(20);
        s.act = act;
        s.relics = relics;
        let mut combat = Screen::new_combat(encounter, 5);
        if let Screen::Combat { monsters, .. } = &mut combat {
            monsters.push(make_monster(monster_id, 1));
        }
        s.push_screen(combat);
        s.start_combat();
        if let Screen::Combat { hand, player_energy, .. } = s.current_screen_mut() {
            hand.clear();
            hand.push(HandCard { card: make_card("BGStrike_R", 1, "ATTACK"), cost_override: None });
            *player_energy = 3;
        }
        play_card(&mut s, make_card("BGStrike_R", 1, "ATTACK"), 0, Some(0));
        match s.current_screen() {
            Screen::CombatRewards { rewards, .. } => rewards.clone(),
            other => panic!("expected CombatRewards, got {:?}", other),
        }
    };

    // Cultist (no potion, 1 gold)
    let cultist_plain = win_encounter("BoardGame:Cultist", "BGCultist", 1, vec![]);
    assert_eq!(cultist_plain.iter().filter(|r| r.reward_type == "POTION").count(), 0);
    assert_eq!(cultist_plain.iter().find(|r| r.reward_type == "GOLD").and_then(|r| r.gold), Some(1));

    let cultist_wb = win_encounter("BoardGame:Cultist", "BGCultist", 1, vec![make_relic("BGWhite Beast Statue", -1)]);
    assert_eq!(cultist_wb.iter().filter(|r| r.reward_type == "POTION").count(), 1);

    // Easy Small Slimes (0 gold, 1 potion -> 2 potions with White Beast)
    let slimes_plain = win_encounter("BoardGame:Easy Small Slimes", "BGSpikeSlime_S", 1, vec![]);
    assert_eq!(slimes_plain.iter().filter(|r| r.reward_type == "GOLD").count(), 0);
    assert_eq!(slimes_plain.iter().filter(|r| r.reward_type == "POTION").count(), 1);

    let slimes_wb = win_encounter(
        "BoardGame:Easy Small Slimes",
        "BGSpikeSlime_S",
        1,
        vec![make_relic("BGWhite Beast Statue", -1), make_relic("BGSozu", -1)],
    );
    assert_eq!(
        slimes_wb.iter().filter(|r| r.reward_type == "POTION").count(),
        2,
        "White Beast Statue must still draw and add potion even when BGSozu is owned"
    );

    // Act 1 Elite (Gremlin Nob): 2 gold, 0 potions, 1 relic, NORMAL (un-upgraded) CARD reward.
    let nob_act1 = win_encounter("BoardGame:Gremlin Nob", "BGGremlinNob", 1, vec![]);
    assert_eq!(nob_act1.iter().find(|r| r.reward_type == "GOLD").and_then(|r| r.gold), Some(2));
    assert_eq!(nob_act1.iter().filter(|r| r.reward_type == "RELIC").count(), 1);
    assert_eq!(nob_act1.iter().filter(|r| r.reward_type == "POTION").count(), 0);
    let act1_card_reward = nob_act1.iter().find(|r| r.reward_type == "CARD").expect("Act 1 Elite must drop normal CARD");
    assert!(act1_card_reward.cards.iter().all(|c| !c.upgraded));

    // Act 2 Elite (Gremlin Nob): UPGRADED_CARD reward.
    let nob_act2 = win_encounter("BoardGame:Gremlin Nob", "BGGremlinNob", 2, vec![]);
    let act2_card_reward = nob_act2.iter().find(|r| r.reward_type == "UPGRADED_CARD").expect("Act 2 Elite must drop UPGRADED_CARD");
    assert!(act2_card_reward.cards.iter().all(|c| c.upgraded));
}

#[test]
fn peace_pipe_and_regal_pillow_on_rest_with_optional_skip() {
    // BGRegalPillow (+3 HP => 6 total) + BGPeacePipe (optional skippable card purge on Rest).
    let mut state = GameState::new_ironclad_game(30);
    state.screen.truncate(1);
    state.relics.push(make_relic("BGRegal Pillow", -1));
    state.relics.push(make_relic("BGPeace Pipe", -1));
    state.hp = 1;
    state.max_hp = 8;
    let deck_len = state.deck.len();

    state.push_screen(Screen::Rest { options: vec!["rest".into(), "smith".into()] });
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.hp, 7, "Rest (3) + Regal Pillow (3) = 6 HP healed (1 -> 7)");

    // Must now be on a skippable Grid screen for purge.
    assert!(matches!(state.current_screen(), Screen::Grid { purpose, skippable: true, .. } if purpose == "purge"));
    let actions = state.available_actions();
    assert!(actions.contains(&Action::Skip), "Peace Pipe purge must be skippable");

    // Branch A: Skip returns to Map without removing a card.
    let mut skipped = state.clone();
    skipped.apply(&Action::Skip);
    assert!(matches!(skipped.current_screen(), Screen::Map { .. }));
    assert_eq!(skipped.deck.len(), deck_len);

    // Branch B: Pick a card removes it and returns to Map.
    let pick = actions.iter().find(|a| matches!(a, Action::PickGridCard { .. })).unwrap().clone();
    state.apply(&pick);
    assert!(matches!(state.current_screen(), Screen::Map { .. }));
    assert_eq!(state.deck.len(), deck_len - 1);
}

#[test]
fn molten_and_toxic_eggs_spend_on_act1_elite_exempt_act2_elite_and_only_reset_shop_previews() {
    // BGMoltenEgg2.onObtainCard / BGToxicEgg2.onObtainCard:
    // - counter starts at 3
    // - Act 2+ Elite room does NOT spend a charge
    // - Act 1 Elite room DOES spend a charge!
    // - Transitions 1 -> -2 & resets remaining previews ONLY in ShopRoom (not CombatRewards).
    let mut state = GameState::new_ironclad_game(40);
    run_effects(
        &mut state,
        vec![
            Effect::GainRelic("BGMolten Egg 2".into()),
            Effect::GainRelic("BGToxic Egg 2".into()),
        ],
    );

    assert_eq!(state.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, 3);
    assert_eq!(state.relics.iter().find(|r| r.id == "BGToxic Egg 2").unwrap().counter, 3);

    // 1. Act 2 Elite reward does NOT spend a charge.
    state.act = 2;
    let mut elite_attack = make_card("BGAnger", 0, "ATTACK");
    elite_attack.upgraded = true;
    state.push_screen(Screen::CombatRewards {
        rewards: vec![Reward::upgraded_card(vec![elite_attack.clone()])],
        from_elite: true,
        curse_on_close: false,
    });
    state.apply(&Action::TakeRewardCard {
        card: elite_attack.clone(),
        reward_index: 0,
        card_index: 0,
    });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, 3,
        "Act 2+ Elite reward must NOT spend Molten Egg charge");
    assert!(state.deck.last().unwrap().upgraded);

    // 2. Act 1 Elite reward DOES spend a charge (3 -> 2)!
    state.act = 1;
    let mut act1_elite_attack = make_card("BGCleave", 1, "ATTACK");
    act1_elite_attack.upgraded = true; // preview-upgraded by Molten Egg
    state.push_screen(Screen::CombatRewards {
        rewards: vec![Reward::card(vec![act1_elite_attack.clone()])],
        from_elite: true,
        curse_on_close: false,
    });
    state.apply(&Action::TakeRewardCard {
        card: act1_elite_attack,
        reward_index: 0,
        card_index: 0,
    });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, 2,
        "Act 1 Elite reward MUST spend Molten Egg charge (exemption is Act 2+ only)");
    assert!(state.deck.last().unwrap().upgraded);

    // 3. Direct AddCardToDeck of 1 un-upgraded Attack drops counter 2 -> 1.
    run_effects(
        &mut state,
        vec![Effect::AddCardToDeck(make_card("BGCleave", 1, "ATTACK"))],
    );
    assert_eq!(state.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, 1);

    // 4. Shop with 2 Attacks and 1 Skill (and an open CombatRewards underneath to verify
    //    resetCardUpgradesWhenEggsUsedUp ONLY resets ShopRoom cards, not CombatRewards!).
    state.gold = 20;
    let mut underlying_atk = make_card("BGCleave", 1, "ATTACK");
    underlying_atk.upgraded = true;
    state.push_screen(Screen::CombatRewards {
        rewards: vec![Reward::card(vec![underlying_atk])],
        from_elite: false,
        curse_on_close: false,
    });

    let mut atk1 = make_card("BGAnger", 0, "ATTACK");
    atk1.upgraded = true;
    let mut atk2 = make_card("BGPommel Strike", 1, "ATTACK");
    atk2.upgraded = true;
    let mut skl1 = make_card("BGShrug It Off", 1, "SKILL");
    skl1.upgraded = true;
    state.push_screen(Screen::Shop {
        cards: vec![
            ShopCard { card: atk1.clone(), price: Some(2), second_row: false },
            ShopCard { card: atk2.clone(), price: Some(2), second_row: false },
            ShopCard { card: skl1.clone(), price: Some(2), second_row: false },
        ],
        relics: vec![],
        potions: vec![],
        purge_cost: None,
    });
    state.apply(&Action::BuyCard { card: atk1, price: 2, choice_index: 0 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGMolten Egg 2").unwrap().counter, -2);
    assert!(state.deck.last().unwrap().upgraded, "Bought attack must be upgraded");

    if let Screen::Shop { cards, .. } = state.current_screen() {
        let rem_atk = cards.iter().find(|c| c.card.id == "BGPommel Strike").unwrap();
        let rem_skl = cards.iter().find(|c| c.card.id == "BGShrug It Off").unwrap();
        assert!(!rem_atk.card.upgraded, "Remaining shop Attack must reset to un-upgraded when Molten Egg hits -2");
        assert!(rem_skl.card.upgraded, "Remaining shop Skill must stay preview-upgraded while Toxic Egg > 0");
    } else {
        panic!("expected Shop");
    }

    // Buying the Skill spends 1 Toxic Egg charge (3 -> 2) and adds upgraded Shrug It Off.
    state.apply(&Action::BuyCard { card: skl1, price: 2, choice_index: 1 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGToxic Egg 2").unwrap().counter, 2);
    assert!(state.deck.last().unwrap().upgraded);

    // Pop Shop and confirm CombatRewards card was NOT touched by resetCardUpgradesWhenEggsUsedUp.
    state.apply(&Action::LeaveShop);
    if let Screen::CombatRewards { rewards, .. } = state.current_screen() {
        assert!(rewards[0].cards[0].upgraded, "Non-ShopRoom cards must not be un-upgraded by Egg reset");
    } else {
        panic!("expected CombatRewards");
    }
}

#[test]
fn winged_greaves_allows_three_non_edge_jumps_then_hits_minus_two() {
    // BGWingBoots.java (wingedIsConnectedToPatch & MapRoomNodeWingedBootsUpdatePatch):
    // starts with counter = 3; allows traveling to any node on the next row (dstY);
    // normal edges do NOT spend a charge; non-edge jumps decrement counter (3 -> 2 -> 1 -> -2).
    let map = ActMap::new(vec![
        MapNode { x: 0, y: 0, kind: MapNodeKind::Rest, edges: vec![1], encounter: None, seed: 1 },
        MapNode { x: 0, y: 1, kind: MapNodeKind::Rest, edges: vec![3], encounter: None, seed: 2 },
        MapNode { x: 1, y: 1, kind: MapNodeKind::Rest, edges: vec![4], encounter: None, seed: 3 },
        MapNode { x: 0, y: 2, kind: MapNodeKind::Rest, edges: vec![5], encounter: None, seed: 4 },
        MapNode { x: 1, y: 2, kind: MapNodeKind::Rest, edges: vec![6], encounter: None, seed: 5 },
        MapNode { x: 0, y: 3, kind: MapNodeKind::Rest, edges: vec![7], encounter: None, seed: 6 },
        MapNode { x: 1, y: 3, kind: MapNodeKind::Rest, edges: vec![8], encounter: None, seed: 7 },
        MapNode { x: 0, y: 4, kind: MapNodeKind::Rest, edges: vec![], encounter: None, seed: 8 },
        MapNode { x: 1, y: 4, kind: MapNodeKind::Rest, edges: vec![], encounter: None, seed: 9 },
    ]);

    let mut state = GameState::new_ironclad_game(50);
    state.map = Some(map.clone());
    state.set_screen(Screen::new_map(&map, 0));
    run_effects(&mut state, vec![Effect::GainRelic("BGWingedGreaves".into())]);
    assert_eq!(state.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 3);

    // Step onto row 0 (node 0) — normal start, does NOT spend a charge.
    state.apply(&Action::TravelTo { kind: MapNodeKind::Rest, choice_index: 0, label: "Rest (0,0)".into() });
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 3);

    // On row 0, normal edge is node 1, but Wing Boots exposes BOTH node 1 and node 2!
    let actions = state.available_actions();
    assert_eq!(actions.len(), 2, "Wing Boots must expose both nodes on row 1");

    // Jump 1: take non-edge node 2 (index 1) -> counter 3 -> 2.
    state.apply(&actions[1]);
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 2);

    // On node 2, normal edge is node 4; jump to non-edge node 3 (index 0) -> counter 2 -> 1.
    let actions = state.available_actions();
    assert_eq!(actions.len(), 2);
    state.apply(&actions[0]);
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, 1);

    // On node 3, normal edge is node 5; jump to non-edge node 6 (index 1) -> counter 1 -> -2.
    let actions = state.available_actions();
    assert_eq!(actions.len(), 2);
    state.apply(&actions[1]);
    state.apply(&Action::Rest { choice_index: 0 });
    assert_eq!(state.relics.iter().find(|r| r.id == "BGWingedGreaves").unwrap().counter, -2);

    // Now spent (-2): on node 6, ONLY normal edge node 8 is available (1 choice, not 2!).
    let actions = state.available_actions();
    assert_eq!(actions.len(), 1, "Spent Wing Boots (counter=-2) must only offer normal edge");
}
