//! Several pages read together: the lines found, what the person typed for them and repaired, and the letters that come of it.
//!
//! The letters of a page go by three things alone: the scan with its settings, the text, and the repairs in the order they were
//! made. After every change the page is laid anew from them, so that a page that is opened again has the same letters:
//!
//! 1. the text is laid over the ink, and the shapes of the letters are learned from it;
//! 2. the repairs are made one after the other;
//! 3. the text is laid again over what that left.
//!
//! A line without text has no letters, but those that the person boxed or named. Pages do not learn from each other.
//!
//! A clone is cheap: a window keeps old ones for Undo.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, Point, Rect, Shape as _, Vec2};

use crate::adjust::{self, Step};
use crate::average::ink_level;
use crate::ink::{self, Ink, TALLEST};
pub use crate::letters::Side;
use crate::letters::{Atom, Bits, Candidate, Row, stroke};
use crate::lines::{Baseline, lines};
use crate::names::{self, Laid, Model, Models, Named, Names, Runs, Sample, Slot, Text, Touching};
use crate::page::{self, Page};
use crate::raster::{Field, distances, each_part};
use crate::threads::beside;
use crate::{Error, Kind, Picture, alone, outline, progress};

/// From this doubt on the place of a letter is doubtful: such prints are taken last.
pub const DOUBTFUL: f64 = 0.5;
/// Most pages of a reading.
pub const MOST_SCANS: usize = 200;
/// The height of the capitals, in x-heights, that sizes for the outline go by.
pub const TYPE_PER_X: f64 = 1.5;
/// A letter more doubtful than this teaches nothing.
const TEACHES: f64 = 0.9;
/// Rounds in which text is laid over a page and its shapes learned. In the last ones letters that touch are cut apart.
const ROUNDS: usize = 6;
const CUTTING: usize = 2;
/// A piece of ink smaller than this, in x-heights, is no letter that was forgotten.
const SPECK: f64 = 0.3;
/// Paper kept around a letter, and how far its soft edge reaches, in x-heights.
const MARGIN: f64 = 0.2;
const SOFT: f64 = 0.1;

/// How far the line around a letter may stray from where its area ends, in x-heights: larger gives fewer nodes.
const ROUGH: f64 = 0.03;

/// A box drawn by the person takes a connected part of the ink whole from this share of it on.
const MOST_OF_A_PART: f64 = 0.7;
/// Farther than this, in x-heights, from the ends or the middle of a line a box is not of it.
const BESIDE_LINE: f64 = 3.0;
const OFF_LINE: f64 = 1.3;

/// A letter found on a page. Places are pixels of the straight page, from the top left, y down.
#[derive(Clone, Debug)]
pub struct Letter {
    /// The character, or the characters of a ligature; empty for a box without a name.
    pub name: String,
    /// How doubtful its place is, from 0 to 1; see [`DOUBTFUL`].
    pub doubt: f64,
    /// Several letters that touch and could not be cut apart. They are no example of anything.
    pub stuck: bool,
    pub bounds: Rect,
    /// The middle of its width on the baseline.
    pub anchor: Point,
    /// Where it was cut from the letter on its left and on its right: the middle of the stroke.
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
    /// A space on its left.
    pub space: bool,
}

impl Letter {
    /// Whether the person has to look at it: it has no name, or it is several letters.
    pub fn is_open(&self) -> bool {
        self.stuck || self.name.is_empty()
    }
}

/// A line of text, letters from left to right. Lines stand in the order of reading: one column of
/// a page after the other.
#[derive(Clone, Debug)]
pub struct Line {
    pub letters: Arc<Vec<Letter>>,
    /// What the person typed.
    pub typed: Option<String>,
    /// Typed characters for which no ink was found.
    pub missing: Vec<String>,
    /// Ink of a typed line that belongs to no letter, without specks.
    pub left: Arc<Vec<Rect>>,
    /// Around all of its ink, in pixels of the page; empty for a line whose ink was all taken out.
    pub bounds: Rect,
    /// The height of its baseline in the middle, in pixels of the page.
    pub base: f64,
    /// In pixels of the page.
    pub x_height: f64,
    /// The letters in the order of reading, with spaces.
    pub text: String,
    /// The letters of more than one character, where they are known from before and not found anew: the first character and how
    /// many, among those of the text from left to right, without spaces.
    pub joined: Option<Vec<(usize, usize)>>,
}

/// What the text of a line has for a letter without a name.
pub const UNKNOWN: &str = "\u{fffd}";
/// How far, in x-heights, a line may run from the place it is looked for at.
const SAME_LINE: f64 = 0.8;

/// A repair by the person. Places are pixels of the scan, so that it outlives a new angle.
#[derive(Clone, Debug, PartialEq)]
pub struct Repair {
    /// A place in the letter. For [`Change::Add`] a corner of the box.
    pub at: Point,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Two letters, parted at a place or at the thinnest one.
    Split(Option<Point>),
    /// One letter with the next in the order of reading.
    JoinNext,
    NotALetter,
    /// A side of the box moved to a place.
    Drag(Side, Point),
    Name(String),
    /// A letter of the ink that belongs to none, in the box from `at` to this corner; with a name if
    /// the person gave one.
    Add(Point, Option<String>),
}

/// What was done with a page before, for [`Reading::restore`]. Places are pixels of the scan.
#[derive(Clone, Debug, Default)]
pub struct Before {
    pub said: Vec<Said>,
    /// In the order they were made.
    pub repairs: Vec<Repair>,
}

/// What a line says.
#[derive(Clone, Debug)]
pub struct Said {
    /// A place in it, as [`Reading::middle`] gives it.
    pub at: Point,
    pub text: String,
    /// As [`Line::joined`].
    pub joined: Option<Vec<(usize, usize)>>,
}

/// One letter cut out of its page.
#[derive(Clone, Debug)]
pub struct Cut {
    pub picture: Picture,
    /// The middle of its width on the baseline, in pixels from the bottom left.
    pub anchor: Point,
    /// It was cut off from a neighbour.
    pub cut: bool,
    /// The cuts, in pixels from the bottom left.
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
    /// Height of the type in pixels of `picture`, for `average` and `outline`.
    pub type_px: f64,
    /// From a place on the page to the same place in `picture`, in pixels from the bottom left.
    pub from_page: Affine,
}

/// The scan behind a picture of a letter.
#[derive(Clone, Debug)]
pub struct Behind {
    /// The number of its page.
    pub scan: usize,
    /// The place of the scan, in pixels from its top left, that the page is straightened around: the middle of the letter.
    pub pivot: Point,
    /// From a place of the scan as it is shown then to the same place in the picture, in pixels from the bottom left.
    pub place: Affine,
    /// Closed paths around what belongs to the letter, in pixels of the picture.
    pub mask: BezPath,
}

impl Behind {
    /// For a picture that is this one moved by `by`.
    pub fn moved(self, by: Affine) -> Behind {
        Behind { place: by * self.place, mask: by * self.mask, ..self }
    }
}

/// Where a letter stands: page, line, letter from the left.
pub type Place = (usize, usize, usize);

/// What the person typed for a line.
#[derive(Clone)]
struct Typed {
    /// A place on the baseline of the line, in pixels of the scan.
    at: Point,
    text: String,
    /// Which characters are one letter, where that is known from before.
    held: Option<Runs>,
}

#[derive(Clone)]
struct Lined {
    /// The ink, with what the person changed.
    row: Arc<Row>,
    /// The same as the text was laid over it: cut where letters touch, and of the size that goes with a letter alone.
    laid: Arc<Row>,
    /// For each piece of `laid` the one of `row` that it is, or is a part of.
    from: Arc<Vec<usize>>,
    /// The number of what was typed for it, in [`Scan::typed`].
    typed: Option<usize>,
    named: Arc<Vec<Named>>,
    missing: Arc<Vec<String>>,
    letters: Arc<Vec<Letter>>,
    left: Arc<Vec<Rect>>,
    /// The gap, in x-heights, from which on there is a space.
    word_gap: f64,
    /// The place of its block of text in the order of reading, to the right and to the left.
    block: [usize; 2],
    /// One letter that belongs to no line of text: its size goes by its name.
    alone: bool,
}

impl Lined {
    fn new(row: Row, word_gap: f64, block: [usize; 2], alone: bool) -> Self {
        let row = Arc::new(row);
        Lined {
            from: Arc::new((0..row.atoms.len()).collect()),
            laid: Arc::clone(&row),
            row,
            typed: None,
            named: Arc::default(),
            missing: Arc::default(),
            letters: Arc::default(),
            left: Arc::default(),
            word_gap,
            block,
            alone,
        }
    }

    /// How far a place is from the middle of the small letters, in pixels; beside its ends counts, too.
    fn away(&self, x: f64, y: f64) -> f64 {
        (self.row.base.at(x) - 0.5 * self.row.x_height - y).abs().hypot(self.row.beside(x))
    }

    /// The pieces of a letter, in `laid`.
    fn pieces(&self, letter: usize) -> Option<(usize, usize)> {
        self.named.get(letter).and_then(|n| self.laid.candidates.get(n.candidate)).map(|c| (c.first, c.last))
    }

    /// The ink with the cuts of the text in the pieces `of`, which are pieces of `laid`. All others are whole. With it, for each
    /// piece of `laid` its place there.
    fn with_cuts(&self, of: &[usize]) -> (Row, Vec<Option<usize>>) {
        let cut: BTreeSet<usize> = of.iter().filter_map(|i| self.from.get(*i).copied()).collect();
        let mut atoms = Vec::with_capacity(self.laid.atoms.len());
        let mut places = vec![None; self.laid.atoms.len()];
        for (i, atom) in self.row.atoms.iter().enumerate() {
            if !cut.contains(&i) {
                atoms.push(atom.clone());
                continue;
            }
            for (k, atom) in self.laid.atoms.iter().enumerate().filter(|(k, _)| self.from.get(*k) == Some(&i)) {
                if let Some(place) = places.get_mut(k) {
                    *place = Some(atoms.len());
                }
                atoms.push(atom.clone());
            }
        }
        (self.row.with(atoms), places)
    }

