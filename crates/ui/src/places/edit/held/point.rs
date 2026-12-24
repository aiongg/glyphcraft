//! Points, segments and handles: what they are as a row of signs, where they stand as numbers.

use std::collections::{BTreeMap, BTreeSet};

use craft::behavior::kurbo::{Point, Rect as Box2, Shape as _, Vec2};
use craft::ui::runtime::commands::CommandRef;
use egui::{Align2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::{Layer, NodeKind, Path};
use glyphcraft_tools::draw::{self, OPEN_PATH};
use serde_json::{Value, json};

use super::{Held, Here, MIXED, SIGN, batch, cell, cells, entered, read, sign, signs};
use crate::app::Msg;
use crate::app::models::palette::{SelectionKind, Targets};
use crate::panels::widgets;
use crate::places::PlaceCx;
use crate::places::edit::drawing::pane::{add_part, fact, takes};
use crate::places::kit::{self, Icon, icon, number, press_on, say};
use crate::places::tokens::{Look, font, gap, size};

/// Most points the signs look at; of more they only say how many there are.
const MOST: usize = 4_000;
/// The part of a row that the caption before a length and an angle takes.
const CAPTION: f32 = 0.3;

/// A segment of a path, by the nodes it goes from and to.
pub struct Seg {
    pub shape: usize,
    pub start: usize,
    pub end: usize,
    pub handles: Vec<usize>,
    /// Both its ends or one of its handles are held.
    pub whole: bool,
}

/// The points that are held, and the segments at them.
#[derive(Default)]
pub struct Points {
    /// Points on the outline, and handles.
    pub on: Vec<(usize, usize)>,
    pub off: Vec<(usize, usize)>,
    /// Every segment with a held point.
    pub segs: Vec<Seg>,
}

/// Whether a point is one of the two ends of an open path.
pub fn is_end(path: &Path, node: usize) -> bool {
    let on = |found: Option<usize>| found == Some(node);
    !path.closed && (on(path.nodes.iter().position(|n| n.on_curve())) || on(path.nodes.iter().rposition(|n| n.on_curve())))
}

impl Points {
    pub fn of(here: &Here<'_>) -> Points {
        let mut held: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let mut count = here.selection.points.len();
        for (shape, node) in here.selection.points.iter().take(MOST) {
            held.entry(*shape).or_default().insert(*node);
        }
        for shape in &here.selection.shapes {
            if let Some(path) = here.path(*shape) {
                count = count.saturating_add(path.nodes.len());
                if count <= MOST {
                    held.insert(*shape, (0..path.nodes.len()).collect());
                }
            }
        }
        let mut out = Points::default();
        if count > MOST {
            return out;
        }
        for (shape, nodes) in held {
            let Some(path) = here.path(shape) else { continue };
            for node in &nodes {
                match path.nodes.get(*node) {
                    Some(n) if n.on_curve() => out.on.push((shape, *node)),
                    Some(_) => out.off.push((shape, *node)),
                    None => {}
                }
            }
            for seg in path.segments() {
                let (start, end) = (nodes.contains(&seg.start), nodes.contains(&seg.end));
                let grip = seg.handles.iter().any(|h| nodes.contains(h));
                if start || end || grip {
                    out.segs.push(Seg { shape, start: seg.start, end: seg.end, handles: seg.handles, whole: (start && end) || grip });
                }
            }
        }
        out
    }

    /// The segments that are held whole, else those at the held points.
    pub fn meant(&self) -> impl Iterator<Item = &Seg> {
        let whole = self.segs.iter().any(|s| s.whole);
        self.segs.iter().filter(move |s| s.whole || !whole)
    }

    /// The one segment that is held whole.
    pub fn one_segment(&self) -> Option<&Seg> {
        let mut whole = self.segs.iter().filter(|s| s.whole);
        whole.next().filter(|_| whole.next().is_none())
    }
}

/// What all of `list` have in common; `None` when they differ or there are none.
fn common(mut list: impl Iterator<Item = bool>) -> Option<bool> {
    let first = list.next()?;
    list.all(|next| next == first).then_some(first)
}

fn addresses(list: &[(usize, usize)]) -> Value {
    json!(list.iter().map(|(shape, node)| [*shape, *node]).collect::<Vec<_>>())
}

/// The point `reference` (`bottomLeft`, `top`, `center`…) of a box in font units.
fn point_of(area: Box2, reference: &str) -> Point {
    let has = |word: &str| reference.to_ascii_lowercase().contains(word);
    let along = |low: f64, high: f64, first: &str, last: &str| match (has(first), has(last)) {
        (true, _) => low,
        (_, true) => high,
        _ => f64::midpoint(low, high),
    };
    Point::new(along(area.x0, area.x1, "left", "right"), along(area.y0, area.y1, "bottom", "top"))
}

/// Where a thing stands, how large it is, and what moves it.
struct Frame {
    at: (Option<f64>, Option<f64>),
    /// `None` for a point, which has no size.
    size: Option<(Option<f64>, Option<f64>)>,
    targets: Option<Targets>,
}

impl Frame {
    /// Of what is held; with nothing held, of the whole letter.
    fn of(cx: &mut PlaceCx<'_>, here: &Here<'_>, reference: &str) -> Frame {
        if let Some(s) = &here.info.selection {
            let point = matches!(s.kind, SelectionKind::Node | SelectionKind::Handle);
            let size = (!point && s.anchor.is_none()).then_some((s.width, s.height));
            return Frame { at: (s.x, s.y), size, targets: Some(s.place.clone()) };
        }
        let area = cx.old_window().models.canvas.glyph.as_ref().map(|g| g.outline.bounding_box()).filter(Box2::is_finite);
        let parts = here.layer.parts(here.side);
        let Some(area) = area.filter(|_| !parts.shapes.is_empty()) else { return Frame { at: (None, None), size: None, targets: None } };
        let whole = here.own(&json!({
            "shapes": (0..parts.shapes.len()).collect::<Vec<_>>(),
            "anchors": parts.anchors.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        }));
        let at = point_of(area, reference);
        Frame {
            at: (Some(at.x), Some(at.y)),
            size: Some((Some(area.width()), Some(area.height()))),
            targets: Some(Targets { json: whole.to_string(), more: Vec::new() }),
        }
    }
}

impl Held {
    /// What is held: its kind, its corner, where it stands and how large it is.
    pub(super) fn thing(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
        let head = self.head(cx, here, points);
        let tip = match &here.info.selection {
            Some(s) if self.cut.is_none() && s.anchor.is_some() => here.draw.anchor_tip.as_str(),
            Some(_) if self.cut.is_none() && here.info.component.as_ref().is_some_and(|c| c.base.is_some()) => here.draw.part_tip.as_str(),
            _ => "",
        };
        cx.told_section(ui, "thing", (head.as_str(), tip), None, |ui, cx| {
            if self.cut.is_some() || !points.segs.is_empty() || !points.on.is_empty() {
                kinds(ui, cx, here, points);
                self.corners(ui, cx, here, points);
                ui.add_space(gap::S);
            }
            // The corner that is being made has numbers of its own.
            if self.cut.is_some() {
                return;
            }
            let reference = cx.old_window().view.palette.reference_point.clone();
            let mark = here.info.selection.as_ref().and_then(|s| s.anchor.clone());
            if let Some(mark) = mark {
                self.mark(ui, cx, here, &mark);
                return;
            }
            let part = here.info.component.as_ref().filter(|b| here.selection.len() == b.components.len());
            let frame = Frame::of(cx, here, &reference);
            let boxed = frame.size.is_some() && part.is_none();
            match part {
                Some(part) => super::part::place(ui, cx, here, part),
                None => place(ui, cx, here, &frame, &reference),
            }
            grips(ui, cx, here, points);
            if frame.size.is_some() || frame.targets.is_none() {
                ui.add_space(gap::S);
                turns(ui, cx, here, boxed.then_some(reference.as_str()));
            }
        });
    }

    fn head(&self, cx: &PlaceCx<'_>, here: &Here<'_>, points: &Points) -> String {
        let draw = here.draw;
        let count = |n: usize| draw.points.as_str().replace("{count}", &n.to_string());
        if let Some(cut) = &self.cut {
            return if cut.count() == 1 { draw.one_point.as_str().to_string() } else { count(cut.count()) };
        }
        let Some(s) = &here.info.selection else { return draw.whole.as_str().to_string() };
        if let Some(anchor) = &s.anchor {
            draw.anchor.as_str().replace("{name}", anchor)
        } else if let Some(base) = here.info.component.as_ref().and_then(|c| c.base.as_ref()) {
            draw.part.as_str().replace("{name}", &cx.view.doc.show(base))
        } else if matches!(s.kind, SelectionKind::Node | SelectionKind::Handle) || points.on.len() == 1 {
            draw.one_point.as_str().to_string()
        } else if !points.on.is_empty() {
            // Handles belong to their points and are not counted with them.
            count(points.on.len())
        } else if points.off.len() > 1 {
            here.words.handles.as_str().replace("{count}", &points.off.len().to_string())
        } else {
            draw.selected.as_str().to_string()
        }
    }
}

/// The steps that open the path at the point `at` of `layer`, as a press with the Pen does; `None` at an end of an open
/// path and for a path of one point.
fn open_steps(here: &Here<'_>, layer: &Layer, at: (usize, usize)) -> Option<Vec<Value>> {
    let parts = layer.parts(here.side);
    let path = parts.path(at.0).filter(|path| !is_end(path, at.1))?;
    let base = here.on(&layer.id, &json!({}));
    draw::open_steps(path, base.as_object()?, at, parts.shapes.len())
}

/// The signs of what points and segments are.
fn kinds(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
    let words = here.words;
    let every = here.every();
    let smooth = common(points.on.iter().filter_map(|(s, n)| here.path(*s)?.nodes.get(*n).map(|n| n.smooth)));
    let straight = common(points.meant().map(|s| s.handles.is_empty()));
    // The point a path begins at is its first one on the outline.
    let start = match points.on.as_slice() {
        [(s, n)] => here.path(*s).filter(|p| p.closed).map(|p| (*s, *n, p.nodes.iter().position(|n| n.on_curve()) == Some(*n))),
        _ => None,
    };
    let ends = match points.on.as_slice() {
        [a, b] => [a, b].iter().all(|(s, n)| here.path(*s).is_some_and(|p| is_end(p, *n))),
        _ => false,
    };
    let opens = match points.on.as_slice() {
        [at] => Some(*at).filter(|at| open_steps(here, here.layer, *at).is_some()),
        _ => None,
    };
    let mut act: Option<CommandRef> = None;
    signs(ui, |ui| {
        for (to, icon, name) in [("corner", Icon::NodeCorner, &words.corner), ("smooth", Icon::NodeSmooth, &words.smooth)] {
            let on = smooth == Some(to == "smooth");
            if sign(ui, icon, name.as_str(), Some(on), !points.on.is_empty()) && !on {
                let everywhere = every && cx.old_window().view.display.match_when_editing;
                let id = if everywhere { "path.toggleNodeTypeInAllMasters" } else { "path.toggleNodeType" };
                act = Some(CommandRef::with_params(id, here.own(&json!({ "points": addresses(&points.on), "to": to }))));
            }
        }
        let any = !points.segs.is_empty();
        if sign(ui, Icon::Straight, words.to_line.as_str(), Some(straight == Some(true)), any) && straight != Some(true) {
            let handles: Vec<(usize, usize)> = points.meant().flat_map(|s| s.handles.iter().map(move |h| (s.shape, *h))).collect();
            let mut extra = json!({ "points": addresses(&handles) });
            if every && let Some(extra) = extra.as_object_mut() {
                extra.insert("matchLayers".into(), json!(true));
            }
            act = Some(CommandRef::with_params("edit.delete", here.own(&extra)));
        }
        if sign(ui, Icon::Curved, words.to_curve.as_str(), Some(straight == Some(false)), any) && straight != Some(false) {
            let lines: Vec<(usize, usize)> = points.meant().filter(|s| s.handles.is_empty()).map(|s| (s.shape, s.end)).collect();
            let id = if every { "path.convertSegmentToCurveInAllMasters" } else { "path.convertSegmentToCurve" };
            act = Some(CommandRef::with_params(id, here.own(&json!({ "segments": addresses(&lines) }))));
        }
        let first = start.is_some_and(|(_, _, first)| first);
        if sign(ui, Icon::NodeStart, words.start.as_str(), Some(first), start.is_some())
            && let Some((shape, node, false)) = start
        {
            let mut extra = json!({ "point": [shape, node] });
            if every && let Some(extra) = extra.as_object_mut() {
                extra.insert("matchLayers".into(), json!(true));
            }
            act = Some(CommandRef::with_params("path.makeNodeFirst", here.own(&extra)));
        }
        if sign(ui, Icon::JoinPaths, words.join_ends.as_str(), None, ends) {
            let id = if every { "path.connectNodesInAllMasters" } else { "path.connectNodes" };
            act = Some(CommandRef::with_params(id, here.own(&json!({ "points": addresses(&points.on) }))));
        }
        if sign(ui, Icon::OpenPath, words.open.as_str(), None, opens.is_some())
            && let Some(at) = opens
        {
            let layers = here.alike(&BTreeSet::from([at.0]));
            act = Some(batch(OPEN_PATH, layers.iter().filter_map(|layer| open_steps(here, layer, at)).flatten().collect()));
        }
    });
    if let Some(command) = act {
        cx.edit(command);
    }
}

/// X and Y, and W and H with the sign that keeps them together.
fn place(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, frame: &Frame, reference: &str) {
    let Some(targets) = &frame.targets else { return };
    let mut act: Option<CommandRef> = None;
    let ([left, right], _) = cells(ui);
    for (rect, name, key, now) in [(left, "X", "x", frame.at.0), (right, "Y", "y", frame.at.1)] {
        if let Some(to) = cell(ui, cx, rect, name, now, here) {
            act = Some(CommandRef::with_params("selection.setPosition", targets.with(json!({ key: to, "referencePoint": reference }))));
        }
    }
    if let Some((w, h)) = frame.size {
        ui.add_space(gap::XS);
        let locked = cx.old_window().view.palette.size_locked;
        let ([left, right], between) = cells(ui);
        for (rect, name, key, now) in [(left, "W", "width", w), (right, "H", "height", h)] {
            // A box without this side cannot be given one.
            if now.is_none_or(|now| now <= 0.0) {
                read(ui, rect, name, now);
                continue;
            }
            let Some(to) = cell(ui, cx, rect, name, now, here) else { continue };
            let params = targets.with(json!({ key: to, "lock": locked, "referencePoint": reference }));
            if takes(&params, to) {
                act = Some(CommandRef::with_params("selection.setBoxSize", params));
            } else {
                cx.say(here.draw.no_size.as_str());
            }
        }
        if together(ui, between, here.words.together.as_str(), locked) {
            cx.run("infoBox.setSizeLock", json!({ "locked": !locked }));
        }
    }
    if let Some(distance) = here.info.selection.as_ref().and_then(|s| s.distance) {
        ui.add_space(gap::XS);
        fact(ui, here.words.distance.as_str(), &number(distance));
    }
    if let Some(command) = act {
        cx.edit(command);
    }
}

/// The chain between two numbers that change together. Returns whether it was pressed.
fn together(ui: &Ui, rect: Rect, name: &str, on: bool) -> bool {
    let look = Look::of(ui);
    let response = press_on(ui, rect, ui.scope_id().with(("together", name)), name, true, on);
    kit::controls::focus_ring(ui, &response, rect, look);
    let colour = if on || response.hovered() { look.hold } else { look.quiet };
    let side = size::icon().min(rect.width());
    icon::paint(ui.painter(), rect, if on { Icon::Chain } else { Icon::Unchain }, side, colour);
    response.on_hover_text(name).clicked()
}

/// A handle and the point it belongs to. Without a length it points at `toward`.
struct Grip {
    handle: (usize, usize),
    from: Point,
    to: Point,
    toward: Point,
}

impl Grip {
    fn of(path: &Path, shape: usize, handle: usize, node: usize, other: usize) -> Option<Grip> {
        let at = |n: usize| path.nodes.get(n).map(|n| n.point());
        Some(Grip { handle: (shape, handle), from: at(node)?, to: at(handle)?, toward: at(other)? })
    }

    fn arm(&self) -> Vec2 {
        self.to - self.from
    }

    /// Its direction in degrees.
    fn angle(&self) -> f64 {
        let arm = if self.arm().hypot() > 0.0 { self.arm() } else { self.toward - self.from };
        arm.atan2().to_degrees()
    }
}

/// The handles whose numbers show: at both ends of the one held curve, else before and after the one held point.
fn grips_of(here: &Here<'_>, points: &Points) -> [Option<Grip>; 2] {
    // The handle at the start of a cubic curve and the one at its end; a quadratic one has none that belong to its ends.
    let pair = |seg: &Seg| {
        let path = here.path(seg.shape)?;
        if path.nodes.get(seg.end).is_none_or(|n| n.kind != NodeKind::Curve) {
            return None;
        }
        let [first, last] = seg.handles.as_slice() else { return None };
        let start = Grip::of(path, seg.shape, *first, seg.start, seg.end)?;
        Some((start, Grip::of(path, seg.shape, *last, seg.end, seg.start)?))
    };
    if let Some(seg) = points.one_segment() {
        return pair(seg).map_or([None, None], |(start, end)| [Some(start), Some(end)]);
    }
    let [(shape, node)] = points.on.as_slice() else { return [None, None] };
    let before = points.segs.iter().find(|s| s.shape == *shape && s.end == *node).and_then(pair).map(|(_, end)| end);
    let after = points.segs.iter().find(|s| s.shape == *shape && s.start == *node).and_then(pair).map(|(start, _)| start);
    [before, after]
}

/// A handle's length and angle as somebody typed one of them: where that puts it, from its point.
pub(super) fn arm(length: f64, angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    (length * cos, length * sin)
}

/// The length and the angle of each handle.
fn grips(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
    let words = here.words;
    let [first, second] = grips_of(here, points);
    let names = if points.one_segment().is_some() { [&words.at_start, &words.at_end] } else { [&words.before, &words.after] };
    for (grip, name) in [first, second].into_iter().zip(names) {
        let Some(grip) = grip else { continue };
        ui.add_space(gap::XS);
        let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let caption = row.width() * CAPTION;
        let look = Look::of(ui);
        kit::lay_line(ui, row.left_center(), name.as_str(), font(size::SMALL), look.quiet, caption);
        let half = (row.width() - caption - gap::XS) / 2.0;
        let long = Rect::from_min_size(pos2(row.left() + caption, row.top()), vec2(half, row.height()));
        let turned = Rect::from_min_size(pos2(row.right() - half, row.top()), long.size());
        let (length, angle) = (grip.arm().hypot(), grip.angle());
        let called = |of: &str| of.replace("{which}", name.as_str());
        let mut to = None;
        if let Some(length) = entered(ui, cx, long, &called(words.handle_length.as_str()), Some(length), "", here) {
            to = Some((length.max(0.0), angle));
        }
        if let Some(angle) = entered(ui, cx, turned, &called(words.handle_angle.as_str()), Some(angle), "°", here) {
            to = Some((length, angle));
        }
        if let Some((length, angle)) = to {
            let (dx, dy) = arm(length, angle);
            let (shape, handle) = grip.handle;
            cx.run("selection.setHandleVector", here.own(&json!({ "handle": [shape, handle], "dx": dx, "dy": dy })));
        }
    }
}

/// The point numbers are measured from, mirror, turn and adding a part. `reference` is `None` where nothing is measured
/// from a box.
fn turns(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, reference: Option<&str>) {
    let targets = cx.old_window().models.palette.transform.targets.clone();
    let mut act: Option<CommandRef> = None;
    signs(ui, |ui| {
        if let Some(reference) = reference {
            if let Some(point) = nine(ui, here.words.measured_from.as_str(), reference) {
                act = Some(CommandRef::with_params("infoBox.setReferencePoint", json!({ "point": point })));
            }
            ui.add_space(gap::XS);
        }
        let turns = [
            (Icon::MirrorAcross, &here.draw.mirror_across, "transform.mirrorHorizontal", json!({})),
            (Icon::MirrorDown, &here.draw.mirror_down, "transform.mirrorVertical", json!({})),
            (Icon::Turn, &here.draw.turn, "transform.rotateClockwise", json!({ "angle": 180 })),
        ];
        for (icon, name, id, extra) in turns {
            if sign(ui, icon, name.as_str(), None, targets.is_some())
                && let Some(targets) = &targets
                && let Msg::Run(command) = targets.run(id, extra)
            {
                act = Some(command);
            }
        }
        if sign(ui, Icon::AddPart, here.draw.add_part.as_str(), None, true) {
            add_part(cx, here.draw);
        }
    });
    if let Some(command) = act {
        cx.edit(command);
    }
}

/// The nine points of a box, of which `now` is chosen. A press on another one chooses it, and nothing else does: it never
/// has the keyboard, whose arrows and Space are for the canvas. Returns the point pressed.
fn nine(ui: &mut Ui, name: &str, now: &str) -> Option<&'static str> {
    let look = Look::of(ui);
    let side = 3.0 * SIGN;
    let square = ui.allocate_space(vec2(side, side)).1;
    ui.painter().rect(square, look.radius, look.paper, look.control_edge(false), StrokeKind::Inside);
    let mut picked = None;
    for (i, point) in (0u8..).zip(widgets::BOX_POINTS) {
        let at = square.min + vec2(f32::from(i % 3), f32::from(i / 3)) * SIGN;
        let cell = Rect::from_min_size(at, vec2(SIGN, SIGN));
        let on = point == now;
        let response = ui.interact(cell, ui.scope_id().with(("nine", point)), Sense::CLICK);
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("{name}: {point}")));
        if response.hovered() {
            ui.painter().rect_filled(cell.shrink(2.0), look.radius, look.hover);
        }
        ui.painter().circle_filled(cell.center(), if on { 4.0 } else { 2.0 }, if on { look.hold } else { look.quiet });
        if response.on_hover_text(name).clicked() && !on {
            picked = Some(point);
        }
    }
    picked
}

