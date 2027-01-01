//! The work on a page of a scan, from a reading to what the font keeps ([`PageWork`]) and back. The window Trace Pages and
//! `file.tracePages` keep the same.
//!
//! | Step | Function |
//! |---|---|
//! | What was set, typed, repaired and chosen on a page | [`of`] |
//! | What to read the page with | [`settings`] |
//! | What to do on it then | [`before`] |
//!
//! A font holds places as shares of the scan, a reading holds them in its pixels.

use std::collections::{BTreeMap, HashMap};

use glyphcraft_geom::Point;
use glyphcraft_model::{At, ChangeKind, Chosen, LetterChange, LineWork, OutlineWork, PageWork, Writing, share};
use glyphcraft_scan::drawn::Choice;
use glyphcraft_scan::forms;
use glyphcraft_scan::reading::{Before, Change, Place, Reading, Repair, Said, Side, UNKNOWN};
use glyphcraft_scan::scripts::Script;
use glyphcraft_scan::{Kind, ink, page};

/// Farther outside of the scan than its own width and height nothing is kept.
const BESIDE: f64 = 1.0;

pub fn script_id(script: Script) -> &'static str {
    match script {
        Script::Latin => "latin",
        Script::Greek => "greek",
        Script::Cyrillic => "cyrillic",
        Script::Hebrew => "hebrew",
    }
}

pub fn script_of(id: &str) -> Option<Script> {
    Script::ALL.into_iter().find(|script| script_id(*script) == id)
}

pub fn kind_of(work: &PageWork) -> Kind {
    match work.kind {
        Writing::Print => Kind::Print,
        Writing::Handwriting => Kind::Handwriting,
    }
}

/// The label of each of the pages that were read together, told by the checksum of its file, its number, and the label it came with from
/// the font: that one stays, and a new page joins the first of them. None for a single new page. The order of the pages counts for nothing.
pub fn sets_of<'a>(pages: impl IntoIterator<Item = (&'a str, usize, Option<&'a str>)>) -> Vec<Option<String>> {
    let pages: Vec<_> = pages.into_iter().collect();
    let common = pages.iter().filter_map(|(.., set)| *set).min().map(str::to_owned).or_else(|| set_of(&pages));
    pages.iter().map(|(.., set)| set.map(str::to_owned).or_else(|| common.clone())).collect()
}

fn set_of(pages: &[(&str, usize, Option<&str>)]) -> Option<String> {
    let mut all: Vec<String> = pages.iter().map(|(sum, page, _)| format!("{sum}#{page}")).collect();
    all.sort();
    (all.len() > 1).then(|| crate::links::sum_of(all.join("\n").as_bytes()).chars().take(12).collect())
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
    script: Script,
    (set, sum): (Option<&str>, &str),
    (choices, numbers): (impl IntoIterator<Item = Choice>, &Numbers),
    outlines: OutlineWork,
) -> Option<PageWork> {
    let size = reading.size(scan)?;
    let (page, ink) = reading.set_by_hand(scan)?;
    let on_page = reading.page(scan)?;
    let lines = reading.lines(scan);
    let print = reading.kind() == Kind::Print;
    let line = |(n, line): (usize, &glyphcraft_scan::reading::Line)| {
        let At { x, y } = kept(reading.middle(scan, n)?, size);
        // A line with a letter that has no name is read anew.
        let read = (line.typed.is_none() && !line.text.is_empty() && !line.text.contains(UNKNOWN)).then(|| line.text.clone());
        let joined = || line.joined.iter().filter_map(|&(at, count)| Some([u32::try_from(at).ok()?, u32::try_from(at + count - 1).ok()?])).collect();
        (line.typed.is_some() || read.is_some()).then(|| LineWork { x, y, typed: line.typed.clone(), read, joined: joined() })
    };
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
        script: script_id(script).to_owned(),
        set: set.map(str::to_owned),
        sum: Some(sum.to_owned()),
        angle: page.angle,
        invert: page.invert,
        threshold: ink.threshold,
        smallest_dot: ink.smallest_dot.map(|dot| share(dot, f64::from(size.0))),
        lines: lines.iter().enumerate().filter_map(line).collect(),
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
    LetterChange { x, y, change, to_x: to.map(|to| to.x), to_y: to.map(|to| to.y), name: name.filter(|name| !name.is_empty()) }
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
    Some(Repair { at: place(At { x: one.x, y: one.y }, size), change })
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
    let lines = |text: fn(&LineWork) -> Option<&String>| {
        let said = |line: &LineWork| {
            let joined = line.joined.iter().map(|[first, last]| (*first as usize, last.saturating_sub(*first) as usize + 1)).collect();
            Some(Said { at: place(At { x: line.x, y: line.y }, size), text: text(line)?.clone(), joined })
        };
        work.lines.iter().filter_map(said).collect()
    };
    let named = |one: &Chosen| {
        let (text, form) = forms::parted(&one.name);
        // On the page a small capital is the capital.
        let name = if form == forms::SMALL_CAPITAL { text.to_uppercase() } else { text.to_owned() };
        one.examples.iter().map(move |at| (place(*at, size), name.clone())).collect::<Vec<_>>()
    };
    Before {
        typed: lines(|line| line.typed.as_ref()),
        read: lines(|line| line.read.as_ref()),
        repairs: work.changes.iter().filter_map(|one| repair(one, size)).collect(),
        names: work.letters.iter().flat_map(named).collect(),
    }
}
