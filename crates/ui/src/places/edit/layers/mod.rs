//! The Layers panel of Edit: the held letter's drawings, what stands behind it only to look at, its color layers and
//! its shapes.
//!
//! | Module | Holds |
//! |---|---|
//! | [`own`] | the drawing, the sketch, saved versions, alternate and in-between drawings, shapes |
//! | [`behind`] | letters and pictures behind the drawing |
//! | [`color`] | color layers |
//! | [`rows`] | the rows of the lists |
//!
//! Nothing here depends on the tool that is on. [`show`] is the panel's content; [`Layers::behind`] and [`paint`] put
//! what stands behind under the drawing.

mod behind;
mod color;
mod own;
mod rows;

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::{Value, json};

pub use self::behind::{Thing, paint};
use super::Canvas;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset, kit};

craft::ui::words! {
    /// The words of the Layers panel of Edit.
    pub struct PaneWords {
        no_letter: "glyphcraftCanvasLayers.noLetter" = "Click a letter to see its layers";
        this_letter: "glyphcraftCanvasLayers.thisLetter" = "This letter";
        one_letter: "glyphcraftCanvasLayers.oneLetter" = "In an ordinary font everything in a drawing becomes one letter on export, whatever row it is on. The sketch and the versions are not exported.";
        drawing: "glyphcraftCanvasLayers.drawing" = "Drawing: {weight}";
        parts_only: "glyphcraftCanvasLayers.partsOnly" = "made of parts";
        empty: "glyphcraftCanvasLayers.empty" = "nothing drawn";
        no_drawing: "glyphcraftCanvasLayers.noDrawing" = "This letter has no drawing in {weight}.";
        calculated: "glyphcraftCanvasLayers.calculated" = "Nobody drew {weight}: it is calculated from the drawn weights.";
        add_between: "glyphcraftCanvasLayers.addBetween" = "Add an in-between drawing here";
        sketch: "glyphcraftCanvasLayers.sketch" = "Sketch behind it";
        sketch_note: "glyphcraftCanvasLayers.sketchNote" = "background";
        copy_to_sketch: "glyphcraftCanvasLayers.copyToSketch" = "Copy the drawing into the sketch";
        move_to_sketch: "glyphcraftCanvasLayers.moveToSketch" = "Move the selection into the sketch";
        move_back: "glyphcraftCanvasLayers.moveBack" = "Move the selection into the drawing";
        copy_back: "glyphcraftCanvasLayers.copyBack" = "Copy the sketch into the drawing";
        exchange: "glyphcraftCanvasLayers.exchange" = "Exchange sketch and drawing";
        empty_sketch: "glyphcraftCanvasLayers.emptySketch" = "Empty the sketch";
        versions: "glyphcraftCanvasLayers.versions" = "Saved versions";
        keep: "glyphcraftCanvasLayers.keep" = "Keep a version";
        version: "glyphcraftCanvasLayers.version" = "Version {number}";
        unnamed: "glyphcraftCanvasLayers.unnamed" = "Version without a name";
        all: "glyphcraftCanvasLayers.all" = "Show all {count}";
        fewer: "glyphcraftCanvasLayers.fewer" = "Show fewer";
        more_left: "glyphcraftCanvasLayers.moreLeft" = "{count} more are not listed";
        bring_back: "glyphcraftCanvasLayers.bringBack" = "Bring this version back";
        remove_version: "glyphcraftCanvasLayers.removeVersion" = "Delete this version";
        between: "glyphcraftCanvasLayers.between" = "In-between drawing (intermediate layer) at {where}";
        alternate: "glyphcraftCanvasLayers.alternate" = "Alternate drawing (alternate layer) for {where}";
        remove_drawing: "glyphcraftCanvasLayers.removeDrawing" = "Delete this drawing";
        shapes: "glyphcraftCanvasLayers.shapes" = "Shapes and parts";
        path: "glyphcraftCanvasLayers.path" = "Shape {number}, {count} points";
        part: "glyphcraftCanvasLayers.part" = "Part: {name}";
        image: "glyphcraftCanvasLayers.image" = "Image";
        foreign: "glyphcraftCanvasLayers.foreign" = "Shape {number}, kept as in the file";
        order_note: "glyphcraftCanvasLayers.orderNote" = "Drag to reorder. Weights blend shape by shape in this order.";
        every_weight: "glyphcraftCanvasLayers.everyWeight" = "Show every weight";
        behind: "glyphcraftCanvasLayers.behind" = "Behind it, only to look at";
        letters: "glyphcraftCanvasLayers.letters" = "Letters";
        type_letters: "glyphcraftCanvasLayers.typeLetters" = "Type letters or names";
        unknown: "glyphcraftCanvasLayers.unknown" = "This font has no {name}";
        full: "glyphcraftCanvasLayers.full" = "Take one out first";
        stays: "glyphcraftCanvasLayers.stays" = "{letter}, stays";
        follows: "glyphcraftCanvasLayers.follows" = "{what}, follows the letter";
        same: "glyphcraftCanvasLayers.same" = "Same letter";
        other_weights: "glyphcraftCanvasLayers.otherWeights" = "The other weights";
        saved: "glyphcraftCanvasLayers.saved" = "As last saved";
        from_font: "glyphcraftCanvasLayers.fromFont" = "Same letter in {font}";
        font_file: "glyphcraftCanvasLayers.fontFile" = "Font file to draw against";
        gone: "glyphcraftCanvasLayers.gone" = "no such letter";
        closed: "glyphcraftCanvasLayers.closed" = "font closed";
        unreadable: "glyphcraftCanvasLayers.unreadable" = "cannot be read";
        line_up: "glyphcraftCanvasLayers.lineUp" = "Lines up by";
        left: "glyphcraftCanvasLayers.left" = "Left side";
        stem: "glyphcraftCanvasLayers.stem" = "First stem";
        center: "glyphcraftCanvasLayers.center" = "Center";
        right: "glyphcraftCanvasLayers.right" = "Right side";
        take_out: "glyphcraftCanvasLayers.takeOut" = "Take out";
        draw_it: "glyphcraftCanvasLayers.drawIt" = "Draw this letter";
        other_letter: "glyphcraftCanvasLayers.otherLetter" = "Another letter from it";
        similar: "glyphcraftCanvasLayers.similar" = "Similar shapes";
        picture: "glyphcraftCanvasLayers.picture" = "Picture";
        picture_note: "glyphcraftCanvasLayers.pictureNote" = "saved in the font";
        picture_gone: "glyphcraftCanvasLayers.pictureGone" = "The picture's file is gone";
        choose_picture: "glyphcraftCanvasLayers.choosePicture" = "Choose a picture\u{2026}";
        move_picture: "glyphcraftCanvasLayers.movePicture" = "Move or resize it";
        trace: "glyphcraftCanvasLayers.trace" = "Trace it into outlines";
        remove_picture: "glyphcraftCanvasLayers.removePicture" = "Remove it";
        colors: "glyphcraftCanvasLayers.colors" = "Color layers";
        color_order: "glyphcraftCanvasLayers.colorOrder" = "The bottom row is painted first; rows above cover it.";
        color_layer: "glyphcraftCanvasLayers.colorLayer" = "Color {number}";
        text_color: "glyphcraftCanvasLayers.textColor" = "Text color";
        add_color: "glyphcraftCanvasLayers.addColor" = "Add a color layer";
        take_color: "glyphcraftCanvasLayers.takeColor" = "Take this color layer out";
    }
}

