//! The collisions of the whole font: every pair the font kerns, with all glyphs of the groups that a value goes to, their
//! accented forms among them. A large font has many millions, so they are measured on a copy of the font on a thread of its
//! own ([`Checked`]). It says how far it is, and it can be stopped: then what it found so far stays.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use glyphcraft_engine::Session;
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, Side as Stored, facing};

use super::gaps::{Gaps, Measured, far_from, touch};
use super::near::{Near, Rooms};
use crate::places::PlaceCx;
use crate::places::release::work::{Checked, Desk};
use crate::places::shared::doc::Doc;
use crate::places::shared::store::{Store, View};
use crate::places::shared::weights::{Beside, Weight};

/// How many letters are made and measured in one go, and as how many pairs each of them counts in the bar.
const LETTERS: usize = 400;
const LETTER: usize = 200;
/// Most pairs measured. A font that has more is not looked at whole, and the tab says so as it does after Stop.
const MOST: usize = 2_000_000_000;
/// How many times the bar moves.
const MOVES: usize = 200;

/// A weight, by its place on the axes and its drawing: a font without axes tells its weights apart by those.
pub type At = (Vec<f64>, Option<String>);

pub fn at_of(view: &View) -> At {
    view.weight().map(|weight| (weight.location.clone(), weight.drawn.clone())).unwrap_or_default()
}

/// The font as it was looked at.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    doc: u64,
    revision: u64,
    at: At,
    /// Pairs far apart were looked for.
    far: bool,
}

impl Key {
    fn of(cx: &PlaceCx<'_>, view: &View, far: bool) -> Key {
        Key { doc: cx.view.doc.id, revision: cx.view.doc.revision, at: at_of(view), far }
    }

    /// Whether `other` is about the same weight of the same font, which may have changed.
    fn beside(&self, other: &Key) -> bool {
        self.doc == other.doc && self.at == other.at
    }
}

/// What was found.
#[derive(Default)]
pub struct Looked {
    pub gaps: Gaps,
    /// Every pair was measured.
    pub whole: bool,
}

/// The collisions of the whole font at one weight, looked for again once the font changed.
#[derive(Default)]
pub struct Wide {
    looked: Checked<Key, Looked>,
    asked: Option<Key>,
    /// Somebody pressed Stop.
    enough: Arc<AtomicBool>,
    /// Pairs far apart are looked for as well. Then no pair can be passed over, which takes longer.
    far: bool,
}

impl Wide {
    /// Has the font looked at as it is now, at the weight of `view`. Call it in every pass that shows what was found, but not
    /// while a change is open. After Stop nothing is looked for again at this weight.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>, ctx: &egui::Context, view: &View) {
        let Some(weight) = view.weight().cloned() else { return };
        let now = Key::of(cx, view, self.far);
        let key = match &self.asked {
            Some(asked) if self.stopped() && asked.beside(&now) => asked.clone(),
            _ => {
                if self.stopped() {
                    self.enough = Arc::default();
                }
                now
            }
        };
        self.asked = Some(key.clone());
        let (beside, enough) = (view.doc.stands().clone(), Arc::clone(&self.enough));
        let far = key.far;
        self.looked.keep(cx, ctx, &key, "collisions of the font", move |session: &mut Session, desk: &Desk| {
            look(session, desk, &enough, &weight, &beside, far)
        });
    }

    /// Has pairs far apart looked for from now on, also after Stop.
    pub fn with_far(&mut self) {
        if !self.far {
            (self.far, self.enough, self.asked) = (true, Arc::default(), None);
        }
    }

    pub fn stop(&self) {
        self.enough.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.enough.load(Ordering::Relaxed)
    }

    /// How far it is, 0 to 1, while it looks.
    pub fn progress(&self) -> Option<f32> {
        self.looked.progress().filter(|_| !self.stopped()).map(|progress| progress.part())
    }

    /// What was found at the weight of `view`, which may be from before the last change, and whether that is all there is in
    /// the font as it is now.
    pub fn found(&self, cx: &PlaceCx<'_>, view: &View) -> Option<(&Gaps, bool)> {
        let now = Key::of(cx, view, self.far);
        let (key, looked) = self.looked.known().filter(|(key, _)| key.beside(&now))?;
        Some((&looked.gaps, looked.whole && *key == now))
    }

    pub fn failure(&self) -> Option<&str> {
        self.looked.failure()
    }
}

