//! What is seen of the canvas: all lines of the tab lie on it, and the camera says which part is in the window, and how large.

use egui::{Align2, Pos2, Rect, pos2, vec2};
use glyphcraft_kit::Fit;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::state::{Camera, Tab};

use crate::plan::{Flow, Letter, MARGIN, Plan, Row};
use crate::{Page, behind};

/// The smallest and largest zoom.
pub(crate) const LEAST: f64 = 0.02;
pub(crate) const MOST: f64 = 400.0;
/// How much of the window the open letter and a single line take.
const LETTER: f64 = 0.62;
const LINE: f64 = 0.7;
/// From this height of the em on the screen on, in points, the open letter is large: every handle of it shows.
const ROOM: f64 = 340.0;
/// The least height of the em, in points, that *Zoom to All Lines* makes: smaller letters can't be read.
const READABLE: f64 = 24.0;

impl Page<'_> {
    /// A place of the plan on the screen.
    pub fn screen(&self, x: f64, y: f64) -> Pos2 {
        let (x, y) = self.plan.flow.to_canvas(x, y);
        self.shows(x, y)
    }

    /// A point of the canvas on the screen.
    fn shows(&self, x: f64, y: f64) -> Pos2 {
        let (x, y) = ((x - self.camera.x) * self.camera.scale, (y - self.camera.y) * self.camera.scale);
        pos2(self.room.left() + x as f32, self.room.top() + y as f32)
    }

    /// Whether the open letter is so small that only the handles of selected nodes show.
    pub fn little_room(&self, row: &Row, letter: &Letter) -> bool {
        !is_large(self.cx.font(), (row, letter), &self.plan.flow.plan_camera(self.camera.beside_panels()))
    }

    /// Whether the open letter is large. Then it has the page to itself: nothing marks its line, and guides cross the whole page.
    pub fn large(&self) -> bool {
        large(self.cx.tab(), self.plan, self.cx.font(), &self.camera)
    }

    /// How high the em of a row is on the screen, in points.
    pub fn em(&self, row: &Row) -> f64 {
        em(self.cx.font(), row, self.camera.scale)
    }

    /// The place of the plan under a point of the screen.
    pub fn canvas(&self, at: Pos2) -> (f64, f64) {
        let (x, y) = self.spot(at);
        self.plan.flow.to_plan(x, y)
    }

    /// The rectangle on the screen between two places of the plan.
    pub fn area(&self, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> Rect {
        Rect::from_two_pos(self.screen(x0, y0), self.screen(x1, y1))
    }

    /// From edge to edge of the window, between two places across the lines.
    pub fn band(&self, top: f64, bottom: f64) -> Rect {
        let between = self.area((0.0, top), (0.0, bottom));
        if self.plan.flow.columns() {
            Rect::from_x_y_ranges(between.x_range(), self.room.y_range())
        } else {
            Rect::from_x_y_ranges(self.room.x_range(), between.y_range())
        }
    }

    /// Where a number stands beside a row at `x` along it, `gap` points from its edge: under a line, and at the side of a
    /// column that the next one is at.
    pub fn under(&self, x: f64, row: &Row, gap: f32) -> (Pos2, Align2) {
        let at = self.screen(x, row.bottom);
        match self.plan.flow {
            Flow::Lines => (at + vec2(0.0, gap), Align2::CENTER_TOP),
            Flow::Columns { rightward: true } => (at + vec2(gap, 0.0), Align2::LEFT_CENTER),
            Flow::Columns { rightward: false } => (at - vec2(gap, 0.0), Align2::RIGHT_CENTER),
        }
    }

    /// The part of the page no panel covers.
    pub fn free(&self) -> Rect {
        let [left, right] = self.camera.covered;
        Rect::from_x_y_ranges(self.room.left() + left as f32..=self.room.right() - right as f32, self.room.y_range())
    }

    /// The camera that shows this box of the plan.
    pub fn moved_to(&self, place: (f64, f64, f64, f64)) -> Camera {
        let flow = &self.plan.flow;
        let seen = showing(flow.plan_camera(self.camera.beside_panels()), place);
        flow.canvas_camera(seen).with_covered(self.camera.covers())
    }

    /// A place of the plan in the font units of a letter's glyph, which in a column can stand upright or lie on its side.
    pub fn in_glyph(&self, (x, y): (f64, f64), letter: &Letter, scale: f64) -> (f64, f64) {
        let (x, y) = self.plan.flow.to_canvas(x, y);
        let (from_x, from_y) = letter.origin();
        let (from_x, from_y) = self.plan.flow.to_canvas(from_x, from_y);
        let (right, down) = ((x - from_x) / scale, (y - from_y) / scale);
        if letter.lies() { (down, right) } else { (right, -down) }
    }

    /// The point of the canvas under a point of the screen, as the camera counts it.
    pub fn spot(&self, at: Pos2) -> (f64, f64) {
        let (x, y) = (f64::from(at.x - self.room.left()), f64::from(at.y - self.room.top()));
        (self.camera.x + x / self.camera.scale, self.camera.y + y / self.camera.scale)
    }
}

