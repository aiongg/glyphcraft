//! What a person selected in a list of the font, kept by what tells the entries apart: the id of a master, the number of a
//! style or an axis ([`glyphcraft_model::ids`]), and the document they are of.
//!
//! A place in the list says another thing after Undo, once the list has another order, or in another font. So no view state keeps
//! places: it keeps a [`Picked`], and asks for the places in the font as it is each time it needs them.

/// Entries of one document. None are selected in any other one.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked<K> {
    doc: Option<u64>,
    keys: Vec<K>,
}

impl<K> Default for Picked<K> {
    fn default() -> Self {
        Picked { doc: None, keys: Vec::new() }
    }
}

impl<K: PartialEq> Picked<K> {
    /// The entries `keys` of the document `doc`.
    pub fn new(doc: u64, keys: Vec<K>) -> Picked<K> {
        Picked { doc: Some(doc), keys }
    }

    /// Those that stand at `places` in the list `all` of the document `doc`. A place the list lacks is dropped.
    pub fn at(doc: u64, all: impl Iterator<Item = K>, places: &[usize]) -> Picked<K> {
        Picked::new(doc, all.enumerate().filter(|(place, _)| places.contains(place)).map(|(_, key)| key).collect())
    }

    /// What is selected in the document `doc`, in the order it was given, also what the font lacks by now.
    pub fn keys(&self, doc: u64) -> &[K] {
        if self.doc == Some(doc) { &self.keys } else { &[] }
    }

    /// Where the selected entries stand in the list `all` of the document `doc` now. One that is gone has no place, until Undo
    /// brings it back.
    pub fn places(&self, doc: u64, all: impl Iterator<Item = K>) -> Vec<usize> {
        let keys = self.keys(doc);
        if keys.is_empty() {
            return Vec::new();
        }
        all.enumerate().filter(|(_, key)| keys.contains(key)).map(|(place, _)| place).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_goes_along_with_its_entries_and_counts_in_its_document_only() {
        let list = |keys: &'static str| keys.chars();
        let picked = Picked::at(1, list("abcd"), &[3, 1, 9]);
        let cases = [(1, "abcd", vec![1, 3]), (1, "dbca", vec![0, 1]), (1, "acd", vec![2]), (1, "ac", vec![]), (2, "abcd", vec![])];
        for (doc, now, places) in cases {
            assert_eq!(picked.places(doc, list(now)), places, "{now} in {doc}");
        }
        assert_eq!(Picked::default().places(1, list("abcd")), Vec::<usize>::new());
    }
}
