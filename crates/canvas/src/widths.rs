//! The width points of strokes in the open letter: a line across the stroke with a dot on the path and one at each edge. A turned
//! line has the straight place dashed behind it; the selected point has a diamond on the path before and after it, for the rates.

use egui::{Painter, Pos2, Stroke};
use glyphcraft_geom::Point;
use glyphcraft_tools::View;
use glyphcraft_tools::width_drag::{LEAST_EDGE, Place, marks};

use crate::open::Open;

/// The radius of the dot on the path and of those at the edges.
const DOT: f32 = 4.0;
const EDGE: f32 = 3.0;
/// From the middle of a diamond to its corners.
const DIAMOND: f32 = 5.0;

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
        if mark.angle != 0.0 {
            let long = (mark.sides[0].max(mark.sides[1]) * 1.4).max(view.units(LEAST_EDGE * 2.0));
            let [one, two] = [long, -long].map(|way| mark.at + mark.to_left * way).map(|point| open.at(point.x, point.y));
            painter.extend(egui::Shape::dashed_line(&[one, two], Stroke::new(1.0, look.hand.gamma_multiply(0.6)), 4.0, 3.0));
        }
        painter.line_segment([left, right], Stroke::new(3.0, look.paper));
        painter.line_segment([left, right], Stroke::new(1.0, look.hand));
        for edge in [left, right] {
            painter.circle(edge, EDGE, look.paper, Stroke::new(1.0, look.hand));
        }
        if chosen {
            for diamond in mark.rates.map(|point| open.at(point.x, point.y)).into_iter().filter(|at| seen(at)) {
                let corners = [(0.0, -DIAMOND), (DIAMOND, 0.0), (0.0, DIAMOND), (-DIAMOND, 0.0)].map(|(x, y)| diamond + egui::vec2(x, y));
                painter.add(egui::Shape::convex_polygon(corners.to_vec(), look.paper, Stroke::new(1.0, look.hand)));
            }
        }
        painter.circle(at, DOT, if chosen { look.hand } else { look.paper }, Stroke::new(1.5, look.hand));
    }
}
