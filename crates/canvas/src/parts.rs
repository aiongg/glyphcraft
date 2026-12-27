//! The outline of the open letter with its components, and its anchors.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, vec2};
use glyphcraft_geom::{Segment, segments};
use glyphcraft_kit::engine::cmd::layer_display::{Placeholder, State, canvas_outline, state};
use glyphcraft_kit::engine::model::{Component, Shape as Part};
use glyphcraft_kit::{gap, size};
use glyphcraft_tools::{Selection, placeholder_box};

use crate::DIRECTION;
use crate::open::{Open, clear};

/// The most components whose state is looked up in every frame.
const MOST: usize = 60;
/// Half an anchor, in a small letter and in a large one.
const ANCHOR: (f32, f32) = (4.0, 5.5);
/// How near to an anchor the pointer shows its name in a small letter.
const NEAR: f32 = 8.0;
/// With more anchors than this their names stand where they fall.
const MOST_NAMES: usize = 200;

/// The line that was drawn, inside its stroke.
fn middle_lines(painter: &Painter, open: &Open<'_>) {
    for shape in &open.layer.shapes {
        if let Part::Path(path) = shape
            && !path.info.attrs.is_empty()
            && let Ok(path) = path.to_bez()
        {
            painter.extend(open.lines(&path, Stroke::new(1.0, open.page.look.between)));
        }
    }
}

pub(crate) fn outlines(painter: &Painter, open: &Open<'_>, selection: &Selection, colored: bool) {
    let (cx, look) = (open.page.cx, &open.page.look);
    if colored && let Some(path) = open.outline() {
        // On its own colors the outline needs an edge to be seen.
        painter.extend(open.lines(&path, Stroke::new(open.outline_width() + 2.5, look.paper)));
    }
    let ink = Stroke::new(open.outline_width(), look.drawn.outline);
    let components =
        || open.layer.shapes.iter().enumerate().filter_map(|(at, shape)| if let Part::Component(own) = shape { Some((at, own)) } else { None });
    if components().next().is_none() {
        if let Some(path) = open.outline() {
            painter.extend(open.lines(&path, ink));
        }
        middle_lines(painter, open);
    } else {
        // Each part has the color of how it is placed.
        let styled = |shape: &Part| matches!(shape, Part::Path(path) if !path.info.attrs.is_empty());
        if !open.layer.info.hints.is_empty() || open.layer.shapes.iter().any(styled) {
            let mut paths = open.layer.clone().into_owned();
            paths.shapes.iter_mut().filter(|shape| !matches!(shape, Part::Path(_))).for_each(clear);
            painter.extend(open.lines(&canvas_outline(&open.doc.font, &paths), ink));
            middle_lines(painter, open);
        } else {
            for shape in &open.layer.shapes {
                if let Part::Path(path) = shape
                    && let Ok(path) = path.to_bez()
                {
                    painter.extend(open.lines(&path, ink));
                }
            }
        }
        let many = components().count() > MOST;
        for (at, own) in components() {
            let how = if many { None } else { state(&open.doc.font, None, &open.glyph.name, &open.layer, at) };
            component(painter, open, own, how.unwrap_or(State::Manual), selection.shapes.contains(&at));
        }
    }
    if cx.is_on(DIRECTION) {
        for shape in &open.layer.shapes {
            if let Part::Path(path) = shape {
                let found = segments(&path.resolved().node_points(), path.closed);
                painter.extend(found.iter().filter_map(|segment| arrow(open, segment, look.between)));
            }
        }
    }
}

fn component(painter: &Painter, open: &Open<'_>, own: &Component, how: State, chosen: bool) {
    let look = &open.page.look;
    let color = match how {
        _ if chosen => look.hold,
        State::Aligned | State::Shiftable => look.good,
        State::Manual => look.quiet,
        State::Placeholder(Placeholder::Empty) => look.dot,
        State::Placeholder(_) => look.bad,
    };
    let stroke = Stroke::new(if chosen { 2.0 } else { open.outline_width() }, color);
    if let State::Placeholder(why) = how {
        let [a, b, c, d] = placeholder_box(&open.doc.font, own, &open.layer.master).map(|corner| open.at(corner.x, corner.y));
        painter.add(Shape::closed_line(vec![a, b, c, d], stroke));
        painter.line_segment([a, c], stroke);
        painter.line_segment([b, d], stroke);
        let words = match why {
            Placeholder::Empty => format!("{} is empty", own.glyph),
            Placeholder::Missing => format!("{} is missing", own.glyph),
            Placeholder::Circular => format!("{} contains this letter", own.glyph),
        };
        painter.text(d, Align2::LEFT_BOTTOM, words, FontId::proportional(size::SMALL), color);
    } else if let Ok(path) = open.doc.font.component_outline(own, &open.layer.master) {
        painter.extend(open.lines(&path, stroke));
    }
}

