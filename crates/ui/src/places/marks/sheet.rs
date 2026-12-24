//! The overview: letters down, marks across, each cell the letter with the mark as a line of text shows it.
//!
//! What it has comes from [`super::grid`]; how a cell looks from [`super::shaped`]. Only the cells in view are shaped and
//! drawn. A cell whose mark has no anchor is a pale dot, or the pale letter where the chosen language needs it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use egui::{Align, Align2, Key, Layout, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_engine::cmd::text_preview_lines::LineText;
use glyphcraft_engine::language_list::Entry;
use serde_json::{Value, json};

use super::badge::fact;
use super::dots::Dots;
use super::grid::{self, Ask, Grid, Joint, Sign, text};
use super::known::Known;
use super::looked::{self, Looked};
use super::ready::apart;
use super::shaped::{Laid, Shape, Shapes, State};
use super::{Marks, MarksWords, fill, note, table};
use crate::places::kit::{self, lay, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::doc::Doc;
use crate::places::shared::language_list::{Finder, Row, key_of};
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::pan;
use crate::places::shared::words::Words;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Press, inset};

/// The sizes of the letters, in points per em.
pub const SIZES: std::ops::RangeInclusive<f32> = 24.0..=110.0;
/// A row, a column and the head, for letters of one point per em.
const ROW: f32 = 1.55;
const COLUMN: f32 = 1.12;
const HEAD: f32 = 0.9;
/// Where the baseline lies in a row.
const BASE: f32 = 1.06;
/// The height of a language in the list, and of the row that opens the others.
const LANGUAGE: f32 = 28.0;
const MORE: f32 = 32.0;
/// Most cells the way to the next one looks at.
const MAX_WALK: usize = 20_000;
/// Largest table whose marks without a place are counted: all its cells are shaped for that.
const MAX_COUNTED: usize = 4_000;
/// The width of a choice in the options.
const PICK: f32 = 132.0;

/// Every language there is, the person's own among them: the same list until one of them changes.
fn source(cx: &PlaceCx<'_>) -> Arc<Vec<Entry>> {
    cx.app.session.languages().unwrap_or_default()
}

/// What the grid was made from.
struct Made {
    named: u64,
    order: Rc<Order>,
    source: Arc<Vec<Entry>>,
    ask: Ask,
    grid: Rc<Grid>,
}

/// How many cells of a grid one looked at.
struct Progress {
    grid: Rc<Grid>,
    looked: u64,
    joint: Joint,
    seen: usize,
    count: usize,
}

/// How many cells of a grid have a mark without a place, and how many a letter that keeps its dot under a mark above.
struct Lacking {
    grid: Rc<Grid>,
    known: Rc<Known>,
    joint: Joint,
    count: usize,
    dots: usize,
}

/// The letters of a column that lack the same place.
struct Alike {
    grid: Rc<Grid>,
    known: Rc<Known>,
    joint: Joint,
    column: usize,
    spot: Arc<str>,
    letters: Rc<Vec<Arc<str>>>,
}

/// A combination as a word shows it.
pub struct Lead {
    pub line: LineText,
    /// The glyph its letter shows as: a joined form, or the letter without its dots.
    pub glyph: Arc<str>,
    pub word: String,
    /// The character of the word it stands at.
    pub item: usize,
}

/// The languages looked through, and the places of those that write no marks.
type Unmarked = (Arc<Vec<Entry>>, Arc<HashSet<usize>>);

/// The state of the sheet.
pub struct Sheet {
    pub ask: Ask,
    pub joint: Joint,
    pub size: f32,
    pub focus_find: bool,
    find: String,
    finder: Finder,
    /// The languages that write no marks, by their places in the list they were looked up in.
    without: Option<Unmarked>,
    /// One combination is open: it stays the held one though the sheet has no cell for it.
    pub single: bool,
    made: Option<Made>,
    /// The held cell: row and column, and what stands there.
    at: (usize, usize),
    pub held: Vec<Sign>,
    /// The glyph the window held last, to notice when it changes from outside.
    glyph: Option<Arc<str>>,
    /// The held combination in a word.
    pub lead: Option<Lead>,
    reveal: bool,
    pub shapes: Shapes,
    /// What the cells in view look like, for one state of the font at one weight.
    laid: HashMap<LineText, Rc<Laid>>,
    sums: HashMap<LineText, u32>,
    laid_for: Option<(Rc<Known>, usize)>,
    pub looked: Looked,
    progress: Option<Progress>,
    lacking: Option<Lacking>,
    alike: Option<Alike>,
    pub dots: Dots,
    pub words: Words,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet {
            ask: Ask::default(),
            joint: Joint::default(),
            size: 44.0,
            focus_find: false,
            find: String::new(),
            finder: Finder::default(),
            without: None,
            single: false,
            made: None,
            at: (0, 0),
            held: Vec::new(),
            glyph: None,
            lead: None,
            reveal: true,
            shapes: Shapes::default(),
            laid: HashMap::new(),
            sums: HashMap::new(),
            laid_for: None,
            looked: Looked::default(),
            progress: None,
            lacking: None,
            alike: None,
            dots: Dots::default(),
            words: Words::default(),
        }
    }
}

impl Sheet {
    /// Goes to the held glyph in the next pass.
    pub fn follow(&mut self) {
        self.glyph = None;
        self.reveal = true;
    }

    /// The held combination as a line.
    pub fn line(&self) -> LineText {
        text(&self.held, self.joint)
    }

