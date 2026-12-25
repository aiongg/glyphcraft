//! When a kept result still stands for the files it was made from.
//!
//! A preview, a picture or a compile that is kept for a document reads more than the font: the image and SVG files the
//! font names, and the files its feature code includes. Another program can change those at any time, and the
//! document's revision says nothing of it. So everything kept has one of two numbers beside the revision, and is used
//! only while the number is the one of now:
//!
//! - [`FilesSeen::number`], from [`Session::files_seen`], for what draws from image and SVG files. The result reads them
//!   through [`FilesSeen`], which notes each file it is asked for.
//! - [`IncludesSeen::key`], from [`Session::includes_seen`], for what compiles feature code.
//!
//! # When the disk is asked
//!
//! A window asks for both numbers in every frame, so they are remembered. The disk is asked
//!
//! - after [`Session::look_again`]: when the window gets the focus, when a request of an agent or a script arrives, when
//!   `font.features.compile` runs, and for a proof or a drawn font ([`crate::preview_font::drawn_font`]). Any other host
//!   calls it when files beside its documents may have changed;
//! - for what is new: another document, another path or other folders in force, feature code or the text of an included
//!   file that changed in the document, and an image nobody asked for since the number is there.
//!
//! A look compares the state of every file asked for since the number is there. While all are as they were the number
//! stays, so a look that finds nothing new costs no work after it. One change, a file that is gone or one that is there
//! at last gives a new number.
//!
//! Included files are read whole, so only so many are followed. Beyond that the key stays over a look, and with it what is
//! kept: it is another one once the code changed, and after [`Session::look_at_all`], with which a person who asks for a
//! compile gets one of the files as they are. A proof is not kept then.
//!
//! A file's state is noted before it is read, so that a change in between is found by the next look.
//!
//! What is remembered holds for the folders that may be read on the calling thread ([`crate::file_access`]): a request
//! that is confined to a folder has numbers of its own, and a file outside is missing for it.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_color::{AssetError, AssetStore};
use glyphcraft_compile::live::Included;
use glyphcraft_fea::IncludeTexts;
use glyphcraft_model::{Features, Instance};

use crate::cmd::features_compile::included_of;
use crate::file_access::AutomationRoots;
use crate::{DocState, Session};

/// Most documents, each with the folders in force, whose files are remembered.
const MAX_LOOKS: usize = 32;

/// One counter for every session, so that no two looks share a number.
static NEXT: AtomicU64 = AtomicU64::new(1);

fn next() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What is known of a file without reading it.
#[derive(Clone, Copy, Debug)]
enum State {
    Version(u64),
    Missing,
    /// It is there, and the store cannot tell one state of it from another.
    Unknown,
}

impl State {
    fn of(store: &dyn AssetStore, path: &str) -> State {
        match store.version(path) {
            Some(version) => State::Version(version),
            None if store.exists(path) => State::Unknown,
            None => State::Missing,
        }
    }

    /// Whether the file is certainly as it was.
    fn same(self, then: State) -> bool {
        match (self, then) {
            (State::Version(a), State::Version(b)) => a == b,
            (State::Missing, State::Missing) => true,
            _ => false,
        }
    }
}

/// The image and SVG files beside the active document as the last look found them (see the module documentation). It
/// asks the state of each file once; the bytes come from the store.
pub struct FilesSeen {
    store: Arc<dyn AssetStore>,
    /// Shared by the looks that found nothing changed.
    asked: Arc<Mutex<HashMap<String, State>>>,
    number: u64,
}

impl FilesSeen {
    fn new(store: Arc<dyn AssetStore>) -> FilesSeen {
        FilesSeen { store, asked: Arc::default(), number: next() }
    }

    /// Stands for the state of all files asked for here: another number, and one of them may have changed.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The same files looked at again through `store`.
    fn again(&self, store: Arc<dyn AssetStore>) -> FilesSeen {
        let asked: Vec<(String, State)> =
            self.asked.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(path, state)| (path.clone(), *state)).collect();
        if asked.iter().all(|(path, then)| State::of(store.as_ref(), path).same(*then)) {
            FilesSeen { store, asked: Arc::clone(&self.asked), number: self.number }
        } else {
            FilesSeen::new(store)
        }
    }

    fn state(&self, path: &str) -> State {
        let asked = || self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let known = asked().get(path).copied();
        known.unwrap_or_else(|| {
            // Not under the lock: the disk may be slow, and the window waits for the same lock.
            let state = State::of(self.store.as_ref(), path);
            *asked().entry(path.to_string()).or_insert(state)
        })
    }
}

