//! Where the file of an SVG or picture layer stands in the letter, and its size (card P17): X and Y from the letter's
//! origin to its lower left corner, W and H in units of the font. The two sides keep their proportion.
//!
//! A picture has its size by its pixels to the em, which is what the font stores: its sides go to the nearest whole number
//! of them.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::color::layers::{ColorLayerKind, ICOLOR_SIZES};
use glyphcraft_model::{Font, Layer};
use serde_json::{Value, json};

use super::{Colors, Here};
use crate::places::PlaceCx;
use crate::places::edit::layers::{StepWords, step};
use crate::places::kit::panel::{Number, Section, follow, pair};

craft::ui::words! {
    /// The words of the place and the size of a file.
    pub struct PlaceWords {
        across: "glyphcraftColorPlace.across" = "Horizontal position";
        down: "glyphcraftColorPlace.down" = "Vertical position";
        width: "glyphcraftColorPlace.width" = "Width";
        height: "glyphcraftColorPlace.height" = "Height";
    }
}

/// The largest number the fields take, and the smallest side.
const FAR: f64 = 100_000.0;
const LEAST: f64 = 1.0;

/// Where a file stood when it was last looked up, which reads the file.
pub struct Placed {
    font: Arc<Font>,
    glyph: Arc<str>,
    layer: String,
    corner: [f64; 2],
    /// `None` for a file that cannot be read, and for one that is slanted.
    size: Option<[f64; 2]>,
}

impl Colors {
    /// The place and the size of the file of `layer`, in every weight that has the layer.
    pub fn place(&mut self, ui: &mut Ui, here: &Here, layer: &Layer, kind: &ColorLayerKind, cx: &mut PlaceCx<'_>) {
        let Some(image) = &layer.info.image else { return };
        let same = |p: &&Placed| Arc::ptr_eq(&p.font, &here.font) && p.glyph == here.name && p.layer == layer.id;
        if self.placed.as_ref().filter(same).is_none() {
            let reply = cx.query("image.getInfo", &json!({ "glyph": &*here.name, "layer": layer.id })).unwrap_or_default();
            let number = |key: &str| reply.pointer(&format!("/image/{key}")).and_then(Value::as_f64).filter(|v| v.is_finite());
            let corner = [number("x").unwrap_or(0.0), number("y").unwrap_or(0.0)];
            let size = number("width").zip(number("height")).filter(|(w, h)| *w > 0.0 && *h > 0.0).map(|(w, h)| [w, h]);
            let (font, glyph) = (Arc::clone(&here.font), Arc::clone(&here.name));
            self.placed = Some(Placed { font, glyph, layer: layer.id.clone(), corner, size });
        }
        let Some(([x, y], sides)) = self.placed.as_ref().map(|p| (p.corner, p.size)) else { return };
        let off = here.glyph.info.locked || image.locked;
        let (words, steps) = (Env::of(ui).words::<PlaceWords>(), StepWords::english());
        let (x, y, w, h) = Section::bare(ui, "color.place", |ui| {
            let ([left, right], _) = pair(ui);
            let at = |name, letter, now| Number::new(name, Some(now)).letter(letter).range(-FAR..=FAR).off(off);
            let x = at(words.across.as_str(), "X", x).show(ui, left);
            let y = at(words.down.as_str(), "Y", y).show(ui, right);
            let ([left, right], _) = pair(ui);
            let side = |name, letter, nth: usize| {
                let now = sides.and_then(|sides| sides.get(nth).copied());
                Number::new(name, now).letter(letter).range(LEAST..=FAR).off(off || now.is_none())
            };
            let w = side(words.width.as_str(), "W", 0).show(ui, left);
            let h = side(words.height.as_str(), "H", 1).show(ui, right);
            (x, y, w, h)
        });
        let kin: Vec<String> = here.kin(&layer.id).iter().map(|l| l.id.clone()).collect();
        let every = |label: &str, command: &str, extra: &Value| {
            let one = |id: &String| {
                let mut params = json!({ "glyph": &*here.name, "layer": id });
                if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
                    params.extend(extra.clone());
                }
                step(command, params)
            };
            let all: Vec<Value> = kin.iter().map(one).collect();
            CommandRef::with_params("command.batch", json!({ "label": label, "steps": all }))
        };
        for (turn, key) in [(x, "x"), (y, "y")] {
            if let Some(turn) = turn {
                follow(cx, steps.move_picture.as_str(), turn, |to| every(steps.move_picture.as_str(), "image.setTransform", &json!({ key: to })));
            }
        }
        let Some([width, height]) = sides else { return };
        for (turn, now) in [(w, width), (h, height)] {
            let Some(turn) = turn else { continue };
            follow(cx, steps.scale_picture.as_str(), turn, |to| {
                let by = to / now;
                match kind {
                    ColorLayerKind::IColor(pixels) => {
                        let (least, most) = (f64::from(*ICOLOR_SIZES.start()), f64::from(*ICOLOR_SIZES.end()));
                        let pixels = (f64::from(*pixels) / by).round().clamp(least, most) as u16;
                        every(steps.scale_picture.as_str(), "layer.setIColorSize", &json!({ "size": pixels }))
                    }
                    _ => every(steps.scale_picture.as_str(), "image.setTransform", &json!({ "width": width * by, "height": height * by })),
                }
            });
        }
    }
}
