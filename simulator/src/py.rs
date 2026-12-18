use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;
use pyo3::types::PyDict;

use crate::action::Action;
use crate::mcts_adapter::{
    StsState, TerminalValue, make_combat_state, is_victory, loss_fight_progress, progress_floor, min_outcome_floor, BOSS_FLOORS,
    DEFAULT_PROGRESS_WEIGHT,
};
use crate::screen::Screen;
use crate::state::GameState;

use mcts::{GameState as MctsGameState, MctsTree};

#[pyclass(name = "GameState")]
#[derive(Clone)]
pub struct PyGameState {
    pub(crate) inner: GameState,
}

#[pymethods]
impl PyGameState {
    /// Create a GameState from a JSON string (translator output format).
    #[staticmethod]
    fn from_json(json: &str) -> PyResult<Self> {
        let inner = GameState::from_json(json)
            .map_err(|e| PyValueError::new_err(format!("Invalid JSON: {e}")))?;
        Ok(PyGameState { inner })
    }

    /// Apply an action (JSON string) to advance the state.
    fn apply(&mut self, action_json: &str) -> PyResult<()> {
        let action: Action = serde_json::from_str(action_json)
            .map_err(|e| PyValueError::new_err(format!("Invalid action JSON: {e}")))?;
        self.inner.apply(&action);
        Ok(())
    }

    /// An independent copy of the full in-memory state. Unlike a to_json/from_json
    /// round trip, this keeps the whole screen stack (e.g. the map under a combat).
    fn copy(&self) -> Self {
        self.clone()
    }

    /// Return the current state as a JSON string.
    fn to_json(&self) -> PyResult<String> {
        serde_json::to_string(&self.inner)
            .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))
    }

    /// Return available actions as a JSON array string.
    fn available_actions_json(&self) -> PyResult<String> {
        let actions = self.inner.available_actions();
        serde_json::to_string(&actions)
            .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))
    }

    #[getter]
    fn hp(&self) -> u16 {
        self.inner.hp
    }

    #[getter]
    fn max_hp(&self) -> u16 {
        self.inner.max_hp
    }

    #[getter]
    fn floor(&self) -> u8 {
        self.inner.floor
    }

    /// The floor this state is scored on if the run is lost here (see mcts_adapter::progress_floor).
    #[getter]
    fn progress_floor(&self) -> u8 {
        progress_floor(&self.inner)
    }

    /// The act the run plays from: 1, or the act a quick start skipped to.
    #[getter]
    fn start_act(&self) -> u8 {
        self.inner.start_act
    }

    /// The lowest floor the run can still be lost on (see mcts_adapter::min_outcome_floor).
    #[getter]
    fn min_outcome_floor(&self) -> u8 {
        min_outcome_floor(&self.inner)
    }

    #[getter]
    fn act(&self) -> u8 {
        self.inner.act
    }

    #[getter]
    fn final_act(&self) -> u8 {
        self.inner.final_act
    }

    /// Whether a fight is in progress (including its target/hand/choice
    /// sub-screens). False once the game is over.
    #[getter]
    fn in_combat(&self) -> bool {
        self.inner.active_combat().is_some()
    }

    /// The state after the fight in progress ends with `hp` HP, rewards
    /// ignored (see GameState::post_combat_state). Raises outside a fight.
    fn post_combat(&self, hp: u16) -> PyResult<Self> {
        self.inner.post_combat_state(hp)
            .map(|inner| PyGameState { inner })
            .ok_or_else(|| PyValueError::new_err("post_combat called outside a fight"))
    }

    /// Cache key shared by all of a fight's post-combat states (see
    /// GameState::post_combat_key).
    fn post_combat_key(&self) -> u64 {
        self.inner.post_combat_key()
    }

    /// True/False once the game is won/lost; None while it is still going.
    #[getter]
    fn victory(&self) -> Option<bool> {
        match self.inner.current_screen() {
            Screen::GameOver { victory } => Some(*victory),
            _ => None,
        }
    }

    /// Fraction of enemy HP removed in the current fight, or in the fight the
    /// player died in once the game is lost. In [0, 1]; 0 outside combat.
    #[getter]
    fn fight_progress(&self) -> f64 {
        loss_fight_progress(&self.inner)
    }

    /// Determinize all unordered pools by shuffling with the given seed.
    /// After this, pool-dependent actions (card rewards, relics, etc.) can be simulated.
    fn determinize(&mut self, seed: u64) {
        self.inner.determinize(seed);
    }

    /// Return a dict of key state fields for quick comparison.
    fn summary(&self) -> PyResult<String> {
        let s = &self.inner;
        let summary = serde_json::json!({
            "hp": s.hp,
            "max_hp": s.max_hp,
            "gold": s.gold,
            "floor": s.floor,
            "act": s.act,
            "final_act": s.final_act,
            "keys": s.keys,
            "deck": s.deck,
            "relics": s.relics,
            "potions": s.potions,
            "screen": s.current_screen().to_summary_json(),
        });
        serde_json::to_string(&summary)
            .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))
    }
}

// --- MctsWorker: batched MCTS for Python-orchestrated training ---

/// Raw terminal outcome — no feature engineering, just the facts.
#[derive(Clone)]
struct TerminalResult {
    victory: bool,
    hp: u16,
    max_hp: u16,
    /// See `progress_floor`.
    floor: u8,
    /// Fraction of enemy HP removed in the fight the game ended in (0 on a win).
    fight_progress: f64,
    timed_out: bool,
    /// Boss HP multiplier of each act the game ran with (curriculum).
    boss_hp_scales: [f32; 4],
    /// The act the game started in (`GameState::start_act`).
    start_act: u8,
}

/// One recorded decision. The terminal state has every field but `state` None.
struct TrajectoryStep {
    /// State before the action.
    state: GameState,
    action: Option<Action>,
    /// The chosen child's Q, pooled over roots (its total value summed over
    /// roots / its visits summed over roots), not the root's average over all
    /// children.
    search_value: Option<f64>,
    /// Root visit counts summed over roots, one per action of
    /// `state.available_actions()` in that order (0 for unexpanded actions).
    /// None when the search made no visits.
    visits: Option<Vec<u32>>,
}

impl TrajectoryStep {
    fn new(state: GameState) -> Self {
        Self { state, action: None, search_value: None, visits: None }
    }
}

/// Minimal data kept for a completed game until drained by `take_finished_games`.
/// Search trees (`roots`) and working `base_state` are dropped as soon as the game ends.
struct FinishedGame {
    game_id: u64,
    result: TerminalResult,
    trajectory: Vec<TrajectoryStep>,
}

/// One game session: base state + N root-parallel trees + trajectory recording.
struct GameSession {
    /// Monotonic index of the game within the worker (0, 1, 2, ...).
    game_id: u64,
    base_state: StsState,
    roots: Vec<MctsTree<StsState>>,
    trajectory: Vec<TrajectoryStep>,
    seed: u64,
    turn: u64,
    /// Turn on which the game reached its current floor.
    floor_start_turn: u64,
    /// None = in progress, Some = terminal.
    result: Option<TerminalResult>,
    search: SearchOptions,
}

/// How each tree searches (see `MctsWorker::new`).
#[derive(Clone, Copy)]
struct SearchOptions {
    /// Rescale Q to the tree's observed range during selection (see mcts::QBounds).
    normalize_q: bool,
    /// PUCT over priors passed to `backprop` (see mcts::MctsTree::with_priors).
    use_priors: bool,
    fpu_reduction: f64,
    /// Root priors are mixed with Dirichlet(alpha) noise: (1 - epsilon) P + epsilon noise.
    dirichlet_alpha: f64,
    dirichlet_epsilon: f64,
}

/// Boss HP multiplier passed from Python: a number, or a list for Acts 1 up to 4 (acts left
/// out get 1).
#[derive(FromPyObject)]
enum BossHpScale {
    EveryAct(f32),
    PerAct(Vec<f32>),
}

impl BossHpScale {
    fn per_act(self) -> PyResult<[f32; 4]> {
        let scales = match self {
            BossHpScale::EveryAct(scale) => [scale; 4],
            BossHpScale::PerAct(list) if (1..=4).contains(&list.len()) => {
                std::array::from_fn(|i| list.get(i).copied().unwrap_or(1.0))
            }
            BossHpScale::PerAct(list) => {
                return Err(PyValueError::new_err(format!(
                    "boss_hp_scale needs 1 to 4 acts, got {}", list.len())));
            }
        };
        if let Some(bad) = scales.iter().find(|s| !(**s > 0.0 && s.is_finite())) {
            return Err(PyValueError::new_err(format!(
                "boss_hp_scale must be positive and finite, got {bad}")));
        }
        Ok(scales)
    }
}

/// When a game is cut off and counted as lost on its current floor.
#[derive(Clone, Copy)]
struct StepLimits {
    /// Moves in the whole game.
    per_game: u64,
    /// Moves on one floor: catches a stalled fight early in a long run.
    per_floor: Option<u64>,
}

/// Tracks a pending leaf awaiting a neural network value.
struct PendingLeaf {
    game_idx: usize,
    root_idx: usize,
    leaf_node_idx: usize,
}

