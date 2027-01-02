//! Several pages read together: the letters found and named, what the person typed and repaired,
//! and what the app learned from it. A change recalculates only what depends on it:
//!
//! | Changed | Recalculated |
//! |---|---|
//! | angle, tilt | the page and everything after it; typed lines and repairs are kept |
//! | threshold, smallest dot | the ink and everything after it; the same |
//! | a typed line | that line; names learned from it on the lines that are not typed |
//! | a repaired letter | its line |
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
pub use crate::names::Joins;
use crate::names::{self, Alone, Known, Laid, Model, Named, Names, Runs, Sample, Shape, Slot};
use crate::page::{self, Page};
use crate::raster::{Field, distances, each_part};
use crate::{Error, Kind, Picture, outline, progress};

/// From this doubt on a letter is shown as doubtful.
pub const DOUBTFUL: f64 = 0.5;
/// Most pages of a reading.
pub const MOST_SCANS: usize = 200;
/// Most letters of fonts to compare with.
const MOST_SHAPES: usize = 20_000;
/// The height of the capitals, in x-heights, that sizes for the outline go by.
pub const TYPE_PER_X: f64 = 1.5;
/// A letter more doubtful than this teaches nothing.
const TEACHES: f64 = 0.9;
/// Rounds in which pasted text is laid over the page and its shapes learned.
const ROUNDS: usize = 6;
/// Up to this many typed lines a new one lays the others again too.
const FEW_LINES: usize = 4;
/// How unlike a part of a piece may be to the same letter elsewhere for a cut by the text of a model.
const ALIKE: f64 = 0.12;
/// Ink smaller than this, in x-heights, is no letter that was forgotten.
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
    /// The character, or the characters of a ligature; empty when nothing is like it.
    pub name: String,
    /// From 0 to 1; see [`DOUBTFUL`].
    pub doubt: f64,
    pub bounds: Rect,
    /// The middle of its width on the baseline.
    pub anchor: Point,
    /// Where it was cut from the letter on its left and on its right: the middle of the stroke.
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
    /// A space on its left.
    pub space: bool,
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
    /// In pixels of the page.
    pub x_height: f64,
    /// The letters in the order of reading, with spaces.
    pub text: String,
    /// The letters of more than one character, such as ligatures: the first character and how many, among those of the text from
    /// left to right, without spaces.
    pub joined: Vec<(usize, usize)>,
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
    /// What was typed for lines.
    pub typed: Vec<Said>,
    /// What the lines that are not typed were read as.
    pub read: Vec<Said>,
    /// In the order they were made.
    pub repairs: Vec<Repair>,
    /// A place in a letter, and the name it had.
    pub names: Vec<(Point, String)>,
}

/// A line of [`Before`].
#[derive(Clone, Debug)]
pub struct Said {
    /// A place in it, as [`Reading::middle`] gives it.
    pub at: Point,
    pub text: String,
    /// As [`Line::joined`].
    pub joined: Vec<(usize, usize)>,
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

#[derive(Clone)]
struct Lined {
    row: Arc<Row>,
    /// For each candidate the likeliest names by the fonts.
    fonts: Arc<Vec<Vec<(u32, f64)>>>,
    /// For each learned name the cost of each candidate.
    learned: BTreeMap<u32, Arc<Vec<f64>>>,
    typed: Option<String>,
    /// Which characters of `typed` are one letter, where that is known from before.
    runs: Option<Runs>,
    /// The text is of a model: pieces are cut only where both parts look like their letters elsewhere.
    by_model: bool,
    /// What the model says of each character, see [`names::typed_seen`].
    seen: Vec<(f64, f64)>,
    named: Vec<Named>,
    missing: Vec<String>,
    letters: Arc<Vec<Letter>>,
    /// The gap, in x-heights, from which on there is a space.
    word_gap: f64,
    /// The place of its block of text in the order of reading, to the right and to the left.
    block: [usize; 2],
    /// One letter that belongs to no line of text: its size goes by its name.
    alone: bool,
}

impl Lined {
    fn new(row: Row, word_gap: f64, block: [usize; 2]) -> Self {
        Lined {
            row: Arc::new(row),
            fonts: Arc::default(),
            learned: BTreeMap::new(),
            typed: None,
            runs: None,
            by_model: false,
            seen: Vec::new(),
            named: Vec::new(),
            missing: Vec::new(),
            letters: Arc::default(),
            word_gap,
            block,
            alone: false,
        }
    }

    /// How far a place is from the middle of the small letters, in pixels; beside its ends counts, too.
    fn away(&self, x: f64, y: f64) -> f64 {
        (self.row.base.at(x) - 0.5 * self.row.x_height - y).abs().hypot(self.row.beside(x))
    }

    fn joined(&self) -> Vec<(usize, usize)> {
        let mut next = 0;
        let read = self.letters.iter().map(|letter| {
            let (at, count) = (next, names::typed(&letter.name).len().max(1));
            next += count;
            (at, count)
        });
        let all: Vec<_> = if self.typed.is_some() { self.named.iter().filter_map(|n| n.chars).collect() } else { read.collect() };
        all.into_iter().filter(|(_, count)| *count > 1).collect()
    }

    /// The characters of these letters, and those without ink, can be other letters now.
    fn open(&mut self, letters: &[usize]) {
        let (Some(runs), Some(text)) = (&mut self.runs, &self.typed) else { return };
        let of = |n: &Named| n.chars.map_or(0..0, |(at, count)| at..at + count);
        let taken: BTreeSet<usize> = self.named.iter().flat_map(of).collect();
        runs.open((0..names::typed(text).len()).filter(|i| !taken.contains(i)));
        runs.open(letters.iter().filter_map(|k| self.named.get(*k)).flat_map(of));
    }
}

/// A line for [`Reading::say_lines`].
#[derive(Clone, Debug, Default)]
pub struct SaidLine {
    pub text: String,
    pub by_model: bool,
    /// For each character that is no space its place on the scan and how sure it is, from 0 to 1; empty where nothing is known.
    pub seen: Vec<(Point, f64)>,
}

/// A piece that was cut.
#[derive(Clone, Debug)]
pub struct CutApart {
    pub line: usize,
    /// The letter on the left of the cut, and those on its right.
    pub letters: [String; 2],
    /// How unlike both sides are to their letters elsewhere, where that is known.
    pub unlike: [Option<f64>; 2],
    /// Before the cut, in pixels of the straight page.
    pub bounds: Rect,
}

#[derive(Clone)]
struct Scan {
    picture: Arc<Picture>,
    page_settings: page::Settings,
    ink_settings: ink::Settings,
    page: Arc<Page>,
    ink: Arc<Ink>,
    fonts: Vec<u16>,
    /// How little the page is like the nearest of them.
    unlike: f64,
    /// What the file is called after, if that is a letter: the name of the only letter on the page.
    called: Option<u32>,
    /// Lines in the order of reading.
    lines: Vec<Lined>,
    repairs: Vec<Repair>,
    cut_apart: Vec<CutApart>,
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
                let c = l.row.candidates.get(n.candidate)?;
                let of = |b: &Bits| Rect::new(b.x as f64, b.y as f64, b.right(), (b.y + b.h) as f64);
                Some((i, k, l.row.atoms.get(c.first..=c.last)?.iter().map(|a| of(&a.bits)).reduce(|a, b| a.union(b))?))
            })
        })
    }
}

/// Of a page to read: its settings, and the letter the file is called after.
struct Wanted {
    page: page::Settings,
    ink: ink::Settings,
    called: Option<u32>,
}

