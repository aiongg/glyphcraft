//! One tab: its lines, the cursor, the open letter and what of it is seen.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_model::LayerSide;
use glyphcraft_tools::{Selection, ShapeId};
use serde::{Deserialize, Serialize};

use crate::past::{Kind, Past, Seen, Stood};
use crate::{MAX_LETTERS, MAX_LINES, TabId};

/// The size a new line has, in points for one em.
pub(crate) const LINE_SIZE: f64 = 120.0;

/// One line of a tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Glyph names.
    pub letters: Vec<String>,
    /// The id of the master it shows; `None` for the font's first.
    pub master: Option<String>,
    /// Points for one em while all lines are seen.
    pub size: f64,
    /// The places of *Add Placeholder*: their letter is always the one that is edited.
    pub placeholders: BTreeSet<usize>,
    /// The letters that are shown in another master than the line: their places, each with the id of the master.
    pub own: BTreeMap<usize, String>,
    /// The letters a list of pairs put here, in a line of its own. While they are still its letters, the next pair takes
    /// their place.
    pub shows: Option<Vec<String>>,
    /// The places whose letter the features don't join to the one before: a letter that was added beside another stays
    /// a letter of its own, and both can be opened.
    pub apart: BTreeSet<usize>,
}

impl Line {
    pub fn new(letters: Vec<String>) -> Line {
        Line { letters, master: None, size: LINE_SIZE, placeholders: BTreeSet::new(), own: BTreeMap::new(), shows: None, apart: BTreeSet::new() }
    }

    /// The id of the master the letter at `at` is shown in; `None` for the font's first.
    pub fn master_of(&self, at: usize) -> Option<&str> {
        self.own.get(&at).or(self.master.as_ref()).map(String::as_str)
    }

    /// The letters around `at` that are the same as it, where they are shown in several masters, as *Show All Masters* puts
    /// them side by side.
    fn side_by_side(&self, at: usize) -> Option<std::ops::Range<usize>> {
        let run = self.same_beside(at)?;
        let mut others = run.clone().map(|place| self.master_of(place));
        let first = others.next()?;
        others.any(|other| other != first).then_some(run)
    }

    fn same_beside(&self, at: usize) -> Option<std::ops::Range<usize>> {
        let letter = self.letters.get(at)?;
        let before = self.letters.iter().take(at).rev().take_while(|other| *other == letter).count();
        let after = self.letters.iter().skip(at).take_while(|other| *other == letter).count();
        Some(at.saturating_sub(before)..at.saturating_add(after))
    }

    /// Puts a letter in at `at`, or at the end.
    pub fn insert(&mut self, at: usize, letter: String) {
        let at = at.min(self.letters.len());
        self.letters.insert(at, letter);
        self.renumber(|place| Some(if place >= at { place.saturating_add(1) } else { place }));
    }

    pub fn remove(&mut self, at: usize) {
        if at < self.letters.len() {
            self.letters.remove(at);
            self.renumber(|place| (place != at).then(|| if place > at { place.saturating_sub(1) } else { place }));
        }
    }

    fn renumber(&mut self, to: impl Fn(usize) -> Option<usize>) {
        self.placeholders = std::mem::take(&mut self.placeholders).into_iter().filter_map(&to).collect();
        self.apart = std::mem::take(&mut self.apart).into_iter().filter_map(&to).collect();
        self.own = std::mem::take(&mut self.own).into_iter().filter_map(|(place, master)| Some((to(place)?, master))).collect();
    }
}

/// A letter: its line and its place in that line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place {
    pub line: usize,
    pub letter: usize,
}

/// The text cursor: before the letter `at` of `line`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Caret {
    pub line: usize,
    pub at: usize,
}

/// What the page is to bring into the window once. After that only moving and zooming change what is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Every line, as far as the letters stay readable.
    AllLines,
    /// The line of the open letter.
    Line,
    /// The open letter, large.
    Letter,
}

/// The writing direction of the whole tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    #[default]
    Automatic,
    LeftToRight,
    RightToLeft,
    /// Columns, each from top to bottom.
    TopToBottom,
}

/// What counts between two letters of a tab: the menu beside the kerning value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Kerning and sides can both be changed.
    #[default]
    Both,
    /// The keys for the sides are locked.
    Kerning,
    /// The letters stand without kerning.
    Spacing,
    /// Kerning counts only beside the letters around it.
    Context,
}

/// The OpenType features and the language the lines of a tab are set with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Features {
    /// Tags. One the font lacks does nothing.
    pub on: Vec<String>,
    /// The tags of a script and of a language in it.
    pub language: Option<(String, String)>,
}

/// The features apps switch on by themselves. `ccmp` isn't among them: it can take a letter apart that is to be edited. A
/// letter with marks takes it without being asked, and so does a script that is not to be read without it, as where only the
/// letters without their dots join.
const USUAL: [&str; 12] = ["rlig", "rclt", "calt", "clig", "liga", "isol", "init", "medi", "med2", "fina", "fin2", "fin3"];

impl Default for Features {
    fn default() -> Features {
        Features { on: USUAL.map(str::to_owned).to_vec(), language: None }
    }
}

impl Features {
    pub fn none() -> Features {
        Features { on: Vec::new(), language: None }
    }

    pub fn any(&self) -> bool {
        !self.on.is_empty() || self.language.is_some()
    }

    /// Turns a feature on or off.
    pub fn turn(&mut self, tag: &str) {
        match self.on.iter().position(|on| on == tag) {
            Some(at) => drop(self.on.remove(at)),
            None => self.on.push(tag.to_owned()),
        }
    }
}

