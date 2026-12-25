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

/// Where the entry at `at` of the list `old` stands in the list `new`, for entries that have no id. `None` when it is gone, and
/// whenever it can't be told: whoever acts on the entry next would act on another one.
///
/// - In lists that are as long and differ in one place at most, after `one_edit`, every entry is where it was, also the one with
///   another value.
/// - An entry that is in both lists as often as before is the same one, wherever it stands. Of equal ones the first stays
///   the first.
/// - One of several equal entries of which there are fewer now can't be told.
/// - An entry that is in the new list no more is another value of the same one when the lists are as long and what stands in its
///   place is new too. That is said of `one_edit` only: over several edits it can have been removed and another one added.
pub fn row_after<T: PartialEq>(old: &[T], new: &[T], at: usize, one_edit: bool) -> Option<usize> {
    let entry = old.get(at)?;
    if one_edit && old.len() == new.len() && old.iter().zip(new).filter(|(old, new)| old != new).count() <= 1 {
        return Some(at);
    }
    let places = |list: &[T]| list.iter().enumerate().filter(|(_, other)| *other == entry).map(|(place, _)| place).collect::<Vec<_>>();
    let (had, has) = (places(old), places(new));
    if has.is_empty() {
        let put_in = |there: &T| !old.contains(there);
        return (one_edit && old.len() == new.len() && new.get(at).is_some_and(put_in)).then_some(at);
    }
    if has.len() < had.len() {
        return None;
    }
    let nth = had.iter().position(|place| *place == at)?;
    // With one more that is equal, those before the change's place and after it are where they were.
    if has.len() > had.len() && new.get(at) == Some(entry) {
        return Some(at);
    }
    has.get(nth).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_without_an_id_is_followed_only_where_it_is_certain() {
        let list = |text: &'static str| text.chars().collect::<Vec<_>>();
        for (old, new, one_edit, want) in [
            ("abcd", "abcd", true, [Some(0), Some(1), Some(2), Some(3)]),
            ("abcd", "acd", true, [Some(0), None, Some(1), Some(2)]),
            ("abcd", "xabcd", true, [Some(1), Some(2), Some(3), Some(4)]),
            ("abcd", "dbca", true, [Some(3), Some(1), Some(2), Some(0)]),
            // Another value, also one that another entry has.
            ("abcd", "aacd", true, [Some(0), Some(1), Some(2), Some(3)]),
            ("aabc", "adbc", true, [Some(0), Some(1), Some(2), Some(3)]),
            ("abcd", "axcd", true, [Some(0), Some(1), Some(2), Some(3)]),
            // Over several edits perhaps another entry.
            ("abcd", "axcd", false, [Some(0), None, Some(2), Some(3)]),
            // One went and another came.
            ("abcd", "bcdx", true, [None, Some(0), Some(1), Some(2)]),
            // Which of the equal ones went can't be told.
            ("aabc", "abc", true, [None, None, Some(1), Some(2)]),
            ("aabc", "caba", true, [Some(1), Some(3), Some(2), Some(0)]),
            ("abcd", "", true, [None; 4]),
        ] {
            let (old_list, new_list) = (list(old), list(new));
            let found: Vec<_> = (0..4).map(|at| row_after(&old_list, &new_list, at, one_edit)).collect();
            assert_eq!(found, want, "{old} to {new}, one edit: {one_edit}");
        }
        assert_eq!(row_after(&list("ab"), &list("ab"), 7, true), None);
    }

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