#[derive(Clone)]
pub struct Reading {
    kind: Kind,
    joins: Joins,
    /// The height of the capitals of the font the letters are for, in x-heights.
    capitals: f64,
    names: Names,
    shapes: Arc<Vec<Shape>>,
    models: BTreeMap<u32, Model>,
    scans: Vec<Scan>,
}

impl Default for Reading {
    fn default() -> Self {
        Reading::new(Kind::default())
    }
}

impl Reading {
    pub fn new(kind: Kind) -> Self {
        Reading {
            kind,
            joins: Joins::default(),
            capitals: crate::forms::USUAL_CAPITALS,
            names: Names::default(),
            shapes: Arc::default(),
            models: BTreeMap::new(),
            scans: Vec::new(),
        }
    }

    pub fn set_joins(&mut self, joins: Joins) {
        self.joins = joins;
    }

    /// Whether the ink of a page is of joined writing, known before any letter has a name.
    pub fn has_joined_ink(&self, scan: usize) -> bool {
        self.scans.get(scan).is_some_and(|s| s.ink.joined)
    }

    /// The pieces of a page that were cut because they held several letters.
    pub fn cut_apart(&self, scan: usize) -> &[CutApart] {
        self.scans.get(scan).map_or(&[], |s| &s.cut_apart)
    }

    /// The x-height and the height of the capitals of the font the letters are for: letters that stand alone on a page get
    /// their size by them. Set before the first page.
    pub fn for_font(&mut self, x_height: f64, capitals: f64) {
        let ratio = capitals / x_height;
        if x_height > 0.0 && (1.0..4.0).contains(&ratio) {
            self.capitals = ratio;
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Letters of a font to compare the pages with, each with the characters it stands for, or as [`crate::forms`] names a
    /// small capital and an old-style figure.
    /// `x_height` is the height of [`crate::scripts::Script::measure`] in the units of the paths.
    /// Fonts are added before the first page. Returns how many letters were taken.
    pub fn compare_with<'a>(&mut self, font: u16, x_height: f64, letters: impl IntoIterator<Item = (&'a str, Vec<BezPath>)>) -> usize {
        let shapes = Arc::make_mut(&mut self.shapes);
        let before = shapes.len();
        for (name, paths) in letters {
            if shapes.len() >= MOST_SHAPES {
                break;
            }
            let (text, form) = crate::forms::parted(name);
            let name = names::plain(text);
            if form == crate::forms::SMALL_CAPITAL {
                if let Some((look, width)) = names::drawn(&paths, x_height) {
                    let name = names::small_capital(&name);
                    shapes.push(Shape { name: self.names.number(&name), font, look, width, reach: names::reach(&paths, x_height), made: false });
                }
                continue;
            }
            let small = if form.is_empty() { names::small_forms(&name, &paths, x_height) } else { Vec::new() };
            for (i, (name, paths)) in std::iter::once((name, paths)).chain(small).enumerate() {
                if let Some((look, width)) = names::drawn(&paths, x_height) {
                    shapes.push(Shape { name: self.names.number(&name), font, look, width, reach: names::reach(&paths, x_height), made: i > 0 });
                }
            }
        }
        shapes.len() - before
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
        Some(self.names.text(self.scans.get(scan)?.called?))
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
        let (picture, called) = (Arc::new(picture), called.and_then(|name| self.names.given(name)));
        let read = |page: page::Settings| {
            let straight = Arc::new(progress::part(0.0, 0.3, || page::page(&picture, &page, cancel))?);
            progress::part(0.3, 0.95, || self.read(Arc::clone(&picture), Wanted { page, ink, called }, straight, cancel))
        };
        let invert = page.invert.unwrap_or_else(|| page::is_light_on_dark(&picture));
        let scan = read(page::Settings { invert: Some(invert), ..page })?;
        self.scans.push(scan);
        let n = self.scans.len() - 1;
        self.name_again(n, None);
        Ok(n)
    }

    pub fn remove(&mut self, scan: usize) {
        if scan < self.scans.len() {
            self.scans.remove(scan);
            self.learn_all(1);
            self.name_all_again();
        }
    }

    /// Sets what a page is read with. On an error nothing changes.
    pub fn set(&mut self, scan: usize, page: page::Settings, ink: ink::Settings, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        let Some(old) = self.scans.get(scan) else { return Ok(()) };
        if (old.page_settings, old.ink_settings) == (page, ink) {
            return Ok(());
        }
        // The angle of a page of single letters wasn't looked for.
        let straight = if old.page_settings == page && !old.ink.alone {
            old.page.clone()
        } else {
            Arc::new(progress::part(0.0, 0.3, || page::page(&old.picture, &page, cancel))?)
        };
        let mut next = self.clone();
        progress::part(0.3, 1.0, || next.read_again(scan, page, ink, straight, cancel))?;
        *self = next;
        Ok(())
    }

    /// Print or handwriting, for all pages. On an error nothing changes.
    pub fn set_kind(&mut self, kind: Kind, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        if kind == self.kind {
            return Ok(());
        }
        let mut next = self.clone();
        next.kind = kind;
        for i in 0..next.scans.len() {
            let Some(s) = next.scans.get(i) else { break };
            let (page, ink, straight) = (s.page_settings, s.ink_settings, s.page.clone());
            let all = next.scans.len() as f64;
            progress::part(i as f64 / all, (i + 1) as f64 / all, || next.read_again(i, page, ink, straight, cancel))?;
        }
        *self = next;
        Ok(())
    }

    fn read_again(
        &mut self,
        scan: usize,
        page: page::Settings,
        ink: ink::Settings,
        straight: Arc<Page>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        let Some(old) = self.scans.get(scan) else { return Ok(()) };
        let mut next = self.read(old.picture.clone(), Wanted { page, ink, called: old.called }, straight, cancel)?;
        // Typed lines go to the line that now runs through their middle.
        let mut runs = Vec::new();
        for line in &old.lines {
            let Some(text) = &line.typed else { continue };
            let Some(middle) = line.letters.get(line.letters.len() / 2) else { continue };
            let at = old.page.to_scan(middle.anchor);
            runs.extend(line.runs.clone().map(|runs| (at, runs)));
            let (x, y) = next.ink.from_page(next.page.from_scan(at));
            let away = |l: &Lined| l.away(x, y - 0.5 * l.row.x_height);
            let near = next.lines.iter_mut().min_by(|a, b| away(a).total_cmp(&away(b)));
            if let Some(l) = near.filter(|l| away(l) < SAME_LINE * l.row.x_height && l.typed.is_none()) {
                l.typed = Some(text.clone());
            }
        }
        let typed = next.lines.iter().filter_map(|l| l.typed.as_deref());
        if let Some(leftward) = most_leftward(typed) {
            next.order(leftward);
        }
        let repairs = old.repairs.clone();
        if let Some(s) = self.scans.get_mut(scan) {
            *s = next;
        }
        self.name_again(scan, None);
        // A repair needs the letters of its line.
        for at in self.typed_lines().into_iter().filter(|t| t.0 == scan) {
            self.lay(at, false);
        }
        for r in repairs {
            // One that finds no ink now is kept for the next change of the settings.
            if !self.repair(scan, r.clone())
                && let Some(s) = self.scans.get_mut(scan)
            {
                s.repairs.push(r);
            }
        }
        for (at, runs) in runs {
            self.hold(scan, at, runs);
        }
        self.lay_typed(&self.typed_lines(), 3, cancel)?;
        self.name_all_again();
        Ok(())
    }

