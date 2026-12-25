//! For whom something that is kept was made.
//!
//! What was worked out for the person may hold what stands in files a confined request must not read, or tell that they are
//! there. So whatever is kept for a later look, a build, a list or a message, is kept with its [`Reader`]: a build in a
//! [`PerReader`], which gives each reader their own, and a text beside the `Reader` it was said to
//! ([`Reader::tells_here`]).

use std::sync::Arc;

use super::{AutomationRoots, Scope, current};

/// Most readers a [`PerReader`] keeps something for: the person, and the last ones confined to other folders.
const MAX_READERS: usize = 3;

/// The folders that were in force where something was made; none for the person, and for a request nothing confines. Two
/// readers are the same when they share the roots, not when their roots name the same folders: what stood in a folder can be
/// another file by then.
#[derive(Clone, Debug, Default)]
pub struct Reader(Option<Arc<AutomationRoots>>);

impl PartialEq for Reader {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Reader {}

impl Reader {
    /// The person at the computer.
    pub const PERSON: Reader = Reader(None);

    /// The one this thread works for.
    pub fn here() -> Reader {
        Reader(current())
    }

    /// The one who works in `scope`.
    pub fn of(scope: &Scope) -> Reader {
        Reader(scope.roots.clone())
    }

    /// The scope this reader works in, for work that is done for them once somebody else acts.
    pub fn scope(&self) -> Scope {
        if self.is_free() { Scope::PERSON } else { Scope::request(self.0.clone()) }
    }

    /// Whether nothing confines this reader.
    pub fn is_free(&self) -> bool {
        self.0.is_none()
    }

    /// Whether this thread may be told what this reader was: the person may hear everything, a confined request what was
    /// made for itself.
    pub fn tells_here(&self) -> bool {
        let here = Reader::here();
        here.is_free() || *self == here
    }
}

/// One value for each reader. A build made for a confined request lacks the files outside its folders, and one made for the
/// person has them, so neither stands for the other.
#[derive(Clone, Debug)]
pub struct PerReader<T>(Vec<(Reader, T)>);

impl<T> Default for PerReader<T> {
    fn default() -> Self {
        PerReader(Vec::new())
    }
}

impl<T> PerReader<T> {
    /// What is kept for the reader this thread works for.
    pub fn get(&self) -> Option<&T> {
        let here = Reader::here();
        self.0.iter().find(|(reader, _)| *reader == here).map(|(_, value)| value)
    }

    /// Keeps `value` for the reader this thread works for.
    pub fn put(&mut self, value: T) {
        self.put_for(Reader::here(), value);
    }

    /// Keeps `value`, which was made for `reader`: on another thread, or before somebody else acted.
    pub fn put_for(&mut self, reader: Reader, value: T) {
        self.0.retain(|(of, _)| *of != reader);
        while self.0.len() >= MAX_READERS {
            // The person's stays, whoever came and went.
            let oldest = self.0.iter().position(|(of, _)| !of.is_free()).unwrap_or(0);
            self.0.remove(oldest);
        }
        self.0.push((reader, value));
    }

    /// Drops what is kept for the reader this thread works for.
    pub fn forget(&mut self) {
        let here = Reader::here();
        self.0.retain(|(reader, _)| *reader != here);
    }

    /// Drops what is kept for everybody.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// What is kept for every reader, for upkeep that is the same for all, such as dropping what belongs to a closed
    /// document.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().map(|(_, value)| value)
    }
}

impl<T: Default> PerReader<T> {
    /// What is kept for the reader this thread works for, made with its default value when there is nothing yet.
    pub fn get_mut(&mut self) -> &mut T {
        let here = Reader::here();
        let at = match self.0.iter().position(|(reader, _)| *reader == here) {
            Some(at) => at,
            None => {
                self.put_for(here, T::default());
                self.0.len().saturating_sub(1)
            }
        };
        // `at` is always there; the fallback only keeps this function total.
        match self.0.get_mut(at) {
            Some((_, value)) => value,
            None => Box::leak(Box::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::confine;
    use super::*;

    fn roots() -> Arc<AutomationRoots> {
        let folder = std::env::temp_dir();
        AutomationRoots::new(Some(&folder), None).unwrap().unwrap()
    }

    /// Whoever keeps something finds their own, whatever others kept before and after, and the person's is never dropped
    /// for the many that come and go.
    #[test]
    fn each_reader_finds_what_was_made_for_them() {
        let (first, second) = (roots(), roots());
        let mut kept: PerReader<&str> = PerReader::default();
        kept.put("the person's");
        assert_eq!(confine(Some(&first), || kept.get().copied()), None);
        confine(Some(&first), || kept.put("the first one's"));
        assert_eq!(confine(Some(&second), || kept.get().copied()), None, "the same folder, other roots");
        assert_eq!(confine(Some(&first), || kept.get().copied()), Some("the first one's"));
        assert_eq!(kept.get().copied(), Some("the person's"));

        for _ in 0..5 {
            confine(Some(&roots()), || kept.put("another"));
        }
        assert_eq!(kept.0.len(), MAX_READERS);
        assert_eq!(kept.get().copied(), Some("the person's"));
        assert_eq!(confine(Some(&first), || kept.get().copied()), None, "the oldest went");

        // Made for the person, kept while a request is answered.
        let person = Reader::here();
        confine(Some(&second), || kept.put_for(person, "the person's next"));
        assert_eq!(confine(Some(&second), || kept.get().copied()), None);
        assert_eq!(kept.get().copied(), Some("the person's next"));
    }

    #[test]
    fn a_confined_request_is_told_only_what_was_said_to_it() {
        let (first, second) = (roots(), roots());
        let person = Reader::here();
        let asked = confine(Some(&first), Reader::here);
        assert!(person.tells_here() && asked.tells_here(), "the person hears everything");
        let told = |who: &Arc<AutomationRoots>| confine(Some(who), || (person.tells_here(), asked.tells_here()));
        assert_eq!((told(&first), told(&second)), ((false, true), (false, false)));
    }
}
