use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::action::Action;
use crate::card_db;
use crate::encounter_db;
use crate::monster_db;
use crate::power_db;
use crate::effects::{DamageSource, Effect, EffectTarget, HandFilter, HandSelectAction, Pile, ResolvedTarget};
use crate::map::{ActMap, MapNodeKind};
use crate::pool::Pool;
use crate::relic_db::MapReach;
use crate::reward_deck::{self, Character, RewardDeck};
use crate::event_db::{EventCondition, EventOptionInfo};
use crate::screen::{EventCombatRewards, EventOption, HandCard, Screen, ShopCard, ShopPotion, ShopRelic, TargetReason};
use crate::types::{Card, Key, Keys, Monster, MonsterState, Potion, Relic};

/// Accepts a single screen (CommunicationMod style, and the default
/// serialization) or a whole stack, bottom first (`GameState::to_json_with_stack`).
fn deserialize_screen_stack<'de, D>(deserializer: D) -> Result<Vec<Screen>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrStack {
        Stack(Vec<Screen>),
        One(Screen),
    }
    Ok(match OneOrStack::deserialize(deserializer)? {
        OneOrStack::Stack(stack) => stack,
        OneOrStack::One(screen) => vec![screen],
    })
}

fn serialize_screen_stack<S>(stack: &Vec<Screen>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let screen = stack.last().cloned().unwrap_or(Screen::Complete);
    screen.serialize(serializer)
}

/// The rest of an effect queue that a sub-decision paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitingEffects {
    /// Height of the screen stack when the queue paused, so the effects wait for the
    /// screen at this height (1 is the bottom one).
    pub screen_height: usize,
    pub effects: std::collections::VecDeque<(Effect, ResolvedTarget)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameState {
    pub hp: u16,
    pub max_hp: u16,
    pub gold: u16,
    pub floor: u8,
    pub act: u8,
    pub ascension: u8,
    pub deck: Vec<Card>,
    pub relics: Vec<Relic>,
    pub potions: Vec<Option<Potion>>,
    #[serde(default)]
    pub map: Option<ActMap>,
    #[serde(
        deserialize_with = "deserialize_screen_stack",
        serialize_with = "serialize_screen_stack"
    )]
    pub screen: Vec<Screen>,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Reward pools for offline simulation. Not serialized.
    #[serde(skip)]
    pub reward_pools: Option<RewardPools>,
    /// Queue of effects waiting to execute. Lives on GameState so effects can be used
    /// both inside and outside combat. Empty between actions: effects that can't run until
    /// a sub-decision is answered are in `waiting_effects`.
    /// Written only by `to_json_with_stack`: the rest of a paused transition is meaningless
    /// without the screens it returns to.
    #[serde(default, skip_serializing)]
    pub effect_queue: std::collections::VecDeque<(Effect, ResolvedTarget)>,
    /// Effects held back until an open screen closes, outermost screen first. Keeping them
    /// out of `effect_queue` lets an action that doesn't answer the open question (such as
    /// discarding a potion) run its own effects without resuming them. Serialized like
    /// `effect_queue`.
    #[serde(default, skip_serializing)]
    pub waiting_effects: Vec<WaitingEffects>,
    /// `fight_progress()` of the fight the player died in, recorded at death
    /// (the GameOver screen replaces the combat screen). 0 if the run ended
    /// outside combat or hasn't ended.
    #[serde(default)]
    pub death_fight_progress: f32,
    /// `mcts_adapter::progress_floor` when the run was lost: the GameOver screen can replace
    /// the Map screen it is read from (a death outside a fight).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death_progress_floor: Option<u8>,
    /// Per act, multiplier on the HP of boss-fight monsters, including ones summoned
    /// mid-fight (Slime Boss's split). 1.0 is the real game; lower values make
    /// the boss easier for curriculum training. A boss met in an event counts as one of
    /// the act it is fought in.
    #[serde(default = "default_boss_hp_scales")]
    pub boss_hp_scales: [f32; 4],
    /// Out-of-combat RNG (used for `UpgradeRandomCards` / `BGNeowReward.upgradeTwoCards`).
    #[serde(skip)]
    pub misc_rng: crate::rng::Rng,
    /// Last act of the run; beating this act's boss wins. Defaults to 1 so existing
    /// training, checkpoints, and traces behave identically.
    #[serde(default = "default_final_act")]
    pub final_act: u8,
    /// The keys gained so far. They can only be gained if the run can go on to Act 4.
    #[serde(default, skip_serializing_if = "Keys::is_empty")]
    pub keys: Keys,
    /// The act the run plays from: 1, or the act a quick start skipped ahead to (set when it
    /// is chosen, while its rewards and merchant are still in Act 1's dungeon).
    #[serde(default = "default_start_act")]
    pub start_act: u8,
    /// Training: which quick start button is on offer after the Neow blessing (1 for starting
    /// the game normally, else the act to skip to). None offers every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced_start_act: Option<u8>,
    /// RNG stream used when transitioning to the next act (next map + reward deck shuffle).
    /// Reseeded by `determinize` so search cannot see future acts ahead of time.
    #[serde(skip)]
    pub act_rng: crate::rng::Rng,
    /// Per-run draw-without-replacement move-order decks for pool-based monsters
    /// (`BGExordium.getSummon*`, etc.). Not serialized; old JSON starts with full decks.
    #[serde(skip)]
    pub move_order_decks: monster_db::MoveOrderDecks,
}

fn default_boss_hp_scales() -> [f32; 4] {
    [1.0; 4]
}

fn default_final_act() -> u8 {
    1
}

fn default_start_act() -> u8 {
    1
}

const ACT_RNG_SALT: u64 = 0x4143_5452_4E47_0001;

/// The act that the keys open. A run with this `final_act` has `Settings.isFinalActAvailable`.
const ENDING_ACT: u8 = 4;

/// `hp` scaled by `scale`, rounded, and at least 1.
pub fn scale_hp(hp: u16, scale: f32) -> u16 {
    ((hp as f32 * scale).round() as u16).max(1)
}

/// All the draw-from-top pools used in the Board Game mod.
#[derive(Debug, Clone)]
pub struct RewardPools {
    pub card_deck: Pool,
    pub rare_deck: Pool,
    pub relic_deck: Pool,
    pub boss_relic_deck: Pool,
    pub potion_deck: Pool,
    pub curse_deck: Pool,
    pub colorless_deck: Pool,
}

impl RewardPools {
    /// Create fully-ordered pools from a seed (for offline simulation from scratch).
    pub fn new(character: Character, seed: u64) -> Self {
        let rd = RewardDeck::new(character, seed);
        let rare = reward_deck::build_rare_deck(character, seed.wrapping_add(1));
        let relic = reward_deck::build_relic_deck(seed.wrapping_add(2));
        let boss_relic = reward_deck::build_boss_relic_deck(seed.wrapping_add(3));
        let potion = reward_deck::build_potion_deck(seed.wrapping_add(4));
        let curse = reward_deck::build_curse_deck(seed.wrapping_add(5));
        let colorless = reward_deck::build_colorless_deck(seed.wrapping_add(6));

        RewardPools {
            card_deck: Pool::ordered(rd.cards),
            rare_deck: Pool::ordered(rare.cards),
            relic_deck: Pool::ordered(relic),
            boss_relic_deck: Pool::ordered(boss_relic),
            potion_deck: Pool::ordered(potion.cards),
            curse_deck: Pool::ordered(curse.cards),
            colorless_deck: Pool::ordered(colorless.cards),
        }
    }

    /// Create unordered pools by taking the full pool for a character
    /// and removing items already observed in the game state.
    pub fn from_observed(
        character: Character,
        deck_card_ids: &[String],
        relic_ids: &[String],
        potion_ids: &[String],
    ) -> Self {
        // Build full card pool
        let rd = RewardDeck::new(character, 0); // seed doesn't matter, we discard order
        let mut card_items = rd.cards;
        for id in deck_card_ids {
            if let Some(idx) = card_items.iter().position(|c| c == id) {
                card_items.remove(idx);
            }
        }

        // Rare deck
        let rare = reward_deck::build_rare_deck(character, 0);
        let mut rare_items = rare.cards;
        for id in deck_card_ids {
            if let Some(idx) = rare_items.iter().position(|c| c == id) {
                rare_items.remove(idx);
            }
        }

        // Relic deck — remove relics already obtained
        let relic_all = reward_deck::build_relic_deck(0);
        let relic_items: Vec<String> = relic_all
            .into_iter()
            .filter(|r| !relic_ids.contains(r))
            .collect();

        // Boss relic deck — remove obtained
        let boss_all = reward_deck::build_boss_relic_deck(0);
        let boss_items: Vec<String> = boss_all
            .into_iter()
            .filter(|r| !relic_ids.contains(r))
            .collect();

        // Potion deck
        let potion_all = reward_deck::build_potion_deck(0);
        let potion_items: Vec<String> = potion_all
            .cards
            .into_iter()
            .filter(|p| !potion_ids.contains(p))
            .collect();

        // Curse deck — remove curses already in player's deck
        let curse_all = reward_deck::build_curse_deck(0);
        let mut curse_items = curse_all.cards;
        for id in deck_card_ids {
            if let Some(idx) = curse_items.iter().position(|c| c == id) {
                curse_items.remove(idx);
            }
        }

        // Colorless deck — remove obtained colorless cards
        let colorless_all = reward_deck::build_colorless_deck(0);
        let mut colorless_items = colorless_all.cards;
        for id in deck_card_ids {
            if let Some(idx) = colorless_items.iter().position(|c| c == id) {
                colorless_items.remove(idx);
            }
        }

        RewardPools {
            card_deck: Pool::unordered(card_items),
            rare_deck: Pool::unordered(rare_items),
            relic_deck: Pool::unordered(relic_items),
            boss_relic_deck: Pool::unordered(boss_items),
            potion_deck: Pool::unordered(potion_items),
            curse_deck: Pool::unordered(curse_items),
            colorless_deck: Pool::unordered(colorless_items),
        }
    }

    /// Determinize all pools by shuffling with the provided function.
    pub fn determinize(&mut self, shuffle_fn: &mut dyn FnMut(&mut Vec<String>)) {
        self.card_deck.determinize(shuffle_fn);
        self.rare_deck.determinize(shuffle_fn);
        self.relic_deck.determinize(shuffle_fn);
        self.boss_relic_deck.determinize(shuffle_fn);
        self.potion_deck.determinize(shuffle_fn);
        self.curse_deck.determinize(shuffle_fn);
        self.colorless_deck.determinize(shuffle_fn);
    }

    /// Draw N cards from the reward deck for a card reward screen.
    /// If a Golden Ticket is drawn, it stays in the deck (already cycled
    /// to the back by Pool::draw) and a rare card is drawn instead.
    /// Returns empty vec if pools are unordered.
    pub fn draw_card_reward(&mut self, count: usize) -> Vec<Card> {
        (0..count)
            .filter_map(|_| {
                let id = self.card_deck.draw()?;
                let id = if id.contains("GoldenTicket") {
                    // Golden Ticket: draw from rare deck instead
                    self.rare_deck.draw().unwrap_or(id)
                } else {
                    id
                };
                Some(card_db::new_card(&id, false))
            })
            .collect()
    }

    /// Draw the cards offered by a combat card reward of the given type
    /// ("CARD", "UPGRADED_CARD" or "RARE_CARD").
    pub fn draw_card_reward_of_type(&mut self, reward_type: &str) -> Vec<Card> {
        match reward_type {
            "RARE_CARD" => (0..3)
                .filter_map(|_| {
                    let id = self.rare_deck.draw()?;
                    Some(card_db::new_card(&id, false))
                })
                .collect(),
            "UPGRADED_CARD" => {
                let mut cards = self.draw_card_reward(3);
                for c in &mut cards {
                    card_db::set_upgraded(c, true);
                }
                cards
            }
            _ => self.draw_card_reward(3),
        }
    }

    /// Draw `count` Rare cards from the rare deck (`BGEnchiridion` draws 5 objects without
    /// ID deduplication, so repeats are possible if fewer than 5 remain in `rare_deck`).
    pub fn draw_rare_reward(&mut self, count: usize) -> Vec<Card> {
        let mut cards = Vec::with_capacity(count);
        for _ in 0..count {
            let Some(id) = self.rare_deck.draw() else { break };
            cards.push(card_db::new_card(&id, false));
        }
        cards
    }

    /// Draw `count` cards from the colorless deck (`DrawFromColorlessRewardDeck`).
    pub fn draw_colorless_reward(&mut self, count: usize) -> Vec<Card> {
        (0..count)
            .filter_map(|_| {
                let id = self.colorless_deck.draw()?;
                Some(card_db::new_card(&id, false))
            })
            .collect()
    }

    /// Remove a card the player took from every deck that holds it
    /// (`AbstractBGDungeon.removeCardFromRewardDeck`).
    fn remove_taken_card(&mut self, card_id: &str) {
        self.card_deck.remove(card_id);
        self.rare_deck.remove(card_id);
        self.colorless_deck.remove(card_id);
    }

    /// Draw the next relic from the relic deck.
    pub fn draw_relic(&mut self) -> Option<String> {
        self.relic_deck.draw()
    }

    /// Draw the next relic suitable for a ShopRoom / Courier: if `BGOld Coin` is drawn,
    /// cycle it back into `relic_deck` (`AbstractBGRelic.drawFromRelicDeck` does `remove(0)`
    /// + `add(copy)`), set the bool flag so the caller grants `BGDiscardedOld Coin`
    /// (`AbstractBGRelic.AbstractDungeonReturnRelicPatch4` / `BGTheCourierRelic`),
    /// and draw the replacement relic.
    pub fn draw_shop_room_relic(&mut self) -> (Option<String>, bool) {
        let Some(id) = self.relic_deck.draw() else {
            return (None, false);
        };
        if id == "BGOld Coin" {
            return (self.relic_deck.draw(), true);
        }
        (Some(id), false)
    }
}

impl GameState {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut state: Self = serde_json::from_str(json)?;

        // Only per-instance die-roll move orders are serialized (`move_order`); other move
        // patterns are fixed per monster type. Restore those so a mid-combat state keeps its
        // move cycle (move_index is serialized). States without move_order (e.g. from the
        // translator) get their encounter's order for that slot, else the monster_db order
        // or a draw from the monster's behavior pool.
        // Ensure combat relic_states is initialized for combat fixtures / live CommunicationMod
        // JSON without serialized relic_states. Restore what CommunicationMod exposes:
        // - `counter == -2` (spent combat-counter relics like Holy Water) -> uses_left = 0
        // - `BGHolyWater` `counter >= 0` -> uses_left = counter
        // - `pulsing` on Centennial Puzzle / Self-Forming Clay -> lost_hp_seen = true
        // - `pulsing` on Mummified Hand -> played_power_this_turn = true
        // Note: CommunicationMod does not expose `usedThisTurn` separately from `pulsing`
        // for non-counter relics that don't pulse unconditionally (e.g. Calipers before block
        // decay, or Centennial Puzzle/Self-Forming Clay before HP loss), so those default to
        // their combat-initial uses.
        let init_relic_states: Vec<crate::screen::CombatRelicState> = state.relics.iter()
            .map(|r| {
                let default_uses = crate::relic_db::combat_initial_uses(&r.id);
                let uses_left = if r.counter == -2 {
                    0
                } else if r.id == "BGHolyWater" && r.counter >= 0 {
                    (r.counter as u8).min(default_uses)
                } else {
                    default_uses
                };
                let lost_hp_seen = r.pulsing
                    && matches!(r.id.as_str(), "BGCentennialPuzzle" | "BGSelf Forming Clay");
                let played_power_this_turn = r.pulsing && r.id == "BGMummified Hand";
                crate::screen::CombatRelicState {
                    uses_left,
                    lost_hp_seen,
                    played_power_this_turn,
                    lantern_ready: false,
                }
            })
            .collect();
        if let Some(Screen::Combat { encounter, monsters, relic_states, .. }) = find_combat_in(&mut state.screen) {
            fill_missing_patterns(encounter, monsters, &mut state.move_order_decks);
            if relic_states.len() < init_relic_states.len() {
                relic_states.extend(init_relic_states.into_iter().skip(relic_states.len()));
            }
        }

        // Build unordered reward pools from observed state if possible
        if state.reward_pools.is_none() {
            if let Some(character) = state.infer_character() {
                let deck_ids: Vec<String> = state.deck.iter().map(|c| c.id.clone()).collect();
                let relic_ids: Vec<String> = state.relics.iter().map(|r| r.id.clone()).collect();
                let potion_ids: Vec<String> = state
                    .potions
                    .iter()
                    .filter_map(|p| p.as_ref().map(|p| p.id.clone()))
                    .collect();
                state.reward_pools =
                    Some(RewardPools::from_observed(character, &deck_ids, &relic_ids, &potion_ids));
            }
        }

        Ok(state)
    }

    /// Create a new Act 1 Ironclad game from a seed (`final_act = 1`).
    pub fn new_ironclad_game(seed: u64) -> Self {
        Self::new_ironclad_game_with_final_act(seed, 1).expect("final_act 1 is valid")
    }

    /// Create a new Ironclad game from a seed ending after `final_act` (1 to 4). With 4, the
    /// keys can be gained, and the run ends after Act 3 without all three of them.
    pub fn new_ironclad_game_with_final_act(seed: u64, final_act: u8) -> Result<Self, String> {
        if !(1..=ENDING_ACT).contains(&final_act) {
            return Err(format!("final_act must be in 1..={ENDING_ACT}, got {final_act}"));
        }

        let mut rng = crate::rng::Rng::from_seed(seed);
        let (map, start_node) =
            crate::dungeon::generate_act_map_with_key(1, final_act >= ENDING_ACT, &mut rng);

        fn card(id: &str, cost: i8, card_type: &str) -> Card {
            Card { id: id.to_string(), name: id.to_string(), cost, card_type: card_type.to_string(), upgraded: false }
        }

        let deck = vec![
            card("BGStrike_R", 1, "ATTACK"),
            card("BGStrike_R", 1, "ATTACK"),
            card("BGStrike_R", 1, "ATTACK"),
            card("BGStrike_R", 1, "ATTACK"),
            card("BGStrike_R", 1, "ATTACK"),
            card("BGDefend_R", 1, "SKILL"),
            card("BGDefend_R", 1, "SKILL"),
            card("BGDefend_R", 1, "SKILL"),
            card("BGDefend_R", 1, "SKILL"),
            card("BGBash", 2, "ATTACK"),
        ];

        let relics = vec![
            Relic {
                id: "BoardGame:BGTheDieRelic".to_string(),
                name: "Loaded Die".to_string(),
                counter: -1,
                clickable: false,
                pulsing: false,
            },
            Relic {
                id: "BoardGame:BurningBlood".to_string(),
                name: "Burning Blood".to_string(),
                counter: -1,
                clickable: false,
                pulsing: false,
            },
        ];

        let mut state = GameState {
            hp: 8,
            max_hp: 8,
            gold: 5,
            floor: 0,
            act: 1,
            ascension: 0,
            deck,
            relics,
            potions: vec![None, None],
            screen: vec![Screen::new_map(&map, start_node)],
            map: Some(map),
            actions: vec![],
            reward_pools: None,
            effect_queue: std::collections::VecDeque::new(),
            waiting_effects: Vec::new(),
            death_fight_progress: 0.0,
            death_progress_floor: None,
            boss_hp_scales: [1.0; 4],
            misc_rng: crate::rng::Rng::from_seed(seed.wrapping_add(0x5EED_CAFE)),
            final_act,
            keys: Keys::default(),
            start_act: 1,
            forced_start_act: None,
            act_rng: crate::rng::Rng::from_seed(seed.wrapping_add(ACT_RNG_SALT)),
            move_order_decks: monster_db::MoveOrderDecks::new(seed),
        };

        state.reward_pools = Some(RewardPools::new(
            reward_deck::Character::Ironclad, seed,
        ));
        state.determinize(seed);

        // BGNeowEvent: every Act 1 run starts with a guaranteed "Choose a Card" reward
        // followed by 1 of 3 options from a randomly drawn Neow Blessing card, before Act 1 Map.
        let neow_screen = generate_neow_screen(&mut rng);
        state.screen.push(neow_screen);
        state.effect_queue.push_back((Effect::ChooseCardReward, ResolvedTarget::NoTarget));
        state.drain_effect_queue();
        Ok(state)
    }

    /// Apply pre-battle starting effects for all monsters in combat.
    /// Call this after monsters are populated and before the player's first action.
    /// Initialize combat: copy deck into draw pile, shuffle, set energy, draw opening hand.
    pub fn start_combat(&mut self) {
        self.queue_combat_start();
        // One drain for the whole setup.
        self.drain_effect_queue();
    }

    /// A combat screen for an encounter with its monsters in place, ready for `start_combat`.
    fn build_combat_screen(&mut self, enc_id: &str, seed: u64) -> Screen {
        let mut combat = Screen::new_combat(enc_id, seed);
        let hp_scale = self.hp_scale_for(enc_id);
        // Populate monsters from encounter_db
        if let Some(enc) = encounter_db::lookup(enc_id) {
            if let Screen::Combat { monsters, rng, .. } = &mut combat {
                for em in enc.monsters {
                    // The encounter's own move order, else the monster_db
                    // pattern (pools draw one of their orders)
                    let pattern = if let Some(pattern) = em.pattern {
                        pattern
                    } else if let Some(info) = monster_db::lookup(em.id) {
                        self.move_order_decks.draw(info)
                    } else {
                        monster_db::MovePattern::default()
                    };
                    let hp = scale_hp(em.hp, hp_scale);
                    monsters.push(crate::types::Monster {
                        id: em.id.to_string(),
                        name: em.id.to_string(),
                        hp,
                        max_hp: hp,
                        block: 0,
                        intent: "UNKNOWN".to_string(),
                        damage: None,
                        hits: 1,
                        powers: vec![],
                        state: MonsterState::Alive,
                        move_index: em.move_index,
                        pattern,
                        lethal_response_used: false,
                        cannot_lose: false,
                        x: em.x,
                    });
                }

                // Extra monsters drawn without replacement from a shared pool
                // (e.g. Act 1 Gremlin Teams: BGSpawnTwoGremlinsAction.POSX[1..=2]).
                if let Some(ps) = enc.pool_spawn {
                    let mut pool_indices: Vec<usize> = (0..ps.pool.len()).collect();
                    rng.shuffle(&mut pool_indices);
                    for (slot, &pick) in pool_indices[..ps.xs.len()].iter().enumerate() {
                        let (gid, ghp) = ps.pool[pick];
                        let pattern = if let Some(info) = monster_db::lookup(gid) {
                            self.move_order_decks.draw(info)
                        } else {
                            monster_db::MovePattern::default()
                        };
                        monsters.push(crate::types::Monster {
                            id: gid.to_string(),
                            name: gid.to_string(),
                            hp: ghp,
                            max_hp: ghp,
                            block: 0,
                            intent: "UNKNOWN".to_string(),
                            damage: None,
                            hits: 1,
                            powers: vec![],
                            state: MonsterState::Alive,
                            move_index: 0,
                            pattern,
                            lethal_response_used: false,
                            cannot_lose: false,
                            x: Some(ps.xs[slot]),
                        });
                    }
                }
            }
        }
        combat
    }

    /// The map node the player is on.
    fn current_node(&self) -> Option<&crate::map::MapNode> {
        let node = self.screen.iter().rev().find_map(|s| match s {
            Screen::Map { current_node, .. } => Some(*current_node),
            _ => None,
        })?;
        self.map.as_ref()?.nodes.get(node)
    }

    /// How many rows of the act's map the player has entered a room on (0 before the first
    /// move). None without a map screen.
    pub(crate) fn rows_entered(&self) -> Option<u8> {
        let nodes = &self.map.as_ref()?.nodes;
        self.screen.iter().rev().find_map(|s| match s {
            Screen::Map { current_node, available_nodes } => {
                // No room leads back to row 0, so it is only on offer before the first move.
                let not_started = available_nodes.iter()
                    .any(|n| nodes.get(n.node_index).is_some_and(|n| n.y == 0));
                Some(if not_started { 0 } else { nodes.get(*current_node).map_or(0, |n| n.y + 1) })
            }
            _ => None,
        })
    }

    /// Whether `key` can still be gained (`Settings.isFinalActAvailable && !Settings.has*Key`).
    fn key_is_missing(&self, key: Key) -> bool {
        self.final_act >= ENDING_ACT && !self.keys.has(key)
    }

    /// Whether the player is in the room of the elite with the Emerald Key.
    fn in_emerald_elite_room(&self) -> bool {
        let Some(map) = self.map.as_ref() else { return false };
        match (map.emerald_node.and_then(|i| map.nodes.get(i)), self.current_node()) {
            (Some(elite), Some(node)) => std::ptr::eq(elite, node),
            _ => false,
        }
    }

    /// Seed of the map node the player is on (0 without a map).
    fn current_node_seed(&self) -> u64 {
        self.current_node().map_or(0, |n| n.seed)
    }

    /// The event of the room the player is in, also once the event is over.
    fn current_event_id(&self) -> Option<&str> {
        self.current_node().filter(|n| n.kind == MapNodeKind::Event)?.encounter.as_deref()
    }

    /// The next encounter of the current act's shuffled list, after those the map's nodes
    /// took (`getMonsterForRoomCreation` / `getEliteMonsterForRoomCreation`). Bosses and other
    /// acts' encounters (`BGMindBloom`), and states without the hidden spares (read from JSON),
    /// get a random one from `act`'s `pool` instead.
    fn next_event_encounter(&mut self, act: u8, pool: encounter_db::EncounterPool) -> String {
        let spare = self.map.as_ref().filter(|_| act == self.act).and_then(|m| match pool {
            encounter_db::EncounterPool::Strong => m.spares.hallway.clone(),
            encounter_db::EncounterPool::Elite => m.spares.elite.clone(),
            _ => None,
        });
        spare.unwrap_or_else(|| {
            let mut ids = encounter_db::encounter_pool(act, pool);
            self.misc_rng.shuffle(&mut ids);
            ids.first().unwrap_or_else(|| panic!("no {pool:?} encounters in act {act}")).to_string()
        })
    }

    /// Whether an event option with this condition is offered.
    pub fn meets_event_condition(&self, condition: &EventCondition) -> bool {
        match condition {
            EventCondition::MinGold(gold) => self.gold >= *gold,
            EventCondition::HasRelic(id) => self.has_relic(id),
            EventCondition::HasUpgradableCard => !self.upgradeable_cards().is_empty(),
            EventCondition::HasPurgeableCard => !self.purgeable_cards().is_empty(),
            EventCondition::HasPurgeableCardOfRarity(rarities) => {
                !self.purgeable_cards_of_rarity(rarities).is_empty()
            }
            EventCondition::HasPotion => self.potions.iter().any(|p| p.is_some()),
            EventCondition::HasTradeableRelic => self.relics.iter().any(crate::relic_db::is_tradeable),
            EventCondition::All(conditions) => conditions.iter().all(|c| self.meets_event_condition(c)),
        }
    }

    /// The event options whose conditions hold, as choices. `seed` (the map node's) goes into
    /// every effect that rolls a die, now or after a further question.
    fn event_choices(&self, options: &'static [EventOptionInfo], seed: u64) -> Vec<(String, Vec<Effect>)> {
        options
            .iter()
            .filter(|o| o.condition.as_ref().is_none_or(|c| self.meets_event_condition(c)))
            .map(|o| {
                let effects = o.effects.iter().map(|e| match e {
                    Effect::EventDieRoll { outcomes, auto_apply_relics, .. } => {
                        Effect::EventDieRoll { seed, outcomes, auto_apply_relics: *auto_apply_relics }
                    }
                    Effect::OfferEventOptions { options, .. } => Effect::OfferEventOptions { seed, options },
                    other => other.clone(),
                });
                (o.label.to_string(), effects.collect())
            })
            .collect()
    }

    /// Set up the combat screen and queue its opening effects, without running them.
    fn queue_combat_start(&mut self) {
        let mut shuffled_deck = self.deck.clone();

        let init_relic_states: Vec<crate::screen::CombatRelicState> = self.relics.iter()
            .map(|r| crate::screen::CombatRelicState {
                uses_left: crate::relic_db::combat_initial_uses(&r.id),
                lost_hp_seen: false,
                played_power_this_turn: false,
                lantern_ready: false,
            })
            .collect();

        if let Some(Screen::Combat {
            encounter, draw_pile, player_energy, turn, monsters, die_roll,
            initial_die_roll, die_locked, took_damage_this_turn, relic_states, rng, ..
        }) = find_combat_in(&mut self.screen)
        {
            // Shuffle the deck using the combat RNG
            rng.shuffle(&mut shuffled_deck);
            *draw_pile = shuffled_deck;
            *player_energy = 0;
            *turn = 1;
            *die_roll = None;
            *initial_die_roll = None;
            *die_locked = true;
            *took_damage_this_turn = false;
            *relic_states = init_relic_states;

            // Resolve patterns and initial monster intents. Die-roll monsters get
            // their move when RollDie below sets the turn's roll.
            fill_missing_patterns(encounter, monsters, &mut self.move_order_decks);
            for monster in monsters.iter_mut() {
                if let Some(info) = monster_db::lookup(&monster.id) {
                    let move_idx = monster_db::next_move(monster.pattern, 1, 1, monster.move_index);
                    monster.move_index = move_idx;
                    let actual_move = monster_db::resolve_move_index(monster.pattern, move_idx);
                    update_monster_display(monster, info, actual_move);
                }
            }
        }

        // Turn-1 order matches the mod (BGTheDieRelic.atTurnStartPostDraw):
        // 0. Fill base energy before StartOfCombat relics (so Lantern adds on top).
        self.effect_queue.push_back((Effect::RechargeEnergy, ResolvedTarget::NoTarget));

        // 1. Monsters' starting powers (usePreBattleAction)
        if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
            for i in crate::screen::monster_turn_order(monsters, turn_order) {
                if let Some(info) = monster_db::lookup(&monsters[i].id) {
                    for effect in info.starting_effects {
                        self.effect_queue.push_back((effect.clone(), ResolvedTarget::Monster(i as u8)));
                    }
                }
            }
        }

        // The elite with the Emerald Key comes with 2 Burns (`BurningEliteBuffPatch`), also if the
        // player already has the key: `AbstractPlayer.preBattlePrep` queues them between the
        // monsters' powers and the relics.
        if self.final_act >= ENDING_ACT && self.in_emerald_elite_room() {
            self.effect_queue.push_back((
                Effect::AddCardToDrawPileAtRandom { card_id: "BGBurn", count: 2 },
                ResolvedTarget::NoTarget,
            ));
        }

        // 2. Start-of-combat relic triggers (atBattleStart: Anchor, Bag of Preparation, Lantern, Frozen Core, ...)
        for (effect, target) in crate::relic_db::collect_relic_triggered_effects(
            power_db::Trigger::StartOfCombat, &self.relics,
        ) {
            self.effect_queue.push_back((effect, target));
        }

        // 3. Draw opening hand, then roll the die (atTurnStartPostDraw) so die-modifier
        //    decisions see the drawn hand and starting powers.
        let base_draw = self.player_turn_draw();
        self.effect_queue.push_back((Effect::Draw(base_draw), ResolvedTarget::NoTarget));
        self.effect_queue.push_back((Effect::RollDie, ResolvedTarget::NoTarget));
    }

    /// Queue reactive power triggers and resolve lethal responses after a monster is
    /// hit by a damage effect (`Damage`, `DamageFixed`, `DamageAll`, `DamageFixedAll`,
    /// `DamageBasedOn`).
    ///
    /// Runs reactive triggers BEFORE any lethal power-clearing (matching Java
    /// `AbstractMonster.damage`, where `onAttacked` runs before `die()` / `powers.clear()`).
    fn handle_monster_damage(&mut self, monster_idx: u8, result: &DamageResult, kind: DamageKind) {
        if !result.hit {
            return;
        }
        if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
            let idx = monster_idx as usize;
            if idx >= monsters.len() {
                return;
            }

            let target = ResolvedTarget::Monster(monster_idx);
            let event_val = result.unblocked_damage as i32;

            // 1. Reactive triggers while monster.powers is still intact.
            let from_card = matches!(kind, DamageKind::Attack | DamageKind::ZeroHits);
            if from_card || matches!(kind, DamageKind::Ownerless) {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnHit,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            if matches!(kind, DamageKind::Ownerless) {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnHitWithoutCard,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            if result.hp_lost > 0 {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnDamaged,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            if !matches!(kind, DamageKind::ZeroHits) && result.hp_lost > 0 {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnNormalOrThornsDamage,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            if from_card && result.hp_lost > 0 {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnAttacked,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            if from_card && result.hp_lost > 0 && result.survived {
                let triggered = power_db::collect_triggered_effects_with_value(
                    power_db::Trigger::MonsterOnAttackedSurvived,
                    &monsters[idx].powers,
                    target,
                    event_val,
                );
                queue_triggered(&mut self.effect_queue, triggered);
            }

            // 2. Lethal transition / response when monster reached 0 HP.
            if result.reached_zero {
                let lethal = monster_db::lookup(&monsters[idx].id)
                    .and_then(|info| info.lethal_response);
                let mut handled_by_response = false;
                let mut cascade_same_id = false;
                if let Some(resp) = lethal {
                    if !(resp.once && monsters[idx].lethal_response_used) {
                        let condition_met = match resp.condition {
                            monster_db::LethalCondition::Always => true,
                            monster_db::LethalCondition::WhileOtherAliveSameId => {
                                let id = &monsters[idx].id;
                                monsters.iter().enumerate().any(|(j, other)| {
                                    j != idx && other.id == *id && other.state == MonsterState::Alive
                                })
                            }
                        };
                        if condition_met {
                            handled_by_response = true;
                            if resp.once {
                                monsters[idx].lethal_response_used = true;
                            }
                            match resp.mode {
                                monster_db::LethalMode::HalfDead => {
                                    monsters[idx].state = MonsterState::HalfDead;
                                }
                                monster_db::LethalMode::StillUp => {
                                    monsters[idx].cannot_lose = true;
                                }
                            }
                            if resp.clears_powers {
                                // BGAwakenedOne.damage / BGDarkling.damage fire p.onDeath()
                                // before clearing powers.
                                let on_death = power_db::collect_triggered_effects(
                                    power_db::Trigger::MonsterOnDeath,
                                    &monsters[idx].powers,
                                    target,
                                );
                                queue_triggered(&mut self.effect_queue, on_death);
                                monsters[idx].powers.clear();
                            }
                            match resp.mode {
                                monster_db::LethalMode::HalfDead => {
                                    // Half-dead monsters are immediately untargetable; run their
                                    // response effects (e.g. SetMonsterMove) immediately so their
                                    // displayed intent updates right away (BGSlimeBoss/BGAwakenedOne).
                                    for effect in resp.effects.iter().rev() {
                                        self.effect_queue.push_front((effect.clone(), target));
                                    }
                                }
                                monster_db::LethalMode::StillUp => {
                                    // Still-up responses queue behind remaining hits of the current
                                    // card (BGChamp.die / BGTimeEater.die addToBottom).
                                    for effect in resp.effects {
                                        push_before_turn_barrier(&mut self.effect_queue, (effect.clone(), target));
                                    }
                                }
                            }
                        } else if matches!(resp.condition, monster_db::LethalCondition::WhileOtherAliveSameId) {
                            cascade_same_id = true;
                        }
                    }
                }
                if !handled_by_response {
                    monsters[idx].state = MonsterState::Dead;
                    let on_killed = monster_db::lookup(&monsters[idx].id).map_or(&[][..], |info| info.on_killed);
                    for effect in on_killed.iter().rev() {
                        self.effect_queue.push_front((effect.clone(), target));
                    }
                    push_before_turn_barrier(&mut self.effect_queue, (Effect::MonsterDeath(monster_idx), target));
                    if cascade_same_id {
                        let id = monsters[idx].id.clone();
                        for j in crate::screen::monster_turn_order(monsters, turn_order) {
                            if j != idx && monsters[j].id == id && monsters[j].state == MonsterState::HalfDead {
                                monsters[j].state = MonsterState::Dead;
                                push_before_turn_barrier(
                                    &mut self.effect_queue,
                                    (Effect::MonsterDeath(j as u8), ResolvedTarget::Monster(j as u8)),
                                );
                            }
                        }
                    }
                }
            }

            // 3. Block break transition (e.g. Guardian).
            if result.block_broken && (result.hp_lost > 0 || result.reached_zero) {
                if let Some(new_state) = monsters[idx].pattern.on_block_broken(monsters[idx].move_index) {
                    monsters[idx].move_index = new_state;
                    if let Some(info) = monster_db::lookup(&monsters[idx].id) {
                        let actual_move = monster_db::resolve_move_index(monsters[idx].pattern, new_state);
                        update_monster_display(&mut monsters[idx], info, actual_move);
                    }
                }
            }
        }
    }

    pub fn current_screen(&self) -> &Screen {
        static COMPLETE: Screen = Screen::Complete;
        self.screen.last().unwrap_or(&COMPLETE)
    }

    /// Fraction of the current fight's enemy HP removed, in [0, 1]:
    /// 1 − (enemy HP remaining) / (max HP of every monster in the fight).
    /// - Killed and mid-fight summoned monsters count toward the total, so a
    ///   split or summon lowers the fraction.
    /// - Escaped monsters keep their HP as remaining: running away isn't damage.
    /// - A monster waiting to split counts its pending summons as both total
    ///   and remaining, so the value doesn't jump to 1 and back around a split.
    /// 0 outside combat.
    pub fn fight_progress(&self) -> f32 {
        let Some(Screen::Combat { monsters, encounter, .. }) =
            self.screen.iter().rev().find(|s| matches!(s, Screen::Combat { .. }))
        else {
            return 0.0;
        };
        let scale = self.hp_scale_for(encounter);
        let pending_summons: u32 = monsters
            .iter()
            .filter(|m| m.state == MonsterState::HalfDead)
            .map(|m| pending_summon_hp(m, scale))
            .sum();
        // A second life is still to come until the monster has healed for it: before it first
        // falls, and while it is down.
        let second_life_total: u32 = monsters.iter().map(|m| second_life_hp(m, scale)).sum();
        let second_life_remaining: u32 = monsters
            .iter()
            .filter(|m| match m.state {
                MonsterState::Dead => false,
                MonsterState::HalfDead => true,
                MonsterState::Alive => !m.lethal_response_used || (m.cannot_lose && m.hp == 0),
            })
            .map(|m| second_life_hp(m, scale))
            .sum();
        let total: u32 = monsters.iter().map(|m| m.max_hp as u32).sum::<u32>()
            + pending_summons
            + second_life_total;
        if total == 0 {
            return 0.0;
        }
        // Killed monsters are at 0 HP; escaped ones keep theirs.
        let remaining: u32 = monsters.iter().map(|m| m.hp.min(m.max_hp) as u32).sum::<u32>()
            + pending_summons
            + second_life_remaining;
        1.0 - remaining as f32 / total as f32
    }

    /// HP multiplier for monsters in the given encounter: this act's `boss_hp_scales`
    /// in a boss fight, 1 elsewhere.
    pub fn hp_scale_for(&self, encounter: &str) -> f32 {
        if encounter_db::is_boss(encounter) { self.act_boss_hp_scale() } else { 1.0 }
    }

    /// The current act's entry of `boss_hp_scales`.
    fn act_boss_hp_scale(&self) -> f32 {
        self.boss_hp_scales[self.act.clamp(1, 4) as usize - 1]
    }

    /// The fight in progress, if any: the topmost Combat screen, including when
    /// a sub-screen (target/hand/choice select, ...) sits on top of it. None
    /// once the game is over, even if the player died with Combat underneath.
    pub fn active_combat(&self) -> Option<&Screen> {
        if matches!(self.current_screen(), Screen::GameOver { .. }) {
            return None;
        }
        self.screen.iter().rev().find(|s| matches!(s, Screen::Combat { .. }))
    }

    /// This state with any sub-screens above the fight in progress (target,
    /// hand, X-cost select, ...) removed, along with the queued effects that were
    /// waiting for them. The network reads the same thing from both, and the
    /// result always serializes (X-cost select can't).
    pub fn without_combat_subscreens(&self) -> GameState {
        let mut out = self.clone();
        if self.active_combat().is_some() {
            if let Some(idx) = out.screen.iter().rposition(|s| matches!(s, Screen::Combat { .. })) {
                if idx + 1 < out.screen.len() {
                    out.screen.truncate(idx + 1);
                    out.clear_effects();
                }
            }
        }
        out
    }

    /// JSON with the whole screen stack, bottom first, instead of only the top
    /// screen, and any effects waiting for a sub-decision; `from_json` reads
    /// either. Fails on screens that don't serialize (X-cost select), so use
    /// `without_combat_subscreens` first.
    pub fn to_json_with_stack(&self) -> serde_json::Result<String> {
        let mut value = serde_json::to_value(self)?;
        value["screen"] = serde_json::to_value(&self.screen)?;
        if !self.effect_queue.is_empty() {
            value["effect_queue"] = serde_json::to_value(&self.effect_queue)?;
        }
        if !self.waiting_effects.is_empty() {
            value["waiting_effects"] = serde_json::to_value(&self.waiting_effects)?;
        }
        serde_json::to_string(&value)
    }

    /// This state as if the fight in progress had just ended with `hp` HP and
    /// nothing else changed: the fight and every screen above it are removed,
    /// and rewards are ignored. If the act is over (empty map `available_nodes`),
    /// uses the shared act-end decision: final act (or combat-only) ->
    /// `GameOver { victory: true }`; earlier act -> `Effect::AdvanceAct` (start of
    /// next act, healed). None outside a fight.
    pub fn post_combat_state(&self, hp: u16) -> Option<GameState> {
        self.active_combat()?;
        let idx = self.screen.iter().rposition(|s| matches!(s, Screen::Combat { .. }))?;
        let mut out = self.clone();
        out.screen.truncate(idx);
        out.clear_effects();
        out.hp = hp.min(out.max_hp);
        match out.screen.last() {
            None | Some(Screen::Complete) => {
                out.effect_queue.push_back((Effect::WinRun, ResolvedTarget::NoTarget));
            }
            _ => {
                out.queue_act_end_if_over();
            }
        }
        if !out.effect_queue.is_empty() {
            out.drain_effect_queue();
        }
        Some(out)
    }

    /// Hash of everything a fight's post-combat states share apart from HP:
    /// the out-of-combat player fields, deck, relics and potions. Equal keys
    /// mean `post_combat_state(h)` encodes the same for every `h`, so search
    /// can cache their values per fight.
    pub fn post_combat_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            self.max_hp,
            self.gold,
            self.floor,
            self.act,
            self.final_act,
            self.keys,
            self.ascension,
            self.map.is_some(),
            // The same floor can be a hallway fight, or the boss after `BGSecretPortal`.
            self.rows_entered(),
            self.boss_hp_scales.map(f32::to_bits),
        )
            .hash(&mut h);
        (&self.deck, &self.relics, &self.potions).hash(&mut h);
        h.finish()
    }

    pub fn current_screen_mut(&mut self) -> &mut Screen {
        if self.screen.is_empty() {
            self.screen.push(Screen::Complete);
        }
        self.screen.last_mut().unwrap()
    }

    pub fn set_screen(&mut self, s: Screen) {
        if self.screen.is_empty() {
            self.screen.push(s);
        } else {
            let last = self.screen.len() - 1;
            self.screen[last] = s;
        }
    }

    pub fn push_screen(&mut self, s: Screen) {
        self.screen.push(s);
    }

    /// Push a TargetSelect screen, or auto-resolve if there's exactly one live monster.
    /// Returns true if the screen was pushed (caller should pause), false if auto-resolved.
    /// If no live monsters remain, the effects are dropped (nothing to target).
    fn push_target_select_or_resolve(&mut self, reason: TargetReason, effects: Vec<Effect>) -> bool {
        let live_targets = if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
            monsters.iter().enumerate()
                .filter(|(_, m)| m.state == MonsterState::Alive)
                .map(|(i, _)| i as u8)
                .collect::<Vec<u8>>()
        } else {
            vec![]
        };

        if live_targets.is_empty() {
            // No targets — skip the effects entirely
            false
        } else if live_targets.len() == 1 {
            let target = ResolvedTarget::Monster(live_targets[0]);
            for effect in effects.into_iter().rev() {
                self.effect_queue.push_front((effect, target));
            }
            false
        } else {
            self.push_screen(Screen::TargetSelect { reason, effects });
            true
        }
    }

    /// Decide what happens when the current act's map has no nodes left:
    /// final act -> win the run; earlier act -> advance to the next act. Act 4 needs all three
    /// keys; without them the run is won there too (`SpireHeart.buttonEffect`).
    fn act_end_effect(&self) -> Effect {
        let next_act_is_locked = self.act + 1 == ENDING_ACT && !self.keys.all();
        if self.act >= self.final_act || next_act_is_locked {
            Effect::WinRun
        } else {
            Effect::AdvanceAct
        }
    }

    /// If the current top screen is a `Map` with no available nodes left, queue the
    /// act-end effect (`WinRun` or `AdvanceAct`) once without mutating state directly.
    fn queue_act_end_if_over(&mut self) {
        if let Screen::Map { available_nodes, .. } = self.current_screen() {
            if available_nodes.is_empty()
                && !self.effect_queue.iter().any(|(e, _)| matches!(e, Effect::AdvanceAct | Effect::WinRun))
            {
                let effect = self.act_end_effect();
                self.effect_queue.push_back((effect, ResolvedTarget::NoTarget));
            }
        }
    }

    /// Start `act`'s dungeon (`AbstractDungeon.dungeonTransitionSetup` and the act's
    /// constructor): its map replaces the Map screen and the player heals.
    fn enter_act(&mut self, act: u8) {
        self.act = act;

        // Shuffle the card reward deck (`BGTheCity.java:154`, `BGTheBeyond.java:101`, and the
        // `BGTheEnding` constructor). Rare, relic, boss relic, potion, curse and colorless decks
        // carry over as-is.
        if let Some(pools) = &mut self.reward_pools {
            let rng = &mut self.act_rng;
            pools.card_deck.shuffle(&mut |items| rng.shuffle(items));
        }

        // Generate the act's map from the determinized act RNG and replace Map.
        let emerald_key = self.key_is_missing(Key::Emerald);
        let (map, start_node) =
            crate::dungeon::generate_act_map_with_key(self.act, emerald_key, &mut self.act_rng);
        self.set_screen(Screen::new_map(&map, start_node));
        self.map = Some(map);

        // Heal (`patches/Ascension259Patch.java`, `MaxHPPatch`: lines 45-51): to full below A6,
        // else 4, routed through `Effect::Heal`.
        let heal_amount = if self.ascension >= 6 { 4 } else { self.max_hp };
        self.effect_queue.push_front((Effect::Heal(heal_amount), ResolvedTarget::NoTarget));
    }

    /// Close the top screen. The effects that waited for it go to the back of the queue, for
    /// the next `drain_effect_queue`.
    pub fn pop_screen(&mut self) {
        self.resume_effects_waiting_for_top_screen();
        if self.screen.len() > 1 {
            self.screen.pop();
        } else {
            self.set_screen(Screen::Complete);
        }
        // If we've returned to a Map with no available nodes, queue act end (win or advance).
        self.queue_act_end_if_over();
    }

    /// Determinize all unordered pools by shuffling with the given seed.
    /// After this call, all pools are Ordered and can be drawn from.
    pub fn determinize(&mut self, seed: u64) {
        let mut rng = crate::rng::Rng::from_seed(seed);
        if let Some(pools) = &mut self.reward_pools {
            pools.determinize(&mut |items| {
                rng.shuffle(items);
            });
        }
        self.misc_rng = crate::rng::Rng::from_seed(seed.wrapping_add(0x5EED_CAFE));
        self.act_rng = crate::rng::Rng::from_seed(seed.wrapping_add(ACT_RNG_SALT));
        self.move_order_decks.determinize(seed);
    }

    pub fn has_relic(&self, id: &str) -> bool {
        self.relics.iter().any(|r| r.id == id)
    }

    /// True if the player owns `id` with `counter > 0` (e.g. Eggs, Wing Boots).
    pub fn has_active_relic(&self, id: &str) -> bool {
        self.relics.iter().any(|r| r.id == id && r.counter > 0)
    }

    /// Base energy refilled at the start of each player turn (3 + energy boss relics, capped at MAX_ENERGY).
    pub fn player_max_energy(&self) -> u8 {
        let extra = self.relics.iter()
            .filter(|r| crate::relic_db::is_energy_boss_relic(&r.id))
            .count() as u8;
        3u8.saturating_add(extra).min(MAX_ENERGY)
    }

    /// Number of cards drawn at the start of each turn (5 + BGRing of the Serpent).
    pub fn player_turn_draw(&self) -> u8 {
        let extra = self.relics.iter().filter(|r| r.id == "BGRing of the Serpent").count() as u8;
        5u8.saturating_add(extra)
    }

    /// True if an active Egg relic (`BGMolten Egg 2` for Attacks, `BGToxic Egg 2` for Skills)
    /// would upgrade this card when obtained.
    fn egg_for_card(&self, card: &Card) -> Option<&'static str> {
        match card_type_of(card) {
            Some(card_db::CardType::Attack) if self.has_active_relic("BGMolten Egg 2") => {
                Some("BGMolten Egg 2")
            }
            Some(card_db::CardType::Skill) if self.has_active_relic("BGToxic Egg 2") => {
                Some("BGToxic Egg 2")
            }
            _ => None,
        }
    }

    /// Preview-upgrade cards offered on rewards/shop when Molten/Toxic Egg has charges > 0
    /// (BGMoltenEgg2.onPreviewObtainCard / BGToxicEgg2.onPreviewObtainCard).
    fn apply_egg_previews(&self, cards: &mut [Card]) {
        for c in cards.iter_mut() {
            if !c.upgraded && self.egg_for_card(c).is_some() {
                card_db::set_upgraded(c, true);
            }
        }
    }

    /// Apply active Egg previews to any open reward screens on the stack
    /// (BGMoltenEgg2.onEquip / BGToxicEgg2.onEquip) and to the shop the Egg was bought in.
    fn refresh_egg_previews(&mut self) {
        let molten = self.has_active_relic("BGMolten Egg 2");
        let toxic = self.has_active_relic("BGToxic Egg 2");
        if !molten && !toxic {
            return;
        }
        let preview = |c: &mut Card| {
            if c.upgraded {
                return;
            }
            match card_type_of(c) {
                Some(card_db::CardType::Attack) if molten => card_db::set_upgraded(c, true),
                Some(card_db::CardType::Skill) if toxic => card_db::set_upgraded(c, true),
                _ => {}
            }
        };
        for screen in &mut self.screen {
            match screen {
                Screen::CombatRewards { rewards, .. } => {
                    for r in rewards.iter_mut() {
                        if r.reward_type != "UPGRADED_CARD" {
                            for c in &mut r.cards {
                                preview(c);
                            }
                        }
                    }
                }
                Screen::CardReward { cards, .. } => {
                    for c in cards.iter_mut() {
                        preview(c);
                    }
                }
                Screen::BossRelic { cards, .. } => {
                    for c in cards.iter_mut() {
                        preview(c);
                    }
                }
                // Not onEquip but StoreRelic.purchaseRelic (base game), on both rows.
                Screen::Shop { cards, .. } => {
                    for sc in cards.iter_mut() {
                        preview(&mut sc.card);
                    }
                }
                _ => {}
            }
        }
    }

    /// Undo the upgrade previews in an open shop when an Egg runs out of charges, then preview
    /// them again with any Egg still active (`BGMoltenEgg2.resetCardUpgradesWhenEggsUsedUp`,
    /// which BGToxicEgg2 also calls).
    ///
    /// The mod's loop over the second row writes its replacement into the first row: if the
    /// third colorless card shows an upgrade, it keeps it, and an unupgraded copy of it takes
    /// the place of the first card of the first row ("duping a MasterOfStrategy", says its
    /// TODO). With the first row sold out, the mod crashes there; here nothing is replaced.
    fn reset_egg_previews(&mut self) {
        let molten = self.has_active_relic("BGMolten Egg 2");
        let toxic = self.has_active_relic("BGToxic Egg 2");
        let without_used_up_egg = |card: &Card| {
            let upgraded = match card_type_of(card) {
                Some(card_db::CardType::Attack) => molten,
                Some(card_db::CardType::Skill) => toxic,
                _ => false,
            };
            let mut card = card.clone();
            card_db::set_upgraded(&mut card, upgraded);
            card
        };
        for screen in &mut self.screen {
            if let Screen::Shop { cards, .. } = screen {
                for sc in cards.iter_mut().filter(|sc| !sc.second_row && sc.card.upgraded) {
                    sc.card = without_used_up_egg(&sc.card);
                }
                let misplaced = cards.iter().find(|sc| sc.second_row && sc.card.upgraded)
                    .map(|sc| ShopCard { card: without_used_up_egg(&sc.card), second_row: false, ..sc.clone() });
                if let (Some(copy), Some(first)) = (misplaced, cards.iter_mut().find(|sc| !sc.second_row)) {
                    *first = copy;
                }
            }
        }
    }

    /// True if the current room is an Elite combat/reward room (used by Eggs'
    /// `!(getCurrRoom() instanceof MonsterRoomElite && actNum >= 2)` check).
    fn current_room_is_elite(&self) -> bool {
        if self.screen.iter().any(|s| matches!(s, Screen::CombatRewards { from_elite: true, .. })) {
            return true;
        }
        if !matches!(self.current_screen(), Screen::Map { .. }) {
            for s in self.screen.iter().rev() {
                if let Screen::Map { current_node, .. } = s {
                    return self.map.as_ref()
                        .and_then(|m| m.nodes.get(*current_node))
                        .is_some_and(|n| n.kind == MapNodeKind::Elite);
                }
            }
        }
        false
    }

    /// True once the player has entered the current act's map (row 0 has been visited,
    /// so `stored` points to row >= 1). Before the first step of any act (`firstRoomChosen == false`
    /// / `currMapNode.y == -1`), `BGWingBoots.wingedIsConnectedToPatch` does not apply.
    fn has_entered_current_map(&self, stored: &[crate::screen::MapChoice]) -> bool {
        let (Some(map), Some(first)) = (&self.map, stored.first()) else {
            return false;
        };
        map.nodes.get(first.node_index).is_some_and(|n| n.y > 0)
    }

    /// A relic that adds `reach` to the next move on the map.
    fn relic_with_map_reach(&self, reach: MapReach) -> Option<&Relic> {
        self.relics.iter().find(|r| crate::relic_db::map_reach(r) == Some(reach))
    }

    /// Compute the reachable map nodes from the Map screen, adding those a relic lets the
    /// player jump to (BGWingBoots.wingedIsConnectedToPatch).
    ///
    /// Only nodes with a path onwards can be jumped to: `DungeonMapScreen.updateImage` leaves
    /// the others out of `visibleMapNodes`. That rules out the boss, whose icon can only be
    /// clicked from the last rest row (`BGTheBeyond.DungeonMapBossNodePatch`).
    fn effective_map_choices(&self, stored: &[crate::screen::MapChoice]) -> Vec<crate::screen::MapChoice> {
        let any_later_row = self.relic_with_map_reach(MapReach::AnyLaterRow).is_some();
        let can_jump = any_later_row || self.relic_with_map_reach(MapReach::NextRow).is_some();
        if !can_jump || !self.has_entered_current_map(stored) {
            return stored.to_vec();
        }
        let Some(map) = &self.map else {
            return stored.to_vec();
        };
        let Some(first_dest) = map.nodes.get(stored[0].node_index) else {
            return stored.to_vec();
        };
        let dst_y = first_dest.y;
        map.nodes
            .iter()
            .enumerate()
            .filter(|(idx, n)| {
                let in_reach = n.y == dst_y || (any_later_row && n.y > dst_y);
                let on_path = stored.iter().any(|c| c.node_index == *idx);
                n.kind != MapNodeKind::Unknown && (on_path || (in_reach && !n.edges.is_empty()))
            })
            .map(|(idx, n)| crate::screen::MapChoice {
                label: format!("{:?} ({},{})", n.kind, n.x, n.y),
                kind: n.kind,
                node_index: idx,
            })
            .collect()
    }

    /// True if the player owns any die-changing relic or Gambler's Brew (regardless of
    /// whether a relic has uses left this combat), matching
    /// `LockInRollButton.playerHasAnyDieChangingAbilities()`.
    fn has_any_die_changing_ability(&self) -> bool {
        self.has_relic("BGGambling Chip")
            || self.has_relic("BGTheAbacus")
            || self.has_relic("BGToolbox")
            || self.potions.iter().any(|p| p.as_ref().is_some_and(|p| p.id == "BoardGame:BGGamblersBrew"))
    }

    /// True if the player currently has any usable die modifier in combat
    /// (Gambling Chip, The Abacus, Toolbox with uses_left > 0, or Gambler's Brew potion).
    /// Matches TheDie.roll() deciding whether to auto-lock immediately.
    fn has_any_die_modifier_available(&self) -> bool {
        if self.potions.iter().any(|p| p.as_ref().is_some_and(|p| p.id == "BoardGame:BGGamblersBrew")) {
            return true;
        }
        if let Some(Screen::Combat { relic_states, .. }) = self.active_combat() {
            for (i, relic) in self.relics.iter().enumerate() {
                if matches!(relic.id.as_str(), "BGGambling Chip" | "BGTheAbacus" | "BGToolbox")
                    && relic_states.get(i).is_some_and(|s| s.uses_left > 0)
                {
                    return true;
                }
            }
        }
        false
    }

    /// CommunicationMod `relic N` index for `self.relics[relic_idx]` (counts only
    /// `ClickableRelic`s, including `DieControlledRelic`s, matching `CommandExecutor.executeRelicCommand`).
    pub fn clickable_index_of(&self, relic_idx: usize) -> u8 {
        self.relics.iter().take(relic_idx)
            .filter(|r| r.clickable || crate::relic_db::is_clickable_relic_in_mod(&r.id))
            .count() as u8
    }

    /// True if `self.relics[relic_idx]` is currently usable via `Action::UseRelic`
    /// (same gate as `available_actions()`, exported in `TokenData.relic_scalars`).
    pub fn relic_usable_now(&self, relic_idx: usize) -> bool {
        let Some(relic) = self.relics.get(relic_idx) else { return false };
        if crate::relic_db::is_out_of_combat_clickable(&relic.id) {
            return self.is_out_of_combat_clickable_usable(relic_idx, &relic.id);
        }
        let Screen::Combat {
            die_locked, die_roll, initial_die_roll, hand, player_powers, relic_states, ..
        } = self.current_screen() else {
            return false;
        };
        if crate::relic_db::is_combat_clickable(&relic.id) {
            return self.is_combat_clickable_usable(relic_idx, &relic.id);
        }
        if !*die_locked && self.has_any_die_changing_ability() && initial_die_roll.or(*die_roll).is_some() {
            if relic.id == "BGGambling Chip" && relic_states.get(relic_idx).is_some_and(|s| s.uses_left > 0) {
                return true;
            }
        }
        if let Some(spec) = crate::relic_db::lookup(&relic.id).and_then(|i| i.die_ability.as_ref()) {
            let has_any = player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower");
            let has_two = player_powers.iter().any(|p| p.id == "BGTrigger2DieAbilityPower");
            let has_charons = player_powers.iter().any(|p| p.id == "BGTriggerCharonsAshesPower");
            let eligible = (relic.id == "BGCharonsAshes" && has_charons)
                || (has_two && spec.is_nilrys_compatible())
                || (has_any && !spec.cannot_copy);
            let charons_ok = relic.id != "BGCharonsAshes" || !hand.is_empty();
            if eligible && charons_ok {
                return true;
            }
        }
        false
    }

    /// Effective numeric counter/charge for the relic at `relic_idx`, used by
    /// the neural network's `relic_scalars` feature. Combat-scoped uses override
    /// the persistent `Relic.counter` during combat without mutating `self.relics`
    /// (keeping `post_combat_key()` invariant).
    pub fn relic_effective_counter(&self, relic_idx: usize) -> f32 {
        let Some(relic) = self.relics.get(relic_idx) else { return -1.0 };
        if crate::relic_db::combat_initial_uses(&relic.id) > 0 {
            if let Some(Screen::Combat { relic_states, .. }) = self.active_combat() {
                return relic_states.get(relic_idx).map_or(0, |s| s.uses_left) as f32;
            }
        }
        relic.counter as f32
    }

    /// Infer the character from starter relics.
    fn infer_character(&self) -> Option<Character> {
        for relic in &self.relics {
            match relic.id.as_str() {
                "BoardGame:BurningBlood" => return Some(Character::Ironclad),
                "BGRing of the Snake" => return Some(Character::Silent),
                "BGCrackedCore" => return Some(Character::Defect),
                "BoardGame:BGMiracles" => return Some(Character::Watcher),
                _ => {}
            }
        }
        None
    }

    pub fn apply(&mut self, action: &Action) {
        match action {
            Action::PickNeowBlessing { drawback, reward_type, .. }
            | Action::PickEventOption { drawback, reward_type, .. } => {
                // Pop the Neow screen only for PickNeowBlessing or options carrying a Neow
                // reward_type. Bare live-translated Screen::Event options (reward_type: None)
                // keep the Event screen intact as before.
                if matches!(action, Action::PickNeowBlessing { .. }) || reward_type.is_some() {
                    self.pop_screen();
                }

                // Changes to HP, gold, the deck, relics and modal reward screens all go through
                // effects, queued here and drained at the end of this action.
                let mut effects: Vec<Effect> = Vec::new();
                let mut curse_drawback = false;
                if let Some(db) = drawback {
                    match db.as_str() {
                        "LOSE_HP" => effects.push(Effect::LoseHP(2)),
                        "LOSE_3_HP" => effects.push(Effect::LoseHP(3)),
                        "LOSE_GOLD" => effects.push(Effect::LoseGold(3)),
                        "CURSE" => curse_drawback = true,
                        "NONE" | _ => {}
                    }
                }

                let rt_str = reward_type.as_deref().unwrap_or("");
                let pauses_for_modal = matches!(
                    rt_str,
                    "REMOVE_CARD"
                        | "REMOVE_TWO"
                        | "TRANSFORM_CARD"
                        | "TRANSFORM_TWO_CARDS"
                        | "UPGRADE_CARD"
                        | "CHOOSE_A_CARD"
                        | "CHOOSE_RARE_CARD"
                        | "CHOOSE_COLORLESS_CARD"
                        | "CHOOSE_TWO_CARDS"
                        | "CHOOSE_TWO_COLORLESS_CARDS"
                        | "CARD_GOLD_COMBO"
                        | "THREE_POTIONS"
                );
                // BGNeowReward.activate() sets `this.cursed = true` and update() adds the Curse
                // on the very next frame — AFTER immediate rewards (so C% equipping BGOmamori
                // blocks the Curse) and immediately alongside modal reward screens (so C!/CW/CT
                // show the Curse right away, and curses are excluded from transformable_cards).
                if curse_drawback && pauses_for_modal {
                    effects.push(Effect::GainRandomCurse);
                }

                match rt_str {
                    "FOUR_GOLD" => effects.push(Effect::GainGold(4)),
                    "FIVE_GOLD" => effects.push(Effect::GainGold(5)),
                    "EIGHT_GOLD" => effects.push(Effect::GainGold(8)),
                    "TEN_GOLD" => effects.push(Effect::GainGold(10)),
                    "REMOVE_CARD" => effects.push(Effect::PurgeFromDeck),
                    "REMOVE_TWO" => effects.push(Effect::PurgeFromDeckCount(2)),
                    "TRANSFORM_CARD" => effects.push(Effect::TransformFromDeck),
                    "TRANSFORM_TWO_CARDS" => effects.push(Effect::TransformFromDeckCount(2)),
                    "UPGRADE_CARD" => effects.push(Effect::UpgradeFromDeck),
                    "UPGRADE_TWO_RANDOM" => effects.push(Effect::UpgradeRandomCards),
                    "CHOOSE_A_CARD" => effects.push(Effect::ChooseCardReward),
                    "CHOOSE_RARE_CARD" => effects.push(Effect::ChooseRareCardReward),
                    "CHOOSE_COLORLESS_CARD" => effects.push(Effect::ChooseColorlessCardReward),
                    "CHOOSE_TWO_CARDS" => effects.push(Effect::OpenNeowCardRewards { count: 2, colorless: false }),
                    "CHOOSE_TWO_COLORLESS_CARDS" => effects.push(Effect::OpenNeowCardRewards { count: 2, colorless: true }),
                    "CARD_GOLD_COMBO" => {
                        effects.push(Effect::GainGold(5));
                        effects.push(Effect::OpenNeowCardRewards { count: 1, colorless: false });
                    }
                    "GET_TWO_RANDOM_CARDS" => effects.push(Effect::GainRandomCards(2)),
                    "GET_TWO_RANDOM_COLORLESS_CARDS" => effects.push(Effect::GainRandomColorlessCards(2)),
                    "RANDOM_RARE_CARD" => effects.push(Effect::GainRandomRareCard),
                    "THREE_POTIONS" => effects.push(Effect::OpenThreePotionsReward),
                    "RELIC" => effects.push(Effect::GainRandomRelic),
                    _ => {}
                }

                if curse_drawback && !pauses_for_modal {
                    effects.push(Effect::GainRandomCurse);
                }

                // BGNeowEvent screen 3 -> 99: after the blessing, start the game or skip ahead
                // (`BGNeowQuickStart`). Runs that end after Act 1 have nothing to skip to.
                if matches!(action, Action::PickNeowBlessing { .. }) && self.final_act >= 2 {
                    effects.push(Effect::OfferQuickStart);
                }

                for effect in effects {
                    self.effect_queue.push_back((effect, ResolvedTarget::NoTarget));
                }
                self.drain_effect_queue();
            }
            Action::PickQuickStartOption { choice_index, .. } => self.pick_quick_start_option(*choice_index),
            Action::PickGridCard { card, choice_index } => {
                if matches!(self.current_screen(), Screen::ScrySelect { .. }) {
                    let target_orig = *choice_index;
                    let mut discarded: Option<Card> = None;
                    let mut finish_kept: Option<Vec<Card>> = None;
                    if let Screen::ScrySelect { cards, kept } = self.current_screen_mut() {
                        if let Some(pos) = cards.iter().position(|(oi, _)| *oi == target_orig) {
                            // Canonical increasing order: earlier cards are kept on top of draw pile.
                            kept.extend(cards.drain(..pos).map(|(_, c)| c));
                            discarded = Some(cards.remove(0).1);
                            if cards.is_empty() {
                                finish_kept = Some(std::mem::take(kept));
                            }
                        }
                    }
                    if let Some(kept) = finish_kept {
                        self.pop_screen();
                        self.effect_queue.push_front((Effect::ScryFinish { kept }, ResolvedTarget::NoTarget));
                    }
                    if let Some(disc) = discarded {
                        self.effect_queue.push_front((Effect::ScryDiscard(disc), ResolvedTarget::NoTarget));
                    }
                    self.drain_effect_queue();
                    return;
                }
                let mut done_picks: Option<(String, Vec<Card>)> = None;
                if let Screen::Grid { purpose, cards, remaining, picked, .. } = self.current_screen_mut() {
                    let idx = *choice_index as usize;
                    let chosen = if idx < cards.len() && &cards[idx] == card {
                        if *remaining > 1 {
                            let c = cards[idx].clone();
                            cards.drain(..=idx);
                            c
                        } else {
                            cards.remove(idx)
                        }
                    } else if let Some(pos) = cards.iter().position(|c| c == card) {
                        if *remaining > 1 {
                            let c = cards[pos].clone();
                            cards.drain(..=pos);
                            c
                        } else {
                            cards.remove(pos)
                        }
                    } else {
                        card.clone()
                    };
                    picked.push(chosen);
                    if *remaining <= 1 || cards.is_empty() {
                        let p = purpose.clone();
                        let all = std::mem::take(picked);
                        done_picks = Some((p, all));
                    } else {
                        *remaining -= 1;
                    }
                }
                if let Some((purpose, picked_cards)) = done_picks {
                    // The picks' effects run before anything already queued behind
                    // this screen (e.g. an event's second transform).
                    let mut effects: Vec<Effect> = Vec::new();
                    for c in picked_cards {
                        match purpose.as_str() {
                            "purge" => effects.push(Effect::RemoveCardFromDeck(c)),
                            "transform" => effects.push(Effect::TransformDeckCard(c)),
                            "upgrade" => effects.push(Effect::UpgradeDeckCard(c)),
                            "bonfire" => {
                                let rarity = card_db::lookup(&c.id)
                                    .map(|info| info.rarity)
                                    .unwrap_or(card_db::CardRarity::Common);
                                let reward = match rarity {
                                    card_db::CardRarity::Rare => Some(Effect::FullHeal),
                                    card_db::CardRarity::Uncommon => Some(Effect::Heal(3)),
                                    _ if card_type_of(&c) == Some(card_db::CardType::Curse) => Some(Effect::LoseHP(1)),
                                    _ => None,
                                };
                                effects.push(Effect::RemoveCardFromDeck(c));
                                if let Some(r) = reward {
                                    effects.push(r);
                                }
                            }
                            _ => {}
                        }
                    }
                    if !effects.is_empty() {
                        self.pop_screen();
                        for effect in effects.into_iter().rev() {
                            self.effect_queue.push_front((effect, ResolvedTarget::NoTarget));
                        }
                        self.drain_effect_queue();
                    }
                }
            }
            Action::TakeReward { choice_index, .. } => {
                if let Screen::CombatRewards { rewards, .. } = self.current_screen() {
                    let idx = *choice_index as usize;
                    if idx < rewards.len() {
                        let reward = rewards[idx].clone();
                        let mut taken = true;
                        match reward.reward_type.as_str() {
                            "GOLD" => {
                                let gold = reward.gold;
                                self.remove_reward(idx);
                                taken = false;
                                if let Some(g) = gold {
                                    self.effect_queue.push_front((Effect::GainGold(g), ResolvedTarget::NoTarget));
                                    self.drain_effect_queue();
                                }
                            }
                            "POTION" => {
                                if let Some(potion) = &reward.potion {
                                    // BGSozu.RewardItemPatch: claiming a potion reward with BGSozu
                                    // consumes the reward item without granting a potion.
                                    if self.has_relic("BGSozu") || self.potions.iter().any(|p| p.is_none()) {
                                        let p = potion.clone();
                                        self.remove_reward(idx);
                                        taken = false;
                                        self.effect_queue.push_front((Effect::GainPotion(p), ResolvedTarget::NoTarget));
                                        self.drain_effect_queue();
                                    } else {
                                        taken = false;
                                    }
                                }
                            }
                            "RELIC" => {
                                let relic_id = reward.relic.as_ref().map(|r| r.id.clone());
                                self.remove_reward(idx);
                                taken = false; // already removed before draining on_equip
                                if let Some(id) = relic_id {
                                    self.gain_relic(id);
                                }
                            }
                            "CARD" | "UPGRADED_CARD" | "RARE_CARD" => {
                                // Open card selection sub-screen with the cards drawn when the
                                // rewards screen was created; reward removed when a card is taken.
                                self.push_screen(Screen::CardReward { cards: reward.cards, skippable: true });
                                taken = false; // don't remove yet
                            }
                            "UPGRADE_CARD" => {
                                // TinyHouseUpgrade1Card: remove reward, then open upgrade Grid.
                                self.remove_reward(idx);
                                taken = false;
                                self.effect_queue.push_front((Effect::UpgradeFromDeck, ResolvedTarget::NoTarget));
                                self.drain_effect_queue();
                            }
                            other => {
                                if let Some(key) = Key::from_reward_type(other) {
                                    self.effect_queue.push_front((Effect::GainKey(key), ResolvedTarget::NoTarget));
                                }
                            }
                        }
                        if taken {
                            self.remove_reward(idx);
                            if !self.effect_queue.is_empty() {
                                self.drain_effect_queue();
                            }
                        }
                    }
                }
            }
            Action::TakeRewardCard { card, reward_index, .. } => {
                // Flattened card reward: take the card straight from the rewards screen.
                // Run gain_reward_card BEFORE remove_reward so CombatRewards.from_elite
                // is still on the stack during Effect::AddCardToDeck (for Egg Act 2+ Elite check).
                if let Screen::CombatRewards { rewards, .. } = self.current_screen() {
                    let idx = *reward_index as usize;
                    if idx < rewards.len() && rewards[idx].cards.contains(card) {
                        self.gain_reward_card(card);
                        self.remove_reward(idx);
                        if !self.effect_queue.is_empty() {
                            self.drain_effect_queue();
                        }
                    }
                }
            }
            Action::TakeCard { card, .. } => {
                // Run gain_reward_card BEFORE popping so any underlying CombatRewards.from_elite
                // is still visible during Effect::AddCardToDeck.
                self.gain_reward_card(card);

                match self.current_screen() {
                    Screen::BossRelic { .. } => {
                        // Clear cards from boss relic screen, check if done
                        let mut popped = false;
                        if let Screen::BossRelic { relics, cards } = self.current_screen_mut() {
                            cards.clear();
                            if relics.is_empty() {
                                self.pop_screen();
                                popped = true;
                            }
                        }
                        if popped && !self.effect_queue.is_empty() {
                            self.drain_effect_queue();
                        }
                    }
                    Screen::CardReward { .. } => {
                        self.pop_screen();
                        // Remove matching CARD reward from CombatRewards if present underneath
                        if let Screen::CombatRewards { rewards, .. } = self.current_screen() {
                            let idx = rewards.iter().position(|r| {
                                matches!(r.reward_type.as_str(), "CARD" | "UPGRADED_CARD" | "RARE_CARD")
                                    && (r.cards.is_empty() || r.cards.contains(card))
                            }).or_else(|| {
                                rewards.iter().position(|r| {
                                    matches!(r.reward_type.as_str(), "CARD" | "UPGRADED_CARD" | "RARE_CARD")
                                })
                            });
                            if let Some(idx) = idx {
                                self.remove_reward(idx);
                            }
                        }
                        self.drain_effect_queue();
                    }
                    _ => {}
                }
            }
            Action::SkipCardReward => {
                match self.current_screen() {
                    Screen::BossRelic { .. } => {
                        // Clear cards, check if done
                        let mut popped = false;
                        if let Screen::BossRelic { relics, cards } = self.current_screen_mut() {
                            cards.clear();
                            if relics.is_empty() {
                                self.pop_screen();
                                popped = true;
                            }
                        }
                        if popped && !self.effect_queue.is_empty() {
                            self.drain_effect_queue();
                        }
                    }
                    _ => {
                        self.pop_screen();
                        self.drain_effect_queue();
                    }
                }
            }
            Action::Rest { .. } => {
                if self.has_relic("BGCoffee Dripper") {
                    return;
                }
                // Board game: flat 3 HP heal at rest (+3 with BGRegal Pillow), plus optional
                // card purge if BGPeace Pipe is owned (BGPeacePipe.PeacePipeCampfirePatch).
                let mut heal: u16 = 3;
                if self.has_relic("BGRegal Pillow") {
                    heal += 3;
                }
                let peace_pipe = self.has_relic("BGPeace Pipe");
                self.pop_screen();
                self.effect_queue.push_back((Effect::Heal(heal), ResolvedTarget::NoTarget));
                if peace_pipe {
                    self.effect_queue.push_back((Effect::PurgeFromDeckOptional, ResolvedTarget::NoTarget));
                }
                self.drain_effect_queue();
            }
            Action::Smith { .. } => {
                if self.has_relic("BGFusion Hammer") || self.upgradeable_cards().is_empty() {
                    return;
                }
                // Open grid screen to upgrade a card
                let cards = self.upgradeable_cards();
                self.set_screen(Screen::Grid {
                    purpose: "upgrade".to_string(),
                    cards,
                    skippable: false,
                    remaining: 1,
                    picked: vec![],
                });
            }
            Action::Recall { .. } => {
                let offered = matches!(self.current_screen(), Screen::Rest { options } if options.iter().any(|o| o == "recall"));
                if !offered {
                    return;
                }
                self.pop_screen();
                self.effect_queue.push_back((Effect::GainKey(Key::Ruby), ResolvedTarget::NoTarget));
                self.drain_effect_queue();
            }
            Action::BuyCard { card, price, .. } => {
                if self.gold >= *price {
                    // Remove first matching card from shop
                    if let Screen::Shop { cards, .. } = self.current_screen_mut() {
                        if let Some(pos) = cards.iter().position(|c| c.card == *card) {
                            cards.remove(pos);
                        }
                    }
                    // BGShopScreen.purchaseCardPatch: a bought card leaves the decks for good.
                    if let Some(pools) = &mut self.reward_pools {
                        pools.remove_taken_card(&card.id);
                    }
                    self.effect_queue.push_back((Effect::LoseGold(*price), ResolvedTarget::NoTarget));
                    self.effect_queue.push_back((Effect::AddCardToDeck(card.clone()), ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }
            }
            Action::BuyRelic { relic, price, .. } => {
                if self.gold >= *price {
                    let relic_id = relic.clone();
                    if let Screen::Shop { relics, .. } = self.current_screen_mut() {
                        if let Some(pos) = relics.iter().position(|r| r.id == relic_id) {
                            relics.remove(pos);
                        }
                    }
                    self.effect_queue.push_back((Effect::LoseGold(*price), ResolvedTarget::NoTarget));
                    self.effect_queue.push_back((Effect::GainRelic(relic_id), ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }
            }
            Action::BuyPotion { potion, price, .. } => {
                // BGSozu.StorePotionPatch: cannot purchase potions while holding BGSozu.
                if !self.has_relic("BGSozu") && self.gold >= *price && self.potions.iter().any(|p| p.is_none()) {
                    let id = potion.clone();
                    if let Screen::Shop { potions, .. } = self.current_screen_mut() {
                        if let Some(pos) = potions.iter().position(|p| p.id == id) {
                            potions.remove(pos);
                        }
                    }
                    self.effect_queue.push_back((Effect::LoseGold(*price), ResolvedTarget::NoTarget));
                    self.effect_queue.push_back((
                        Effect::GainPotion(Potion { id: id.clone(), name: id }),
                        ResolvedTarget::NoTarget,
                    ));
                    self.drain_effect_queue();
                }
            }
            Action::Purge { price, .. } => {
                if self.gold >= *price {
                    // Mark purge as used (set cost to None so it won't be offered again)
                    if let Screen::Shop { purge_cost, .. } = self.current_screen_mut() {
                        *purge_cost = None;
                    }
                    self.effect_queue.push_back((Effect::LoseGold(*price), ResolvedTarget::NoTarget));
                    self.effect_queue.push_back((Effect::PurgeFromDeck, ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }
            }
            Action::LeaveShop => {
                self.pop_screen();
                if !self.effect_queue.is_empty() {
                    self.drain_effect_queue();
                }
            }
            Action::PickBossRelic { choice_index, .. } => {
                if let Screen::BossRelic { relics, .. } = self.current_screen() {
                    let idx = *choice_index as usize;
                    let relics = relics.clone();
                    if idx < relics.len() {
                        let chosen_id = relics[idx].id.clone();
                        // AbstractBGRelic.drawFromBossRelicDeck cycles boss relics to the back
                        // without removing them from boss_relic_deck.
                        // Clear relics from screen (and pop if done) before running
                        // on_equip effects, so screens pushed by Astrolabe/Empty Cage/etc.
                        // sit on top of the underlying Map/BossRelic screen cleanly.
                        if let Screen::BossRelic { relics, cards } = self.current_screen_mut() {
                            relics.clear();
                            if cards.is_empty() {
                                self.pop_screen();
                            }
                        }
                        self.gain_relic(chosen_id);
                    }
                }
            }
            Action::SkipBossRelic => {
                // AbstractBGRelic.drawFromBossRelicDeck already cycled offered relics to the back.
                self.pop_screen();
                if !self.effect_queue.is_empty() {
                    self.drain_effect_queue();
                }
            }
            Action::OpenChest { .. } => {
                // Draw a relic from the relic pool, pop Treasure, then run GainRelic
                let drawn = self.reward_pools.as_mut().and_then(|p| p.draw_relic());
                if let Some(id) = drawn.clone().filter(|_| self.key_is_missing(Key::Sapphire)) {
                    // AbstractChest.open offers the Sapphire Key instead of the relic, on a reward
                    // screen. Without the key that screen is skipped: the relic is simply taken.
                    let relic = Relic { id: id.clone(), name: id, counter: -1, clickable: false, pulsing: false };
                    let mut rewards = vec![crate::screen::Reward::relic(relic)];
                    self.link_sapphire_key(&mut rewards, 0);
                    self.set_screen(Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false });
                    return;
                }
                self.pop_screen();
                if let Some(id) = drawn {
                    self.gain_relic(id);
                } else if !self.effect_queue.is_empty() {
                    self.drain_effect_queue();
                }
            }
            Action::TravelTo { kind, choice_index, .. } => {
                let kind = *kind;
                let choice_idx = *choice_index as usize;

                // Look up the encounter ID, node seed, node index, and what the move costs
                // (BGWingBoots.MapRoomNodeWingedBootsUpdatePatch).
                let (encounter_id, node_seed, node_idx, relic_cost) =
                    if let Screen::Map { available_nodes, .. } = self.current_screen() {
                        let effective = self.effective_map_choices(available_nodes);
                        if choice_idx < effective.len() {
                            let ni = effective[choice_idx].node_index;
                            let is_normal_edge = !self.has_entered_current_map(available_nodes)
                                || available_nodes.iter().any(|c| c.node_index == ni);
                            let relic_cost = if let Some(r) = self.relic_with_map_reach(MapReach::AnyLaterRow) {
                                Some(Effect::LoseRelic(r.id.clone()))
                            } else if is_normal_edge {
                                None
                            } else {
                                self.relic_with_map_reach(MapReach::NextRow)
                                    .and_then(|r| crate::relic_db::lookup(&r.id))
                                    .map(|info| Effect::DecrementRelicCounter(info.id))
                            };
                            if let Some(node) = self.map.as_ref().and_then(|m| m.nodes.get(ni)) {
                                (node.encounter.clone(), node.seed, ni, relic_cost)
                            } else {
                                (None, 0, 0, relic_cost)
                            }
                        } else {
                            (None, 0, 0, None)
                        }
                    } else {
                        (None, 0, 0, None)
                    };

                self.floor += 1;

                if let Some(cost) = relic_cost {
                    self.effect_queue.push_front((cost, ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }

                // Compute next choices from the visited node's normal edges
                let next_choices: Vec<crate::screen::MapChoice> = self.map.as_ref()
                    .map(|map| {
                        map.nodes[node_idx].edges.iter().filter_map(|&edge_idx| {
                            let dest = &map.nodes[edge_idx];
                            if dest.kind == MapNodeKind::Unknown {
                                None
                            } else {
                                Some(crate::screen::MapChoice {
                                    label: format!("{:?} ({},{})", dest.kind, dest.x, dest.y),
                                    kind: dest.kind,
                                    node_index: edge_idx,
                                })
                            }
                        }).collect()
                    })
                    .unwrap_or_default();

                // Update current_node and available_nodes on the Map screen
                if let Screen::Map { current_node, available_nodes, .. } = self.current_screen_mut() {
                    *current_node = node_idx;
                    *available_nodes = next_choices;
                }

                // BGSsserpentHead.onEnterRoom: entering a `?` room (not Act 4) grants 2 Gold
                // before event gold conditions are evaluated.
                if kind == MapNodeKind::Event && self.act < 4 && self.has_relic("BGSsserpentHead") {
                    self.effect_queue.push_front((Effect::GainGold(2), ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }

                let screen = match kind {
                    MapNodeKind::Monster | MapNodeKind::Elite | MapNodeKind::Boss => {
                        let enc_id = encounter_id.as_deref().unwrap_or_else(|| {
                            panic!(
                                "No encounter assigned for {:?} node at floor {}",
                                kind, self.floor,
                            )
                        });
                        self.build_combat_screen(enc_id, node_seed)
                    }
                    MapNodeKind::Rest => {
                        let mut options = Vec::new();
                        if !self.has_relic("BGCoffee Dripper") {
                            options.push("rest".to_string());
                        }
                        if !self.has_relic("BGFusion Hammer") && !self.upgradeable_cards().is_empty() {
                            options.push("smith".to_string());
                        }
                        // CampfireUI.initializeButtons adds it last, after the relics had their
                        // say (`canUseCampfireOption`), so none of them takes it away.
                        if self.key_is_missing(Key::Ruby) {
                            options.push("recall".to_string());
                        }
                        Screen::Rest { options }
                    }
                    MapNodeKind::Shop => {
                        let (shop, discarded_old_coin) = self.generate_shop(true);
                        if discarded_old_coin {
                            self.effect_queue.push_back((
                                Effect::GainRelic("BGDiscardedOld Coin".into()),
                                ResolvedTarget::NoTarget,
                            ));
                        }
                        shop
                    }
                    MapNodeKind::Treasure => Screen::Treasure,
                    MapNodeKind::Event => {
                        let event_id = encounter_id.as_deref();
                        if let Some(info) = event_id.and_then(crate::event_db::lookup) {
                            Screen::ChoiceSelect {
                                choices: self.event_choices(info.options, node_seed),
                                target_index: None,
                            }
                        } else {
                            Screen::Complete
                        }
                    }
                    MapNodeKind::Unknown => Screen::Complete,
                };
                self.push_screen(screen);

                // Drain any room-entry effects (e.g. BGDiscardedOld Coin from ShopRoom).
                if !self.effect_queue.is_empty() {
                    self.drain_effect_queue();
                }

                // Initialize combat: shuffle deck, roll the die, draw hand, apply starting effects
                if matches!(kind, MapNodeKind::Monster | MapNodeKind::Elite | MapNodeKind::Boss) {
                    self.start_combat();
                }
            }
            Action::PlayCard { hand_index, target_index, .. } => {
                let hand_idx = *hand_index as usize;

                let target = match target_index {
                    Some(idx) => ResolvedTarget::Monster(*idx),
                    None => ResolvedTarget::NoTarget,
                };

                let about_to_use = self.about_to_use_card_effects();

                let mut energy_to_spend: u8 = 0;
                let relics_ref = &self.relics;
                if let Some(Screen::Combat {
                    hand, player_powers, monsters, ..
                }) = self.screen.last_mut()
                {
                    if hand_idx >= hand.len() {
                        return;
                    }
                    let hc = hand.remove(hand_idx);
                    let cost_override = hc.cost_override;
                    let card = hc.card;
                    let info = card_db::lookup(&card.id).unwrap_or_else(|| panic!("card not found in card_db: {}", card.id));

                    // Compute energy cost paid (deducted via Effect::SpendEnergy below).
                    // Affordability is checked separately in `combat_actions` via `can_afford`.
                    // BGConfusionPower.ConfusionUseCardPatch (line 186): checks `c.costForTurn > -1`,
                    // so Liquid Memories (`cost_override = Some(0)`) on an X-cost card under
                    // Confusion charges Confusion's cost here AND again in `BGWhirlwindAction`
                    // (energy saturates at 0).
                    let printed_cost = info.effective_cost(card.upgraded);
                    let base_cost = cost_override.unwrap_or(printed_cost);
                    let cost = power_db::get_modified_cost(base_cost, info.card_type, player_powers);
                    if base_cost > -1 && cost >= 0 {
                        energy_to_spend = cost as u8;
                    }

                    // BGWristBlade.atDamageModify checks `c.costForTurn == 0`, which Confusion
                    // does not modify; pass `base_cost` (which already includes `cost_override`).
                    // It also counts `freeToPlayOnce`, which GameActionManager.getNextAction sets
                    // when the card is free to play (Madness).
                    let free = power_db::is_free_to_play(info.card_type, player_powers);
                    let attack_bonus = attack_relic_bonus(relics_ref, &card, base_cost, free);
                    let modified_effects = modified_card_effects(info, &card, attack_bonus, player_powers);

                    let ctx = CardPlayContext {
                        card: &card,
                        card_type: info.card_type,
                        cost_for_turn: base_cost,
                        cost_override,
                        base_exhaust: info.does_exhaust(card.upgraded),
                        rebound: info.rebound,
                        relics: relics_ref,
                        other_hand_empty: hand.is_empty(),
                    };
                    play_card_effects(
                        &modified_effects,
                        target,
                        player_powers,
                        monsters,
                        &mut self.effect_queue,
                        CardPlayMode::FromHand(ctx),
                    );
                }

                // Push front-of-card effects in reverse execution order:
                // 1. pending_force_lock / had_trigger_any (CardQueueItem constructor)
                // 2. SpendEnergy (AbstractPlayer.useCard)
                // 3. BGBirdFacedUrn addToTop & card.use() effects (already in queue from play_card_effects)
                if energy_to_spend > 0 {
                    self.effect_queue.push_front((Effect::SpendEnergy(energy_to_spend), ResolvedTarget::NoTarget));
                }

                // The force-lock runs at the front of the queue after play_card_effects already
                // checked RepeatAttack, matching BGNecronomicon's delayed DoubleAttack when
                // played before lock-in.
                for effect in about_to_use.into_iter().rev() {
                    self.effect_queue.push_front((effect, ResolvedTarget::NoTarget));
                }

                // Drain the effect queue
                self.drain_effect_queue();
            }
            Action::EndTurn => {
                // EndTurnButton.disable queues a null card, which makes GameActionManager run
                // callEndOfTurnActions (EndPlayerTurn). AbstractPlayer.updateInput goes on only
                // once no action or card is left: AbstractBGPower.EndTurnPatch uses powers such
                // as Combust and Mayhem, and when those are done too, AbstractRoom.endTurn
                // triggers the powers' atEndOfTurn and discards the hand.
                self.effect_queue.push_back((Effect::EndPlayerTurn, ResolvedTarget::NoTarget));
                self.effect_queue.push_back((Effect::AutoActivatePowers, ResolvedTarget::NoTarget));
                self.effect_queue.push_back((Effect::TriggerEndOfTurnPowers, ResolvedTarget::NoTarget));
                self.effect_queue.push_back((Effect::DiscardHandAtEndOfTurn, ResolvedTarget::NoTarget));
                self.effect_queue.push_back((Effect::RunMonsterTurns, ResolvedTarget::NoTarget));
                self.effect_queue.push_back((Effect::StartPlayerTurn, ResolvedTarget::NoTarget));
                self.drain_effect_queue();
            }
            Action::PickHandCard { choice_index, .. } => {
                let idx = *choice_index as usize;
                let done = if let Screen::HandSelect {
                    cards, max_cards, picked_indices, ..
                } = self.current_screen_mut()
                {
                    if idx < cards.len() {
                        // Canonical increasing-index order: pick order cannot affect any
                        // HandSelectAction (resolve_hand_select sorts picked_indices).
                        let hand_idx = cards[idx].0;
                        cards.drain(..=idx);
                        picked_indices.push(hand_idx);
                    }
                    picked_indices.len() >= *max_cards as usize || cards.is_empty()
                } else {
                    false
                };

                if done {
                    self.resolve_hand_select();
                    self.drain_effect_queue();
                }
            }
            Action::PickChoice { choice_index, .. } => {
                let idx = *choice_index as usize;
                if let Screen::ChoiceSelect { choices, target_index } = self.current_screen() {
                    if idx < choices.len() {
                        let effects = choices[idx].1.clone();
                        let target = match target_index {
                            Some(idx) => ResolvedTarget::Monster(*idx),
                            None => ResolvedTarget::NoTarget,
                        };
                        self.pop_screen();
                        // Push chosen effects to the front of the queue. The queue
                        // lives on GameState, so this works outside combat too
                        // (event options are ChoiceSelects).
                        for effect in effects.into_iter().rev() {
                            self.effect_queue.push_front((effect, target));
                        }
                        self.drain_effect_queue();
                    }
                } else if let Screen::XCostSelect { per_energy, bonus, card_type, target, max_energy, damage_bonus } = self.current_screen() {
                    let spend = idx as u8;
                    if spend <= *max_energy {
                        let resolved_effects =
                            resolve_xcost_effects(per_energy, spend as i16 + bonus, *damage_bonus);
                        let card_type = *card_type;
                        let target = match target {
                            Some(idx) => ResolvedTarget::Monster(*idx),
                            None => ResolvedTarget::NoTarget,
                        };
                        self.pop_screen();
                        // If a repeated X-cost follow-up copy is waiting in the queue,
                        // record copy 1's chosen X value so copy 2 replays with it for free
                        // (`BGXCostCardAction` lines 97-102).
                        if let Some((
                            Effect::ScheduleFollowUp {
                                mode: crate::effects::QueuedCardMode::FollowUp { xcost_energy, .. },
                                ..
                            },
                            _,
                        )) = self.effect_queue.iter_mut().find(|(e, _)| {
                            matches!(
                                e,
                                Effect::ScheduleFollowUp {
                                    mode: crate::effects::QueuedCardMode::FollowUp { xcost_energy: None, .. },
                                    ..
                                }
                            )
                        }) {
                            *xcost_energy = Some(spend);
                        }
                        let mut sub_queue = std::collections::VecDeque::new();
                        if let Some(Screen::Combat { player_powers, monsters, .. }) = find_combat_in(&mut self.screen) {
                            play_card_effects(
                                &resolved_effects,
                                target,
                                player_powers,
                                monsters,
                                &mut sub_queue,
                                CardPlayMode::XCostResolution { card_type },
                            );
                        }
                        for item in sub_queue.into_iter().rev() {
                            self.effect_queue.push_front(item);
                        }
                        if spend > 0 {
                            self.effect_queue.push_front((Effect::SpendEnergy(spend), ResolvedTarget::NoTarget));
                        }
                        self.drain_effect_queue();
                    }
                }
            }
            Action::PickAutoPlay { choice_index, .. } => {
                let idx = *choice_index as usize;
                if let Screen::AutoPlaySelect { cards, order } = self.current_screen_mut() {
                    if idx < cards.len() {
                        order.push(cards.remove(idx));
                        if cards.len() == 1 {
                            order.append(cards);
                        }
                        if cards.is_empty() {
                            let mut then = std::mem::take(order);
                            let card = then.remove(0);
                            self.pop_screen();
                            // BGDistilledChaosChoice.onChoseThisOption: the first card is queued
                            // at once (addToTop), but asking for its target waits for the
                            // actions already there (addToBot). Each card queues the next one.
                            let has_target = card_db::lookup(&card.id).is_some_and(|i| i.target.has_target());
                            let mode = crate::effects::QueuedCardMode::AutoPlay { exhaust: false, in_hand: true, then };
                            let schedule = (Effect::ScheduleFollowUp { card, mode }, ResolvedTarget::NoTarget);
                            if has_target {
                                push_before_turn_barrier(&mut self.effect_queue, schedule);
                            } else {
                                self.effect_queue.push_front(schedule);
                            }
                            self.drain_effect_queue();
                        }
                    }
                }
            }
            Action::PickDiscard { choice_index, .. } => {
                let idx = *choice_index as usize;
                if let Screen::DiscardSelect { cards, destination } = self.current_screen() {
                    if idx < cards.len() {
                        let (discard_idx, _) = cards[idx];
                        let destination = *destination;
                        self.pop_screen();
                        if let Some(Screen::Combat { discard_pile, draw_pile, hand, .. }) = find_combat_in(&mut self.screen) {
                            let discard_idx = discard_idx as usize;
                            if discard_idx < discard_pile.len() {
                                let card = discard_pile.remove(discard_idx);
                                match destination {
                                    crate::screen::DiscardSelectDestination::DrawPile => {
                                        draw_pile.push(card);
                                    }
                                    crate::screen::DiscardSelectDestination::Hand { cost_override } => {
                                        let effective_override = apply_cost_override(&card, cost_override);
                                        hand.push(HandCard { card, cost_override: effective_override });
                                    }
                                }
                            }
                        }
                        self.drain_effect_queue();
                    }
                }
            }
            Action::PickExhaust { choice_index, .. } => {
                let idx = *choice_index as usize;
                if let Screen::ExhaustSelect { cards } = self.current_screen() {
                    if idx < cards.len() {
                        let (exhaust_idx, _) = cards[idx];
                        self.pop_screen();
                        if let Some(Screen::Combat { exhaust_pile, hand, .. }) = find_combat_in(&mut self.screen) {
                            let exhaust_idx = exhaust_idx as usize;
                            if exhaust_idx < exhaust_pile.len() {
                                let card = exhaust_pile.remove(exhaust_idx);
                                hand.push(HandCard { card, cost_override: None });
                            }
                        }
                        self.drain_effect_queue();
                    }
                }
            }
            Action::PickTarget { target_index, .. } => {
                let target = ResolvedTarget::Monster(*target_index);
                if let Screen::TargetSelect { effects, .. } = self.current_screen() {
                    let effects = effects.clone();
                    self.pop_screen();
                    if let Some(Screen::Combat { .. }) = find_combat_in(&mut self.screen) {
                        for effect in effects.into_iter().rev() {
                            self.effect_queue.push_front((effect, target));
                        }
                    }
                    self.drain_effect_queue();
                }
            }
            Action::Skip => {
                if matches!(self.current_screen(), Screen::Combat { .. }) {
                    self.finish_combat();
                    if !self.effect_queue.is_empty() {
                        self.drain_effect_queue();
                    }
                } else if matches!(self.current_screen(), Screen::HandSelect { .. }) {
                    self.resolve_hand_select();
                    self.drain_effect_queue();
                } else if matches!(self.current_screen(), Screen::Grid { skippable: true, .. }) {
                    self.pop_screen();
                    self.drain_effect_queue();
                }
            }
            Action::UsePotion { slot, .. } => {
                let idx = *slot as usize;
                if idx < self.potions.len() {
                    let info = self.potions[idx].as_ref()
                        .and_then(|p| crate::potion_db::lookup(&p.id));
                    if let Some(info) = info {
                        let effects: Vec<_> = info.effects.to_vec();
                        let pending_force_lock = if let Some(Screen::Combat { die_locked, die_roll, .. }) = self.active_combat() {
                            if !*die_locked { *die_roll } else { None }
                        } else {
                            None
                        };
                        if let Some(Screen::Combat { .. }) = find_combat_in(&mut self.screen) {
                            self.effect_queue.push_back((Effect::ConsumePotionSlot(*slot), ResolvedTarget::NoTarget));
                            // Vanilla PotionPopUp: AbstractPotion.use() queues potion effects FIRST,
                            // then AbstractRelic.onUsePotion (BGTheDieRelic.onUsePotion) force-locks
                            // the die and queues die relic effects AFTER.
                            for effect in effects {
                                self.effect_queue.push_back((effect, ResolvedTarget::NoTarget));
                            }
                            if let Some(roll) = pending_force_lock {
                                self.effect_queue.push_back((
                                    Effect::LockInDieRoll { roll, forced: true },
                                    ResolvedTarget::NoTarget,
                                ));
                            }
                            self.drain_effect_queue();
                        }
                    }
                }
            }
            Action::DiscardPotion { slot } => {
                self.effect_queue.push_front((Effect::ConsumePotionSlot(*slot), ResolvedTarget::NoTarget));
                self.drain_effect_queue();
            }
            Action::UseRelic { relic_index, relic_id, .. } => {
                let idx = *relic_index as usize;
                if self.relics.get(idx).is_some_and(|r| r.id == *relic_id) {
                    if crate::relic_db::is_out_of_combat_clickable(relic_id) {
                        if self.is_out_of_combat_clickable_usable(idx, relic_id) {
                            self.effect_queue.push_front((
                                Effect::ActivateOutOfCombatRelic { relic_index: *relic_index },
                                ResolvedTarget::NoTarget,
                            ));
                            self.drain_effect_queue();
                        }
                    } else if crate::relic_db::is_combat_clickable(relic_id) {
                        if self.is_combat_clickable_usable(idx, relic_id) {
                            self.effect_queue.push_front((
                                Effect::ActivateCombatRelic { relic_index: *relic_index },
                                ResolvedTarget::NoTarget,
                            ));
                            self.drain_effect_queue();
                        }
                    } else if let Some(Screen::Combat { die_locked, hand, player_powers, relic_states, .. }) = self.active_combat() {
                        if !*die_locked && relic_id == "BGGambling Chip"
                            && relic_states.get(idx).is_some_and(|s| s.uses_left > 0)
                        {
                            self.effect_queue.push_front((Effect::RerollDie, ResolvedTarget::NoTarget));
                            self.drain_effect_queue();
                        } else if let Some(spec) = crate::relic_db::lookup(relic_id).and_then(|i| i.die_ability.as_ref()) {
                            let has_charons = relic_id == "BGCharonsAshes"
                                && player_powers.iter().any(|p| p.id == "BGTriggerCharonsAshesPower");
                            let has_two = spec.is_nilrys_compatible()
                                && player_powers.iter().any(|p| p.id == "BGTrigger2DieAbilityPower");
                            let has_any = !spec.cannot_copy
                                && player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower");
                            let charons_ok = relic_id != "BGCharonsAshes" || !hand.is_empty();
                            if (has_charons || has_two || has_any) && charons_ok {
                                self.effect_queue.push_front((
                                    Effect::ActivateDieRelic { relic_index: *relic_index },
                                    ResolvedTarget::NoTarget,
                                ));
                                self.drain_effect_queue();
                            }
                        }
                    }
                }
            }
            Action::UsePower { power_id, .. } => {
                if let Some(Screen::Combat { player_powers, used_powers, die_locked, die_roll, .. }) = self.active_combat() {
                    if unused_clickable_powers(player_powers, used_powers).iter().any(|p| p.id == *power_id) {
                        // AbstractBGPower.update: force-lock the die, then onRightClick.
                        let lock = if *die_locked { None } else { *die_roll };
                        self.effect_queue.push_front((
                            Effect::ActivatePower(power_id.clone()),
                            ResolvedTarget::NoTarget,
                        ));
                        if let Some(roll) = lock {
                            self.effect_queue.push_front((
                                Effect::LockInDieRoll { roll, forced: true },
                                ResolvedTarget::NoTarget,
                            ));
                        }
                        self.drain_effect_queue();
                    }
                }
            }
            Action::LockInDie { roll } => {
                if self.has_any_die_changing_ability() {
                    if let Some(Screen::Combat { die_locked, .. }) = self.active_combat() {
                        if !*die_locked && (1..=6).contains(roll) {
                            self.effect_queue.push_front((
                                Effect::LockInDieRoll { roll: *roll, forced: false },
                                ResolvedTarget::NoTarget,
                            ));
                            self.drain_effect_queue();
                        }
                    }
                }
            }
            Action::Proceed => {
                match self.current_screen() {
                    Screen::GameOver { .. } => {
                        // Stay on game over
                    }
                    Screen::CombatRewards { curse_on_close: true, .. } => {
                        // Queue GainRandomCurse before pop_screen so it resolves before any AdvanceAct.
                        self.effect_queue.push_back((Effect::GainRandomCurse, ResolvedTarget::NoTarget));
                        self.pop_screen();
                        self.drain_effect_queue();
                    }
                    Screen::ScrySelect { .. } => {
                        let kept = if let Screen::ScrySelect { cards, kept } = self.current_screen_mut() {
                            kept.extend(cards.drain(..).map(|(_, c)| c));
                            std::mem::take(kept)
                        } else {
                            vec![]
                        };
                        self.pop_screen();
                        self.effect_queue.push_front((Effect::ScryFinish { kept }, ResolvedTarget::NoTarget));
                        self.drain_effect_queue();
                    }
                    _ => {
                        self.pop_screen();
                        if !self.effect_queue.is_empty() {
                            self.drain_effect_queue();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Add a card chosen from a reward to the deck and remove it from the
    /// reward pools (taken cards are permanently gone from the pools).
    fn gain_reward_card(&mut self, card: &Card) {
        if let Some(pools) = &mut self.reward_pools {
            pools.remove_taken_card(&card.id);
        }
        self.add_card_to_deck(card.clone());
    }

    /// Add `card` to the deck through `Effect::AddCardToDeck`, from an action handler.
    fn add_card_to_deck(&mut self, card: Card) {
        self.effect_queue.push_front((Effect::AddCardToDeck(card), ResolvedTarget::NoTarget));
        self.drain_effect_queue();
    }

    /// Gain a relic by ID through `Effect::GainRelic`, from an action handler.
    fn gain_relic(&mut self, relic_id: String) {
        self.effect_queue.push_front((Effect::GainRelic(relic_id), ResolvedTarget::NoTarget));
        self.drain_effect_queue();
    }

    /// Offer the Sapphire Key as the alternative to the relic at `relic_index`, right after it.
    fn link_sapphire_key(&self, rewards: &mut Vec<crate::screen::Reward>, relic_index: usize) {
        use crate::screen::Reward;
        let group = rewards.iter().filter_map(|r| r.link_group).max().map_or(0, |g| g + 1);
        rewards[relic_index].link_group = Some(group);
        rewards.insert(relic_index + 1, Reward::key(Key::Sapphire).linked(group));
    }

    /// Remove a reward by index from the current CombatRewards screen, with its linked
    /// alternatives (`RewardItem.relicLink`).
    /// If the screen had `curse_on_close` (BGCalling Bell) and becomes empty, queues
    /// `Effect::GainRandomCurse` at the back of `effect_queue` so any relic currently
    /// being claimed (e.g. BGOmamori pushed to front) resolves first.
    fn remove_reward(&mut self, idx: usize) {
        if let Screen::CombatRewards { rewards, from_elite, curse_on_close } = self.current_screen() {
            let mut new_rewards = rewards.clone();
            let from_elite = *from_elite;
            let curse_on_close = *curse_on_close;
            let link_group = new_rewards.remove(idx).link_group;
            new_rewards.retain(|r| link_group.is_none() || r.link_group != link_group);
            if new_rewards.is_empty() {
                // Queue curse_on_close BEFORE pop_screen so GainRandomCurse resolves before
                // any AdvanceAct queued by pop_screen (and still after any GainRelic pushed
                // to front by TakeReward, so BGOmamori blocks it).
                if curse_on_close {
                    self.effect_queue.push_back((Effect::GainRandomCurse, ResolvedTarget::NoTarget));
                }
                self.pop_screen();
            } else {
                self.set_screen(Screen::CombatRewards { rewards: new_rewards, from_elite, curse_on_close });
            }
        }
    }

    /// What happens when a card is about to be used (`BGAboutToUseCard.Patch2`, run by the
    /// CardQueueItem constructor, so before `card.use()`): an unlocked die is force-locked
    /// (`BGTheDieRelic.onAboutToUseCard`), then the trigger-die powers are removed, leaving
    /// their fallback Block / Draw in place before the card executes.
    fn about_to_use_card_effects(&self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(Screen::Combat { die_locked, die_roll, player_powers, .. }) =
            self.screen.iter().rev().find(|s| matches!(s, Screen::Combat { .. }))
        {
            if let (false, Some(roll)) = (*die_locked, *die_roll) {
                effects.push(Effect::LockInDieRoll { roll, forced: true });
            }
            for (power_id, activate_fallback) in [
                ("BGTriggerAnyDieAbilityPower", true),
                ("BGTrigger2DieAbilityPower", true),
                ("BGTriggerCharonsAshesPower", false),
            ] {
                if player_powers.iter().any(|p| p.id == power_id) {
                    effects.push(Effect::RemoveTriggerDiePower { power_id, activate_fallback });
                }
            }
        }
        effects
    }

    /// Step 1 of queueing an auto-played or follow-up card (`TargetSelectScreenAction` ->
    /// `NewQueueCardAction`): chooses target if needed (pausing on `TargetSelect` when 2+
    /// monsters are alive), then pushes `Effect::EnqueueQueuedCard` to the front of the queue.
    /// Returns `true` if paused on `TargetSelect`.
    fn schedule_queued_card(&mut self, card: Card, mode: crate::effects::QueuedCardMode) -> bool {
        let info = card_db::lookup(&card.id);
        let has_target = info.map(|i| i.target.has_target()).unwrap_or(false);
        let enqueue = Effect::EnqueueQueuedCard { card: card.clone(), mode };

        if has_target {
            let has_live_monster = match find_combat_in(&mut self.screen) {
                Some(Screen::Combat { monsters, .. }) => {
                    monsters.iter().any(|m| m.state == MonsterState::Alive)
                }
                _ => false,
            };
            if has_live_monster {
                self.push_target_select_or_resolve(TargetReason::Card(card), vec![enqueue])
            } else {
                // TargetSelectScreen.update() invokes action.execute(null) when 0 monsters
                // are targetable; enqueue with NoTarget so PlayQueuedCard sees `canUse == false`
                // and still disposes of the card without effects or triggers.
                self.effect_queue.push_front((enqueue, ResolvedTarget::NoTarget));
                false
            }
        } else {
            self.effect_queue.push_front((enqueue, ResolvedTarget::NoTarget));
            false
        }
    }

    /// Base damage of an attack whose damage depends on the state (0 outside combat).
    fn damage_source_amount(&self, source: DamageSource) -> i16 {
        let Some(Screen::Combat { player_block, exhaust_pile, hand, player_powers, turn, .. }) =
            self.screen.iter().rev().find(|s| matches!(s, Screen::Combat { .. }))
        else {
            return 0;
        };
        match source {
            DamageSource::ExhaustPileSize => exhaust_pile.len() as i16,
            DamageSource::CurrentBlock => *player_block as i16,
            DamageSource::StrikesInHand { base, per_strike } => {
                let count = hand.iter()
                    .filter(|hc| hc.card.id.contains("Strike"))
                    .count() as i16;
                base + per_strike * count
            }
            DamageSource::StrengthMultiplier { base, multiplier } => {
                let str_amount = player_powers.iter()
                    .find(|p| p.id == "Strength")
                    .map(|p| p.amount as i16)
                    .unwrap_or(0);
                base + multiplier * str_amount
            }
            DamageSource::HandSize { bonus } => hand.len() as i16 + bonus,
            DamageSource::FirstTurn { base, bonus } => base + if *turn == 1 { bonus } else { 0 },
            DamageSource::MinGold { base, bonus, min_gold } => {
                base + if self.gold >= min_gold { bonus } else { 0 }
            }
        }
    }

    /// Resolve `DamageBasedOn` / `DamageBasedOnWithBonus` against a single monster target.
    fn execute_damage_based_on(&mut self, source: DamageSource, bonus: i16, target: ResolvedTarget) {
        if let ResolvedTarget::Monster(idx) = target {
            let idx = idx as usize;
            let mut result = DamageResult::no_op();
            let base_amount = self.damage_source_amount(source) + bonus;
            if let Some(Screen::Combat { monsters, player_powers, .. }) = find_combat_in(&mut self.screen) {
                if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                    let dmg = calculate_damage(base_amount, player_powers, &monsters[idx].powers);
                    result = apply_damage_to_monster(&mut monsters[idx], dmg);
                }
            }
            self.handle_monster_damage(idx as u8, &result, DamageKind::Attack);
        }
    }

    /// Resolve `ForEachInHand` / `ForEachInHandWithBonus`.
    fn execute_for_each_in_hand(
        &mut self,
        filter: HandFilter,
        per_card: &'static [Effect],
        exhaust_matched: bool,
        bonus: i16,
        target: ResolvedTarget,
    ) {
        if let Some(Screen::Combat { hand, .. }) = find_combat_in(&mut self.screen) {
            let matches_filter = |card: &Card| {
                let card_type = card_db::lookup(&card.id)
                    .map(|i| i.card_type)
                    .unwrap_or(card_db::CardType::Skill);
                match filter {
                    HandFilter::AllCards => true,
                    HandFilter::Attacks => card_type == card_db::CardType::Attack,
                    HandFilter::NonAttacks => card_type != card_db::CardType::Attack,
                }
            };

            let mut exhausted = Vec::new();
            let count = if exhaust_matched {
                let (matched, kept) = hand.drain(..).partition::<Vec<_>, _>(|hc| matches_filter(&hc.card));
                *hand = kept;
                exhausted = matched;
                exhausted.len()
            } else {
                hand.iter().filter(|hc| matches_filter(&hc.card)).count()
            };

            let total_effects = count * per_card.len();
            for i in (0..total_effects).rev() {
                let effect_idx = i % per_card.len();
                let mapped = apply_attack_relic_bonus(&per_card[effect_idx], bonus);
                self.effect_queue.push_front((mapped, target));
            }
            // BGFiendFireAction and BlockPerNonAttackAction add the exhausts to the top last,
            // so every card is exhausted before the first hit or Block.
            for hc in exhausted {
                self.effect_queue.push_front((Effect::ExhaustCard { card: hc.card }, ResolvedTarget::NoTarget));
            }
        }
    }

    /// Damage to the player that ignores Strength/Weak/Vulnerable (thorns):
    /// reduces block first, then BGIntangible cap, then HP. No-op outside combat.
    fn apply_fixed_damage_to_player(&mut self, dmg: u16) {
        if let Some(Screen::Combat { player_block, player_powers, took_damage_this_turn, relic_states, .. }) = find_combat_in(&mut self.screen) {
            if dmg <= *player_block {
                *player_block -= dmg;
            } else {
                let mut remaining = dmg - *player_block;
                *player_block = 0;
                if let Some(intangible) = player_powers.iter_mut().find(|p| p.id == "BGIntangible") {
                    if remaining > intangible.amount.max(0) as u16 {
                        remaining = intangible.amount.max(0) as u16;
                    }
                    intangible.amount -= remaining as i32;
                }
                let before = self.hp;
                self.hp = self.hp.saturating_sub(remaining);
                if self.hp < before {
                    *took_damage_this_turn = true;
                    for rs in relic_states.iter_mut() {
                        rs.lost_hp_seen = true;
                    }
                }
            }
        }
    }

    /// Hold back the queued effects until the top screen closes (`pop_screen`).
    fn wait_for_top_screen(&mut self) {
        if !self.effect_queue.is_empty() {
            self.waiting_effects.push(WaitingEffects {
                screen_height: self.screen.len(),
                effects: std::mem::take(&mut self.effect_queue),
            });
        }
    }

    /// Put the effects waiting for the top screen back in the queue, behind any already there.
    fn resume_effects_waiting_for_top_screen(&mut self) {
        while let Some(waiting) = self.waiting_effects.pop_if(|w| w.screen_height >= self.screen.len()) {
            self.effect_queue.extend(waiting.effects);
        }
    }

    /// Drop every effect, queued or waiting for a screen.
    fn clear_effects(&mut self) {
        self.effect_queue.clear();
        self.waiting_effects.clear();
    }

    /// Drain the effect queue.
    /// Executes effects until the queue is empty or one needs a sub-decision, which leaves
    /// the rest waiting for the decision's screen to close.
    fn drain_effect_queue(&mut self) {
        loop {
            let Some((effect, target)) = self.effect_queue.pop_front() else { break };

            match self.execute_effect(&effect, target) {
                EffectResult::Continue => {}
                EffectResult::Paused => {
                    self.wait_for_top_screen();
                    return;
                }
                EffectResult::CombatOver => break,
            }
        }

        // Finalize: execute_effect already handles BGFairyPotion revives inline
        // without clearing the queue, so hp == 0 here means true defeat.
        if self.hp == 0 {
            self.clear_effects();
            self.death_fight_progress = self.fight_progress();
            self.death_progress_floor = Some(crate::mcts_adapter::progress_floor(self));
            self.set_screen(Screen::GameOver { victory: false });
        }
    }

    /// Execute a single effect. Returns whether to continue draining,
    /// pause for a sub-decision, or stop because combat ended.
    fn execute_effect(&mut self, effect: &Effect, target: ResolvedTarget) -> EffectResult {
        match effect {
            Effect::DamageToPlayer { base, monster_index } => {
                let idx = *monster_index as usize;
                let mut dealt_unblocked: u16 = 0;
                if let Some(Screen::Combat { monsters, player_powers, player_block, took_damage_this_turn, relic_states, .. }) = find_combat_in(&mut self.screen) {
                    if idx < monsters.len() {
                        let dmg = calculate_damage(*base, &monsters[idx].powers, player_powers);
                        if dmg <= *player_block {
                            *player_block -= dmg;
                        } else {
                            let mut remaining = dmg - *player_block;
                            *player_block = 0;
                            // BGIntangible caps unblocked damage to its amount,
                            // then decrements. Stays at 0 to block further hits this turn.
                            if let Some(intangible) = player_powers.iter_mut().find(|p| p.id == "BGIntangible") {
                                if remaining > intangible.amount.max(0) as u16 {
                                    remaining = intangible.amount.max(0) as u16;
                                }
                                intangible.amount -= remaining as i32;
                            }
                            dealt_unblocked = remaining;
                            let before = self.hp;
                            self.hp = self.hp.saturating_sub(remaining);
                            if self.hp < before {
                                *took_damage_this_turn = true;
                                for rs in relic_states.iter_mut() {
                                    rs.lost_hp_seen = true;
                                }
                            }
                        }
                    }
                }
                // BGPainfulStabsPower.onInflictDamage: unblocked, non-thorns damage > 0.
                if dealt_unblocked > 0 {
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() {
                            let triggered = power_db::collect_triggered_effects_with_value(
                                power_db::Trigger::MonsterDealtDamage,
                                &monsters[idx].powers,
                                ResolvedTarget::Monster(*monster_index),
                                dealt_unblocked as i32,
                            );
                            queue_triggered(&mut self.effect_queue, triggered);
                        }
                    }
                }
            }
            Effect::Damage(amount) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    let mut result = DamageResult::no_op();
                    if let Some(Screen::Combat { monsters, player_powers, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                            let dmg = calculate_damage(*amount, player_powers, &monsters[idx].powers);
                            result = apply_damage_to_monster(&mut monsters[idx], dmg);
                        }
                    }
                    self.handle_monster_damage(idx as u8, &result, DamageKind::Attack);
                }
            }
            Effect::DamageFixed(amount) => {
                match target {
                    ResolvedTarget::Monster(idx) => {
                        let idx = idx as usize;
                        let mut result = DamageResult::no_op();
                        if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                            if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                                result = apply_damage_to_monster(&mut monsters[idx], *amount as u16);
                            }
                        }
                        self.handle_monster_damage(idx as u8, &result, DamageKind::NonAttack);
                    }
                    ResolvedTarget::Player | ResolvedTarget::NoTarget => {
                        self.apply_fixed_damage_to_player(*amount as u16);
                    }
                }
            }
            Effect::ThornsToPlayer(amount) => {
                self.apply_fixed_damage_to_player(*amount as u16);
            }
            Effect::DamageAll(_) | Effect::ZeroHitAttackAll => {
                let (amount, kind) = match effect {
                    Effect::DamageAll(amount) => (*amount, DamageKind::Attack),
                    _ => (0, DamageKind::ZeroHits),
                };
                let order = match find_combat_in(&mut self.screen) {
                    Some(Screen::Combat { monsters, turn_order, .. }) => {
                        crate::screen::monster_turn_order(monsters, turn_order)
                    }
                    _ => Vec::new(),
                };
                for i in order {
                    let mut result = DamageResult::no_op();
                    if let Some(Screen::Combat { monsters, player_powers, .. }) = find_combat_in(&mut self.screen) {
                        if i < monsters.len() && monsters[i].state == MonsterState::Alive {
                            let dmg = calculate_damage(amount, player_powers, &monsters[i].powers);
                            result = apply_damage_to_monster(&mut monsters[i], dmg);
                        }
                    }
                    self.handle_monster_damage(i as u8, &result, kind);
                }
            }
            Effect::DamageBasedOn(source) => {
                self.execute_damage_based_on(*source, 0, target);
            }
            Effect::DamageBasedOnWithBonus { source, bonus } => {
                self.execute_damage_based_on(*source, *bonus, target);
            }
            Effect::DamageAllBasedOn { source, bonus } => {
                let amount = self.damage_source_amount(*source) + bonus;
                self.effect_queue.push_front((Effect::DamageAll(amount), target));
            }
            Effect::StrengthIfTargetDead(amount) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, player_powers, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() {
                            let m = &monsters[idx];
                            // BGFeedAction: Dead always counts; HalfDead or 0-HP StillUp
                            // counts iff the monster's LethalResponse declares counts_as_kill
                            // (true for Darkling, Awakened One, Champ, Time Eater; false for Slime Boss).
                            let counts_as_kill = match m.state {
                                MonsterState::Dead => true,
                                MonsterState::HalfDead => monster_db::lookup(&m.id)
                                    .and_then(|info| info.lethal_response)
                                    .is_some_and(|r| r.counts_as_kill),
                                MonsterState::Alive => m.hp == 0
                                    && monster_db::lookup(&m.id)
                                        .and_then(|info| info.lethal_response)
                                        .is_some_and(|r| r.counts_as_kill),
                            };
                            if counts_as_kill {
                                apply_power(player_powers, "Strength", *amount as i32);
                            }
                        }
                    }
                }
            }
            Effect::Block(amount) => {
                if let Some(Screen::Combat { player_block, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    let before = *player_block;
                    *player_block = (*player_block + *amount as u16).min(MAX_BLOCK);
                    let gained = *player_block - before;
                    if gained > 0 {
                        let triggered = power_db::collect_triggered_effects(
                            power_db::Trigger::OnGainBlock,
                            player_powers,
                            ResolvedTarget::Player,
                        );
                        queue_triggered(&mut self.effect_queue, triggered);
                    }
                }
            }
            Effect::LoseBlock(amount) => {
                if let Some(Screen::Combat { player_block, .. }) = find_combat_in(&mut self.screen) {
                    *player_block = player_block.saturating_sub(*amount);
                }
            }
            Effect::MonsterBlock(amount) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        // GainBlockAction works on a half-dead monster too.
                        if idx < monsters.len() && monsters[idx].state != MonsterState::Dead {
                            monsters[idx].block = monsters[idx].block.saturating_add(*amount as u16);
                        }
                    }
                }
            }
            Effect::MonsterBlockById { monster_id, amount } => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let order = crate::screen::monster_turn_order(monsters, turn_order);
                    if let Some(i) = order
                        .into_iter()
                        .find(|&i| monsters[i].state == MonsterState::Alive && monsters[i].id == *monster_id)
                    {
                        monsters[i].block = monsters[i].block.saturating_add(*amount);
                    }
                }
            }
            Effect::MonsterBlockAll(amount) => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    for i in crate::screen::monster_turn_order(monsters, turn_order) {
                        if monsters[i].state == MonsterState::Alive {
                            monsters[i].block = monsters[i].block.saturating_add(*amount);
                        }
                    }
                }
            }
            Effect::DoubleBlock => {
                if let Some(Screen::Combat { player_block, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    let before = *player_block;
                    *player_block = (*player_block * 2).min(MAX_BLOCK);
                    let gained = *player_block - before;
                    if gained > 0 {
                        let triggered = power_db::collect_triggered_effects(
                            power_db::Trigger::OnGainBlock,
                            player_powers,
                            ResolvedTarget::Player,
                        );
                        queue_triggered(&mut self.effect_queue, triggered);
                    }
                }
            }
            Effect::GainTemporaryStrength(amount) => {
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    let before = player_powers.iter().find(|p| p.id == "Strength")
                        .map(|p| p.amount).unwrap_or(0);
                    apply_power(player_powers, "Strength", *amount as i32);
                    let after = player_powers.iter().find(|p| p.id == "Strength")
                        .map(|p| p.amount).unwrap_or(0);
                    let actual_gain = after - before;
                    if actual_gain > 0 {
                        apply_power(player_powers, "LoseStrength", actual_gain);
                    }
                }
            }
            Effect::DoubleStrength => {
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    // BGAkabekoPower.onUseCard (BGLimitBreak): temporarily remove Akabeko's
                    // Strength before doubling, then re-add it after.
                    let akabeko = player_powers.iter().find(|p| p.id == "BGAkabeko")
                        .map(|p| p.amount).unwrap_or(0);
                    if akabeko > 0 {
                        apply_power(player_powers, "Strength", -akabeko);
                    }
                    let current = player_powers.iter().find(|p| p.id == "Strength")
                        .map(|p| p.amount).unwrap_or(0);
                    if current > 0 {
                        apply_power(player_powers, "Strength", current);
                    }
                    if akabeko > 0 {
                        apply_power(player_powers, "Strength", akabeko);
                    }
                }
            }
            Effect::ForEachEnemy(effects) => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    for i in crate::screen::monster_turn_order(monsters, turn_order).into_iter().rev() {
                        if monsters[i].state == MonsterState::Alive {
                            for effect in effects.iter().rev() {
                                self.effect_queue.push_front((effect.clone(), ResolvedTarget::Monster(i as u8)));
                            }
                        }
                    }
                }
            }
            Effect::ApplyPower { .. } | Effect::ApplyPowerOrStack { .. } => {
                let (effect_target, power_id, amount, stack_amount) = match effect {
                    Effect::ApplyPower { target, power_id, amount } => (target, power_id, amount, amount),
                    Effect::ApplyPowerOrStack { target, power_id, amount, stack_amount } => {
                        (target, power_id, amount, stack_amount)
                    }
                    _ => unreachable!(),
                };
                let amount_for = |powers: &[crate::types::Power]| {
                    let stacks = powers.iter().any(|p| p.id == *power_id);
                    (if stacks { *stack_amount } else { *amount }) as i32
                };
                if let Some(Screen::Combat { player_powers, monsters, turn_order, took_damage_this_turn, .. }) = find_combat_in(&mut self.screen) {
                    let took_dmg = *took_damage_this_turn;
                    let apply_to_player = |powers: &mut Vec<crate::types::Power>| {
                        let starts_at_zero = took_dmg
                            && *amount != i16::MIN
                            && power_db::lookup(power_id).is_some_and(|i| i.zero_if_damaged_this_turn);
                        let amount = if starts_at_zero { 0 } else { amount_for(powers) };
                        apply_power(powers, power_id, amount);
                    };
                    // ApplyPowerAction.update calls the source's `onApplyPower` before it adds
                    // the power. A reduction is a different action and doesn't count.
                    let mut triggered = Vec::new();
                    let mut player_applies_to = |idx: usize| {
                        if *amount > 0 {
                            triggered.push(power_db::collect_triggered_effects_with_value(
                                power_db::Trigger::PlayerAppliedPower { power_id: *power_id },
                                player_powers,
                                ResolvedTarget::Monster(idx as u8),
                                *amount as i32,
                            ));
                        }
                    };
                    match effect_target {
                        EffectTarget::TargetEnemy => {
                            // Player card targeting an enemy monster
                            if let ResolvedTarget::Monster(idx) = target {
                                let idx = idx as usize;
                                if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                                    player_applies_to(idx);
                                    let amount = amount_for(&monsters[idx].powers);
                                    apply_power_to_monster(&mut monsters[idx], idx, power_id, amount, &self.effect_queue);
                                }
                            }
                        }
                        EffectTarget::_Self => {
                            // "Self" resolves based on the owner (who queued the effect)
                            match target {
                                ResolvedTarget::Monster(idx) => {
                                    let idx = idx as usize;
                                    if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                                        let amount = amount_for(&monsters[idx].powers);
                                        apply_power(&mut monsters[idx].powers, power_id, amount);
                                    }
                                }
                                ResolvedTarget::Player | ResolvedTarget::NoTarget => {
                                    apply_to_player(player_powers);
                                }
                            }
                        }
                        EffectTarget::AllEnemies => {
                            for i in crate::screen::monster_turn_order(monsters, turn_order) {
                                if monsters[i].state == MonsterState::Alive {
                                    player_applies_to(i);
                                    let amount = amount_for(&monsters[i].powers);
                                    apply_power_to_monster(&mut monsters[i], i, power_id, amount, &self.effect_queue);
                                }
                            }
                        }
                        EffectTarget::Player => {
                            apply_to_player(player_powers);
                        }
                    }
                    for t in triggered {
                        queue_triggered(&mut self.effect_queue, t);
                    }
                }
            }
            Effect::ReducePowerInstance { power_id, amount } => {
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(i) = player_powers.iter().position(|p| p.id == *power_id && p.amount == *amount) {
                        player_powers[i].amount -= 1;
                        let (_, keep_non_positive) = power_db::stacking_rule(power_id);
                        if player_powers[i].amount <= 0 && !keep_non_positive {
                            player_powers.remove(i);
                        }
                    }
                }
            }
            Effect::ActivatePower(power_id) => {
                if let Some(Screen::Combat { player_powers, used_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(power) = unused_clickable_powers(player_powers, used_powers)
                        .into_iter()
                        .find(|p| p.id == *power_id)
                    {
                        for effect in power_db::click_effects(power) {
                            push_before_turn_barrier(&mut self.effect_queue, (effect, ResolvedTarget::NoTarget));
                        }
                        used_powers.push(power_id.clone());
                    }
                }
            }
            Effect::AutoActivatePowers => {
                if let Some(Screen::Combat { player_powers, used_powers, .. }) = find_combat_in(&mut self.screen) {
                    let powers: Vec<_> = unused_clickable_powers(player_powers, used_powers)
                        .into_iter()
                        .filter(|p| power_db::click_ability(&p.id).is_some_and(|a| a.auto_activate))
                        .collect();
                    if !powers.is_empty() {
                        // EndTurnPatch runs again when they are done: a Combust that Mayhem just
                        // played goes off this turn too.
                        self.effect_queue.push_front((Effect::AutoActivatePowers, ResolvedTarget::NoTarget));
                    }
                    for power in powers {
                        push_before_turn_barrier(
                            &mut self.effect_queue,
                            (Effect::ActivatePower(power.id.clone()), ResolvedTarget::NoTarget),
                        );
                    }
                }
            }
            Effect::DrawThenPlay { count, exhaust } => {
                // DrawCardAction adds its follow-up action to the top once all the cards are
                // drawn, ahead of anything that drawing them triggered.
                if let Some(Screen::Combat { hand, .. }) = find_combat_in(&mut self.screen) {
                    let play = Effect::PlayDrawnCards { count: *count, exhaust: *exhaust, hand_before: hand.len() };
                    self.effect_queue.push_front((play, ResolvedTarget::NoTarget));
                    for _ in 0..*count {
                        self.effect_queue.push_front((Effect::DrawOneCard, ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::PlayDrawnCards { count, exhaust, hand_before } => {
                let mut drawn = match find_combat_in(&mut self.screen) {
                    Some(Screen::Combat { hand, .. }) => hand
                        .iter()
                        .skip(*hand_before)
                        .map(|hc| hc.card.clone())
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                };
                if drawn.len() > 1 {
                    self.push_screen(Screen::AutoPlaySelect { cards: drawn, order: Vec::new() });
                    return EffectResult::Paused;
                }
                if let Some(card) = drawn.pop() {
                    let mode = crate::effects::QueuedCardMode::AutoPlay { exhaust: *exhaust, in_hand: true, then: Vec::new() };
                    if *count > 1 {
                        // BGPlayThreeDrawnCardsAction adds a BGPlayDrawnCardAction to the bottom.
                        push_before_turn_barrier(
                            &mut self.effect_queue,
                            (Effect::ScheduleFollowUp { card, mode }, ResolvedTarget::NoTarget),
                        );
                    } else if self.schedule_queued_card(card, mode) {
                        return EffectResult::Paused;
                    }
                }
            }
            Effect::IfHandNotEmptyInUse(_) => {
                unreachable!("play_card_effects replaces IfHandNotEmptyInUse");
            }
            Effect::IfNoneInHand { card_type, effects } => {
                if let Some(Screen::Combat { hand, .. }) = find_combat_in(&mut self.screen) {
                    if hand.iter().all(|hc| card_type_of(&hc.card) != Some(*card_type)) {
                        for effect in effects.iter().rev() {
                            self.effect_queue.push_front((effect.clone(), target));
                        }
                    }
                }
            }
            Effect::SpendPotion { potion_id, then, otherwise } => {
                let slot = self.potions.iter().position(|p| p.as_ref().is_some_and(|p| p.id == *potion_id));
                for effect in if slot.is_some() { then } else { otherwise }.iter().rev() {
                    self.effect_queue.push_front((effect.clone(), target));
                }
                if let Some(slot) = slot {
                    self.effect_queue.push_front((Effect::ConsumePotionSlot(slot as u8), ResolvedTarget::NoTarget));
                }
            }
            Effect::RemovePower { target: effect_target, power_id } => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    match effect_target {
                        EffectTarget::TargetEnemy => {
                            if let ResolvedTarget::Monster(idx) = target {
                                let idx = idx as usize;
                                if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                                    monsters[idx].powers.retain(|p| p.id != *power_id);
                                }
                            }
                        }
                        EffectTarget::_Self => {
                            match target {
                                ResolvedTarget::Monster(idx) => {
                                    let idx = idx as usize;
                                    if idx < monsters.len() && monsters[idx].state != MonsterState::Dead {
                                        monsters[idx].powers.retain(|p| p.id != *power_id);
                                    }
                                }
                                ResolvedTarget::Player | ResolvedTarget::NoTarget => {
                                    player_powers.retain(|p| p.id != *power_id);
                                }
                            }
                        }
                        EffectTarget::AllEnemies => {
                            for i in crate::screen::monster_turn_order(monsters, turn_order) {
                                if monsters[i].state == MonsterState::Alive {
                                    monsters[i].powers.retain(|p| p.id != *power_id);
                                }
                            }
                        }
                        EffectTarget::Player => {
                            player_powers.retain(|p| p.id != *power_id);
                        }
                    }
                }
            }
            Effect::Draw(count) => {
                if let Some(Screen::Combat { .. }) = find_combat_in(&mut self.screen) {
                    // Push to front in reverse order so they execute in order
                    // before any subsequent effects already in the queue.
                    for _ in 0..*count {
                        self.effect_queue.push_front((Effect::DrawOneCard, ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::GainEnergy(amount) => {
                if let Some(Screen::Combat { player_energy, .. }) = find_combat_in(&mut self.screen) {
                    *player_energy = (*player_energy).saturating_add(*amount).min(MAX_ENERGY);
                }
            }
            Effect::SpendEnergy(amount) => {
                if let Some(Screen::Combat { player_energy, .. }) = find_combat_in(&mut self.screen) {
                    *player_energy = player_energy.saturating_sub(*amount);
                }
            }
            Effect::RechargeEnergy => {
                let base = self.player_max_energy();
                let ice_cream = self.has_relic("BGIce Cream");
                if let Some(Screen::Combat { player_energy, .. }) = find_combat_in(&mut self.screen) {
                    if ice_cream {
                        *player_energy = (*player_energy).saturating_add(base).min(MAX_ENERGY);
                    } else {
                        *player_energy = base.min(MAX_ENERGY);
                    }
                }
            }
            Effect::DecayPlayerBlock => {
                if let Some(Screen::Combat { player_block, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if !power_db::has_modifier(power_db::PowerModifier::PreventBlockDecay, player_powers) {
                        *player_block = 0;
                    }
                }
            }
            Effect::Heal(amount) => {
                self.hp = (self.hp + amount).min(self.max_hp);
            }
            Effect::SetMaxHp(amount) => {
                self.max_hp = *amount;
                if self.hp > self.max_hp {
                    self.hp = self.max_hp;
                }
            }
            Effect::LoseHP(amount) => {
                // BGInvinciblePlayerPower.InvincibleDecrementBlockPatch caps every damage type
                // including HP_LOSS (LoseHPAction: BGOffering, BGRupture, BGCombust, BGImmolate).
                let mut actual = *amount;
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(intangible) = player_powers.iter_mut().find(|p| p.id == "BGIntangible") {
                        let cap = intangible.amount.max(0) as u16;
                        if actual > cap {
                            actual = cap;
                        }
                        intangible.amount -= actual as i32;
                    }
                }
                let before = self.hp;
                self.hp = self.hp.saturating_sub(actual);
                if self.hp < before {
                    if let Some(Screen::Combat { took_damage_this_turn, relic_states, .. }) = find_combat_in(&mut self.screen) {
                        *took_damage_this_turn = true;
                        for rs in relic_states.iter_mut() {
                            rs.lost_hp_seen = true;
                        }
                    }
                }
            }
            Effect::GainGold(amount) => {
                // BGEctoplasm.EctoplasmGainGoldPatch: cannot gain Gold while holding BGEctoplasm.
                if !self.has_relic("BGEctoplasm") {
                    self.gold += amount;
                }
            }
            Effect::LoseGold(amount) => {
                self.gold = self.gold.saturating_sub(*amount);
            }
            Effect::LoseAllGold => {
                self.gold = 0;
            }
            Effect::PurgeFromDeck => {
                let cards = self.purgeable_cards();
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "purge".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::PurgeFromDeckCount(count) => {
                let mut cards = self.purgeable_cards();
                if cards.is_empty() || *count == 0 {
                    return EffectResult::Continue;
                }
                if cards.len() <= *count as usize {
                    for c in cards.into_iter().rev() {
                        self.effect_queue.push_front((Effect::RemoveCardFromDeck(c), ResolvedTarget::NoTarget));
                    }
                } else {
                    // Sort so identical cards are contiguous for canonical increasing-index dedup.
                    cards.sort_by(|a, b| a.id.cmp(&b.id).then(a.upgraded.cmp(&b.upgraded)));
                    self.push_screen(Screen::Grid {
                        purpose: "purge".to_string(),
                        cards,
                        skippable: false,
                        remaining: *count,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::PurgeFromDeckOptional => {
                let cards = self.purgeable_cards();
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "purge".to_string(),
                        cards,
                        skippable: true,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::PurgeFromDeckOfRarity(rarities) => {
                let cards = self.purgeable_cards_of_rarity(rarities);
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "purge".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::PurgeOneOfRandomCards(count) => {
                let mut cards = self.deck.clone();
                self.misc_rng.shuffle(&mut cards);
                cards.truncate(*count as usize);
                cards.retain(is_purgeable);
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "purge".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::PurgeAllOfType(card_type) => {
                for card in self.purgeable_cards() {
                    if card_type_of(&card) == Some(*card_type) {
                        self.effect_queue.push_front((Effect::RemoveCardFromDeck(card), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::UpgradeFromDeck => {
                let cards = self.upgradeable_cards();
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "upgrade".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::UpgradeFromDeckCount(count) => {
                let mut cards = self.upgradeable_cards();
                if cards.is_empty() || *count == 0 {
                    return EffectResult::Continue;
                }
                if cards.len() <= *count as usize {
                    for c in cards.into_iter().rev() {
                        self.effect_queue.push_front((Effect::UpgradeDeckCard(c), ResolvedTarget::NoTarget));
                    }
                } else {
                    cards.sort_by(|a, b| a.id.cmp(&b.id).then(a.upgraded.cmp(&b.upgraded)));
                    self.push_screen(Screen::Grid {
                        purpose: "upgrade".to_string(),
                        cards,
                        skippable: false,
                        remaining: *count,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::UpgradeFromDeckFiltered(card_type) => {
                let cards: Vec<Card> = self.upgradeable_cards()
                    .into_iter()
                    .filter(|c| card_type_of(c) == Some(*card_type))
                    .collect();
                if cards.is_empty() {
                    return EffectResult::Continue;
                }
                if cards.len() == 1 {
                    self.effect_queue.push_front((
                        Effect::UpgradeDeckCard(cards[0].clone()),
                        ResolvedTarget::NoTarget,
                    ));
                } else {
                    self.push_screen(Screen::Grid {
                        purpose: "upgrade".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::UpgradeStarterDefend => {
                if let Some(card) = self.deck.iter().find(|c| {
                    matches!(c.id.as_str(), "BGDefend_R" | "BGDefend_G" | "BGDefend_B" | "BGDefend_P")
                        && !c.upgraded
                }) {
                    let card = card.clone();
                    self.effect_queue.push_front((Effect::UpgradeDeckCard(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::MarkRelicUsedUp(relic_id) => {
                if let Some(r) = self.relics.iter_mut().find(|r| r.id == *relic_id && r.counter > -2) {
                    r.counter = -2;
                }
            }
            Effect::ActivateOutOfCombatRelic { relic_index } => {
                let idx = *relic_index as usize;
                let Some(relic_id) = self.relics.get(idx).filter(|r| r.counter > -2).map(|r| r.id.clone()) else {
                    return EffectResult::Continue;
                };
                let effects: &[Effect] = match relic_id.as_str() {
                    "BGWar Paint" => &[
                        Effect::MarkRelicUsedUp("BGWar Paint"),
                        Effect::UpgradeStarterDefend,
                        Effect::UpgradeFromDeckFiltered(card_db::CardType::Skill),
                    ],
                    "BGWhetstone" => &[
                        Effect::MarkRelicUsedUp("BGWhetstone"),
                        Effect::UpgradeStrike,
                        Effect::UpgradeFromDeckFiltered(card_db::CardType::Attack),
                    ],
                    _ => &[],
                };
                for eff in effects.iter().rev() {
                    self.effect_queue.push_front((eff.clone(), ResolvedTarget::NoTarget));
                }
            }
            Effect::TransformFromDeckCount(count) => {
                // BGPandorasBox.java / BGNeowReward -> TransformPatch.getTransformableCards()
                let mut cards = self.transformable_cards();
                if cards.is_empty() || *count == 0 {
                    return EffectResult::Continue;
                }
                if cards.len() <= *count as usize {
                    for c in cards.into_iter().rev() {
                        self.effect_queue.push_front((Effect::TransformDeckCard(c), ResolvedTarget::NoTarget));
                    }
                } else {
                    cards.sort_by(|a, b| a.id.cmp(&b.id).then(a.upgraded.cmp(&b.upgraded)));
                    self.push_screen(Screen::Grid {
                        purpose: "transform".to_string(),
                        cards,
                        skippable: false,
                        remaining: *count,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenEnchiridionReward => {
                // BGEnchiridion.onEquip: draw 5 Rare cards with Egg preview, non-skippable pick 1.
                let mut cards = if let Some(pools) = &mut self.reward_pools {
                    pools.draw_rare_reward(5)
                } else {
                    vec![]
                };
                if !cards.is_empty() {
                    self.apply_egg_previews(&mut cards);
                    self.push_screen(Screen::CardReward { cards, skippable: false });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenOrreryRewards => {
                // BGOrrery.onEquip adds 3 card packs, then combatRewardScreen.open() in
                // TreasureRoomBoss appends a 4th via setupItemReward (relic text: "x4").
                let mut rewards = Vec::new();
                for _ in 0..4 {
                    let mut cards = if let Some(pools) = &mut self.reward_pools {
                        pools.draw_card_reward(3)
                    } else {
                        vec![]
                    };
                    if !cards.is_empty() {
                        self.apply_egg_previews(&mut cards);
                        rewards.push(crate::screen::Reward::card(cards));
                    }
                }
                if !rewards.is_empty() {
                    self.push_screen(Screen::CombatRewards {
                        rewards,
                        from_elite: false,
                        curse_on_close: false,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenCallingBellRewards => {
                // BGCallingBell.onEquip calls combatRewardScreen.open() (which draws and discards
                // a default 3-card pack, advancing card_deck by 3) then adds 3 relics; closing
                // grants 1 random Curse.
                let mut rewards = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    let _ = pools.draw_card_reward(3);
                    for _ in 0..3 {
                        if let Some(id) = pools.draw_relic() {
                            rewards.push(crate::screen::Reward::relic(Relic {
                                id: id.clone(),
                                name: id,
                                counter: -1,
                                clickable: false,
                                pulsing: false,
                            }));
                        }
                    }
                }
                if rewards.is_empty() {
                    self.effect_queue.push_front((Effect::GainRandomCurse, ResolvedTarget::NoTarget));
                } else {
                    self.push_screen(Screen::CombatRewards {
                        rewards,
                        from_elite: false,
                        curse_on_close: true,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenTinyHouseRewards => {
                // BGTinyHouse.onEquip calls combatRewardScreen.open() (advancing card_deck by 3
                // for the discarded default pack) before adding Card + Potion + 3 Gold + Upgrade 1.
                let mut rewards = Vec::new();
                let mut cards = if let Some(pools) = &mut self.reward_pools {
                    let _ = pools.draw_card_reward(3);
                    pools.draw_card_reward(3)
                } else {
                    vec![]
                };
                if !cards.is_empty() {
                    self.apply_egg_previews(&mut cards);
                    rewards.push(crate::screen::Reward::card(cards));
                }
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(pid) = pools.potion_deck.draw() {
                        rewards.push(crate::screen::Reward::potion(Potion { id: pid.clone(), name: pid }));
                    }
                }
                rewards.push(crate::screen::Reward::gold(3));
                rewards.push(crate::screen::Reward::upgrade_card());
                self.push_screen(Screen::CombatRewards {
                    rewards,
                    from_elite: false,
                    curse_on_close: false,
                });
                return EffectResult::Paused;
            }
            Effect::GainRelic(relic_id) => {
                // AbstractBGRelic.drawFromRelicDeck / drawFromBossRelicDeck cycles relics without
                // removing obtained relics from the decks.
                let info = crate::relic_db::lookup(relic_id);
                let initial_counter = info.and_then(|i| i.initial_counter).unwrap_or(-1);
                let initial_uses = info.map_or(0, |i| i.combat_uses);
                self.relics.push(Relic {
                    id: relic_id.clone(),
                    name: relic_id.clone(),
                    counter: initial_counter,
                    clickable: false,
                    pulsing: false,
                });
                if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                    // AbstractBGRelic.setupObtainedDuringCombat only re-runs atPreBattle() for
                    // ClickableRelics. Non-clickable die modifiers (BGTheAbacus, BGToolbox,
                    // BGGambling Chip) start with available = false and stay unusable for this
                    // combat. BGLantern starts with firstTurn = true and fires at next atTurnStart().
                    let mid_combat_uses = if crate::relic_db::is_clickable_relic_in_mod(relic_id) {
                        initial_uses
                    } else {
                        0
                    };
                    relic_states.push(crate::screen::CombatRelicState {
                        uses_left: mid_combat_uses,
                        lost_hp_seen: false,
                        played_power_this_turn: false,
                        lantern_ready: relic_id == "BGLantern",
                    });
                }
                if relic_id == "BGMolten Egg 2" || relic_id == "BGToxic Egg 2" {
                    self.refresh_egg_previews();
                }
                if let Some(info) = info {
                    for effect in info.on_equip.iter().rev() {
                        self.effect_queue.push_front((effect.clone(), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::GainRelicById(relic_id) => {
                self.effect_queue.push_front((Effect::GainRelic(relic_id.to_string()), ResolvedTarget::NoTarget));
            }
            Effect::LoseRelic(relic_id) => {
                if let Some(idx) = self.relics.iter().rposition(|r| r.id == *relic_id) {
                    self.relics.remove(idx);
                    if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                        if idx < relic_states.len() {
                            relic_states.remove(idx);
                        }
                    }
                }
            }
            Effect::LoseRandomTradeableRelic => {
                let mut relics = self.relics.clone();
                self.misc_rng.shuffle(&mut relics);
                if let Some(relic) = relics.into_iter().find(crate::relic_db::is_tradeable) {
                    self.effect_queue.push_front((Effect::LoseRelic(relic.id), ResolvedTarget::NoTarget));
                }
            }
            Effect::ChooseRelicToLose | Effect::SellChosenRelic => {
                // Copies of one relic are the same choice: `loseRelic` goes by ID.
                let mut choices: Vec<(String, Vec<Effect>)> = Vec::new();
                for relic in self.relics.iter().filter(|r| crate::relic_db::is_tradeable(r)) {
                    let label = lose_relic_label(&relic.id);
                    if !choices.iter().any(|(l, _)| *l == label) {
                        let mut effects = vec![Effect::LoseRelic(relic.id.clone())];
                        if matches!(effect, Effect::SellChosenRelic) {
                            effects.push(Effect::GainGold(crate::relic_db::price_of(&relic.id)));
                        }
                        choices.push((label, effects));
                    }
                }
                if !choices.is_empty() {
                    self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                    return EffectResult::Paused;
                }
            }
            Effect::ChoosePotionToLose { then } => {
                let mut choices: Vec<(String, Vec<Effect>)> = Vec::new();
                for (nth, potion) in self.potions.iter().flatten().enumerate() {
                    let label = format!("Give potion: {}", potion.id);
                    if !choices.iter().any(|(l, _)| *l == label) {
                        choices.push((label, vec![Effect::LoseHeldPotion { nth: nth as u8, then }]));
                    }
                }
                if !choices.is_empty() {
                    self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                    return EffectResult::Paused;
                }
            }
            Effect::LoseHeldPotion { nth, then } => {
                // The buttons keep their numbers if a potion is used or discarded while they
                // are shown, so a button can then mean the next potion, or none.
                let held = self.potions.iter().enumerate().filter(|(_, p)| p.is_some());
                if let Some((slot, _)) = held.skip(*nth as usize).next() {
                    for effect in then.iter().rev() {
                        self.effect_queue.push_front((effect.clone(), ResolvedTarget::NoTarget));
                    }
                    self.effect_queue.push_front((Effect::ConsumePotionSlot(slot as u8), ResolvedTarget::NoTarget));
                }
            }
            Effect::DecrementRelicCounter(relic_id) => {
                let mut became_used_up = false;
                if let Some(r) = self.relics.iter_mut().find(|r| r.id == *relic_id && r.counter > 0) {
                    r.counter -= 1;
                    if r.counter <= 0 {
                        r.counter = -2;
                        became_used_up = true;
                    }
                }
                if became_used_up && (*relic_id == "BGMolten Egg 2" || *relic_id == "BGToxic Egg 2") {
                    self.reset_egg_previews();
                }
            }
            Effect::GainRandomRelic => {
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(relic_id) = pools.draw_relic() {
                        self.effect_queue.push_front((Effect::GainRelic(relic_id), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::GainRandomCurse | Effect::GainRandomCurseKeepInPool => {
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(id) = pools.curse_deck.draw() {
                        // AbstractBGDungeon.removeCardFromRewardDeck: drawn curse leaves the
                        // curse deck even if BGOmamori subsequently blocks adding it to deck.
                        if matches!(effect, Effect::GainRandomCurse) {
                            pools.curse_deck.remove(&id);
                        }
                        let curse = card_db::new_card(&id, false);
                        self.effect_queue.push_front((Effect::AddCardToDeck(curse), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::GainSecondRandomCurse => {
                if let Some(pools) = &mut self.reward_pools {
                    if let (Some(first), Some(second)) = (pools.curse_deck.draw(), pools.curse_deck.draw()) {
                        pools.curse_deck.remove_lowest(&first);
                        let curse = card_db::new_card(&second, false);
                        self.effect_queue.push_front((Effect::AddCardToDeck(curse), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::UpgradeStrike => {
                if let Some(card) = self.deck.iter().find(|c| {
                    matches!(c.id.as_str(), "BGStrike_R" | "BGStrike_G" | "BGStrike_B" | "BGStrike_P")
                        && !c.upgraded
                }) {
                    let card = card.clone();
                    self.effect_queue.push_front((Effect::UpgradeDeckCard(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::RemoveStrike => {
                if let Some(card) = self.deck.iter().find(|c| c.id == "BGStrike_R") {
                    let card = card.clone();
                    self.effect_queue.push_front((Effect::RemoveCardFromDeck(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::AddCardToDeck(card) => {
                // BGOmamori (permanent in BG): cannot gain Curses.
                if card_type_of(card) == Some(card_db::CardType::Curse) && self.has_relic("BGOmamori") {
                    return EffectResult::Continue;
                }
                let mut card = card.clone();
                // BGMoltenEgg2.onObtainCard / BGToxicEgg2.onObtainCard: whenever counter > 0 and
                // type matches, upgrade if needed and decrement UNLESS in Act 2+ MonsterRoomElite.
                if let Some(egg_id) = self.egg_for_card(&card) {
                    card_db::set_upgraded(&mut card, true);
                    if !(self.act >= 2 && self.current_room_is_elite()) {
                        self.effect_queue.push_front((
                            Effect::DecrementRelicCounter(egg_id),
                            ResolvedTarget::NoTarget,
                        ));
                    }
                }
                self.deck.push(card);
            }
            Effect::RemoveCardFromDeck(card) => {
                if let Some(idx) = self.deck.iter().position(|c| c == card) {
                    self.deck.remove(idx);
                    // The card's own reaction to leaving the deck (Parasite's HP loss)
                    let on_remove = card_db::lookup(&card.id).and_then(|info| info.on_remove_from_deck);
                    for effect in on_remove.unwrap_or(&[]).iter().rev() {
                        self.effect_queue.push_front((effect.clone(), ResolvedTarget::Player));
                    }
                }
            }
            Effect::UpgradeDeckCard(card) => {
                if let Some(c) = self.deck.iter_mut().find(|c| *c == card) {
                    card_db::set_upgraded(c, true);
                }
            }
            Effect::TransformDeckCard(card) => {
                // AbstractBGDungeon.getTransformedCardPatch: draw from reward deck and remove
                // the produced card from the reward deck, then remove old and add new card.
                let new_card = self.reward_pools.as_mut().and_then(|p| {
                    let c = p.draw_card_reward(1).pop()?;
                    p.card_deck.remove(&c.id);
                    p.rare_deck.remove(&c.id);
                    Some(c)
                });
                if let Some(new_card) = new_card {
                    self.effect_queue.push_front((Effect::AddCardToDeck(new_card), ResolvedTarget::NoTarget));
                }
                self.effect_queue.push_front((Effect::RemoveCardFromDeck(card.clone()), ResolvedTarget::NoTarget));
            }
            Effect::TransformFromDeck => {
                let cards = self.transformable_cards();
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "transform".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::FullHeal => {
                self.hp = self.max_hp;
            }
            Effect::BonfireOffer => {
                let cards = self.purgeable_cards();
                if !cards.is_empty() {
                    self.push_screen(Screen::Grid {
                        purpose: "bonfire".to_string(),
                        cards,
                        skippable: false,
                        remaining: 1,
                        picked: vec![],
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::EventDieRoll { seed, outcomes, auto_apply_relics } => {
                if self.execute_event_die_roll(*seed, outcomes, *auto_apply_relics, true) {
                    return EffectResult::Paused;
                }
            }
            Effect::EventDieRollReroll { seed, outcomes } => {
                if self.execute_event_die_roll(*seed, outcomes, false, false) {
                    return EffectResult::Paused;
                }
            }
            Effect::OfferEventOptions { seed, options } => {
                let choices = self.event_choices(options, *seed);
                if !choices.is_empty() {
                    self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                    return EffectResult::Paused;
                }
            }
            Effect::StartEventCombat { pool, relic, upgraded_cards, act, encounter_rewards } => {
                let encounter = self.next_event_encounter(act.unwrap_or(self.act), *pool);
                let seed = self.current_node_seed();
                let mut combat = self.build_combat_screen(&encounter, seed);
                // Left for the end of the fight if the deck's order isn't known yet.
                let drawn = self.reward_pools.as_mut()
                    .filter(|p| *relic && p.relic_deck.is_ordered())
                    .and_then(|p| p.draw_relic());
                if let Screen::Combat { event_rewards, .. } = &mut combat {
                    *event_rewards = Some(EventCombatRewards {
                        has_relic: *relic,
                        relic: drawn,
                        upgraded_cards: *upgraded_cards,
                        encounter_rewards: *encounter_rewards,
                    });
                }
                self.push_screen(combat);
                self.queue_combat_start();
            }
            Effect::EventDieRollGamblersBrew { outcomes } => {
                // BGGremlinWheelGame CUR_SCREEN.POTION: pick any of the 6 results.
                let choices: Vec<(String, Vec<Effect>)> = outcomes
                    .iter()
                    .map(|o| (format!("Gambler's Brew -> {}", o.min), o.effects.to_vec()))
                    .collect();
                if !choices.is_empty() {
                    self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                    return EffectResult::Paused;
                }
            }
            Effect::Scry(count) => {
                let mut scried = Vec::new();
                if let Some(Screen::Combat { draw_pile, .. }) = find_combat_in(&mut self.screen) {
                    let n = (*count as usize).min(draw_pile.len());
                    for i in 0..n {
                        if let Some(c) = draw_pile.pop() {
                            scried.push((i as u8, c));
                        }
                    }
                }
                if !scried.is_empty() {
                    self.push_screen(Screen::ScrySelect { cards: scried, kept: vec![] });
                    return EffectResult::Paused;
                }
            }
            Effect::ScryDiscard(card) => {
                if let Some(Screen::Combat { discard_pile, .. }) = find_combat_in(&mut self.screen) {
                    discard_pile.push(card.clone());
                }
            }
            Effect::ScryFinish { kept } => {
                // Push kept cards back in reverse order so kept[0] stays on top of draw_pile.
                if let Some(Screen::Combat { draw_pile, .. }) = find_combat_in(&mut self.screen) {
                    for c in kept.iter().rev() {
                        draw_pile.push(c.clone());
                    }
                }
            }
            Effect::OpenCourierChoice => {
                // BGTheCourier.onRightClick: always offers Potion (omitted only with BGSozu)
                // and Relic, regardless of gold or whether potion slots are full.
                let mut choices: Vec<(String, Vec<Effect>)> = Vec::new();
                if !self.has_relic("BGSozu") {
                    choices.push(("Courier: Potion".into(), vec![Effect::CourierRevealPotion]));
                }
                choices.push(("Courier: Relic".into(), vec![Effect::CourierRevealRelic]));
                if choices.len() == 1 {
                    let effs = choices.remove(0).1;
                    for eff in effs.into_iter().rev() {
                        self.effect_queue.push_front((eff, ResolvedTarget::NoTarget));
                    }
                } else {
                    self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                    return EffectResult::Paused;
                }
            }
            Effect::CourierRevealRelic => {
                // BGTheCourierRelic.onChoseThisOption: draw top relic (cycling BGOld Coin ->
                // BGDiscardedOld Coin + redraw); offer Buy (if affordable) or Discard.
                let (drawn, discarded_old_coin) = if let Some(pools) = &mut self.reward_pools {
                    pools.draw_shop_room_relic()
                } else {
                    (None, false)
                };
                if discarded_old_coin {
                    self.execute_effect(
                        &Effect::GainRelic("BGDiscardedOld Coin".into()),
                        ResolvedTarget::NoTarget,
                    );
                }
                if let Some(relic_id) = drawn {
                    let price = crate::relic_db::price_of(&relic_id);
                    if self.gold >= price {
                        let choices = vec![
                            (
                                format!("Buy {} ({}g)", relic_id, price),
                                vec![Effect::LoseGold(price), Effect::GainRelic(relic_id.clone())],
                            ),
                            (format!("Discard {}", relic_id), vec![]),
                        ];
                        self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                        return EffectResult::Paused;
                    }
                }
            }
            Effect::CourierRevealPotion => {
                // BGTheCourierPotion.onChoseThisOption + BGTheCourierConfirmPurchase.onChoseThisOption:
                // draw top potion; if affordable, Buy takes gold and grants potion immediately if a
                // slot is open, or opens a pending claim (EntropicBrewPotionButton) when slots are full.
                let drawn = self.reward_pools.as_mut().and_then(|p| p.potion_deck.draw());
                if let Some(potion_id) = drawn {
                    let price = crate::potion_db::price_of(&potion_id);
                    if self.gold >= price {
                        let potion = Potion { id: potion_id.clone(), name: potion_id.clone() };
                        let buy_effects = if self.potions.iter().any(|p| p.is_none()) {
                            vec![Effect::LoseGold(price), Effect::GainPotion(potion)]
                        } else {
                            vec![Effect::LoseGold(price), Effect::PendingCourierPotion(potion)]
                        };
                        let choices = vec![
                            (format!("Buy {} ({}g)", potion_id, price), buy_effects),
                            (format!("Discard {}", potion_id), vec![]),
                        ];
                        self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                        return EffectResult::Paused;
                    }
                }
            }
            Effect::PendingCourierPotion(potion) => {
                // EntropicBrewPotionButton.SetupButton(potion, false): hold the bought potion
                // above combat so the player can use or discard an existing potion and claim it.
                self.push_screen(Screen::CombatRewards {
                    rewards: vec![crate::screen::Reward::potion(potion.clone())],
                    from_elite: false,
                    curse_on_close: false,
                });
                return EffectResult::Paused;
            }
            Effect::GainPotion(potion) => {
                // BGSozu: cannot gain potions from any source.
                if self.has_relic("BGSozu") {
                    return EffectResult::Continue;
                }
                if let Some(slot) = self.potions.iter_mut().find(|p| p.is_none()) {
                    *slot = Some(potion.clone());
                }
            }
            Effect::GainRandomPotion => {
                if self.potions.iter().any(|p| p.is_none()) {
                    if let Some(pools) = &mut self.reward_pools {
                        if let Some(id) = pools.potion_deck.draw() {
                            self.effect_queue.push_front((
                                Effect::GainPotion(Potion { id: id.clone(), name: id }),
                                ResolvedTarget::NoTarget,
                            ));
                        }
                    }
                }
            }
            Effect::DrawAndGainPotion => {
                if !self.has_relic("BGSozu") {
                    if let Some(id) = self.reward_pools.as_mut().and_then(|p| p.potion_deck.draw()) {
                        self.effect_queue.push_front((
                            Effect::GainPotion(Potion { id: id.clone(), name: id }),
                            ResolvedTarget::NoTarget,
                        ));
                    }
                }
            }
            Effect::HealToMinHP(min_hp) => {
                if self.hp > 0 && self.hp < *min_hp {
                    self.hp = (*min_hp).min(self.max_hp);
                }
            }
            Effect::OrichalcumBlock => {
                // BGOrichalcum.onPlayerEndTurn uses addToTop(GainBlockAction(1)) so
                // OnGainBlock triggers (BGJuggernaut) fire.
                let zero_block = matches!(
                    find_combat_in(&mut self.screen),
                    Some(Screen::Combat { player_block: 0, .. })
                );
                if zero_block {
                    self.effect_queue.push_front((Effect::Block(1), ResolvedTarget::NoTarget));
                }
            }
            Effect::UpgradeRandomCards => {
                // BGNeowReward.upgradeTwoCards / BGShiningLight: shuffle upgradable cards and upgrade up to 2.
                let mut upgradeable: Vec<Card> = self.upgradeable_cards();
                self.misc_rng.shuffle(&mut upgradeable);
                for card in upgradeable.into_iter().take(2).collect::<Vec<_>>().into_iter().rev() {
                    self.effect_queue.push_front((Effect::UpgradeDeckCard(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::ChooseCardReward => {
                let mut cards = if let Some(pools) = &mut self.reward_pools {
                    pools.draw_card_reward(3)
                } else {
                    vec![]
                };
                // Keep `reward_pools.is_none()` fallback for live/un-determinized Neow
                // CHOOSE_A_CARD transitions (`apply_card_reward::neow_choose_card_opens_card_reward`).
                if !cards.is_empty() || self.reward_pools.is_none() {
                    self.apply_egg_previews(&mut cards);
                    self.push_screen(Screen::CardReward { cards, skippable: true });
                    return EffectResult::Paused;
                }
            }
            Effect::ChooseRareCardReward => {
                // BGNeowReward CHOOSE_RARE_CARD: forceRareRewards = true, open 3-card skippable reward.
                let mut cards = if let Some(pools) = &mut self.reward_pools {
                    pools.draw_rare_reward(3)
                } else {
                    vec![]
                };
                if !cards.is_empty() {
                    self.apply_egg_previews(&mut cards);
                    self.push_screen(Screen::CardReward { cards, skippable: true });
                    return EffectResult::Paused;
                }
            }
            Effect::ChooseColorlessCardReward => {
                // AbstractBGDungeon.getColorlessRewardCards: unlike getRewardCards, it never
                // calls onPreviewObtainCard, so an Egg's upgrade only shows once the card is taken.
                let cards = self.reward_pools.as_mut().map_or(vec![], |p| p.draw_colorless_reward(3));
                if !cards.is_empty() {
                    self.push_screen(Screen::CardReward { cards, skippable: true });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenNeowCardRewards { count, colorless } => {
                // BGNeowReward CHOOSE_TWO_CARDS / CHOOSE_TWO_COLORLESS_CARDS / CARD_GOLD_COMBO:
                // sets `event.noCardsInRewards = true` so combatRewardScreen.open() does not add an
                // extra pack, then opens CombatRewards with `count` 3-card packs.
                let mut rewards = Vec::new();
                for _ in 0..*count {
                    let mut cards = if let Some(pools) = &mut self.reward_pools {
                        if *colorless {
                            pools.draw_colorless_reward(3)
                        } else {
                            pools.draw_card_reward(3)
                        }
                    } else {
                        vec![]
                    };
                    if !cards.is_empty() {
                        self.apply_egg_previews(&mut cards);
                        rewards.push(crate::screen::Reward::card(cards));
                    }
                }
                if !rewards.is_empty() {
                    self.push_screen(Screen::CombatRewards {
                        rewards,
                        from_elite: false,
                        curse_on_close: false,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::GainRandomCards(count) => {
                // BGNeowReward GET_TWO_RANDOM_CARDS: draw from reward deck and remove each drawn card.
                let mut drawn = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    for _ in 0..*count {
                        if let Some(card) = pools.draw_card_reward(1).pop() {
                            pools.card_deck.remove(&card.id);
                            pools.rare_deck.remove(&card.id);
                            drawn.push(card);
                        }
                    }
                }
                for card in drawn.into_iter().rev() {
                    self.effect_queue.push_front((Effect::AddCardToDeck(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::GainRandomColorlessCards(count) => {
                // BGNeowReward GET_TWO_RANDOM_COLORLESS_CARDS: draw from colorless deck and remove each.
                let mut drawn = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    for _ in 0..*count {
                        if let Some(card) = pools.draw_colorless_reward(1).pop() {
                            pools.colorless_deck.remove(&card.id);
                            drawn.push(card);
                        }
                    }
                }
                for card in drawn.into_iter().rev() {
                    self.effect_queue.push_front((Effect::AddCardToDeck(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::GainRandomRareCard => {
                // BGNeowReward RANDOM_RARE_CARD: draw from rare deck and remove from rare deck.
                let drawn = self.reward_pools.as_mut().and_then(|pools| {
                    let id = pools.rare_deck.draw()?;
                    pools.rare_deck.remove(&id);
                    Some(card_db::new_card(&id, false))
                });
                if let Some(card) = drawn {
                    self.effect_queue.push_front((Effect::AddCardToDeck(card), ResolvedTarget::NoTarget));
                }
            }
            Effect::OpenThreePotionsReward | Effect::OpenNeowPotionRewards { .. } => {
                // BGNeowReward THREE_POTIONS: adds 3 potions, calls combatRewardScreen.open()
                // (which draws and then discards a default 3-card reward pack, advancing card_deck by 3).
                // The quick start's potions (BGNeowEvent rewardIndex 5, and a die roll of 4) do the same.
                let count = match effect {
                    Effect::OpenNeowPotionRewards { count } => *count,
                    _ => 3,
                };
                let rewards: Vec<crate::screen::Reward> = if let Some(pools) = &mut self.reward_pools {
                    let _ = pools.draw_card_reward(3);
                    (0..count).filter_map(|_| {
                        let id = pools.potion_deck.draw()?;
                        Some(crate::screen::Reward::potion(Potion { id: id.clone(), name: id }))
                    }).collect()
                } else {
                    vec![]
                };
                if !rewards.is_empty() {
                    self.push_screen(Screen::CombatRewards {
                        rewards,
                        from_elite: false,
                        curse_on_close: false,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::OfferQuickStart => {
                self.push_screen(Screen::QuickStart { act: 0, step: 0, counter: 0, die: None });
                return EffectResult::Paused;
            }
            Effect::OpenQuickStartBossRelics => {
                // BGNeowQuickStart.openBossRelicScreen: combatRewardScreen.open(label) draws a card
                // pack for the Neow room (setupItemReward), which `rewards.clear()` drops, then
                // offers 3 boss relics (`returnRandomRelic(BOSS)`). Taking one clears the rest
                // (BGNeowBossChest); "Skip Rewards" takes none.
                let mut relics = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    let _ = pools.draw_card_reward(3);
                    for _ in 0..3 {
                        if let Some(id) = pools.boss_relic_deck.draw() {
                            relics.push(Relic { id: id.clone(), name: id, counter: -1, clickable: false, pulsing: false });
                        }
                    }
                }
                if !relics.is_empty() {
                    self.push_screen(Screen::BossRelic { relics, cards: vec![] });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenPotionRewards { count } => {
                let mut rewards = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    for _ in 0..*count {
                        if let Some(id) = pools.potion_deck.draw() {
                            rewards.push(crate::screen::Reward::potion(Potion { id: id.clone(), name: id }));
                        }
                    }
                }
                if !rewards.is_empty() {
                    self.push_screen(Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false });
                    return EffectResult::Paused;
                }
            }
            Effect::OpenRelicReward => {
                if let Some(id) = self.reward_pools.as_mut().and_then(|p| p.draw_relic()) {
                    let relic = Relic { id: id.clone(), name: id, counter: -1, clickable: false, pulsing: false };
                    self.push_screen(Screen::CombatRewards {
                        rewards: vec![crate::screen::Reward::relic(relic)],
                        from_elite: false,
                        curse_on_close: false,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::AddCardToPile { card_id, pile, count } => {
                if let Some(cards) = combat_pile(&mut self.screen, *pile) {
                    for _ in 0..*count {
                        cards.push(card_db::new_card(card_id, false));
                    }
                }
            }
            Effect::AddCardToDrawPileAtRandom { card_id, count } => {
                if let Some(Screen::Combat { draw_pile, rng, .. }) = find_combat_in(&mut self.screen) {
                    for _ in 0..*count {
                        let spot = if draw_pile.is_empty() { 0 } else { rng.gen_range(draw_pile.len() as u64) };
                        draw_pile.insert(spot as usize, card_db::new_card(card_id, false));
                    }
                }
            }
            Effect::GainKey(key) => self.keys.add(*key),
            Effect::PutCardAtBottom { card_id, upgraded, pile } => {
                if let Some(cards) = combat_pile(&mut self.screen, *pile) {
                    cards.insert(0, card_db::new_card(card_id, *upgraded));
                }
            }
            Effect::ExhaustFromPile { card_id, upgraded, pile } => {
                if let Some(cards) = combat_pile(&mut self.screen, *pile) {
                    if let Some(i) = cards.iter().position(|c| c.id == *card_id && c.upgraded == *upgraded) {
                        let card = cards.remove(i);
                        self.effect_queue.push_front((Effect::ExhaustCard { card }, ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::SelectFromHand { min, max, action } => {
                if let Some(Screen::Combat { hand, discard_pile, draw_pile, .. }) = find_combat_in(&mut self.screen) {
                    if hand.len() <= *min as usize {
                        // Auto-resolve: not enough cards for a real choice
                        let selected: Vec<HandCard> = hand.drain(..).collect();
                        for hc in selected {
                            apply_hand_select_action(*action, hc.card, discard_pile, draw_pile, &mut self.effect_queue);
                        }
                        return EffectResult::Continue;
                    }
                    // Real choice — push HandSelect and pause
                    let cards: Vec<(u8, Card)> = hand.iter().enumerate()
                        .map(|(i, hc)| (i as u8, hc.card.clone())).collect();
                    let action = *action;
                    let min = *min;
                    let max = (*max).min(hand.len() as u8);
                    self.push_screen(Screen::HandSelect {
                        min_cards: min,
                        max_cards: max,
                        cards,
                        picked_indices: vec![],
                        action,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::SelectFromDiscardToDrawTop => {
                if let Some(Screen::Combat { discard_pile, draw_pile, .. }) = find_combat_in(&mut self.screen) {
                    if discard_pile.is_empty() {
                        return EffectResult::Continue;
                    }
                    if discard_pile.len() == 1 {
                        // Auto-resolve: only one card
                        let card = discard_pile.pop().unwrap();
                        draw_pile.push(card);
                        return EffectResult::Continue;
                    }
                    let cards: Vec<(u8, Card)> = discard_pile.iter().enumerate()
                        .map(|(i, c)| (i as u8, c.clone())).collect();
                    self.push_screen(Screen::DiscardSelect { cards, destination: crate::screen::DiscardSelectDestination::DrawPile });
                    return EffectResult::Paused;
                }
            }
            Effect::SelectFromDiscardToHand { cost_override } => {
                if let Some(Screen::Combat { discard_pile, hand, .. }) = find_combat_in(&mut self.screen) {
                    if discard_pile.is_empty() {
                        return EffectResult::Continue;
                    }
                    if discard_pile.len() == 1 {
                        let card = discard_pile.pop().unwrap();
                        let effective_override = apply_cost_override(&card, *cost_override);
                        hand.push(HandCard { card, cost_override: effective_override });
                        return EffectResult::Continue;
                    }
                    let cards: Vec<(u8, Card)> = discard_pile.iter().enumerate()
                        .map(|(i, c)| (i as u8, c.clone())).collect();
                    self.push_screen(Screen::DiscardSelect {
                        cards,
                        destination: crate::screen::DiscardSelectDestination::Hand { cost_override: *cost_override },
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::SelectFromExhaustToHand => {
                if let Some(Screen::Combat { exhaust_pile, hand, .. }) = find_combat_in(&mut self.screen) {
                    if exhaust_pile.is_empty() {
                        return EffectResult::Continue;
                    }
                    if exhaust_pile.len() == 1 {
                        let card = exhaust_pile.pop().unwrap();
                        hand.push(HandCard { card, cost_override: None });
                        return EffectResult::Continue;
                    }
                    let cards: Vec<(u8, Card)> = exhaust_pile.iter().enumerate()
                        .map(|(i, c)| (i as u8, c.clone())).collect();
                    self.push_screen(Screen::ExhaustSelect { cards });
                    return EffectResult::Paused;
                }
            }
            Effect::FlameBarrier(thorns_damage) => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    for i in crate::screen::monster_turn_order(monsters, turn_order) {
                        let monster = &monsters[i];
                        if monster.state != MonsterState::Alive {
                            continue;
                        }
                        // Only affect monsters that intend to attack (damage >= 0)
                        if let Some(dmg) = monster.damage {
                            if dmg >= 0 {
                                let hit_count = monster.hits;
                                for _ in 0..hit_count {
                                    push_before_turn_barrier(
                                        &mut self.effect_queue,
                                        (Effect::DamageFixed(*thorns_damage), ResolvedTarget::Monster(i as u8)),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Effect::BlockPerAttacker(amount) => {
                if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                    let attackers = monsters.iter()
                        .filter(|m| m.state == MonsterState::Alive && m.damage.is_some_and(|d| d >= 0))
                        .count();
                    for _ in 0..attackers {
                        push_before_turn_barrier(&mut self.effect_queue, (Effect::Block(*amount), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::ForEachInHand { filter, per_card, exhaust_matched } => {
                self.execute_for_each_in_hand(*filter, per_card, *exhaust_matched, 0, target);
            }
            Effect::ForEachInHandWithBonus { filter, per_card, exhaust_matched, bonus } => {
                self.execute_for_each_in_hand(*filter, per_card, *exhaust_matched, *bonus, target);
            }
            Effect::ChooseOne(options) => {
                let choices: Vec<(String, Vec<Effect>)> = options
                    .iter()
                    .map(|(label, effects)| (label.to_string(), effects.to_vec()))
                    .collect();
                self.push_screen(Screen::ChoiceSelect {
                    choices,
                    target_index: match target {
                        ResolvedTarget::Monster(idx) => Some(idx),
                        _ => None,
                    },
                });
                return EffectResult::Paused;
            }
            Effect::ChooseOneWithBonus { options, bonus } => {
                let choices: Vec<(String, Vec<Effect>)> = options
                    .iter()
                    .map(|(label, effects)| {
                        let mapped = effects.iter().map(|e| apply_attack_relic_bonus(e, *bonus)).collect();
                        (label.to_string(), mapped)
                    })
                    .collect();
                self.push_screen(Screen::ChoiceSelect {
                    choices,
                    target_index: match target {
                        ResolvedTarget::Monster(idx) => Some(idx),
                        _ => None,
                    },
                });
                return EffectResult::Paused;
            }
            Effect::ChooseOneForRelic { options, relic_id } => {
                let choices: Vec<(String, Vec<Effect>)> = options
                    .iter()
                    .map(|(label, effects)| {
                        let mapped = effects.iter().map(|e| resolve_relic_target_reason(e, relic_id)).collect();
                        (label.to_string(), mapped)
                    })
                    .collect();
                self.push_screen(Screen::ChoiceSelect {
                    choices,
                    target_index: match target {
                        ResolvedTarget::Monster(idx) => Some(idx),
                        _ => None,
                    },
                });
                return EffectResult::Paused;
            }
            Effect::XCost { per_energy, bonus, card_type, fixed_cost, dont_expend_energy, damage_bonus } => {
                if let Some(spend) = *fixed_cost {
                    // BGXCostCardAction: fixed_cost captured at play time (follow-up copy >
                    // BGConfusionPower > isInAutoplay / SkillsCostZero > isCostModifiedForTurn).
                    let resolved_effects =
                        resolve_xcost_effects(per_energy, spend as i16 + bonus, *damage_bonus);
                    let mut sub_queue = std::collections::VecDeque::new();
                    if let Some(Screen::Combat { player_powers, monsters, .. }) = find_combat_in(&mut self.screen) {
                        play_card_effects(
                            &resolved_effects,
                            target,
                            player_powers,
                            monsters,
                            &mut sub_queue,
                            CardPlayMode::XCostResolution { card_type: *card_type },
                        );
                    }
                    for item in sub_queue.into_iter().rev() {
                        self.effect_queue.push_front(item);
                    }
                    if !*dont_expend_energy && spend > 0 {
                        self.effect_queue.push_front((Effect::SpendEnergy(spend), ResolvedTarget::NoTarget));
                    }
                } else if let Some(Screen::Combat { player_energy, .. }) = self.screen.last() {
                    let max_energy = *player_energy;
                    self.push_screen(Screen::XCostSelect {
                        per_energy: per_energy.to_vec(),
                        bonus: *bonus,
                        card_type: *card_type,
                        target: match target {
                            ResolvedTarget::Monster(idx) => Some(idx),
                            _ => None,
                        },
                        max_energy,
                        damage_bonus: *damage_bonus,
                    });
                    return EffectResult::Paused;
                }
            }
            Effect::ConditionalOnDieRoll { min, max, effects } => {
                if let Some(Screen::Combat { die_roll, .. }) = find_combat_in(&mut self.screen) {
                    let roll = die_roll.expect("ConditionalOnDieRoll used before die was rolled");
                    if roll >= *min && roll <= *max {
                        for effect in effects.iter().rev() {
                            self.effect_queue.push_front((effect.clone(), target));
                        }
                    }
                }
            }
            Effect::DisposeCard { card, exhaust, rebound } => {
                // UseCardAction.update checks `purgeOnUse` (Anger's rebound) before `exhaustCard`,
                // so rebound wins over exhaust (e.g. Havoc playing Anger puts it on top of the
                // draw pile without exhausting it or firing exhaust triggers).
                if *rebound {
                    if let Some(Screen::Combat { draw_pile, .. }) = find_combat_in(&mut self.screen) {
                        draw_pile.push(card.clone());
                    }
                } else if *exhaust {
                    if let Some(Screen::Combat { .. }) = find_combat_in(&mut self.screen) {
                        self.effect_queue.push_front((Effect::ExhaustCard { card: card.clone() }, ResolvedTarget::NoTarget));
                    }
                } else if let Some(Screen::Combat { discard_pile, .. }) = find_combat_in(&mut self.screen) {
                    discard_pile.push(card.clone());
                }
            }
            Effect::ExhaustCard { card } => {
                if let Some(Screen::Combat { exhaust_pile, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    exhaust_card(card.clone(), exhaust_pile, player_powers, &mut self.effect_queue, false);
                }
            }
            Effect::ExhaustEtherealCard { card } => {
                if let Some(Screen::Combat { exhaust_pile, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    exhaust_card(card.clone(), exhaust_pile, player_powers, &mut self.effect_queue, true);
                }
            }
            Effect::TickDownAttackPowers { had_weak, vuln_indices } => {
                if let Some(Screen::Combat { monsters, turn_order, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if *had_weak {
                        apply_power(player_powers, "BGWeakened", -1);
                    }
                    let tick = |monster: &mut crate::types::Monster| {
                        apply_power(&mut monster.powers, "BGVulnerable", -1);
                        if let Some(marker) = power_db::tick_marker("BGVulnerable") {
                            apply_power(&mut monster.powers, marker, i16::MIN as i32);
                        }
                    };
                    // For single-target attacks, only tick the targeted monster.
                    // For AoE (no specific target), tick all snapshotted monsters in turn order.
                    match target {
                        ResolvedTarget::Monster(idx) => {
                            let idx = idx as usize;
                            if idx < monsters.len() && vuln_indices.contains(&idx) {
                                tick(&mut monsters[idx]);
                            }
                        }
                        _ => {
                            for i in crate::screen::monster_turn_order(monsters, turn_order) {
                                if vuln_indices.contains(&i) {
                                    tick(&mut monsters[i]);
                                }
                            }
                        }
                    }
                }
            }
            Effect::AttemptAutoplay { card } => {
                let cost = card_db::lookup(&card.id).map_or(card.cost, |i| i.effective_cost(card.upgraded));
                if let Some(Screen::Combat { hand, player_energy, .. }) = find_combat_in(&mut self.screen) {
                    let in_hand = hand.iter().filter(|hc| hc.card == *card).count();
                    if in_hand > 0 && cost > 0 && *player_energy >= cost as u8 {
                        push_before_turn_barrier(
                            &mut self.effect_queue,
                            (Effect::SpendEnergy(cost as u8), ResolvedTarget::NoTarget),
                        );
                        // NewQueueCardAction.queueContains: not if it is queued already. Equal
                        // cards are interchangeable, so count them.
                        let queued = self.effect_queue.iter().filter(|(e, _)| is_queued_from_hand(e, card)).count();
                        if in_hand > queued {
                            let mode = crate::effects::QueuedCardMode::AutoPlay {
                                exhaust: false,
                                in_hand: true,
                                then: Vec::new(),
                            };
                            self.effect_queue.push_front((
                                Effect::EnqueueQueuedCard { card: card.clone(), mode },
                                ResolvedTarget::NoTarget,
                            ));
                        }
                    }
                }
            }
            Effect::DrawOneCard => {
                let mut drawn_card_type = None;
                if let Some(Screen::Combat { draw_pile, discard_pile, hand, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if power_db::has_modifier(power_db::PowerModifier::PreventDraw, player_powers) {
                        return EffectResult::Continue;
                    }
                    if draw_pile.is_empty() && !discard_pile.is_empty() {
                        // Shuffle first, then retry the draw
                        self.effect_queue.push_front((Effect::DrawOneCard, ResolvedTarget::NoTarget));
                        self.effect_queue.push_front((Effect::ShuffleDiscardIntoDraw, ResolvedTarget::NoTarget));
                        return EffectResult::Continue;
                    }
                    if let Some(card) = draw_pile.pop() {
                        let card_type = card_type_of(&card);
                        // AbstractPlayer.draw: triggerWhenDrawn comes before the powers.
                        if card_db::lookup(&card.id).is_some_and(|i| i.autoplays_when_drawn) {
                            push_autoplay_attempt(&mut self.effect_queue, card.clone());
                        }
                        hand.push(HandCard { card, cost_override: None });

                        if let Some(ct) = card_type {
                            drawn_card_type = Some(ct);
                            let triggered = power_db::collect_triggered_effects(
                                power_db::Trigger::OnDraw { card_type: ct },
                                player_powers,
                                ResolvedTarget::Player,
                            );
                            queue_triggered(&mut self.effect_queue, triggered);
                        }
                    }
                }
                // Fire relic OnDraw triggers via addToTop (BGDuVuDoll.onCardDraw pushes
                // GainTemporaryStrength to top so it resolves immediately after the draw).
                if let Some(ct) = drawn_card_type {
                    for (effect, eff_target) in crate::relic_db::collect_relic_triggered_effects(
                        power_db::Trigger::OnDraw { card_type: ct },
                        &self.relics,
                    ).into_iter().rev() {
                        self.effect_queue.push_front((effect, eff_target));
                    }
                }
            }
            Effect::ShuffleDiscardIntoDraw | Effect::ShuffleDrawPile => {
                let mut red_skull_procs = 0usize;
                if let Some(Screen::Combat { draw_pile, discard_pile, player_powers, relic_states, rng, .. }) = find_combat_in(&mut self.screen) {
                    if matches!(effect, Effect::ShuffleDiscardIntoDraw) {
                        draw_pile.append(discard_pile);
                    }
                    rng.shuffle(draw_pile);

                    let triggered = power_db::collect_triggered_effects(
                        power_db::Trigger::OnShuffle,
                        player_powers,
                        ResolvedTarget::Player,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);

                    // BGRedSkull.onShuffle: first shuffle per combat grants 1 permanent Strength.
                    for (i, relic) in self.relics.iter().enumerate() {
                        if relic.id == "BGRed Skull" {
                            if let Some(state) = relic_states.get_mut(i) {
                                if state.uses_left > 0 {
                                    state.uses_left -= 1;
                                    red_skull_procs += 1;
                                }
                            }
                        }
                    }
                }
                for _ in 0..red_skull_procs {
                    self.effect_queue.push_front((
                        Effect::ApplyPower {
                            target: EffectTarget::Player,
                            power_id: "Strength",
                            amount: 1,
                        },
                        ResolvedTarget::NoTarget,
                    ));
                }
            }
            Effect::DamageFixedAll(amount) | Effect::DamageFixedAllOwnerless(amount) => {
                let kind = match effect {
                    Effect::DamageFixedAllOwnerless(_) => DamageKind::Ownerless,
                    _ => DamageKind::NonAttack,
                };
                let order = match find_combat_in(&mut self.screen) {
                    Some(Screen::Combat { monsters, turn_order, .. }) => {
                        crate::screen::monster_turn_order(monsters, turn_order)
                    }
                    _ => Vec::new(),
                };
                for i in order {
                    let mut result = DamageResult::no_op();
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if i < monsters.len() && monsters[i].state == MonsterState::Alive {
                            result = apply_damage_to_monster(&mut monsters[i], *amount as u16);
                        }
                    }
                    self.handle_monster_damage(i as u8, &result, kind);
                }
            }
            Effect::ZeroHitAttack => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    for i in crate::screen::monster_turn_order(monsters, turn_order) {
                        let is_target = match target {
                            ResolvedTarget::Monster(idx) => idx as usize == i,
                            _ => true,
                        };
                        if is_target && monsters[i].state == MonsterState::Alive {
                            let triggered = power_db::collect_triggered_effects(
                                power_db::Trigger::MonsterOnHit,
                                &monsters[i].powers,
                                ResolvedTarget::Monster(i as u8),
                            );
                            queue_triggered(&mut self.effect_queue, triggered);
                        }
                    }
                }
            }
            Effect::DamageFixedTargetSelect { amount, reason } => {
                if self.push_target_select_or_resolve(reason.clone(), vec![Effect::DamageFixed(*amount)]) {
                    return EffectResult::Paused;
                }
            }
            Effect::ApplyPowerTargetSelect { power_id, amount } => {
                let effects = vec![Effect::ApplyPower {
                    target: EffectTarget::TargetEnemy,
                    power_id,
                    amount: *amount,
                }];
                if self.push_target_select_or_resolve(TargetReason::Pending, effects) {
                    return EffectResult::Paused;
                }
            }
            Effect::ShivTargetSelect => {
                let tick = if let Some(Screen::Combat { player_powers, monsters, .. }) = find_combat_in(&mut self.screen) {
                    make_tick_down_attack_powers_effect(player_powers, monsters)
                } else {
                    return EffectResult::Continue;
                };
                // BGUseShivAction creates a 0-cost ATTACK BGShivSurrogate (+1 from BGWristBlade).
                // UseCardAction.<init> runs ShivOnUseCard (SharpHide + Akabeko addToBot behind any
                // subsequent queued Shivs), while DamageAction and CheckAfterUseCardAction are addToTop.
                let base_dmg = 1 + if self.has_relic("BGWristBlade") { 1 } else { 0 };
                let effects = vec![Effect::ShivOnUseCard, Effect::Damage(base_dmg), tick, Effect::TriggerAfterShiv];
                if self.push_target_select_or_resolve(TargetReason::Pending, effects) {
                    return EffectResult::Paused;
                }
            }
            Effect::ShivOnUseCard => {
                // Vanilla UseCardAction.<init> on BGShivSurrogate (CardType.ATTACK):
                // 1. Monster onUseCard powers (BGSharpHide -> addToBot ThornsToPlayer).
                // 2. Player onUseCard powers (BGAkabekoPower -> addToBot -Strength & Remove("BGAkabeko"),
                //    landing BEHIND any already-queued subsequent Shivs from Ninja Scroll / Cunning Potion).
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerOnPlay { card_type: card_db::CardType::Attack },
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                    if let Some(akabeko) = player_powers.iter().find(|p| p.id == "BGAkabeko") {
                        let amt = akabeko.amount as i16;
                        if amt > 0 {
                            push_before_turn_barrier(
                                &mut self.effect_queue,
                                (
                                    Effect::ApplyPower {
                                        target: EffectTarget::Player,
                                        power_id: "Strength",
                                        amount: -amt,
                                    },
                                    ResolvedTarget::NoTarget,
                                ),
                            );
                        }
                        push_before_turn_barrier(
                            &mut self.effect_queue,
                            (
                                Effect::ApplyPower {
                                    target: EffectTarget::Player,
                                    power_id: "BGAkabeko",
                                    amount: i16::MIN,
                                },
                                ResolvedTarget::NoTarget,
                            ),
                        );
                    }
                }
            }
            Effect::TickDownMonsterAttackPowers { monster_had_weak, player_had_vuln } => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, player_powers, .. }) = find_combat_in(&mut self.screen) {
                        if *monster_had_weak && idx < monsters.len() {
                            apply_power(&mut monsters[idx].powers, "BGWeakened", -1);
                        }
                        if *player_had_vuln {
                            apply_power(player_powers, "BGVulnerable", -1);
                        }
                    }
                }
            }
            Effect::DecayMonsterBlock => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len()
                            && monsters[idx].state == MonsterState::Alive
                            && !power_db::has_modifier(power_db::PowerModifier::PreventBlockDecay, &monsters[idx].powers)
                        {
                            monsters[idx].block = 0;
                        }
                    }
                }
            }
            Effect::MonsterEscape => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() {
                            monsters[idx].state = MonsterState::Dead;
                        }
                    }
                }
            }
            Effect::StealGold(amount) => {
                self.gold = self.gold.saturating_sub(*amount);
            }
            Effect::SpawnMonster { id, hp, x } => {
                self.spawn_monster_in_combat(id, *hp, *x);
            }
            Effect::SummonIntoFreeSlots { id, hp, slots, max } => {
                let mut spawned = 0u8;
                for &slot_x in *slots {
                    if spawned >= *max {
                        break;
                    }
                    let occupied = match find_combat_in(&mut self.screen) {
                        Some(Screen::Combat { monsters, .. }) => monsters
                            .iter()
                            .any(|m| m.state == MonsterState::Alive && m.x == Some(slot_x)),
                        _ => true,
                    };
                    if !occupied {
                        self.spawn_monster_in_combat(id, *hp, Some(slot_x));
                        spawned += 1;
                    }
                }
            }
            Effect::RallyPoolSlots { pool, slots, initial } => {
                let to_spawn: Vec<(&'static str, u16, i16)> = if let Some(Screen::Combat {
                    monsters, turn_order, rng, ..
                }) = find_combat_in(&mut self.screen) {
                    if *initial {
                        // Draw `slots.len()` distinct entries without replacement from `pool`.
                        let mut pool_indices: Vec<usize> = (0..pool.len()).collect();
                        rng.shuffle(&mut pool_indices);
                        slots
                            .iter()
                            .enumerate()
                            .filter_map(|(i, &slot_x)| {
                                pool_indices.get(i).map(|&pick| {
                                    let (id, hp) = pool[pick];
                                    (id, hp, slot_x)
                                })
                            })
                            .collect()
                    } else {
                        // Match `BGSpawnTwoGremlinsForGremlinLeaderAction`:
                        // 1. Check every slot `i` against `turn_order[i]` (dead monsters included)
                        //    BEFORE spawning any of them.
                        // 2. Slot `i`'s type is that of any monster that has stood at `slots[i]`
                        //    (falling back to a random pool draw if `x` was absent in live JSON).
                        let order = crate::screen::monster_turn_order(monsters, turn_order);
                        let mut pending = Vec::new();
                        for (i, &slot_x) in slots.iter().enumerate() {
                            let is_empty = i >= order.len()
                                || monsters[order[i]].state != MonsterState::Alive;
                            if is_empty {
                                let chosen = monsters
                                    .iter()
                                    .find(|m| m.x == Some(slot_x))
                                    .and_then(|m| {
                                        pool.iter()
                                            .copied()
                                            .find(|&(pid, _)| pid == m.id.as_str())
                                    })
                                    .or_else(|| {
                                        if pool.is_empty() {
                                            None
                                        } else {
                                            let pick = rng.gen_range(pool.len() as u64) as usize;
                                            Some(pool[pick])
                                        }
                                    });
                                if let Some((id, hp)) = chosen {
                                    pending.push((id, hp, slot_x));
                                }
                            }
                        }
                        pending
                    }
                } else {
                    Vec::new()
                };
                // `BGSpawnTwoGremlinsForGremlinLeaderAction.update` queues spawns via `addToTop`,
                // so later slots are inserted before earlier slots.
                for (id, hp, slot_x) in to_spawn.into_iter().rev() {
                    self.spawn_monster_in_combat(id, hp, Some(slot_x));
                }
            }
            Effect::RollDie => {
                let mut rolled = None;
                let mut die_select = Vec::new();
                if let Some(Screen::Combat {
                    die_roll, initial_die_roll, die_locked, rng, monsters, turn_order, turn, ..
                }) = find_combat_in(&mut self.screen)
                {
                    let roll = rng.roll_die(6);
                    *die_roll = Some(roll);
                    *initial_die_roll = Some(roll);
                    *die_locked = false;
                    die_select = set_die_roll_moves(monsters, turn_order, roll, *turn);
                    rolled = Some(roll);
                }
                if let Some(roll) = rolled {
                    // TheDie.roll(): immediately queue lock-in if no die modifier is available.
                    if !self.has_any_die_modifier_available() {
                        self.effect_queue.push_front((
                            Effect::LockInDieRoll { roll, forced: false },
                            ResolvedTarget::NoTarget,
                        ));
                    }
                }
                // BGSnecko.dieMove uses addToTop, resolving before BGLockInRollAction.
                for item in die_select.into_iter().rev() {
                    self.effect_queue.push_front(item);
                }
            }
            Effect::RerollMonsterDie => {
                let mut die_select = Vec::new();
                if let Some(Screen::Combat { die_roll, rng, monsters, turn_order, turn, .. }) =
                    find_combat_in(&mut self.screen)
                {
                    // TheDie.monsterRoll only: initialRoll and finalRelicRoll stay.
                    let roll = rng.roll_die(6);
                    *die_roll = Some(roll);
                    die_select = set_die_roll_moves(monsters, turn_order, roll, *turn);
                }
                for item in die_select.into_iter().rev() {
                    self.effect_queue.push_front(item);
                }
            }
            Effect::RerollDie => {
                let chip_idx = self.relics.iter().position(|r| r.id == "BGGambling Chip");
                if let Some(idx) = chip_idx {
                    if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                        if let Some(st) = relic_states.get_mut(idx) {
                            st.uses_left = 0;
                        }
                    }
                }
                self.effect_queue.push_front((Effect::RollDie, ResolvedTarget::NoTarget));
            }
            Effect::LockInDieRoll { roll, forced } => {
                let mut die_select = Vec::new();
                let (already_locked, initial) = if let Some(Screen::Combat {
                    die_locked, die_roll, initial_die_roll, monsters, turn_order, turn, ..
                }) = find_combat_in(&mut self.screen)
                {
                    if *die_locked {
                        (true, *roll)
                    } else {
                        let initial = initial_die_roll.or(*die_roll).unwrap_or(*roll);
                        if *die_roll != Some(*roll) {
                            *die_roll = Some(*roll);
                            die_select = set_die_roll_moves(monsters, turn_order, *roll, *turn);
                        }
                        *die_locked = true;
                        (false, initial)
                    }
                } else {
                    (true, *roll)
                };
                if already_locked {
                    return EffectResult::Continue;
                }

                // Exact mod consumption logic (BGTheDieRelic.lockRollAndActivateDieRelics):
                // Abacus/Toolbox are checked by ownership & target face (without checking
                // `available`), so a spent Abacus/Toolbox still sets relic_was_used = true
                // and prevents Gambler's Brew from being consumed on initial +/- 1.
                let abacus_face = (initial % 6) + 1;
                let toolbox_face = if initial == 1 { 6 } else { initial - 1 };
                let mut relic_was_used = false;
                if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                    for (i, relic) in self.relics.iter().enumerate() {
                        if relic.id == "BGTheAbacus" && *roll == abacus_face {
                            if let Some(st) = relic_states.get_mut(i) {
                                st.uses_left = 0;
                            }
                            relic_was_used = true;
                        }
                        if relic.id == "BGToolbox" && *roll == toolbox_face {
                            if let Some(st) = relic_states.get_mut(i) {
                                st.uses_left = 0;
                            }
                            relic_was_used = true;
                        }
                    }
                }
                let mut to_front: Vec<(Effect, ResolvedTarget)> = Vec::new();
                if *roll != initial && !relic_was_used {
                    if let Some(slot) = self.potions.iter().position(|p| {
                        p.as_ref().is_some_and(|p| p.id == "BoardGame:BGGamblersBrew")
                    }) {
                        to_front.push((Effect::ConsumePotionSlot(slot as u8), ResolvedTarget::NoTarget));
                    }
                }

                // Fire all owned DieControlledRelics in relic-bar order.
                for relic in &self.relics {
                    if let Some(info) = crate::relic_db::lookup(&relic.id) {
                        if let Some(spec) = &info.die_ability {
                            if let Some((grant_faces, power_id)) = spec.power_grant {
                                if grant_faces.contains(roll) {
                                    if *forced {
                                        // onInitialApplication when forceLockInRoll is true:
                                        // immediately resolves to onRemove() fallback.
                                        if power_id == "BGTriggerAnyDieAbilityPower"
                                            && self.has_relic("BoardGame:BGTheDieRelic")
                                        {
                                            to_front.push((Effect::Block(1), ResolvedTarget::NoTarget));
                                        } else if power_id == "BGTrigger2DieAbilityPower"
                                            && self.has_relic("BGNilry's Codex")
                                        {
                                            to_front.push((Effect::Draw(1), ResolvedTarget::NoTarget));
                                        }
                                        // BGTriggerCharonsAshesPower has no fallback on forced lock.
                                    } else {
                                        to_front.push((
                                            Effect::ApplyPower {
                                                target: EffectTarget::Player,
                                                power_id,
                                                amount: 1,
                                            },
                                            ResolvedTarget::NoTarget,
                                        ));
                                    }
                                }
                            }
                            for rule in spec.face_rules {
                                if rule.faces.contains(roll) {
                                    for eff in rule.effects {
                                        to_front.push((resolve_relic_target_reason(eff, &relic.id), ResolvedTarget::NoTarget));
                                    }
                                }
                            }
                        }
                    }
                }

                for item in to_front.into_iter().rev() {
                    self.effect_queue.push_front(item);
                }
                // Die-select effects from changing the die (TheDie.tentativeRoll -> DieMoveAction)
                // resolve before die-relic activation (BGLockInRollAction).
                for item in die_select.into_iter().rev() {
                    self.effect_queue.push_front(item);
                }
            }
            Effect::ActivateDieRelic { relic_index } => {
                let idx = *relic_index as usize;
                let Some(relic_id) = self.relics.get(idx).map(|r| r.id.clone()) else {
                    return EffectResult::Continue;
                };
                if let Some(info) = crate::relic_db::lookup(&relic_id) {
                    if let Some(spec) = &info.die_ability {
                        // Exact mod priority:
                        // 1. BGCharonsAshes.onRightClick checks BGTriggerCharonsAshesPower first.
                        // 2. BGActivateDieAbilityAction checks BGTrigger2DieAbilityPower before
                        //    BGTriggerAnyDieAbilityPower for NilrysCodexCompatible relics.
                        // 3. BGActivateDieAbilityAction checks BGTriggerAnyDieAbilityPower.
                        let chosen_effects: Option<&'static [Effect]> =
                            if let Some(Screen::Combat { hand, player_powers, .. }) = find_combat_in(&mut self.screen) {
                                let hand_empty = hand.is_empty();
                                if relic_id == "BGCharonsAshes" {
                                    if let Some(pos) = player_powers.iter().position(|p| p.id == "BGTriggerCharonsAshesPower") {
                                        player_powers.remove(pos);
                                        if hand_empty { None } else { Some(spec.wildcard_effects) }
                                    } else if let Some(pos) = player_powers.iter().position(|p| p.id == "BGTrigger2DieAbilityPower") {
                                        player_powers.remove(pos);
                                        if hand_empty { None } else { Some(spec.nilrys_effects) }
                                    } else if let Some(pos) = player_powers.iter().position(|p| p.id == "BGTriggerAnyDieAbilityPower") {
                                        player_powers.remove(pos);
                                        if hand_empty { None } else { Some(spec.wildcard_effects) }
                                    } else {
                                        None
                                    }
                                } else if spec.is_nilrys_compatible()
                                    && player_powers.iter().any(|p| p.id == "BGTrigger2DieAbilityPower")
                                {
                                    let pos = player_powers.iter().position(|p| p.id == "BGTrigger2DieAbilityPower").unwrap();
                                    player_powers.remove(pos);
                                    Some(spec.nilrys_effects)
                                } else if !spec.cannot_copy
                                    && player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower")
                                {
                                    let pos = player_powers.iter().position(|p| p.id == "BGTriggerAnyDieAbilityPower").unwrap();
                                    player_powers.remove(pos);
                                    Some(spec.wildcard_effects)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                        if let Some(effects) = chosen_effects {
                            for eff in effects.iter().rev() {
                                self.effect_queue.push_front((
                                    resolve_relic_target_reason(eff, &relic_id),
                                    ResolvedTarget::NoTarget,
                                ));
                            }
                        }
                    }
                }
            }
            Effect::RemoveTriggerDiePower { power_id, activate_fallback } => {
                let mut removed = false;
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(pos) = player_powers.iter().position(|p| p.id == *power_id) {
                        player_powers.remove(pos);
                        removed = true;
                    }
                }
                if removed && *activate_fallback {
                    if *power_id == "BGTriggerAnyDieAbilityPower" && self.has_relic("BoardGame:BGTheDieRelic") {
                        self.effect_queue.push_front((Effect::Block(1), ResolvedTarget::NoTarget));
                    } else if *power_id == "BGTrigger2DieAbilityPower" && self.has_relic("BGNilry's Codex") {
                        self.effect_queue.push_front((Effect::Draw(1), ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::EndPlayerTurn => {
                // Mod end-of-turn order (GameActionManager.callEndOfTurnActions -> AbstractRoom.endTurn):
                // 1. Relics onPlayerEndTurn (BGOrichalcum, BGMummified Hand reset, BGTheDieRelic force-lock).
                // 2. Powers atEndOfTurnPreEndTurnCards (Metallicize).
                // 3. In-hand cards triggerOnEndOfTurnForPlayingCard (Burn, Decay, Doubt, Shame, Pain)
                //    evaluated against the hand BEFORE any forced-lock or EOT power draws execute.
                //    They go into the card queue, so each is played once nothing else is waiting.
                // Once all that is done, TriggerEndOfTurnPowers runs the powers' atEndOfTurn.
                let mut pending_force_lock: Option<u8> = None;
                let mut in_hand_eot: Vec<Effect> = Vec::new();
                if let Some(Screen::Combat { hand, die_locked, die_roll, relic_states, .. }) = find_combat_in(&mut self.screen) {
                    for rs in relic_states.iter_mut() {
                        rs.played_power_this_turn = false;
                    }
                    if !*die_locked {
                        pending_force_lock = *die_roll;
                    }
                    let hand_size = hand.len();
                    for hc in hand.iter() {
                        let info = card_db::lookup(&hc.card.id);
                        if let Some(effects) = info.and_then(|i| i.on_end_of_turn_in_hand) {
                            let max_hand = info.and_then(|i| i.end_of_turn_max_hand);
                            let happens = max_hand.is_none_or(|m| hand_size <= m as usize);
                            in_hand_eot.push(Effect::PlayEndOfTurnCard {
                                card: hc.card.clone(),
                                effects: if happens { effects } else { &[] },
                            });
                        }
                    }
                }

                // 1a. End-of-turn relic triggers (BGOrichalcum runs before Metallicize / force-lock).
                for (effect, target) in crate::relic_db::collect_relic_triggered_effects(
                    power_db::Trigger::PlayerEndOfTurn, &self.relics,
                ) {
                    push_before_turn_barrier(&mut self.effect_queue, (effect, target));
                }
                // 1b. BGTheDieRelic.onPlayerEndTurn force-lock (queued after Orichalcum; any draws
                //     resolve after the in-hand EOT snapshot above).
                if let Some(roll) = pending_force_lock {
                    push_before_turn_barrier(
                        &mut self.effect_queue,
                        (Effect::LockInDieRoll { roll, forced: true }, ResolvedTarget::NoTarget),
                    );
                }
                // 2. Pre-card power triggers (Metallicize, Panache, The Bomb). They check the
                //    hand here, before any of the effects queued above run.
                if let Some(Screen::Combat { player_powers, monsters, turn_order, hand, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects_with_hand(
                        power_db::Trigger::PlayerEndOfTurnPreCards,
                        player_powers,
                        monsters,
                        turn_order,
                        Some(hand.is_empty()),
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                }
                // 3. Snapshotted in-hand end-of-turn cards (Burn, Decay, Doubt, Shame, Pain).
                for item in in_hand_eot {
                    push_to_card_queue(&mut self.effect_queue, (item, ResolvedTarget::Player));
                }
            }
            Effect::PlayEndOfTurnCard { card, effects } => {
                // GameActionManager.getNextAction -> AbstractPlayer.useCard with
                // `dontTriggerOnUseCard`: no play triggers, and the card leaves the hand for the
                // discard pile once its effect is done.
                take_from_hand(&mut self.screen, card);
                let dispose = Effect::DisposeCard { card: card.clone(), exhaust: false, rebound: false };
                self.effect_queue.push_front((dispose, ResolvedTarget::NoTarget));
                for effect in effects.iter().rev() {
                    self.effect_queue.push_front((effect.clone(), target));
                }
            }
            Effect::TriggerEndOfTurnPowers => {
                // AbstractRoom.endTurn -> applyEndOfTurnTriggers (wildcard fallbacks like Nilry's
                // Draw 1, LoseStrength, No Draw, etc.).
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerEndOfTurn,
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                }
            }
            Effect::DiscardHandAtEndOfTurn => {
                // BGOneTurnRetainCardPower.atEndOfTurn(true): if active, remove power and
                // open RetainCardsAction for cards that can actually benefit from retaining
                // (excluding Ethereal cards, which always exhaust, and inherently-retaining cards).
                let mut retain_candidates: Vec<(u8, Card)> = Vec::new();
                if let Some(Screen::Combat { hand, player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(pos) = player_powers.iter().position(|p| p.id == "BGOneTurnRetain Cards") {
                        player_powers.remove(pos);
                        for (i, hc) in hand.iter().enumerate() {
                            let info = card_db::lookup(&hc.card.id);
                            let is_ethereal = info
                                .map(|inf| inf.is_ethereal(hc.card.upgraded))
                                .unwrap_or(false);
                            let innate_retain = info.is_some_and(|inf| inf.is_retained(hc.card.upgraded));
                            if !is_ethereal && !innate_retain {
                                retain_candidates.push((i as u8, hc.card.clone()));
                            }
                        }
                    }
                }
                if !retain_candidates.is_empty() {
                    let max_cards = retain_candidates.len() as u8;
                    self.push_screen(Screen::HandSelect {
                        min_cards: 0,
                        max_cards,
                        cards: retain_candidates,
                        picked_indices: vec![],
                        action: HandSelectAction::Retain,
                    });
                    return EffectResult::Paused;
                } else {
                    self.discard_hand_at_end_of_turn(&[]);
                }
            }
            Effect::DiscardUnretainedHand(retained_indices) => {
                self.discard_hand_at_end_of_turn(retained_indices);
            }
            Effect::ActivateCombatRelic { relic_index } => {
                let idx = *relic_index as usize;
                let Some(relic_id) = self.relics.get(idx).map(|r| r.id.clone()) else {
                    return EffectResult::Continue;
                };
                let consumed = if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(rs) = relic_states.get_mut(idx) {
                        if rs.uses_left > 0 {
                            rs.uses_left -= 1;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !consumed {
                    return EffectResult::Continue;
                }
                let mut to_front: Vec<Effect> = match relic_id.as_str() {
                    "BGAkabeko" => vec![Effect::ApplyAkabeko],
                    "BGBlue Candle" => vec![Effect::SelectFromHand {
                        min: 1,
                        max: 2,
                        action: HandSelectAction::Exhaust,
                    }],
                    "BGCalipers" => vec![Effect::ApplyPower {
                        target: EffectTarget::Player,
                        power_id: "Blur",
                        amount: 1,
                    }],
                    "BGCentennialPuzzle" => vec![Effect::Draw(3)],
                    "BGDead Branch" => vec![Effect::DrawPerExhausted],
                    "BGGoldenEye" => vec![Effect::Scry(3)],
                    "BGHolyWater" => vec![Effect::GainEnergy(1)],
                    "BGMummified Hand" => vec![Effect::GainEnergy(2)],
                    "BGNinjaScroll" => vec![Effect::ShivTargetSelect, Effect::ShivTargetSelect],
                    "BGRunic Pyramid" => vec![Effect::ApplyPower {
                        target: EffectTarget::Player,
                        power_id: "BGOneTurnRetain Cards",
                        amount: 1,
                    }],
                    "BGSelf Forming Clay" => vec![Effect::Block(3)],
                    "BGTheCourier" => {
                        // BGTheCourier.onRightClick: force-locks the combat die roll FIRST
                        // before opening Courier's Potion-vs-Relic choice.
                        let mut v = Vec::new();
                        if let Some(Screen::Combat { die_locked, die_roll, .. }) = self.active_combat() {
                            if !*die_locked {
                                if let Some(roll) = *die_roll {
                                    v.push(Effect::LockInDieRoll { roll, forced: true });
                                }
                            }
                        }
                        v.push(Effect::OpenCourierChoice);
                        v
                    }
                    _ => vec![],
                };
                for eff in to_front.drain(..).rev() {
                    self.effect_queue.push_front((eff, ResolvedTarget::NoTarget));
                }
            }
            Effect::ApplyAkabeko => {
                // BGAkabekoPower.onInitialApplication + CheckAkabekoStrengthCapAction:
                // grants +1 real Strength if below MAX_STRENGTH (8) and records the actual
                // gain in BGAkabeko.amount.
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    let before = player_powers.iter().find(|p| p.id == "Strength")
                        .map(|p| p.amount).unwrap_or(0);
                    if before < MAX_STRENGTH {
                        apply_power(player_powers, "Strength", 1);
                        apply_power(player_powers, "BGAkabeko", 1);
                    }
                }
            }
            Effect::ConsumeAkabeko => {
                // BGAkabekoPower.onUseCard (ATTACK): remove recorded Strength and BGAkabeko power.
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    if let Some(pos) = player_powers.iter().position(|p| p.id == "BGAkabeko") {
                        let amount = player_powers.remove(pos).amount;
                        if amount > 0 {
                            apply_power(player_powers, "Strength", -amount);
                        }
                    }
                }
            }
            Effect::DrawPerExhausted => {
                let count = if let Some(Screen::Combat { exhaust_pile, .. }) = find_combat_in(&mut self.screen) {
                    exhaust_pile.len().min(u8::MAX as usize) as u8
                } else {
                    0
                };
                if count > 0 {
                    self.effect_queue.push_front((Effect::Draw(count), ResolvedTarget::NoTarget));
                }
            }
            Effect::MarkPowerPlayedThisTurn => {
                if let Some(Screen::Combat { relic_states, .. }) = find_combat_in(&mut self.screen) {
                    for (i, relic) in self.relics.iter().enumerate() {
                        if relic.id == "BGMummified Hand" {
                            if let Some(rs) = relic_states.get_mut(i) {
                                if rs.uses_left > 0 {
                                    rs.played_power_this_turn = true;
                                }
                            }
                        }
                    }
                }
            }
            Effect::RunMonsterTurns => {
                self.queue_monster_turns();
            }
            Effect::StartPlayerTurn => {
                let mut lantern_triggers: usize = 0;
                if let Some(Screen::Combat { turn, took_damage_this_turn, relic_states, used_powers, .. }) = find_combat_in(&mut self.screen) {
                    *took_damage_this_turn = false;
                    used_powers.clear();
                    *turn += 1;
                    // BGLantern bought mid-combat starts with firstTurn = true and triggers +1 Energy
                    // on the next atTurnStart().
                    for (r, rs) in self.relics.iter().zip(relic_states.iter_mut()) {
                        if r.id == "BGLantern" && rs.lantern_ready {
                            rs.lantern_ready = false;
                            lantern_triggers += 1;
                        }
                    }
                }

                push_before_turn_barrier(&mut self.effect_queue, (Effect::DecayPlayerBlock, ResolvedTarget::NoTarget));
                push_before_turn_barrier(&mut self.effect_queue, (Effect::RechargeEnergy, ResolvedTarget::NoTarget));
                for _ in 0..lantern_triggers {
                    push_before_turn_barrier(&mut self.effect_queue, (Effect::GainEnergy(1), ResolvedTarget::NoTarget));
                }

                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerStartOfTurn,
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                }

                let base_draw = self.player_turn_draw();
                push_before_turn_barrier(&mut self.effect_queue, (Effect::Draw(base_draw), ResolvedTarget::NoTarget));
                push_before_turn_barrier(&mut self.effect_queue, (Effect::RollDie, ResolvedTarget::NoTarget));
            }
            Effect::ConsumePotionSlot(slot) => {
                let idx = *slot as usize;
                if idx < self.potions.len() {
                    self.potions[idx] = None;
                }
            }
            Effect::FairyRevive(slot) => {
                let idx = *slot as usize;
                if idx < self.potions.len() {
                    self.potions[idx] = None;
                }
                self.hp = 2u16.min(self.max_hp);
            }
            Effect::ConfirmDieRoll => {
                let current_roll = if let Some(Screen::Combat { die_roll, .. }) = find_combat_in(&mut self.screen) {
                    die_roll.unwrap_or(1)
                } else {
                    1
                };
                let choices: Vec<(String, Vec<Effect>)> = (1..=6u8).map(|n| {
                    if n == current_roll {
                        (format!("Keep {}", n), vec![])
                    } else {
                        (format!("Change to {}", n), vec![Effect::SetDieRoll(n)])
                    }
                }).collect();
                self.push_screen(Screen::ChoiceSelect {
                    choices,
                    target_index: None,
                });
                return EffectResult::Paused;
            }
            Effect::SetDieRoll(value) => {
                let mut die_select = Vec::new();
                if let Some(Screen::Combat { die_roll, monsters, turn_order, turn, .. }) = find_combat_in(&mut self.screen) {
                    *die_roll = Some(*value);
                    die_select = set_die_roll_moves(monsters, turn_order, *value, *turn);
                }
                for item in die_select.into_iter().rev() {
                    self.effect_queue.push_front(item);
                }
                // Consume the Gambler's Brew
                if let Some(slot) = self.potions.iter().position(|p| {
                    p.as_ref().map_or(false, |p| p.id == "BoardGame:BGGamblersBrew")
                }) {
                    self.potions[slot] = None;
                }
            }
            Effect::FillPotionSlots => {
                let empty_slots = self.potions.iter().filter(|p| p.is_none()).count();
                let mut drawn = Vec::new();
                if let Some(pools) = &mut self.reward_pools {
                    for _ in 0..empty_slots {
                        if let Some(id) = pools.potion_deck.draw() {
                            drawn.push(Potion { id: id.clone(), name: id });
                        }
                    }
                }
                for potion in drawn.into_iter().rev() {
                    self.effect_queue.push_front((Effect::GainPotion(potion), ResolvedTarget::NoTarget));
                }
            }
            Effect::TriggerPlayerOnPlayAny => {
                if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_triggered_effects(
                        power_db::Trigger::PlayerOnPlayAny,
                        player_powers,
                        ResolvedTarget::Player,
                    );
                    // Runs synchronously inside AbstractPlayer.useCard (triggerOnOtherCardPlayed)
                    // BEFORE the card's own queued effects.
                    for entry in triggered.back.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                    for entry in triggered.front.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                }
            }
            Effect::TriggerPlayerOnPlay { card_type } => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerOnPlay { card_type: *card_type },
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    // UseCardAction.<init>: `onUseCard` runs before the card's effects execute;
                    // `addToBot` effects (e.g. SharpHidePower, BGCuriosityPower) land after
                    // the card's own effects and BEFORE `UseCardAction.update` (Weak/Vuln
                    // tick-down, `onAfterUseCard`, `onAfterCompletelyResolveCard`, card disposal).
                    for entry in triggered.back {
                        push_before_use_card_finish(&mut self.effect_queue, entry);
                    }
                    for entry in triggered.front.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                }
            }
            Effect::TriggerPlayerAfterPlay => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let collect = |trigger| power_db::collect_all_triggered_effects(trigger, player_powers, monsters, turn_order);
                    let mut triggered = collect(power_db::Trigger::PlayerAfterPlay);
                    let real_card = collect(power_db::Trigger::PlayerAfterPlayRealCard);
                    triggered.back.extend(real_card.back);
                    triggered.front.extend(real_card.front);
                    // Runs in UseCardAction.update() immediately after this card/copy's effects
                    // (before any repeated copy or DisposeCard).
                    for entry in triggered.back.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                    for entry in triggered.front.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                }
            }
            Effect::TriggerAfterShiv => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerAfterPlay,
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    // `addToBot` effects wait for the other Shivs of the same relic or potion.
                    queue_triggered(&mut self.effect_queue, triggered);
                }
            }
            Effect::TriggerPlayerAfterResolve { card_type } => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerAfterResolve { card_type: *card_type },
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    // BGAngerPower.AfterCompletelyResolveCardPatch: runs in UseCardAction.update()
                    // after `if (purgeOnUse) return;`, once per card (never on purged repeat copies).
                    for entry in triggered.back.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                    for entry in triggered.front.into_iter().rev() {
                        self.effect_queue.push_front(entry);
                    }
                }
            }
            Effect::ScheduleFollowUp { card, mode } => {
                if self.schedule_queued_card(card.clone(), mode.clone()) {
                    return EffectResult::Paused;
                }
            }
            Effect::EnqueueQueuedCard { card, mode } => {
                // NewQueueCardAction -> CardQueueItem constructor (BGAboutToUseCard.Patch2):
                // consume a repeat power for AutoPlay cards (FollowUp has ignoreFurtherCopies = true),
                // then append PlayQueuedCard to the card-queue zone (behind all pending actions,
                // ahead of turn-phase barriers).
                let mut mode = mode.clone();
                let is_repeated = if !matches!(mode, crate::effects::QueuedCardMode::FollowUp { .. }) {
                    let card_type = card_db::lookup(&card.id)
                        .map(|i| i.card_type)
                        .unwrap_or(card_db::CardType::Skill);
                    if let Some(Screen::Combat { player_powers, .. }) = find_combat_in(&mut self.screen) {
                        consume_repeat_power(card_type, player_powers)
                    } else {
                        false
                    }
                } else {
                    false
                };
                if let crate::effects::QueuedCardMode::AutoPlay { in_hand, then, .. } = &mut mode {
                    // BGAboutToUseCard.Patch2 runs for every queued card: `isInAutoplay`, which
                    // would stop it, is only set later (GameActionManager.getNextAction). The
                    // original of a repeated card comes right after its copy, which did this.
                    for effect in self.about_to_use_card_effects().into_iter().rev() {
                        self.effect_queue.push_front((effect, ResolvedTarget::NoTarget));
                    }
                    if is_repeated {
                        // BGDoubleAttackPower.swapOutQueueCard: the original leaves the hand as
                        // soon as its copy is queued. The copy's followUpCardChain is only the
                        // original, whose own chain is then replaced by what is left of the
                        // copy's: nothing. The cards that should have come next are not played
                        // and stay in hand.
                        take_from_hand(&mut self.screen, card);
                        *in_hand = false;
                        then.clear();
                    }
                }
                push_to_card_queue(
                    &mut self.effect_queue,
                    (
                        Effect::PlayQueuedCard {
                            card: card.clone(),
                            mode,
                            is_repeated,
                        },
                        target,
                    ),
                );
            }
            Effect::PlayQueuedCard { card, mode, is_repeated } => {
                // GameActionManager.getNextAction reads cardQueue once `actions` is empty:
                // check `canUse` against current state (Item B), then either build effects
                // onto the front of the queue or skip effects/triggers and dispose of the card.
                let info = card_db::lookup(&card.id);
                let card_type = info.map(|i| i.card_type).unwrap_or(card_db::CardType::Skill);
                // AbstractPlayer.useCard removes the card from the hand before anything it queues
                // runs. If an earlier card moved it elsewhere, it is played all the same.
                if let crate::effects::QueuedCardMode::AutoPlay { in_hand: true, .. } = mode {
                    take_from_hand(&mut self.screen, card);
                }
                // The next card of the chain is queued behind this one's effects and disposal
                // (AbstractBGCard.FollowUpCardChainPatch), or before its disposal if it can't be
                // played (BGDistilledChaos.DiscardUnplayableAutoplayCardPatch).
                let next_in_chain = match mode {
                    crate::effects::QueuedCardMode::AutoPlay { exhaust, then, .. } => {
                        then.split_first().map(|(next, rest)| Effect::ScheduleFollowUp {
                            card: next.clone(),
                            mode: crate::effects::QueuedCardMode::AutoPlay {
                                exhaust: *exhaust,
                                in_hand: true,
                                then: rest.to_vec(),
                            },
                        })
                    }
                    _ => None,
                };
                let (cost_for_turn, cost_override, base_exhaust, is_autoplay, followup_xcost) = match mode {
                    crate::effects::QueuedCardMode::AutoPlay { exhaust, .. } => {
                        let cft = info.map_or(card.cost, |i| i.effective_cost(card.upgraded));
                        let ex = *exhaust || info.map_or(false, |i| i.does_exhaust(card.upgraded));
                        (cft, None, ex, true, None)
                    }
                    crate::effects::QueuedCardMode::FollowUp {
                        cost_for_turn,
                        cost_override,
                        exhaust,
                        xcost_energy,
                    } => (*cost_for_turn, *cost_override, *exhaust, false, *xcost_energy),
                };

                let playable = if let Some(Screen::Combat {
                    hand, monsters, draw_pile, player_powers, player_energy, ..
                }) = find_combat_in(&mut self.screen)
                {
                    can_use_card(
                        card,
                        cost_override,
                        target,
                        hand,
                        monsters,
                        draw_pile,
                        player_powers,
                        *player_energy,
                        true,
                    )
                } else {
                    false
                };

                if playable {
                    // Havoc, Distilled Chaos, and FollowUpCardChain all use NewQueueCardAction(..., true),
                    // which does not set freeToPlayOnce, but getNextAction sets it for a card that
                    // is free to play, so BGWristBlade counts an attack made free by Madness.
                    let powers = match find_combat_in(&mut self.screen) {
                        Some(Screen::Combat { player_powers, .. }) => player_powers.as_slice(),
                        _ => &[],
                    };
                    let free = power_db::is_free_to_play(card_type, powers);
                    let attack_bonus = attack_relic_bonus(&self.relics, card, cost_for_turn, free);
                    let modified_effects = info
                        .map(|i| modified_card_effects(i, card, attack_bonus, powers))
                        .unwrap_or_default();
                    let rebound = info.map_or(false, |i| i.rebound);
                    let mut sub_queue = std::collections::VecDeque::new();
                    let relics_ref = &self.relics;
                    if let Some(Screen::Combat { player_powers, monsters, hand, .. }) = find_combat_in(&mut self.screen) {
                        let ctx = CardPlayContext {
                            card,
                            card_type,
                            cost_for_turn,
                            cost_override,
                            base_exhaust,
                            rebound,
                            relics: relics_ref,
                            other_hand_empty: hand.is_empty(),
                        };
                        play_card_effects(
                            &modified_effects,
                            target,
                            player_powers,
                            monsters,
                            &mut sub_queue,
                            CardPlayMode::Queued {
                                ctx,
                                is_autoplay,
                                is_repeated: *is_repeated,
                                followup_xcost,
                            },
                        );
                    }
                    if let Some(next) = next_in_chain {
                        sub_queue.push_back((next, ResolvedTarget::NoTarget));
                    }
                    for item in sub_queue.into_iter().rev() {
                        self.effect_queue.push_front(item);
                    }
                } else {
                    // `canUse == false` in autoplay (`dontTriggerOnUseCard = true`):
                    // no card effects and no onUseCard / onAfterUseCard / onAfterCardPlayed
                    // triggers. A purged copy 1 still schedules its follow-up; an original card
                    // is still disposed of (exhausted if Havoc or innate exhaust, else discarded;
                    // rebound is false because card.use() never ran).
                    if *is_repeated {
                        self.effect_queue.push_front((
                            Effect::ScheduleFollowUp {
                                card: card.clone(),
                                mode: crate::effects::QueuedCardMode::FollowUp {
                                    cost_for_turn,
                                    cost_override,
                                    exhaust: base_exhaust,
                                    xcost_energy: followup_xcost.or(if is_autoplay { Some(0) } else { None }),
                                },
                            },
                            ResolvedTarget::NoTarget,
                        ));
                    } else if card_type != card_db::CardType::Power {
                        // A Power vanishes even unplayed (UseCardAction.update -> empower).
                        self.effect_queue.push_front((
                            Effect::DisposeCard {
                                card: card.clone(),
                                exhaust: base_exhaust,
                                rebound: false,
                            },
                            ResolvedTarget::NoTarget,
                        ));
                    }
                    if let Some(next) = next_in_chain {
                        self.effect_queue.push_front((next, ResolvedTarget::NoTarget));
                    }
                }
            }
            Effect::EndOfRound => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::EndOfRound,
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                    // BGDarkling.applyEndOfTurnPowersPatch: a postfix, so after the powers'.
                    for i in crate::screen::monster_turn_order(monsters, turn_order) {
                        if monsters[i].state != MonsterState::HalfDead {
                            continue;
                        }
                        let effects = monster_db::lookup(&monsters[i].id).map_or(&[][..], |m| m.half_dead_end_of_round);
                        for effect in effects {
                            push_before_turn_barrier(
                                &mut self.effect_queue,
                                (effect.clone(), ResolvedTarget::Monster(i as u8)),
                            );
                        }
                    }
                }
            }
            Effect::SetMonsterMove(move_idx) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len()
                            && matches!(monsters[idx].state, MonsterState::Alive | MonsterState::HalfDead)
                        {
                            monsters[idx].move_index = *move_idx;
                            if let Some(info) = monster_db::lookup(&monsters[idx].id) {
                                let actual_move = monster_db::resolve_move_index(monsters[idx].pattern, *move_idx);
                                update_monster_display(&mut monsters[idx], info, actual_move);
                            }
                        }
                    }
                }
            }
            Effect::SetMonsterPattern(new_pattern) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, die_roll, turn, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len()
                            && matches!(monsters[idx].state, MonsterState::Alive | MonsterState::HalfDead)
                        {
                            let roll = die_roll.unwrap_or(1);
                            let current_turn = *turn;
                            monsters[idx].pattern = *new_pattern;
                            let move_idx = monster_db::next_move(*new_pattern, roll, current_turn, 0);
                            monsters[idx].move_index = move_idx;
                            if let Some(info) = monster_db::lookup(&monsters[idx].id) {
                                let actual_move = monster_db::resolve_move_index(*new_pattern, move_idx);
                                update_monster_display(&mut monsters[idx], info, actual_move);
                            }
                        }
                    }
                }
            }
            Effect::MonsterHeal(amount) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    let boss_hp_scale = self.act_boss_hp_scale();
                    if let Some(Screen::Combat { monsters, encounter, .. }) = find_combat_in(&mut self.screen) {
                        let scale = if encounter_db::is_boss(encounter) { boss_hp_scale } else { 1.0 };
                        let amount = scale_hp(*amount, scale);
                        // HealAction works on a half-dead monster too.
                        if idx < monsters.len() && monsters[idx].state != MonsterState::Dead {
                            monsters[idx].hp = monsters[idx].hp.saturating_add(amount).min(monsters[idx].max_hp);
                        }
                    }
                }
            }
            Effect::MonsterHealFull => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() && monsters[idx].state == MonsterState::Alive {
                            monsters[idx].hp = monsters[idx].max_hp;
                        }
                    }
                }
            }
            Effect::MonsterHealAll(amount) => {
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    for i in crate::screen::monster_turn_order(monsters, turn_order) {
                        if monsters[i].state == MonsterState::Alive {
                            monsters[i].hp = monsters[i].hp.saturating_add(*amount).min(monsters[i].max_hp);
                        }
                    }
                }
            }
            Effect::ReviveMonster(hp) => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() && monsters[idx].state == MonsterState::HalfDead {
                            monsters[idx].state = MonsterState::Alive;
                            monsters[idx].hp = monsters[idx].hp.saturating_add(*hp).min(monsters[idx].max_hp);
                        }
                    }
                }
            }
            Effect::IfMonsterAlive { monster_id, then, otherwise } => {
                if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                    let alive = monsters.iter().any(|m| m.id == *monster_id && m.state == MonsterState::Alive);
                    let effects = if alive { then } else { otherwise };
                    for effect in effects.iter().rev() {
                        self.effect_queue.push_front((effect.clone(), target));
                    }
                }
            }
            Effect::ClearCardQueue => {
                self.effect_queue.retain(|(e, _)| !is_queued_card(e));
            }
            Effect::TriggerPlayerLostPowerCard => {
                if let Some(Screen::Combat { player_powers, monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    let triggered = power_db::collect_all_triggered_effects(
                        power_db::Trigger::PlayerLostPowerCard,
                        player_powers,
                        monsters,
                        turn_order,
                    );
                    queue_triggered(&mut self.effect_queue, triggered);
                }
            }
            Effect::MonsterSuicide => {
                if let ResolvedTarget::Monster(idx) = target {
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if let Some(monster) = monsters.get_mut(idx as usize) {
                            if monster.state == MonsterState::Alive {
                                monster.hp = 0;
                                monster.state = MonsterState::Dead;
                                push_before_turn_barrier(&mut self.effect_queue, (Effect::MonsterDeath(idx), target));
                            }
                        }
                    }
                }
            }
            Effect::ClearMonsterCannotLose => {
                if let ResolvedTarget::Monster(idx) = target {
                    let idx = idx as usize;
                    if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
                        if idx < monsters.len() {
                            monsters[idx].cannot_lose = false;
                        }
                    }
                }
            }
            Effect::MonsterDeath(monster_idx) => {
                let idx = *monster_idx as usize;
                if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
                    if idx < monsters.len() && monsters[idx].state == MonsterState::Dead {
                        // Fire ally-death responses first (`BGHealer.die` calls
                        // `BGCenturion.furyBuff` before `super.die()`).
                        let dead_id = monsters[idx].id.as_str();
                        for j in crate::screen::monster_turn_order(monsters, turn_order) {
                            let m = &monsters[j];
                            if j == idx || m.state != MonsterState::Alive {
                                continue;
                            }
                            if let Some(info) = monster_db::lookup(&m.id) {
                                for &(ally_id, effects) in info.on_ally_death {
                                    if ally_id == dead_id {
                                        for effect in effects {
                                            push_before_turn_barrier(
                                                &mut self.effect_queue,
                                                (effect.clone(), ResolvedTarget::Monster(j as u8)),
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        // Fire on-death triggers (e.g. SporeCloud, from `super.die()`).
                        let triggered = power_db::collect_triggered_effects(
                            power_db::Trigger::MonsterOnDeath,
                            &monsters[idx].powers,
                            ResolvedTarget::Monster(*monster_idx),
                        );
                        queue_triggered(&mut self.effect_queue, triggered);
                    }
                }
            }
            Effect::CombatOver => {
                // Queue PreEndOfCombat relic effects FIRST (BGMeatOnTheBone.endBattleMotBPatch
                // runs before Burning Blood / Black Blood onVictory).
                for (effect, target) in crate::relic_db::collect_relic_triggered_effects(
                    power_db::Trigger::PreEndOfCombat, &self.relics,
                ) {
                    self.effect_queue.push_back((effect, target));
                }
                // Queue EndOfCombat relic effects (Burning Blood, Black Blood, Golden Idol).
                for (effect, target) in crate::relic_db::collect_relic_triggered_effects(
                    power_db::Trigger::EndOfCombat, &self.relics,
                ) {
                    self.effect_queue.push_back((effect, target));
                }
                // Pop combat screen and push rewards — combat screen is gone
                // so the finalization check won't re-trigger CombatOver.
                self.finish_combat();
            }
            Effect::AdvanceAct => {
                // Only advance once all post-boss screens (rewards, boss relic modals, etc.)
                // have closed and revealed the exhausted Map screen.
                if matches!(
                    self.current_screen(),
                    Screen::Map { available_nodes, .. } if available_nodes.is_empty()
                ) {
                    // The boss chest floor, matching base game ProceedButton -> nextRoomTransition
                    // entering TreasureRoomBoss before dungeonTransitionSetup. After Act 3 it is
                    // the Victory Room that costs a floor.
                    self.floor += 1;
                    self.enter_act(self.act + 1);
                }
            }
            Effect::EnterQuickStartAct(act) => {
                // BGNeowQuickStart.ProceedButtonUpdatePatch2: leaving the merchant sets
                // `CardCrawlGame.nextDungeon`, with every key for the Ending, and the dungeon
                // transition runs as after a boss, without the boss chest's floor.
                if *act == ENDING_ACT {
                    self.keys = Keys { ruby: true, emerald: true, sapphire: true };
                }
                self.enter_act(*act);
            }
            Effect::WinRun => {
                if matches!(
                    self.current_screen(),
                    Screen::Map { available_nodes, .. } if available_nodes.is_empty()
                ) || matches!(self.current_screen(), Screen::Complete)
                {
                    self.set_screen(Screen::GameOver { victory: true });
                }
            }
            Effect::Custom(_id) => {
                // Not yet implemented
            }
        }

        // Check for combat end after each effect
        if let Some(Screen::Combat { monsters, .. }) = find_combat_in(&mut self.screen) {
            let already_over = self.effect_queue.iter().any(|(e, _)| matches!(e, Effect::CombatOver));
            if !already_over
                && !monsters.is_empty()
                && monsters.iter().all(|m| m.state == MonsterState::Dead)
            {
                // GameActionManager.clearPostCombatActions keeps UseCardAction, so the powers of
                // the card that won the fight still get their onAfterUseCard (BGSpikerProcced
                // from an earlier hit).
                let after_play = self.effect_queue.iter()
                    .any(|(e, _)| matches!(e, Effect::TriggerPlayerAfterPlay));
                self.clear_effects();
                if after_play {
                    self.effect_queue.push_back((Effect::TriggerPlayerAfterPlay, ResolvedTarget::NoTarget));
                }
                self.effect_queue.push_back((Effect::CombatOver, ResolvedTarget::NoTarget));
            }
        }

        // Check for player defeat.
        // BGFairyPotion.BGFairyPotionPlayerDamagePatch revives immediately to 2 HP
        // without clearing subsequent queued hits, monster turns, or turn transitions.
        if self.hp == 0 {
            if let Some(slot) = self.potions.iter().position(|p| {
                p.as_ref().is_some_and(|p| p.id == "BoardGame:BGFairyPotion")
            }) {
                self.effect_queue.push_front((Effect::FairyRevive(slot as u8), ResolvedTarget::NoTarget));
                return EffectResult::Continue;
            }
            return EffectResult::CombatOver;
        }

        EffectResult::Continue
    }

    /// Process end-of-turn Ethereal exhaust, retain, and discard.
    /// (In-hand end-of-turn triggers like Burn/Pain already ran in `EndPlayerTurn`
    /// before any end-of-turn draws, matching vanilla `AbstractRoom.endTurn`.)
    fn discard_hand_at_end_of_turn(&mut self, retained_indices: &[u8]) {
        if let Some(Screen::Combat { hand, discard_pile, .. }) = find_combat_in(&mut self.screen) {
            let hand_cards: Vec<HandCard> = hand.drain(..).collect();
            let mut retained = Vec::new();
            for (idx, hc) in hand_cards.into_iter().enumerate() {
                let info = card_db::lookup(&hc.card.id);

                // Ethereal cards always exhaust at end of turn (even if selected to retain).
                let is_ethereal = info
                    .map(|i| i.is_ethereal(hc.card.upgraded))
                    .unwrap_or(false);
                if is_ethereal {
                    push_before_turn_barrier(
                        &mut self.effect_queue,
                        (Effect::ExhaustEtherealCard { card: hc.card }, ResolvedTarget::NoTarget),
                    );
                    continue;
                }

                if info.is_some_and(|i| i.is_retained(hc.card.upgraded)) || retained_indices.contains(&(idx as u8)) {
                    retained.push(HandCard { cost_override: None, ..hc });
                } else {
                    discard_pile.push(hc.card);
                }
            }
            hand.extend(retained);
        }
    }

    /// Resolve an event die roll matching the mod:
    /// - `auto_apply_relics == true` (`BGLab.buttonEffect`, `BGAccursedBlacksmith.getReward`):
    ///   `BGTheAbacus` (3 -> win), `BGToolbox` (1 -> win), and `BGGambling Chip` (reroll on
    ///   loss, then Abacus/Toolbox) apply automatically; on a remaining loss, `BGGamblersBrew`
    ///   is offered to force a win.
    /// - `auto_apply_relics == false` (`BGGremlinWheelGame.preApplyResult`, etc.):
    ///   offers Gambling Chip reroll (once), Keep roll, Abacus (+1), Toolbox (-1), and
    ///   Gambler's Brew (consume potion to choose any outcome).
    /// Returns `true` if a `ChoiceSelect` screen was pushed (caller should pause).
    fn execute_event_die_roll(
        &mut self,
        seed: u64,
        outcomes: &'static [crate::effects::DieOutcome],
        auto_apply_relics: bool,
        can_reroll: bool,
    ) -> bool {
        let mut rng = crate::rng::Rng::from_seed(seed);
        let roll = rng.roll_die(6);
        let has_abacus = self.has_relic("BGTheAbacus");
        let has_toolbox = self.has_relic("BGToolbox");
        let has_chip = can_reroll && self.has_relic("BGGambling Chip");
        let has_brew = self.potions.iter().flatten().any(|p| p.id == "BoardGame:BGGamblersBrew");

        // Auto-apply events (BGLab / BGAccursedBlacksmith): relics apply automatically!
        if auto_apply_relics && outcomes.len() == 2 {
            let eval_win = |r: u8| -> bool {
                r >= 4 || (r == 3 && has_abacus) || (r == 1 && has_toolbox)
            };
            let mut win = eval_win(roll);
            if !win && has_chip {
                let reroll = rng.roll_die(6);
                win = eval_win(reroll);
            }
            if win {
                for effect in outcomes[1].effects {
                    self.effect_queue.push_back((effect.clone(), ResolvedTarget::NoTarget));
                }
                return false;
            }
            if has_brew {
                // The events look for the Brew again when its button is pressed; without it
                // the loss stands (BGLab.buttonEffect, BGAccursedBlacksmith.buttonEffect and
                // BGTheJoust.buttonEffect, `slot>-1 && buttonPressed==1`).
                let force_win = vec![Effect::SpendPotion {
                    potion_id: "BoardGame:BGGamblersBrew",
                    then: outcomes[1].effects.to_vec(),
                    otherwise: outcomes[0].effects.to_vec(),
                }];
                let choices = vec![
                    ("Accept loss".to_string(), outcomes[0].effects.to_vec()),
                    ("Use Gambler's Brew (force win)".to_string(), force_win),
                ];
                self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
                return true;
            }
            for effect in outcomes[0].effects {
                self.effect_queue.push_back((effect.clone(), ResolvedTarget::NoTarget));
            }
            return false;
        }

        // Multi-outcome event (BGGremlinWheelGame.preApplyResult).
        let find_outcome = |r: u8| -> Option<usize> {
            outcomes.iter().position(|o| r >= o.min && r <= o.max)
        };
        if !has_abacus && !has_toolbox && !has_chip && !has_brew {
            if let Some(idx) = find_outcome(roll) {
                for effect in outcomes[idx].effects {
                    self.effect_queue.push_back((effect.clone(), ResolvedTarget::NoTarget));
                }
            }
            return false;
        }

        let mut seen_outcomes: Vec<usize> = Vec::new();
        let mut choices: Vec<(String, Vec<Effect>)> = Vec::new();
        if has_chip {
            choices.push((
                "Reroll (Gambling Chip)".to_string(),
                vec![Effect::EventDieRollReroll { seed: seed.wrapping_add(1), outcomes }],
            ));
        }
        if let Some(idx) = find_outcome(roll) {
            seen_outcomes.push(idx);
            choices.push((format!("Keep roll {}", roll), outcomes[idx].effects.to_vec()));
        }
        if has_abacus {
            let abacus_roll = (roll % 6) + 1;
            if let Some(idx) = find_outcome(abacus_roll) {
                if !seen_outcomes.contains(&idx) {
                    seen_outcomes.push(idx);
                    choices.push((format!("Abacus -> {}", abacus_roll), outcomes[idx].effects.to_vec()));
                }
            }
        }
        if has_toolbox {
            let toolbox_roll = if roll == 1 { 6 } else { roll - 1 };
            if let Some(idx) = find_outcome(toolbox_roll) {
                if !seen_outcomes.contains(&idx) {
                    seen_outcomes.push(idx);
                    choices.push((format!("Toolbox -> {}", toolbox_roll), outcomes[idx].effects.to_vec()));
                }
            }
        }
        if has_brew {
            // BGGremlinWheelGame.buttonEffect looks for the Brew again when its button is
            // pressed; without it the button takes the roll as it is.
            choices.push((
                "Use Gambler's Brew".to_string(),
                vec![Effect::SpendPotion {
                    potion_id: "BoardGame:BGGamblersBrew",
                    then: vec![Effect::EventDieRollGamblersBrew { outcomes }],
                    otherwise: find_outcome(roll).map_or(vec![], |i| outcomes[i].effects.to_vec()),
                }],
            ));
        }

        if choices.len() <= 1 {
            if let Some((_, effs)) = choices.into_iter().next() {
                for effect in effs {
                    self.effect_queue.push_back((effect, ResolvedTarget::NoTarget));
                }
            }
            false
        } else {
            self.push_screen(Screen::ChoiceSelect { choices, target_index: None });
            true
        }
    }

    /// True if the combat clickable relic at `relic_idx` has remaining uses and
    /// clicking it would change game state (no no-op clicks).
    fn is_combat_clickable_usable(&self, relic_idx: usize, relic_id: &str) -> bool {
        let Some(Screen::Combat {
            monsters,
            hand,
            draw_pile,
            discard_pile,
            exhaust_pile,
            player_block,
            player_energy,
            player_powers,
            relic_states,
            ..
        }) = self.active_combat() else {
            return false;
        };
        let Some(rs) = relic_states.get(relic_idx) else {
            return false;
        };
        if rs.uses_left == 0 {
            return false;
        }
        let has_power = |id: &str| player_powers.iter().any(|p| p.id == id);
        let can_draw = (!draw_pile.is_empty() || !discard_pile.is_empty())
            && !power_db::has_modifier(power_db::PowerModifier::PreventDraw, player_powers);
        match relic_id {
            "BGAkabeko" => {
                let strength = player_powers.iter().find(|p| p.id == "Strength").map_or(0, |p| p.amount);
                strength < MAX_STRENGTH && !has_power("BGAkabeko")
            }
            "BGBlue Candle" => !hand.is_empty(),
            "BGCalipers" => !has_power("Barricade") && !has_power("Blur"),
            "BGCentennialPuzzle" => rs.lost_hp_seen && can_draw,
            "BGDead Branch" => !exhaust_pile.is_empty() && can_draw,
            "BGGoldenEye" => !draw_pile.is_empty(),
            "BGHolyWater" => *player_energy < MAX_ENERGY,
            "BGMummified Hand" => rs.played_power_this_turn && *player_energy < MAX_ENERGY,
            "BGNinjaScroll" => monsters.iter().any(|m| m.state == MonsterState::Alive),
            "BGRunic Pyramid" => {
                !has_power("BGOneTurnRetain Cards")
                    && (!hand.is_empty() || !draw_pile.is_empty() || !discard_pile.is_empty())
            }
            "BGSelf Forming Clay" => rs.lost_hp_seen && *player_block < MAX_BLOCK,
            // BGTheCourier.onRightClick only checks !usedThisTurn && isPlayerTurn;
            // clicking force-locks the die and cycles the chosen deck even at 0 gold.
            "BGTheCourier" => true,
            _ => false,
        }
    }

    /// Resolve a HandSelect screen: apply the action to all picked cards,
    /// then pop the screen.
    fn resolve_hand_select(&mut self) {
        // Extract info from HandSelect before popping
        let (action, mut picked) = if let Screen::HandSelect {
            action, picked_indices, ..
        } = self.current_screen()
        {
            (*action, picked_indices.clone())
        } else {
            return;
        };

        self.pop_screen();

        if action == HandSelectAction::Retain {
            picked.sort();
            self.effect_queue.push_front((
                Effect::DiscardUnretainedHand(picked),
                ResolvedTarget::NoTarget,
            ));
            return;
        }

        // Remove picked cards from combat hand in reverse order (so indices stay valid)
        picked.sort();
        picked.reverse();

        if let Some(Screen::Combat { hand, discard_pile, draw_pile, .. }) = find_combat_in(&mut self.screen) {
            for hi in picked {
                let hi = hi as usize;
                if hi < hand.len() {
                    let hc = hand.remove(hi);
                    apply_hand_select_action(action, hc.card, discard_pile, draw_pile, &mut self.effect_queue);
                }
            }
        }
    }

    /// Spawn one monster into the active combat at horizontal position `x`, inserting its
    /// storage index into `turn_order` per base-game `SpawnMonsterAction(m, false)`:
    /// `position = count of existing monsters (including dead) with new_x > existing_x`,
    /// `turn_order.insert(position, spawn_idx)`.
    fn spawn_monster_in_combat(&mut self, id: &'static str, base_hp: u16, x: Option<i16>) {
        let mut pattern = monster_db::MovePattern::default();
        let mut roll = 1;
        let hp = match self.screen.iter().rev().find(|s| matches!(s, Screen::Combat { .. })) {
            Some(Screen::Combat { encounter, .. }) => scale_hp(base_hp, self.hp_scale_for(encounter)),
            _ => base_hp,
        };
        if let Some(Screen::Combat { die_roll, .. }) = find_combat_in(&mut self.screen) {
            if let Some(info) = monster_db::lookup(id) {
                pattern = self.move_order_decks.draw(info);
            }
            roll = die_roll.unwrap_or(1);
        }
        let mut monster = Monster {
            id: id.to_string(),
            name: id.to_string(),
            hp,
            max_hp: hp,
            block: 0,
            intent: "UNKNOWN".to_string(),
            damage: None,
            hits: 1,
            powers: vec![],
            state: MonsterState::Alive,
            move_index: 0,
            pattern: monster_db::MovePattern::default(),
            lethal_response_used: false,
            cannot_lose: false,
            x,
        };
        if let Some(info) = monster_db::lookup(id) {
            monster.pattern = pattern;
            // Die-roll monsters show the move for the current roll, like the others.
            if pattern.is_die_controlled() {
                monster.move_index = monster_db::next_move(pattern, roll, 1, 0);
            }
            let actual_move = monster_db::resolve_move_index(monster.pattern, monster.move_index);
            update_monster_display(&mut monster, info, actual_move);
        }
        if let Some(Screen::Combat { monsters, turn_order, .. }) = find_combat_in(&mut self.screen) {
            let spawn_idx = monsters.len();
            let mut order = crate::screen::monster_turn_order(monsters, turn_order);
            let position = match x {
                Some(nx) => order
                    .iter()
                    .filter(|&&idx| match monsters[idx].x {
                        Some(ex) => nx > ex,
                        // Live-game states from CommunicationMod omit `x`. Treating an unknown
                        // position as strictly before any positioned summon appends the summon
                        // after existing live monsters without reordering them or panicking.
                        None => true,
                    })
                    .count(),
                None => order.len(),
            };
            order.insert(position, spawn_idx);
            if order.iter().enumerate().all(|(i, &idx)| i == idx) {
                turn_order.clear();
            } else {
                *turn_order = order;
            }
            if let Some(info) = monster_db::lookup(id) {
                for effect in info.starting_effects {
                    push_before_turn_barrier(
                        &mut self.effect_queue,
                        (effect.clone(), ResolvedTarget::Monster(spawn_idx as u8)),
                    );
                }
            }
            monsters.push(monster);
        }
    }

    fn queue_monster_turns(&mut self) {
        if let Some(Screen::Combat { monsters, turn_order, player_powers, die_roll, turn, .. }) = find_combat_in(&mut self.screen) {
            let roll = die_roll.expect("die_roll must be set before EndTurn");
            let current_turn = *turn;
            let order = crate::screen::monster_turn_order(monsters, turn_order);

            // 1. `MonsterGroup.applyPreTurnLogic` runs for every living monster before
            // `MonsterGroup.takeTurn`: immediate `loseBlock` (respecting Barricade) for
            // all alive monsters, then `applyStartOfTurnPowers` (`MonsterStartOfTurn`)
            // in monster turn order.
            for &i in &order {
                if monsters[i].state == MonsterState::Alive {
                    push_before_turn_barrier(
                        &mut self.effect_queue,
                        (Effect::DecayMonsterBlock, ResolvedTarget::Monster(i as u8)),
                    );
                }
            }
            for &i in &order {
                if monsters[i].state == MonsterState::Alive {
                    let start_triggered = power_db::collect_triggered_effects(
                        power_db::Trigger::MonsterStartOfTurn,
                        &monsters[i].powers,
                        ResolvedTarget::Monster(i as u8),
                    );
                    queue_triggered(&mut self.effect_queue, start_triggered);
                }
            }

            for &i in &order {
                let monster = &mut monsters[i];
                if !matches!(monster.state, MonsterState::Alive | MonsterState::HalfDead) {
                    continue;
                }

                let monster_idx = i as u8;
                let is_alive = monster.state == MonsterState::Alive;

                if let Some(info) = monster_db::lookup(&monster.id) {
                    // 2. Queue current move effects (both Alive and HalfDead monsters execute
                    // their set move, matching the mod: Slime Boss split, Awakened One rebirth,
                    // Darkling regrow). Every move effect routes generically with the acting
                    // monster as target, except Damage which becomes DamageToPlayer.
                    let move_idx = monster_db::resolve_move_index(monster.pattern, monster.move_index) as usize;
                    if let Some(monster_move) = info.moves.get(move_idx) {
                        let is_attack = monster_move.effects.iter().any(|e| matches!(e, Effect::Damage(_)));

                        // Snapshot Weak/Vuln for tick-down after attack
                        let monster_had_weak = is_attack && monster.powers.iter().any(|p| p.id == "BGWeakened");
                        let player_had_vuln = is_attack && player_powers.iter().any(|p| p.id == "BGVulnerable");

                        for effect in monster_move.effects {
                            match effect {
                                Effect::Damage(base) => {
                                    push_before_turn_barrier(
                                        &mut self.effect_queue,
                                        (Effect::DamageToPlayer { base: *base, monster_index: monster_idx }, ResolvedTarget::Player),
                                    );
                                }
                                other => {
                                    push_before_turn_barrier(
                                        &mut self.effect_queue,
                                        (other.clone(), ResolvedTarget::Monster(monster_idx)),
                                    );
                                }
                            }
                        }

                        // Tick down Weak/Vuln after monster attack
                        if is_attack {
                            push_before_turn_barrier(
                                &mut self.effect_queue,
                                (Effect::TickDownMonsterAttackPowers { monster_had_weak, player_had_vuln }, ResolvedTarget::Monster(monster_idx)),
                            );
                        }
                    }

                    if is_alive {
                        // 4. Queue monster EndOfTurn power triggers (e.g., Ritual → Strength)
                        let triggered = power_db::collect_triggered_effects(
                            power_db::Trigger::MonsterEndOfTurn,
                            &monster.powers,
                            ResolvedTarget::Monster(monster_idx),
                        );
                        queue_triggered(&mut self.effect_queue, triggered);

                        // 5. Determine next move
                        let next_idx = monster_db::next_move(monster.pattern, roll, current_turn + 1, monster.move_index);
                        monster.move_index = next_idx;
                        let actual_move = monster_db::resolve_move_index(monster.pattern, next_idx);
                        update_monster_display(monster, info, actual_move);
                    }
                }
            }
        }

        // 6. EndOfRound triggers (after all monsters act, before the player's next turn).
        push_before_turn_barrier(&mut self.effect_queue, (Effect::EndOfRound, ResolvedTarget::NoTarget));
    }

    fn finish_combat(&mut self) {
        // Pop any sub-screens (AutoPlaySelect, TargetSelect, pending Courier potion
        // CombatRewards, etc.) on top of combat. EntropicBrewPotionButton survives combat
        // victory (only cleared on nextRoomTransition or non-potion die lock-in), so carry
        // any pending Courier potion rewards into the post-combat CombatRewards screen.
        let mut carried_potions: Vec<crate::screen::Reward> = Vec::new();
        while !self.screen.is_empty() && !matches!(self.current_screen(), Screen::Combat { .. }) {
            if let Screen::CombatRewards { rewards, .. } = self.current_screen() {
                for r in rewards {
                    if r.reward_type == "POTION" && r.potion.is_some() {
                        carried_potions.push(r.clone());
                    }
                }
            }
            self.pop_screen();
        }
        if let Screen::Combat { encounter, event_rewards, .. } = self.current_screen() {
            let encounter = encounter.clone();
            let event_rewards = event_rewards.clone();
            let in_event_room = event_rewards.is_some();
            let mut rewards = match event_rewards {
                Some(event) => self.generate_event_combat_rewards(&encounter, event),
                None => self.generate_combat_rewards(&encounter),
            };
            rewards.extend(carried_potions);
            if self.screen.len() > 1 {
                self.screen.pop();
            } else {
                self.set_screen(Screen::Complete);
            }
            // If there's no map underneath (combat-only), victory
            if matches!(self.current_screen(), Screen::Complete) {
                self.effect_queue.push_back((Effect::WinRun, ResolvedTarget::NoTarget));
                return;
            }
            if in_event_room {
                self.push_screen(Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false });
            } else if encounter_db::is_boss(&encounter) {
                if self.act < 3 {
                    let boss_relic_screen = self.generate_boss_relic_screen();
                    self.push_screen(boss_relic_screen);
                    if !rewards.is_empty() {
                        self.push_screen(Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false });
                    }
                } else if !rewards.is_empty() {
                    // Act 3 boss has no TreasureRoomBoss (no boss relic or rare card),
                    // but still opens CombatRewards when White Beast Statue (or carried
                    // Courier potions) produced a potion reward.
                    self.push_screen(Screen::CombatRewards { rewards, from_elite: false, curse_on_close: false });
                } else {
                    self.queue_act_end_if_over();
                }
            } else {
                let from_elite = encounter_db::is_elite(&encounter);
                self.push_screen(Screen::CombatRewards { rewards, from_elite, curse_on_close: false });
            }
        }
    }

    /// Rewards for a fight inside an event room, in the mod's order: the encounter's gold and
    /// the relic are added when the fight starts (`BGColosseum.java:53-74`), potions at its
    /// end (`AbstractBGDungeon.addPotionToRewardsPatch`), and the card reward when the
    /// reward screen opens.
    fn generate_event_combat_rewards(
        &mut self,
        encounter: &str,
        event: EventCombatRewards,
    ) -> Vec<crate::screen::Reward> {
        use crate::screen::Reward;
        let spec = encounter_db::rewards_for(encounter).filter(|_| event.encounter_rewards);
        let mut rewards = Vec::new();
        if let Some(gold) = spec.as_ref().map(|s| s.gold).filter(|&g| g > 0) {
            rewards.push(Reward::gold(gold));
        }
        if event.has_relic {
            let relic = event.relic.or_else(|| self.reward_pools.as_mut().and_then(|p| p.draw_relic()));
            if let Some(id) = relic {
                rewards.push(Reward::relic(Relic {
                    id: id.clone(), name: id,
                    counter: -1, clickable: false, pulsing: false,
                }));
            }
        }
        let potions = usize::from(spec.is_some_and(|s| s.potion))
            + usize::from(self.has_relic("BGWhite Beast Statue"));
        for _ in 0..potions {
            if let Some(id) = self.reward_pools.as_mut().and_then(|p| p.potion_deck.draw()) {
                rewards.push(Reward::potion(Potion { id: id.clone(), name: id }));
            }
        }
        if event.upgraded_cards {
            rewards.push(Reward::upgraded_card(self.draw_reward_cards("UPGRADED_CARD")));
        } else {
            rewards.push(Reward::card(self.draw_reward_cards("CARD")));
        }
        rewards
    }

    fn generate_combat_rewards(&mut self, encounter: &str) -> Vec<crate::screen::Reward> {
        use crate::screen::Reward;
        let mut rewards = Vec::new();
        let is_elite = encounter_db::is_elite(encounter);
        let is_boss = encounter_db::is_boss(encounter);

        if is_boss && self.act >= 3 {
            // Act 3 boss (`BGDeca.java:102-104`, `BGTimeEater.java:93-95`,
            // `BGAwakenedOne.java:138-140`, `MonsterGroupRewardsList.java:99-101`,
            // `AbstractBGDungeon.java:327-330`): no gold, cards, or boss relic.
            // `BGWhite Beast Statue` keeps `rewardAllowed = true` and adds 1 potion
            // (`AbstractBGDungeon.java:640-645`), but the Corrupt Heart doesn't check for it
            // (`BGCorruptHeart.java:74`).
            if self.act == 3 && self.has_relic("BGWhite Beast Statue") {
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(id) = pools.potion_deck.draw() {
                        rewards.push(Reward::potion(Potion { id: id.clone(), name: id }));
                    }
                }
            }
            return rewards;
        }

        match encounter {
            "UNKNOWN_MONSTER" => {
                rewards.push(Reward::gold(1));
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(id) = pools.potion_deck.draw() {
                        rewards.push(Reward::potion(Potion { id: id.clone(), name: id }));
                    }
                }
                rewards.push(Reward::card(self.draw_reward_cards("CARD")));
            }
            "UNKNOWN_ELITE" => {
                rewards.push(Reward::gold(2));
                if self.act >= 2 {
                    rewards.push(Reward::upgraded_card(self.draw_reward_cards("UPGRADED_CARD")));
                } else {
                    rewards.push(Reward::card(self.draw_reward_cards("CARD")));
                }
                if let Some(pools) = &mut self.reward_pools {
                    if let Some(id) = pools.draw_relic() {
                        rewards.push(Reward::relic(Relic {
                            id: id.clone(), name: id,
                            counter: -1, clickable: false, pulsing: false,
                        }));
                    }
                }
            }
            "UNKNOWN_BOSS" => {
                rewards.push(Reward::gold(3));
            }
            other => {
                // Follow MonsterGroupRewardsList.java for exact gold (0..=3), potion, and relic.
                if let Some(spec) = encounter_db::rewards_for(other) {
                    if spec.gold > 0 {
                        rewards.push(Reward::gold(spec.gold));
                    }
                    if spec.potion {
                        if let Some(pools) = &mut self.reward_pools {
                            if let Some(id) = pools.potion_deck.draw() {
                                rewards.push(Reward::potion(Potion { id: id.clone(), name: id }));
                            }
                        }
                    }
                    if spec.relic {
                        if let Some(pools) = &mut self.reward_pools {
                            if let Some(id) = pools.draw_relic() {
                                rewards.push(Reward::relic(Relic {
                                    id: id.clone(), name: id,
                                    counter: -1, clickable: false, pulsing: false,
                                }));
                            }
                        }
                    }
                } else if is_elite {
                    rewards.push(Reward::gold(2));
                    if let Some(pools) = &mut self.reward_pools {
                        if let Some(id) = pools.draw_relic() {
                            rewards.push(Reward::relic(Relic {
                                id: id.clone(), name: id,
                                counter: -1, clickable: false, pulsing: false,
                            }));
                        }
                    }
                } else if is_boss {
                    rewards.push(Reward::gold(3));
                } else {
                    rewards.push(Reward::gold(1));
                }

                // AbstractBGDungeon.getRewardCardsPatch: Act 2+ Elites drop upgraded cards;
                // Act 1 Elites and normal fights drop un-upgraded cards (with Egg preview).
                if !is_boss {
                    if is_elite && self.act >= 2 {
                        rewards.push(Reward::upgraded_card(self.draw_reward_cards("UPGRADED_CARD")));
                    } else {
                        rewards.push(Reward::card(self.draw_reward_cards("CARD")));
                    }
                }
            }
        }

        // MonsterRoomElite.dropReward: each relic with the Sapphire Key as its alternative
        // (EliteSapphireKeyPatch), then the Emerald Key, which comes on top of the relic.
        if is_elite {
            if let Some(relic_index) = rewards.iter().position(|r| r.relic.is_some()) {
                let mut next = relic_index + 1;
                if self.key_is_missing(Key::Sapphire) {
                    self.link_sapphire_key(&mut rewards, relic_index);
                    next += 1;
                }
                if self.key_is_missing(Key::Emerald) && self.in_emerald_elite_room() {
                    rewards.insert(next, Reward::key(Key::Emerald));
                }
            }
        }

        // BGWhite Beast Statue (AbstractBGDungeon.addPotionToRewardsPatch):
        // ALWAYS draws from the potion deck and adds a potion reward (even with BGSozu;
        // Sozu discards it on claim so the potion deck advances identically).
        if self.has_relic("BGWhite Beast Statue") {
            if let Some(pools) = &mut self.reward_pools {
                if let Some(id) = pools.potion_deck.draw() {
                    rewards.push(Reward::potion(Potion { id: id.clone(), name: id }));
                }
            }
        }

        rewards
    }

    /// Cards for a combat card reward, drawn up front so the offer is fixed.
    /// Empty when there are no reward pools (e.g. states translated from the live game).
    fn draw_reward_cards(&mut self, reward_type: &str) -> Vec<Card> {
        let mut cards = self.reward_pools
            .as_mut()
            .map(|pools| pools.draw_card_reward_of_type(reward_type))
            .unwrap_or_default();
        if reward_type != "UPGRADED_CARD" {
            self.apply_egg_previews(&mut cards);
        }
        cards
    }

    /// Build a Shop screen matching `BGMerchant.MerchantConstructorPatch`, `BGShopScreen`,
    /// `AbstractBGCard.AbstractCardGetPricePatch`, and vanilla `ShopScreen.initRelics`/`initPotions`.
    /// When `in_shop_room` is true (ShopRoom), drawing `BGOld Coin` cycles it back into `relic_deck`,
    /// flags `true` so the caller grants `BGDiscardedOld Coin`, and draws a replacement relic.
    fn generate_shop(&mut self, in_shop_room: bool) -> (Screen, bool) {
        use crate::screen::{ShopCard, ShopRelic, ShopPotion};
        let mut cards = Vec::new();
        let mut relics = Vec::new();
        let mut potions = Vec::new();
        let mut discarded_old_coin = false;

        let jitter_price = |base: u16, rng: &mut crate::rng::Rng| -> u16 {
            // Vanilla ShopScreen.initRelics/initPotions: MathUtils.round(price * merchantRng.random(0.95F, 1.05F))
            let u = (rng.next_u64() as f64) / ((u64::MAX as f64) + 1.0);
            let mult = 0.95 + 0.10 * u;
            ((base as f64) * mult + 0.5).floor() as u16
        };

        if let Some(pools) = &mut self.reward_pools {
            // BGMerchant.MerchantConstructorPatch (lines 50-68): 3 cards from the reward deck
            // (Golden Ticket -> rare), then 3 from the colorless deck, the last in its own row.
            let mut shop_cards = pools.draw_card_reward(3);
            shop_cards.extend(pools.draw_colorless_reward(3));
            for (i, card) in shop_cards.into_iter().enumerate() {
                // AbstractBGCard.AbstractCardGetPricePatch: Common=2, Uncommon=3, Rare=6, else=9999.
                let price = card_db::lookup(&card.id).map_or(9999, |info| match info.rarity {
                    card_db::CardRarity::Common => 2,
                    card_db::CardRarity::Uncommon => 3,
                    card_db::CardRarity::Rare => 6,
                    card_db::CardRarity::Basic => 9999,
                });
                cards.push(ShopCard { card, price: Some(price), second_row: i == 5 });
            }
            // 3 relics: mod getPrice() with vanilla 0.95-1.05 jitter, then first relic -1
            // (BGShopScreen.ShopScreenInitRelicsPatch).
            for _ in 0..3 {
                let drawn = if in_shop_room {
                    let (id, discarded) = pools.draw_shop_room_relic();
                    if discarded {
                        discarded_old_coin = true;
                    }
                    id
                } else {
                    pools.draw_relic()
                };
                if let Some(id) = drawn {
                    let base = crate::relic_db::price_of(&id);
                    let price = jitter_price(base, &mut self.misc_rng);
                    relics.push(ShopRelic { id: id.clone(), name: id, price: Some(price) });
                }
            }
            if let Some(first) = relics.first_mut() {
                first.price = first.price.map(|p| p.saturating_sub(1));
            }
            // 3 potions: mod getPrice() with vanilla 0.95-1.05 jitter.
            for _ in 0..3 {
                if let Some(id) = pools.potion_deck.draw() {
                    let base = crate::potion_db::price_of(&id);
                    let price = jitter_price(base, &mut self.misc_rng);
                    potions.push(ShopPotion { id: id.clone(), name: id, price: Some(price) });
                }
            }
        }

        for sc in &mut cards {
            if !sc.card.upgraded && self.egg_for_card(&sc.card).is_some() {
                card_db::set_upgraded(&mut sc.card, true);
            }
        }

        let purge_cost = if self.ascension < 8 { 3 } else { 4 };
        (Screen::Shop { cards, relics, potions, purge_cost: Some(purge_cost) }, discarded_old_coin)
    }

    fn generate_boss_relic_screen(&mut self) -> Screen {
        let mut relics = Vec::new();
        let mut cards = Vec::new();
        if let Some(pools) = &mut self.reward_pools {
            // AbstractBGRelic.AbstractDungeonReturnRelicPatch1 returns drawFromBossRelicDeck()
            // directly without consulting vanilla canSpawn() (so BGEctoplasm can spawn in any act).
            for _ in 0..3 {
                if let Some(id) = pools.boss_relic_deck.draw() {
                    relics.push(Relic {
                        id: id.clone(), name: id,
                        counter: -1, clickable: false, pulsing: false,
                    });
                }
            }
            // Rare card reward
            for _ in 0..3 {
                if let Some(id) = pools.rare_deck.draw() {
                    cards.push(card_db::new_card(&id, false));
                }
            }
        }
        self.apply_egg_previews(&mut cards);
        Screen::BossRelic { relics, cards }
    }

    fn purgeable_cards(&self) -> Vec<Card> {
        self.deck.iter().filter(|c| is_purgeable(c)).cloned().collect()
    }

    /// Purgeable cards of one of these rarities. Curse and Status cards have rarities of
    /// their own in the mod (`CardRarity.CURSE`, `SPECIAL`), which `card_db` doesn't record.
    fn purgeable_cards_of_rarity(&self, rarities: &[card_db::CardRarity]) -> Vec<Card> {
        self.purgeable_cards()
            .into_iter()
            .filter(|c| !matches!(card_type_of(c), Some(card_db::CardType::Curse | card_db::CardType::Status)))
            .filter(|c| card_db::lookup(&c.id).is_some_and(|info| rarities.contains(&info.rarity)))
            .collect()
    }

    fn transformable_cards(&self) -> Vec<Card> {
        // TransformPatch.getTransformableCards: excludes non-purgeable cards and all Curses.
        self.purgeable_cards()
            .into_iter()
            .filter(|c| card_type_of(c) != Some(card_db::CardType::Curse))
            .collect()
    }

    fn upgradeable_cards(&self) -> Vec<Card> {
        self.deck
            .iter()
            .filter(|c| !c.upgraded)
            .filter(|c| !matches!(card_type_of(c), Some(card_db::CardType::Curse | card_db::CardType::Status)))
            .cloned()
            .collect()
    }

    /// True if the out-of-combat clickable relic at `relic_idx` (`BGWar Paint` / `BGWhetstone`)
    /// is unused (`counter > -2`), allowed on the current screen (BGWarPaint.onRightClick /
    /// BGWhetstone.onRightClick: out of combat, `!isScreenUp || screen == MAP`), and has at
    /// least one upgradable card of the matching type (no-op gate).
    fn is_out_of_combat_clickable_usable(&self, relic_idx: usize, relic_id: &str) -> bool {
        if self.active_combat().is_some() {
            return false;
        }
        let screen_ok = matches!(
            self.current_screen(),
            Screen::Map { .. }
                | Screen::Rest { .. }
                | Screen::Treasure
                | Screen::ShopRoom
                | Screen::Event { .. }
                | Screen::Neow { .. }
                | Screen::Complete
        );
        if !screen_ok {
            return false;
        }
        let Some(relic) = self.relics.get(relic_idx) else {
            return false;
        };
        if relic.counter <= -2 {
            return false;
        }
        match relic_id {
            "BGWar Paint" => self.upgradeable_cards().iter().any(|c| card_type_of(c) == Some(card_db::CardType::Skill)),
            "BGWhetstone" => self.upgradeable_cards().iter().any(|c| card_type_of(c) == Some(card_db::CardType::Attack)),
            _ => false,
        }
    }

    /// The quick start screen's buttons (`Screen::QuickStart`), and whether each is on offer.
    fn quick_start_buttons(&self) -> Vec<(String, bool)> {
        let Screen::QuickStart { act, step, counter, die } = *self.current_screen() else {
            return vec![];
        };
        let on = |label: String| (label, true);
        if act == 0 {
            // `forced_start_act` (training) leaves one; acts past the run's last aren't offered.
            let offered = |start: u8| start <= self.final_act && self.forced_start_act.is_none_or(|f| f == start);
            return vec![
                ("Start Game".to_string(), offered(1)),
                ("Quick Start (skip to the City)".to_string(), offered(2)),
                ("Quick Start (skip to the Beyond)".to_string(), offered(3)),
                ("Quick Start (skip to the Ending)".to_string(), offered(4)),
            ];
        }
        let n = quick_start_quantity(step, act);
        let plural = |n: u8| if n == 1 { "" } else { "s" };
        let skip = || on("Skip".to_string());
        match step {
            1 => vec![on(format!("Obtain {n} Gold"))],
            2 | 9 => vec![on(format!("Choose {n} Cards to obtain"))],
            3 => vec![on("Transform a Card".to_string()), skip()],
            4 => {
                let Some(roll) = die else {
                    return vec![on(format!("Roll the Die. (Gain {n} random reward{})", plural(n)))];
                };
                let of = if n > 1 { format!(" ({}/{n})", counter + 1) } else { String::new() };
                match roll {
                    1 => vec![on(format!("Obtain a random Relic{of}"))],
                    2 => vec![on(format!("Transform a Card{of}")), skip()],
                    3 => vec![on(format!("Gain 1 Gold and choose a Card to obtain{of}"))],
                    4 => vec![on(format!("Gain 2 Gold and obtain a random Potion{of}"))],
                    5 => vec![on(format!("Upgrade a Card{of}"))],
                    _ => vec![on(format!("Remove a Card from your deck{of}")), skip()],
                }
            }
            5 => vec![on("Obtain a random Potion".to_string())],
            6 => vec![on(format!("Obtain {n} random Relics"))],
            7 => vec![on(format!("Choose {n} rare Card{} to obtain", plural(n)))],
            8 => vec![on(format!("Choose {n} boss Relic{}", plural(n)))],
            10 if n == 1 => vec![on("Remove a Card from your deck".to_string()), skip()],
            10 => vec![
                on("Remove 2 Cards from your deck".to_string()),
                on("Remove a Card from your deck".to_string()),
                skip(),
            ],
            11 => vec![on(format!("Upgrade {n} Cards"))],
            _ => vec![on("Visit the Merchant".to_string())],
        }
    }

    fn quick_start_actions(&self) -> Vec<Action> {
        self.quick_start_buttons()
            .into_iter()
            .enumerate()
            .filter(|(_, (_, offered))| *offered)
            .map(|(i, (label, _))| Action::PickQuickStartOption { label, choice_index: i as u8 })
            .collect()
    }

    /// `BGNeowEvent.buttonEffect` screens 99 and 100 (`BGNeowQuickStart`): each button gives
    /// its rewards, on screens over this one, and moves on to the next rewards.
    fn pick_quick_start_option(&mut self, button: u8) {
        let Screen::QuickStart { act, step, counter, die } = *self.current_screen() else { return };
        let mut effects = Vec::new();
        let mut next = Screen::QuickStart { act, step: step + 1, counter: 0, die: None };
        let n = if act == 0 { 0 } else { quick_start_quantity(step, act) };
        match (act, step) {
            (0, _) if button == 0 => {
                self.pop_screen();
                return;
            }
            (0, _) => {
                self.start_act = button + 1;
                next = Screen::QuickStart { act: button + 1, step: 1, counter: 0, die: None };
            }
            (_, 1) => effects.push(Effect::GainGold(n as u16)),
            (_, 2 | 9) => effects.extend((0..n).map(|_| Effect::ChooseCardReward)),
            (_, 3) => {
                if button == 0 {
                    effects.push(Effect::TransformFromDeck);
                }
            }
            (_, 4) => {
                // Roll the Die: the first press rolls; each later one takes that roll's reward
                // and rolls again until `n` rewards are taken (`monsterRng.random(1, 6)`).
                let mut taken = 0;
                if let Some(roll) = die {
                    taken = counter + 1;
                    let take = button == 0;
                    match roll {
                        1 => effects.push(Effect::GainRandomRelic),
                        2 if take => effects.push(Effect::TransformFromDeck),
                        3 => effects.extend([Effect::GainGold(1), Effect::ChooseCardReward]),
                        4 => effects.extend([Effect::GainGold(2), Effect::OpenNeowPotionRewards { count: 1 }]),
                        5 => effects.push(Effect::UpgradeFromDeck),
                        6 if take => effects.push(Effect::PurgeFromDeck),
                        _ => {}
                    }
                }
                if taken < n {
                    let roll = self.misc_rng.roll_die(6);
                    next = Screen::QuickStart { act, step, counter: taken, die: Some(roll) };
                }
            }
            (_, 5) => effects.push(Effect::OpenNeowPotionRewards { count: 1 }),
            (_, 6) => effects.extend((0..n).map(|_| Effect::GainRandomRelic)),
            (_, 7) => effects.extend((0..n).map(|_| Effect::ChooseRareCardReward)),
            (_, 8) => {
                effects.extend((0..n).map(|_| Effect::OpenQuickStartBossRelics));
                // Without more card rewards (Act 2), straight on to the upgrades.
                if quick_start_quantity(9, act) == 0 {
                    next = Screen::QuickStart { act, step: 11, counter: 0, die: None };
                }
            }
            (_, 10) => {
                let removed = match (n, button) {
                    (2, 0) => 2,
                    (2, 1) | (1, 0) => 1,
                    _ => 0,
                };
                if removed > 0 {
                    effects.push(Effect::PurgeFromDeckCount(removed));
                }
            }
            (_, 11) => effects.push(Effect::UpgradeFromDeckCount(n)),
            _ => {
                // Visit the Merchant: a ShopRoom on a new node (`nextRoomTransition` counts its
                // floor), and leaving it starts the act.
                self.pop_screen();
                self.floor += 1;
                let (shop, discarded_old_coin) = self.generate_shop(true);
                self.push_screen(shop);
                if discarded_old_coin {
                    self.effect_queue.push_back((Effect::GainRelic("BGDiscardedOld Coin".into()), ResolvedTarget::NoTarget));
                    self.drain_effect_queue();
                }
                self.effect_queue.push_back((Effect::EnterQuickStartAct(act), ResolvedTarget::NoTarget));
                self.wait_for_top_screen();
                return;
            }
        }
        self.set_screen(next);
        for effect in effects {
            self.effect_queue.push_back((effect, ResolvedTarget::NoTarget));
        }
        self.drain_effect_queue();
    }

    pub fn available_actions(&self) -> Vec<Action> {
        let mut actions = match self.current_screen() {
            Screen::Neow { options } => neow_actions(options),
            Screen::QuickStart { .. } => self.quick_start_actions(),
            Screen::Event { options, .. } => event_actions(options),
            Screen::Map { available_nodes, .. } => {
                let choices = self.effective_map_choices(available_nodes);
                map_actions(&choices)
            }
            Screen::CardReward { cards, skippable } => card_reward_actions(cards, *skippable),
            Screen::CombatRewards { rewards, .. } => {
                let can_claim_potion = self.has_relic("BGSozu") || self.potions.iter().any(|p| p.is_none());
                combat_reward_actions(rewards, can_claim_potion)
            }
            Screen::Grid { cards, skippable, remaining, .. } => grid_actions(cards, *skippable, *remaining),
            Screen::Rest { options } => {
                let no_rest = self.has_relic("BGCoffee Dripper");
                let no_smith = self.has_relic("BGFusion Hammer") || self.upgradeable_cards().is_empty();
                rest_actions(options, no_rest, no_smith)
            }
            Screen::Shop { cards, relics, potions, purge_cost } => {
                let can_buy_potion = !self.has_relic("BGSozu") && self.potions.iter().any(|p| p.is_none());
                shop_actions(cards, relics, potions, *purge_cost, self.gold, can_buy_potion)
            }
            Screen::BossRelic { relics, cards } => boss_relic_actions(relics, cards),
            Screen::Combat { hand, monsters, turn_order, player_energy, draw_pile, player_powers, .. } => {
                assert!(
                    self.effect_queue.is_empty() && self.waiting_effects.is_empty(),
                    "Effect queue should be empty when generating actions"
                );
                combat_actions(hand, monsters, turn_order, *player_energy, draw_pile, player_powers)
            }
            Screen::HandSelect { cards, picked_indices, min_cards, max_cards, .. } => {
                hand_select_actions(cards, picked_indices.len() as u8, *min_cards, *max_cards)
            }
            Screen::DiscardSelect { cards, .. } => {
                cards.iter().enumerate().map(|(i, (_, card))| {
                    Action::PickDiscard { card: card.clone(), choice_index: i as u8 }
                }).collect()
            }
            Screen::ExhaustSelect { cards } => {
                cards.iter().enumerate().map(|(i, (_, card))| {
                    Action::PickExhaust { card: card.clone(), choice_index: i as u8 }
                }).collect()
            }
            Screen::ScrySelect { cards, .. } => {
                let mut acts: Vec<Action> = cards.iter().map(|(orig_idx, card)| {
                    Action::PickGridCard { card: card.clone(), choice_index: *orig_idx }
                }).collect();
                acts.push(Action::Proceed);
                acts
            }
            Screen::TargetSelect { reason, .. } => {
                // Generate one PickTarget per live monster in turn order (keeping storage index).
                if let Some(Screen::Combat { monsters, turn_order, .. }) = self.screen.iter().rev()
                    .find(|s| matches!(s, Screen::Combat { .. }))
                {
                    crate::screen::monster_turn_order(monsters, turn_order)
                        .into_iter()
                        .filter(|&i| monsters[i].state == MonsterState::Alive)
                        .map(|i| Action::PickTarget {
                            reason: reason.clone(),
                            target_index: i as u8,
                            target_name: monsters[i].name.clone(),
                        })
                        .collect()
                } else {
                    vec![]
                }
            }
            Screen::ChoiceSelect { choices, .. } => {
                choices.iter().enumerate().map(|(i, (label, _))| {
                    Action::PickChoice { label: label.clone(), choice_index: i as u8 }
                }).collect()
            }
            Screen::XCostSelect { max_energy, .. } => {
                (0..=*max_energy).map(|spend| {
                    Action::PickChoice { label: format!("Spend {}", spend), choice_index: spend }
                }).collect()
            }
            Screen::AutoPlaySelect { cards, .. } => {
                cards.iter().enumerate().map(|(i, card)| {
                    Action::PickAutoPlay { card: card.clone(), choice_index: i as u8 }
                }).collect()
            }
            Screen::Complete | Screen::ShopRoom => vec![Action::Proceed],
            Screen::GameOver { .. } => vec![Action::Proceed],
            Screen::Treasure => vec![Action::OpenChest { choice_index: 0 }],
            _ => vec![],
        };

        // Mid-combat pending Courier potion (EntropicBrewPotionButton): allow using an
        // existing combat potion to open a slot before claiming the bought potion.
        if matches!(self.current_screen(), Screen::CombatRewards { .. }) && self.active_combat().is_some() {
            for (i, potion) in self.potions.iter().enumerate() {
                if let Some(p) = potion {
                    if crate::potion_db::lookup(&p.id).is_some() {
                        actions.push(Action::UsePotion { slot: i as u8, label: p.name.clone() });
                    }
                }
            }
        }

        // Potion use + die modifier / wildcard relic actions available during combat
        if let Screen::Combat {
            die_locked, die_roll, initial_die_roll, hand, player_powers, relic_states, used_powers, ..
        } = self.current_screen()
        {
            for power in unused_clickable_powers(player_powers, used_powers) {
                let index = player_powers.iter().position(|p| p.id == power.id).unwrap_or(0);
                actions.push(Action::UsePower { power_index: index as u8, power_id: power.id.clone() });
            }

            for (i, potion) in self.potions.iter().enumerate() {
                if let Some(p) = potion {
                    if crate::potion_db::lookup(&p.id).is_some() {
                        actions.push(Action::UsePotion { slot: i as u8, label: p.name.clone() });
                    }
                }
            }

            // Tentative die phase (TheDie.roll() left die unlocked because a modifier was available).
            // LockInRollButton.update() hides the button unless playerHasAnyDieChangingAbilities(),
            // so if the player discarded their only Gambler's Brew, no voluntary LockInDie is offered.
            if !*die_locked && self.has_any_die_changing_ability() {
                if let Some(initial) = initial_die_roll.or(*die_roll) {
                    let has_brew = self.potions.iter().any(|p| {
                        p.as_ref().is_some_and(|p| p.id == "BoardGame:BGGamblersBrew")
                    });
                    let mut abacus_ok = false;
                    let mut toolbox_ok = false;
                    for (i, relic) in self.relics.iter().enumerate() {
                        let uses = relic_states.get(i).map_or(0, |s| s.uses_left);
                        if relic.id == "BGGambling Chip" && uses > 0 {
                            actions.push(Action::UseRelic {
                                relic_index: i as u8,
                                relic_id: relic.id.clone(),
                                clickable_index: self.clickable_index_of(i),
                            });
                        } else if relic.id == "BGTheAbacus" && uses > 0 {
                            abacus_ok = true;
                        } else if relic.id == "BGToolbox" && uses > 0 {
                            toolbox_ok = true;
                        }
                    }
                    let abacus_face = (initial % 6) + 1;
                    let toolbox_face = if initial == 1 { 6 } else { initial - 1 };
                    for roll in 1..=6u8 {
                        let reachable = roll == initial
                            || (abacus_ok && roll == abacus_face)
                            || (toolbox_ok && roll == toolbox_face)
                            || has_brew;
                        if reachable {
                            actions.push(Action::LockInDie { roll });
                        }
                    }
                }
            }

            // Wildcard / optional die trigger powers:
            // - BGTriggerCharonsAshesPower -> BGCharonsAshes (if hand non-empty)
            // - BGTrigger2DieAbilityPower -> any NilrysCodexCompatible relic (Charon's Ashes gated on !hand.is_empty)
            // - BGTriggerAnyDieAbilityPower -> any DieControlledRelic except BGDollysMirror (Charon's Ashes gated on !hand.is_empty)
            let has_trigger_any = player_powers.iter().any(|p| p.id == "BGTriggerAnyDieAbilityPower");
            let has_trigger_two = player_powers.iter().any(|p| p.id == "BGTrigger2DieAbilityPower");
            let has_trigger_charons = player_powers.iter().any(|p| p.id == "BGTriggerCharonsAshesPower");
            if has_trigger_any || has_trigger_two || has_trigger_charons {
                for (i, relic) in self.relics.iter().enumerate() {
                    if let Some(spec) = crate::relic_db::lookup(&relic.id).and_then(|info| info.die_ability.as_ref()) {
                        let eligible = (relic.id == "BGCharonsAshes" && has_trigger_charons)
                            || (has_trigger_two && spec.is_nilrys_compatible())
                            || (has_trigger_any && !spec.cannot_copy);
                        let charons_ok = relic.id != "BGCharonsAshes" || !hand.is_empty();
                        if eligible && charons_ok {
                            actions.push(Action::UseRelic {
                                relic_index: i as u8,
                                relic_id: relic.id.clone(),
                                clickable_index: self.clickable_index_of(i),
                            });
                        }
                    }
                }
            }

            // Combat clickable relics (Batch 4): usable during player turn even before
            // die lock-in (none call forceLockInRoll), offered only when state would change.
            for (i, relic) in self.relics.iter().enumerate() {
                if crate::relic_db::is_combat_clickable(&relic.id)
                    && self.is_combat_clickable_usable(i, &relic.id)
                {
                    actions.push(Action::UseRelic {
                        relic_index: i as u8,
                        relic_id: relic.id.clone(),
                        clickable_index: self.clickable_index_of(i),
                    });
                }
            }
        }

        // Out-of-combat clickable relics (BGWar Paint / BGWhetstone)
        if self.active_combat().is_none() {
            for (i, relic) in self.relics.iter().enumerate() {
                if crate::relic_db::is_out_of_combat_clickable(&relic.id)
                    && self.is_out_of_combat_clickable_usable(i, &relic.id)
                {
                    actions.push(Action::UseRelic {
                        relic_index: i as u8,
                        relic_id: relic.id.clone(),
                        clickable_index: self.clickable_index_of(i),
                    });
                }
            }
        }

        // Potion discard available on most screens
        if !matches!(self.current_screen(), Screen::GameOver { .. })
            && !self.current_event_id().is_some_and(crate::event_db::locks_potions)
        {
            for (i, potion) in self.potions.iter().enumerate() {
                if potion.is_some() {
                    actions.push(Action::DiscardPotion { slot: i as u8 });
                }
            }
        }

        self.dedup_identical_cards(actions)
    }

    /// Drops card actions that differ from an earlier one only in which copy of
    /// an identical card they use: two Strikes in hand against two monsters give
    /// two plays, not four. Identical means the same card (id, upgrade, cost)
    /// and, for cards in hand, the same cost override; plays must also share a
    /// target. Keeps the first copy. The only difference this ignores is the
    /// order of the remaining cards in the hand, deck or pile. Using or
    /// discarding one of two identical potions is deduplicated the same way;
    /// that only changes which slot is left empty.
    fn dedup_identical_cards(&self, actions: Vec<Action>) -> Vec<Action> {
        let hand: &[HandCard] = self.screen.iter().rev()
            .find_map(|s| match s {
                Screen::Combat { hand, .. } => Some(hand.as_slice()),
                _ => None,
            })
            .unwrap_or(&[]);
        let hand_cost = |i: u8| hand.get(i as usize).and_then(|hc| hc.cost_override);
        let hand_select: &[(u8, Card)] = match self.current_screen() {
            Screen::HandSelect { cards, .. } => cards,
            _ => &[],
        };

        let potion_id = |slot: u8| self.potions.get(slot as usize).cloned().flatten().map(|p| p.id);
        let mut seen_potions = std::collections::HashSet::new();
        let mut seen = std::collections::HashSet::new();
        actions.into_iter().filter(|a| {
            // (action kind, card, cost override, target)
            let key = match a {
                Action::UsePotion { slot, .. } => return seen_potions.insert((0, potion_id(*slot))),
                Action::DiscardPotion { slot } => return seen_potions.insert((1, potion_id(*slot))),
                Action::PlayCard { card, hand_index, target_index, .. } =>
                    (0, card.clone(), hand_cost(*hand_index), *target_index),
                Action::PickHandCard { card, choice_index } => {
                    let cost = hand_select.get(*choice_index as usize)
                        .and_then(|(hand_idx, _)| hand_cost(*hand_idx));
                    (1, card.clone(), cost, None)
                }
                Action::PickDiscard { card, .. } => (2, card.clone(), None, None),
                Action::PickExhaust { card, .. } => (3, card.clone(), None, None),
                Action::PickGridCard { card, choice_index } => {
                    // On ScrySelect, each index is a distinct draw-pile position (order matters).
                    if matches!(self.current_screen(), Screen::ScrySelect { .. }) {
                        return true;
                    }
                    let _ = choice_index;
                    (4, card.clone(), None, None)
                }
                Action::PickAutoPlay { card, .. } => (5, card.clone(), None, None),
                Action::TakeCard { card, .. } => (6, card.clone(), None, None),
                _ => return true,
            };
            seen.insert(key)
        }).collect()
    }
}

fn resolve_relic_target_reason(effect: &Effect, relic_id: &str) -> Effect {
    match effect {
        Effect::DamageFixedTargetSelect { amount, reason: TargetReason::Pending } => {
            Effect::DamageFixedTargetSelect {
                amount: *amount,
                reason: TargetReason::Relic(relic_id.to_string()),
            }
        }
        Effect::ChooseOne(options) => Effect::ChooseOneForRelic {
            options,
            relic_id: relic_id.to_string(),
        },
        other => other.clone(),
    }
}

/// `BGNeowQuickStart.quickStartQuantities`: how many of each reward (by `rewardIndex`) a quick
/// start to Act 2, 3 or 4 gives.
const QUICK_START_QUANTITIES: [[u8; 3]; 12] = [
    [1, 1, 1],   // neow bonus (unused)
    [6, 7, 10],  // gold
    [4, 4, 5],   // card rewards
    [1, 1, 1],   // transform card
    [1, 3, 5],   // Roll the Die
    [1, 1, 1],   // potion
    [2, 4, 6],   // relics
    [1, 2, 2],   // rare card rewards
    [1, 2, 2],   // boss relics
    [0, 3, 5],   // more card rewards
    [0, 1, 2],   // remove card
    [2, 4, 6],   // upgrade card
];

fn quick_start_quantity(step: u8, act: u8) -> u8 {
    QUICK_START_QUANTITIES.get(step as usize).map_or(0, |row| row[(act - 2) as usize])
}

fn neow_actions(options: &[EventOption]) -> Vec<Action> {
    options
        .iter()
        .enumerate()
        .filter(|(_, opt)| !opt.disabled)
        .map(|(i, opt)| Action::PickNeowBlessing {
            label: opt.label.clone(),
            choice_index: i as u8,
            reward_type: opt.reward_type.clone(),
            drawback: opt.drawback.clone(),
        })
        .collect()
}

fn event_actions(options: &[EventOption]) -> Vec<Action> {
    options
        .iter()
        .enumerate()
        .filter(|(_, opt)| !opt.disabled)
        .map(|(i, opt)| Action::PickEventOption {
            label: opt.label.clone(),
            choice_index: i as u8,
            reward_type: opt.reward_type.clone(),
            drawback: opt.drawback.clone(),
        })
        .collect()
}

fn map_actions(nodes: &[crate::screen::MapChoice]) -> Vec<Action> {
    nodes
        .iter()
        .enumerate()
        .map(|(i, node)| Action::TravelTo {
            kind: node.kind,
            label: node.label.clone(),
            choice_index: i as u8,
        })
        .collect()
}

fn card_reward_actions(cards: &[Card], skippable: bool) -> Vec<Action> {
    let mut actions: Vec<Action> = cards
        .iter()
        .enumerate()
        .map(|(i, card)| Action::TakeCard {
            card: card.clone(),
            choice_index: i as u8,
        })
        .collect();
    if skippable {
        actions.push(Action::SkipCardReward);
    }
    actions
}

fn combat_reward_actions(rewards: &[crate::screen::Reward], can_claim_potion: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    for (i, reward) in rewards.iter().enumerate() {
        if reward.reward_type == "POTION" && !can_claim_potion {
            // Full potion slots without BGSozu: claiming does nothing (player can DiscardPotion first).
            continue;
        }
        if reward.cards.is_empty() {
            // Gold/potion/relic, or a card reward whose offer is unknown (states
            // translated from the live game): open it the usual way.
            actions.push(Action::TakeReward { choice_index: i as u8 });
        } else {
            // Known card offer: take a card directly. There is no per-reward skip;
            // leaving a card reward untaken is just Proceed (or taking something else),
            // so no action returns to the same state.
            for (j, card) in reward.cards.iter().enumerate() {
                actions.push(Action::TakeRewardCard {
                    card: card.clone(),
                    reward_index: i as u8,
                    card_index: j as u8,
                });
            }
        }
    }
    actions.push(Action::Proceed);
    actions
}

fn rest_actions(options: &[String], no_rest: bool, no_smith: bool) -> Vec<Action> {
    let actions: Vec<Action> = options
        .iter()
        .enumerate()
        .filter_map(|(i, opt)| match opt.as_str() {
            "rest" if !no_rest => Some(Action::Rest { choice_index: i as u8 }),
            "smith" if !no_smith => Some(Action::Smith { choice_index: i as u8 }),
            "rest" | "smith" => None,
            "recall" => Some(Action::Recall { choice_index: i as u8 }),
            _ => Some(Action::Rest { choice_index: i as u8 }),
        })
        .collect();
    if actions.is_empty() {
        vec![Action::Proceed]
    } else {
        actions
    }
}

/// Per-hit base damage bonus from passive attack-modifying relics:
/// - BGStrikeDummy.atDamageModify: +1 on STARTER_STRIKE only (BGStrike_R/G/B/P).
/// - BGWristBlade.atDamageModify: +1 on 0-cost Attacks (`costForTurn == 0` or
///   `freeToPlayOnce && cost != -1`, excluding X-cost cards).
fn attack_relic_bonus(relics: &[Relic], card: &Card, cost_for_turn: i8, free_to_play: bool) -> i16 {
    if card_type_of(card) != Some(card_db::CardType::Attack) {
        return 0;
    }
    let mut bonus: i16 = 0;
    if relics.iter().any(|r| r.id == "BGStrikeDummy")
        && matches!(card.id.as_str(), "BGStrike_R" | "BGStrike_G" | "BGStrike_B" | "BGStrike_P")
    {
        bonus += 1;
    }
    if relics.iter().any(|r| r.id == "BGWristBlade") {
        let base_cost = card_db::lookup(&card.id).map_or(card.cost, |i| i.effective_cost(card.upgraded));
        let is_x_cost = base_cost == -1;
        // BGWristBlade.atDamageModify: `c.costForTurn == 0 || (c.freeToPlayOnce && c.cost != -1)`
        if cost_for_turn == 0 || (free_to_play && !is_x_cost) {
            bonus += 1;
        }
    }
    bonus
}

fn apply_attack_relic_bonus(effect: &Effect, bonus: i16) -> Effect {
    if bonus == 0 {
        return effect.clone();
    }
    match effect {
        Effect::Damage(base) => Effect::Damage(base + bonus),
        Effect::DamageAll(base) => Effect::DamageAll(base + bonus),
        Effect::DamageBasedOn(source) => Effect::DamageBasedOnWithBonus { source: *source, bonus },
        Effect::DamageAllBasedOn { source, bonus: base_bonus } => {
            Effect::DamageAllBasedOn { source: *source, bonus: base_bonus + bonus }
        }
        Effect::ChooseOne(options) => Effect::ChooseOneWithBonus { options, bonus },
        Effect::ForEachInHand { filter, per_card, exhaust_matched } => {
            Effect::ForEachInHandWithBonus {
                filter: *filter,
                per_card,
                exhaust_matched: *exhaust_matched,
                bonus,
            }
        }
        Effect::XCost { per_energy, bonus: extra_hits, card_type, fixed_cost, dont_expend_energy, damage_bonus } => {
            Effect::XCost {
                per_energy,
                bonus: *extra_hits,
                card_type: *card_type,
                fixed_cost: *fixed_cost,
                dont_expend_energy: *dont_expend_energy,
                damage_bonus: damage_bonus + bonus,
            }
        }
        other => other.clone(),
    }
}

/// A played card's effects with its relic attack bonus and, for the starter Strikes and
/// Defends, the bonus to their printed damage or Block (`BGApotheosisPower`, which sets
/// `baseDamage` / `baseBlock`).
fn modified_card_effects(
    info: &card_db::CardInfo,
    card: &Card,
    attack_bonus: i16,
    player_powers: &[crate::types::Power],
) -> Vec<Effect> {
    let starter_bonus = if info.starter { power_db::starter_card_bonus(player_powers) } else { 0 };
    info.effective_effects(card.upgraded)
        .iter()
        .map(|e| match apply_attack_relic_bonus(e, attack_bonus) {
            Effect::Damage(base) => Effect::Damage(base + starter_bonus),
            Effect::Block(base) => Effect::Block(base + starter_bonus),
            other => other,
        })
        .collect()
}

/// Take a card that is being auto-played out of the hand, if it is still there.
fn take_from_hand(screen: &mut Vec<Screen>, card: &Card) {
    if let Some(Screen::Combat { hand, .. }) = find_combat_in(screen) {
        // Drawn this turn, so it is the last of any equal copies and has no cost override.
        if let Some(i) = hand.iter().rposition(|hc| hc.card == *card && hc.cost_override.is_none()) {
            hand.remove(i);
        }
    }
}

fn shop_actions(
    cards: &[ShopCard],
    relics: &[ShopRelic],
    potions: &[ShopPotion],
    purge_cost: Option<u16>,
    gold: u16,
    has_potion_slot: bool,
) -> Vec<Action> {
    let mut actions = Vec::new();
    for (i, sc) in cards.iter().enumerate() {
        if let Some(price) = sc.price {
            if gold >= price {
                actions.push(Action::BuyCard {
                    card: sc.card.clone(),
                    price,
                    choice_index: i as u8,
                });
            }
        }
    }
    for (i, sr) in relics.iter().enumerate() {
        if let Some(price) = sr.price {
            if gold >= price {
                actions.push(Action::BuyRelic {
                    relic: sr.id.clone(),
                    price,
                    choice_index: (cards.len() + i) as u8,
                });
            }
        }
    }
    if has_potion_slot {
        for (i, sp) in potions.iter().enumerate() {
            if let Some(price) = sp.price {
                if gold >= price {
                    actions.push(Action::BuyPotion {
                        potion: sp.id.clone(),
                        price,
                        choice_index: (cards.len() + relics.len() + i) as u8,
                    });
                }
            }
        }
    }
    if let Some(price) = purge_cost {
        if gold >= price {
            actions.push(Action::Purge {
                price,
                choice_index: (cards.len() + relics.len() + potions.len()) as u8,
            });
        }
    }
    actions.push(Action::LeaveShop);
    actions
}

fn boss_relic_actions(relics: &[crate::types::Relic], cards: &[Card]) -> Vec<Action> {
    let mut actions = Vec::new();
    // Can pick one relic (if any remain)
    for (i, _) in relics.iter().enumerate() {
        actions.push(Action::PickBossRelic { choice_index: i as u8 });
    }
    // Can take one card (if any remain)
    for (i, card) in cards.iter().enumerate() {
        actions.push(Action::TakeCard { card: card.clone(), choice_index: i as u8 });
    }
    if !cards.is_empty() {
        actions.push(Action::SkipCardReward);
    }
    // Can skip the whole thing
    actions.push(Action::SkipBossRelic);
    actions
}

fn grid_actions(cards: &[Card], skippable: bool, remaining: u8) -> Vec<Action> {
    // For multi-pick Grids (Astrolabe, Empty Cage, Pandora's Box, Neow REMOVE_TWO/TRANSFORM_TWO),
    // restrict to canonical increasing-index order by leaving enough cards after `i` to finish.
    let limit = if remaining > 1 && cards.len() >= remaining as usize {
        cards.len() - (remaining as usize) + 1
    } else {
        cards.len()
    };
    let mut actions: Vec<Action> = cards
        .iter()
        .take(limit)
        .enumerate()
        .map(|(i, card)| Action::PickGridCard {
            card: card.clone(),
            choice_index: i as u8,
        })
        .collect();
    if skippable {
        actions.push(Action::Skip);
    }
    actions
}

/// `CardGroup.getPurgeableCards`, for the cards that exist here.
fn is_purgeable(card: &Card) -> bool {
    !matches!(card.id.as_str(), "AscendersBane" | "BGAscendersBane")
}

/// Label of the choice to give a relic away. The two wordings give every tradeable relic its
/// own bucket in the network's hash of option labels (`py::label_bucket`); no single one does.
fn lose_relic_label(id: &str) -> String {
    if crate::relic_db::is_clickable_relic_in_mod(id) {
        format!("Pay usable relic: {id}")
    } else {
        format!("Pay: {id}")
    }
}

fn card_type_of(card: &Card) -> Option<card_db::CardType> {
    if let Some(info) = card_db::lookup(&card.id) {
        return Some(info.card_type);
    }
    match card.card_type.as_str() {
        "ATTACK" => Some(card_db::CardType::Attack),
        "SKILL" => Some(card_db::CardType::Skill),
        "POWER" => Some(card_db::CardType::Power),
        "STATUS" => Some(card_db::CardType::Status),
        "CURSE" => Some(card_db::CardType::Curse),
        _ => None,
    }
}

/// `AbstractBGCard.setCostForTurn` (line 173): only modifies cards with `costForTurn >= -1`
/// (normal and X-cost cards); unplayable cards with `cost == -2` (Status/Curse such as Wound)
/// are unaffected.
fn apply_cost_override(card: &Card, cost_override: Option<i8>) -> Option<i8> {
    let base_cost = card_db::lookup(&card.id)
        .map(|i| i.effective_cost(card.upgraded))
        .unwrap_or(card.cost);
    if base_cost >= -1 { cost_override } else { None }
}

/// Shared card playability check (`AbstractCard.canUse` / `AbstractBGCard.canUse`),
/// used by both `combat_actions` (playing from hand) and `Effect::PlayQueuedCard`
/// (auto-played and follow-up cards).
///
/// - When `autoplay` is `false`: checks energy affordability (`power_db::can_afford`), and
///   target validity is left to `combat_actions` which enumerates living targets.
/// - When `autoplay` is `true`: skips energy check, and targeted cards require `target` to
///   be an `Alive` monster (`AbstractBGCard.canUse` lines 158-166).
fn can_use_card(
    card: &Card,
    cost_override: Option<i8>,
    target: ResolvedTarget,
    hand: &[HandCard],
    monsters: &[Monster],
    draw_pile: &[Card],
    player_powers: &[crate::types::Power],
    energy: u8,
    autoplay: bool,
) -> bool {
    if !power_db::can_play_cards(player_powers) {
        return false;
    }
    let info = card_db::lookup(&card.id);
    let printed_cost = info.map(|i| i.effective_cost(card.upgraded)).unwrap_or(card.cost);
    if printed_cost < -1 {
        return false;
    }
    let card_type = info.map(|i| i.card_type).unwrap_or(card_db::CardType::Skill);
    if !autoplay {
        let base_cost = cost_override.unwrap_or(printed_cost);
        if !power_db::can_afford(base_cost, card_type, player_powers, energy) {
            return false;
        }
    }
    if let Some(cond) = info.and_then(|i| i.play_condition) {
        use card_db::PlayCondition::*;
        let is_attack = |hc: &HandCard| card_type_of(&hc.card) == Some(card_db::CardType::Attack);
        let met = match cond {
            HandAllAttacks => hand.iter().all(is_attack),
            HandNoOtherAttacks => {
                // From hand, the card itself is still in `hand` (<= 1);
                // in autoplay, it has already been removed from `hand` (== 0).
                let attack_count = hand.iter().filter(|hc| is_attack(hc)).count();
                if autoplay { attack_count == 0 } else { attack_count <= 1 }
            }
            DrawPileEmpty => draw_pile.is_empty(),
            Never => false,
        };
        if !met {
            return false;
        }
    }
    if autoplay && info.map(|i| i.target.has_target()).unwrap_or(false) {
        match target {
            ResolvedTarget::Monster(idx) => {
                monsters.get(idx as usize).map_or(false, |m| m.state == MonsterState::Alive)
            }
            _ => false,
        }
    } else {
        true
    }
}

fn combat_actions(
    hand: &[HandCard],
    monsters: &[Monster],
    turn_order: &[usize],
    energy: u8,
    draw_pile: &[Card],
    player_powers: &[crate::types::Power],
) -> Vec<Action> {
    let mut actions = Vec::new();
    if !power_db::can_play_cards(player_powers) {
        actions.push(Action::EndTurn);
        return actions;
    }
    let live_monsters: Vec<(u8, &Monster)> = crate::screen::monster_turn_order(monsters, turn_order)
        .into_iter()
        .filter(|&i| monsters[i].state == MonsterState::Alive)
        .map(|i| (i as u8, &monsters[i]))
        .collect();

    for (i, hc) in hand.iter().enumerate() {
        if !can_use_card(
            &hc.card,
            hc.cost_override,
            ResolvedTarget::NoTarget,
            hand,
            monsters,
            draw_pile,
            player_powers,
            energy,
            false,
        ) {
            continue;
        }
        let has_target = card_db::lookup(&hc.card.id)
            .map(|i| i.target.has_target())
            .unwrap_or(false);
        if has_target {
            for &(mi, ref m) in &live_monsters {
                actions.push(Action::PlayCard {
                    card: hc.card.clone(),
                    hand_index: i as u8,
                    target_index: Some(mi),
                    target_name: Some(m.name.clone()),
                });
            }
        } else {
            actions.push(Action::PlayCard {
                card: hc.card.clone(),
                hand_index: i as u8,
                target_index: None,
                target_name: None,
            });
        }
    }

    actions.push(Action::EndTurn);
    actions
}

enum EffectResult {
    Continue,
    Paused,
    CombatOver,
}

/// A card waiting in `GameActionManager.cardQueue`, which is only read once no action is left.
fn is_queued_card(effect: &Effect) -> bool {
    matches!(effect, Effect::PlayQueuedCard { .. } | Effect::PlayEndOfTurnCard { .. })
}

/// Whether `effect` is `card` waiting in the card queue while it is still in hand.
fn is_queued_from_hand(effect: &Effect, card: &Card) -> bool {
    matches!(
        effect,
        Effect::PlayQueuedCard {
            card: queued,
            mode: crate::effects::QueuedCardMode::AutoPlay { in_hand: true, .. },
            ..
        } if queued == card
    )
}

/// Queue `AttemptAutoplay` (`addToBot`). A card drawn by a power's `atEndOfTurn` comes after
/// DiscardAtEndOfTurnAction, which `AbstractRoom.endTurn` has queued by then, so it finds the
/// card gone.
fn push_autoplay_attempt(queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>, card: Card) {
    let item = (Effect::AttemptAutoplay { card }, ResolvedTarget::NoTarget);
    match queue.iter().position(|(e, _)| is_turn_barrier(e)) {
        Some(pos) if matches!(queue[pos].0, Effect::DiscardHandAtEndOfTurn) => queue.insert(pos + 1, item),
        _ => push_before_turn_barrier(queue, item),
    }
}

/// A step of the turn that starts once no action or queued card is left.
fn is_turn_barrier(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::EndPlayerTurn
            | Effect::AutoActivatePowers
            | Effect::TriggerEndOfTurnPowers
            | Effect::DiscardHandAtEndOfTurn
            | Effect::DiscardUnretainedHand(_)
            | Effect::RunMonsterTurns
            | Effect::StartPlayerTurn
    )
}

/// Insert `item` before the start of `UseCardAction.update` (Weak/Vuln tick-down,
/// `onAfterUseCard`, `onAfterCompletelyResolveCard`, card disposal, follow-up scheduling,
/// queued cards, or turn-phase barriers) so `onUseCard` `addToBot` triggers (e.g.
/// `SharpHidePower`, `BGCuriosityPower`) resolve after the card's own effects and BEFORE
/// `UseCardAction.update` (e.g. before `FeelNoPain` from exhausting the card).
fn push_before_use_card_finish(
    queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    item: (Effect, ResolvedTarget),
) {
    if let Some(pos) = queue.iter().position(|(e, _)| {
        matches!(
            e,
            Effect::TickDownAttackPowers { .. }
                | Effect::TriggerPlayerAfterPlay
                | Effect::TriggerPlayerAfterResolve { .. }
                | Effect::DisposeCard { .. }
                | Effect::ScheduleFollowUp { .. }
        ) || is_queued_card(e)
            || is_turn_barrier(e)
    }) {
        queue.insert(pos, item);
    } else {
        queue.push_back(item);
    }
}

/// Insert `item` at the back of the active action zone — before any queued cards
/// (`Effect::PlayQueuedCard`, modeling `GameActionManager.cardQueue` waiting until
/// `actions` is empty) and before turn-phase barriers. This ensures reactive triggers
/// (`CurlUp`, `SporeCloud`, `FeelNoPain`, `Juggernaut`, etc.) resolve before queued
/// auto-played or follow-up cards start.
fn push_before_turn_barrier(
    queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    item: (Effect, ResolvedTarget),
) {
    if let Some(pos) = queue.iter().position(|(e, _)| is_queued_card(e) || is_turn_barrier(e)) {
        queue.insert(pos, item);
    } else {
        queue.push_back(item);
    }
}

/// Append a `PlayQueuedCard` entry to the card-queue zone (behind all active actions and
/// any earlier queued cards in FIFO order, ahead of turn-phase barriers).
fn push_to_card_queue(
    queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    item: (Effect, ResolvedTarget),
) {
    if let Some(pos) = queue.iter().position(|(e, _)| is_turn_barrier(e)) {
        queue.insert(pos, item);
    } else {
        queue.push_back(item);
    }
}

/// Queue triggered effects, applying power self-removals immediately to prevent
/// double-triggering on multi-hit attacks (e.g. CurlUp should only fire once).
/// Queue triggered effects: back effects go to the back of the queue (ahead of any
/// pending turn-phase barrier), front effects go to the front (for immediate execution
/// before next trigger).
fn queue_triggered(
    effect_queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    triggered: power_db::TriggeredEffects,
) {
    for entry in triggered.back {
        push_before_turn_barrier(effect_queue, entry);
    }
    for entry in triggered.front.into_iter().rev() {
        effect_queue.push_front(entry);
    }
}

/// Die-controlled monsters take the move for the turn's roll, as soon as the die is rolled
/// or changed (the mod's `TheDie.setMonsterMoves` -> `DieMoveAction` -> `dieMove`).
/// Returns any `die_select_effects` declared on `MonsterInfo` for the selected moves, to be
/// queued to the front (`addToTop`, matching `BGSnecko.dieMove`).
///
/// `DieMoveAction` doesn't check for half-dead monsters, so a die changed after a Darkling
/// falls gives it a real move in place of Reincarnate.
fn set_die_roll_moves(
    monsters: &mut [crate::types::Monster],
    turn_order: &[usize],
    roll: u8,
    turn: u16,
) -> Vec<(Effect, ResolvedTarget)> {
    let mut die_select = Vec::new();
    for i in crate::screen::monster_turn_order(monsters, turn_order) {
        let monster = &mut monsters[i];
        if monster.state == MonsterState::Dead || !monster.pattern.is_die_controlled() {
            continue;
        }
        if let Some(info) = monster_db::lookup(&monster.id) {
            let move_idx = monster_db::next_move(monster.pattern, roll, turn, 0);
            monster.move_index = move_idx;
            update_monster_display(monster, info, move_idx);
            for &(target_move, effects) in info.die_select_effects {
                if target_move == move_idx {
                    for effect in effects {
                        die_select.push((effect.clone(), ResolvedTarget::Monster(i as u8)));
                    }
                }
            }
        }
    }
    die_select
}

/// Give each monster without a move pattern (unset, or not serialized) its default: the
/// encounter's own move order for that slot when the encounter lists the same monster
/// there, else the monster_db pattern (pools deal from `move_order_decks`).
fn fill_missing_patterns(
    encounter: &str,
    monsters: &mut [crate::types::Monster],
    move_order_decks: &mut monster_db::MoveOrderDecks,
) {
    let slots = encounter_db::lookup(encounter).map(|e| e.monsters).unwrap_or(&[]);
    for (i, monster) in monsters.iter_mut().enumerate() {
        if monster.pattern != monster_db::MovePattern::default() {
            continue;
        }
        let from_encounter = slots.get(i).filter(|em| em.id == monster.id).and_then(|em| em.pattern);
        if let Some(pattern) = from_encounter {
            monster.pattern = pattern;
        } else if let Some(info) = monster_db::lookup(&monster.id) {
            monster.pattern = move_order_decks.draw(info);
        }
    }
}

fn update_monster_display(monster: &mut crate::types::Monster, info: &monster_db::MonsterInfo, move_idx: u8) {
    if let Some(next_move) = info.moves.get(move_idx as usize) {
        let damage_effects: Vec<i16> = next_move.effects.iter()
            .filter_map(|e| if let Effect::Damage(d) = e { Some(*d) } else { None })
            .collect();
        let has_buff = next_move.effects.iter().any(|e| matches!(e,
            Effect::ApplyPower { .. }
                | Effect::RemovePower { .. }
                | Effect::MonsterBlock(_)
                | Effect::MonsterBlockById { .. }
                | Effect::MonsterBlockAll(_)
                | Effect::MonsterHeal(_)
                | Effect::MonsterHealFull
                | Effect::MonsterHealAll(_)
                | Effect::AddCardToPile { .. }
                | Effect::AddCardToDrawPileAtRandom { .. }
        ));

        if !damage_effects.is_empty() {
            monster.intent = if has_buff { "ATTACK_BUFF".to_string() } else { "ATTACK".to_string() };
            monster.damage = Some(damage_effects[0]);
            monster.hits = info
                .intent_hits
                .iter()
                .find(|&&(intent_move, _)| intent_move == move_idx)
                .map_or(damage_effects.len() as u8, |&(_, hits)| hits);
        } else if has_buff {
            monster.intent = "BUFF".to_string();
            monster.damage = None;
            monster.hits = 1;
        } else {
            monster.intent = "UNKNOWN".to_string();
            monster.damage = None;
            monster.hits = 1;
        }
    }
}

struct DamageResult {
    /// Monster was hit by a damage effect (even if damage was 0 or fully blocked).
    /// False if the target was already gone or ignored by an active `cannot_lose` window at 0 HP.
    hit: bool,
    /// Damage remaining after Block (passed to `onAttacked` / `MonsterOnDamaged` event value).
    unblocked_damage: u16,
    /// Actual HP lost (`hp_before - hp_after`).
    hp_lost: u16,
    /// Monster still has > 0 HP after the hit.
    survived: bool,
    /// Monster reached 0 HP and was not protected by `cannot_lose` (triggers lethal response or death).
    reached_zero: bool,
    /// Monster's block was reduced to 0 by this damage.
    block_broken: bool,
}

impl DamageResult {
    fn no_op() -> Self {
        Self {
            hit: false,
            unblocked_damage: 0,
            hp_lost: 0,
            survived: false,
            reached_zero: false,
            block_broken: false,
        }
    }
}

/// Whether damage came from an Attack card or a non-attack source.
/// Attack damage goes through the damage pipeline (Strength, Weak, Vulnerable)
/// and triggers MonsterOnHit / MonsterOnAttacked / MonsterOnAttackedSurvived powers.
/// Non-attack damage (from powers, status effects) only triggers MonsterOnDamaged (Shifting) and
/// MonsterOnNormalOrThornsDamage (CurlUp), which Attack damage does too.
#[derive(Clone, Copy)]
enum DamageKind {
    Attack,
    NonAttack,
    /// NORMAL damage with no attacker (`Effect::DamageFixedAllOwnerless`): like `NonAttack`, with
    /// MonsterOnHit and MonsterOnHitWithoutCard.
    Ownerless,
    /// `WEAKVULN_ZEROHITS` damage (`Effect::ZeroHitAttackAll`): like `Attack`, without
    /// MonsterOnNormalOrThornsDamage.
    ZeroHits,
}

/// Total HP of the monsters a half-dead monster's current move will summon
/// (e.g. Slime Boss's Split move), each scaled by `scale` as `Effect::SpawnMonster`
/// will scale it.
fn pending_summon_hp(monster: &crate::types::Monster, scale: f32) -> u32 {
    let Some(info) = monster_db::lookup(&monster.id) else {
        return 0;
    };
    let move_idx = monster_db::resolve_move_index(monster.pattern, monster.move_index) as usize;
    let Some(monster_move) = info.moves.get(move_idx) else {
        return 0;
    };
    monster_move
        .effects
        .iter()
        .map(|e| match e {
            Effect::SpawnMonster { hp, .. } => scale_hp(*hp, scale) as u32,
            _ => 0,
        })
        .sum()
}

/// Extra HP a monster brings into the fight via a `once: true` healing lethal response
/// (e.g. Champ's full heal for phase 2), or the move the response sets (the Awakened One's
/// Rebirth). Included in `fight_progress`'s total always and in remaining until the heal, so
/// progress does not drop when phase 2 begins. `scale` as in `Effect::MonsterHeal`.
fn second_life_hp(monster: &crate::types::Monster, scale: f32) -> u32 {
    let Some(info) = monster_db::lookup(&monster.id) else { return 0 };
    let Some(resp) = info.lethal_response.filter(|r| r.once) else { return 0 };
    let heal = |e: &Effect| match e {
        Effect::MonsterHealFull => monster.max_hp,
        Effect::MonsterHeal(amount) => scale_hp(*amount, scale).min(monster.max_hp),
        Effect::ReviveMonster(hp) => (*hp).min(monster.max_hp),
        _ => 0,
    };
    let set_move = |e: &Effect| match e {
        Effect::SetMonsterMove(state) => {
            info.moves.get(monster_db::resolve_move_index(monster.pattern, *state) as usize)
        }
        _ => None,
    };
    let own = resp.effects.iter();
    let from_move = resp.effects.iter().filter_map(set_move).flat_map(|m| m.effects);
    own.chain(from_move).map(|e| heal(e) as u32).sum()
}

fn apply_damage_to_monster(monster: &mut crate::types::Monster, damage: u16) -> DamageResult {
    // Champ / Time Eater "still up" window: while at 0 HP with cannot_lose active,
    // further hits before their queued heal resolves do nothing and must not kill them.
    if monster.cannot_lose && monster.hp == 0 {
        return DamageResult::no_op();
    }
    let damage = if power_db::has_modifier(power_db::PowerModifier::TakesNoDamage, &monster.powers) { 0 } else { damage };
    let hp_before = monster.hp;
    let had_block = monster.block > 0;
    let unblocked_damage = if damage <= monster.block {
        monster.block -= damage;
        0
    } else {
        let remaining = power_db::take_from_damage_pools(damage - monster.block, &mut monster.powers);
        monster.block = 0;
        monster.hp = monster.hp.saturating_sub(remaining);
        remaining
    };
    let hp_lost = hp_before - monster.hp;
    let block_broken = had_block && monster.block == 0;
    let survived = monster.hp > 0;
    let reached_zero = monster.hp == 0 && monster.state == MonsterState::Alive && !monster.cannot_lose;
    DamageResult {
        hit: true,
        unblocked_damage,
        hp_lost,
        survived,
        reached_zero,
        block_broken,
    }
}

fn get_power_amount(powers: &[crate::types::Power], power_id: &str) -> i32 {
    powers.iter().find(|p| p.id == power_id).map(|p| p.amount).unwrap_or(0)
}

/// Calculate damage after applying attacker and defender power modifiers.
/// Order: atDamageGive (Strength) → atDamageReceive (Slow +1, then Vulnerable ×2). The mod goes
/// through the defender's powers in the order it got them, and Giant Head starts with Slow.
fn calculate_damage(base: i16, attacker_powers: &[crate::types::Power], defender_powers: &[crate::types::Power]) -> u16 {
    let mut dmg = base as f32;

    dmg += get_power_amount(attacker_powers, "Strength") as f32;
    dmg += power_db::modifier_total(power_db::PowerModifier::AttackDamageDealtBonus, attacker_powers) as f32;
    dmg += power_db::modifier_total(power_db::PowerModifier::AttackDamageTakenBonus, defender_powers) as f32;

    let attacker_weak = get_power_amount(attacker_powers, "BGWeakened") > 0;
    let defender_vuln = get_power_amount(defender_powers, "BGVulnerable") > 0;

    if attacker_weak && !defender_vuln {
        dmg -= 1.0;
    } else if !attacker_weak && defender_vuln {
        dmg *= 2.0;
    }

    // BGFlightPower.atDamageFinalReceive: NORMAL attack damage above 1 becomes 1,
    // after Strength, Weak, and Vulnerable and before Block.
    if power_db::has_modifier(power_db::PowerModifier::CapAttackDamageAtOne, defender_powers) && dmg > 1.0 {
        dmg = 1.0;
    }

    dmg.floor().max(0.0) as u16
}

use crate::power_db::MAX_STRENGTH;
const MAX_BLOCK: u16 = 20;
/// Maximum Energy in the Board Game (BGIceCream.EnergyPanelMaxEnergyPatch).
const MAX_ENERGY: u8 = 6;

/// Add, stack, or remove a power on a creature's power list according to its
/// `power_db` stacking rule. `i16::MIN` always removes the power regardless of
/// stacking rule or `keep_non_positive`.
fn apply_power(powers: &mut Vec<crate::types::Power>, power_id: &str, amount: i32) {
    apply_power_with_extra_cap(powers, power_id, amount, 0);
}

/// `apply_power` to a monster, whose cap can be higher while an attack is being played
/// (`PowerInfo::extra_cap_before_tick`).
fn apply_power_to_monster(
    monster: &mut crate::types::Monster,
    monster_index: usize,
    power_id: &str,
    amount: i32,
    effect_queue: &std::collections::VecDeque<(Effect, ResolvedTarget)>,
) {
    let mut extra_cap = power_db::extra_cap_before_tick(power_id);
    if extra_cap > 0 {
        let ticks_soon = effect_queue.iter().any(|(effect, target)| match effect {
            Effect::TickDownAttackPowers { vuln_indices, .. } => {
                vuln_indices.contains(&monster_index)
                    && match target {
                        ResolvedTarget::Monster(i) => *i as usize == monster_index,
                        _ => true,
                    }
            }
            _ => false,
        }) || power_db::tick_marker(power_id).is_some_and(|marker| monster.powers.iter().any(|p| p.id == marker));
        if !ticks_soon {
            extra_cap = 0;
        }
    }
    apply_power_with_extra_cap(&mut monster.powers, power_id, amount, extra_cap);
}

fn apply_power_with_extra_cap(powers: &mut Vec<crate::types::Power>, power_id: &str, amount: i32, extra_cap: i32) {
    if amount == i16::MIN as i32 {
        powers.retain(|p| p.id != power_id);
        return;
    }

    let (rule, keep_non_positive) = power_db::stacking_rule(power_id);
    let existing = match rule {
        power_db::StackingRule::Separate => None,
        _ => powers.iter_mut().find(|p| p.id == power_id),
    };
    if let Some(existing) = existing {
        match rule {
            power_db::StackingRule::Separate => unreachable!(),
            power_db::StackingRule::Add => existing.amount += amount,
            power_db::StackingRule::AddCapped(cap) => {
                existing.amount = (existing.amount + amount).min(cap + extra_cap);
            }
            power_db::StackingRule::Replace => existing.amount = amount,
            power_db::StackingRule::KeepExisting => {}
        }
    } else if power_db::is_blocked(power_id, powers) {
        return;
    } else {
        let initial = match rule {
            power_db::StackingRule::AddCapped(cap) => amount.min(cap),
            power_db::StackingRule::Add
            | power_db::StackingRule::Replace
            | power_db::StackingRule::KeepExisting
            | power_db::StackingRule::Separate => amount,
        };
        powers.push(crate::types::Power {
            id: power_id.to_string(),
            amount: initial,
        });
    }

    if !keep_non_positive {
        powers.retain(|p| !(p.id == power_id && p.amount <= 0));
    }
}

fn hand_select_actions(cards: &[(u8, Card)], cards_picked: u8, min_cards: u8, max_cards: u8) -> Vec<Action> {
    let mut actions = Vec::new();
    if cards_picked < max_cards {
        // Canonical increasing-index order: leave enough entries after `i` to reach `min_cards`.
        let need = min_cards.saturating_sub(cards_picked) as usize;
        let limit = if need >= 1 && cards.len() >= need {
            cards.len() - need + 1
        } else {
            cards.len()
        };
        for (i, (_hand_idx, card)) in cards.iter().take(limit).enumerate() {
            actions.push(Action::PickHandCard {
                card: card.clone(),
                choice_index: i as u8,
            });
        }
    }
    if cards_picked >= min_cards {
        actions.push(Action::Skip);
    }
    actions
}

fn apply_hand_select_action(
    action: HandSelectAction,
    card: Card,
    discard_pile: &mut Vec<Card>,
    draw_pile: &mut Vec<Card>,
    effect_queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
) {
    match action {
        HandSelectAction::Exhaust => {
            effect_queue.push_front((Effect::ExhaustCard { card }, ResolvedTarget::NoTarget));
        }
        HandSelectAction::Discard => discard_pile.push(card),
        HandSelectAction::PutOnTopOfDraw => draw_pile.push(card),
        HandSelectAction::Upgrade => {
            // TODO: upgrade the card and put it back in hand
        }
        HandSelectAction::Retain => {
            // Handled directly in resolve_hand_select via Effect::DiscardUnretainedHand.
        }
    }
}

/// Consume one stack of an active repeat power matching `card_type`
/// (`BGDoubleAttackPower` / `BGBurstPower` in `BGAboutToUseCard.Patch2`).
fn consume_repeat_power(
    card_type: card_db::CardType,
    player_powers: &mut Vec<crate::types::Power>,
) -> bool {
    let modifier = match card_type {
        card_db::CardType::Attack => power_db::PowerModifier::RepeatAttack,
        card_db::CardType::Skill => power_db::PowerModifier::RepeatSkill,
        _ => return false,
    };
    if let Some(repeat_power_id) = power_db::find_active_modifier(modifier, player_powers) {
        apply_power(player_powers, &repeat_power_id, -1);
        true
    } else {
        false
    }
}

/// Card metadata passed to `play_card_effects` for queueing disposition,
/// follow-up copies (`BGDoubleAttackPower` / `BGBurstPower`), and X-cost overrides.
struct CardPlayContext<'a> {
    card: &'a Card,
    card_type: card_db::CardType,
    cost_for_turn: i8,
    /// Explicit per-turn cost override (e.g. `Some(0)` from Liquid Memories).
    cost_override: Option<i8>,
    /// Base exhaust flag (`force_exhaust || card.exhaust`), before `BGCorruptionPower`.
    base_exhaust: bool,
    rebound: bool,
    relics: &'a [Relic],
    /// The hand is empty, not counting this card.
    other_hand_empty: bool,
}

/// How a card is being queued into `play_card_effects`.
enum CardPlayMode<'a> {
    /// Played directly from hand (`Action::PlayCard`); consumes repeat power here.
    FromHand(CardPlayContext<'a>),
    /// Played from `Effect::PlayQueuedCard` (auto-played or follow-up copy); repeat power
    /// was already checked and consumed in `Effect::EnqueueQueuedCard`.
    Queued {
        ctx: CardPlayContext<'a>,
        is_autoplay: bool,
        is_repeated: bool,
        followup_xcost: Option<u8>,
    },
    /// Resolving an X-cost card's expanded per-energy effects after energy spend is known
    /// (`Effect::XCost` with `fixed_cost` or `Screen::XCostSelect`).
    XCostResolution {
        card_type: card_db::CardType,
    },
}

/// An X-cost card's effects for `reps` repetitions. With none, an attack still makes a
/// zero-hit one (`BGWhirlwindAction`, `BGSkewerAction`: `WEAKVULN_ZEROHITS`), which
/// `damage_bonus` doesn't reach.
fn resolve_xcost_effects(per_energy: &[Effect], reps: i16, damage_bonus: i16) -> Vec<Effect> {
    if reps <= 0 {
        let zero_hits = per_energy.iter().find_map(|e| match e {
            Effect::Damage(_) => Some(Effect::ZeroHitAttack),
            Effect::DamageAll(_) => Some(Effect::ZeroHitAttackAll),
            _ => None,
        });
        return zero_hits.into_iter().collect();
    }
    (0..reps)
        .flat_map(|_| per_energy.iter().map(|e| apply_attack_relic_bonus(e, damage_bonus)))
        .collect()
}

/// Shared card-play queue builder used by every way of playing a card:
/// - `Action::PlayCard` (from hand, including X-cost)
/// - `Effect::XCost` / `Screen::XCostSelect` (post-energy-selection resolution)
/// - `Effect::PlayQueuedCard` (Havoc, Distilled Chaos, and follow-up copies)
fn play_card_effects(
    effects: &[Effect],
    target: ResolvedTarget,
    player_powers: &mut Vec<crate::types::Power>,
    monsters: &[crate::types::Monster],
    effect_queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    mode: CardPlayMode<'_>,
) {
    if let CardPlayMode::XCostResolution { card_type } = mode {
        effect_queue.push_back((Effect::TriggerPlayerOnPlay { card_type }, ResolvedTarget::NoTarget));
        for effect in effects {
            effect_queue.push_back((effect.clone(), target));
        }
        if card_type == card_db::CardType::Attack {
            effect_queue.push_back((make_tick_down_attack_powers_effect(player_powers, monsters), target));
            effect_queue.push_back((Effect::ConsumeAkabeko, ResolvedTarget::NoTarget));
        }
        effect_queue.push_back((Effect::TriggerPlayerAfterPlay, ResolvedTarget::NoTarget));
        return;
    }

    let (ctx, is_autoplay, is_repeated, is_follow_up, followup_xcost) = match mode {
        CardPlayMode::FromHand(ctx) => {
            let repeated = consume_repeat_power(ctx.card_type, player_powers);
            (ctx, false, repeated, false, None)
        }
        CardPlayMode::Queued { ctx, is_autoplay, is_repeated, followup_xcost } => {
            (ctx, is_autoplay, is_repeated, !is_autoplay, followup_xcost)
        }
        CardPlayMode::XCostResolution { .. } => unreachable!(),
    };

    // Is the hand empty during card.use()? The card is still in it, unless a repeat power moved
    // it to limbo (`BGDoubleAttackPower.swapOutQueueCard`).
    let hand_empty_in_use = ctx.other_hand_empty && (is_repeated || is_follow_up);
    let effects: Vec<&Effect> = effects
        .iter()
        .flat_map(|e| match e {
            Effect::IfHandNotEmptyInUse(_) if hand_empty_in_use => &[][..],
            Effect::IfHandNotEmptyInUse(inner) => inner,
            other => std::slice::from_ref(other),
        })
        .collect();

    let is_attack = ctx.card_type == card_db::CardType::Attack;
    let is_skill = ctx.card_type == card_db::CardType::Skill;
    let corruption_exhaust = is_skill
        && power_db::has_modifier(power_db::PowerModifier::SkillsExhaust, player_powers);
    let effective_exhaust = ctx.base_exhaust || corruption_exhaust;

    // AbstractPower.onUseCard of powers that skip purged cards (BGFreeCardPower): a repeated
    // card's first copy has purgeOnUse, and Anger (`rebound`) sets it while it is used.
    let on_use_unpurged = if is_repeated || ctx.rebound {
        None
    } else {
        Some(power_db::collect_triggered_effects(
            power_db::Trigger::PlayerOnUseUnpurged,
            player_powers,
            ResolvedTarget::Player,
        ))
    };
    let on_use_unpurged_back = on_use_unpurged.map_or(vec![], |t| {
        effect_queue.extend(t.front);
        t.back
    });

    // Relic onUseCard triggers (BGBirdFacedUrn.onUseCard uses addToTop, resolving BEFORE
    // card.use() effects like BGJuggernaut; BGMummifiedHand marks a Power played).
    for item in crate::relic_db::collect_relic_triggered_effects(
        power_db::Trigger::PlayerOnPlay { card_type: ctx.card_type },
        ctx.relics,
    ) {
        effect_queue.push_back(item);
    }

    // AbstractPower.onAfterCardPlayed (CardGroup.triggerOnOtherCardPlayed): runs BEFORE
    // the card's own queued effects.
    effect_queue.push_back((Effect::TriggerPlayerOnPlayAny, ResolvedTarget::NoTarget));

    let has_xcost = effects.iter().any(|e| matches!(e, Effect::XCost { .. }));
    let mut xcost_fixed: Option<u8> = None;

    if has_xcost {
        // BGXCostCardAction priority ladder (preProcessCard lines 35-68, constructor lines 78-103):
        // 1. Repeated follow-up copy (copiedCard != null): replay copy 1's X, don't spend energy
        // 2. BGConfusionPower (amount > -1): exactEnergyCost = amount, DO spend energy
        // 3. isInAutoplay or freeToPlay() (BGCorruptionPower on Skill, BGFreeCardPower):
        //    exactEnergyCost = 0, don't spend energy
        // 4. isCostModifiedForTurn (Liquid Memories cost_override): exactEnergyCost = costForTurn
        // 5. Otherwise: open XCostSelect
        let (fixed_cost, dont_expend_energy) = if let Some(x) = followup_xcost {
            (Some(x), true)
        } else if let Some(conf) = power_db::cost_override(player_powers) {
            (Some(conf.max(0) as u8), false)
        } else if is_autoplay || power_db::is_free_to_play(ctx.card_type, player_powers) {
            (Some(0), true)
        } else if let Some(ov) = ctx.cost_override {
            (Some(ov.max(0) as u8), false)
        } else {
            (None, false)
        };
        xcost_fixed = fixed_cost;

        for effect in effects {
            let mapped = match effect {
                Effect::XCost { per_energy, bonus, card_type, damage_bonus, .. } => Effect::XCost {
                    per_energy,
                    bonus: *bonus,
                    card_type: *card_type,
                    fixed_cost,
                    dont_expend_energy,
                    damage_bonus: *damage_bonus,
                },
                other => other.clone(),
            };
            effect_queue.push_back((mapped, target));
        }
    } else {
        effect_queue.push_back((
            Effect::TriggerPlayerOnPlay { card_type: ctx.card_type },
            ResolvedTarget::NoTarget,
        ));
        for effect in effects {
            effect_queue.push_back((effect.clone(), target));
        }
        if is_attack {
            effect_queue.push_back((make_tick_down_attack_powers_effect(player_powers, monsters), target));
            effect_queue.push_back((Effect::ConsumeAkabeko, ResolvedTarget::NoTarget));
        }
        effect_queue.push_back((Effect::TriggerPlayerAfterPlay, ResolvedTarget::NoTarget));
    }
    for item in on_use_unpurged_back {
        push_before_use_card_finish(effect_queue, item);
    }

    if is_repeated {
        // BGDoubleAttackPower / BGBurstPower: copy 1 has purgeOnUse = true (skips
        // onAfterCompletelyResolveCard and DisposeCard); original card is scheduled via
        // FollowUpCardChainPatch (TargetSelectScreenAction + NewQueueCardAction).
        effect_queue.push_back((
            Effect::ScheduleFollowUp {
                card: ctx.card.clone(),
                mode: crate::effects::QueuedCardMode::FollowUp {
                    cost_for_turn: ctx.cost_for_turn,
                    cost_override: ctx.cost_override,
                    exhaust: ctx.base_exhaust,
                    xcost_energy: if has_xcost { xcost_fixed } else { None },
                },
            },
            ResolvedTarget::NoTarget,
        ));
    } else {
        // Original card: fires onAfterCompletelyResolveCard (BGAnger) unless purged
        // (`ctx.rebound` models Anger's `purgeOnUse = true` + draw pile rebound),
        // then disposes to draw pile / exhaust / discard.
        if !ctx.rebound {
            effect_queue.push_back((
                Effect::TriggerPlayerAfterResolve { card_type: ctx.card_type },
                ResolvedTarget::NoTarget,
            ));
        }
        if ctx.card_type != card_db::CardType::Power {
            effect_queue.push_back((
                Effect::DisposeCard {
                    card: ctx.card.clone(),
                    exhaust: effective_exhaust,
                    rebound: ctx.rebound,
                },
                ResolvedTarget::NoTarget,
            ));
        }
    }
}

fn make_tick_down_attack_powers_effect(
    player_powers: &[crate::types::Power],
    monsters: &[crate::types::Monster],
) -> Effect {
    let had_weak = player_powers.iter().any(|p| p.id == "BGWeakened");
    let vuln_indices: Vec<usize> = monsters
        .iter()
        .enumerate()
        .filter(|(_, m)| m.powers.iter().any(|p| p.id == "BGVulnerable"))
        .map(|(i, _)| i)
        .collect();
    Effect::TickDownAttackPowers { had_weak, vuln_indices }
}

/// Move a card to the exhaust pile and queue any on-exhaust effects: first the powers', then
/// the card's own in front of them (`CardGroup.moveToExhaustPile`). `discarding_hand` while the
/// hand is discarded at the end of the turn.
fn exhaust_card(
    card: Card,
    exhaust_pile: &mut Vec<Card>,
    player_powers: &[crate::types::Power],
    effect_queue: &mut std::collections::VecDeque<(Effect, ResolvedTarget)>,
    discarding_hand: bool,
) {
    let triggered = power_db::collect_exhaust_triggered_effects(player_powers, discarding_hand);
    queue_triggered(effect_queue, triggered);

    if let Some(info) = card_db::lookup(&card.id) {
        if let Some(effects) = info.effective_on_exhaust(card.upgraded) {
            for effect in effects.iter().rev() {
                effect_queue.push_front((effect.clone(), ResolvedTarget::NoTarget));
            }
        }
        if info.disappears_on_exhaust {
            return;
        }
    }
    exhaust_pile.push(card);
}

fn find_combat_in(screen: &mut Vec<Screen>) -> Option<&mut Screen> {
    screen.iter_mut().rev().find(|s| matches!(s, Screen::Combat { .. }))
}

/// One of the current combat's piles.
fn combat_pile(screen: &mut Vec<Screen>, pile: Pile) -> Option<&mut Vec<Card>> {
    match find_combat_in(screen) {
        Some(Screen::Combat { draw_pile, discard_pile, exhaust_pile, .. }) => Some(match pile {
            Pile::Draw => draw_pile,
            Pile::Discard => discard_pile,
            Pile::Exhaust => exhaust_pile,
        }),
        _ => None,
    }
}

/// The clickable powers (`AbstractBGPower.clickable`) that haven't been used this turn.
fn unused_clickable_powers<'a>(
    powers: &'a [crate::types::Power],
    used_powers: &[String],
) -> Vec<&'a crate::types::Power> {
    powers
        .iter()
        .filter(|p| power_db::click_ability(&p.id).is_some() && !used_powers.contains(&p.id))
        .collect()
}

/// All 20 Board Game Neow Blessing cards (`BGNeowEvent.blessing()`).
/// Each entry has 3 space-separated 2-char option codes `<drawback><reward>`.
pub const NEOW_CARDS: &[&str] = &[
    "-= -t DX", // colorless
    "-u -r DX",
    "-u -? CX",
    "-= -r D!", // colorless
    "-u -P C!",
    "-5 -? G!",
    "-= -? G%", // colorless
    "-u -5 C%",
    "-P -c G%",
    "-r -t D%",
    "-= -u GR", // colorless
    "-t -5 GR",
    "-? -c DR",
    "-? -t CU",
    "-r -5 GU",
    "-u -P DU",
    "-= -P CT", // colorless
    "-r -t 3T",
    "-t -5 C)", // colorless
    "-r -P CW",
];

fn neow_option_from_code(code: &str) -> EventOption {
    let mut chars = code.chars();
    let db_char = chars.next().unwrap_or('-');
    let rt_char = chars.next().unwrap_or('5');

    let (drawback, db_label) = match db_char {
        '-' => ("NONE", ""),
        'D' => ("LOSE_HP", "Take 2 damage "),
        '3' => ("LOSE_3_HP", "Take 3 damage "),
        'G' => ("LOSE_GOLD", "Lose 3 Gold "),
        'C' => ("CURSE", "Obtain a Curse "),
        _ => ("NONE", ""),
    };

    let (reward_type, rt_label) = match rt_char {
        '4' => ("FOUR_GOLD", "Obtain 4 Gold"),
        '5' => ("FIVE_GOLD", "Obtain 5 Gold"),
        '8' => ("EIGHT_GOLD", "Gain 8 Gold"),
        'X' => ("TEN_GOLD", "Gain 10 Gold"),
        'r' => ("REMOVE_CARD", "Remove a Card from your deck"),
        'R' => ("REMOVE_TWO", "Remove 2 Cards"),
        't' => ("TRANSFORM_CARD", "Transform a Card"),
        'T' => ("TRANSFORM_TWO_CARDS", "Transform 2 Cards"),
        'u' => ("UPGRADE_CARD", "Upgrade a Card"),
        'U' => ("UPGRADE_TWO_RANDOM", "Upgrade 2 random Cards"),
        'c' => ("CHOOSE_A_CARD", "Choose a Card to obtain"),
        'C' => ("GET_TWO_RANDOM_CARDS", "Obtain 2 random Cards"),
        'P' => ("THREE_POTIONS", "Obtain 3 random Potions"),
        '?' => ("RANDOM_RARE_CARD", "Obtain a random rare Card"),
        '!' => ("CHOOSE_RARE_CARD", "Choose a rare Card to obtain"),
        '%' => ("RELIC", "Obtain a random Relic"),
        '=' => ("CHOOSE_COLORLESS_CARD", "Choose a colorless Card to obtain"),
        '+' => ("GET_TWO_RANDOM_COLORLESS_CARDS", "Obtain 2 random colorless Cards"),
        'V' => ("CHOOSE_TWO_CARDS", "Choose 2 Cards to obtain"),
        'W' => ("CARD_GOLD_COMBO", "Choose a Card to obtain. Obtain 5 Gold"),
        ')' => ("CHOOSE_TWO_COLORLESS_CARDS", "Choose 2 colorless Cards to obtain"),
        _ => ("FIVE_GOLD", "Obtain 5 Gold"),
    };

    EventOption {
        label: format!("{}{}", db_label, rt_label),
        disabled: false,
        reward_type: Some(reward_type.to_string()),
        drawback: Some(drawback.to_string()),
    }
}

/// Draw a random Board Game Neow Blessing card (`BGNeowEvent.blessing()`).
fn generate_neow_screen(rng: &mut crate::rng::Rng) -> Screen {
    let idx = rng.gen_range(NEOW_CARDS.len() as u64) as usize;
    let options = NEOW_CARDS[idx]
        .split_whitespace()
        .map(neow_option_from_code)
        .collect();
    Screen::Neow { options }
}

#[cfg(test)]
mod batch0_tests {
    use super::*;
    use crate::types::Power;

    fn make_card(id: &str) -> Card {
        let info = card_db::lookup(id).unwrap();
        let card_type = match info.card_type {
            card_db::CardType::Attack => "ATTACK",
            card_db::CardType::Skill => "SKILL",
            card_db::CardType::Power => "POWER",
            card_db::CardType::Status => "STATUS",
            card_db::CardType::Curse => "CURSE",
        };
        Card {
            id: id.to_string(),
            name: id.to_string(),
            cost: info.cost,
            card_type: card_type.to_string(),
            upgraded: false,
        }
    }

    fn make_combat_state(hand: Vec<HandCard>, energy: u8, player_powers: Vec<Power>) -> GameState {
        let json = serde_json::json!({
            "hp": 10,
            "max_hp": 10,
            "gold": 0,
            "floor": 1,
            "act": 1,
            "ascension": 0,
            "deck": [],
            "relics": [],
            "potions": [null, null],
            "actions": [],
            "screen": {
                "type": "combat",
                "encounter": "BoardGame:Cultist",
                "monsters": [{
                    "id": "BGCultist",
                    "name": "Cultist",
                    "hp": 10,
                    "max_hp": 10,
                    "block": 0,
                    "intent": "BUFF",
                    "damage": null,
                    "hits": 1,
                    "powers": [],
                    "state": "alive",
                    "move_index": 0
                }],
                "hand": hand,
                "draw_pile": [],
                "discard_pile": [],
                "exhaust_pile": [],
                "player_block": 0,
                "player_energy": energy,
                "player_powers": player_powers,
                "turn": 1,
                "die_roll": 3,
                "die_locked": true
            }
        });
        GameState::from_json(&json.to_string()).unwrap()
    }

    fn combat_energy(state: &GameState) -> u8 {
        match state.current_screen() {
            Screen::Combat { player_energy, .. } => *player_energy,
            other => panic!("expected Combat screen, got {:?}", other),
        }
    }

    fn combat_monster_hp(state: &GameState, idx: usize) -> u16 {
        match state.current_screen() {
            Screen::Combat { monsters, .. } => monsters[idx].hp,
            other => panic!("expected Combat screen, got {:?}", other),
        }
    }

    fn combat_block(state: &GameState) -> u16 {
        match state.current_screen() {
            Screen::Combat { player_block, .. } => *player_block,
            other => panic!("expected Combat screen, got {:?}", other),
        }
    }

    #[test]
    fn all_power_ids_unchanged() {
        let expected = vec![
            "Angry",
            "BGAkabeko",
            "BGAnger",
            "BGApotheosisPower",
            "BGBeatOfDeathPower",
            "BGBerserk",
            "BGBurst",
            "BGChampPhase2WarningPower",
            "BGCombust",
            "BGConfusion",
            "BGCorruption",
            "BGCuriosityPower",
            "BGCurlUp",
            "BGDarkEmbrace",
            "BGDoubleAttack",
            "BGFlight",
            "BGFreeCardPower",
            "BGIntangible",
            "BGIntangiblePower",
            "BGInvinciblePower",
            "BGJuggernaut",
            "BGMayhemPower",
            "BGOneTurnRetain Cards",
            "BGOrbWalkerPower",
            "BGPainful Stabs",
            "BGPanachePower",
            "BGReactivePower",
            "BGRegrowPower",
            "BGSadisticPower",
            "BGSharpHide",
            "BGShiftingPower",
            "BGSlowPower",
            "BGSpiker",
            "BGSpikerProcced",
            "BGSplit",
            "BGSporeCloud",
            "BGTheBomb",
            "BGTheBomb+",
            "BGTimeEaterPhase2WarningPower",
            "BGTimeWarpPower",
            "BGTrigger2DieAbilityPower",
            "BGTriggerAnyDieAbilityPower",
            "BGTriggerCharonsAshesPower",
            "BGUncappedStrengthPower",
            "BGVulnerable",
            "BGVulnerableProcced",
            "BGWeakened",
            "Barricade",
            "Blur",
            "DemonForm",
            "Evolve",
            "Explosive",
            "Fading",
            "FeelNoPain",
            "FireBreathing",
            "LoseStrength",
            "Metallicize",
            "NoDrawPower",
            "Ritual",
            "Strength",
            "Unawakened",
        ];
        assert_eq!(power_db::all_power_ids(), expected);
    }

    #[test]
    fn stacking_add_default_and_removal() {
        let mut powers = Vec::new();
        apply_power(&mut powers, "Metallicize", 2);
        assert_eq!(powers, vec![Power { id: "Metallicize".into(), amount: 2 }]);

        apply_power(&mut powers, "Metallicize", 3);
        assert_eq!(powers, vec![Power { id: "Metallicize".into(), amount: 5 }]);

        // Dropping to 0 removes default power
        apply_power(&mut powers, "Metallicize", -5);
        assert!(powers.is_empty());

        // Explicit removal with i16::MIN
        apply_power(&mut powers, "Metallicize", 4);
        apply_power(&mut powers, "Metallicize", i16::MIN as i32);
        assert!(powers.is_empty());

        // Removing absent power is a no-op
        apply_power(&mut powers, "Metallicize", i16::MIN as i32);
        assert!(powers.is_empty());
    }

    #[test]
    fn stacking_add_capped() {
        let mut powers = Vec::new();

        // Strength cap is 8
        apply_power(&mut powers, "Strength", 6);
        apply_power(&mut powers, "Strength", 5);
        assert_eq!(powers, vec![Power { id: "Strength".into(), amount: 8 }]);

        // Initial application also respects cap
        let mut capped = Vec::new();
        apply_power(&mut capped, "__test_add_capped", 10);
        assert_eq!(capped, vec![Power { id: "__test_add_capped".into(), amount: 5 }]);

        // Negative delta reduces below cap and removes at <= 0
        apply_power(&mut capped, "__test_add_capped", -3);
        assert_eq!(capped, vec![Power { id: "__test_add_capped".into(), amount: 2 }]);
        apply_power(&mut capped, "__test_add_capped", -2);
        assert!(capped.is_empty());

        // Removal with i16::MIN
        apply_power(&mut capped, "__test_add_capped", 4);
        apply_power(&mut capped, "__test_add_capped", i16::MIN as i32);
        assert!(capped.is_empty());
    }

    #[test]
    fn stacking_replace_and_keep_non_positive() {
        // Models BGConfusionPower.stackPower / BGTimeWarpPower.stackPower:
        // replaces amount and stays at 0 and -1.
        let mut powers = Vec::new();
        apply_power(&mut powers, "__test_replace", 3);
        assert_eq!(powers, vec![Power { id: "__test_replace".into(), amount: 3 }]);

        apply_power(&mut powers, "__test_replace", 1);
        assert_eq!(powers, vec![Power { id: "__test_replace".into(), amount: 1 }]);

        // Stays at 0
        apply_power(&mut powers, "__test_replace", 0);
        assert_eq!(powers, vec![Power { id: "__test_replace".into(), amount: 0 }]);

        // Stays at -1
        apply_power(&mut powers, "__test_replace", -1);
        assert_eq!(powers, vec![Power { id: "__test_replace".into(), amount: -1 }]);

        // i16::MIN still removes it
        apply_power(&mut powers, "__test_replace", i16::MIN as i32);
        assert!(powers.is_empty());
    }

    #[test]
    fn stacking_keep_existing_and_non_positive_add() {
        // KeepExisting (models BGInvinciblePlayerPower.stackPower no-op)
        let mut powers = Vec::new();
        apply_power(&mut powers, "__test_keep_existing", 2);
        apply_power(&mut powers, "__test_keep_existing", 5);
        assert_eq!(powers, vec![Power { id: "__test_keep_existing".into(), amount: 2 }]);
        apply_power(&mut powers, "__test_keep_existing", i16::MIN as i32);
        assert!(powers.is_empty());

        // BGIntangible: KeepExisting + keep_non_positive
        apply_power(&mut powers, "BGIntangible", 0);
        assert_eq!(powers, vec![Power { id: "BGIntangible".into(), amount: 0 }]);
        apply_power(&mut powers, "BGIntangible", 1);
        assert_eq!(powers, vec![Power { id: "BGIntangible".into(), amount: 0 }]);
        apply_power(&mut powers, "BGIntangible", i16::MIN as i32);
        assert!(powers.is_empty());

        // Add + keep_non_positive: stays at 0 and -1, removed by i16::MIN
        apply_power(&mut powers, "__test_keep_non_positive", 1);
        apply_power(&mut powers, "__test_keep_non_positive", -1);
        assert_eq!(powers, vec![Power { id: "__test_keep_non_positive".into(), amount: 0 }]);
        apply_power(&mut powers, "__test_keep_non_positive", -1);
        assert_eq!(powers, vec![Power { id: "__test_keep_non_positive".into(), amount: -1 }]);
        apply_power(&mut powers, "__test_keep_non_positive", i16::MIN as i32);
        assert!(powers.is_empty());
    }

    #[test]
    fn cost_override_affordability_and_spend() {
        // Derived from AbstractCard.hasEnoughEnergy + BGConfusionPower.hasEnoughEnergyPatch
        // (returns true if amount > 0 && energy >= amount, else continues to energy >= costForTurn;
        // BGConfusionPower.canPlay does not override AbstractPower.canPlayCard) and
        // BGConfusionPower.ConfusionUseCardPatch (spends `amount`, clamped at 0 by EnergyPanel.useEnergy).

        // 1. Strike (cost 1), 2 energy, amount 3 -> playable (2 >= 1), spends 3 clamped to 0.
        let mut s = make_combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            2,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        let play_strike = s
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R"))
            .expect("Strike should be playable at 2 energy (2 >= printed cost 1)");
        s.apply(&play_strike);
        assert_eq!(combat_energy(&s), 0);

        // 2. Strike (cost 1), 0 energy, amount 3 -> not playable (0 < 3 and 0 < 1).
        let s = make_combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            0,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        assert!(!s.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. })));

        // 3. Anger (cost 0), 0 energy, amount 3 -> playable (0 >= 0), 0 energy left.
        let mut s = make_combat_state(
            vec![HandCard { card: make_card("BGAnger"), cost_override: None }],
            0,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        let play_anger = s
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGAnger"))
            .expect("Anger (cost 0) should be playable at 0 energy under amount 3");
        s.apply(&play_anger);
        assert_eq!(combat_energy(&s), 0);

        // 4. Liquid Memories Bash (cost_override = Some(0)), 0 energy, amount 3 -> playable (0 >= 0).
        let s = make_combat_state(
            vec![HandCard { card: make_card("BGBash"), cost_override: Some(0) }],
            0,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        assert!(
            s.available_actions()
                .iter()
                .any(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGBash")),
            "Liquid Memories Bash (cost_override 0) should be playable at 0 energy under amount 3"
        );

        // 5. Bash (cost 2), 1 energy, amount 1 -> playable (1 >= override 1), spends 1 -> 0 left.
        let mut s = make_combat_state(
            vec![HandCard { card: make_card("BGBash"), cost_override: None }],
            1,
            vec![Power { id: "__test_cost_override".into(), amount: 1 }],
        );
        let play_bash = s
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGBash"))
            .expect("Bash should be playable at 1 energy when cost override is 1");
        s.apply(&play_bash);
        assert_eq!(combat_energy(&s), 0);

        // 6. Bash (cost 2), 1 energy, amount 3 -> not playable (1 < 3 and 1 < 2).
        let s = make_combat_state(
            vec![HandCard { card: make_card("BGBash"), cost_override: None }],
            1,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        assert!(!s.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. })));

        // 7. When override power is at -1 (inactive, BGConfusionPower.onAfterCardPlayed),
        // printed costs and cost_override = Some(0) apply normally.
        let s = make_combat_state(
            vec![
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
                HandCard { card: make_card("BGAnger"), cost_override: None },
                HandCard { card: make_card("BGBash"), cost_override: Some(0) },
            ],
            0,
            vec![Power { id: "__test_cost_override".into(), amount: -1 }],
        );
        let playable_ids: Vec<String> = s
            .available_actions()
            .into_iter()
            .filter_map(|a| match a {
                Action::PlayCard { card, .. } => Some(card.id),
                _ => None,
            })
            .collect();
        assert_eq!(playable_ids, vec!["BGAnger", "BGBash"]);
    }

    #[test]
    fn cost_override_x_cost_card() {
        // Derived from AbstractCard.hasEnoughEnergy (costForTurn == -1 <= energy -> always true),
        // BGConfusionPower.ConfusionUseCardPatch (c.costForTurn > -1 is false for X-cost),
        // and BGXCostCardAction constructor (lines 82-88: exactEnergyCost = minEnergy =
        // maxEnergy = p.amount, dontExpendResources = false).
        let hand = vec![HandCard { card: make_card("BGWhirlwind"), cost_override: None }];

        // At 1 energy and at 0 energy with amount 2: Whirlwind is playable, executes immediately
        // without XCostSelect, hits twice (Cultist 10 -> 8 HP), and leaves 0 energy.
        for start_energy in [1u8, 0u8] {
            let mut state = make_combat_state(
                hand.clone(),
                start_energy,
                vec![Power { id: "__test_cost_override".into(), amount: 2 }],
            );
            let play_ww = state
                .available_actions()
                .into_iter()
                .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGWhirlwind"))
                .unwrap_or_else(|| {
                    panic!("BGWhirlwind should be playable at {} energy under amount 2", start_energy)
                });
            state.apply(&play_ww);
            assert!(
                matches!(state.current_screen(), Screen::Combat { .. }),
                "BGWhirlwind under cost override should not open XCostSelect"
            );
            assert_eq!(combat_energy(&state), 0);
            assert_eq!(combat_monster_hp(&state, 0), 8);
        }

        // At 3 energy with amount 2: hits twice and leaves 1 energy.
        let mut state = make_combat_state(
            hand,
            3,
            vec![Power { id: "__test_cost_override".into(), amount: 2 }],
        );
        let play_ww = state
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGWhirlwind"))
            .expect("BGWhirlwind should be playable at 3 energy under amount 2");
        state.apply(&play_ww);
        assert_eq!(combat_energy(&state), 1);
        assert_eq!(combat_monster_hp(&state, 0), 8);
    }

    #[test]
    fn cost_override_wrist_blade_uses_base_cost() {
        // Derived from BGWristBlade.atDamageModify: checks `c.costForTurn == 0`, which
        // Confusion does not modify. With Wrist Blade and cost override = 2:
        // - Anger (base_cost 0, printed 1 dmg) still gets +1 -> 2 damage.
        // - Strike (base_cost 1, printed 1 dmg) does not -> 1 damage.
        let make_wb_state = |card_id: &str| {
            let mut s = make_combat_state(
                vec![HandCard { card: make_card(card_id), cost_override: None }],
                2,
                vec![Power { id: "__test_cost_override".into(), amount: 2 }],
            );
            s.relics.push(Relic {
                id: "BGWristBlade".to_string(),
                name: "Wrist Blade".to_string(),
                counter: -1,
                clickable: false,
                pulsing: false,
            });
            s
        };

        let mut s_anger = make_wb_state("BGAnger");
        let play_anger = s_anger
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGAnger"))
            .unwrap();
        s_anger.apply(&play_anger);
        assert_eq!(combat_monster_hp(&s_anger, 0), 8, "Anger should get +1 from Wrist Blade");
        assert_eq!(combat_energy(&s_anger), 0);

        let mut s_strike = make_wb_state("BGStrike_R");
        let play_strike = s_strike
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGStrike_R"))
            .unwrap();
        s_strike.apply(&play_strike);
        assert_eq!(combat_monster_hp(&s_strike, 0), 9, "Strike should not get +1 from Wrist Blade");
        assert_eq!(combat_energy(&s_strike), 0);
    }

    #[test]
    fn cost_override_with_corruption() {
        // Derived from BGCorruptionPower.freeToPlayPatch (Skills have freeToPlay() == true),
        // BGConfusionPower.java line 2 ("Confusion+Corruption ... skills cost 0"), and
        // BGConfusionPower.ConfusionUseCardPatch line 186 (!c.freeToPlay()).
        let hand = vec![
            HandCard { card: make_card("BGDefend_R"), cost_override: None },
            HandCard { card: make_card("BGStrike_R"), cost_override: None },
        ];
        let mut state = make_combat_state(
            hand,
            0,
            vec![
                Power { id: "BGCorruption".into(), amount: 1 },
                Power { id: "__test_cost_override".into(), amount: 3 },
            ],
        );
        let actions = state.available_actions();
        let playable_ids: Vec<String> = actions
            .iter()
            .filter_map(|a| match a {
                Action::PlayCard { card, .. } => Some(card.id.clone()),
                _ => None,
            })
            .collect();
        // Skill is free (0 energy) despite override = 3; Attack still needs 1 or 3 energy (unaffordable at 0).
        assert_eq!(playable_ids, vec!["BGDefend_R"]);

        let play_defend = actions
            .into_iter()
            .find(|a| matches!(a, Action::PlayCard { card, .. } if card.id == "BGDefend_R"))
            .unwrap();
        state.apply(&play_defend);
        assert_eq!(combat_energy(&state), 0);
        assert_eq!(combat_block(&state), 1);
    }

    #[test]
    fn cost_override_unplayable_and_autoplay() {
        // Unplayable Status (Wound, cost -2) stays unplayable even with cost override = 1.
        // Auto-played card (PlayDrawnCards / Havoc) spends 0 energy even with
        // cost override = 3 (BGConfusionPower.ConfusionUseCardPatch line 186: !c.isInAutoplay).
        let mut state = make_combat_state(
            vec![HandCard { card: make_card("Wound"), cost_override: None }],
            3,
            vec![Power { id: "__test_cost_override".into(), amount: 3 }],
        );
        assert!(
            !state
                .available_actions()
                .iter()
                .any(|a| matches!(a, Action::PlayCard { .. })),
            "Wound (cost -2) must remain unplayable under cost override"
        );

        // Push a Strike onto hand and play it as Havoc's drawn card.
        if let Screen::Combat { hand, .. } = state.current_screen_mut() {
            hand.push(HandCard { card: make_card("BGStrike_R"), cost_override: None });
        }
        state
            .effect_queue
            .push_back((Effect::PlayDrawnCards { count: 1, exhaust: true, hand_before: 1 }, ResolvedTarget::NoTarget));
        state.drain_effect_queue();
        // Auto-play targets the only living monster (Cultist) and spends 0 energy.
        assert_eq!(combat_energy(&state), 3);
        assert_eq!(combat_monster_hp(&state, 0), 9);
    }

    #[test]
    fn play_limit_blocks_cards_at_zero_and_allows_end_turn() {
        // Derived from BGTimeWarpPower.canPlayCard: returns false when amount <= 0.
        let hand = vec![
            HandCard { card: make_card("BGStrike_R"), cost_override: None },
            HandCard { card: make_card("BGAnger"), cost_override: None },
        ];

        // At amount = 1, cards are playable.
        let state_ok = make_combat_state(
            hand.clone(),
            3,
            vec![Power { id: "__test_play_limit".into(), amount: 1 }],
        );
        assert!(
            state_ok
                .available_actions()
                .iter()
                .any(|a| matches!(a, Action::PlayCard { .. }))
        );

        // At amount = 0, no PlayCard actions are offered, EndTurn is still offered.
        let state_zero = make_combat_state(
            hand.clone(),
            3,
            vec![Power { id: "__test_play_limit".into(), amount: 0 }],
        );
        let actions_zero = state_zero.available_actions();
        assert!(!actions_zero.iter().any(|a| matches!(a, Action::PlayCard { .. })));
        assert_eq!(actions_zero, vec![Action::EndTurn]);

        // At amount = -1, still no PlayCard actions, EndTurn still offered.
        let state_neg = make_combat_state(
            hand,
            3,
            vec![Power { id: "__test_play_limit".into(), amount: -1 }],
        );
        let actions_neg = state_neg.available_actions();
        assert!(!actions_neg.iter().any(|a| matches!(a, Action::PlayCard { .. })));
        assert_eq!(actions_neg, vec![Action::EndTurn]);
    }
}

#[cfg(test)]
mod batch1_tests {
    use super::*;
    use crate::screen::HandCard;
    use crate::types::{Card, Monster, MonsterState, Potion, Power};

    fn make_card(id: &str) -> Card {
        let info = card_db::lookup(id).expect("card in card_db");
        let card_type = match info.card_type {
            card_db::CardType::Attack => "ATTACK",
            card_db::CardType::Skill => "SKILL",
            card_db::CardType::Power => "POWER",
            card_db::CardType::Status => "STATUS",
            card_db::CardType::Curse => "CURSE",
        };
        Card {
            id: id.to_string(),
            name: id.to_string(),
            cost: info.cost,
            card_type: card_type.to_string(),
            upgraded: false,
        }
    }

    fn make_monster(id: &str, hp: u16, max_hp: u16, block: u16, powers: Vec<Power>) -> Monster {
        let pattern = monster_db::lookup(id)
            .map(|i| i.pattern)
            .unwrap_or_default();
        Monster {
            id: id.to_string(),
            name: id.to_string(),
            hp,
            max_hp,
            block,
            intent: "ATTACK".to_string(),
            damage: Some(1),
            hits: 1,
            powers,
            state: MonsterState::Alive,
            move_index: 0,
            pattern,
            lethal_response_used: false,
            cannot_lose: false,
            x: None,
        }
    }

    fn combat_state(
        hand: Vec<HandCard>,
        draw_pile: Vec<Card>,
        monsters: Vec<Monster>,
        energy: u8,
        player_block: u16,
        player_powers: Vec<Power>,
    ) -> GameState {
        let json = serde_json::json!({
            "hp": 20,
            "max_hp": 20,
            "gold": 0,
            "floor": 1,
            "act": 1,
            "ascension": 0,
            "deck": [],
            "relics": [],
            "potions": [null, null],
            "actions": [],
            "screen": {
                "type": "combat",
                "encounter": "BoardGame:Cultist",
                "monsters": monsters,
                "hand": hand,
                "draw_pile": draw_pile,
                "discard_pile": [],
                "exhaust_pile": [],
                "player_block": player_block,
                "player_energy": energy,
                "player_powers": player_powers,
                "turn": 1,
                "die_roll": 3,
                "die_locked": true
            }
        });
        let mut s = GameState::from_json(&json.to_string()).expect("valid combat json");
        // Keep exact patterns from monsters (from_json restores monster_db patterns for non-die monsters)
        if let Screen::Combat { rng, .. } = s.current_screen_mut() {
            *rng = crate::rng::Rng::from_seed(42);
        }
        s
    }

    fn play_card_action(state: &GameState, card_id: &str, target_idx: Option<u8>) -> Action {
        state
            .available_actions()
            .into_iter()
            .find(|a| {
                matches!(
                    a,
                    Action::PlayCard { card, target_index, .. }
                    if card.id == card_id && *target_index == target_idx
                )
            })
            .unwrap_or_else(|| panic!("no PlayCard action for {} (target {:?})", card_id, target_idx))
    }

    fn player_power_amt(state: &GameState, power_id: &str) -> Option<i32> {
        match state.current_screen() {
            Screen::Combat { player_powers, .. } => {
                player_powers.iter().find(|p| p.id == power_id).map(|p| p.amount)
            }
            _ => None,
        }
    }

    fn monster_power_amt(state: &GameState, idx: usize, power_id: &str) -> Option<i32> {
        match state.current_screen() {
            Screen::Combat { monsters, .. } => {
                monsters[idx].powers.iter().find(|p| p.id == power_id).map(|p| p.amount)
            }
            _ => None,
        }
    }

    #[test]
    fn trigger_player_on_play_any_fires_before_card_effects_and_captures_xcost_confusion() {
        // Derived from AbstractPower.onAfterCardPlayed (called synchronously from
        // CardGroup.triggerOnOtherCardPlayed inside AbstractPlayer.useCard BEFORE
        // card.use() actions execute), BGConfusionPower.onAfterCardPlayed, and
        // BGXCostCardAction constructor (lines 82-88).

        // 1. Runs BEFORE card's own effects, and ONLY on player powers:
        // Player has __test_on_play_any_block(2) and 0 Block; monster also has
        // __test_on_play_any_block(5) (must be ignored). Playing BGBodySlam deals
        // damage equal to current Block -> gains 2 Block first, then deals 2 damage.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGBody Slam"), cost_override: None }],
            vec![],
            vec![make_monster(
                "BGCultist",
                10,
                10,
                0,
                vec![Power { id: "__test_on_play_any_block".into(), amount: 5 }],
            )],
            3,
            0,
            vec![Power { id: "__test_on_play_any_block".into(), amount: 2 }],
        );
        let act = play_card_action(&s, "BGBody Slam", Some(0));
        s.apply(&act);
        if let Screen::Combat { player_block, monsters, .. } = s.current_screen() {
            assert_eq!(*player_block, 2, "only player power fires PlayerOnPlayAny");
            assert_eq!(monsters[0].hp, 8, "Body Slam sees the 2 Block gained before its damage");
        } else {
            panic!("expected Combat screen");
        }

        // 2. X-cost card under Confusion (__test_confusion resets to -1 on PlayerOnPlayAny):
        // fixed_cost = 2 is captured at play time before PlayerOnPlayAny resets Confusion to -1,
        // so BGWhirlwind executes immediately without XCostSelect, hits 2 times (10 -> 8 HP),
        // spends 2 energy (3 -> 1), and Confusion ends at -1.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGWhirlwind"), cost_override: None }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, 0, vec![])],
            3,
            0,
            vec![Power { id: "__test_confusion".into(), amount: 2 }],
        );
        let act = play_card_action(&s, "BGWhirlwind", None);
        s.apply(&act);
        assert!(
            matches!(s.current_screen(), Screen::Combat { .. }),
            "X-cost under Confusion should not pause on XCostSelect"
        );
        if let Screen::Combat { player_energy, monsters, .. } = s.current_screen() {
            assert_eq!(*player_energy, 1);
            assert_eq!(monsters[0].hp, 8);
        }
        assert_eq!(
            player_power_amt(&s, "__test_confusion"),
            Some(-1),
            "BGConfusionPower.onAfterCardPlayed resets amount to -1"
        );
    }

    #[test]
    fn trigger_player_after_play_fires_after_effects_on_player_and_monsters_and_repeats_twice() {
        // Derived from UseCardAction.update() (calls onAfterUseCard on player & monster powers
        // BEFORE `if (targetCard.purgeOnUse) return;`), BGDoubleAttackPower.onAboutToUseCard,
        // BGBurstPower.onAboutToUseCard, and BGTimeWarpPower.onAfterUseCard.

        // 1. Runs AFTER card's own effects (Body Slam at 0 Block deals 0, then PlayerAfterPlay gives 2 Block)
        //    and fires on BOTH player and monster powers.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGBody Slam"), cost_override: None }],
            vec![],
            vec![make_monster(
                "BGCultist",
                10,
                10,
                0,
                vec![Power { id: "__test_after_play_monster_str".into(), amount: 1 }],
            )],
            3,
            0,
            vec![Power { id: "__test_after_play_block".into(), amount: 2 }],
        );
        let act = play_card_action(&s, "BGBody Slam", Some(0));
        s.apply(&act);
        if let Screen::Combat { player_block, monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 10, "Body Slam ran before PlayerAfterPlay granted Block");
            assert_eq!(*player_block, 2, "PlayerAfterPlay granted 2 Block after Body Slam");
        }
        assert_eq!(
            monster_power_amt(&s, 0, "Strength"),
            Some(1),
            "monster power also receives PlayerAfterPlay"
        );

        // 2. Repeated Attack (BGDoubleAttack) & repeated Skill (BGBurst) each fire PlayerAfterPlay TWICE,
        //    and X-cost card via XCostSelect fires PlayerAfterPlay once.
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
                HandCard { card: make_card("BGDefend_R"), cost_override: None },
                HandCard { card: make_card("BGWhirlwind"), cost_override: None },
            ],
            vec![],
            vec![make_monster("BGCultist", 20, 20, 0, vec![])],
            5,
            0,
            vec![
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
                Power { id: "BGDoubleAttack".into(), amount: 1 },
                Power { id: "BGBurst".into(), amount: 1 },
            ],
        );

        let play_strike = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&play_strike);
        assert_eq!(
            player_power_amt(&s, "__test_after_play_countdown"),
            Some(3),
            "BGDoubleAttack plays copiedCard + originalCard -> onAfterUseCard fires twice (5 -> 3)"
        );

        let play_defend = play_card_action(&s, "BGDefend_R", None);
        s.apply(&play_defend);
        assert_eq!(
            player_power_amt(&s, "__test_after_play_countdown"),
            Some(1),
            "BGBurst plays copiedCard + originalCard -> onAfterUseCard fires twice (3 -> 1)"
        );

        // Play X-cost Whirlwind via XCostSelect (choose 1 energy) -> countdown 1 -> 0.
        let play_ww = play_card_action(&s, "BGWhirlwind", None);
        s.apply(&play_ww);
        assert!(matches!(s.current_screen(), Screen::XCostSelect { .. }));
        s.apply(&Action::PickChoice { choice_index: 1, label: "1".into() });
        assert_eq!(
            player_power_amt(&s, "__test_after_play_countdown"),
            Some(0),
            "X-cost card fires PlayerAfterPlay once after energy choice (1 -> 0)"
        );
    }

    #[test]
    fn trigger_card_play_triggers_fire_for_havoc_and_distilled_chaos() {
        // Derived from AbstractPlayer.useCard (triggerOnOtherCardPlayed + UseCardAction.update)
        // reached via BGPlayDrawnCardAction (Havoc) and BGDistilledChaos.

        // 1. Havoc playing a targeted Body Slam (2 monsters -> pauses on TargetSelect):
        //    - Havoc fires PlayerOnPlayAny (+2 Block, total 2) and PlayerAfterPlay (countdown 5 -> 4).
        //    - Body Slam played by Havoc fires PlayerOnPlayAny (+2 Block, total 4) BEFORE Body Slam
        //      deals 4 damage (10 -> 6 HP), and fires PlayerAfterPlay (countdown 4 -> 3).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGBody Slam")],
            vec![
                make_monster("BGCultist", 10, 10, 0, vec![]),
                make_monster("BGCultist", 10, 10, 0, vec![]),
            ],
            3,
            0,
            vec![
                Power { id: "__test_on_play_any_block".into(), amount: 2 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
        );
        let play_havoc = play_card_action(&s, "BGHavoc", None);
        s.apply(&play_havoc);
        assert!(matches!(s.current_screen(), Screen::TargetSelect { .. }));
        let pick_target = s
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PickTarget { target_index: 0, .. }))
            .expect("PickTarget action for monster 0");
        s.apply(&pick_target);
        if let Screen::Combat { player_block, monsters, .. } = s.current_screen() {
            assert_eq!(*player_block, 4, "PlayerOnPlayAny fired for Havoc (+2) and Body Slam (+2)");
            assert_eq!(monsters[0].hp, 6, "Body Slam saw all 4 Block before dealing damage");
        } else {
            panic!("expected Combat screen");
        }
        assert_eq!(
            player_power_amt(&s, "__test_after_play_countdown"),
            Some(3),
            "PlayerAfterPlay fired for both Havoc and the card played by Havoc (5 -> 3)"
        );

        // 2. Distilled Chaos playing 2 cards (1 untargeted Skill + 1 targeted Attack with 1 enemy):
        let mut s = combat_state(
            vec![],
            vec![make_card("BGDefend_R"), make_card("BGBody Slam")],
            vec![make_monster("BGCultist", 20, 20, 0, vec![])],
            3,
            0,
            vec![
                Power { id: "__test_on_play_any_block".into(), amount: 2 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
        );
        s.potions[0] = Some(Potion {
            id: "BoardGame:BGDistilledChaos".into(),
            name: "Distilled Chaos".into(),
        });
        s.apply(&Action::UsePotion { slot: 0, label: "Distilled Chaos".into() });
        assert!(matches!(s.current_screen(), Screen::AutoPlaySelect { .. }));
        // Pick BGBodySlam (drawn first from top of draw_pile, index 0), which leaves Defend for
        // second place:
        // PlayerOnPlayAny grants +2 Block BEFORE Body Slam deals 2 dmg (20 -> 18).
        // Then BGDefend_R: +2 Block (OnPlayAny) + 1 Block (Defend).
        s.apply(&Action::PickAutoPlay { choice_index: 0, card: make_card("BGBody Slam") });
        if let Screen::Combat { player_block, monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 18, "Body Slam via Distilled Chaos saw +2 Block from PlayerOnPlayAny");
            assert_eq!(*player_block, 5, "2 (BodySlam OnPlayAny) + 2 (Defend OnPlayAny) + 1 (Defend)");
        } else {
            panic!("expected Combat screen");
        }
        assert_eq!(
            player_power_amt(&s, "__test_after_play_countdown"),
            Some(3),
            "Distilled Chaos fired PlayerAfterPlay for both autoplayed cards (5 -> 3)"
        );
    }

    #[test]
    fn trigger_monster_on_hit_fires_when_fully_blocked_and_ignores_non_attack() {
        // Derived from BGSpikerPower.onAttacked + SpikerReflectAction.update +
        // BGSpikerProccedPower.onAfterUseCard:
        // NORMAL damage triggers Spiker even if fully blocked (0 HP lost), applying
        // the procced power via addToTop so PlayerAfterPlay deals thorns and removes it.
        // Non-attack (THORNS / DamageFixed) does not trigger MonsterOnHit.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            vec![],
            vec![make_monster(
                "BGCultist",
                10,
                10,
                5,
                vec![Power { id: "__test_spiker".into(), amount: 2 }],
            )],
            3,
            0,
            vec![],
        );

        // Fully blocked Strike (1 dmg vs 5 Block -> 0 HP lost): Spiker still reflects 2 thorns.
        let act = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&act);
        assert_eq!(s.hp, 18, "fully blocked attack triggers MonsterOnHit -> 2 thorns via PlayerAfterPlay");
        assert_eq!(
            player_power_amt(&s, "__test_spiker_procced"),
            None,
            "procced power removed by PlayerAfterPlay"
        );
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].block, 4);
            assert_eq!(monsters[0].hp, 10);
        }

        // Non-attack damage (DamageFixed / Combust) does NOT fire MonsterOnHit.
        s.effect_queue.push_back((Effect::DamageFixed(1), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        assert_eq!(s.hp, 18, "non-attack damage must not fire MonsterOnHit");
        assert_eq!(player_power_amt(&s, "__test_spiker_procced"), None);
    }

    #[test]
    fn trigger_monster_on_attacked_survived_and_event_value_shifting() {
        // Derived from BGReactivePower.onAttacked (NORMAL damage > 0 && damage < currentHealth)
        // and BGShiftingPower.onAttacked (any damageAmount > 0 -> player gains Block == damageAmount).

        // Part A: BGReactivePower (MonsterOnAttackedSurvived -> +1 Strength)
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
                HandCard { card: make_card("BGBash"), cost_override: None },
                HandCard { card: make_card("BGFeed"), cost_override: None },
            ],
            vec![],
            vec![make_monster(
                "BGCultist",
                4,
                10,
                1,
                vec![Power { id: "__test_reactive".into(), amount: 1 }],
            )],
            5,
            0,
            vec![],
        );

        // 1. Fully blocked Strike (1 dmg vs 1 Block -> 0 HP lost): does NOT fire.
        let act = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&act);
        assert_eq!(monster_power_amt(&s, 0, "Strength"), None);

        // 2. Unblocked non-attack damage (DamageFixed 1, HP 4 -> 3): does NOT fire.
        s.effect_queue.push_back((Effect::DamageFixed(1), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        assert_eq!(monster_power_amt(&s, 0, "Strength"), None);

        // 3. Unblocked Attack that monster survives (Bash 2 dmg, HP 3 -> 1): FIRES (+1 Strength).
        let act = play_card_action(&s, "BGBash", Some(0));
        s.apply(&act);
        assert_eq!(monster_power_amt(&s, 0, "Strength"), Some(1));

        // 4. Lethal Attack (Feed 3 dmg, HP 1 -> 0): does NOT fire (Strength stays 1).
        // Add a second monster so combat stays open to inspect monster 0's powers.
        if let Screen::Combat { monsters, .. } = s.current_screen_mut() {
            monsters.push(make_monster("BGCultist", 10, 10, 0, vec![]));
        }
        let act = play_card_action(&s, "BGFeed", Some(0));
        s.apply(&act);
        assert_eq!(
            monster_power_amt(&s, 0, "Strength"),
            Some(1),
            "lethal attack must not fire MonsterOnAttackedSurvived"
        );

        // Part B: BGShiftingPower (MonsterOnDamaged with EVENT_VALUE -> player gains Block == damage)
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
                HandCard { card: make_card("BGBludgeon"), cost_override: None },
            ],
            vec![],
            vec![make_monster(
                "BGCultist",
                20,
                20,
                2,
                vec![Power { id: "__test_shifting".into(), amount: 1 }],
            )],
            5,
            0,
            vec![],
        );

        // Fully blocked Strike (1 dmg vs 2 Block -> 0 unblocked): 0 Block gained.
        let act = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&act);
        if let Screen::Combat { player_block, .. } = s.current_screen() {
            assert_eq!(*player_block, 0);
        }

        // Bludgeon (7 dmg vs remaining 1 Block -> 6 unblocked HP loss): player gains 6 Block.
        let act = play_card_action(&s, "BGBludgeon", Some(0));
        s.apply(&act);
        if let Screen::Combat { player_block, .. } = s.current_screen() {
            assert_eq!(*player_block, 6, "Shifting grants Block equal to unblocked attack damage (6)");
        }

        // Non-attack damage (DamageFixed 4 -> 4 HP loss): player gains +4 Block (6 -> 10).
        s.effect_queue.push_back((Effect::DamageFixed(4), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        if let Screen::Combat { player_block, .. } = s.current_screen() {
            assert_eq!(*player_block, 10, "Shifting also fires on non-attack HP loss (+4 Block)");
        }
    }

    #[test]
    fn trigger_monster_dealt_damage_unblocked_not_thorns() {
        // Derived from BGPainfulStabsPower.onInflictDamage:
        // if (damageAmount > 0 && info.type != DamageType.THORNS) -> add 1 Dazed to draw pile.
        let count_dazed = |s: &GameState| match s.current_screen() {
            Screen::Combat { draw_pile, .. } => draw_pile.iter().filter(|c| c.id == "Dazed").count(),
            _ => 0,
        };

        // 1. Fully blocked monster attack (JawWorm Chomp 3 dmg vs 5 Block): 0 Dazed.
        let mut s = combat_state(
            vec![],
            vec![],
            vec![make_monster(
                "BGJawWorm",
                10,
                10,
                0,
                vec![Power { id: "__test_painful_stabs".into(), amount: -1 }],
            )],
            3,
            5,
            vec![],
        );
        s.effect_queue.push_back((Effect::DamageToPlayer { base: 3, monster_index: 0 }, ResolvedTarget::Player));
        s.drain_effect_queue();
        assert_eq!(count_dazed(&s), 0, "fully blocked attack must not fire MonsterDealtDamage");

        // 2. Unblocked monster attack (3 dmg vs remaining 2 Block -> 1 unblocked): 1 Dazed.
        s.effect_queue.push_back((Effect::DamageToPlayer { base: 3, monster_index: 0 }, ResolvedTarget::Player));
        s.drain_effect_queue();
        assert_eq!(count_dazed(&s), 1, "unblocked attack damage fires MonsterDealtDamage");

        // 3. Thorns damage (Beat of Death / Sharp Hide) does NOT fire MonsterDealtDamage.
        s.effect_queue.push_back((Effect::ThornsToPlayer(2), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        assert_eq!(count_dazed(&s), 1, "thorns damage must not fire MonsterDealtDamage");

        // 4. Intangible at 0 caps unblocked damage to 0 -> does NOT fire MonsterDealtDamage.
        if let Screen::Combat { player_powers, .. } = s.current_screen_mut() {
            player_powers.push(Power { id: "BGIntangible".into(), amount: 0 });
        }
        s.effect_queue.push_back((Effect::DamageToPlayer { base: 3, monster_index: 0 }, ResolvedTarget::Player));
        s.drain_effect_queue();
        assert_eq!(count_dazed(&s), 1, "Intangible-zeroed hit must not fire MonsterDealtDamage");
    }

    #[test]
    fn trigger_monster_start_of_turn_before_move_and_end_of_round_after_moves() {
        // Derived from BGBeatOfDeathPower.atStartOfTurn (before monster's move),
        // BGZeroDamagePower.atEndOfRound (removed after all monsters act, before player's next turn),
        // and BGOrbWalkerPower.atEndOfRound (monster gains Strength after acting).
        let mut s = combat_state(
            vec![],
            vec![],
            vec![make_monster(
                "BGSpikeSlime_S", // Move 0: Tackle (1 dmg)
                10,
                10,
                0,
                vec![
                    Power { id: "__test_monster_sot_str".into(), amount: 2 },
                    Power { id: "__test_beat_of_death".into(), amount: 1 },
                    Power { id: "__test_orb_walker_eor".into(), amount: 3 },
                ],
            )],
            3,
            0,
            vec![Power { id: "__test_zero_damage_eor".into(), amount: -2 }],
        );
        s.hp = 20;

        s.apply(&Action::EndTurn);

        // Expected damage during monster turn:
        // 1. MonsterStartOfTurn: +2 Strength (0 -> 2) and 1 Thorns (20 -> 19 HP) BEFORE Tackle.
        // 2. Tackle (1 base + 2 Strength = 3 dmg, NOT +3 from EndOfRound yet): 19 -> 16 HP.
        // 3. EndOfRound: removes player's __test_zero_damage_eor, and gives monster +3 Strength (2 -> 5).
        assert_eq!(s.hp, 16, "1 thorns + (1 + 2 Str) Tackle = 4 total damage");
        assert_eq!(
            player_power_amt(&s, "__test_zero_damage_eor"),
            None,
            "EndOfRound removes player's BGZeroDamage-like power before next turn"
        );
        assert_eq!(
            monster_power_amt(&s, 0, "Strength"),
            Some(5),
            "2 from MonsterStartOfTurn + 3 from EndOfRound (applied after Tackle)"
        );
    }

    #[test]
    fn second_monster_start_of_turn_runs_before_first_monster_move() {
        // Derived from `MonsterGroup.applyPreTurnLogic` (runs `loseBlock` and
        // `applyStartOfTurnPowers` for every living monster before `MonsterGroup.takeTurn`).
        // Player starts with 2 Block:
        // - Monster 0 (`BGSpikeSlime_S`, Move 0: Tackle 1 dmg) has `__test_painful_stabs`
        //   (`MonsterDealtDamage` -> adds 1 Dazed only on unblocked damage > 0).
        // - Monster 1 (`BGGremlinWizard`, Move 0: Charging = no-op) has `__test_beat_of_death(2)`
        //   (`MonsterStartOfTurn` -> `ThornsToPlayer(2)`).
        // Because Monster 1's `MonsterStartOfTurn` strips the player's 2 Block BEFORE Monster 0
        // attacks, Monster 0's 1-damage Tackle lands unblocked (1 HP lost) and adds 1 Dazed.
        // If Monster 0 had acted first, Tackle would be fully blocked and 0 Dazed would be added.
        let mut s = combat_state(
            vec![],
            vec![],
            vec![
                make_monster(
                    "BGSpikeSlime_S",
                    10,
                    10,
                    0,
                    vec![Power { id: "__test_painful_stabs".into(), amount: 1 }],
                ),
                make_monster(
                    "BGGremlinWizard",
                    10,
                    10,
                    0,
                    vec![Power { id: "__test_beat_of_death".into(), amount: 2 }],
                ),
            ],
            3,
            2, // player_block = 2
            vec![],
        );
        s.hp = 20;

        s.apply(&Action::EndTurn);

        let dazed_count = match s.active_combat() {
            Some(Screen::Combat { hand, draw_pile, discard_pile, .. }) => {
                hand.iter().filter(|hc| hc.card.id == "Dazed").count()
                    + draw_pile.iter().filter(|c| c.id == "Dazed").count()
                    + discard_pile.iter().filter(|c| c.id == "Dazed").count()
            }
            _ => 0,
        };
        assert_eq!(s.hp, 19, "Monster 1's 2 thorns strips 2 Block, then Monster 0's 1-dmg Tackle deals 1 HP");
        assert_eq!(
            dazed_count,
            1,
            "Monster 1's MonsterStartOfTurn must break player Block before Monster 0's move so __test_painful_stabs fires"
        );
    }

    #[test]
    fn lethal_still_up_once_survives_multi_hit_counts_for_feed_and_dies_second_time() {
        // Derived from BGChamp.die / BGTimeEater.die (`cannotLose` until `CanLoseAction`,
        // `phase2` once-only) and BGFeedAction.update (`!halfDead && currentHealth <= 0`).

        // 1. Multi-hit past 0 HP: 3 HP monster hit by Whirlwind (spend 2, +2 Str -> two 3-dmg hits).
        //    Hit 1 drops 3 -> 0, sets cannot_lose & queues heal(10)+Str(1)+ClearCannotLose+SetMove(1).
        //    Hit 2 hits while at 0 HP with cannot_lose -> does nothing, must not kill or double-trigger.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGWhirlwind"), cost_override: None }],
            vec![],
            vec![make_monster("__test_still_up_once", 3, 12, 0, vec![])],
            3,
            0,
            vec![Power { id: "Strength".into(), amount: 2 }],
        );
        let act = play_card_action(&s, "BGWhirlwind", None);
        s.apply(&act);
        s.apply(&Action::PickChoice { choice_index: 2, label: "2".into() });

        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::Alive);
            assert_eq!(monsters[0].hp, 10, "healed to 10 (capped at max_hp 12), Hit 2 did nothing");
            assert!(!monsters[0].cannot_lose, "ClearMonsterCannotLose cleared cannot_lose");
            assert!(monsters[0].lethal_response_used);
            assert_eq!(monsters[0].move_index, 1, "switched to Phase 2 move");
            assert_eq!(monsters[0].damage, Some(5));
        } else {
            panic!("expected Combat screen");
        }
        assert_eq!(
            monster_power_amt(&s, 0, "Strength"),
            Some(1),
            "lethal response fired exactly once despite second hit at 0 HP"
        );

        // 2. Second kill after once-only response -> dies for real and combat ends.
        s.effect_queue.push_back((Effect::DamageFixed(10), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        assert!(
            matches!(s.current_screen(), Screen::GameOver { victory: true }),
            "second kill must defeat the once-only still-up monster"
        );

        // 3. BGFeed triggers on Phase 1 drop to 0 HP (BGFeedAction.update line 44:
        //    `currentHealth <= 0 && !halfDead`).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGFeed"), cost_override: None }],
            vec![],
            vec![make_monster("__test_still_up_once", 3, 12, 0, vec![])],
            3,
            0,
            vec![],
        );
        let act = play_card_action(&s, "BGFeed", Some(0));
        s.apply(&act);
        assert_eq!(
            player_power_amt(&s, "Strength"),
            Some(1),
            "Feed grants Strength when dropping a still-up boss to 0 HP"
        );
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 10);
        }
    }

    #[test]
    fn lethal_half_dead_once_clears_powers_revives_and_dies_second_time() {
        // Derived from BGAwakenedOne.damage, BGAwakenedOne.takeTurn (case 3),
        // BGAwakenedOne.changeState ("REBIRTH"), and BGFeedAction.update (line 43).
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGFeed"), cost_override: None },
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
            ],
            vec![],
            vec![make_monster(
                "__test_half_dead_once",
                3,
                10,
                0,
                vec![
                    Power { id: "Strength".into(), amount: 2 },
                    Power { id: "BGVulnerable".into(), amount: 1 },
                ],
            )],
            3,
            0,
            vec![],
        );

        // Kill Form 1 with Feed: goes HalfDead, clears powers, sets Rebirth move, Feed triggers.
        let act = play_card_action(&s, "BGFeed", Some(0));
        s.apply(&act);
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::HalfDead);
            assert!(monsters[0].powers.is_empty(), "clears_powers removes all powers");
            assert_eq!(monsters[0].move_index, 1, "move set to Rebirth");
            assert!(monsters[0].lethal_response_used);
        } else {
            panic!("combat must continue while monster is HalfDead");
        }
        assert_eq!(
            player_power_amt(&s, "Strength"),
            Some(1),
            "BGFeedAction counts HalfDead Awakened One as a kill"
        );
        // HalfDead monster is NOT targetable by Strike.
        assert!(
            !s.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. })),
            "HalfDead monster must not be targetable"
        );

        // End turn: HalfDead monster executes Move 1 (Rebirth -> ReviveMonster(10), SetMonsterMove(2)).
        let hp_before = s.hp;
        s.apply(&Action::EndTurn);
        assert_eq!(s.hp, hp_before, "Rebirth turn deals no damage");
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::Alive);
            assert_eq!(monsters[0].hp, 10);
            assert_eq!(monsters[0].move_index, 2, "Form 2 move set");
            assert_eq!(monsters[0].damage, Some(7));
        } else {
            panic!("expected Combat screen");
        }

        // Second kill -> dies for real (once: true).
        s.effect_queue.push_back((Effect::DamageFixed(10), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        assert!(
            matches!(s.current_screen(), Screen::GameOver { victory: true }),
            "second kill must end combat"
        );
    }

    #[test]
    fn lethal_darkling_same_id_condition_two_then_zero_and_repeatable() {
        // Derived from BGDarkling.damage (lines 201-236), BGDarkling.regrowthCheck (lines 250-267),
        // and BGFeedAction.update (line 43).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGFeed"), cost_override: None }],
            vec![],
            vec![
                make_monster("__test_darkling", 3, 8, 0, vec![Power { id: "Strength".into(), amount: 2 }]),
                make_monster("__test_darkling", 3, 8, 0, vec![]),
            ],
            3,
            0,
            vec![],
        );

        // 1. Kill D0 while D1 is Alive -> D0 goes HalfDead, powers cleared, Feed grants +1 Strength.
        let act = play_card_action(&s, "BGFeed", Some(0));
        s.apply(&act);
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::HalfDead);
            assert!(monsters[0].powers.is_empty());
            assert_eq!(monsters[1].state, MonsterState::Alive);
        } else {
            panic!("expected Combat screen");
        }
        assert_eq!(player_power_amt(&s, "Strength"), Some(1));

        // 2. End turn -> D0 executes Regrow (ReviveMonster(4)) and becomes Alive at 4 HP.
        s.apply(&Action::EndTurn);
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::Alive);
            assert_eq!(monsters[0].hp, 4);
            assert_eq!(monsters[0].move_index, 0);
        } else {
            panic!("expected Combat screen");
        }

        // 3. Kill D0 a SECOND time while D1 is still Alive (once: false -> repeatable!).
        s.effect_queue.push_back((Effect::DamageFixed(4), ResolvedTarget::Monster(0)));
        s.drain_effect_queue();
        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::HalfDead, "Darkling response is repeatable");
            assert_eq!(monsters[1].state, MonsterState::Alive);
        } else {
            panic!("expected Combat screen");
        }

        // 4. Now kill D1 (zero Alive same-ID monsters left): both D1 AND HalfDead D0 die for real!
        s.effect_queue.push_back((Effect::DamageFixed(3), ResolvedTarget::Monster(1)));
        s.drain_effect_queue();
        assert!(
            matches!(s.current_screen(), Screen::GameOver { victory: true }),
            "killing the last alive Darkling kills all HalfDead Darklings and ends combat"
        );

        // 5. AoE (DamageAll) killing two Darklings simultaneously kills both for real.
        let mut s2 = combat_state(
            vec![HandCard { card: make_card("BGCleave"), cost_override: None }],
            vec![],
            vec![
                make_monster("__test_darkling", 2, 8, 0, vec![]),
                make_monster("__test_darkling", 2, 8, 0, vec![]),
            ],
            3,
            0,
            vec![],
        );
        let act = play_card_action(&s2, "BGCleave", None);
        s2.apply(&act);
        assert!(
            matches!(s2.current_screen(), Screen::GameOver { victory: true }),
            "AoE killing all Darklings simultaneously ends combat"
        );
    }

    #[test]
    fn monster_state_serde_keeps_dead_pending_summon_alias() {
        let legacy: MonsterState = serde_json::from_str("\"dead_pending_summon\"").unwrap();
        assert_eq!(legacy, MonsterState::HalfDead);
        assert_eq!(serde_json::to_string(&MonsterState::HalfDead).unwrap(), "\"half_dead\"");
    }

    #[test]
    fn die_select_effects_fire_on_roll_and_change_not_end_of_monster_turn() {
        // Derived from BGSnecko.dieMove (addToTop ApplyPower BGConfusionPower(2/1/3) for
        // rolls 1-2 / 3-4 / 5-6), TheDie.roll, and TheDie.tentativeRoll.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGDefend_R"), cost_override: None }],
            vec![],
            vec![make_monster("__test_snecko", 23, 23, 0, vec![])],
            3,
            0,
            vec![],
        );

        // 1. RollDie sets die_roll and fires die_select_effects matching the rolled bucket.
        s.effect_queue.push_back((Effect::RollDie, ResolvedTarget::NoTarget));
        s.drain_effect_queue();
        let rolled = match s.current_screen() {
            Screen::Combat { die_roll, .. } => die_roll.expect("die rolled"),
            _ => panic!("expected Combat"),
        };
        let expected_for_roll = |r: u8| match r {
            1..=2 => 2,
            3..=4 => 1,
            _ => 3,
        };
        assert_eq!(
            player_power_amt(&s, "__test_confusion"),
            Some(expected_for_roll(rolled)),
            "RollDie triggers BGSnecko die_select_effects"
        );

        // 2. Changing the die via LockInDieRoll (when unlocked and roll differs) re-fires die_select_effects.
        let new_roll = if rolled <= 4 { 6 } else { 1 };
        if let Screen::Combat { die_locked, .. } = s.current_screen_mut() {
            *die_locked = false;
        }
        s.effect_queue.push_back((Effect::LockInDieRoll { roll: new_roll, forced: false }, ResolvedTarget::NoTarget));
        s.drain_effect_queue();
        assert_eq!(
            player_power_amt(&s, "__test_confusion"),
            Some(expected_for_roll(new_roll)),
            "changing die roll re-fires die_select_effects"
        );

        // 3. Play a card -> PlayerOnPlayAny resets __test_confusion to -1.
        let act = play_card_action(&s, "BGDefend_R", None);
        s.apply(&act);
        assert_eq!(player_power_amt(&s, "__test_confusion"), Some(-1));

        // 4. RunMonsterTurns alone (end-of-monster-turn move prediction) must NOT fire die_select_effects.
        s.effect_queue.push_back((Effect::RunMonsterTurns, ResolvedTarget::NoTarget));
        s.drain_effect_queue();
        assert_eq!(
            player_power_amt(&s, "__test_confusion"),
            Some(-1),
            "end-of-monster-turn move prediction must not fire die_select_effects"
        );
    }

    #[test]
    fn decay_monster_block_respects_barricade_and_generic_move_routing() {
        // Derived from BGSphericGuardian.usePreBattleAction (BarricadePower + 10 Block)
        // and MonsterGroup.applyPreTurnLogic (`if (!m.hasPower("Barricade")) m.loseBlock()`).
        // Also exercises generic move routing with MonsterHeal in a monster move.
        let mut s = combat_state(
            vec![],
            vec![],
            vec![
                make_monster(
                    "__test_barricade_healer",
                    5,
                    10,
                    5,
                    vec![Power { id: "Barricade".into(), amount: 1 }],
                ),
                make_monster("BGSpikeSlime_S", 5, 5, 5, vec![]),
            ],
            3,
            0,
            vec![],
        );

        s.apply(&Action::EndTurn);

        if let Screen::Combat { monsters, .. } = s.current_screen() {
            // Monster 0 (Barricade): kept 5 Block + gained 3 Block = 8, healed 5 -> 7 HP.
            assert_eq!(monsters[0].block, 8, "Barricade prevents monster block decay");
            assert_eq!(monsters[0].hp, 7, "MonsterHeal routed generically in monster move");
            // Monster 1 (no Barricade): 5 Block decayed to 0.
            assert_eq!(monsters[1].block, 0, "monster without PreventBlockDecay loses block");
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn havoc_playing_whirlwind_ticks_vulnerable_down_once() {
        // Derived from BGXCostCardAction.preProcessCard (lines 48-51: isInAutoplay sets
        // exactEnergyCost = 0, dontExpendResources = true), BGWhirlwindAction.update
        // (lines 76-78: 0 hits emits WEAKVULN_ZEROHITS), and BGVulnerableProccedPower.onAfterUseCard
        // (lines 53-59): playing Whirlwind via Havoc resolves at X = 0 without XCostSelect,
        // deals 0 damage, spends 0 extra energy, and removes exactly 1 Vulnerable stack (2 -> 1).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGWhirlwind")],
            vec![make_monster(
                "BGCultist",
                10,
                10,
                0,
                vec![Power { id: "BGVulnerable".into(), amount: 2 }],
            )],
            3,
            0,
            vec![],
        );

        let play_havoc = play_card_action(&s, "BGHavoc", None);
        s.apply(&play_havoc);

        if let Screen::Combat { monsters, player_energy, exhaust_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 10, "auto-played Whirlwind has X = 0 (0 hits)");
            assert_eq!(*player_energy, 2, "only Havoc's 1 energy is spent; Whirlwind spends 0");
            assert!(
                exhaust_pile.iter().any(|c| c.id == "BGWhirlwind"),
                "Havoc exhausts the auto-played Whirlwind"
            );
        } else {
            panic!("Havoc playing Whirlwind must resolve immediately without XCostSelect");
        }
        assert_eq!(
            monster_power_amt(&s, 0, "BGVulnerable"),
            Some(1),
            "exactly one Vulnerable stack must be removed (2 -> 1)"
        );
    }
}

#[cfg(test)]
mod card_play_fixes_tests {
    use super::*;
    use crate::screen::HandCard;
    use crate::types::{Card, Monster, MonsterState, Potion, Power, Relic};

    fn make_card_inner(id: &str, upgraded: bool) -> Card {
        let info = card_db::lookup(id).expect("card in card_db");
        let card_type = match info.card_type {
            card_db::CardType::Attack => "ATTACK",
            card_db::CardType::Skill => "SKILL",
            card_db::CardType::Power => "POWER",
            card_db::CardType::Status => "STATUS",
            card_db::CardType::Curse => "CURSE",
        };
        Card {
            id: id.to_string(),
            name: id.to_string(),
            cost: info.effective_cost(upgraded),
            card_type: card_type.to_string(),
            upgraded,
        }
    }

    fn make_card(id: &str) -> Card {
        make_card_inner(id, false)
    }

    fn make_upgraded_card(id: &str) -> Card {
        make_card_inner(id, true)
    }

    fn make_relic(id: &str) -> Relic {
        Relic {
            id: id.to_string(),
            name: id.to_string(),
            counter: -1,
            clickable: false,
            pulsing: false,
        }
    }

    fn make_monster(id: &str, hp: u16, max_hp: u16, powers: Vec<Power>) -> Monster {
        let pattern = monster_db::lookup(id)
            .map(|i| i.pattern)
            .unwrap_or_default();
        Monster {
            id: id.to_string(),
            name: id.to_string(),
            hp,
            max_hp,
            block: 0,
            intent: "ATTACK".to_string(),
            damage: Some(1),
            hits: 1,
            powers,
            state: MonsterState::Alive,
            move_index: 0,
            pattern,
            lethal_response_used: false,
            cannot_lose: false,
            x: None,
        }
    }

    fn combat_state(
        hand: Vec<HandCard>,
        draw_pile: Vec<Card>,
        monsters: Vec<Monster>,
        energy: u8,
        player_powers: Vec<Power>,
        relics: Vec<Relic>,
        potions: Vec<&str>,
    ) -> GameState {
        let potion_slots: Vec<Option<Potion>> = if potions.is_empty() {
            vec![None, None]
        } else {
            potions
                .into_iter()
                .map(|id| Some(Potion { id: id.to_string(), name: id.to_string() }))
                .collect()
        };
        let json = serde_json::json!({
            "hp": 9,
            "max_hp": 9,
            "gold": 0,
            "floor": 1,
            "act": 1,
            "ascension": 0,
            "deck": [],
            "relics": relics,
            "potions": potion_slots,
            "actions": [],
            "screen": {
                "type": "combat",
                "encounter": "BoardGame:Cultist",
                "monsters": monsters,
                "hand": hand,
                "draw_pile": draw_pile,
                "discard_pile": [],
                "exhaust_pile": [],
                "player_block": 0,
                "player_energy": energy,
                "player_powers": player_powers,
                "turn": 1,
                "die_roll": 3,
                "die_locked": true
            }
        });
        let mut s = GameState::from_json(&json.to_string()).expect("valid combat json");
        if let Screen::Combat { rng, .. } = s.current_screen_mut() {
            *rng = crate::rng::Rng::from_seed(42);
        }
        s
    }

    fn play_card_action(s: &GameState, card_id: &str, target: Option<u8>) -> Action {
        s.available_actions()
            .into_iter()
            .find(|a| {
                matches!(
                    a,
                    Action::PlayCard { card, target_index, .. }
                    if card.id == card_id && *target_index == target
                )
            })
            .unwrap_or_else(|| panic!("no PlayCard action for {card_id} target={target:?}"))
    }

    fn use_potion_action(s: &GameState, slot: u8) -> Action {
        s.available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::UsePotion { slot: sl, .. } if *sl == slot))
            .unwrap_or_else(|| panic!("no UsePotion action for slot {slot}"))
    }

    fn pick_autoplay_action(s: &GameState, card_id: &str) -> Action {
        s.available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PickAutoPlay { card, .. } if card.id == card_id))
            .unwrap_or_else(|| panic!("no PickAutoPlay action for {card_id}"))
    }

    fn pick_target_action(s: &GameState, target_idx: u8) -> Action {
        s.available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PickTarget { target_index, .. } if *target_index == target_idx))
            .unwrap_or_else(|| panic!("no PickTarget action for monster {target_idx}"))
    }

    // -------------------------------------------------------------------------
    // Item 1: Auto-played X-cost cards
    // -------------------------------------------------------------------------

    #[test]
    fn item1_havoc_autoplay_whirlwind_plus_uses_x_zero_and_keeps_bonus_hit() {
        // Derived from BGXCostCardAction.preProcessCard (lines 48-51: isInAutoplay sets
        // exactEnergyCost = 0, dontExpendResources = true) and BGWhirlwindAction.update
        // (line 52: effect = energyOnUse + extrahits).
        // Havoc (cost 1) draws BGWhirlwind+ (bonus +1 hit): no XCostSelect, X = 0,
        // 0 + 1 = 1 hit of 1 damage (10 -> 9 HP), energy 3 -> 2 (only Havoc spent).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_upgraded_card("BGWhirlwind")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        if let Screen::Combat { monsters, player_energy, exhaust_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 9, "Whirlwind+ at X=0 still gets its +1 bonus hit (10 -> 9)");
            assert_eq!(*player_energy, 2, "Havoc spends 1 energy; auto-played Whirlwind+ spends 0");
            assert!(exhaust_pile.iter().any(|c| c.id == "BGWhirlwind"));
        } else {
            panic!("expected Combat screen without XCostSelect");
        }
    }

    #[test]
    fn item1_distilled_chaos_autoplay_whirlwind_overridden_by_confusion() {
        // Derived from BGXCostCardAction.preProcessCard (lines 48-51) and constructor
        // (lines 82-88: active BGConfusionPower overrides exactEnergyCost = amount and
        // sets dontExpendResources = false, taking precedence over isInAutoplay).
        // Potions do not trigger PlayerOnPlayAny, so Confusion(2) stays active when
        // Distilled Chaos plays BGWhirlwind+ (bonus +1 hit): 2 + 1 = 3 hits (10 -> 7 HP),
        // spends 2 energy (3 -> 1), and Confusion resets to -1 via onAfterCardPlayed.
        let mut s = combat_state(
            vec![],
            vec![make_upgraded_card("BGWhirlwind")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "__test_confusion".into(), amount: 2 }],
            vec![],
            vec!["BoardGame:BGDistilledChaos"],
        );

        let use_pot = use_potion_action(&s, 0);
        s.apply(&use_pot);
        // Only the Whirlwind+ was drawn, so it is played without asking for an order
        // (BGPlayThreeDrawnCardsAction, `drawnCards.size()==1`).

        if let Screen::Combat { monsters, player_energy, player_powers, discard_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 7, "Confusion(2) overrides autoplay X=0 -> 2+1=3 hits (10 -> 7)");
            assert_eq!(*player_energy, 1, "Confusion forces spending 2 energy (3 -> 1)");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_confusion").map(|p| p.amount),
                Some(-1),
                "PlayerOnPlayAny resets Confusion to -1"
            );
            assert!(discard_pile.iter().any(|c| c.id == "BGWhirlwind"));
        } else {
            panic!("expected Combat screen without XCostSelect");
        }
    }

    // -------------------------------------------------------------------------
    // Item 2: Liquid Memories on an X-cost card (+ Wrist Blade & Confusion)
    // -------------------------------------------------------------------------

    #[test]
    fn item2_liquid_memories_whirlwind_fixes_x_zero_and_triggers_wrist_blade() {
        // Derived from BetterDiscardPileToHandAction (setCostForTurn(0)),
        // BGXCostCardAction.preProcessCard (lines 58-63: isCostModifiedForTurn fixes
        // exactEnergyCost = costForTurn = 0), and BGWristBlade.atDamageModify
        // (line 27: c.costForTurn == 0 adds +1 damage per hit).
        // Liquid Memories brings back BGWhirlwind+ with cost_override = Some(0):
        // no XCostSelect, X = 0 -> 1 bonus hit dealing 1 + 1 (Wrist Blade) = 2 damage (10 -> 8 HP),
        // energy stays 3.
        let mut s = combat_state(
            vec![HandCard { card: make_upgraded_card("BGWhirlwind"), cost_override: Some(0) }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![make_relic("BGWristBlade")],
            vec![],
        );

        let act = play_card_action(&s, "BGWhirlwind", None);
        s.apply(&act);

        if let Screen::Combat { monsters, player_energy, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 8, "Whirlwind+ at costForTurn=0: 1 hit * (1+1 Wrist Blade) = 2 dmg");
            assert_eq!(*player_energy, 3, "0 energy spent for cost_override=0 Whirlwind+");
        } else {
            panic!("Liquid Memories Whirlwind must not open XCostSelect");
        }
    }

    #[test]
    fn item2_liquid_memories_whirlwind_overridden_by_confusion() {
        // Derived from BGConfusionPower.ConfusionUseCardPatch (line 186: c.costForTurn > -1
        // spends Confusion's amount) AND BGXCostCardAction constructor (lines 82-88) ->
        // BGWhirlwindAction (line 73: !dontExpendResources spends Confusion's amount again):
        // Liquid Memories sets costForTurn = 0 (> -1), so under Confusion(2) the mod charges
        // twice (2 + 2 = 4), saturating at 0 energy.
        let mut s5 = combat_state(
            vec![HandCard { card: make_card("BGWhirlwind"), cost_override: Some(0) }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            5,
            vec![Power { id: "__test_confusion".into(), amount: 2 }],
            vec![],
            vec![],
        );

        let act5 = play_card_action(&s5, "BGWhirlwind", None);
        s5.apply(&act5);

        if let Screen::Combat { monsters, player_energy, .. } = s5.current_screen() {
            assert_eq!(monsters[0].hp, 8, "Confusion(2) overrides cost_override=0 -> 2 hits (10 -> 8)");
            assert_eq!(
                *player_energy, 1,
                "ConfusionUseCardPatch + BGWhirlwindAction charge Confusion(2) twice (5 -> 3 -> 1)"
            );
        } else {
            panic!("expected Combat screen without XCostSelect");
        }

        // Starting at 3 energy: double charge (2 + 2) stops at 0.
        let mut s3 = combat_state(
            vec![HandCard { card: make_card("BGWhirlwind"), cost_override: Some(0) }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "__test_confusion".into(), amount: 2 }],
            vec![],
            vec![],
        );
        let act3 = play_card_action(&s3, "BGWhirlwind", None);
        s3.apply(&act3);
        if let Screen::Combat { monsters, player_energy, .. } = s3.current_screen() {
            assert_eq!(monsters[0].hp, 8);
            assert_eq!(*player_energy, 0, "double charge of 2 from 3 energy stops at 0");
        } else {
            panic!("expected Combat screen without XCostSelect");
        }
    }

    // -------------------------------------------------------------------------
    // Item 3: On-play triggers — SharpHide (UseCardAction.<init>) vs Anger
    // (onAfterCompletelyResolveCard)
    // -------------------------------------------------------------------------

    #[test]
    fn item3_sharp_hide_fires_on_autoplay_and_twice_on_repeated_attack() {
        // Derived from SharpHidePower.onUseCard (called in UseCardAction.<init>):
        // 1. Playing Strike with BGDoubleAttack active plays 2 copies -> SharpHide(1)
        //    fires twice (2 thorns damage: player HP 9 -> 7).
        // 2. Playing Havoc drawing Strike -> SharpHide(1) fires on the auto-played Strike
        //    (player HP 7 -> 6).
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGStrike_R"), cost_override: None },
                HandCard { card: make_card("BGHavoc"), cost_override: None },
            ],
            vec![make_card("BGStrike_R")],
            vec![make_monster(
                "BGGuardian",
                20,
                20,
                vec![Power { id: "BGSharpHide".into(), amount: 1 }],
            )],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let play_strike = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&play_strike);
        assert_eq!(s.hp, 7, "SharpHide(1) must fire once per copy of Double-Tapped Strike (9 -> 7)");

        let play_havoc = play_card_action(&s, "BGHavoc", None);
        s.apply(&play_havoc);
        assert_eq!(s.hp, 6, "SharpHide(1) must fire on Havoc's auto-played Strike (7 -> 6)");
    }

    #[test]
    fn item3_anger_fires_once_on_repeated_skill_and_fires_on_autoplay_skill() {
        // Derived from BGAngerPower.AfterCompletelyResolveCardPatch (UseCardAction.update
        // after `if (purgeOnUse) return;`):
        // 1. BGBurst(1) + BGDefend_R: copy 1 has purgeOnUse=true (skips Anger); original
        //    copy 2 fires Anger once -> 1 thorns damage (blocked by Defend's 2 Block: 2 -> 1).
        // 2. BGHavoc drawing BGDefend_R: both Havoc (Skill) and auto-played Defend (Skill)
        //    resolve completely -> Anger fires twice (2 thorns total, 1+1 Block -> 0 Block, HP 9).
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGDefend_R"), cost_override: None },
                HandCard { card: make_card("BGHavoc"), cost_override: None },
            ],
            vec![make_card("BGDefend_R")],
            vec![make_monster(
                "BGGremlinNob",
                20,
                20,
                vec![Power { id: "BGAnger".into(), amount: 1 }],
            )],
            3,
            vec![Power { id: "BGBurst".into(), amount: 1 }],
            vec![],
            vec![],
        );

        // BGBurst repeats BGDefend_R (+1 Block twice = 2 Block), Anger fires ONCE (-1 Block -> 1).
        let play_defend = play_card_action(&s, "BGDefend_R", None);
        s.apply(&play_defend);
        if let Screen::Combat { player_block, .. } = s.current_screen() {
            assert_eq!(*player_block, 1, "Burst+Defend gives 2 Block; Anger fires ONCE (2 - 1 = 1 Block)");
            assert_eq!(s.hp, 9);
        } else {
            panic!("expected Combat screen");
        }

        // BGHavoc draws BGDefend_R (+1 Block -> 2 Block). Both Havoc and auto-played Defend
        // are Skills that completely resolve -> Anger fires TWICE (2 - 2 = 0 Block, HP still 9).
        let play_havoc = play_card_action(&s, "BGHavoc", None);
        s.apply(&play_havoc);
        if let Screen::Combat { player_block, .. } = s.current_screen() {
            assert_eq!(*player_block, 0, "Anger fires for both Havoc and auto-played Defend (2 - 2 = 0)");
            assert_eq!(s.hp, 9);
        } else {
            panic!("expected Combat screen");
        }
    }

    // -------------------------------------------------------------------------
    // Item 4: Repeat powers apply to auto-played cards
    // -------------------------------------------------------------------------

    #[test]
    fn item4_double_attack_repeats_havoc_autoplayed_attack() {
        // Derived from BGPlayDrawnCardAction (NewQueueCardAction -> 5-arg CardQueueItem)
        // patched by BGAboutToUseCard.Patch2 -> BGDoubleAttackPower.onAboutToUseCard:
        // Havoc drawing Strike while BGDoubleAttack(1) is active plays Strike twice
        // (10 -> 8 HP), consumes BGDoubleAttack, and exhausts Strike once.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGStrike_R")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        if let Screen::Combat { monsters, player_powers, exhaust_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 8, "Havoc's auto-played Strike must be repeated (2 damage: 10 -> 8)");
            assert!(
                !player_powers.iter().any(|p| p.id == "BGDoubleAttack"),
                "BGDoubleAttack(1) must be consumed"
            );
            assert_eq!(
                exhaust_pile.iter().filter(|c| c.id == "BGStrike_R").count(),
                1,
                "only the original Strike is exhausted once (copy 1 is purgeOnUse)"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn item4_burst_repeats_distilled_chaos_autoplayed_skill() {
        // Derived from BGDistilledChaosChoice / FollowUpCardChainPatch (NewQueueCardAction)
        // patched by BGAboutToUseCard.Patch2 -> BGBurstPower.onAboutToUseCard:
        // Distilled Chaos playing BGDefend_R while BGBurst(1) is active grants 2 Block
        // (1 Block per copy), consumes BGBurst, and discards Defend once.
        let mut s = combat_state(
            vec![],
            vec![make_card("BGDefend_R")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "BGBurst".into(), amount: 1 }],
            vec![],
            vec!["BoardGame:BGDistilledChaos"],
        );

        let use_pot = use_potion_action(&s, 0);
        s.apply(&use_pot);

        if let Screen::Combat { player_block, player_powers, discard_pile, .. } = s.current_screen() {
            assert_eq!(*player_block, 2, "Burst repeats Distilled Chaos Defend (1 + 1 = 2 Block)");
            assert!(!player_powers.iter().any(|p| p.id == "BGBurst"));
            assert_eq!(discard_pile.iter().filter(|c| c.id == "BGDefend_R").count(), 1);
        } else {
            panic!("expected Combat screen");
        }
    }

    // -------------------------------------------------------------------------
    // Item 5: Second copy's target (FollowUpCardChainPatch + TargetSelectScreen)
    // -------------------------------------------------------------------------

    #[test]
    fn item5_repeated_attack_lets_player_choose_new_target_for_copy_two() {
        // Derived from AbstractBGCard.FollowUpCardChainPatch (lines 341-349) and
        // TargetSelectScreen.update: when 2+ monsters survive copy 1, TargetSelect opens
        // so the player can choose a different target for copy 2.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            vec![],
            vec![
                make_monster("BGCultist", 5, 5, vec![]),
                make_monster("BGCultist", 5, 5, vec![]),
            ],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let play_strike = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&play_strike);

        // Copy 1 hit monster 0 (5 -> 4); copy 2 must pause on TargetSelect.
        assert!(
            matches!(s.current_screen(), Screen::TargetSelect { .. }),
            "2 live monsters remain -> copy 2 must open TargetSelect"
        );
        // Pick monster 1 for copy 2.
        let pick = pick_target_action(&s, 1);
        s.apply(&pick);

        if let Screen::Combat { monsters, discard_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 4, "copy 1 damaged monster 0 (5 -> 4)");
            assert_eq!(monsters[1].hp, 4, "copy 2 damaged chosen monster 1 (5 -> 4)");
            assert_eq!(discard_pile.iter().filter(|c| c.id == "BGStrike_R").count(), 1);
        } else {
            panic!("expected Combat screen after PickTarget");
        }
    }

    #[test]
    fn item5_repeated_attack_auto_targets_survivor_when_copy_one_kills() {
        // Derived from TargetSelectScreen.update (lines 107-115: monstercount == 1
        // auto-executes on the sole surviving monster without opening the screen).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            vec![],
            vec![
                make_monster("BGCultist", 1, 5, vec![]),
                make_monster("BGCultist", 5, 5, vec![]),
            ],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let play_strike = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&play_strike);

        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::Dead, "copy 1 killed monster 0");
            assert_eq!(monsters[1].hp, 4, "copy 2 auto-targeted sole survivor monster 1 (5 -> 4)");
        } else {
            panic!("expected Combat screen (auto-targeted when 1 monster remains)");
        }
    }

    #[test]
    fn item5_repeated_bash_snapshots_vulnerable_freshly_for_copy_two() {
        // Derived from BGDoubleAttackPower + AbstractBGCard.FollowUpCardChainPatch:
        // copy 1 of BGBash deals 2 dmg and applies BGVulnerable(1) (no pre-existing Vuln to tick down).
        // Copy 2 runs as a fresh card play: it sees BGVulnerable(1) -> deals 2 * 2 = 4 dmg (8 -> 4),
        // applies BGVulnerable(+1 -> 2), and ticks down the pre-existing stack (2 -> 1).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGBash"), cost_override: None }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let play_bash = play_card_action(&s, "BGBash", Some(0));
        s.apply(&play_bash);

        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 4, "Bash copy 1 deals 2 + Vuln(1), copy 2 deals 4 (10 -> 4)");
            assert_eq!(
                monsters[0].powers.iter().find(|p| p.id == "BGVulnerable").map(|p| p.amount),
                Some(1),
                "copy 2 applies +1 Vuln (1 -> 2) and ticks down the 1 stack present at copy 2 start (2 -> 1)"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    // -------------------------------------------------------------------------
    // Item 6: Relic onUseCard triggers (BGBirdFacedUrn)
    // -------------------------------------------------------------------------

    #[test]
    fn item6_bird_faced_urn_triggers_on_hand_and_autoplayed_power() {
        // Derived from BGBirdFacedUrn.onUseCard (called in UseCardAction.<init> via
        // addToTop): fires on every Power played, including via Havoc and Distilled Chaos.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGInflame")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![make_relic("BGBird Faced Urn")],
            vec![],
        );

        let play_havoc = play_card_action(&s, "BGHavoc", None);
        s.apply(&play_havoc);

        if let Screen::Combat { player_block, player_powers, .. } = s.current_screen() {
            assert_eq!(*player_block, 1, "BGBird Faced Urn grants 1 Block on auto-played BGInflame");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "Strength").map(|p| p.amount),
                Some(1),
                "BGInflame still applies Strength(1)"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn item5_repeated_xcost_replays_chosen_x_for_free() {
        // Derived from BGXCostCardAction constructor (lines 97-102: copiedCard != null
        // reuses copy 1's energyOnUse and sets dontExpendResources = true):
        // BGDoubleAttack(1) + BGWhirlwind from hand with 3 energy, picking X = 2 ->
        // copy 1 spends 2 energy (3 -> 1) and hits twice; copy 2 replays X = 2 for free
        // (energy stays 1) and hits twice more (total 4 damage: 10 -> 6 HP).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGWhirlwind"), cost_override: None }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let play_ww = play_card_action(&s, "BGWhirlwind", None);
        s.apply(&play_ww);
        assert!(matches!(s.current_screen(), Screen::XCostSelect { .. }));
        s.apply(&Action::PickChoice { choice_index: 2, label: "2".into() });

        if let Screen::Combat { monsters, player_energy, discard_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 6, "2 hits from copy 1 + 2 free hits from copy 2 = 4 dmg (10 -> 6)");
            assert_eq!(*player_energy, 1, "only copy 1 spends 2 energy (3 -> 1)");
            assert_eq!(discard_pile.iter().filter(|c| c.id == "BGWhirlwind").count(), 1);
        } else {
            panic!("expected Combat screen after XCostSelect");
        }
    }

    // -------------------------------------------------------------------------
    // Additional card-play fixes: Auto-play Exhaust, Corruption, Rebound
    // -------------------------------------------------------------------------

    #[test]
    fn extra_distilled_chaos_respects_innate_exhaust_corruption_and_rebound() {
        // Derived from UseCardAction.update (honors card.exhaust), BGCorruptionPower.onUseCard
        // (sets action.exhaustCard = true for Skills), and BGAnger.use (rebounds to draw pile):
        // 1. Distilled Chaos playing BGSeeing Red (innate exhaust) -> exhausted.
        // 2. Distilled Chaos playing BGDefend_R with BGCorruption -> exhausted.
        // 3. Distilled Chaos playing BGAnger (card, rebound=true) -> top of draw pile.
        let mut s = combat_state(
            vec![],
            vec![
                make_card("BGAnger"),
                make_card("BGDefend_R"),
                make_card("BGSeeing Red"),
            ],
            vec![make_monster("BGCultist", 20, 20, vec![])],
            3,
            vec![Power { id: "BGCorruption".into(), amount: 1 }],
            vec![],
            vec!["BoardGame:BGDistilledChaos"],
        );

        let use_pot = use_potion_action(&s, 0);
        s.apply(&use_pot);
        // Choose the order Seeing Red, Defend, Anger; the last card needs no pick.
        for expected_id in ["BGSeeing Red", "BGDefend_R"] {
            let pick = pick_autoplay_action(&s, expected_id);
            s.apply(&pick);
        }

        if let Screen::Combat { exhaust_pile, draw_pile, discard_pile, .. } = s.current_screen() {
            assert!(
                exhaust_pile.iter().any(|c| c.id == "BGSeeing Red"),
                "innate-exhaust BGSeeing Red played by Distilled Chaos must exhaust"
            );
            assert!(
                exhaust_pile.iter().any(|c| c.id == "BGDefend_R"),
                "Skill played by Distilled Chaos under BGCorruption must exhaust"
            );
            assert_eq!(
                draw_pile.last().map(|c| c.id.as_str()),
                Some("BGAnger"),
                "BGAnger (rebound) played by Distilled Chaos goes to top of draw pile"
            );
            assert!(discard_pile.is_empty(), "none of the 3 cards should be in discard pile");
        } else {
            panic!("expected Combat screen");
        }
    }

    // -------------------------------------------------------------------------
    // Round 2 corrections (A–F)
    // -------------------------------------------------------------------------

    #[test]
    fn round2_a_repeated_copy_two_hits_curl_up_block() {
        // Derived from GameActionManager.getNextAction (`cardQueue` only drains once
        // `actions` is empty) and AbstractBGCard.FollowUpCardChainPatch:
        // Copy 1 of BGStrike_R hits a Louse (10 -> 9 HP) and queues BGCurlUp's 3 Block;
        // Curl Up's Block resolves BEFORE copy 2 starts, so copy 2 hits the 3 Block
        // (leaving 9 HP and 2 Block, NOT 8 HP and 3 Block).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGStrike_R"), cost_override: None }],
            vec![],
            vec![make_monster(
                "BGFuzzyLouseNormal",
                10,
                10,
                vec![Power { id: "BGCurlUp".into(), amount: 3 }],
            )],
            3,
            vec![Power { id: "BGDoubleAttack".into(), amount: 1 }],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGStrike_R", Some(0));
        s.apply(&act);

        if let Screen::Combat { monsters, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 9, "copy 2 must hit Curl Up's Block rather than HP");
            assert_eq!(monsters[0].block, 2, "Curl Up gave 3 Block before copy 2 dealt 1 dmg (3 -> 2)");
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_a_havoc_drawing_reshuffling_card_finds_havoc_in_discard() {
        // Derived from BGPlayDrawnCardAction (`NewQueueCardAction` puts the drawn card on
        // `cardQueue`, which waits until Havoc's own `UseCardAction` finishes):
        // BGHavoc finishes and moves to discard_pile BEFORE BGPommel Strike executes, so
        // Pommel Strike's Draw(1) reshuffles discard_pile and draws BGHavoc into hand.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGPommel Strike")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        if let Screen::Combat { hand, monsters, exhaust_pile, discard_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 8, "Pommel Strike dealt 2 damage (10 -> 8)");
            assert_eq!(
                hand.iter().map(|hc| hc.card.id.as_str()).collect::<Vec<_>>(),
                vec!["BGHavoc"],
                "BGHavoc was already in discard_pile before Pommel Strike drew, so reshuffle drew BGHavoc"
            );
            assert!(exhaust_pile.iter().any(|c| c.id == "BGPommel Strike"));
            assert!(discard_pile.is_empty());
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_b_havoc_on_wound_exhausts_without_play_triggers_and_keeps_confusion() {
        // Derived from GameActionManager.getNextAction (canUse == false in autoplay sets
        // dontTriggerOnUseCard = true and goes straight to UseCardAction):
        // 1. BGHavoc drawing Wound: Wound exhausts (FeelNoPain grants 2 Block), and
        //    __test_after_play_countdown ticks only once (for Havoc, NOT Wound).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("Wound")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![
                Power { id: "FeelNoPain".into(), amount: 2 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        if let Screen::Combat { exhaust_pile, discard_pile, player_block, player_powers, .. } = s.current_screen() {
            assert!(exhaust_pile.iter().any(|c| c.id == "Wound"), "Havoc exhausts unplayable Wound");
            assert!(discard_pile.iter().any(|c| c.id == "BGHavoc"));
            assert_eq!(*player_block, 2, "FeelNoPain still fires when Havoc exhausts Wound");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_after_play_countdown").map(|p| p.amount),
                Some(4),
                "PlayerAfterPlay fires for Havoc only (5 -> 4), NOT for unplayable Wound"
            );
        } else {
            panic!("expected Combat screen");
        }

        // 2. Direct Havoc autoplay (`PlayDrawnCards`) on Wound while Confusion(2) is
        //    active: Wound exhausts (FeelNoPain fires), and Confusion(2) is NOT reset because
        //    onAfterCardPlayed does not fire when dontTriggerOnUseCard = true.
        let mut s2 = combat_state(
            vec![HandCard { card: make_card("Wound"), cost_override: None }],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![
                Power { id: "__test_confusion".into(), amount: 2 },
                Power { id: "FeelNoPain".into(), amount: 2 },
            ],
            vec![],
            vec![],
        );
        s2.effect_queue
            .push_back((Effect::PlayDrawnCards { count: 1, exhaust: true, hand_before: 0 }, ResolvedTarget::NoTarget));
        s2.drain_effect_queue();

        if let Screen::Combat { exhaust_pile, player_block, player_powers, .. } = s2.current_screen() {
            assert!(exhaust_pile.iter().any(|c| c.id == "Wound"));
            assert_eq!(*player_block, 2, "FeelNoPain still fires on exhausted Wound");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_confusion").map(|p| p.amount),
                Some(2),
                "Confusion must NOT be reset by unplayable auto-played Wound"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_b_distilled_chaos_on_wound_discards_without_play_triggers() {
        // Derived from GameActionManager.getNextAction + BGDistilledChaosChoice
        // (`exhaustOnUseOnce = false`): Distilled Chaos playing a Wound discards it
        // without exhausting it, firing no play triggers and keeping Confusion intact.
        let mut s = combat_state(
            vec![],
            vec![make_card("Wound")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![
                Power { id: "__test_confusion".into(), amount: 2 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
            vec![],
            vec!["BoardGame:BGDistilledChaos"],
        );

        let use_pot = use_potion_action(&s, 0);
        s.apply(&use_pot);

        if let Screen::Combat { discard_pile, exhaust_pile, player_powers, .. } = s.current_screen() {
            assert!(discard_pile.iter().any(|c| c.id == "Wound"), "Distilled Chaos discards Wound");
            assert!(exhaust_pile.is_empty(), "Distilled Chaos must not exhaust Wound");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_after_play_countdown").map(|p| p.amount),
                Some(5),
                "PlayerAfterPlay must not fire for unplayable Wound"
            );
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_confusion").map(|p| p.amount),
                Some(2),
                "Confusion must not reset for unplayable Wound"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_b_havoc_on_clash_with_skill_in_hand_exhausts_without_effects_or_triggers() {
        // Derived from BGClash.canUse (checks every card in hand is ATTACK) called by
        // GameActionManager.getNextAction for auto-played cards:
        // Hand has [BGHavoc, BGDefend_R]; Havoc draws BGClash -> Clash fails canUse ->
        // 0 damage, SharpHide does NOT trigger, PlayerAfterPlay only ticks once (for Havoc),
        // and Clash is exhausted (triggering FeelNoPain).
        let mut s = combat_state(
            vec![
                HandCard { card: make_card("BGHavoc"), cost_override: None },
                HandCard { card: make_card("BGDefend_R"), cost_override: None },
            ],
            vec![make_card("BGClash")],
            vec![make_monster(
                "BGGuardian",
                10,
                10,
                vec![Power { id: "BGSharpHide".into(), amount: 1 }],
            )],
            3,
            vec![
                Power { id: "FeelNoPain".into(), amount: 2 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        assert_eq!(s.hp, 9, "SharpHide must not trigger when Clash fails canUse");
        if let Screen::Combat { monsters, exhaust_pile, player_block, player_powers, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 10, "unplayable Clash deals 0 damage");
            assert!(exhaust_pile.iter().any(|c| c.id == "BGClash"), "Havoc still exhausts unplayable Clash");
            assert_eq!(*player_block, 2, "FeelNoPain fires when Clash is exhausted");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_after_play_countdown").map(|p| p.amount),
                Some(4),
                "PlayerAfterPlay fires for Havoc only (5 -> 4), NOT Clash"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_b_repeated_targeted_attack_with_no_living_target_skips_effects_and_triggers() {
        // Derived from AbstractBGCard.canUse (lines 158-166: in autoplay, targeted card with
        // null/dead/halfDead target returns false):
        // BGDoubleAttack(1) + BGIron Wave (1 dmg, 1 Block) against 1-HP BGSlimeBoss ->
        // copy 1 sends Slime Boss to HalfDead (0 living targets, combat continues) and grants 1 Block;
        // copy 2 fails canUse -> NO second Block (stays 1), NO second PlayerAfterPlay (5 -> 4),
        // and BGIron Wave is still disposed to discard_pile.
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGIron Wave"), cost_override: None }],
            vec![],
            vec![make_monster("BGSlimeBoss", 1, 22, vec![Power { id: "BGSplit".into(), amount: 1 }])],
            3,
            vec![
                Power { id: "BGDoubleAttack".into(), amount: 1 },
                Power { id: "__test_after_play_countdown".into(), amount: 5 },
            ],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGIron Wave", Some(0));
        s.apply(&act);

        if let Screen::Combat { monsters, player_block, player_powers, discard_pile, .. } = s.current_screen() {
            assert_eq!(monsters[0].state, MonsterState::HalfDead, "copy 1 sent Slime Boss to HalfDead");
            assert_eq!(*player_block, 1, "copy 2 failed canUse and must NOT grant a second Block");
            assert_eq!(
                player_powers.iter().find(|p| p.id == "__test_after_play_countdown").map(|p| p.amount),
                Some(4),
                "copy 2 failed canUse and must NOT fire PlayerAfterPlay (5 -> 4)"
            );
            assert!(
                discard_pile.iter().any(|c| c.id == "BGIron Wave"),
                "copy 2 must still dispose BGIron Wave to discard_pile"
            );
        } else {
            panic!("expected Combat screen (HalfDead Slime Boss keeps combat open)");
        }
    }

    #[test]
    fn round2_c_havoc_on_anger_rebounds_without_exhaust_or_after_resolve() {
        // Derived from UseCardAction.update (`purgeOnUse` checked before `exhaustCard` and
        // returns before `onAfterCompletelyResolveCard`) and BGAnger.use:
        // BGHavoc playing BGAnger deals 1 dmg (10 -> 9), puts BGAnger on top of draw_pile
        // (rebound wins over Havoc's exhaust), triggers NO FeelNoPain (0 Block), and does
        // NOT fire PlayerAfterResolve (__test_after_resolve_attack grants 0 Block).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGHavoc"), cost_override: None }],
            vec![make_card("BGAnger")],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![
                Power { id: "FeelNoPain".into(), amount: 2 },
                Power { id: "__test_after_resolve_attack".into(), amount: 3 },
            ],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGHavoc", None);
        s.apply(&act);

        if let Screen::Combat { monsters, draw_pile, exhaust_pile, discard_pile, player_block, .. } = s.current_screen() {
            assert_eq!(monsters[0].hp, 9, "Anger dealt 1 damage (10 -> 9)");
            assert_eq!(
                draw_pile.last().map(|c| c.id.as_str()),
                Some("BGAnger"),
                "Anger rebounds to top of draw_pile instead of exhausting under Havoc"
            );
            assert!(exhaust_pile.is_empty(), "Anger must not be exhausted");
            assert!(discard_pile.iter().any(|c| c.id == "BGHavoc"));
            assert_eq!(
                *player_block, 0,
                "neither FeelNoPain nor PlayerAfterResolve may fire for rebounding Anger"
            );
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_e_sharp_hide_hits_before_feel_no_pain_on_exhausting_attack() {
        // Derived from UseCardAction.<init> (SharpHidePower.onUseCard calls addToBot BEFORE
        // UseCardAction itself is queued) vs UseCardAction.update (exhausts card and triggers
        // FeelNoPain):
        // Playing BGFeed (innate-exhaust Attack) against Guardian with BGSharpHide(1) while
        // player has FeelNoPain(2), 9 HP, 0 Block -> Sharp Hide hits BEFORE Feel No Pain's
        // Block arrives, leaving HP = 8 and Block = 2 (NOT HP = 9 and Block = 1).
        let mut s = combat_state(
            vec![HandCard { card: make_card("BGFeed"), cost_override: None }],
            vec![],
            vec![make_monster(
                "BGGuardian",
                20,
                20,
                vec![Power { id: "BGSharpHide".into(), amount: 1 }],
            )],
            3,
            vec![Power { id: "FeelNoPain".into(), amount: 2 }],
            vec![],
            vec![],
        );

        let act = play_card_action(&s, "BGFeed", Some(0));
        s.apply(&act);

        assert_eq!(s.hp, 8, "SharpHide(1) must hit player HP (9 -> 8) before FeelNoPain's Block arrives");
        if let Screen::Combat { player_block, exhaust_pile, .. } = s.current_screen() {
            assert_eq!(*player_block, 2, "FeelNoPain(2) grants 2 Block AFTER SharpHide has already hit");
            assert!(exhaust_pile.iter().any(|c| c.id == "BGFeed"));
        } else {
            panic!("expected Combat screen");
        }
    }

    #[test]
    fn round2_f_liquid_memories_on_wound_keeps_wound_unplayable() {
        // Derived from AbstractBGCard.setCostForTurn (line 173: `if (this.costForTurn >= -1)`):
        // Liquid Memories (`SelectFromDiscardToHand { cost_override: Some(0) }`) returning a
        // Wound (cost -2) must NOT set cost_override or make it playable (both 1-card auto-return
        // and multi-card DiscardSelect paths).

        // 1. Single card in discard pile (auto-return):
        let mut s1 = combat_state(
            vec![],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![],
            vec![],
        );
        if let Screen::Combat { discard_pile, .. } = s1.current_screen_mut() {
            discard_pile.push(make_card("Wound"));
        }
        s1.effect_queue.push_back((
            Effect::SelectFromDiscardToHand { cost_override: Some(0) },
            ResolvedTarget::NoTarget,
        ));
        s1.drain_effect_queue();

        if let Screen::Combat { hand, .. } = s1.current_screen() {
            assert_eq!(hand.len(), 1);
            assert_eq!(hand[0].card.id, "Wound");
            assert_eq!(hand[0].cost_override, None, "setCostForTurn ignores cost < -1");
        } else {
            panic!("expected Combat screen");
        }
        assert!(
            !s1.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. })),
            "Wound returned by Liquid Memories must stay unplayable"
        );

        // 2. Multiple cards in discard pile (DiscardSelect -> PickDiscard):
        let mut s2 = combat_state(
            vec![],
            vec![],
            vec![make_monster("BGCultist", 10, 10, vec![])],
            3,
            vec![],
            vec![],
            vec![],
        );
        if let Screen::Combat { discard_pile, .. } = s2.current_screen_mut() {
            discard_pile.push(make_card("Wound"));
            discard_pile.push(make_card("BGStrike_R"));
        }
        s2.effect_queue.push_back((
            Effect::SelectFromDiscardToHand { cost_override: Some(0) },
            ResolvedTarget::NoTarget,
        ));
        s2.drain_effect_queue();
        let pick_wound = s2
            .available_actions()
            .into_iter()
            .find(|a| matches!(a, Action::PickDiscard { card, .. } if card.id == "Wound"))
            .expect("PickDiscard for Wound");
        s2.apply(&pick_wound);

        if let Screen::Combat { hand, .. } = s2.current_screen() {
            assert_eq!(hand.len(), 1);
            assert_eq!(hand[0].card.id, "Wound");
            assert_eq!(hand[0].cost_override, None, "PickDiscard must ignore cost_override on Wound");
        } else {
            panic!("expected Combat screen");
        }
        assert!(
            !s2.available_actions().iter().any(|a| matches!(a, Action::PlayCard { .. })),
            "Wound picked via Liquid Memories DiscardSelect must stay unplayable"
        );
    }
}
