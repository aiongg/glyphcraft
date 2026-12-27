//! What is seen of the canvas. The view of a tab decides what fits; after that only moving and zooming change it.

use egui::{Pos2, Rect, pos2};
use glyphcraft_kit::View;
use glyphcraft_kit::state::{Camera, Tab};

use crate::Page;
use crate::plan::{Letter, MARGIN, Plan, Row};

/// The smallest and largest zoom.
const LEAST: f64 = 0.02;
const MOST: f64 = 400.0;
/// How much of the window the open letter and a single line take.
const LETTER: f64 = 0.62;
const LINE: f64 = 0.7;
/// From this height of the em on the screen on, in points, every handle of the open letter shows.
const ROOM: f64 = 340.0;

impl Page<'_> {
    /// A point of the canvas on the screen.
    pub fn screen(&self, x: f64, y: f64) -> Pos2 {
        let (x, y) = ((x - self.camera.x) * self.camera.scale, (y - self.camera.y) * self.camera.scale);
        pos2(self.room.left() + x as f32, self.room.top() + y as f32)
    }

    /// Whether the open letter is so small that only the handles of selected nodes show. A letter that was opened large
    /// has room for all of them, however low the window is.
    pub fn little_room(&self, row: &Row, letter: &Letter) -> bool {
        let opened = letter_scale(row, letter, self.room);
        self.em(row) < ROOM && (self.cx.tab().is_none_or(|tab| tab.view() != View::Letter) || self.camera.scale < opened * 0.99)
    }

    /// How high the em of a row is on the screen, in points.
    pub fn em(&self, row: &Row) -> f64 {
        row.scale * self.camera.scale * self.cx.font().map_or(1000.0, |font| f64::from(font.units_per_em))
    }

    pub fn canvas(&self, at: Pos2) -> (f64, f64) {
        let (x, y) = (f64::from(at.x - self.room.left()), f64::from(at.y - self.room.top()));
        (self.camera.x + x / self.camera.scale, self.camera.y + y / self.camera.scale)
    }
}

/// The camera a view starts with.
pub fn fitted(tab: &Tab, plan: &Plan, room: Rect) -> Camera {
    let (width, height) = (f64::from(room.width()).max(1.0), f64::from(room.height()).max(1.0));
    let start = Camera { x: 0.0, y: 0.0, scale: 1.0, room: [width, height] };
    let end = |row: &Row| row.letters.last().map_or(MARGIN, |last| last.x + last.advance);
    let found = tab.open_place().and_then(|place| plan.letter(place));
    let (left, right, row, scale) = match (tab.view(), found) {
        // The first line is seen whole, never larger than its own size.
        (View::AllLines, _) => {
            let whole = plan.rows.first().map_or(1.0, |row| width / (end(row) + MARGIN).max(1.0));
            return Camera { scale: whole.clamp(LEAST, 1.0), ..start };
        }
        (View::Letter, Some((row, letter))) => (letter.x, letter.x + letter.advance, row, letter_scale(row, letter, room)),
        _ => {
            let Some(row) = plan.rows.first() else { return start };
            (MARGIN, end(row), row, filling(row, end(row) - MARGIN, room, LINE))
        }
    };
    Camera { x: (left + right) / 2.0 - width / scale / 2.0, y: (row.top + row.bottom) / 2.0 - height / scale / 2.0, scale, room: [width, height] }
}

/// The zoom of a letter that was opened large.
fn letter_scale(row: &Row, letter: &Letter, room: Rect) -> f64 {
    filling(row, letter.advance, room, LETTER)
}

/// The zoom at which `across` of a row takes this share of the height, as far as the width allows.
fn filling(row: &Row, across: f64, room: Rect, share: f64) -> f64 {
    let (width, height) = (f64::from(room.width()).max(1.0), f64::from(room.height()).max(1.0));
    (height * share / (row.bottom - row.top).max(1.0)).min(width * 0.9 / across.max(1.0)).clamp(LEAST, MOST)
}

/// Zooms by `by` so that the point `(x, y)` of the canvas stays where it is.
pub fn zoomed(camera: Camera, by: f64, (x, y): (f64, f64)) -> Camera {
    let scale = (camera.scale * by).clamp(LEAST, MOST);
    let kept = camera.scale / scale;
    Camera { x: x - (x - camera.x) * kept, y: y - (y - camera.y) * kept, scale, room: camera.room }
}

/// The camera that shows what is inside `frame`, a rectangle on the screen, as large as fits.
pub fn framed(page: &Page<'_>, frame: Rect) -> Option<Camera> {
    let (width, height) = (f64::from(page.room.width()), f64::from(page.room.height()));
    let by = (width / f64::from(frame.width().max(1.0))).min(height / f64::from(frame.height().max(1.0)));
    let (x, y) = page.canvas(frame.center());
    let scale = (page.camera.scale * by).clamp(LEAST, MOST);
    (scale.is_finite() && scale > 0.0).then(|| Camera { x: x - width / scale / 2.0, y: y - height / scale / 2.0, scale, ..page.camera })
}

/// The camera after the room changed its size: what stood in the middle stays there; all lines keep their upper left.
pub fn moved_in(camera: Camera, view: View, room: Rect) -> Camera {
    let (wide, high) = (f64::from(room.width()), f64::from(room.height()));
    let [width, height] = camera.room;
    let share = if view == View::AllLines { 0.0 } else { 0.5 / camera.scale };
    Camera { x: camera.x - (wide - width) * share, y: camera.y - (high - height) * share, room: [wide, high], ..camera }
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

/// Goes back to the start of the lines when `x` is seen from there too.
pub fn at_start(camera: Camera, x: f64) -> Camera {
    let [width, _] = camera.room;
    if camera.x > 0.0 && x + MARGIN / 2.0 < width / camera.scale { Camera { x: 0.0, ..camera } } else { camera }
}

/// Zooms around the middle of the window. All lines keep their upper left while it is seen, and zooming out brings no more
/// empty canvas left of the lines or above them.
pub fn zoom_middle(tab: &mut Tab, by: f64) {
    let Some(camera) = tab.camera else { return };
    let [width, height] = camera.room;
    let lines = tab.view() == View::AllLines;
    if lines && camera.x <= 0.0 && camera.y <= 0.0 {
        tab.camera = Some(zoomed(camera, by, (camera.x, camera.y)));
        return;
    }
    let middle = (camera.x + width / 2.0 / camera.scale, camera.y + height / 2.0 / camera.scale);
    let mut to = zoomed(camera, by, middle);
    if lines && by < 1.0 {
        (to.x, to.y) = (to.x.max(camera.x.min(0.0)), to.y.max(camera.y.min(0.0)));
    }
    tab.camera = Some(to);
}

/// One point of the line's size is one point on the screen.
pub fn actual_size(tab: &mut Tab) {
    if let Some(camera) = tab.camera {
        zoom_middle(tab, 1.0 / camera.scale);
    }
}
