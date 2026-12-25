//! The letters in the middle, in sections: laid out once per change, drawn only where one looks, so a font of tens of
//! thousands of letters scrolls like a small one.

use glyphcraft_engine::cmd::status;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::clicks;
use egui::{Align2, Key, Pos2, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::{Font, FontInfo};

use super::GlyphsWords;
use super::data::{Item, Section, Showing, Sort, width_of};
use super::order::{Moving, PALE, movable};
use super::table::{self, Col, Extra, To};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::missing;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, KitWords, icon, number, press, say};
use crate::places::shared::cell;
use crate::places::shared::labels::Marked;
use crate::places::shared::order::Order;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The sizes a letter can have, in points to the em, and the one it has at first.
pub const SIZES: std::ops::RangeInclusive<f32> = 24.0..=256.0;
pub const USUAL: f32 = 48.0;
/// The margin at the sides, the height of a section's title, the room after a section.
pub const SIDE: f32 = 28.0;
const HEAD: f32 = 40.0;
const AFTER: f32 = 18.0;
/// Below this size, in whole points, there is no room for words under a letter.
const CAPTION_FROM: f32 = 48.0;
/// The height of one line under a letter.
const CAPTION_LINE: f32 = 15.0;
/// A cell is this many times the size wide, and at least this wide with words under it.
const WIDE: f32 = 1.45;
const NAMED: f32 = 64.0;
/// The room of the letter itself is this many times the size high, and its baseline stands this far down.
pub(super) const TALL: f32 = 1.5;
pub(super) const BASE: f32 = 1.1;
/// The width of a row of the table for a drag over the rows: more than any table has.
const WHOLE: f32 = 1.0e6;

/// How the letters stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Grid,
    /// Each letter with its own width, as in a text, instead of columns.
    Lines,
    /// A row for each letter, with what is known of it.
    Table,
}

/// What stands under a letter: each on a line of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caption {
    pub name: bool,
    pub code: bool,
    pub width: bool,
    pub sides: bool,
    /// The glyph's status, one of the font's own.
    pub status: bool,
}

impl Default for Caption {
    fn default() -> Self {
        Caption { name: true, code: false, width: false, sides: false, status: false }
    }
}

impl Caption {
    fn lines(self) -> usize {
        [self.name, self.code, self.width, self.sides, self.status].into_iter().filter(|on| *on).count()
    }
}

/// What the rows were laid out for.
struct Laid {
    order: Rc<Order>,
    /// The font, where the rows follow more than which letters there are.
    font: Option<Arc<Font>>,
    /// What can state an order of the glyphs, where the rows follow that one.
    info: Option<Arc<FontInfo>>,
    master: Option<String>,
    epoch: u64,
    width: f32,
    size: f32,
    cap: f32,
    way: Way,
    turn: u64,
    show: Showing,
    /// The language of the titles.
    language: Option<u64>,
}

impl Laid {
    fn same(&self, other: &Laid) -> bool {
        let fonts = match (&self.font, &other.font) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let infos = match (&self.info, &other.info) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        fonts
            && infos
            && Rc::ptr_eq(&self.order, &other.order)
            && self.master == other.master
            && self.epoch == other.epoch
            && (self.width, self.size, self.cap, self.way, self.turn) == (other.width, other.size, other.cap, other.way, other.turn)
            && self.show == other.show
            && self.language == other.language
    }
}

pub(super) struct Cell {
    pub(super) item: Item,
    pub(super) x: f32,
    pub(super) width: f32,
    row: usize,
}

enum What {
    Head {
        title: String,
        has: usize,
        of: usize,
        /// Its letters, all of them missing where the head has a plus.
        cells: std::ops::Range<usize>,
    },
    /// The cells of the row.
    Letters(std::ops::Range<usize>),
}

pub(super) struct Row {
    pub(super) y: f32,
    pub(super) height: f32,
    what: What,
}

/// How a press changes what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// This letter alone.
    Alone,
    /// From the letter pressed last to this one.
    Range,
    /// This one more, or one less.
    Toggle,
}

impl How {
    /// What the keys held with a press say.
    pub fn of(ui: &Ui) -> How {
        let mods = ui.input(|i| i.modifiers);
        if mods.shift {
            How::Range
        } else if mods.command {
            How::Toggle
        } else {
            How::Alone
        }
    }
}

