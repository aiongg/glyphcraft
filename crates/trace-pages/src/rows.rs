//! The rows of the part Letters: the examples of each letter, best first, and which of them are taken. Rows are made beside the
//! window.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Context, Ui, ViewportId};
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::guard::catch_panic_in;
use glyphcraft_kit::engine::model::PageWork;
use glyphcraft_kit::engine::page_work::{self, Numbers};
use glyphcraft_scan::average::{self, Example, MAX_PRINTS};
use glyphcraft_scan::reading::{Cut, Letter, Place, Reading};
use glyphcraft_scan::{Kind, Picture};

use crate::letters::CUT_X;
use crate::work::{State, beside, doubtful};

/// Of handwriting, one example is taken at the start and one more for each of so many, up to a limit.
const ONE_MORE_IN: usize = 10;
const MOST_AT_START: usize = 5;
pub const THREADS: usize = 6;
/// While the part Page is shown, rows are made with fewer threads, once nothing has changed for so many seconds.
const THREADS_AHEAD: usize = 3;
const STILL: f64 = 2.0;

/// The examples a person took of one letter.
#[derive(Clone, Default, PartialEq)]
struct Pick {
    average: bool,
    /// A page and a point of its scan in the box of the example, so that it outlives repairs.
    taken: Vec<(u64, Point)>,
    /// Those that the font has glyphs of, in the order of the glyphs, each with its place among those of all pages.
    kept: Vec<(u32, u64, Point)>,
}

/// What was taken by hand, for print and for handwriting. A letter that isn't in it has what is taken at the start.
#[derive(Clone, Default)]
pub struct Picks(Arc<BTreeMap<(bool, String), Pick>>);

impl Picks {
    /// With what was chosen on a page when its letters were added the last time.
    pub fn with_page(&self, sheet: u64, size: (u32, u32), work: &PageWork) -> Picks {
        let print = page_work::kind_of(work) == Kind::Print;
        let mut all = BTreeMap::clone(&self.0);
        for one in &work.letters {
            let own = all.entry((print, one.name.clone())).or_default();
            own.average |= one.average;
            own.kept.extend(one.in_order().map(|(nth, at)| (nth, sheet, page_work::place(at, size))));
            own.kept.sort_by_key(|(nth, ..)| *nth);
            own.taken.extend(one.examples.iter().map(|at| (sheet, page_work::place(*at, size))));
        }
        Picks(Arc::new(all))
    }

    /// The numbers the font has for the examples, at the places they have now.
    pub fn numbers(&self, state: &State) -> Numbers {
        let print = state.reading.kind() == Kind::Print;
        let mut out = Numbers::default();
        for ((of_print, name), pick) in self.0.iter().filter(|(_, pick)| !pick.kept.is_empty()) {
            let places = state.examples.get(name).filter(|_| *of_print == print).map(Vec::as_slice).unwrap_or_default();
            for (nth, sheet, point) in &pick.kept {
                if let Some(place) = places.iter().find(|place| is_at(state, **place, *sheet, *point)) {
                    out.know(name, *place, *nth);
                }
            }
        }
        out
    }
}

/// Whether a point of the scan of the page `sheet` is in the box of the letter at `place`.
fn is_at(state: &State, place: Place, sheet: u64, point: Point) -> bool {
    let (Some(own), Some(page), Some(letter)) = (state.sheets.get(place.0), state.reading.page(place.0), state.letter(place)) else { return false };
    own.id == sheet && letter.bounds.contains(page.from_scan(point))
}

/// Which cells of a row are taken.
#[derive(Clone, Default)]
pub struct Taken {
    pub average: bool,
    /// By the place in the row.
    pub cells: Vec<bool>,
    /// The examples taken, as places in the list of the letter, in the order of the glyphs they become: those that the font has glyphs of
    /// as they were, then the best one first.
    pub glyphs: Vec<usize>,
}

impl Taken {
    pub fn count(&self) -> usize {
        usize::from(self.average) + self.cells.iter().filter(|taken| **taken).count()
    }
}

