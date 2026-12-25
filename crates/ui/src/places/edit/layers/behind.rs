//! What stands behind the glyph only to look at: glyphs of this font, of another open one or of a font file, chosen
//! styles, the glyph as saved, and kept versions. A glyph named stays when one goes to the next one; the rest follow the
//! glyph one holds.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Point};
use egui::{Color32, Painter, Stroke};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::SAVED;
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::edit::drawing::stems;
use crate::places::shared::ink::Ink;
use crate::places::shared::order::Flow;
use crate::places::shared::store::{Drawn, WeightKey};
use crate::places::tokens::Look;
use crate::shell::reference_font::Reference;

/// Most things listed behind, outlines kept, and other fonts offered.
const ENTRIES: usize = 16;
const KEPT: usize = 256;
pub(super) const FONTS: usize = 8;
/// Heights a shape is compared at, letters compared, and letters suggested.
const HEIGHTS: usize = 12;
const COMPARED: usize = 500;
/// How strong a thing behind shows until one says otherwise, in percent.
const OPACITY: f64 = 60.0;
const SUGGESTED: usize = 5;

/// The font a thing behind comes from.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    Here,
    /// The held glyph in the style of this name.
    Style(Arc<str>),
    Saved,
    Open(u64),
    File(Arc<str>),
}

/// Which place of the two letters stands on the same spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Left,
    Stem,
    Center,
    Right,
}

