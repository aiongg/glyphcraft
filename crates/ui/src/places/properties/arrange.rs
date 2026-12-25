//! What the panel Transform and the forms of nodes and paths share: position and size, the row of Align, the row of
//! Pathfinder, and what they go to.
//!
//! They go to the nodes, paths and components that are selected, and without one to the whole glyph. A selected anchor
//! never refuses them: only what moves the whole selection takes it along.

use std::collections::{BTreeMap, BTreeSet};

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::transform::{BoxPoint, moved_as_one};
use glyphcraft_model::{LayerParts, Path, Shape};
use glyphcraft_tools::Selection;
use serde_json::{Value, json};

use super::hand::Hand;
use crate::app::models::palette::SelectionKind;
use crate::panels::widgets::BOX_POINTS;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, IconButton, Number, Turn, follow};
use crate::places::kit::{Icon, Way};
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// The words of position and size, Align and Pathfinder.
    pub struct ArrangeWords {
        position: "glyphcraftArrange.position" = "Position";
        reference: "glyphcraftArrange.reference" = "Reference point";
        /// The nine points in Transform.
        origin: "glyphcraftArrange.origin" = "Center for Rotate, Scale, Slant and Reflect";
        x: "glyphcraftArrange.x" = "Horizontal position";
        y: "glyphcraftArrange.y" = "Vertical position";
        width: "glyphcraftArrange.width" = "Width";
        height: "glyphcraftArrange.height" = "Height";
        /// Under the name of a field: what one can type beside a number.
        moves_by: "glyphcraftArrange.movesBy" = "+10 moves it by 10, +-10 moves it back by 10";
        grows_by: "glyphcraftArrange.growsBy" = "+10 or -10 changes it by 10, 105% makes it larger by 5%";
        keep: "glyphcraftArrange.keep" = "Keep proportions";
        /// The steps in the history.
        moved: "glyphcraftArrange.moved" = "Move";
        resized: "glyphcraftArrange.resized" = "Resize";
        align: "glyphcraftArrange.align" = "Align";
        align_left: "glyphcraftArrange.alignLeft" = "Align Left";
        align_across: "glyphcraftArrange.alignAcross" = "Align Horizontal Centers";
        align_right: "glyphcraftArrange.alignRight" = "Align Right";
        align_top: "glyphcraftArrange.alignTop" = "Align Top";
        align_down: "glyphcraftArrange.alignDown" = "Align Vertical Centers";
        align_bottom: "glyphcraftArrange.alignBottom" = "Align Bottom";
        distribute: "glyphcraftArrange.distribute" = "Distribute";
        distribute_across: "glyphcraftArrange.distributeAcross" = "Distribute Horizontally";
        distribute_down: "glyphcraftArrange.distributeDown" = "Distribute Vertically";
        pathfinder: "glyphcraftArrange.pathfinder" = "Pathfinder";
        unite: "glyphcraftArrange.unite" = "Unite";
        subtract: "glyphcraftArrange.subtract" = "Subtract";
        intersect: "glyphcraftArrange.intersect" = "Intersect";
        exclude: "glyphcraftArrange.exclude" = "Exclude";
    }
}

/// The largest side a field gives.
const LARGEST: f64 = 100_000.0;
/// Of more shapes than this it is not looked at each pass which lie in which: Align finds that when it is pressed.
const MOST_GROUPED: usize = 200;

/// What Align brings things to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum To {
    /// The box around the things themselves.
    #[default]
    Selection,
    /// The advance width, and the box around the whole drawing.
    Glyph,
    /// The advance width, and the baseline with the height of the letters.
    Heights,
}

impl To {
    /// The value of the parameter `to`.
    fn name(self) -> &'static str {
        match self {
            To::Selection => "selection",
            To::Glyph => "glyph",
            To::Heights => "heights",
        }
    }
}

/// What the nine points beside the place and the size choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nine {
    /// In Properties: the point X and Y are of, and that stays when W or H changes.
    Place,
    /// In Transform: the same, and the transformation origin. With an origin that is no point of the box none is marked, and the
    /// numbers are of the center.
    Origin,
}

/// How far the point `name` of a box is from its lower left corner, as shares of its width and height.
fn share(name: &str) -> [f64; 2] {
    BoxPoint::parse(name).map_or([0.0, 0.0], |point| {
        let at = point.point_in(glyphcraft_geom::Rect::new(0.0, 0.0, 1.0, 1.0));
        [at.x, at.y]
    })
}

