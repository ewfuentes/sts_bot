use std::collections::VecDeque;
use std::sync::Arc;

/// A pool of items (cards, relics, potions, etc.) that can be in one of two states:
/// - Unordered: known contents, unknown order. Cannot draw yet.
/// - Ordered: determinized with a concrete order. Can draw from front, items cycle to back.
///
/// Backed by `Arc` so cloning `GameState` during MCTS search (where pools are
/// rarely mutated) is O(1) instead of cloning ~160 Strings per node.
#[derive(Debug, Clone)]
pub enum Pool {
    /// Known contents, unknown order.
    Unordered(Arc<Vec<String>>),
    /// Determinized — concrete order. Draw from front, cycles to back.
    Ordered(Arc<VecDeque<String>>),
}

impl Pool {
    /// Create an unordered pool from a list of item IDs.
    pub fn unordered(items: Vec<String>) -> Self {
        Pool::Unordered(Arc::new(items))
    }

    /// Create an ordered pool from a list of item IDs (already in draw order).
    pub fn ordered(items: Vec<String>) -> Self {
        Pool::Ordered(Arc::new(VecDeque::from(items)))
    }

    /// Draw the next item from the pool.
    /// - Ordered: draws from front, cycles to back.
    /// - Unordered: returns "UNKNOWN" (indeterminate draw).
    /// Returns None only if the pool is empty.
    pub fn draw(&mut self) -> Option<String> {
        match self {
            Pool::Ordered(deck) => {
                if deck.is_empty() {
                    return None;
                }
                let deck = Arc::make_mut(deck);
                let item = deck.pop_front()?;
                deck.push_back(item.clone());
                Some(item)
            }
            Pool::Unordered(items) => {
                if items.is_empty() {
                    None
                } else {
                    Arc::make_mut(items).pop();
                    Some("UNKNOWN".to_string())
                }
            }
        }
    }

    /// Draw the next item without cycling it back (for draw-without-replacement decks
    /// such as monster move-order decks). Returns `None` when empty.
    pub fn draw_without_replacement(&mut self) -> Option<String> {
        match self {
            Pool::Ordered(deck) => Arc::make_mut(deck).pop_front(),
            Pool::Unordered(items) => Arc::make_mut(items).pop(),
        }
    }

    /// Remove one instance of an item from the pool (e.g., when a card is taken).
    /// Works on both Unordered and Ordered pools.
    pub fn remove(&mut self, item_id: &str) {
        match self {
            Pool::Unordered(items) => {
                if let Some(idx) = items.iter().position(|i| i == item_id) {
                    Arc::make_mut(items).remove(idx);
                }
            }
            Pool::Ordered(deck) => {
                if let Some(idx) = deck.iter().position(|i| i == item_id) {
                    Arc::make_mut(deck).remove(idx);
                }
            }
        }
    }

    /// Like `remove`, but takes the copy closest to the bottom of an ordered pool, as
    /// `CardGroup.removeCard(String)` does: the one `draw` just cycled there.
    pub fn remove_lowest(&mut self, item_id: &str) {
        match self {
            Pool::Unordered(_) => self.remove(item_id),
            Pool::Ordered(deck) => {
                if let Some(idx) = deck.iter().rposition(|i| i == item_id) {
                    Arc::make_mut(deck).remove(idx);
                }
            }
        }
    }

    /// Number of items in the pool.
    pub fn len(&self) -> usize {
        match self {
            Pool::Unordered(items) => items.len(),
            Pool::Ordered(deck) => deck.len(),
        }
    }

    /// Whether the pool is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Get the contents as a slice (for inspection/comparison).
    /// For Ordered, returns items in draw order.
    pub fn contents(&self) -> Vec<&str> {
        match self {
            Pool::Unordered(items) => items.iter().map(|s| s.as_str()).collect(),
            Pool::Ordered(deck) => deck.iter().map(|s| s.as_str()).collect(),
        }
    }

    /// Whether this pool has been determinized.
    pub fn is_ordered(&self) -> bool {
        matches!(self, Pool::Ordered(_))
    }

    /// Shuffle the pool contents into a concrete order using the provided shuffle function.
    /// Converts Unordered -> Ordered. No-op if already Ordered.
    pub fn determinize(&mut self, shuffle_fn: &mut dyn FnMut(&mut Vec<String>)) {
        match self {
            Pool::Unordered(items) => {
                let mut items = Arc::unwrap_or_clone(std::mem::replace(items, Arc::new(Vec::new())));
                shuffle_fn(&mut items);
                *self = Pool::Ordered(Arc::new(VecDeque::from(items)));
            }
            Pool::Ordered(_) => {} // already determinized
        }
    }