pub struct Row {
    key: u64,
    /// The examples from the best one on, as places in the list of the letter.
    pub order: Vec<usize>,
    /// For each of them: it is doubtful, was cut from a neighbour or is unlike the others.
    pub pale: Vec<bool>,
    /// The average with its anchor and its height of type.
    pub average: Option<(Picture, Point, f64)>,
}

impl Row {
    pub fn key(&self) -> u64 {
        self.key
    }
}

/// The sign to stop tells the run apart from an earlier one for the same row, which was stopped and has nothing.
type Ready = Arc<Mutex<Vec<(String, u64, Arc<AtomicBool>, Option<Row>)>>>;

#[derive(Default)]
pub struct Rows {
    made: HashMap<String, Arc<Row>>,
    making: HashMap<String, (u64, Arc<AtomicBool>)>,
    ready: Ready,
    keys: HashMap<String, u64>,
    version: Option<u64>,
    taken: HashMap<String, Taken>,
    /// What `taken` was worked out for.
    taken_for: Option<(u64, Picks)>,
    /// Counts how often it was worked out.
    turn: u64,
    /// The state that was there last, and since when.
    still: Option<(u64, f64)>,
}

fn unclean(letter: &Letter) -> bool {
    doubtful(letter.doubt) || letter.left_cut.is_some() || letter.right_cut.is_some()
}

fn key(state: &State, places: &[Place]) -> u64 {
    let mut hash = DefaultHasher::new();
    (state.reading.kind() == Kind::Print, places.len()).hash(&mut hash);
    for place in places {
        let (Some(sheet), Some(letter)) = (state.sheets.get(place.0), state.letter(*place)) else { continue };
        (sheet.id, sheet.drawn, unclean(letter)).hash(&mut hash);
        for number in [letter.bounds.x0, letter.bounds.y0, letter.bounds.x1, letter.bounds.y1] {
            number.to_bits().hash(&mut hash);
        }
    }
    hash.finish()
}

impl Rows {
    /// Makes the rows while another part is shown, so that they are there when Letters is opened.
    pub fn go_ahead(&mut self, ui: &Ui, state: &State, picks: &Picks) {
        let now = ui.input(|input| input.time);
        let since = self.still.filter(|(version, _)| *version == state.version).map_or(now, |(_, since)| since);
        self.still = Some((state.version, since));
        if now - since >= STILL {
            self.go_on(ui, state, picks, &[], THREADS_AHEAD);
        } else {
            ui.ctx().request_repaint_after_secs((STILL - now + since) as f32);
            self.count_up(state, picks);
        }
    }

    /// Takes what is made in, and starts what is missing, the letters `first` before the others.
    pub fn go_on(&mut self, ui: &Ui, state: &State, picks: &Picks, first: &[&str], threads: usize) {
        let ready = std::mem::take(&mut *self.ready.lock().unwrap_or_else(PoisonError::into_inner));
        let mut news = !ready.is_empty();
        for (name, key, stop, row) in ready {
            if self.making.get(&name).is_some_and(|(_, making)| Arc::ptr_eq(making, &stop)) {
                self.making.remove(&name);
                // A letter without a row is not tried again.
                let row = row.unwrap_or(Row { key, order: Vec::new(), pale: Vec::new(), average: None });
                self.made.insert(name, Arc::new(row));
            }
        }
        if self.version != Some(state.version) {
            self.version = Some(state.version);
            self.keys = state.examples.iter().map(|(name, places)| (name.clone(), key(state, places))).collect();
            self.made.retain(|name, _| self.keys.contains_key(name));
            self.making.retain(|name, (key, stop)| {
                let stays = self.keys.get(name) == Some(key);
                if !stays {
                    stop.store(true, Ordering::Relaxed);
                }
                stays
            });
            news = true;
        }
        let missing = |name: &str| {
            let key = self.keys.get(name).copied()?;
            (self.made.get(name).is_none_or(|row| row.key != key) && !self.making.contains_key(name)).then_some(key)
        };
        let room = threads.saturating_sub(self.making.len());
        let next: Vec<(String, u64)> = if room == 0 {
            Vec::new()
        } else {
            let all = first.iter().copied().chain(state.examples.keys().map(String::as_str));
            let mut next: Vec<(String, u64)> = Vec::new();
            for (name, key) in all.filter_map(|name| Some((name, missing(name)?))) {
                if next.len() == room {
                    break;
                }
                if !next.iter().any(|(own, _)| own == name) {
                    next.push((name.to_owned(), key));
                }
            }
            next
        };
        for (name, key) in next {
            let Some(places) = state.examples.get(&name) else { continue };
            let stop = Arc::new(AtomicBool::new(false));
            self.making.insert(name.clone(), (key, Arc::clone(&stop)));
            let letters = places.iter().filter_map(|place| Some((*place, state.letter(*place)?))).map(|(place, letter)| Seen {
                place,
                doubt: letter.doubt,
                unclean: unclean(letter),
            });
            let (reading, letters, ready) = (Arc::clone(&state.reading), letters.collect(), Arc::clone(&self.ready));
            start(ui.ctx().clone(), ui.ctx().viewport_id(), name, key, reading, letters, stop, ready);
        }
        if news {
            self.taken_for = None;
        }
        self.count_up(state, picks);
    }

