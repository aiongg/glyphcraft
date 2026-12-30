//! Where every letter of a tab stands: its place on the canvas, with kerning and with long lines wrapped. Made again when the
//! font, the lines, the features or the width change.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::metric;
use glyphcraft_kit::state::{Camera, Features, Line, Mode, Tab, TabId};
use glyphcraft_kit::{Direction as Way, Place, gap, size};
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::layout::{KerningMode, Layout, Line as Laid, Options, layout};
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_textlayout::text::{Item, Text};
use glyphcraft_textlayout::{Direction, LENGTH_RANGE, PreviewShaper, Shaping, bidi, tag};

use crate::features::Compiled;
use crate::{accents, behind};

/// The canvas beside and above the lines, in points.
pub const MARGIN: f64 = 40.0;
/// The room under a row, in points on the screen, while the spacing numbers stand there: three rows of them and the
/// name of the next line's master.
pub const NUMBERS_ROOM: f64 = 68.0;
/// A line wraps at the edge of the window, but never before it is this many em long: a test word of a large line stays whole.
const LONG: f64 = 14.0;
/// The space between a line and the next, in em.
const BETWEEN: f64 = 0.15;
/// The room over a line for its master and its size, in points at actual size.
pub const HEADING: f64 = (size::CONTROL + 2.0 * gap::XS) as f64;
/// The same in em of the smaller of two lines, for large ones: they are mostly seen smaller than their size.
const HEADING_EM: f64 = 0.35;
/// How far a glyph pushes the lines apart at most, in em above the ascender and below the foot of its row. A broken glyph
/// can be much higher.
const MOST_ROOM: f64 = 1.0;

/// The lowest and the highest point of a glyph in a master, in font units; `None` for one without a drawing.
pub(crate) type Reach<'a> = &'a dyn Fn(&str, &str) -> Option<(f64, f64)>;

/// Which way the lines of a tab run. The plan says where everything stands along a line (`x`) and across the lines (`y`),
/// whatever the way; the canvas, which is what the camera looks at, is turned from that for columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Lines,
    /// Each column from top to bottom, the next to its left, or to its right as in Mongolian.
    Columns { rightward: bool },
}

impl Flow {
    pub fn columns(self) -> bool {
        self != Flow::Lines
    }

    /// Where a place of the plan is on the canvas.
    pub fn to_canvas(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Flow::Lines => (x, y),
            Flow::Columns { rightward: true } => (y, x),
            Flow::Columns { rightward: false } => (-y, x),
        }
    }

    pub fn to_plan(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Flow::Lines => (x, y),
            Flow::Columns { rightward: true } => (y, x),
            Flow::Columns { rightward: false } => (y, -x),
        }
    }

    /// A camera as one that looks at the plan: the same view, with its room along and across the lines.
    pub fn plan_camera(self, camera: Camera) -> Camera {
        let [width, height] = camera.room;
        match self {
            Flow::Lines => camera,
            Flow::Columns { rightward: true } => Camera { x: camera.y, y: camera.x, room: [height, width], ..camera },
            Flow::Columns { rightward: false } => Camera { x: camera.y, y: -(camera.x + width / camera.scale), room: [height, width], ..camera },
        }
    }

    pub fn canvas_camera(self, seen: Camera) -> Camera {
        let [along, across] = seen.room;
        match self {
            Flow::Lines => seen,
            Flow::Columns { rightward: true } => Camera { x: seen.y, y: seen.x, room: [across, along], ..seen },
            Flow::Columns { rightward: false } => Camera { x: -(seen.y + across / seen.scale), y: seen.x, room: [across, along], ..seen },
        }
    }
}

/// Where the glyph of a letter in a column has its origin, from where the letter begins and from the middle of the column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub along: f64,
    pub across: f64,
    /// The glyph is drawn on its side, turned clockwise.
    pub lies: bool,
    /// It belongs to a run that lies on its side: it has the spacing and kerning of a line.
    pub sideways: bool,
}

