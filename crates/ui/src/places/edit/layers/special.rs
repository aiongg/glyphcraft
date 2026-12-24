//! Alternate and in-between drawings: adding one, the numbers of the one shown, and the menu of a right click on a
//! drawing or a saved version.
//!
//! An alternate is one drawing for every weight, all with the same range, so it is made, changed and removed in all of
//! them together, as a saved version is by its name. Numbers are those a user of the font sees; the font keeps design
//! values.

use std::sync::Arc;

use craft::ui::contract::{Entry, ShowContainer as _, request_rename};
use craft::ui::menu::{Menu, entry_rows};
use egui::{Align2, Response, Ui, pos2, vec2};
use glyphcraft_engine::interp::Designspace;
use glyphcraft_model::{AxisRule, Font, Glyph, Layer, axes};
use serde_json::{Map, Value, json};

use super::own::{DRAWING, SKETCH, edit_sketch, is_special, is_version, name_of};
use super::{Layers, PaneWords, batch, note, step, take};
use crate::places::PlaceCx;
use crate::places::kit::{self, text::number};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, gap, size};

/// The tag of the commands whose new drawing is shown once it is there ([`PlaceCx::ask`]).
pub const TAG: &str = "layers.added";

/// How far two places on an axis lie apart at least.
const APART: f64 = 1e-6;
/// Passes a new drawing is waited for: the font and the row of weights follow a pass or two later.
const PASSES: u8 = 6;
/// Most other weights in the menu.
const WEIGHTS: usize = 40;

/// Drawings that were just made, to be shown, and the passes left to find them.
pub struct New {
    layers: Vec<String>,
    passes: u8,
}

/// An axis the drawings of the font go along.
pub struct Reach {
    /// Its place among the font's axes.
    axis: usize,
    tag: String,
    name: String,
    /// Its ends, in design units.
    low: f64,
    high: f64,
    map: axes::Mapping,
}

impl Reach {
    /// The numbers a user sees fall as the design values rise.
    fn falls(&self) -> bool {
        self.map.to_user(self.low) > self.map.to_user(self.high)
    }

    fn shown(&self, design: f64) -> String {
        number(self.map.to_user(design))
    }

    /// The design value of what a user sees as `v`, exactly on an end when it is as good as there.
    fn design(&self, v: f64) -> Option<f64> {
        let at = self.map.to_design(v);
        let end = [self.low, self.high].into_iter().find(|end| (at - end).abs() < APART);
        end.or(Some(at)).filter(|at| at.is_finite())
    }

    /// `v` at a whole number of those a user sees, as long as that stays between `low` and `high`.
    fn round(&self, v: f64, low: f64, high: f64) -> f64 {
        let whole = self.map.to_design(self.map.to_user(v).round());
        if whole > low + APART && whole < high - APART { whole } else { v }
    }

    /// The two ends of `rule` as a user reads them: from, to.
    fn span(&self, rule: AxisRule) -> (Option<String>, Option<String>) {
        let (min, max) = (rule.min.map(|v| self.shown(v)), rule.max.map(|v| self.shown(v)));
        if self.falls() { (max, min) } else { (min, max) }
    }
}

/// The axes the drawings of `font` go along; none when they do not blend.
pub fn reaches(font: &Font) -> Vec<Reach> {
    if font.axes.is_empty() {
        return Vec::new();
    }
    let Ok(space) = Designspace::new(font) else { return Vec::new() };
    let along = |(at, info): (usize, &glyphcraft_engine::interp::designspace::AxisInfo)| {
        let places = space.masters().iter().map(|m| &m.location).chain(space.virtual_masters().iter().map(|v| &v.location));
        let values = places.filter_map(|l| l.0.get(at).copied()).filter(|v| v.is_finite());
        let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
        let axis = font.axes.get(info.font_axis)?;
        (high - low > APART).then(|| Reach {
            axis: info.font_axis,
            tag: axis.tag.clone(),
            name: axis_name(font, info.font_axis),
            low,
            high,
            map: axes::mapping(font, info.font_axis),
        })
    };
    space.axes().iter().enumerate().filter_map(along).collect()
}

fn axis_name(font: &Font, axis: usize) -> String {
    font.axes.get(axis).map(|a| if a.name.trim().is_empty() { a.tag.clone() } else { a.name.clone() }).unwrap_or_default()
}

