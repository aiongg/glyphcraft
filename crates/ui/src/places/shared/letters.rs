//! The list of letters in a left pane: a field to find one, the sets, and the letters in sections.
//!
//! The rows are laid out once per change of the list's width, set, search or glyphs; drawing touches only the rows in
//! view, so a font of tens of thousands of letters scrolls like a small one.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::clicks;
use egui::{Align, Align2, Layout, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::{ColorLabel, Font, Glyph};
use serde_json::{Value, json};

use super::cell::{self, Cell};
use super::doc::Doc;
use super::ink::Ink;
use super::order::{Kind, Order};
use super::store::View;
use crate::app::tongue::Tongue;
use crate::places::kit::panel::{Choice, List, Number, Slider, Turn};
use crate::places::kit::{self, Way, say};
use crate::places::tokens::{Look, font, gap, part, size};

craft::ui::words! {
    /// The words of the list of letters.
    pub struct LetterWords {
        find: "glyphcraftLetters.find" = "Find glyph";
        sets: "glyphcraftLetters.sets" = "Glyphs";
        all: "glyphcraftLetters.all" = "All glyphs";
        found: "glyphcraftLetters.found" = "Found";
        built: template "glyphcraftLetters.built" = "Built with {letter}";
        beside: "glyphcraftLetters.beside" = "On the same base glyph";
        nothing: "glyphcraftLetters.nothing" = "Nothing found";
        empty: "glyphcraftLetters.empty" = "No glyphs";
        upper: "glyphcraftLetters.upper" = "Uppercase";
        lower: "glyphcraftLetters.lower" = "Lowercase";
        letter: "glyphcraftLetters.letter" = "Other letters";
        figure: "glyphcraftLetters.figure" = "Figures";
        punctuation: "glyphcraftLetters.punctuation" = "Punctuation";
        symbol: "glyphcraftLetters.symbol" = "Symbols";
        blank: "glyphcraftLetters.blank" = "Spaces";
        upper_accented: "glyphcraftLetters.upperAccented" = "Accented uppercase";
        lower_accented: "glyphcraftLetters.lowerAccented" = "Accented lowercase";
        alternate: "glyphcraftLetters.alternate" = "Alternates";
        mark: "glyphcraftLetters.mark" = "Marks";
        other: "glyphcraftLetters.other" = "Others";
        to_check: "glyphcraftLetters.toCheck" = "To check";
        redraw: "glyphcraftLetters.redraw" = "To redraw";
        done: "glyphcraftLetters.done" = "Done";
        no_mark: "glyphcraftLetters.noMark" = "No mark";
        glyph_size: "glyphcraftLetters.glyphSize" = "Glyph size";
        reset_size: "glyphcraftLetters.resetSize" = "Reset Size";
    }
}

impl LetterWords {
    pub fn kind(&self, kind: Kind) -> &str {
        match kind {
            Kind::Upper => self.upper.as_str(),
            Kind::Lower => self.lower.as_str(),
            Kind::Letter => self.letter.as_str(),
            Kind::Figure => self.figure.as_str(),
            Kind::Punctuation => self.punctuation.as_str(),
            Kind::Symbol => self.symbol.as_str(),
            Kind::Blank => self.blank.as_str(),
            Kind::UpperAccented => self.upper_accented.as_str(),
            Kind::LowerAccented => self.lower_accented.as_str(),
            Kind::Alternate => self.alternate.as_str(),
            Kind::Mark => self.mark.as_str(),
            Kind::Other => self.other.as_str(),
        }
    }

    /// What the search for `text` finds, each part under its title. Without anything there is one, empty.
    pub fn finds(&self, doc: &Doc, text: &str, limit: usize) -> Vec<(String, Vec<usize>)> {
        let mut found = doc.order.find(text, limit);
        // Those that only the note speaks of come after the ones the text names.
        let shown: HashSet<usize> = found.letters.iter().chain(&found.built).chain(&found.beside).copied().collect();
        let room = limit.saturating_sub(found.letters.len());
        found.letters.extend(doc.order.noted(&doc.font, text).into_iter().filter(|at| !shown.contains(at)).take(room));
        let title = if found.letters.is_empty() { &self.nothing } else { &self.found };
        let of = found.of.and_then(|at| doc.order.entries.get(at)).map(|e| doc.show(&e.name)).unwrap_or_default();
        let more = [(self.built.fill(&[("letter", of.as_str())]), found.built), (self.beside.as_str().to_string(), found.beside)];
        let mut out = vec![(title.as_str().to_string(), found.letters)];
        out.extend(more.into_iter().filter(|(_, list)| !list.is_empty()));
        out
    }

    pub fn mark(&self, mark: usize) -> &str {
        match mark {
            0 => self.to_check.as_str(),
            1 => self.redraw.as_str(),
            _ => self.done.as_str(),
        }
    }
}

/// The colour labels the three marks are kept as, in the order of [`Look::marks`]: what `glyph.setColorLabel` takes.
pub const MARK_LABELS: [&str; 3] = ["orange", "red", "darkGreen"];

/// Which of the three marks a glyph's colour label reads as.
pub fn mark_of(label: Option<&ColorLabel>) -> Option<usize> {
    match label? {
        ColorLabel::Index(0) => Some(1),
        ColorLabel::Index(1..=3) => Some(0),
        ColorLabel::Index(4 | 5) => Some(2),
        _ => None,
    }
}

/// Which letters the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Set {
    #[default]
    All,
    Kind(Kind),
    Mark(usize),
}