/// A letter on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub at: Place,
    pub glyph: String,
    /// The master it is shown in: its own, or that of its line.
    pub master: String,
    /// Its origin, and its width.
    pub x: f64,
    pub baseline: f64,
    pub advance: f64,
    /// What kerning put between the letter before and this one.
    pub kern: f64,
    /// The further glyphs the features made of this letter.
    pub more: Vec<More>,
    /// Where one reads into it and out of it: its left and its right edge, in a line from right to left the other way round.
    /// The parts of a ligature share its width.
    pub edges: [f64; 2],
    /// A later part of a ligature: the place of the first part, which is drawn. Its own width is 0.
    pub part_of: Option<usize>,
    /// In a column, where its glyph stands; in a line its origin is at `x` on the baseline.
    pub seat: Option<Seat>,
}

/// A further glyph of a letter, with its origin in the plan.
#[derive(Clone, Debug, PartialEq)]
pub struct More {
    pub glyph: String,
    pub x: f64,
    pub baseline: f64,
    /// An accent, which takes no room.
    pub mark: bool,
}

/// The left edge of a letter at `x`, also when further glyphs stand left of its own.
fn left_of(x: f64, more: &[More]) -> f64 {
    more.iter().filter(|more| !more.mark).map(|more| more.x).fold(x, f64::min)
}

impl Letter {
    /// The origin of its glyph.
    pub fn origin(&self) -> (f64, f64) {
        self.seat.map_or((self.x, self.baseline), |seat| (self.x + seat.along, self.baseline + seat.across))
    }

    pub fn lies(&self) -> bool {
        self.seat.is_some_and(|seat| seat.lies)
    }

    /// It has the top, height and bottom of a column, not the sides and width of a line.
    pub fn stands(&self) -> bool {
        self.seat.is_some_and(|seat| !seat.sideways)
    }

    pub fn left(&self) -> f64 {
        left_of(self.x, &self.more)
    }

    pub(crate) fn shift(&mut self, by: f64) {
        self.x += by;
        self.edges = self.edges.map(|edge| edge + by);
        for more in &mut self.more {
            more.x += by;
        }
    }

    fn lower(&mut self, by: f64) {
        self.baseline += by;
        for more in &mut self.more {
            more.baseline += by;
        }
    }

    pub fn right_to_left(&self) -> bool {
        let [into, out] = self.edges;
        into > out
    }
}

/// One row on the canvas: a line of the tab, or a piece of one that wraps.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The line of the tab.
    pub line: usize,
    pub master: String,
    /// Points for one unit of the font.
    pub scale: f64,
    pub baseline: f64,
    pub top: f64,
    pub bottom: f64,
    /// The foot of the boxes of its letters: the descender, in a column its edge. Below it down to `bottom` is only the room
    /// between the lines.
    pub foot: f64,
    /// Its top and its bottom with what its letters draw beyond them, at most [`MOST_ROOM`] of it.
    pub head: f64,
    pub deep: f64,
    /// The first letter of the row in its line.
    pub first: usize,
    pub letters: Vec<Letter>,
    pub right_to_left: bool,
    /// Where the row begins: at its right edge when it is read from right to left.
    pub start: f64,
}

impl Row {
    /// Whether the height `y` is within the boxes of its letters.
    pub fn boxes(&self, y: f64) -> bool {
        (self.top..self.foot).contains(&y)
    }

    /// Its left and its right end.
    pub fn ends(&self) -> (f64, f64) {
        self.letters
            .iter()
            .fold((self.start, self.start), |(left, right), letter| (left.min(letter.left()), right.max(letter.left() + letter.advance)))
    }