/// Counts what is done, and says when to end.
struct Work<'w> {
    desk: &'w Desk,
    enough: &'w AtomicBool,
    done: usize,
    all: usize,
    told: usize,
}

impl Work<'_> {
    /// Whether to go on, after `more` pairs were done.
    fn goes(&mut self, more: usize) -> bool {
        self.done = self.done.saturating_add(more);
        if self.done >= self.told {
            self.told = self.done.saturating_add(self.all / MOVES + 1);
            self.desk.begin(self.done.min(self.all), self.all);
        }
        self.done <= MOST && !self.desk.stopped() && !self.enough.load(Ordering::Relaxed)
    }
}

/// The sides of stored pairs, as the font spells them, each with the places of its glyphs in the order of the font's list.
#[derive(Default)]
struct Sides<'i> {
    at: HashMap<&'i str, usize>,
    glyphs: Vec<Vec<usize>>,
}

impl<'i> Sides<'i> {
    fn id(&mut self, stored: &'i str, glyphs: impl FnOnce() -> Vec<usize>) -> usize {
        if let Some(id) = self.at.get(stored) {
            return *id;
        }
        let id = self.glyphs.len();
        self.at.insert(stored, id);
        self.glyphs.push(glyphs());
        id
    }
}

/// The kerned pairs of one direction, by the letter read first.
struct Plan {
    direction: Direction,
    /// Letters that are kerned with the same sides, and those sides by their places in `seconds`.
    rows: Vec<(Vec<usize>, Vec<usize>)>,
    seconds: Vec<Vec<usize>>,
}

