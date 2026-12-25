//! The section Stroke of the forms of paths: how thick the line of a path is, on which side of the path it lies and how it
//! ends. What one seldom needs stands under Advanced.
//!
//! What a line *is* goes to all masters while Edit All Masters is on. Its thickness, its height and a place in percent are
//! the master's own: they are what makes a master bold. In a full-color layer the thickness and the place stand with the
//! color of the stroke.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_model::Shape;
use serde_json::{Value, json};

use super::hand::Hand;
use super::nodes::every;
use crate::app::models::palette::StrokeModel;
use crate::places::PlaceCx;
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, IconButton, List, Number, Section, Segment, Turn, follow, one, row, salted, segments, switch,
};
use crate::places::kit::{Icon, Way, way};
use crate::places::tokens::part;

craft::ui::words! {
    /// The words of a path that is drawn as a stroke.
    pub struct StrokeFormWords {
        stroke: "glyphcraftStrokeForm.stroke" = "Stroke";
        draw: "glyphcraftStrokeForm.draw" = "Draw as Stroke";
        remove: "glyphcraftStrokeForm.remove" = "Remove Stroke";
        thickness: "glyphcraftStrokeForm.thickness" = "Thickness";
        alignment: "glyphcraftStrokeForm.alignment" = "Alignment";
        left: "glyphcraftStrokeForm.left" = "Left";
        center: "glyphcraftStrokeForm.center" = "Center";
        right: "glyphcraftStrokeForm.right" = "Right";
        start: "glyphcraftStrokeForm.start" = "Start";
        end: "glyphcraftStrokeForm.end" = "End";
        butt: "glyphcraftStrokeForm.butt" = "Butt cap";
        round_cap: "glyphcraftStrokeForm.roundCap" = "Round cap";
        square: "glyphcraftStrokeForm.square" = "Square cap";
        outline: "glyphcraftStrokeForm.outline" = "Convert to Outline";
        advanced: "glyphcraftStrokeForm.advanced" = "Advanced";
        height: "glyphcraftStrokeForm.height" = "Height";
        /// Takes the height back to the thickness.
        same: "glyphcraftStrokeForm.same" = "Same as Thickness";
        place: "glyphcraftStrokeForm.place" = "Position";
        join: "glyphcraftStrokeForm.join" = "Join";
        miter: "glyphcraftStrokeForm.miter" = "Pointed";
        bevel: "glyphcraftStrokeForm.bevel" = "Beveled";
        round_join: "glyphcraftStrokeForm.roundJoin" = "Round";
        round_full: "glyphcraftStrokeForm.roundFull" = "Fully round";
        /// The two caps that have no picture, for each end.
        special_start: "glyphcraftStrokeForm.specialStart" = "Custom start";
        special_end: "glyphcraftStrokeForm.specialEnd" = "Custom end";
        inset: "glyphcraftStrokeForm.inset" = "Round, inside";
        level: "glyphcraftStrokeForm.level" = "Horizontal or vertical";
        /// Along which axis a level cap is cut.
        cut_along: "glyphcraftStrokeForm.cutAlong" = "Direction";
        automatic: "glyphcraftStrokeForm.automatic" = "Automatic";
        filled: "glyphcraftStrokeForm.filled" = "Filled";
        /// A step in the history.
        change: "glyphcraftStrokeForm.change" = "Change Stroke";
    }
}

/// A new stroke is this part of the em thick.
const LINE: f64 = 0.04;
/// The thinnest and the thickest stroke, in units.
const THICK: (f64, f64) = (0.1, 10_000.0);
/// The cap that is cut along an axis.
const LEVEL: &str = "axisAligned";

/// The paths that are selected, and what goes to them.
struct Lines<'a> {
    hand: &'a Hand,
    shapes: &'a [usize],
    label: &'a str,
}

