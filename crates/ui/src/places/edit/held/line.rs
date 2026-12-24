//! A path drawn as a line: how thick and how high it is, on which side of the path it lies, and how it turns and ends.
//!
//! On a full-color layer the width and the place stand with the color of the stroke (`edit/color/fill.rs`).

use craft::ui::runtime::commands::CommandRef;
use egui::Ui;
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_model::{Shape, node_width};
use serde_json::{Value, json};

use super::point::Points;
use super::{Held, Here, MIXED, choice, number_row, paths, row};
use crate::app::Msg;
use crate::app::models::palette::StrokeModel;
use crate::places::PlaceCx;
use crate::places::edit::drawing::pane::{LINE, back_to_paper, one_weight, value, wide};
use crate::places::kit::{self, number};
use crate::places::tokens::gap;

/// The end that is cut along an axis.
const LEVEL: &str = "axisAligned";

/// Where a line lies along its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lies {
    Left,
    Center,
    Right,
    Between,
}

impl Lies {
    fn of(percent: f64) -> Lies {
        let at = |lies: &Lies| lies.percent().is_some_and(|p| (p - percent).abs() < 1e-6);
        [Lies::Left, Lies::Center, Lies::Right].into_iter().find(at).unwrap_or(Lies::Between)
    }

    fn percent(self) -> Option<f64> {
        match self {
            Lies::Left => Some(-100.0),
            Lies::Center => Some(0.0),
            Lies::Right => Some(100.0),
            Lies::Between => None,
        }
    }
}

impl Held {
    /// The held paths as lines, as holes in the letter, and as outlines.
    pub(super) fn line(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
        let stroke = StrokeModel::clone(&cx.old_window().models.palette.stroke);
        let Some(targets) = &stroke.targets else { return };
        let listed = targets.with(json!({}));
        let shapes: Vec<usize> = listed
            .get("shapes")
            .and_then(Value::as_array)
            .map(|all| all.iter().filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok())).collect())
            .unwrap_or_default();
        if shapes.is_empty() {
            return;
        }
        let (words, draw) = (here.words, here.draw);
        let layers = here.drawings(|layer| paths(layer, &shapes));
        // What the line is goes to every weight, its numbers stay in this one.
        let every = |id: &str, mut extra: Value| -> CommandRef {
            if let Some(extra) = extra.as_object_mut() {
                extra.insert("shapes".into(), json!(shapes));
            }
            here.each(draw.lines.as_str(), &layers, id, &extra)
        };
        let set = |extra: Value| every("path.setStroke", extra);
        let own = |extra: Value| if let Msg::Run(command) = targets.run("path.setStroke", extra) { Some(command) } else { None };
        let colored = kinds::kind(here.layer) == Some(ColorLayerKind::FullColor);
        let parts = here.layer.parts(here.side);
        let masked = shapes.iter().all(|i| matches!(parts.shapes.get(*i), Some(Shape::Path(p)) if p.info.attrs.mask.is_some()));
        let mut act: Option<CommandRef> = None;
        cx.section(ui, "lines", draw.lines.as_str(), None, false, |ui, cx| {
            if stroke.stroked {
                one_weight(ui, cx, "path.setStroke", |w| &w.numbers_alone);
                if !colored && let Some(width) = number_row(ui, cx, draw.thickness.as_str(), stroke.width, "", here) {
                    if width > 0.0 {
                        act = own(json!({ "width": width }));
                    } else {
                        cx.say(draw.no_number.as_str());
                    }
                }
                if let Some(height) = height(ui, cx, here, &stroke) {
                    act = own(json!({ "height": height }));
                }
                if !colored {
                    act = self.place(ui, cx, here, &stroke, &set, &own).or(act.take());
                }
                let joins = [("miter", &words.miter), ("bevel", &words.bevel), ("round", &words.round_join), ("roundFull", &words.round_full)];
                let joins = joins.map(|(join, words)| (join.to_string(), words.as_str().to_string())).to_vec();
                if let Some(join) = choice(ui, words.join.as_str(), stroke.join.as_ref(), joins) {
                    act = Some(set(json!({ "join": join })));
                }
                if stroke.any_open {
                    act = ends(ui, here, &stroke, &set).or(act.take());
                }
                if stroke.any_closed && kit::switch(ui, words.filled.as_str(), stroke.fill == Some(true)) {
                    act = Some(set(json!({ "fill": stroke.fill != Some(true) })));
                }
                widths(ui, cx, here, points);
                if wide(ui, draw.to_outline.as_str()) {
                    act = Some(if here.every() {
                        CommandRef::with_params("path.expandOutlineForAllMasters", json!({ "glyph": here.glyph.name, "shapes": shapes }))
                    } else {
                        every("path.expandOutline", json!({}))
                    });
                }
                if !colored && wide(ui, draw.no_line.as_str()) {
                    act = Some(set(json!({ "width": null })));
                }
            } else if !colored && wide(ui, draw.as_line.as_str()) {
                let width = (cx.view.em() * LINE).round().max(1.0);
                act = Some(set(json!({ "width": width })));
            }
            ui.add_space(gap::XS);
            if kit::switch_told(ui, draw.cut_out.as_str(), draw.cut_out_tip.as_str(), masked) {
                act = Some(every("path.setMask", json!({ "mask": !masked })));
            }
            if wide(ui, draw.make_part.as_str()) {
                act = Some(CommandRef::with_params("glyph.componentFromSelection", here.own(&json!({ "shapes": shapes }))));
            }
        });
        if let Some(command) = act {
            cx.edit(command);
        }
    }

    /// On which side of the path the line lies: left, center or right, or a number between them.
    fn place(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        here: &Here<'_>,
        stroke: &StrokeModel,
        set: &dyn Fn(Value) -> CommandRef,
        own: &dyn Fn(Value) -> Option<CommandRef>,
    ) -> Option<CommandRef> {
        let words = here.words;
        let mut act = None;
        let now = stroke.position.map(Lies::of);
        let sides = [(Lies::Left, &words.left), (Lies::Center, &words.center), (Lies::Right, &words.right), (Lies::Between, &words.other)];
        let sides = sides.map(|(lies, words)| (lies, words.as_str().to_string())).to_vec();
        if let Some(lies) = choice(ui, words.place.as_str(), now.as_ref(), sides) {
            self.percent = lies == Lies::Between;
            act = lies.percent().map(|percent| set(json!({ "position": percent })));
        }
        if (self.percent || now == Some(Lies::Between))
            && let Some(percent) = number_row(ui, cx, words.place_percent.as_str(), stroke.position, "", here)
        {
            act = own(json!({ "position": percent.clamp(-100.0, 100.0) }));
        }
        act
    }
}

