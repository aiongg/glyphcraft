//! What stands behind the letter only to look at: letters of this font or another open one or a font file, the other
//! weights, the letter as saved, a saved version, and the picture the font stores. A letter named stays when one goes to
//! the next letter; the rest follow the letter one holds.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Point};
use craft::ui::runtime::commands::CommandRef;
use egui::{Color32, Painter, Stroke, Ui, vec2};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::own::SAVED;
use super::rows::{self, Act, Picture, Row};
use super::{Layers, PaneWords, note, wide};
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::draw::stems;
use crate::places::kit::{self, Icon};
use crate::places::shared::ink::Ink;
use crate::places::shared::order::Flow;
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, gap, size};
use crate::shell::reference_font::Reference;

/// Most things listed behind, outlines kept, font files read, and other fonts and weights offered.
const ENTRIES: usize = 16;
const KEPT: usize = 256;
const FILES: usize = 8;
const FONTS: usize = 8;
const WEIGHTS: usize = 24;
/// Heights a shape is compared at, letters compared, and letters suggested.
const HEIGHTS: usize = 12;
const COMPARED: usize = 500;
const SUGGESTED: usize = 5;

/// The font a thing behind comes from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Here,
    Weights,
    Saved,
    Open(u64),
    File(Arc<str>),
}

/// Which place of the two letters stands on the same spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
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
struct Entry {
    from: Source,
    /// `None` follows the held letter.
    letter: Option<Arc<str>>,
    on: bool,
    tint: u8,
    edge: Edge,
}