impl Lines<'_> {
    /// `path.setStroke` with `extra` in the drawing that shows, and with Edit All Masters in every master that has these
    /// paths.
    fn set(&self, mut extra: Value) -> CommandRef {
        if let Some(extra) = extra.as_object_mut() {
            extra.insert("shapes".into(), json!(self.shapes));
        }
        let layers = self.hand.drawings(|layer| self.shapes.iter().all(|nth| matches!(layer.shapes.get(*nth), Some(Shape::Path(_)))));
        self.hand.each(self.label, &layers, "path.setStroke", &extra)
    }

    /// `path.setStroke` with the number `key` in the drawing that shows.
    fn number(&self, cx: &mut PlaceCx<'_>, key: &str, turn: Turn<f64>) {
        follow(cx, self.label, turn, |to| CommandRef::with_params("path.setStroke", self.hand.own(&json!({ "shapes": self.shapes, key: to }))));
    }
}

/// The section of the paths `shapes`. Without a stroke only its head shows, with the sign that makes one.
pub(super) fn show(ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>, shapes: &[usize]) {
    let words = Env::of(ui).words::<StrokeFormWords>();
    let stroke = StrokeModel::clone(&cx.old_window().models.palette.stroke);
    let colored = hand.layer().and_then(kinds::kind) == Some(ColorLayerKind::FullColor);
    if shapes.is_empty() || (colored && !stroke.stroked) {
        return;
    }
    let english = StrokeFormWords::english();
    let lines = Lines { hand, shapes, label: english.change.as_str() };
    let icon = if stroke.stroked {
        HeadIcon::new("remove", Icon::Trash, words.remove.as_str()).off(colored)
    } else {
        HeadIcon::new("draw", Icon::Plus, words.draw.as_str())
    };
    let section = Section::new("path.stroke", words.stroke.as_str()).empty(!stroke.stroked).icon(icon);
    let pressed = section.show(ui, cx, |ui, cx| plain(ui, cx, &lines, &stroke, colored, &words));
    match pressed {
        Some("draw") => {
            let width = (f64::from(hand.font().units_per_em) * LINE).round().max(1.0);
            cx.edit(lines.set(json!({ "width": width })));
        }
        Some("remove") => cx.edit(lines.set(json!({ "width": null }))),
        _ => {}
    }
    if stroke.stroked {
        let section = Section::new("path.stroke.advanced", words.advanced.as_str()).shut();
        section.show(ui, cx, |ui, cx| advanced(ui, cx, &lines, &stroke, colored, &words));
    }
}

/// Thickness, alignment, caps, and the button that makes an outline of it.
fn plain(ui: &mut Ui, cx: &mut PlaceCx<'_>, lines: &Lines<'_>, stroke: &StrokeModel, colored: bool, words: &StrokeFormWords) {
    let mut act: Option<CommandRef> = None;
    let rect = row(ui, words.thickness.as_str());
    let number = Number::new(words.thickness.as_str(), stroke.width).icon(Icon::StrokeWidth).range(THICK.0..=THICK.1).off(colored);
    if let Some(turn) = number.show(ui, rect) {
        lines.number(cx, "width", turn);
    }
    let rect = row(ui, words.alignment.as_str());
    let sides = [
        Segment::icon(-100_i32, Icon::StrokeLeft, words.left.as_str()).off(colored),
        Segment::icon(0, Icon::StrokeCenter, words.center.as_str()).off(colored),
        Segment::icon(100, Icon::StrokeRight, words.right.as_str()).off(colored),
    ];
    let now = stroke.position.and_then(|now| [-100, 0, 100].into_iter().find(|side| (f64::from(*side) - now).abs() < 1e-6));
    // The left and the right of the line, as they are drawn.
    if let Some(side) = way::as_it_is(|| segments(ui, rect, now, &sides)) {
        act = Some(lines.set(json!({ "position": side })));
    }
    if stroke.any_open {
        for (name, key, now) in [(&words.start, "capStart", &stroke.cap_start), (&words.end, "capEnd", &stroke.cap_end)] {
            let rect = row(ui, name.as_str());
            let caps = [
                Segment::icon("butt", Icon::CapButt, words.butt.as_str()),
                Segment::icon("round", Icon::CapRound, words.round_cap.as_str()),
                Segment::icon("square", Icon::CapSquare, words.square.as_str()),
            ];
            // Both rows have the same three.
            let cap = salted(ui, key, |ui| segments(ui, rect, now.as_deref(), &caps));
            if let Some(cap) = cap {
                act = Some(lines.set(json!({ key: cap })));
            }
        }
    }
    let rect = one(ui);
    if Button::new(words.outline.as_str()).show(ui, rect).clicked() {
        // Masters whose strokes became outlines and others whose didn't would no longer blend.
        let shapes = json!({ "shapes": lines.shapes });
        let hand = lines.hand;
        act = Some(if every(hand) {
            CommandRef::with_params("path.expandOutlineForAllMasters", json!({ "glyph": hand.glyph, "shapes": lines.shapes }))
        } else {
            CommandRef::with_params("path.expandOutline", hand.own(&shapes))
        });
    }
    if let Some(command) = act {
        cx.edit(command);
    }
}