    /// Where the cursor before the letter `at` of this row stands. Between two directions it stands at the letter that is
    /// read as the row is, so that no two places of the cursor look the same.
    pub fn gap(&self, at: usize) -> f64 {
        let as_row = |letter: &&Letter| letter.edges[0] == letter.edges[1] || letter.right_to_left() == self.right_to_left;
        let (before, after) = (at.checked_sub(1).and_then(|before| self.letters.get(before)), self.letters.get(at));
        match (before, after) {
            (_, Some(after)) if as_row(&after) => after.edges[0],
            (Some(before), _) if as_row(&before) => before.edges[1],
            (Some(_), Some(after)) => after.edges[0],
            (None, _) => self.start,
            (Some(_), None) if self.right_to_left => self.ends().0,
            (Some(_), None) => self.ends().1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub flow: Flow,
    pub rows: Vec<Row>,
    /// Columns only: the same text set as lines, for what shows it side by side.
    pub level: Vec<Row>,
}

impl Plan {
    pub fn letter(&self, at: Place) -> Option<(&Row, &Letter)> {
        self.rows.iter().filter(|row| row.line == at.line).find_map(|row| Some((row, row.letters.iter().find(|letter| letter.at == at)?)))
    }

    /// The row at the height `y`: the nearest one above or below the lines.
    pub fn row_at(&self, y: f64) -> Option<&Row> {
        self.rows.iter().find(|row| y < row.bottom).or_else(|| self.rows.last())
    }

    /// The letters in whose boxes a point is, from the ascender to the descender: several where kerning lays one box over
    /// another.
    pub fn letters_at(&self, x: f64, y: f64) -> impl Iterator<Item = &Letter> {
        let row = self.row_at(y).filter(|row| row.boxes(y));
        let letters = row.into_iter().flat_map(|row| &row.letters);
        letters.filter(move |letter| x >= letter.left() && x < letter.left() + letter.advance)
    }

    /// The letter under a point.
    pub fn letter_at(&self, x: f64, y: f64) -> Option<Place> {
        self.letters_at(x, y).next().map(|letter| letter.at)
    }

    /// The place of the cursor behind all letters of a ligature that begins at `first`; `None` for any other letter.
    pub fn behind_ligature(&self, first: Place) -> Option<usize> {
        let (row, _) = self.letter(first)?;
        let last = row.letters.iter().filter(|letter| letter.part_of == Some(first.letter)).map(|letter| letter.at.letter).max()?;
        Some(last.saturating_add(1))
    }

    /// The gap nearest to a point: before which letter of which line the cursor goes.
    pub fn gap_at(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let row = self.row_at(y)?;
        // Of several at one place the last: marks without a width stay with the letter before them.
        let near = (0..=row.letters.len()).rev().min_by(|a, b| (row.gap(*a) - x).abs().total_cmp(&(row.gap(*b) - x).abs()))?;
        Some((row.line, row.first.saturating_add(near)))
    }

    /// The cursor one step to the right or to the left on the screen; `None` where the tab's own order says it, at the end
    /// of a row and in a row that is read in one direction.
    pub fn beside(&self, line: usize, at: usize, right: bool) -> Option<usize> {
        let (now, row) = self.caret(line, at)?;
        let wide = || row.letters.iter().filter(|letter| letter.edges[0] != letter.edges[1]);
        if wide().all(|letter| letter.right_to_left() == row.right_to_left) {
            return None;
        }
        let gaps = (0..=row.letters.len()).rev().map(|gap| (row.first.saturating_add(gap), row.gap(gap)));
        let ahead = gaps.map(|(gap, x)| (gap, if right { x - now } else { now - x })).filter(|(_, away)| *away > 0.01);
        ahead.min_by(|(_, a), (_, b)| a.total_cmp(b)).map(|(gap, _)| gap)
    }

    /// Whether the letters at a cursor are read from right to left.
    pub fn reads_left(&self, line: usize, at: usize) -> bool {
        let Some((_, row)) = self.caret(line, at) else { return false };
        let of = |letter: Option<usize>| letter.and_then(|letter| self.letter(Place { line, letter })).map(|(_, letter)| letter.right_to_left());
        match (of(at.checked_sub(1)), of(Some(at))) {
            (Some(before), Some(after)) if before != after => row.right_to_left,
            (before, after) => before.or(after).unwrap_or(row.right_to_left),
        }
    }

    /// What is seen where the features made another glyph of a letter: of these places those, with what was typed there.
    pub fn shown(&self, tab: &Tab, places: impl Iterator<Item = Place>) -> Vec<(Place, String, String)> {
        let other = places.filter_map(|place| {
            let (row, letter) = self.letter(place)?;
            let drawn = match letter.part_of {
                Some(first) => row.letters.iter().find(|letter| letter.at.letter == first)?,
                None => letter,
            };
            let typed = tab.letter(place).filter(|typed| *typed != drawn.glyph)?;
            Some((place, typed.to_owned(), drawn.glyph.clone()))
        });
        other.collect()
    }

    /// Where the cursor before the letter `at` of `line` stands: x, and its row.
    pub fn caret(&self, line: usize, at: usize) -> Option<(f64, &Row)> {
        let row = self.rows.iter().rfind(|row| row.line == line && row.first <= at)?;
        Some((row.gap(at.saturating_sub(row.first)), row))
    }
}

/// What a plan was made from.
struct Of {
    font: (u64, u64),
    tab: TabId,
    lines: Vec<Line>,
    width: u64,
    under: u64,
    kerned: bool,
    direction: Way,
    features: Features,
    compiled: Option<Rc<Compiled>>,
    height: u64,
    /// The letter that stands upright to be drawn.
    upright: Option<Place>,
}

impl Of {
    fn compiled_is(&self, other: Option<&Rc<Compiled>>) -> bool {
        match (&self.compiled, other) {
            (Some(own), Some(other)) => Rc::ptr_eq(own, other),
            (own, other) => own.is_none() && other.is_none(),
        }
    }
}

/// The plan of the tab seen last, and the kerning of its font.
#[derive(Default)]
pub struct Kept {
    of: Option<Of>,
    plan: Arc<Plan>,
    kerning: Option<KernIndex>,
}

impl Kept {
    /// The plan made last; an empty one before the first.
    pub(crate) fn last(&self) -> Arc<Plan> {
        Arc::clone(&self.plan)
    }

    /// The kerning the plan was made with.
    pub(crate) fn kerning(&self) -> Option<&KernIndex> {
        self.kerning.as_ref()
    }

    /// `compiled` is the last compile of the features; without one the letters stand as they were typed.
    /// `held`: a drag goes on in the open letter, so what it changes in the font moves no letter until it ends.
    /// `under`: the least room between a row and the next, on the canvas.
    pub(crate) fn of(
        &mut self,
        (doc, reach): (&DocState, Reach<'_>),
        tab: &Tab,
        ((width, height), under): ((f64, f64), f64),
        upright: Option<Place>,
        compiled: Option<&Rc<Compiled>>,
        held: bool,
    ) -> Arc<Plan> {
        let font = (doc.id, doc.revision);
        let kerned = tab.mode != Mode::Spacing;
        let columns = tab.direction == Way::TopToBottom;
        // Only a column changes with its height and with the letter that is drawn.
        let height = if columns { height } else { 0.0 };
        let upright = upright.filter(|_| columns);
        let same = |of: &Of| {
            (of.font.0, of.tab, of.width, of.under, of.kerned) == (font.0, tab.id, width.to_bits(), under.to_bits(), kerned)
                && (held || of.font.1 == font.1 && of.compiled_is(compiled))
                && of.direction == tab.direction
                && of.features == tab.features
                && of.lines == tab.lines()
                && (of.height, of.upright) == (height.to_bits(), upright)
        };
        if self.of.as_ref().is_some_and(same) {
            return Arc::clone(&self.plan);
        }
        if self.kerning.as_ref().is_none_or(|index| !index.is_current(&doc.font)) {
            self.kerning = Some(KernIndex::new(&doc.font));
        }
        let index = self.kerning.as_ref();
        let active: Vec<Tag> = tab.features.on.iter().filter_map(|on| tag(on)).collect();
        let localized = tab.features.language.as_ref().and_then(|(script, language)| Some((tag(script)?, tag(language)?)));
        let set = Set {
            direction: tab.direction,
            index: index.filter(|_| kerned),
            compiled: compiled.map(Rc::as_ref),
            active: &active,
            localized,
            under,
            reach,
        };
        self.plan = Arc::new(if columns { columned(doc, tab.lines(), height, upright, &set) } else { made(doc, tab.lines(), width, &set) });
        self.of = Some(Of {
            font,
            tab: tab.id,
            lines: tab.lines().to_vec(),
            width: width.to_bits(),
            under: under.to_bits(),
            kerned,
            direction: tab.direction,
            features: tab.features.clone(),
            compiled: compiled.cloned(),
            height: height.to_bits(),
            upright,
        });
        Arc::clone(&self.plan)
    }
}

/// How the lines are set.
#[derive(Clone, Copy)]
struct Set<'a> {
    direction: Way,
    index: Option<&'a KernIndex>,
    compiled: Option<&'a Compiled>,
    active: &'a [Tag],
    localized: Option<(Tag, Tag)>,
    under: f64,
    reach: Reach<'a>,
}

impl<'a> Set<'a> {
    /// The names of the accents, which stand on the letter before them.
    fn marks(&self) -> Option<&'a HashSet<String>> {
        self.compiled.map(|compiled| &compiled.marks)
    }

    fn shaping(&self, master: &str) -> Option<Shaping<'a>> {
        let shaper: &'a PreviewShaper = self.compiled?.shaper_for(master)?;
        Some(Shaping { shaper, active: self.active, localized: self.localized })
    }
}

