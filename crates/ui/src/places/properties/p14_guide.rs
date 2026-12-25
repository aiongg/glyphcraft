//! A guide (card P14, [`Thing::Guide`](super::Thing::Guide)): its place, its angle, its name, whether it shows in this glyph
//! or in all, and whether it measures.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::model::guide_data::MAX_MAGNETISM;
use serde_json::{Value, json};

use super::Of;
use super::hand::Hand;
use crate::app::models::guide_box::GuideBox;
use crate::dialogs::guide_scope;
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, IconButton, Kind, List, Number, Section, Segment, Text, follow, one, pair, row, segments, switch, what,
};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of a guide.
    pub struct GuideWords {
        guide: "glyphcraftGuideForm.guide" = "Guide";
        guides: "glyphcraftGuideForm.guides" = "Guides";
        delete: "glyphcraftGuideForm.delete" = "Delete Guide";
        x: "glyphcraftGuideForm.x" = "Horizontal position";
        y: "glyphcraftGuideForm.y" = "Vertical position";
        lock: "glyphcraftGuideForm.lock" = "Lock guide";
        angle: "glyphcraftGuideForm.angle" = "Angle";
        turn: "glyphcraftGuideForm.turn" = "Rotate 90°";
        name: "glyphcraftGuideForm.name" = "Name";
        none: "glyphcraftGuideForm.none" = "None";
        show_in: "glyphcraftGuideForm.showIn" = "Show in";
        this_glyph: "glyphcraftGuideForm.thisGlyph" = "This glyph";
        all_glyphs: "glyphcraftGuideForm.allGlyphs" = "All glyphs";
        measures: "glyphcraftGuideForm.measures" = "Show measurements";
        advanced: "glyphcraftGuideForm.advanced" = "Advanced";
        lock_angle: "glyphcraftGuideForm.lockAngle" = "Lock angle";
        measured_from: "glyphcraftGuideForm.measuredFrom" = "Measured from";
        left: "glyphcraftGuideForm.left" = "Left sidebearing";
        right: "glyphcraftGuideForm.right" = "Right sidebearing";
        both: "glyphcraftGuideForm.both" = "Both sidebearings";
        magnetism: "glyphcraftGuideForm.magnetism" = "Magnetism";
        /// The glyphs a guide for all of them shows in.
        choose: "glyphcraftGuideForm.choose" = "Choose Glyphs…";
        /// The steps in the history.
        moved: "glyphcraftGuideForm.moved" = "Move Guide";
        turned: "glyphcraftGuideForm.turned" = "Rotate Guide";
        pulls: "glyphcraftGuideForm.pulls" = "Change Guide Magnetism";
    }
}

/// Longest name, in characters.
const NAME: usize = 256;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

/// `id` with `values` on the guide.
fn set(guide: &GuideBox, id: &str, values: Value) -> CommandRef {
    CommandRef::with_params(id, guide.target.with(values))
}

/// `id` on the guide, for a command that takes a list of guides.
fn list(guide: &GuideBox, id: &str) -> CommandRef {
    let mut params = guide.target.with(json!({}));
    if let Some(params) = params.as_object_mut() {
        let one = params.remove("guide");
        params.insert("guides".into(), json!([one]));
    }
    CommandRef::with_params(id, params)
}

/// An angle as the form writes it: from −180 to 180 degrees.
fn shown(angle: f64) -> f64 {
    let angle = angle.rem_euclid(360.0);
    if angle > 180.0 { angle - 360.0 } else { angle }
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let words = Env::of(ui).words::<GuideWords>();
        let words: &GuideWords = &words;
        let guide = cx.old_window().models.palette.info_box.guide.clone();
        let locked = guide.as_ref().is_some_and(|guide| guide.locked);
        let many = hand.selection.guides.len();
        let (title, count) = if many > 1 { (&words.guides, cx.app.tongue.count(many)) } else { (&words.guide, String::new()) };
        let delete = HeadIcon::new("delete", Icon::Trash, words.delete.as_str()).key("Delete").off(locked);
        if what(ui, Kind::Icon(Icon::Guide), title.as_str(), &count, vec![delete]).is_some() {
            let all: Vec<Value> = hand.selection.guides.iter().map(|g| json!({ "scope": g.scope.as_str(), "index": g.index })).collect();
            cx.run("guide.remove", hand.own(&json!({ "guides": all })));
        }
        let Some(guide) = &guide else { return };
        Section::bare(ui, "guide.place", |ui| place(ui, cx, guide, words));
        Section::line(ui);
        Section::bare(ui, "guide.kind", |ui| kind(ui, cx, guide, words));
        Section::new("guide.advanced", words.advanced.as_str()).shut().show(ui, cx, |ui, cx| advanced(ui, cx, guide, words));
    }
}