/// Whether a node, a handle, a path or a component is selected.
pub fn drawn(selection: &Selection) -> bool {
    !(selection.points.is_empty() && selection.shapes.is_empty())
}

/// The address of what is selected for a command of `transform.*`: with nothing drawn selected, that of the whole drawing.
/// `along` keeps the anchors, guides and notes that are selected beside it.
pub fn reach(hand: &Hand, cx: &mut PlaceCx<'_>, along: bool) -> Value {
    let targets = cx.old_window().models.palette.transform.targets.clone();
    let Some(targets) = targets.filter(|_| drawn(&hand.selection)) else { return hand.own(&json!({})) };
    let mut out = targets.with(json!({}));
    if !along && let Some(out) = out.as_object_mut() {
        for key in ["anchors", "guides", "annotations", "corners"] {
            out.remove(key);
        }
    }
    out
}

/// `address` with the keys of `extra`.
pub fn with(address: &Value, extra: &Value) -> Value {
    let mut out = address.clone();
    if let (Some(out), Some(extra)) = (out.as_object_mut(), extra.as_object()) {
        out.extend(extra.clone());
    }
    out
}

/// Where a thing stands and how large it is.
struct Frame {
    at: [Option<f64>; 2],
    /// `None` for a side that can't be given a size.
    size: [Option<f64>; 2],
    /// The address of what moves, and how far the reference point of its box is from that of the box the numbers are of.
    moves: Value,
    off: [f64; 2],
    /// The address of what gets another size.
    grows: Value,
    /// Nodes alone can be brought onto one line, a path can't.
    flat: bool,
}

impl Frame {
    /// Of what is selected; without a selection, of the whole drawing.
    fn of(hand: &Hand, cx: &mut PlaceCx<'_>, reference: &str) -> Option<Frame> {
        let sized = |side: Option<f64>| side.filter(|side| *side > 0.0);
        if drawn(&hand.selection) {
            let now = cx.old_window().models.palette.info_box.selection.clone()?;
            let one = matches!(now.kind, SelectionKind::Node | SelectionKind::Handle);
            let address = now.place.with(json!({}));
            // The numbers of the selection are of the point chosen in Properties.
            let ([to_x, to_y], [from_x, from_y]) = (share(reference), share(&now.reference));
            let of = |at: Option<f64>, share: f64, side: Option<f64>| at.map(|at| at + share * side.unwrap_or(0.0));
            return Some(Frame {
                at: [of(now.x, to_x - from_x, now.width), of(now.y, to_y - from_y, now.height)],
                size: if one { [None, None] } else { [sized(now.width), sized(now.height)] },
                moves: address.clone(),
                off: [0.0, 0.0],
                grows: address,
                flat: hand.selection.shapes.is_empty(),
            });
        }
        let parts = hand.layer()?.parts(hand.side);
        let shapes: Vec<usize> = parts
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| !matches!(shape, Shape::Component(part) if part.info.locked))
            .map(|(nth, _)| nth)
            .collect();
        if shapes.is_empty() {
            return None;
        }
        let mut measure = |address: &Value| -> Option<[Option<f64>; 4]> {
            let said = cx.query("selection.getInfo", &with(address, &json!({ "referencePoint": reference }))).ok()?;
            Some(["x", "y", "width", "height"].map(|key| said.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())))
        };
        let grows = hand.own(&json!({ "shapes": &shapes }));
        let [x, y, width, height] = measure(&grows)?;
        // A new size takes the anchors along by itself, a new place only those it is told of. They can widen the box that is
        // placed, but never by another distance while all of it moves.
        let anchors: Vec<&str> = parts.anchors.iter().filter(|a| !a.info.locked).map(|a| a.name.as_str()).collect();
        let moves = hand.own(&json!({ "shapes": &shapes, "anchors": anchors }));
        let [all_x, all_y, ..] = measure(&moves)?;
        let off = [(all_x, x), (all_y, y)].map(|(all, own)| all.zip(own).map_or(0.0, |(all, own)| all - own));
        Some(Frame { at: [x, y], size: [sized(width), sized(height)], moves, off, grows, flat: false })
    }
}