fn em(font: Option<&Font>, row: &Row, scale: f64) -> f64 {
    row.scale * scale * font.map_or(1000.0, |font| f64::from(font.units_per_em))
}

/// A letter that *Zoom to Letter* shows is large, however low the window is.
fn is_large(font: Option<&Font>, (row, letter): (&Row, &Letter), camera: &Camera) -> bool {
    em(font, row, camera.scale) >= ROOM || camera.scale >= letter_scale(font, row, letter, camera.room) * 0.99
}

/// Whether the open letter is large when seen through `camera`.
pub fn large(tab: Option<&Tab>, plan: &Plan, font: Option<&Font>, camera: &Camera) -> bool {
    tab.and_then(Tab::open_place)
        .and_then(|place| plan.letter(place))
        .is_some_and(|letter| is_large(font, letter, &plan.flow.plan_camera(camera.beside_panels())))
}

/// The camera a tab begins with: at the upper left, or for columns at the side the first one stands at, that line seen
/// whole and never larger than its own size.
pub fn beginning(plan: &Plan, room: Rect) -> Camera {
    plan.flow.canvas_camera(start(plan, room))
}

/// The same as it looks at the plan.
fn start(plan: &Plan, room: Rect) -> Camera {
    let [width, height] = size_of(room);
    let room = if plan.flow.columns() { [height, width] } else { [width, height] };
    let [along, _] = room;
    let whole = plan.rows.first().map_or(1.0, |row| along / (row.ends().1 + MARGIN).max(1.0));
    Camera { x: 0.0, y: 0.0, scale: whole.clamp(LEAST, 1.0), room, covered: [0.0; 2], under: 0.0 }
}

/// The camera that brings `fit` into the window.
pub fn fitted(tab: &Tab, plan: &Plan, font: Option<&Font>, fit: Fit, room: Rect) -> Camera {
    plan.flow.canvas_camera(seen_at(tab, plan, font, fit, room))
}