impl Edge {
    const ALL: [(Edge, &'static str); 4] = [(Edge::Left, "left"), (Edge::Stem, "stem"), (Edge::Center, "center"), (Edge::Right, "right")];

    fn key(self) -> &'static str {
        Edge::ALL.iter().find(|(e, _)| *e == self).map_or("left", |(_, k)| k)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub(super) from: Source,
    /// `None` follows the held glyph.
    pub(super) letter: Option<Arc<str>>,
    pub(super) on: bool,
    pub(super) tint: u8,
    pub(super) edge: Edge,
    /// How far it is moved to the right of where the alignment puts it, in font units.
    pub(super) offset: f64,
    pub(super) fill: bool,
    /// In percent.
    pub(super) opacity: f64,
    /// The group of the background it stands in.
    pub(super) group: Option<Arc<str>>,
}

/// Why a thing behind shows nothing.
pub(super) enum Gone {
    Letter,
    Font,
    File,
}

struct Kept {
    font: Arc<Font>,
    letter: Arc<str>,
    layer: String,
    drawn: Rc<Drawn>,
}

/// An outline behind the letter.
pub struct Thing {
    drawn: Rc<Drawn>,
    /// How far it is moved to the right, and how much it is scaled to the held letter's em.
    by: f64,
    ratio: f64,
    fill: Option<Color32>,
    line: Option<Stroke>,
}

impl Thing {
    /// `drawn` as a line where the held glyph stands.
    pub(super) fn line(drawn: Rc<Drawn>, line: Stroke) -> Thing {
        Thing { drawn, by: 0.0, ratio: 1.0, fill: None, line: Some(line) }
    }

    /// `drawn` as a shape in `color` where the held glyph stands.
    pub(super) fn filled(drawn: Rc<Drawn>, color: Color32) -> Thing {
        Thing { drawn, by: 0.0, ratio: 1.0, fill: Some(color), line: None }
    }
}

/// The glyphs that look like a glyph on the left, on the right and in width, after the font, the weight and that glyph.
type AlikeFor = (Arc<Font>, WeightKey, Arc<str>, Alike);

/// Glyphs with the same left side, the same right side and the same width.
pub(super) type Alike = [Vec<Arc<str>>; 3];

#[derive(Default)]
pub struct Behind {
    pub(super) entries: Vec<Entry>,
    /// Versions shown behind, by layer, the last one that was turned on at the end; [`SAVED`] is the letter in the file.
    compare: Vec<String>,
    kept: Vec<Kept>,
    /// Font files read; `None` for one that cannot be.
    files: Vec<(Arc<str>, Option<Arc<Font>>)>,
    similar: Option<AlikeFor>,
}

pub(super) fn color(tint: u8, look: &Look) -> Color32 {
    match tint % 4 {
        0 => look.side,
        1 => look.between,
        2 => look.good,
        _ => look.bad,
    }
}

fn first_stem(d: &Drawn, em: f64) -> Option<f64> {
    stems::cut(&d.outline, em).stems.first().map(|s| s.from)
}

/// How far `other`, scaled by `ratio`, moves so that `edge` of both stands on one spot.
fn shift(edge: Edge, own: &Drawn, em: f64, other: &Drawn, ratio: f64) -> f64 {
    match edge {
        Edge::Left => 0.0,
        Edge::Right => own.width - other.width * ratio,
        Edge::Center => (own.width - other.width * ratio) / 2.0,
        Edge::Stem => {
            let theirs = first_stem(other, em / ratio.max(f64::EPSILON));
            first_stem(own, em).zip(theirs).map_or(0.0, |(a, b)| a - b * ratio)
        }
    }
}

/// Where the outline begins and ends at [`HEIGHTS`] heights, and its size, all in parts of the em.
fn shape(letter: &Drawn, em: f64) -> Option<Vec<f64>> {
    let bounds = letter.bounds?;
    if em <= 0.0 {
        return None;
    }
    let mut segments = Vec::new();
    outline_lines(&letter.outline, |a, b| segments.push((a, b)));
    let mut out = vec![bounds.width() / em, bounds.height() / em];
    for i in 0..HEIGHTS {
        let y = bounds.y0 + (i as f64 + 0.5) * bounds.height() / HEIGHTS as f64;
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for ((x0, y0), (x1, y1)) in &segments {
            if (*y0 <= y) == (*y1 <= y) {
                continue;
            }
            let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
            (low, high) = (low.min(x), high.max(x));
        }
        let found = low <= high;
        out.push(if found { (low - bounds.x0) / em } else { 0.5 });
        out.push(if found { (bounds.x1 - high) / em } else { 0.5 });
    }
    Some(out)
}

fn outline_lines(path: &BezPath, mut each: impl FnMut((f64, f64), (f64, f64))) {
    let (mut start, mut last) = ((0.0, 0.0), (0.0, 0.0));
    craft::behavior::kurbo::flatten(path, 4.0, |el| match el {
        PathEl::MoveTo(p) => {
            start = (p.x, p.y);
            last = start;
        }
        PathEl::LineTo(p) => {
            each(last, (p.x, p.y));
            last = (p.x, p.y);
        }
        PathEl::ClosePath => {
            each(last, start);
            last = start;
        }
        _ => {}
    });
}

/// The name of the file at `path`.
pub(super) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

impl Behind {
    /// What goes with the letter one left.
    pub fn leave(&mut self) {
        self.compare.clear();
        self.similar = None;
    }

    pub fn compares(&self, layer: &str) -> bool {
        self.compare.iter().any(|l| l == layer)
    }

    /// Shows a version behind the drawing or takes it away. One too many takes the place of the first.
    pub fn compare(&mut self, layer: &str, on: bool) {
        self.compare.retain(|l| l != layer);
        if on {
            if self.compare.len() >= ENTRIES {
                self.compare.remove(0);
            }
            self.compare.push(layer.to_string());
        }
    }

    pub fn save(&self) -> Value {
        // An open font is told by a number that means nothing next time.
        let kept = self.entries.iter().filter_map(|e| {
            let from = match &e.from {
                Source::Here => json!("here"),
                Source::Style(name) => json!({ "style": &**name }),
                Source::Saved => json!("saved"),
                Source::File(path) => json!({ "file": &**path }),
                Source::Open(_) => return None,
            };
            Some(json!({ "from": from, "letter": e.letter.as_deref(), "on": e.on, "tint": e.tint, "edge": e.edge.key(), "offset": e.offset, "fill": e.fill, "opacity": e.opacity, "group": e.group.as_deref() }))
        });
        Value::Array(kept.collect())
    }

    pub fn restore(&mut self, state: &Value) {
        let read = |v: &Value| {
            let from = v.get("from")?;
            let from = match from.as_str() {
                Some("here") => Source::Here,
                Some("saved") => Source::Saved,
                _ => match from.get("style") {
                    Some(name) => Source::Style(name.as_str()?.into()),
                    None => Source::File(from.get("file")?.as_str()?.into()),
                },
            };
            let edge = v.get("edge").and_then(Value::as_str).and_then(|k| Edge::ALL.iter().find(|(_, key)| *key == k));
            Some(Entry {
                from,
                letter: v.get("letter").and_then(Value::as_str).map(Arc::from),
                on: v.get("on").and_then(Value::as_bool).unwrap_or(true),
                tint: v.get("tint").and_then(Value::as_u64).and_then(|t| u8::try_from(t).ok()).unwrap_or(0),
                edge: edge.map_or(Edge::Left, |(e, _)| *e),
                group: v.get("group").and_then(Value::as_str).map(Arc::from),
                offset: v.get("offset").and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0),
                fill: v.get("fill").and_then(Value::as_bool).unwrap_or(false),
                opacity: v.get("opacity").and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(OPACITY).clamp(0.0, 100.0),
            })
        };
        self.entries = state.as_array().map(|all| all.iter().filter_map(read).take(ENTRIES).collect()).unwrap_or_default();
    }

    /// The letter `letter` of `font` as its layer `layer` has it.
    pub fn outline(&mut self, font: &Arc<Font>, letter: &str, layer: &str) -> Option<Rc<Drawn>> {
        let same = |k: &&Kept| Arc::ptr_eq(&k.font, font) && *k.letter == *letter && k.layer == layer;
        if let Some(kept) = self.kept.iter().find(same) {
            return Some(Rc::clone(&kept.drawn));
        }
        let glyph = font.glyph(letter)?;
        let from = glyph.layers.iter().find(|l| l.id == layer)?;
        let drawn = Rc::new(Drawn::new(shown_layer_outline(font, glyph, from).ok()?, from.width));
        if self.kept.len() >= KEPT {
            self.kept.drain(..KEPT / 2);
        }
        self.kept.push(Kept { font: Arc::clone(font), letter: letter.into(), layer: layer.to_string(), drawn: Rc::clone(&drawn) });
        Some(drawn)
    }

    /// The font file at `path`, read once: every pass asks for the files of all [`ENTRIES`].
    pub(super) fn file(&mut self, path: &Arc<str>) -> Option<Arc<Font>> {
        if let Some((_, font)) = self.files.iter().find(|(p, _)| p == path) {
            return font.clone();
        }
        let font = Reference::read(path).ok().map(|r| Arc::new(r.font));
        if self.files.len() >= ENTRIES {
            let entries = &self.entries;
            self.files.retain(|(p, _)| entries.iter().any(|e| matches!(&e.from, Source::File(listed) if listed == p)));
        }
        self.files.push((Arc::clone(path), font.clone()));
        font
    }

    /// The files that could not be read are tried again: they may be there now.
    pub(super) fn reread(&mut self) {
        self.files.retain(|(_, font)| font.is_some());
    }

    /// The outline of `entry`, its scale against the held letter's em, and the letter's name.
    pub(super) fn resolve(&mut self, cx: &mut PlaceCx<'_>, entry: &Entry) -> Result<(Rc<Drawn>, f64, Arc<str>), Gone> {
        let held = Arc::clone(&cx.focus.glyph);
        let name = entry.letter.clone().unwrap_or_else(|| Arc::clone(&held));
        let font = match &entry.from {
            Source::Here => {
                cx.view.doc.font.glyph(&name).ok_or(Gone::Letter)?;
                return Ok((cx.view.get(&name), 1.0, name));
            }
            Source::Style(style) => {
                let at = cx.view.doc.weights.iter().position(|w| *w.name == **style).ok_or(Gone::Letter)?;
                return Ok((cx.view.at(at).get(&name), 1.0, name));
            }
            Source::Saved => {
                let saved = cx.saved_font().ok_or(Gone::Font)?;
                let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string).ok_or(Gone::Letter)?;
                let drawn = self.outline(&saved, &name, &master).ok_or(Gone::Letter)?;
                return Ok((drawn, 1.0, name));
            }
            Source::Open(id) => cx.old_window().session.documents().iter().find(|d| d.id == *id).map(|d| Arc::clone(&d.font)).ok_or(Gone::Font)?,
            Source::File(path) => self.file(path).ok_or(Gone::File)?,
        };
        // The same letter goes by its name, else by its character.
        let name: Arc<str> = if font.glyph(&name).is_some() {
            name
        } else {
            let code = cx.view.doc.order.entry(&name).and_then(|e| e.code).ok_or(Gone::Letter)?;
            font.glyphs.iter().find(|g| g.unicodes.contains(&code)).map(|g| Arc::from(g.name.as_str())).ok_or(Gone::Letter)?
        };
        let weight = cx.view.weight().map(|w| w.name.clone()).unwrap_or_default();
        let master = font.masters.iter().find(|m| m.name == weight).or_else(|| font.default_master().ok()).map(|m| m.id.clone());
        let drawn = master.and_then(|m| self.outline(&font, &name, &m)).ok_or(Gone::Letter)?;
        let ratio = cx.view.em() / f64::from(font.units_per_em.max(1));
        Ok((drawn, ratio, name))
    }