/// The size a letter is drawn at, the caption under it, a section's title.
const LETTER: f32 = 48.0;
const CAPTION: f32 = 15.0;
const HEAD: f32 = 28.0;
const SIDE: f32 = 10.0;
/// Most letters a search shows.
const FOUND: usize = 500;
/// The sizes of the letters in the panel Glyphs, in points to the em, the one it has at first and the common ones.
const SIZES: std::ops::RangeInclusive<f32> = 14.0..=96.0;
const USUAL: f32 = 28.0;
/// The least width of a glyph with numbers under it: those of its neighbors stay apart.
const NUMBERS: f32 = 56.0;
const COMMON: [f64; 5] = [20.0, 28.0, 36.0, 48.0, 72.0];

struct Place {
    /// The place in the order.
    entry: usize,
    x: f32,
    width: f32,
}

enum Row {
    Head { y: f32, title: String },
    Letters { y: f32, cells: Vec<Place> },
}

impl Row {
    fn y(&self) -> f32 {
        match self {
            Row::Head { y, .. } | Row::Letters { y, .. } => *y,
        }
    }
}

/// What the rows were laid out for.
#[derive(Clone, PartialEq)]
struct Laid {
    order: usize,
    width: u32,
    set: Set,
    find: String,
    /// The marks follow the font.
    revision: u64,
    captions: bool,
    size: u32,
    /// The master whose widths the rows are made from, and the em they are scaled by.
    start: Option<String>,
    em: u64,
    /// The language the titles are in ([`Tongue::generation`]).
    tongue: Option<u64>,
}

/// Whether every letter of `new` takes the room it took in `old`: `wide` says of an advance at the master the rows are
/// measured at whether it takes the room of two.
fn same_room(old: &Arc<Font>, new: &Arc<Font>, start: Option<&str>, wide: impl Fn(f64) -> bool) -> bool {
    let room = |g: &Glyph| start.and_then(|m| g.layer(m)).or(g.layers.first()).is_some_and(|l| wide(l.width));
    let (a, b) = (old.glyphs.as_arcs(), new.glyphs.as_arcs());
    Arc::ptr_eq(old, new) || (a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || room(a) == room(b)))
}