fn rule_of(layer: &Layer, axis: usize) -> AxisRule {
    layer.info.attrs.axis_rules.get(axis).copied().unwrap_or_default()
}

fn same_rules(a: &[AxisRule], b: &[AxisRule]) -> bool {
    let at = |rules: &[AxisRule], i: usize| rules.get(i).copied().unwrap_or_default();
    (0..a.len().max(b.len())).all(|i| at(a, i) == at(b, i))
}

/// What an alternate or in-between drawing is called: its kind and where it applies.
pub fn name(font: &Font, reaches: &[Reach], layer: &Layer, words: &PaneWords) -> String {
    let attrs = &layer.info.attrs;
    let reach = |axis: usize| reaches.iter().find(|r| r.axis == axis);
    let mut kinds: Vec<String> = Vec::new();
    if !attrs.axis_rules.is_empty() {
        let ranges = attrs.axis_rules.iter().enumerate().filter_map(|(i, rule)| {
            let span = reach(i).map_or_else(|| (rule.min.map(number), rule.max.map(number)), |r| r.span(*rule));
            let range = match span {
                (Some(from), Some(to)) => format!("{from}\u{2013}{to}"),
                (Some(from), None) => format!("\u{2265} {from}"),
                (None, Some(to)) => format!("\u{2264} {to}"),
                (None, None) => return None,
            };
            Some(format!("{} {range}", axis_name(font, i)))
        });
        let ranges = ranges.collect::<Vec<_>>().join(", ");
        kinds.push(if ranges.is_empty() { words.to_alternate.as_str().into() } else { words.alternate.as_str().replace("{where}", &ranges) });
    }
    if !attrs.coordinates.is_empty() {
        let places = attrs.coordinates.iter().enumerate().filter_map(|(i, v)| {
            let shown = v.map(|v| reach(i).map_or_else(|| number(v), |r| r.shown(v)))?;
            Some(format!("{} {shown}", axis_name(font, i)))
        });
        kinds.push(words.between.as_str().replace("{where}", &places.collect::<Vec<_>>().join(", ")));
    }
    kinds.join(" \u{00B7} ")
}

/// Whether `layer` is the in-between drawing at `place`, a design value for each axis of the font.
fn stands_at(font: &Font, layer: &Layer, place: &[f64]) -> bool {
    let attrs = &layer.info.attrs;
    let Ok(master) = font.master(&layer.master) else { return false };
    let own = |axis: usize| attrs.coordinates.get(axis).copied().flatten().unwrap_or_else(|| axes::design_value(&master.location, axis));
    !attrs.coordinates.is_empty() && attrs.axis_rules.is_empty() && place.iter().enumerate().all(|(axis, v)| (own(axis) - v).abs() < APART)
}

/// The alternates of the range `rules`, in every weight.
fn alternates(glyph: &Glyph, rules: &[AxisRule]) -> Vec<String> {
    let fits = |l: &&Layer| !l.is_master_layer() && !l.info.attrs.axis_rules.is_empty() && same_rules(&l.info.attrs.axis_rules, rules);
    glyph.layers.iter().filter(fits).map(|l| l.id.clone()).collect()
}

/// The drawings that are renamed, used and removed together with `id`: the versions of its name, or the alternates of its
/// range, in every weight. An in-between drawing stands alone, also one of an alternate.
pub fn together(glyph: &Glyph, id: &str) -> Vec<String> {
    let Some(layer) = glyph.layers.iter().find(|l| l.id == id) else { return Vec::new() };
    let attrs = &layer.info.attrs;
    if !attrs.axis_rules.is_empty() && attrs.coordinates.is_empty() && !layer.is_master_layer() {
        return alternates(glyph, &attrs.axis_rules);
    }
    let name = name_of(layer);
    let named = is_version(layer) && !name.is_empty();
    let fits = |l: &&Layer| l.id == id || (named && is_version(l) && name_of(l) == name);
    glyph.layers.iter().filter(fits).map(|l| l.id.clone()).collect()
}