    /// The place by which a line of `scan` is found again: its middle letter on the baseline, in pixels of the scan.
    pub fn middle(&self, scan: usize, line: usize) -> Option<Point> {
        let s = self.scans.get(scan)?;
        let letters = &s.lines.get(line)?.letters;
        Some(s.page.to_scan(letters.get(letters.len() / 2)?.anchor))
    }

    /// Does again what was done with a page that was just added. Lines that were not typed get the names they had, which can be others
    /// than they are read as now: the fonts to compare with and the other pages are not the same. On an error nothing changes.
    pub fn restore(&mut self, scan: usize, before: &Before, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        let mut next = self.clone();
        let mut left = next.typed_at(scan, &before.typed);
        if let Some(s) = next.scans.get_mut(scan) {
            let typed = s.lines.iter().filter_map(|l| l.typed.as_deref());
            if let Some(leftward) = most_leftward(typed) {
                s.order(leftward);
            }
        }
        let here = |next: &Reading| next.typed_lines().into_iter().filter(|t| t.0 == scan).collect::<Vec<_>>();
        // A repair needs the letters of its line.
        for at in here(&next) {
            next.lay(at, false);
        }
        for (at, repair) in before.repairs.iter().enumerate() {
            if cancel() {
                return Err(Error::Cancelled);
            }
            progress::of(at, before.repairs.len());
            if !next.repair(scan, repair.clone())
                && let Some(s) = next.scans.get_mut(scan)
            {
                s.repairs.push(repair.clone());
            }
            // The line of a letter that was added is there only now.
            if matches!(repair.change, Change::Add(..)) && !left.is_empty() {
                left = next.typed_at(scan, &left);
            }
        }
        for said in &before.typed {
            next.hold(scan, said.at, Runs::new(&said.joined));
        }
        next.lay_typed(&here(&next), 3, cancel)?;
        next.name_all_again();
        next.name_as(scan, before, cancel);
        if cancel() {
            return Err(Error::Cancelled);
        }
        *self = next;
        Ok(())
    }

    /// Gives the letters of a page the names they had, where nothing was typed. Another page that is read later can name them anew, so
    /// it is done again after that.
    pub fn name_as(&mut self, scan: usize, before: &Before, cancel: &dyn Fn() -> bool) {
        self.read_as(scan, &before.read, cancel);
        let mut named = false;
        for (at, name) in &before.names {
            if cancel() {
                return;
            }
            let Some(s) = self.scans.get(scan) else { continue };
            let on_page = s.page.from_scan(*at);
            let found = s.lines.iter().flat_map(|l| l.letters.iter()).find(|letter| letter.bounds.contains(on_page));
            if found.is_some_and(|letter| letter.name != *name) {
                named |= self.repair(scan, Repair { at: *at, change: Change::Name(name.clone()) });
            }
        }
        // A letter with a name teaches, and the lines were read again with that.
        if named {
            self.read_as(scan, &before.read, cancel);
        }
    }

    fn read_as(&mut self, scan: usize, read: &[Said], cancel: &dyn Fn() -> bool) {
        for Said { at, text, joined } in read {
            if cancel() {
                return;
            }
            let Some(line) = self.line_at(scan, *at) else { continue };
            let Some(l) = self.scans.get_mut(scan).and_then(|s| s.lines.get_mut(line)) else { continue };
            if l.typed.is_some() || text.contains(UNKNOWN) || (text_of(&l.letters) == *text && l.joined() == *joined) {
                continue;
            }
            let was = l.clone();
            (l.typed, l.runs) = (Some(text.clone()), Some(Runs::new(joined)));
            self.lay((scan, line), false);
            if let Some(l) = self.scans.get_mut(scan).and_then(|s| s.lines.get_mut(line)) {
                if l.missing.is_empty() { (l.typed, l.runs) = (None, None) } else { *l = was }
            }
        }
    }

    /// The typed line at a place keeps these letters of more than one character. Not before its repairs are made: one that joins
    /// two letters needs them apart.
    fn hold(&mut self, scan: usize, at: Point, runs: Runs) {
        let line = self.line_at(scan, at);
        if let Some(l) = line.and_then(|line| self.scans.get_mut(scan)?.lines.get_mut(line)).filter(|l| l.typed.is_some()) {
            l.runs = Some(runs);
        }
    }

    /// The line that runs through a place of the scan, which is on its baseline.
    fn line_at(&self, scan: usize, at: Point) -> Option<usize> {
        let s = self.scans.get(scan)?;
        let (x, y) = s.ink.from_page(s.page.from_scan(at));
        let away = |l: &Lined| l.away(x, y - 0.5 * l.row.x_height);
        let (line, near) = s.lines.iter().enumerate().min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;
        (away(near) < SAME_LINE * near.row.x_height).then_some(line)
    }

    /// Gives lines what was typed for them, and returns what found no line.
    fn typed_at(&mut self, scan: usize, typed: &[Said]) -> Vec<Said> {
        let mut left = Vec::new();
        for said in typed {
            let line = self.line_at(scan, said.at);
            match line.and_then(|line| self.scans.get_mut(scan)?.lines.get_mut(line)).filter(|l| l.typed.is_none()) {
                Some(l) => l.typed = Some(said.text.chars().take(4 * names::MOST_TYPED).collect()),
                None => left.push(said.clone()),
            }
        }
        left
    }

    fn read(&self, picture: Arc<Picture>, wanted: Wanted, mut page: Arc<Page>, cancel: &dyn Fn() -> bool) -> Result<Scan, Error> {
        let Wanted { page: page_settings, ink: ink_settings, called } = wanted;
        let mut ink = progress::part(0.0, 0.3, || ink::ink(&page, self.kind, &ink_settings, cancel))?;
        let angle = page_settings.angle.unwrap_or(0.0);
        if ink.alone && ((page.angle - angle).abs() > 1e-6 || page.tilt != (0.0, 0.0)) {
            // Only lines of text show how far a page is turned and tilted: the slant of a letter is its own, and so are the
            // sides of an A.
            page = Arc::new(page::page(&picture, &page::Settings { angle: Some(angle), keep_tilt: true, ..page_settings }, cancel)?);
            ink = ink::ink(&page, self.kind, &ink_settings, cancel)?;
        }
        let stroke = stroke(&ink);
        let (mut rows, mut order) = (Vec::new(), Vec::new());
        if ink.alone {
            (rows, order) = self.letters_alone(&ink, called);
        }
        for line in if ink.alone { Vec::new() } else { lines(&ink, self.kind == Kind::Handwriting) } {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let row = Row::new(&ink, &line, stroke, self.kind == Kind::Handwriting);
            if !row.atoms.is_empty() {
                rows.push(row);
                order.push(line.block);
            }
        }
        if rows.is_empty() {
            return Err(Error::NoText);
        }
        let all: Vec<&Row> = rows.iter().collect();
        let (fonts, unlike) = names::nearest_fonts(&all, &self.shapes);
        let word_gaps = names::word_gaps(&all);
        let shapes: Vec<&Shape> = self.shapes.iter().filter(|s| fonts.contains(&s.font)).collect();
        let mut lines = Vec::with_capacity(rows.len());
        let all = rows.len();
        for ((row, word_gap), block) in rows.into_iter().zip(word_gaps).zip(order) {
            progress::at(0.4 + 0.6 * lines.len() as f64 / all as f64);
            if cancel() {
                return Err(Error::Cancelled);
            }
            let fonts = Arc::new(names::by_fonts(&row, &shapes, &self.names, unlike));
            let learned = self.models.iter().map(|(&n, m)| (n, Arc::new(m.costs(&row)))).collect();
            lines.push(Lined { fonts, learned, alone: ink.alone, ..Lined::new(row, word_gap, block) });
        }
        let leftward = names::runs_leftward(lines.iter().map(|l| (&*l.row, l.fonts.as_slice())), &self.names);
        let mut scan = Scan {
            picture,
            page_settings,
            ink_settings,
            page,
            ink: Arc::new(ink),
            fonts,
            unlike,
            called,
            lines,
            repairs: Vec::new(),
            cut_apart: Vec::new(),
        };
        scan.order(leftward);
        Ok(scan)
    }

