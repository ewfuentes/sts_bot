pub mod tictactoe;

use std::fmt;

use rand::prelude::*;

/// Trait for games compatible with MCTS.
///
/// The MCTS algorithm is generic over any game that implements this trait.
/// `Action` must be `Clone + PartialEq` so the tree can store and compare actions.
pub trait GameState: Clone + fmt::Debug {
    type Action: Clone + PartialEq + fmt::Debug;

    /// Return all legal actions from this state.
    fn available_actions(&self) -> Vec<Self::Action>;

    /// Apply an action, mutating the state in place.
    fn apply(&mut self, action: &Self::Action);

    /// Is the game over?
    fn is_terminal(&self) -> bool;

    /// The value of this state from player 1's perspective.
    /// Only meaningful when `is_terminal()` is true.
    /// Convention: 1.0 = player 1 wins, 0.0 = player 1 loses, 0.5 = draw.
    fn terminal_value(&self) -> f64;

    /// Does this action end a turn? Values backed up across such an action are
    /// discounted by the tree's `discount` (see `MctsTree::with_discount`).
    fn ends_turn(_action: &Self::Action) -> bool {
        false
    }
}

/// A function that estimates the value of a non-terminal state.
/// Returns a value in [0, 1] from the perspective of the player to move.
pub trait Evaluator<S: GameState> {
    fn evaluate(&self, state: &S, rng: &mut impl rand::Rng) -> f64;
}

/// A simple evaluator that performs random rollouts to estimate value.
pub struct RandomRolloutEvaluator {
    pub num_rollouts: u32,
    pub seed: u64,
}

impl<S: GameState> Evaluator<S> for RandomRolloutEvaluator {
    fn evaluate(&self, state: &S, rng: &mut impl rand::Rng) -> f64 {
        let mut state = state.clone();

        while !state.is_terminal() {
            let actions = state.available_actions();
            let action = actions.choose(rng).unwrap();
            state.apply(action);
        }
        state.terminal_value()
    }
}

/// A node in the MCTS search tree.
#[derive(Debug, Clone)]
pub struct MctsNode<S: GameState> {
    /// Game state at this node.
    pub state: S,
    /// Action that led to this node (None for root).
    pub action: Option<S::Action>,
    /// Parent node index (None for root).
    pub parent: Option<usize>,
    /// Child node indices.
    pub children: Vec<usize>,
    /// Number of times this node has been visited.
    pub visits: u32,
    /// Total accumulated value from simulations through this node, discounted
    /// per turn between this node and each leaf (see `MctsTree::with_discount`).
    pub total_value: f64,
    /// The same total without the discount: the plain value of the lines the
    /// search explored, for training targets.
    pub total_value_undiscounted: f64,
    /// Actions not yet expanded from this node.
    pub unexpanded_actions: Vec<S::Action>,
    /// All legal actions, in `available_actions()` order.
    pub actions: Vec<S::Action>,
    /// Child index of each of `actions`, once expanded.
    pub action_children: Vec<Option<usize>>,
    /// Prior over `actions` (see `MctsTree::set_priors`). None until the node is
    /// evaluated, or always when the tree doesn't use priors.
    pub priors: Option<Vec<f64>>,
}

impl<S: GameState> MctsNode<S> {
    fn new(state: S, action: Option<S::Action>, parent: Option<usize>) -> Self {
        let actions = state.available_actions();
        MctsNode {
            state,
            action,
            parent,
            children: Vec::new(),
            visits: 0,
            total_value: 0.0,
            total_value_undiscounted: 0.0,
            unexpanded_actions: actions.clone(),
            action_children: vec![None; actions.len()],
            actions,
            priors: None,
        }
    }

    /// Mean backed-up value. Only meaningful when visits > 0.
    pub fn q(&self) -> f64 {
        self.total_value / (self.visits as f64)
    }
}