    /// Everything that is on, for the held letter.
    pub fn things(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Vec<Thing> {
        let held = Arc::clone(&cx.focus.glyph);
        let em = cx.view.em();
        let own = cx.view.get(&held);
        let style = cx.view.weight().map(|w| w.name.clone()).unwrap_or_default();
        let mut out = Vec::new();
        for entry in self.entries.clone().into_iter().filter(|e| e.on) {
            // A letter behind itself would only hide the drawing.
            let same = entry.letter.as_ref().is_none_or(|letter| *letter == held);
            let here = match &entry.from {
                Source::Here => true,
                Source::Open(id) => *id == cx.view.doc.id,
                Source::Style(name) => **name == *style,
                Source::Saved | Source::File(_) => false,
            };
            if same && here {
                continue;
            }
            let Ok((drawn, ratio, _)) = self.resolve(cx, &entry) else { continue };
            let by = shift(entry.edge, &own, em, &drawn, ratio) + entry.offset;
            let ink = color(entry.tint, look).gamma_multiply((entry.opacity / 100.0) as f32);
            let stroke = (!entry.fill).then(|| Stroke::new(1.25, ink));
            out.push(Thing { drawn, by, ratio, fill: entry.fill.then_some(ink), line: stroke });
        }
        out.extend(self.compared_things(cx, look));
        out
    }

    /// The kept versions that show.
    pub(super) fn compared_things(&mut self, cx: &mut PlaceCx<'_>, look: &Look) -> Vec<Thing> {
        let held = Arc::clone(&cx.focus.glyph);
        let font = Arc::clone(&cx.view.doc.font);
        let line = |tint: u8| Some(Stroke::new(1.25, color(tint, look)));
        let mut out = Vec::new();
        for layer in self.compare.clone() {
            let drawn = if layer == SAVED {
                let saved = cx.saved_font();
                let master = cx.view.weight().and_then(|w| w.drawn.clone());
                saved.zip(master).and_then(|(saved, master)| self.outline(&saved, &held, &master))
            } else {
                self.outline(&font, &held, &layer)
            };
            if let Some(drawn) = drawn {
                out.push(Thing { drawn, by: 0.0, ratio: 1.0, fill: None, line: line(3) });
            }
        }
        out
    }

    pub(super) fn add(&mut self, from: Source, letter: Option<Arc<str>>, edge: Edge) -> bool {
        if let Some(at) = self.entries.iter().position(|e| e.from == from && e.letter == letter) {
            if let Some(entry) = self.entries.get_mut(at) {
                entry.on = true;
            }
            return true;
        }
        if self.entries.len() >= ENTRIES {
            return false;
        }
        let tint = u8::try_from(self.entries.len() % 4).unwrap_or(0);
        self.entries.push(Entry { from, letter, on: true, tint, edge, offset: 0.0, fill: tint == 0, opacity: OPACITY, group: None });
        true
    }

    /// The plain glyphs of the held one's kind that are most like it on the left side, on the right side and in width.
    pub(super) fn similar(&mut self, cx: &PlaceCx<'_>) -> Alike {
        let doc = &cx.view.doc;
        let held = &cx.focus.glyph;
        // In a weight that is drawn: between two of them the outlines come a pass later.
        let view = cx.view.at(doc.start);
        let weight = view.key();
        if let Some((font, at, name, alike)) = &self.similar
            && Arc::ptr_eq(font, &doc.font)
            && *at == weight
            && name == held
        {
            return alike.clone();
        }
        let em = view.em();
        let mut found: [Vec<(f64, Arc<str>)>; 3] = Default::default();
        if let Some(own) = shape(&view.get(held), em)
            && let Some(entry) = doc.order.entry(held)
            && let Some((_, range)) = doc.order.sections.iter().find(|(k, _)| *k == entry.kind.plain())
        {
            let at = doc.order.at.get(held).copied().unwrap_or(range.start);
            let from = at.saturating_sub(COMPARED / 2).max(range.start);
            let near = doc.order.entries.get(from..range.end).unwrap_or_default().iter().take(COMPARED);
            for other in near.filter(|e| e.base == e.name && e.name != *held && e.name != entry.base) {
                let Some(theirs) = shape(&view.get(&other.name), em) else { continue };
                // After the width and the height, the left and the right side take turns.
                let side = |from: usize| own.iter().zip(&theirs).skip(from).step_by(2).map(|(a, b)| (a - b).abs()).sum::<f64>();
                let width = own.first().zip(theirs.first()).map_or(f64::INFINITY, |(a, b)| (a - b).abs());
                for (list, unlike) in found.iter_mut().zip([side(2), side(3), width]) {
                    list.push((unlike, Arc::clone(&other.name)));
                }
            }
        }
        let alike = found.map(|mut list| {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            list.into_iter().take(SUGGESTED).map(|(_, n)| n).collect::<Vec<_>>()
        });
        self.similar = Some((Arc::clone(&doc.font), weight, Arc::clone(held), alike.clone()));
        alike
    }
}

/// Paints `things` where the edited letter stands.
pub fn paint(things: &[Thing], ink: &Ink, painter: &Painter, camera: &Camera) {
    for thing in things {
        let origin = camera.to_screen(Point::new(thing.by, 0.0));
        let scale = (camera.scale() * thing.ratio) as f32;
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

/// The side a letter of this script is read from.
pub(super) fn first_edge(cx: &PlaceCx<'_>, name: &str) -> Edge {
    let flow = cx.view.doc.order.entry(name).map(|e| e.flow);
    if flow == Some(Flow::ToLeft) { Edge::Right } else { Edge::Stem }
}