/// The height of the line: empty, it is as high as it is thick. Returns what was entered, `null` for an emptied field.
fn height(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, stroke: &StrokeModel) -> Option<Value> {
    let name = here.words.height.as_str();
    let room = row(ui, name);
    let now = stroke.height.map(number).unwrap_or_default();
    let as_thick = stroke.width.map_or_else(|| MIXED.to_string(), number);
    let typed = kit::typed_number(ui, room, cx.slot.with(("held", "line height")), name, &now, &as_thick, false);
    back_to_paper(ui, cx, &typed);
    let text = typed.entered?;
    if text.trim().is_empty() {
        return Some(Value::Null);
    }
    let height = value(&text).filter(|h| *h > 0.0);
    if height.is_none() {
        cx.say(here.draw.no_number.as_str());
    }
    height.map(|h| json!(h))
}

/// How the line begins and ends, each for itself, and along which axis a level end is cut.
fn ends(ui: &mut Ui, here: &Here<'_>, stroke: &StrokeModel, set: &dyn Fn(Value) -> CommandRef) -> Option<CommandRef> {
    let (words, draw) = (here.words, here.draw);
    let mut act = None;
    let kinds = [
        ("butt", &draw.end_flat),
        ("round", &draw.end_round),
        ("square", &draw.end_square),
        ("roundInset", &words.round_inset),
        (LEVEL, &words.straight_cut),
    ];
    let kinds = kinds.map(|(end, words)| (end.to_string(), words.as_str().to_string())).to_vec();
    for (key, name, now) in [("capStart", &words.line_start, &stroke.cap_start), ("capEnd", &words.line_end, &stroke.cap_end)] {
        if let Some(end) = choice(ui, name.as_str(), now.as_ref(), kinds.clone()) {
            act = Some(set(json!({ key: end })));
        }
    }
    if [&stroke.cap_start, &stroke.cap_end].into_iter().any(|end| end.as_deref() == Some(LEVEL)) {
        let axes = vec![("auto".to_string(), words.automatic.as_str().to_string()), ("x".into(), "X".into()), ("y".into(), "Y".into())];
        if let Some(axis) = choice(ui, words.cut_along.as_str(), stroke.cap_axis.as_ref(), axes) {
            act = Some(set(json!({ "capAxis": axis })));
        }
    }
    act
}

/// How far the line reaches to both sides of the one held point.
fn widths(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
    let [(shape, at)] = points.on.as_slice() else { return };
    let Some(path) = here.path(*shape) else { return };
    let Some((node, (width, place))) = path.nodes.get(*at).zip(node_width::path_stroke(path)) else { return };
    let [left, right] = node_width::resolved(node, width, place);
    for (name, key, now) in [(&here.words.left_width, "left", left), (&here.words.right_width, "right", right)] {
        if let Some(to) = number_row(ui, cx, name.as_str(), Some(now), "", here) {
            if node_width::valid_side(to) {
                cx.run("path.setNodeWidths", here.own(&json!({ "points": [[shape, at]], key: to })));
            } else {
                cx.say(here.draw.no_number.as_str());
            }
        }
    }
    if node_width::get(node).is_some() && wide(ui, here.words.even_width.as_str()) {
        cx.run("path.setNodeWidths", here.own(&json!({ "points": [[shape, at]], "clear": true })));
    }
}