impl GameSession {
    fn build_trees(
        base_state: &StsState,
        num_roots: usize,
        seed: u64,
        turn: u64,
        search: SearchOptions,
    ) -> Vec<MctsTree<StsState>> {
        (0..num_roots)
            .map(|j| {
                let mut det_state = base_state.clone();
                det_state.inner.determinize(seed.wrapping_add(j as u64).wrapping_add(turn * 1000));
                MctsTree::new(det_state)
                    .with_q_normalization(search.normalize_q)
                    .with_priors(search.use_priors, search.fpu_reduction)
            })
            .collect()
    }
}

/// `priors` mixed with Dirichlet(`alpha`) noise: (1 - epsilon) P + epsilon noise.
fn add_dirichlet_noise(priors: &mut [f64], alpha: f64, epsilon: f64, rng: &mut impl rand::Rng) {
    let noise: Vec<f64> = priors.iter().map(|_| sample_gamma(alpha, rng)).collect();
    let total: f64 = noise.iter().sum();
    if total <= 0.0 {
        return;
    }
    for (p, n) in priors.iter_mut().zip(noise) {
        *p = (1.0 - epsilon) * *p + epsilon * n / total;
    }
}

/// Gamma(shape, 1) sample (Marsaglia-Tsang; shape < 1 via Gamma(shape + 1) U^(1/shape)).
fn sample_gamma(shape: f64, rng: &mut impl rand::Rng) -> f64 {
    if shape < 1.0 {
        let u: f64 = rng.random::<f64>().max(f64::MIN_POSITIVE);
        return sample_gamma(shape + 1.0, rng) * u.powf(1.0 / shape);
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        // Standard normal by Box-Muller.
        let u1: f64 = rng.random::<f64>().max(f64::MIN_POSITIVE);
        let u2: f64 = rng.random();
        let x = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
        let v = (1.0 + c * x).powi(3);
        if v <= 0.0 {
            continue;
        }
        let u: f64 = rng.random::<f64>().max(f64::MIN_POSITIVE);
        if u.ln() < 0.5 * x * x + d - d * v + d * v.ln() {
            return d * v;
        }
    }
}

/// Advance one game by a move: aggregate root visits, apply the most-visited
/// action, record it, then either finish the game or rebuild its trees.
/// Returns (action, visits, finished), or None if the game had already finished.
fn step_session(session: &mut GameSession, num_roots: usize, limits: StepLimits) -> Option<(Action, u32, bool)> {
    if session.result.is_some() {
        return None;
    }

    // Aggregate (visits, total_value, expanded) per
    // legal action, in available_actions() order so ties are reproducible.
    let legal = session.base_state.inner.available_actions();
    let mut aggregated = vec![(0u32, 0.0f64, false); legal.len()];
    for tree in &session.roots {
        let root = &tree.nodes[tree.root()];
        for &child in &root.children {
            let node = &tree.nodes[child];
            let Some(action) = &node.action else { continue };
            if let Some(pos) = legal.iter().position(|a| a == action) {
                let entry = &mut aggregated[pos];
                entry.0 += node.visits;
                entry.1 += node.total_value;
                entry.2 = true;
            }
        }
    }

    // Pick best action by total visits, breaking ties by mean value (with one
    // visit per action, as after `expand_roots`, this is greedy on the leaf values),
    // then by order in available_actions.
    let mean = |v: u32, total: f64| if v > 0 { total / v as f64 } else { f64::NEG_INFINITY };
    let (best_idx, (best_visits, total_value, _)) = aggregated
        .iter()
        .enumerate()
        .filter(|(_, e)| e.2)
        .fold(None, |best: Option<(usize, &(u32, f64, bool))>, (i, e)| match best {
            Some((_, b)) if e.0.cmp(&b.0).then(mean(e.0, e.1).total_cmp(&mean(b.0, b.1))).is_le() => best,
            _ => Some((i, e)),
        })
        .unwrap_or_else(|| {
            let screen = session.base_state.inner.current_screen();
            let actions = session.base_state.inner.available_actions();
            let state_json = serde_json::to_string(&session.base_state.inner).unwrap_or_default();
            panic!(
                "no actions aggregated in step_games\n\
                 screen: {:?}\n\
                 available_actions: {:?}\n\
                 turn: {}, seed: {}\n\
                 state_json: {}",
                std::mem::discriminant(screen),
                actions,
                session.turn,
                session.seed,
                state_json,
            );
        });
    let best_action = legal[best_idx].clone();
    let best_visits = *best_visits;
    // With no visits (no search ran) there is no value to record.
    let search_value = (best_visits > 0).then(|| total_value / best_visits as f64);

    // Root visits in available_actions order: the policy target.
    let visits: Vec<u32> = aggregated.iter().map(|e| e.0).collect();
    let visits = (visits.iter().sum::<u32>() > 0).then_some(visits);

    if let Some(last) = session.trajectory.last_mut() {
        last.action = Some(best_action.clone());
        last.search_value = search_value;
        last.visits = visits;
    }

    // Apply action to base state
    let floor = session.base_state.inner.floor;
    session.base_state.inner.apply(&best_action);
    if session.base_state.inner.floor != floor {
        session.floor_start_turn = session.turn;
    }

    // Check terminal or step limit
    let finished = if session.base_state.is_terminal() {
        let victory = is_victory(&session.base_state.inner);
        session.result = Some(TerminalResult {
            victory,
            hp: session.base_state.inner.hp,
            max_hp: session.base_state.inner.max_hp,
            floor: progress_floor(&session.base_state.inner),
            fight_progress: if victory { 0.0 } else { loss_fight_progress(&session.base_state.inner) },
            timed_out: false,
            boss_hp_scales: session.base_state.inner.boss_hp_scales,
            start_act: session.base_state.inner.start_act,
        });
        session.trajectory.push(TrajectoryStep::new(session.base_state.inner.clone()));
        true
    } else if session.turn >= limits.per_game
        || limits.per_floor.is_some_and(|n| session.turn - session.floor_start_turn >= n)
    {
        eprintln!(
            "TIMEOUT: seed={}, steps={}, floor={}, hp={}/{}",
            session.seed, session.turn, session.base_state.inner.floor,
            session.base_state.inner.hp, session.base_state.inner.max_hp,
        );
        session.result = Some(TerminalResult {
            victory: false,
            hp: session.base_state.inner.hp,
            max_hp: session.base_state.inner.max_hp,
            floor: progress_floor(&session.base_state.inner),
            fight_progress: loss_fight_progress(&session.base_state.inner),
            timed_out: true,
            boss_hp_scales: session.base_state.inner.boss_hp_scales,
            start_act: session.base_state.inner.start_act,
        });
        session.trajectory.push(TrajectoryStep::new(session.base_state.inner.clone()));
        true
    } else {
        session.trajectory.push(TrajectoryStep::new(session.base_state.inner.clone()));
        session.turn += 1;
        session.roots = GameSession::build_trees(
            &session.base_state,
            num_roots,
            session.seed,
            session.turn,
            session.search,
        );
        false
    };

    if finished {
        // A finished game is never searched again; drop its trees on the worker thread now.
        session.roots = Vec::new();
    }

    Some((best_action, best_visits, finished))
}

/// How fresh games are constructed for `MctsWorker` (`None` for `from_states`).
#[derive(Clone)]
struct GameSource {
    combat_only: bool,
    encounter: Option<String>,
    boss_hp_scales: [f32; 4],
    final_act: u8,
    /// Relative weight of starting a game in each act (index 0 is Act 1); the others are
    /// reached by the mod's Quick Start.
    start_act_weights: Vec<f64>,
}

/// Salt for the RNG that picks a game's start act from its seed.
const START_ACT_SALT: u64 = 0x5354_4152_5441_4354;

/// Validated start-act weights for a run ending after `final_act`: None means Act 1 only.
fn start_act_weights(weights: Option<Vec<f64>>, final_act: u8) -> PyResult<Vec<f64>> {
    let weights = weights.unwrap_or_else(|| vec![1.0]);
    if weights.is_empty() || weights.len() > final_act as usize
        || weights.iter().any(|w| !(w.is_finite() && *w >= 0.0)) || weights.iter().sum::<f64>() <= 0.0
    {
        return Err(PyValueError::new_err(format!(
            "start_act_weights needs 1 to {final_act} non-negative weights with a positive sum, got {weights:?}")));
    }
    Ok(weights)
}

impl GameSource {
    /// The act a game with this seed starts in, drawn by `start_act_weights`.
    fn pick_start_act(&self, seed: u64) -> u8 {
        let mut rng = crate::rng::Rng::from_seed(seed.wrapping_add(START_ACT_SALT));
        let total: f64 = self.start_act_weights.iter().sum();
        let mut u = (rng.next_u64() as f64) / ((u64::MAX as f64) + 1.0) * total;
        for (i, w) in self.start_act_weights.iter().enumerate() {
            if u < *w {
                return i as u8 + 1;
            }
            u -= w;
        }
        self.start_act_weights.iter().rposition(|w| *w > 0.0).map_or(1, |i| i as u8 + 1)
    }