    /// The letters of a page without a line of text, each a row of its own, with their places in the order of reading.
    fn letters_alone(&self, ink: &Ink, called: Option<u32>) -> (Vec<Row>, Vec<[usize; 2]>) {
        let mut all: Vec<Bits> = ink::alone(ink).iter().filter_map(|parts| Bits::of_all(ink, parts)).collect();
        let name = called.filter(|_| all.len() == 1);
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
        let sizes = Alone { shapes: &self.shapes, names: &self.names, capitals: self.capitals };
        let (mut rows, mut order) = (Vec::new(), Vec::new());
        for mut band in bands {
            band.sort_by_key(|b| b.x);
            let (from, count) = (rows.len(), band.len());
            for (i, bits) in band.into_iter().enumerate() {
                rows.push(alone(&sizes, bits, name, name.is_some()));
                order.push([from + i, from + count - 1 - i]);
            }
        }
        (rows, order)
    }

    /// The row of a letter that stands alone, with the size that goes with its name.
    fn sized_again(&self, row: &Row, name: Option<u32>) -> Option<Row> {
        sized(&Alone { shapes: &self.shapes, names: &self.names, capitals: self.capitals }, row, name)
    }

    /// Names the lines of a page that are not typed, or one of them.
    fn name_again(&mut self, scan: usize, only: Option<usize>) {
        let Some(s) = self.scans.get_mut(scan) else { return };
        for (_, l) in s.lines.iter_mut().enumerate().filter(|(i, l)| l.typed.is_none() && only.is_none_or(|o| o == *i)) {
            let learned: BTreeMap<u32, Vec<f64>> = l.learned.iter().map(|(&n, v)| (n, v.to_vec())).collect();
            l.named = names::suggest(&l.row, &mut self.names, &l.fonts, &learned, l.word_gap, s.unlike);
            l.missing.clear();
            // Its size was a guess until now.
            if l.alone
                && let [named] = l.named.as_slice()
                && named.name != u32::MAX
                && let Some(row) = sized(&Alone { shapes: &self.shapes, names: &self.names, capitals: self.capitals }, &l.row, Some(named.name))
            {
                l.row = Arc::new(row);
            }
            l.letters = Arc::new(letters(&s.ink, &s.page.ink, l, &self.names));
        }
    }

    fn name_all_again(&mut self) {
        for i in 0..self.scans.len() {
            self.name_again(i, None);
        }
    }

    fn typed_lines(&self) -> Vec<(usize, usize)> {
        let typed = |(i, s): (usize, &Scan)| s.lines.iter().enumerate().filter(|(_, l)| l.typed.is_some()).map(|(k, _)| (i, k)).collect::<Vec<_>>();
        self.scans.iter().enumerate().flat_map(typed).collect()
    }

    /// The samples of the names asked for, or of all.
    fn samples(&self, wanted: Option<&BTreeSet<u32>>) -> BTreeMap<u32, Vec<Sample>> {
        let mut out: BTreeMap<u32, Vec<Sample>> = BTreeMap::new();
        for l in self.scans.iter().flat_map(|s| &s.lines) {
            for n in &l.named {
                if n.doubt > TEACHES || n.name == u32::MAX || wanted.is_some_and(|w| !w.contains(&n.name)) {
                    continue;
                }
                let Some(c) = l.row.candidates.get(n.candidate) else { continue };
                let pinned = l.row.atoms.get(c.first).is_some_and(|a| a.name.is_some());
                if l.typed.is_some() || pinned {
                    let sample = Sample { name: n.name, look: c.look.clone(), width: c.width, one_piece: c.first == c.last };
                    out.entry(n.name).or_default().push(sample);
                }
            }
        }
        out
    }

    /// Learns the names again whose samples changed. `least`: samples a name needs. `use_now`: for
    /// the lines that are not typed, too.
    fn learn(&mut self, changed: &BTreeSet<u32>, least: usize, use_now: bool) {
        let mut samples = self.samples(Some(changed));
        for &n in changed {
            let own = samples.remove(&n).unwrap_or_default();
            let several = self.names.text(n).chars().filter(|c| c.is_alphabetic()).count() > 1;
            // One wrong place would otherwise teach two letters as a ligature.
            let enough = own.len() >= least.max(1) && (!several || own.len() >= 2 || own.iter().all(|s| s.one_piece));
            let model = if enough { Model::of(&own.iter().filter(|s| s.name == n).collect::<Vec<_>>()) } else { None };
            for l in self.scans.iter_mut().flat_map(|s| &mut s.lines).filter(|l| use_now && l.typed.is_none()) {
                match &model {
                    Some(m) => l.learned.insert(n, Arc::new(m.costs(&l.row))),
                    None => l.learned.remove(&n),
                };
            }
            match model {
                Some(m) => self.models.insert(n, m),
                None => self.models.remove(&n),
            };
        }
    }

    fn learn_all(&mut self, least: usize) {
        let mut all: BTreeSet<u32> = self.models.keys().copied().collect();
        all.extend(self.samples(None).into_keys());
        self.learn(&all, least, true);
    }

    /// Cuts the pieces of a typed line that hold several letters, and lays it again.
    fn cut_touching(&mut self, at: (usize, usize), mut touching: Vec<(usize, usize, usize)>) {
        // Three letters in one piece need two cuts.
        for _ in 0..2 {
            let Some(s) = self.scans.get_mut(at.0) else { return };
            let Some(l) = s.lines.get_mut(at.1) else { return };
            let Some(text) = &l.typed else { return };
            let text = names::typed(text);
            let fonts: Vec<&Shape> = self.shapes.iter().filter(|x| s.fonts.contains(&x.font)).collect();
            let known = Known { fonts: &fonts, learned: &self.models };
            let mut row = (*l.row).clone();
            let mut cut = false;
            // From the right, so that the numbers of the others stay.
            touching.sort_by_key(|t| std::cmp::Reverse(t.0));
            for &(atom, first, count) in &touching {
                let Some(run) = text.get(first..first + count) else { continue };
                let (Some((x, unlike)), Some(bits)) = (known.parting(&row, atom, run, &mut self.names), row.atoms.get(atom).map(|a| &a.bits)) else {
                    continue;
                };
                if l.by_model && !unlike.iter().all(|u| u.is_some_and(|u| u <= ALIKE)) {
                    continue;
                }
                let (p, q) = (s.ink.to_page(bits.x as f64, bits.y as f64), s.ink.to_page(bits.right(), (bits.y + bits.h) as f64));
                let part = |run: &[names::Typed]| run.iter().map(|t| t.text.as_str()).collect::<String>();
                let letters = [part(run.get(..1).unwrap_or_default()), part(run.get(1..).unwrap_or_default())];
                s.cut_apart.push(CutApart { line: at.1, letters, unlike, bounds: Rect::from_points(p, q) });
                row.part(atom, x);
                cut = true;
            }
            if !cut {
                return;
            }
            l.fonts = Arc::new(names::by_fonts(&row, &fonts, &self.names, s.unlike));
            l.row = Arc::new(row);
            touching = self.lay(at, false);
        }
    }

