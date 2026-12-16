//! Lists the text readers keep in first-seen order, with hash indexes, so that a file of many
//! lines takes time in proportion to its length rather than to its square.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Key-value pairs in the order each key first came, as a Python dictionary keeps them: setting
/// a key again replaces its value in place.
#[derive(Clone, Debug)]
pub(crate) struct Keyed<K, V> {
    entries: Vec<(K, V)>,
    index: HashMap<K, usize>,
}

impl<K, V> Default for Keyed<K, V> {
    fn default() -> Self {
        Self { entries: Vec::new(), index: HashMap::new() }
    }
}

impl<K: Clone + Eq + Hash, V> Keyed<K, V> {
    /// The value of `key`, added at the end with `make` when the key is new.
    pub(crate) fn entry(&mut self, key: K, make: impl FnOnce() -> V) -> Option<&mut V> {
        let i = match self.index.get(&key).copied() {
            Some(i) => i,
            None => {
                let i = self.entries.len();
                self.index.insert(key.clone(), i);
                self.entries.push((key, make()));
                i
            }
        };
        self.entries.get_mut(i).map(|(_, v)| v)
    }

    /// Sets `key` to `value`; a key already there keeps its place.
    pub(crate) fn insert(&mut self, key: K, value: V) {
        match self.index.get(&key).copied() {
            Some(i) => {
                if let Some(entry) = self.entries.get_mut(i) {
                    entry.1 = value;
                }
            }
            None => {
                self.index.insert(key.clone(), self.entries.len());
                self.entries.push((key, value));
            }
        }
    }

    pub(crate) fn into_vec(self) -> Vec<(K, V)> {
        self.entries
    }
}

/// Underscores appended to a name before a number takes their place.
pub(crate) const MAX_NAME_UNDERSCORES: usize = 16;

/// Names made unique by appending underscores, as the reference converters do. Past
/// [`MAX_NAME_UNDERSCORES`] a number follows one underscore instead, and each base remembers
/// how far it got, so that many names that clean up to the same text stay short and cost one
/// lookup each.
#[derive(Clone, Debug, Default)]
pub(crate) struct UniqueNames {
    used: HashSet<String>,
    next: HashMap<String, usize>,
}

impl UniqueNames {
    /// `base`, or the first free name made from it, now taken.
    pub(crate) fn take(&mut self, base: String) -> String {
        let mut tries = self.next.get(&base).copied().unwrap_or(0);
        loop {
            let name = if tries <= MAX_NAME_UNDERSCORES { format!("{base}{}", "_".repeat(tries)) } else { format!("{base}_{tries}") };
            tries = tries.saturating_add(1);
            if self.used.insert(name.clone()) {
                self.next.insert(base, tries);
                return name;
            }
        }
    }
}