/// The block with the nine points, X and Y, W and H, of what is selected or of the whole drawing.
pub fn position(ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, nine: Nine) {
    let words = Env::of(ui).words::<ArrangeWords>();
    // Undo steps are English.
    let names = ArrangeWords::english();
    let rooms = panel::position(ui);
    let (chosen, locked) = {
        let kept = &cx.old_window().view.palette;
        let chosen = match nine {
            Nine::Place => Some(kept.reference_point.clone()),
            Nine::Origin => kept.transform.at_box_point().map(str::to_string),
        };
        (chosen, kept.size_locked)
    };
    let nth = BOX_POINTS.iter().position(|point| chosen.as_deref() == Some(*point));
    let reference = chosen.unwrap_or_else(|| "center".into());
    let name = match nine {
        Nine::Place => words.reference.as_str(),
        Nine::Origin => words.origin.as_str(),
    };
    let frame = hand.and_then(|hand| Frame::of(hand, cx, &reference));
    // With none marked they are the way back to the box, also where there is nothing to measure.
    let picked = panel::reference(ui, rooms.reference, name, nth, frame.is_none() && nth.is_some());
    let mut turned: Option<(&str, Turn<CommandRef>)> = None;
    for (axis, (rect, letter, name, key)) in [(rooms.x, "X", &words.x, "x"), (rooms.y, "Y", &words.y, "y")].into_iter().enumerate() {
        let now = frame.as_ref().and_then(|frame| frame.at.get(axis).copied().flatten());
        let turn = Number::new(name.as_str(), now).letter(letter).relative(words.moves_by.as_str()).off(frame.is_none()).show(ui, rect);
        if let (Some(turn), Some(frame)) = (turn, &frame) {
            let off = frame.off.get(axis).copied().unwrap_or(0.0);
            let command = |to: f64| {
                let extra = json!({ key: to + off, "referencePoint": reference });
                CommandRef::with_params("selection.setPosition", with(&frame.moves, &extra))
            };
            turned = Some((names.moved.as_str(), turn.map(command)));
        }
    }
    for (axis, (rect, letter, name, key)) in [(rooms.w, "W", &words.width, "width"), (rooms.h, "H", &words.height, "height")].into_iter().enumerate()
    {
        let now = frame.as_ref().and_then(|frame| frame.size.get(axis).copied().flatten());
        let least = if frame.as_ref().is_some_and(|frame| frame.flat) { 0.0 } else { 0.1 };
        let turn =
            Number::new(name.as_str(), now).letter(letter).relative(words.grows_by.as_str()).range(least..=LARGEST).off(now.is_none()).show(ui, rect);
        if let (Some(turn), Some(frame)) = (turn, &frame) {
            let command = |to: f64| {
                let extra = json!({ key: to, "lock": locked, "referencePoint": reference });
                CommandRef::with_params("selection.setBoxSize", with(&frame.grows, &extra))
            };
            turned = Some((names.resized.as_str(), turn.map(command)));
        }
    }
    let link = IconButton::new(if locked { Icon::Chain } else { Icon::Unchain }, words.keep.as_str()).on(locked).off(frame.is_none());
    let link = link.show(ui, rooms.link).clicked();
    if let Some((label, turn)) = turned {
        follow(cx, label, turn, |command| command);
    }
    if let Some(point) = picked.and_then(|nth| BOX_POINTS.get(nth).copied()) {
        match nine {
            Nine::Place => cx.run("infoBox.setReferencePoint", json!({ "point": point })),
            // A point placed with the Rotate or Scale tool goes, or the tools would keep turning about it.
            Nine::Origin => cx.run("transform.setOrigin", json!({ "mode": "box", "boxPoint": point, "point": null })),
        }
    }
    if link {
        cx.run("infoBox.setSizeLock", json!({ "locked": !locked }));
    }
}

/// Icons beside each other, each with its name and whether it is off; `None` is a thin line between two groups. They stand
/// from left to right in every language, since they name sides of the drawing. Gives the place of the one that was pressed.
pub fn icons(ui: &mut Ui, all: &[Option<(Icon, &str, bool)>]) -> Option<usize> {
    let side = part::icon();
    let row = ui.allocate_space(vec2(ui.available_width(), side)).1;
    let look = Look::of(ui);
    let wide: f32 = all.iter().map(|one| if one.is_some() { side + part::XS / 2.0 } else { 2.0 * part::XS }).sum();
    // All of them together begin where one begins to read.
    let mut left = Way::of(row).rect(Rect::from_min_size(pos2(row.left() - part::OUT, row.top()), vec2(wide, side))).left();
    let mut pressed = None;
    for (nth, one) in all.iter().enumerate() {
        let Some((icon, name, off)) = one else {
            ui.painter().vline(left + part::XS, row.shrink2(vec2(0.0, part::S)).y_range(), look.rule());
            left += 2.0 * part::XS;
            continue;
        };
        let at = Rect::from_min_size(pos2(left, row.top()), vec2(side, side));
        left = at.right() + part::XS / 2.0;
        if IconButton::new(*icon, name).off(*off).show(ui, at).clicked() {
            pressed = Some(nth);
        }
    }
    pressed
}