/// What the page shows at the open letter and beside the cursor, where the features make another glyph of a letter than the
/// one typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The place, the glyph typed there and the one that is seen.
    pub letters: Vec<(Place, String, String)>,
    /// The letters at the cursor are read from right to left.
    pub right_to_left: bool,
    /// The lines are columns.
    pub columns: bool,
    /// The open letter, when it is a ligature, and the place of the cursor behind all of it.
    pub behind: Option<(Place, usize)>,
    /// The component that is open, and how many glyphs use it.
    pub uses: Option<(String, usize)>,
    /// The open letter is large on the screen.
    pub large: bool,
    /// The letter in hand stands upright in a column: it has a top, a height and a bottom.
    pub stands: bool,
    /// The same for the two letters beside the cursor, the one before it first. Between one that stands and one that
    /// doesn't, no kerning counts.
    pub pair_stands: [Option<bool>; 2],
}

/// Where the page is looked at: the point of the page at the upper left of the window, and points on the screen for one
/// point of the page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    /// The width and height of the room it was made for, in points.
    pub room: [f64; 2],
    /// How much of that room an open panel covers at the left and at the right.
    #[serde(default)]
    pub covered: [f64; 2],
    /// How much of its height the floating control bar covers at the foot.
    #[serde(default)]
    pub under: f64,
}

impl Camera {
    /// The same view as the camera of the part no panel covers.
    pub fn beside_panels(self) -> Camera {
        let [left, right] = self.covered;
        let room = [self.room[0] - left - right, self.room[1] - self.under];
        Camera { x: self.x + left / self.scale, room, covered: [0.0; 2], under: 0.0, ..self }
    }

    /// Back from [`Camera::beside_panels`].
    pub fn with_covered(self, [left, right, under]: [f64; 3]) -> Camera {
        let room = [self.room[0] + left + right, self.room[1] + under];
        Camera { x: self.x - left / self.scale, room, covered: [left, right], under, ..self }
    }

    /// What is covered at the left, at the right and at the foot, as [`Camera::with_covered`] takes it.
    pub fn covers(self) -> [f64; 3] {
        let [left, right] = self.covered;
        [left, right, self.under]
    }
}

/// What of the open letter is worked on, when it is more than the drawing of the line's master.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawing {
    /// A color layer, special layer or other drawing of the letter, by its layer id; `None` for the master's.
    pub layer: Option<String>,
    /// The background of that drawing rather than its front.
    pub background: bool,
    /// The mask of the picture on that side rather than what is drawn there.
    pub mask: bool,
}

impl Drawing {
    pub fn side(&self) -> LayerSide {
        let of = if self.background { LayerSide::Background } else { LayerSide::Foreground };
        if self.mask { of.of_mask() } else { of }
    }
}

/// A component that is opened in its letter: one works on its glyph, and the rest of the letter stays around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inside {
    /// Its number among the shapes of the drawing around it.
    pub shape: usize,
    pub glyph: String,
    /// The drawing around it, as [`Tab::drawing`] gave it.
    pub around: Option<Drawing>,
}

/// A path that is worked on alone: the other shapes of its drawing are pale and can't be touched.
#[derive(Clone, Debug)]
pub struct Alone {
    letter: String,
    drawing: Option<Drawing>,
    /// What the bar calls it.
    pub name: String,
    /// The shapes the drawing had beside it. What is drawn from then on belongs to it.
    pub others: std::collections::HashSet<ShapeId>,
    /// The master it was seen in last and its place among the shapes there, to find it again in another master.
    pub seen: Option<(String, usize)>,
}

/// A letter whose glyph was added with it, and the letter that stood there, if it took the place of one.
#[derive(Clone, Debug)]
struct Came {
    place: Place,
    letter: String,
    before: Option<String>,
}

/// A tab with lines.
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    /// The name someone gave it.
    pub(crate) name: Option<String>,
    pub(crate) lines: Vec<Line>,
    pub(crate) caret: Caret,
    /// Where the selection in the text began; it reaches to the cursor.
    from: Option<Caret>,
    pub(crate) open: Option<Place>,
    /// `None` until the page has shown it: it begins with the first line.
    pub camera: Option<Camera>,
    /// Undo or Redo brought the camera back together with the lines it was set for. The page takes this away when it has shown them.
    pub came_back: bool,
    /// What the page brings into the window when it is drawn next; the page takes it away then.
    pub fit: Option<Fit>,
    pub direction: Direction,
    pub mode: Mode,
    pub features: Features,
    /// Written by the page.
    pub shown: Shown,
    /// Letters were put beside the open one: the page keeps it where it stands, and takes this away then.
    pub holds_open: bool,
    /// Letters that came into a line together with their glyph: they go again when Undo takes the glyph away.
    came: Vec<Came>,
    /// What is selected in the open letter.
    pub selection: Selection,
    /// The drawing chosen, and the letter it was chosen in.
    drawing: Option<(String, Drawing)>,
    /// The components opened in the open letter, each in the one before, and that letter.
    inside: Option<(String, Vec<Inside>)>,
    alone: Option<Alone>,
    /// The mask that was open last was left by choice: with Esc, or for another drawing.
    left_mask: bool,
    past: Past,
    /// The newest step of the font, by its number.
    pub(crate) font_step: u64,
    /// A change of the lines is being made, which is one step as a whole.
    changing: bool,
    /// The font had one of its glyphs before the change that is being followed.
    pub(crate) there: bool,
    /// The glyph of the open letter, where the font lacks it: nothing can be worked on there.
    lacks: Option<String>,
}

impl Tab {
    pub(crate) fn new(id: TabId, mut letters: Vec<String>) -> Tab {
        letters.truncate(MAX_LETTERS);
        let open = (!letters.is_empty()).then(Place::default);
        Tab {
            id,
            name: None,
            lines: vec![Line::new(letters)],
            caret: Caret::default(),
            from: None,
            open,
            camera: None,
            came_back: false,
            fit: None,
            direction: Direction::default(),
            mode: Mode::default(),
            features: Features::default(),
            shown: Shown::default(),
            holds_open: false,
            came: Vec::new(),
            selection: Selection::new(),
            drawing: None,
            inside: None,
            alone: None,
            left_mask: false,
            past: Past::default(),
            font_step: 0,
            changing: false,
            there: false,
            lacks: None,
        }
    }

