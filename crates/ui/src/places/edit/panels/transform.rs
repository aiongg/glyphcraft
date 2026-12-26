//! The panel Transform with its three tabs (cards T1 to T3): place, size and turns; order; one shape of several.
//!
//! Everything goes to what is selected, and without a selection to the whole drawing ([`arrange`]).

use std::collections::BTreeSet;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Response, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::transform::last_turn;
use glyphcraft_model::{LayerSide, Path, Shape};
use serde_json::{Value, json};

use super::super::Edit;
use super::super::frame::own_tabs;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::places::kit::panel::{
    Button, IconButton, MenuRow, Number, Reach, Section, Segment, Turn, body, buttons, one, pair, row, segments, tabs_over,
};
use crate::places::kit::{Icon, Way};
use crate::places::properties::arrange::{self, ArrangeWords, Nine, To, reach, with};
use crate::places::properties::hand::{Hand, batch, step};
use crate::places::tokens::part;
use crate::shell::dock::PanelId;
use crate::shell::every_master::EveryMasterWords;
use crate::shell::palette::TransformSettings;
use crate::shell::{every_master, every_weight};

pub const DEF: PanelDef =
    PanelDef::new("edit.transform", |w| &w.edit_transform, |w| &w.edit_transform_for, "transform", Stands::Dock, Body::Own(show))
        .replaces(&[PanelId::Transformations, PanelId::FitCurve])
        .menu(rows, picked)
        .tabs(head);

craft::ui::words! {
    /// The words of the panel Transform.
    pub struct TransformPanelWords {
        /// The tabs.
        transform: "glyphcraftTransformPanel.transform" = "Transform";
        align: "glyphcraftTransformPanel.align" = "Align";
        pathfinder: "glyphcraftTransformPanel.pathfinder" = "Pathfinder";
        rotate: "glyphcraftTransformPanel.rotate" = "Rotate";
        scale: "glyphcraftTransformPanel.scale" = "Scale";
        slant: "glyphcraftTransformPanel.slant" = "Slant";
        reflect: "glyphcraftTransformPanel.reflect" = "Reflect";
        angle: "glyphcraftTransformPanel.angle" = "Angle";
        rotate_left: "glyphcraftTransformPanel.rotateLeft" = "Rotate Counterclockwise";
        rotate_right: "glyphcraftTransformPanel.rotateRight" = "Rotate Clockwise";
        scale_down: "glyphcraftTransformPanel.scaleDown" = "Scale Down";
        scale_up: "glyphcraftTransformPanel.scaleUp" = "Scale Up";
        slant_left: "glyphcraftTransformPanel.slantLeft" = "Slant Left";
        slant_right: "glyphcraftTransformPanel.slantRight" = "Slant Right";
        flip_across: "glyphcraftTransformPanel.flipAcross" = "Flip Horizontal";
        flip_down: "glyphcraftTransformPanel.flipDown" = "Flip Vertical";
        /// Rows of the menu.
        again: "glyphcraftTransformPanel.again" = "Transform Again";
        each: "glyphcraftTransformPanel.each" = "Transform Each…";
        reset_values: "glyphcraftTransformPanel.resetValues" = "Reset Values";
        distance: "glyphcraftTransformPanel.distance" = "Distance";
        reset: "glyphcraftTransformPanel.reset" = "Reset";
        align_to: "glyphcraftTransformPanel.alignTo" = "Align to";
        selection: "glyphcraftTransformPanel.selection" = "Selection";
        glyph: "glyphcraftTransformPanel.glyph" = "Glyph";
        heights: "glyphcraftTransformPanel.heights" = "Heights";
        to_extremes: "glyphcraftTransformPanel.toExtremes" = "Align Nodes to Extremes";
        match_sizes: "glyphcraftTransformPanel.matchSizes" = "Match Sizes";
        width: "glyphcraftTransformPanel.width" = "Width";
        height: "glyphcraftTransformPanel.height" = "Height";
        combine: "glyphcraftTransformPanel.combine" = "Combine";
        remove_overlap: "glyphcraftTransformPanel.removeOverlap" = "Remove Overlap";
        offset: "glyphcraftTransformPanel.offset" = "Offset";
        offset_path: "glyphcraftTransformPanel.offsetPath" = "Offset Path";
        clean_up: "glyphcraftTransformPanel.cleanUp" = "Clean Up";
        extremes: "glyphcraftTransformPanel.extremes" = "Add Extremes";
        simplify_path: "glyphcraftTransformPanel.simplifyPath" = "Simplify Path…";
        harmonize: "glyphcraftTransformPanel.harmonize" = "Harmonize Curves";
        correct: "glyphcraftTransformPanel.correct" = "Correct Path Direction";
        quadratic: "glyphcraftTransformPanel.quadratic" = "Convert to Quadratic";
        cubic: "glyphcraftTransformPanel.cubic" = "Convert to Cubic";
        reverse: "glyphcraftTransformPanel.reverse" = "Reverse Path Direction";
        join: "glyphcraftTransformPanel.join" = "Join Paths";
    }
}