    /// Lays one typed line over its pieces. Returns those that hold several letters without being a ligature, as in [`Laid`].
    fn lay(&mut self, (scan, line): (usize, usize), early: bool) -> Vec<(usize, usize, usize)> {
        let alone = self.scans.get(scan).and_then(|s| s.lines.get(line)).filter(|l| l.alone);
        if let Some((row, text)) = alone.and_then(|l| Some((Arc::clone(&l.row), l.typed.clone()?)))
            && let [one] = names::typed(&text).as_slice()
            && let Some(name) = self.names.given(&one.text)
            && let Some(row) = self.sized_again(&row, Some(name))
            && let Some(l) = self.scans.get_mut(scan).and_then(|s| s.lines.get_mut(line))
        {
            l.row = Arc::new(row);
        }
        let Some(s) = self.scans.get_mut(scan) else { return Vec::new() };
        let Some(l) = s.lines.get_mut(line) else { return Vec::new() };
        let Some(text) = &l.typed else { return Vec::new() };
        let fonts: Vec<&Shape> = self.shapes.iter().filter(|x| s.fonts.contains(&x.font)).collect();
        let known = Known { fonts: &fonts, learned: &self.models };
        // Handwriting is not cut by its text.
        let joins = if self.kind == Kind::Handwriting && self.joins == Joins::Cut { Joins::Ligatures } else { self.joins };
        let Laid { letters: named, missing, touching } =
            names::lay(&l.row, &names::typed_seen(text, &l.seen), l.runs.as_ref(), &mut self.names, &known, joins, s.ink.joined, early);
        (l.named, l.missing) = (named, missing);
        l.letters = Arc::new(letters(&s.ink, &s.page.ink, l, &self.names));
        touching
    }

    /// Lays typed lines again and again, learning their shapes in between.
    fn lay_typed(&mut self, which: &[(usize, usize)], rounds: usize, cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        let mut all = BTreeSet::new();
        for round in 0..rounds {
            progress::of(round, rounds);
            if cancel() {
                return Err(Error::Cancelled);
            }
            let mut changed = self.names_of(which);
            for &at in which {
                let touching = self.lay(at, 2 * round < rounds);
                // Not before the shapes are learned: a cut stays. The round after it learns from the parts.
                if round + 2 >= rounds {
                    self.cut_touching(at, touching);
                }
            }
            changed.extend(self.names_of(which));
            // Names seen once are learned at the end: before, a wrong place would hold itself.
            all.extend(&changed);
            self.learn(&changed, 2, false);
        }
        self.learn(&all, 1, true);
        Ok(())
    }

    fn names_of(&self, which: &[(usize, usize)]) -> BTreeSet<u32> {
        which
            .iter()
            .filter_map(|&(s, l)| self.scans.get(s)?.lines.get(l))
            .flat_map(|l| l.named.iter().map(|n| n.name))
            .filter(|&n| n != u32::MAX)
            .collect()
    }

    /// What a line says; `None` or an empty text takes it back. The other lines on all pages are
    /// named again with what was learned.
    pub fn type_line(&mut self, scan: usize, line: usize, text: Option<&str>) {
        let before = self.names_of(&[(scan, line)]);
        let Some(l) = self.scans.get_mut(scan).and_then(|s| s.lines.get_mut(line)) else { return };
        l.typed = text.map(str::trim).filter(|t| !t.is_empty()).map(|t| t.chars().take(4 * names::MOST_TYPED).collect());
        l.runs = None;
        if l.typed.is_none() {
            // Costs of learned names are not kept up to date for typed lines.
            l.learned = self.models.iter().map(|(&n, m)| (n, Arc::new(m.costs(&l.row)))).collect();
            l.named.clear();
            self.learn(&before, 1, true);
        } else {
            let typed = self.typed_lines();
            if typed.len() <= FEW_LINES {
                let _ = self.lay_typed(&typed, 4, &|| false);
            } else {
                let _ = self.lay_typed(&[(scan, line)], 2, &|| false);
            }
        }
        self.name_all_again();
    }

    /// Text for a whole page: with the page's line breaks, or running text, which is broken where
    /// it fits. Lines typed before are typed over. Returns how many lines got text.
    pub fn paste(&mut self, scan: usize, text: &str, cancel: &dyn Fn() -> bool) -> Result<usize, Error> {
        let mut next = self.clone();
        let Some(s) = next.scans.get_mut(scan) else { return Ok(0) };
        s.order(names::reads_leftward(text));
        let width = |l: &Lined| {
            let (x0, x1) = l.row.extent().unwrap_or_default();
            (x1 - x0) / l.row.x_height
        };
        let sure = |l: &Lined| l.named.iter().map(|n| 1.0 - n.doubt).sum::<f64>() / l.named.len().max(1) as f64;
        let slots: Vec<Slot> = s.lines.iter().map(|l| Slot { width: width(l), text: text_of(&l.letters), sure: sure(l) }).collect();
        let text: String = text.chars().take(1 << 18).collect();
        let shares = names::share_out(&text, &slots);
        for (l, share) in s.lines.iter_mut().zip(shares) {
            (l.typed, l.runs) = (share, None);
        }
        let here: Vec<(usize, usize)> = next.typed_lines().into_iter().filter(|t| t.0 == scan).collect();
        next.lay_typed(&here, ROUNDS, cancel)?;
        next.learn_all(1);
        next.name_all_again();
        *self = next;
        Ok(here.len())
    }

    /// The text of each line, as a model read it or a person typed it. Lines without text are laid over as they are.
    pub fn say_lines(&mut self, scan: usize, said: &[SaidLine], cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        let mut next = self.clone();
        let Some(s) = next.scans.get_mut(scan) else { return Ok(()) };
        for (l, said) in s.lines.iter_mut().zip(said) {
            l.typed = Some(said.text.trim().to_string()).filter(|t| !t.is_empty());
            (l.runs, l.by_model) = (None, said.by_model);
            l.seen = said.seen.iter().map(|(at, sure)| (s.ink.from_page(s.page.from_scan(*at)).0, *sure)).collect();
        }
        let here: Vec<(usize, usize)> = next.typed_lines().into_iter().filter(|t| t.0 == scan).collect();
        next.lay_typed(&here, ROUNDS, cancel)?;
        next.learn_all(1);
        next.name_all_again();
        *self = next;
        Ok(())
    }

    /// How many pieces of a line, larger than a speck, belong to no letter.
    pub fn left_over(&self, scan: usize, line: usize) -> usize {
        let Some(l) = self.scans.get(scan).and_then(|s| s.lines.get(line)) else { return 0 };
        let of_letter = |i: usize| l.named.iter().filter_map(|n| l.row.candidates.get(n.candidate)).any(|c| (c.first..=c.last).contains(&i));
        let large = |a: &Atom| a.bits.w.max(a.bits.h) as f64 > SPECK * l.row.x_height;
        l.row.atoms.iter().enumerate().filter(|(i, a)| large(a) && !of_letter(*i)).count()
    }

    /// For each letter of a typed line which of its characters it is: the first, and how many.
    pub fn characters(&self, scan: usize, line: usize) -> Vec<Option<(usize, usize)>> {
        let line = self.scans.get(scan).and_then(|s| s.lines.get(line));
        line.map_or_else(Vec::new, |l| l.named.iter().map(|n| n.chars).collect())
    }

