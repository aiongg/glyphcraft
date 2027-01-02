//! The work on a page of a scan, from a reading to what the font keeps ([`PageWork`]) and back. The window Trace Pages and
//! `file.tracePages` keep the same.
//!
//! | Step | Function |
//! |---|---|
//! | What was set, typed, repaired and chosen on a page | [`of`] |
//! | What to read the page with | [`settings`] |
//! | What to do on it then | [`before`] |
//! | The size and the name of a letter that is alone on its page | [`heights`], [`letter_of_file`] |
//!
//! A font holds places as shares of the scan, a reading holds them in its pixels.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glyphcraft_geom::{Point, Rect};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{At, ChangeKind, Chosen, Font, LetterChange, LineWork, OutlineWork, PageWork, Pieces, Writing, metric, share};
use glyphcraft_scan::drawn::Choice;
use glyphcraft_scan::reading::{Before, Change, On, Place, Reading, Repair, Said, Side};
use glyphcraft_scan::{Kind, ink, page};
use unicode_normalization::UnicodeNormalization as _;

/// Farther outside of the scan than its own width and height nothing is kept.
const BESIDE: f64 = 1.0;
/// The least size of a piece of ink, as a share of the scan: places are kept in such steps.
const LEAST: f64 = 1e-6;

pub fn kind_of(work: &PageWork) -> Kind {
    match work.kind {
        Writing::Print => Kind::Print,
        Writing::Handwriting => Kind::Handwriting,
    }
}

/// Why pages are not read with others: each of them was read as the other kind than `kind`.
pub fn other_kind(pages: &[String], kind: Kind) -> String {
    let was = if kind == Kind::Print { "handwriting" } else { "print" };
    match pages {
        [page] => format!("{page} was read as {was}: read it by itself"),
        _ => format!("{} were read as {was}: read them by themselves", pages.join(" and ")),
    }
}

/// The place of each example among the glyphs of its letter, as the font has it. Pages that are not read this time can have some of them.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    known: HashMap<String, Vec<(Place, u32)>>,
    /// The highest number on the pages that are not read.
    elsewhere: HashMap<String, u32>,
}

impl Numbers {
    /// The example at `place` had the number `nth`.
    pub fn know(&mut self, name: &str, place: Place, nth: u32) {
        self.known.entry(name.to_owned()).or_default().push((place, nth));
    }

    /// Counts in a page that was read together with the others and is not read now.
    pub fn elsewhere(&mut self, work: &PageWork) {
        for one in &work.letters {
            let highest = one.in_order().map(|(nth, _)| nth).max().unwrap_or(0);
            let own = self.elsewhere.entry(one.name.clone()).or_default();
            *own = highest.max(*own);
        }
    }

    /// The numbers of `examples`, which stand in the order of the glyphs they become: those they had, as far as that order allows, and for
    /// new ones those after the highest.
    fn of(&self, name: &str, examples: &[Place]) -> Vec<u32> {
        let known = self.known.get(name).map(Vec::as_slice).unwrap_or_default();
        let had = |place: &Place| known.iter().find(|(own, _)| own == place).map(|(_, nth)| *nth);
        let highest = examples.iter().filter_map(had).chain(self.elsewhere.get(name).copied()).max().unwrap_or(0);
        let mut last = 0u32;
        let next = |place: &Place| {
            last = had(place).unwrap_or(highest.saturating_add(1)).max(last.saturating_add(1));
            last
        };
        examples.iter().map(next).collect()
    }
}

/// A place in pixels of a scan of `size`, as it is kept.
pub fn kept(at: Point, size: (u32, u32)) -> At {
    let of = |at: f64, size: u32| share(at, f64::from(size)).clamp(-BESIDE, 1.0 + BESIDE);
    At { x: of(at.x, size.0), y: of(at.y, size.1) }
}

/// A place that was kept, in pixels of a scan of `size`.
pub fn place(at: At, size: (u32, u32)) -> Point {
    Point::new(at.x * f64::from(size.0), at.y * f64::from(size.1))
}