/// The list's state: one per place that shows it.
#[derive(Default)]
pub struct Letters {
    pub set: Set,
    pub find: String,
    rows: Vec<Row>,
    height: f32,
    laid: Option<Laid>,
    /// The font the rows were measured in, and the order, held so that no other can come to its address.
    of: Option<(Arc<Font>, Rc<Order>)>,
    /// The scale the rows were measured at, and the advance past which a letter takes the room of two.
    measure: (f32, f32),
    /// Bring the held letter into view in the next pass.
    reveal: Option<Arc<str>>,
    /// The letter last held here, to notice when it changes from outside.
    held: Option<Arc<str>>,
    /// The field wants the keyboard.
    pub focus_find: bool,
    /// The letter that was picked last was pressed twice.
    pub twice: bool,
    /// The size of the letters in points to the em, where it can be changed ([`Letters::panel`]).
    points: Option<f32>,
    /// How far down the list is scrolled.
    offset: f32,
    /// How much of the list was in view last.
    seen: f32,
    /// The letter that keeps its height through a change of size, a height below the top of what one sees, and how far down
    /// its row that is (0 to 1).
    anchor: Option<(Spot, f32, f32)>,
    /// The same letter while the pointer rests and the zoom goes on: where the pointer is, the letter, and how far down its
    /// row.
    under: Option<(Pos2, Spot, f32)>,
    /// The size before the drag of the slider that is going on.
    before: Option<f32>,
}

/// A letter of the list. The list can be another one when it is looked for.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    name: Arc<str>,
    /// Its place among the letters shown: a search shows some of them twice.
    nth: usize,
}

/// What the list draws under a letter.
pub type Caption<'a> = &'a dyn Fn(&View, &str) -> String;

impl Letters {
    /// Draws the list in what is left of `ui`; returns the letter that was pressed, or the first one found when
    /// Enter was. Without `caption` the letters
    /// stand closer and have nothing under them.
    pub fn show(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let words = Env::of(ui).words::<LetterWords>();
        let width = ui.available_width();
        let top = ui.cursor().min;
        let id = ui.scope_id();
        let field = Rect::from_min_size(top + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let typed = kit::find(ui, field, id.with("find"), words.find.as_str(), &mut self.find, self.focus_find);
        self.focus_find &= !typed.has_focus;
        // Enter takes the best of what was found.
        let first = if enter && typed.has_focus { view.doc.order.search(&self.find, 1).first().copied() } else { None };
        let first = first.and_then(|at| view.doc.order.entries.get(at)).map(|entry| Arc::clone(&entry.name));
        self.twice &= first.is_none();
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        let line = ui.allocate_space(vec2(width, part::field())).1.shrink2(vec2(part::SIDE, 0.0));
        self.sets(ui, line, view, &words);
        ui.add_space(gap::S);
        self.lay_out(view, width, &words, caption.is_some(), Tongue::of(ui).generation());
        if self.held.as_ref() != Some(held) {
            self.held = Some(Arc::clone(held));
            self.reveal.get_or_insert_with(|| Arc::clone(held));
        }
        self.rows(ui, view, ink, held, caption).or(first)
    }

    /// [`Letters::show`] over a bottom row with the size of the letters.
    pub fn panel(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let words = Env::of(ui).words::<LetterWords>();
        let points = *self.points.get_or_insert(USUAL);
        let all = ui.available_rect_before_wrap();
        let line = (all.bottom() - part::foot()).max(all.top());
        let above = Rect::from_min_max(all.min, pos2(all.right(), line));
        let picked = kit::part(ui, above, "list", Layout::top_down(Align::Min), |ui| self.show(ui, view, ink, held, caption));
        let look = Look::of(ui);
        ui.painter().hline(all.x_range(), line + 0.5, look.rule());
        let under = Rect::from_min_max(pos2(all.left() + part::SIDE, line + 1.0), pos2(all.right() - part::SIDE, all.bottom()));
        let under = Rect::from_center_size(under.center(), vec2(under.width(), part::field()));
        let number = Number::new(words.glyph_size.as_str(), Some(f64::from(points)))
            .range(f64::from(*SIZES.start())..=f64::from(*SIZES.end()))
            .decimals(0)
            .common(&COMMON);
        let turn = Slider::new(number).usual(f64::from(USUAL), words.reset_size.as_str()).show_in(ui, under);
        match turn {
            Some(Turn::Begin) => self.before = self.points,
            Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) => self.resize(&view.doc.order, held, to as f32),
            Some(Turn::Back) => self.resize(&view.doc.order, held, self.before.unwrap_or(USUAL)),
            None => {}
        }
        ui.allocate_rect(all, Sense::hover());
        picked
    }