fn seen_at(tab: &Tab, plan: &Plan, font: Option<&Font>, fit: Fit, room: Rect) -> Camera {
    let start = start(plan, room);
    let [width, height] = start.room;
    let open = tab.open_place().and_then(|place| plan.letter(place));
    // From the upper left of these rows as many as go into the window.
    let from_left = |rows: &[&Row]| {
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return start };
        let right = rows.iter().map(|row| row.ends().1).fold(0.0, f64::max);
        let top = if first.head <= MARGIN { 0.0 } else { first.head - MARGIN / 2.0 };
        let least = READABLE / em(font, first, 1.0).max(1.0);
        let scale = (height / (last.deep + MARGIN / 2.0 - top).max(1.0)).max(least).min(width / (right + MARGIN).max(1.0));
        Camera { y: top, scale: scale.clamp(LEAST, 1.0), ..start }
    };
    let (left, right, row, scale) = match (fit, open) {
        (Fit::AllLines, _) => return from_left(&plan.rows.iter().collect::<Vec<_>>()),
        (Fit::Letter, Some((row, letter))) => match beside(font, row, letter).filter(|_| !plan.flow.columns()) {
            Some((left, right)) => {
                let scale = filling(row, right - left, start.room, LETTER);
                (letter.x + left, letter.x + right, row, scale)
            }
            None => (letter.x, letter.x + letter.advance, row, letter_scale(font, row, letter, start.room)),
        },
        _ => {
            let line = open.map_or(tab.line_now(), |(row, _)| row.line);
            let rows: Vec<&Row> = plan.rows.iter().filter(|row| row.line == line).collect();
            let [row] = rows.as_slice() else { return from_left(&rows) };
            let (left, right) = row.ends();
            (left, right, *row, filling(row, right - left, start.room, LINE))
        }
    };
    Camera { x: (left + right) / 2.0 - width / scale / 2.0, y: (row.top + row.bottom) / 2.0 - height / scale / 2.0, scale, ..start }
}

fn size_of(room: Rect) -> [f64; 2] {
    [f64::from(room.width()).max(1.0), f64::from(room.height()).max(1.0)]
}

/// From where to where a letter without a box is seen, on the canvas from its origin on. `None` for one that has a box.
fn beside(font: Option<&Font>, row: &Row, letter: &Letter) -> Option<(f64, f64)> {
    let font = font?;
    let glyph = font.glyph(&letter.glyph)?;
    let layer = glyph.layer(&letter.master)?;
    let units = f64::from(font.units_per_em);
    if !behind::is_thin(layer.width, units) {
        return None;
    }
    let ink = font.layer_outline_of(glyph, layer).ok().filter(|path| !path.elements().is_empty());
    let ink = ink.map(|path| kurbo::Shape::bounding_box(&path));
    let (left, right) = behind::reach(layer, ink.map(|ink| (ink.x0, ink.x1)), units);
    Some((left * row.scale, right * row.scale))
}

/// The zoom of a letter that is brought into the window.
fn letter_scale(font: Option<&Font>, row: &Row, letter: &Letter, room: [f64; 2]) -> f64 {
    let least = 2.0 * behind::BESIDE * row.scale * font.map_or(1000.0, |font| f64::from(font.units_per_em));
    filling(row, letter.advance.max(least), room, LETTER)
}

/// The zoom at which `across` of a row takes this share of the height, as far as the width allows.
fn filling(row: &Row, across: f64, [width, height]: [f64; 2], share: f64) -> f64 {
    (height * share / (row.bottom - row.top).max(1.0)).min(width * 0.9 / across.max(1.0)).clamp(LEAST, MOST)
}

/// Zooms by `by` so that the point `(x, y)` of the canvas stays where it is.
pub fn zoomed(camera: Camera, by: f64, (x, y): (f64, f64)) -> Camera {
    let scale = (camera.scale * by).clamp(LEAST, MOST);
    let kept = camera.scale / scale;
    Camera { x: x - (x - camera.x) * kept, y: y - (y - camera.y) * kept, scale, ..camera }
}

/// The camera that shows what is inside `frame`, a rectangle on the screen, as large as fits.
pub fn framed(page: &Page<'_>, frame: Rect) -> Option<Camera> {
    let free = page.camera.beside_panels();
    let [width, height] = free.room;
    let by = (width / f64::from(frame.width().max(1.0))).min(height / f64::from(frame.height().max(1.0)));
    let (x, y) = page.spot(frame.center());
    let scale = (page.camera.scale * by).clamp(LEAST, MOST);
    (scale.is_finite() && scale > 0.0)
        .then(|| Camera { x: x - width / scale / 2.0, y: y - height / scale / 2.0, scale, ..free }.with_covered(page.camera.covers()))
}

