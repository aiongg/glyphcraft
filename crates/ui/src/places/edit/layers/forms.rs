//! The values in Properties of a row of Layers: the picture (P15), a glyph or a style behind (P16) and a color layer
//! (P17). Those of a range or intermediate drawing (L5) are in [`super::special`].

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::color::layers::ColorLayerKind;
use glyphcraft_window::edit::Crop;
use serde_json::{Value, json};

use super::behind::{self, Edge, Source};
use super::fills::{Fills, Way};
use super::{Layers, PaneWords, StepWords, batch, shown, step};
use crate::canvas::color::swatch;
use crate::canvas::images::DEFAULT_ALPHA;
use crate::places::PlaceCx;
use crate::places::edit::color::{Here, Paint, gaps};
use crate::places::edit::drawing::crop::frame_of;
use crate::places::kit::panel::{self, Button, Choice, HeadIcon, IconButton, Kind, List, Number, Section, Segment, Slider, Text, Turn, follow, what};
use crate::places::kit::{Icon, way};
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// The words of the values in Properties of a row of Layers.
    pub struct FormWords {
        picture: "glyphcraftLayerForms.picture" = "Picture";
        across: "glyphcraftLayerForms.across" = "Horizontal position";
        down: "glyphcraftLayerForms.down" = "Vertical position";
        unlock_picture: "glyphcraftLayerForms.unlockPicture" = "Unlock Picture";
        lock_picture: "glyphcraftLayerForms.lockPicture" = "Lock Picture";
        scale: "glyphcraftLayerForms.scale" = "Scale";
        rotation: "glyphcraftLayerForms.rotation" = "Rotation";
        opacity: "glyphcraftLayerForms.opacity" = "Opacity";
        /// The section of the settings for a trace.
        trace: "glyphcraftLayerForms.traceSection" = "Trace";
        trace_image: "glyphcraftLayerForms.traceImage" = "Trace Picture";
        /// How dark a point of the picture must be to count as ink.
        threshold: "glyphcraftLayerForms.threshold" = "Threshold";
        smoothness: "glyphcraftLayerForms.smoothness" = "Smoothness";
        /// Why there is no outline to add.
        not_found: "glyphcraftLayerForms.pictureNotFound" = "Picture not found";
        nothing_dark: "glyphcraftLayerForms.nothingDark" = "Nothing dark enough";
        too_detailed: "glyphcraftLayerForms.tooDetailed" = "Picture too detailed";
        crop: "glyphcraftLayerForms.crop" = "Crop Picture";
        replace: "glyphcraftLayerForms.replace" = "Replace Picture\u{2026}";
        edit_glyph: "glyphcraftLayerForms.editGlyph" = "Edit Glyph";
        background: "glyphcraftLayerForms.background" = "Background";
        glyph: "glyphcraftLayerForms.glyph" = "Glyph";
        style: "glyphcraftLayerForms.style" = "Instance";
        /// The row for the style one draws in, in the list of the styles.
        current: "glyphcraftLayerForms.current" = "Current Instance";
        align: "glyphcraftLayerForms.align" = "Align";
        align_left: "glyphcraftLayerForms.alignLeft" = "Align left sides";
        align_centers: "glyphcraftLayerForms.alignCenters" = "Align centers";
        align_right: "glyphcraftLayerForms.alignRight" = "Align right sides";
        offset: "glyphcraftLayerForms.offset" = "Offset";
        appearance: "glyphcraftLayerForms.appearance" = "Appearance";
        draw_as: "glyphcraftLayerForms.drawAs" = "Draw as";
        outline: "glyphcraftLayerForms.outline" = "Outline";
        color: "glyphcraftLayerForms.color" = "Color";
        blue: "glyphcraftLayerForms.blue" = "Blue";
        violet: "glyphcraftLayerForms.violet" = "Violet";
        green: "glyphcraftLayerForms.green" = "Green";
        red: "glyphcraftLayerForms.red" = "Red";
        edit_palettes: "glyphcraftLayerForms.editPalettes" = "Edit Palettes\u{2026}";
        color_layer: "glyphcraftLayerForms.colorLayer" = "Color layer";
        fill: "glyphcraftLayerForms.fill" = "Fill";
        solid: "glyphcraftLayerForms.solid" = "Solid";
        linear: "glyphcraftLayerForms.linear" = "Linear";
        radial: "glyphcraftLayerForms.radial" = "Radial";
        /// A color of the palette by its place.
        palette_color: template "glyphcraftLayerForms.paletteColor" = "Color {number}";
        angle: "glyphcraftLayerForms.angle" = "Angle";
        add_color: "glyphcraftLayerForms.addColor" = "Add Color";
        reset: "glyphcraftLayerForms.reset" = "Reset";
        stroke: "glyphcraftLayerForms.stroke" = "Stroke";
        thickness: "glyphcraftLayerForms.thickness" = "Thickness";
    }
}