/// The common values of the three fields.
const ANGLES: [f64; 5] = [15.0, 30.0, 45.0, 90.0, 180.0];
const SCALES: [f64; 5] = [1.0, 5.0, 10.0, 25.0, 50.0];
const SLANTS: [f64; 5] = [6.0, 8.0, 10.0, 12.0, 15.0];
/// The largest distance and the largest offset, in units.
const FAR: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Transform,
    Align,
    Pathfinder,
}

const TABS: [Tab; 3] = [Tab::Transform, Tab::Align, Tab::Pathfinder];

/// What the panel keeps from pass to pass.
#[derive(Debug)]
pub struct State {
    tab: Tab,
    to: To,
    /// The distance Distribute gives; without one it makes the distances equal.
    distance: Option<f64>,
    offset: f64,
    /// What the menu can do with what is selected.
    can: Can,
}

impl Default for State {
    fn default() -> State {
        State { tab: Tab::default(), to: To::default(), distance: None, offset: 20.0, can: Can::default() }
    }
}

/// What there is for the rows of the menu.
#[derive(Clone, Copy, Debug, Default)]
struct Can {
    /// Something is drawn.
    turn: bool,
    /// Something was turned before.
    again: bool,
    paths: bool,
    /// Two open ends are selected.
    join: bool,
    /// There is a smooth node between two curves among what is selected.
    smooth: bool,
}

impl Can {
    fn of(hand: Option<&Hand>, session: &Session) -> Can {
        let Some(hand) = hand else { return Can::default() };
        let turn = arrange::things(hand, To::Selection) > 0;
        Can {
            turn,
            again: turn && last_turn(session).is_some(),
            paths: !paths(hand).is_empty(),
            join: two_ends(hand),
            smooth: nodes_to_align(hand).is_some(),
        }
    }
}

/// The paths that are selected, else all.
fn paths(hand: &Hand) -> Vec<usize> {
    arrange::paths(hand).unwrap_or_else(|| {
        let Some(layer) = hand.layer() else { return Vec::new() };
        let all = layer.parts(hand.side).shapes.iter().enumerate();
        all.filter(|(_, shape)| matches!(shape, Shape::Path(_))).map(|(nth, _)| nth).collect()
    })
}

/// Whether the two nodes that are selected, and nothing else, are ends of open paths.
fn two_ends(hand: &Hand) -> bool {
    let is_end = |path: &Path, node: usize| {
        let on = |nth: Option<usize>| nth == Some(node);
        !path.closed && (on(path.nodes.iter().position(|n| n.on_curve())) || on(path.nodes.iter().rposition(|n| n.on_curve())))
    };
    let selection = &hand.selection;
    selection.points.len() == 2
        && selection.shapes.is_empty()
        && selection.points.iter().all(|(shape, node)| hand.path(*shape).is_some_and(|path| is_end(path, *node)))
}

/// The three tabs.
fn head(edit: &mut Edit, ui: &mut Ui) {
    let state = &mut edit.panels.transform;
    let words = Env::of(ui).words::<TransformPanelWords>();
    let names = [words.transform.as_str(), words.align.as_str(), words.pathfinder.as_str()];
    let front = TABS.iter().position(|tab| *tab == state.tab).unwrap_or(0);
    let id = ui.scope_id().with("transform.tabs");
    if let Some(tab) = tabs_over(ui, id, &names, front).and_then(|nth| TABS.get(nth).copied()) {
        state.tab = tab;
    }
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let sent = cx.old_window().sent.len();
    show_tab(edit, ui, cx);
    every_weight::on_its_own(cx.old_window(), sent);
}