    fn build_session(
        &self,
        game_id: u64,
        base_seed: u64,
        num_roots: usize,
        search: SearchOptions,
    ) -> GameSession {
        let seed_i = base_seed.wrapping_add(game_id);
        let mut inner = if self.combat_only {
            let enc = self.encounter.as_deref().unwrap_or("BoardGame:Jaw Worm (Easy)");
            make_combat_state(seed_i, enc)
        } else {
            let mut state = GameState::new_ironclad_game_with_final_act(seed_i, self.final_act)
                .expect("validated final_act");
            // The quick start offer is never the search's choice: it would skip acts for the
            // credit of having cleared them.
            if self.final_act >= 2 {
                state.forced_start_act = Some(self.pick_start_act(seed_i));
            }
            state
        };
        inner.boss_hp_scales = self.boss_hp_scales;
        let base_state = StsState::new(inner.clone());
        let roots = GameSession::build_trees(&base_state, num_roots, seed_i, 0, search);
        GameSession {
            game_id,
            base_state,
            roots,
            trajectory: vec![TrajectoryStep::new(inner)],
            seed: seed_i,
            turn: 0,
            floor_start_turn: 0,
            result: None,
            search,
        }
    }
}

#[pyclass]
struct MctsWorker {
    /// Games currently in progress, kept in increasing `game_id` order.
    sessions: Vec<GameSession>,
    /// Games that have finished and not yet been drained by `take_finished_games`,
    /// kept in increasing `game_id` order (trees and base_state already freed).
    finished: Vec<FinishedGame>,
    pending_leaves: Vec<PendingLeaf>,
    num_roots: usize,
    exploration_constant: f64,
    limits: StepLimits,
    /// How terminal states are scored; matches the model's value head.
    terminal: TerminalValue,
    search: SearchOptions,
    base_seed: u64,
    /// Number of games started so far; the next started game gets `seed = base_seed + next_game_id`.
    next_game_id: u64,
    game_source: Option<GameSource>,
}

impl MctsWorker {
    fn validate_options(value_head: &str, progress_weight: f64, search: SearchOptions) -> PyResult<TerminalValue> {
        if !(0.0..=1.0).contains(&search.dirichlet_epsilon) {
            return Err(PyValueError::new_err(format!(
                "dirichlet_epsilon must be in [0, 1], got {}", search.dirichlet_epsilon)));
        }
        if search.dirichlet_epsilon > 0.0 && !(search.dirichlet_alpha > 0.0 && search.dirichlet_alpha.is_finite()) {
            return Err(PyValueError::new_err(format!(
                "dirichlet_alpha must be positive with Dirichlet noise, got {}", search.dirichlet_alpha)));
        }
        match value_head {
            "gaussian" => Ok(TerminalValue::Progress),
            "outcome" => Ok(TerminalValue::Outcome { progress_weight }),
            other => Err(PyValueError::new_err(format!(
                "Unknown value_head {other:?}; expected \"gaussian\" or \"outcome\""
            ))),
        }
    }

    fn from_initial_states(
        initial_states: Vec<GameState>,
        num_roots: usize,
        exploration_constant: f64,
        seed: u64,
        max_steps: u64,
        value_head: &str,
        progress_weight: f64,
        search: SearchOptions,
        game_source: Option<GameSource>,
    ) -> PyResult<Self> {
        let terminal = Self::validate_options(value_head, progress_weight, search)?;
        let next_game_id = initial_states.len() as u64;
        let sessions = initial_states
            .into_iter()
            .enumerate()
            .map(|(i, inner)| {
                let game_id = i as u64;
                let seed_i = seed.wrapping_add(game_id);
                let base_state = StsState::new(inner.clone());
                let roots = GameSession::build_trees(&base_state, num_roots, seed_i, 0, search);
                GameSession {
                    game_id,
                    base_state,
                    roots,
                    trajectory: vec![TrajectoryStep::new(inner)], // initial state, no action yet
                    seed: seed_i,
                    turn: 0,
                    floor_start_turn: 0,
                    result: None,
                    search,
                }
            })
            .collect();
        Ok(MctsWorker {
            sessions,
            finished: Vec::new(),
            pending_leaves: Vec::new(),
            num_roots,
            exploration_constant,
            limits: StepLimits { per_game: max_steps, per_floor: None },
            terminal,
            search,
            base_seed: seed,
            next_game_id,
            game_source,
        })
    }

    fn result_to_dict<'py>(
        py: Python<'py>,
        result: &TerminalResult,
        num_steps: usize,
    ) -> PyResult<Bound<'py, PyDict>> {
        let result_dict = PyDict::new(py);
        result_dict.set_item("victory", result.victory)?;
        result_dict.set_item("hp", result.hp)?;
        result_dict.set_item("max_hp", result.max_hp)?;
        result_dict.set_item("floor", result.floor)?;
        result_dict.set_item("fight_progress", result.fight_progress)?;
        result_dict.set_item("timed_out", result.timed_out)?;
        result_dict.set_item("boss_hp_scales", result.boss_hp_scales.to_vec())?;
        result_dict.set_item("start_act", result.start_act)?;
        result_dict.set_item("num_steps", num_steps)?;
        Ok(result_dict)
    }

    fn extract_training_data<'py>(
        py: Python<'py>,
        games: &[FinishedGame],
    ) -> PyResult<(
        Vec<PyGameState>,
        Vec<Option<String>>,
        Vec<Bound<'py, PyDict>>,
    )> {
        let total_steps: usize = games.iter().map(|g| g.trajectory.len()).sum();
        let mut states = Vec::with_capacity(total_steps);
        let mut actions = Vec::with_capacity(total_steps);
        let mut results = Vec::with_capacity(games.len());

        for game in games {
            results.push(Self::result_to_dict(py, &game.result, game.trajectory.len())?);
            for TrajectoryStep { state, action, .. } in &game.trajectory {
                states.push(PyGameState { inner: state.clone() });
                actions.push(
                    action.as_ref().map(|a| serde_json::to_string(a).unwrap())
                );
            }
        }

        Ok((states, actions, results))
    }
}

#[pymethods]
impl MctsWorker {
    /// `value_head` selects the terminal value scale: "gaussian" (legacy floor + hp/max_hp)
    /// or "outcome" (utility in [0, 1] with the given progress_weight).
    /// `normalize_q` rescales Q to each tree's observed value range during selection.
    /// `use_priors` selects with PUCT over priors passed to `backprop` (one per legal
    /// action of each leaf), with an unvisited action valued at its parent's Q minus
    /// `fpu_reduction`; root priors get Dirichlet(`dirichlet_alpha`) noise with weight
    /// `dirichlet_epsilon` (0 for none, e.g. in evaluation).
    /// `boss_hp_scale` multiplies boss-fight monster HP (curriculum): one number for every
    /// act, or a list with one per act (see `BossHpScale`).
    #[new]
    #[pyo3(signature = (num_games, num_roots, exploration_constant, seed, combat_only=true, encounter=None, max_steps=500, value_head="gaussian", progress_weight=DEFAULT_PROGRESS_WEIGHT, normalize_q=true, boss_hp_scale=BossHpScale::EveryAct(1.0), use_priors=false, fpu_reduction=0.1, dirichlet_alpha=0.3, dirichlet_epsilon=0.0, final_act=1, start_act_weights=None))]
    fn new(
        py: Python<'_>,
        num_games: usize,
        num_roots: usize,
        exploration_constant: f64,
        seed: u64,
        combat_only: bool,
        encounter: Option<String>,
        max_steps: u64,
        value_head: &str,
        progress_weight: f64,
        normalize_q: bool,
        boss_hp_scale: BossHpScale,
        use_priors: bool,
        fpu_reduction: f64,
        dirichlet_alpha: f64,
        dirichlet_epsilon: f64,
        final_act: u8,
        start_act_weights: Option<Vec<f64>>,
    ) -> PyResult<Self> {
        use rayon::prelude::*;

        let boss_hp_scales = boss_hp_scale.per_act()?;
        if !(1..=4).contains(&final_act) {
            return Err(PyValueError::new_err(format!(
                "final_act must be in 1..=4, got {final_act}")));
        }
        let start_act_weights = self::start_act_weights(start_act_weights, final_act)?;
        let search = SearchOptions {
            normalize_q, use_priors, fpu_reduction, dirichlet_alpha, dirichlet_epsilon,
        };
        let terminal = Self::validate_options(value_head, progress_weight, search)?;
        let source = GameSource { combat_only, encounter, boss_hp_scales, final_act, start_act_weights };
        let sessions: Vec<GameSession> = py.allow_threads(|| {
            (0..num_games)
                .into_par_iter()
                .map(|i| source.build_session(i as u64, seed, num_roots, search))
                .collect()
        });
        Ok(MctsWorker {
            sessions,
            finished: Vec::new(),
            pending_leaves: Vec::new(),
            num_roots,
            exploration_constant,
            limits: StepLimits { per_game: max_steps, per_floor: None },
            terminal,
            search,
            base_seed: seed,
            next_game_id: num_games as u64,
            game_source: Some(source),
        })
    }

