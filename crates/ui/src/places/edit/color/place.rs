//! Where the file of an SVG or picture layer stands in the letter, and its size: X and Y from the letter's origin to its
//! lower left corner, W and H in units of the font. The two sides keep their proportion.
//!
//! A picture has its size by its pixels to the em, which is what the font stores: a size that was typed goes to the nearest
//! whole number of them.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Ui, vec2};
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind, ICOLOR_SIZES};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{ColorWords, Colors, name_of};
use crate::places::PlaceCx;
use crate::places::edit::drawing::pane::{back_to_paper, value};
use crate::places::edit::layers::{batch, step};
use crate::places::kit;
use crate::places::tokens::{Look, font, gap, size};

/// The largest number the fields take.
const FAR: f64 = 100_000.0;
/// The room of a field and of its letter.
const FIELD: f32 = 64.0;
const NAME: f32 = 16.0;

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
    /// The section with the place and the size of the file, while one is on its layer.
    pub fn place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let Some(here) = self.here(cx, look) else { return };
        let Some(layer) = here.shown(cx).filter(|l| l.info.image.is_some()) else { return };
        let Some(kind @ (ColorLayerKind::Svg | ColorLayerKind::IColor(_))) = kinds::kind(layer) else { return };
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
        let kin: Vec<String> = here.kin(&layer.id).iter().map(|l| l.id.clone()).collect();
        let every = |command: &str, extra: Value| -> Vec<Value> {
            let one = |id: &String| {
                let mut params = json!({ "glyph": &*here.name, "layer": id });
                if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
                    params.extend(extra.clone());
                }
                step(command, params)
            };
            kin.iter().map(one).collect()
        };
        let words = Env::of(ui).words::<ColorWords>();
        let title = name_of(&words, 0, &kind);
        cx.section(ui, "edit.file", &title, None, false, |ui, cx| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                for (name, key, now) in [(&words.file_x, "x", x), (&words.file_y, "y", y)] {
                    if let Some(to) = field(ui, cx, &words, (title.as_str(), name.as_str()), now).filter(|v| v.abs() <= FAR) {
                        batch(cx, name.as_str(), every("image.setTransform", json!({ key: to })));
                    }
                }
            });
            let Some([width, height]) = sides else { return };
            ui.add_space(gap::S);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                for (name, now) in [(&words.file_width, width), (&words.file_height, height)] {
                    let Some(to) = field(ui, cx, &words, (title.as_str(), name.as_str()), now).filter(|v| *v > 0.0 && *v <= FAR) else { continue };
                    let by = to / now;
                    let steps = match kind {
                        ColorLayerKind::IColor(pixels) => {
                            let (least, most) = (f64::from(*ICOLOR_SIZES.start()), f64::from(*ICOLOR_SIZES.end()));
                            let pixels = (f64::from(pixels) / by).round().clamp(least, most) as u16;
                            every("layer.setIColorSize", json!({ "size": pixels }))
                        }
                        _ => every("image.setTransform", json!({ "width": width * by, "height": height * by })),
                    };
                    batch(cx, name.as_str(), steps);
                }
            });
        });
    }
}

/// A number of `whose` with its letter before it. Returns what was entered.
fn field(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ColorWords, (whose, name): (&str, &str), now: f64) -> Option<f64> {
    let letter = ui.allocate_space(vec2(NAME, size::control())).1;
    kit::say(ui, letter.left_center(), Align2::LEFT_CENTER, name, font(size::SMALL), Look::of(ui).quiet);
    let full = format!("{whose} {name}");
    let room = ui.allocate_space(vec2(FIELD, size::control())).1;
    let typed = kit::typed_number(ui, room, cx.slot.with(("file", name)), &full, &kit::number(now), "", false);
    back_to_paper(ui, cx, &typed);
    let entered = value(&typed.entered?);
    if entered.is_none() {
        cx.say(words.no_number.as_str());
    }
    entered
}
