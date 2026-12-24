//! The letters after the change, before anything changed: worked out some at a time on threads of their own, the ones on
//! the paper first.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;

use super::recipe::Pair;
use super::run::{self, Fault, Order};
use crate::places::PlaceCx;
use crate::places::release::work::{Desk, Running};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;

/// How many letters are worked out at once.
const AT_ONCE: usize = 48;
/// How many letters beside the ones on the paper are looked at for faults.
const LOOKED_AT: usize = 3_000;

/// What the pictures are of. Another font, change or weight asks for others.
#[derive(Clone, PartialEq)]
struct Key {
    doc: u64,
    revision: u64,
    order: Rc<Order>,
    weight: Weight,
}

/// A letter as the change leaves it.
pub struct Seen {
    pub drawn: Drawn,
    pub fault: Option<Fault>,
}

type Found = Vec<(Arc<str>, Seen)>;

/// The letters worked out so far.
#[derive(Default)]
pub struct Looks {
    key: Option<Key>,
    seen: HashMap<Arc<str>, Rc<Seen>>,
    /// The letters asked for, also those nothing came of: none is asked for twice.
    asked: HashSet<Arc<str>>,
    /// The pictures of the question before, which stand until the new ones come.
    old: HashMap<Arc<str>, Rc<Seen>>,
    job: Option<(Key, Running<Result<Found, String>>)>,
    /// How far down the list the letters beside the paper are done.
    next: usize,
    /// Why the change cannot be done.
    pub error: Option<String>,
    /// The letters with a fault, in the order of the list.
    faults: Vec<Arc<str>>,
}

impl Looks {
    /// The letter `name` after the change: the last one known.
    pub fn of(&self, name: &str) -> Option<&Rc<Seen>> {
        self.seen.get(name).or_else(|| self.old.get(name))
    }

    pub fn fault(&self, name: &str) -> Option<&Fault> {
        self.seen.get(name).and_then(|s| s.fault.as_ref())
    }

    /// The letters that need a look, as far as they are known.
    pub fn faults(&self) -> &[Arc<str>] {
        &self.faults
    }

    pub fn clear(&mut self) {
        if let Some((_, job)) = self.job.take() {
            job.desk.stop();
        }
        *self = Looks::default();
    }

    /// Asks for the letters `on` the paper and then for the rest of `all`. Call it in every pass that shows them.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>, order: &Rc<Order>, all: &[Pair], on: &[Pair]) {
        let Some(weight) = cx.view.weight().cloned() else { return };
        let key = Key { doc: cx.view.doc.id, revision: cx.view.doc.revision, order: Rc::clone(order), weight };
        if self.key.as_ref() != Some(&key) {
            let same = self.key.as_ref().is_some_and(|k| k.doc == key.doc);
            self.old = if same { std::mem::take(&mut self.seen) } else { HashMap::new() };
            self.seen.clear();
            self.asked.clear();
            self.faults.clear();
            self.next = 0;
            self.error = None;
            self.key = Some(key.clone());
        }
        if let Some((of, running)) = self.job.take() {
            if of != key {
                running.desk.stop();
            }
            match running.take() {
                Some(out) if of == key => self.receive(out, all),
                Some(_) => {}
                None => {
                    self.job = Some((of, running));
                    return;
                }
            }
        }
        if self.error.is_some() {
            return;
        }
        let mut some: Vec<Pair> = on.iter().filter(|p| !self.asked.contains(&p.to)).take(AT_ONCE).cloned().collect();
        while some.is_empty() && self.next < all.len().min(LOOKED_AT) {
            let piece = all.iter().skip(self.next).take(AT_ONCE);
            some = piece.filter(|p| !self.asked.contains(&p.to)).cloned().collect();
            self.next += AT_ONCE;
        }
        if some.is_empty() {
            self.old.clear();
            return;
        }
        let some = run::with_parts(&cx.view.doc.font, all, some);
        self.asked.extend(some.iter().map(|p| Arc::clone(&p.to)));
        let (order, weight) = ((**order).clone(), key.weight.clone());
        let job = move |session: &mut Session, desk: &Desk| look(session, desk, &order, &some, &weight);
        self.job = Running::start(cx, "change preview", job).map(|running| (key, running));
    }

    fn receive(&mut self, out: Result<Result<Found, String>, String>, all: &[Pair]) {
        match out.and_then(|found| found) {
            Ok(found) => {
                let wrong = found.iter().any(|(_, seen)| seen.fault.is_some());
                self.seen.extend(found.into_iter().map(|(name, seen)| (name, Rc::new(seen))));
                if wrong {
                    let bad = |p: &&Pair| self.seen.get(&p.to).is_some_and(|s| s.fault.is_some());
                    self.faults = all.iter().filter(bad).map(|p| Arc::clone(&p.to)).collect();
                }
            }
            Err(error) => self.error = Some(error),
        }
    }
}

/// Does the change to `pairs` in a copy of the font and draws them at `weight`.
fn look(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair], weight: &Weight) -> Result<Found, String> {
    let before = session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string())?;
    let from: Vec<&str> = pairs.iter().map(|p| &*p.from).collect();
    let mixed_before = run::mixed(session, &from);
    run::carry_out(session, desk, order, pairs)?;
    let to: Vec<&str> = pairs.iter().map(|p| &*p.to).collect();
    let mixed = run::mixed(session, &to);
    let after = session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string())?;
    // A weight between the drawings is made from them as the row of weights makes it.
    let between = match &weight.drawn {
        Some(_) => None,
        None => {
            let names: Vec<String> = to.iter().map(|n| n.to_string()).collect();
            session.location_drawings(&weight.location, &names).ok()
        }
    };
    let mut out = Found::new();
    for pair in pairs {
        let (font, master) = match (&between, &weight.drawn) {
            (Some(font), _) => (font, font.masters.first().map(|m| m.id.as_str())),
            (None, drawn) => (&after, drawn.as_deref().or(weight.nearest())),
        };
        let (Some(glyph), Some(master)) = (font.glyph(&pair.to), master) else { continue };
        let blend = mixed.iter().any(|n| **n == *pair.to) && !mixed_before.iter().any(|n| **n == *pair.from);
        let fault = if blend { Some(Fault::Blend) } else { run::fault(&before, &after, pair, &order.masters) };
        out.push((Arc::clone(&pair.to), Seen { drawn: Drawn::of(font, glyph, master), fault }));
    }
    Ok(out)
}
