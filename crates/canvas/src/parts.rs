//! The outline of the open letter with its components, and its anchors.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, vec2};
use glyphcraft_geom::{Segment, segments};
use glyphcraft_kit::engine::cmd::layer_display::{Placeholder, State, canvas_outline, state};
use glyphcraft_kit::engine::model::{Component, Shape as Part};
use glyphcraft_kit::letters::{BezPath, fill, is_styled};
use glyphcraft_kit::{Look, Tool, count, fill, gap, size};
use glyphcraft_tools::{Selection, placeholder_box};

use crate::open::{Open, clear};
use crate::{DIRECTION, drags};

/// The most components whose state is looked up in every frame.
const MOST: usize = 60;
/// Half an anchor, in a small letter and in a large one.
const ANCHOR: (f32, f32) = (4.0, 5.5);
/// How near to an anchor the pointer shows its name in a small letter.
const NEAR: f32 = 8.0;
/// With more anchors than this their names stand where they fall.
const MOST_NAMES: usize = 200;
/// The room a node keeps free of names, and the most nodes asked.
const NODE: f32 = 12.0;
const MOST_NODES: usize = 1_000;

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

/// The components of the letter with their places among its shapes.
fn components<'a>(open: &'a Open<'_>) -> impl DoubleEndedIterator<Item = (usize, &'a Component)> {
    open.layer.shapes.iter().enumerate().filter_map(|(at, shape)| if let Part::Component(own) = shape { Some((at, own)) } else { None })
}

/// Whether each component is a filled shape of its own color. Where a shape cuts others away the letter is filled as a whole,
/// so that the cut is seen, and components have outlines.
pub(crate) fn tinted(open: &Open<'_>) -> bool {
    let cuts = |shape: &Part| match shape {
        Part::Path(path) => path.info.attrs.mask.is_some() || path.info.attrs.reverse_paths,
        Part::Component(own) => own.info.attrs.mask.is_some() || own.info.attrs.reverse_paths,
        _ => false,
    };
    (1..=MOST).contains(&components(open).count()) && !open.layer.shapes.iter().any(cuts)
}

/// The color of a component: greenish when it is aligned by itself, gray when it is placed freely; stronger when selected.
fn tint(look: &Look, how: State, chosen: bool) -> Color32 {
    let own = if matches!(how, State::Aligned | State::Shiftable) { look.good.lerp_to_gamma(look.dot, 0.6) } else { look.dot };
    if chosen { own.lerp_to_gamma(look.text, 0.35).gamma_multiply(0.85) } else { own.gamma_multiply(0.8) }
}

/// What a component draws, in units of the letter.
fn drawn(open: &Open<'_>, at: usize, own: &Component) -> Option<BezPath> {
    if !is_styled(open.doc, &open.layer) {
        return open.doc.font.component_outline(own, &open.layer.master).ok();
    }
    let mut alone = open.layer.clone().into_owned();
    alone.shapes.iter_mut().enumerate().filter(|(other, _)| *other != at).for_each(|(_, shape)| clear(shape));
    Some(canvas_outline(&open.doc.font, &alone))
}

/// Fills the components, each in its color, and the paths pale.
pub(crate) fn fills(painter: &Painter, open: &Open<'_>, selection: &Selection, pale: Color32) {
    let scale = open.scale as f32;
    if open.layer.shapes.iter().any(|shape| matches!(shape, Part::Path(path) if !path.nodes.is_empty())) {
        let mut paths = open.layer.clone().into_owned();
        paths.shapes.iter_mut().filter(|shape| !matches!(shape, Part::Path(_))).for_each(clear);
        fill(painter, &canvas_outline(&open.doc.font, &paths), open.origin, scale, pale);
    }
    for (at, own) in components(open) {
        let how = state(&open.doc.font, None, &open.glyph.name, &open.layer, at).unwrap_or(State::Manual);
        if matches!(how, State::Placeholder(_)) {
            continue;
        }
        if let Some(path) = drawn(open, at, own) {
            fill(painter, &path, open.origin, scale, tint(&open.page.look, how, selection.shapes.contains(&at)));
        }
    }
}