/// A letter of a line. One the font lacks takes its character, and with it its direction, from the glyph data.
fn item(doc: &DocState, name: &str) -> Item {
    let typed = if doc.font.glyph(name).is_none() { behind::character(name) } else { None };
    Item::Glyph { name: Arc::from(name), typed }
}

/// Whether a line is read from right to left: as the tab says, else by its first letter that has a direction.
fn from_right(doc: &DocState, line: &Line, way: Way) -> bool {
    match way {
        Way::LeftToRight => false,
        Way::RightToLeft => true,
        Way::TopToBottom => false,
        Way::Automatic => {
            let letters = line.letters.iter().map(|name| bidi::char_of(&doc.font, &item(doc, name), None));
            letters.into_iter().find(|c| c.is_alphabetic()).is_some_and(bidi::is_strong_rtl)
        }
    }
}

fn made(doc: &DocState, lines: &[Line], width: f64, set: &Set<'_>) -> Plan {
    let mut rows: Vec<Row> = Vec::new();
    // The bottom of the row before, its lowest ink, and the size of its line.
    let mut last: Option<(f64, f64, f64)> = None;
    let mut known: HashMap<(String, String), Option<(f64, f64)>> = HashMap::new();
    for (at, line) in lines.iter().enumerate() {
        let scale = line.size / f64::from(doc.font.units_per_em.max(1));
        let first = doc.font.masters.first().map(|master| master.id.as_str());
        let Some(master) = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).or(first) else { continue };
        let room = ((width - 2.0 * MARGIN).max(line.size * LONG) / scale).min(*LENGTH_RANGE.end());
        let right_to_left = from_right(doc, line, set.direction);
        let laid = match laid_out(doc, line, master, room, set, right_to_left) {
            Ok(laid) => laid,
            Err(e) => {
                log::warn!("line {at}: {e}");
                continue;
            }
        };
        let height = laid.line_height * scale;
        let below = {
            let usual = -0.2 * f64::from(doc.font.units_per_em);
            let descender = doc.font.master(master).map_or(usual, |master| doc.font.metric_pos(master, metric::DESCENDER, usual));
            -descender * scale
        };
        // Where a line begins: at the left, or at the right edge of the window, farther right only for a longer line.
        let longest = laid.lines.iter().map(|own| own.length).fold(0.0, f64::max) * scale;
        let start = MARGIN + if right_to_left { longest.max(width - 2.0 * MARGIN) } else { 0.0 };
        for own in &laid.lines {
            let mut letters = lettered(doc, (line, master), (&laid, own), set.marks(), (at, start, scale));
            if let Some(marks) = set.marks() {
                let placed = |master: &str| set.compiled.and_then(|compiled| compiled.placed_in(master));
                accents::place(&doc.font, placed, marks, (&line.letters, &line.apart), scale, &mut letters);
            }
            let (ascent, most) = (laid.ascender * scale, line.size * MOST_ROOM);
            let (high, low) = inked(&letters, scale, |glyph, master| {
                *known.entry((glyph.to_owned(), master.to_owned())).or_insert_with(|| (set.reach)(glyph, master))
            });
            let over = (high - ascent).min(most).max(0.0);
            let top = match last {
                None => MARGIN + over,
                Some((bottom, ink, size)) => {
                    // Under every row are its spacing numbers, over the first of a line its master and its size.
                    let (space, clear) = if rows.last().is_some_and(|row| row.line == at) {
                        let space = (set.under - size * BETWEEN).max(0.0);
                        (space, (bottom + space).max(ink))
                    } else {
                        (set.under.max(size * BETWEEN), (bottom + set.under).max(ink + HEADING.max(line.size.min(size) * HEADING_EM)))
                    };
                    (bottom + space).max(clear + over)
                }
            };
            let (baseline, bottom) = (top + ascent, top + height);
            for letter in &mut letters {
                letter.lower(baseline);
            }
            let ink = (baseline + low).min(bottom + most);
            last = Some((bottom, ink, line.size));
            rows.push(Row {
                line: at,
                master: master.to_owned(),
                scale,
                baseline,
                top,
                bottom,
                foot: baseline + below,
                head: top - over,
                deep: bottom.max(ink),
                first: own.items.start,
                letters,
                right_to_left,
                start,
            });
        }
    }
    Plan { flow: Flow::Lines, rows, level: Vec::new() }
}

