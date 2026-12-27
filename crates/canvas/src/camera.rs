//! What is seen of the canvas. The view of a tab decides what fits; after that only moving and zooming change it.

use egui::{Pos2, Rect, pos2};
use glyphcraft_kit::View;
use glyphcraft_kit::state::{Camera, Tab};

use crate::Page;
use crate::plan::{MARGIN, Plan, Row};

/// The smallest and largest zoom.
const LEAST: f64 = 0.02;
const MOST: f64 = 400.0;
/// How much of the window the open letter and a single line take.
const LETTER: f64 = 0.62;
const LINE: f64 = 0.7;

impl Page<'_> {
    /// A point of the canvas on the screen.
    pub fn screen(&self, x: f64, y: f64) -> Pos2 {
        let (x, y) = ((x - self.camera.x) * self.camera.scale, (y - self.camera.y) * self.camera.scale);
        pos2(self.room.left() + x as f32, self.room.top() + y as f32)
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
    let found = tab.open_place().and_then(|place| plan.letter(place));
    let (left, right, row, share) = match (tab.view(), found) {
        (View::AllLines, _) => return start,
        (View::Letter, Some((row, letter))) => (letter.x, letter.x + letter.advance, row, LETTER),
        _ => {
            let Some(row) = plan.rows.first() else { return start };
            let end = row.letters.last().map_or(MARGIN, |last| last.x + last.advance);
            (MARGIN, end, row, LINE)
        }
    };
    let across = (right - left).max(1.0);
    let scale = (height * share / (row.bottom - row.top).max(1.0)).min(width * 0.9 / across).clamp(LEAST, MOST);
    Camera { x: (left + right) / 2.0 - width / scale / 2.0, y: (row.top + row.bottom) / 2.0 - height / scale / 2.0, scale, room: [width, height] }
}

/// Zooms by `by` so that the point `(x, y)` of the canvas stays where it is.
pub fn zoomed(camera: Camera, by: f64, (x, y): (f64, f64)) -> Camera {
    let scale = (camera.scale * by).clamp(LEAST, MOST);
    let kept = camera.scale / scale;
    Camera { x: x - (x - camera.x) * kept, y: y - (y - camera.y) * kept, scale, room: camera.room }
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

/// Zooms around the middle of the window.
pub fn zoom_middle(tab: &mut Tab, by: f64) {
    let Some(camera) = tab.camera else { return };
    let [width, height] = camera.room;
    let middle = (camera.x + width / 2.0 / camera.scale, camera.y + height / 2.0 / camera.scale);
    tab.camera = Some(zoomed(camera, by, middle));
}

/// One point of the line's size is one point on the screen.
pub fn actual_size(tab: &mut Tab) {
    if let Some(camera) = tab.camera {
        zoom_middle(tab, 1.0 / camera.scale);
    }
}