    /// Changes one letter or adds one. Returns whether there was something to change.
    pub fn repair(&mut self, scan: usize, repair: Repair) -> bool {
        let (rows, letters) = match &repair.change {
            Change::Add(to, name) => (self.with_letter(scan, repair.at, *to, name.as_deref()), Vec::new()),
            _ => self.repaired(scan, &repair).map(|(line, row, letters)| (vec![(line, row)], letters)).unwrap_or_default(),
        };
        if rows.is_empty() {
            return false;
        }
        let which: Vec<(usize, usize)> = rows.iter().map(|r| (scan, r.0)).collect();
        let mut changed = self.names_of(&which);
        let mut typed = false;
        for (line, row) in rows {
            let Some(s) = self.scans.get_mut(scan) else { return false };
            let fonts: Vec<&Shape> = self.shapes.iter().filter(|x| s.fonts.contains(&x.font)).collect();
            let Some(l) = s.lines.get_mut(line) else { continue };
            l.fonts = Arc::new(names::by_fonts(&row, &fonts, &self.names, s.unlike));
            l.learned = self.models.iter().map(|(&n, m)| (n, Arc::new(m.costs(&row)))).collect();
            l.row = Arc::new(row);
            l.open(&letters);
            l.named.clear();
            if l.typed.is_some() {
                typed = true;
                self.lay((scan, line), false);
            } else {
                self.name_again(scan, Some(line));
            }
        }
        if let Some(s) = self.scans.get_mut(scan) {
            s.repairs.push(repair);
        }
        changed.extend(self.names_of(&which));
        // Only typed lines and named letters teach.
        if typed || self.samples(None).keys().any(|n| changed.contains(n)) {
            self.learn(&changed, 1, true);
            self.name_all_again();
        }
        true
    }