/// What somebody did on the page `scan`. `choices` are those of all letters, whatever page they are on; `outlines` belong to this page.
/// `sum` is the checksum of its file, `numbers` are those the examples had. `None` when there is no such page. [`PageWork::check`] says whether the font can hold it.
pub fn of(
    reading: &Reading,
    scan: usize,
    sum: &str,
    (choices, numbers): (impl IntoIterator<Item = Choice>, &Numbers),
    outlines: OutlineWork,
) -> Option<PageWork> {
    let size = reading.size(scan)?;
    let (page, ink) = reading.set_by_hand(scan)?;
    let on_page = reading.page(scan)?;
    let lines = reading.lines(scan);
    let print = reading.kind() == Kind::Print;
    let says = |at: Point, typed: String, joined: Option<&Vec<(usize, usize)>>| {
        let At { x, y } = kept(at, size);
        let ends = |&(at, count): &(usize, usize)| Some([u32::try_from(at).ok()?, u32::try_from(at + count - 1).ok()?]);
        LineWork { x, y, typed: Some(typed), read: None, joined: joined.map(|joined| joined.iter().filter_map(ends).collect()) }
    };
    let line = |(n, line): (usize, &glyphcraft_scan::reading::Line)| Some(says(reading.middle(scan, n)?, line.typed.clone()?, line.joined.as_ref()));
    // A text whose line is not found with these settings is kept for when it is.
    let unplaced = reading.unplaced(scan).into_iter().map(|said| says(said.at, said.text, said.joined.as_ref()));
    let examples = reading.examples();
    let mut letters: BTreeMap<String, Chosen> = BTreeMap::new();
    for choice in choices {
        let is_here = examples.get(&choice.name).is_some_and(|places| places.iter().any(|place| place.0 == scan));
        // Of print, the average alone is what is taken at the start.
        if !is_here || (print && choice.average && choice.examples.is_empty()) {
            continue;
        }
        let here = choice.examples.iter().zip(numbers.of(&choice.name, &choice.examples)).filter(|(place, _)| place.0 == scan);
        let own = here.filter_map(|(place, nth)| Some((kept(on_page.to_scan(lines.get(place.1)?.letters.get(place.2)?.bounds.center()), size), nth)));
        let (examples, mut nth): (Vec<At>, Vec<u32>) = own.unzip();
        if nth.iter().copied().eq((1..).take(nth.len())) {
            nth.clear();
        }
        letters.insert(choice.name.clone(), Chosen { examples, nth, average: choice.average, name: choice.name });
    }
    Some(PageWork {
        kind: if print { Writing::Print } else { Writing::Handwriting },
        script: None,
        sum: Some(sum.to_owned()),
        angle: page.angle,
        invert: page.invert,
        threshold: ink.threshold,
        smallest_dot: ink.smallest_dot.map(|dot| share(dot, f64::from(size.0))),
        lines: lines.iter().enumerate().filter_map(line).chain(unplaced).collect(),
        changes: reading.repairs(scan).iter().map(|repair| change(repair, size)).collect(),
        letters: letters.into_values().collect(),
        outlines,
        damaged: false,
    })
}

fn change(repair: &Repair, size: (u32, u32)) -> LetterChange {
    let At { x, y } = kept(repair.at, size);
    let (change, to, name) = match &repair.change {
        Change::Split(to) => (ChangeKind::Split, *to, None),
        Change::JoinNext => (ChangeKind::JoinNext, None, None),
        Change::NotALetter => (ChangeKind::LeaveOut, None, None),
        Change::Drag(side, to) => {
            let kind = match side {
                Side::Left => ChangeKind::Left,
                Side::Right => ChangeKind::Right,
                Side::Top => ChangeKind::Top,
                Side::Bottom => ChangeKind::Bottom,
            };
            (kind, Some(*to), None)
        }
        Change::Name(name) => (ChangeKind::Name, None, Some(name.clone())),
        Change::Add(to, name) => (ChangeKind::Add, Some(*to), name.clone()),
    };
    let to = to.map(|to| kept(to, size));
    let long = |side: f64, size: u32| share(side, f64::from(size)).clamp(LEAST, BESIDE);
    let piece = |ink: &Rect| {
        let At { x, y } = kept(ink.center(), size);
        [x, y, long(ink.width(), size.0), long(ink.height(), size.1)]
    };
    let pieces = |boxes: &[Rect]| boxes.iter().map(piece).collect();
    let ink = repair.on.as_ref().map(|on| Pieces { own: pieces(&on.own), beside: pieces(&on.beside) });
    LetterChange { x, y, change, to_x: to.map(|to| to.x), to_y: to.map(|to| to.y), name: name.filter(|name| !name.is_empty()), ink }
}