/// The names of the selected components, of the one under the pointer and of that of the `row` pointed at in Layers,
/// each above its shape.
pub(crate) fn names(ui: &Ui, open: &Open<'_>, selection: &Selection, row: Option<usize>) {
    let (painter, look, room) = (ui.painter(), &open.page.look, ui.clip_rect());
    let points = matches!(open.page.cx.tool(), Tool::Select | Tool::Lasso) && !drags(ui) && ui.rect_contains_pointer(room);
    let pointer = ui.ctx().pointer_hover_pos().filter(|_| points && open.scale > 0.0);
    let pointer = pointer.map(|at| (at - open.origin) / open.scale as f32).map(|by| kurbo::Point::new(f64::from(by.x), -f64::from(by.y)));
    let mut under = pointer;
    let mut taken: Vec<Rect> = Vec::new();
    // The front one first: only it is pointed at.
    for (at, own) in components(open).rev().take(MOST) {
        let chosen = selection.shapes.contains(&at);
        let linked = linked_to(open, own).filter(|_| chosen);
        if !chosen && under.is_none() && row != Some(at) && linked.is_none() {
            continue;
        }
        let Some(path) = drawn(open, at, own).filter(|path| !path.elements().is_empty()) else { continue };
        let pointed = under.is_some_and(|at| kurbo::Shape::contains(&path, at));
        if pointed {
            under = None;
        }
        if !chosen && !pointed && row != Some(at) && linked.is_none() {
            continue;
        }
        let bounds = kurbo::Shape::bounding_box(&path);
        // At the right: the numbers of the heights stand at the left.
        let corner = open.at(bounds.x1, bounds.y1);
        if !(corner.x.is_finite() && corner.y.is_finite()) {
            continue;
        }
        let color = if chosen { look.hand } else { look.text };
        let galley = painter.layout_no_wrap(own.glyph.chars().take(60).collect(), FontId::proportional(size::SMALL), color);
        // With the link on: its sign, and in how many other glyphs a change is made too.
        let more = linked.map(|others| count!(others, "in {n} more", "in {n} more"));
        let more = more.map(|more| painter.layout_no_wrap(more.shown().to_owned(), FontId::proportional(size::SMALL), color));
        let sign = more.as_ref().map_or(0.0, |more| more.size().x + size::ICON + gap::s());
        // Above the handles of the box around it, and in sight while the shape is.
        let place = Align2::RIGHT_BOTTOM.anchor_size(corner - vec2(0.0, 12.0), galley.size() + vec2(sign, 0.0));
        let low = room.top() + gap::s();
        let place = if place.top() < low { place.translate(vec2(0.0, low - place.top())) } else { place };
        if taken.iter().any(|other| other.intersects(place)) {
            continue;
        }
        taken.push(place);
        painter.rect_filled(place.expand2(vec2(3.0, 1.0)), 3.0, look.paper.gamma_multiply(0.85));
        let after = place.min + vec2(galley.size().x + gap::xs(), 0.0);
        painter.galley(place.min, galley, color);
        if let Some(more) = more {
            let middle = after + vec2(size::ICON / 2.0, place.height() / 2.0);
            glyphcraft_kit::icons::paint(painter, middle, "link", size::ICON, color);
            painter.galley(after + vec2(size::ICON + gap::xs(), 0.0), more, color);
        }
    }
}

/// How many other glyphs the link of the panel Used In changes along with this component, while it is on for it.
fn linked_to(open: &Open<'_>, own: &Component) -> Option<usize> {
    let used = &open.page.cx.stand.used_in;
    let link = used.link.as_ref().filter(|link| link.letter == open.glyph.name && link.component == own.id)?;
    let locked = |name: &str, at: usize| {
        open.doc.font.glyph(name).is_none_or(|glyph| {
            let part = glyph.layer(&link.master).and_then(|layer| layer.shapes.get(at));
            glyph.info.locked || matches!(part, Some(Part::Component(own)) if own.info.locked)
        })
    };
    Some(link.members.iter().filter(|(name, at)| !used.out.contains(name) && !locked(name, *at)).count())
}

