//! The section Trace in Properties of the picture (P15): how dark ink is and how smooth the outline gets, with the outline
//! that comes of it over the picture while the section is open. Only its button changes the glyph, in one undo step.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Stroke, Ui};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::{TRACE_SMOOTHNESS, TRACE_THRESHOLD};
use glyphcraft_engine::color::AssetStore as _;
use glyphcraft_geom::BezPath;
use glyphcraft_model::{Image, Layer, Transform};
use serde_json::{Value, json};

use super::behind::Thing;
use super::forms::FormWords;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Button, Number, Section, Slider, buttons, over_list};
use crate::places::release::work::{Desk, Running};
use crate::places::shared::store::Drawn;
use crate::places::shared::turned;
use crate::places::tokens::Look;

/// The section, as the window keeps it folded or open.
pub(super) const SECTION: &str = "picture.trace";
/// The least and the most darkness that counts as ink: at 0 all of a picture is ink, at 1 nothing.
const INK: (f64, f64) = (0.01, 0.99);
/// How wide the outline is painted.
pub(super) const LINE: f32 = 1.5;

/// What an outline is traced from.
#[derive(Clone, PartialEq)]
struct Asked {
    font: u64,
    glyph: Arc<str>,
    layer: String,
    file: Option<String>,
    /// The state of the file, so that one put back or drawn anew is traced again.
    state: Option<u64>,
    place: Transform,
    crop: Option<[f64; 4]>,
    threshold: f64,
    smoothness: f64,
}

impl Asked {
    /// Whether `other` is about the same picture at the same place, with whatever settings.
    fn same_picture(&self, other: &Asked) -> bool {
        *self == Asked { threshold: self.threshold, smoothness: self.smoothness, ..other.clone() }
    }
}

/// Why there is no outline.
#[derive(Clone, Copy)]
enum Why {
    NotFound,
    NothingDark,
    TooDetailed,
    /// The glyph or its picture is gone.
    Other,
}

type Traced = Result<BezPath, Why>;

/// What the section keeps. The settings stay for the next picture.
pub(super) struct Trace {
    threshold: f64,
    smoothness: f64,
    /// The section was open in this pass, and in the one before: Properties may come after the canvas.
    open: bool,
    seen: bool,
    asked: Option<Asked>,
    running: Option<(Asked, Running<Traced>)>,
    /// The last outline, or why there is none.
    came: Option<(Asked, Result<Rc<Drawn>, Why>)>,
}

impl Default for Trace {
    fn default() -> Self {
        Trace { threshold: TRACE_THRESHOLD, smoothness: TRACE_SMOOTHNESS, open: false, seen: false, asked: None, running: None, came: None }
    }
}

/// Opens the section where it is folded.
pub(super) fn unfold(cx: &mut PlaceCx<'_>) {
    // It begins folded, and the window keeps the sections that are not as they began.
    if !(cx.folded)(SECTION) {
        cx.asks.push(crate::places::Ask::Fold { section: SECTION, folded: true });
    }
}

impl Trace {
    /// Once at the beginning of a pass: a section that did not show in the last one takes its outline away.
    pub fn pass(&mut self) {
        self.seen = std::mem::take(&mut self.open);
        if !self.seen {
            self.end();
        }
    }

    fn end(&mut self) {
        if let Some((_, running)) = self.running.take() {
            running.desk.stop();
        }
        (self.asked, self.came) = (None, None);
    }