fn show_tab(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    if own_tabs(DEF.id, cx.old_window()).is_none() {
        head(edit, ui);
    }
    let hand = Hand::of(Some(&edit.canvas), cx);
    let hand = hand.as_ref();
    let state = &mut edit.panels.transform;
    state.can = Can::of(hand, &cx.old_window().session);
    let words = Env::of(ui).words::<TransformPanelWords>();
    match state.tab {
        Tab::Transform => body(ui, "transform.transform", |ui| state.turns(ui, hand, cx, &words)),
        Tab::Align => body(ui, "transform.align", |ui| state.order(ui, hand, cx, &words)),
        Tab::Pathfinder => body(ui, "transform.pathfinder", |ui| state.shapes(ui, hand, cx, &words)),
    }
}

/// A row with words, a field, and two icons at the end. Gives the turn of the field and the place of the icon that was
/// pressed, with the masters it was pressed for (`only` as in [`IconButton::reach`]). Icons that name `sides` of the drawing
/// stand in the same order in every language: the left one at the left.
fn turn_row(
    ui: &mut Ui,
    words: &str,
    field: Option<Number<'_>>,
    icons: [(Icon, &str); 2],
    sides: bool,
    off: bool,
    only: Option<&str>,
) -> (Option<Turn<f64>>, Option<(usize, Reach)>) {
    let rect = row(ui, words);
    let side = part::icon();
    let high = vec2(side, side);
    let second = Rect::from_center_size(pos2(rect.right() + part::OUT - side / 2.0, rect.center().y), high);
    let first = second.translate(vec2(-side - part::XS, 0.0));
    let room = Rect::from_min_max(rect.min, pos2((first.left() - part::M).max(rect.left()), rect.bottom()));
    let way = Way::of(rect);
    let turn = field.and_then(|field| field.show(ui, way.rect(room)));
    let ends = [first, second].map(|at| way.rect(at));
    let [first, second] = if sides && way.turns() { [way.rect(second), way.rect(first)] } else { ends };
    let mut pressed = None;
    for (nth, (at, (icon, name))) in [first, second].into_iter().zip(icons).enumerate() {
        if let Some(reach) = IconButton::new(icon, name).off(off).reach(ui, at, only) {
            pressed = Some((nth, reach));
        }
    }
    (turn, pressed)
}

/// The value a field stands at after `turn`, once it is let go: while it is dragged the field shows it itself.
fn settled(turn: Option<Turn<f64>>) -> Option<f64> {
    match turn {
        Some(Turn::Done(to) | Turn::Put(to)) => Some(to),
        _ => None,
    }
}

/// The flip `id` of the corners that are selected on a path: they flip where they stand.
fn corners(cx: &mut PlaceCx<'_>, id: &str) -> Option<CommandRef> {
    let corners = cx.old_window().models.palette.transform.corners.clone();
    corners.filter(|_| id.starts_with("transform.mirror")).map(|corners| CommandRef::with_params(id, corners.with(json!({}))))
}

/// The turn `id` with `extra` of what `hand` has selected, about the transformation origin, which the nine points of the panel choose.
fn turned(hand: &Hand, cx: &mut PlaceCx<'_>, id: &str, extra: &Value) -> CommandRef {
    if let Some(flip) = corners(cx, id) {
        return flip;
    }
    let origin = cx.old_window().view.palette.transform.origin_param();
    let address = with(&reach(hand, cx, true), extra);
    CommandRef::with_params(id, with(&address, &json!({ "origin": origin })))
}

impl State {
    /// The panel shows its first tab next.
    pub fn begin_at_front(&mut self) {
        self.tab = Tab::default();
    }

