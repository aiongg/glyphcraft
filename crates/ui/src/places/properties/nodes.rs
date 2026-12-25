//! What the forms of one node share: its kind and its segments, where it stands, its handles. The kinds a corner can have
//! are in [`super::corners`], the shapes put on it in [`super::shapes`].
//!
//! What adds or takes away points (line and curve, a handle, the start node) goes to every master that matches, also with Edit
//! All Masters off: masters whose nodes differ no longer blend. The shell does the same for a node that is added.

use std::rc::Rc;

use craft::behavior::kurbo::{Point, Vec2};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::cmd::all_layers::{LayerMatch, layer_match};
use glyphcraft_engine::interp::sources::used_with;
use glyphcraft_geom::Segment as Stretch;
use glyphcraft_model::corner::{CornerTarget, corner_hint};
use glyphcraft_model::super_smooth::NoPlace;
use glyphcraft_model::{Layer, LayerSide, Node, Path};
use glyphcraft_tools::node_facts::between_lines;
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::hand::Hand;
use crate::app::notices;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Kind, Number, Section, Segment, Turn, empty, follow, pair, segments, switch_off_for, what};
use crate::places::shared::doc::Doc;

craft::ui::words! {
    /// The words of the forms of a node and of a handle.
    pub struct NodeWords {
        corner: "glyphcraftNode.corner" = "Corner node";
        smooth: "glyphcraftNode.smooth" = "Smooth node";
        super_smooth: "glyphcraftNode.superSmooth" = "Super-smooth";
        /// Why a node beside a line cannot be super-smooth.
        not_between: "glyphcraftNode.notBetween" = "only a node between two curves can be super-smooth";
        line: "glyphcraftNode.line" = "Line segment";
        curve: "glyphcraftNode.curve" = "Curve segment";
        start: "glyphcraftNode.start" = "Start node";
        position: "glyphcraftNode.position" = "Position";
        across: "glyphcraftNode.across" = "Horizontal position";
        up: "glyphcraftNode.up" = "Vertical position";
        handles: "glyphcraftNode.handles" = "Handles";
        length_in: "glyphcraftNode.lengthIn" = "Length of incoming handle";
        length_out: "glyphcraftNode.lengthOut" = "Length of outgoing handle";
        angle: "glyphcraftNode.angle" = "Handle angle";
        add_handle: "glyphcraftNode.addHandle" = "Add Handle";
        delete_handle: "glyphcraftNode.deleteHandle" = "Delete Handle";
        /// A handle that is selected alone: its name, and the kind of the node it belongs to.
        handle: "glyphcraftNode.handle" = "Handle";
        of_smooth: "glyphcraftNode.ofSmooth" = "of smooth node";
        of_corner: "glyphcraftNode.ofCorner" = "of corner node";
        length: "glyphcraftNode.length" = "Handle length";
        lock_angle: "glyphcraftNode.lockAngle" = "Lock handle angle";
        curvature: "glyphcraftNode.curvature" = "Curvature";
        reset: "glyphcraftNode.reset" = "Reset";
        /// The steps in the history.
        move_node: "glyphcraftNode.moveNode" = "Move Node";
        move_handle: "glyphcraftNode.moveHandle" = "Move Handle";
        change_curvature: "glyphcraftNode.changeCurvature" = "Change Curvature";
        node_type: "glyphcraftNode.nodeType" = "Change Node Type";
        delete_shape: "glyphcraftNode.deleteShape" = "Remove Corner Shape";
        /// The kinds of a corner.
        corner_kinds: "glyphcraftNode.cornerKinds" = "Corner";
        sharp: "glyphcraftNode.sharp" = "Sharp corner";
        round: "glyphcraftNode.round" = "Round corner";
        trap: "glyphcraftNode.trap" = "Ink trap";
        open_corner: "glyphcraftNode.openCorner" = "Open corner";
        loop_corner: "glyphcraftNode.loopCorner" = "Loop corner";
        corner_size: "glyphcraftNode.cornerSize" = "Corner size";
        /// The shapes put on a corner.
        shape: "glyphcraftNode.shape" = "Corner shape";
        /// The shape put on the end of a stroke.
        stroke_end: "glyphcraftNode.strokeEnd" = "Stroke end";
        add_shape: "glyphcraftNode.addShape" = "Add Corner Shape";
        decompose_shape: "glyphcraftNode.decomposeShape" = "Decompose Corner Shape";
        flip: "glyphcraftNode.flip" = "Flip Horizontal";
        edit_shape: "glyphcraftNode.editShape" = "Edit Shape";
        scale_across: "glyphcraftNode.scaleAcross" = "Horizontal scale";
        scale_up: "glyphcraftNode.scaleUp" = "Vertical scale";
        turns_with: "glyphcraftNode.turnsWith" = "Rotates with";
        next_side: "glyphcraftNode.nextSide" = "Next segment";
        both_sides: "glyphcraftNode.bothSides" = "Both segments";
        side_before: "glyphcraftNode.sideBefore" = "Previous segment";
        no_side: "glyphcraftNode.noSide" = "None";
        fit: "glyphcraftNode.fit" = "Fit to width";
        slab: "glyphcraftNode.slab" = "Slab serif";
        bracketed: "glyphcraftNode.bracketed" = "Bracketed serif";
        wedge: "glyphcraftNode.wedge" = "Wedge serif";
        spur: "glyphcraftNode.spur" = "Spur";
        ball: "glyphcraftNode.ball" = "Ball";
        /// Edit All Masters.
        all_masters: "glyphcraftNode.allMasters" = "All masters";
        some_masters: template "glyphcraftNode.someMasters" = "{some} of {all} masters";
        one_master: "glyphcraftNode.oneMaster" = "Edit One Master";
        masters: "glyphcraftNode.masters" = "Masters";
    }
}

