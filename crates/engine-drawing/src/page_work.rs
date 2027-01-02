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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use glyphcraft_geom::{Point, Rect};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{At, ChangeKind, Chosen, Font, LetterChange, LineWork, OutlineWork, OwnOutline, PageWork, Pieces, Writing, metric, share};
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

/// What the font has of the letters and is not in the reading: the place of each example among the glyphs of its letter, some of them on
/// pages that are not read this time, and what was done for letters in lines without a text.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    known: HashMap<String, Vec<(Place, u32)>>,
    /// The highest number on the pages that are not read.
    elsewhere: HashMap<String, u32>,
    /// By the page.
    left: HashMap<usize, PageWork>,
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

    /// Counts in what the font has for letters of the page `scan` in lines that have no text, neither in `earlier`, the work it has on the
    /// page, nor now: it stays as it was.
    pub fn leave(&mut self, reading: &Reading, scan: usize, earlier: &PageWork) {
        let left = untouched(reading, scan, earlier).unwrap_or_default();
        self.elsewhere(&left);
        self.left.insert(scan, left);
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

/// Puts outlines in the order of the window, so that the file of a page differs only where the work does.
pub fn in_order(all: &mut [OwnOutline]) {
    let by = |own: &OwnOutline| own.example.map_or([f64::NEG_INFINITY; 2], |at| [at.x, at.y]);
    all.sort_by(|a, b| {
        let ([ax, ay], [bx, by]) = (by(a), by(b));
        a.name.cmp(&b.name).then(ax.total_cmp(&bx)).then(ay.total_cmp(&by))
    });
}

/// The letters and outlines of `earlier` that are not in the reading since their line has no text, or since it is not found with these
/// settings: then its text is kept, too. What has no place, an average or a letter for which nothing is taken, goes by the texts that have
/// its characters and by the letters somebody named so.
fn untouched(reading: &Reading, scan: usize, earlier: &PageWork) -> Option<PageWork> {
    let (size, page) = reading.size(scan).zip(reading.page(scan)).filter(|_| kind_of(earlier) == reading.kind())?;
    let lines = reading.lines(scan);
    let line_at = |at: At| reading.line_at(scan, place(at, size));
    let told: HashSet<usize> =
        earlier.lines.iter().filter(|line| line.text().is_some()).filter_map(|line| line_at(At { x: line.x, y: line.y })).collect();
    let is_free = |n: usize| !told.contains(&n) && lines.get(n).is_some_and(|line| line.typed.is_none());
    let on_page = |at: At| page.from_scan(place(at, size));
    // A place in a letter: high ones stand far above the baseline.
    let around = |point: Point| {
        let off = |n: usize| lines.get(n).map_or(f64::MAX, |line| (line.bounds.center().y - point.y).abs());
        (0..lines.len()).filter(|n| lines.get(*n).is_some_and(|line| line.bounds.contains(point))).min_by(|a, b| off(*a).total_cmp(&off(*b)))
    };
    let unplaced = reading.unplaced(scan);
    let is_unplaced = |line: &LineWork| unplaced.iter().any(|said| said.at == place(At { x: line.x, y: line.y }, size));
    let is_left = |at: At| {
        let point = on_page(at);
        if let Some(n) = around(point) {
            return is_free(n) && lines.get(n).is_some_and(|line| !line.letters.iter().any(|letter| letter.bounds.contains(point)));
        }
        let off = |line: &LineWork| {
            let own = on_page(At { x: line.x, y: line.y });
            (own.y - point.y).abs() + 0.05 * (own.x - point.x).abs()
        };
        let own = earlier.lines.iter().filter(|line| line.text().is_some()).min_by(|a, b| off(a).total_cmp(&off(b)));
        own.is_some_and(is_unplaced)
    };
    let examples = reading.examples();
    let some_free = (0..lines.len()).any(is_free);
    let stays = |name: &str| {
        if examples.get(name).is_some_and(|places| places.iter().any(|place| place.0 == scan)) {
            return false;
        }
        // `1.osf` is a 1 in the text, and `a.sc`, a small capital, an A.
        let (chars, form) = name.find('.').filter(|at| *at > 0).and_then(|at| name.split_at_checked(at)).unwrap_or((name, ""));
        let chars = if form.starts_with(".sc") { chars.to_uppercase() } else { chars.to_owned() };
        let says = |line: &&LineWork| line.text().is_some_and(|text| text.split_whitespace().collect::<String>().contains(&chars));
        let (lost, there): (Vec<&LineWork>, Vec<&LineWork>) = earlier.lines.iter().filter(says).partition(|line| is_unplaced(line));
        let of_name = earlier.letters.iter().filter(|one| one.name == name).flat_map(|one| &one.examples);
        if !lost.is_empty() || of_name.copied().any(is_left) {
            return true;
        }
        let mut by_hand = earlier.changes.iter().filter(|one| one.name.as_deref() == Some(name)).peekable();
        if by_hand.peek().is_some() {
            return by_hand.any(|one| around(on_page(At { x: one.x, y: one.y })).is_some_and(is_free));
        }
        some_free && there.is_empty()
    };
    let letter = |one: &Chosen| {
        let (nth, examples): (Vec<u32>, Vec<At>) = one.in_order().filter(|(_, at)| is_left(*at)).unzip();
        let stays = !examples.is_empty() || (one.examples.is_empty() && stays(&one.name));
        stays.then(|| Chosen { name: one.name.clone(), average: one.average, examples, nth })
    };
    let own = earlier.outlines.own.iter().filter(|own| own.example.map_or_else(|| stays(&own.name), is_left));
    Some(PageWork {
        letters: earlier.letters.iter().filter_map(letter).collect(),
        outlines: OutlineWork { own: own.cloned().collect(), ..OutlineWork::default() },
        ..PageWork::default()
    })
}

/// What somebody did on the page `scan`. `choices` are those of all letters, whatever page they are on; `outlines` belong to this page.
/// `sum` is the checksum of its file, `numbers` has what the font had before. `None` when there is no such page. [`PageWork::check`] says whether the font can hold it.
pub fn of(
    reading: &Reading,
    scan: usize,
    sum: &str,
    (choices, numbers): (impl IntoIterator<Item = Choice>, &Numbers),
    mut outlines: OutlineWork,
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
    let left = numbers.left.get(&scan);
    let mut left_letters: BTreeMap<&str, &Chosen> = left.into_iter().flat_map(|left| &left.letters).map(|one| (one.name.as_str(), one)).collect();
    let chosen = |name: &str, average: bool, mut examples: Vec<(u32, At)>| {
        examples.sort_by_key(|(nth, _)| *nth);
        let (mut nth, examples): (Vec<u32>, Vec<At>) = examples.into_iter().unzip();
        if nth.iter().copied().eq((1..).take(nth.len())) {
            nth.clear();
        }
        Chosen { name: name.to_owned(), average, examples, nth }
    };
    let mut letters: BTreeMap<String, Chosen> = BTreeMap::new();
    for choice in choices {
        let is_here = examples.get(&choice.name).is_some_and(|places| places.iter().any(|place| place.0 == scan));
        if !is_here {
            continue;
        }
        let others = left_letters.remove(choice.name.as_str());
        // Of print, the average alone is what is taken at the start.
        if print && choice.average && choice.examples.is_empty() && others.is_none() {
            continue;
        }
        let here = choice.examples.iter().zip(numbers.of(&choice.name, &choice.examples)).filter(|(place, _)| place.0 == scan);
        let own = here.filter_map(|(place, nth)| Some((nth, kept(on_page.to_scan(lines.get(place.1)?.letters.get(place.2)?.bounds.center()), size))));
        let examples = own.chain(others.into_iter().flat_map(Chosen::in_order)).collect();
        letters.insert(choice.name.clone(), chosen(&choice.name, choice.average, examples));
    }
    for (name, one) in left_letters {
        letters.entry(name.to_owned()).or_insert_with(|| chosen(name, one.average, one.in_order().collect()));
    }
    for own in left.into_iter().flat_map(|left| &left.outlines.own) {
        if !outlines.own.iter().any(|one| one.name == own.name && one.example == own.example) {
            outlines.own.push(own.clone());
        }
    }
    in_order(&mut outlines.own);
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
    // On a page that is turned, a box can be longer than the scan is wide; its sides stay where a place may be.
    let long = |side: f64, size: u32, middle: f64| {
        let most = 2.0 * (middle + BESIDE).min(1.0 + BESIDE - middle) - 2.0 * LEAST;
        share(side, f64::from(size)).min(most).max(LEAST)
    };
    let piece = |ink: &Rect| {
        let At { x, y } = kept(ink.center(), size);
        [x, y, long(ink.width(), size.0, x), long(ink.height(), size.1, y)]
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