/// `None` for a change that lacks what it needs.
fn repair(one: &LetterChange, size: (u32, u32)) -> Option<Repair> {
    let to = one.to_x.zip(one.to_y).map(|(x, y)| place(At { x, y }, size));
    let change = match one.change {
        ChangeKind::Split => Change::Split(to),
        ChangeKind::JoinNext => Change::JoinNext,
        ChangeKind::LeaveOut => Change::NotALetter,
        ChangeKind::Left => Change::Drag(Side::Left, to?),
        ChangeKind::Right => Change::Drag(Side::Right, to?),
        ChangeKind::Top => Change::Drag(Side::Top, to?),
        ChangeKind::Bottom => Change::Drag(Side::Bottom, to?),
        ChangeKind::Name => Change::Name(one.name.clone().unwrap_or_default()),
        ChangeKind::Add => Change::Add(to?, one.name.clone()),
    };
    let piece = |&[x, y, w, h]: &[f64; 4]| Rect::from_center_size(place(At { x, y }, size), (w * f64::from(size.0), h * f64::from(size.1)));
    let boxes = |pieces: &[[f64; 4]]| pieces.iter().map(piece).collect();
    let on = one.ink.as_ref().map(|ink| On { own: boxes(&ink.own), beside: boxes(&ink.beside) });
    Some(Repair { at: place(At { x: one.x, y: one.y }, size), change, on })
}

/// What a page of `size` pixels is read with.
pub fn settings(work: &PageWork, size: (u32, u32)) -> (page::Settings, ink::Settings) {
    let dot = work.smallest_dot.map(|dot| (dot * f64::from(size.0)).min(1000.0));
    (
        page::Settings { angle: work.angle, invert: work.invert, ..page::Settings::default() },
        ink::Settings { threshold: work.threshold, smallest_dot: dot },
    )
}

/// What [`Reading::restore`] does on a page of `size` pixels.
pub fn before(work: &PageWork, size: (u32, u32)) -> Before {
    // A page from before, whose letters were named by comparing them with fonts, has all letters of several characters.
    let all_known = work.script.is_some();
    let said = |line: &LineWork| {
        let run = |[first, last]: &[u32; 2]| (*first as usize, last.saturating_sub(*first) as usize + 1);
        let joined = line.joined.as_ref().map(|joined| joined.iter().map(run).collect()).or(all_known.then(Vec::new));
        Some(Said { at: place(At { x: line.x, y: line.y }, size), text: line.text()?.to_owned(), joined })
    };
    Before { said: work.lines.iter().filter_map(said).collect(), repairs: work.changes.iter().filter_map(|one| repair(one, size)).collect() }
}

/// The letter a file is called after: `a.png`, `adieresis.png` or `ä.png`; `None` for any other name.
pub fn letter_of_file(data: &GlyphData, file: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_str()?;
    let mut all = stem.nfc();
    if let (Some(one), None) = (all.next(), all.next()) {
        return Some(one.to_string());
    }
    data.lookup(stem, &[]).unicode.and_then(|code| char::from_u32(code.value)).map(String::from)
}

/// The x-height and the height of the capitals of a master, for [`Reading::for_font`].
pub fn heights(font: &Font, master: &str) -> Option<(f64, f64)> {
    let master = font.master(master).ok()?;
    let of = |kind: &str, usual: f64| font.metric_pos(master, kind, usual);
    Some((of(metric::X_HEIGHT, 500.0), of(metric::CAP_HEIGHT, 700.0)))
}