    pub fn grid(&mut self, known: &Rc<Known>, cx: &PlaceCx<'_>) -> Rc<Grid> {
        let source = source(cx);
        if let Some(made) = &self.made
            && Arc::ptr_eq(&made.source, &source)
            && made.named == known.named
            && Rc::ptr_eq(&made.order, &known.order)
            && made.ask == self.ask
        {
            return Rc::clone(&made.grid);
        }
        let language = self.ask.language.as_deref().and_then(|id| source.iter().find(|l| key_of(l) == id));
        if language.is_none() {
            // A language that was taken out of the list.
            self.ask.language = None;
        }
        let grid = Rc::new(Grid::of(known, &cx.view.doc, &self.ask, language.map(|l| &**l)));
        if !grid.joins {
            self.joint = Joint::Alone;
        }
        self.made = Some(Made { named: known.named, order: Rc::clone(&known.order), ask: self.ask.clone(), grid: Rc::clone(&grid), source });
        let exact = grid.exact(&self.held);
        let near = || (self.at.0.min(grid.rows.len().saturating_sub(1)), self.at.1.min(grid.columns.len()));
        self.at = exact.or_else(|| grid.find(&self.held)).unwrap_or_else(near);
        if exact.is_none() && !(self.single && !self.held.is_empty()) {
            self.held = grid.signs(self.at);
        }
        self.reveal = true;
        grid
    }

    /// Whether the held combination is made with `glyph`, or is that glyph.
    pub fn has(&self, known: &Known, glyph: &str) -> bool {
        let is = |name: &Arc<str>| **name == *glyph;
        let shape = self.shapes.get(&self.line());
        let within = shape.is_some_and(|s| s.names().any(|n| is(n) || known.parts(n).is_some_and(|p| p.iter().any(is))));
        // The form another place was opened at, also after the font changed there.
        let lead = self.lead.as_ref().is_some_and(|l| is(&l.glyph) && l.line == self.line());
        within || lead || self.held.iter().filter_map(|s| s.glyph.as_ref()).any(is)
    }

    /// Whether what is held has no mark yet.
    pub fn bare(&self, known: &Known) -> bool {
        self.held.len() < 2 && self.held.first().and_then(|s| s.glyph.as_ref()).is_none_or(|g| known.parts(g).is_none())
    }

    /// Turns to the letter or mark the window holds, when it changed from outside.
    pub(super) fn aim(&mut self, known: &Known, cx: &PlaceCx<'_>) {
        let held = &cx.focus.glyph;
        if self.glyph.as_ref() == Some(held) {
            return;
        }
        self.glyph = Some(Arc::clone(held));
        if self.has(known, held) {
            return;
        }
        if self.single && known.order.entry(held).is_some_and(|e| e.code.is_none()) && known.parts(held).is_some() {
            // A ready-made letter that is not typed, such as a small capital, has no cell.
            self.held = vec![Sign { code: None, glyph: Some(Arc::clone(held)) }];
            self.made = None;
            return;
        }
        let doc = &cx.view.doc;
        let Some(entry) = known.order.entry(held).or_else(|| {
            // A form that is not typed is looked at as the letter it belongs to.
            let (base, _) = known.data.split_suffix(held);
            known.order.entry(base)
        }) else {
            return;
        };
        let Some(code) = entry.code else { return };
        if entry.kind == Kind::Mark {
            let letter = self.held.first().cloned();
            self.held = letter.into_iter().chain([Sign::typed(doc, code)]).collect();
            if let Some(script) = known.bound(&entry.name).filter(|_| self.ask.language.is_none()) {
                self.ask.script = Some(script.clone());
                self.ask.chosen = false;
            }
        } else if known.letter(entry) || apart(&known.data, code).is_some() {
            let mark = self.held.get(1..).and_then(<[Sign]>::last).cloned();
            self.held = match apart(&known.data, code) {
                Some(codes) => codes.iter().map(|c| Sign::typed(doc, *c)).collect(),
                None => std::iter::once(Sign::typed(doc, code)).chain(mark).collect(),
            };
            self.ask.upper = entry.kind.plain() == Kind::Upper;
            if self.ask.language.is_none() {
                self.ask.script = known.script(&entry.name).or(self.ask.script.take());
                self.ask.chosen = false;
            }
        }
        // The grid finds the cell again.
        self.made = None;
    }

    /// Holds a letter with marks that may have no cell: the first of `names` is the letter, which the window holds.
    pub(super) fn hold(&mut self, known: &Known, names: &[Arc<str>], cx: &PlaceCx<'_>) {
        let sign = |name: &Arc<str>| Sign { code: known.order.entry(name).and_then(|e| e.code), glyph: Some(Arc::clone(name)) };
        self.held = names.iter().map(sign).collect();
        self.joint = Joint::Alone;
        (self.ask.language, self.ask.first, self.ask.chosen) = (None, None, false);
        if let Some(entry) = names.first().and_then(|n| known.order.entry(n)) {
            self.ask.upper = entry.kind.plain() == Kind::Upper;
            self.ask.script = known.script(&entry.name).or(self.ask.script.take());
        }
        self.glyph = Some(Arc::clone(&cx.focus.glyph));
        self.made = None;
    }

