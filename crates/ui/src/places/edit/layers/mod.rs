//! The Layers panel of Edit: the held letter's drawings, what stands behind it only to look at, its color layers and
//! its shapes.
//!
//! | Module | Holds |
//! |---|---|
//! | [`own`] | the drawing, the sketch, saved versions, alternate and in-between drawings, shapes |
//! | [`behind`] | letters and pictures behind the drawing |
//! | [`color`] | the list of color layers; the colors themselves are in `edit/color` |
//! | [`rows`] | the rows of the lists |
//! | [`take`] | taking a version back: the whole letter, or the chosen points |
//! | [`special`] | adding alternate and in-between drawings, where they apply, the menu of a row |
//!
//! Nothing here depends on the tool that is on. [`show`] is the panel's content; [`Layers::behind`] and [`paint`] put
//! what stands behind under the drawing.

pub(super) mod behind;
mod color;
mod own;
mod rows;
mod special;
mod take;

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Shape, Ui, pos2, vec2};
use serde_json::{Value, json};

pub use self::behind::{Thing, paint};
pub use self::special::TAG;
use super::Canvas;
use super::color::Colors;
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};
use crate::places::properties::Thing as Chosen;
use crate::places::tokens::{Look, font, gap, size};

craft::ui::words! {
    /// The words of the Layers panel of Edit.
    pub struct PaneWords {
        this_letter: "glyphcraftCanvasLayers.thisLetter" = "This glyph";
        drawing: "glyphcraftCanvasLayers.drawing" = "Drawing: {weight}";
        parts_only: "glyphcraftCanvasLayers.partsOnly" = "made of components";
        empty: "glyphcraftCanvasLayers.empty" = "nothing drawn";
        no_drawing: "glyphcraftCanvasLayers.noDrawing" = "No drawing: {weight}";
        calculated: "glyphcraftCanvasLayers.calculated" = "Calculated from these weights";
        add_between: "glyphcraftCanvasLayers.addBetween" = "Add in-between";
        add_alternate: "glyphcraftCanvasLayers.addAlternate" = "Add alternate";
        sketch: "glyphcraftCanvasLayers.sketch" = "Background";
        copy_to_sketch: "glyphcraftCanvasLayers.copyToSketch" = "Copy to background";
        move_to_sketch: "glyphcraftCanvasLayers.moveToSketch" = "Move to background";
        move_back: "glyphcraftCanvasLayers.moveBack" = "Move to drawing";
        copy_back: "glyphcraftCanvasLayers.copyBack" = "Copy to drawing";
        exchange: "glyphcraftCanvasLayers.exchange" = "Swap with background";
        empty_sketch: "glyphcraftCanvasLayers.emptySketch" = "Empty background";
        versions: "glyphcraftCanvasLayers.versions" = "Saved versions";
        keep: "glyphcraftCanvasLayers.keep" = "Keep version";
        version: "glyphcraftCanvasLayers.version" = "Version {number}";
        unnamed: "glyphcraftCanvasLayers.unnamed" = "No name";
        all: "glyphcraftCanvasLayers.all" = "All {count}";
        fewer: "glyphcraftCanvasLayers.fewer" = "Fewer";
        /// Takes the whole letter from a version, in every weight.
        use_letter: "glyphcraftCanvasLayers.useLetter" = "Use for the glyph";
        /// Takes only the chosen points from a version.
        use_points: "glyphcraftCanvasLayers.usePoints" = "Use for {count} nodes";
        use_point: "glyphcraftCanvasLayers.usePoint" = "Use for 1 node";
        /// Puts a version on the canvas, to look at it or to draw in it, and goes back from there.
        open_version: "glyphcraftCanvasLayers.openVersion" = "Open version";
        back_to_drawing: "glyphcraftCanvasLayers.backToDrawing" = "Back to drawing";
        /// At the end of the row of a version that is on the canvas.
        opened: "glyphcraftCanvasLayers.opened" = "open";
        between: "glyphcraftCanvasLayers.between" = "In-between: {where}";
        alternate: "glyphcraftCanvasLayers.alternate" = "Alternate: {where}";
        from: "glyphcraftCanvasLayers.from" = "From";
        to: "glyphcraftCanvasLayers.to" = "To";
        from_on: "glyphcraftCanvasLayers.fromOn" = "From: {axis}";
        to_on: "glyphcraftCanvasLayers.toOn" = "To: {axis}";
        place_on: "glyphcraftCanvasLayers.placeOn" = "Place: {axis}";
        no_number: "glyphcraftCanvasLayers.noNumber" = "Not a number: {text}";
        reversed: "glyphcraftCanvasLayers.reversed" = "From is above To";
        outside: "glyphcraftCanvasLayers.outside" = "Outside {ends}";
        /// The menu of a right click on a drawing.
        row_menu: "glyphcraftCanvasLayers.rowMenu" = "Drawing";
        rename: "glyphcraftCanvasLayers.rename" = "Rename";
        copy_to: "glyphcraftCanvasLayers.copyTo" = "Copy to";
        to_drawing: "glyphcraftCanvasLayers.toDrawing" = "Drawing";
        turn_into: "glyphcraftCanvasLayers.turnInto" = "Turn into";
        to_alternate: "glyphcraftCanvasLayers.toAlternate" = "Alternate";
        to_between: "glyphcraftCanvasLayers.toBetween" = "In-between";
        to_version: "glyphcraftCanvasLayers.toVersion" = "Version";
        delete: "glyphcraftCanvasLayers.delete" = "Delete";
        remove_drawing: "glyphcraftCanvasLayers.removeDrawing" = "Delete drawing";
        shapes: "glyphcraftCanvasLayers.shapes" = "Shapes and components";
        path: "glyphcraftCanvasLayers.path" = "Shape {number}";
        /// Beside a shape.
        points: "glyphcraftCanvasLayers.points" = "{count} nodes";
        point: "glyphcraftCanvasLayers.point" = "1 node";
        part: "glyphcraftCanvasLayers.part" = "Component: {name}";
        image: "glyphcraftCanvasLayers.image" = "Image";
        every_weight: "glyphcraftCanvasLayers.everyWeight" = "Every weight";
        behind: "glyphcraftCanvasLayers.behind" = "Behind";
        type_letters: "glyphcraftCanvasLayers.typeLetters" = "Add glyphs";
        unknown: "glyphcraftCanvasLayers.unknown" = "Not in font: {name}";
        full: "glyphcraftCanvasLayers.full" = "Take one out first";
        same: "glyphcraftCanvasLayers.same" = "Same glyph";
        other_weights: "glyphcraftCanvasLayers.otherWeights" = "Other weights";
        saved: "glyphcraftCanvasLayers.saved" = "Last saved";
        /// In its place for a font whose file is only read, such as a compiled one.
        as_opened: "glyphcraftCanvasLayers.asOpened" = "As opened";
        from_font: "glyphcraftCanvasLayers.fromFont" = "From {font}";
        font_file: "glyphcraftCanvasLayers.fontFile" = "Font file";
        gone: "glyphcraftCanvasLayers.gone" = "no such glyph";
        closed: "glyphcraftCanvasLayers.closed" = "font closed";
        unreadable: "glyphcraftCanvasLayers.unreadable" = "cannot be read";
        line_up: "glyphcraftCanvasLayers.lineUp" = "Align";
        left: "glyphcraftCanvasLayers.left" = "Left side";
        stem: "glyphcraftCanvasLayers.stem" = "First stem";
        center: "glyphcraftCanvasLayers.center" = "Center";
        right: "glyphcraftCanvasLayers.right" = "Right side";
        take_out: "glyphcraftCanvasLayers.takeOut" = "Take out";
        draw_it: "glyphcraftCanvasLayers.drawIt" = "Draw this glyph";
        other_letter: "glyphcraftCanvasLayers.otherLetter" = "Another glyph";
        similar: "glyphcraftCanvasLayers.similar" = "Similar shapes";
        picture: "glyphcraftCanvasLayers.picture" = "Picture";
        picture_note: "glyphcraftCanvasLayers.pictureNote" = "in font";
        picture_gone: "glyphcraftCanvasLayers.pictureGone" = "File missing";
        choose_picture: "glyphcraftCanvasLayers.choosePicture" = "Choose picture\u{2026}";
        move_picture: "glyphcraftCanvasLayers.movePicture" = "Move or resize";
        trace: "glyphcraftCanvasLayers.trace" = "Trace to outlines";
        remove_picture: "glyphcraftCanvasLayers.removePicture" = "Remove picture";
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
    /// A drawing that was just made and is to be shown.
    new: Option<special::New>,
    /// The row whose values Properties shows: a picture, a glyph or a style of the background, a color layer. `None` for a
    /// drawing and for what lies in it, which Properties reads from the selection on the canvas.
    pub selected: Option<Chosen>,
    /// What is kept about colors.
    pub color: Colors,
    /// What Edit painted in this pass that stands under the drawing.
    pub below: Vec<Shape>,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            behind: behind::Behind::default(),
            sketch: true,
            picture: true,
            held: Arc::default(),
            own: own::Own::default(),
            new: None,
            selected: None,
            color: Colors::default(),
            below: Vec::new(),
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
        (self.new, self.selected) = (None, None);
        if !first && cx.old_window().view.edit_background {
            cx.fire(CommandRef::with_params("path.editBackground", json!({ "on": false })));
        }
    }

    /// Once at the beginning of a pass of Edit, whether the panel is open or not.
    pub fn pass(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.follow(cx);
        if self.new.is_some()
            && let Some(glyph) = cx.view.doc.font.glyph(&cx.focus.glyph).cloned()
        {
            self.show_new(ui, cx, &glyph);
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
            return;
        }
        egui::ScrollArea::vertical().id_salt(cx.slot.with("layers")).auto_shrink([false, false]).show(ui, |ui| {
            let room = ui.available_rect_before_wrap();
            let reaches = special::reaches(&cx.view.doc.font);
            self.letter(ui, cx, &reaches, &words);
            self.new_layer(ui, room, cx, &reaches, &words);
            self.colors(ui, cx);
            self.versions(ui, cx, &words);
            // Over the shapes, which can be many.
            self.behind_section(ui, cx, &words);
            self.shapes(ui, cx, &words);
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

/// A button on the full width: an icon and up to three words.
pub(super) fn wide(ui: &mut Ui, icon: Icon, words: &str) -> bool {
    wide_if(ui, icon, words, true)
}

/// [`wide`], gray and without a use while not `enabled`.
pub(super) fn wide_if(ui: &mut Ui, icon: Icon, words: &str, enabled: bool) -> bool {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("layers do", words)), words, enabled);
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let icon = kit::mark(ui, pos2(rect.left() + gap::XS, rect.center().y), icon, "", if enabled { look.icon } else { look.quiet });
    let from = pos2(icon.right() + gap::S, rect.center().y);
    kit::lay_line(ui, from, words, font(size::TEXT), if enabled { look.text } else { look.quiet }, rect.right() - from.x);
    enabled && response.clicked()
}

pub(super) fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

/// Several commands as one undo step.
pub(super) fn batch(cx: &mut PlaceCx<'_>, label: &str, steps: Vec<Value>) {
    if let Some(command) = joined(label, steps) {
        cx.edit(command);
    }
}

/// The command that runs `steps` as one undo step: the only one itself, or a batch.
pub(super) fn joined(label: &str, steps: Vec<Value>) -> Option<CommandRef> {
    match steps.as_slice() {
        [] => None,
        [one] => {
            let command = one.get("command").and_then(Value::as_str)?;
            Some(CommandRef::with_params(command, one.get("params").cloned().unwrap_or_default()))
        }
        _ => Some(CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))),
    }
}

#[cfg(test)]
mod tests;