/// The name of the next version.
pub fn next_name(glyph: &Glyph, words: &PaneWords) -> String {
    let used = glyph.layers.iter().filter(|l| is_version(l)).map(name_of);
    let last = used.filter_map(|n| n.rsplit(' ').next()?.parse::<u32>().ok()).max().unwrap_or(0);
    words.version.as_str().replace("{number}", &last.saturating_add(1).to_string())
}

/// Removes a version, an alternate or an in-between drawing, with those that go together with it.
pub fn delete(cx: &mut PlaceCx<'_>, glyph: &Glyph, id: &str) {
    cx.run("layers.delete", json!({ "glyphs": [glyph.name], "layers": together(glyph, id) }));
}

/// `rules` as the commands take them.
fn ranges(font: &Font, rules: &[AxisRule]) -> Value {
    let bounded = font.axes.iter().zip(rules).filter(|(_, r)| r.min.is_some() || r.max.is_some());
    Value::Object(bounded.map(|(a, r)| (a.tag.clone(), json!({ "min": r.min, "max": r.max }))).collect::<Map<_, _>>())
}

/// `place`, a value for each axis of the font, as the commands take it.
fn location(reaches: &[Reach], place: &[f64]) -> Map<String, Value> {
    reaches.iter().filter_map(|r| Some((r.tag.clone(), json!(place.get(r.axis)?)))).collect()
}

/// The range of a new alternate: from the held weight to the end of the axis, or up to it when it is the first there.
fn range_here(font: &Font, reaches: &[Reach], weight: &Weight, along: Option<usize>) -> Option<Vec<AxisRule>> {
    let reach = reaches.iter().find(|r| Some(r.axis) == along).or(reaches.first())?;
    let at = weight.location.get(reach.axis).copied().filter(|v| v.is_finite())?;
    let rule =
        if at <= reach.low + APART { AxisRule { min: None, max: Some(reach.low) } } else { AxisRule { min: Some(at.min(reach.high)), max: None } };
    let mut rules = vec![AxisRule::default(); font.axes.len()];
    *rules.get_mut(reach.axis)? = rule;
    Some(rules)
}

/// The place of a new in-between drawing: the held weight when it is calculated, else the middle to the next drawing of
/// the row.
fn place_between(cx: &PlaceCx<'_>, reaches: &[Reach], weight: &Weight) -> Option<Vec<f64>> {
    if reaches.is_empty() || weight.location.is_empty() {
        return None;
    }
    if weight.drawn.is_none() {
        return Some(weight.location.clone());
    }
    let doc = &cx.view.doc;
    let along = doc.along?;
    let reach = reaches.iter().find(|r| r.axis == along)?;
    let at = weight.location.get(along).copied()?;
    let drawn: Vec<f64> = doc.weights.iter().filter(|w| w.drawn.is_some()).filter_map(|w| w.location.get(along).copied()).collect();
    let above = drawn.iter().copied().filter(|v| *v > at + APART).min_by(f64::total_cmp);
    let next = above.or_else(|| drawn.iter().copied().filter(|v| *v < at - APART).max_by(f64::total_cmp))?;
    let mut place = weight.location.clone();
    *place.get_mut(along)? = reach.round((at + next) / 2.0, at.min(next), at.max(next));
    Some(place)
}

/// The place on `reach` that was typed into a field: `None` when it is no number, else the place, or none for an empty
/// field.
fn typed_place(text: &str, reach: &Reach) -> Option<Option<f64>> {
    let text = text.trim().replace(',', ".").replace('\u{2212}', "-");
    if text.is_empty() {
        return Some(None);
    }
    let seen = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
    reach.design(seen).map(Some)
}

/// What a row of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Rename,
    ToSketch,
    ToVersion,
    ToDrawing,
    /// To the drawing of another weight, by the place of its master.
    ToWeight(usize),
    /// Takes the chosen points of a version.
    UsePoints,
    Use,
    Alternate,
    Between,
    Version,
    Delete,
}

fn rows(ui: &mut Ui, list: &[Entry<Do>]) -> Option<Do> {
    entry_rows(ui, list).and_then(|i| list.get(i)).and_then(Entry::value).copied()
}