    /// Goes from a letter by itself to the first mark in its row that sits on it.
    pub(super) fn first_mark(&mut self, known: &Rc<Known>, cx: &PlaceCx<'_>) {
        let grid = self.grid(known, cx);
        let Some(weight) = cx.view.weight() else { return };
        let row = self.at.0;
        let sits = |at: &(usize, usize)| {
            let names: Option<Vec<Arc<str>>> = grid.signs(*at).into_iter().map(|s| s.glyph).collect();
            grid.wants(*at) && names.is_some_and(|n| known.compose(weight, &n).is_some())
        };
        if let Some(at) = (1..=grid.columns.len()).map(|column| (row, column)).find(sits) {
            self.at = at;
            self.held = grid.signs(at);
        }
    }

    /// The sheet shows again, at the cell of the held combination.
    pub(super) fn come_back(&mut self) {
        self.made = None;
        self.reveal = true;
    }

    /// The languages of `all` that write no marks; looked up once.
    fn without(&mut self, all: &Arc<Vec<Entry>>, known: &Known) -> Arc<HashSet<usize>> {
        if let Some((seen, without)) = &self.without
            && Arc::ptr_eq(seen, all)
        {
            return Arc::clone(without);
        }
        let without = Arc::new(grid::without(all, &known.data));
        self.without = Some((Arc::clone(all), Arc::clone(&without)));
        without
    }

    /// Holds a cell, and its letter in the window.
    fn go(&mut self, grid: &Grid, at: (usize, usize), cx: &mut PlaceCx<'_>) {
        self.at = at;
        self.held = grid.signs(at);
        if let Some(name) = self.held.first().and_then(|s| s.glyph.as_ref()) {
            cx.hold(name);
        }
        self.glyph = Some(Arc::clone(&cx.focus.glyph));
    }

    /// Shapes `lines` and forgets what was laid out for another state of the font or another weight.
    pub fn shape(&mut self, lines: Vec<LineText>, known: &Rc<Known>, cx: &mut PlaceCx<'_>) {
        let weight = cx.view.weight;
        if !self.laid_for.as_ref().is_some_and(|(seen, at)| Rc::ptr_eq(seen, known) && *at == weight) {
            if !self.laid_for.as_ref().is_some_and(|(seen, _)| Rc::ptr_eq(seen, known)) {
                self.sums.clear();
            }
            self.laid.clear();
            self.laid_for = Some((Rc::clone(known), weight));
        }
        // What was laid out of lines that stand in for shaped ones goes with them.
        for line in self.shapes.waiting() {
            self.laid.remove(line);
            self.sums.remove(line);
        }
        self.shapes.ask(lines, known, cx);
    }

    /// `line` at the held weight, once it is shaped.
    pub fn laid(&mut self, line: &LineText, known: &Known, cx: &PlaceCx<'_>) -> Option<(Rc<Shape>, Rc<Laid>)> {
        let shape = self.shapes.get(line)?;
        if let Some(laid) = self.laid.get(line) {
            return Some((shape, Rc::clone(laid)));
        }
        let laid = Rc::new(shape.lay(known, cx.view.weight()?));
        self.laid.insert(line.clone(), Rc::clone(&laid));
        Some((shape, laid))
    }

    fn sum(&mut self, line: &LineText, shape: &Shape, known: &Known, cx: &PlaceCx<'_>) -> u32 {
        if let Some(sum) = self.sums.get(line) {
            return *sum;
        }
        let sum = looked::sum(shape, known, &cx.view.doc.weights);
        self.sums.insert(line.clone(), sum);
        sum
    }

    /// Whether the combination was looked at and stands as it did then; `None` for one not looked at.
    fn seen(&mut self, line: &LineText, shape: &Shape, known: &Known, cx: &PlaceCx<'_>) -> Option<bool> {
        let was = self.looked.seen(&cx.view.doc.title, line)?;
        Some(was == self.sum(line, shape, known, cx))
    }

    /// How many of the cells a language writes were looked at. Counted once per change of either.
    fn progress(&mut self, grid: &Rc<Grid>, title: &str) -> (usize, usize) {
        let looked = self.looked.version();
        if let Some(p) = &self.progress
            && Rc::ptr_eq(&p.grid, grid)
            && p.looked == looked
            && p.joint == self.joint
        {
            return (p.seen, p.count);
        }
        let cells = grid.used.iter().flatten();
        let count = grid.used.as_ref().map_or(0, |u| u.len());
        let seen = cells.filter(|(r, c)| self.looked.seen(title, &text(&grid.signs((*r, c + 1)), self.joint)).is_some()).count();
        self.progress = Some(Progress { grid: Rc::clone(grid), looked, joint: self.joint, seen, count });
        (seen, count)
    }

    /// The letter of `line` that keeps its dot under a mark above; `None` also while the line stands in for a shaped one.
    pub(super) fn keeps_dot(&mut self, line: &LineText, shape: &Shape, known: &Rc<Known>, cx: &PlaceCx<'_>) -> Option<Arc<str>> {
        if self.shapes.plain || self.shapes.waiting().contains(line) {
            return None;
        }
        self.dots.kept(shape, known, cx)
    }