    /// The tab Transform.
    fn turns(&mut self, ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, words: &TransformPanelWords) {
        ui.add_space(part::L);
        Section::bare(ui, "transform.place", |ui| arrange::position(ui, hand, cx, Nine::Origin));
        Section::line(ui);
        let kept = cx.old_window().view.palette.transform.clone();
        let (rotate, slant, scale) = (kept.rotate_angle, kept.slant_angle, kept.scale_percent().0 - 100.0);
        let off = !self.can.turn;
        let mut set: Option<Value> = None;
        let mut act: Option<(&'static str, Value, Reach)> = None;
        let only = every_master::at_hand(cx.old_window())
            .map(|(_, name)| craft::i18n::fmt(Env::of(ui).words::<EveryMasterWords>().only_in.as_str(), &[("master", name.as_str())]));
        // Only a turn by a quarter or a half goes to every master.
        let turns = only.as_deref().filter(|_| every_master::offered("transform.rotateClockwise", &json!({ "angle": rotate })));
        Section::bare(ui, "transform.turns", |ui| {
            // Two of the fields are called Angle.
            ui.push_id("rotate", |ui| {
                let field = Number::new(words.angle.as_str(), Some(rotate)).icon(Icon::Angle).unit("°").common(&ANGLES).range(0.0..=360.0);
                let icons = [(Icon::RotateCcw, words.rotate_left.as_str()), (Icon::RotateCw, words.rotate_right.as_str())];
                let (turn, pressed) = turn_row(ui, words.rotate.as_str(), Some(field), icons, true, off, turns);
                set = settled(turn).map(|to| json!({ "rotate": to })).or(set.take());
                let ids = ["transform.rotateCounterclockwise", "transform.rotateClockwise"];
                act = pressed.and_then(|(nth, reach)| Some((*ids.get(nth)?, json!({ "angle": rotate }), reach))).or(act.take());
            });
            let field = Number::new(words.scale.as_str(), Some(scale)).icon(Icon::Scale).unit("%").common(&SCALES).range(0.1..=1_000.0);
            let icons = [(Icon::ScaleDown, words.scale_down.as_str()), (Icon::ScaleUp, words.scale_up.as_str())];
            let (turn, pressed) = turn_row(ui, words.scale.as_str(), Some(field), icons, false, off, None);
            set = settled(turn).map(|to| json!({ "scaleX": 100.0 + to, "scaleY": 100.0 + to })).or(set.take());
            // Down takes back what up did.
            let ids = ["transform.reverseScale", "transform.scale"];
            act = pressed.and_then(|(nth, reach)| Some((*ids.get(nth)?, json!({ "x": 100.0 + scale, "y": 100.0 + scale }), reach))).or(act.take());
            ui.push_id("slant", |ui| {
                let field = Number::new(words.angle.as_str(), Some(slant)).icon(Icon::Slant).unit("°").common(&SLANTS).range(0.0..=89.0);
                let icons = [(Icon::SlantLeft, words.slant_left.as_str()), (Icon::SlantRight, words.slant_right.as_str())];
                let (turn, pressed) = turn_row(ui, words.slant.as_str(), Some(field), icons, true, off, None);
                set = settled(turn).map(|to| json!({ "slant": to })).or(set.take());
                let ids = ["transform.slantLeft", "transform.slantRight"];
                act = pressed.and_then(|(nth, reach)| Some((*ids.get(nth)?, json!({ "angle": slant }), reach))).or(act.take());
            });
            let icons = [(Icon::MirrorAcross, words.flip_across.as_str()), (Icon::MirrorDown, words.flip_down.as_str())];
            let (_, pressed) = turn_row(ui, words.reflect.as_str(), None, icons, true, off, only.as_deref());
            let ids = ["transform.mirrorHorizontal", "transform.mirrorVertical"];
            act = pressed.and_then(|(nth, reach)| Some((*ids.get(nth)?, json!({}), reach))).or(act.take());
        });
        if let Some(values) = set {
            cx.run("transform.setSettings", values);
        }
        if let (Some((id, extra, reach)), Some(hand)) = (act, hand) {
            // Transform Again does it for the same masters.
            let extra = if reach == Reach::Only { with(&extra, &json!({ "matchLayers": false })) } else { extra };
            let command = every_master::reaching(turned(hand, cx, id, &extra), reach);
            cx.edit(command);
        }
    }

    /// The tab Align.
    fn order(&mut self, ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, words: &TransformPanelWords) {
        let shared = Env::of(ui).words::<ArrangeWords>();
        let to = self.to;
        Section::new("transform.align", shared.align.as_str()).show(ui, cx, |ui, cx| arrange::align(ui, hand, cx, to));
        Section::new("transform.distribute", shared.distribute.as_str()).show(ui, cx, |ui, cx| {
            arrange::distribute(ui, hand, cx, self.distance);
            let ([field, _], slot) = pair(ui);
            let number = Number::new(words.distance.as_str(), self.distance).icon(Icon::Across).range(-FAR..=FAR);
            if let Some(to) = settled(number.show(ui, field)) {
                self.distance = Some(to);
            }
            if IconButton::new(Icon::Reset, words.reset.as_str()).off(self.distance.is_none()).show(ui, slot).clicked() {
                self.distance = None;
            }
        });
        Section::new("transform.alignTo", words.align_to.as_str()).show(ui, cx, |ui, _| {
            let rect = one(ui);
            let all = [
                Segment::words(To::Selection, words.selection.as_str()),
                Segment::words(To::Glyph, words.glyph.as_str()),
                Segment::words(To::Heights, words.heights.as_str()),
            ];
            if let Some(to) = segments(ui, rect, Some(self.to), &all) {
                self.to = to;
            }
        });
    }

    /// The tab Pathfinder.
    fn shapes(&mut self, ui: &mut Ui, hand: Option<&Hand>, cx: &mut PlaceCx<'_>, words: &TransformPanelWords) {
        let off = !self.can.paths;
        // The address of the paths that are selected; without one that of the drawing.
        let chosen = hand.map(|hand| match arrange::paths(hand) {
            Some(paths) => hand.own(&json!({ "shapes": paths })),
            None => hand.own(&json!({})),
        });
        Section::new("transform.combine", words.combine.as_str()).show(ui, cx, |ui, cx| {
            arrange::pathfinder(ui, hand, cx);
            let rect = one(ui);
            if Button::new(words.remove_overlap.as_str()).key("Ctrl Shift O").off(off).show(ui, rect).clicked()
                && let Some(chosen) = &chosen
            {
                cx.run("path.removeOverlap", chosen.clone());
            }
        });
        Section::new("transform.offset", words.offset.as_str()).show(ui, cx, |ui, cx| {
            let ([field, button], _) = pair(ui);
            let number = Number::new(words.offset.as_str(), Some(self.offset)).icon(Icon::StrokeWidth).range(-FAR..=FAR);
            if let Some(to) = settled(number.show(ui, field)) {
                self.offset = to;
            }
            // The command has no word for the background.
            let off = off || self.offset == 0.0 || hand.is_none_or(|hand| hand.side == LayerSide::Background);
            if Button::new(words.offset_path.as_str()).off(off).show(ui, button).clicked()
                && let (Some(chosen), Some(hand)) = (&chosen, hand)
            {
                // Without the switch each master may get the nodes its own shape needs.
                cx.run("filter.offsetCurve", with(chosen, &json!({ "horizontal": self.offset, "keepCompatible": hand.all_masters })));
            }
        });
        Section::new("transform.cleanUp", words.clean_up.as_str()).show(ui, cx, |ui, cx| {
            let simplify = Button::new(words.simplify_path.as_str()).off(off);
            let (extremes, opener) = beside(ui, Button::new(words.extremes.as_str()).off(off), simplify);
            let rest = [Button::new(words.harmonize.as_str()).off(off), Button::new(words.correct.as_str()).key("Ctrl Shift R").off(off)];
            let rest = buttons(ui, &rest);
            let (Some(chosen), Some(hand)) = (&chosen, hand) else { return };
            if extremes.clicked() {
                cx.run("path.addExtremes", chosen.clone());
            }
            if opener.clicked() {
                cx.run("dialog.open", json!({ "command": "path.simplify", "params": chosen }));
            }
            match rest {
                Some(0) => {
                    if let Some(address) = smooth_nodes(hand) {
                        cx.run("path.harmonizeNodes", address);
                    }
                }
                Some(1) => cx.run("path.correctPathDirection", hand.own(&json!({}))),
                _ => {}
            }
        });
    }
}

/// The address of the smooth nodes of the paths that are selected; without one that of the drawing, whose smooth nodes the
/// command finds itself. `None` when those paths have no smooth node.
fn smooth_nodes(hand: &Hand) -> Option<Value> {
    let Some(paths) = arrange::paths(hand) else { return Some(hand.own(&json!({}))) };
    let nodes = |shape: usize| {
        let path = hand.path(shape).into_iter();
        path.flat_map(move |path| path.nodes.iter().enumerate().filter(|(_, node)| node.smooth).map(move |(nth, _)| [shape, nth]))
    };
    let points: Vec<[usize; 2]> = paths.into_iter().flat_map(nodes).collect();
    (!points.is_empty()).then(|| hand.own(&json!({ "points": points })))
}

/// The address of the smooth nodes between two curves among the nodes and on the paths that are selected; without either
/// that of the drawing. `None` where there is no such node.
fn nodes_to_align(hand: &Hand) -> Option<Value> {
    let layer = hand.layer()?.parts(hand.side);
    let smooth = |path: &Path, node: usize| path.nodes.get(node).is_some_and(|node| node.smooth) && path.joint(node).is_some();
    if arrange::paths(hand).is_none() {
        let any = layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if (0..path.nodes.len()).any(|nth| smooth(path, nth))));
        return any.then(|| hand.own(&json!({})));
    }
    let selection = &hand.selection;
    let whole = selection.shapes.iter().filter_map(|shape| Some((*shape, hand.path(*shape)?)));
    let mut points: BTreeSet<(usize, usize)> = whole.flat_map(|(shape, path)| (0..path.nodes.len()).map(move |nth| (shape, nth))).collect();
    points.extend(selection.points.iter().copied());
    points.retain(|(shape, node)| hand.path(*shape).is_some_and(|path| smooth(path, *node)));
    (!points.is_empty()).then(|| hand.own(&json!({ "points": points })))
}