/// Running min/max of node Q values seen in a tree, used to rescale Q to
/// [0, 1] during selection (as in MuZero). This makes the exploration constant
/// independent of the value scale: a 0.007 gap between the best and worst
/// lines found in a fight is weighed the same as a 0.5 gap elsewhere.
#[derive(Debug, Clone, Copy)]
pub struct QBounds {
    pub min: f64,
    pub max: f64,
}

impl Default for QBounds {
    fn default() -> Self {
        QBounds { min: f64::INFINITY, max: f64::NEG_INFINITY }
    }
}

impl QBounds {
    pub fn update(&mut self, q: f64) {
        self.min = self.min.min(q);
        self.max = self.max.max(q);
    }

    /// Q rescaled to [0, 1]; unchanged until two distinct values have been seen.
    pub fn normalize(&self, q: f64) -> f64 {
        if self.max > self.min {
            (q - self.min) / (self.max - self.min)
        } else {
            q
        }
    }
}

/// The MCTS search tree. All nodes are stored in an arena (Vec).
#[derive(Debug)]
pub struct MctsTree<S: GameState> {
    pub nodes: Vec<MctsNode<S>>,
    /// Min/max node Q seen during backprop.
    pub q_bounds: QBounds,
    /// Rescale Q with `q_bounds` during selection. On by default.
    pub normalize_q: bool,
    /// Select with PUCT over each node's priors instead of UCB (see `with_priors`).
    pub use_priors: bool,
    /// PUCT: an unvisited action's Q is its parent's Q minus this (in normalized units).
    pub fpu_reduction: f64,
    /// Per-turn discount on backed-up values (1.0 = none); see `with_discount`.
    pub discount: f64,
}

impl<S: GameState> MctsTree<S> {
    /// Create a new tree with a root node for the given state.
    pub fn new(state: S) -> Self {
        let root = MctsNode::new(state, None, None);
        MctsTree {
            nodes: vec![root],
            q_bounds: QBounds::default(),
            normalize_q: true,
            use_priors: false,
            fpu_reduction: 0.0,
            discount: 1.0,
        }
    }

    /// Discount values by `discount` for each turn-ending action (`GameState::ends_turn`)
    /// on the path from a node's parent to the leaf, the node's own action included
    /// (builder style). Of two lines reaching equal values, the one with fewer turns
    /// then scores higher, so the search doesn't put off a free win. Each node also
    /// keeps the undiscounted total.
    ///
    /// Limits: the penalty per turn is proportional to the value, so it is only
    /// comparable across states for values on a fixed scale (the [0, 1] outcome
    /// utility, not floor-based progress). Turns after a network-evaluated leaf
    /// aren't discounted, so lines expanded through more End Turns are charged more
    /// than equal lines evaluated earlier.
    pub fn with_discount(mut self, discount: f64) -> Self {
        assert!(discount > 0.0 && discount <= 1.0, "discount must be in (0, 1], got {discount}");
        self.discount = discount;
        self
    }

    /// Select with PUCT over priors (builder style). A node is a leaf until its
    /// priors are set: the caller evaluates it, backprops the value, and calls
    /// `set_priors`. Selection then scores every legal action, expanded or not,
    ///
    /// ```text
    /// Q(a) + c · P(a) · √N / (1 + n(a))
    /// ```
    ///
    /// with Q normalized as in UCB mode and an unvisited action's Q taken to be
    /// its parent's Q minus `fpu_reduction`; a child is created only when its
    /// action is selected.
    pub fn with_priors(mut self, use_priors: bool, fpu_reduction: f64) -> Self {
        self.use_priors = use_priors;
        self.fpu_reduction = fpu_reduction;
        self
    }

    /// Set a node's prior over its `actions` (same order and length).
    pub fn set_priors(&mut self, node: usize, priors: Vec<f64>) {
        assert_eq!(priors.len(), self.nodes[node].actions.len(),
                   "priors must match the node's legal actions");
        self.nodes[node].priors = Some(priors);
    }