    /// How many of the combinations a language writes have a mark without a place, and in how many of the others a letter
    /// keeps its dot under a mark above. Counted once per change of the font; `None` until all are shaped, and for a table
    /// that is too large.
    pub(super) fn lacking(&mut self, grid: &Rc<Grid>, known: &Rc<Known>, cx: &mut PlaceCx<'_>) -> Option<(usize, usize)> {
        if let Some(l) = &self.lacking
            && Rc::ptr_eq(&l.grid, grid)
            && Rc::ptr_eq(&l.known, known)
            && l.joint == self.joint
        {
            return Some((l.count, l.dots));
        }
        let cells = grid.used.as_ref().filter(|used| used.len() <= MAX_COUNTED)?;
        let lines: Vec<LineText> = cells.iter().map(|(r, c)| text(&grid.signs((*r, c + 1)), self.joint)).collect();
        self.shape(lines.clone(), known, cx);
        if lines.iter().any(|line| self.shapes.waiting().contains(line)) {
            return None;
        }
        let (mut count, mut dots) = (0, 0);
        for line in &lines {
            let Some(shape) = self.shapes.get(line) else { continue };
            match shape.state {
                State::Loose => count += 1,
                State::Sits if self.keeps_dot(line, &shape, known, cx).is_some() => dots += 1,
                State::Sits | State::Lacks | State::Unwritten => {}
            }
        }
        self.lacking = Some(Lacking { grid: Rc::clone(grid), known: Rc::clone(known), joint: self.joint, count, dots });
        Some((count, dots))
    }

    /// The letters that lack the place `spot` for the held mark, in its column of the sheet: ò, ó and ô for the dot of o͘.
    /// Looked for once per change of the font; none until the column is shaped.
    pub(super) fn alike(&mut self, spot: &Arc<str>, known: &Rc<Known>, cx: &mut PlaceCx<'_>) -> Rc<Vec<Arc<str>>> {
        let grid = self.grid(known, cx);
        let Some((_, column)) = grid.exact(&self.held).filter(|(_, column)| *column > 0) else { return Rc::default() };
        if let Some(a) = &self.alike
            && Rc::ptr_eq(&a.grid, &grid)
            && Rc::ptr_eq(&a.known, known)
            && (a.joint, a.column) == (self.joint, column)
            && a.spot == *spot
        {
            return Rc::clone(&a.letters);
        }
        let cells = (0..grid.rows.len()).map(|row| (row, column)).filter(|at| grid.wants(*at)).take(MAX_COUNTED);
        let lines: Vec<LineText> = cells.map(|at| text(&grid.signs(at), self.joint)).collect();
        self.shape(lines.clone(), known, cx);
        if lines.iter().any(|line| self.shapes.waiting().contains(line)) {
            return Rc::default();
        }
        let mut letters: Vec<Arc<str>> = Vec::new();
        for shape in lines.iter().filter_map(|line| self.shapes.get(line)).filter(|shape| shape.state == State::Loose) {
            let lack = shape.loose(known).and_then(|(letter, mark)| known.lack(&letter, &mark));
            if let Some((glyph, _)) = lack.filter(|(glyph, at)| at == spot && !letters.contains(glyph)) {
                letters.push(glyph);
            }
        }
        let letters = Rc::new(letters);
        self.alike = Some(Alike { grid, known: Rc::clone(known), joint: self.joint, column, spot: Arc::clone(spot), letters: Rc::clone(&letters) });
        letters
    }

    pub fn save(&self) -> Value {
        json!({ "language": self.ask.language, "script": self.ask.script.as_ref().filter(|_| self.ask.chosen), "upper": self.ask.upper, "size": self.size, "looked": self.looked.write() })
    }

    pub fn restore(&mut self, state: &Value) {
        let short = |key: &str| state.get(key).and_then(Value::as_str).filter(|s| s.len() <= 64).map(str::to_string);
        self.ask.language = short("language");
        self.ask.script = short("script");
        self.ask.chosen = self.ask.script.is_some();
        self.ask.upper = state.get("upper").and_then(Value::as_bool) == Some(true);
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        if let Some(looked) = state.get("looked") {
            self.looked.read(looked);
        }
    }
}

/// What a combination is called where people read it: as it is typed if the window's font can write that, else by the
/// names its letter and marks usually have, whatever this font calls them.
pub fn shown(signs: &[Sign], known: &Known, doc: &Doc) -> String {
    if signs.iter().all(|s| s.char().is_some_and(|c| doc.writes(c))) {
        return called(signs);
    }
    let name = |s: &Sign| s.code.map(|c| known.data.nice_name(c)).or_else(|| s.glyph.as_deref().map(str::to_string));
    signs.iter().filter_map(name).collect::<Vec<_>>().join(" + ")
}

/// What a combination is called: its letter and marks, as they are typed or by their names.
pub fn called(signs: &[Sign]) -> String {
    let typed: Option<String> = signs.iter().map(Sign::char).collect();
    typed.unwrap_or_else(|| signs.iter().filter_map(|s| s.glyph.as_deref()).collect::<Vec<_>>().join(" + "))
}