    /// Start one game from each of the given states (e.g. positions captured from
    /// earlier self-play), instead of from fresh games. States must not be terminal.
    /// Game i uses seed `seed + i`, as in the regular constructor: pass a different base
    /// seed than the run the states came from, or the searches reuse its determinizations.
    #[staticmethod]
    #[pyo3(signature = (states, num_roots, exploration_constant, seed, max_steps=500, value_head="gaussian", progress_weight=DEFAULT_PROGRESS_WEIGHT, normalize_q=true, use_priors=false, fpu_reduction=0.1, dirichlet_alpha=0.3, dirichlet_epsilon=0.0))]
    fn from_states(
        states: Vec<PyGameState>,
        num_roots: usize,
        exploration_constant: f64,
        seed: u64,
        max_steps: u64,
        value_head: &str,
        progress_weight: f64,
        normalize_q: bool,
        use_priors: bool,
        fpu_reduction: f64,
        dirichlet_alpha: f64,
        dirichlet_epsilon: f64,
    ) -> PyResult<Self> {
        if let Some(i) = states.iter().position(|s| StsState::new(s.inner.clone()).is_terminal()) {
            return Err(PyValueError::new_err(format!(
                "state {i} is terminal; from_states needs games that are still in progress"
            )));
        }
        let initial_states = states.into_iter().map(|s| s.inner).collect();
        Self::from_initial_states(
            initial_states, num_roots, exploration_constant, seed, max_steps, value_head,
            progress_weight,
            SearchOptions { normalize_q, use_priors, fpu_reduction, dirichlet_alpha, dirichlet_epsilon },
            None,
        )
    }

    /// Start `n` additional fresh games. Game `k` (counting every game started by
    /// this worker) gets seed `seed + k` and the worker's current `boss_hp_scale`.
    fn start_games(&mut self, py: Python<'_>, n: usize) -> PyResult<()> {
        use rayon::prelude::*;

        if !self.pending_leaves.is_empty() {
            return Err(PyValueError::new_err(
                "cannot start_games while leaves are pending; call backprop first"));
        }
        let Some(source) = self.game_source.clone() else {
            return Err(PyValueError::new_err(
                "start_games isn't supported on a worker created with from_states"));
        };
        if n == 0 {
            return Ok(());
        }
        let start_id = self.next_game_id;
        let base_seed = self.base_seed;
        let num_roots = self.num_roots;
        let search = self.search;
        let new_sessions: Vec<GameSession> = py.allow_threads(|| {
            (0..n)
                .into_par_iter()
                .map(|i| source.build_session(start_id + i as u64, base_seed, num_roots, search))
                .collect()
        });
        self.next_game_id += n as u64;
        self.sessions.extend(new_sessions);
        Ok(())
    }

    /// Also cut a game off, as a loss, after this many moves on one floor (None: no limit).
    /// `max_steps` still limits the whole game.
    fn set_max_steps_per_floor(&mut self, max_steps: Option<u64>) {
        self.limits.per_floor = max_steps;
    }

    /// Set the boss HP multiplier, as in the constructor, for games started from now on (curriculum).
    /// Games already in progress keep the scale they were started with.
    fn set_boss_hp_scale(&mut self, boss_hp_scale: BossHpScale) -> PyResult<()> {
        let boss_hp_scales = boss_hp_scale.per_act()?;
        let Some(source) = &mut self.game_source else {
            return Err(PyValueError::new_err(
                "set_boss_hp_scale isn't supported on a worker created with from_states"));
        };
        source.boss_hp_scales = boss_hp_scales;
        Ok(())
    }

    /// Select and expand one leaf per tree for all active games.
    /// Terminal leaves are backpropped immediately in Rust.
    /// Returns non-terminal leaf states (1:1 with internal pending_leaves).
    /// Games are processed in parallel; leaves are returned in (game, root) order.
    fn select_leaves(&mut self, py: Python<'_>) -> Vec<PyGameState> {
        use rayon::prelude::*;

        self.pending_leaves.clear();
        let exploration_constant = self.exploration_constant;
        let terminal = self.terminal;
        let sessions = &mut self.sessions;

        let per_game: Vec<Vec<(PendingLeaf, GameState)>> = py.allow_threads(|| {
            sessions
                .par_iter_mut()
                .enumerate()
                .map(|(game_idx, session)| {
                    let mut leaves = Vec::new();
                    if session.result.is_some() {
                        return leaves;
                    }
                    for (root_idx, tree) in session.roots.iter_mut().enumerate() {
                        let leaf_idx = tree.select_and_expand(exploration_constant);
                        let leaf_node = &tree.nodes[leaf_idx];

                        if leaf_node.state.is_terminal() {
                            let val = terminal.of(&leaf_node.state.inner);
                            tree.backprop(leaf_idx, val);
                        } else {
                            leaves.push((
                                PendingLeaf { game_idx, root_idx, leaf_node_idx: leaf_idx },
                                leaf_node.state.inner.clone(),
                            ));
                        }
                    }
                    leaves
                })
                .collect()
        });

        let total: usize = per_game.iter().map(Vec::len).sum();
        self.pending_leaves.reserve(total);
        let mut leaf_states = Vec::with_capacity(total);
        for (pending, inner) in per_game.into_iter().flatten() {
            self.pending_leaves.push(pending);
            leaf_states.push(PyGameState { inner });
        }
        leaf_states
    }

    /// Expand every not-yet-expanded root action of every tree, for all active
    /// games. Terminal children are backpropped immediately in Rust; the others
    /// are returned (1:1 with internal pending_leaves) for `backprop`. Followed by
    /// `step_games`, this plays greedily on the leaf values (no search).
    fn expand_roots(&mut self) -> Vec<PyGameState> {
        self.pending_leaves.clear();
        let terminal = self.terminal;
        let mut leaf_states = Vec::new();
        for (game_idx, session) in self.sessions.iter_mut().enumerate() {
            if session.result.is_some() {
                continue;
            }
            for (root_idx, tree) in session.roots.iter_mut().enumerate() {
                let root = tree.root();
                let actions = tree.nodes[root].unexpanded_actions.clone();
                for action in actions {
                    let leaf_idx = tree.add_child(root, action);
                    let leaf_node = &tree.nodes[leaf_idx];
                    if leaf_node.state.is_terminal() {
                        let val = terminal.of(&leaf_node.state.inner);
                        tree.backprop(leaf_idx, val);
                    } else {
                        self.pending_leaves.push(PendingLeaf { game_idx, root_idx, leaf_node_idx: leaf_idx });
                        leaf_states.push(PyGameState { inner: leaf_node.state.inner.clone() });
                    }
                }
            }
        }
        leaf_states
    }

    /// Run random rollouts for all active games, parallelized across trees.
    /// Does num_iterations iterations per tree entirely in Rust.
    fn run_random_rollouts(&mut self, num_iterations: usize) -> PyResult<()> {
        use rayon::prelude::*;

        // Random rollouts never set priors, so PUCT would never expand past the root.
        if self.search.use_priors {
            return Err(PyValueError::new_err(
                "run_random_rollouts needs a worker without use_priors (rollouts don't set priors)"));
        }

        let exploration_constant = self.exploration_constant;
        let terminal = self.terminal;

        // Collect mutable refs to all (tree, seed) pairs for active games
        let tree_tasks: Vec<_> = self.sessions.iter_mut()
            .filter(|s| s.result.is_none())
            .flat_map(|session| {
                let seed = session.seed;
                let turn = session.turn;
                session.roots.iter_mut().enumerate().map(move |(root_idx, tree)| {
                    (tree, seed.wrapping_add(root_idx as u64).wrapping_add(turn * 1000))
                })
            })
            .collect();

        tree_tasks.into_par_iter().for_each(|(tree, rng_seed)| {
            use crate::mcts_adapter::StsRandomEvaluator;
            use mcts::Evaluator;
            use rand::SeedableRng;

            let evaluator = StsRandomEvaluator { terminal };
            let mut rng = rand::rngs::SmallRng::seed_from_u64(rng_seed);

            for _ in 0..num_iterations {
                let leaf_idx = tree.select_and_expand(exploration_constant);
                let leaf_node = &tree.nodes[leaf_idx];
                let val = if leaf_node.state.is_terminal() {
                    terminal.of(&leaf_node.state.inner)
                } else {
                    evaluator.evaluate(&leaf_node.state, &mut rng)
                };
                tree.backprop(leaf_idx, val);
            }
        });
        Ok(())
    }

    /// Backprop neural network values into pending leaves. With `use_priors`,
    /// `priors` gives each leaf's prior over its legal actions (in
    /// `available_actions()` order); root priors get the Dirichlet noise.
    #[pyo3(signature = (values, priors=None))]
    fn backprop(&mut self, values: Vec<f64>, priors: Option<Vec<Vec<f64>>>) -> PyResult<()> {
        use rand::SeedableRng;

        if values.len() != self.pending_leaves.len() {
            return Err(PyValueError::new_err(format!(
                "Expected {} values, got {}",
                self.pending_leaves.len(),
                values.len()
            )));
        }
        if let Some(p) = &priors {
            if p.len() != values.len() {
                return Err(PyValueError::new_err(format!(
                    "Expected {} priors, got {}", values.len(), p.len())));
            }
        }
        // Check every leaf's priors before changing any tree, so an error leaves the
        // trees and pending leaves as they were and the call can be retried.
        for (k, pending) in self.pending_leaves.iter().enumerate() {
            let session = &self.sessions[pending.game_idx];
            if !session.search.use_priors {
                continue;
            }
            // Without priors a node is never expanded past.
            let Some(p) = priors.as_ref().map(|p| &p[k]) else {
                return Err(PyValueError::new_err("this worker uses priors; pass them to backprop"));
            };
            let num_actions = session.roots[pending.root_idx].nodes[pending.leaf_node_idx].actions.len();
            if p.len() != num_actions {
                return Err(PyValueError::new_err(format!(
                    "Leaf {k} has {num_actions} legal actions but {} priors", p.len())));
            }
            if let Some(bad) = p.iter().find(|x| !x.is_finite() || **x < 0.0) {
                return Err(PyValueError::new_err(format!(
                    "Leaf {k} has a prior of {bad}; priors must be finite and non-negative")));
            }
        }
        let mut priors = priors.map(|p| p.into_iter());
        for (pending, &value) in self.pending_leaves.iter().zip(values.iter()) {
            let session = &mut self.sessions[pending.game_idx];
            let search = session.search;
            let tree = &mut session.roots[pending.root_idx];
            tree.backprop(pending.leaf_node_idx, value);
            let p = priors.as_mut().and_then(|it| it.next());
            if !search.use_priors {
                continue;
            }
            let mut p = p.expect("checked above");
            if pending.leaf_node_idx == tree.root() && search.dirichlet_epsilon > 0.0 {
                let noise_seed = session.seed
                    .wrapping_mul(0x9E3779B97F4A7C15)
                    .wrapping_add(session.turn.wrapping_mul(1000) + pending.root_idx as u64);
                let mut rng = rand::rngs::SmallRng::seed_from_u64(noise_seed);
                add_dirichlet_noise(&mut p, search.dirichlet_alpha, search.dirichlet_epsilon, &mut rng);
            }
            tree.set_priors(pending.leaf_node_idx, p);
        }
        self.pending_leaves.clear();
        Ok(())
    }