/// Whether the text is written in columns that follow one another to the right: by its first letter with a direction.
fn rightward(doc: &DocState, lines: &[Line]) -> bool {
    let letters = lines.iter().flat_map(|line| &line.letters).map(|name| bidi::char_of(&doc.font, &item(doc, name), None));
    letters.into_iter().find(|c| c.is_alphabetic()).is_some_and(|c| ('\u{1800}'..='\u{18AF}').contains(&c))
}

/// The columns. `height`: of the window, where a long line breaks. `upright`: the letter that stands upright to be drawn.
fn columned(doc: &DocState, lines: &[Line], height: f64, upright: Option<Place>, set: &Set<'_>) -> Plan {
    const VERT: Tag = Tag::new(b"vert");
    const VRT2: Tag = Tag::new(b"vrt2");
    let flow = Flow::Columns { rightward: rightward(doc, lines) };
    let toward = if flow == (Flow::Columns { rightward: true }) { 1.0 } else { -1.0 };
    let mut rows: Vec<Row> = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    let start = MARGIN + HEADING;
    for (at, line) in lines.iter().enumerate() {
        let scale = line.size / f64::from(doc.font.units_per_em.max(1));
        let first = doc.font.masters.first().map(|master| master.id.as_str());
        let Some(master) = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).or(first) else { continue };
        let room = ((height - start - MARGIN).max(line.size * LONG) / scale).min(*LENGTH_RANGE.end());
        // The forms for columns come by themselves: `vrt2` holds all of `vert`.
        let turns = set.compiled.and_then(|compiled| compiled.shaper_for(master)).is_some_and(|shaper| shaper.features().contains(&VRT2));
        let mut active = set.active.to_vec();
        active.push(if turns { VRT2 } else { VERT });
        let laid = match laid_out(doc, line, master, room, &Set { active: &active, ..*set }, false) {
            Ok(laid) => laid,
            Err(e) => {
                log::warn!("line {at}: {e}");
                continue;
            }
        };
        let wide = laid.line_height * scale;
        let master_of = |item: usize| line.own.get(&item).filter(|id| doc.font.master(id).is_ok()).map_or(master, String::as_str);
        // From the baseline of a letter on its side to the middle of its column.
        let drawn = doc.font.master(master).ok();
        let half = drawn.map_or(0.0, |drawn| {
            let upm = f64::from(doc.font.units_per_em);
            let (up, down) = (doc.font.metric_pos(drawn, metric::ASCENDER, upm * 0.8), doc.font.metric_pos(drawn, metric::DESCENDER, -upm * 0.2));
            (up + down) / 2.0
        });
        for own in &laid.lines {
            let top = last.map_or(MARGIN, |(bottom, size)| bottom + set.under.max(size.min(line.size) * BETWEEN));
            let (middle, bottom) = (top + wide / 2.0, top + wide);
            let mut letters: Vec<Letter> = Vec::new();
            // What an upright letter takes more than the lying one.
            let mut grown = 0.0;
            for item in own.items.clone() {
                let (Some(placed), Some(typed)) = (laid.placed.get(item), line.letters.get(item)) else { continue };
                let place = Place { line: at, letter: item };
                let lies = laid.lies.get(item).copied().unwrap_or(false);
                let x = start + placed.offset * scale + grown;
                let mut advance = (placed.advance - placed.spacing) * scale;
                let glyph = placed.glyph.as_ref().map_or_else(|| typed.clone(), |glyph| glyph.to_string());
                let stands = lies && upright == Some(place);
                let seat = if stands {
                    // It stands upright, in a square of its column.
                    let room = advance.max(wide);
                    let width = doc.font.glyph(&glyph).and_then(|glyph| glyph.layer(master_of(item))).map_or(0.0, |layer| layer.width * scale);
                    let along = room / 2.0 + half * scale;
                    grown += room - advance;
                    advance = room;
                    Seat { along, across: -toward * width / 2.0, lies: false, sideways: true }
                } else if lies {
                    Seat { along: 0.0, across: -toward * half * scale, lies, sideways: true }
                } else {
                    let along = (-placed.y - placed.offset) * scale;
                    Seat { along, across: toward * (placed.x - own.baseline) * scale, lies, sideways: false }
                };
                let more = placed.extra.iter().map(|(name, gx, gy)| More {
                    glyph: name.to_string(),
                    x: start - gy * scale + grown,
                    baseline: middle + if lies { seat.across } else { toward * (gx - own.baseline) * scale },
                    mark: set.marks().is_some_and(|marks| marks.contains(&**name)),
                });
                letters.push(Letter {
                    at: place,
                    glyph,
                    master: master_of(item).to_owned(),
                    x,
                    baseline: middle,
                    advance,
                    kern: placed.kern * scale,
                    more: more.collect(),
                    edges: [x, x + advance],
                    part_of: None,
                    seat: Some(seat),
                });
            }
            last = Some((bottom, line.size));
            rows.push(Row {
                line: at,
                master: master.to_owned(),
                scale,
                baseline: middle,
                top,
                bottom,
                foot: bottom,
                head: top,
                deep: bottom,
                first: own.items.start,
                letters,
                right_to_left: false,
                start,
            });
        }
    }
    let level = made(doc, lines, *LENGTH_RANGE.end(), &Set { direction: Way::LeftToRight, ..*set }).rows;
    Plan { flow, rows, level }
}