    /// Re-shuffle an already-ordered pool (e.g. `rewardDeck.shuffle(cardRng)` on act
    /// transition in `BGTheCity` / `BGTheBeyond`). No-op if Unordered.
    pub fn shuffle(&mut self, shuffle_fn: &mut dyn FnMut(&mut Vec<String>)) {
        if let Pool::Ordered(deck) = self {
            let mut items: Vec<String> = deck.iter().cloned().collect();
            shuffle_fn(&mut items);
            *deck = Arc::new(VecDeque::from(items));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unordered_draw_returns_unknown_and_shrinks() {
        let mut pool = Pool::unordered(vec!["a".into(), "b".into()]);
        assert_eq!(pool.draw().as_deref(), Some("UNKNOWN"));
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn empty_unordered_draw_returns_none() {
        let mut pool = Pool::unordered(vec![]);
        assert_eq!(pool.draw(), None);
    }

    #[test]
    fn ordered_draw_cycles() {
        let mut pool = Pool::ordered(vec!["a".into(), "b".into(), "c".into()]);
        assert_eq!(pool.draw().as_deref(), Some("a"));
        assert_eq!(pool.draw().as_deref(), Some("b"));
        assert_eq!(pool.draw().as_deref(), Some("c"));
        assert_eq!(pool.draw().as_deref(), Some("a")); // cycled
    }

    #[test]
    fn remove_from_unordered() {
        let mut pool = Pool::unordered(vec!["a".into(), "b".into(), "c".into()]);
        pool.remove("b");
        assert_eq!(pool.len(), 2);
        assert!(!pool.contents().contains(&"b"));
    }

    #[test]
    fn remove_from_ordered() {
        let mut pool = Pool::ordered(vec!["a".into(), "b".into(), "c".into()]);
        pool.remove("b");
        assert_eq!(pool.draw().as_deref(), Some("a"));
        assert_eq!(pool.draw().as_deref(), Some("c"));
    }

    #[test]
    fn determinize_shuffles() {
        let mut pool = Pool::unordered(vec!["a".into(), "b".into(), "c".into()]);
        // Reverse as a deterministic "shuffle"
        pool.determinize(&mut |items| items.reverse());
        assert!(pool.is_ordered());
        assert_eq!(pool.draw().as_deref(), Some("c"));
        assert_eq!(pool.draw().as_deref(), Some("b"));
        assert_eq!(pool.draw().as_deref(), Some("a"));
    }

    #[test]
    fn cow_clones_stay_independent() {
        let orig = Pool::ordered(vec!["a".into(), "b".into(), "c".into()]);
        let mut cloned = orig.clone();
        assert_eq!(cloned.draw().as_deref(), Some("a"));
        cloned.remove("b");
        assert_eq!(orig.contents(), vec!["a", "b", "c"]);
        assert_eq!(cloned.contents(), vec!["c", "a"]);

        let unord = Pool::unordered(vec!["x".into(), "y".into()]);
        let mut unord_clone = unord.clone();
        unord_clone.determinize(&mut |items| items.reverse());
        assert!(!unord.is_ordered());
        assert_eq!(unord.contents(), vec!["x", "y"]);
        assert!(unord_clone.is_ordered());
        assert_eq!(unord_clone.contents(), vec!["y", "x"]);
    }

    #[test]
    fn shuffle_reorders_ordered_and_ignores_unordered() {
        let mut ord = Pool::ordered(vec!["a".into(), "b".into(), "c".into()]);
        ord.shuffle(&mut |items| items.reverse());
        assert_eq!(ord.contents(), vec!["c", "b", "a"]);

        let mut unord = Pool::unordered(vec!["x".into(), "y".into()]);
        unord.shuffle(&mut |items| items.reverse());
        assert!(!unord.is_ordered());
        assert_eq!(unord.contents(), vec!["x", "y"]);
    }

    #[test]
    fn draw_without_replacement_empties_ordered_pool() {
        let mut pool = Pool::ordered(vec!["a".into(), "b".into(), "b".into()]);
        assert_eq!(pool.draw_without_replacement().as_deref(), Some("a"));
        assert_eq!(pool.draw_without_replacement().as_deref(), Some("b"));
        assert_eq!(pool.draw_without_replacement().as_deref(), Some("b"));
        assert_eq!(pool.draw_without_replacement(), None);
        assert!(pool.is_empty());
    }
}