    /// Aggregate visits, pick best action, apply it, rebuild trees.
    /// Returns a list of dicts with info about each stepped game.
    /// Games are stepped in parallel; the returned dicts are in game order.
    fn step_games<'py>(&mut self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        use rayon::prelude::*;

        // With priors, the first search iteration only evaluates the root; children
        // are expanded from the second on. A root with no expanded child has nothing
        // to pick from.
        if let Some(session) = self.sessions.iter().find(|s| {
            s.result.is_none() && s.search.use_priors
                && s.roots.iter().all(|t| t.nodes[t.root()].children.is_empty())
        }) {
            return Err(PyValueError::new_err(format!(
                "game {} has no expanded root action: with use_priors, run at least 2 search \
                 iterations per move", session.game_id)));
        }

        let num_roots = self.num_roots;
        let limits = self.limits;
        let sessions = &mut self.sessions;
        let stepped: Vec<Result<(String, u32, bool), serde_json::Error>> = py.allow_threads(|| {
            sessions
                .par_iter_mut()
                .filter_map(|session| step_session(session, num_roots, limits))
                .map(|(best_action, best_visits, finished)| {
                    serde_json::to_string(&best_action).map(|json| (json, best_visits, finished))
                })
                .collect()
        });

        // Move finished games into lean FinishedGame records, dropping search trees
        // and base_state immediately.
        let mut active = Vec::with_capacity(self.sessions.len());
        let mut newly_finished = false;
        for session in self.sessions.drain(..) {
            if let Some(result) = session.result {
                self.finished.push(FinishedGame {
                    game_id: session.game_id,
                    result,
                    trajectory: session.trajectory,
                });
                newly_finished = true;
            } else {
                active.push(session);
            }
        }
        self.sessions = active;
        if newly_finished {
            self.finished.sort_by_key(|g| g.game_id);
        }

        let mut results = Vec::with_capacity(stepped.len());
        for entry in stepped {
            let (action_json, best_visits, finished) = entry
                .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))?;
            let dict = PyDict::new(py);
            dict.set_item("action", action_json)?;
            dict.set_item("visits", best_visits)?;
            dict.set_item("finished", finished)?;
            results.push(dict);
        }

        Ok(results)
    }

    /// Return training data from finished games (non-destructive; stays until
    /// `take_finished_games()` is called).
    /// Returns (states, actions, results) where results is a list of dicts
    /// with raw terminal info (one per game, not per trajectory step).
    fn get_training_data<'py>(&mut self, py: Python<'py>) -> PyResult<(
        Vec<PyGameState>,
        Vec<Option<String>>,
        Vec<Bound<'py, PyDict>>,
    )> {
        Self::extract_training_data(py, &self.finished)
    }

    /// Search value of each state returned by `get_training_data` (same order):
    /// the Q of the child that was played, pooled over roots by visits, on the
    /// leaf-value scale. None for terminal states.
    fn get_search_values(&self) -> Vec<Option<f64>> {
        self.finished
            .iter()
            .flat_map(|g| g.trajectory.iter().map(|t| t.search_value))
            .collect()
    }

    /// Root visit counts of each state returned by `get_training_data` (same
    /// order), one per action of the state's `available_actions()` in that
    /// order: the policy target. None for terminal states and states the
    /// search made no visits from.
    fn get_policy_targets(&self) -> Vec<Option<Vec<u32>>> {
        self.finished
            .iter()
            .flat_map(|g| g.trajectory.iter().map(|t| t.visits.clone()))
            .collect()
    }

    /// Drain all games that finished since the last call, in deterministic
    /// `game_id` order, returning `(states, actions, results, search_values,
    /// policy_targets)` aligned identically to `get_training_data` /
    /// `get_search_values` / `get_policy_targets`. Unfinished games stay active.
    fn take_finished_games<'py>(&mut self, py: Python<'py>) -> PyResult<(
        Vec<PyGameState>,
        Vec<Option<String>>,
        Vec<Bound<'py, PyDict>>,
        Vec<Option<f64>>,
        Vec<Option<Vec<u32>>>,
    )> {
        let finished = std::mem::take(&mut self.finished);
        let total_steps: usize = finished.iter().map(|g| g.trajectory.len()).sum();
        let mut states = Vec::with_capacity(total_steps);
        let mut actions = Vec::with_capacity(total_steps);
        let mut results = Vec::with_capacity(finished.len());
        let mut search_values = Vec::with_capacity(total_steps);
        let mut policy_targets = Vec::with_capacity(total_steps);

        for game in finished {
            results.push(Self::result_to_dict(py, &game.result, game.trajectory.len())?);
            for TrajectoryStep { state, action, search_value, visits } in game.trajectory {
                states.push(PyGameState { inner: state });
                actions.push(action.as_ref().map(|a| serde_json::to_string(a).unwrap()));
                search_values.push(search_value);
                policy_targets.push(visits);
            }
        }
        Ok((states, actions, results, search_values, policy_targets))
    }

    /// Diagnostic: shape of each in-progress game's first tree, in game order.
    /// Call after the search for a move, before `step_games`. Returns dicts with
    /// `nodes`, `max_depth` (deepest node, in actions), `pv_depth` (length of the
    /// most-visited path from the root), `pv_end_turns` (EndTurns on that path),
    /// `pv_leaves_combat` (the path's last node is no longer in the root's fight)
    /// and `in_combat` (root state is in a fight).
    fn tree_stats<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let mut out = Vec::new();
        for session in self.sessions.iter().filter(|s| s.result.is_none()) {
            let tree = &session.roots[0];
            let mut depth = vec![0usize; tree.nodes.len()];
            let mut max_depth = 0;
            for (i, node) in tree.nodes.iter().enumerate() {
                for &c in &node.children {
                    depth[c] = depth[i] + 1;
                    max_depth = max_depth.max(depth[c]);
                }
            }
            let mut idx = tree.root();
            let mut pv_depth = 0;
            let mut pv_end_turns = 0;
            while let Some(&best) = tree.nodes[idx].children.iter().max_by_key(|&&c| tree.nodes[c].visits) {
                if tree.nodes[best].visits == 0 {
                    break;
                }
                if matches!(tree.nodes[best].action, Some(Action::EndTurn)) {
                    pv_end_turns += 1;
                }
                idx = best;
                pv_depth += 1;
            }
            let root_combat = tree.nodes[tree.root()].state.inner.active_combat().is_some();
            let end_combat = tree.nodes[idx].state.inner.active_combat().is_some();
            let dict = PyDict::new(py);
            dict.set_item("nodes", tree.nodes.len())?;
            dict.set_item("max_depth", max_depth)?;
            dict.set_item("pv_depth", pv_depth)?;
            dict.set_item("pv_end_turns", pv_end_turns)?;
            dict.set_item("pv_leaves_combat", root_combat && !end_combat)?;
            dict.set_item("in_combat", root_combat)?;
            dict.set_item("floor", session.base_state.inner.floor)?;
            out.push(dict);
        }
        Ok(out)
    }

    /// Diagnostic: each in-progress game's root search, from its first tree, in
    /// game order. Call after the search for a move, before `step_games`. Returns
    /// dicts with `game` (index), `state` (the root state) and `actions`: one dict
    /// per legal action in `available_actions()` order, with `action` (JSON),
    /// `prior` (None without priors), `visits`, `q` (mean backed-up value, None if
    /// unvisited) and `ends_fight` (the root is in a fight and the action's child
    /// is out of it; None if unexpanded).
    fn root_stats<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let mut out = Vec::new();
        for session in &self.sessions {
            let tree = &session.roots[0];
            let root = &tree.nodes[tree.root()];
            let root_combat = root.state.inner.active_combat().is_some();
            let mut actions = Vec::new();
            for (i, action) in root.actions.iter().enumerate() {
                let child = root.action_children[i].map(|c| &tree.nodes[c]);
                let visited = child.filter(|c| c.visits > 0);
                let d = PyDict::new(py);
                d.set_item("action", serde_json::to_string(action)
                    .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))?)?;
                d.set_item("prior", root.priors.as_ref().map(|p| p[i]))?;
                d.set_item("visits", child.map_or(0, |c| c.visits))?;
                d.set_item("q", visited.map(|c| c.q()))?;
                d.set_item("ends_fight", child.map(|c| root_combat && c.state.inner.active_combat().is_none()))?;
                actions.push(d);
            }
            let dict = PyDict::new(py);
            dict.set_item("game", session.game_id)?;
            dict.set_item("state", PyGameState { inner: root.state.inner.clone() })?;
            dict.set_item("actions", actions)?;
            out.push(dict);
        }
        Ok(out)
    }

    /// Count of games still in progress.
    fn active_game_count(&self) -> usize {
        self.sessions.len()
    }

    /// Count of finished games waiting to be drained by `take_finished_games`.
    fn finished_game_count(&self) -> usize {
        self.finished.len()
    }

    /// Total number of games started by this worker so far.
    fn games_started(&self) -> u64 {
        self.next_game_id
    }
}