/// How many things Align and Distribute have to do with: every component, every shape of which a path is selected whole, with
/// what lies in it ([`moved_as_one`]), and the other nodes and handles one by one. Without a selection, everything that is
/// drawn.
pub fn things(hand: &Hand, to: To) -> usize {
    let Some(layer) = hand.layer() else { return 0 };
    let parts = layer.parts(hand.side);
    let selection = &hand.selection;
    let wholes = |picked: &BTreeSet<usize>, free: bool| {
        if picked.len() > MOST_GROUPED { picked.iter().map(|shape| BTreeSet::from([*shape])).collect() } else { moved_as_one(parts, picked, free) }
    };
    if !drawn(selection) {
        return wholes(&(0..parts.shapes.len()).collect(), false).len();
    }
    let mut nodes: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(shape, node) in &selection.points {
        if !selection.shapes.contains(&shape) {
            nodes.entry(shape).or_default().insert(node);
        }
    }
    let alone = nodes.len() == 1 && selection.shapes.is_empty();
    let mut picked: BTreeSet<usize> = selection.shapes.iter().copied().collect();
    let mut single = Vec::new();
    for (shape, nodes) in &nodes {
        let Some(path) = parts.path(*shape) else { continue };
        match in_path(path, nodes, alone) {
            Some(count) => single.push((*shape, count)),
            None => {
                picked.insert(*shape);
            }
        }
    }
    let wholes = wholes(&picked, to == To::Selection && single.is_empty());
    let moves_along = |shape: &usize| wholes.iter().any(|whole| whole.contains(shape));
    let single: usize = single.iter().filter(|(shape, _)| !moves_along(shape)).map(|(_, count)| count).sum();
    wholes.len().saturating_add(single)
}

/// [`things`] of the nodes `nodes` of `path`; `None` when they are the whole path. The two ends of a line that is selected
/// `alone` line up with each other.
fn in_path(path: &Path, nodes: &BTreeSet<usize>, alone: bool) -> Option<usize> {
    let on: BTreeSet<usize> = path.nodes.iter().enumerate().filter(|(_, node)| node.on_curve()).map(|(nth, _)| nth).collect();
    if on.is_subset(nodes) && !(alone && !path.closed && on.len() == 2) {
        return None;
    }
    // A handle goes with its node when that is selected too.
    let last = path.nodes.len().saturating_sub(1);
    let held = |nth: usize| on.contains(&nth) && nodes.contains(&nth);
    let free = |nth: &&usize| {
        let before = nth.checked_sub(1).unwrap_or(last);
        let after = if **nth >= last { 0 } else { **nth + 1 };
        on.contains(*nth) || !(held(before) || held(after))
    };
    Some(nodes.iter().filter(free).count())
}

/// The row of Align. A press brings the things to an edge or the middle of `to`.
pub fn align(ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, to: To) {
    let words = Env::of(ui).words::<ArrangeWords>();
    let least = if to == To::Selection { 2 } else { 1 };
    let off = hand.map_or(0, |hand| things(hand, to)) < least;
    let all = [
        Some((Icon::AlignLeft, &words.align_left, "transform.alignLeft")),
        Some((Icon::AlignAcross, &words.align_across, "transform.alignCenterHorizontal")),
        Some((Icon::AlignRight, &words.align_right, "transform.alignRight")),
        None,
        Some((Icon::AlignTop, &words.align_top, "transform.alignTop")),
        Some((Icon::AlignDown, &words.align_down, "transform.alignCenterVertical")),
        Some((Icon::AlignBottom, &words.align_bottom, "transform.alignBottom")),
    ];
    let pressed = icons(ui, &all.map(|one| one.map(|(icon, name, _)| (icon, name.as_str(), off))));
    let id = pressed.and_then(|nth| all.get(nth).copied().flatten()).map(|(.., id)| id);
    if let (Some(id), Some(hand)) = (id, hand) {
        let address = reach(hand, cx, false);
        cx.run(id, with(&address, &json!({ "to": to.name() })));
    }
}