/// What a person did on the letters.
pub enum Hit {
    Press(usize, How),
    Open(usize),
    Menu(usize, Pos2),
    /// Dragged over these; `true` adds them to what was selected when the drag began.
    Band(Vec<usize>, bool),
    /// These letters were dragged to another place in the order of the font: `before` or `after` this one.
    Move(Vec<Arc<str>>, &'static str, Arc<str>),
    /// A press on a cell of the table.
    Cell(usize, Col, How),
    /// Typing in a cell of this row ended: with a text when it differs, and where the keyboard goes.
    Wrote(usize, Option<String>, To),
    /// The cell is written by a choice, in a menu at this point.
    Choices(Col, Pos2),
    /// A press on the head of a column, and a right click on the head.
    Sort(Col),
    Columns(Pos2),
    /// The plus of a missing letter, and of a group of them.
    Add(usize),
    AddAll(std::ops::Range<usize>),
    /// The wheel with Cmd or Ctrl, or two fingers: the size times this.
    Zoom(f32),
}

/// How the letters are drawn.
pub struct Style {
    pub size: f32,
    pub caption: Caption,
    pub way: Way,
    /// Counts the orders of the table.
    pub turn: u64,
    /// The labels show their colors.
    pub colors: bool,
}

/// The state of the grid.
#[derive(Default)]
pub struct Grid {
    rows: Vec<Row>,
    pub(super) cells: Vec<Cell>,
    /// Where each letter stands first.
    at: HashMap<Arc<str>, usize>,
    height: f32,
    laid: Option<Laid>,
    /// Counts the times the letters were laid out.
    version: u64,
    /// Bring this letter into view in the next pass.
    pub reveal: Option<Arc<str>>,
    /// Go to the first row in the next pass.
    pub top: bool,
    /// Bring the column of the table one stands on into view.
    pub reveal_column: bool,
    /// Where a drag over the letters began, in the grid's own points, and whether it adds.
    band: Option<(Pos2, bool)>,
    /// The letters that are dragged to another place in the order of the font.
    pub(super) moving: Option<Moving>,
    /// When such a drag was given up: the same Escape does nothing else.
    pub(super) escaped: Option<f64>,
    /// How much of the grid was in view last.
    seen: f32,
    /// From one row of letters to the next.
    step: f32,
    /// How far down the grid is scrolled.
    offset: f32,
    /// A letter that keeps its height through a change of size: its place, a height below the top of what one sees, and how
    /// far down its row that is (0 to 1).
    anchor: Option<(usize, f32, f32)>,
    /// The same letter while the pointer rests and the zoom goes on: where the pointer is, the letter's place, and how far
    /// down its row.
    under: Option<(Pos2, usize, f32)>,
    /// How far the table is pushed to the side, from where one begins to read.
    pushed: f32,
    /// How much of the table had no room when it was last drawn from the right.
    over: Option<f32>,
}

pub(super) fn scale_of(view: &View, size: f32) -> f32 {
    size / (view.em() as f32).max(1.0)
}

impl Grid {
    /// Whether the rows must be laid out again for `show`, and remembers what for.
    fn due(&mut self, laid: Laid) -> bool {
        if self.laid.as_ref().is_some_and(|l| l.same(&laid)) {
            return false;
        }
        self.laid = Some(laid);
        true
    }