// --- Batch token extraction for fast featurization ---

/// Pre-extracted token data for a batch of game states.
/// All variable-length fields are padded to the max length in the batch.
/// Padding uses 0 for indices and 0.0 for scalars.
#[pyclass]
#[derive(Clone)]
struct TokenData {
    /// Player scalars: (batch, 8) — [hp, max_hp, gold, floor, then each act's boss_hp_scale]
    #[pyo3(get)]
    player_scalars: Vec<Vec<f32>>,
    /// Whether each state is in combat: (batch,)
    #[pyo3(get)]
    in_combat: Vec<bool>,
    /// Combat scalars: (batch, 4) — [block, energy, die_roll, turn]. 0 if not in combat.
    #[pyo3(get)]
    combat_scalars: Vec<Vec<f32>>,
    /// Held potion ID indices (empty slots skipped): (batch, max_potions). Padded with 0.
    #[pyo3(get)]
    potion_indices: Vec<Vec<u32>>,
    /// Number of held potions per state: (batch,)
    #[pyo3(get)]
    potion_lengths: Vec<u32>,
    /// Relic ID indices: (batch, max_relics). Padded with 0.
    #[pyo3(get)]
    relic_indices: Vec<Vec<u32>>,
    /// Relic state scalars: (batch, max_relics, 2) — `[effective_counter, usable_now]`. Padded with `[0.0, 0.0]`.
    #[pyo3(get)]
    relic_scalars: Vec<Vec<Vec<f32>>>,
    /// Number of relics per state: (batch,)
    #[pyo3(get)]
    relic_lengths: Vec<u32>,
    /// Deck card ID indices: (batch, max_deck). Padded with 0.
    #[pyo3(get)]
    deck_card_indices: Vec<Vec<u32>>,
    /// Deck lengths per state: (batch,)
    #[pyo3(get)]
    deck_lengths: Vec<u32>,
    /// Card pile card ID indices: (batch, max_pile_total). Padded with 0.
    #[pyo3(get)]
    pile_card_indices: Vec<Vec<u32>>,
    /// Card pile type indices (0=hand, 1=draw, 2=discard, 3=exhaust): (batch, max_pile_total)
    #[pyo3(get)]
    pile_type_indices: Vec<Vec<u32>>,
    /// Card pile total lengths per state: (batch,)
    #[pyo3(get)]
    pile_lengths: Vec<u32>,
    /// Number of alive monsters per state: (batch,)
    #[pyo3(get)]
    monster_counts: Vec<u32>,
    /// Monster ID indices: (batch, max_monsters). Padded with 0.
    #[pyo3(get)]
    monster_id_indices: Vec<Vec<u32>>,
    /// Monster position indices (0..MAX_ENCODED_MONSTERS, rank in encoded turn order):
    /// (batch, max_monsters). Padded with 0.
    #[pyo3(get)]
    monster_position_indices: Vec<Vec<u32>>,
    /// Monster scalars: (batch, max_monsters, 5) — [hp, max_hp, block, damage, hits]. Padded with 0.
    #[pyo3(get)]
    monster_scalars: Vec<Vec<Vec<f32>>>,
    /// Monster intent indices: (batch, max_monsters). 0=UNKNOWN, 1=ATTACK, 2=ATTACK_BUFF, 3=BUFF.
    #[pyo3(get)]
    monster_intent_indices: Vec<Vec<u32>>,
    /// Player power ID indices: (batch, max_player_powers). Padded with 0.
    #[pyo3(get)]
    player_power_indices: Vec<Vec<u32>>,
    /// Player power amounts: (batch, max_player_powers). Padded with 0.
    #[pyo3(get)]
    player_power_amounts: Vec<Vec<f32>>,
    /// Player power counts: (batch,)
    #[pyo3(get)]
    player_power_counts: Vec<u32>,
    /// Monster power ID indices: (batch, max_total_monster_powers). Padded with 0.
    /// Flattened across all alive monsters per state.
    #[pyo3(get)]
    monster_power_indices: Vec<Vec<u32>>,
    /// Monster power amounts: (batch, max_total_monster_powers). Padded with 0.
    #[pyo3(get)]
    monster_power_amounts: Vec<Vec<f32>>,
    /// Monster position for each power token: (batch, max_total_monster_powers). Padded with 0.
    #[pyo3(get)]
    monster_power_positions: Vec<Vec<u32>>,
    /// Monster power total counts: (batch,)
    #[pyo3(get)]
    monster_power_counts: Vec<u32>,
    /// Legal actions per state, in `available_actions()` order: (batch,).
    /// All zero unless extracted with `with_actions=True`.
    #[pyo3(get)]
    action_counts: Vec<u32>,
    /// Per action, padded with 0 to (batch, max_actions) and flattened, row-major
    /// (batch * max_actions * 6 values):
    /// [kind, object type, object index, hand pointer, potion pointer, target pointer].
    /// Kinds: `action_kind_index`. Object types: `ActionObject`; the index is into
    /// the card/potion/relic ID lists, `map_kind_index`, or a label hash bucket.
    /// Pointers are 1 + the position among this state's hand cards (the first
    /// pile tokens), held potions, or encoded monsters; 0 for none.
    #[pyo3(get)]
    action_features: Vec<u32>,
}

/// Object type of an action in `TokenData.action_features` (the second value),
/// exported to Python as `ActionObject` so the network reads the same values.
#[pyclass(eq, eq_int, frozen)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionObject {
    NoObject = 0,
    Card = 1,
    Potion = 2,
    Relic = 3,
    Map = 4,
    Label = 5,
}

/// Number of hash buckets for option labels (events, Neow, choices, rewards).
const NUM_LABEL_BUCKETS: u32 = 256;
const NUM_ACTION_KINDS: u32 = 34;

fn action_kind_index(action: &Action) -> u32 {
    match action {
        Action::TravelTo { .. } => 0,
        // The quick start is part of Neow's event: its buttons share the kind, so checkpoints
        // from before it still fit, and the labels tell them apart.
        Action::PickNeowBlessing { .. } | Action::PickQuickStartOption { .. } => 1,
        Action::PickEventOption { .. } => 2,
        Action::TakeCard { .. } => 3,
        Action::SkipCardReward => 4,
        Action::TakeReward { .. } => 5,
        Action::TakeRewardCard { .. } => 6,
        Action::PickBossRelic { .. } => 7,
        Action::SkipBossRelic => 8,
        Action::BuyCard { .. } => 9,
        Action::BuyRelic { .. } => 10,
        Action::BuyPotion { .. } => 11,
        Action::Purge { .. } => 12,
        Action::LeaveShop => 13,
        Action::Rest { .. } => 14,
        Action::Smith { .. } => 15,
        Action::OpenChest { .. } => 16,
        Action::PickGridCard { .. } => 17,
        Action::PickHandCard { .. } => 18,
        // Recall shares the kind of a labelled choice, so it needs no new input of its own.
        Action::PickChoice { .. } | Action::Recall { .. } => 19,
        Action::PickDiscard { .. } => 20,
        Action::PickExhaust { .. } => 21,
        Action::PickTarget { .. } => 22,
        Action::PickAutoPlay { .. } => 23,
        Action::PickCustomScreenOption { .. } => 24,
        Action::PlayCard { .. } => 25,
        Action::EndTurn => 26,
        Action::UsePotion { .. } => 27,
        Action::DiscardPotion { .. } => 28,
        Action::Proceed => 29,
        Action::Skip => 30,
        Action::UseRelic { .. } => 31,
        Action::LockInDie { .. } => 32,
        Action::UsePower { .. } => 33,
    }
}

fn map_kind_index(kind: crate::map::MapNodeKind) -> u32 {
    use crate::map::MapNodeKind::*;
    match kind {
        Monster => 0, Elite => 1, Rest => 2, Shop => 3,
        Event => 4, Treasure => 5, Boss => 6, Unknown => 7,
    }
}

/// Stable hash bucket (FNV-1a) for an option label.
fn label_bucket(label: &str) -> u32 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in label.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    (h % NUM_LABEL_BUCKETS as u64) as u32
}