    /// The line of the letter at a place, with the change made, and which of its letters were changed.
    fn repaired(&mut self, scan: usize, repair: &Repair) -> Option<(usize, Row, Vec<usize>)> {
        let s = self.scans.get(scan)?;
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
        let pieces = |i: usize| l.named.get(i).and_then(|n| l.row.candidates.get(n.candidate)).map(|c| (c.first, c.last));
        let (first, last) = pieces(k)?;
        let mut row = (*l.row).clone();
        let mut letters = vec![k];
        match &repair.change {
            Change::Split(at) => row.split(first, last, at.map(|p| place(p).0)),
            Change::JoinNext => {
                let leftward = names::reads_leftward(&text_of(&l.letters));
                let next = if leftward { k.checked_sub(1)? } else { k + 1 };
                let (f, t) = pieces(next)?;
                letters.push(next);
                row.join(first.min(f), last.max(t), None);
            }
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
        if l.alone
            && let Some(sized) = self.sized_again(&row, None)
        {
            row = sized;
        }
        Some((line, row, letters))
    }

    /// The lines that change when the ink in a box that belongs to no letter becomes one. A box far
    /// from all lines begins a new one. Empty if there is no such ink.
    fn with_letter(&mut self, scan: usize, from: Point, to: Point, name: Option<&str>) -> Vec<(usize, Row)> {
        let name = name.and_then(|n| self.names.given(n));
        let Some(s) = self.scans.get_mut(scan) else { return Vec::new() };
        // The only letter of a file called after one, as when the page is read.
        let name = name.or(s.called.filter(|_| s.ink.alone && s.lines.iter().all(|l| l.named.is_empty())));
        let on_page = |p: Point| s.page.from_scan(p);
        let area = Rect::from_points(on_page(from), on_page(to));
        let Some((bits, loose)) = free_ink(s, area) else { return Vec::new() };
        // Pieces that were left over are part of the new letter now.
        let mut rows: BTreeMap<usize, Row> = BTreeMap::new();
        for &(line, atom) in loose.iter().rev() {
            let Some(l) = s.lines.get(line) else { continue };
            rows.entry(line).or_insert_with(|| (*l.row).clone()).remove(atom, atom);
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
                (x_height, base) = Alone { shapes: &self.shapes, names: &self.names, capitals: self.capitals }.size(&bits, name);
            }
            let row = Row::empty(Baseline::level(base), x_height, s.ink.joined && !alone_here);
            s.lines.insert(at, Lined { alone: alone_here, ..Lined::new(row, word_gap, block) });
            rows = std::mem::take(&mut rows).into_iter().map(|(i, r)| (if i >= at { i + 1 } else { i }, r)).collect();
            at
        });
        if let Some(l) = s.lines.get(line) {
            let row = rows.entry(line).or_insert_with(|| (*l.row).clone());
            row.insert(Atom { marked: true, foot: stands, ..Atom::made(bits, None, name) });
        }
        rows.into_iter().collect()
    }

    pub fn lines(&self, scan: usize) -> Vec<Line> {
        let Some(s) = self.scans.get(scan) else { return Vec::new() };
        s.lines
            .iter()
            .map(|l| Line {
                letters: l.letters.clone(),
                typed: l.typed.clone(),
                missing: l.missing.clone(),
                x_height: l.row.x_height / s.ink.scale,
                text: text_of(&l.letters),
                joined: l.joined(),
            })
            .collect()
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
            scan.lines.iter().enumerate().map(|(l, line)| (s, l, line.letters.as_slice(), line.row.x_height / scan.ink.scale)).collect()
        };
        self.scans.iter().enumerate().flat_map(of)
    }

    /// The x-height, in pixels, that most letters have: examples of all pages are brought to it.
    pub fn x_height(&self) -> f64 {
        let mut all: Vec<f64> =
            self.scans.iter().flat_map(|s| s.lines.iter().flat_map(|l| std::iter::repeat_n(l.row.x_height / s.ink.scale, l.named.len()))).collect();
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
        let c = l.named.get(letter).and_then(|named| l.row.candidates.get(named.candidate)).ok_or(Error::Empty)?;
        let region = Region::of(s, l, c);
        let mask = match region.outline(l.row.x_height, cancel) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok(mask) if !mask.elements().is_empty() => {
                // The rows of joined writing are slid on the work page.
                let (by, lean) = (s.ink.scale.recip(), s.ink.lean);
                let on_work = Affine::new([1.0, 0.0, 0.0, -1.0, region.x as f64, (region.y + region.near.h) as f64]);
                Affine::new([by, 0.0, -lean * by, by, 0.0, 0.0]) * on_work * mask
            }
            // Without a mask the whole page would show.
            _ => seen.bounds.inflate(SOFT * l.row.x_height / s.ink.scale, SOFT * l.row.x_height / s.ink.scale).to_path(0.1),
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
        let c = l.row.candidates.get(named.candidate).ok_or(Error::Empty)?;
        // A line of capitals alone was measured by them.
        let own_x = l.row.x_height / s.ink.scale / crate::forms::Sizes::of(self).stretch(&l.letters);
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
        let atoms = l.row.atoms.get(c.first..=c.last).unwrap_or_default();
        let reach = SOFT * l.row.x_height;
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

/// The row of a letter that stands alone, with the size of the letter `name`, or of its own name.
fn sized(sizes: &Alone, row: &Row, name: Option<u32>) -> Option<Row> {
    let [atom] = row.atoms.as_slice() else { return None };
    let (x_height, base) = sizes.size(&atom.bits, name.or(atom.name));
    Some(Row::alone(Baseline::level(base), x_height, atom.clone()))
}

fn alone(sizes: &Alone, bits: Bits, name: Option<u32>, marked: bool) -> Row {
    let (x_height, base) = sizes.size(&bits, name);
    Row::alone(Baseline::level(base), x_height, Atom { marked, ..Atom::made(bits, None, name) })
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
        let named: BTreeSet<usize> = l.named.iter().filter_map(|n| l.row.candidates.get(n.candidate)).flat_map(|c| c.first..=c.last).collect();
        for (k, a) in l.row.atoms.iter().enumerate() {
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

/// Whether most of some texts run to the left; `None` without a letter.
fn most_leftward<'a>(texts: impl Iterator<Item = &'a str>) -> Option<bool> {
    let votes: Vec<bool> = texts.filter(|t| t.chars().any(char::is_alphabetic)).map(names::reads_leftward).collect();
    (!votes.is_empty()).then(|| 2 * votes.iter().filter(|v| **v).count() > votes.len())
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
    let row = &l.row;
    // The pieces of the last two letters: the one before may reach over the last.
    let mut before: [&[Atom]; 2] = [&[], &[]];
    l.named
        .iter()
        .filter_map(|n| {
            let c = row.candidates.get(n.candidate)?;
            let atoms = row.atoms.get(c.first..=c.last)?;
            let mut bounds: Option<Rect> = None;
            for a in atoms {
                let b = &a.bits;
                // Rows may be slid against each other: the ends of each row count.
                for (y, line) in b.v.chunks(b.w.max(1)).enumerate() {
                    let (Some(from), Some(to)) = (line.iter().position(|v| *v), line.iter().rposition(|v| *v)) else { continue };
                    let y = (b.y + y) as f64;
                    let (p, q) = (ink.to_page((b.x + from) as f64, y), ink.to_page((b.x + to + 1) as f64, y));
                    let r = Rect::new(p.x, p.y, q.x, p.y + 1.0 / ink.scale);
                    bounds = Some(bounds.map_or(r, |b| b.union(r)));
                }
            }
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

    /// The lines turned by 1.5 degrees, on paper that darkens to one side.
    fn page() -> Picture {
        const UNIT: f64 = 7.0;
        let (w, h) = (900usize, 640usize);
        let mut boxes = Vec::new();
        for (row, line) in LINES.iter().enumerate() {
            let (mut x, base) = (60.0, 100.0 + 90.0 * row as f64);
            for c in line.chars() {
                let own = strokes(c);
                let wide = own.iter().map(|b| b.2).fold(0.0, f64::max);
                boxes.extend(own.into_iter().map(|b| (x + b.0 * UNIT, base - b.3 * UNIT, x + b.2 * UNIT, base - b.1 * UNIT)));
                x += if wide == 0.0 { 3.0 * UNIT } else { (wide + 1.0) * UNIT };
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

    fn with_letters() -> Reading {
        let mut r = Reading::new(Kind::Print);
        let letters = ["n", "u", "o", "c", "z", "h", "d", "l", "p"].map(|name| {
            let own = strokes(name.chars().next().unwrap());
            (name, own.into_iter().map(|b| glyphcraft_geom::Shape::to_path(&Rect::new(b.0, b.1, b.2, b.3), 0.1)).collect())
        });
        assert_eq!(r.compare_with(0, 4.0, letters), 9);
        r
    }

    /// If this breaks, the scan behind a letter lies beside its outline, or shows a piece of the next letter.
    #[test]
    fn the_scan_lies_where_the_drawing_has_its_ink() {
        let picture = page();
        let pixels = picture.ink.iter().flat_map(|ink| [255 - ink, 255 - ink, 255 - ink, 255]).collect();
        let scan = adjust::Scan::new(picture.width, picture.height, pixels).unwrap();
        for kind in [Kind::Print, Kind::Handwriting] {
            let mut r = with_letters();
            r.kind = kind;
            r.add(picture.clone(), Default::default(), Default::default(), GO_ON).unwrap();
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

    #[test]
    fn a_known_page_is_read_and_changes_keep_what_was_typed() {
        let mut r = with_letters();
        r.add(page(), Default::default(), Default::default(), GO_ON).unwrap();
        let text = |r: &Reading| r.lines(0).iter().map(|l| l.text.clone()).collect::<Vec<_>>();
        assert_eq!(text(&r), LINES);

        // A typed line wins over what was read, and its neighbours stay.
        r.type_line(0, 1, Some("zoo colon hold nn"));
        assert_eq!(r.lines(0)[1].text, "zoo colon hold nn");
        assert_eq!(r.lines(0)[2].text, LINES[2]);
        // A letter named by hand stays named after a new angle and a new threshold.
        let at = r.page(0).unwrap().to_scan(r.lines(0)[4].letters[0].bounds.center());
        assert!(r.repair(0, Repair { at, change: Change::Name("K".into()) }));
        // Ink without a letter gets one by a box, in a typed line and in another.
        let mut added = Vec::new();
        for (line, name) in [(1, None), (3, Some("Q".to_string()))] {
            let b = r.lines(0)[line].letters[0].bounds.inset(4.0);
            let [from, to] = [b.origin(), Point::new(b.x1, b.y1)].map(|p| r.page(0).unwrap().to_scan(p));
            assert!(!r.repair(0, Repair { at: from, change: Change::Add(to, name.clone()) }), "it has a letter");
            let at = r.page(0).unwrap().to_scan(b.center());
            assert!(r.repair(0, Repair { at, change: Change::NotALetter }));
            assert!(r.repair(0, Repair { at: from, change: Change::Add(to, name) }));
            added.push(r.lines(0)[line].letters.len());
        }
        assert_eq!(r.lines(0)[1].text, "zoo colon hold nn");
        let (page, ink) = r.settings(0).unwrap();
        let angle = r.page(0).unwrap().angle - 0.3;
        r.set(0, page::Settings { angle: Some(angle), ..page }, ink::Settings { threshold: Some(0.5), ..ink }, GO_ON).unwrap();
        assert_eq!(r.lines(0)[1].typed.as_deref(), Some("zoo colon hold nn"));
        assert!(r.lines(0)[4].text.starts_with('K'), "{}", r.lines(0)[4].text);
        assert!(r.lines(0)[3].text.starts_with("Qo hound"), "{}", r.lines(0)[3].text);
        assert_eq!([1, 3].map(|l| r.lines(0)[l].letters.len()).to_vec(), added);
        assert_eq!(r.repairs(0).len(), 5);

        // The page read anew, with another letter in the font to compare with, is as it was left.
        let mut again = with_letters();
        let other = strokes('u').into_iter().map(|b| glyphcraft_geom::Shape::to_path(&Rect::new(b.0, b.1, b.2, b.3), 0.1)).collect();
        again.compare_with(1, 4.0, [("v", other)]);
        let (page_settings, ink_settings) = r.settings(0).unwrap();
        again.add(self::page(), page_settings, ink_settings, GO_ON).unwrap();
        let mut before = Before { repairs: r.repairs(0).to_vec(), ..Before::default() };
        for (k, line) in r.lines(0).iter().enumerate() {
            let said = Said { at: r.middle(0, k).unwrap(), text: line.typed.clone().unwrap_or(line.text.clone()), joined: line.joined.clone() };
            if line.typed.is_some() { before.typed.push(said) } else { before.read.push(said) }
        }
        again.restore(0, &before, GO_ON).unwrap();
        assert_eq!(text(&again), text(&r));
        assert_eq!(again.repairs(0), r.repairs(0));
        let boxes = |r: &Reading| r.lines(0).iter().flat_map(|l| l.letters.iter().map(|l| l.bounds).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(boxes(&again), boxes(&r));
        assert_eq!(again.lines(0)[1].typed, r.lines(0)[1].typed);

        // Running text finds its lines, and the pieces cut out are the letters.
        r.paste(0, &LINES.join(" "), GO_ON).unwrap();
        assert_eq!(r.lines(0).iter().map(|l| l.typed.clone().unwrap_or_default()).collect::<Vec<_>>(), LINES);
        let cut = r.cut((0, 2, 0), 40.0).unwrap();
        assert!((cut.anchor.y - 0.75 * 40.0).abs() < 14.0 && (cut.type_px - 60.0).abs() < 4.0, "{:?} {}", cut.anchor, cut.type_px);
    }

    /// If this breaks, a page that is opened again offers other glyphs than those that were added from it.
    #[test]
    fn letters_in_one_box_are_one_letter_again() {
        let mut r = with_letters();
        r.add(page(), Default::default(), Default::default(), GO_ON).unwrap();
        let said = |r: &Reading, k: usize, joined| Said { at: r.middle(0, k).unwrap(), text: LINES[k].into(), joined };
        let joined = |r: &Reading, k: usize| r.lines(0)[k].joined.clone();
        let boxes = |r: &Reading| [0, 1].map(|k| r.lines(0)[k].letters.iter().map(|l| l.bounds).collect::<Vec<_>>());
        assert_eq!([joined(&r, 0), joined(&r, 1)], [vec![], vec![]]);
        // `no` in a line that was read, `co` in one that was typed. No font has them.
        let before = Before { typed: vec![said(&r, 1, vec![(3, 2)])], read: vec![said(&r, 0, vec![(4, 2)])], ..Before::default() };
        let apart = boxes(&r).map(|line| line.len());
        r.restore(0, &before, GO_ON).unwrap();
        assert_eq!([joined(&r, 0), joined(&r, 1)], [vec![(4, 2)], vec![(3, 2)]]);
        assert_eq!([&r.lines(0)[0].letters[4].name, &r.lines(0)[1].letters[3].name], ["no", "co"]);
        assert_eq!([0, 1].map(|k| r.lines(0)[k].text.clone()), [LINES[0], LINES[1]]);
        assert_eq!(boxes(&r).map(|line| line.len() + 1), apart);

        // In a font that has one of them the letters that were apart stay so.
        let mut again = with_letters();
        let no = strokes('n').into_iter().chain(strokes('o').into_iter().map(|b| (b.0 + 5.0, b.1, b.2 + 5.0, b.3)));
        let no = no.map(|b| glyphcraft_geom::Shape::to_path(&Rect::new(b.0, b.1, b.2, b.3), 0.1)).collect();
        again.compare_with(1, 4.0, [("no", no)]);
        again.add(page(), Default::default(), Default::default(), GO_ON).unwrap();
        let apart = Before { typed: vec![said(&r, 1, vec![(3, 2)])], read: vec![said(&r, 0, vec![])], ..Before::default() };
        again.restore(0, &apart, GO_ON).unwrap();
        assert_eq!([joined(&again, 0), joined(&again, 1)], [vec![], vec![(3, 2)]]);

        // A new angle and a change of another letter leave it; a change of its own letters does not hold them.
        let (page, ink) = r.settings(0).unwrap();
        r.set(0, page::Settings { angle: Some(r.page(0).unwrap().angle - 0.3), ..page }, ink, GO_ON).unwrap();
        assert_eq!(joined(&r, 1), [(3, 2)]);
        let repair = |r: &mut Reading, name: &str, change: Change| {
            let at = r.lines(0)[1].letters.iter().find(|l| l.name == name).unwrap().bounds.center();
            let at = r.page(0).unwrap().to_scan(at);
            assert!(r.repair(0, Repair { at, change }));
        };
        repair(&mut r, "z", Change::NotALetter);
        assert_eq!(joined(&r, 1), [(3, 2)]);
        repair(&mut r, "h", Change::JoinNext);
        assert_eq!(joined(&r, 1), [(3, 2), (8, 2)]);
        repair(&mut r, "co", Change::Split(None));
        assert_eq!(joined(&r, 1), [(8, 2)]);
    }

    /// A dot is like every letter at its own size.
    #[test]
    fn a_letter_alone_boxed_by_hand_is_the_same_letter_again() {
        const UNIT: f64 = 50.0;
        let boxes = strokes('h');
        let ink = (0..600 * 600).map(|i| {
            let (x, y) = ((f64::from(i % 600) - 200.0) / UNIT, (475.0 - f64::from(i / 600)) / UNIT);
            if boxes.iter().any(|b| (b.0..b.2).contains(&x) && (b.1..b.3).contains(&y)) { 230 } else { 20 }
        });
        let picture = Picture::new(600, 600, ink.collect()).unwrap();
        for called in [Some("h"), None] {
            let mut r = with_letters();
            let dot = glyphcraft_geom::Shape::to_path(&Rect::new(0.0, 0.0, 1.0, 1.0), 0.1);
            assert_eq!(r.compare_with(0, 4.0, [("period", vec![dot])]), 1);
            r.add_called(picture.clone(), called, Default::default(), Default::default(), GO_ON).unwrap();
            let now = |r: &Reading| r.lines(0).iter().map(|l| (l.text.clone(), l.x_height.round())).collect::<Vec<_>>();
            let first = now(&r);
            assert!(matches!(&first[..], [(name, size)] if name == "h" && (size - 200.0).abs() < 10.0), "{first:?}");
            let b = r.lines(0)[0].letters[0].bounds;
            let [from, at, to] = [b.origin(), b.center(), Point::new(b.x1, b.y1)].map(|p| r.page(0).unwrap().to_scan(p));
            assert!(r.repair(0, Repair { at, change: Change::NotALetter }));
            assert!(r.repair(0, Repair { at: from, change: Change::Add(to, None) }));
            assert_eq!(now(&r).into_iter().filter(|l| !l.0.is_empty()).collect::<Vec<_>>(), first);
        }
    }

    #[test]
    fn damaged_and_huge_pages_give_an_error() {
        assert_eq!(Picture::new(1 << 20, 1 << 20, Vec::new()), Err(Error::TooLarge));
        let noise = |i: u32| (i.wrapping_mul(0x9e37_79b1) >> 13) as u8;
        type Ink<'a> = &'a dyn Fn(u32) -> u8;
        let pages: [(u32, u32, Ink); 6] =
            [(1, 1, &|_| 255), (3000, 1, &noise), (1, 3000, &noise), (600, 600, &|_| 0), (600, 600, &|_| 255), (600, 600, &noise)];
        for (w, h, ink) in pages {
            let mut r = with_letters();
            let picture = Picture::new(w, h, (0..w * h).map(ink).collect()).unwrap();
            let done = r.add(picture, Default::default(), Default::default(), GO_ON);
            assert!(done.is_ok() == (r.scans() == 1), "{w} x {h}");
            // Nothing here may panic, with or without a page.
            r.type_line(0, 0, Some("no line is here"));
            r.repair(0, Repair { at: Point::new(f64::NAN, -1e9), change: Change::Split(None) });
            assert!(r.cut((0, 9, 9), 30.0).is_err());
        }
        let mut r = with_letters();
        let odd = page::Settings { angle: Some(f64::NAN), ..Default::default() };
        assert!(r.add(page(), odd, Default::default(), GO_ON).is_err());
        assert_eq!(r.add(page(), Default::default(), Default::default(), &|| true), Err(Error::Cancelled));
        assert_eq!(r.scans(), 0);
    }
}