impl AssetStore for FilesSeen {
    fn read(&self, path: &str) -> Result<Arc<[u8]>, AssetError> {
        self.state(path);
        self.store.read(path)
    }

    fn exists(&self, path: &str) -> bool {
        !matches!(self.state(path), State::Missing)
    }

    fn read_head(&self, path: &str, max: usize) -> Result<Arc<[u8]>, AssetError> {
        self.state(path);
        self.store.read_head(path, max)
    }

    /// As the last look found it; a file whose state cannot be told has another version after each look.
    fn version(&self, path: &str) -> Option<u64> {
        match self.state(path) {
            State::Version(version) => Some(version),
            State::Unknown => Some(self.number),
            State::Missing => None,
        }
    }
}

/// The files a document's feature code includes, as the last look found them.
#[derive(Debug)]
pub struct IncludesSeen {
    /// Stands for what the files hold and for which of them may be read. The same for all code that includes nothing.
    pub key: u64,
    /// `None` when there are more files than are followed (see the module documentation).
    pub included: Option<Included>,
}

/// The included files, and the code that includes them.
struct Read {
    features: Arc<Features>,
    /// Whose parameters may hold feature code.
    instances: Arc<Vec<Instance>>,
    texts: IncludeTexts,
    /// [`KeptLooks::all`] when they were read.
    all: u64,
    seen: Arc<IncludesSeen>,
}

impl Read {
    /// Whether it is of the code of `doc` as it is now.
    fn is_of(&self, doc: &DocState) -> bool {
        Arc::ptr_eq(&self.features, &doc.font.features) && Arc::ptr_eq(&self.instances, &doc.font.instances) && self.texts == *doc.changed_includes()
    }
}

/// Whose files were looked at.
struct Whose {
    doc: Option<u64>,
    path: Option<PathBuf>,
    roots: Option<Arc<AutomationRoots>>,
}

impl Whose {
    fn of(doc: Option<&DocState>) -> Whose {
        Whose { doc: doc.map(|d| d.id), path: doc.and_then(|d| d.path.clone()), roots: crate::file_access::current() }
    }

    fn is(&self, doc: Option<&DocState>, roots: Option<&Arc<AutomationRoots>>) -> bool {
        let same_roots = match (&self.roots, roots) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        same_roots && self.doc == doc.map(|d| d.id) && self.path.as_deref() == doc.and_then(|d| d.path.as_deref())
    }
}

/// A look with the turn it was made in, newest last.
struct Kept<T> {
    whose: Whose,
    turn: u64,
    seen: Arc<T>,
}

struct Looks<T>(Mutex<VecDeque<Kept<T>>>);

impl<T> Default for Looks<T> {
    fn default() -> Self {
        Looks(Mutex::default())
    }
}

impl<T> Looks<T> {
    /// The look kept for `doc` and the folders in force, and its turn.
    fn get(&self, doc: Option<&DocState>) -> Option<(u64, Arc<T>)> {
        let roots = crate::file_access::current();
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter().rev().find(|k| k.whose.is(doc, roots.as_ref())).map(|k| (k.turn, Arc::clone(&k.seen)))
    }

    /// Keeps `seen` in place of the look there was.
    fn put(&self, doc: Option<&DocState>, turn: u64, seen: Arc<T>) {
        let whose = Whose::of(doc);
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|k| !k.whose.is(doc, whose.roots.as_ref()));
        while kept.len() >= MAX_LOOKS {
            kept.pop_front();
        }
        kept.push_back(Kept { whose, turn, seen });
    }
}

/// What a session remembers of the files beside its documents.
#[derive(Default)]
pub(crate) struct KeptLooks {
    /// Moves with each [`Session::look_again`].
    turn: AtomicU64,
    /// Moves with each [`Session::look_at_all`].
    all: AtomicU64,
    files: Looks<FilesSeen>,
    includes: Looks<Read>,
}

impl std::fmt::Debug for KeptLooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeptLooks(turn {})", self.turn.load(Ordering::Relaxed))
    }
}

impl Session {
    /// The files beside the documents may have changed: the next [`Session::files_seen`] and [`Session::includes_seen`]
    /// ask the disk.
    pub fn look_again(&self) {
        self.assets.looks.turn.fetch_add(1, Ordering::Relaxed);
    }

    /// [`Session::look_again`], after which included files that are too many to follow count as changed.
    pub fn look_at_all(&self) {
        self.assets.looks.all.fetch_add(1, Ordering::Relaxed);
        self.look_again();
    }