    /// Works out what is taken, also of letters whose row isn't made.
    pub fn count_up(&mut self, state: &State, picks: &Picks) {
        let same = |(version, own): &(u64, Picks)| *version == state.version && Arc::ptr_eq(&own.0, &picks.0);
        if !self.taken_for.as_ref().is_some_and(same) {
            self.taken = state.examples.keys().map(|name| (name.clone(), self.work_out(state, picks, name))).collect();
            self.taken_for = Some((state.version, picks.clone()));
            self.turn += 1;
        }
    }

    pub fn row(&self, name: &str) -> Option<&Arc<Row>> {
        let row = self.made.get(name)?;
        // An older row has other examples; its places may be gone.
        (self.keys.get(name) == Some(&row.key)).then_some(row)
    }

    pub fn taken(&self, name: &str) -> Option<&Taken> {
        self.taken.get(name)
    }

    /// Another number when something else is taken, or a row was made.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The glyphs that will be added.
    pub fn count(&self) -> usize {
        self.taken.values().map(Taken::count).sum()
    }

    pub fn count_of(&self, comes: impl Fn(&str) -> bool) -> usize {
        self.taken.iter().filter(|(name, _)| comes(name)).map(|(_, taken)| taken.count()).sum()
    }

    fn work_out(&self, state: &State, picks: &Picks, name: &str) -> Taken {
        let print = state.reading.kind() == Kind::Print;
        let places = state.examples.get(name).map(Vec::as_slice).unwrap_or_default();
        let row = self.row(name).filter(|_| self.version == Some(state.version));
        let averaged = print && row.is_none_or(|row| row.average.is_some());
        // Without a row the cells stand as on the pages: only their number counts then.
        let order: Vec<usize> = row.map_or_else(|| (0..places.len()).collect(), |row| row.order.clone());
        let Some(pick) = picks.0.get(&(print, name.to_owned())) else {
            let clean = match row {
                Some(row) => row.pale.iter().filter(|pale| !**pale).count(),
                None => places.iter().filter(|place| state.letter(**place).is_some_and(|letter| !unclean(letter))).count(),
            };
            let at_start = if print { 1 } else { (1 + order.len() / ONE_MORE_IN).min(MOST_AT_START) };
            let first = if averaged { 0 } else { at_start.min(clean).max(1) };
            let glyphs = order.iter().take(first).copied().collect();
            return Taken { average: averaged, cells: (0..order.len()).map(|at| at < first).collect(), glyphs };
        };
        let is_at = |at: usize, of: u64, point: Point| places.get(at).is_some_and(|place| is_at(state, *place, of, point));
        let cells: Vec<bool> = order.iter().map(|at| pick.taken.iter().any(|(of, point)| is_at(*at, *of, *point))).collect();
        let mut glyphs: Vec<usize> = order.iter().zip(&cells).filter(|(_, taken)| **taken).map(|(at, _)| *at).collect();
        glyphs.sort_by_cached_key(|at| pick.kept.iter().position(|(_, of, point)| is_at(*at, *of, *point)).unwrap_or(usize::MAX));
        Taken { average: averaged && pick.average, cells, glyphs }
    }