/// The longest a handle can be made here, in font units.
pub(super) const LONGEST: f64 = 100_000.0;
/// How near a node must be to where it was to be the same one, in font units.
const NEAR: f64 = 0.01;
/// Passes in which a command may still change the font.
const PATIENCE: u8 = 4;

/// The node a form is of: the selected one, or the one under the corner shape that is selected.
pub(super) fn node_of(hand: &Hand) -> Option<(usize, usize)> {
    if let Some((shape, node)) = hand.selection.points.first() {
        return hand.path(*shape)?.nodes.get(*node)?.on_curve().then_some((*shape, *node));
    }
    let hint = hand.layer()?.info.hints.get(*hand.selection.hints.first()?)?;
    let CornerTarget::Node { shape, node } = corner_hint(hint).ok()??.target else { return None };
    let path = hand.path(shape)?;
    // A hint counts the nodes of a closed path from the one after the start.
    let node = if path.closed { node.checked_add(1)?.checked_rem(path.nodes.len())? } else { node };
    path.nodes.get(node)?.on_curve().then_some((shape, node))
}

/// Whether a change of the points goes to the masters that match: a version, a color layer or the background stands for
/// itself.
pub(super) fn every(hand: &Hand) -> bool {
    hand.layer().is_some_and(Layer::is_master_layer) && hand.side == LayerSide::Foreground
}

/// The drawing that shows, and with [`every`] those of the masters that match.
pub(super) fn matched(hand: &Hand) -> Vec<&Layer> {
    let (Some(glyph), Some(own)) = (hand.glyph(), hand.layer()) else { return Vec::new() };
    let mut out = vec![own];
    if every(hand) {
        let others = hand.font().masters.iter().filter_map(|m| glyph.layer(&m.id));
        out.extend(others.filter(|layer| layer_match(layer, own, LayerSide::Foreground) == LayerMatch::Matched));
    }
    out
}

/// The drawings that match the one in hand and are used between masters with it; `None` while none of the glyph is left out.
pub(super) fn used_drawings(hand: &Hand) -> Option<Vec<String>> {
    let (glyph, own) = (hand.glyph()?, hand.layer()?);
    let used = used_with(hand.font(), glyph, &own.id)?;
    let matches = |layer: &&Layer| !matches!(layer_match(layer, own, LayerSide::Foreground), LayerMatch::LeftAlone { .. });
    Some(glyph.layers.iter().filter(|layer| used.contains(&layer.id)).filter(matches).map(|layer| layer.id.clone()).collect())
}

/// `extra` with the address of the drawing that shows, for the masters that match too.
pub(super) fn everywhere(hand: &Hand, mut extra: Value) -> Value {
    if every(hand)
        && let Some(extra) = extra.as_object_mut()
    {
        extra.insert("matchLayers".into(), json!(true));
    }
    hand.own(&extra)
}