    /// Turn Q normalization on or off (builder style).
    pub fn with_q_normalization(mut self, normalize_q: bool) -> Self {
        self.normalize_q = normalize_q;
        self
    }

    /// Polynomial UCB score of `child` (Shah et al. 2022): Q + c · N^(1/4) / n^(1/2),
    /// with Q rescaled to [0, 1] by the tree's Q bounds when `normalize_q` is set.
    fn ucb_value(&self, child: usize, parent_visits: u32, exploration_constant: f64) -> f64 {
        let node = &self.nodes[child];
        if node.visits == 0 {
            return f64::INFINITY;
        }
        let q = if self.normalize_q { self.q_bounds.normalize(node.q()) } else { node.q() };
        q + exploration_constant * ((parent_visits as f64).sqrt() / (node.visits as f64)).sqrt()
    }

    /// Get the root node index (always 0).
    pub fn root(&self) -> usize {
        0
    }

    /// Add a child node by applying an action to the parent's state.
    /// Removes the action from the parent's unexpanded list.
    /// Returns the new child's index.
    pub fn add_child(&mut self, parent: usize, action: S::Action) -> usize {
        let mut child_state = self.nodes[parent].state.clone();
        child_state.apply(&action);
        // Remove from parent's unexpanded actions
        if let Some(pos) = self.nodes[parent].unexpanded_actions.iter().position(|a| a == &action) {
            self.nodes[parent].unexpanded_actions.remove(pos);
        }
        let child_idx = self.nodes.len();
        if let Some(pos) = self.nodes[parent].actions.iter().position(|a| a == &action) {
            self.nodes[parent].action_children[pos] = Some(child_idx);
        }
        self.nodes.push(MctsNode::new(child_state, Some(action), Some(parent)));
        self.nodes[parent].children.push(child_idx);
        child_idx
    }

    pub fn backprop(&mut self, leaf_idx: usize, leaf_value:f64) {
        let mut maybe_curr_idx = Some(leaf_idx);
        // The leaf value as seen from the current node's parent: discounted once per
        // turn-ending action from there to the leaf, this node's own action included,
        // so choosing End Turn is charged where it competes with its siblings.
        let mut value = leaf_value;

        while let Some(curr_idx) = maybe_curr_idx {
            let discount = self.discount;
            let curr_node = &mut self.nodes[curr_idx];

            if curr_node.action.as_ref().is_some_and(S::ends_turn) {
                value *= discount;
            }
            curr_node.total_value += value;
            curr_node.total_value_undiscounted += leaf_value;
            curr_node.visits += 1;
            let q = curr_node.q();
            maybe_curr_idx = curr_node.parent;
            self.q_bounds.update(q);
        }
    }

    /// Get the best action from the root based on visit count.
    pub fn best_action(&self) -> Option<S::Action> {
        let root = &self.nodes[self.root()];
        root.children
            .iter()
            .max_by_key(|&&idx| self.nodes[idx].visits)
            .and_then(|&idx| self.nodes[idx].action.clone())
    }

    /// Get action visit counts from the root (for policy targets).
    pub fn root_action_visits(&self) -> Vec<(S::Action, u32)> {
        let root = &self.nodes[self.root()];
        root.children
            .iter()
            .filter_map(|&idx| {
                let node = &self.nodes[idx];
                node.action.clone().map(|a| (a, node.visits))
            })
            .collect()
    }

    /// Select a leaf via UCB, expand one child if possible.
    /// Returns the leaf node index. Does NOT evaluate or backprop.
    /// If the selected node is terminal, returns it as-is (caller should
    /// check `is_terminal()` and backprop `terminal_value()` directly).
    pub fn select_and_expand(&mut self, exploration_constant: f64) -> usize {
        let (node_idx, maybe_action) = self.select_leaf(exploration_constant);
        if let Some(action) = maybe_action {
            self.add_child(node_idx, action)
        } else {
            node_idx
        }
    }