    /// Lays its text over it. `cutting`: letters that touch are cut apart.
    fn lay(&self, text: &Text, names: &Names, models: &Models, capitals: f64, (early, cutting): (bool, bool)) -> Lined {
        let mut row = Arc::clone(&self.row);
        if let Some(sized) = self.sized(Some(text.name()).filter(|name| !name.is_empty()), names, capitals) {
            row = Arc::new(sized);
        }
        let mut from: Vec<usize> = (0..row.atoms.len()).collect();
        let mut laid = names::lay(&row, text, models, early);
        // Three letters in one piece need two cuts.
        for _ in 0..if cutting { 2 } else { 0 } {
            let found = |&(atom, first, count): &names::Stuck| Some((atom, names::parting(&row, atom, text, (first, count), models)?));
            let cuts: BTreeMap<usize, usize> = laid.stuck.iter().filter_map(found).collect();
            if cuts.is_empty() {
                break;
            }
            let (mut atoms, mut parts) = (Vec::with_capacity(row.atoms.len() + cuts.len()), Vec::new());
            for ((i, atom), own) in row.atoms.iter().enumerate().zip(&from) {
                match cuts.get(&i).and_then(|x| atom.parted(*x)) {
                    Some(halves) => {
                        atoms.extend(halves);
                        parts.extend([*own, *own]);
                    }
                    None => {
                        atoms.push(atom.clone());
                        parts.push(*own);
                    }
                }
            }
            (row, from) = (Arc::new(row.with(atoms)), parts);
            laid = names::lay(&row, text, models, early);
        }
        let Laid { letters, missing, .. } = laid;
        Lined { laid: row, from: Arc::new(from), named: Arc::new(letters), missing: Arc::new(missing), ..self.clone() }
    }

    /// The row of a letter that stands alone, with the size that goes with its name.
    fn sized(&self, name: Option<String>, names: &Names, capitals: f64) -> Option<Row> {
        let [atom] = self.row.atoms.as_slice() else { return None };
        if !self.alone {
            return None;
        }
        let name = atom.name.map(|n| names.text(n).to_string()).or(name);
        let (x_height, base) = alone::size(&atom.bits, name.as_deref(), capitals);
        Some(Row::alone(Baseline::level(base), x_height, atom.clone()))
    }
}

/// What a scan is read for.
#[derive(Clone, Copy)]
struct Purpose {
    kind: Kind,
    /// The height of the capitals of the font the letters are for, in x-heights.
    capitals: f64,
}

#[derive(Clone)]
struct Scan {
    picture: Arc<Picture>,
    page_settings: page::Settings,
    ink_settings: ink::Settings,
    page: Arc<Page>,
    ink: Arc<Ink>,
    /// What the file is called after, if that is a letter.
    called: Option<String>,
    names: Names,
    /// The lines as the ink has them.
    found: Arc<Vec<Lined>>,
    typed: Vec<Typed>,
    repairs: Vec<Repair>,
    /// The lines after the repairs, and what was learned for them; none while there are no repairs.
    repaired: Option<Arc<(Vec<Lined>, Models)>>,
    /// Lines in the order of reading.
    lines: Vec<Lined>,
}

impl Scan {
    /// Columns from the left or from the right; lines of one block keep their order.
    fn order(&mut self, leftward: bool) {
        self.lines.sort_by_key(|l| {
            let [rightward, left] = l.block;
            if leftward { left } else { rightward }
        });
    }