pub(crate) fn outlines(painter: &Painter, open: &Open<'_>, selection: &Selection, colored: bool, tinted: bool) {
    let (cx, look) = (open.page.cx, &open.page.look);
    if colored && let Some(path) = open.outline() {
        // On its own colors the outline needs an edge to be seen.
        painter.extend(open.lines(&path, Stroke::new(open.outline_width() + 2.5, look.paper)));
    }
    let ink = Stroke::new(open.outline_width(), look.drawn.outline);
    if components(open).next().is_none() {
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
        let many = components(open).count() > MOST;
        for (at, own) in components(open) {
            let how = if many { None } else { state(&open.doc.font, None, &open.glyph.name, &open.layer, at) };
            let how = how.unwrap_or(State::Manual);
            if !tinted || matches!(how, State::Placeholder(_)) {
                component(painter, open, own, how, selection.shapes.contains(&at));
            }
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

/// A component as an outline, or as a crossed box when nothing can be drawn.
fn component(painter: &Painter, open: &Open<'_>, own: &Component, how: State, chosen: bool) {
    let look = &open.page.look;
    let color = match how {
        _ if chosen => look.hand,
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
            Placeholder::Empty => fill!("{glyph} is empty", glyph = own.glyph),
            Placeholder::Missing => fill!("{glyph} is missing", glyph = own.glyph),
            Placeholder::Circular => fill!("{glyph} contains this letter", glyph = own.glyph),
        };
        painter.text(d, Align2::LEFT_BOTTOM, words.shown(), FontId::proportional(size::SMALL), color);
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
    // The names written so far, the anchors and the nodes: a name goes where it covers none of them.
    let mut taken: Vec<Rect> = seen.iter().map(|(_, at)| Rect::from_center_size(*at, Vec2::splat(2.0 * half))).collect();
    let anchors = taken.len();
    let paths = open.layer.shapes.iter().filter_map(|shape| if let Part::Path(path) = shape { Some(path) } else { None });
    let nodes = paths.flat_map(|path| &path.nodes).map(|node| open.at(node.x, node.y)).filter(|at| near.contains(*at));
    taken.extend(nodes.take(MOST_NODES).map(|at| Rect::from_center_size(at, Vec2::splat(NODE))));
    let mut written = anchors;
    for (anchor, at) in seen {
        let chosen = selection.anchors.contains(&anchor.name);
        let (inside, edge) = if chosen { (look.hand, look.hand) } else { (look.paper, red) };
        let corners = [vec2(0.0, -half), vec2(half, 0.0), vec2(0.0, half), vec2(-half, 0.0)].map(|by| at + by);
        painter.add(Shape::convex_polygon(corners.to_vec(), inside, Stroke::new(1.5, edge)));
        if !open.small || chosen || pointer.is_some_and(|pointer| pointer.distance(at) < NEAR) {
            let name: String = anchor.name.chars().take(60).collect();
            let color = if chosen { look.hand } else { look.quiet };
            let galley = painter.layout_no_wrap(name, FontId::proportional(size::SMALL), color);
            let away = half + gap::xs();
            // Beside its anchor, else further out.
            let around = |away: f32| {
                [
                    (Align2::LEFT_CENTER, vec2(away, 0.0)),
                    (Align2::RIGHT_CENTER, vec2(-away, 0.0)),
                    (Align2::CENTER_BOTTOM, vec2(0.0, -away)),
                    (Align2::CENTER_TOP, vec2(0.0, away)),
                ]
                .map(|(align, by)| align.anchor_size(at + by, galley.size()))
            };
            let places = around(away);
            let many = written > MOST_NAMES;
            let free = places.iter().copied().chain(around(away + NODE * 1.5));
            let free = free.into_iter().find(|words| many || !taken.iter().any(|other| other.intersects(*words)));
            written = written.saturating_add(1);
            let [right, ..] = places;
            let words = free.unwrap_or(right);
            taken.push(words);
            // The name can be read over the outline and the handles.
            painter.rect_filled(words.expand2(vec2(2.0, 0.0)), 3.0, look.paper.gamma_multiply(0.8));
            painter.galley(words.min, galley, color);
        }
    }
}