/// Whether nothing moves here: the glyph, the path or the node is locked.
pub(super) fn is_still(hand: &Hand, (shape, node): (usize, usize)) -> bool {
    let path = hand.path(shape);
    hand.glyph().is_none_or(|glyph| glyph.info.locked)
        || path.is_none_or(|path| path.info.locked || path.nodes.get(node).is_none_or(|node| node.locked))
}

/// Whether a node is one of the two ends of an open path.
pub(super) fn is_end(path: &Path, node: usize) -> bool {
    let on = |found: Option<usize>| found == Some(node);
    !path.closed && (on(path.nodes.iter().position(Node::on_curve)) || on(path.nodes.iter().rposition(Node::on_curve)))
}

/// Whether the angle of the handles of `node` is fixed: a smooth node beside a line.
fn is_bound(path: &Path, node: usize) -> bool {
    path.nodes.get(node).is_some_and(|n| n.smooth) && is_beside_line(path, node)
}

pub(super) fn is_beside_line(path: &Path, node: usize) -> bool {
    beside(path, node).any(|seg| seg.is_line())
}

/// The segments that end or begin at `node`.
fn beside(path: &Path, node: usize) -> impl Iterator<Item = Stretch> {
    path.segments().into_iter().filter(move |seg| seg.start == node || seg.end == node)
}

/// What the nodes of a form are to the switch "Super-smooth".
#[derive(Debug, Default, PartialEq)]
pub(super) struct Bends {
    /// Those that can become super-smooth, and those that are.
    can: Vec<(usize, usize)>,
    are: Vec<(usize, usize)>,
    /// Why some of those that are super-smooth are drawn as ordinary nodes.
    ordinary: Vec<NoPlace>,
}

impl Bends {
    pub(super) fn add(&mut self, path: &Path, (shape, node): (usize, usize)) {
        if path.nodes.get(node).is_some_and(Node::is_super_smooth) {
            self.are.push((shape, node));
            self.ordinary.extend(path.effective_place(node).err());
        } else if path.joint(node).is_some() {
            self.can.push((shape, node));
        }
    }

    /// `None` while they differ. A node that cannot be super-smooth does not count.
    pub(super) fn on(&self) -> Option<bool> {
        match (self.are.is_empty(), self.can.is_empty()) {
            (true, _) => Some(false),
            (false, true) => Some(true),
            (false, false) => None,
        }
    }

    /// The switch, and under it why some of the nodes don't show what it says. Gives what the switch is to be.
    pub(super) fn show(&self, ui: &mut Ui, tongue: &Tongue, off: bool) -> Option<bool> {
        let words = Env::of(ui).words::<NodeWords>();
        let none = self.can.is_empty() && self.are.is_empty();
        let to = switch_off_for(ui, words.super_smooth.as_str(), none.then(|| words.not_between.as_str()), self.on(), off);
        if let Some(why) = self.ordinary.first() {
            empty(ui, &notices::ordinary(tongue, self.ordinary.len(), why.message()));
        }
        to
    }

    /// What the command gets to turn the switch to `on`: only the nodes that change.
    pub(super) fn change(&self, on: bool) -> Value {
        let points = if on { &self.can } else { &self.are };
        json!({ "points": points, "on": on })
    }
}

/// The angle of `arm` in degrees, over −180 and up to 180.
pub(super) fn angle_of(arm: Vec2) -> f64 {
    arm.atan2().to_degrees()
}

/// Where a handle of `length` and `angle` stands from its node, without what the sine of a right angle leaves over.
pub(super) fn arm(length: f64, angle: f64) -> Vec2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    let even = |v: f64| (v * 1e6).round() / 1e6;
    Vec2::new(even(length * cos), even(length * sin))
}

/// A handle as it was when the hand took hold of its length or its angle. The points stand on the grid, so what one doesn't
/// drag would drift if it were read from them again.
#[derive(Default)]
pub(super) struct Grip(Option<(f64, f64)>);

impl Grip {
    /// What `turn`, of the length or else the angle, makes of a handle that is at `now`.
    pub(super) fn turned(&mut self, turn: Turn<f64>, now: (f64, f64), length: bool) -> Turn<(f64, f64)> {
        if turn == Turn::Begin {
            self.0 = Some(now);
        }
        let (long, angle) = if matches!(turn, Turn::Put(_)) { now } else { self.0.unwrap_or(now) };
        if matches!(turn, Turn::Done(_) | Turn::Put(_) | Turn::Back) {
            self.0 = None;
        }
        turn.map(|to| if length { (to, angle) } else { (long, to) })
    }
}

