//! The width points of strokes in the open letter: a line across the stroke with a dot on the path and one at each edge.

use egui::{Painter, Pos2, Stroke};
use glyphcraft_geom::Point;
use glyphcraft_tools::View;
use glyphcraft_tools::width_drag::{Place, marks};

use crate::open::Open;

/// The radius of the dot on the path and of those at the edges.
const DOT: f32 = 4.0;
const EDGE: f32 = 3.0;

pub(crate) fn paint(painter: &Painter, open: &Open<'_>, selected: Option<Place>) {
    let look = &open.page.look;
    let seen = |at: &Pos2| at.x.abs() < 1e6 && at.y.abs() < 1e6;
    let view = View::new(open.scale, Point::new(f64::from(open.origin.x), f64::from(open.origin.y)));
    for mark in marks(&open.layer) {
        let [at, left, right] = [mark.at, mark.edge(0, &view), mark.edge(1, &view)].map(|point| open.at(point.x, point.y));
        if ![at, left, right].iter().all(seen) {
            continue;
        }
        let chosen = selected == Some(mark.place);
        painter.line_segment([left, right], Stroke::new(3.0, look.paper));
        painter.line_segment([left, right], Stroke::new(1.0, look.hold));
        for edge in [left, right] {
            painter.circle(edge, EDGE, look.paper, Stroke::new(1.0, look.hold));
        }
        painter.circle(at, DOT, if chosen { look.hold } else { look.paper }, Stroke::new(1.5, look.hold));
    }
}