    /// The letters with their line and place in it, and the box around each on the work page.
    fn boxes(&self) -> impl Iterator<Item = (usize, usize, Rect)> + '_ {
        self.lines.iter().enumerate().flat_map(|(i, l)| {
            l.named.iter().enumerate().filter_map(move |(k, n)| {
                let c = l.laid.candidates.get(n.candidate)?;
                let of = |b: &Bits| Rect::new(b.x as f64, b.y as f64, b.right(), (b.y + b.h) as f64);
                Some((i, k, l.laid.atoms.get(c.first..=c.last)?.iter().map(|a| of(&a.bits)).reduce(|a, b| a.union(b))?))
            })
        })
    }

    /// The line that runs through a place of the scan, which is on its baseline.
    fn line_at(&self, at: Point) -> Option<usize> {
        let (x, y) = self.ink.from_page(self.page.from_scan(at));
        let away = |l: &Lined| l.away(x, y - 0.5 * l.row.x_height);
        let (line, near) = self.lines.iter().enumerate().min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;
        (away(near) < SAME_LINE * near.row.x_height).then_some(line)
    }

    /// The place by which a line is found again: the middle of its ink on the baseline, in pixels of the scan.
    fn middle(&self, line: usize) -> Option<Point> {
        let l = self.lines.get(line)?;
        if let Some(typed) = l.typed.and_then(|n| self.typed.get(n)) {
            return Some(typed.at);
        }
        let (x0, x1) = l.row.extent()?;
        let x = (x0 + x1) / 2.0;
        Some(self.page.to_scan(self.ink.to_page(x, l.row.base.at(x))))
    }

    fn text_of(&self, line: usize) -> Option<&Typed> {
        self.typed.get(self.lines.get(line)?.typed?)
    }

    /// Gives lines what was typed for them, as far as they are there. Returns those that got something.
    fn give_texts(&mut self) -> Vec<usize> {
        let mut given: BTreeSet<usize> = self.lines.iter().filter_map(|l| l.typed).collect();
        let mut out = Vec::new();
        for n in 0..self.typed.len() {
            let Some(line) = self.typed.get(n).filter(|_| !given.contains(&n)).and_then(|typed| self.line_at(typed.at)) else { continue };
            if let Some(l) = self.lines.get_mut(line).filter(|l| l.typed.is_none()) {
                l.typed = Some(n);
                given.insert(n);
                out.push(line);
            }
        }
        out
    }

    /// The lines as the ink has them, with their text.
    fn begin(&mut self) {
        self.lines = (*self.found).clone();
        self.give_texts();
        let texts = self.lines.iter().filter_map(|l| self.typed.get(l.typed?)).map(|typed| typed.text.as_str());
        self.order(most_leftward(texts));
    }

    /// Everything that depends on the text and the repairs.
    fn lay_anew(&mut self, purpose: Purpose, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        self.repaired = None;
        self.begin();
        if self.repairs.is_empty() {
            return self.lay_all(purpose, true, cancel).map(|_| ());
        }
        let mut models = progress::part(0.0, 0.4, || self.lay_all(purpose, false, cancel))?;
        for repair in self.repairs.clone() {
            if cancel() {
                return Err(Error::Cancelled);
            }
            self.make(&repair, &mut models, purpose);
        }
        self.repaired = Some(Arc::new((self.lines.clone(), models)));
        progress::part(0.5, 1.0, || self.lay_all(purpose, true, cancel)).map(|_| ())
    }

    /// Makes one more repair. Returns whether there was something to change; if not, nothing is changed.
    fn repair(&mut self, repair: &Repair, purpose: Purpose, cancel: &dyn Fn() -> bool) -> Result<bool, Error> {
        let mut models = match self.repaired.as_deref() {
            Some((lines, models)) => {
                self.lines.clone_from(lines);
                models.clone()
            }
            None => {
                self.begin();
                self.lay_all(purpose, false, cancel)?
            }
        };
        let Some(opened) = self.make(repair, &mut models, purpose) else { return Ok(false) };
        // Characters that were known to be one letter can be others now.
        for (n, chars) in opened {
            if let Some(held) = self.typed.get_mut(n).and_then(|typed| typed.held.as_mut()) {
                held.open(chars);
            }
        }
        self.repairs.push(repair.clone());
        self.repaired = Some(Arc::new((self.lines.clone(), models)));
        self.lay_all(purpose, true, cancel)?;
        Ok(true)
    }

    fn touching(&self, purpose: Purpose) -> Touching {
        match purpose.kind {
            _ if self.ink.joined => Touching::Never,
            Kind::Print => Touching::Cut,
            Kind::Handwriting => Touching::Ligature,
        }
    }

    /// The text of a line with the letters its characters can be.
    fn spelled(&mut self, line: usize, held: bool, touching: Touching) -> Option<Text> {
        let typed = self.lines.get(line).and_then(|l| self.typed.get(l.typed?))?;
        let runs = typed.held.as_ref().map(|runs| if held { runs.clone() } else { runs.before_repairs(&typed.text) });
        Some(Text::new(&typed.text, runs.as_ref(), touching, &mut self.names))
    }

    /// Lays all text over its lines again and again, learning the shapes in between. Returns what was learned. `held`: letters known from
    /// before are those that were there after the repairs.
    fn lay_all(&mut self, purpose: Purpose, held: bool, cancel: &dyn Fn() -> bool) -> Result<Models, Error> {
        let touching = self.touching(purpose);
        let texts: Vec<Option<Text>> = (0..self.lines.len()).map(|line| self.spelled(line, held, touching)).collect();
        let empty = Text::new("", None, touching, &mut self.names);
        let mut models = Models::new();
        for (l, _) in self.lines.iter_mut().zip(&texts).filter(|(_, text)| text.is_none()) {
            *l = l.lay(&empty, &self.names, &models, purpose.capitals, (false, false));
        }
        let which: Vec<(usize, &Text)> = texts.iter().enumerate().filter_map(|(i, text)| Some((i, text.as_ref()?))).collect();
        for round in 0..if which.is_empty() { 0 } else { ROUNDS } {
            progress::of(round, ROUNDS);
            if cancel() {
                return Err(Error::Cancelled);
            }
            let how = (2 * round < ROUNDS, round + CUTTING >= ROUNDS);
            let laid = beside(which.len(), |k| {
                let (line, text) = which.get(k)?;
                Some((*line, self.lines.get(*line)?.lay(text, &self.names, &models, purpose.capitals, how)))
            });
            for (line, laid) in laid.into_iter().flatten() {
                if let Some(l) = self.lines.get_mut(line) {
                    *l = laid;
                }
            }
            // Names seen once are learned late: before, a wrong place would hold itself.
            models = self.learned(if round + CUTTING + 1 >= ROUNDS { 1 } else { 2 });
        }
        for line in 0..self.lines.len() {
            self.show(line);
        }
        Ok(models)
    }

    /// The shapes of the names that have at least `least` samples.
    fn learned(&self, least: usize) -> Models {
        let mut samples: BTreeMap<u32, Vec<Sample>> = BTreeMap::new();
        for l in &self.lines {
            for n in l.named.iter().filter(|n| !n.stuck && n.doubt <= TEACHES && n.name != u32::MAX) {
                let Some(c) = l.laid.candidates.get(n.candidate) else { continue };
                samples.entry(n.name).or_default().push(Sample { look: &c.look, width: c.width, one_piece: c.first == c.last });
            }
        }
        let model = |(n, own): (u32, Vec<Sample>)| {
            let several = self.names.text(n).chars().filter(|c| c.is_alphabetic()).count() > 1;
            // One wrong place would otherwise teach two letters as a ligature.
            let enough = own.len() >= least && (!several || own.len() >= 2 || own.iter().all(|s| s.one_piece));
            Some((n, Model::of(&own.iter().filter(|_| enough).collect::<Vec<_>>())?))
        };
        samples.into_iter().filter_map(model).collect()
    }

    /// What others see of a line after it was laid.
    fn show(&mut self, line: usize) {
        let Some(l) = self.lines.get(line) else { return };
        let letters = letters(&self.ink, &self.page.ink, l, &self.names);
        let left = if l.typed.is_some() { left_over(&self.ink, l) } else { Vec::new() };
        if let Some(l) = self.lines.get_mut(line) {
            (l.letters, l.left) = (Arc::new(letters), Arc::new(left));
        }
    }

    /// Makes a repair and lays the lines it changes. Returns the characters whose letters were changed, by the number of their text;
    /// `None` if there was nothing to change.
    fn make(&mut self, repair: &Repair, models: &mut Models, purpose: Purpose) -> Option<Vec<(usize, Vec<usize>)>> {
        let (rows, letters) = match &repair.change {
            Change::Add(to, name) => (self.with_letter(repair.at, *to, name.as_deref(), purpose.capitals), Vec::new()),
            _ => self.repaired_row(repair).map(|(line, row, letters)| (vec![(line, row)], letters))?,
        };
        if rows.is_empty() {
            return None;
        }
        let mut which: Vec<usize> = rows.iter().map(|r| r.0).collect();
        let mut opened = Vec::new();
        for (line, row) in rows {
            let Some(l) = self.lines.get_mut(line) else { continue };
            if let Some(typed) = l.typed {
                // Those without ink can be somewhere now.
                let count = self.typed.get(typed).map_or(0, |typed| names::typed(&typed.text).len());
                let of = |n: &Named| n.chars.map_or(0..0, |(at, count)| at..at + count);
                let taken: BTreeSet<usize> = l.named.iter().flat_map(of).collect();
                let changed = letters.iter().filter_map(|k| l.named.get(*k)).flat_map(of);
                opened.push((typed, (0..count).filter(|i| !taken.contains(i)).chain(changed).collect()));
            }
            l.row = Arc::new(row);
        }
        // A letter alone that is none any more is no line either.
        if let [line] = which.as_slice()
            && self.lines.get(*line).is_some_and(|l| l.alone && l.row.atoms.is_empty())
        {
            self.lines.remove(*line);
            which.clear();
        }
        // The line of a letter that was added is there only now.
        which.extend(self.give_texts());
        let touching = self.touching(purpose);
        for line in which {
            let text = self.spelled(line, false, touching).unwrap_or_else(|| Text::new("", None, touching, &mut self.names));
            if let Some(l) = self.lines.get_mut(line) {
                *l = l.lay(&text, &self.names, models, purpose.capitals, (false, true));
            }
            self.show(line);
        }
        *models = self.learned(1);
        Some(opened)
    }

    /// The line of the letter at a place, with the change made, and which of its letters were changed.
    fn repaired_row(&mut self, repair: &Repair) -> Option<(usize, Row, Vec<usize>)> {
        let s = &*self;
        let place = |p: Point| s.ink.from_page(s.page.from_scan(p));
        let (x, y) = place(repair.at);
        // The letter whose box is around the place, by the box whose middle is nearest.
        let inner = |b: &Rect| ((b.center().x - x).abs() / b.width()).max((b.center().y - y).abs() / b.height());
        let around = s.boxes().filter(|b| b.2.contains(Point::new(x, y))).min_by(|a, b| inner(&a.2).total_cmp(&inner(&b.2)));
        let (line, k) = around.map(|b| (b.0, b.1)).or_else(|| {
            let spans = |l: &Lined| l.row.atoms.iter().any(|a| (a.bits.y as f64..=(a.bits.y + a.bits.h) as f64).contains(&y));
            let near = s.lines.iter().enumerate().filter(|(_, l)| spans(l)).min_by(|a, b| a.1.away(x, y).total_cmp(&b.1.away(x, y)))?;
            let off = |b: &Rect| (b.x0 - x).max(x - b.x1).max(0.0) + 1e-3 * (b.center().x - x).abs();
            let best = s.boxes().filter(|b| b.0 == near.0).min_by(|a, b| off(&a.2).total_cmp(&off(&b.2)))?;
            (off(&best.2) < near.1.row.x_height).then_some((best.0, best.1))
        })?;
        let l = s.lines.get(line)?;
        let mut letters = vec![k];
        if repair.change == Change::JoinNext {
            let text = l.typed.and_then(|n| s.typed.get(n)).map_or_else(|| text_of(&l.letters), |typed| typed.text.clone());
            letters.push(if names::reads_leftward(&text) { k.checked_sub(1)? } else { k + 1 });
        }
        let own = letters.iter().map(|k| l.pieces(*k)).collect::<Option<Vec<_>>>()?;
        // Only the cuts of these letters become part of the ink.
        let (mut row, places) = l.with_cuts(&own.iter().flat_map(|(first, last)| *first..=*last).collect::<Vec<_>>());
        let place_of = |i: usize| places.get(i).copied().flatten();
        let (first, last) = (place_of(own.iter().map(|p| p.0).min()?)?, place_of(own.iter().map(|p| p.1).max()?)?);
        match &repair.change {
            Change::Split(at) => row.split(first, last, at.map(|p| place(p).0)),
            Change::JoinNext => row.join(first, last, None),
            Change::NotALetter => row.remove(first, last),
            Change::Drag(side, to) => {
                let to = place(*to);
                row.drag(first, last, *side, if matches!(side, Side::Left | Side::Right) { to.0 } else { to.1 });
            }
            Change::Name(name) => {
                let number = self.names.given(name);
                row.join(first, last, number);
            }
            Change::Add(..) => return None,
        }
        Some((line, row, letters))
    }

    /// The lines that change when the ink in a box that belongs to no letter becomes one. A box far
    /// from all lines begins a new one. Empty if there is no such ink.
    fn with_letter(&mut self, from: Point, to: Point, name: Option<&str>, capitals: f64) -> Vec<(usize, Row)> {
        let name = name.and_then(|n| self.names.given(n));
        let s = self;
        let on_page = |p: Point| s.page.from_scan(p);
        let area = Rect::from_points(on_page(from), on_page(to));
        let Some((bits, loose)) = free_ink(s, area) else { return Vec::new() };
        // Pieces that were left over are part of the new letter now.
        let mut rows: BTreeMap<usize, Row> = BTreeMap::new();
        let mut of_line: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &(line, atom) in &loose {
            of_line.entry(line).or_default().push(atom);
        }
        for (line, atoms) in of_line {
            let Some(l) = s.lines.get(line) else { continue };
            let (row, places) = l.with_cuts(&atoms);
            let gone: BTreeSet<usize> = atoms.iter().filter_map(|i| places.get(*i).copied().flatten()).collect();
            let rest = row.atoms.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, atom)| atom.clone()).collect();
            rows.insert(line, row.with(rest));
        }
        let (x, top, foot) = (bits.x as f64 + bits.w as f64 / 2.0, bits.y as f64, (bits.y + bits.h) as f64);
        let near = |l: &Lined| l.row.beside(bits.x as f64).min(l.row.beside(bits.right())).min(l.row.beside(x));
        let covers = |l: &Lined| {
            let (middle, half) = (l.row.base.at(x) - 0.5 * l.row.x_height, 0.5 * l.row.x_height);
            foot.min(middle + half) - top.max(middle - half) > half
        };
        let beside = |l: &Lined| near(l) < BESIDE_LINE * l.row.x_height;
        let all = || s.lines.iter().enumerate();
        // An initial over several lines begins the first of them.
        let first = all().filter(|(_, l)| beside(l) && covers(l)).min_by(|a, b| a.1.row.base.at(x).total_cmp(&b.1.row.base.at(x)));
        // Far larger than the type of the page, or on a page without lines, it belongs to none.
        let alone_here = s.ink.alone || bits.h as f64 > TALLEST * s.ink.x_height;
        let line = first
            .or_else(|| all().filter(|(_, l)| covers(l)).min_by(|a, b| near(a.1).total_cmp(&near(b.1))))
            .or_else(|| {
                let off = |l: &Lined| l.away(x, (top + foot) / 2.0);
                all().filter(|(_, l)| beside(l) && off(l) < OFF_LINE * l.row.x_height).min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
            })
            .map(|(i, _)| i)
            .filter(|_| !alone_here);
        // It stands on the baseline that its foot is on, or on none.
        let hangs = |i: usize| s.lines.get(i).is_some_and(|l| foot > l.row.base.at(x) + l.row.x_height);
        let stands = line.filter(|&i| hangs(i)).map(|_| {
            let bases = s.lines.iter().filter(|l| beside(l)).map(|l| (l.row.base.at(x), l.row.x_height));
            bases
                .filter(|(b, xh)| (b - foot).abs() < 0.3 * xh)
                .map(|b| b.0)
                .min_by(|a, b| (a - foot).abs().total_cmp(&(b - foot).abs()))
                .unwrap_or(foot)
        });
        let line = line.unwrap_or_else(|| {
            let away = |l: &Lined| l.away(x, (top + foot) / 2.0);
            let near = s.lines.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
            let block = near.map_or([0, 0], |l| l.block);
            let word_gap = near.map_or(1.0, |l| l.word_gap);
            let at = s.lines.iter().position(|l| l.block == block && l.row.base.at(x) > foot);
            let at = at.or_else(|| s.lines.iter().rposition(|l| l.block == block).map(|i| i + 1)).unwrap_or(0);
            let (mut x_height, mut base) = (s.ink.x_height, foot);
            if alone_here {
                (x_height, base) = alone::size(&bits, name.map(|n| s.names.text(n)), capitals);
            }
            let row = Row::empty(Baseline::level(base), x_height, s.ink.joined && !alone_here);
            s.lines.insert(at, Lined::new(row, word_gap, block, alone_here));
            rows = std::mem::take(&mut rows).into_iter().map(|(i, r)| (if i >= at { i + 1 } else { i }, r)).collect();
            at
        });
        if let Some(l) = s.lines.get(line) {
            let row = rows.entry(line).or_insert_with(|| (*l.row).clone());
            row.insert(Atom { marked: true, foot: stands, ..Atom::made(bits, None, name) });
        }
        rows.into_iter().collect()
    }
}

#[derive(Clone)]
pub struct Reading {
    purpose: Purpose,
    scans: Vec<Arc<Scan>>,
}

impl Default for Reading {
    fn default() -> Self {
        Reading::new(Kind::default())
    }
}

impl Reading {
    pub fn new(kind: Kind) -> Self {
        Reading { purpose: Purpose { kind, capitals: crate::forms::USUAL_CAPITALS }, scans: Vec::new() }
    }