/// How far letters on the baseline 0 reach above it and below it.
fn inked(letters: &[Letter], scale: f64, mut reach: impl FnMut(&str, &str) -> Option<(f64, f64)>) -> (f64, f64) {
    let (mut high, mut low) = (0.0, 0.0);
    for letter in letters.iter().filter(|letter| letter.part_of.is_none()) {
        let more = letter.more.iter().map(|more| (&more.glyph, more.baseline));
        for (glyph, baseline) in more.chain([(&letter.glyph, letter.baseline)]) {
            if let Some((lowest, highest)) = reach(glyph, &letter.master) {
                high = f64::max(high, highest * scale - baseline);
                low = f64::max(low, baseline - lowest * scale);
            }
        }
    }
    (high, low)
}

/// The letters of a row, on the baseline 0. `start` is where the line of the layout begins on the canvas.
fn lettered(
    doc: &DocState,
    (line, master): (&Line, &str),
    (laid, own): (&Layout, &Laid),
    marks: Option<&HashSet<String>>,
    (at, start, scale): (usize, f64, f64),
) -> Vec<Letter> {
    let mut letters: Vec<Letter> = Vec::new();
    // The place among `letters` of the last one that is drawn, and how many parts of a ligature follow it.
    let mut first = 0usize;
    let mut parts = 0usize;
    for item in own.items.clone() {
        let (Some(placed), Some(typed)) = (laid.placed.get(item), line.letters.get(item)) else { continue };
        let x = start + placed.x * scale;
        // A letter the font has and that isn't drawn went into the ligature before it.
        let part = placed.glyph.is_none() && !letters.is_empty() && doc.font.glyph(typed).is_some();
        let advance = (placed.advance - placed.spacing) * scale;
        let height = |y: f64| (own.baseline - y) * scale;
        let more = placed.extra.iter().map(|(name, x, y)| More {
            glyph: name.to_string(),
            x: start + x * scale,
            baseline: height(*y),
            mark: marks.is_some_and(|marks| marks.contains(&**name)),
        });
        let more: Vec<More> = more.collect();
        let left = left_of(x, &more);
        let edges = if laid.run_direction(item) == Direction::Rtl { [left + advance, left] } else { [left, left + advance] };
        letters.push(Letter {
            at: Place { line: at, letter: item },
            glyph: placed.glyph.as_ref().map_or_else(|| typed.clone(), |glyph| glyph.to_string()),
            master: line.own.get(&item).filter(|id| doc.font.master(id).is_ok()).map_or(master, String::as_str).to_owned(),
            x,
            baseline: height(placed.y),
            advance,
            kern: if placed.cursive { 0.0 } else { placed.kern * scale },
            more,
            edges,
            part_of: None,
            seat: None,
        });
        if part {
            parts = parts.saturating_add(1);
            share(&mut letters, first, parts);
        } else {
            (first, parts) = (letters.len().saturating_sub(1), 0);
        }
    }
    letters
}

