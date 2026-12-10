//! Embedded Python model evaluator for the TUI.
//! Loads a trained StateEncoder checkpoint and scores game states.

use mcts::{GameState as _, MctsTree};
use pyo3::prelude::*;
use pyo3::types::PyList;
use sts_simulator::mcts_adapter::{DEFAULT_PROGRESS_WEIGHT, StsState, TerminalValue};

/// One state's model outputs.
#[derive(Clone, Copy, Debug)]
pub struct Evaluation {
    /// "outcome": the search's leaf value (utility). "gaussian": the mean.
    pub value: f64,
    /// "outcome": P(win the run). "gaussian": the log variance.
    pub aux: f64,
    /// In a fight ("outcome" only): (P(win this fight), expected HP when it ends).
    pub fight: Option<(f64, f64)>,
}

/// Wraps a Python StateEncoder model for evaluating game states.
pub struct ModelEvaluator {
    /// Python function: takes a list of JSON state strings, returns a list of
    /// (value, aux, fight_win, fight_end_hp) tuples; see `Evaluation`.
    eval_fn: PyObject,
    /// Python function: takes a list of JSON state strings, returns the
    /// search's leaf value (LeafEvaluator) for each.
    leaf_value_fn: PyObject,
    /// The checkpoint's value head type: "gaussian" or "outcome".
    pub value_head: String,
}

/// The search's result for one root action.
#[derive(Clone, Copy, Debug)]
pub struct SearchStat {
    /// Visits summed over the root-parallel trees.
    pub visits: u32,
    /// Mean backed-up value (utility).
    pub value: f64,
}

/// MCTS settings for the TUI's search, as in self-play.
#[derive(Clone, Copy, Debug)]
pub struct SearchConfig {
    pub iterations: usize,
    pub num_roots: usize,
    pub exploration_constant: f64,
}

impl ModelEvaluator {
    /// Load a model from a checkpoint file.
    /// The checkpoint must contain {"config": StateEncoderConfig, "state_dict": ...}.
    pub fn load(checkpoint_path: &str) -> Result<Self, String> {
        Python::with_gil(|py| {
            // Run Python setup code that loads the model and returns an eval function
            let code = c"
def _setup_model(checkpoint_path):
    import warnings
    # PyTorch's nested-tensor notice would print over the TUI.
    warnings.filterwarnings('ignore', message='enable_nested_tensor')
    import torch
    from training.model import StateEncoder
    from training.search_value import LeafEvaluator
    from sts_simulator import GameState, DEFAULT_PROGRESS_WEIGHT

    device = torch.device('cpu')
    ckpt = torch.load(checkpoint_path, map_location=device, weights_only=False)
    config = ckpt['config']
    model = StateEncoder(config).to(device)
    model.load_state_dict(ckpt['state_dict'])
    model.eval()
    # The value the search uses (combined with the combat readout in fights).
    leaf_value = LeafEvaluator(model, DEFAULT_PROGRESS_WEIGHT)

    def evaluate(state_jsons):
        states = [GameState.from_json(s) for s in state_jsons]
        with torch.no_grad():
            out = model(states)
        if out.mean is not None:
            return [(m, v, None, None) for m, v in zip(out.mean.tolist(), out.log_var.tolist())]
        u = leaf_value(states).tolist()
        p_win = out.p_win().tolist()
        results = []
        for i, s in enumerate(states):
            fight_win = fight_hp = None
            if s.in_combat:
                fight_win = out.combat_win_logits[i].sigmoid().item()
                # Same renormalization over 0..max_hp as the search's leaf value.
                max_hp = min(s.max_hp, out.combat_hp_logits.shape[1] - 1)
                p = out.combat_hp_logits[i, :max_hp + 1].softmax(0)
                fight_hp = (p * torch.arange(max_hp + 1)).sum().item()
            results.append((u[i], p_win[i], fight_win, fight_hp))
        return results

    def leaf_values(state_jsons):
        # Only the search's leaf value, for the TUI's search loop.
        return leaf_value([GameState.from_json(s) for s in state_jsons]).tolist()

    return evaluate, leaf_values, config.value_head
";
            let locals = pyo3::types::PyDict::new(py);
            py.run(code, None, Some(&locals))
                .map_err(|e| format!("Failed to define setup function: {e}"))?;

            let setup_fn = locals
                .get_item("_setup_model")
                .map_err(|e| format!("Failed to get setup function: {e}"))?
                .ok_or("_setup_model not found")?;

            let (eval_fn, leaf_value_fn, value_head): (PyObject, PyObject, String) = setup_fn
                .call1((checkpoint_path,))
                .map_err(|e| format!("Failed to load model: {e}"))?
                .extract()
                .map_err(|e| format!("Unexpected setup result: {e}"))?;

            Ok(ModelEvaluator { eval_fn, leaf_value_fn, value_head })
        })
    }

