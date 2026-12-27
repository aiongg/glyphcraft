//! What is seen of the canvas. The view of a tab decides what fits; after that only moving and zooming change it.

use egui::{Pos2, Rect, pos2};
use glyphcraft_kit::View;
use glyphcraft_kit::state::{Camera, Tab};

use crate::Page;
use crate::plan::{MARGIN, Plan};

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

    pub fn canvas(&self, at: Pos2) -> (f64, f64) {
        let (x, y) = (f64::from(at.x - self.room.left()), f64::from(at.y - self.room.top()));
        (self.camera.x + x / self.camera.scale, self.camera.y + y / self.camera.scale)
    }
}

/// The camera a view starts with.
pub fn fitted(tab: &Tab, plan: &Plan, room: Rect) -> Camera {
    let (width, height) = (f64::from(room.width()).max(1.0), f64::from(room.height()).max(1.0));
    let start = Camera { x: 0.0, y: 0.0, scale: 1.0 };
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
    Camera { x: (left + right) / 2.0 - width / scale / 2.0, y: (row.top + row.bottom) / 2.0 - height / scale / 2.0, scale }
}

/// Zooms by `by` so that the point `(x, y)` of the canvas stays where it is.
pub fn zoomed(camera: Camera, by: f64, (x, y): (f64, f64)) -> Camera {
    let scale = (camera.scale * by).clamp(LEAST, MOST);
    let kept = camera.scale / scale;
    Camera { x: x - (x - camera.x) * kept, y: y - (y - camera.y) * kept, scale }
}

/// Zooms around the open letter, or around the upper left without one.
pub fn zoom_middle(tab: &mut Tab, by: f64) {
    let Some(camera) = tab.camera else { return };
    // The window's size isn't known here; a normal one's middle is near enough for a step.
    let middle = (camera.x + 450.0 / camera.scale, camera.y + 350.0 / camera.scale);
    tab.camera = Some(zoomed(camera, by, middle));
}

/// One point of the line's size is one point on the screen.
pub fn actual_size(tab: &mut Tab) {
    if let Some(camera) = tab.camera {
        zoom_middle(tab, 1.0 / camera.scale);
    }
}
