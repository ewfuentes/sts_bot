use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;
use pyo3::types::PyDict;

use crate::action::Action;
use crate::mcts_adapter::{
    StsState, TerminalValue, make_combat_state, is_victory, loss_fight_progress, MAX_FLOOR,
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
    floor: u8,
    /// Fraction of enemy HP removed in the fight the game ended in (0 on a win).
    fight_progress: f64,
    timed_out: bool,
}

/// One game session: base state + N root-parallel trees + trajectory recording.
struct GameSession {
    base_state: StsState,
    roots: Vec<MctsTree<StsState>>,
    /// (state_before_action, action_taken, search_value): the search value is the
    /// chosen child's Q, pooled over roots (its total value summed over roots /
    /// its visits summed over roots), not the root's average over all children.
    /// Terminal state has action=None and search_value=None.
    trajectory: Vec<(GameState, Option<Action>, Option<f64>)>,
    seed: u64,
    turn: u64,
    /// None = in progress, Some = terminal.
    result: Option<TerminalResult>,
    /// Rescale Q to the tree's observed range during selection (see mcts::QBounds).
    normalize_q: bool,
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
        normalize_q: bool,
    ) -> Vec<MctsTree<StsState>> {
        (0..num_roots)
            .map(|j| {
                let mut det_state = base_state.clone();
                det_state.inner.determinize(seed.wrapping_add(j as u64).wrapping_add(turn * 1000));
                MctsTree::new(det_state).with_q_normalization(normalize_q)
            })
            .collect()
    }
}