    /// The x-height and the height of the capitals of the font the letters are for: letters that stand alone on a page get
    /// their size by them. Set before the first page.
    pub fn for_font(&mut self, x_height: f64, capitals: f64) {
        let ratio = capitals / x_height;
        if x_height > 0.0 && (1.0..4.0).contains(&ratio) {
            self.purpose.capitals = ratio;
        }
    }

    pub fn kind(&self) -> Kind {
        self.purpose.kind
    }

    /// Takes over the pages of another reading of the same kind and for the same font, after its own: pages can be read side by side.
    pub fn append(&mut self, other: Reading) -> Result<(), Error> {
        if other.purpose.kind != self.purpose.kind {
            return Err(Error::BadSetting("pages of print and of handwriting are not read together"));
        }
        if self.scans.len() + other.scans.len() > MOST_SCANS {
            return Err(Error::BadSetting("at most 200 pages are read together"));
        }
        self.scans.extend(other.scans);
        Ok(())
    }

    pub fn scans(&self) -> usize {
        self.scans.len()
    }

    pub fn page(&self, scan: usize) -> Option<&Page> {
        self.scans.get(scan).map(|s| &*s.page)
    }

    /// Threshold, smallest dot and size of the type as they were found or set.
    pub fn ink(&self, scan: usize) -> Option<&Ink> {
        self.scans.get(scan).map(|s| &*s.ink)
    }

    pub fn settings(&self, scan: usize) -> Option<(page::Settings, ink::Settings)> {
        self.scans.get(scan).map(|s| (s.page_settings, s.ink_settings))
    }

    /// The settings of a page that somebody made: light on dark is none when it is as it was found.
    pub fn set_by_hand(&self, scan: usize) -> Option<(page::Settings, ink::Settings)> {
        let s = self.scans.get(scan)?;
        let invert = s.page_settings.invert.filter(|on| *on != page::is_light_on_dark(&s.picture));
        Some((page::Settings { invert, ..s.page_settings }, s.ink_settings))
    }

    /// The letter a file is called after, as given to [`Reading::add_called`].
    pub fn called(&self, scan: usize) -> Option<&str> {
        self.scans.get(scan)?.called.as_deref()
    }

    pub fn repairs(&self, scan: usize) -> &[Repair] {
        self.scans.get(scan).map_or(&[], |s| &s.repairs)
    }

    /// Reads a page and returns its number.
    pub fn add(&mut self, picture: Picture, page: page::Settings, ink: ink::Settings, cancel: &dyn Fn() -> bool) -> Result<usize, Error> {
        self.add_called(picture, None, page, ink, cancel)
    }

    /// As [`Reading::add`], for a file called after a letter: the only letter on the page has that name.
    pub fn add_called(
        &mut self,
        picture: Picture,
        called: Option<&str>,
        page: page::Settings,
        ink: ink::Settings,
        cancel: &dyn Fn() -> bool,
    ) -> Result<usize, Error> {
        if self.scans.len() >= MOST_SCANS {
            return Err(Error::BadSetting("at most 200 pages are read together"));
        }
        let picture = Arc::new(picture);
        let page = page::Settings { invert: Some(page.invert.unwrap_or_else(|| page::is_light_on_dark(&picture))), ..page };
        let straight = Arc::new(progress::part(0.0, 0.3, || page::page(&picture, &page, cancel))?);
        let mut scan = progress::part(0.3, 0.8, || read(picture, (page, ink), straight, self.purpose, cancel))?;
        scan.called = called.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        scan.begin();
        if let (Some(name), [line], Some(at)) = (&scan.called, scan.lines.as_slice(), scan.middle(0))
            && line.alone
        {
            scan.typed.push(Typed { at, text: name.clone(), held: None });
        }
        progress::part(0.8, 1.0, || scan.lay_anew(self.purpose, cancel))?;
        self.scans.push(Arc::new(scan));
        Ok(self.scans.len() - 1)
    }

    pub fn remove(&mut self, scan: usize) {
        if scan < self.scans.len() {
            self.scans.remove(scan);
        }
    }

    /// Changes a page. On an error nothing changes.
    fn change<T>(&mut self, scan: usize, none: T, change: impl FnOnce(&mut Scan, Purpose) -> Result<T, Error>) -> Result<T, Error> {
        let Some(s) = self.scans.get_mut(scan) else { return Ok(none) };
        let mut next = (**s).clone();
        let out = change(&mut next, self.purpose)?;
        *s = Arc::new(next);
        Ok(out)
    }

    /// Sets what a page is read with. On an error nothing changes.
    pub fn set(&mut self, scan: usize, page: page::Settings, ink: ink::Settings, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        self.change(scan, (), |s, purpose| {
            if (s.page_settings, s.ink_settings) == (page, ink) {
                return Ok(());
            }
            // The angle of a page of single letters wasn't looked for.
            let straight = if s.page_settings == page && !s.ink.alone {
                s.page.clone()
            } else {
                Arc::new(progress::part(0.0, 0.3, || page::page(&s.picture, &page, cancel))?)
            };
            progress::part(0.3, 1.0, || s.read_again((page, ink), straight, purpose, cancel))
        })
    }

    /// Print or handwriting, for all pages. On an error nothing changes.
    pub fn set_kind(&mut self, kind: Kind, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        if kind == self.purpose.kind {
            return Ok(());
        }
        let mut next = self.clone();
        next.purpose.kind = kind;
        let all = next.scans.len() as f64;
        for i in 0..next.scans.len() {
            let again = |s: &mut Scan, purpose: Purpose| s.read_again((s.page_settings, s.ink_settings), s.page.clone(), purpose, cancel);
            progress::part(i as f64 / all, (i + 1) as f64 / all, || next.change(i, (), again))?;
        }
        *self = next;
        Ok(())
    }

    /// The place by which a line of `scan` is found again, on its baseline, in pixels of the scan.
    pub fn middle(&self, scan: usize, line: usize) -> Option<Point> {
        self.scans.get(scan)?.middle(line)
    }

    /// The line at a place, as [`Reading::middle`] gives it.
    pub fn line_at(&self, scan: usize, at: Point) -> Option<usize> {
        self.scans.get(scan)?.line_at(at)
    }

    /// Does again what was done with a page that was just added. On an error nothing changes.
    pub fn restore(&mut self, scan: usize, before: &Before, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        self.change(scan, (), |s, purpose| {
            let typed = |said: &Said| {
                let text = said_text(&said.text)?;
                Some(Typed { at: said.at, text, held: said.joined.as_deref().map(Runs::new) })
            };
            s.typed = before.said.iter().filter_map(typed).collect();
            s.repairs.clone_from(&before.repairs);
            s.lay_anew(purpose, cancel)
        })
    }

    /// What a line says; `None` or an empty text takes it back. Returns the number of the line then, which can be another one: the
    /// order of columns goes by the direction of the text.
    pub fn type_line(&mut self, scan: usize, line: usize, text: Option<&str>, cancel: &dyn Fn() -> bool) -> Result<usize, Error> {
        self.change(scan, line, |s, purpose| {
            let Some(at) = s.middle(line) else { return Ok(line) };
            let own = s.lines.get(line).and_then(|l| l.typed);
            // A text that was for this line with other settings of the page goes, too.
            let given: BTreeSet<usize> = s.lines.iter().filter_map(|l| l.typed).collect();
            let gone: BTreeSet<usize> = (0..s.typed.len())
                .filter(|n| Some(*n) == own || (!given.contains(n) && s.typed.get(*n).and_then(|t| s.line_at(t.at)) == Some(line)))
                .collect();
            let mut n = 0..;
            s.typed.retain(|_| n.next().is_none_or(|n| !gone.contains(&n)));
            if let Some(text) = text.and_then(said_text) {
                s.typed.push(Typed { at, text, held: None });
            }
            s.lay_anew(purpose, cancel)?;
            Ok(s.line_at(at).unwrap_or(line))
        })
    }

    /// Text for a whole page: with the page's line breaks, or running text, which is broken where
    /// it fits. Lines typed before are typed over. Returns how many lines got text.
    pub fn paste(&mut self, scan: usize, text: &str, cancel: &dyn Fn() -> bool) -> Result<usize, Error> {
        self.change(scan, 0, |s, purpose| {
            let text: String = text.chars().take(1 << 18).collect();
            let leftward = names::reads_leftward(&text);
            s.order(leftward);
            let slot = |l: &Lined| {
                let (x0, x1) = l.row.extent().unwrap_or_default();
                let mut words = l.row.words(l.word_gap);
                if leftward {
                    words.reverse();
                }
                Slot { width: (x1 - x0) / l.row.x_height, words }
            };
            let shares = if s.ink.alone {
                names::share_out_alone(&text, s.lines.len())
            } else {
                names::share_out(&text, &s.lines.iter().map(slot).collect::<Vec<_>>())
            };
            let given = shares
                .iter()
                .enumerate()
                .filter_map(|(line, share)| Some(Typed { at: s.middle(line)?, text: said_text(share.as_ref()?)?, held: None }));
            s.typed = given.collect();
            s.lay_anew(purpose, cancel)?;
            Ok(s.typed.len())
        })
    }

    /// Changes one letter or adds one. Returns whether there was something to change.
    pub fn repair(&mut self, scan: usize, repair: Repair, cancel: &dyn Fn() -> bool) -> Result<bool, Error> {
        let Some(s) = self.scans.get_mut(scan) else { return Ok(false) };
        let mut next = (**s).clone();
        let done = next.repair(&repair, self.purpose, cancel)?;
        if done {
            *s = Arc::new(next);
        }
        Ok(done)
    }

    pub fn lines(&self, scan: usize) -> Vec<Line> {
        let Some(s) = self.scans.get(scan) else { return Vec::new() };
        s.lines
            .iter()
            .enumerate()
            .map(|(n, l)| {
                let typed = s.text_of(n);
                Line {
                    letters: l.letters.clone(),
                    typed: typed.map(|typed| typed.text.clone()),
                    missing: (*l.missing).clone(),
                    left: l.left.clone(),
                    bounds: l.row.atoms.iter().map(|a| around(&s.ink, &a.bits)).reduce(|a, b| a.union(b)).unwrap_or_default(),
                    base: l.row.extent().map_or(0.0, |(x0, x1)| s.ink.to_page((x0 + x1) / 2.0, l.row.base.at((x0 + x1) / 2.0)).y),
                    x_height: l.laid.x_height / s.ink.scale,
                    text: text_of(&l.letters),
                    joined: typed
                        .and_then(|typed| typed.held.as_ref())
                        .map(|_| l.named.iter().filter(|n| !n.stuck).filter_map(|n| n.chars).filter(|(_, count)| *count > 1).collect()),
                }
            })
            .collect()
    }