/// How a node is found again.
enum Mark {
    /// By where it stands, once a command has given the nodes other numbers.
    At(Point),
    /// By its number, once a command has moved it or selected another one.
    Number(usize),
    /// All that was selected, once a command that adds and removes nothing was given a part of it.
    All(Selection),
}

/// What to select again after a command.
struct Again {
    doc: Rc<Doc>,
    glyph: String,
    layer: String,
    side: LayerSide,
    shape: usize,
    mark: Mark,
    left: u8,
}

/// What the forms of a node keep from pass to pass.
#[derive(Default)]
pub(super) struct Nodes {
    again: Option<Again>,
    grip: Grip,
}

impl Nodes {
    /// Selects the node again that a command left where it was.
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(mut again) = self.again.take() else { return };
        if Rc::ptr_eq(&again.doc, &cx.view.doc) {
            again.left = again.left.saturating_sub(1);
            if again.left > 0 {
                self.again = Some(again);
                ui.ctx().request_repaint();
            }
            return;
        }
        if *cx.glyph != *again.glyph {
            return;
        }
        let doc = Rc::clone(&cx.view.doc);
        let layer = doc.font.glyph(&again.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == again.layer));
        let Some(layer) = layer else { return };
        let path = layer.parts(again.side).path(again.shape);
        let one = |node: usize| Selection::from_items([Item::Point(again.shape, node)]);
        let selection = match again.mark {
            Mark::At(at) => path.and_then(|path| path.nodes.iter().position(|n| n.on_curve() && n.point().distance(at) < NEAR)).map(one),
            Mark::Number(node) => path.filter(|path| node < path.nodes.len()).map(|_| one(node)),
            Mark::All(selection) => Some(selection),
        };
        if let Some(selection) = selection {
            cx.old_window().select(selection);
            ui.ctx().request_repaint();
        }
    }

    /// The node `at` stays selected over the command that runs now.
    pub(super) fn keep(&mut self, hand: &Hand, at: (usize, usize)) {
        if let Some(node) = hand.path(at.0).and_then(|path| path.nodes.get(at.1)) {
            self.mark(hand, at.0, Mark::At(node.point()));
        }
    }

    /// The node or handle `at` stays selected over the command that runs now, which adds and removes none.
    pub(super) fn keep_number(&mut self, hand: &Hand, at: (usize, usize)) {
        self.mark(hand, at.0, Mark::Number(at.1));
    }

    /// All that is selected stays so over the command that runs now, which adds and removes nothing and is given only a part of it.
    pub(super) fn keep_all(&mut self, hand: &Hand) {
        self.mark(hand, 0, Mark::All(hand.selection.clone()));
    }

    fn mark(&mut self, hand: &Hand, shape: usize, mark: Mark) {
        self.again = Some(Again {
            doc: Rc::clone(&hand.doc),
            glyph: hand.glyph.clone(),
            layer: hand.layer_id.clone(),
            side: hand.side,
            shape,
            mark,
            left: PATIENCE,
        });
    }

    /// Corner or smooth, line or curve, the start node, and super-smooth. With `masters`, the ones that are checked in P21,
    /// corner or smooth and super-smooth go there; what adds or takes away nodes goes to all, so that the drawings still blend.
    pub(super) fn kind(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), (off, masters): (bool, Option<&[String]>)) {
        let words = Env::of(ui).words::<NodeWords>();
        let Some((path, node)) = hand.path(at.0).and_then(|path| Some((path, path.nodes.get(at.1)?))) else { return };
        let sides: Vec<Stretch> = beside(path, at.1).collect();
        let straight = sides.iter().any(|seg| seg.is_line());
        let curved = sides.iter().any(|seg| !seg.is_line());
        let first = path.nodes.iter().position(Node::on_curve) == Some(at.1);
        let pulls = between_lines(path, at.1);
        let off = off || is_still(hand, at);
        let mut bends = Bends::default();
        bends.add(path, at);
        let tongue = &cx.app.tongue;
        let (kind, curve, start, bent) = Section::bare(ui, "node.kind", |ui| {
            let ([left, right], slot) = pair(ui);
            let kinds = [
                Segment::icon(false, Icon::NodeCorner, words.corner.as_str()).key("Enter").off(off),
                Segment::icon(true, Icon::NodeSmooth, words.smooth.as_str()).key("Enter").off(off),
            ];
            let kind = segments(ui, left, Some(node.smooth), &kinds);
            let none = off || sides.is_empty();
            let curves = [
                Segment::icon(false, Icon::Straight, words.line.as_str()).off(none),
                Segment::icon(true, Icon::Curved, words.curve.as_str()).off(none),
            ];
            let curve = segments(ui, right, (straight != curved).then_some(curved), &curves);
            let start = IconButton::new(Icon::NodeStart, words.start.as_str()).on(first && path.closed).off(off || !path.closed);
            let start = start.show(ui, slot).clicked() && !first;
            (kind, curve, start, bends.show(ui, tongue, off))
        });
        if let Some(on) = bent {
            self.keep(hand, at);
            let extra = bends.change(on);
            match masters {
                Some(masters) => cx.edit(on_masters(hand, NodeWords::english().node_type.as_str(), masters, "path.toggleSuperSmooth", &extra)),
                None => cx.run("path.toggleSuperSmooth", hand.own(&extra)),
            }
        }
        if let Some(smooth) = kind {
            self.keep(hand, at);
            let to = if smooth { "smooth" } else { "corner" };
            let extra = json!({ "points": [[at.0, at.1]], "to": to });
            match masters.filter(|_| !(smooth && pulls)) {
                Some(masters) => cx.edit(on_masters(hand, NodeWords::english().node_type.as_str(), masters, "path.toggleNodeType", &extra)),
                // Both handles come at once where there is none yet.
                None => cx.run(if smooth && pulls { "path.convertNodes" } else { "path.toggleNodeType" }, hand.own(&extra)),
            }
        }
        match curve {
            Some(true) => self.curve(cx, hand, at, sides.iter().filter(|seg| seg.is_line())),
            Some(false) => self.straighten(cx, hand, at, sides.iter().flat_map(|seg| &seg.handles)),
            None => {}
        }
        if start {
            self.keep(hand, at);
            cx.run("path.makeNodeFirst", everywhere(hand, json!({ "point": [at.0, at.1] })));
        }
    }

    /// Makes curves of `lines` at the node `at`.
    fn curve<'s>(&mut self, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), lines: impl Iterator<Item = &'s Stretch>) {
        self.keep(hand, at);
        let id = if every(hand) { "path.convertSegmentToCurveInAllMasters" } else { "path.convertSegmentToCurve" };
        cx.run(id, hand.own(&json!({ "segments": lines.map(|seg| [at.0, seg.end]).collect::<Vec<_>>() })));
    }

    /// Takes `handles` away at the node `at`: their curves become lines.
    fn straighten<'s>(&mut self, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), handles: impl Iterator<Item = &'s usize>) {
        self.keep(hand, at);
        cx.run("edit.delete", everywhere(hand, json!({ "points": handles.map(|handle| [at.0, *handle]).collect::<Vec<_>>() })));
    }

    /// The length and the angle of the handles before and after the node. `shut`: folded until the person opens them.
    pub(super) fn handles(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), (off, shut): (bool, bool)) {
        let words = Env::of(ui).words::<NodeWords>();
        let off = off || is_still(hand, at);
        let title = words.handles.as_str();
        // Folded and open by themselves they are two in what the window keeps.
        let section = if shut { Section::new("node.cornerHandles", title).shut() } else { Section::new("node.handles", title) };
        section.show(ui, cx, |ui, cx| {
            for out in [false, true] {
                ui.push_id(("handle", out), |ui| self.row(ui, cx, hand, at, (out, off), &words));
            }
        });
    }

    fn row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), (out, off): (bool, bool), words: &NodeWords) {
        let Some(path) = hand.path(at.0) else { return };
        let point = |n: usize| path.nodes.get(n).map(Node::point);
        let Some(from) = point(at.1) else { return };
        let side = beside(path, at.1).find(|seg| if out { seg.start == at.1 } else { seg.end == at.1 });
        let handle = side.as_ref().and_then(|seg| if out { seg.handles.first() } else { seg.handles.last() }).copied();
        let far = side.as_ref().and_then(|seg| point(if out { seg.end } else { seg.start })).unwrap_or(from);
        // One that lies on its node points at the other end of the segment.
        let now = handle.and_then(point).map(|to| {
            let arm = to - from;
            (arm.hypot(), angle_of(if arm.hypot() > 0.0 { arm } else { far - from }))
        });
        let (icon, name) = if out { (Icon::HandleOut, &words.length_out) } else { (Icon::HandleIn, &words.length_in) };
        let ([left, right], slot) = pair(ui);
        let none = off || now.is_none();
        let length = Number::new(name.as_str(), now.map(|now| now.0)).icon(icon).range(0.0..=LONGEST).off(none).show(ui, left);
        let unit = if now.is_some() { "°" } else { "" };
        let angle = Number::new(words.angle.as_str(), now.map(|now| now.1)).icon(Icon::Angle).unit(unit);
        let angle = angle.off(none || is_bound(path, at.1)).show(ui, right);
        if let (Some(handle), Some(now)) = (handle, now) {
            let turn = match (length, angle) {
                (Some(turn), _) => Some(self.grip.turned(turn, now, true)),
                (_, Some(turn)) => Some(self.grip.turned(turn, now, false)),
                _ => None,
            };
            if let Some(turn) = turn {
                // The command selects the handle it moved.
                if matches!(turn, Turn::Put(_)) {
                    self.keep_number(hand, at);
                }
                set_handle(cx, hand, (at.0, handle), from, turn);
            }
        }
        let (sign, does) = if handle.is_some() { (Icon::Trash, &words.delete_handle) } else { (Icon::Plus, &words.add_handle) };
        if IconButton::new(sign, does.as_str()).off(off || side.is_none()).show(ui, slot).clicked() {
            match handle {
                Some(handle) => self.straighten(cx, hand, at, std::iter::once(&handle)),
                None => self.curve(cx, hand, at, side.iter()),
            }
        }
    }
}

