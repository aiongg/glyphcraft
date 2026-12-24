//! The letters in the middle, in sections: laid out once per change, drawn only where one looks, so a font of tens of
//! thousands of letters scrolls like a small one.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Key, Pos2, Rect, Response, Role, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;

use super::GlyphsWords;
use super::data::{Item, Section, Showing, sign, width_of};
use super::table::{self, Col, Extra, To};
use crate::places::PlaceCx;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, icon, number, say};
use crate::places::shared::letters::mark_of;
use crate::places::shared::order::Order;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The sizes a letter can have.
pub const SIZES: std::ops::RangeInclusive<f32> = 30.0..=200.0;
/// The margin at the sides, the height of a section's title, the room after a section.
const SIDE: f32 = 28.0;
const HEAD: f32 = 40.0;
const AFTER: f32 = 18.0;
/// Below this size there is no room for words under a letter.
const CAPTION_FROM: f32 = 44.0;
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

/// What stands under a letter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caption {
    #[default]
    Name,
    Sides,
    Width,
    Code,
    None,
}

/// What the rows were laid out for.
struct Laid {
    order: Rc<Order>,
    /// The font, where the rows follow more than which letters there are.
    font: Option<Arc<Font>>,
    master: Option<String>,
    epoch: u64,
    width: f32,
    size: f32,
    cap: f32,
    way: Way,
    turn: u64,
    show: Showing,
}

impl Laid {
    fn same(&self, other: &Laid) -> bool {
        let fonts = match (&self.font, &other.font) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        fonts
            && Rc::ptr_eq(&self.order, &other.order)
            && self.master == other.master
            && self.epoch == other.epoch
            && (self.width, self.size, self.cap, self.way, self.turn) == (other.width, other.size, other.cap, other.way, other.turn)
            && self.show == other.show
    }
}

struct Cell {
    item: Item,
    x: f32,
    width: f32,
    row: usize,
}

enum What {
    Head {
        title: String,
        has: usize,
        of: usize,
    },
    /// The cells of the row.
    Letters(std::ops::Range<usize>),
}

struct Row {
    y: f32,
    height: f32,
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
    /// A press on a cell of the table.
    Cell(usize, Col, How),
    /// Typing in a cell of this row ended: with a text when it differs, and where the keyboard goes.
    Wrote(usize, Option<String>, To),
    /// The cell is written by a choice, in a menu at this point.
    Choices(Col, Pos2),
    /// A press on the head of a column, and a right click on the head.
    Sort(Col),
    Columns(Pos2),
}

/// How the letters are drawn.
pub struct Style {
    pub size: f32,
    pub caption: Caption,
    pub way: Way,
    /// Counts the orders of the table.
    pub turn: u64,
}

/// The state of the grid.
#[derive(Default)]
pub struct Grid {
    rows: Vec<Row>,
    cells: Vec<Cell>,
    /// Where each letter stands first.
    at: HashMap<Arc<str>, usize>,
    height: f32,
    laid: Option<Laid>,
    /// Bring this letter into view in the next pass.
    pub reveal: Option<Arc<str>>,
    /// Bring the column of the table one stands on into view.
    pub reveal_column: bool,
    /// Where a drag over the letters began, in the grid's own points, and whether it adds.
    band: Option<(Pos2, bool)>,
    /// How much of the grid was in view last.
    seen: f32,
    /// From one row of letters to the next.
    step: f32,
}