/// Two buttons side by side over the whole width, or one under the other where their words need it.
fn beside(ui: &mut Ui, first: Button<'_>, second: Button<'_>) -> (Response, Response) {
    let rect = one(ui);
    let (wide, room) = (first.width(ui), rect.width() - part::S);
    let more = room - wide - second.width(ui);
    if more < 0.0 {
        let first = first.show(ui, rect);
        let rect = one(ui);
        return (first, second.show(ui, rect));
    }
    let split = rect.left() + wide + more / 2.0;
    let left = Rect::from_min_max(rect.min, pos2(split, rect.bottom()));
    let right = Rect::from_min_max(pos2(split + part::S, rect.top()), rect.max);
    let way = Way::of(rect);
    (first.show(ui, way.rect(left)), second.show(ui, way.rect(right)))
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<TransformPanelWords>();
    let State { tab, can, .. } = &edit.panels.transform;
    let row = |id: &'static str, name: &str, on: bool| MenuRow::new(id, name).off(!on);
    match tab {
        Tab::Transform => vec![
            row("again", words.again.as_str(), can.again),
            row("each", words.each.as_str(), can.turn),
            row("reset", words.reset_values.as_str(), true),
        ],
        Tab::Align => vec![
            row("extremes", words.to_extremes.as_str(), can.smooth),
            MenuRow::Line,
            MenuRow::Head(words.match_sizes.as_str().to_string()),
            row("width", words.width.as_str(), can.paths),
            row("height", words.height.as_str(), can.paths),
        ],
        Tab::Pathfinder => vec![
            row("quadratic", words.quadratic.as_str(), can.paths),
            row("cubic", words.cubic.as_str(), can.paths),
            MenuRow::Line,
            row("reverse", words.reverse.as_str(), can.paths),
            row("join", words.join.as_str(), can.join),
        ],
    }
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let sent = cx.old_window().sent.len();
    picked_row(edit, id, cx);
    every_weight::on_its_own(cx.old_window(), sent);
}