/// Two numbers of a component that is placed by its anchors can only be read.
pub(super) fn cell_or_read(ui: &mut Ui, cx: &mut PlaceCx<'_>, rect: Rect, name: &str, now: Option<f64>, free: bool, here: &Here<'_>) -> Option<f64> {
    if free {
        return cell(ui, cx, rect, name, now, here);
    }
    read(ui, rect, name, now);
    None
}

/// A row with a number one can only read.
pub(super) fn fixed(ui: &mut Ui, name: &str, now: Option<f64>, unit: &str) {
    let room = super::row(ui, name);
    let text = now.map_or_else(|| MIXED.to_string(), |n| format!("{}{unit}", number(n)));
    say(ui, room.right_center(), Align2::RIGHT_CENTER, &text, font(size::TEXT), Look::of(ui).quiet);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nine_points_of_a_box() {
        let area = Box2::new(10.0, -20.0, 30.0, 60.0);
        let at = ["bottomLeft", "bottom", "right", "center", "topRight"].map(|name| point_of(area, name)).map(|p| (p.x, p.y));
        assert_eq!(at, [(10.0, -20.0), (20.0, -20.0), (30.0, 20.0), (20.0, 20.0), (30.0, 60.0)]);
    }

    #[test]
    fn a_handle_keeps_what_was_not_typed() {
        let grip = Grip { handle: (0, 1), from: Point::new(10.0, 10.0), to: Point::new(10.0, 40.0), toward: Point::new(50.0, 10.0) };
        assert!((grip.angle() - 90.0).abs() < 1e-9);
        let (dx, dy) = arm(60.0, grip.angle());
        assert!(dx.abs() < 1e-9 && (dy - 60.0).abs() < 1e-9);
        // One that lies on its point goes towards the other end.
        let flat = Grip { to: grip.from, ..grip };
        assert_eq!(flat.angle(), 0.0);
    }
}