    /// One letter of [`Reading::lines`].
    pub fn letter(&self, (scan, line, letter): Place) -> Option<&Letter> {
        self.scans.get(scan)?.lines.get(line)?.letters.get(letter)
    }

    /// Every place of every name, in the order of the pages. What has the same name but another drawing is named apart, as
    /// [`crate::forms`] says: `a.sc` for a small capital A, `1.osf`, `T.initial`.
    pub fn examples(&self) -> BTreeMap<String, Vec<Place>> {
        let mut out: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        for (place, name) in crate::forms::names(self) {
            out.entry(name).or_default().push(place);
        }
        out
    }

    /// The letters of each line with its x-height, page by page.
    pub(crate) fn rows(&self) -> impl Iterator<Item = (usize, usize, &[Letter], f64)> {
        let of = |(s, scan)| -> Vec<(usize, usize, &[Letter], f64)> {
            let scan: &Scan = scan;
            scan.lines.iter().enumerate().map(|(l, line)| (s, l, line.letters.as_slice(), line.laid.x_height / scan.ink.scale)).collect()
        };
        self.scans.iter().map(|s| &**s).enumerate().flat_map(of)
    }

    /// The x-height, in pixels, that most letters have: examples of all pages are brought to it.
    pub fn x_height(&self) -> f64 {
        let mut all: Vec<f64> =
            self.scans.iter().flat_map(|s| s.lines.iter().flat_map(|l| std::iter::repeat_n(l.laid.x_height / s.ink.scale, l.named.len()))).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(1.0)
    }

    /// Width and height of the scan of a page in pixels.
    pub fn size(&self, scan: usize) -> Option<(u32, u32)> {
        self.scans.get(scan).map(|s| (s.picture.width, s.picture.height))
    }

    /// What shows the scan of a page as it is read, the first one applied first: straight, dark on light, on white paper, with
    /// half of full ink in the middle between black and white.
    pub fn steps(&self, scan: usize) -> Vec<Step> {
        let Some(s) = self.scans.get(scan) else { return Vec::new() };
        let mut out = Vec::new();
        if s.page.angle != 0.0 || s.page.tilt != (0.0, 0.0) {
            out.push(Step::Straighten(s.page.straighten()));
        }
        if s.page_settings.invert == Some(true) {
            out.push(Step::Invert);
        }
        out.push(Step::EvenPaper);
        let percent = |v: f64| (v * 100.0).round() / 100.0;
        let black = percent(1.0 - s.ink.level().min(1.5 * s.ink.threshold)).clamp(0.0, 0.98);
        out.push(Step::Levels { black, white: percent(1.0 - s.ink.threshold / 2.0).clamp(black + 0.01, 1.0) });
        out
    }

    /// The scan behind `cut`, the letter at `place`.
    pub fn behind(&self, place: Place, cut: &Cut, cancel: &dyn Fn() -> bool) -> Result<Behind, Error> {
        let (scan, line, letter) = place;
        let s = self.scans.get(scan).ok_or(Error::Empty)?;
        let l = s.lines.get(line).ok_or(Error::Empty)?;
        let seen = l.letters.get(letter).ok_or(Error::Empty)?;
        let c = l.named.get(letter).and_then(|named| l.laid.candidates.get(named.candidate)).ok_or(Error::Empty)?;
        let region = Region::of(s, l, c);
        let mask = match region.outline(l.laid.x_height, cancel) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok(mask) if !mask.elements().is_empty() => {
                // The rows of joined writing are slid on the work page.
                let (by, lean) = (s.ink.scale.recip(), s.ink.lean);
                let on_work = Affine::new([1.0, 0.0, 0.0, -1.0, region.x as f64, (region.y + region.near.h) as f64]);
                Affine::new([by, 0.0, -lean * by, by, 0.0, 0.0]) * on_work * mask
            }
            // Without a mask the whole page would show.
            _ => seen.bounds.inflate(SOFT * l.laid.x_height / s.ink.scale, SOFT * l.laid.x_height / s.ink.scale).to_path(0.1),
        };
        let pivot = s.page.to_scan(seen.bounds.center());
        Ok(Behind { scan, pivot, place: cut.from_page * adjust::from_page(&s.page, pivot).inverse(), mask: cut.from_page * mask })
    }

    /// A letter cut out of its page, its type brought to `x_height` pixels.
    pub fn cut(&self, (scan, line, letter): Place, x_height: f64) -> Result<Cut, Error> {
        let s = self.scans.get(scan).ok_or(Error::Empty)?;
        let l = s.lines.get(line).ok_or(Error::Empty)?;
        let named = l.named.get(letter).ok_or(Error::Empty)?;
        let seen = l.letters.get(letter).ok_or(Error::Empty)?;
        let c = l.laid.candidates.get(named.candidate).ok_or(Error::Empty)?;
        // A line of capitals alone was measured by them.
        let own_x = l.laid.x_height / s.ink.scale / crate::forms::Sizes::of(self).stretch(&l.letters);
        if !(x_height.is_finite() && (2.0..=4000.0).contains(&x_height)) {
            return Err(Error::BadSetting("the x-height in pixels must be from 2 to 4000"));
        }
        let region = Region::of(s, l, c);
        // The cut-out in pixels of the page.
        let margin = MARGIN * own_x;
        let ink = &s.page.ink;
        let left = (seen.bounds.x0 - margin).floor().max(0.0) as u32;
        let top = (seen.bounds.y0 - margin).floor().max(0.0) as u32;
        let right = ((seen.bounds.x1 + margin).ceil().max(0.0) as u32).min(ink.width());
        let bottom = ((seen.bounds.y1 + margin).ceil().max(0.0) as u32).min(ink.height());
        let (pw, ph) = (right.saturating_sub(left).max(1), bottom.saturating_sub(top).max(1));
        let mut out = Field::new(pw as usize, ph as usize, 0.0);
        for y in 0..ph {
            for x in 0..pw {
                let (u, v) = s.ink.from_page(Point::new(f64::from(left + x) + 0.5, f64::from(top + y) + 0.5));
                if region.has((u - region.x as f64).floor(), (v - region.y as f64).floor()) {
                    let at = (top + y) as usize * ink.width() as usize + (left + x) as usize;
                    out.set(x as usize, y as usize, f32::from(ink.ink().get(at).copied().unwrap_or(0)) / 255.0);
                }
            }
        }
        // Pale ink is brought to full ink: the steps after this one know no page.
        let level = ink_level(&out, 0.6 * s.ink.threshold as f32, 0.1);
        out.v.iter_mut().for_each(|v| *v = (*v / level).min(1.0));
        let mut zoom = x_height / own_x;
        if (zoom - 1.0).abs() < 0.02 {
            zoom = 1.0;
        }
        let scaled = out.scaled(zoom);
        let picture = Picture::new(scaled.w as u32, scaled.h as u32, scaled.v.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect())?;
        let height = f64::from(picture.height());
        let place = |p: Point| Point::new((p.x - f64::from(left)) * zoom, height - (p.y - f64::from(top)) * zoom);
        // The sides of the picture are whole pixels, so that it is a little larger or smaller than `zoom` says: what is in its
        // middle lies where the page has it.
        let (middle, on_page) = (
            Vec2::new(f64::from(picture.width()), height) / 2.0,
            Vec2::new(f64::from(left) + f64::from(pw) / 2.0, f64::from(top) + f64::from(ph) / 2.0),
        );
        let from_page = Affine::translate(middle) * Affine::new([zoom, 0.0, 0.0, -zoom, 0.0, 0.0]) * Affine::translate(-on_page);
        Ok(Cut {
            from_page,
            anchor: place(seen.anchor),
            cut: seen.left_cut.is_some() || seen.right_cut.is_some(),
            left_cut: seen.left_cut.map(place),
            right_cut: seen.right_cut.map(place),
            type_px: own_x * zoom * TYPE_PER_X,
            picture,
        })
    }
}

impl Scan {
    fn read_again(
        &mut self,
        settings: (page::Settings, ink::Settings),
        straight: Arc<Page>,
        purpose: Purpose,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        let next = progress::part(0.0, 0.7, || read(self.picture.clone(), settings, straight, purpose, cancel))?;
        *self = Scan { called: self.called.take(), typed: std::mem::take(&mut self.typed), repairs: std::mem::take(&mut self.repairs), ..next };
        progress::part(0.7, 1.0, || self.lay_anew(purpose, cancel))
    }
}

/// Finds the lines of a page.
fn read(
    picture: Arc<Picture>,
    (page_settings, ink_settings): (page::Settings, ink::Settings),
    mut page: Arc<Page>,
    Purpose { kind, .. }: Purpose,
    cancel: &dyn Fn() -> bool,
) -> Result<Scan, Error> {
    let mut ink = progress::part(0.0, 0.3, || ink::ink(&page, kind, &ink_settings, cancel))?;
    let angle = page_settings.angle.unwrap_or(0.0);
    if ink.alone && ((page.angle - angle).abs() > 1e-6 || page.tilt != (0.0, 0.0)) {
        // Only lines of text show how far a page is turned and tilted: the slant of a letter is its own, and so are the
        // sides of an A.
        page = Arc::new(page::page(&picture, &page::Settings { angle: Some(angle), keep_tilt: true, ..page_settings }, cancel)?);
        ink = ink::ink(&page, kind, &ink_settings, cancel)?;
    }
    let stroke = stroke(&ink);
    let (mut rows, mut order) = (Vec::new(), Vec::new());
    if ink.alone {
        (rows, order) = letters_alone(&ink);
    }
    for line in if ink.alone { Vec::new() } else { lines(&ink, kind == Kind::Handwriting) } {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let row = Row::new(&ink, &line, stroke, kind == Kind::Handwriting);
        if !row.atoms.is_empty() {
            rows.push(row);
            order.push(line.block);
        }
    }
    if rows.is_empty() {
        return Err(Error::NoText);
    }
    let gaps = names::word_gaps(&rows.iter().collect::<Vec<_>>());
    let found = rows.into_iter().zip(gaps).zip(order).map(|((row, gap), block)| Lined::new(row, gap, block, ink.alone)).collect();
    Ok(Scan {
        picture,
        page_settings,
        ink_settings,
        page,
        ink: Arc::new(ink),
        called: None,
        names: Names::default(),
        found: Arc::new(found),
        typed: Vec::new(),
        repairs: Vec::new(),
        repaired: None,
        lines: Vec::new(),
    })
}

