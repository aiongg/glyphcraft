//! Color layers that show a file: an SVG file or a picture. A new one comes with its file, so closing the file window adds
//! nothing. It is fitted between the baseline and the ascender ([`super::place`] moves it). The files stay where they are; the font keeps their paths.

use std::path::Path;
use std::sync::Arc;

use craft::host::{PickId, PickRequest, Picked};
use craft::ui::runtime::env::Env;
use egui::{Align2, Ui, vec2};
use glyphcraft_engine::color::layers::{ColorLayerKind, ICOLOR_SIZES};
use glyphcraft_model::Layer;
use serde_json::{Value, json};

use super::{ColorWords, Colors, Here};
use crate::app::files::BITMAP_EXTENSIONS;
use crate::places::PlaceCx;
use crate::places::edit::layers::{batch, step};
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, font, gap, size};

/// The width of the field of a picture's size.
const FIELD: f32 = 56.0;

/// What a file is chosen for.
enum For {
    /// A new layer over the drawings of these weights.
    New(Vec<String>),
    /// These layers.
    Layers(Vec<String>),
}

/// An open file window.
pub struct Asked {
    id: PickId,
    doc: u64,
    glyph: Arc<str>,
    svg: bool,
    what: For,
}

impl Colors {
    /// Asks for the file of a new layer.
    pub(super) fn ask_new(&mut self, here: &Here, svg: bool, words: &ColorWords, cx: &mut PlaceCx<'_>) {
        let masters = here.in_step().into_iter().map(str::to_string).collect();
        self.ask(here, svg, For::New(masters), words, cx);
    }

    fn ask(&mut self, here: &Here, svg: bool, what: For, words: &ColorWords, cx: &mut PlaceCx<'_>) {
        let request = PickRequest::open("image").title(words.choose_file.as_str());
        let request =
            if svg { request.filter(words.svg_files.as_str(), &["svg"]) } else { request.filter(words.pictures.as_str(), &BITMAP_EXTENSIONS) };
        let id = cx.old_window().host.files().pick(request);
        self.asked = Some(Asked { id, doc: cx.view.doc.id, glyph: Arc::clone(&here.name), svg, what });
    }

    /// Takes the file that was chosen.
    pub(super) fn take_file(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(asked) = self.asked.take() else { return };
        let words = Env::of(ui).words::<ColorWords>();
        let path = match cx.old_window().host.files().take_answer(asked.id) {
            None => {
                self.asked = Some(asked);
                return;
            }
            Some(Picked::Paths(paths)) => paths.into_iter().next(),
            Some(Picked::Cancelled) => None,
            Some(_) => return cx.say(words.no_window.as_str()),
        };
        let Some(path) = path.filter(|_| asked.doc == cx.view.doc.id) else { return };
        let path = path.to_string_lossy().into_owned();
        let one = |command: &str, id: &String, new: bool| {
            let mut params = json!({ "glyph": &*asked.glyph, "layer": id, "path": path, "fit": true });
            if let Some(params) = params.as_object_mut().filter(|_| new) {
                params.insert("add".into(), json!(true));
            }
            step(command, params)
        };
        match &asked.what {
            For::New(masters) => {
                let command = if asked.svg { "layer.convertToSvg" } else { "layer.convertToIColor" };
                let steps = masters.iter().map(|id| one(command, id, true)).collect();
                if let Some(here) = self.here(cx, Look::of(ui)).filter(|here| here.name == asked.glyph) {
                    self.expect(&here);
                }
                batch(cx, words.add.as_str(), steps);
            }
            For::Layers(layers) => {
                let command = if asked.svg { "layer.setSvgImage" } else { "layer.setIColorImage" };
                batch(cx, words.choose_file.as_str(), layers.iter().map(|id| one(command, id, false)).collect());
            }
        }
    }

    /// The file of the layer `layer`, which a press replaces, and the size of a picture. `shows` says that the file could be
    /// read.
    pub fn file(&mut self, ui: &mut Ui, here: &Here, layer: &Layer, kind: &ColorLayerKind, shows: bool, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ColorWords>();
        let path = layer.info.image.as_ref().and_then(|image| image.path.as_deref());
        let name = path.and_then(|path| Path::new(path).file_name()).map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| words.no_file.as_str().to_string());
        let kin: Vec<String> = here.kin(&layer.id).iter().map(|l| l.id.clone()).collect();
        let row = kit::row(ui, Some(if shows { Icon::Picture } else { Icon::Warning }), &name, "", false);
        if row.on_hover_text(words.choose_file.as_str()).clicked() {
            self.ask(here, *kind == ColorLayerKind::Svg, For::Layers(kin.clone()), &words, cx);
        }
        let ColorLayerKind::IColor(pixels) = kind else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
            let room = ui.allocate_space(vec2(FIELD, size::control())).1;
            let typed = kit::typed_number(ui, room, cx.slot.with("pictureSize"), words.picture_size.as_str(), &pixels.to_string(), "", false);
            let unit = ui.allocate_space(vec2(FIELD, size::control())).1;
            kit::say(ui, unit.left_center(), Align2::LEFT_CENTER, words.pixels.as_str(), font(size::SMALL), Look::of(ui).quiet);
            let Some(entered) = typed.entered else { return };
            let Some(to) = entered.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
                cx.say(words.no_number.as_str());
                return;
            };
            let to = to.round().clamp(f64::from(*ICOLOR_SIZES.start()), f64::from(*ICOLOR_SIZES.end())) as u16;
            let one = |id: &String| -> Value { step("layer.setIColorSize", json!({ "glyph": &*here.name, "layer": id, "size": to })) };
            batch(cx, words.picture_size.as_str(), kin.iter().map(one).collect());
        });
    }
}