    fn letter(&self) -> f32 {
        self.points.unwrap_or(LETTER)
    }

    /// The size of the letters in the panel, for the window to keep.
    pub fn save(&self) -> Value {
        json!({ "points": self.points })
    }

    pub fn restore(&mut self, state: &Value) {
        if let Some(points) = state.get("points").and_then(Value::as_f64).filter(|p| p.is_finite()) {
            self.points = Some((points as f32).clamp(*SIZES.start(), *SIZES.end()));
        }
    }

    /// A new size for the letters; the one at `held` keeps its height while it is in view, else the first one in view does.
    fn resize(&mut self, order: &Order, held: &str, to: f32) {
        if self.points.is_none() || !to.is_finite() {
            return;
        }
        self.points = Some(to.clamp(*SIZES.start(), *SIZES.end()));
        let held = order.at.get(held).copied();
        let (mut before, mut first, mut found) = (0, None, None);
        for row in &self.rows {
            let Row::Letters { y, cells } = row else { continue };
            let top = y - self.offset;
            if top >= 0.0 && top < self.seen {
                first = first.or(Some((before, top)));
                if let Some(nth) = cells.iter().position(|c| Some(c.entry) == held) {
                    found = Some((before + nth, top));
                    break;
                }
            }
            before += cells.len();
        }
        self.anchor = found.or(first).and_then(|(nth, top)| Some((self.spot(order, nth)?, top, 0.0)));
    }

    /// The letter at the place `nth` of the list, which was laid out for `order`.
    fn spot(&self, order: &Order, nth: usize) -> Option<Spot> {
        let mut cells = self.rows.iter().flat_map(|row| match row {
            Row::Letters { cells, .. } => cells.as_slice(),
            Row::Head { .. } => &[],
        });
        let name = Arc::clone(&order.entries.get(cells.nth(nth)?.entry)?.name);
        Some(Spot { name, nth })
    }

    /// Where the row with `spot` stands: at its place in the list, else the first row that has the letter now.
    fn row_with(&self, order: &Order, spot: &Spot) -> Option<f32> {
        let entry = *order.at.get(&*spot.name)?;
        let (mut before, mut first) = (0, None);
        for row in &self.rows {
            let Row::Letters { y, cells } = row else { continue };
            if spot.nth.checked_sub(before).and_then(|nth| cells.get(nth)).is_some_and(|cell| cell.entry == entry) {
                return Some(*y);
            }
            if first.is_none() && cells.iter().any(|cell| cell.entry == entry) {
                first = Some(*y);
            }
            before += cells.len();
        }
        first
    }

    /// The letter at `at`, measured from the top of what one sees and from the side one begins to read at: its place in the
    /// list, and how far down its row that is. `step` is the height of a row.
    fn letter_at(&self, at: Pos2, step: f32) -> Option<(usize, f32)> {
        let down = at.y + self.offset;
        let mut before = 0;
        for row in &self.rows {
            let Row::Letters { y, cells } = row else { continue };
            if *y <= down && down < y + step {
                let nth = cells.iter().position(|c| c.x + c.width >= at.x).unwrap_or(cells.len().saturating_sub(1));
                return Some((before + nth, (down - y) / step.max(1.0)));
            }
            before += cells.len();
        }
        None
    }