/// Puts the handle `handle` of the node at `from` where `turn` says, as a length and an angle.
pub(super) fn set_handle(cx: &mut PlaceCx<'_>, hand: &Hand, handle: (usize, usize), from: Point, turn: Turn<(f64, f64)>) {
    follow(cx, NodeWords::english().move_handle.as_str(), turn, |(length, angle)| {
        let to = from + arm(length, angle);
        CommandRef::with_params("selection.setPosition", hand.own(&json!({ "points": [[handle.0, handle.1]], "x": to.x, "y": to.y })))
    });
}

/// `id` with `extra` on the drawing of each of `masters` and nowhere else, as one undo step.
pub(super) fn on_masters(hand: &Hand, label: &str, masters: &[String], id: &str, extra: &Value) -> CommandRef {
    let mut extra = extra.clone();
    if let Some(extra) = extra.as_object_mut() {
        extra.insert("matchLayers".into(), json!(false));
    }
    super::hand::batch(label, masters.iter().map(|master| super::hand::step(id, hand.on(master, &extra))).collect())
}

/// The head of the form of a node.
pub(super) fn head(ui: &mut Ui, smooth: bool) {
    let words = Env::of(ui).words::<NodeWords>();
    let (icon, name) = if smooth { (Icon::NodeSmooth, &words.smooth) } else { (Icon::NodeCorner, &words.corner) };
    what(ui, Kind::Icon(icon), name.as_str(), "", Vec::new());
}

/// The head of the form of a shape that hangs on no one node, by its `name`.
pub(super) fn shape_head(ui: &mut Ui, name: &str) {
    what(ui, Kind::Icon(Icon::NodeCorner), name, "", Vec::new());
}

/// Where a node or a handle stands.
pub(super) fn position(ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), off: bool) {
    let words = Env::of(ui).words::<NodeWords>();
    let Some(node) = hand.path(at.0).and_then(|path| path.nodes.get(at.1)) else { return };
    let off = off || is_still(hand, at);
    let english = NodeWords::english();
    let label = if node.on_curve() { &english.move_node } else { &english.move_handle };
    Section::new("node.position", words.position.as_str()).show(ui, cx, |ui, cx| {
        let ([left, right], _) = pair(ui);
        for (rect, name, letter, key, now) in [(left, &words.across, "X", "x", node.x), (right, &words.up, "Y", "y", node.y)] {
            if let Some(turn) = Number::new(name.as_str(), Some(now)).letter(letter).off(off).show(ui, rect) {
                follow(cx, label.as_str(), turn, |to| {
                    CommandRef::with_params("selection.setPosition", hand.own(&json!({ "points": [[at.0, at.1]], key: to })))
                });
            }
        }
    });
}
