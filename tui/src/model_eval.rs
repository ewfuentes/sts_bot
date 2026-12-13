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
    /// search's leaf value (LeafEvaluator) for each, and each state's prior
    /// over its legal actions if the model has a policy head.
    leaf_value_fn: PyObject,
    /// The checkpoint's value head type: "gaussian" or "outcome".
    pub value_head: String,
    /// Whether the checkpoint has a policy head (priors for PUCT).
    pub policy_head: bool,
    /// Where the model runs ("cuda:0" or "cpu").
    pub device: String,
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
    /// PUCT over the policy head's priors, if the checkpoint has one (as in
    /// self-play, without the root noise).
    pub use_priors: bool,
    /// PUCT: an unvisited action's Q is its parent's normalized Q minus this.
    pub fpu_reduction: f64,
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

    device = torch.device('cuda' if torch.cuda.is_available() else 'cpu')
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
                fight_hp = (p * torch.arange(max_hp + 1, device=p.device)).sum().item()
            results.append((u[i], p_win[i], fight_win, fight_hp))
        return results

    def leaf_values(state_jsons):
        # The search's leaf value for each state, and with a policy head each
        # state's prior over its legal actions (available_actions() order).
        values, priors = leaf_value.evaluate([GameState.from_json(s) for s in state_jsons])
        return values.tolist(), priors

    return evaluate, leaf_values, config.value_head, config.policy_head, str(device)
";
            let locals = pyo3::types::PyDict::new(py);
            py.run(code, None, Some(&locals))
                .map_err(|e| format!("Failed to define setup function: {e}"))?;

            let setup_fn = locals
                .get_item("_setup_model")
                .map_err(|e| format!("Failed to get setup function: {e}"))?
                .ok_or("_setup_model not found")?;

            let (eval_fn, leaf_value_fn, value_head, policy_head, device): (PyObject, PyObject, String, bool, String) =
                setup_fn
                    .call1((checkpoint_path,))
                    .map_err(|e| format!("Failed to load model: {e}"))?
                    .extract()
                    .map_err(|e| format!("Unexpected setup result: {e}"))?;

            Ok(ModelEvaluator { eval_fn, leaf_value_fn, value_head, policy_head, device })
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

    /// The search's leaf value for each state, and (with a policy head) each
    /// state's prior over its legal actions, uniform on the screens where the
    /// network's JSON input doesn't restore them (see `prior_lines_up`).
    fn leaf_values(&self, states: &[sts_simulator::GameState]) -> (Vec<f64>, Option<Vec<Vec<f64>>>) {
        let inputs = network_inputs(states);
        let (values, priors): (Vec<f64>, Option<Vec<Vec<f64>>>) = Python::with_gil(|py| {
            let json_list = PyList::new(py, &inputs).unwrap();
            self.leaf_value_fn
                .call1(py, (json_list,))
                .expect("Leaf evaluation failed")
                .extract(py)
                .expect("Failed to extract leaf values")
        });
        let priors = priors.map(|priors| {
            states.iter().zip(priors)
                .map(|(state, prior)| {
                    let actions = state.available_actions();
                    if prior.len() == actions.len() && prior_lines_up(state) {
                        prior
                    } else {
                        vec![1.0 / actions.len().max(1) as f64; actions.len()]
                    }
                })
                .collect()
        });
        (values, priors)
    }

    /// Start the self-play search from `state`: root-parallel trees over
    /// determinizations; terminal leaves get the outcome utility, other leaves
    /// the network's leaf value. With `config.use_priors` and a policy head,
    /// PUCT over the network's priors (as self-play, without root noise). The
    /// search runs here in Rust on the real state, because a JSON round trip
    /// drops what the simulation needs (map encounters, RNG, reward decks,
    /// effect queue). Run it with `advance`, then read `SearchJob::stats`.
    /// Only for "outcome" checkpoints; None otherwise. With priors, the first
    /// iteration only evaluates the root, so the search runs at least 2.
    pub fn start_search(
        &self, state: &sts_simulator::GameState, config: SearchConfig, seed: u64,
    ) -> Option<SearchJob> {
        if self.value_head != "outcome" || config.iterations == 0 {
            return None;
        }
        let use_priors = config.use_priors && self.policy_head;
        let total = if use_priors { config.iterations.max(2) } else { config.iterations };
        let trees = (0..config.num_roots)
            .map(|j| {
                let mut det = StsState::new(state.clone());
                det.inner.determinize(seed.wrapping_add(j as u64));
                MctsTree::new(det)
                    .with_q_normalization(true)
                    .with_priors(use_priors, config.fpu_reduction)
            })
            .collect();
        Some(SearchJob { trees, done: 0, total, use_priors,
                         exploration_constant: config.exploration_constant })
    }

    /// Run up to `n` more iterations of `job`.
    pub fn advance(&self, job: &mut SearchJob, n: usize) {
        let terminal = TerminalValue::Outcome { progress_weight: DEFAULT_PROGRESS_WEIGHT };
        let steps = n.min(job.total - job.done);
        for _ in 0..steps {
            // One leaf per tree, valued in one batch (as select_leaves/backprop).
            let mut pending: Vec<(usize, usize)> = Vec::new();
            let mut leaves: Vec<sts_simulator::GameState> = Vec::new();
            for (t, tree) in job.trees.iter_mut().enumerate() {
                let leaf = tree.select_and_expand(job.exploration_constant);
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
                let (values, priors) = self.leaf_values(&leaves);
                let mut priors = priors.map(|p| p.into_iter());
                for ((t, leaf), value) in pending.into_iter().zip(values) {
                    // backprop, then set_priors (MctsTree::with_priors)
                    job.trees[t].backprop(leaf, value);
                    if job.use_priors {
                        let prior = priors.as_mut().and_then(|it| it.next())
                            .expect("a policy-head model returns a prior per leaf");
                        job.trees[t].set_priors(leaf, prior);
                    }
                }
            }
        }
        job.done += steps;
    }
}