/// The letters of a page without a line of text, each a row of its own, with their places in the order of reading. Each is as high as
/// an x until it has a name.
fn letters_alone(ink: &Ink) -> (Vec<Row>, Vec<[usize; 2]>) {
    let mut all: Vec<Bits> = ink::alone(ink).iter().filter_map(|parts| Bits::of_all(ink, parts)).collect();
    // Side by side when the middle of one is within the height of the other.
    all.sort_by_key(|b| b.y + b.h / 2);
    let mut bands: Vec<Vec<Bits>> = Vec::new();
    for b in all {
        let middle = b.y + b.h / 2;
        match bands.last_mut().filter(|band| band.first().is_some_and(|f| (f.y..f.y + f.h).contains(&middle))) {
            Some(band) => band.push(b),
            None => bands.push(vec![b]),
        }
    }
    let (mut rows, mut order) = (Vec::new(), Vec::new());
    for mut band in bands {
        band.sort_by_key(|b| b.x);
        let (from, count) = (rows.len(), band.len());
        for (i, bits) in band.into_iter().enumerate() {
            let (x_height, base) = alone::size(&bits, None, crate::forms::USUAL_CAPITALS);
            rows.push(Row::alone(Baseline::level(base), x_height, Atom::made(bits, None, None)));
            order.push([from + i, from + count - 1 - i]);
        }
    }
    (rows, order)
}

/// What is kept of a text that was typed for a line; `None` without a character.
fn said_text(text: &str) -> Option<String> {
    Some(text.trim()).filter(|text| !text.is_empty()).map(|text| text.chars().take(4 * names::MOST_TYPED).collect())
}

/// The box around ink, in pixels of the page.
fn around(ink: &Ink, b: &Bits) -> Rect {
    // Rows may be slid against each other: the ends of each row count.
    let mut bounds: Option<Rect> = None;
    for (y, line) in b.v.chunks(b.w.max(1)).enumerate() {
        let (Some(from), Some(to)) = (line.iter().position(|v| *v), line.iter().rposition(|v| *v)) else { continue };
        let y = (b.y + y) as f64;
        let (p, q) = (ink.to_page((b.x + from) as f64, y), ink.to_page((b.x + to + 1) as f64, y));
        let row = Rect::new(p.x, p.y, q.x, p.y + 1.0 / ink.scale);
        bounds = Some(bounds.map_or(row, |b| b.union(row)));
    }
    bounds.unwrap_or_default()
}

/// The ink of a line that belongs to no letter, without specks.
fn left_over(ink: &Ink, l: &Lined) -> Vec<Rect> {
    let taken: BTreeSet<usize> = (0..l.named.len()).filter_map(|k| l.pieces(k)).flat_map(|(first, last)| first..=last).collect();
    let large = |a: &Atom| a.bits.w.max(a.bits.h) as f64 > SPECK * l.laid.x_height;
    l.laid.atoms.iter().enumerate().filter(|(i, a)| !taken.contains(i) && large(a)).map(|(_, a)| around(ink, &a.bits)).collect()
}

/// What belongs to a letter, on the work page: all that is nearer to its ink than to that of its neighbors, within reach.
struct Region {
    /// The top left of the area in which it lies.
    x: usize,
    y: usize,
    near: Field,
    far: Field,
    reach: f32,
}

impl Region {
    fn of(s: &Scan, l: &Lined, c: &Candidate) -> Region {
        // The ink of the letter and of all others around it.
        let atoms = l.laid.atoms.get(c.first..=c.last).unwrap_or_default();
        let reach = SOFT * l.laid.x_height;
        let pad = reach.ceil() as usize + 2;
        let x0 = atoms.iter().map(|a| a.bits.x).min().unwrap_or(0).saturating_sub(pad);
        let y0 = atoms.iter().map(|a| a.bits.y).min().unwrap_or(0).saturating_sub(pad);
        let x1 = atoms.iter().map(|a| a.bits.x + a.bits.w).max().unwrap_or(0) + pad;
        let y1 = atoms.iter().map(|a| a.bits.y + a.bits.h).max().unwrap_or(0) + pad;
        let (w, h) = (x1 - x0, y1 - y0);
        let mut mine = vec![false; w * h];
        for (x, y) in atoms.iter().flat_map(|a| a.bits.pixels()) {
            if let Some(m) = mine.get_mut((y - y0) * w + x - x0) {
                *m = true;
            }
        }
        let other: Vec<bool> = mine
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let (x, y) = (x0 + i % w.max(1), y0 + i / w.max(1));
                !m && x < s.ink.w && s.ink.labels.get(y * s.ink.w + x).is_some_and(|l| *l > 0)
            })
            .collect();
        let near = Field { w, h, v: distances(&mine, w, true) };
        let far = Field { w, h, v: distances(&other, w, true) };
        Region { x: x0, y: y0, near, far, reach: reach as f32 }
    }

    /// Whether the pixel `(i, j)` of the area belongs to the letter.
    fn has(&self, i: f64, j: f64) -> bool {
        if i < 0.0 || j < 0.0 || i >= self.near.w as f64 || j >= self.near.h as f64 {
            return false;
        }
        let (own, others) = (self.near.get(i as isize, j as isize), self.far.get(i as isize, j as isize));
        own <= self.reach && own < others
    }

    /// Closed paths around it, in pixels of the area from the bottom left. A counter without other ink belongs to the letter.
    fn outline(&self, x_height: f64, cancel: &dyn Fn() -> bool) -> Result<BezPath, Error> {
        let (w, h) = (self.near.w, self.near.h);
        let mut mask: Vec<bool> = (0..w * h).map(|i| self.has((i % w.max(1)) as f64, (i / w.max(1)) as f64)).collect();
        let mut holes = Vec::new();
        each_part(&mask, w, false, false, &mut |part| {
            let edge = part.iter().any(|i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1);
            if !edge && part.iter().all(|i| self.far.v.get(*i).is_some_and(|far| *far > 0.0)) {
                holes.extend_from_slice(part);
            }
        });
        for i in holes {
            if let Some(m) = mask.get_mut(i) {
                *m = true;
            }
        }
        let ink = mask.iter().map(|m| if *m { 255 } else { 0 }).collect();
        // One unit is a pixel.
        let size = x_height * TYPE_PER_X;
        let scale = outline::Scale { type_px: size, type_units: size, origin: Point::ZERO };
        let settings = outline::Settings { tolerance: Some(ROUGH * x_height), speck: Some(1.0), ..outline::Settings::default() };
        let traced = outline::trace(&Picture::new(w as u32, h as u32, ink)?, &scale, &settings, cancel)?;
        Ok(traced.paths.into_iter().flatten().collect())
    }
}

/// The ink in a box, given in pixels of the page, that belongs to no letter, and the pieces of
/// lines that it takes with it. Parts of the ink that lie mostly in the box come whole.
fn free_ink(s: &Scan, area: Rect) -> Option<(Bits, Vec<(usize, usize)>)> {
    let (ink, wide) = (&s.ink, s.ink.w.max(1));
    let inside = |x: usize, y: usize| area.contains(ink.to_page(x as f64 + 0.5, y as f64 + 0.5));
    // Ink of letters, and the pieces without a name that lie mostly in the box.
    let mut taken = vec![false; ink.labels.len()];
    let mut loose = Vec::new();
    for (i, l) in s.lines.iter().enumerate() {
        let named: BTreeSet<usize> = l.named.iter().filter_map(|n| l.laid.candidates.get(n.candidate)).flat_map(|c| c.first..=c.last).collect();
        for (k, a) in l.laid.atoms.iter().enumerate() {
            let count = a.bits.pixels().filter(|&(x, y)| inside(x, y)).count();
            if !named.contains(&k) && count as f64 > MOST_OF_A_PART * a.bits.pixels().count() as f64 {
                loose.push((i, k));
                continue;
            }
            for (x, y) in a.bits.pixels() {
                if let Some(t) = taken.get_mut(y * wide + x) {
                    *t = true;
                }
            }
        }
    }
    // For each part of the ink its free pixels, in the box and in all.
    let free = || ink.labels.iter().zip(&taken).enumerate().filter(|(_, (l, t))| **l > 0 && !**t).map(|(i, (l, _))| (*l, i % wide, i / wide));
    let mut counts: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (l, ..) in free().filter(|&(_, x, y)| inside(x, y)) {
        counts.entry(l).or_default().0 += 1;
    }
    for (l, ..) in free() {
        if let Some(c) = counts.get_mut(&l) {
            c.1 += 1;
        }
    }
    let dot = (ink.smallest_dot * ink.scale).powi(2) * std::f64::consts::FRAC_PI_4;
    let largest = counts.values().map(|c| c.0).max()?;
    counts.retain(|_, c| c.0 as f64 >= dot || c.0 == largest);
    let whole = |l: u32| counts.get(&l).map(|c| c.0 as f64 > MOST_OF_A_PART * c.1 as f64);
    let pixels: Vec<(usize, usize)> = free().filter(|&(l, x, y)| whole(l).is_some_and(|w| w || inside(x, y))).map(|(_, x, y)| (x, y)).collect();
    Some((Bits::from_pixels(&pixels)?, loose))
}

/// Whether most of some texts run to the left.
fn most_leftward<'a>(texts: impl Iterator<Item = &'a str>) -> bool {
    let votes: Vec<bool> = texts.filter(|t| t.chars().any(char::is_alphabetic)).map(names::reads_leftward).collect();
    2 * votes.iter().filter(|v| **v).count() > votes.len()
}

/// `bounds`, measured in the ink of a small picture, on the page itself: a letter that stands alone is many times larger there.
fn measured(ink: &Ink, page: &Picture, bounds: Rect) -> Rect {
    let near = bounds.inset(1.0 / ink.scale);
    let end = |at: f64, most: u32| at.ceil().clamp(0.0, f64::from(most)) as u32;
    let (left, right) = (end(near.x0 - 1.0, page.width()), end(near.x1, page.width()));
    let mut all: Option<Rect> = None;
    for y in end(near.y0 - 1.0, page.height())..end(near.y1, page.height()) {
        let from = y as usize * page.width() as usize;
        let Some(row) = page.ink().get(from + left as usize..from + right as usize) else { continue };
        let dark = |v: &u8| f64::from(*v) / 255.0 > ink.threshold;
        let (Some(first), Some(last)) = (row.iter().position(dark), row.iter().rposition(dark)) else { continue };
        let x = |i: usize| f64::from(left) + i as f64;
        let line = Rect::new(x(first), f64::from(y), x(last + 1), f64::from(y) + 1.0);
        all = Some(all.map_or(line, |all| all.union(line)));
    }
    all.unwrap_or(bounds)
}