fn picked_row(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    if id == "reset" {
        let usual = TransformSettings::default();
        let [x, y] = usual.scale;
        return cx.run("transform.setSettings", json!({ "scaleX": x, "scaleY": y, "rotate": usual.rotate_angle, "slant": usual.slant_angle }));
    }
    let Some(hand) = Hand::of(Some(&edit.canvas), cx) else { return };
    let every = hand.all_masters && hand.side == LayerSide::Foreground && hand.layer().is_some_and(|layer| layer.is_master_layer());
    match id {
        "again" => {
            if let Some((id, told)) = last_turn(&cx.old_window().session) {
                let command = corners(cx, id).unwrap_or_else(|| CommandRef::with_params(id, with(&reach(&hand, cx, true), &Value::Object(told))));
                cx.edit(command);
            }
        }
        "each" => {
            let address = reach(&hand, cx, false);
            cx.run("dialog.open", json!({ "command": "transform.each", "params": address }));
        }
        "extremes" => {
            if let Some(address) = nodes_to_align(&hand) {
                cx.run("path.alignNodesToExtremes", address);
            }
        }
        "width" | "height" => cx.run("path.scaleToSameSize", hand.own(&json!({ "shapes": paths(&hand), "dimension": id }))),
        "quadratic" | "cubic" => {
            let command = if id == "quadratic" { "path.convertToQuadratic" } else { "path.convertToCubic" };
            if every {
                // Converted together the masters keep the same nodes. A batch names its glyph itself.
                let whole = json!({ "glyph": hand.glyph, "allMasters": true });
                let names = TransformPanelWords::english();
                let label = if id == "quadratic" { &names.quadratic } else { &names.cubic };
                cx.edit(batch(label.as_str(), vec![step(command, whole)]));
            } else {
                cx.run(command, hand.own(&json!({})));
            }
        }
        "reverse" => cx.run("path.reverseContours", hand.own(&json!({ "shapes": paths(&hand) }))),
        "join" => {
            let command = if every { "path.connectNodesInAllMasters" } else { "path.connectNodes" };
            cx.run(command, hand.own(&json!({ "points": hand.selection.points })));
        }
        _ => {}
    }
}