/// Why a thing behind shows nothing.
enum Gone {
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

/// A picture by its font, letter and layer, and whether it is gone.
type AskedPicture = (Arc<Font>, Arc<str>, String, bool);
/// The letters that look like a letter, after the font and that letter.
type AlikeFor = (Arc<Font>, Arc<str>, Vec<Arc<str>>);

#[derive(Default)]
pub struct Behind {
    entries: Vec<Entry>,
    /// Versions shown behind, by layer, the last one that was turned on at the end; [`SAVED`] is the letter in the file.
    compare: Vec<String>,
    chosen: Option<usize>,
    kept: Vec<Kept>,
    /// Font files read; `None` for one that cannot be.
    files: Vec<(Arc<str>, Option<Arc<Font>>)>,
    similar: Option<AlikeFor>,
    /// Whether the picture last asked about is gone, by letter and layer: the drawings of a weight share one layer id.
    picture: Option<AskedPicture>,
}

fn color(tint: u8, look: &Look) -> Color32 {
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

impl Behind {
    /// What goes with the letter one left.
    pub fn leave(&mut self) {
        self.compare.clear();
        self.similar = None;
    }

    pub fn compares(&self, layer: &str) -> bool {
        self.compare.iter().any(|l| l == layer)
    }

    /// The versions shown behind, the last one that was turned on at the end.
    pub fn compared(&self) -> &[String] {
        &self.compare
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
                Source::Weights => json!("weights"),
                Source::Saved => json!("saved"),
                Source::File(path) => json!({ "file": &**path }),
                Source::Open(_) => return None,
            };
            Some(json!({ "from": from, "letter": e.letter.as_deref(), "on": e.on, "tint": e.tint, "edge": e.edge.key() }))
        });
        Value::Array(kept.collect())
    }

    pub fn restore(&mut self, state: &Value) {
        let read = |v: &Value| {
            let from = v.get("from")?;
            let from = match from.as_str() {
                Some("here") => Source::Here,
                Some("weights") => Source::Weights,
                Some("saved") => Source::Saved,
                _ => Source::File(from.get("file")?.as_str()?.into()),
            };
            let edge = v.get("edge").and_then(Value::as_str).and_then(|k| Edge::ALL.iter().find(|(_, key)| *key == k));
            Some(Entry {
                from,
                letter: v.get("letter").and_then(Value::as_str).map(Arc::from),
                on: v.get("on").and_then(Value::as_bool).unwrap_or(true),
                tint: v.get("tint").and_then(Value::as_u64).and_then(|t| u8::try_from(t).ok()).unwrap_or(0),
                edge: edge.map_or(Edge::Left, |(e, _)| *e),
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

    fn file(&mut self, path: &Arc<str>) -> Option<Arc<Font>> {
        if let Some((_, font)) = self.files.iter().find(|(p, _)| p == path) {
            return font.clone();
        }
        let font = Reference::read(path).ok().map(|r| Arc::new(r.font));
        if self.files.len() >= FILES {
            self.files.remove(0);
        }
        self.files.push((Arc::clone(path), font.clone()));
        font
    }

    /// The outline of `entry`, its scale against the held letter's em, and the letter's name.
    fn resolve(&mut self, cx: &mut PlaceCx<'_>, entry: &Entry) -> Result<(Rc<Drawn>, f64, Arc<str>), Gone> {
        let held = Arc::clone(&cx.focus.glyph);
        let name = entry.letter.clone().unwrap_or_else(|| Arc::clone(&held));
        let font = match &entry.from {
            Source::Here => {
                cx.view.doc.font.glyph(&name).ok_or(Gone::Letter)?;
                return Ok((cx.view.get(&name), 1.0, name));
            }
            Source::Weights => return Err(Gone::Letter),
            Source::Saved => {
                let saved = cx.old_window().session.active().map(|d| Arc::clone(&d.saved)).ok_or(Gone::Font)?;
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
        let mut out = Vec::new();
        let line = |tint: u8| Some(Stroke::new(1.25, color(tint, look)));
        for entry in self.entries.clone().into_iter().filter(|e| e.on) {
            if entry.from == Source::Weights {
                let others = (0..cx.view.doc.weights.len()).filter(|i| *i != cx.focus.weight).take(WEIGHTS);
                out.extend(others.map(|i| {
                    let drawn = cx.view.at(i).get(&held);
                    let by = shift(entry.edge, &own, em, &drawn, 1.0);
                    Thing { drawn, by, ratio: 1.0, fill: None, line: line(entry.tint) }
                }));
                continue;
            }
            // A letter behind itself would only hide the drawing.
            if entry.from == Source::Here && entry.letter.as_ref() == Some(&held) {
                continue;
            }
            let Ok((drawn, ratio, _)) = self.resolve(cx, &entry) else { continue };
            let by = shift(entry.edge, &own, em, &drawn, ratio);
            let filled = entry.tint.is_multiple_of(4);
            out.push(Thing { drawn, by, ratio, fill: filled.then(|| color(entry.tint, look)), line: if filled { None } else { line(entry.tint) } });
        }
        let font = Arc::clone(&cx.view.doc.font);
        for layer in self.compare.clone() {
            let drawn = if layer == SAVED {
                let saved = cx.old_window().session.active().map(|d| Arc::clone(&d.saved));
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

    fn add(&mut self, from: Source, letter: Option<Arc<str>>, edge: Edge) -> bool {
        if let Some(at) = self.entries.iter().position(|e| e.from == from && e.letter == letter) {
            if let Some(entry) = self.entries.get_mut(at) {
                entry.on = true;
            }
            self.chosen = Some(at);
            return true;
        }
        if self.entries.len() >= ENTRIES {
            return false;
        }
        let tint = u8::try_from(self.entries.len() % 4).unwrap_or(0);
        self.chosen = Some(self.entries.len());
        self.entries.push(Entry { from, letter, on: true, tint, edge });
        true
    }

    /// The plain letters of the held one's kind whose outlines are most like it.
    fn similar(&mut self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let doc = &cx.view.doc;
        let held = &cx.focus.glyph;
        if let Some((font, name, list)) = &self.similar
            && Arc::ptr_eq(font, &doc.font)
            && name == held
        {
            return list.clone();
        }
        // In a weight that is drawn: between two of them the outlines come a pass later.
        let view = cx.view.at(doc.start);
        let em = view.em();
        let mut found: Vec<(f64, Arc<str>)> = Vec::new();
        if let Some(own) = shape(&view.get(held), em)
            && let Some(entry) = doc.order.entry(held)
            && let Some((_, range)) = doc.order.sections.iter().find(|(k, _)| *k == entry.kind.plain())
        {
            let at = doc.order.at.get(held).copied().unwrap_or(range.start);
            let from = at.saturating_sub(COMPARED / 2).max(range.start);
            let near = doc.order.entries.get(from..range.end).unwrap_or_default().iter().take(COMPARED);
            for other in near.filter(|e| e.base == e.name && e.name != *held && e.name != entry.base) {
                let Some(theirs) = shape(&view.get(&other.name), em) else { continue };
                let unlike = own.iter().zip(&theirs).map(|(a, b)| (a - b).abs()).sum::<f64>();
                found.push((unlike, Arc::clone(&other.name)));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let list: Vec<Arc<str>> = found.into_iter().take(SUGGESTED).map(|(_, n)| n).collect();
        self.similar = Some((Arc::clone(&doc.font), Arc::clone(held), list.clone()));
        list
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
fn first_edge(cx: &PlaceCx<'_>, name: &str) -> Edge {
    let flow = cx.view.doc.order.entry(name).map(|e| e.flow);
    if flow == Some(Flow::ToLeft) { Edge::Right } else { Edge::Stem }
}

/// A field on the full width with its words in it.
fn field(ui: &mut Ui, cx: &PlaceCx<'_>, name: &str) -> Option<String> {
    ui.add_space(gap::XS);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let typed = kit::typed(ui, rect, cx.slot.with(("layers field", name)), name, "", name, false);
    typed.entered.filter(|t| !t.trim().is_empty())
}

impl Layers {
    pub(super) fn behind_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        cx.section(ui, "layers.behind", words.behind.as_str(), None, false, |ui, cx| {
            self.entry_list(ui, cx, words);
            self.entry_controls(ui, cx, words);
            self.offers(ui, cx, words);
            self.picture_rows(ui, cx, words);
        });
    }

    fn entry_list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        if self.behind.entries.is_empty() {
            return;
        }
        let look = Look::of(ui);
        let em = cx.view.em();
        let fonts: Vec<(u64, String)> = cx.old_window().session.documents().iter().map(|d| (d.id, d.title.clone())).collect();
        let list: Vec<Row> = self
            .behind
            .entries
            .clone()
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let what = match &entry.from {
                    Source::Here => words.same.as_str().to_string(),
                    Source::Weights => words.other_weights.as_str().to_string(),
                    Source::Saved => words.saved.as_str().to_string(),
                    Source::Open(id) => fonts.iter().find(|f| f.0 == *id).map_or_else(|| words.closed.as_str().to_string(), |f| f.1.clone()),
                    Source::File(path) => path.rsplit(['/', '\\']).next().unwrap_or_default().to_string(),
                };
                // A letter of its own stays when one goes to the next letter; without one it is that of the drawing.
                let name = match &entry.letter {
                    Some(letter) if entry.from == Source::Here => cx.view.doc.show(letter),
                    Some(letter) => format!("{} · {what}", cx.view.doc.show(letter)),
                    None => what,
                };
                let mut row = Row { key: i.to_string(), name, eye: Some(entry.on), dot: Some(color(entry.tint, look)), ..Row::default() };
                if entry.from != Source::Weights {
                    match self.behind.resolve(cx, entry) {
                        Ok((drawn, ratio, _)) => {
                            if drawn.bounds.is_none() {
                                row.note = words.empty.as_str().into();
                            }
                            row.picture = Some(Picture { drawn, em: em / ratio.max(f64::EPSILON), color: None });
                        }
                        Err(Gone::Letter) => row.note = words.gone.as_str().into(),
                        Err(Gone::Font) => row.note = words.closed.as_str().into(),
                        Err(Gone::File) => row.note = words.unreadable.as_str().into(),
                    }
                }
                row
            })
            .collect();
        let current = self.behind.chosen.map(|i| i.to_string());
        for act in rows::list(ui, cx.ink, "behind", words.behind.as_str(), &list, current.as_deref(), false) {
            let entry = |key: &str| key.parse::<usize>().ok();
            match act {
                Act::Press(key) => self.behind.chosen = entry(&key),
                Act::Eye(key, on) => {
                    if let Some(e) = entry(&key).and_then(|i| self.behind.entries.get_mut(i)) {
                        e.on = on;
                    }
                }
                Act::Dot(key) => {
                    if let Some(e) = entry(&key).and_then(|i| self.behind.entries.get_mut(i)) {
                        e.tint = (e.tint + 1) % 4;
                    }
                }
                _ => {}
            }
        }
    }

    /// What can be done with the thing that is chosen.
    fn entry_controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let Some(at) = self.behind.chosen else { return };
        let Some(entry) = self.behind.entries.get(at).cloned() else { return };
        ui.add_space(gap::S);
        note(ui, words.line_up.as_str());
        let [left, stem, center, right] = [
            (Edge::Left, words.left.as_str()),
            (Edge::Stem, words.stem.as_str()),
            (Edge::Center, words.center.as_str()),
            (Edge::Right, words.right.as_str()),
        ]
        .map(|(edge, words)| (edge, words, ""));
        let picked = kit::segments(ui, entry.edge, &[left, stem]);
        let picked = picked.or(kit::segments(ui, entry.edge, &[center, right]));
        if let Some(edge) = picked
            && let Some(e) = self.behind.entries.get_mut(at)
        {
            e.edge = edge;
        }
        if let Source::Open(_) | Source::File(_) = entry.from
            && let Some(text) = field(ui, cx, words.other_letter.as_str())
        {
            let letter = text.trim();
            // One character is looked up as this font names it.
            let mut chars = letter.chars();
            let named = match (chars.next(), chars.next()) {
                (Some(c), None) => cx.view.doc.letter(c).cloned(),
                _ => None,
            };
            let named = named.unwrap_or_else(|| letter.into());
            let edge = first_edge(cx, &named);
            if !self.behind.add(entry.from.clone(), Some(named), edge) {
                cx.say(words.full.as_str());
            }
        }
        if entry.from == Source::Here
            && let Some(letter) = entry.letter.as_ref().filter(|l| cx.view.doc.font.glyph(l).is_some())
            && wide(ui, Icon::Pen, words.draw_it.as_str())
        {
            cx.hold(letter);
        }
        if wide(ui, Icon::Close, words.take_out.as_str()) && at < self.behind.entries.len() {
            self.behind.entries.remove(at);
            self.behind.chosen = None;
        }
    }

    /// What can be put behind.
    fn offers(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let held = Arc::clone(&cx.focus.glyph);
        ui.add_space(gap::S);
        if let Some(text) = field(ui, cx, words.type_letters.as_str()) {
            for token in text.split_whitespace().take(ENTRIES) {
                // A glyph's name, else each character of what was typed.
                let names: Vec<Result<Arc<str>, String>> = if cx.view.doc.font.glyph(token).is_some() {
                    vec![Ok(token.into())]
                } else {
                    token.chars().take(ENTRIES).map(|c| cx.view.doc.letter(c).cloned().ok_or_else(|| c.to_string())).collect()
                };
                for name in names {
                    match name {
                        Ok(name) => {
                            let edge = first_edge(cx, &name);
                            if !self.behind.add(Source::Here, Some(name), edge) {
                                cx.say(words.full.as_str());
                            }
                        }
                        Err(name) => cx.say(words.unknown.as_str().replace("{name}", &name)),
                    }
                }
            }
        }
        let similar = self.behind.similar(cx);
        if !similar.is_empty() {
            ui.add_space(gap::XS);
            note(ui, words.similar.as_str());
            let list: Vec<kit::Chip> = similar.iter().map(|n| kit::Chip { name: Arc::clone(n), ..kit::Chip::default() }).collect();
            if let Some(name) = kit::chips(ui, "similar", &cx.view, cx.ink, &list, 34.0, |_| ()) {
                let edge = first_edge(cx, &name);
                if !self.behind.add(Source::Here, Some(name), edge) {
                    cx.say(words.full.as_str());
                }
            }
        }
        if cx.view.doc.weights.len() > 1 && wide(ui, Icon::Weights, words.other_weights.as_str()) {
            self.behind.add(Source::Weights, None, Edge::Left);
        }
        let changed = cx.old_window().session.active().is_some_and(|d| {
            !matches!((d.saved.glyph(&held), d.font.glyph(&held)), (Some(a), Some(b)) if Arc::ptr_eq(a, b)) && d.saved.glyph(&held).is_some()
        });
        if changed && wide(ui, Icon::Opened, words.saved.as_str()) {
            self.behind.add(Source::Saved, None, Edge::Left);
        }
        let others: Vec<(u64, String)> = {
            let session = &cx.old_window().session;
            let active = session.active().map(|d| d.id);
            session.documents().iter().filter(|d| Some(d.id) != active).take(FONTS).map(|d| (d.id, d.title.clone())).collect()
        };
        let edge = first_edge(cx, &held);
        for (id, title) in others {
            if wide(ui, Icon::Type, &words.from_font.as_str().replace("{font}", &title)) {
                self.behind.add(Source::Open(id), None, edge);
            }
        }
        if let Some(path) = field(ui, cx, words.font_file.as_str()) {
            let path: Arc<str> = path.trim().into();
            // A file that could not be read is tried again.
            self.behind.files.retain(|(p, font)| *p != path || font.is_some());
            if self.behind.file(&path).is_some() {
                self.behind.add(Source::File(path), None, edge);
            } else {
                cx.say(words.unreadable.as_str());
            }
        }
    }

    /// The picture of the drawing, which the font stores.
    fn picture_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let font = Arc::clone(&cx.view.doc.font);
        let Some(glyph) = font.glyph(&held) else { return };
        let Some(layer) = crate::shell::masters::shown_layer(&font, &cx.old_window().view.layers, glyph) else { return };
        ui.add_space(gap::S);
        let Some(image) = &layer.info.image else {
            if wide(ui, Icon::Picture, words.choose_picture.as_str()) {
                cx.fire(CommandRef::with_params("glyph.addImage", json!({ "glyphs": [&*held], "layer": layer.id })));
            }
            return;
        };
        if !self.behind.picture.as_ref().is_some_and(|(f, g, l, _)| Arc::ptr_eq(f, &font) && *g == held && *l == layer.id) {
            let reply = cx.query("image.getInfo", &json!({ "glyph": &*held, "layer": layer.id })).unwrap_or_default();
            let gone = reply.pointer("/image/problem").is_some_and(|p| !p.is_null());
            self.behind.picture = Some((Arc::clone(&font), Arc::clone(&held), layer.id.clone(), gone));
        }
        let row = Row {
            key: "picture".into(),
            name: words.picture.as_str().into(),
            note: words.picture_note.as_str().into(),
            eye: Some(self.picture),
            lock: Some(image.locked),
            ..Row::default()
        };
        for act in rows::list(ui, cx.ink, "picture", words.picture.as_str(), &[row], None, false) {
            match act {
                Act::Eye(_, on) => self.picture = on,
                Act::Lock(on) => {
                    let command = if on { "image.lock" } else { "image.unlock" };
                    cx.run(command, json!({ "glyph": &*held, "layer": layer.id }));
                }
                _ => {}
            }
        }
        if self.behind.picture.as_ref().is_some_and(|p| p.3) {
            let text = words.picture_gone.as_str();
            kit::sign(ui, Icon::Warning, text, text, Look::of(ui).warn);
        } else if wide(ui, Icon::Pen, words.trace.as_str()) {
            cx.run("glyph.autotraceImage", json!({ "glyphs": [&*held], "layer": layer.id }));
        }
        if !image.locked && wide(ui, Icon::Select, words.move_picture.as_str()) {
            let app = cx.old_window();
            app.tools.selection = glyphcraft_tools::Selection::new();
            app.tools.image = true;
        }
        if !image.locked && wide(ui, Icon::Close, words.remove_picture.as_str()) {
            cx.run("edit.delete", json!({ "glyph": &*held, "layer": layer.id, "image": true }));
        }
    }
}
