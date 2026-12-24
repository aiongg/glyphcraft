//! What stands behind the letter to draw by: a related letter, the other weights, the letter as it was.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Point;
use egui::{Color32, Painter, Stroke};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_model::Font;

use super::stems;
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::Drawn;
use crate::places::tokens::Look;

/// Most weights drawn behind the letter, and most outlines of versions kept.
const WEIGHTS: usize = 24;
const KEPT: usize = 32;

/// Letters by the strokes they share.
const RELATED: [&str; 14] =
    ["nhmur", "oecdbpq", "iljft", "vwyx", "agsz", "HIEFLTNM", "OCGQDU", "BPRKJ", "VAWYXZ", "S", "0689", "1475", "23", "\u{e6}\u{f8}\u{153}"];

/// Letters with strokes like those of `c`, `c` left out.
pub fn related(c: char) -> impl Iterator<Item = char> {
    RELATED.iter().find(|row| row.contains(c)).into_iter().flat_map(|row| row.chars()).filter(move |o| *o != c)
}

/// The outline of a letter in a font that need not be the open one, at any of its layers.
struct Kept {
    font: Arc<Font>,
    letter: Arc<str>,
    layer: String,
    drawn: Rc<Drawn>,
}

/// An outline behind the letter.
pub struct Thing {
    drawn: Rc<Drawn>,
    /// How far it is moved to the right, in font units.
    by: f64,
    fill: Option<Color32>,
    line: Option<Stroke>,
}

pub struct Behind {
    pub letter: Option<Arc<str>>,
    pub weights: bool,
    /// The letter as the file has it.
    pub saved: bool,
    /// A version of the letter, by its layer.
    pub version: Option<String>,
    pub picture: bool,
    kept: Vec<Kept>,
}

impl Default for Behind {
    fn default() -> Self {
        Behind { letter: None, weights: false, saved: false, version: None, picture: true, kept: Vec::new() }
    }
}

impl Behind {
    /// The letter `letter` of `font` as its layer `layer` has it.
    pub fn outline(&mut self, font: &Arc<Font>, letter: &Arc<str>, layer: &str) -> Option<Rc<Drawn>> {
        let same = |k: &&Kept| Arc::ptr_eq(&k.font, font) && k.letter == *letter && k.layer == layer;
        if let Some(kept) = self.kept.iter().find(same) {
            return Some(Rc::clone(&kept.drawn));
        }
        let glyph = font.glyph(letter)?;
        let from = glyph.layers.iter().find(|l| l.id == layer)?;
        let drawn = Rc::new(Drawn::new(shown_layer_outline(font, glyph, from).ok()?, from.width));
        if self.kept.len() >= KEPT {
            self.kept.drain(..KEPT / 2);
        }
        self.kept.push(Kept { font: Arc::clone(font), letter: Arc::clone(letter), layer: layer.to_string(), drawn: Rc::clone(&drawn) });
        Some(drawn)
    }

    /// What of the letter is gone with another one: its versions.
    pub fn leave(&mut self) {
        self.version = None;
        self.kept.clear();
    }

    /// Everything that is on, for the held letter.
    pub fn things(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Vec<Thing> {
        let held = Arc::clone(&cx.focus.glyph);
        let em = cx.view.em();
        let mut out = Vec::new();
        if let Some(other) = self.letter.as_ref().filter(|o| **o != held) {
            let drawn = cx.view.get(other);
            let first = |d: &Drawn| stems::cut(&d.outline, em).stems.first().map(|s| s.from);
            // The first strokes stand on each other.
            let by = first(&cx.view.get(&held)).zip(first(&drawn)).map_or(0.0, |(own, other)| own - other);
            out.push(Thing { drawn, by, fill: Some(look.side), line: None });
        }
        if self.weights {
            let others = (0..cx.view.doc.weights.len()).filter(|i| *i != cx.focus.weight).take(WEIGHTS);
            let line = Some(Stroke::new(1.0, look.between));
            out.extend(others.map(|i| Thing { drawn: cx.view.at(i).get(&held), by: 0.0, fill: None, line }));
        }
        let master = cx.view.weight().and_then(|w| w.drawn.clone());
        let line = Some(Stroke::new(1.25, look.bad));
        if self.saved
            && let Some(master) = &master
            && let Some(saved) = cx.old_window().session.active().map(|d| Arc::clone(&d.saved))
            && let Some(drawn) = self.outline(&saved, &held, master)
        {
            out.push(Thing { drawn, by: 0.0, fill: None, line });
        }
        if let Some(version) = self.version.clone() {
            let font = Arc::clone(&cx.view.doc.font);
            match self.outline(&font, &held, &version) {
                Some(drawn) => out.push(Thing { drawn, by: 0.0, fill: None, line }),
                None => self.version = None,
            }
        }
        out
    }
}

/// Paints `things` where the edited letter stands.
pub fn paint(things: &[Thing], ink: &Ink, painter: &Painter, camera: &Camera) {
    let scale = camera.scale() as f32;
    for thing in things {
        let origin = camera.to_screen(Point::new(thing.by, 0.0));
        if !(origin.is_finite() && scale.is_finite() && scale > 0.0) {
            continue;
        }
        if let Some(fill) = thing.fill {
            ink.letter(painter, &thing.drawn, origin, scale, fill);
        }
        if let Some(line) = thing.line {
            ink.outline(painter, &thing.drawn, origin, scale, line);
        }
    }
}