fn place(ui: &mut Ui, cx: &mut PlaceCx<'_>, guide: &GuideBox, words: &GuideWords) {
    let ([x, y], slot) = pair(ui);
    for (rect, letter, name, key, now) in [(x, "X", &words.x, "x", guide.x), (y, "Y", &words.y, "y", guide.y)] {
        if let Some(turn) = Number::new(name.as_str(), Some(now)).letter(letter).off(guide.locked).show(ui, rect) {
            follow(cx, GuideWords::english().moved.as_str(), turn, |v| set(guide, "guide.setProperties", json!({ key: v })));
        }
    }
    let icon = if guide.locked { Icon::Lock } else { Icon::Unlocked };
    if IconButton::new(icon, words.lock.as_str()).on(guide.locked).show(ui, slot).clicked() {
        cx.edit(list(guide, if guide.locked { "guide.unlock" } else { "guide.lock" }));
    }
    let ([angle, _], slot) = pair(ui);
    let off = guide.locked || guide.angle_locked;
    let field = Number::new(words.angle.as_str(), Some(shown(guide.angle))).icon(Icon::Angle).unit("°").common(&[0.0, 45.0, 90.0, -45.0]);
    if let Some(turn) = field.off(off).show(ui, angle) {
        follow(cx, GuideWords::english().turned.as_str(), turn, |v| set(guide, "guide.setProperties", json!({ "angle": v })));
    }
    if IconButton::new(Icon::RotateCw, words.turn.as_str()).off(off).show(ui, slot).clicked() {
        // Angles run counterclockwise.
        cx.edit(set(guide, "guide.setProperties", json!({ "angle": (guide.angle - 90.0).rem_euclid(360.0) })));
    }
}

fn kind(ui: &mut Ui, cx: &mut PlaceCx<'_>, guide: &GuideBox, words: &GuideWords) {
    let room = row(ui, words.name.as_str());
    let field = Text::new(words.name.as_str(), Some(&guide.name)).placeholder(words.none.as_str()).off(guide.locked);
    if let Some(name) = field.show(ui, room) {
        let name: String = name.trim().chars().take(NAME).collect();
        cx.edit(set(guide, "guide.setProperties", json!({ "name": name })));
    }
    let room = row(ui, words.show_in.as_str());
    let whose =
        [Segment::words(false, words.this_glyph.as_str()).off(guide.locked), Segment::words(true, words.all_glyphs.as_str()).off(guide.locked)];
    if let Some(every) = segments(ui, room, Some(guide.global), &whose) {
        cx.edit(list(guide, if every { "guide.makeGlobal" } else { "guide.makeLocal" }));
    }
    if let Some(on) = switch(ui, words.measures.as_str(), Some(guide.measurement), guide.locked) {
        cx.edit(set(guide, "guide.setProperties", json!({ "measurement": on })));
    }
}

fn advanced(ui: &mut Ui, cx: &mut PlaceCx<'_>, guide: &GuideBox, words: &GuideWords) {
    let sides = [("left", &words.left), ("right", &words.right), ("both", &words.both)];
    let sides = sides.map(|(side, name)| Choice::new(side.to_string(), name.as_str()));
    let room = row(ui, words.measured_from.as_str());
    if let Some(side) = List::new(words.measured_from.as_str(), Some(&guide.relative_to), &sides).off(guide.locked).show(ui, room) {
        cx.edit(set(guide, "guide.setProperties", json!({ "relativeTo": side })));
    }
    let room = row(ui, words.magnetism.as_str());
    let field = Number::new(words.magnetism.as_str(), Some(guide.magnetism)).range(0.0..=MAX_MAGNETISM).off(guide.locked);
    if let Some(turn) = field.show(ui, room) {
        follow(cx, GuideWords::english().pulls.as_str(), turn, |v| set(guide, "guide.setAppearance", json!({ "magnetism": v })));
    }
    if let Some(on) = switch(ui, words.lock_angle.as_str(), Some(guide.angle_locked), guide.locked) {
        cx.edit(set(guide, "guide.setProperties", json!({ "angleLocked": on })));
    }
    if guide.global {
        let room = one(ui);
        if Button::new(words.choose.as_str()).off(guide.locked).show(ui, room).clicked() {
            let given = guide.target.with(json!({ "filter": guide.filter }));
            cx.run("dialog.open", json!({ "dialog": guide_scope::DIALOG, "params": given }));
        }
    }
}