    /// Tree descent. Returns (node_index, action_to_expand_or_None).
    fn select_leaf(&self, exploration_constant: f64) -> (usize, Option<S::Action>) {
        if self.use_priors {
            return self.select_leaf_puct(exploration_constant);
        }
        let mut curr_idx = self.root();
        let mut curr_node = &self.nodes[curr_idx];
        while curr_node.unexpanded_actions.is_empty() && !curr_node.state.is_terminal() {
            if curr_node.children.is_empty() {
                panic!(
                    "select_leaf: non-terminal node has no children and no unexpanded actions.\n\
                     node_idx={}, visits={}, state={:?}",
                    curr_idx, curr_node.visits, curr_node.state,
                );
            }
            let best_child_idx = curr_node.children.iter().max_by(|&&idx_1, &&idx_2| {
                let child_1_value = &self.ucb_value(idx_1, curr_node.visits, exploration_constant);
                let child_2_value = &self.ucb_value(idx_2, curr_node.visits, exploration_constant);
                child_1_value.partial_cmp(&child_2_value).unwrap()
            }).unwrap();

            curr_idx = *best_child_idx;
            curr_node = &self.nodes[curr_idx];
        }

        (curr_idx,
            if curr_node.state.is_terminal() { None } else { curr_node.unexpanded_actions.first().cloned() })
    }

    /// PUCT descent (see `with_priors`): stops at a terminal node, a node not yet
    /// evaluated (no priors), or an unexpanded action.
    fn select_leaf_puct(&self, exploration_constant: f64) -> (usize, Option<S::Action>) {
        let mut curr_idx = self.root();
        loop {
            let node = &self.nodes[curr_idx];
            let Some(priors) = &node.priors else { return (curr_idx, None) };
            if node.state.is_terminal() {
                return (curr_idx, None);
            }
            assert!(!node.actions.is_empty(),
                    "select_leaf: non-terminal node has no actions. node_idx={curr_idx}, state={:?}", node.state);
            // set_priors comes after the node's own backprop, so it has a value.
            debug_assert!(node.visits > 0, "node {curr_idx} has priors but no visits");
            let normalize = |q: f64| if self.normalize_q { self.q_bounds.normalize(q) } else { q };
            let fpu = normalize(node.q()) - self.fpu_reduction;
            let sqrt_n = (node.visits as f64).sqrt();
            let mut best = 0;
            let mut best_score = f64::NEG_INFINITY;
            for (i, prior) in priors.iter().enumerate() {
                let (q, n) = match node.action_children[i] {
                    Some(c) if self.nodes[c].visits > 0 => (normalize(self.nodes[c].q()), self.nodes[c].visits),
                    _ => (fpu, 0),
                };
                let score = q + exploration_constant * prior * sqrt_n / (1.0 + n as f64);
                if score > best_score {
                    best = i;
                    best_score = score;
                }
            }
            match node.action_children[best] {
                Some(c) => curr_idx = c,
                None => return (curr_idx, Some(node.actions[best].clone())),
            }
        }
    }