/// What stands for the style one draws in among the names of the styles.
const CURRENT: &str = "Current Style";
/// Most swatches of a palette shown.
const SWATCHES: usize = 32;
/// The thickest stroke a path takes (the limit of the command).
const THICKEST: f64 = 10_000.0;

impl Layers {
    /// Card P15.
    ///
    /// Returns the frame that Crop Picture begins with, when it is pressed.
    pub(crate) fn picture_form(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) -> Option<Crop> {
        let words = Env::of(ui).words::<FormWords>();
        let steps = StepWords::english();
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.glyph);
        let glyph = font.glyph(&held)?;
        let layer = shown(&font, cx, glyph)?;
        what(ui, Kind::Icon(Icon::Picture), words.picture.as_str(), "", vec![]);
        let on = json!({ "glyph": &*held, "layer": layer });
        let info = cx.query("image.getInfo", &on).unwrap_or_default();
        let image = info.get("image").filter(|i| !i.is_null())?;
        let number = |key: &str| image.get(key).and_then(Value::as_f64);
        let locked = image.get("locked").and_then(Value::as_bool).unwrap_or(false);
        let scale = image.pointer("/scale/0").and_then(Value::as_f64).filter(|s| *s > 0.0);
        let size = number("width").zip(number("height"));
        let turned = Section::bare(ui, "picture.place", |ui| {
            let ([x, y], slot) = panel::pair(ui);
            let x = Number::new(words.across.as_str(), number("x")).letter("X").off(locked).show(ui, x);
            let y = Number::new(words.down.as_str(), number("y")).letter("Y").off(locked).show(ui, y);
            let name = if locked { words.unlock_picture.as_str() } else { words.lock_picture.as_str() };
            let lock = IconButton::new(if locked { Icon::Lock } else { Icon::Unlocked }, name).show(ui, slot).clicked();
            let ([sx, angle], _) = panel::pair(ui);
            let percent = scale.map(|s| s * 100.0);
            let s = Number::new(words.scale.as_str(), percent).unit("%").range(1.0..=10_000.0).common(&[25.0, 50.0, 100.0, 200.0]);
            let s = s.off(locked || size.is_none()).show(ui, sx);
            let turn = Number::new(words.rotation.as_str(), number("rotation")).unit("\u{b0}").off(locked).show(ui, angle);
            (x, y, s, turn, lock)
        });
        let (x, y, s, turn, lock) = turned;
        let set = |key: &str, v: f64| {
            let mut params = on.clone();
            if let Some(o) = params.as_object_mut() {
                o.insert(key.into(), json!(v));
            }
            CommandRef::with_params("image.setTransform", params)
        };
        if let Some(x) = x {
            follow(cx, steps.move_picture.as_str(), x, |v| set("x", v));
        }
        if let Some(y) = y {
            follow(cx, steps.move_picture.as_str(), y, |v| set("y", v));
        }
        if let Some(turn) = turn {
            follow(cx, steps.rotate_picture.as_str(), turn, |v| set("rotation", v));
        }
        if let (Some(s), Some(scale), Some((width, height))) = (s, scale, size) {
            follow(cx, steps.scale_picture.as_str(), s, |v| {
                let by = v / (scale * 100.0);
                let mut params = on.clone();
                if let Some(o) = params.as_object_mut() {
                    o.insert("width".into(), json!(width * by));
                    o.insert("height".into(), json!(height * by));
                }
                CommandRef::with_params("image.setTransform", params)
            });
        }
        if lock {
            cx.run(if locked { "image.unlock" } else { "image.lock" }, on.clone());
        }
        let mut opacity = None;
        Section::new("picture.opacity", words.opacity.as_str()).show(ui, cx, |ui, _| {
            // The lock is about the place.
            let number = Number::new(words.opacity.as_str(), Some(number("alpha").unwrap_or(DEFAULT_ALPHA))).unit("%").range(0.0..=100.0).decimals(0);
            opacity = Slider::new(number).show(ui);
        });
        if let Some(opacity) = opacity {
            follow(cx, steps.change_opacity.as_str(), opacity, |v| {
                let params = json!({ "glyph": &*held, "layer": layer, "opacity": v });
                CommandRef::with_params("image.setOpacity", params)
            });
        }
        if let Some((drawing, picture)) = glyph.layers.iter().find(|l| l.id == layer).and_then(|l| Some((l, l.info.image.as_ref()?))) {
            self.trace.section(ui, cx, drawing, picture, glyph.info.locked, &words);
        }
        // The frame stands on a picture that can change and is in sight.
        let frame = frame_of(image).filter(|_| !locked && !glyph.info.locked && self.picture_shows() && !cx.old_window().view.edits_background());
        let frame = frame.zip(image.get("path").and_then(Value::as_str));
        let pressed = Section::bare(ui, "picture.do", |ui| {
            panel::buttons(ui, &[Button::new(words.crop.as_str()).off(frame.is_none()), Button::new(words.replace.as_str())])
        });
        if pressed == Some(1) {
            cx.fire(CommandRef::with_params("glyph.addImage", json!({ "glyphs": [&*held], "layer": layer })));
        }
        let (rect, path) = frame.filter(|_| pressed == Some(0))?;
        Some(Crop { path: path.to_owned(), glyph: held, layer, rect })
    }

    /// Card P16, for the row `key`: the place of a glyph or style in the list of what stands behind.
    pub(crate) fn behind_form(&mut self, ui: &mut Ui, key: &str, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FormWords>();
        let Some(at) = key.parse::<usize>().ok() else { return };
        let Some(mut entry) = self.behind.entries.get(at).cloned() else { return };
        let held = Arc::clone(&cx.glyph);
        let name: Arc<str> = entry.letter.clone().unwrap_or_else(|| Arc::clone(&held));
        let edit = (entry.from == Source::Here).then(|| HeadIcon::new("edit", Icon::Pen, words.edit_glyph.as_str()));
        if what(ui, Kind::Icon(Icon::Behind), words.background.as_str(), "", edit.into_iter().collect()).is_some() {
            cx.hold(&name);
        }
        let styles: Vec<Choice<String>> = std::iter::once(CURRENT.to_string())
            .chain(cx.view.doc.weights.iter().map(|w| w.name.clone()))
            .enumerate()
            .map(|(at, s)| Choice::new(s.clone(), if at == 0 { words.current.as_str().to_string() } else { s }))
            .collect();
        let style = match &entry.from {
            Source::Style(s) => s.to_string(),
            _ => CURRENT.to_string(),
        };
        let shown = cx.view.doc.show(&name);
        let look = Look::of(ui);
        Section::bare(ui, "behind.what", |ui| {
            let field = panel::row(ui, words.glyph.as_str());
            if let Some(typed) = Text::new(words.glyph.as_str(), Some(&shown)).show(ui, field) {
                let typed = typed.trim();
                let named = if cx.view.doc.font.glyph(typed).is_some() {
                    Some(typed.into())
                } else {
                    typed.chars().next().and_then(|c| cx.view.doc.letter(c).cloned())
                };
                match named {
                    Some(named) => entry.letter = Some(named),
                    None => cx.say(Env::of(ui).words::<PaneWords>().not_in_font.fill(&[("typed", typed)])),
                }
            }
            let field = panel::row(ui, words.style.as_str());
            let off = !matches!(entry.from, Source::Here | Source::Style(_));
            if let Some(picked) = List::new(words.style.as_str(), Some(&style), &styles).off(off).show(ui, field) {
                entry.from = if picked == CURRENT { Source::Here } else { Source::Style(picked.into()) };
                // A glyph in the style one draws in would hide under the drawing.
                entry.letter.get_or_insert_with(|| Arc::clone(&held));
            }
            let field = panel::row(ui, words.align.as_str());
            let sides = [
                Segment::icon(Edge::Left, Icon::AlignLeft, words.align_left.as_str()),
                Segment::icon(Edge::Center, Icon::AlignAcross, words.align_centers.as_str()),
                Segment::icon(Edge::Right, Icon::AlignRight, words.align_right.as_str()),
            ];
            // The left side is the left segment in every language.
            if let Some(edge) = way::as_it_is(|| panel::segments(ui, field, Some(entry.edge), &sides)) {
                entry.edge = edge;
            }
            let field = panel::row(ui, words.offset.as_str());
            if let Some(turn) = Number::new(words.offset.as_str(), Some(entry.offset)).show(ui, field) {
                turn.map(|v| entry.offset = v);
            }
        });
        Section::new("behind.look", words.appearance.as_str()).show(ui, cx, |ui, _| {
            let field = panel::row(ui, words.draw_as.as_str());
            let ways = [Segment::words(false, words.outline.as_str()), Segment::words(true, words.fill.as_str())];
            if let Some(fill) = panel::segments(ui, field, Some(entry.fill), &ways) {
                entry.fill = fill;
            }
            let field = panel::row(ui, words.color.as_str());
            for (tint, name) in [&words.blue, &words.violet, &words.green, &words.red].into_iter().enumerate() {
                let tint = tint as u8;
                let cell = Rect::from_min_size(
                    pos2(field.left() + f32::from(tint) * (part::SWATCH + part::M), field.top()),
                    vec2(part::SWATCH, field.height()),
                );
                let cell = way::Way::of(field).rect(cell);
                if panel::swatch(ui, cell, name.as_str(), behind::color(tint, look), entry.tint % 4 == tint).clicked() {
                    entry.tint = tint;
                }
            }
            let opacity = Number::new(words.opacity.as_str(), Some(entry.opacity)).unit("%").range(0.0..=100.0);
            if let Some(turn) = Slider::new(opacity).show(ui) {
                turn.map(|v| entry.opacity = v);
            }
        });
        // Nothing of this is in the font: no undo step.
        if let Some(kept) = self.behind.entries.get_mut(at) {
            *kept = entry;
        }
    }

    /// Card P17, for the color layer `id`.
    pub(crate) fn color_form(&mut self, ui: &mut Ui, id: &str, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FormWords>();
        let steps = StepWords::english();
        let look = Look::of(ui);
        let Some(here) = self.color.here(cx, look) else { return };
        let layers = here.layers();
        let Some((_, kind)) = layers.iter().find(|(l, _)| l.id == id) else { return };
        let palettes = HeadIcon::new("palettes", Icon::ColorLayer, words.edit_palettes.as_str());
        if what(ui, Kind::Icon(Icon::ColorLayer), words.color_layer.as_str(), "", vec![palettes]).is_some() {
            cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": "edit.palettes", "show": true })));
        }
        let paint = Paint::of_layer(kind);
        let fills = Fills::of(&here, id);
        let way = if paint.is_some() { Some(Way::Solid) } else { fills.as_ref().and_then(Fills::way) };
        let now = match paint {
            Some(Paint::Row(row)) => Some(row),
            _ => fills.as_ref().and_then(Fills::row),
        };
        let locked = here.glyph.info.locked;
        let file = matches!(kind, ColorLayerKind::Svg | ColorLayerKind::IColor(_));
        let (mut to, mut pressed, mut more, mut angle, mut opacity, mut thickness) = (None, None, None, None, None, None);
        if !file {
            Section::new("color.fill", words.fill.as_str()).show(ui, cx, |ui, _| {
                // A layer in a color of the palettes has that one color, and gradients belong to paths.
                let gradients = fills.is_some() && !locked;
                let ways = [
                    Segment::words(Way::Solid, words.solid.as_str()).off(!gradients && paint.is_none()),
                    Segment::words(Way::Linear, words.linear.as_str()).off(!gradients),
                    Segment::words(Way::Radial, words.radial.as_str()).off(!gradients),
                ];
                let field = panel::one(ui);
                to = panel::segments(ui, field, way, &ways);
                if way != Some(Way::Solid) {
                    let Some(fills) = &fills else { return };
                    let bar = panel::one(ui);
                    fills.paint(ui, bar, look);
                    if way == Some(Way::Linear) {
                        let field = panel::one(ui);
                        angle = Number::new(words.angle.as_str(), fills.angle())
                            .icon(Icon::Angle)
                            .unit("\u{b0}")
                            .range(-360.0..=360.0)
                            .off(locked)
                            .show(ui, field);
                    }
                    return;
                }
                let field = panel::one(ui);
                let step_by = part::SWATCH + part::M;
                let mut at = field.min;
                for row in 0..SWATCHES {
                    let Ok(row) = u16::try_from(row) else { break };
                    let Some(color) = here.scheme.shade(Paint::Row(row), look.ink) else { break };
                    if at.x + step_by > field.right() {
                        break;
                    }
                    let cell = way::Way::of(field).rect(Rect::from_min_size(at, vec2(part::SWATCH, field.height())));
                    if panel::swatch(ui, cell, &words.palette_color.fill(&[("number", (row + 1).to_string().as_str())]), color, now == Some(row))
                        .clicked()
                    {
                        pressed = Some(row);
                    }
                    at.x += step_by;
                }
                let place = way::Way::of(field).rect(Rect::from_min_size(at, vec2(field.height(), field.height())));
                more = Some(IconButton::new(Icon::Plus, words.add_color.as_str()).show(ui, place));
            });
            Section::new("color.opacity", words.opacity.as_str()).show(ui, cx, |ui, _| {
                // The opacity of a color of the palettes is that of every layer in this color: the panel Palettes has it.
                let shared = paint.map(|paint| match paint {
                    Paint::Row(row) => here.scheme.row(row).map_or(1.0, |color| f64::from(color.a) / 255.0),
                    _ => 1.0,
                });
                let share = shared.or_else(|| fills.as_ref().map(Fills::opacity));
                let number = Number::new(words.opacity.as_str(), share.map(|share| (share * 100.0).round())).unit("%").range(0.0..=100.0).decimals(0);
                opacity = Slider::new(number.off(fills.is_none() || locked)).usual(100.0, words.reset.as_str()).show(ui);
            });
            Section::new("color.stroke", words.stroke.as_str()).shut().show(ui, cx, |ui, _| {
                let field = panel::row(ui, words.thickness.as_str());
                let now = fills.as_ref().map_or(Some(0.0), Fills::thickness);
                let number = Number::new(words.thickness.as_str(), now).icon(Icon::StrokeWidth).range(0.0..=THICKEST);
                thickness = number.off(fills.is_none() || locked).show(ui, field);
            });
        }
        // The file of a picture or an SVG layer.
        if let Some((layer, kind @ (ColorLayerKind::Svg | ColorLayerKind::IColor(_)))) = layers.iter().find(|(l, _)| l.id == id) {
            let shows = self.color.alone(&here, layer, look, cx).is_some();
            Section::bare(ui, "color.file", |ui| self.color.file(ui, &here, layer, kind, shows, cx));
            self.color.place(ui, &here, layer, kind, cx);
        }
        // Masters that lack color layers another one has.
        for gap in gaps(&here.font, &here.glyph) {
            let lacks = format!("{}: +{}", gap.weight, gap.missing);
            let row = panel::Row::new(("gap", &gap.master), &lacks).icon(Icon::Warning).show(ui);
            if row.0.on_hover_text(Env::of(ui).words::<PaneWords>().add_missing.as_str()).clicked() {
                batch(cx, PaneWords::english().add_missing.as_str(), gap.steps);
            }
        }
        if let Some(fills) = &fills {
            if let Some(to) = to {
                batch(cx, steps.change_fill.as_str(), fills.turn(to, look));
            }
            if let Some(row) = pressed {
                batch(cx, steps.change_color.as_str(), fills.color(row));
            }
            // A new color of the palettes, and the paths in it.
            let rows = here.scheme.palettes.rows();
            if more.is_some_and(|more| more.clicked())
                && let Ok(row) = u16::try_from(rows)
            {
                let colors = vec![swatch::first(rows).hex(); here.scheme.palettes.palettes().len().max(1)];
                let mut all = vec![step("colorPalette.addColor", here.scheme.params(json!({ "colors": colors })))];
                all.extend(fills.color(row));
                batch(cx, steps.add_color.as_str(), all);
            }
            if let Some(turn) = angle {
                self.repaint(&here, id, steps.turn_gradient.as_str(), turn, cx, |fills, to| fills.turn_to(to));
            }
            if let Some(turn) = opacity {
                self.fade(&here, id, turn, cx);
            }
            if let Some(turn) = thickness {
                self.repaint(&here, id, steps.change_stroke.as_str(), turn, cx, |fills, to| fills.thicken(to));
            }
            return;
        }
        if let Some(index) = pressed {
            let kin: Vec<String> = here.kin(id).iter().map(|l| l.id.clone()).collect();
            let one = |layer: &String| step("layer.setColorPaletteIndex", json!({ "glyph": &*here.name, "layer": layer, "index": index }));
            batch(cx, steps.change_color.as_str(), kin.iter().map(one).collect());
        }
        if let Some(more) = more {
            if more.clicked() {
                self.color.toggle("properties", id);
            }
            self.color.layer_popover(ui, &more, "properties", id, &here, cx);
        }
    }

    /// Makes the full-color layer `id` as opaque as the number `turn` is at. The glyph it was strongest in is kept, so that a
    /// layer that went to 0 comes back as it was.
    fn fade(&mut self, here: &Here, id: &str, turn: Turn<f64>, cx: &mut PlaceCx<'_>) {
        let glyph = self.counted(&turn, &here.glyph);
        let before = Here { glyph: Arc::clone(&glyph), ..here.clone() };
        let kept = self.strong.take().filter(|strong| strong.name == glyph.name);
        let kept = kept.filter(|strong| Fills::of(&before, id).is_some_and(|fills| fills.pales(strong)));
        let strong = kept.unwrap_or(glyph);
        self.strong = Some(Arc::clone(&strong));
        self.repaint(here, id, StepWords::english().change_opacity.as_str(), turn, cx, |fills, to| fills.fade(to / 100.0, &strong));
    }

    /// Paints the full-color layer `id` as `steps` says for the number `turn` is at.
    fn repaint(&mut self, here: &Here, id: &str, label: &str, turn: Turn<f64>, cx: &mut PlaceCx<'_>, steps: impl Fn(&Fills<'_>, f64) -> Vec<Value>) {
        let before = Here { glyph: self.counted(&turn, &here.glyph), ..here.clone() };
        let Some(fills) = Fills::of(&before, id) else { return };
        follow(cx, label, turn, |to| CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps(&fills, to) })));
    }
}