    /// Evaluate a single game state.
    #[allow(dead_code)]
    pub fn evaluate(&self, state: &sts_simulator::GameState) -> Evaluation {
        self.evaluate_batch(std::slice::from_ref(state))[0]
    }

    /// Evaluate multiple game states.
    pub fn evaluate_batch(&self, states: &[sts_simulator::GameState]) -> Vec<Evaluation> {
        Python::with_gil(|py| {
            let json_list = PyList::new(py, network_inputs(states)).unwrap();
            let result = self
                .eval_fn
                .call1(py, (json_list,))
                .expect("Model evaluation failed");
            let tuples: Vec<(f64, f64, Option<f64>, Option<f64>)> =
                result.extract(py).expect("Failed to extract results");
            tuples
                .into_iter()
                .map(|(value, aux, win, hp)| Evaluation { value, aux, fight: win.zip(hp) })
                .collect()
        })
    }

    /// The search's leaf value for each state (no extra outputs).
    fn leaf_values(&self, states: &[sts_simulator::GameState]) -> Vec<f64> {
        Python::with_gil(|py| {
            let json_list = PyList::new(py, network_inputs(states)).unwrap();
            self.leaf_value_fn
                .call1(py, (json_list,))
                .expect("Leaf evaluation failed")
                .extract(py)
                .expect("Failed to extract leaf values")
        })
    }

    /// Run the self-play search from `state` and return each root action's
    /// stats, summed over the root-parallel trees. Mirrors MctsWorker
    /// (training's search): each root is a determinized copy of the state,
    /// terminal leaves get the outcome utility, other leaves the network's
    /// leaf value. The search runs here in Rust on the real state, because a
    /// JSON round trip drops what the simulation needs (map encounters, RNG,
    /// reward decks, effect queue). Only for "outcome" checkpoints; None
    /// otherwise.
    pub fn search(
        &self, state: &sts_simulator::GameState, config: SearchConfig, seed: u64,
    ) -> Option<Vec<(sts_simulator::Action, SearchStat)>> {
        if self.value_head != "outcome" || config.iterations == 0 {
            return None;
        }
        let terminal = TerminalValue::Outcome { progress_weight: DEFAULT_PROGRESS_WEIGHT };
        let mut trees: Vec<MctsTree<StsState>> = (0..config.num_roots)
            .map(|j| {
                let mut det = StsState::new(state.clone());
                det.inner.determinize(seed.wrapping_add(j as u64));
                MctsTree::new(det).with_q_normalization(true)
            })
            .collect();

        for _ in 0..config.iterations {
            // One leaf per tree, valued in one batch (as select_leaves/backprop).
            let mut pending: Vec<(usize, usize)> = Vec::new();
            let mut leaves: Vec<sts_simulator::GameState> = Vec::new();
            for (t, tree) in trees.iter_mut().enumerate() {
                let leaf = tree.select_and_expand(config.exploration_constant);
                let leaf_state = &tree.nodes[leaf].state;
                if leaf_state.is_terminal() {
                    let value = terminal.of(&leaf_state.inner);
                    tree.backprop(leaf, value);
                } else {
                    pending.push((t, leaf));
                    leaves.push(leaf_state.inner.clone());
                }
            }
            if !leaves.is_empty() {
                for ((t, leaf), value) in pending.into_iter().zip(self.leaf_values(&leaves)) {
                    trees[t].backprop(leaf, value);
                }
            }
        }

        let mut stats: Vec<(sts_simulator::Action, u32, f64)> = Vec::new();
        for tree in &trees {
            for &child in &tree.nodes[tree.root()].children {
                let node = &tree.nodes[child];
                let Some(action) = &node.action else { continue };
                match stats.iter_mut().find(|(a, _, _)| a == action) {
                    Some(entry) => {
                        entry.1 += node.visits;
                        entry.2 += node.total_value;
                    }
                    None => stats.push((action.clone(), node.visits, node.total_value)),
                }
            }
        }
        Some(
            stats
                .into_iter()
                .map(|(action, visits, total)| {
                    let value = if visits > 0 { total / visits as f64 } else { f64::NAN };
                    (action, SearchStat { visits, value })
                })
                .collect(),
        )
    }
}

/// States as the network's JSON input: the whole stack, so in-combat states
/// keep the map under the fight (the combined value builds post-combat states
/// from it), minus combat sub-screens (only the fight under them matters to
/// the encoder, and XCostSelect doesn't serialize).
fn network_inputs(states: &[sts_simulator::GameState]) -> Vec<String> {
    states
        .iter()
        .map(|s| s.without_combat_subscreens().to_json_with_stack().unwrap())
        .collect()
}