/// A search in progress; see `ModelEvaluator::start_search`.
pub struct SearchJob {
    trees: Vec<MctsTree<StsState>>,
    done: usize,
    total: usize,
    use_priors: bool,
    exploration_constant: f64,
}

impl SearchJob {
    /// (iterations done, iterations in total).
    pub fn progress(&self) -> (usize, usize) {
        (self.done, self.total)
    }

    pub fn is_done(&self) -> bool {
        self.done >= self.total
    }

    /// Per root action: visits and mean backed-up value, summed over the trees.
    pub fn stats(&self) -> Vec<(sts_simulator::Action, SearchStat)> {
        let mut stats: Vec<(sts_simulator::Action, u32, f64)> = Vec::new();
        for tree in &self.trees {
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
        stats
            .into_iter()
            .map(|(action, visits, total)| {
                let value = if visits > 0 { total / visits as f64 } else { f64::NAN };
                (action, SearchStat { visits, value })
            })
            .collect()
    }
}

/// Whether the policy's prior, computed on the network's JSON input, lines up
/// with `state`'s legal actions. The round trip restores them, in order, except
/// on an X-cost select (sent without its sub-screens) or a choice select (its
/// effects aren't serialized); the test below checks that against
/// `keeps_legal_actions`, which compares them directly but re-parses the JSON.
fn prior_lines_up(state: &sts_simulator::GameState) -> bool {
    !matches!(state.current_screen(),
              sts_simulator::Screen::XCostSelect { .. } | sts_simulator::Screen::ChoiceSelect { .. })
}

/// Whether the network's JSON input for `state` restores its legal actions, in
/// order. Slow (parses the JSON); `prior_lines_up` is the check used in search.
#[cfg(test)]
fn keeps_legal_actions(state: &sts_simulator::GameState, json: &str) -> bool {
    sts_simulator::GameState::from_json(json)
        .is_ok_and(|restored| restored.available_actions() == state.available_actions())
}

/// States as the network's JSON input: the whole stack, so in-combat states
/// keep the map under the fight (the combined value builds post-combat states
/// from it) and sub-screens keep their legal actions (the policy's prior is
/// over them). A stack that doesn't serialize (XCostSelect) is sent without
/// its combat sub-screens; only the fight under them matters to the encoder.
fn network_inputs(states: &[sts_simulator::GameState]) -> Vec<String> {
    states
        .iter()
        .map(|s| {
            s.to_json_with_stack()
                .or_else(|_| s.without_combat_subscreens().to_json_with_stack())
                .unwrap()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sts_simulator::{GameState, Screen};

    fn screen_name(state: &GameState) -> String {
        format!("{:?}", state.current_screen()).split([' ', '{', '(']).next().unwrap_or("").to_string()
    }

    /// The policy's prior is computed on the network's JSON input and applied
    /// to the real state's legal actions. The round trip keeps them (in order)
    /// on combat sub-screens; it loses them only on X-cost selects and event
    /// choices, which `keeps_legal_actions` detects so those leaves get a
    /// uniform prior.
    #[test]
    fn network_inputs_keep_legal_actions_except_known_screens() {
        let (mut kept, mut sub_screens) = (0, 0);
        let mut lost = std::collections::BTreeMap::<String, u32>::new();
        for seed in 0..1000u64 {
            let mut state = GameState::new_ironclad_game(seed);
            for step in 0..400u64 {
                let actions = state.available_actions();
                if matches!(state.current_screen(), Screen::GameOver { .. }) || actions.is_empty() {
                    break;
                }
                let json = &network_inputs(std::slice::from_ref(&state))[0];
                let keeps = keeps_legal_actions(&state, json);
                assert!(keeps || !prior_lines_up(&state),
                        "prior_lines_up misses a screen that loses its actions: {}", screen_name(&state));
                if keeps {
                    kept += 1;
                    if state.active_combat().is_some() && !matches!(state.current_screen(), Screen::Combat { .. }) {
                        sub_screens += 1;
                    }
                } else {
                    *lost.entry(screen_name(&state)).or_insert(0) += 1;
                }
                let i = (seed.wrapping_mul(31).wrapping_add(step.wrapping_mul(7919)) % actions.len() as u64) as usize;
                state.apply(&actions[i]);
            }
        }
        eprintln!("kept {kept} ({sub_screens} on combat sub-screens); lost: {lost:?}");
        assert!(sub_screens > 0, "no combat sub-screens were reached");
        for screen in lost.keys() {
            assert!(matches!(screen.as_str(), "XCostSelect" | "ChoiceSelect"), "lost on {screen}");
        }
    }
}