/// The letters of a line as others see them.
fn letters(ink: &Ink, page: &Picture, l: &Lined, names: &Names) -> Vec<Letter> {
    let row = &l.laid;
    // The pieces of the last two letters: the one before may reach over the last.
    let mut before: [&[Atom]; 2] = [&[], &[]];
    l.named
        .iter()
        .filter_map(|n| {
            let c = row.candidates.get(n.candidate)?;
            let atoms = row.atoms.get(c.first..=c.last)?;
            let bounds = atoms.iter().map(|a| around(ink, &a.bits)).reduce(|a, b| a.union(b));
            let bounds = if l.alone { measured(ink, page, bounds?) } else { bounds? };
            let foot = atoms.first().and_then(|a| a.foot).unwrap_or_else(|| row.base.at((c.x0 + c.x1) / 2.0));
            let base = ink.to_page(0.0, foot).y;
            let cut = |i: usize| row.atoms.get(i).and_then(|a| a.cut).map(|(x, y)| ink.to_page(x, y));
            let left: Vec<&Bits> = before.iter().flat_map(|b| b.iter()).map(|a| &a.bits).collect();
            let own: Vec<&Bits> = atoms.iter().map(|a| &a.bits).collect();
            let space = !left.is_empty() && n.space.unwrap_or_else(|| row.gap(&left, &own) > l.word_gap);
            before = [before[1], atoms];
            Some(Letter {
                name: if n.name == u32::MAX { String::new() } else { names.text(n.name).to_string() },
                doubt: n.doubt,
                stuck: n.stuck,
                bounds,
                anchor: Point::new((bounds.x0 + bounds.x1) / 2.0, base),
                left_cut: cut(c.first),
                right_cut: cut(c.last + 1),
                space,
            })
        })
        .collect()
}

