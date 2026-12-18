use crate::action::Action;
use crate::screen::Screen;
use crate::state::GameState as StsGameState;
use crate::types::{Monster, MonsterState};

/// Create a combat-only GameState for the given encounter.
pub fn make_combat_state(seed: u64, encounter_id: &str) -> StsGameState {
    let json = serde_json::json!({
        "hp": 8, "max_hp": 8, "gold": 5, "floor": 1, "act": 1, "ascension": 0,
        "deck": [
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGStrike_R", "name": "Strike", "cost": 1, "type": "ATTACK", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
            {"id": "BGDefend_R", "name": "Defend", "cost": 1, "type": "SKILL", "upgraded": false},
            {"id": "BGBash", "name": "Bash", "cost": 2, "type": "ATTACK", "upgraded": false},
        ],
        "relics": [
            {"id": "BoardGame:BurningBlood", "name": "Burning Blood", "counter": -1},
        ],
        "potions": [null, null],
        "screen": {
            "type": "combat",
            "encounter": encounter_id,
        }
    });

    let mut state = StsGameState::from_json(&json.to_string()).unwrap();

    // Populate monsters from encounter_db
    if let Some(enc) = crate::encounter_db::lookup(encounter_id) {
        if let Screen::Combat { monsters, .. } = state.current_screen_mut() {
            for em in enc.monsters {
                monsters.push(Monster {
                    id: em.id.to_string(),
                    name: em.id.to_string(),
                    hp: em.hp,
                    max_hp: em.hp,
                    block: 0,
                    intent: "UNKNOWN".to_string(),
                    damage: None,
                    hits: 1,
                    powers: vec![],
                    state: MonsterState::Alive,
                    move_index: em.move_index,
                    // The encounter's own move order; the default is filled in from
                    // monster_db when the combat starts.
                    pattern: em.pattern.unwrap_or_default(),
                    lethal_response_used: false,
                    cannot_lose: false,
                    x: em.x,
                });
            }
        }
    }

    // Seed the combat RNG so different seeds produce different games
    if let Screen::Combat { rng, .. } = state.current_screen_mut() {
        *rng = crate::rng::Rng::from_seed(seed);
    }
    state.determinize(seed);
    state.start_combat();
    state
}

/// Wrapper around the StS GameState to implement the mcts::GameState trait.
#[derive(Clone, Debug)]
pub struct StsState {
    pub inner: StsGameState,
}

impl StsState {
    pub fn new(inner: StsGameState) -> Self {
        StsState { inner }
    }
}

impl mcts::GameState for StsState {
    type Action = Action;

    fn available_actions(&self) -> Vec<Action> {
        self.inner.available_actions()
    }

    fn apply(&mut self, action: &Action) {
        self.inner.apply(action);
    }

    fn is_terminal(&self) -> bool {
        matches!(self.inner.current_screen(), Screen::GameOver { .. })
    }

    fn terminal_value(&self) -> f64 {
        TerminalValue::Progress.of(&self.inner)
    }
}

/// How terminal (and rollout-truncated) states are scored by the search.
/// Must match the value head the leaf evaluator uses, so values share a scale.
#[derive(Clone, Copy, Debug, Default)]
pub enum TerminalValue {
    /// Legacy heuristic: floor + hp/max_hp. Pairs with the "gaussian" value head.
    #[default]
    Progress,
    /// Outcome utility in [0, 1]. Pairs with the "outcome" value head.
    Outcome { progress_weight: f64 },
}

impl TerminalValue {
    pub fn of(&self, state: &StsGameState) -> f64 {
        match *self {
            TerminalValue::Progress => progress_value(state),
            TerminalValue::Outcome { progress_weight } => outcome_utility(state, progress_weight),
        }
    }
}

/// Value heuristic: floor (`progress_floor`) + hp/max_hp.
pub fn progress_value(state: &StsGameState) -> f64 {
    let hp_fraction = if state.max_hp > 0 {
        state.hp as f64 / state.max_hp as f64
    } else {
        0.0
    };
    progress_floor(state) as f64 + hp_fraction
}

/// Floor of each act's boss. A run's floor scale ends at its last act's: losses on later
/// floors are clamped to it.
pub const BOSS_FLOORS: [u8; 4] = [13, 24, 34, 39];

/// Weight on floor progress vs. winning used when no weight is configured.
pub const DEFAULT_PROGRESS_WEIGHT: f64 = 0.5;

/// The floor a run is scored on: the one its room has on the way up the map. Only differs from
/// `floor` once the relic from `BGSecretPortal` has skipped rows, where `floor` falls behind, so
/// that losing to a boss counts the same however the player got there.
pub fn progress_floor(state: &StsGameState) -> u8 {
    // A quick start's rewards and merchant come before its act, which the run then starts
    // like one that beat the act before: scored on that boss's floor + 1.
    if in_quick_start(state) {
        return BOSS_FLOORS[state.start_act as usize - 2] + 1;
    }
    if let (Screen::GameOver { victory: false }, Some(floor)) = (state.current_screen(), state.death_progress_floor) {
        return floor;
    }
    match (&state.map, state.rows_entered(), BOSS_FLOORS.get(state.act as usize - 1)) {
        (Some(map), Some(rows), Some(&boss)) => (boss + rows).saturating_sub(map.rows() as u8),
        _ => state.floor,
    }
}