    /// Takes the wheel with Cmd or Ctrl, or two fingers: the letter under the pointer keeps its height, else the held one.
    fn pinch(&mut self, ui: &Ui, order: &Order, held: &str, step: f32) {
        let whole = ui.available_rect_before_wrap();
        let Some(points) = self.points.filter(|_| ui.rect_contains_pointer(whole)) else { return };
        let (by, pointer) = ui.input(|i| (i.zoom_delta(), i.pointer.latest_pos()));
        let Some(at) = pointer.map(|p| (Way::of(whole).pos(p) - whole.min).to_pos2()).filter(|_| by != 1.0 && by.is_finite()) else { return };
        // Another letter may be under the pointer after a step: the one the zoom began over stays the one that is kept.
        let stays = |spot: &Spot, down: f32| self.row_with(order, spot).is_some_and(|y| (y + down * step - self.offset - at.y).abs() < 2.0);
        let began = self.under.clone().filter(|(then, spot, down)| *then == at && stays(spot, *down)).map(|(_, spot, down)| (spot, down));
        self.resize(order, held, points * by);
        let here = || self.letter_at(at, step).and_then(|(nth, down)| Some((self.spot(order, nth)?, down)));
        if let Some((spot, down)) = began.or_else(here) {
            self.anchor = Some((spot.clone(), at.y, down));
            self.under = Some((at, spot, down));
        }
        ui.ctx().request_repaint();
    }

    /// The letters the list shows, the first `most` of them.
    pub fn listed(&self, order: &Order, most: usize) -> Vec<Arc<str>> {
        let cells = self.rows.iter().flat_map(|row| match row {
            Row::Letters { cells, .. } => cells.as_slice(),
            Row::Head { .. } => &[],
        });
        cells.take(most).filter_map(|c| order.entries.get(c.entry)).map(|e| Arc::clone(&e.name)).collect()
    }

    /// The height of a row of letters, and that of the letter in it.
    fn step(&self, captions: bool) -> (f32, f32) {
        let tall = match self.points {
            Some(points) => (points * 1.5).round(),
            None => LETTER,
        };
        (tall + if captions { CAPTION } else { 0.0 } + 2.0, tall)
    }

    fn sets(&mut self, ui: &mut Ui, field: Rect, view: &View, words: &LetterWords) {
        let order = &view.doc.order;
        let t = Tongue::of(ui);
        let mut choices = vec![Choice::new(Set::All, words.all.as_str())];
        choices.extend(order.sections.iter().map(|(kind, range)| Choice::new(Set::Kind(*kind), words.kind(*kind)).note(t.count(range.len()))));
        choices.extend((0..MARK_LABELS.len()).map(|m| Choice::new(Set::Mark(m), words.mark(m))));
        if let Some(set) = List::new(words.sets.as_str(), Some(&self.set), &choices).show(ui, field) {
            self.set = set;
            self.reveal = self.held.clone();
        }
    }

    /// The letters shown, by section.
    fn shown(&self, view: &View, words: &LetterWords) -> Vec<(String, Vec<usize>)> {
        let order: &Order = &view.doc.order;
        if !self.find.trim().is_empty() {
            return words.finds(&view.doc, &self.find, FOUND);
        }
        match self.set {
            Set::All => order.sections.iter().map(|(k, r)| (words.kind(*k).to_string(), r.clone().collect())).collect(),
            Set::Kind(kind) => {
                order.sections.iter().filter(|(k, _)| *k == kind).map(|(k, r)| (words.kind(*k).to_string(), r.clone().collect())).collect()
            }
            Set::Mark(mark) => {
                let has = |name: &str| view.doc.font.glyph(name).is_some_and(|g| mark_of(g.info.color.as_ref()) == Some(mark));
                let list: Vec<usize> = order.entries.iter().enumerate().filter(|(_, e)| has(&e.name)).map(|(i, _)| i).collect();
                let title = if list.is_empty() { words.empty.as_str() } else { words.mark(mark) };
                vec![(title.to_string(), list)]
            }
        }
    }