    /// The section for `image` of the drawing `layer` of the held glyph.
    pub fn section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, layer: &Layer, image: &Image, locked: bool, words: &FormWords) {
        let mut open = false;
        let state = |path: &str| {
            let seen = cx.app.session.files_seen();
            seen.version(&seen.on_layer(&layer.master, path))
        };
        let mut asked = Asked {
            font: cx.view.doc.id,
            glyph: Arc::clone(&cx.glyph),
            layer: layer.id.clone(),
            file: image.path.clone(),
            state: image.path.as_deref().and_then(state),
            place: image.transform,
            crop: image.crop,
            threshold: self.threshold,
            smoothness: self.smoothness,
        };
        Section::new(SECTION, words.trace.as_str()).shut().show(ui, cx, |ui, cx| {
            open = true;
            over_list(ui, words.threshold.as_str(), "");
            let threshold = Number::new(words.threshold.as_str(), Some(self.threshold)).range(INK.0..=INK.1).step(0.01).decimals(2);
            if let Some(turn) = Slider::new(threshold).usual(TRACE_THRESHOLD, words.reset.as_str()).show(ui)
                && let Some(to) = turned::value(ui, cx.slot.with("trace threshold"), self.threshold, turn)
            {
                self.threshold = to;
            }
            over_list(ui, words.smoothness.as_str(), "");
            let smoothness = Number::new(words.smoothness.as_str(), Some(self.smoothness)).range(0.0..=1.0).step(0.01).decimals(2);
            if let Some(turn) = Slider::new(smoothness).usual(TRACE_SMOOTHNESS, words.reset.as_str()).show(ui)
                && let Some(to) = turned::value(ui, cx.slot.with("trace smoothness"), self.smoothness, turn)
            {
                self.smoothness = to;
            }
            (asked.threshold, asked.smoothness) = (self.threshold, self.smoothness);
            let why = self.came.as_ref().filter(|(of, _)| *of == asked).and_then(|(_, came)| came.as_ref().err());
            let line = why.and_then(|why| match why {
                Why::NotFound => Some(&words.not_found),
                Why::NothingDark => Some(&words.nothing_dark),
                Why::TooDetailed => Some(&words.too_detailed),
                Why::Other => None,
            });
            if let Some(line) = line {
                super::note(ui, line.as_str());
            }
            if buttons(ui, &[Button::new(words.trace_image.as_str()).off(locked || line.is_some())]).is_some() {
                let params = json!({ "glyphs": [&*cx.glyph], "layer": layer.id, "threshold": self.threshold, "smoothness": self.smoothness });
                cx.run("glyph.autotraceImage", params);
            }
        });
        if !open {
            if std::mem::take(&mut self.seen) {
                self.end();
                ui.ctx().request_repaint();
            }
            return;
        }
        self.open = true;
        self.ask(ui, cx, asked);
    }

    /// Traces what is `asked` for beside the window's work. While one drags a slider the run under way ends before the next
    /// one begins, so that one sees something on the way.
    fn ask(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, asked: Asked) {
        if let Some((of, running)) = self.running.take() {
            match running.take() {
                None => self.running = Some((of, running)),
                Some(_) if running.desk.stopped() => {}
                Some(made) => {
                    let outline = made.unwrap_or(Err(Why::Other));
                    self.came = Some((of, outline.map(|outline| Rc::new(Drawn::new(outline, 0.0)))));
                    ui.ctx().request_repaint();
                }
            }
        }
        let known = self.came.as_ref().is_some_and(|(of, _)| *of == asked);
        match &self.running {
            Some((of, running)) if !of.same_picture(&asked) => running.desk.stop(),
            None if !known => {
                let params = json!({ "glyph": &*asked.glyph, "layer": asked.layer, "threshold": asked.threshold, "smoothness": asked.smoothness });
                let job = move |session: &mut Session, desk: &Desk| {
                    let reply = desk.run(session, "image.getTracedOutline", &params).map_err(|_| Why::Other)?;
                    match reply.get("reason").and_then(Value::as_str) {
                        Some("unreadable") => return Err(Why::NotFound),
                        Some("empty") => return Err(Why::NothingDark),
                        Some("tooDetailed") => return Err(Why::TooDetailed),
                        _ => {}
                    }
                    BezPath::from_svg(reply.get("outline").and_then(Value::as_str).unwrap_or_default()).map_err(|_| Why::Other)
                };
                self.running = Running::on(cx.old_window(), asked.font, "trace", job).map(|running| (asked.clone(), running));
            }
            _ => {}
        }
        self.asked = Some(asked);
    }

    /// The outline over the picture, while the section is open.
    pub fn outline(&self, glyph: &str, look: &Look) -> Option<Thing> {
        let asked = self.asked.as_ref().filter(|asked| (self.open || self.seen) && *asked.glyph == *glyph)?;
        let (of, drawn) = self.came.as_ref()?;
        let drawn = drawn.as_ref().ok().filter(|_| of.same_picture(asked))?;
        Some(Thing::line(Rc::clone(drawn), Stroke::new(LINE, look.hold)))
    }
}