/// The letter at `first` is a ligature that shows `parts` more letters after it: each gets its share of the width.
fn share(letters: &mut [Letter], first: usize, parts: usize) {
    let Some(ligature) = letters.get(first) else { return };
    let (place, right_to_left) = (ligature.at.letter, ligature.right_to_left());
    let (into, out) = if right_to_left { (ligature.x + ligature.advance, ligature.x) } else { (ligature.x, ligature.x + ligature.advance) };
    let step = (out - into) / parts.saturating_add(1) as f64;
    let mut from = into;
    for (at, letter) in letters.iter_mut().skip(first).enumerate() {
        letter.edges = [from, from + step];
        from += step;
        letter.part_of = (at > 0).then_some(place);
    }
}

fn laid_out(doc: &DocState, line: &Line, master: &str, room: f64, set: &Set<'_>, right_to_left: bool) -> Result<Layout, String> {
    let mut text = Text::new();
    text.insert(0, line.letters.iter().map(|name| item(doc, name)).collect()).map_err(|e| e.to_string())?;
    let kerning = if set.index.is_some() { KerningMode::Kerning } else { KerningMode::None };
    let own = |master: &str| set.compiled?.shaper_for(master);
    let options = Options {
        direction: match set.direction {
            Way::TopToBottom => Direction::Vertical,
            _ if right_to_left => Direction::Rtl,
            _ => Direction::Ltr,
        },
        page_columns: true,
        bidi: set.direction == Way::Automatic,
        cursive: true,
        shaping: set.shaping(master),
        shapers: Some(&own),
        kerning,
        line_width: room,
        single_line: false,
        index: set.index,
        masters: Some(&line.own),
        apart: Some(&line.apart),
        ..Options::default()
    };
    layout(&doc.font, master, &text, &options).map_err(|e| e.to_string())
}