/// Letters from left to right as text in the order of reading.
fn text_of(letters: &[Letter]) -> String {
    let line: String = letters
        .iter()
        .map(|l| {
            // A ligature as its characters stand from left to right.
            let name: String = names::typed(&l.name).into_iter().map(|t| t.text).collect();
            let name = if name.is_empty() { UNKNOWN } else { &name };
            if l.space { format!(" {name}") } else { name.to_string() }
        })
        .collect();
    // The order from left to right is its own reverse.
    if names::reads_leftward(&line) {
        names::typed(&line).iter().map(|t| if t.space() { format!(" {}", t.text) } else { t.text.clone() }).collect()
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GO_ON: &dyn Fn() -> bool = &|| false;

    /// Letters of straight strokes on a grid of 4 by 8 units, the x-height 4 and the ascenders 7,
    /// each as boxes from the foot up.
    fn strokes(c: char) -> Vec<(f64, f64, f64, f64)> {
        match c {
            'n' => vec![(0.0, 0.0, 1.0, 4.0), (3.0, 0.0, 4.0, 4.0), (0.0, 3.0, 4.0, 4.0)],
            'u' => vec![(0.0, 0.0, 1.0, 4.0), (3.0, 0.0, 4.0, 4.0), (0.0, 0.0, 4.0, 1.0)],
            'o' => vec![(0.0, 0.0, 1.0, 4.0), (3.0, 0.0, 4.0, 4.0), (0.0, 0.0, 4.0, 1.0), (0.0, 3.0, 4.0, 4.0)],
            'c' => vec![(0.0, 0.0, 1.0, 4.0), (0.0, 0.0, 3.5, 1.0), (0.0, 3.0, 3.5, 4.0)],
            'z' => vec![(0.0, 0.0, 3.5, 1.0), (0.0, 3.0, 3.5, 4.0), (1.3, 0.0, 2.3, 4.0)],
            'h' => vec![(0.0, 0.0, 1.0, 7.0), (3.0, 0.0, 4.0, 4.0), (0.0, 3.0, 4.0, 4.0)],
            'd' => vec![(3.0, 0.0, 4.0, 7.0), (0.0, 0.0, 1.0, 4.0), (0.0, 0.0, 4.0, 1.0), (0.0, 3.0, 4.0, 4.0)],
            'l' => vec![(0.0, 0.0, 1.0, 7.0)],
            'p' => vec![(0.0, -3.0, 1.0, 4.0), (3.0, 0.0, 4.0, 4.0), (0.0, 0.0, 4.0, 1.0), (0.0, 3.0, 4.0, 4.0)],
            _ => Vec::new(),
        }
    }

    const LINES: [&str; 6] =
        ["ould no nun pod", "zoo colon hold un", "pond lunch cold", "no hound could plunch", "cloud zolph undu", "hold on no cold pool"];

    fn page() -> Picture {
        page_with(&[])
    }

    /// The lines turned by 1.5 degrees, on paper that darkens to one side. The letters `touching`, by line and character, touch the next.
    fn page_with(touching: &[(usize, usize)]) -> Picture {
        const UNIT: f64 = 7.0;
        let (w, h) = (900usize, 640usize);
        let mut boxes = Vec::new();
        for (row, line) in LINES.iter().enumerate() {
            let (mut x, base) = (60.0, 100.0 + 90.0 * row as f64);
            for (k, c) in line.chars().enumerate() {
                let own = strokes(c);
                let wide = own.iter().map(|b| b.2).fold(0.0, f64::max);
                boxes.extend(own.into_iter().map(|b| (x + b.0 * UNIT, base - b.3 * UNIT, x + b.2 * UNIT, base - b.1 * UNIT)));
                let gap = if touching.contains(&(row, k)) { 0.0 } else { 1.0 };
                x += if wide == 0.0 { 3.0 * UNIT } else { (wide + gap) * UNIT };
            }
        }
        let (sin, cos) = 1.5f64.to_radians().sin_cos();
        let ink = (0..w * h).map(|i| {
            let (x, y) = ((i % w) as f64 - 450.0, (i / w) as f64 - 320.0);
            let (u, v) = (x * cos + y * sin + 450.0, y * cos - x * sin + 320.0);
            let inked = boxes.iter().any(|b| (b.0..b.2).contains(&u) && (b.1..b.3).contains(&v));
            (if inked { 210 } else { 20 }) + (i % w / 30) as u8
        });
        Picture::new(w as u32, h as u32, ink.collect()).unwrap()
    }

    fn read(picture: Picture) -> Reading {
        let mut r = Reading::new(Kind::Print);
        r.add(picture, Default::default(), Default::default(), GO_ON).unwrap();
        r
    }

    fn texts(r: &Reading) -> Vec<String> {
        r.lines(0).iter().map(|l| l.text.clone()).collect()
    }

    fn names(r: &Reading, line: usize) -> Vec<String> {
        r.lines(0)[line].letters.iter().map(|l| l.name.clone()).collect()
    }

    /// Every letter with its box.
    fn letters_of(r: &Reading) -> Vec<(String, Rect, bool)> {
        r.lines(0).iter().flat_map(|l| l.letters.iter().map(|l| (l.name.clone(), l.bounds, l.stuck)).collect::<Vec<_>>()).collect()
    }

    /// The place of a letter in the scan.
    fn place(r: &Reading, line: usize, name: &str) -> Point {
        let at = r.lines(0)[line].letters.iter().find(|l| l.name == name).unwrap().bounds.center();
        r.page(0).unwrap().to_scan(at)
    }

    /// The page opened again with what was done on it.
    fn again(r: &Reading, picture: Picture) -> Reading {
        let mut out = Reading::new(r.kind());
        let (page, ink) = r.settings(0).unwrap();
        out.add(picture, page, ink, GO_ON).unwrap();
        let said = |(k, line): (usize, &Line)| Some(Said { at: r.middle(0, k)?, text: line.typed.clone()?, joined: line.joined.clone() });
        let said = r.lines(0).iter().enumerate().filter_map(said).collect();
        out.restore(0, &Before { said, repairs: r.repairs(0).to_vec() }, GO_ON).unwrap();
        out
    }

    /// If this breaks, text pasted without line breaks gives letters the names of letters in other lines.
    #[test]
    fn running_text_finds_its_lines() {
        let typed = |r: &Reading| r.lines(0).iter().map(|l| l.typed.clone().unwrap_or_default()).collect::<Vec<_>>();
        let text = LINES.join(" ");
        for text in [text.clone(), format!("{text} and what the book says on the next pages of it")] {
            let mut r = read(page());
            r.paste(0, &text, GO_ON).unwrap();
            assert_eq!(typed(&r), LINES, "{text}");
        }
    }

    /// If this breaks, the scan behind a letter lies beside its outline, or shows a piece of the next letter.
    #[test]
    fn the_scan_lies_where_the_drawing_has_its_ink() {
        let picture = page();
        let pixels = picture.ink.iter().flat_map(|ink| [255 - ink, 255 - ink, 255 - ink, 255]).collect();
        let scan = adjust::Scan::new(picture.width, picture.height, pixels).unwrap();
        for kind in [Kind::Print, Kind::Handwriting] {
            let mut r = Reading::new(kind);
            r.add(picture.clone(), Default::default(), Default::default(), GO_ON).unwrap();
            r.paste(0, &LINES.join("\n"), GO_ON).unwrap();
            let print = kind == Kind::Print;
            for name in ["n", "d", "p"] {
                let examples = if print { Vec::new() } else { r.examples()[name][..1].to_vec() };
                let choice = crate::drawn::Choice { name: name.into(), average: print, examples };
                let drawn = crate::drawn::draw(&r, &choice, None, &[1.0], GO_ON).unwrap().remove(0);
                let (w, h) = (drawn.picture.width, drawn.picture.height);
                let behind = drawn.behind.unwrap();
                let back = behind.place.inverse();
                let area = Rect::from_points(back * Point::new(0.0, 0.0), back * Point::new(f64::from(w), f64::from(h)));
                let mut part = scan.part(&r.steps(0), behind.pivot, area, (w, h), &|| false).unwrap();
                let mut lines: Vec<Vec<Point>> = Vec::new();
                glyphcraft_geom::flatten(back * behind.mask, 0.1, |el| match el {
                    glyphcraft_geom::PathEl::MoveTo(p) => lines.push(vec![p]),
                    glyphcraft_geom::PathEl::LineTo(p) => lines.last_mut().unwrap().push(p),
                    _ => {}
                });
                part.cut(&lines, GO_ON).unwrap();
                let shown = part.ink().unwrap();
                let apart: f64 = shown.ink.iter().zip(&drawn.picture.ink).map(|(a, b)| f64::from(a.abs_diff(*b))).sum();
                let apart = apart / drawn.picture.ink.iter().map(|ink| f64::from(*ink)).sum::<f64>();
                // A stroke is 7 pixels wide: one pixel beside it is more than a quarter.
                assert!(apart < 0.18, "{kind:?} {name}: {apart}");
            }
        }
    }

    /// If this breaks, a page that is opened again offers other glyphs than those that were added from it, or what somebody did on it is lost.
    #[test]
    fn a_page_goes_by_its_text_and_its_repairs_alone() {
        let mut r = read(page());
        assert!(letters_of(&r).is_empty() && r.lines(0).len() == LINES.len(), "a line without text has no letters");
        for k in [4, 1, 0, 3, 2] {
            assert_eq!(r.type_line(0, k, Some(LINES[k]), GO_ON), Ok(k));
        }
        assert_eq!(texts(&r)[..5], LINES[..5]);
        assert!(r.lines(0)[5].letters.is_empty());
        let mut pasted = read(page());
        pasted.paste(0, &LINES[..5].join("\n"), GO_ON).unwrap();
        assert_eq!(letters_of(&pasted), letters_of(&r), "the order of typing says nothing");

        // A letter named by hand stays named after a new text, angle and threshold.
        let at = place(&r, 4, "c");
        assert_eq!(r.repair(0, Repair { at, change: Change::Name("K".into()) }, GO_ON), Ok(true));
        // Ink without a letter gets one by a box, in a typed line and in one that is not.
        let b = r.lines(0)[1].letters[0].bounds.inset(4.0);
        let [from, to] = [b.origin(), Point::new(b.x1, b.y1)].map(|p| r.page(0).unwrap().to_scan(p));
        assert_eq!(r.repair(0, Repair { at: from, change: Change::Add(to, None) }, GO_ON), Ok(false), "it has a letter");
        let at = place(&r, 1, "z");
        for change in [Change::NotALetter, Change::Add(to, Some("Q".into()))] {
            let at = if change == Change::NotALetter { at } else { from };
            assert_eq!(r.repair(0, Repair { at, change }, GO_ON), Ok(true));
        }
        r.type_line(0, 4, Some("cloud zolph undd"), GO_ON).unwrap();
        let (page_was, ink) = r.settings(0).unwrap();
        let angle = r.page(0).unwrap().angle - 0.3;
        r.set(0, page::Settings { angle: Some(angle), ..page_was }, ink::Settings { threshold: Some(0.5), ..ink }, GO_ON).unwrap();
        assert_eq!(r.lines(0)[1].typed.as_deref(), Some(LINES[1]));
        assert_eq!([&texts(&r)[1], &texts(&r)[4]], ["Qoo colon hold un", "Kloud zolph undd"]);
        assert_eq!(r.repairs(0).len(), 3);
        assert_eq!(letters_of(&again(&r, page())), letters_of(&r));

        // Running text finds its lines, and the pieces cut out are the letters.
        r.paste(0, &LINES.join(" "), GO_ON).unwrap();
        assert_eq!(r.lines(0).iter().map(|l| l.typed.clone().unwrap_or_default()).collect::<Vec<_>>(), LINES);
        let cut = r.cut((0, 2, 0), 40.0).unwrap();
        assert!((cut.anchor.y - 0.75 * 40.0).abs() < 14.0 && (cut.type_px - 60.0).abs() < 4.0, "{:?} {}", cut.anchor, cut.type_px);
    }

    /// If this breaks, two letters become one glyph, or a glyph is half a letter.
    #[test]
    fn letters_that_touch_are_cut_or_shown() {
        // `un`, `lu` and `ch`: a ligature.
        let picture = || page_with(&[(0, 9), (3, 16), (3, 19)]);
        let mut r = read(picture());
        r.paste(0, &LINES.join("\n"), GO_ON).unwrap();
        assert_eq!(texts(&r), LINES);
        assert_eq!(names(&r, 0).concat(), "ouldnonunpod");
        assert!(names(&r, 3).contains(&"ch".to_string()), "{:?}", names(&r, 3));
        assert!(r.lines(0).iter().all(|l| l.left.is_empty() && l.missing.is_empty() && l.letters.iter().all(|l| !l.is_open())));
        assert_eq!(letters_of(&again(&r, picture())), letters_of(&r));

        // Joined by hand they stay one letter, and so after the page is opened again.
        let at = place(&r, 0, "u");
        assert_eq!(r.repair(0, Repair { at, change: Change::JoinNext }, GO_ON), Ok(true));
        assert!(names(&r, 0).contains(&"ul".to_string()), "{:?}", names(&r, 0));
        assert_eq!(letters_of(&again(&r, picture())), letters_of(&r));
        assert_eq!(r.repair(0, Repair { at: place(&r, 0, "ul"), change: Change::Split(None) }, GO_ON), Ok(true));
        assert_eq!(names(&r, 0).concat(), "ouldnonunpod");

        // Where no cut gives both letters, both stay together, and nothing takes them for an example.
        r.type_line(0, 0, Some("ould no nhh pod"), GO_ON).unwrap();
        assert!(r.lines(0)[0].letters.iter().any(|l| l.stuck), "{:?}", names(&r, 0));
        assert!(r.examples().keys().all(|name| !name.contains("hh")));
    }

    /// If this breaks, a page from before has other glyphs when it is opened.
    #[test]
    fn letters_known_from_before_are_held() {
        let mut r = read(page());
        let said = |r: &Reading, k: usize, joined| Said { at: r.middle(0, k).unwrap(), text: LINES[k].into(), joined };
        let joined = |r: &Reading, k: usize| r.lines(0)[k].joined.clone();
        // `no` and `co` were one letter each; `ch` was two.
        let said = [(0, vec![(4, 2)]), (1, vec![(3, 2)]), (2, vec![])].map(|(k, joined)| said(&r, k, Some(joined)));
        r.restore(0, &Before { said: said.to_vec(), repairs: Vec::new() }, GO_ON).unwrap();
        assert_eq!([0, 1, 2, 3].map(|k| joined(&r, k)), [Some(vec![(4, 2)]), Some(vec![(3, 2)]), Some(vec![]), None]);
        assert_eq!([&names(&r, 0)[4], &names(&r, 1)[3]], ["no", "co"]);
        assert_eq!(texts(&r)[..3], LINES[..3]);

        // A new angle and a change of another letter leave them; a change of its own letters does not hold them.
        let (page, ink) = r.settings(0).unwrap();
        r.set(0, page::Settings { angle: Some(r.page(0).unwrap().angle - 0.3), ..page }, ink, GO_ON).unwrap();
        for (name, change, left) in
            [("z", Change::NotALetter, vec![(3, 2)]), ("h", Change::JoinNext, vec![(3, 2), (8, 2)]), ("co", Change::Split(None), vec![(8, 2)])]
        {
            let at = place(&r, 1, name);
            assert_eq!(r.repair(0, Repair { at, change }, GO_ON), Ok(true));
            assert_eq!(joined(&r, 1), Some(left), "after {name}");
        }
        let held = letters_of(&r);
        assert_eq!(letters_of(&again(&r, self::page())), held);
        // A line that is typed anew is found anew.
        r.type_line(0, 0, Some(LINES[0]), GO_ON).unwrap();
        assert_eq!(joined(&r, 0), None);
    }

    /// A letter on a page of its own has the size that goes with its name.
    #[test]
    fn a_letter_alone_is_the_same_letter_again() {
        const UNIT: f64 = 50.0;
        let boxes = strokes('h');
        let ink = (0..600 * 600).map(|i| {
            let (x, y) = ((f64::from(i % 600) - 200.0) / UNIT, (475.0 - f64::from(i / 600)) / UNIT);
            if boxes.iter().any(|b| (b.0..b.2).contains(&x) && (b.1..b.3).contains(&y)) { 230 } else { 20 }
        });
        let picture = Picture::new(600, 600, ink.collect()).unwrap();
        let now = |r: &Reading| r.lines(0).iter().map(|l| (l.text.clone(), l.typed.clone(), l.x_height.round())).collect::<Vec<_>>();
        let mut typed = read(picture.clone());
        assert_eq!(typed.lines(0)[0].letters.len(), 0);
        typed.type_line(0, 0, Some("h"), GO_ON).unwrap();
        let mut r = Reading::new(Kind::Print);
        r.add_called(picture.clone(), Some("h"), Default::default(), Default::default(), GO_ON).unwrap();
        let first = now(&r);
        assert_eq!(now(&typed), first);
        assert!(matches!(&first[..], [(name, Some(_), size)] if name == "h" && (200.0..280.0).contains(size)), "{first:?}");
        let b = r.lines(0)[0].letters[0].bounds;
        let [from, at, to] = [b.origin(), b.center(), Point::new(b.x1, b.y1)].map(|p| r.page(0).unwrap().to_scan(p));
        assert_eq!(r.repair(0, Repair { at, change: Change::NotALetter }, GO_ON), Ok(true));
        assert_eq!(r.repair(0, Repair { at: from, change: Change::Add(to, Some("h".into())) }, GO_ON), Ok(true));
        let size = |r: &Reading| r.lines(0).iter().filter(|l| l.text == "h").map(|l| l.x_height.round()).collect::<Vec<_>>();
        assert_eq!(size(&r), [first[0].2]);
        // The name of its file can be typed over.
        typed.type_line(0, 0, Some("l"), GO_ON).unwrap();
        assert_eq!(texts(&typed), ["l"]);
    }

    #[test]
    fn damaged_and_huge_pages_give_an_error() {
        assert_eq!(Picture::new(1 << 20, 1 << 20, Vec::new()), Err(Error::TooLarge));
        let noise = |i: u32| (i.wrapping_mul(0x9e37_79b1) >> 13) as u8;
        type Ink<'a> = &'a dyn Fn(u32) -> u8;
        let pages: [(u32, u32, Ink); 6] =
            [(1, 1, &|_| 255), (3000, 1, &noise), (1, 3000, &noise), (600, 600, &|_| 0), (600, 600, &|_| 255), (600, 600, &noise)];
        for (w, h, ink) in pages {
            let mut r = Reading::new(Kind::Print);
            let picture = Picture::new(w, h, (0..w * h).map(ink).collect()).unwrap();
            let done = r.add(picture, Default::default(), Default::default(), GO_ON);
            assert!(done.is_ok() == (r.scans() == 1), "{w} x {h}");
            // Nothing here may panic, with or without a page.
            r.type_line(0, 0, Some("no line is here"), GO_ON).unwrap();
            r.repair(0, Repair { at: Point::new(f64::NAN, -1e9), change: Change::Split(None) }, GO_ON).unwrap();
            assert!(r.cut((0, 9, 9), 30.0).is_err());
        }
        let mut r = Reading::new(Kind::Print);
        let odd = page::Settings { angle: Some(f64::NAN), ..Default::default() };
        assert!(r.add(page(), odd, Default::default(), GO_ON).is_err());
        assert_eq!(r.add(page(), Default::default(), Default::default(), &|| true), Err(Error::Cancelled));
        assert_eq!(r.scans(), 0);
    }
}
