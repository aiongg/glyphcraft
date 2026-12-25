//! Where one looks at the canvas from: the only way between the canvas and the screen.
//!
//! | Coordinates | Unit | Zero | y |
//! |---|---|---|---|
//! | screen | points | the window's corner | down |
//! | canvas | points where the view is not zoomed | the left end of the person's first text, at its top | down |
//! | line | font units | the left end of the line, on its baseline | up |
//! | letter | font units | the letter's origin | up |
//!
//! [`Eye::to_canvas`] and [`Eye::to_screen`] go between the first two; [`Eye::stage`] gives a line, or a letter of it, as a
//! [`Stage`], which goes between font units and the screen. Nothing else computes a place.

use craft::behavior::CanvasView;
use craft::behavior::kurbo::{Point, Rect as Area};
use egui::{Pos2, Rect, Vec2, pos2};

use super::lay::{Letter, Line};
use crate::places::shared::line::Stage;

/// How far one can zoom.
pub const ZOOM: std::ops::RangeInclusive<f64> = 0.05..=64.0;

/// The view of one canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// The room of the canvas on the screen, set at every pass.
    pub paper: Rect,
    /// The point of the canvas at the upper left corner of the paper.
    pub at: Point,
    pub zoom: f64,
}

impl Default for Eye {
    fn default() -> Self {
        Eye { paper: Rect::ZERO, at: Point::ZERO, zoom: 1.0 }
    }
}

impl Eye {
    pub fn to_screen(&self, p: Point) -> Pos2 {
        let x = f64::from(self.paper.left()) + (p.x - self.at.x) * self.zoom;
        let y = f64::from(self.paper.top()) + (p.y - self.at.y) * self.zoom;
        pos2(x as f32, y as f32)
    }

    pub fn to_canvas(&self, p: Pos2) -> Point {
        let by = p - self.paper.min;
        Point::new(self.at.x + f64::from(by.x) / self.zoom, self.at.y + f64::from(by.y) / self.zoom)
    }

    /// The line from `x` font units on: `x` 0 for the line itself, a letter's own `x` for that letter. A letter far along
    /// a line is placed by its own stage, which keeps it exact.
    pub fn stage(&self, line: &Line, x: f64) -> Stage {
        Stage { origin: self.to_screen(Point::new(line.left + x * line.scale, line.base)), scale: (line.scale * self.zoom) as f32 }
    }

    /// Moves what shows by so many points on the screen.
    pub fn pull(&mut self, by: Vec2) {
        self.at.x -= f64::from(by.x) / self.zoom;
        self.at.y -= f64::from(by.y) / self.zoom;
    }

    /// Zooms by a factor; what is at `about` on the screen stays there.
    pub fn grow(&mut self, by: f64, about: Pos2) {
        let kept = self.to_canvas(about);
        let zoom = (self.zoom * by).clamp(*ZOOM.start(), *ZOOM.end());
        if zoom.is_finite() {
            self.zoom = zoom;
            let by = about - self.paper.min;
            self.at = Point::new(kept.x - f64::from(by.x) / zoom, kept.y - f64::from(by.y) / zoom);
        }
    }

    /// Moves as little as needed for `area` of the canvas to show, its upper left corner before all.
    pub fn show(&mut self, area: Area) {
        // Before the first pass there is no paper to bring anything into.
        if !self.paper.is_positive() {
            return;
        }
        let one = |at: f64, room: f32, low: f64, high: f64| {
            let room = f64::from(room) / self.zoom;
            if high > at + room { (high - room).min(low) } else { at.min(low) }
        };
        let at = Point::new(one(self.at.x, self.paper.width(), area.x0, area.x1), one(self.at.y, self.paper.height(), area.y0, area.y1));
        if at.x.is_finite() && at.y.is_finite() {
            self.at = at;
        }
    }

    /// The view today's canvas needs to draw `letter` where this one has it. `top` is the ascender that canvas counts
    /// from ([`crate::canvas::camera::Camera`]).
    pub fn lend(&self, line: &Line, letter: &Letter, top: f64) -> CanvasView {
        let zoom = line.scale * self.zoom;
        let origin = self.to_screen(Point::new(line.left + letter.x * line.scale, line.base - letter.y * line.scale));
        let off = origin - self.paper.center();
        CanvasView::new(self.paper, Point::new(-f64::from(off.x) / zoom, top - f64::from(off.y) / zoom), zoom)
    }

    /// Moves a view that was lent up or down so that the baseline of its letter is on a whole pixel, where the letters beside it
    /// and the height lines have theirs. Returns what to add to the `y` of its center, whatever is done to it meanwhile, for the
    /// view that was lent: a slow pan of less than half a pixel would be lost otherwise.
    pub fn to_pixels(view: &mut CanvasView, top: f64, pixels: f32) -> f64 {
        let pixels = if pixels.is_finite() && pixels > 0.0 { f64::from(pixels) } else { 1.0 };
        let base = f64::from(view.rect.center().y) + (top - view.center.y) * view.zoom;
        let off = ((base * pixels).round() / pixels - base) / view.zoom;
        if !off.is_finite() {
            return 0.0;
        }
        view.center.y -= off;
        off
    }

    /// Has `letter` stand as `view` shows it, with the same point in the middle also where one can't zoom that far.
    pub fn follow(&mut self, view: &CanvasView, line: &Line, letter: &Letter, top: f64) {
        let (zoom, half) = ((view.zoom / line.scale).clamp(*ZOOM.start(), *ZOOM.end()), self.paper.size() / 2.0);
        let x = line.left + (letter.x + view.center.x) * line.scale;
        let y = line.base + (view.center.y - top - letter.y) * line.scale;
        let at = Point::new(x - f64::from(half.x) / zoom, y - f64::from(half.y) / zoom);
        if zoom.is_finite() && at.x.is_finite() && at.y.is_finite() {
            (self.zoom, self.at) = (zoom, at);
        }
    }

    /// Takes over what the person did to the view of today's canvas while it drew `letter`.
    pub fn take_back(&mut self, view: &CanvasView, line: &Line, letter: &Letter, top: f64) {
        let zoom = view.zoom / line.scale;
        let origin = view.rect.center() + egui::vec2((-view.center.x * view.zoom) as f32, ((top - view.center.y) * view.zoom) as f32);
        let by = origin - self.paper.min;
        let at = Point::new(line.left + letter.x * line.scale - f64::from(by.x) / zoom, line.base - letter.y * line.scale - f64::from(by.y) / zoom);
        // Past the ends of the range the view stays as it was: today's canvas counts in its own units.
        if ZOOM.contains(&zoom) && at.x.is_finite() && at.y.is_finite() {
            (self.zoom, self.at) = (zoom, at);
        }
    }
}