    /// Changes the lines as one step that Undo takes back.
    pub fn as_one<R>(&mut self, change: impl FnOnce(&mut Tab) -> R) -> R {
        self.noted(Kind::Other, change)
    }

    /// The same where another letter takes the place of the open one: Undo takes it back with every tool, and what was seen
    /// comes back with it.
    pub fn exchange<R>(&mut self, change: impl FnOnce(&mut Tab) -> R) -> R {
        self.noted(Kind::Exchanged, change)
    }

    /// Whether the change of the lines that Undo or Redo comes to exchanged a letter.
    pub fn exchanged(&self, undo: bool) -> bool {
        self.past.exchanged(undo)
    }

    fn seen(&self) -> Seen {
        Seen { open: self.open, camera: self.camera }
    }

    fn noted<R>(&mut self, kind: Kind, change: impl FnOnce(&mut Tab) -> R) -> R {
        if self.changing {
            return change(self);
        }
        let old = self.lines.clone();
        let before = Stood { caret: self.caret, from: self.text_selection().and(self.from), seen: (kind == Kind::Exchanged).then(|| self.seen()) };
        self.changing = true;
        let result = change(self);
        self.changing = false;
        self.past.note(kind, old, before, &self.lines, self.caret, self.font_step);
        result
    }

    /// What is typed after a change of the font begins a step of its own, also when that change was taken back since.
    pub(crate) fn stamp(&mut self, font_step: u64) {
        if self.font_step != font_step {
            self.font_step = font_step;
            self.past.font_changed(font_step);
        }
    }

    /// Whether Undo takes back a change of the lines first: it came after `font`, the step of the font that is next.
    pub fn can_undo(&self, font: Option<u64>) -> bool {
        self.past.can_undo(font)
    }

    /// Whether Redo brings back a change of the lines first: it came before `font`, the step of the font that is next.
    pub fn can_redo(&self, font: Option<u64>) -> bool {
        self.past.can_redo(font)
    }

    /// Takes the last change of the lines back. `false` when the lines were changed otherwise since.
    pub fn undo(&mut self) -> bool {
        let seen = self.seen();
        let stood = self.past.undo(&mut self.lines, seen);
        self.stand_as(stood)
    }

    /// Brings back what [`Tab::undo`] took.
    pub fn redo(&mut self) -> bool {
        let stood = self.past.redo(&mut self.lines);
        self.stand_as(stood)
    }

    fn stand_as(&mut self, stood: Option<Stood>) -> bool {
        let Some(Stood { caret, from, seen }) = stood else { return false };
        // What is worked on in the open letter stays, where the same letter is open again.
        let was = seen.and_then(|_| Some((self.letter(self.open?)?.to_owned(), self.selection.clone(), self.drawing.clone(), self.inside.clone())));
        match from {
            Some(from) => self.select_text(from, caret),
            None => self.set_caret(caret),
        }
        self.keep_open();
        if let Some(seen) = seen {
            if let Some(open) = seen.open {
                self.open_at(open);
            }
            // One that was never shown has none; then the page stays as it is.
            self.camera = seen.camera.or(self.camera);
            self.came_back = seen.camera.is_some();
            self.fit = None;
        }
        if let Some((letter, selection, drawing, inside)) = was
            && self.open.and_then(|open| self.letter(open)) == Some(letter.as_str())
        {
            (self.selection, self.drawing, self.inside) = (selection, drawing, inside);
        }
        true
    }