/// The two buttons of Distribute. A press makes the distances between the things equal, or as large as `distance`.
pub fn distribute(ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, distance: Option<f64>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    let least = if distance.is_some() { 2 } else { 3 };
    let off = hand.map_or(0, |hand| things(hand, To::Selection)) < least;
    let all = [Some((Icon::DistributeH, words.distribute_across.as_str(), off)), Some((Icon::DistributeV, words.distribute_down.as_str(), off))];
    if let (Some(nth), Some(hand)) = (icons(ui, &all), hand) {
        let mut extra = json!({ "axis": if nth == 0 { "horizontal" } else { "vertical" } });
        if let (Some(distance), Some(extra)) = (distance, extra.as_object_mut()) {
            extra.insert("gap".into(), json!(distance));
        }
        let address = reach(hand, cx, false);
        cx.run("transform.distribute", with(&address, &extra));
    }
}

/// The closed paths that Pathfinder has to do with.
struct Closed {
    /// Those with something selected.
    chosen: Vec<usize>,
    /// Some path has something selected.
    any: bool,
    all: usize,
}

impl Closed {
    fn of(parts: LayerParts<'_>, selection: &Selection) -> Closed {
        let paths =
            || parts.shapes.iter().enumerate().filter_map(|(nth, shape)| if let Shape::Path(path) = shape { Some((nth, path)) } else { None });
        let held = |nth: usize| selection.shapes.contains(&nth) || selection.points.iter().any(|(shape, _)| *shape == nth);
        let fills = |path: &Path| path.closed && path.nodes.len() > 1;
        Closed {
            chosen: paths().filter(|(nth, path)| fills(path) && held(*nth)).map(|(nth, _)| nth).collect(),
            any: paths().any(|(nth, _)| held(nth)),
            all: paths().filter(|(_, path)| fills(path)).count(),
        }
    }

    /// Whether Unite has two paths to join.
    fn unites(&self) -> bool {
        if self.any { self.chosen.len() > 1 } else { self.all > 1 }
    }

    /// Whether the others have two paths: one that is selected is taken with those it lies over.
    fn cuts(&self) -> bool {
        self.all > 1 && !(self.any && self.chosen.is_empty())
    }

    /// What the command is told: `cuts` for one that sets paths against others.
    fn address(&self, cuts: bool) -> Value {
        if self.chosen.is_empty() {
            json!({})
        } else if cuts && self.chosen.len() > 1 {
            json!({ "shapes": self.chosen, "among": true })
        } else {
            json!({ "shapes": self.chosen })
        }
    }
}

/// The row of Pathfinder. With several paths selected only they take part, with one the paths it lies over as well, with
/// none all of them.
pub fn pathfinder(ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ArrangeWords>();
    let closed = hand.and_then(|hand| Some(Closed::of(hand.layer()?.parts(hand.side), &hand.selection)));
    let (unites, cuts) = closed.as_ref().map_or((false, false), |closed| (closed.unites(), closed.cuts()));
    let all = [
        (Icon::Unite, &words.unite, "transform.booleanUnion", unites),
        (Icon::Subtract, &words.subtract, "transform.booleanSubtract", cuts),
        (Icon::Intersect, &words.intersect, "transform.booleanIntersect", cuts),
        (Icon::Exclude, &words.exclude, "transform.booleanExclude", cuts),
    ];
    let pressed = icons(ui, &all.map(|(icon, name, _, on)| Some((icon, name.as_str(), !on))));
    let id = pressed.and_then(|nth| all.get(nth)).map(|(_, _, id, _)| *id);
    if let (Some(id), Some(hand), Some(closed)) = (id, hand, closed) {
        cx.run(id, hand.own(&closed.address(id != "transform.booleanUnion")));
    }
}

/// The paths with something selected; without a selection `None`, which means all of them.
pub fn paths(hand: &Hand) -> Option<Vec<usize>> {
    let parts = hand.layer()?.parts(hand.side);
    let touched: BTreeSet<usize> = hand.selection.points.iter().map(|(shape, _)| *shape).chain(hand.selection.shapes.iter().copied()).collect();
    let paths: Vec<usize> = touched.into_iter().filter(|nth| parts.path(*nth).is_some()).collect();
    Some(paths).filter(|paths| !paths.is_empty())
}