/// The lowest floor the run can still be lost on: `progress_floor`, or the floor after it
/// once nothing left in the current room can kill the player, since the next room is a floor
/// up. The value head only spreads its outcome distribution over floors from here on.
pub fn min_outcome_floor(state: &StsGameState) -> u8 {
    let floor = progress_floor(state);
    // A quick start's rewards can only hurt by removing a card.
    let can_kill = if in_quick_start(state) { removal_can_hurt(state) } else { room_can_kill(state) };
    if can_kill { floor } else { floor + 1 }
}

/// Whether removing a card from the deck can cost HP (`CardInfo::on_remove_from_deck`, e.g.
/// Parasite), which a shop, the quick start or many events can do.
fn removal_can_hurt(state: &StsGameState) -> bool {
    state.deck.iter().any(|c| crate::card_db::lookup(&c.id).is_some_and(|info| info.on_remove_from_deck.is_some()))
}

/// Whether a quick start has been chosen and its act hasn't begun yet.
pub fn in_quick_start(state: &StsGameState) -> bool {
    state.start_act > state.act
}

/// Whether the player can still die in the room they're in: always in a fight, and in an
/// event room until they're back on the map (events show their choices on all sorts of
/// screens, and some start fights). Not once a fight room's fight is over (its rewards are
/// left), nor in a shop, rest site or treasure room, nor on the map between rooms, unless
/// removing a card can hurt.
fn room_can_kill(state: &StsGameState) -> bool {
    use crate::map::MapNodeKind;
    let Some(map_idx) = state.screen.iter().rposition(|s| matches!(s, Screen::Map { .. })) else {
        // Before the first map (Neow) or a lone fight.
        return !matches!(state.current_screen(), Screen::GameOver { victory: true });
    };
    if map_idx + 1 == state.screen.len() {
        return false;
    }
    // Before the act's first room, the screens above the map are Neow's.
    if state.screen.iter().any(|s| matches!(s, Screen::Combat { .. } | Screen::GameOver { .. }))
        || state.rows_entered() == Some(0)
        || removal_can_hurt(state)
    {
        return true;
    }
    let Screen::Map { current_node, .. } = &state.screen[map_idx] else { unreachable!() };
    let kind = state.map.as_ref().and_then(|m| m.nodes.get(*current_node)).map(|n| n.kind);
    !matches!(
        kind,
        Some(MapNodeKind::Monster | MapNodeKind::Elite | MapNodeKind::Boss
            | MapNodeKind::Shop | MapNodeKind::Rest | MapNodeKind::Treasure)
    )
}

/// Whether the state is a won game.
pub fn is_victory(state: &StsGameState) -> bool {
    matches!(state.current_screen(), Screen::GameOver { victory: true })
}

/// Fraction of enemy HP removed in the fight a lost (or unfinished) game is
/// scored on: the fight the player died in, or the current fight for timeouts
/// and truncated rollouts. In [0, 1].
pub fn loss_fight_progress(state: &StsGameState) -> f64 {
    let d = match state.current_screen() {
        Screen::GameOver { victory: false } => state.death_fight_progress,
        _ => state.fight_progress(),
    };
    d.clamp(0.0, 1.0) as f64
}

/// Utility of an outcome, in [0, 1]:
///   progress_weight * progress + (1 - progress_weight) * acts cleared / final_act
/// where a loss on floor f with fraction d of that fight's enemy HP removed has
/// progress (f + d) / (last boss's floor + 1), and a win has progress 1 and every
/// act cleared. Any non-won state (including timeouts and unfinished rollouts) is
/// treated as a loss on its current floor. Must match `utility()` in
/// training/training/model.py.
pub fn outcome_utility(state: &StsGameState, progress_weight: f64) -> f64 {
    if is_victory(state) {
        return 1.0;
    }
    let boss_floors = &BOSS_FLOORS[..state.final_act.clamp(1, 4) as usize];
    let last_floor = boss_floors[boss_floors.len() - 1];
    let floor = progress_floor(state).min(last_floor);
    let progress = (floor as f64 + loss_fight_progress(state)) / (last_floor as f64 + 1.0);
    let acts_cleared = boss_floors.iter().filter(|&&boss| floor > boss).count() as f64;
    progress_weight * progress + (1.0 - progress_weight) * acts_cleared / boss_floors.len() as f64
}

/// Random rollout evaluator for StS combat.
#[derive(Default)]
pub struct StsRandomEvaluator {
    pub terminal: TerminalValue,
}

impl mcts::Evaluator<StsState> for StsRandomEvaluator {
    fn evaluate(&self, state: &StsState, rng: &mut impl rand::Rng) -> f64 {
        use mcts::GameState;
        let mut sim = state.clone();
        let mut steps = 0;
        while !sim.is_terminal() {
            let actions = sim.available_actions();
            if actions.is_empty() {
                break;
            }
            let idx = rng.random_range(0..actions.len());
            sim.apply(&actions[idx]);
            steps += 1;
            if steps > 2000 {
                break;
            }
        }
        self.terminal.of(&sim.inner)
    }
}