    /// Every letter of the lines, and of the steps of Undo.
    pub(crate) fn every_letter(&mut self) -> impl Iterator<Item = &mut String> {
        self.lines.iter_mut().flat_map(|line| line.letters.iter_mut().chain(line.shows.iter_mut().flatten())).chain(self.past.letters())
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn line_mut(&mut self, line: usize) -> Option<&mut Line> {
        self.lines.get_mut(line)
    }

    /// The name someone gave the tab; `None` while it shows its first line.
    pub fn own_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Names the tab. A name of nothing but spaces takes the name away.
    pub fn rename(&mut self, name: &str) {
        let name = name.trim();
        self.name = (!name.is_empty()).then(|| name.to_owned());
    }

    /// The master `id` for the letters that are selected in the text while one types, else for the whole line. Where the open
    /// letter stands side by side in several masters, the one in `id` opens instead.
    pub(crate) fn show_master(&mut self, id: &str, typing: bool) {
        self.past.rest();
        if typing && self.selection_in(id) {
            return;
        }
        self.open_drawing(Drawing::default());
        let beside = self.open.filter(|_| !typing).and_then(|open| {
            let line = self.lines.get(open.line)?;
            Some((open, line.side_by_side(open.letter)?.find(|at| line.master_of(*at) == Some(id))))
        });
        match beside {
            Some((open, Some(letter))) => self.open_at(Place { letter, ..open }),
            Some((open, None)) => self.set_own(open, id),
            None if typing => self.set_master_of(self.caret.line, id),
            None => self.set_line_master(id),
        }
    }

    /// The master `id` for the letters that are selected in the text while one types, else for the open letter alone. A letter
    /// without others in its line takes the line with it: what is typed next then fits it.
    pub(crate) fn show_letter_master(&mut self, id: &str, typing: bool) {
        self.past.rest();
        if typing && self.selected_in(id) {
            return;
        }
        self.open_drawing(Drawing::default());
        let line = if typing { self.caret.line } else { self.line_now() };
        match self.open.filter(|open| open.line == line && self.length(line) > 1) {
            Some(open) => self.set_own(open, id),
            None => self.set_master_of(line, id),
        }
    }

    /// Writes the font's first master into the lines that show it without naming it.
    pub(crate) fn name_first(&mut self, first: &str) {
        for line in &mut self.lines {
            line.master.get_or_insert_with(|| first.to_owned());
        }
    }

    /// The whole line in one master.
    /// What each of the lines of `places` looks like, for a copy of them: its master and size, and the masters of the
    /// copied letters that have their own.
    pub fn looks(&self, places: &[Vec<Place>]) -> Vec<Line> {
        let mut line = self.text_selection().map_or(self.caret, |(from, _)| from).line;
        let mut looks = Vec::new();
        for row in places {
            let Some(from) = self.lines.get(line) else { break };
            let start = row.first().map_or(0, |place| place.letter);
            let own = row.iter().filter_map(|place| Some((place.letter.checked_sub(start)?, from.own.get(&place.letter)?.clone())));
            looks.push(Line { master: from.master.clone(), size: from.size, own: own.collect(), ..Line::new(vec![String::new(); row.len()]) });
            line = line.saturating_add(1);
        }
        looks
    }

    /// Gives the lines from `first` on, which were just pasted, the looks they were copied with. A line that holds other
    /// letters too keeps its own.
    pub fn dress(&mut self, first: usize, looks: &[Line]) {
        for (line, look) in self.lines.iter_mut().skip(first).zip(looks) {
            if line.letters.len() == look.letters.len() {
                (line.master, line.size, line.own) = (look.master.clone(), look.size, look.own.clone());
            }
        }
    }

    pub fn set_line_master(&mut self, id: &str) {
        self.set_master_of(self.line_now(), id);
    }

    /// The whole line `line` in one master.
    pub fn set_master_of(&mut self, line: usize, id: &str) {
        if let Some(line) = self.lines.get_mut(line) {
            line.master = Some(id.to_owned());
            line.own.clear();
        }
    }

    /// The lines of the text selection, each with whether all of it is selected. A line the selection only ends in front of
    /// or starts behind is none of them.
    fn selected_lines(&self) -> Vec<(usize, bool)> {
        let Some((from, to)) = self.text_selection() else { return Vec::new() };
        let part = |line: usize| {
            let length = self.length(line);
            let start = if line == from.line { from.at } else { 0 };
            let end = if line == to.line { to.at } else { length };
            (end > start || length == 0).then_some((line, start == 0 && end >= length))
        };
        (from.line..=to.line).filter_map(part).collect()
    }

    /// The master `id` for what is selected in the text: a line that is selected whole takes it as a line, of the others
    /// the selected letters do. `false` when nothing is selected.
    fn selection_in(&mut self, id: &str) -> bool {
        let lines = self.selected_lines();
        let letters = self.selected_letters().concat();
        for (line, whole) in &lines {
            if *whole {
                self.set_master_of(*line, id);
            } else {
                for place in letters.iter().filter(|place| place.line == *line) {
                    self.set_own(*place, id);
                }
            }
        }
        !lines.is_empty()
    }

    /// The size `size` for the line `line` and for every selected line.
    pub fn set_size(&mut self, line: usize, size: f64) {
        let selected = self.selected_lines().into_iter().map(|(line, _)| line);
        for at in selected.chain([line]).collect::<BTreeSet<_>>() {
            if let Some(line) = self.lines.get_mut(at) {
                line.size = size;
            }
        }
    }

    fn selected_in(&mut self, id: &str) -> bool {
        let selected = self.selected_letters().concat();
        for place in &selected {
            self.set_own(*place, id);
        }
        !selected.is_empty()
    }

    fn set_own(&mut self, place: Place, id: &str) {
        let Some(line) = self.lines.get_mut(place.line).filter(|line| place.letter < line.letters.len()) else { return };
        if line.master.as_deref() == Some(id) {
            line.own.remove(&place.letter);
        } else {
            line.own.insert(place.letter, id.to_owned());
        }
    }

    /// What the tab is called: its own name, else its first line that has letters, each written by `show`. `None` for an
    /// empty tab, which is called "New Tab" in the language of the window.
    pub fn title(&self, show: impl Fn(&str) -> String) -> Option<String> {
        /// A tab shows far fewer; the rest would only be cut.
        const ENOUGH: usize = 60;
        if let Some(name) = &self.name {
            return Some(name.clone());
        }
        let first = self.lines.iter().find(|line| !line.letters.is_empty())?;
        Some(first.letters.iter().take(ENOUGH).map(|letter| show(letter)).collect())
    }

    /// The glyph of a tab that holds one letter and nothing else.
    pub fn only_letter(&self) -> Option<&str> {
        match self.lines.as_slice() {
            [line] => match line.letters.as_slice() {
                [one] => Some(one),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether the tab holds this one letter and nothing else.
    pub fn holds_only(&self, letter: &str) -> bool {
        matches!(self.lines.as_slice(), [line] if matches!(line.letters.as_slice(), [one] if one == letter))
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.letters.is_empty())
    }

    /// Whether the font has a glyph of the lines; `has` says which it has.
    pub(crate) fn has_any(&self, has: impl Fn(&str) -> bool) -> bool {
        self.lines.iter().flat_map(|line| &line.letters).any(|letter| has(letter))
    }

    /// Notes whether the font lacks the open letter, and leaves a component whose glyph is gone.
    pub(crate) fn look(&mut self, has: impl Fn(&str) -> bool) {
        let lacks = self.open.and_then(|open| self.shown_letter(open)).filter(|letter| !has(letter)).map(str::to_owned);
        if self.lacks != lacks {
            self.lacks = lacks;
        }
        if let Some(at) = self.inside().iter().position(|inside| !has(&inside.glyph)) {
            self.go_outside(at);
            // The shape it was may have gone with the glyph.
            self.selection = Selection::new();
        }
    }

    pub fn letter(&self, place: Place) -> Option<&str> {
        self.lines.get(place.line)?.letters.get(place.letter).map(String::as_str)
    }

    /// The letter that shows its outline and that the tools draw in.
    pub fn open_place(&self) -> Option<Place> {
        self.open
    }

    /// Puts letters into the line of the open one without opening any: behind it, or in front of it with `before`, as for
    /// a mark, which then stands on the last of them. What is worked on stays. One step, which Undo takes back with every
    /// tool.
    pub fn add_beside(&mut self, letters: Vec<String>, before: bool) {
        self.exchange(|tab| tab.put_beside(letters, before));
    }

    fn put_beside(&mut self, letters: Vec<String>, before: bool) {
        let Some(open) = self.open else { return };
        let behind = self.shown.behind.filter(|(place, _)| *place == open).map(|(_, behind)| behind);
        let at = if before { open.letter } else { behind.unwrap_or(open.letter.saturating_add(1)) };
        let Some(row) = self.lines.get_mut(open.line) else { return };
        let at = at.min(row.letters.len());
        let mut put = 0;
        for letter in letters {
            if row.letters.len() >= MAX_LETTERS {
                break;
            }
            row.insert(at.saturating_add(put), letter);
            put = put.saturating_add(1);
        }
        if put > 0 {
            row.apart.insert(if before { at.saturating_add(put) } else { at });
        }
        if before {
            self.open = Some(Place { letter: open.letter.saturating_add(put), ..open });
        }
        if self.caret.line == open.line && self.caret.at > at {
            self.caret.at = self.caret.at.saturating_add(put);
        }
        self.holds_open = put > 0;
    }

    /// Shows `letters` in a line of their own below the one in hand, with its master and size. The line made so before is
    /// taken again while its letters are still the ones put there, and an empty line in hand is filled. Gives the line.
    pub fn show_apart(&mut self, letters: Vec<String>) -> Option<usize> {
        let now = self.line_now();
        let own = self.lines.get(now)?;
        let line = Line { master: own.master.clone(), size: own.size, shows: Some(letters.clone()), ..Line::new(letters) };
        let empty = own.letters.is_empty();
        let ours = self.lines.iter().position(|line| line.shows.as_ref() == Some(&line.letters));
        let at = ours.or(empty.then_some(now));
        let at = match at {
            Some(at) => {
                *self.lines.get_mut(at)? = line;
                at
            }
            None if self.lines.len() < MAX_LINES => {
                let at = now.saturating_add(1).min(self.lines.len());
                self.lines.insert(at, line);
                at
            }
            None => return None,
        };
        self.came.clear();
        // Another letter may stand at the old place.
        self.open = None;
        Some(at)
    }

    /// Puts a letter in whose glyph was added with it.
    pub fn insert_added(&mut self, place: Place, letter: String) {
        if let Some(line) = self.lines.get_mut(place.line).filter(|line| line.letters.len() < MAX_LETTERS) {
            line.insert(place.letter, letter.clone());
            self.came(Came { place, letter, before: None });
        }
    }

    /// Puts a letter in the place of another; `added` when its glyph was added with it.
    pub fn replace(&mut self, place: Place, letter: String, added: bool) {
        if added {
            // Undo of the font takes it back with its glyph.
            self.put_over(place, letter, added);
        } else {
            self.exchange(|tab| tab.put_over(place, letter, added));
        }
    }

    fn put_over(&mut self, place: Place, letter: String, added: bool) {
        let Some(slot) = self.lines.get_mut(place.line).and_then(|line| line.letters.get_mut(place.letter)) else { return };
        let before = Some(std::mem::replace(slot, letter.clone()));
        if added {
            self.came(Came { place, letter, before });
        }
        if self.open == Some(place) {
            self.selection = Selection::new();
        }
    }

    fn came(&mut self, came: Came) {
        /// Only the last steps of Undo are likely to be taken back.
        const MOST: usize = 32;
        self.came.truncate(MOST - 1);
        self.came.insert(0, came);
    }

    /// Whether a letter came with a glyph that the font no longer has; `has` says which it has.
    pub fn undone(&self, has: impl Fn(&str) -> bool) -> bool {
        self.came.iter().any(|came| !has(&came.letter))
    }

    /// Takes these letters out again, where they still stand, or puts back what stood there before.
    pub fn drop_undone(&mut self, has: impl Fn(&str) -> bool) {
        for came in std::mem::take(&mut self.came) {
            let place = came.place;
            if has(&came.letter) {
                self.came.push(came);
            } else if self.letter(place) == Some(came.letter.as_str()) {
                if let Some(before) = came.before {
                    self.put_over(place, before, false);
                    continue;
                }
                if let Some(line) = self.lines.get_mut(place.line) {
                    line.remove(place.letter);
                }
                let before = Place { letter: place.letter.saturating_sub(1), ..place };
                if self.open == Some(place) && self.letter(before).is_some() {
                    self.open_at(before);
                } else if self.open.is_some_and(|open| self.letter(open).is_none()) {
                    self.keep_open();
                }
                self.set_caret(self.caret);
            }
        }
    }

    /// The glyph that is seen at a place: the one typed there, or what the features made of it.
    pub fn shown_letter(&self, place: Place) -> Option<&str> {
        let typed = self.letter(place)?;
        let other = self.shown.letters.iter().find(|(at, of, _)| *at == place && of == typed);
        Some(other.map_or(typed, |(_, _, shown)| shown))
    }

    /// The letters of a line as [`Tab::shown_letter`] gives them.
    pub fn shown_line(&self, line: usize) -> Vec<String> {
        let letters = 0..self.lines.get(line).map_or(0, |line| line.letters.len());
        letters.filter_map(|letter| self.shown_letter(Place { line, letter }).map(str::to_owned)).collect()
    }

    /// The glyph that is edited: the open letter as it is seen, or the component that is open in it. `None` where the font
    /// lacks the open letter ([`Desk::look`](crate::Desk::look)).
    pub fn open_letter(&self) -> Option<&str> {
        self.inside().last().map(|inside| inside.glyph.as_str()).or_else(|| self.outer_letter())
    }

    /// The open letter as it is seen, also while a component is open in it. `None` as for [`Tab::open_letter`].
    pub fn outer_letter(&self) -> Option<&str> {
        self.shown_letter(self.open?).filter(|letter| self.lacks.as_deref() != Some(*letter))
    }

    /// The components opened in the open letter, each in the one before.
    pub fn inside(&self) -> &[Inside] {
        self.inside.as_ref().filter(|(letter, _)| self.outer_letter() == Some(letter)).map_or(&[], |(_, inside)| inside)
    }

    /// The path of the drawing one works on that is open alone.
    pub fn alone(&self) -> Option<&Alone> {
        self.alone.as_ref().filter(|alone| Some(alone.letter.as_str()) == self.open_letter() && alone.drawing.as_ref() == self.drawing())
    }

    /// Opens one path of the drawing one works on alone; `others` are its other shapes.
    pub fn go_alone(&mut self, name: String, others: std::collections::HashSet<ShapeId>) {
        let Some(letter) = self.open_letter().map(str::to_owned) else { return };
        self.alone = Some(Alone { letter, drawing: self.drawing().cloned(), name, others, seen: None });
    }

    pub fn saw_alone(&mut self, master: String, at: usize) {
        if let Some(alone) = &mut self.alone {
            alone.seen = Some((master, at));
        }
    }

    /// Takes the other shapes back; `false` when no path was open alone.
    pub fn leave_alone(&mut self) -> bool {
        let was = self.alone().is_some();
        self.alone = None;
        was
    }

    /// Opens the component `shape`, whose glyph is `glyph`, of the drawing one works on.
    pub fn go_inside(&mut self, shape: usize, glyph: String) {
        let Some(letter) = self.outer_letter().map(str::to_owned) else { return };
        let mut inside = self.inside().to_vec();
        inside.push(Inside { shape, glyph, around: self.drawing().cloned() });
        self.alone = None;
        self.inside = Some((letter, inside));
        self.drawing = None;
        self.selection = Selection::new();
    }

    /// Goes back until `steps` components are open; the one that was left is selected. `false` when no more were open.
    pub fn go_outside(&mut self, steps: usize) -> bool {
        let Some(left) = self.inside().get(steps).cloned() else { return false };
        if let Some((_, inside)) = &mut self.inside {
            inside.truncate(steps);
        }
        self.open_drawing(left.around.unwrap_or_default());
        self.selection = Selection::new();
        self.selection.shapes.insert(left.shape);
        true
    }

    /// The line one works in: the open letter's, else the cursor's.
    pub fn line_now(&self) -> usize {
        self.open.map_or(self.caret.line, |place| place.line)
    }

    /// Opens another letter, wherever the tab is looked at from.
    pub fn open_at(&mut self, place: Place) {
        if self.letter(place).is_some() && self.open != Some(place) {
            self.alone = None;
            self.open = Some(place);
            self.selection = Selection::new();
            self.drawing = None;
            self.inside = None;
        }
    }

    /// The drawing chosen in the open letter. Whoever reads it checks that the letter has that layer for the master in
    /// hand: it may have been deleted, or the line shows another master.
    pub fn drawing(&self) -> Option<&Drawing> {
        let (letter, drawing) = self.drawing.as_ref()?;
        (self.open_letter() == Some(letter.as_str())).then_some(drawing)
    }

    /// Works on `drawing` of the open letter; the default is the front of the master's.
    pub fn open_drawing(&mut self, drawing: Drawing) {
        let Some(letter) = self.open_letter().map(str::to_owned) else { return };
        let chosen = (drawing != Drawing::default()).then_some((letter, drawing));
        if self.drawing != chosen {
            self.alone = None;
            self.left_mask = chosen.as_ref().is_none_or(|(_, drawing)| !drawing.mask);
            self.drawing = chosen;
            self.selection = Selection::new();
        }
    }

    /// Whether the mask that was open last was left by choice, and is not gone for another reason.
    pub fn left_mask(&self) -> bool {
        self.left_mask
    }

    pub fn caret(&self) -> Caret {
        self.caret
    }

    /// Puts the cursor somewhere; nothing is selected in the text then.
    pub fn set_caret(&mut self, caret: Caret) {
        if !self.changing {
            self.past.rest();
        }
        self.caret = self.within(caret);
        self.from = None;
    }

    fn within(&self, caret: Caret) -> Caret {
        let line = caret.line.min(self.lines.len().saturating_sub(1));
        Caret { line, at: caret.at.min(self.length(line)) }
    }

    /// Selects the letters from `from` to `to`, where the cursor stands then.
    pub fn select_text(&mut self, from: Caret, to: Caret) {
        self.set_caret(to);
        self.from = Some(self.within(from)).filter(|from| *from != self.caret);
    }

    /// Where a selection that is made longer or shorter begins: where the present one began, else at the cursor.
    pub fn text_from(&self) -> Caret {
        self.from.unwrap_or(self.caret)
    }

    /// The start and the end of what is selected in the text.
    pub fn text_selection(&self) -> Option<(Caret, Caret)> {
        let (from, to) = (self.within(self.from?), self.within(self.caret));
        let (from, to) = if (from.line, from.at) <= (to.line, to.at) { (from, to) } else { (to, from) };
        (from != to).then_some((from, to))
    }

    /// The places of the selected letters, line by line.
    pub fn selected_letters(&self) -> Vec<Vec<Place>> {
        let Some((from, to)) = self.text_selection() else { return Vec::new() };
        let row = |line: usize| {
            let start = if line == from.line { from.at } else { 0 };
            let end = if line == to.line { to.at } else { self.length(line) };
            (start..end).map(|letter| Place { line, letter }).collect()
        };
        (from.line..=to.line).map(row).collect()
    }

    /// Takes out the selected letters, and joins the lines between them. `false` when nothing is selected.
    pub fn delete_selected(&mut self) -> bool {
        self.noted(Kind::Other, Tab::take_selected)
    }

    fn take_selected(&mut self) -> bool {
        let selected = self.text_selection();
        self.from = None;
        let Some((from, to)) = selected else { return false };
        self.caret = to;
        while self.caret.line > from.line || self.caret.at > from.at {
            let before = self.caret;
            self.take_back();
            if self.caret == before {
                break;
            }
        }
        self.keep_open();
        true
    }

    /// The cursor goes `by` letters on, over the ends of lines too.
    pub fn step_caret(&mut self, by: isize) {
        self.from = None;
        let Caret { mut line, mut at } = self.caret;
        for _ in 0..by.unsigned_abs() {
            if by > 0 {
                if at < self.length(line) {
                    at = at.saturating_add(1);
                } else if line.saturating_add(1) < self.lines.len() {
                    (line, at) = (line.saturating_add(1), 0);
                }
            } else if at > 0 {
                at = at.saturating_sub(1);
            } else if line > 0 {
                line = line.saturating_sub(1);
                at = self.length(line);
            }
        }
        self.caret = Caret { line, at };
    }

    /// Puts letters in at the cursor, in place of the selected ones.
    pub fn insert(&mut self, letters: impl IntoIterator<Item = String>) {
        self.noted(Kind::Typed, |tab| tab.put_in(letters));
    }

    fn put_in(&mut self, letters: impl IntoIterator<Item = String>) {
        self.delete_selected();
        for letter in letters {
            let Caret { line, at } = self.caret;
            let Some(row) = self.lines.get_mut(line).filter(|row| row.letters.len() < MAX_LETTERS) else { return };
            let at = at.min(row.letters.len());
            row.insert(at, letter);
            self.caret.at = at.saturating_add(1);
        }
        self.keep_open();
    }

    /// Puts a placeholder in at the cursor. It shows the letter that is edited.
    pub fn insert_placeholder(&mut self) {
        self.as_one(Tab::put_placeholder);
    }

    fn put_placeholder(&mut self) {
        let Some(letter) = self.open.and_then(|open| self.letter(open)).map(str::to_owned) else { return };
        self.delete_selected();
        let Caret { line, at } = self.caret;
        self.insert([letter]);
        if let Some(row) = self.lines.get_mut(line).filter(|_| self.caret.at > at) {
            row.placeholders.insert(at);
        }
    }

    /// Whether a placeholder shows another letter than the one that is edited.
    pub fn placeholders_wait(&self) -> bool {
        let Some(now) = self.edited() else { return false };
        self.lines.iter().any(|line| line.placeholders.iter().any(|at| line.letters.get(*at).is_some_and(|letter| letter != now)))
    }

    /// Writes the letter that is edited into every placeholder.
    pub fn fill_placeholders(&mut self) {
        let Some(now) = self.edited().map(str::to_owned) else { return };
        for line in &mut self.lines {
            for at in &line.placeholders {
                if let Some(letter) = line.letters.get_mut(*at) {
                    letter.clone_from(&now);
                }
            }
        }
    }

    /// The open letter, unless it is itself a placeholder.
    fn edited(&self) -> Option<&str> {
        let open = self.open?;
        let line = self.lines.get(open.line)?;
        line.letters.get(open.letter).filter(|_| !line.placeholders.contains(&open.letter)).map(String::as_str)
    }

    /// Takes a line out. A tab always has one: the last one leaves an empty line of its weight and size.
    pub(crate) fn take_line(&mut self, line: usize) -> Option<Line> {
        self.as_one(|tab| tab.line_out(line))
    }

    fn line_out(&mut self, line: usize) -> Option<Line> {
        let own = self.lines.get(line)?.clone();
        if self.lines.len() > 1 {
            self.lines.remove(line);
        } else {
            self.lines = vec![Line { master: own.master.clone(), size: own.size, ..Line::new(Vec::new()) }];
        }
        self.came.clear();
        self.set_caret(Caret { line, at: 0 });
        self.keep_open();
        Some(own)
    }

    /// Puts a line at the end, in place of a last one that is empty, and the cursor behind it.
    pub(crate) fn add_line(&mut self, line: Line) {
        self.as_one(|tab| tab.line_in(line));
    }

    fn line_in(&mut self, line: Line) {
        if self.lines.last().is_some_and(|last| last.letters.is_empty()) {
            self.lines.pop();
        }
        self.lines.push(line);
        self.set_caret(Caret { line: usize::MAX, at: usize::MAX });
        self.keep_open();
        self.camera = None;
    }

    /// Puts other lines in the place of `count` lines from `first` on, as one step from `before`, which is what the tab was before
    /// the first of several tries. Undo takes it back with every tool.
    pub fn replace_lines(&mut self, before: &Tab, first: usize, count: usize, new: Vec<Line>) {
        self.put_lines(first, count, new);
        let stood = Stood { caret: before.caret, from: before.text_selection().and(before.from), seen: Some(before.seen()) };
        self.past = before.past.clone();
        self.past.note(Kind::Exchanged, before.lines.clone(), stood, &self.lines, self.caret, self.font_step);
    }

    /// Puts other lines in the place of `count` lines from `first` on. They get the master and the size of the first of those,
    /// and the cursor stands behind them.
    fn put_lines(&mut self, first: usize, count: usize, mut new: Vec<Line>) {
        let Some(own) = self.lines.get(first).cloned() else { return };
        let end = first.saturating_add(count.max(1)).min(self.lines.len());
        if new.is_empty() {
            new.push(Line::new(Vec::new()));
        }
        new.truncate(MAX_LINES.saturating_sub(self.lines.len().saturating_sub(end.saturating_sub(first))));
        for line in &mut new {
            line.master.clone_from(&own.master);
            line.size = own.size;
            line.letters.truncate(MAX_LETTERS);
        }
        let last = first.saturating_add(new.len()).saturating_sub(1);
        self.lines.splice(first..end, new);
        self.came.clear();
        self.set_caret(Caret { line: last, at: usize::MAX });
        self.keep_open();
    }

    /// Breaks the line at the cursor. The new line has the weight and size of the old one.
    pub fn new_line(&mut self) {
        self.as_one(Tab::break_line);
    }

    fn break_line(&mut self) {
        self.delete_selected();
        if self.lines.len() >= MAX_LINES {
            return;
        }
        let Caret { line, at } = self.caret;
        let Some(row) = self.lines.get_mut(line) else { return };
        let at = at.min(row.letters.len());
        let rest = row.letters.split_off(at);
        let new = Line {
            letters: rest,
            placeholders: row.placeholders.split_off(&at).into_iter().map(|place| place.saturating_sub(at)).collect(),
            own: row.own.split_off(&at).into_iter().map(|(place, master)| (place.saturating_sub(at), master)).collect(),
            apart: row.apart.split_off(&at).into_iter().map(|place| place.saturating_sub(at)).collect(),
            ..row.clone()
        };
        self.lines.insert(line.saturating_add(1), new);
        self.caret = Caret { line: line.saturating_add(1), at: 0 };
        self.keep_open();
    }

    /// Shows the letter in hand, the open one or the one at the cursor, side by side in each of `masters`, in their order. Those
    /// it already stands in beside itself stay.
    pub fn show_masters(&mut self, masters: &[String]) {
        self.as_one(|tab| tab.beside_in(masters));
    }

    fn beside_in(&mut self, masters: &[String]) {
        let line = self.line_now();
        let caret = self.caret.at;
        let open = self.open.map(|open| open.letter);
        let Some(row) = self.lines.get_mut(line) else { return };
        let Some(mut at) = open.or_else(|| row.letters.len().checked_sub(1).map(|last| caret.min(last))) else { return };
        let Some(letter) = row.letters.get(at).cloned() else { return };
        let (stood, length) = (at, row.letters.len());
        // Without a master of its own a line shows the first.
        let number = |row: &Line, place: usize| {
            let id = row.master_of(place);
            id.and_then(|id| masters.iter().position(|master| master == id)).unwrap_or(0)
        };
        for (new, id) in masters.iter().enumerate() {
            let Some(run) = row.same_beside(at) else { break };
            if row.letters.len() >= MAX_LETTERS || run.clone().any(|place| number(row, place) == new) {
                continue;
            }
            let place = run.clone().find(|place| number(row, *place) > new).unwrap_or(run.end);
            let first = row.master.is_none() && new == 0;
            row.insert(place, letter.clone());
            if row.master.as_ref() != Some(id) && !first {
                row.own.insert(place, id.clone());
            }
            if place <= at {
                at = at.saturating_add(1);
            }
        }
        let by = if caret > stood { row.letters.len().saturating_sub(length) } else { at.saturating_sub(stood) };
        self.set_caret(Caret { line, at: caret.saturating_add(by) });
        if open.is_some() {
            // The same letter stays open, at its new place.
            self.open = Some(Place { line, letter: at });
        }
    }

    /// Takes out what is selected, else the letter before the cursor, or joins the line to the one before.
    pub fn delete_back(&mut self) {
        if !self.delete_selected() {
            self.noted(Kind::Deleted, |tab| {
                tab.take_back();
                tab.keep_open();
            });
        }
    }

    fn take_back(&mut self) {
        let Caret { line, at } = self.caret;
        if at > 0 {
            if let Some(row) = self.lines.get_mut(line).filter(|row| at <= row.letters.len()) {
                row.remove(at.saturating_sub(1));
                self.caret.at = at.saturating_sub(1);
            }
        } else if line > 0 && line < self.lines.len() {
            let row = self.lines.remove(line);
            self.caret = Caret { line: line.saturating_sub(1), at: self.length(line.saturating_sub(1)) };
            if let Some(before) = self.lines.get_mut(line.saturating_sub(1)) {
                let length = before.letters.len();
                before.letters.extend(row.letters);
                before.placeholders.extend(row.placeholders.into_iter().map(|place| place.saturating_add(length)));
                before.own.extend(row.own.into_iter().map(|(place, master)| (place.saturating_add(length), master)));
                before.apart.extend(row.apart.into_iter().map(|place| place.saturating_add(length)));
            }
        }
    }

    /// The letter the cursor belongs to: the one before it, or the last one selected; at the start of a line the one after it.
    /// `None` in an empty line.
    pub fn letter_at_cursor(&self) -> Option<Place> {
        let Caret { line, at } = self.text_selection().map_or(self.caret, |(_, end)| end);
        let last = self.length(line).checked_sub(1)?;
        Some(Place { line, letter: at.saturating_sub(1).min(last) })
    }

    /// From the Text tool to a drawing tool: the letter at the cursor opens; in an empty line, the nearest letter of the tab.
    pub fn leave_text(&mut self) {
        match self.letter_at_cursor().or_else(|| self.nearest(self.caret.line)) {
            Some(place) => self.open_at(place),
            None => self.open = None,
        }
    }

    /// From a drawing tool to the Text tool: the cursor stands behind the open letter, so that [`Tab::leave_text`] comes
    /// back to it.
    pub fn enter_text(&mut self) {
        self.go_outside(0);
        if let Some(place) = self.open {
            let ligature = self.shown.behind.filter(|(open, _)| *open == place).map(|(_, behind)| behind);
            self.set_caret(Caret { line: place.line, at: ligature.unwrap_or(place.letter.saturating_add(1)) });
        }
    }

    /// Goes one step out of what is open in the letter: from a mask to the drawing its picture lies behind, from a background to its front, from a component to what is around it.
    /// `false` when nothing is.
    pub fn go_out(&mut self) -> bool {
        if self.leave_alone() {
            return true;
        }
        match self.drawing().cloned() {
            Some(now) if now.mask => {
                self.open_drawing(Drawing { mask: false, ..now });
                true
            }
            Some(now) if now.background => {
                self.open_drawing(Drawing { background: false, ..now });
                true
            }
            _ => self.inside().len().checked_sub(1).is_some_and(|steps| self.go_outside(steps)),
        }
    }

    fn length(&self, line: usize) -> usize {
        self.lines.get(line).map_or(0, |line| line.letters.len())
    }

    /// The letter nearest to an empty line: the end of a line before it, else the start of one after it.
    fn nearest(&self, line: usize) -> Option<Place> {
        let before = (0..line).rev().find(|at| self.length(*at) > 0).map(|at| Place { line: at, letter: self.length(at).saturating_sub(1) });
        before.or_else(|| (line..self.lines.len()).find(|at| self.length(*at) > 0).map(|at| Place { line: at, letter: 0 }))
    }

    /// One letter is always open while there is one: after the text changed, the one at the cursor.
    pub(crate) fn keep_open(&mut self) {
        self.open = None;
        self.leave_text();
    }
}
