//! Color layers that show a file: an SVG file or a picture. A new one comes with its file, so closing the file window adds
//! nothing. It is fitted between the baseline and the ascender ([`super::place`] moves it). The files stay where they are; the font keeps their paths.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Ui, vec2};
use glyphcraft_engine::color::layers::{ColorLayerKind, ICOLOR_SIZES};
use glyphcraft_model::Layer;
use serde_json::{Value, json};

use super::{ColorWords, Colors, Here};
use crate::app::Msg;
use crate::app::files::BITMAP_EXTENSIONS;
use crate::places::edit::layers::{batch, joined, step};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, put};

/// The width of the field of a picture's size.
const FIELD: f32 = 56.0;

/// The file window of a new layer, while it is open. The layer is led to once it is there, if its letter is still held.
pub struct Asked {
    doc: u64,
    glyph: Arc<str>,
    /// Whether a file was chosen. The window holds it too, until it closes.
    came: Rc<Cell<bool>>,
    /// The color layers the letter had when they were last looked at.
    before: HashSet<String>,
}

impl Colors {
    /// Asks for the file of a new layer over the drawings that go together.
    pub(super) fn ask_new(&mut self, here: &Here, svg: bool, words: &ColorWords, cx: &mut PlaceCx<'_>) {
        let command = if svg { "layer.convertToSvg" } else { "layer.convertToIColor" };
        let steps = here.in_step().into_iter().map(|id| step(command, json!({ "glyph": &*here.name, "layer": id, "fit": true, "add": true })));
        let came = Rc::new(Cell::new(false));
        self.asked = Some(Asked { doc: cx.view.doc.id, glyph: Arc::clone(&here.name), came: Rc::clone(&came), before: here.ids() });
        ask(svg, ColorWords::english().add.as_str(), steps.collect(), Some(came), words, cx);
    }

    /// Leads to the layer that came with its file.
    pub(super) fn take_file(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(mut asked) = self.asked.take() else { return };
        let held = asked.doc == cx.view.doc.id && asked.glyph == cx.focus.glyph;
        if asked.came.get() {
            if held {
                self.expect(asked.before);
            }
        } else if Rc::strong_count(&asked.came) > 1 {
            if held && let Some(here) = self.here(cx, Look::of(ui)) {
                asked.before = here.ids();
            }
            self.asked = Some(asked);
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
            let svg = *kind == ColorLayerKind::Svg;
            let command = if svg { "layer.setSvgImage" } else { "layer.setIColorImage" };
            let one = |id: &String| step(command, json!({ "glyph": &*here.name, "layer": id, "fit": true }));
            ask(svg, ColorWords::english().choose_file.as_str(), kin.iter().map(one).collect(), None, &words, cx);
        }
        let ColorLayerKind::IColor(pixels) = kind else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
            let room = ui.allocate_space(vec2(FIELD, size::control())).1;
            let typed = kit::typed_number(ui, room, cx.slot.with("pictureSize"), words.picture_size.as_str(), &pixels.to_string(), "", false);
            let unit = ui.allocate_space(vec2(FIELD, size::control())).1;
            let (at, anchor) = (Way::of(unit).pos(unit.left_center()), Way::of(unit).anchor(Align2::LEFT_CENTER));
            kit::say(ui, at, anchor, words.pixels.as_str(), font(size::SMALL), Look::of(ui).quiet);
            let Some(entered) = typed.entered else { return };
            let Some(to) = entered.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
                cx.say(words.no_number.as_str());
                return;
            };
            let to = to.round().clamp(f64::from(*ICOLOR_SIZES.start()), f64::from(*ICOLOR_SIZES.end())) as u16;
            let one = |id: &String| -> Value { step("layer.setIColorSize", json!({ "glyph": &*here.name, "layer": id, "size": to })) };
            batch(cx, ColorWords::english().picture_size.as_str(), kin.iter().map(one).collect());
        });
    }
}

/// Opens the file window; the file goes into every one of `steps`, as one undo step called `label`. `came` is set when one
/// was chosen.
fn ask(svg: bool, label: &str, steps: Vec<Value>, came: Option<Rc<Cell<bool>>>, words: &ColorWords, cx: &mut PlaceCx<'_>) {
    let request = PickRequest::open("image").title(words.choose_file.as_str());
    let request = if svg { request.filter(words.svg_files.as_str(), &["svg"]) } else { request.filter(words.pictures.as_str(), &BITMAP_EXTENSIONS) };
    let label = label.to_string();
    // Said in the status line.
    cx.pick(request, ColorWords::english().no_window.as_str(), move |path| {
        let mut steps = steps.clone();
        for params in steps.iter_mut().filter_map(|step| step.get_mut("params")) {
            put(params, "path", path.to_string_lossy());
        }
        if let Some(came) = &came {
            came.set(true);
        }
        joined(&label, steps).map(Msg::Run)
    });
}