impl Layers {
    /// The reply to what was asked under [`TAG`]: the new drawing is shown as soon as it is there.
    pub fn answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let reply = match out {
            Ok(reply) => reply,
            Err(why) => {
                cx.say(why.clone());
                return;
            }
        };
        let rows = reply.get("layers").and_then(Value::as_array).into_iter().flatten();
        let mut layers: Vec<String> = rows.filter_map(|row| row.get("layer")?.as_str()).map(str::to_string).collect();
        if layers.is_empty() {
            layers.extend(reply.get("layer").and_then(Value::as_str).map(str::to_string));
        }
        self.new = Some(New { layers, passes: PASSES });
    }

    /// Shows the drawing that was just made. One made at a calculated weight is shown at the drawn weight it belongs to.
    pub(super) fn show_new(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph) {
        let Some(new) = self.new.take() else { return };
        let Some((drawn, nearest)) = cx.view.weight().map(|w| (w.drawn.clone(), w.nearest().map(str::to_string))) else { return };
        let of = |master: Option<&str>| glyph.layers.iter().find(|l| new.layers.contains(&l.id) && master.is_none_or(|m| m == l.master));
        if let Some(layer) = drawn.as_deref().and_then(|master| of(Some(master))) {
            edit_sketch(cx, false);
            cx.run("layers.select", json!({ "glyphs": [glyph.name], "layer": layer.id }));
            return;
        }
        if drawn.is_none()
            && let Some(layer) = nearest.as_deref().and_then(|master| of(Some(master))).or_else(|| of(None))
        {
            cx.hold_drawing(&layer.master);
        }
        if let Some(passes) = new.passes.checked_sub(1) {
            self.new = Some(New { passes, ..new });
            ui.ctx().request_repaint();
        }
    }

    /// Gives the held letter a drawing at the calculated weight one holds, and shows it. One that is there is only shown.
    pub fn draw_between(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.follow(cx);
        let doc = std::rc::Rc::clone(&cx.view.doc);
        let (Some(glyph), Some(weight)) = (doc.font.glyph(&cx.focus.glyph), cx.view.weight().cloned()) else { return };
        let there = glyph.layers.iter().find(|layer| stands_at(&doc.font, layer, &weight.location));
        let add = if let Some(layer) = there {
            Add::Show(vec![layer.id.clone()])
        } else {
            let mut params = json!({ "glyph": glyph.name, "location": location(&reaches(&doc.font), &weight.location) });
            let master = weight.nearest().filter(|master| glyph.layer(master).is_some());
            if let (Some(master), Some(params)) = (master, params.as_object_mut()) {
                params.insert("master".into(), json!(master));
            }
            Add::Ask("layers.addIntermediate", params)
        };
        self.add_drawing(ui, cx, &add);
    }

    /// Adds a drawing the `+` of the panel offered, and shows it.
    pub(super) fn add_drawing(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, add: &Add) {
        match add {
            Add::Ask(command, params) => cx.ask(TAG, command, params.clone()),
            Add::Show(layers) => {
                self.new = Some(New { layers: layers.clone(), passes: PASSES });
                ui.ctx().request_repaint();
            }
        }
    }
}