/// [kind, object type, object index, hand ptr, potion ptr, target ptr] for each
/// of `s.available_actions()`, in order (see `TokenData::action_features`).
/// Unknown IDs get no object rather than an error.
fn extract_action_features(
    s: &GameState,
    card_id_map: &std::collections::HashMap<&str, u32>,
    potion_id_map: &std::collections::HashMap<&str, u32>,
    relic_id_map: &std::collections::HashMap<&str, u32>,
) -> Vec<[u32; 6]> {
    let card = |c: &crate::types::Card| card_id_map.get(c.id.as_str())
        .map_or((ActionObject::NoObject, 0), |&i| (ActionObject::Card, i));
    let potion = |id: &str| potion_id_map.get(id)
        .map_or((ActionObject::NoObject, 0), |&i| (ActionObject::Potion, i));
    let relic = |id: &str| relic_id_map.get(id)
        .map_or((ActionObject::NoObject, 0), |&i| (ActionObject::Relic, i));
    let label = |l: &str| (ActionObject::Label, label_bucket(l));

    // Monster storage index -> 1 + rank among encoded monsters in turn order (0 if dead or past MAX_ENCODED_MONSTERS).
    let target_ptr_of = match s.active_combat() {
        Some(Screen::Combat { monsters, turn_order, .. }) => {
            crate::screen::monster_target_ptrs(monsters, turn_order)
        }
        _ => Vec::new(),
    };
    let target_ptr = |idx: u8| target_ptr_of.get(idx as usize).copied().unwrap_or(0);
    // Potion slot -> 1 + position among held potions (the network's potion tokens).
    let potion_ptr = |slot: u8| {
        let slot = slot as usize;
        if s.potions.get(slot).map_or(true, |p| p.is_none()) {
            return 0;
        }
        1 + s.potions[..slot].iter().filter(|p| p.is_some()).count() as u32
    };

    s.available_actions().iter().map(|a| {
        let (mut obj, mut hand, mut pot, mut target) = ((ActionObject::NoObject, 0), 0, 0, 0);
        match a {
            Action::TravelTo { kind, .. } => obj = (ActionObject::Map, map_kind_index(*kind)),
            Action::PickNeowBlessing { label: l, .. }
            | Action::PickQuickStartOption { label: l, .. }
            | Action::PickEventOption { label: l, .. }
            | Action::PickChoice { label: l, .. }
            | Action::PickCustomScreenOption { label: l, .. } => obj = label(l),
            Action::TakeCard { card: c, .. }
            | Action::TakeRewardCard { card: c, .. }
            | Action::BuyCard { card: c, .. }
            | Action::PickGridCard { card: c, .. }
            | Action::PickHandCard { card: c, .. }
            | Action::PickDiscard { card: c, .. }
            | Action::PickExhaust { card: c, .. }
            | Action::PickAutoPlay { card: c, .. } => obj = card(c),
            Action::TakeReward { choice_index } => {
                if let Screen::CombatRewards { rewards, .. } = s.current_screen() {
                    if let Some(r) = rewards.get(*choice_index as usize) {
                        obj = match (&r.relic, &r.potion) {
                            (Some(rl), _) => relic(&rl.id),
                            (_, Some(p)) => potion(&p.id),
                            _ => label(&r.reward_type),
                        };
                    }
                }
            }
            Action::PickBossRelic { choice_index } => {
                if let Screen::BossRelic { relics, .. } = s.current_screen() {
                    if let Some(r) = relics.get(*choice_index as usize) {
                        obj = relic(&r.id);
                    }
                }
            }
            Action::BuyRelic { relic: id, .. } => obj = relic(id),
            Action::BuyPotion { potion: id, .. } => obj = potion(id),
            Action::PickTarget { target_index, .. } => target = target_ptr(*target_index),
            Action::PlayCard { hand_index, target_index, .. } => {
                hand = *hand_index as u32 + 1;
                target = target_index.map_or(0, target_ptr);
            }
            Action::UsePotion { slot, .. } | Action::DiscardPotion { slot } => pot = potion_ptr(*slot),
            Action::UseRelic { relic_id, .. } => obj = relic(relic_id),
            Action::Recall { .. } => obj = label("recall"),
            Action::LockInDie { roll } => obj = label(&format!("lock_die_{}", roll)),
            Action::UsePower { power_id, .. } => obj = label(&format!("use_power_{}", power_id)),
            _ => {}
        }
        [action_kind_index(a), obj.0 as u32, obj.1, hand, pot, target]
    }).collect()
}