    /// The image and SVG files of the active document, for something that is kept: a store like [`Session::assets`]
    /// that asks the state of a file once until [`Session::look_again`].
    pub fn files_seen(&self) -> Arc<FilesSeen> {
        let looks = &self.assets.looks;
        let (turn, doc) = (looks.turn.load(Ordering::Relaxed), self.active());
        let seen = match looks.files.get(doc) {
            Some((then, seen)) if then == turn => return seen,
            Some((_, seen)) => seen.again(self.assets()),
            None => FilesSeen::new(self.assets()),
        };
        let seen = Arc::new(seen);
        looks.files.put(doc, turn, Arc::clone(&seen));
        seen
    }

    /// The files the feature code of `doc` includes, for something that is kept. They are read when the code changed and
    /// after [`Session::look_again`].
    pub fn includes_seen(&self, doc: &DocState) -> Arc<IncludesSeen> {
        let looks = &self.assets.looks;
        let (turn, all) = (looks.turn.load(Ordering::Relaxed), looks.all.load(Ordering::Relaxed));
        let last = looks.includes.get(Some(doc)).filter(|(_, read)| read.is_of(doc));
        if let Some((_, read)) = last.as_ref().filter(|(then, _)| *then == turn) {
            return Arc::clone(&read.seen);
        }
        let included = included_of(doc);
        let beyond = || last.filter(|(_, read)| read.seen.included.is_none() && read.all == all).map_or_else(next, |(_, read)| read.seen.key);
        let seen = Arc::new(IncludesSeen { key: included.as_ref().map_or_else(beyond, |i| i.key), included });
        let (features, instances, texts) = (Arc::clone(&doc.font.features), Arc::clone(&doc.font.instances), doc.changed_includes().clone());
        looks.includes.put(Some(doc), turn, Arc::new(Read { features, instances, texts, all, seen: Arc::clone(&seen) }));
        seen
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::atomic::AtomicUsize;

    use glyphcraft_color::MemoryAssets;

    use super::*;

    /// A store that counts how often it is asked for a file's version, and that cannot tell the versions of `unknown.png`.
    #[derive(Default)]
    struct Counting {
        files: Mutex<MemoryAssets>,
        asked: AtomicUsize,
    }

    impl Counting {
        fn write(&self, path: &str, byte: u8) {
            self.files.lock().unwrap().insert(path, vec![byte]);
        }

        /// How often it was asked since the last call.
        fn asked(&self) -> usize {
            self.asked.swap(0, Ordering::Relaxed)
        }
    }

    impl AssetStore for Counting {
        fn read(&self, path: &str) -> Result<Arc<[u8]>, AssetError> {
            self.files.lock().unwrap().read(path)
        }

        fn exists(&self, path: &str) -> bool {
            self.files.lock().unwrap().exists(path)
        }

        fn version(&self, path: &str) -> Option<u64> {
            self.asked.fetch_add(1, Ordering::Relaxed);
            self.files.lock().unwrap().version(path).filter(|_| path != "unknown.png")
        }
    }

    #[test]
    fn a_files_state_is_asked_once_for_each_look() {
        let store = Arc::new(Counting::default());
        store.write("a.png", 1);
        let first = FilesSeen::new(Arc::<Counting>::clone(&store));
        for _ in 0..3 {
            assert!(first.version("a.png").is_some() && first.exists("a.png") && first.read("a.png").is_ok());
            assert!(first.version("none.png").is_none() && !first.exists("none.png") && first.read("none.png").is_err());
        }
        assert_eq!(store.asked(), 2, "one for each file, there or not");

        let second = first.again(Arc::<Counting>::clone(&store));
        assert_eq!((second.number(), second.version("a.png")), (first.number(), first.version("a.png")));
        assert_eq!(store.asked(), 2, "the look itself");

        // The look before keeps its answer; the next one finds the change.
        store.write("a.png", 2);
        assert_eq!(second.version("a.png"), first.version("a.png"));
        let third = second.again(Arc::<Counting>::clone(&store));
        assert_ne!(third.number(), second.number());
        assert_ne!(third.version("a.png"), second.version("a.png"));
    }

    #[test]
    fn a_file_whose_versions_cannot_be_told_counts_as_changed_after_each_look() {
        let store = Arc::new(Counting::default());
        store.write("unknown.png", 1);
        let first = FilesSeen::new(Arc::<Counting>::clone(&store));
        assert!(first.exists("unknown.png"));
        assert_eq!(first.version("unknown.png"), first.version("unknown.png"));
        let second = first.again(Arc::<Counting>::clone(&store));
        assert_ne!(second.number(), first.number());
        assert_ne!(second.version("unknown.png"), first.version("unknown.png"));
    }
}