/// What adding a drawing does.
pub(super) enum Add {
    /// A command that makes it.
    Ask(&'static str, Value),
    /// It is there already.
    Show(Vec<String>),
}

/// The in-between drawing and the alternate one can add at the held weight, by their names.
pub(super) fn adds(cx: &PlaceCx<'_>, reaches: &[Reach], words: &PaneWords) -> Vec<(Add, String)> {
    let mut out = Vec::new();
    let font = &cx.view.doc.font;
    let (Some(glyph), Some(weight)) = (font.glyph(&cx.focus.glyph), cx.view.weight()) else { return out };
    // A weight that is drawn, but not in this letter.
    if weight.drawn.as_ref().is_some_and(|master| glyph.layer(master).is_none()) {
        return out;
    }
    if let Some(place) = place_between(cx, reaches, weight) {
        let mut params = json!({ "glyph": glyph.name, "location": location(reaches, &place) });
        if let (Some(master), Some(params)) = (weight.nearest(), params.as_object_mut()) {
            params.insert("master".into(), json!(master));
        }
        out.push((Add::Ask("layers.addIntermediate", params), words.add_between.as_str().to_string()));
    }
    if glyph.layers.iter().any(Layer::is_master_layer)
        && let Some(rules) = range_here(font, reaches, weight, cx.view.doc.along)
    {
        let there = alternates(glyph, &rules);
        let add = if there.is_empty() {
            Add::Ask("layers.setAlternate", json!({ "glyph": glyph.name, "allMasters": true, "ranges": ranges(font, &rules) }))
        } else {
            Add::Show(there)
        };
        out.push((add, words.add_alternate.as_str().to_string()));
    }
    out
}

/// Where the shown alternate or in-between drawing applies: from and to on each axis, or its place there.
pub(super) fn numbers(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, glyph: &Glyph, layer: &Layer, reaches: &[Reach], words: &PaneWords) {
    if !layer.info.attrs.axis_rules.is_empty() {
        for reach in reaches {
            range(ui, cx, font, glyph, layer, reach, words);
        }
    }
    if !layer.info.attrs.coordinates.is_empty() {
        for reach in reaches {
            place(ui, cx, font, glyph, layer, reach, words);
        }
    }
    ui.add_space(gap::S);
}

fn range(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, glyph: &Glyph, layer: &Layer, reach: &Reach, words: &PaneWords) {
    ui.add_space(gap::XS);
    note(ui, &reach.name);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let half = ((rect.width() - gap::L) / 2.0).max(1.0);
    let left = egui::Rect::from_min_size(rect.min, vec2(half, rect.height()));
    let right = egui::Rect::from_min_size(pos2(rect.right() - half, rect.top()), left.size());
    kit::say(ui, rect.center(), Align2::CENTER_CENTER, "\u{2013}", self::font(size::TEXT), Look::of(ui).quiet);
    let rule = rule_of(layer, reach.axis);
    let (from, to) = reach.span(rule);
    for (rect, first, now, title, empty) in
        [(left, true, from, words.from_on.as_str(), words.from.as_str()), (right, false, to, words.to_on.as_str(), words.to.as_str())]
    {
        let title = title.replace("{axis}", &reach.name);
        let id = cx.slot.with(("layers range", &layer.id, &reach.tag, first));
        let typed = kit::typed_number(ui, rect, id, &title, now.as_deref().unwrap_or_default(), empty, false);
        let Some(text) = typed.entered else { continue };
        let Some(value) = typed_place(&text, reach) else {
            cx.say(words.no_number.as_str().replace("{text}", &text));
            continue;
        };
        // The first number is the low end, unless the numbers a user sees fall as the design values rise.
        let next = if first != reach.falls() { AxisRule { min: value, ..rule } } else { AxisRule { max: value, ..rule } };
        if next.min.zip(next.max).is_some_and(|(min, max)| min > max) {
            cx.say(words.reversed.as_str().to_string());
            continue;
        }
        if next.min.is_some_and(|v| v > reach.high) || next.max.is_some_and(|v| v < reach.low) {
            let (low, high) = reach.span(AxisRule { min: Some(reach.low), max: Some(reach.high) });
            let ends = format!("{}\u{2013}{}", low.unwrap_or_default(), high.unwrap_or_default());
            cx.say(words.outside.as_str().replace("{ends}", &ends));
            continue;
        }
        let mut rules: Vec<AxisRule> = (0..font.axes.len()).map(|i| rule_of(layer, i)).collect();
        if let Some(slot) = rules.get_mut(reach.axis) {
            *slot = next;
        }
        let layers = alternates(glyph, &layer.info.attrs.axis_rules);
        cx.run("layers.setAlternate", json!({ "glyph": glyph.name, "layers": layers, "ranges": ranges(font, &rules) }));
    }
}

fn place(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, glyph: &Glyph, layer: &Layer, reach: &Reach, words: &PaneWords) {
    ui.add_space(gap::XS);
    note(ui, &reach.name);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let own = |axis: usize| layer.info.attrs.coordinates.get(axis).copied().flatten();
    let now = own(reach.axis).map(|v| reach.shown(v)).unwrap_or_default();
    // An empty field stands for the place of the weight the drawing belongs to.
    let usual = font.master(&layer.master).map(|m| reach.shown(axes::design_value(&m.location, reach.axis))).unwrap_or_default();
    let title = words.place_on.as_str().replace("{axis}", &reach.name);
    let id = cx.slot.with(("layers place", &layer.id, &reach.tag));
    let Some(text) = kit::typed_number(ui, rect, id, &title, &now, &usual, false).entered else { return };
    let Some(value) = typed_place(&text, reach) else {
        cx.say(words.no_number.as_str().replace("{text}", &text));
        return;
    };
    if value.is_some_and(|v| v < reach.low || v > reach.high) {
        let (low, high) = reach.span(AxisRule { min: Some(reach.low), max: Some(reach.high) });
        let ends = format!("{}\u{2013}{}", low.unwrap_or_default(), high.unwrap_or_default());
        cx.say(words.outside.as_str().replace("{ends}", &ends));
        return;
    }
    let mut coordinates = Map::new();
    for (i, axis) in font.axes.iter().enumerate() {
        let at = if i == reach.axis { value } else { own(i) };
        coordinates.insert(axis.tag.clone(), json!(at));
    }
    cx.run("layers.setIntermediate", json!({ "glyph": glyph.name, "layers": [layer.id], "coordinates": coordinates }));
}

/// The menu of a right click on the row `key` of a list of drawings. `master`: the drawing of the held weight.
pub(super) fn row_menu(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    (list, key): (&Response, &str),
    font: &Arc<Font>,
    glyph: &Arc<Glyph>,
    master: &str,
    words: &PaneWords,
) {
    let sketch = key == SKETCH;
    let id = if sketch || key == DRAWING { master } else { key };
    let Some(layer) = glyph.layers.iter().find(|l| l.id == id) else { return };
    let (version, special) = (!sketch && is_version(layer), !sketch && is_special(layer));
    let reaches = reaches(font);
    let weight = cx.view.weight().cloned();
    let rules = weight.as_ref().and_then(|w| range_here(font, &reaches, w, cx.view.doc.along));
    let place = weight.as_ref().and_then(|w| place_between(cx, &reaches, w));
    let filled =
        if sketch { layer.info.background.as_ref().is_some_and(|b| !b.shapes.is_empty() || !b.anchors.is_empty()) } else { !layer.shapes.is_empty() };
    let points = glyph.layer(master).filter(|_| version).and_then(|own| take::points(cx, glyph, own, None, &layer.id));
    let free = !glyph.info.locked;
    let runs = |what: Do| {
        free && match what {
            Do::Rename | Do::Use => version,
            Do::UsePoints => points.is_some(),
            Do::ToSketch | Do::ToWeight(_) => !sketch && filled,
            Do::ToVersion => !sketch,
            Do::ToDrawing => sketch && filled,
            Do::Alternate => version && rules.is_some(),
            Do::Between => version && place.is_some(),
            Do::Version => special,
            Do::Delete => version || special || (sketch && filled),
        }
    };
    let entry = |what: Do, words: &str| Entry::new(what, words.to_string()).enabled(runs(what));
    let mut copies = Vec::new();
    if sketch {
        copies.push(entry(Do::ToDrawing, words.to_drawing.as_str()));
    }
    copies.push(entry(Do::ToSketch, words.sketch.as_str()));
    copies.push(entry(Do::ToVersion, words.to_version.as_str()));
    let others = font.masters.iter().enumerate().filter(|(_, m)| m.id != layer.master && glyph.layer(&m.id).is_some());
    let others: Vec<Entry<Do>> = others.take(WEIGHTS).map(|(i, m)| entry(Do::ToWeight(i), font.master_name(m))).collect();
    if !others.is_empty() {
        copies.push(Entry::separator());
        copies.extend(others);
    }
    let kinds = [
        entry(Do::Alternate, words.to_alternate.as_str()),
        entry(Do::Between, words.to_between.as_str()),
        entry(Do::Version, words.to_version.as_str()),
    ];
    let turns = [Do::Alternate, Do::Between, Do::Version].into_iter().any(runs);
    let shown = Menu::context(words.row_menu.as_str().to_string(), list).show(ui, |ui, _| {
        let mut picked = rows(ui, &[entry(Do::Rename, words.rename.as_str())]);
        let _ = Menu::submenu_row_enabled(ui, words.copy_to.as_str().to_string(), free, |ui, _| {
            picked = picked.or(rows(ui, &copies));
        });
        if let Some(points) = &points {
            picked = picked.or(rows(ui, &[entry(Do::UsePoints, &points.words(words))]));
        }
        picked = picked.or(rows(ui, &[entry(Do::Use, words.use_letter.as_str())]));
        let _ = Menu::submenu_row_enabled(ui, words.turn_into.as_str().to_string(), turns, |ui, _| {
            picked = picked.or(rows(ui, &kinds));
        });
        picked.or(rows(ui, &[Entry::separator(), entry(Do::Delete, words.delete.as_str())]))
    });
    let Some(what) = shown.inner.flatten() else { return };
    let on = json!({ "glyph": glyph.name, "layer": master });
    match what {
        Do::Rename => request_rename(ui.ctx(), list.id, &key.to_string()),
        Do::ToSketch if layer.id == master => {
            cx.run("path.selectionToBackground", json!({ "glyph": glyph.name, "layer": master, "side": "foreground" }));
        }
        // Shapes are copied between drawings, not sketches: the sketch comes to the front for it.
        Do::ToSketch => {
            let copy = json!({ "glyphs": [glyph.name], "from": layer.id, "to": master });
            let steps = vec![step("path.swapWithBackground", on.clone()), step("edit.copyLayerToLayer", copy), step("path.swapWithBackground", on)];
            batch(cx, words.copy_to_sketch.as_str(), steps);
        }
        Do::ToVersion => {
            let name = next_name(glyph, words);
            let from: Vec<String> = if layer.is_master_layer() {
                glyph.layers.iter().filter(|l| l.is_master_layer() && font.master(&l.master).is_ok()).map(|l| l.id.clone()).collect()
            } else {
                together(glyph, &layer.id)
            };
            let of = |id: &String| glyph.layers.iter().find(|l| l.id == *id);
            let one = |l: &Layer| step("layers.addBackupLayer", json!({ "glyphs": [glyph.name], "master": l.master, "from": l.id, "name": name }));
            batch(cx, words.keep.as_str(), from.iter().filter_map(of).map(one).collect());
        }
        Do::ToDrawing => cx.run("path.selectionToBackground", json!({ "glyph": glyph.name, "layer": master, "side": "background" })),
        Do::ToWeight(at) => {
            if let Some(to) = font.masters.get(at) {
                cx.run("edit.copyLayerToLayer", json!({ "glyphs": [glyph.name], "from": layer.id, "to": to.id }));
            }
        }
        Do::UsePoints => {
            if let Some(points) = &points {
                take::some(cx, glyph, master, &layer.id, points);
            }
        }
        Do::Use => take::all(cx, glyph, &layer.id, words),
        Do::Alternate => {
            if let Some(rules) = rules {
                let layers = together(glyph, &layer.id);
                let params = json!({ "glyph": glyph.name, "layers": layers, "allMasters": true, "ranges": ranges(font, &rules) });
                cx.ask(TAG, "layers.setAlternate", params);
            }
        }
        Do::Between => {
            if let Some(place) = place {
                let params = json!({ "glyph": glyph.name, "layers": [layer.id], "coordinates": location(&reaches, &place) });
                cx.ask(TAG, "layers.setIntermediate", params);
            }
        }
        Do::Version => back_to_version(cx, glyph, layer, words),
        Do::Delete if sketch => cx.run("path.clearBackground", on),
        Do::Delete => delete(cx, glyph, &layer.id),
    }
}

/// Makes versions of the drawings that go together with `layer`. Those without a name get the next one, the same in every
/// weight.
fn back_to_version(cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer, words: &PaneWords) {
    let ids = together(glyph, &layer.id);
    let all: Vec<&Layer> = glyph.layers.iter().filter(|l| ids.contains(&l.id)).collect();
    let on = json!({ "glyph": glyph.name, "layers": ids });
    let mut steps = Vec::new();
    if all.iter().any(|l| !l.info.attrs.axis_rules.is_empty()) {
        steps.push(step("layers.clearAlternate", on.clone()));
    }
    if all.iter().any(|l| !l.info.attrs.coordinates.is_empty()) {
        steps.push(step("layers.clearIntermediate", on));
    }
    let name = next_name(glyph, words);
    let unnamed = all.iter().filter(|l| name_of(l).is_empty());
    steps.extend(unnamed.map(|l| step("layers.rename", json!({ "glyph": glyph.name, "layer": l.id, "name": name }))));
    batch(cx, words.to_version.as_str(), steps);
}

#[cfg(test)]
mod tests;