/// The camera `after` the page was scrolled or dragged, held where a part of a line can still be seen beside the panels: half
/// the height of a line, and as much of its length. From where none was seen, as after a zoom, the page moves toward the lines
/// only, and nothing jumps.
pub fn in_sight(page: &Page<'_>, after: Camera) -> Camera {
    let (flow, rows) = (&page.plan.flow, &page.plan.rows);
    let covers = page.camera.covers();
    let (before, to) = (flow.plan_camera(page.camera.beside_panels()), flow.plan_camera(after.beside_panels()));
    if rows.is_empty() || to.scale <= 0.0 {
        return after;
    }
    let [along, across] = to.room.map(|room| room / to.scale);
    let ends = |row: &Row| {
        let (left, right) = row.ends();
        // A line without letters is as long as its cursor needs.
        let least = (row.bottom - row.top) / 2.0;
        if right - left >= least { (left, right) } else { (left - least / 2.0, right + least / 2.0) }
    };
    // Where the window may begin so that `m` of the stretch from `low` to `high` is in it.
    let limits = |stretches: &mut dyn Iterator<Item = (f64, f64, f64)>, room: f64| {
        stretches.fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), (low, high, m)| {
            let m = m.min((high - low) / 2.0).min(room / 2.0);
            (least.min(low + m - room), most.max(high - m))
        })
    };
    let held = |before: f64, after: f64, (least, most): (f64, f64)| {
        if after > before { after.min(before.max(most)) } else { after.max(before.min(least)) }
    };
    let half = |row: &Row| (row.bottom - row.top) / 2.0;
    // Across the lines, by those that are seen in the length of the window; then along them, by those at that height.
    let beside = |row: &&Row| {
        let (left, right) = ends(row);
        left < to.x + along && right > to.x
    };
    let seen: Vec<&Row> = rows.iter().filter(beside).collect();
    let seen = if seen.is_empty() { rows.iter().collect() } else { seen };
    let y = held(before.y, to.y, limits(&mut seen.iter().map(|row| (row.top, row.bottom, half(row))), across));
    let within = |row: &&Row| row.top < y + across && row.bottom > y;
    let seen: Vec<&Row> = rows.iter().filter(within).collect();
    let middle = y + across / 2.0;
    let far = |row: &Row| (row.top - middle).max(middle - row.bottom);
    let nearest = || rows.iter().min_by(|a, b| far(a).total_cmp(&far(b))).into_iter().collect();
    let seen = if seen.is_empty() { nearest() } else { seen };
    let lengths = &mut seen.iter().map(|row| {
        let (left, right) = ends(row);
        (left, right, half(row))
    });
    let x = held(before.x, to.x, limits(lengths, along));
    if x == to.x && y == to.y {
        return after;
    }
    flow.canvas_camera(Camera { x, y, ..to }).with_covered(covers)
}

/// The camera after the room changed its size. Around a large letter what stood in the middle stays there; else, and where
/// the page is still at its beginning, the upper left stays.
pub fn moved_in(camera: Camera, large: bool, room: Rect) -> Camera {
    let ([wide, high], [width, height]) = (size_of(room), camera.room);
    let half = |at: f64, by: f64| if large && at != 0.0 { at - by / 2.0 / camera.scale } else { at };
    Camera { x: half(camera.x, wide - width), y: half(camera.y, high - height), room: [wide, high], ..camera }
}

/// Moves just so far that the box from `(left, top)` to `(right, bottom)` is seen.
pub fn showing(camera: Camera, (left, top, right, bottom): (f64, f64, f64, f64)) -> Camera {
    let along = |from: f64, room: f64, low: f64, high: f64| {
        let margin = (MARGIN / 2.0 / camera.scale).min(room / camera.scale / 4.0);
        let far = from + room / camera.scale;
        if low < from + margin {
            low - margin
        } else if high > far - margin {
            from + high - far + margin
        } else {
            from
        }
    };
    let [width, height] = camera.room;
    Camera { x: along(camera.x, width, left, right), y: along(camera.y, height, top, bottom), ..camera }
}