    /// Lays the letters out when anything they depend on changed. `make` lists them.
    pub fn lay_out(
        &mut self,
        cx: &mut PlaceCx<'_>,
        width: f32,
        style: &Style,
        show: &Showing,
        epoch: u64,
        make: impl FnOnce(&mut PlaceCx<'_>) -> Vec<Section>,
    ) {
        let doc = Rc::clone(&cx.view.doc);
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let lines = style.way == Way::Lines;
        let table = style.way == Way::Table;
        let widths = lines;
        let follows = widths || (show.find.trim().is_empty() && show.follows_facts());
        let under = if lines || table || style.size.round() < CAPTION_FROM { 0 } else { style.caption.lines() };
        let cap = if under == 0 { 0.0 } else { under as f32 * CAPTION_LINE + 2.0 };
        let laid = Laid {
            order: Rc::clone(&doc.order),
            font: follows.then(|| Arc::clone(&doc.font)),
            info: (show.sort == Sort::Font).then(|| Arc::clone(&doc.font.info)),
            master: if widths { master.clone() } else { None },
            epoch,
            width,
            size: style.size,
            cap,
            way: style.way,
            turn: style.turn,
            show: show.clone(),
            language: cx.app.tongue.generation(),
        };
        if !self.due(laid) {
            return;
        }
        let sections = make(cx);
        self.version += 1;
        self.rows.clear();
        self.cells.clear();
        self.at.clear();
        let scale = scale_of(&cx.view, style.size);
        let room = (width - 2.0 * SIDE).max(style.size);
        // Whole points, so that letters do not tremble while the size changes.
        let column = (style.size * WIDE).max(if cap > 0.0 { NAMED } else { 0.0 }).round().min(room.floor());
        let step = if table { table::row_height() } else { (style.size * TALL).round() + cap + gap::XS };
        self.step = step;
        // In columns the rows stay where they are when the weight changes: the first drawing says which letters are wide.
        let measure = if widths { master.as_deref() } else { None };
        let mut y = if table { table::head_height() } else { 10.0 };
        for section in sections {
            // Sorted by a column the letters are one list without a title.
            if !(table && section.title.is_empty()) {
                let of = section.items.len();
                let cells = self.cells.len()..self.cells.len() + of;
                self.rows.push(Row { y, height: HEAD, what: What::Head { title: section.title, has: section.has, of, cells } });
                y += HEAD;
            }
            let mut from = self.cells.len();
            let mut x = 0.0;
            for item in section.items {
                let wide = match &item {
                    Item::Has(name) => width_of(&doc.font, name, measure) as f32 * scale,
                    Item::Lacks(_) => style.size * 0.4,
                };
                let wide = if table {
                    WHOLE
                } else if lines {
                    (wide + style.size * 0.1).round().clamp(4.0, room.max(4.0))
                } else if wide > column * 0.98 {
                    // A wide letter takes the room of two.
                    (column * 2.0).min(room)
                } else {
                    column
                };
                if x + wide > room + 1.0 && self.cells.len() > from {
                    self.rows.push(Row { y, height: step, what: What::Letters(from..self.cells.len()) });
                    from = self.cells.len();
                    y += step;
                    x = 0.0;
                }
                self.at.entry(Arc::clone(item.name())).or_insert(self.cells.len());
                self.cells.push(Cell { item, x: if table { 0.0 } else { SIDE + x }, width: wide, row: self.rows.len() });
                x += wide;
            }
            if self.cells.len() > from {
                self.rows.push(Row { y, height: step, what: What::Letters(from..self.cells.len()) });
                y += step;
            }
            y += AFTER;
        }
        self.height = y + 20.0;
    }

    /// How far down the last row reaches.
    pub fn end(&self) -> f32 {
        self.rows.last().map_or(0.0, |r| r.y + r.height)
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn item(&self, at: usize) -> Option<&Item> {
        self.cells.get(at).map(|c| &c.item)
    }

    pub fn place_of(&self, name: &str) -> Option<usize> {
        self.at.get(name).copied()
    }

    pub(super) fn row_of(&self, at: usize) -> Option<&Row> {
        self.cells.get(at).and_then(|c| self.rows.get(c.row))
    }

    /// Keeps the row of `name` where it is on the screen through the next change of size, or the first one in view when
    /// that one is not.
    pub fn keep(&mut self, name: &str) {
        let above = |at: usize| self.row_of(at).map(|row| (at, row.y - self.offset, row.height));
        let held = self.place_of(name).and_then(above).filter(|(_, top, height)| top + height > 0.0 && *top < self.seen);
        let first = || {
            let from = self.rows.partition_point(|r| r.y < self.offset);
            let mut rows = self.rows.iter().skip(from);
            let at = rows.find_map(|r| if let What::Letters(range) = &r.what { Some(range.start) } else { None })?;
            above(at).filter(|(_, top, _)| *top < self.seen)
        };
        if let Some((at, top, _)) = held.or_else(first) {
            self.anchor = Some((at, top, 0.0));
        }
    }

    /// The letter at `at`, measured from the top of what one sees and from the side one begins to read at, and how far down
    /// its row that is.
    fn letter_at(&self, at: Pos2) -> Option<(usize, f32)> {
        self.letter_on(pos2(at.x, at.y + self.offset))
    }

    /// As [`Grid::letter_at`], for a point in the grid's own points. Past the end of a row it is the last one.
    pub(super) fn letter_on(&self, at: Pos2) -> Option<(usize, f32)> {
        let y = at.y;
        let row = self.rows.get(self.rows.partition_point(|r| r.y + r.height < y)).filter(|r| r.y <= y)?;
        let What::Letters(range) = &row.what else { return None };
        let past = |i: &usize| self.cells.get(*i).is_some_and(|c| c.x + c.width >= at.x);
        let cell = range.clone().find(past).or_else(|| range.clone().last())?;
        Some((cell, (y - row.y) / row.height.max(1.0)))
    }

    /// Whether the letters stand in the order of the font, all of them and not what a search finds.
    pub(super) fn in_font_order(&self) -> bool {
        let is = |l: &Laid| l.way != Way::Table && l.show.sort == Sort::Font && l.show.find.trim().is_empty();
        self.laid.as_ref().is_some_and(is)
    }

    /// Keeps what is under the pointer at `at`, measured as for [`Grid::letter_at`], else `lead`.
    fn keep_under(&mut self, at: Pos2, lead: &str) {
        // Another letter may be under the pointer after a step: the one the zoom began over stays the one that is kept.
        let stays = |i: usize, down: f32| self.row_of(i).is_some_and(|r| (r.y + down * r.height - self.offset - at.y).abs() < 2.0);
        let began = self.under.filter(|(then, i, down)| *then == at && stays(*i, *down)).map(|(_, i, down)| (i, down));
        match began.or_else(|| self.letter_at(at)) {
            Some((i, down)) => {
                self.anchor = Some((i, at.y, down));
                self.under = Some((at, i, down));
            }
            None => self.keep(lead),
        }
    }

    /// Where to scroll so that the kept letter stands where it stood.
    fn kept_offset(&mut self) -> Option<f32> {
        let (i, at, down) = self.anchor.take()?;
        let row = self.row_of(i)?;
        Some((row.y + down * row.height - at).max(0.0))
    }

    /// The letters from one place to another, both included.
    pub fn between(&self, a: usize, b: usize) -> impl Iterator<Item = &Item> {
        self.cells.get(a.min(b)..=a.max(b)).unwrap_or_default().iter().map(|c| &c.item)
    }

    /// Changes whenever the letters are laid out anew.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// How many different letters stand in the grid, those the font lacks among them.
    pub fn letters(&self) -> usize {
        self.at.len()
    }

    /// The letters of the font that stand in the grid, each once, in its order.
    pub fn had(&self) -> Vec<String> {
        let first = |(i, cell): (usize, &Cell)| match &cell.item {
            Item::Has(name) if self.at.get(name) == Some(&i) => Some(name.to_string()),
            _ => None,
        };
        self.cells.iter().enumerate().filter_map(first).collect()
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.cells.iter().map(|c| &c.item)
    }

    /// The place a key goes to from `from`.
    pub fn step(&self, from: usize, key: Key) -> Option<usize> {
        let last = self.cells.len().checked_sub(1)?;
        let rows = |by: isize| -> Option<usize> {
            let cell = self.cells.get(from)?;
            let middle = cell.x + cell.width / 2.0;
            let mut row = cell.row;
            let mut left = by.unsigned_abs();
            let mut best = None;
            while left > 0 {
                row = if by < 0 { row.checked_sub(1) } else { row.checked_add(1).filter(|r| *r < self.rows.len()) }.unwrap_or(usize::MAX);
                let Some(there) = self.rows.get(row) else { break };
                if let What::Letters(range) = &there.what {
                    best = Some(range.clone());
                    left -= 1;
                }
            }
            let near = |i: &usize| self.cells.get(*i).map_or(f32::INFINITY, |c| (c.x + c.width / 2.0 - middle).abs());
            best?.min_by(|a, b| near(a).total_cmp(&near(b)))
        };
        let page = ((self.seen / self.step.max(1.0)).floor() as isize - 1).max(1);
        match kit::way::key(key) {
            Key::ArrowLeft => Some(from.saturating_sub(1)),
            Key::ArrowRight => Some(from.saturating_add(1).min(last)),
            Key::ArrowUp => rows(-1),
            Key::ArrowDown => rows(1),
            Key::PageUp => rows(-page),
            Key::PageDown => rows(page),
            Key::Home => Some(0),
            Key::End => Some(last),
            _ => None,
        }
    }

    /// Where to scroll the table to the side in a room `width` wide so that it stands as before. Its offset counts from the
    /// left, so from the right it changes with the room and the columns, and is not 0 at first. `None`: it stays.
    fn across(&mut self, table: f32, width: f32) -> Option<f32> {
        let over = kit::way::from_right().then(|| (table - width).max(0.0));
        if over == std::mem::replace(&mut self.over, over) {
            return None;
        }
        Some(over.map_or(self.pushed, |over| (over - self.pushed).max(0.0)))
    }

    /// The letters whose cells a rectangle touches, in the grid's own points.
    fn inside(&self, rect: Rect) -> Vec<usize> {
        let first = self.rows.partition_point(|r| r.y + r.height < rect.top());
        let mut out = Vec::new();
        for row in self.rows.iter().skip(first).take_while(|r| r.y <= rect.bottom()) {
            if let What::Letters(range) = &row.what {
                let touched = |i: &usize| self.cells.get(*i).is_some_and(|c| c.x < rect.right() && c.x + c.width > rect.left());
                out.extend(range.clone().filter(touched));
            }
        }
        out
    }

    /// Draws the letters in what is left of `ui`, and says what was done on them.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        canvas: &Response,
        cx: &PlaceCx<'_>,
        style: &Style,
        (picked, lead): (&HashSet<Arc<str>>, &Arc<str>),
        extra: &Extra<'_>,
        words: &GlyphsWords,
    ) -> Vec<Hit> {
        let mut hits = Vec::new();
        let target = self.reveal.take().and_then(|name| self.place_of(&name)).and_then(|i| self.cells.get(i)).and_then(|c| self.rows.get(c.row));
        let target = target.map(|r| (r.y, r.height));
        let cap = self.laid.as_ref().map_or(0.0, |l| l.cap);
        kit::bare_scroll(ui);
        let table = style.way == Way::Table;
        // The head of the table covers the top of what one sees.
        let top = if table { table::head_height() } else { 0.0 };
        let mut area = if table { egui::ScrollArea::both().id_salt("table") } else { egui::ScrollArea::vertical().id_salt("grid") };
        let whole = ui.available_rect_before_wrap();
        let kept = self.kept_offset();
        let kept = if std::mem::take(&mut self.top) { Some(0.0) } else { kept };
        if let Some(offset) = kept {
            // What follows reads it before the area says where it stands.
            self.offset = offset.min((self.height - whole.height()).max(0.0));
            area = area.vertical_scroll_offset(self.offset);
        }
        if table && let Some(across) = self.across(extra.table.width(), whole.width()) {
            area = area.horizontal_scroll_offset(across);
        }
        if ui.rect_contains_pointer(whole) {
            let (by, pointer) = ui.input(|i| (i.zoom_delta(), i.pointer.latest_pos()));
            if by != 1.0
                && by.is_finite()
                && let Some(pointer) = pointer
            {
                self.keep_under((kit::Way::of(whole).pos(pointer) - whole.min).to_pos2(), lead);
                hits.push(Hit::Zoom(by));
                ui.ctx().request_repaint();
            }
        }
        area.auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min.round();
            self.offset = seen.top();
            let wide = if table { extra.table.width().max(seen.width()) } else { seen.width() };
            if table {
                // Whatever side the layout begins at, what has no room goes over the right end: egui scrolls to nothing else.
                ui.expand_to_include_rect(Rect::from_min_size(ui.max_rect().min, vec2(wide, self.height.max(seen.height()))));
            } else {
                ui.set_height(self.height);
            }
            // The letters and the columns count from the left in what follows, and `way` turns them.
            let way = kit::Way::of(Rect::from_min_size(origin, vec2(wide, 0.0)));
            let seen = kit::Way::of(Rect::from_min_size(Pos2::ZERO, vec2(wide, 0.0))).rect(seen);
            if table {
                self.pushed = seen.left();
            }
            self.seen = seen.height() - top;
            if table
                && std::mem::take(&mut self.reveal_column)
                && let Some((from, to, covered)) = extra.table.span()
                && (from - covered < seen.left() || to > seen.right())
            {
                let rect = Rect::from_min_max(origin + vec2(from - covered, seen.top()), origin + vec2(to, seen.bottom()));
                ui.scroll_to_rect_animation(way.rect(rect), None, egui::style::ScrollAnimation::none());
            }
            if let Some((y, height)) = target
                && (y < seen.top() + top + gap::S || y + height > seen.bottom())
            {
                // The title of the section stays in view with its first row.
                let rect = if table {
                    // All of the width that is in view, so that the table does not move to the side.
                    Rect::from_min_size(origin + vec2(seen.left(), y - top), vec2(seen.width(), height + top + gap::S))
                } else {
                    Rect::from_min_size(origin + vec2(0.0, y - HEAD), vec2(1.0, height + HEAD + gap::S))
                };
                let align = if y < seen.top() + top + gap::S { egui::Align::Min } else { egui::Align::Max };
                let far = y + 2.0 * height < seen.top() || y > seen.bottom() + 2.0 * height;
                let align = if far { egui::Align::Center } else { align };
                ui.scroll_to_rect_animation(way.rect(rect), Some(align), egui::style::ScrollAnimation::none());
            }
            let first = self.rows.partition_point(|r| r.y + r.height < seen.top());
            for row in self.rows.iter().skip(first).take_while(|r| r.y <= seen.bottom()) {
                match &row.what {
                    What::Head { title, has, of, cells } => {
                        let x = if table { seen.left() + gap::M } else { SIDE + gap::XS };
                        let plus = head(ui, way, origin + vec2(x, row.y + 22.0), title, *has, *of, words);
                        if plus {
                            hits.push(Hit::AddAll(cells.clone()));
                        }
                    }
                    What::Letters(range) if table => {
                        let rect = way.rect(Rect::from_min_size(origin + vec2(seen.left(), row.y), vec2(seen.width(), row.height)));
                        for i in range.clone() {
                            let Some(cell) = self.cells.get(i) else { continue };
                            let name = cell.item.name();
                            let state = (picked.contains(name), name == lead);
                            extra.table.row(ui, cx, (rect, origin.x, way), i, &cell.item, style, state, extra, words, &mut hits);
                        }
                    }
                    What::Letters(range) => {
                        for i in range.clone() {
                            let Some(cell) = self.cells.get(i) else { continue };
                            let rect = way.rect(Rect::from_min_size(origin + vec2(cell.x, row.y), vec2(cell.width, row.height)));
                            let on = picked.contains(cell.item.name());
                            let signs = (extra.stale.contains(cell.item.name()), extra.unmatched.contains(cell.item.name()));
                            let opacity = ui.opacity();
                            if self.moves() && movable(&cell.item, picked) {
                                ui.set_opacity(opacity * PALE);
                            }
                            letter(ui, cx, rect, i, &cell.item, style, cap, on, signs, words, &mut hits);
                            ui.set_opacity(opacity);
                        }
                    }
                }
            }
            self.drag(ui, canvas, cx, (origin, way), picked, &mut hits);
            if table {
                let rect = way.rect(Rect::from_min_size(origin + seen.min.to_vec2(), vec2(seen.width(), top)));
                extra.table.head(ui, (rect, origin.x, way), words, &mut hits);
            }
        });
        hits
    }