    /// `tongue`: the language of `words`.
    fn lay_out(&mut self, view: &View, width: f32, words: &LetterWords, captions: bool, tongue: Option<u64>) {
        let marked = matches!(self.set, Set::Mark(_));
        // The advance as drawn at the weight the font starts from: reading it costs no outline, and the rows stay
        // where they are when the weight changes.
        let start = view.doc.weights.get(view.doc.start).and_then(|w| w.drawn.clone());
        let laid = Laid {
            order: Rc::as_ptr(&view.doc.order) as usize,
            width: width.to_bits(),
            set: self.set,
            find: self.find.clone(),
            revision: if marked { view.doc.revision } else { 0 },
            captions,
            size: self.letter().to_bits(),
            start: start.clone(),
            em: view.em().to_bits(),
            tongue,
        };
        let (scale, past) = self.measure;
        let as_wide = self.of.as_ref().is_some_and(|(font, _)| same_room(font, &view.doc.font, start.as_deref(), |w| w as f32 * scale > past));
        self.of = Some((Arc::clone(&view.doc.font), Rc::clone(&view.doc.order)));
        let same = self.laid.as_ref() == Some(&laid);
        if same && as_wide {
            return;
        }
        self.laid = Some(laid);
        self.rows.clear();
        let side = if captions { gap::XS } else { SIDE };
        let room = (width - 2.0 * side).max(self.letter());
        // In the narrowest panel four of them stand side by side, a point narrower.
        let least = if captions { room / ((room + gap::XS) / NUMBERS).floor().max(1.0) } else { 0.0 };
        // Whole points where the size changes, so that letters do not tremble.
        let column = match self.points {
            Some(points) => (points * 1.5).round().max(least).min(room),
            None => room / (room / (LETTER * 0.94)).floor().max(1.0),
        };
        let scale = self.scale(view);
        let past = column * 0.98;
        self.measure = (scale, past);
        let advance = |entry: usize| -> f32 {
            let glyph = view.doc.order.entries.get(entry).and_then(|e| view.doc.font.glyph(&e.name));
            let layer = glyph.and_then(|g| start.as_deref().and_then(|m| g.layer(m)).or(g.layers.first()));
            layer.map_or(0.0, |l| l.width as f32 * scale)
        };
        let (step, _) = self.step(captions);
        let mut y = 2.0;
        for (title, list) in self.shown(view, words) {
            self.rows.push(Row::Head { y, title });
            y += HEAD;
            let mut cells: Vec<Place> = Vec::new();
            let mut x = 0.0;
            for entry in list {
                // A wide letter takes the room of two.
                let wide = if advance(entry) > past { (column * 2.0).min(room) } else { column };
                if x + wide > room + 1.0 && !cells.is_empty() {
                    self.rows.push(Row::Letters { y, cells: std::mem::take(&mut cells) });
                    y += step;
                    x = 0.0;
                }
                cells.push(Place { entry, x: side + x, width: wide });
                x += wide;
            }
            if !cells.is_empty() {
                self.rows.push(Row::Letters { y, cells });
                y += step;
            }
            y += gap::S;
        }
        self.height = y + 20.0;
        // Where only a width made them anew, the list stays where one scrolled it.
        if self.anchor.is_none() && !same {
            self.reveal = self.reveal.take().or_else(|| self.held.clone());
        }
    }

    fn scale(&self, view: &View) -> f32 {
        match self.points {
            Some(points) => points / (view.em() as f32).max(1.0),
            None => LETTER / (view.em() as f32 * 1.14),
        }
    }

    fn row_of(&self, order: &Order, name: &str) -> Option<f32> {
        let at = *order.at.get(name)?;
        self.rows.iter().find_map(|row| match row {
            Row::Letters { y, cells } if cells.iter().any(|c| c.entry == at) => Some(*y),
            _ => None,
        })
    }