impl Plan {
    /// The pairs of every drawing: one that has a value in another drawing stands in the text at this weight too.
    fn of(view: &View, index: &KernIndex, direction: Direction) -> Plan {
        let order = &view.doc.order;
        let glyphs = |stored: &str, position: Position| -> Vec<usize> {
            let place = |name: &str| order.at.get(name).copied();
            match Stored::from_stored(stored) {
                Stored::Glyph(name) => place(name.as_str()).into_iter().collect(),
                Stored::Group(group) => index.members(facing(direction, position), &group).filter_map(place).collect(),
            }
        };
        let (mut firsts, mut seconds) = (Sides::default(), Sides::default());
        let mut links: Vec<(usize, usize)> = Vec::new();
        let mut seen = HashSet::new();
        for master in view.doc.font.masters.iter() {
            // A drawing can have the kerning of another one.
            let Some(table) = index.table(direction, &master.id).ok().filter(|table| seen.insert(table.master())) else { continue };
            for (first, second, _) in table.pairs() {
                let first = firsts.id(first, || glyphs(first, Position::First));
                links.push((first, seconds.id(second, || glyphs(second, Position::Second))));
            }
            links.sort_unstable();
            links.dedup();
        }
        let mut with: Vec<Vec<usize>> = vec![Vec::new(); firsts.glyphs.len()];
        for (first, second) in links {
            if let Some(with) = with.get_mut(first) {
                with.push(second);
            }
        }
        // A letter can stand in pairs by its own name and by its group.
        let mut sides_of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (side, letters) in firsts.glyphs.iter().enumerate() {
            for letter in letters {
                sides_of.entry(*letter).or_default().push(side);
            }
        }
        let mut alike: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
        for (letter, sides) in sides_of {
            alike.entry(sides).or_default().push(letter);
        }
        let all = |sides: Vec<usize>| -> Vec<usize> {
            let mut all: Vec<usize> = sides.iter().filter_map(|side| with.get(*side)).flatten().copied().collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let rows = alike.into_iter().map(|(sides, letters)| (letters, all(sides))).collect();
        Plan { direction, rows, seconds: seconds.glyphs }
    }

    /// How many pairs a letter with these sides has at most.
    fn wide(&self, sides: &[usize]) -> usize {
        sides.iter().filter_map(|side| self.seconds.get(*side)).map(Vec::len).fold(0, usize::saturating_add)
    }

    /// The places of the letters in these pairs.
    fn letters(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.rows.iter().flat_map(|(letters, _)| letters).chain(self.seconds.iter().flatten()).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    fn cost(&self) -> usize {
        let pairs = self.rows.iter().map(|(letters, sides)| letters.len().saturating_mul(self.wide(sides)));
        pairs.fold(self.letters().len().saturating_mul(LETTER), usize::saturating_add)
    }

    /// Measures the pairs into `gaps`. `false` when it was ended before the last one.
    fn measure(&self, session: &mut Session, view: &View, index: &KernIndex, gaps: &mut Gaps, work: &mut Work<'_>) -> bool {
        let (doc, em, to_left) = (&view.doc, view.em(), self.direction == Direction::Rtl);
        let Some(weight) = view.weight() else { return true };
        let Some(letters) = self.rooms(session, view, index, work) else { return false };
        let tables: Vec<_> = weight.blend.iter().filter_map(|(master, part)| Some((index.table(self.direction, master).ok()?, *part))).collect();
        let mut seen: Vec<usize> = vec![0; letters.len()];
        for (nth, (firsts, sides)) in self.rows.iter().enumerate() {
            // Each letter once, also one that stands in a pair of its own beside that of its group.
            let mut after = Vec::new();
            for letter in sides.iter().filter_map(|side| self.seconds.get(*side)).flatten() {
                if let Some(seen) = seen.get_mut(*letter).filter(|seen| **seen != nth + 1) {
                    *seen = nth + 1;
                    after.push(*letter);
                }
            }
            let wide = self.wide(sides);
            for first in firsts {
                let Some(Some(a)) = letters.get(*first) else { continue };
                for second in &after {
                    let Some(Some(b)) = letters.get(*second) else { continue };
                    let kern: f64 = tables.iter().map(|(table, part)| table.lookup(a.id, b.id).map_or(0.0, |got| got.value) * part).sum();
                    let ((l, left), (r, right)) = if to_left { ((*second, b), (*first, a)) } else { ((*first, a), (*second, b)) };
                    // One that can only be further apart than all that are kept is passed over, unless the far ones are wanted.
                    if gaps.apart_from.is_infinite() && left.rooms.at_least(&right.rooms, kern) > gaps.far {
                        gaps.cut = true;
                        continue;
                    }
                    // What is kept for letters read the other way applies to nothing.
                    if doc.order.reads(&left.name, &right.name).is_none_or(|reads| reads.direction != self.direction) {
                        continue;
                    }
                    let gap = left.rooms.gap(&right.rooms, kern, em);
                    gaps.add((gap.unwrap_or(f64::INFINITY), l, r, touch(doc, gap, &left.name, &right.name)));
                }
                if !work.goes(wide) {
                    return false;
                }
            }
        }
        true
    }

    /// The rooms of the letters in these pairs, by their places.
    fn rooms(&self, session: &mut Session, view: &View, index: &KernIndex, work: &mut Work<'_>) -> Option<Vec<Option<Letter>>> {
        let entries = &view.doc.order.entries;
        let mut out: Vec<Option<Letter>> = entries.iter().map(|_| None).collect();
        for batch in self.letters().chunks(LETTERS) {
            // The outlines go with the batch.
            let here = View { store: Rc::new(Store::default()), ..view.clone() };
            let names: Vec<(usize, &Arc<str>)> = batch.iter().filter_map(|at| Some((*at, &entries.get(*at)?.name))).collect();
            // Between two drawings the letters are made after they were asked for.
            for (_, name) in &names {
                here.get(name);
            }
            here.store.fulfil(session);
            for (at, name) in names {
                let (Some(slot), Some(id)) = (out.get_mut(at), index.glyph_id(name)) else { continue };
                let rooms = Rooms::of(&here.get(name), view.em(), self.direction == Direction::Rtl);
                *slot = Some(Letter { name: Arc::clone(name), id, rooms });
            }
            if !work.goes(batch.len().saturating_mul(LETTER)) {
                return None;
            }
        }
        Some(out)
    }
}

/// A measured letter, with what the kerning calls it.
struct Letter {
    name: Arc<str>,
    id: usize,
    rooms: Rooms,
}

/// Measures the kerned pairs of the font of `session` at `weight`, where its row of weights stands at `beside`.
fn look(session: &mut Session, desk: &Desk, enough: &AtomicBool, weight: &Weight, beside: &Beside, far: bool) -> Looked {
    let Some(doc) = Doc::read_at(session, None, beside) else { return Looked::default() };
    let (Some(index), Some(at)) = (doc.kerning.clone(), weight.again(&doc.weights)) else { return Looked::default() };
    let view = View { doc: Rc::clone(&doc), weight: at, store: Rc::new(Store::default()) };
    let ways: &[Direction] = if doc.order.to_left { &[Direction::Ltr, Direction::Rtl] } else { &[Direction::Ltr] };
    let plans: Vec<Plan> = ways.iter().map(|direction| Plan::of(&view, &index, *direction)).collect();
    let all = plans.iter().map(Plan::cost).fold(0, usize::saturating_add);
    let mut work = Work { desk, enough, done: 0, all, told: 0 };
    let mut found = Gaps::default();
    if far {
        found.apart_from = far_from(&Near::default(), &view);
    }
    let whole = work.goes(0) && plans.iter().all(|plan| plan.measure(session, &view, &index, &mut found, &mut work));
    found.settle();
    // The places are those of this copy's list: what leaves here has the names.
    let name = |at: usize| doc.order.entries.get(at).map(|entry| Arc::clone(&entry.name)).unwrap_or_default();
    let mut gaps = Gaps { cut: found.cut, apart_cut: found.apart_cut, ..Gaps::default() };
    let mut named = |(gap, left, right, touches): Measured| {
        let nth = gaps.lefts.len();
        gaps.lefts.push(name(left));
        gaps.rights.push(name(right));
        (gap, nth, nth, touches)
    };
    let nearest: Vec<Measured> = found.nearest.into_iter().map(&mut named).collect();
    let apart: Vec<Measured> = found.apart.into_iter().map(&mut named).collect();
    (gaps.nearest, gaps.apart) = (nearest, apart);
    Looked { gaps, whole }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::places::testing::font_of;

    /// n before the group of i, î and ï, with a pair of its own for n and ï. The î reaches far to the left.
    fn session() -> Session {
        let mut s = font_of(&[0x6E, 0x69, 0xEE, 0xEF], &[]);
        s.execute("path.addRectangle", &json!({"glyph": "uni00EE", "x": -300, "y": 100, "width": 400, "height": 100})).unwrap();
        s.execute("kerning.setLeftGroup", &json!({"glyphs": ["uni0069", "uni00EE", "uni00EF"], "group": "i"})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "uni006E", "right": "@i", "value": -10})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "uni006E", "right": "uni00EF", "value": 40})).unwrap();
        s
    }

    fn looked(enough: bool) -> Looked {
        let mut s = session();
        let doc = Doc::read(&mut s, None).unwrap();
        let weight = doc.weights[0].clone();
        look(&mut s, &Desk::alone(), &AtomicBool::new(enough), &weight, doc.stands(), false)
    }

    /// The pair of the group is measured for each of its glyphs, and one with a pair of its own once, with the value of that.
    #[test]
    fn every_glyph_a_value_goes_to_is_measured_once() {
        let looked = looked(false);
        let pairs: Vec<(String, f64)> = (0..looked.gaps.nearest.len())
            .map(|nth| {
                let (left, right) = looked.gaps.pair(nth).unwrap();
                (format!("{left} {right}"), looked.gaps.nearest[nth].0.round())
            })
            .collect();
        let of = |right: &str, gap: f64| (format!("uni006E {right}"), gap);
        assert_eq!(pairs, [of("uni00EE", -260.0), of("uni0069", 90.0), of("uni00EF", 140.0)]);
        assert!(looked.whole && looked.gaps.nearest[0].3 && !looked.gaps.nearest[1].3);
    }

    #[test]
    fn once_stopped_it_does_not_say_that_it_looked_everywhere() {
        let looked = looked(true);
        assert!(!looked.whole && looked.gaps.nearest.is_empty());
    }
}
