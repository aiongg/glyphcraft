//! The glyphs selected in the overview. All 65,000 of a large font can be, and what a window shows is copied in every frame.

use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Serialize, Serializer};

/// A set of glyph names that costs nothing to copy, and little to compare with a copy of it. Reads and changes like the set.
#[derive(Clone, Debug, Default)]
pub struct Picked {
    names: Arc<BTreeSet<String>>,
    version: u64,
}

impl Picked {
    /// A number for what is selected, for whoever keeps something worked out from it: two sets with the same number are the
    /// same. It goes up with every access that can change the set, also when nothing changes.
    pub fn version(&self) -> u64 {
        self.version
    }
}

/// The next number. 0 is that of the empty set nobody has changed.
fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

impl Deref for Picked {
    type Target = BTreeSet<String>;

    fn deref(&self) -> &BTreeSet<String> {
        &self.names
    }
}

impl DerefMut for Picked {
    fn deref_mut(&mut self) -> &mut BTreeSet<String> {
        self.version = next();
        Arc::make_mut(&mut self.names)
    }
}

impl PartialEq for Picked {
    fn eq(&self, other: &Picked) -> bool {
        self.version == other.version || Arc::ptr_eq(&self.names, &other.names) || self.names == other.names
    }
}

impl Eq for Picked {}

impl From<BTreeSet<String>> for Picked {
    fn from(names: BTreeSet<String>) -> Picked {
        Picked { names: Arc::new(names), version: next() }
    }
}

impl FromIterator<String> for Picked {
    fn from_iter<I: IntoIterator<Item = String>>(names: I) -> Picked {
        BTreeSet::from_iter(names).into()
    }
}

impl Serialize for Picked {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.names.serialize(serializer)
    }
}