/// Extract token data from a batch of GameStates.
/// card_ids, monster_ids, power_ids, potion_ids, and relic_ids define the index
/// mappings (must match the embedding tables).
/// With `with_actions`, also extracts each state's legal actions (`action_counts`, `action_features`).
#[pyfunction]
#[pyo3(signature = (states, card_ids, monster_ids, power_ids, potion_ids, relic_ids, with_actions=false))]
fn extract_token_data(
    states: Vec<PyRef<PyGameState>>,
    card_ids: Vec<String>,
    monster_ids: Vec<String>,
    power_ids: Vec<String>,
    potion_ids: Vec<String>,
    relic_ids: Vec<String>,
    with_actions: bool,
) -> PyResult<TokenData> {
    use std::collections::HashMap;

    let card_id_map: HashMap<&str, u32> = card_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let potion_id_map: HashMap<&str, u32> = potion_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let relic_id_map: HashMap<&str, u32> = relic_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let power_id_map: HashMap<&str, u32> = power_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let intent_map: HashMap<&str, u32> = [
        ("UNKNOWN", 0), ("ATTACK", 1), ("ATTACK_BUFF", 2), ("BUFF", 3),
    ].into_iter().collect();
    let monster_id_map: HashMap<&str, u32> = monster_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();

    let batch = states.len();

    let mut player_scalars = Vec::with_capacity(batch);
    let mut in_combat = Vec::with_capacity(batch);
    let mut combat_scalars = Vec::with_capacity(batch);
    let mut deck_cards: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut potion_out: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut relic_out: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut relic_scalar_out: Vec<Vec<Vec<f32>>> = Vec::with_capacity(batch);
    let mut pile_cards: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut pile_types: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut monster_counts = Vec::with_capacity(batch);
    let mut monster_ids_out: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut monster_positions: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut monster_scalar_out: Vec<Vec<Vec<f32>>> = Vec::with_capacity(batch);
    let mut monster_intents: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut player_power_ids: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut player_power_amts: Vec<Vec<f32>> = Vec::with_capacity(batch);
    let mut monster_power_ids: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut monster_power_amts: Vec<Vec<f32>> = Vec::with_capacity(batch);
    let mut monster_power_pos: Vec<Vec<u32>> = Vec::with_capacity(batch);

    let mut action_features: Vec<Vec<[u32; 6]>> = Vec::with_capacity(batch);

    for state_ref in &states {
        let s = &state_ref.inner;

        action_features.push(if with_actions {
            extract_action_features(s, &card_id_map, &potion_id_map, &relic_id_map)
        } else {
            Vec::new()
        });

        // Player scalars
        // The scored floor, not the room counter: a quick start or the Secret Portal skips
        // floors the counter never counts. Otherwise they agree.
        let floor = crate::mcts_adapter::progress_floor(s);
        let mut scalars = vec![s.hp as f32, s.max_hp as f32, s.gold as f32, floor as f32];
        scalars.extend(s.boss_hp_scales);
        player_scalars.push(scalars);

        // Deck
        let mut d = Vec::with_capacity(s.deck.len());
        for card in &s.deck {
            let idx = card_id_map.get(card.id.as_str()).copied()
                .ok_or_else(|| PyValueError::new_err(format!("Unknown card ID: {}", card.id)))?;
            d.push(idx);
        }
        deck_cards.push(d);

        // Potions (held ones only) and relics
        let mut p = Vec::new();
        for potion in s.potions.iter().flatten() {
            let idx = potion_id_map.get(potion.id.as_str()).copied()
                .ok_or_else(|| PyValueError::new_err(format!("Unknown potion ID: {}", potion.id)))?;
            p.push(idx);
        }
        potion_out.push(p);
        let mut r = Vec::with_capacity(s.relics.len());
        let mut rs = Vec::with_capacity(s.relics.len());
        for (ri, relic) in s.relics.iter().enumerate() {
            let idx = relic_id_map.get(relic.id.as_str()).copied()
                .ok_or_else(|| PyValueError::new_err(format!("Unknown relic ID: {}", relic.id)))?;
            r.push(idx);
            let usable = if s.relic_usable_now(ri) { 1.0 } else { 0.0 };
            rs.push(vec![s.relic_effective_counter(ri), usable]);
        }
        relic_out.push(r);
        relic_scalar_out.push(rs);

        // Combat data, also while a sub-screen (target select, ...) is on top.
        if let Some(Screen::Combat {
            player_block, player_energy, die_roll, turn,
            hand, draw_pile, discard_pile, exhaust_pile,
            monsters, turn_order, player_powers, ..
        }) = s.active_combat() {
            in_combat.push(true);
            combat_scalars.push(vec![
                *player_block as f32,
                *player_energy as f32,
                die_roll.unwrap_or(0) as f32,
                *turn as f32,
            ]);

            // Card piles: hand=0, draw=1, discard=2, exhaust=3
            let mut pc = Vec::new();
            let mut pt = Vec::new();
            for (pile, type_idx) in [
                (hand.iter().map(|hc| &hc.card).collect::<Vec<_>>(), 0u32),
                (draw_pile.iter().collect::<Vec<_>>(), 1),
                (discard_pile.iter().collect::<Vec<_>>(), 2),
                (exhaust_pile.iter().collect::<Vec<_>>(), 3),
            ] {
                for card in pile {
                    let idx = card_id_map.get(card.id.as_str()).copied()
                        .ok_or_else(|| PyValueError::new_err(format!("Unknown card ID: {}", card.id)))?;
                    pc.push(idx);
                    pt.push(type_idx);
                }
            }
            pile_cards.push(pc);
            pile_types.push(pt);

            // Monsters: living and half-dead monsters in turn order, capped at MAX_ENCODED_MONSTERS,
            // with position being the rank in that encoded order.
            let encoded = crate::screen::encoded_monster_order(monsters, turn_order);
            let mut m_ids = Vec::with_capacity(encoded.len());
            let mut m_pos = Vec::with_capacity(encoded.len());
            let mut m_scalars = Vec::with_capacity(encoded.len());
            let mut m_intents = Vec::with_capacity(encoded.len());
            for &(m_idx, rank) in &encoded {
                let m = &monsters[m_idx];
                let mid = monster_id_map.get(m.id.as_str()).copied()
                    .ok_or_else(|| PyValueError::new_err(format!("Unknown monster ID: {}", m.id)))?;
                m_ids.push(mid);
                m_pos.push(rank);
                m_scalars.push(vec![
                    m.hp as f32,
                    m.max_hp as f32,
                    m.block as f32,
                    m.damage.unwrap_or(0) as f32,
                    m.hits as f32,
                ]);
                m_intents.push(*intent_map.get(m.intent.as_str()).unwrap_or(&0));
            }
            monster_counts.push(m_ids.len() as u32);
            monster_ids_out.push(m_ids);
            monster_positions.push(m_pos);
            monster_scalar_out.push(m_scalars);
            monster_intents.push(m_intents);

            // Monster powers: sparse (id, amount, rank) per power
            let mut mp_ids = Vec::new();
            let mut mp_amts = Vec::new();
            let mut mp_pos = Vec::new();
            for &(m_idx, rank) in &encoded {
                let m = &monsters[m_idx];
                for p in &m.powers {
                    if let Some(&idx) = power_id_map.get(p.id.as_str()) {
                        mp_ids.push(idx);
                        mp_amts.push(p.amount as f32);
                        mp_pos.push(rank);
                    }
                }
            }
            monster_power_ids.push(mp_ids);
            monster_power_amts.push(mp_amts);
            monster_power_pos.push(mp_pos);

            // Player powers: sparse (id, amount) per power
            let mut pp_ids = Vec::new();
            let mut pp_amts = Vec::new();
            for p in player_powers {
                if let Some(&idx) = power_id_map.get(p.id.as_str()) {
                    pp_ids.push(idx);
                    pp_amts.push(p.amount as f32);
                }
            }
            player_power_ids.push(pp_ids);
            player_power_amts.push(pp_amts);
        } else {
            in_combat.push(false);
            combat_scalars.push(vec![0.0, 0.0, 0.0, 0.0]);
            pile_cards.push(Vec::new());
            pile_types.push(Vec::new());
            monster_counts.push(0);
            monster_ids_out.push(Vec::new());
            monster_positions.push(Vec::new());
            monster_scalar_out.push(Vec::new());
            monster_intents.push(Vec::new());
            monster_power_ids.push(Vec::new());
            monster_power_amts.push(Vec::new());
            monster_power_pos.push(Vec::new());
            player_power_ids.push(Vec::new());
            player_power_amts.push(Vec::new());
        }
    }

    // Pad variable-length fields
    let max_deck = deck_cards.iter().map(|d| d.len()).max().unwrap_or(0);
    let max_pile = pile_cards.iter().map(|p| p.len()).max().unwrap_or(0);
    let max_m = monster_ids_out.iter().map(|m| m.len()).max().unwrap_or(0);

    let deck_lengths: Vec<u32> = deck_cards.iter().map(|d| d.len() as u32).collect();
    let pile_lengths: Vec<u32> = pile_cards.iter().map(|p| p.len() as u32).collect();

    for d in &mut deck_cards { d.resize(max_deck, 0); }

    let potion_lengths: Vec<u32> = potion_out.iter().map(|v| v.len() as u32).collect();
    let max_potions = potion_out.iter().map(|v| v.len()).max().unwrap_or(0);
    for v in &mut potion_out { v.resize(max_potions, 0); }
    let relic_lengths: Vec<u32> = relic_out.iter().map(|v| v.len() as u32).collect();
    let max_relics = relic_out.iter().map(|v| v.len()).max().unwrap_or(0);
    for v in &mut relic_out { v.resize(max_relics, 0); }
    for v in &mut relic_scalar_out { v.resize(max_relics, vec![0.0, 0.0]); }
    for p in &mut pile_cards { p.resize(max_pile, 0); }
    for p in &mut pile_types { p.resize(max_pile, 0); }
    for m in &mut monster_ids_out { m.resize(max_m, 0); }
    for m in &mut monster_positions { m.resize(max_m, 0); }
    for m in &mut monster_scalar_out { m.resize(max_m, vec![0.0; 5]); }
    for m in &mut monster_intents { m.resize(max_m, 0); }

    let player_power_counts: Vec<u32> = player_power_ids.iter().map(|v| v.len() as u32).collect();
    let max_pp = player_power_ids.iter().map(|v| v.len()).max().unwrap_or(0);
    for v in &mut player_power_ids { v.resize(max_pp, 0); }
    for v in &mut player_power_amts { v.resize(max_pp, 0.0); }

    let monster_power_counts: Vec<u32> = monster_power_ids.iter().map(|v| v.len() as u32).collect();
    let max_mp = monster_power_ids.iter().map(|v| v.len()).max().unwrap_or(0);
    for v in &mut monster_power_ids { v.resize(max_mp, 0); }
    for v in &mut monster_power_amts { v.resize(max_mp, 0.0); }
    for v in &mut monster_power_pos { v.resize(max_mp, 0); }

    let action_counts: Vec<u32> = action_features.iter().map(|v| v.len() as u32).collect();
    let max_actions = action_features.iter().map(|v| v.len()).max().unwrap_or(0);
    let mut flat_action_features = Vec::with_capacity(batch * max_actions * 6);
    for v in &action_features {
        for i in 0..max_actions {
            flat_action_features.extend_from_slice(&v.get(i).copied().unwrap_or([0; 6]));
        }
    }

    Ok(TokenData {
        player_scalars,
        in_combat,
        combat_scalars,
        potion_indices: potion_out,
        potion_lengths,
        relic_indices: relic_out,
        relic_scalars: relic_scalar_out,
        relic_lengths,
        deck_card_indices: deck_cards,
        deck_lengths,
        pile_card_indices: pile_cards,
        pile_type_indices: pile_types,
        pile_lengths,
        monster_counts,
        monster_id_indices: monster_ids_out,
        monster_position_indices: monster_positions,
        monster_scalars: monster_scalar_out,
        monster_intent_indices: monster_intents,
        player_power_indices: player_power_ids,
        player_power_amounts: player_power_amts,
        player_power_counts,
        monster_power_indices: monster_power_ids,
        monster_power_amounts: monster_power_amts,
        monster_power_positions: monster_power_pos,
        monster_power_counts,
        action_counts,
        action_features: flat_action_features,
    })
}

/// Sizes of the action feature vocabularies: (action kinds, label hash buckets,
/// map room kinds).
#[pyfunction]
fn action_vocab_sizes() -> (u32, u32, u32) {
    (NUM_ACTION_KINDS, NUM_LABEL_BUCKETS, 8)
}

/// Return a sorted list of all known card IDs.
#[pyfunction]
fn all_card_ids() -> Vec<String> {
    crate::card_db::all_card_ids().into_iter().map(|s| s.to_string()).collect()
}

/// Return a sorted list of all known monster IDs.
#[pyfunction]
fn all_monster_ids() -> Vec<String> {
    crate::monster_db::all_monster_ids().into_iter().map(|s| s.to_string()).collect()
}

/// Return a sorted list of all known power IDs.
#[pyfunction]
fn all_power_ids() -> Vec<String> {
    crate::power_db::all_power_ids().into_iter().map(|s| s.to_string()).collect()
}

/// Return a sorted list of all potion IDs a player can hold.
#[pyfunction]
fn all_potion_ids() -> Vec<String> {
    crate::potion_db::all_potion_ids().into_iter().map(|s| s.to_string()).collect()
}

/// Return a sorted list of all relic IDs a player can hold.
#[pyfunction]
fn all_relic_ids() -> Vec<String> {
    crate::relic_db::all_relic_ids().into_iter().map(|s| s.to_string()).collect()
}

#[pymodule]
pub fn sts_simulator(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyGameState>()?;
    m.add_class::<MctsWorker>()?;
    m.add_class::<TokenData>()?;
    m.add_class::<ActionObject>()?;
    m.add_function(wrap_pyfunction!(all_card_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_monster_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_power_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_potion_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_relic_ids, m)?)?;
    m.add_function(wrap_pyfunction!(extract_token_data, m)?)?;
    m.add_function(wrap_pyfunction!(action_vocab_sizes, m)?)?;
    m.add("BOSS_FLOORS", BOSS_FLOORS.map(u32::from).to_vec())?;
    m.add("MAX_MONSTERS", crate::MAX_ENCODED_MONSTERS)?;
    m.add("DEFAULT_PROGRESS_WEIGHT", DEFAULT_PROGRESS_WEIGHT)?;
    Ok(())
}