    fn rows(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let look = Look::of(ui);
        let order = Rc::clone(&view.doc.order);
        let (step, tall) = self.step(caption.is_some());
        let letter = self.letter();
        let target = self.reveal.take().and_then(|name| self.row_of(&order, &name));
        let scale = self.scale(view);
        let mut picked = None;
        let mut area = egui::ScrollArea::vertical().id_salt("letters").auto_shrink([false, false]);
        let kept = self.anchor.take().and_then(|(spot, at, down)| Some((self.row_with(&order, &spot)? + down * step - at).max(0.0)));
        if let Some(offset) = kept {
            // What follows reads it before the area says where it stands.
            self.offset = offset.min((self.height - ui.available_height()).max(0.0));
            area = area.vertical_scroll_offset(self.offset);
        }
        self.pinch(ui, &order, held, step);
        area.show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min.round();
            let way = Way::of(Rect::from_min_size(origin, ui.max_rect().size()));
            self.offset = seen.top();
            self.seen = seen.height();
            ui.set_height(self.height);
            if let Some(y) = target
                && (y < seen.top() + HEAD || y + step > seen.bottom())
            {
                let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, step));
                ui.scroll_to_rect_animation(rect, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
            }
            let first = self.rows.partition_point(|r| r.y() + step.max(HEAD) < seen.top());
            for row in self.rows.iter().skip(first) {
                if row.y() > seen.bottom() {
                    break;
                }
                match row {
                    Row::Head { y, title } => {
                        let at = origin + vec2(SIDE, y + HEAD / 2.0);
                        say(ui, way.pos(at), way.anchor(Align2::LEFT_CENTER), title, font(size::SMALL), look.quiet);
                    }
                    Row::Letters { y, cells } => {
                        for place in cells {
                            let Some(entry) = order.entries.get(place.entry) else { continue };
                            let rect = way.rect(Rect::from_min_size(origin + vec2(place.x, *y), vec2(place.width, step)));
                            let own = Way::of(rect);
                            let on = entry.name == *held;
                            let response = ui.interact(rect, ui.scope_id().with(place.entry), Sense::click());
                            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &*entry.name));
                            // The name whole: a cell has no room for a long one.
                            let response = response.on_hover_text(&*entry.name);
                            if on || response.hovered() {
                                ui.painter().rect_filled(rect.shrink2(vec2(1.0, 0.5)), look.radius_chip, if on { look.soft } else { look.hover });
                            }
                            let room = Rect::from_min_size(rect.min, vec2(rect.width(), tall)).shrink(2.0);
                            let base = if tall == letter { letter * 0.7 } else { letter * 1.1 };
                            let at = Cell { room, base: rect.top() + base, scale };
                            cell::letter(ui.painter(), look, view, ink, &entry.name, at, look.ink);
                            let mark = view.doc.font.glyph(&entry.name).and_then(|g| mark_of(g.info.color.as_ref())).and_then(|m| look.marks.get(m));
                            if let Some(caption) = caption {
                                let words = caption(view, &entry.name);
                                let shift = if mark.is_some() { 5.0 } else { 0.0 };
                                let at = pos2(rect.center().x + shift, rect.top() + tall + 9.0);
                                let text =
                                    say(ui, own.pos(at), Align2::CENTER_CENTER, &words, font(size::CAPTION), if on { look.hold } else { look.quiet });
                                if let Some(mark) = mark {
                                    ui.painter().circle_filled(own.pos(pos2(own.rect(text).left() - 7.0, at.y)), 3.0, *mark);
                                }
                            } else if let Some(mark) = mark {
                                ui.painter().circle_filled(own.pos(pos2(rect.right() - 8.0, rect.top() + 8.0)), 3.0, *mark);
                            }
                            if response.clicked() {
                                picked = Some(Arc::clone(&entry.name));
                                self.twice = clicks::twice(&response);
                            }
                        }
                    }
                }
            }
        });
        // One's own press needs no scrolling.
        if picked.is_some() {
            self.held.clone_from(&picked);
        }
        picked
    }

    /// The letter `by` places on from `held` among those the list shows, staying inside its section.
    pub fn next(&self, order: &Order, held: &str, by: isize) -> Option<Arc<str>> {
        let at = *order.at.get(held)?;
        let kind = order.entries.get(at)?.kind;
        let list: Vec<usize> = self
            .rows
            .iter()
            .flat_map(|r| match r {
                Row::Letters { cells, .. } => cells.iter().map(|c| c.entry).collect(),
                Row::Head { .. } => Vec::new(),
            })
            .filter(|e| order.entries.get(*e).is_some_and(|e| e.kind == kind))
            .collect();
        // A held letter the list does not show goes by the font's own order.
        let list = if list.contains(&at) { list } else { order.sections.iter().find(|(k, _)| *k == kind)?.1.clone().collect() };
        let i = list.iter().position(|e| *e == at)?;
        let to = i.saturating_add_signed(by).min(list.len().saturating_sub(1));
        list.get(to).and_then(|e| order.entries.get(*e)).map(|e| Arc::clone(&e.name))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::places::shared::doc::Doc;
    use crate::places::testing::font_of;

    /// A list with one letter to a row, the rows ten points high.
    fn list(order: &Order, names: &[&str]) -> Letters {
        let row = |(nth, name): (usize, &&str)| {
            let cells = vec![Place { entry: *order.at.get(*name).unwrap(), x: 0.0, width: 10.0 }];
            Row::Letters { y: nth as f32 * 10.0, cells }
        };
        Letters { rows: names.iter().enumerate().map(row).collect(), ..Letters::default() }
    }

    #[test]
    fn the_letter_that_keeps_its_height_is_told_by_its_name() {
        // What the font calls the letters a, b and c.
        const A: &str = "uni0061";
        const B: &str = "uni0062";
        const C: &str = "uni0063";
        let order = |codes: &[u32]| Rc::clone(&Doc::read(&mut font_of(codes, &[]), None).unwrap().order);
        let (all, fewer) = (order(&[0x61, 0x62, 0x63]), order(&[0x62, 0x63]));
        let kept = |shown: &[&str], nth: usize| list(&all, shown).spot(&all, nth).unwrap();
        for (shown, nth, order, now, y) in [
            (&[A, B, C][..], 1, &all, &[A, B, C][..], Some(10.0)),
            // One before it goes, and it goes itself.
            (&[A, B, C], 2, &fewer, &[B, C], Some(10.0)),
            (&[A, B, C], 0, &fewer, &[B, C], None),
            (&[A, B, C], 1, &all, &[C, A], None),
            // A search shows one twice.
            (&[B, A, B], 2, &all, &[B, A, B], Some(20.0)),
            (&[B, A, B], 2, &all, &[A, B], Some(10.0)),
        ] {
            assert_eq!(list(order, now).row_with(order, &kept(shown, nth)), y, "{shown:?} {nth}, now {now:?}");
        }
    }

    /// The rows are made anew when a letter takes other room and for nothing else that changes a letter.
    #[test]
    fn other_room_is_seen_and_another_drawing_is_not() {
        let font = Font::new("Widths");
        let start = font.masters.first().map(|m| m.id.clone()).unwrap();
        let old = Arc::new(font);
        let (mut colored, mut wider, mut much_wider) = ((*old).clone(), (*old).clone(), (*old).clone());
        colored.glyph_mut("o").unwrap().info.category = Some("Letter".into());
        wider.glyph_mut("o").unwrap().layers[0].width = 650.0;
        much_wider.glyph_mut("o").unwrap().layers[0].width = 900.0;
        for (new, same) in [(Arc::clone(&old), true), (Arc::new(colored), true), (Arc::new(wider), true), (Arc::new(much_wider), false)] {
            assert_eq!(same_room(&old, &new, Some(&start), |width| width > 800.0), same);
        }
    }
}