    /// Advance the tree to the child matching the given action.
    /// Returns a new tree rooted at that child, preserving the subtree below it.
    /// Returns None if no child matches the action.
    pub fn advance(&self, action: &S::Action) -> Option<MctsTree<S>> {
        let root = &self.nodes[self.root()];
        let child_idx = root.children.iter()
            .find(|&&idx| self.nodes[idx].action.as_ref() == Some(action))?;

        // BFS copy of the subtree, remapping indices
        let mut new_nodes = Vec::new();
        // Queue of (old_index, new_parent_index)
        let mut queue = std::collections::VecDeque::new();

        // Copy the new root (no parent)
        let old_root = &self.nodes[*child_idx];
        new_nodes.push(MctsNode {
            action: None, // root has no action
            parent: None,
            children: Vec::new(),
            action_children: vec![None; old_root.actions.len()],
            ..old_root.clone()
        });

        // Queue old children with new parent = 0
        for &old_child in &old_root.children {
            queue.push_back((old_child, 0usize));
        }

        while let Some((old_idx, new_parent)) = queue.pop_front() {
            let old_node = &self.nodes[old_idx];
            let new_idx = new_nodes.len();
            new_nodes.push(MctsNode {
                parent: Some(new_parent),
                children: Vec::new(),
                action_children: vec![None; old_node.actions.len()],
                ..old_node.clone()
            });
            new_nodes[new_parent].children.push(new_idx);
            let parent_node = &mut new_nodes[new_parent];
            if let Some(pos) = parent_node.actions.iter().position(|a| Some(a) == old_node.action.as_ref()) {
                parent_node.action_children[pos] = Some(new_idx);
            }

            for &old_child in &old_node.children {
                queue.push_back((old_child, new_idx));
            }
        }

        // Recompute bounds from the kept subtree.
        let mut q_bounds = QBounds::default();
        for node in new_nodes.iter().filter(|n| n.visits > 0) {
            q_bounds.update(node.q());
        }
        Some(MctsTree {
            nodes: new_nodes,
            q_bounds,
            normalize_q: self.normalize_q,
            use_priors: self.use_priors,
            fpu_reduction: self.fpu_reduction,
            discount: self.discount,
        })
    }
}

/// MCTS search configuration.
pub struct MctsConfig {
    /// Number of iterations (select → expand → evaluate → backpropagate).
    pub num_iterations: u32,
    /// UCB1 exploration constant. Higher = more exploration.
    pub exploration_constant: f64,
}

impl Default for MctsConfig {
    fn default() -> Self {
        MctsConfig {
            num_iterations: 1000,
            exploration_constant: 1.41,
        }
    }
}