impl Marks {
    /// The script, the case, the place in a word and the mark that is there already.
    pub(super) fn sheet_options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(known) = self.known(cx) else { return };
        let grid = self.sheet.grid(&known, cx);
        if self.sheet.ask.language.is_none() && grid.scripts.len() > 1 {
            let now = grid.script.clone().unwrap_or_default();
            let choices: Vec<Choice<String>> = grid.scripts.iter().map(|s| Choice::new(s.clone(), known.data.script_display_name(s))).collect();
            if let Some(script) = kit::pick(ui, words.script.as_str(), &now, &choices, PICK) {
                self.sheet.ask.script = Some(script);
                self.sheet.ask.chosen = true;
                self.sheet.ask.first = None;
            }
        }
        if grid.cases {
            let choices = [(false, words.lowercase.as_str(), ""), (true, words.uppercase.as_str(), "")];
            if let Some(upper) = kit::segments(ui, self.sheet.ask.upper, &choices) {
                self.sheet.ask.upper = upper;
            }
        }
        if grid.joins {
            let choices = [
                (Joint::Alone, words.alone.as_str(), ""),
                (Joint::Start, words.start.as_str(), ""),
                (Joint::Middle, words.middle.as_str(), ""),
                (Joint::End, words.end.as_str(), ""),
            ];
            if let Some(joint) = kit::segments(ui, self.sheet.joint, &choices) {
                self.sheet.joint = joint;
            }
        }
        if grid.free && !grid.columns.is_empty() {
            let mut choices = vec![Choice::new(String::new(), words.no_first.as_str().to_string()), Choice::separator()];
            choices.extend(grid.columns.iter().filter_map(|s| s.glyph.as_ref()).map(|name| {
                let title = table::title(&known, name);
                Choice::new(name.to_string(), title.clone()).closed_label(fill(words.first.as_str(), "mark", &title))
            }));
            let now = self.sheet.ask.first.as_ref().and_then(|s| s.glyph.as_ref()).map(|g| g.to_string()).unwrap_or_default();
            if let Some(name) = kit::pick(ui, words.first_name.as_str(), &now, &choices, PICK + 36.0) {
                self.sheet.ask.first = grid.columns.iter().find(|s| s.glyph.as_deref() == Some(name.as_str())).cloned();
            }
        }
    }

    /// What the sheet shows: the font, or what a language writes.
    pub(super) fn languages(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        let list = cx.language_list();
        let without = self.sheet.without(&list.all, &known);
        let top = ui.cursor().min;
        let width = ui.available_width();
        let field = Rect::from_min_size(top + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let ask = std::mem::take(&mut self.sheet.focus_find);
        kit::find(ui, field, cx.slot.with("marks language"), words.find_language.as_str(), &mut self.sheet.find, ask);
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        let mut choose: Option<Option<String>> = None;
        inset(ui, gap::S, |ui| {
            if kit::row(ui, None, words.this_font.as_str(), "", self.sheet.ask.language.is_none()).clicked() {
                choose = Some(None);
            }
        });
        if self.sheet.ask.language.is_some() {
            let grid = self.sheet.grid(&known, cx);
            let (seen, count) = self.sheet.progress(&grid, &cx.view.doc.title);
            let (lacking, dots) = self.sheet.lacking(&grid, &known, cx).unwrap_or_default();
            let open = list.all.iter().find(|one| Some(key_of(one)) == self.sheet.ask.language);
            let letters = open.map_or(0, |one| grid::lacks(one, &cx.view.doc));
            inset(ui, gap::L, |ui| {
                let track = ui.allocate_space(vec2(ui.available_width(), 11.0)).1;
                let track = Rect::from_x_y_ranges(track.x_range(), track.center().y - 1.5..=track.center().y + 1.5);
                ui.painter().rect_filled(track, 1.5, look.track);
                if seen > 0 {
                    let part = seen as f32 / count.max(1) as f32;
                    ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(track.width() * part, track.height())), 1.5, look.hold);
                }
                note(ui, &fill(&fill(words.looked.as_str(), "seen", &seen.to_string()), "count", &count.to_string()));
                let letters = counted(letters, words.lacking_one.as_str(), words.lacking.as_str());
                let places = counted(lacking, words.no_places_one.as_str(), words.no_places.as_str());
                let dots = counted(dots, words.dots_one.as_str(), words.dots.as_str());
                for said in letters.into_iter().chain(places).chain(dots) {
                    fact(ui, kit::Icon::Warning, &said, "");
                }
            });
        }
        let now = self.sheet.ask.language.clone();
        let rows = self.sheet.finder.rows(&list, &self.sheet.find, now.as_deref(), Some(&without));
        // Only the row that opens the others is higher.
        let more = rows.iter().position(|r| matches!(r, Row::More(_)));
        let (high, higher) = (size::row(LANGUAGE), size::row(MORE));
        let top_of = |i: usize| i as f32 * high + if more.is_some_and(|m| i > m) { higher - high } else { 0.0 };
        egui::ScrollArea::vertical().id_salt("marks languages").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min;
            let width = ui.max_rect().width() - 2.0 * gap::S;
            ui.set_height(top_of(rows.len()) + gap::S);
            let first = ((seen.top() / high).floor().max(0.0) as usize).saturating_sub(1);
            let shown = (seen.height() / high).ceil().max(0.0) as usize + 3;
            for (i, row) in rows.iter().enumerate().skip(first).take(shown) {
                let place = |height: f32| Rect::from_min_size(origin + vec2(gap::S, top_of(i)), vec2(width, height));
                match row {
                    Row::Language(at) => {
                        let Some(one) = list.all.get(*at) else { continue };
                        let key = key_of(one);
                        let on = now.as_ref() == Some(&key);
                        if language_row(ui, place(high), one, &key, grid::lacks(one, &cx.view.doc), on, words) {
                            choose = Some(Some(key));
                        }
                    }
                    Row::More(count) => {
                        kit::part(ui, place(higher), "more languages", Layout::top_down(Align::Min), |ui| self.sheet.finder.more(ui, *count));
                    }
                    Row::LeftOut(count) => {
                        let rect = place(high);
                        let said = fill(words.no_marks_in.as_str(), "count", &count.to_string());
                        kit::text::lay_line(ui, rect.left_center() + vec2(gap::S, 0.0), &said, font(size::SMALL), look.quiet, width - 2.0 * gap::S);
                    }
                }
            }
        });
        if let Some(language) = choose {
            if let Some(key) = &language {
                cx.languages.used(key);
            }
            self.sheet.ask.language = language;
            self.sheet.ask.first = None;
        }
    }

    pub(super) fn combinations_sheet(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        self.sheet.aim(&known, cx);
        let grid = self.sheet.grid(&known, cx);
        let whole = ui.max_rect();
        if grid.rows.is_empty() || grid.columns.is_empty() {
            if !self.no_marks(ui, cx, &known, words) {
                say(ui, whole.center(), Align2::CENTER_CENTER, words.no_font_marks.as_str(), bold(size::TITLE), look.quiet);
            }
            return;
        }
        let letter = self.sheet.size;
        let scale = letter / cx.view.em() as f32;
        let cell = vec2((letter * COLUMN).max(34.0), letter * ROW);
        let head = (letter * HEAD).max(34.0);
        let foot = if self.sheet.shapes.message.is_some() { 26.0 } else { 0.0 };
        let left = whole.left() + gap::M + cell.x;
        let body = Rect::from_min_max(pos2(left, whole.top() + head), pos2(whole.right(), whole.bottom() - foot));
        if !body.is_positive() {
            return;
        }
        let target = std::mem::take(&mut self.sheet.reveal).then_some(self.sheet.at);
        let mut go = None;
        let mut open = false;
        // Where the first cell stands in this pass, which may be far outside.
        let start = kit::part(ui, body, "marks sheet", Layout::top_down(Align::Min), |ui| {
            let area = egui::ScrollArea::both().id_salt("marks cells").auto_shrink([false, false]);
            let out = area.show_viewport(ui, |ui, seen| {
                pan::pages(ui, cx);
                let origin = ui.max_rect().min;
                ui.set_width(grid.columns.len() as f32 * cell.x + gap::L);
                ui.set_height(grid.rows.len() as f32 * cell.y + gap::L);
                if let Some((row, column)) = target {
                    let at = vec2(column.saturating_sub(1) as f32 * cell.x, row as f32 * cell.y);
                    let one = Rect::from_min_size(at.to_pos2(), cell);
                    if !seen.contains_rect(one) {
                        ui.scroll_to_rect_animation(one.translate(origin.to_vec2()), None, egui::style::ScrollAnimation::none());
                    }
                }
                let span = |from: f32, length: f32, step: f32, count: usize| {
                    let first = (from / step).floor().max(0.0) as usize;
                    first.min(count)..first.saturating_add((length / step).ceil().max(0.0) as usize + 1).min(count)
                };
                let rows = span(seen.top(), seen.height(), cell.y, grid.rows.len());
                let columns = span(seen.left(), seen.width(), cell.x, grid.columns.len());
                let cells: Vec<((usize, usize), LineText)> = rows
                    .flat_map(|row| columns.clone().map(move |column| (row, column + 1)))
                    .filter(|at| grid.wants(*at))
                    .map(|at| (at, text(&grid.signs(at), self.sheet.joint)))
                    .collect();
                self.sheet.shape(cells.iter().map(|(_, line)| line.clone()).collect(), &known, cx);
                for (at, line) in &cells {
                    let min = origin + vec2((at.1 - 1) as f32 * cell.x, at.0 as f32 * cell.y);
                    match self.sheet_cell(ui, cx, &known, &grid, *at, line, Rect::from_min_size(min, cell), scale, words) {
                        Some(Pressed::Once) => go = Some(*at),
                        Some(Pressed::Twice) => {
                            go = Some(*at);
                            open = true;
                        }
                        None => {}
                    }
                }
                for row in span(seen.top(), seen.height(), cell.y, grid.rows.len()) {
                    let y = origin.y + (row + 1) as f32 * cell.y - 0.5;
                    ui.painter().hline(ui.clip_rect().x_range(), y, Stroke::new(1.0, look.hair));
                }
                origin
            });
            out.inner
        });
        // The letters stay at the left and the marks at the top while the cells scroll.
        let side = Rect::from_min_max(pos2(whole.left(), body.top()), body.left_bottom());
        kit::part(ui, side, "marks letters", Layout::top_down(Align::Min), |ui| {
            let first = ((body.top() - start.y) / cell.y).floor().max(0.0) as usize;
            let shown = (side.height() / cell.y).ceil().max(0.0) as usize + 1;
            let lines: Vec<(usize, LineText)> =
                (first..grid.rows.len()).take(shown).map(|row| (row, text(&grid.signs((row, 0)), self.sheet.joint))).collect();
            self.sheet.shape(lines.iter().map(|(_, line)| line.clone()).collect(), &known, cx);
            for (row, line) in &lines {
                let min = pos2(body.left() - cell.x, start.y + *row as f32 * cell.y);
                if let Some(pressed) = self.sheet_cell(ui, cx, &known, &grid, (*row, 0), line, Rect::from_min_size(min, cell), scale, words) {
                    go = Some((*row, 0));
                    open = pressed == Pressed::Twice;
                }
            }
        });
        let top = Rect::from_min_max(pos2(body.left(), whole.top()), body.right_top());
        kit::part(ui, top, "marks marks", Layout::top_down(Align::Min), |ui| {
            let first = ((body.left() - start.x) / cell.x).floor().max(0.0) as usize;
            let shown = (top.width() / cell.x).ceil().max(0.0) as usize + 1;
            for (column, sign) in grid.columns.iter().enumerate().skip(first).take(shown) {
                let rect = Rect::from_min_size(pos2(start.x + column as f32 * cell.x, top.top()), vec2(cell.x, top.height()));
                let name = sign.glyph.as_ref().map(|g| table::title(&known, g)).or_else(|| known.data.unicode_name(sign.code?)).unwrap_or_default();
                let on = self.sheet.at.1 == column + 1;
                let response = press_on(ui, rect, ui.scope_id().with(("mark", column)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect.shrink(2.0), look.radius, if on { look.soft } else { look.hover });
                }
                if let Some(glyph) = &sign.glyph {
                    let ink = if on { look.hold } else { look.quiet };
                    cell::fitted(ui.painter(), look, &cx.view, cx.ink, glyph, (rect.shrink(5.0), scale), ink);
                } else if let Some(c) = sign.char() {
                    say(ui, rect.center(), Align2::CENTER_CENTER, &format!("\u{25CC}{c}"), font(letter * 0.5), look.pale);
                }
                if response.on_hover_text(name).clicked() {
                    go = Some((self.sheet.at.0, column + 1));
                }
            }
        });
        ui.painter().hline(whole.left() + gap::M..=whole.right(), body.top() - 0.5, look.rule());
        if let Some(why) = self.sheet.shapes.message.as_ref().filter(|_| foot > 0.0) {
            let at = pos2(whole.left() + gap::L, whole.bottom() - foot / 2.0);
            let said = if self.sheet.shapes.plain { fill(words.unshaped.as_str(), "reason", why) } else { why.clone() };
            kit::text::lay_line(ui, at, &said, font(size::SMALL), look.warn, whole.width() - 2.0 * gap::L);
        }
        if let Some(at) = go {
            self.finish(cx);
            self.sheet.go(&grid, at, cx);
            if open {
                self.turn_to_one(None, None, cx);
            }
        }
    }

    /// One cell. Nothing stands where a mark has no anchor, save a dot; a letter the language needs shows pale. A letter
    /// that keeps its dot under a mark above has a ring.
    #[allow(clippy::too_many_arguments)]
    fn sheet_cell(
        &mut self,
        ui: &mut Ui,
        cx: &PlaceCx<'_>,
        known: &Rc<Known>,
        grid: &Grid,
        at: (usize, usize),
        line: &LineText,
        rect: Rect,
        scale: f32,
        words: &MarksWords,
    ) -> Option<Pressed> {
        let look = Look::of(ui);
        let (shape, laid) = self.sheet.laid(line, known, cx)?;
        let on = at == self.sheet.at;
        let signs = grid.signs(at);
        let mut name = called(&signs);
        let dots = shape.state == State::Sits && self.sheet.keeps_dot(line, &shape, known, cx).is_some();
        match shape.state {
            State::Sits if dots => name = format!("{name}, {}", words.keeps_dot.as_str()),
            State::Sits => {}
            State::Loose => name = format!("{name}, {}", words.no_place.as_str()),
            State::Lacks => name = format!("{name}, {}", words.not_there.as_str()),
            State::Unwritten => name = format!("{name}, {}", words.unwritten.as_str()),
        }
        let response = press_on(ui, rect, ui.scope_id().with(("combination", at)), &name, true, on);
        if on {
            ui.painter().rect(rect.shrink(1.0), look.radius, look.soft, Stroke::new(1.5, look.hold), StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(rect.shrink(1.0), look.radius, look.hover);
        }
        let base = rect.top() + rect.height() * BASE / ROW;
        // A wide cluster gets smaller, so that it stays in its cell.
        let scale = scale.min((rect.width() - 4.0) / (laid.width as f32).max(1.0));
        let start = pos2(rect.center().x - laid.width as f32 * scale / 2.0, base);
        match shape.state {
            State::Sits => {
                laid.draw(ui, cx, start, scale, look.ink, look.pale);
                if dots {
                    ring(ui, rect, look);
                }
            }
            // A dot for a mark without an anchor, and in every sheet for what nobody writes.
            State::Unwritten => {
                ui.painter().circle_filled(rect.center(), 1.5, look.pale);
            }
            State::Loose if grid.used.is_none() => {
                ui.painter().circle_filled(rect.center(), 1.5, look.pale);
            }
            State::Loose | State::Lacks => {
                laid.draw(ui, cx, start, scale, look.pale, look.pale);
                ring(ui, rect, look);
            }
        }
        if shape.state == State::Sits
            && !dots
            && let Some(same) = self.sheet.seen(line, &shape, known, cx)
        {
            ui.painter().circle_filled(rect.right_top() + vec2(-8.0, 8.0), 2.5, if same { look.dot } else { look.unsaved });
        }
        if response.double_clicked() { Some(Pressed::Twice) } else { response.clicked().then_some(Pressed::Once) }
    }

    pub(super) fn sheet_key(&mut self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let Some(known) = self.known(cx) else { return false };
        let grid = self.sheet.grid(&known, cx);
        let (row, column) = self.sheet.at;
        let last = (grid.rows.len().saturating_sub(1), grid.columns.len());
        let to = match press.key {
            Key::ArrowUp => (row.saturating_sub(1), column),
            Key::ArrowDown => ((row + 1).min(last.0), column),
            Key::ArrowLeft => (row, column.saturating_sub(1)),
            Key::ArrowRight => (row, (column + 1).min(last.1)),
            Key::Tab => self.next(&known, &grid, press.mods.shift, press.mods.shift, cx),
            Key::Enter => {
                self.turn_to_one(None, None, cx);
                return true;
            }
            Key::Slash => {
                self.sheet.focus_find = true;
                return true;
            }
            _ => return false,
        };
        self.finish(cx);
        self.sheet.go(&grid, to, cx);
        self.sheet.reveal = true;
        true
    }

    /// Holds the combination beside the held one ([`Self::next`]).
    pub(super) fn go_beside(&mut self, back: bool, any: bool, cx: &mut PlaceCx<'_>) {
        let Some(known) = self.known(cx) else { return };
        let grid = self.sheet.grid(&known, cx);
        let to = self.next(&known, &grid, back, any, cx);
        self.finish(cx);
        if to != self.sheet.at {
            self.sheet.go(&grid, to, cx);
            self.sheet.reveal = true;
            self.one.mark = None;
            self.one.numbers.close();
        }
    }

    /// The next cell in the order one reads: the next one to look at, which says that the held one looks right, or with
    /// `any` just the next one that shows something.
    fn next(&mut self, known: &Rc<Known>, grid: &Grid, back: bool, any: bool, cx: &mut PlaceCx<'_>) -> (usize, usize) {
        let title = cx.view.doc.title.clone();
        let line = self.sheet.line();
        if !any
            && !self.sheet.shapes.waiting().contains(&line)
            && let Some(shape) = self.sheet.shapes.get(&line).filter(|s| matches!(s.state, State::Sits | State::Unwritten))
        {
            let sum = self.sheet.sum(&line, &shape, known, cx);
            self.sheet.looked.mark(&title, &line, sum);
        }
        let Some(weight) = cx.view.weight() else { return self.sheet.at };
        let wide = grid.columns.len() + 1;
        let all = grid.rows.len() * wide;
        let from = self.sheet.at.0 * wide + self.sheet.at.1;
        // In a sheet of everything only what sits is looked at; in that of a language also what is missing.
        let worth = |at: (usize, usize)| {
            if at.1 == 0 || !grid.wants(at) {
                return false;
            }
            let signs = grid.signs(at);
            if grid.used.is_none() {
                let names: Option<Vec<Arc<str>>> = signs.iter().map(|s| s.glyph.clone()).collect();
                let unwritten = self.sheet.shapes.get(&text(&signs, self.sheet.joint)).is_some_and(|s| s.state == State::Unwritten);
                if unwritten || names.is_none_or(|n| known.compose(weight, &n).is_none()) {
                    return false;
                }
            }
            any || self.sheet.looked.seen(&title, &text(&signs, self.sheet.joint)).is_none()
        };
        let step = |by: usize| if back { (from + all - by % all.max(1)) % all.max(1) } else { (from + by) % all.max(1) };
        let found = (1..all.min(MAX_WALK)).map(step).map(|i| (i / wide, i % wide)).find(|at| worth(*at));
        found.unwrap_or(self.sheet.at)
    }
}