/// Advance one game by a move: aggregate root visits, apply the most-visited
/// action, record it, then either finish the game or rebuild its trees.
/// Returns (action, visits, finished), or None if the game had already finished.
fn step_session(session: &mut GameSession, num_roots: usize, max_steps: u64) -> Option<(Action, u32, bool)> {
    use std::collections::HashMap;

    if session.result.is_some() {
        return None;
    }

    // Aggregate visit counts and total values across all roots
    let mut aggregated: HashMap<String, (u32, f64, Action)> = HashMap::new();
    for tree in &session.roots {
        let root = &tree.nodes[tree.root()];
        for &child in &root.children {
            let node = &tree.nodes[child];
            let Some(action) = &node.action else { continue };
            let key = format!("{:?}", action);
            let entry = aggregated.entry(key).or_insert((0, 0.0, action.clone()));
            entry.0 += node.visits;
            entry.1 += node.total_value;
        }
    }

    // Pick best action by total visits, breaking ties by mean value (with one
    // visit per action, as after `expand_roots`, this is greedy on the leaf values).
    let mean = |v: u32, total: f64| if v > 0 { total / v as f64 } else { f64::NEG_INFINITY };
    let (_, (visits, total_value, best_action)) = aggregated
        .iter()
        .max_by(|(_, (v1, t1, _)), (_, (v2, t2, _))| {
            v1.cmp(v2).then(mean(*v1, *t1).total_cmp(&mean(*v2, *t2)))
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
    let best_action = best_action.clone();
    let best_visits = *visits;
    // With no visits (no search ran) there is no value to record.
    let search_value = (best_visits > 0).then(|| total_value / best_visits as f64);

    // Record (state, action, search value) in trajectory
    if let Some(last) = session.trajectory.last_mut() {
        last.1 = Some(best_action.clone());
        last.2 = search_value;
    }

    // Apply action to base state
    session.base_state.inner.apply(&best_action);

    // Check terminal or step limit
    let finished = if session.base_state.is_terminal() {
        let victory = is_victory(&session.base_state.inner);
        session.result = Some(TerminalResult {
            victory,
            hp: session.base_state.inner.hp,
            max_hp: session.base_state.inner.max_hp,
            floor: session.base_state.inner.floor,
            fight_progress: if victory { 0.0 } else { loss_fight_progress(&session.base_state.inner) },
            timed_out: false,
        });
        session.trajectory.push((session.base_state.inner.clone(), None, None));
        true
    } else if session.turn >= max_steps {
        eprintln!(
            "TIMEOUT: seed={}, steps={}, floor={}, hp={}/{}",
            session.seed, session.turn, session.base_state.inner.floor,
            session.base_state.inner.hp, session.base_state.inner.max_hp,
        );
        session.result = Some(TerminalResult {
            victory: false,
            hp: session.base_state.inner.hp,
            max_hp: session.base_state.inner.max_hp,
            floor: session.base_state.inner.floor,
            fight_progress: loss_fight_progress(&session.base_state.inner),
            timed_out: true,
        });
        session.trajectory.push((session.base_state.inner.clone(), None, None));
        true
    } else {
        session.trajectory.push((session.base_state.inner.clone(), None, None));
        session.turn += 1;
        session.roots = GameSession::build_trees(
            &session.base_state,
            num_roots,
            session.seed,
            session.turn,
            session.normalize_q,
        );
        false
    };

    if finished {
        // A finished game is never searched again; free its trees now.
        session.roots = Vec::new();
    }

    Some((best_action, best_visits, finished))
}

#[pyclass]
struct MctsWorker {
    sessions: Vec<GameSession>,
    pending_leaves: Vec<PendingLeaf>,
    num_roots: usize,
    exploration_constant: f64,
    max_steps: u64,
    /// How terminal states are scored; matches the model's value head.
    terminal: TerminalValue,
}

impl MctsWorker {
    fn from_initial_states(
        initial_states: Vec<GameState>,
        num_roots: usize,
        exploration_constant: f64,
        seed: u64,
        max_steps: u64,
        value_head: &str,
        progress_weight: f64,
        normalize_q: bool,
    ) -> PyResult<Self> {
        let terminal = match value_head {
            "gaussian" => TerminalValue::Progress,
            "outcome" => TerminalValue::Outcome { progress_weight },
            other => {
                return Err(PyValueError::new_err(format!(
                    "Unknown value_head {other:?}; expected \"gaussian\" or \"outcome\""
                )))
            }
        };
        let sessions = initial_states
            .into_iter()
            .enumerate()
            .map(|(i, inner)| {
                let seed_i = seed.wrapping_add(i as u64);
                let base_state = StsState::new(inner.clone());
                let roots = GameSession::build_trees(&base_state, num_roots, seed_i, 0, normalize_q);
                GameSession {
                    base_state,
                    roots,
                    trajectory: vec![(inner, None, None)], // initial state, no action yet
                    seed: seed_i,
                    turn: 0,
                    result: None,
                    normalize_q,
                }
            })
            .collect();
        Ok(MctsWorker {
            sessions,
            pending_leaves: Vec::new(),
            num_roots,
            exploration_constant,
            max_steps,
            terminal,
        })
    }
}

#[pymethods]
impl MctsWorker {
    /// `value_head` selects the terminal value scale: "gaussian" (legacy floor + hp/max_hp)
    /// or "outcome" (utility in [0, 1] with the given progress_weight).
    /// `normalize_q` rescales Q to each tree's observed value range during selection.
    /// `boss_hp_scale` multiplies boss-fight monster HP (curriculum).
    #[new]
    #[pyo3(signature = (num_games, num_roots, exploration_constant, seed, combat_only=true, encounter=None, max_steps=500, value_head="gaussian", progress_weight=DEFAULT_PROGRESS_WEIGHT, normalize_q=true, boss_hp_scale=1.0))]
    fn new(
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
        boss_hp_scale: f32,
    ) -> PyResult<Self> {
        let initial_states = (0..num_games)
            .map(|i| {
                let seed_i = seed.wrapping_add(i as u64);
                let mut state = if combat_only {
                    let enc = encounter.as_deref().unwrap_or("BoardGame:Jaw Worm (Easy)");
                    make_combat_state(seed_i, enc)
                } else {
                    GameState::new_ironclad_game(seed_i)
                };
                state.boss_hp_scale = boss_hp_scale;
                state
            })
            .collect();
        Self::from_initial_states(
            initial_states, num_roots, exploration_constant, seed, max_steps, value_head,
            progress_weight, normalize_q,
        )
    }

    /// Start one game from each of the given states (e.g. positions captured from
    /// earlier self-play), instead of from fresh games. States must not be terminal.
    /// Game i uses seed `seed + i`, as in the regular constructor: pass a different base
    /// seed than the run the states came from, or the searches reuse its determinizations.
    #[staticmethod]
    #[pyo3(signature = (states, num_roots, exploration_constant, seed, max_steps=500, value_head="gaussian", progress_weight=DEFAULT_PROGRESS_WEIGHT, normalize_q=true))]
    fn from_states(
        states: Vec<PyGameState>,
        num_roots: usize,
        exploration_constant: f64,
        seed: u64,
        max_steps: u64,
        value_head: &str,
        progress_weight: f64,
        normalize_q: bool,
    ) -> PyResult<Self> {
        if let Some(i) = states.iter().position(|s| StsState::new(s.inner.clone()).is_terminal()) {
            return Err(PyValueError::new_err(format!(
                "state {i} is terminal; from_states needs games that are still in progress"
            )));
        }
        let initial_states = states.into_iter().map(|s| s.inner).collect();
        Self::from_initial_states(
            initial_states, num_roots, exploration_constant, seed, max_steps, value_head,
            progress_weight, normalize_q,
        )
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

        let mut leaf_states = Vec::new();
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
    fn run_random_rollouts(&mut self, num_iterations: usize) {
        use rayon::prelude::*;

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
    }

    /// Backprop neural network values into pending leaves.
    fn backprop(&mut self, values: Vec<f64>) -> PyResult<()> {
        if values.len() != self.pending_leaves.len() {
            return Err(PyValueError::new_err(format!(
                "Expected {} values, got {}",
                self.pending_leaves.len(),
                values.len()
            )));
        }
        for (pending, &value) in self.pending_leaves.iter().zip(values.iter()) {
            let tree = &mut self.sessions[pending.game_idx].roots[pending.root_idx];
            tree.backprop(pending.leaf_node_idx, value);
        }
        self.pending_leaves.clear();
        Ok(())
    }

    /// Aggregate visits, pick best action, apply it, rebuild trees.
    /// Returns a list of dicts with info about each stepped game.
    /// Games are stepped in parallel; the returned dicts are in game order.
    fn step_games<'py>(&mut self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        use rayon::prelude::*;

        let num_roots = self.num_roots;
        let max_steps = self.max_steps;
        let sessions = &mut self.sessions;
        let stepped: Vec<(Action, u32, bool)> = py.allow_threads(|| {
            sessions
                .par_iter_mut()
                .filter_map(|session| step_session(session, num_roots, max_steps))
                .collect()
        });

        let mut results = Vec::with_capacity(stepped.len());
        for (best_action, best_visits, finished) in stepped {
            let dict = PyDict::new(py);
            let action_json = serde_json::to_string(&best_action)
                .map_err(|e| PyValueError::new_err(format!("Serialization error: {e}")))?;
            dict.set_item("action", action_json)?;
            dict.set_item("visits", best_visits)?;
            dict.set_item("finished", finished)?;
            results.push(dict);
        }

        Ok(results)
    }

    /// Return training data from finished games.
    /// Returns (states, actions, results) where results is a list of dicts
    /// with raw terminal info (one per game, not per trajectory step).
    fn get_training_data<'py>(&mut self, py: Python<'py>) -> PyResult<(
        Vec<PyGameState>,
        Vec<Option<String>>,
        Vec<Bound<'py, PyDict>>,
    )> {
        let mut states = Vec::new();
        let mut actions = Vec::new();
        let mut results = Vec::new();

        for session in &self.sessions {
            let result = match &session.result {
                Some(r) => r,
                None => continue,
            };

            let result_dict = PyDict::new(py);
            result_dict.set_item("victory", result.victory)?;
            result_dict.set_item("hp", result.hp)?;
            result_dict.set_item("max_hp", result.max_hp)?;
            result_dict.set_item("floor", result.floor)?;
            result_dict.set_item("fight_progress", result.fight_progress)?;
            result_dict.set_item("timed_out", result.timed_out)?;
            result_dict.set_item("num_steps", session.trajectory.len())?;
            results.push(result_dict);

            for (state, action, _) in &session.trajectory {
                states.push(PyGameState { inner: state.clone() });
                actions.push(
                    action.as_ref().map(|a| serde_json::to_string(a).unwrap())
                );
            }
        }

        Ok((states, actions, results))
    }

    /// Search value of each state returned by `get_training_data` (same order):
    /// the Q of the child that was played, pooled over roots by visits, on the
    /// leaf-value scale. None for terminal states.
    fn get_search_values(&self) -> Vec<Option<f64>> {
        self.sessions
            .iter()
            .filter(|s| s.result.is_some())
            .flat_map(|s| s.trajectory.iter().map(|(_, _, v)| *v))
            .collect()
    }

    /// Count of games still in progress.
    fn active_game_count(&self) -> usize {
        self.sessions.iter().filter(|s| s.result.is_none()).count()
    }
}

// --- Batch token extraction for fast featurization ---

/// Pre-extracted token data for a batch of game states.
/// All variable-length fields are padded to the max length in the batch.
/// Padding uses 0 for indices and 0.0 for scalars.
#[pyclass]
#[derive(Clone)]
struct TokenData {
    /// Player scalars: (batch, 5) — [hp, max_hp, gold, floor, boss_hp_scale]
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
    /// Monster position indices (0-3): (batch, max_monsters). Padded with 0.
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
}

/// Monsters the network sees: living ones, plus those about to summon (Slime Boss
/// waiting to split), which are still part of the fight.
fn is_encoded_monster(m: &crate::types::Monster) -> bool {
    matches!(m.state, crate::types::MonsterState::Alive | crate::types::MonsterState::DeadPendingSummon)
}

/// Extract token data from a batch of GameStates.
/// card_ids, monster_ids, and power_ids define the index mappings (must match the embedding tables).
#[pyfunction]
fn extract_token_data(
    states: Vec<PyRef<PyGameState>>,
    card_ids: Vec<String>,
    monster_ids: Vec<String>,
    power_ids: Vec<String>,
    potion_ids: Vec<String>,
    relic_ids: Vec<String>,
) -> PyResult<TokenData> {
    use std::collections::HashMap;

    let card_id_map: HashMap<&str, u32> = card_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let potion_id_map: HashMap<&str, u32> = potion_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let relic_id_map: HashMap<&str, u32> = relic_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let num_powers = power_ids.len();
    let power_id_map: HashMap<&str, u32> = power_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();
    let intent_map: HashMap<&str, u32> = [
        ("UNKNOWN", 0), ("ATTACK", 1), ("ATTACK_BUFF", 2), ("BUFF", 3),
    ].into_iter().collect();
    let monster_id_map: HashMap<&str, u32> = monster_ids.iter().enumerate()
        .map(|(i, s)| (s.as_str(), i as u32)).collect();

    let batch = states.len();
    let max_monsters = 4usize;

    let mut player_scalars = Vec::with_capacity(batch);
    let mut in_combat = Vec::with_capacity(batch);
    let mut combat_scalars = Vec::with_capacity(batch);
    let mut deck_cards: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut potion_out: Vec<Vec<u32>> = Vec::with_capacity(batch);
    let mut relic_out: Vec<Vec<u32>> = Vec::with_capacity(batch);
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

    for state_ref in &states {
        let s = &state_ref.inner;

        // Player scalars
        player_scalars.push(vec![
            s.hp as f32, s.max_hp as f32, s.gold as f32, s.floor as f32, s.boss_hp_scale,
        ]);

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
        for relic in &s.relics {
            let idx = relic_id_map.get(relic.id.as_str()).copied()
                .ok_or_else(|| PyValueError::new_err(format!("Unknown relic ID: {}", relic.id)))?;
            r.push(idx);
        }
        relic_out.push(r);

        // Combat data, also while a sub-screen (target select, ...) is on top.
        if let Some(Screen::Combat {
            player_block, player_energy, die_roll, turn,
            hand, draw_pile, discard_pile, exhaust_pile,
            monsters, player_powers, ..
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

            // Monsters
            let mut m_ids = Vec::new();
            let mut m_pos = Vec::new();
            let mut m_scalars = Vec::new();
            let mut m_intents = Vec::new();
            for (m_idx, m) in monsters.iter().enumerate().take(max_monsters) {
                if !is_encoded_monster(m) {
                    continue;
                }
                let mid = monster_id_map.get(m.id.as_str()).copied()
                    .ok_or_else(|| PyValueError::new_err(format!("Unknown monster ID: {}", m.id)))?;
                m_ids.push(mid);
                m_pos.push(m_idx as u32);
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

            // Monster powers: sparse (id, amount, position) per power
            let mut mp_ids = Vec::new();
            let mut mp_amts = Vec::new();
            let mut mp_pos = Vec::new();
            for (m_idx, m) in monsters.iter().enumerate().take(max_monsters) {
                if !is_encoded_monster(m) {
                    continue;
                }
                for p in &m.powers {
                    if let Some(&idx) = power_id_map.get(p.id.as_str()) {
                        mp_ids.push(idx);
                        mp_amts.push(p.amount as f32);
                        mp_pos.push(m_idx as u32);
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

    Ok(TokenData {
        player_scalars,
        in_combat,
        combat_scalars,
        potion_indices: potion_out,
        potion_lengths,
        relic_indices: relic_out,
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
    })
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
    m.add_function(wrap_pyfunction!(all_card_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_monster_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_power_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_potion_ids, m)?)?;
    m.add_function(wrap_pyfunction!(all_relic_ids, m)?)?;
    m.add_function(wrap_pyfunction!(extract_token_data, m)?)?;
    m.add("MAX_FLOOR", MAX_FLOOR)?;
    m.add("DEFAULT_PROGRESS_WEIGHT", DEFAULT_PROGRESS_WEIGHT)?;
    Ok(())
}