/// What the panel keeps: what stands behind, what is shown, and what it read of the font.
pub struct Layers {
    behind: behind::Behind,
    /// The sketch and the picture show.
    sketch: bool,
    picture: bool,
    /// The letter of the last pass.
    held: Arc<str>,
    own: own::Own,
    color: color::Color,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            behind: behind::Behind::default(),
            sketch: true,
            picture: true,
            held: Arc::default(),
            own: own::Own::default(),
            color: color::Color::default(),
        }
    }
}

impl Layers {
    /// What belongs to the letter one left goes.
    fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        if self.held == cx.focus.glyph {
            return;
        }
        let first = self.held.is_empty();
        self.held = Arc::clone(&cx.focus.glyph);
        self.behind.leave();
        self.own = own::Own::default();
        self.color = color::Color::default();
        if !first && cx.old_window().view.edit_background {
            cx.fire(CommandRef::with_params("path.editBackground", json!({ "on": false })));
        }
    }

    /// The outlines behind the held letter, for [`paint`].
    pub fn behind(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Vec<Thing> {
        self.follow(cx);
        self.behind.things(cx, look)
    }

    /// Whether the letter's picture is to be painted.
    pub fn picture_shows(&self) -> bool {
        self.picture
    }

    /// Whether the letter's sketch is to be painted.
    pub fn sketch_shows(&self) -> bool {
        self.sketch
    }

    pub fn save(&self) -> Value {
        json!({ "behind": self.behind.save() })
    }

    pub fn restore(&mut self, state: &Value) {
        if let Some(behind) = state.get("behind") {
            self.behind.restore(behind);
        }
    }

    fn ui(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        self.follow(cx);
        let words = Env::of(ui).words::<PaneWords>();
        if canvas.held().is_none_or(|(_, letter)| letter.name.is_empty()) || cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::M);
                note(ui, words.no_letter.as_str());
            });
            return;
        }
        egui::ScrollArea::vertical().id_salt(cx.slot.with("layers")).auto_shrink([false, false]).show(ui, |ui| {
            self.letter(ui, cx, &words);
            self.shapes(ui, cx, &words);
            self.colors(ui, cx, &words);
            self.behind_section(ui, cx, &words);
            ui.add_space(gap::XL);
        });
    }
}

/// The content of the panel.
pub fn show(ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let mut layers = std::mem::take(&mut canvas.layers);
    layers.ui(ui, canvas, cx);
    canvas.layers = layers;
}

/// A line of quiet words that wraps.
fn note(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let galley = ui.painter().layout(words.to_string(), font(size::SMALL), look.quiet, ui.available_width().max(1.0));
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, look.quiet);
}

/// A button on the full width with air above it.
fn wide(ui: &mut Ui, words: &str) -> bool {
    ui.add_space(gap::XS + 2.0);
    kit::button(ui, words, true, true).clicked()
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

/// Several commands as one undo step.
fn batch(cx: &mut PlaceCx<'_>, label: &str, mut steps: Vec<Value>) {
    match steps.len() {
        0 => {}
        1 => {
            if let Some(one) = steps.pop()
                && let Some(command) = one.get("command").and_then(Value::as_str)
            {
                cx.run(command, one.get("params").cloned().unwrap_or_default());
            }
        }
        _ => cx.run("command.batch", json!({ "label": label, "steps": steps })),
    }
}

#[cfg(test)]
mod tests;
