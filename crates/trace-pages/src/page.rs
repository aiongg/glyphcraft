//! The part Page: the lines of a scan, each with a field for what it says; once that is typed, a box around each letter and the
//! names below.

use egui::{Align, Align2, CursorIcon, FontId, Key, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::{Face, Typed, field_in_place, field_in_place_or, font_as, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Look, Way, fill, own, size, t};
use glyphcraft_scan::reading::{Change, Letter, Line, Repair, Side};

use crate::pictures::{Kept, Part, part};
use crate::work::{Job, Sheet, State, Work};

/// The x-height of the scan in the window, at most.
const X_HEIGHT: f64 = 22.0;
/// What is shown of the page over and under the baseline of a line, and beside its text, in x-heights.
const OVER: f64 = 1.9;
const UNDER: f64 = 0.9;
const BESIDE: f64 = 2.5;
const EDGE: f32 = 10.0;
/// The names under a line, and the field in their place.
const NAMES: f32 = 24.0;
const FIELD: f32 = 22.0;
/// The field of a line is at least this wide, and that of a letter that stands alone.
const SHORT: f32 = 90.0;
const ONE: f32 = 30.0;
/// The field for the name of one letter.
const NAME: f32 = 64.0;
/// How near to a side of a box the pointer takes it.
const NEAR: f32 = 4.0;

type Box64 = glyphcraft_geom::Rect;

#[derive(Default)]
pub struct Page {
    sheet: Option<u64>,
    field: Option<Field>,
    /// The box that gets a name, and its field.
    naming: Option<Field>,
    named: usize,
    drag: Option<Drag>,
    /// The box with the menu: its line and a point of the page in it.
    marked: Option<(usize, usize)>,
    /// The place the arrows to doubtful ones came to, as [`stops`] counts them, or the letter that the page was opened for.
    doubt: Option<(usize, usize)>,
    /// The strip the menu or the field of a letter is in: its line, or none for the whole page.
    shown_in: Option<usize>,
    /// The line to scroll to.
    reveal: Option<usize>,
    strips: Option<Kept<(u64, Part, u32)>>,
}

struct Field {
    line: usize,
    before: String,
    words: String,
}

#[derive(Clone, Copy)]
struct Drag {
    what: Held,
    /// Where it goes to, on the page.
    to: Point,
    /// Let go; it stays in sight until the page has it.
    done: bool,
}

#[derive(Clone, Copy)]
enum Held {
    Side(Side, Box64),
    /// A new box, from this corner on.
    Box(Point),
}

impl Drag {
    fn shown(&self) -> Box64 {
        match self.what {
            Held::Side(side, from) => {
                let mut to = from;
                match side {
                    Side::Left => to.x0 = self.to.x.min(from.x1 - 1.0),
                    Side::Right => to.x1 = self.to.x.max(from.x0 + 1.0),
                    Side::Top => to.y0 = self.to.y.min(from.y1 - 1.0),
                    Side::Bottom => to.y1 = self.to.y.max(from.y0 + 1.0),
                }
                to
            }
            Held::Box(from) => Box64::from_points(from, self.to),
        }
    }
}

/// The part of the page shown for a line, and where it stands in the window. Without a line it is the whole page, on which
/// a letter can be anywhere.
#[derive(Clone, Copy)]
struct Strip {
    line: Option<usize>,
    part: Part,
    rect: Rect,
    scale: f64,
}

impl Strip {
    fn to_page(self, at: Pos2) -> Point {
        let along = |at: f32, from: f32, px: u32| f64::from(at - from) / self.scale + f64::from(px);
        Point::new(along(at.x, self.rect.left(), self.part.left), along(at.y, self.rect.top(), self.part.top))
    }

    fn to_window(self, at: Point) -> Pos2 {
        let along = |at: f64, px: u32, from: f32| ((at - f64::from(px)) * self.scale) as f32 + from;
        pos2(along(at.x, self.part.left, self.rect.left()), along(at.y, self.part.top, self.rect.top()))
    }

    /// The lines in it.
    fn lines(self, sheet: &Sheet) -> impl Iterator<Item = (usize, &Line)> {
        sheet.lines.iter().enumerate().filter(move |(at, _)| self.line.is_none_or(|line| line == *at))
    }

    /// Where the names of its letters stand, for a letter with these bounds.
    fn below(self, bounds: Box64) -> f32 {
        if self.line.is_some() { self.rect.bottom() } else { self.place(bounds).bottom() }
    }

    fn place(self, bounds: Box64) -> Rect {
        Rect::from_min_max(self.to_window(Point::new(bounds.x0, bounds.y0)), self.to_window(Point::new(bounds.x1, bounds.y1)))
    }

    /// Where the field of a line stands: under its ink, or under a letter that stands alone.
    fn field(self, line: &Line) -> Option<Rect> {
        let own = self.place(extent(line)?);
        let top = self.below(line.bounds) + 1.0;
        let (left, wide) = if self.line.is_some() {
            let wide = own.width().max(SHORT).min(self.rect.width());
            (own.left().min(self.rect.right() - wide).max(self.rect.left()), wide)
        } else {
            let wide = own.width().clamp(ONE, NAME);
            (own.center().x - wide / 2.0, wide)
        };
        Some(Rect::from_min_size(pos2(left, top), vec2(wide, FIELD)))
    }
}

fn extent(line: &Line) -> Option<Box64> {
    Some(line.bounds).filter(|bounds| bounds.area() > 0.0)
}

/// Whether the letter of a line goes by its text, for a page whose letters stand alone: a name given by hand goes before the text.
fn goes_by_text(line: &Line) -> bool {
    match line.letters.as_slice() {
        [] => true,
        [one] => one.name.is_empty() || line.typed.as_deref().is_some_and(|typed| typed.trim() == one.name),
        _ => false,
    }
}

fn middle_of(mut numbers: Vec<f64>) -> f64 {
    numbers.sort_by(f64::total_cmp);
    numbers.get(numbers.len() / 2).copied().unwrap_or(0.0)
}

/// The lines of one column of the page after the other, each with its part of the page; `aside` is what is shown beside its
/// text, in x-heights. Gives also the usual x-height.
pub fn parts(sheet: &Sheet, page: (u32, u32), aside: f64) -> (Vec<(usize, Part)>, f64) {
    let lines: Vec<(usize, Box64, &Line)> = sheet.lines.iter().enumerate().filter_map(|(at, line)| Some((at, extent(line)?, line))).collect();
    let x_height = middle_of(lines.iter().map(|(_, _, line)| line.x_height).collect()).max(1.0);
    // A column ends where the next line stands higher than the one before.
    let mut columns: Vec<Vec<usize>> = Vec::new();
    let mut before: Option<f64> = None;
    for (at, (_, own, _)) in lines.iter().enumerate() {
        if before.is_none_or(|before| own.y1 < before - x_height) {
            columns.push(Vec::new());
        }
        if let Some(column) = columns.last_mut() {
            column.push(at);
        }
        before = Some(own.y1);
    }
    let of = |at: &usize| lines.get(*at).map(|(_, own, _)| *own);
    let bodies: Vec<Box64> = columns
        .iter()
        .filter_map(|column| {
            let usual = middle_of(column.iter().filter_map(of).map(|own| own.width()).collect());
            let body = column.iter().filter_map(of).filter(|own| own.width() <= 1.3 * usual.max(1.0));
            body.reduce(|all, one| all.union(one))
        })
        .collect();
    let mut parts: Vec<(usize, Part)> = Vec::new();
    for (column, body) in columns.iter().zip(&bodies) {
        for (line, own, text) in column.iter().filter_map(|at| lines.get(*at)) {
            let wide = own.union(*body);
            let (mut x0, mut x1) = (wide.x0.min(own.x0) - aside * x_height, wide.x1.max(own.x1) + aside * x_height);
            for other in &bodies {
                if other.x0 >= own.x1 {
                    x1 = x1.min((own.x1 + other.x0) / 2.0).max(own.x1);
                }
                if other.x1 <= own.x0 {
                    x0 = x0.max((own.x0 + other.x1) / 2.0).min(own.x0);
                }
            }
            let base = text.base;
            let y0 = (base - OVER * x_height).min(own.y0 - 2.0);
            let y1 = (base + UNDER * x_height).max(own.y1 + 2.0);
            let px = |value: f64, most: u32| value.clamp(0.0, f64::from(most)) as u32;
            let (left, top) = (px(x0.floor(), page.0), px(y0.floor(), page.1));
            let (right, bottom) = (px(x1.ceil(), page.0).max(left + 1), px(y1.ceil(), page.1).max(top + 1));
            parts.push((*line, Part { left, top, right, bottom }));
        }
    }
    (parts, x_height)
}

/// The parts one below the other from the top of the window on, and the whole page after them; gives also how high they are
/// together. Of a page whose letters stand alone there is the whole page only.
fn strips(sheet: &Sheet, page: (u32, u32), alone: bool, left: f32, room: Vec2) -> (Vec<Strip>, f32) {
    let width = room.x;
    let (parts, x_height) = parts(sheet, page, BESIDE);
    let parts = if alone { Vec::new() } else { parts };
    let widest = parts.iter().map(|(_, part)| part.right - part.left).max().unwrap_or(1);
    let scale = (f64::from(width.max(1.0)) / f64::from(widest.max(1))).min(X_HEIGHT / x_height);
    let mut top = EDGE;
    let mut strips: Vec<Strip> = parts
        .into_iter()
        .map(|(line, part)| {
            let across = (f64::from(part.right - part.left) * scale) as f32;
            let high = (f64::from(part.bottom - part.top) * scale) as f32;
            let rect = Rect::from_min_size(pos2(left + (width - across) / 2.0, top), vec2(across, high));
            top += high + NAMES;
            Strip { line: Some(line), part, rect, scale }
        })
        .collect();
    let (wide, high) = (f64::from(page.0.max(1)), f64::from(page.1.max(1)));
    let scale = (f64::from(width.max(1.0)) / wide).min(f64::from((room.y - 2.0 * EDGE - NAMES).max(FIELD)) / high);
    let size = vec2((wide * scale) as f32, (high * scale) as f32);
    let rect = Rect::from_min_size(pos2(left + (width - size.x) / 2.0, top), size);
    strips.push(Strip { line: None, part: Part { left: 0, top: 0, right: page.0, bottom: page.1 }, rect, scale });
    top += size.y + NAMES;
    (strips, top + EDGE)
}

/// The strip of a line nearest to a place, for what began in `own`. The whole page is by itself.
fn nearest(strips: &[Strip], own: Strip, at: Pos2) -> Strip {
    let far = |strip: &&Strip| strip.rect.distance_sq_to_pos(at);
    let lines = strips.iter().filter(|strip| own.line.is_some() && strip.line.is_some());
    lines.min_by(|one, other| far(one).total_cmp(&far(other))).copied().unwrap_or(own)
}

/// The letter a point of the page is in; of boxes over each other the smallest.
fn letter_at(strip: Strip, sheet: &Sheet, at: Point) -> Option<(usize, usize)> {
    let all = strip.lines(sheet).flat_map(|(at, line)| line.letters.iter().enumerate().map(move |(place, letter)| ((at, place), letter)));
    let inside = all.filter(|(_, letter)| letter.bounds.contains(at));
    inside.min_by(|(_, one), (_, other)| one.bounds.area().total_cmp(&other.bounds.area())).map(|(place, _)| place)
}

/// The side of a box near the pointer. The box it is in goes before its neighbour.
fn side_at(strip: Strip, sheet: &Sheet, at: Pos2) -> Option<(Side, Box64)> {
    let page = strip.to_page(at);
    let mut best: Option<(bool, f32, Side, Box64)> = None;
    for letter in strip.lines(sheet).flat_map(|(_, line)| line.letters.iter()) {
        let place = strip.place(letter.bounds);
        if !place.expand(NEAR).contains(at) {
            continue;
        }
        let outside = !letter.bounds.contains(page);
        let room = if outside { NEAR } else { NEAR.min(place.width() / 4.0) };
        let sides = [
            (Side::Left, (at.x - place.left()).abs(), room),
            (Side::Right, (at.x - place.right()).abs(), room),
            (Side::Top, (at.y - place.top()).abs(), NEAR.min(place.height() / 4.0)),
            (Side::Bottom, (at.y - place.bottom()).abs(), NEAR.min(place.height() / 4.0)),
        ];
        for (side, far, room) in sides {
            if far <= room && best.is_none_or(|(out, least, ..)| (outside, far) < (out, least)) {
                best = Some((outside, far, side, letter.bounds));
            }
        }
    }
    best.map(|(_, _, side, bounds)| (side, bounds))
}

/// The places the person has to look at, each by its line and its number there: letters by their place in the line, after them
/// the ink that is left over, then the characters without ink.
fn stops(sheet: &Sheet) -> Vec<(usize, usize)> {
    let of = |(at, line): (usize, &Line)| {
        let letters = line.letters.len();
        let open = line.letters.iter().enumerate().filter(|(_, letter)| letter.is_open()).map(|(place, _)| place);
        open.chain(letters..letters + line.left.len() + line.missing.len()).map(move |place| (at, place)).collect::<Vec<_>>()
    };
    sheet.lines.iter().enumerate().flat_map(of).collect()
}

pub fn count_doubtful(sheet: &Sheet) -> usize {
    stops(sheet).len()
}

impl Page {
    fn turn_to(&mut self, sheet: u64) {
        if self.sheet != Some(sheet) {
            let strips = self.strips.take();
            *self = Page { sheet: Some(sheet), strips, ..Page::default() };
        }
    }

    /// Forgets what it held of lines, which are others now.
    pub fn forget(&mut self) {
        (self.field, self.naming, self.drag, self.marked, self.doubt) = (None, None, None, None, None);
    }

    /// After a line was typed: the lines can have other numbers.
    pub fn follow(&mut self, sheet: u64, before: &State, now: &State) {
        if self.sheet != Some(sheet) {
            return;
        }
        let to = |line: usize| {
            let (old, new) = (before.place(sheet)?, now.place(sheet)?);
            now.line_at(new, before.point_of(old, line)?)
        };
        let field = |field: Option<Field>| field.and_then(|field| Some(Field { line: to(field.line)?, ..field }));
        let place = |place: Option<(usize, usize)>| place.and_then(|(line, at)| Some((to(line)?, at)));
        // A letter can have another number in its line, or be gone: it is found by the middle of its box.
        let letter = |(line, at): (usize, usize)| {
            let (old, new) = (before.place(sheet)?, now.place(sheet)?);
            let middle = before.reading.letter((old, line, at))?.bounds.center();
            let middle = now.reading.page(new)?.from_scan(before.reading.page(old)?.to_scan(middle));
            let line = to(line)?;
            let lines = now.reading.lines(new);
            let own = lines.get(line)?.letters.iter().enumerate().filter(|(_, letter)| letter.bounds.contains(middle));
            own.min_by(|a, b| a.1.bounds.area().total_cmp(&b.1.bounds.area())).map(|(at, _)| (line, at))
        };
        self.field = field(self.field.take());
        self.naming = self.naming.take().and_then(|field| {
            let (line, at) = letter((field.line, self.named))?;
            self.named = at;
            Some(Field { line, ..field })
        });
        (self.marked, self.doubt) = (self.marked.and_then(letter), place(self.doubt));
    }

    /// Whether the field of a line is open and nothing is in it.
    pub fn is_in_empty_line(&self) -> bool {
        self.field.as_ref().is_some_and(|field| field.words.is_empty())
    }

    pub fn is_typing(&self) -> bool {
        self.field.is_some() || self.naming.is_some()
    }

    /// Goes to the next doubtful place, or to the one before.
    pub fn next_doubtful(&mut self, sheet: &Sheet, back: bool) {
        let all = stops(sheet);
        let next = match self.doubt {
            Some(now) if back => all.iter().rev().find(|place| **place < now).or(all.last()),
            Some(now) => all.iter().find(|place| **place > now).or(all.first()),
            None if back => all.last(),
            None => all.first(),
        };
        self.doubt = next.copied();
        self.reveal = next.map(|(line, _)| *line);
    }

    /// Goes to the letter at a point of the scan.
    pub fn go_to(&mut self, state: &State, sheet: &Sheet, at: Point) {
        self.turn_to(sheet.id);
        let Some(at) = state.place(sheet.id).and_then(|scan| state.reading.page(scan)).map(|page| page.from_scan(at)) else { return };
        let letter = |(n, line): (usize, &Line)| Some((n, line.letters.iter().position(|letter| letter.bounds.contains(at))?));
        self.doubt = sheet.lines.iter().enumerate().find_map(letter);
        self.reveal = self.doubt.map(|(line, _)| line);
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, state: &State, sheet: &Sheet, work: &mut Work) {
        self.turn_to(sheet.id);
        let Some(scan) = state.place(sheet.id) else { return };
        let Some(page) = state.reading.page(scan) else { return };
        if self.drag.is_some_and(|drag| drag.done) && !work.repairs(sheet.id) {
            self.drag = None;
        }
        let typed: Vec<(usize, Option<String>)> =
            work.typed(sheet.id).into_iter().filter_map(|(at, text)| Some((state.line_at(scan, at)?, text))).collect();
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("page"));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        let alone = state.reading.ink(scan).is_some_and(|ink| ink.alone);
        // The first empty field says what to do, unless one is open, which says it itself.
        let first = sheet.lines.iter().position(|line| line.typed.is_none() && extent(line).is_some()).filter(|_| !alone && self.field.is_none());
        let room = vec2(rect.width() - 2.0 * EDGE, rect.height());
        let (strips, high) = strips(sheet, (page.ink.width(), page.ink.height()), alone, rect.left() + EDGE, room);
        ScrollArea::vertical().id_salt(("page", sheet.id)).auto_shrink(false).show_viewport(&mut child, |ui, _| {
            ui.set_height(high);
            let down = vec2(0.0, ui.max_rect().top());
            let strips: Vec<Strip> = strips.into_iter().map(|strip| Strip { rect: strip.rect.translate(down), ..strip }).collect();
            if let Some(strip) = self.reveal.take().and_then(|line| strips.iter().find(|strip| strip.line.is_none_or(|own| own == line))) {
                ui.scroll_to_rect(strip.rect.expand2(vec2(0.0, NAMES)), Some(Align::Center));
            }
            if ui.input(|input| input.key_pressed(Key::Escape)) {
                self.drag = self.drag.filter(|drag| drag.done);
            }
            for strip in &strips {
                let whole = strip.rect.with_max_y(strip.rect.bottom() + NAMES);
                if !ui.is_rect_visible(whole) {
                    continue;
                }
                self.picture(ui, *strip, sheet, &page.ink);
                for (at, line) in strip.lines(sheet) {
                    self.boxes(ui, *strip, at, line);
                }
                self.act(ui, *strip, alone, &strips, sheet, &|at| page.to_scan(at), work);
                for (at, line) in strip.lines(sheet).filter(|_| alone || strip.line.is_some()) {
                    if self.field.as_ref().is_some_and(|field| field.line == at) {
                        self.type_in(ui, *strip, alone, state, scan, sheet, work);
                        continue;
                    }
                    let doubt = self.doubt.filter(|(line, _)| *line == at).map(|(_, place)| place);
                    match typed.iter().rev().find(|(own, _)| *own == at).map(|(_, text)| text.as_deref()) {
                        Some(Some(text)) => written(ui, *strip, line, text),
                        Some(None) => empty(ui, *strip, line, ""),
                        None if line.typed.is_some() => names(ui, *strip, line, doubt),
                        None => empty(ui, *strip, line, if first == Some(at) { t("Type this line") } else { "" }),
                    }
                }
                self.name_in(ui, *strip, sheet, &|at| page.to_scan(at), work);
            }
            if let Some(drag) = self.drag {
                let shown = drag.shown();
                let look = Look::of(ui);
                for strip in &strips {
                    let place = strip.place(shown).intersect(strip.rect);
                    if place.is_positive() {
                        ui.painter().rect(place, 0.0, look.hold.gamma_multiply(0.08), Stroke::new(1.5, look.hold), StrokeKind::Outside);
                    }
                }
            }
        });
    }

    fn picture(&mut self, ui: &Ui, strip: Strip, sheet: &Sheet, ink: &glyphcraft_scan::Picture) {
        let step = (1.0 / (strip.scale * f64::from(ui.ctx().pixels_per_point()))).floor().max(1.0) as u32;
        let kept = self.strips.get_or_insert_with(|| Kept::new(60));
        let texture = kept.get(ui, &(sheet.drawn, strip.part, step), || part(ink, strip.part, step));
        let [w, h] = texture.size();
        let long = |pixels: usize| (pixels as f64 * f64::from(step) * strip.scale) as f32;
        let place = Rect::from_min_size(strip.rect.min, vec2(long(w), long(h)));
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().with_clip_rect(strip.rect.intersect(ui.clip_rect())).image(texture.id(), place, all, Look::of(ui).ink);
    }

    fn boxes(&self, ui: &Ui, strip: Strip, number: usize, line: &Line) {
        let look = Look::of(ui);
        let (mut doubts, mut marked) = (Vec::new(), None);
        for (at, letter) in line.letters.iter().enumerate() {
            let place = strip.place(letter.bounds);
            if self.marked == Some((number, at)) || self.doubt == Some((number, at)) {
                marked = Some(place);
            } else if letter.is_open() {
                doubts.push(place);
            } else {
                ui.painter().rect_stroke(place, 0.0, Stroke::new(1.0, look.hand.gamma_multiply(0.5)), StrokeKind::Middle);
            }
        }
        for (at, left) in (line.letters.len()..).zip(line.left.iter()) {
            let place = strip.place(*left);
            if self.doubt == Some((number, at)) {
                marked = Some(place);
            } else {
                doubts.push(place);
            }
        }
        // Over the boxes beside them.
        for place in doubts {
            ui.painter().rect(place, 0.0, look.warn.gamma_multiply(0.14), Stroke::new(1.5, look.warn), StrokeKind::Middle);
        }
        if let Some(place) = marked {
            ui.painter().rect(place, 0.0, look.hold.gamma_multiply(0.1), Stroke::new(1.5, look.hold), StrokeKind::Middle);
        }
    }

    #[allow(clippy::too_many_arguments, reason = "one strip among the others, and what is done in it")]
    fn act(&mut self, ui: &mut Ui, strip: Strip, alone: bool, strips: &[Strip], page: &Sheet, to_scan: &dyn Fn(Point) -> Point, work: &mut Work) {
        let sheet = page.id;
        let id = ui.scope_id().with(("line", sheet, strip.line));
        let own = ui.interact(strip.rect.with_max_y(strip.rect.bottom() + NAMES), id, Sense::click_and_drag());
        own.widget_info(|| {
            let line = strip.line.and_then(|at| Some((at, page.lines.get(at)?)));
            let label = match line {
                Some((at, line)) => fill!("Line {value}: {text}", value = at + 1, text = line.text).shown().to_owned(),
                None => t("Whole Page").to_owned(),
            };
            WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        let in_strip = |at: &Pos2| strip.rect.expand(NEAR).contains(*at);
        // The field under the pointer, or the letter that stands alone over it.
        let field_at = |at: Pos2| {
            let fields = || strip.lines(page).filter(|(_, line)| strip.line.is_some() || (alone && goes_by_text(line)));
            let over = |line: &Line| alone && extent(line).is_some_and(|own| own.contains(strip.to_page(at)));
            let under = fields().find(|(_, line)| strip.field(line).is_some_and(|place| place.contains(at)));
            under.or_else(|| fields().filter(|(_, line)| over(line)).min_by(|(_, a), (_, b)| a.bounds.area().total_cmp(&b.bounds.area())))
        };
        if let Some(at) = own.hover_pos().filter(|_| self.drag.is_none()) {
            let inside = in_strip(&at);
            let icon = match side_at(strip, page, at).filter(|_| inside) {
                Some((Side::Left | Side::Right, _)) => Some(CursorIcon::ResizeHorizontal),
                Some(_) => Some(CursorIcon::ResizeVertical),
                None if field_at(at).is_some() => Some(CursorIcon::Text),
                None if !inside => None,
                None if letter_at(strip, page, strip.to_page(at)).is_none() => Some(CursorIcon::Crosshair),
                None => Some(CursorIcon::Text),
            };
            if let Some(icon) = icon {
                ui.set_cursor_icon(icon);
            }
        }
        if own.drag_started_by(egui::PointerButton::Primary)
            && let Some(from) = ui.input(|input| input.pointer.press_origin())
        {
            // From the names on, a box belongs to the line that is nearer: a large initial is begun above its line.
            let over = nearest(strips, strip, from);
            let place = over.to_page(from);
            let what = match side_at(strip, page, from).filter(|_| in_strip(&from)) {
                Some((side, bounds)) => Some(Held::Side(side, bounds)),
                None => letter_at(strip, page, place).is_none().then_some(Held::Box(place)),
            };
            self.drag = what.map(|what| Drag { what, to: place, done: false });
        }
        if let Some(drag) = self.drag.as_mut().filter(|drag| !drag.done)
            && own.dragged()
            && let Some(at) = own.interact_pointer_pos()
        {
            // A new box can end in another line; a side stays in its own.
            let over = match drag.what {
                Held::Side(..) => strip,
                Held::Box(_) => nearest(strips, strip, at),
            };
            drag.to = over.to_page(at);
        }
        if own.drag_stopped()
            && let Some(drag) = self.drag.filter(|drag| !drag.done)
        {
            let shown = drag.shown();
            let repair = match drag.what {
                Held::Side(side, bounds) => Some(Repair::new(to_scan(bounds.center()), Change::Drag(side, to_scan(drag.to)))),
                // A box of a few pixels is a slip of the hand.
                Held::Box(from) => (shown.width() * strip.scale > 4.0 && shown.height() * strip.scale > 4.0)
                    .then(|| Repair::new(to_scan(from), Change::Add(to_scan(drag.to), None))),
            };
            match repair {
                Some(repair) => {
                    self.drag = Some(Drag { done: true, ..drag });
                    self.doubt = None;
                    work.ask(Job::Repair(sheet, repair));
                }
                None => self.drag = None,
            }
        }
        if own.clicked() {
            (self.marked, self.naming) = (None, None);
            let at = own.interact_pointer_pos();
            let of_strip = strip.line.and_then(|at| Some((at, page.lines.get(at)?)));
            if let Some((at, line)) = of_strip.or_else(|| field_at(at?)) {
                self.open(at, line, work, sheet);
            } else if let Some((at, letter)) = at.and_then(|at| letter_at(strip, page, strip.to_page(at))) {
                self.shown_in = strip.line;
                self.name(at, letter, page);
            }
        }
        if own.secondary_clicked() {
            let at = own.interact_pointer_pos().and_then(|at| letter_at(strip, page, strip.to_page(at)));
            self.marked = at;
            self.shown_in = strip.line;
        }
        if let Some((number, at)) = self.marked.filter(|_| self.shown_in == strip.line)
            && let Some(line) = page.lines.get(number)
            && let Some(letter) = line.letters.get(at)
        {
            let (mut asked, mut names) = (None, false);
            context_menu(ui, &own, "Letter", |ui| {
                names = menu_row(ui, "Name…", true);
                for (label, enabled, change) in [
                    ("Split", true, Change::Split(None)),
                    ("Join with Next", at + 1 < line.letters.len(), Change::JoinNext),
                    ("Not a Letter", true, Change::NotALetter),
                ] {
                    if menu_row(ui, label, enabled) {
                        asked = Some(change);
                    }
                }
            });
            if names {
                self.shown_in = strip.line;
                self.name(number, at, page);
            } else if let Some(change) = asked {
                work.ask(Job::Repair(sheet, Repair::new(to_scan(letter.bounds.center()), change)));
                (self.marked, self.doubt) = (None, None);
            } else if ui.input(|input| input.pointer.primary_clicked() || input.key_pressed(Key::Escape)) {
                self.marked = None;
            }
        }
    }

    /// Opens the field for the name of one letter.
    fn name(&mut self, line: usize, at: usize, sheet: &Sheet) {
        let Some(letter) = sheet.lines.get(line).and_then(|line| line.letters.get(at)) else { return };
        (self.field, self.named) = (None, at);
        self.naming = Some(Field { line, before: letter.name.clone(), words: letter.name.clone() });
    }

    /// The field for the name of one letter, under its box.
    fn name_in(&mut self, ui: &mut Ui, strip: Strip, sheet: &Sheet, to_scan: &dyn Fn(Point) -> Point, work: &mut Work) {
        let Some(field) = self.naming.as_mut().filter(|_| self.shown_in == strip.line) else { return };
        let Some(letter) = sheet.lines.get(field.line).and_then(|line| line.letters.get(self.named)) else {
            self.naming = None;
            return;
        };
        let middle = strip.place(letter.bounds).center().x;
        let place = Rect::from_min_size(pos2(middle - NAME / 2.0, strip.below(letter.bounds) + 1.0), vec2(NAME, FIELD));
        let Some(typed) = field_in_place(ui, place, "Name", &mut field.words) else { return };
        let name = field.words.trim().to_owned();
        if typed != Typed::Left && !name.is_empty() && name != field.before {
            work.ask(Job::Repair(sheet.id, Repair::new(to_scan(letter.bounds.center()), Change::Name(name))));
        }
        (self.naming, self.marked, self.doubt) = (None, None, None);
    }

    fn open(&mut self, at: usize, line: &Line, work: &Work, sheet: u64) {
        // What was typed and is still on its way counts, when it is the only one.
        let waiting = work.typed(sheet);
        let words = match waiting.as_slice() {
            [(_, Some(text))] if self.field.as_ref().is_some_and(|field| field.line == at) => text.clone(),
            _ => line.typed.clone().unwrap_or_default(),
        };
        self.field = Some(Field { line: at, before: words.clone(), words });
    }

    #[allow(clippy::too_many_arguments, reason = "the field of one line and where it leads to")]
    fn type_in(&mut self, ui: &mut Ui, strip: Strip, alone: bool, state: &State, scan: usize, sheet: &Sheet, work: &mut Work) {
        let Some(field) = &mut self.field else { return };
        let Some(place) = sheet.lines.get(field.line).and_then(|line| strip.field(line)) else {
            self.field = None;
            return;
        };
        let hint = if alone { "" } else { t("Type this line") };
        let Some(typed) = field_in_place_or(ui, place, fill!("Line {value}", value = field.line + 1), own(hint), &mut field.words) else {
            return;
        };
        let (at, text) = (field.line, field.words.trim());
        if typed != Typed::Left
            && text != field.before.trim()
            && let Some(point) = state.point_of(scan, at)
        {
            work.ask(Job::Type(sheet.id, point, Some(text.to_owned()).filter(|text| !text.is_empty())));
        }
        let mut lines = sheet.lines.iter().enumerate().filter(|(_, line)| extent(line).is_some() && (!alone || goes_by_text(line)));
        let next = match typed {
            Typed::Entered | Typed::Next => lines.find(|(own, _)| *own > at),
            Typed::Previous => lines.rfind(|(own, _)| *own < at),
            Typed::Away | Typed::Left => None,
        };
        self.field = None;
        if let Some((next, line)) = next {
            self.open(next, line, work, sheet.id);
            self.reveal = Some(next);
        }
    }
}

/// The field of a line without text, and the names that letters of it were given by hand.
fn empty(ui: &Ui, strip: Strip, line: &Line, hint: &'static str) {
    let look = Look::of(ui);
    let Some(place) = strip.field(line) else { return };
    ui.painter().rect(place, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    if !line.letters.is_empty() {
        names(ui, strip, line, None);
    } else if !hint.is_empty() {
        // The field that opens here writes the same words, at the side the window reads from.
        let words = Way::of(place).rect(place.with_min_x(place.left() + 6.0));
        words_in(ui, words, own(hint), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
    }
}

/// What was typed for a line while its letters are still looked for.
fn written(ui: &Ui, strip: Strip, line: &Line, text: &str) {
    let Some(own) = extent(line) else { return };
    let (place, small) = (strip.place(own), FontId::proportional(size::SMALL));
    let (at, align) = if strip.line.is_some() { (place.left(), Align2::LEFT_CENTER) } else { (place.center().x, Align2::CENTER_CENTER) };
    ui.painter().text(pos2(at, strip.below(own) + NAMES / 2.0), align, text, small, Look::of(ui).quiet);
}

/// `doubt` is the place in the line that the arrows came to.
fn names(ui: &Ui, strip: Strip, line: &Line, doubt: Option<usize>) {
    let look = Look::of(ui);
    let Some(own) = extent(line) else { return };
    let middle = strip.below(own) + NAMES / 2.0;
    let small = FontId::proportional(size::SMALL);
    let bold = font_as(ui, Face::Bold, size::SMALL);
    let shown = |letter: &Letter| !letter.name.is_empty();
    for letter in line.letters.iter().filter(|letter| shown(letter)) {
        let at = pos2(strip.to_window(letter.anchor).x, middle);
        let (font, colour) = if letter.is_open() { (bold.clone(), look.warn) } else { (small.clone(), look.quiet) };
        ui.painter().text(at, Align2::CENTER_CENTER, &letter.name, font, colour);
    }
    // Typed, but not found on the page.
    let mut right = strip.place(own).right() + 8.0;
    for (at, missing) in (line.letters.len() + line.left.len()..).zip(&line.missing) {
        let colour = if doubt == Some(at) { look.hold } else { look.warn };
        right = ui.painter().text(pos2(right, middle), Align2::LEFT_CENTER, missing, bold.clone(), colour).right() + 4.0;
    }
}