/// Height, a place in percent, joins, the caps without a picture, and the fill.
fn advanced(ui: &mut Ui, cx: &mut PlaceCx<'_>, lines: &Lines<'_>, stroke: &StrokeModel, colored: bool, words: &StrokeFormWords) {
    let mut act: Option<CommandRef> = None;
    let rect = row(ui, words.height.as_str());
    let slot = Rect::from_center_size(pos2(rect.right() + part::OUT - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
    let field = Rect::from_min_max(rect.min, pos2(slot.left() - part::XS, rect.bottom()));
    let (field, slot) = (Way::of(rect).rect(field), Way::of(rect).rect(slot));
    let height = Number::new(words.height.as_str(), stroke.height.or(stroke.width)).range(THICK.0..=THICK.1);
    if let Some(turn) = height.show(ui, field) {
        lines.number(cx, "height", turn);
    }
    if IconButton::new(Icon::Reset, words.same.as_str()).off(stroke.height.is_none()).show(ui, slot).clicked() {
        act = Some(CommandRef::with_params("path.setStroke", lines.hand.own(&json!({ "shapes": lines.shapes, "height": null }))));
    }
    let rect = row(ui, words.place.as_str());
    let place = Number::new(words.place.as_str(), stroke.position).unit("%").range(-100.0..=100.0).off(colored);
    if let Some(turn) = place.show(ui, rect) {
        lines.number(cx, "position", turn);
    }
    let list = |ui: &mut Ui, name: &str, now: Option<&str>, all: &[(&str, &str)]| -> Option<String> {
        let rect = row(ui, name);
        let all: Vec<Choice<String>> = all.iter().map(|(value, words)| Choice::new((*value).to_string(), *words)).collect();
        List::new(name, now.map(str::to_string).as_ref(), &all).show(ui, rect)
    };
    let joins = [
        ("miter", words.miter.as_str()),
        ("bevel", words.bevel.as_str()),
        ("round", words.round_join.as_str()),
        ("roundFull", words.round_full.as_str()),
    ];
    if let Some(join) = list(ui, words.join.as_str(), stroke.join.as_deref(), &joins) {
        act = Some(lines.set(json!({ "join": join })));
    }
    if stroke.any_open {
        let caps = [("roundInset", words.inset.as_str()), (LEVEL, words.level.as_str())];
        for (name, key, now) in [(&words.special_start, "capStart", &stroke.cap_start), (&words.special_end, "capEnd", &stroke.cap_end)] {
            if let Some(cap) = list(ui, name.as_str(), now.as_deref(), &caps) {
                act = Some(lines.set(json!({ key: cap })));
            }
        }
        if [&stroke.cap_start, &stroke.cap_end].into_iter().any(|cap| cap.as_deref() == Some(LEVEL)) {
            let axes = [("auto", words.automatic.as_str()), ("x", "X"), ("y", "Y")];
            if let Some(axis) = list(ui, words.cut_along.as_str(), stroke.cap_axis.as_deref(), &axes) {
                act = Some(lines.set(json!({ "capAxis": axis })));
            }
        }
    }
    if stroke.any_closed
        && let Some(fill) = switch(ui, words.filled.as_str(), stroke.fill, false)
    {
        act = Some(lines.set(json!({ "fill": fill })));
    }
    if let Some(command) = act {
        cx.edit(command);
    }
}