pub fn search<S: GameState>(
    config: &MctsConfig,
    state: &S,
    evaluator: &impl Evaluator<S>,
    rng: &mut impl rand::Rng,
) -> MctsTree<S> {
    let mut tree = MctsTree::<S>::new(state.clone());
    for _iter in 0..config.num_iterations {
        let leaf_idx = tree.select_and_expand(config.exploration_constant);
        let leaf_value = evaluator.evaluate(&tree.nodes[leaf_idx].state, rng);
        tree.backprop(leaf_idx, leaf_value);
    }
    tree
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One-move bandit: each action ends the game with a fixed value.
    #[derive(Clone, Debug)]
    struct Bandit {
        values: Vec<f64>,
        chosen: Option<usize>,
    }

    impl GameState for Bandit {
        type Action = usize;
        fn available_actions(&self) -> Vec<usize> {
            if self.chosen.is_some() { vec![] } else { (0..self.values.len()).collect() }
        }
        fn apply(&mut self, action: &usize) {
            self.chosen = Some(*action);
        }
        fn is_terminal(&self) -> bool {
            self.chosen.is_some()
        }
        fn terminal_value(&self) -> f64 {
            self.values[self.chosen.unwrap()]
        }
    }

    fn visits(values: &[f64], normalize_q: bool, iterations: u32) -> Vec<u32> {
        let mut tree = MctsTree::new(Bandit { values: values.to_vec(), chosen: None })
            .with_q_normalization(normalize_q);
        for _ in 0..iterations {
            let leaf = tree.select_and_expand(1.41);
            let value = tree.nodes[leaf].state.terminal_value();
            tree.backprop(leaf, value);
        }
        let mut v: Vec<(usize, u32)> = tree.root_action_visits();
        v.sort();
        v.into_iter().map(|(_, n)| n).collect()
    }

    #[test]
    fn normalization_resolves_small_value_gaps() {
        // Utility gaps the size of the d term in a lost boss fight.
        let values = [0.460, 0.463, 0.467];
        let raw = visits(&values, false, 100);
        let normalized = visits(&values, true, 100);
        // Raw Q: the 0.007 spread is swamped by the exploration bonus.
        assert!(raw.iter().max().unwrap() - raw.iter().min().unwrap() <= 2, "raw: {raw:?}");
        // Normalized Q: the best action dominates.
        assert!(normalized[2] > normalized[0] + normalized[1], "normalized: {normalized:?}");
    }

    #[test]
    fn normalization_is_scale_invariant() {
        // The same ordering at two very different scales gives the same visits.
        let small = visits(&[0.460, 0.463, 0.467], true, 100);
        let large = visits(&[0.0, 3.0 / 7.0, 1.0], true, 100);
        assert_eq!(small, large);
    }

    /// Runs PUCT search: non-terminal leaves get value `leaf_value` and priors
    /// from `prior_of(number of actions)`.
    fn puct_search<S: GameState>(
        state: S, iterations: u32, leaf_value: f64, prior_of: impl Fn(usize) -> Vec<f64>,
    ) -> MctsTree<S> {
        let mut tree = MctsTree::new(state).with_priors(true, 0.0);
        for _ in 0..iterations {
            let leaf = tree.select_and_expand(1.41);
            if tree.nodes[leaf].state.is_terminal() {
                let value = tree.nodes[leaf].state.terminal_value();
                tree.backprop(leaf, value);
            } else {
                tree.backprop(leaf, leaf_value);
                let priors = prior_of(tree.nodes[leaf].actions.len());
                tree.set_priors(leaf, priors);
            }
        }
        tree
    }

    fn sorted_visits(tree: &MctsTree<Bandit>) -> Vec<u32> {
        let mut v = tree.root_action_visits();
        v.sort();
        let mut out = vec![0; tree.nodes[0].actions.len()];
        for (a, n) in v {
            out[a] = n;
        }
        out
    }

    #[test]
    fn puct_follows_the_prior_when_values_tie() {
        let bandit = Bandit { values: vec![0.5; 4], chosen: None };
        let tree = puct_search(bandit, 50, 0.5, |n| {
            let mut p = vec![0.1 / (n - 1) as f64; n];
            p[2] = 0.9;
            p
        });
        let v = sorted_visits(&tree);
        assert!(v[2] > 40, "{v:?}");
        // The root is evaluated by the first iteration; the rest go to children.
        assert_eq!(v.iter().sum::<u32>(), 49);
    }

    #[test]
    fn puct_values_overrule_a_wrong_prior() {
        let bandit = Bandit { values: vec![0.0, 0.0, 1.0], chosen: None };
        let tree = puct_search(bandit, 200, 0.5, |_| vec![0.8, 0.1, 0.1]);
        let v = sorted_visits(&tree);
        assert!(v[2] > v[0] + v[1], "{v:?}");
    }

    /// A game of `depth` moves with `branching` choices each, ending at 0.5.
    #[derive(Clone, Debug)]
    struct Path {
        moves: Vec<usize>,
        branching: usize,
        depth: usize,
    }

    impl GameState for Path {
        type Action = usize;
        fn available_actions(&self) -> Vec<usize> {
            if self.moves.len() < self.depth { (0..self.branching).collect() } else { vec![] }
        }
        fn apply(&mut self, action: &usize) {
            self.moves.push(*action);
        }
        fn is_terminal(&self) -> bool {
            self.moves.len() == self.depth
        }
        fn terminal_value(&self) -> f64 {
            0.5
        }
    }

    #[test]
    fn puct_expands_lazily_so_a_confident_prior_searches_deep() {
        let path = Path { moves: vec![], branching: 8, depth: 6 };
        let max_depth = |tree: &MctsTree<Path>| tree.nodes.iter().map(|n| n.state.moves.len()).max().unwrap();

        // UCB expands all 8 moves of a node before going below it.
        let mut ucb = MctsTree::new(path.clone());
        for _ in 0..60 {
            let leaf = ucb.select_and_expand(1.41);
            ucb.backprop(leaf, 0.5);
        }
        assert!(max_depth(&ucb) <= 2, "UCB depth {}", max_depth(&ucb));

        // A prior that strongly prefers move 0 follows it to the end.
        let puct = puct_search(path, 60, 0.5, |n| {
            let mut p = vec![0.02 / (n - 1) as f64; n];
            p[0] = 0.98;
            p
        });
        assert_eq!(max_depth(&puct), 6);
        assert!(puct.nodes.len() < 60);
    }

    #[test]
    fn q_bounds_leave_q_unchanged_until_a_range_exists() {
        let mut b = QBounds::default();
        assert_eq!(b.normalize(0.3), 0.3);
        b.update(0.3);
        assert_eq!(b.normalize(0.3), 0.3);
        b.update(0.5);
        assert!((b.normalize(0.4) - 0.5).abs() < 1e-12);
    }

    /// A game where action 0 finishes now and action 1 waits a turn first; both
    /// reach the same value. Actions are (ends_turn, finish).
    #[derive(Clone, Debug)]
    struct Stall {
        done: bool,
    }

    impl GameState for Stall {
        type Action = (bool, bool);
        fn available_actions(&self) -> Vec<(bool, bool)> {
            if self.done { vec![] } else { vec![(false, true), (true, false)] }
        }
        fn apply(&mut self, action: &(bool, bool)) {
            self.done = action.1;
        }
        fn is_terminal(&self) -> bool {
            self.done
        }
        fn terminal_value(&self) -> f64 {
            0.5
        }
        fn ends_turn(action: &(bool, bool)) -> bool {
            action.0
        }
    }

    #[test]
    fn discount_applies_per_turn_and_keeps_the_undiscounted_total() {
        let mut tree = MctsTree::new(Stall { done: false }).with_discount(0.9);
        let wait = tree.add_child(0, (true, false));
        let wait_twice = tree.add_child(wait, (true, false));
        let finish = tree.add_child(wait_twice, (false, true));
        tree.backprop(finish, 0.5);
        // Each End Turn on the way to the leaf, the node's own included, discounts
        // the value once.
        assert_eq!(tree.nodes[finish].total_value, 0.5);
        assert!((tree.nodes[wait_twice].total_value - 0.45).abs() < 1e-12);
        assert!((tree.nodes[wait].total_value - 0.405).abs() < 1e-12);
        assert!((tree.nodes[0].total_value - 0.405).abs() < 1e-12);
        for node in &tree.nodes {
            assert_eq!(node.total_value_undiscounted, 0.5);
        }
    }

    #[test]
    fn ending_the_turn_is_discounted_where_it_competes_with_finishing() {
        // Finish now, or End Turn and finish next turn: the same value, one turn later.
        let mut tree = MctsTree::new(Stall { done: false }).with_discount(0.9);
        let finish_now = tree.add_child(0, (false, true));
        let wait = tree.add_child(0, (true, false));
        let finish_later = tree.add_child(wait, (false, true));
        tree.backprop(finish_now, 0.5);
        tree.backprop(finish_later, 0.5);
        assert!((tree.nodes[wait].q() - 0.45).abs() < 1e-12);
        assert!(tree.nodes[wait].q() < tree.nodes[finish_now].q());
    }

    #[test]
    fn discount_prefers_finishing_now_to_waiting_for_the_same_value() {
        let mut tree = MctsTree::new(Stall { done: false }).with_discount(0.99);
        for _ in 0..200 {
            let leaf = tree.select_and_expand(1.41);
            // Every line is worth 0.5, finished or not.
            tree.backprop(leaf, 0.5);
        }
        assert_eq!(tree.best_action(), Some((false, true)));
    }
}