    /// A drag over the letters selects what it touches. In the order of the font one that begins on a selected letter moves
    /// the selected ones instead ([`super::order`]).
    fn drag(
        &mut self,
        ui: &mut Ui,
        canvas: &Response,
        cx: &PlaceCx<'_>,
        (origin, way): (Pos2, kit::Way),
        picked: &HashSet<Arc<str>>,
        hits: &mut Vec<Hit>,
    ) {
        let here = |p: Pos2| (way.pos(p) - origin).to_pos2();
        let (press, now, mods) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.modifiers));
        if canvas.drag_started_by(egui::PointerButton::Primary)
            && let Some(press) = press
        {
            let adds = mods.shift || mods.command;
            self.moving = if adds { None } else { self.begin_move(here(press), press, picked) };
            self.band = self.moving.is_none().then(|| (here(press), adds));
        }
        if self.moving.is_some() {
            self.move_on(ui, canvas, cx, (origin, way), hits);
            return;
        }
        self.show_hand(ui, (origin, way), picked);
        if !canvas.dragged_by(egui::PointerButton::Primary) {
            self.band = None;
            return;
        }
        let (Some((from, adds)), Some(now)) = (self.band, now) else { return };
        let band = Rect::from_two_pos(from, here(now));
        hits.push(Hit::Band(self.inside(band), adds));
        let look = Look::of(ui);
        let on_screen = way.rect(band.translate(origin.to_vec2()));
        ui.painter().rect(on_screen, 2.0, look.hold.gamma_multiply(0.10), Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
        scroll_at_edge(ui, now);
    }
}