    /// Takes a cell or leaves it out; `None` is the average.
    pub fn turned(&self, state: &State, picks: &Picks, name: &str, cell: Option<usize>) -> Option<Picks> {
        let (row, now) = (self.row(name)?, self.taken(name)?);
        let places = state.examples.get(name)?;
        let mut now = now.clone();
        match cell {
            None => now.average = !now.average,
            Some(cell) => {
                let one = now.cells.get_mut(cell)?;
                *one = !*one;
            }
        }
        let point = |(at, _): (&usize, &bool)| {
            let place = *places.get(*at)?;
            let page = state.reading.page(place.0)?;
            Some((state.sheets.get(place.0)?.id, page.to_scan(state.letter(place)?.bounds.center())))
        };
        let taken = row.order.iter().zip(&now.cells).filter(|(_, taken)| **taken).filter_map(point).collect();
        let mut all = BTreeMap::clone(&picks.0);
        let own = all.entry((state.reading.kind() == Kind::Print, name.to_owned())).or_default();
        (own.average, own.taken) = (now.average, taken);
        Some(Picks(Arc::new(all)))
    }
}

struct Seen {
    place: Place,
    doubt: f64,
    unclean: bool,
}

#[allow(clippy::too_many_arguments, reason = "all of it goes to the thread")]
fn start(ctx: Context, viewport: ViewportId, name: String, key: u64, reading: Arc<Reading>, letters: Vec<Seen>, stop: Arc<AtomicBool>, ready: Ready) {
    beside("trace pages letters", move || {
        let row = catch_panic_in("trace pages letters", || make(key, &reading, &letters, &|| stop.load(Ordering::Relaxed))).ok();
        ready.lock().unwrap_or_else(PoisonError::into_inner).push((name, key, stop, row));
        ctx.request_repaint_of(viewport);
    });
}

fn make(key: u64, reading: &Reading, letters: &[Seen], stop: &dyn Fn() -> bool) -> Row {
    let mut all: Vec<(usize, &Seen)> = letters.iter().enumerate().collect();
    all.sort_by(|(_, one), (_, other)| one.unclean.cmp(&other.unclean).then(one.doubt.total_cmp(&other.doubt)));
    let mut pale: Vec<bool> = letters.iter().map(|letter| letter.unclean).collect();
    let cuts: Vec<(usize, Cut)> = all.iter().take(MAX_PRINTS).filter_map(|(at, seen)| Some((*at, reading.cut(seen.place, CUT_X).ok()?))).collect();
    let examples: Vec<Example<'_>> = cuts.iter().map(|(_, cut)| Example { picture: &cut.picture, anchor: cut.anchor, cut: cut.cut }).collect();
    let type_px = cuts.first().map_or(1.0, |(_, cut)| cut.type_px);
    let mut mean = None;
    let ranked = if reading.kind() == Kind::Print {
        average::average(&examples, type_px, stop).map(|average| {
            let ranked = average.best_first();
            for ((at, _), used) in cuts.iter().zip(&average.used) {
                if let Some(pale) = pale.get_mut(*at).filter(|_| !used) {
                    *pale = true;
                }
            }
            mean = Some((average.picture, average.anchor, average.type_px));
            ranked
        })
    } else {
        average::order(&examples, type_px, Kind::Handwriting, stop)
    };
    let ranked = ranked.unwrap_or_else(|_| (0..cuts.len()).collect());
    let mut order: Vec<usize> = ranked.into_iter().filter_map(|at| cuts.get(at).map(|(at, _)| *at)).collect();
    let mut seen = vec![false; letters.len()];
    for at in &order {
        if let Some(seen) = seen.get_mut(*at) {
            *seen = true;
        }
    }
    order.extend(all.iter().map(|(at, _)| *at).filter(|at| !seen.get(*at).copied().unwrap_or(true)));
    let is_pale = |at: &usize| pale.get(*at).copied().unwrap_or(false);
    order.sort_by_key(is_pale);
    let pale = order.iter().map(is_pale).collect();
    Row { key, order, pale, average: mean }
}