/// The mockup draws a letter of 48 on a body of 2280 units for an em of 2000.
fn scale_of(view: &View, size: f32) -> f32 {
    size / (view.em() as f32 * 1.14)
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
        make: impl FnOnce(&mut PlaceCx<'_>, Option<&str>) -> Vec<Section>,
    ) {
        let doc = Rc::clone(&cx.view.doc);
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let lines = style.way == Way::Lines;
        let table = style.way == Way::Table;
        let widths = lines || show.sort == super::data::Sort::Width;
        let follows = widths || show.rules.is_some() || (show.find.trim().is_empty() && show.follows_facts());
        let cap = if lines || table || style.size < CAPTION_FROM {
            0.0
        } else if style.caption == Caption::None {
            6.0
        } else {
            17.0
        };
        let laid = Laid {
            order: Rc::clone(&doc.order),
            font: follows.then(|| Arc::clone(&doc.font)),
            master: if widths { master.clone() } else { None },
            epoch,
            width,
            size: style.size,
            cap,
            way: style.way,
            turn: style.turn,
            show: show.clone(),
        };
        if !self.due(laid) {
            return;
        }
        let sections = make(cx, master.as_deref());
        self.rows.clear();
        self.cells.clear();
        self.at.clear();
        let scale = scale_of(&cx.view, style.size);
        let room = (width - 2.0 * SIDE).max(style.size);
        let columns = (room / (style.size * 0.94)).floor().max(1.0);
        let column = room / columns;
        let step = if table { table::row_height(style.size) } else { style.size + cap + gap::S };
        self.step = step;
        // In columns the rows stay where they are when the weight changes: the first drawing says which letters are wide.
        let measure = if widths { master.as_deref() } else { None };
        let mut y = if table { table::head_height() } else { 10.0 };
        for section in sections {
            // Sorted by a column the letters are one list without a title.
            if !(table && section.title.is_empty()) {
                self.rows.push(Row { y, height: HEAD, what: What::Head { title: section.title, has: section.has, of: section.items.len() } });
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
                    (wide + style.size * 0.1).clamp(4.0, room)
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

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn item(&self, at: usize) -> Option<&Item> {
        self.cells.get(at).map(|c| &c.item)
    }

    pub fn place_of(&self, name: &str) -> Option<usize> {
        self.at.get(name).copied()
    }

    /// The letters from one place to another, both included.
    pub fn between(&self, a: usize, b: usize) -> impl Iterator<Item = &Item> {
        self.cells.get(a.min(b)..=a.max(b)).unwrap_or_default().iter().map(|c| &c.item)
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
        match key {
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
        let area = if table { egui::ScrollArea::both().id_salt("table") } else { egui::ScrollArea::vertical().id_salt("grid") };
        area.auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min;
            if table {
                ui.set_min_size(vec2(extra.table.width().max(seen.width()), self.height.max(seen.height())));
            } else {
                ui.set_height(self.height);
            }
            self.seen = seen.height() - top;
            if table
                && std::mem::take(&mut self.reveal_column)
                && let Some((from, to, covered)) = extra.table.span()
                && (from - covered < seen.left() || to > seen.right())
            {
                let rect = Rect::from_min_max(origin + vec2(from - covered, seen.top()), origin + vec2(to, seen.bottom()));
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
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
                ui.scroll_to_rect_animation(rect, Some(align), egui::style::ScrollAnimation::none());
            }
            let first = self.rows.partition_point(|r| r.y + r.height < seen.top());
            for row in self.rows.iter().skip(first).take_while(|r| r.y <= seen.bottom()) {
                match &row.what {
                    What::Head { title, has, of } => {
                        let x = if table { seen.left() + gap::M } else { SIDE + gap::XS };
                        head(ui, origin + vec2(x, row.y + 22.0), title, *has, *of, words);
                    }
                    What::Letters(range) if table => {
                        let rect = Rect::from_min_size(origin + vec2(seen.left(), row.y), vec2(seen.width(), row.height));
                        for i in range.clone() {
                            let Some(cell) = self.cells.get(i) else { continue };
                            let name = cell.item.name();
                            let state = (picked.contains(name), name == lead);
                            extra.table.row(ui, cx, (rect, origin.x), i, &cell.item, style, state, extra, words, &mut hits);
                        }
                    }
                    What::Letters(range) => {
                        for i in range.clone() {
                            let Some(cell) = self.cells.get(i) else { continue };
                            let rect = Rect::from_min_size(origin + vec2(cell.x, row.y), vec2(cell.width, row.height));
                            let on = picked.contains(cell.item.name());
                            letter(ui, cx, rect, i, &cell.item, style, cap, on, extra.stale.contains(cell.item.name()), words, &mut hits);
                        }
                    }
                }
            }
            self.drag(ui, canvas, origin, &mut hits);
            if table {
                let rect = Rect::from_min_size(origin + seen.min.to_vec2(), vec2(seen.width(), top));
                extra.table.head(ui, rect, origin.x, words, &mut hits);
            }
        });
        hits
    }

    /// A drag over the letters selects what it touches.
    fn drag(&mut self, ui: &mut Ui, canvas: &Response, origin: Pos2, hits: &mut Vec<Hit>) {
        let here = |p: Pos2| (p - origin).to_pos2();
        let (press, now, mods) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.modifiers));
        if canvas.drag_started_by(egui::PointerButton::Primary)
            && let Some(press) = press
        {
            self.band = Some((here(press), mods.shift || mods.command));
        }
        if !canvas.dragged_by(egui::PointerButton::Primary) {
            self.band = None;
            return;
        }
        let (Some((from, adds)), Some(now)) = (self.band, now) else { return };
        let band = Rect::from_two_pos(from, here(now));
        hits.push(Hit::Band(self.inside(band), adds));
        let look = Look::of(ui);
        let on_screen = band.translate(origin.to_vec2());
        ui.painter().rect(on_screen, 2.0, look.hold.gamma_multiply(0.10), Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
        // Held at the edge, the letters go on scrolling.
        let clip = ui.clip_rect();
        if now.y < clip.top() + gap::M || now.y > clip.bottom() - gap::M {
            ui.scroll_to_rect_animation(Rect::from_center_size(now, vec2(1.0, 2.0 * gap::XL)), None, egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
    }
}

fn head(ui: &Ui, at: Pos2, title: &str, has: usize, of: usize, words: &GlyphsWords) {
    let look = Look::of(ui);
    let title = say(ui, at, Align2::LEFT_CENTER, title, bold(size::TEXT), look.text);
    let count =
        if of > has && has > 0 { words.some_of.as_str().replace("{has}", &has.to_string()).replace("{of}", &of.to_string()) } else { of.to_string() };
    if of > 0 {
        say(ui, pos2(title.right() + gap::S, at.y), Align2::LEFT_CENTER, &count, font(size::SMALL), look.quiet);
    }
}

/// What stands under `name`.
fn caption_of(view: &View, name: &str, caption: Caption) -> String {
    match caption {
        Caption::Name => name.to_string(),
        Caption::Sides => {
            let letter = view.get(name);
            format!("{}  {}", number(letter.left().round()), number(letter.right().round()))
        }
        Caption::Width => number(view.get(name).width.round()),
        Caption::Code => {
            let code = view.doc.font.glyph(name).and_then(|g| g.unicodes.first().copied());
            code.map_or_else(|| "–".to_string(), |c| format!("{c:04X}"))
        }
        Caption::None => String::new(),
    }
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
    stale: bool,
    words: &GlyphsWords,
    hits: &mut Vec<Hit>,
) {
    let look = Look::of(ui);
    let view = &cx.view;
    let response = ui.interact(rect, ui.scope_id().with(("letter", i)), Sense::click());
    response.widget_info(|| {
        let name = match item {
            Item::Has(name) => name.to_string(),
            Item::Lacks(wish) => format!("{}, {}", wish.name, words.lacks.as_str()),
        };
        WidgetInfo::selected(Role::Button, true, on, name)
    });
    if on || response.hovered() {
        let ground = Rect::from_min_max(rect.min + vec2(1.0, 0.0), rect.max - vec2(1.0, 3.0));
        ui.painter().rect_filled(ground, look.radius_chip, if on { look.soft } else { look.band });
    }
    let base = rect.top() + style.size * 0.72;
    let mut mark = None;
    let words_under = match item {
        Item::Has(name) => {
            let drawn = view.get(name);
            let scale = scale_of(view, style.size);
            let wide = drawn.width as f32 * scale;
            let glyph = view.doc.font.glyph(name);
            let export = glyph.is_none_or(|g| g.export);
            let ink = if export { look.ink } else { look.between };
            if drawn.bounds.is_some() {
                cx.ink.letter(ui.painter(), &drawn, pos2(rect.center().x - wide / 2.0, base), scale, ink);
            } else if let Some(sign) = sign(glyph.and_then(|g| g.unicodes.first().copied())) {
                // Nothing is drawn yet: the sign stands there pale.
                say(ui, pos2(rect.center().x, rect.top() + style.size * 0.5), Align2::CENTER_CENTER, &sign, font(style.size * 0.55), look.pale);
            }
            if glyph.is_some_and(|g| !g.info.note.trim().is_empty()) {
                let corner = rect.right_top() + vec2(-5.0, 4.0);
                let points = vec![corner - vec2(7.0, 0.0), corner, corner + vec2(0.0, 7.0)];
                ui.painter().add(Shape::convex_polygon(points, look.between, Stroke::NONE));
            }
            mark = glyph.and_then(|g| mark_of(g.info.color.as_ref())).and_then(|m| look.marks.get(m));
            if cap > 6.0 { caption_of(view, name, style.caption) } else { String::new() }
        }
        Item::Lacks(wish) => {
            let sign = wish.sign();
            if !sign.is_empty() {
                say(ui, pos2(rect.center().x, rect.top() + style.size * 0.5), Align2::CENTER_CENTER, &sign, font(style.size * 0.55), look.pale);
            }
            if cap > 6.0 && (response.hovered() || on || sign.is_empty()) { wish.name.to_string() } else { String::new() }
        }
    };
    if !words_under.is_empty() {
        let colour = if on { look.hold } else { look.quiet };
        let shift = if mark.is_some() { 5.0 } else { 0.0 };
        let galley = lay_in(ui.painter(), &words_under, font(size::CAPTION), colour, rect.width() - gap::S - 2.0 * shift);
        let at = pos2(rect.center().x + shift, rect.top() + style.size + 6.0);
        let text = Align2::CENTER_CENTER.anchor_size(at, galley.size());
        ui.painter().galley(text.min, galley, colour);
        if let Some(mark) = mark {
            ui.painter().circle_filled(pos2(text.left() - 7.0, at.y), 3.0, *mark);
        }
    } else if let Some(mark) = mark {
        ui.painter().circle_filled(pos2(rect.right() - gap::S, rect.top() + gap::S), 3.0, *mark);
    }
    if stale {
        let side = size::icon();
        let at = Rect::from_min_size(rect.left_top() + vec2(3.0, 2.0), vec2(side, side));
        icon::paint(ui.painter(), at, Icon::Chain, side, look.warn);
    }
    if response.double_clicked() {
        hits.push(Hit::Open(i));
    } else if response.clicked() {
        hits.push(Hit::Press(i, How::of(ui)));
    }
    if response.secondary_clicked() {
        let at = response.interact_pointer_pos().unwrap_or(rect.center());
        hits.push(Hit::Menu(i, at));
    }
}