/// How much of the page `cover` takes away at the left and at the right: from its inner edge to the edge of the page it stands
/// at. The third number is `floor`, the height the floating control bar covers at the foot. Nothing where hardly any page
/// would be left.
pub fn covered(room: Rect, cover: Option<Rect>, floor: f32) -> [f64; 3] {
    const LEFT_OVER: f32 = 80.0;
    let under = if floor + LEFT_OVER > room.height() { 0.0 } else { f64::from(floor) };
    let Some(own) = cover.map(|cover| cover.intersect(room)).filter(|own| own.is_positive()) else { return [0.0, 0.0, under] };
    let (left, right) = (own.right() - room.left(), room.right() - own.left());
    if left.min(right) + LEFT_OVER > room.width() {
        [0.0, 0.0, under]
    } else if left < right {
        [f64::from(left), 0.0, under]
    } else {
        [0.0, f64::from(right), under]
    }
}

/// How far the lines of a tab reach along, and how much of that the window shows.
#[derive(Clone, Copy)]
pub(crate) struct Span {
    tab: glyphcraft_kit::TabId,
    /// The first and the last place any line reaches.
    low: f64,
    high: f64,
    scale: f64,
    room: f64,
}

impl Span {
    pub fn of(tab: glyphcraft_kit::TabId, plan: &Plan, seen: &Camera) -> Span {
        let ends = plan.rows.iter().map(Row::ends);
        let (low, high) = ends.fold((0.0_f64, 0.0_f64), |(low, high), (left, right)| (low.min(left), high.max(right)));
        Span { tab, low, high, scale: seen.scale, room: seen.room[0] }
    }

    /// Whether the lines may fit now where they did not: they are shorter, or the window shows more or less of the page.
    pub fn made_room(&self, before: &Span) -> bool {
        let shorter = self.high - self.low < before.high - before.low - 1e-6;
        self.tab == before.tab && (shorter || self.scale.to_bits() != before.scale.to_bits() || self.room > before.room + 0.5)
    }

    /// `seen` at the start of the lines, where all of them fit from there and it has scrolled past it.
    pub fn from_start(&self, seen: Camera) -> Camera {
        let fits = seen.scale > 0.0 && self.high - self.low + MARGIN / 2.0 < self.room / seen.scale;
        if fits && seen.x > self.low { Camera { x: self.low, ..seen } } else { seen }
    }
}

/// Goes back to the start of the lines when `x` is seen from there too.
pub fn at_start(camera: Camera, x: f64) -> Camera {
    let [width, _] = camera.room;
    if camera.x > 0.0 && x + MARGIN / 2.0 < width / camera.scale { Camera { x: 0.0, ..camera } } else { camera }
}

/// Zooms around the middle of the window. A page at its beginning keeps its upper left, and zooming out brings no empty canvas
/// left of the lines or above them where none was seen.
pub fn zoom_middle(tab: &mut Tab, by: f64) {
    let Some(whole) = tab.camera else { return };
    let camera = whole.beside_panels();
    let [width, height] = camera.room;
    // At its beginning: the upper left, or for columns from the right the upper right.
    if camera.y == 0.0 && (camera.x == 0.0 || (camera.x + width / camera.scale).abs() < 1e-6) {
        tab.camera = Some(zoomed(camera, by, (0.0, 0.0)).with_covered(whole.covers()));
        return;
    }
    let middle = (camera.x + width / 2.0 / camera.scale, camera.y + height / 2.0 / camera.scale);
    let mut to = zoomed(camera, by, middle);
    if by < 1.0 {
        let least = |at: f64, to: f64| if at >= 0.0 { to.max(0.0) } else { to };
        (to.x, to.y) = (least(camera.x, to.x), least(camera.y, to.y));
    }
    tab.camera = Some(to.with_covered(whole.covers()));
}

/// One point of the line's size is one point on the screen.
pub fn actual_size(tab: &mut Tab) {
    if let Some(camera) = tab.camera {
        zoom_middle(tab, 1.0 / camera.scale);
    }
}