/// An arrowhead in the middle of a segment that is long enough on the screen.
fn arrow(open: &Open<'_>, segment: &Segment, color: Color32) -> Option<Shape> {
    let steps = if segment.is_line() { 1u8 } else { 24 };
    let way = (0..=steps).map(|step| segment.eval(f64::from(step) / f64::from(steps)).map(|at| open.at(at.x, at.y)));
    let way: Vec<Pos2> = way.collect::<Option<_>>()?;
    let pairs = || way.iter().zip(way.iter().skip(1)).map(|(from, to)| (*from, *to - *from));
    let length: f32 = pairs().map(|(_, step)| step.length()).sum();
    if !length.is_finite() || length < 48.0 {
        return None;
    }
    let mut left = length / 2.0;
    for (from, step) in pairs() {
        let long = step.length();
        if long > 0.0 && left <= long {
            let along = step / long;
            let (at, across) = (from + step * (left / long), along.rot90() * 3.5);
            let back = at - along * 3.0;
            return Some(Shape::convex_polygon(vec![at + along * 4.0, back + across, back - across], color, Stroke::NONE));
        }
        left -= long;
    }
    None
}

/// The anchors, each with its name; in a small letter only the selected ones and the one under the pointer have it.
pub(crate) fn anchors(ui: &Ui, open: &Open<'_>, selection: &Selection) {
    let (painter, look) = (ui.painter(), &open.page.look);
    let half = if open.small { ANCHOR.0 } else { ANCHOR.1 };
    let pointer = ui.ctx().pointer_hover_pos().filter(|_| open.small);
    let red = look.marks.get(1).copied().unwrap_or(look.bad);
    let near = painter.clip_rect().expand(16.0);
    let seen: Vec<_> = open.layer.anchors.iter().map(|anchor| (anchor, open.at(anchor.x, anchor.y))).filter(|(_, at)| near.contains(*at)).collect();
    // The names written so far, and the anchors themselves: a name goes where it covers none of them.
    let mut taken: Vec<Rect> = seen.iter().map(|(_, at)| Rect::from_center_size(*at, Vec2::splat(2.0 * half))).collect();
    for (anchor, at) in seen {
        let chosen = selection.anchors.contains(&anchor.name);
        let (inside, edge) = if chosen { (look.hold, look.hold) } else { (look.paper, red) };
        let corners = [vec2(0.0, -half), vec2(half, 0.0), vec2(0.0, half), vec2(-half, 0.0)].map(|by| at + by);
        painter.add(Shape::convex_polygon(corners.to_vec(), inside, Stroke::new(1.5, edge)));
        if !open.small || chosen || pointer.is_some_and(|pointer| pointer.distance(at) < NEAR) {
            let name: String = anchor.name.chars().take(60).collect();
            let color = if chosen { look.hold } else { look.quiet };
            let galley = painter.layout_no_wrap(name, FontId::proportional(size::SMALL), color);
            let away = half + gap::XS;
            let places = [
                (Align2::LEFT_CENTER, vec2(away, 0.0)),
                (Align2::RIGHT_CENTER, vec2(-away, 0.0)),
                (Align2::CENTER_BOTTOM, vec2(0.0, -away)),
                (Align2::CENTER_TOP, vec2(0.0, away)),
            ]
            .map(|(align, by)| align.anchor_size(at + by, galley.size()));
            let free = places.iter().copied().find(|words| taken.len() > MOST_NAMES || !taken.iter().any(|other| other.intersects(*words)));
            let [right, ..] = places;
            let words = free.unwrap_or(right);
            taken.push(words);
            // The name can be read over the outline and the handles.
            painter.rect_filled(words.expand2(vec2(2.0, 0.0)), 3.0, look.paper.gamma_multiply(0.8));
            painter.galley(words.min, galley, color);
        }
    }
}