/// The sign in the corner of a cell that something is wrong with it.
fn ring(ui: &Ui, rect: Rect, look: &Look) {
    ui.painter().circle_stroke(rect.right_top() + vec2(-8.0, 8.0), 3.0, Stroke::new(1.5, look.warn));
}

/// `count` things in words; nothing for none.
fn counted(count: usize, one: &str, many: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(one.to_string()),
        _ => Some(fill(many, "count", &count.to_string())),
    }
}

/// A language in the list, with how many of its letters the font lacks: in words where its name leaves room for them, else
/// the number. Returns whether it was pressed.
fn language_row(ui: &mut Ui, rect: Rect, one: &Entry, key: &str, lacks: usize, on: bool, words: &MarksWords) -> bool {
    let look = Look::of(ui);
    let response = press_on(ui, rect, ui.scope_id().with(("language", key)), &one.name, true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    let said = counted(lacks, words.lacking_one.as_str(), words.lacking.as_str());
    let wide = |text: &str, size: f32| lay(ui.painter(), text, font(size), look.quiet).size().x;
    let end = said.clone().unwrap_or_default();
    let fits = wide(&one.name, size::TEXT) + wide(&end, size::SMALL) + 3.0 * gap::S <= rect.width();
    let end = if fits || lacks == 0 { end } else { lacks.to_string() };
    let end = say(ui, pos2(rect.right() - gap::S, rect.center().y), Align2::RIGHT_CENTER, &end, font(size::SMALL), look.quiet);
    let colour = if on {
        look.hold
    } else if lacks > 0 {
        look.quiet
    } else {
        look.text
    };
    let at = pos2(rect.left() + gap::S, rect.center().y);
    let room = end.left() - at.x - gap::S;
    let cut = wide(&one.name, size::TEXT) > room;
    kit::text::lay_line(ui, at, &one.name, font(size::TEXT), colour, room);
    let tip: Vec<String> = cut.then(|| one.name.to_string()).into_iter().chain(said.filter(|_| !fits)).collect();
    let response = if tip.is_empty() { response } else { response.on_hover_text(tip.join("\n")) };
    response.clicked()
}

/// How a cell was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressed {
    Once,
    Twice,
}