/// While a drag is held at the upper or lower edge, the letters go on scrolling.
pub(super) fn scroll_at_edge(ui: &Ui, now: Pos2) {
    let clip = ui.clip_rect();
    if now.y < clip.top() + gap::M || now.y > clip.bottom() - gap::M {
        ui.scroll_to_rect_animation(Rect::from_center_size(now, vec2(1.0, 2.0 * gap::XL)), None, egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

/// The title of a section with its count; a section of letters that are all missing has a plus. It begins at `at`, counted from
/// the left and turned by `way`. `true` when the plus is pressed.
fn head(ui: &Ui, way: kit::Way, at: Pos2, title: &str, has: usize, of: usize, words: &GlyphsWords) -> bool {
    let look = Look::of(ui);
    let anchor = way.anchor(Align2::LEFT_CENTER);
    let title_at = way.rect(say(ui, way.pos(at), anchor, title, bold(size::TEXT), look.text));
    if of == 0 {
        return false;
    }
    let t = Tongue::of(ui);
    let all = t.count(of);
    let count = if of > has && has > 0 { words.some_of.fill(&[("has", t.count(has).as_str()), ("of", all.as_str())]) } else { all };
    let count = way.rect(say(ui, way.pos(pos2(title_at.right() + gap::S, at.y)), anchor, &count, font(size::SMALL), look.quiet));
    if has > 0 {
        return false;
    }
    let side = size::icon_button();
    let rect = way.rect(Rect::from_min_size(pos2(count.right() + gap::S, at.y - side / 2.0), vec2(side, side)));
    let response = press(ui, rect, ui.scope_id().with(("add section", kit::key(ui, title))), words.add_missing.as_str(), true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    icon::paint(ui.painter(), rect, Icon::Plus, size::icon(), look.text);
    response.on_hover_text(words.add_missing.as_str()).clicked()
}

/// What stands under `name`, a line for each.
fn caption_of(view: &View, name: &str, caption: Caption) -> Vec<String> {
    let mut lines = Vec::new();
    if caption.name {
        lines.push(name.to_string());
    }
    if caption.code {
        let code = view.doc.font.glyph(name).and_then(|g| crate::places::properties::p02_glyph::shown_code(&g.unicodes));
        lines.push(code.map_or_else(|| "–".to_string(), |c| format!("{c:04X}")));
    }
    if caption.width {
        lines.push(number(view.get(name).width.round()));
    }
    if caption.sides {
        let letter = view.get(name);
        lines.push(format!("{}  {}", number(letter.left().round()), number(letter.right().round())));
    }
    if caption.status {
        let defs = status::definitions(&view.doc.font);
        let now = view.doc.font.glyph(name).and_then(|g| status::status_of(&defs, g));
        lines.push(now.map_or_else(|| "–".to_string(), |def| def.name.clone()));
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn letter(
    ui: &Ui,
    cx: &PlaceCx<'_>,
    rect: Rect,
    i: usize,
    item: &Item,
    style: &Style,
    cap: f32,
    on: bool,
    (stale, unmatched): (bool, bool),
    words: &GlyphsWords,
    hits: &mut Vec<Hit>,
) {
    let look = Look::of(ui);
    let view = &cx.view;
    let response = ui.interact(rect, ui.scope_id().with(("letter", i)), Sense::click());
    let lacks = match item {
        Item::Has(_) => None,
        Item::Lacks(wish) => {
            let told = [("name", &*wish.name), ("value", words.lacks.as_str())];
            Some(Env::of(ui).words::<KitWords>().told.fill(&told))
        }
    };
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, lacks.as_deref().unwrap_or(item.name())));
    // Without a caption nothing below tells the name; a caption that is cut tells itself.
    let response = if cap > 0.0 {
        response
    } else {
        response.on_hover_text(match item {
            Item::Has(name) => &**name,
            Item::Lacks(wish) => &*wish.name,
        })
    };
    let response = if unmatched { missing::tell(ui, response, &view.doc.font, item.name()) } else { response };
    let ground = Rect::from_min_max(rect.min + vec2(1.0, 0.0), rect.max - vec2(1.0, 2.0));
    if on || response.hovered() {
        ui.painter().rect_filled(ground, look.radius_chip, if on { look.soft } else { look.band });
    }
    let lines = style.way == Way::Lines;
    let tall = rect.height() - cap - if lines { 0.0 } else { gap::XS };
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), tall)).shrink(2.0);
    let fits = cell::Cell { room, base: (rect.top() + style.size * BASE).round(), scale: scale_of(view, style.size) };
    let side = size::icon();
    let way = kit::Way::of(rect);
    let corner = |n: f32| way.rect(Rect::from_min_size(pos2(rect.right() - (side + 3.0) * (n + 1.0), rect.top() + 3.0), vec2(side, side)));
    let mut mark = None;
    let mut plus = None;
    let under = match item {
        Item::Has(name) => {
            let glyph = view.doc.font.glyph(name);
            let export = glyph.is_none_or(|g| g.export);
            let ink = if export { look.ink } else { look.between };
            cell::letter(ui.painter(), look, view, cx.ink, name, fits, ink);
            let mut signs = 0.0;
            for (shows, sign, colour) in [
                (!export, Icon::ExportOff, look.quiet),
                (stale || unmatched, Icon::Warning, look.warn),
                (glyph.is_some_and(|g| !g.info.note.trim().is_empty()), Icon::Note, look.quiet),
            ] {
                if shows {
                    icon::paint(ui.painter(), corner(signs), sign, side, colour);
                    signs += 1.0;
                }
            }
            if style.colors {
                mark = glyph.and_then(|g| Marked::of(g.info.color.as_ref()).color(look));
            }
            if cap > 0.0 { caption_of(view, name, style.caption) } else { Vec::new() }
        }
        Item::Lacks(wish) => {
            if !lines {
                ui.painter().rect_stroke(ground, look.radius_chip, look.rule(), egui::StrokeKind::Inside);
            }
            let sign = wish.sign();
            if !sign.is_empty() {
                cell::stand_sign(ui.painter(), view, &sign, fits, look.pale);
            }
            if !lines {
                let at = corner(0.0);
                let name = kit::named(ui, words.add_one.as_str(), &wish.name);
                let response = press(ui, at, ui.scope_id().with(("add letter", i)), &name, true);
                icon::paint(ui.painter(), at, Icon::Plus, side, if response.hovered() { look.text } else { look.quiet });
                plus = Some(response.on_hover_text(words.add_one.as_str()));
            }
            if cap > 0.0 || sign.is_empty() { vec![wish.name.to_string()] } else { Vec::new() }
        }
    };
    let colour = if on { look.hold } else { look.quiet };
    // A missing letter without a character shows its name in its own room when there is none below.
    let top = if cap > 0.0 { rect.top() + tall + CAPTION_LINE / 2.0 } else { rect.top() + tall / 2.0 };
    for (n, line) in under.iter().enumerate() {
        let galley = lay_in(ui.painter(), line, font(size::CAPTION), colour, rect.width() - gap::S);
        let at = pos2(rect.center().x, top + n as f32 * CAPTION_LINE);
        let text = Align2::CENTER_CENTER.anchor_size(at, galley.size());
        kit::tell_cut(ui, text, &galley, line);
        ui.painter().galley(text.min, galley, colour);
    }
    if let Some(mark) = mark {
        let bar = Rect::from_min_size(pos2(rect.left() + rect.width() * 0.1, rect.top()), vec2(rect.width() * 0.8, 3.0));
        ui.painter().rect_filled(bar, 1.5, mark);
    }
    if plus.is_some_and(|plus| plus.clicked()) {
        hits.push(Hit::Add(i));
    } else if clicks::twice(&response) {
        hits.push(Hit::Open(i));
    } else if response.clicked() {
        hits.push(Hit::Press(i, How::of(ui)));
    }
    if response.secondary_clicked() {
        let at = response.interact_pointer_pos().unwrap_or(rect.center());
        hits.push(Hit::Menu(i, at));
    }
}
