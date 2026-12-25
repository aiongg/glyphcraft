//! Range and intermediate layers: adding one, and the numbers of the one shown.
//!
//! An alternate is one drawing for every weight, all with the same range, so it is made, changed and removed in all of
//! them together, as a saved version is by its name. Numbers are those a user of the font sees; the font keeps design
//! values.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::interp::Designspace;
use glyphcraft_model::{AxisRule, Font, Glyph, Layer, SmartPole, axes};
use glyphcraft_tools::Selection;
use serde_json::{Map, Value, json};

use super::{Chosen, Layers, PaneWords, StepWords, act, batch, step};
use super::{edit_sketch, has_place, is_version, name_of};
use crate::places::PlaceCx;
use crate::places::edit::refused;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Kind, Number, Section, Turn, follow, row, what};
use crate::places::kit::text::number;
use crate::places::shared::weights::Weight;

/// The tag of the commands whose new drawing is shown once it is there ([`PlaceCx::ask`]).
pub const TAG: &str = "layers.added";

/// How far two places on an axis lie apart at least.
const APART: f64 = 1e-6;
/// Passes a new drawing is waited for: the font and the row of weights follow a pass or two later.
const PASSES: u8 = 6;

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

    /// The ends of the axis as a user reads them, the smaller number first.
    fn ends(&self) -> (f64, f64) {
        let (a, b) = (self.map.to_user(self.low), self.map.to_user(self.high));
        (a.min(b), a.max(b))
    }

    /// From and to of `rule` as a user reads them. An open side reaches to the end of the axis.
    fn user_range(&self, rule: AxisRule) -> (f64, f64) {
        let (least, most) = self.ends();
        let seen = |v: Option<f64>, open: f64| v.map_or(open, |v| self.map.to_user(v));
        if self.falls() { (seen(rule.max, least), seen(rule.min, most)) } else { (seen(rule.min, least), seen(rule.max, most)) }
    }

    /// `rule` with its From (`first`), or else its To, where a user reads `v`. A side at the end of the axis is open.
    fn with(&self, rule: AxisRule, first: bool, v: f64) -> AxisRule {
        let at = self.design(v);
        // From is the low end, unless the numbers a user sees fall as the design values rise.
        if first != self.falls() {
            let min = at.filter(|at| *at > self.low).map(|at| at.min(rule.max.unwrap_or(f64::INFINITY)));
            AxisRule { min, ..rule }
        } else {
            let max = at.filter(|at| *at < self.high).map(|at| at.max(rule.min.unwrap_or(f64::NEG_INFINITY)));
            AxisRule { max, ..rule }
        }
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

fn rule_of(font: &Font, layer: &Layer, axis: usize) -> AxisRule {
    layer.info.attrs.axis_rules.at_place(&font.axes, axis)
}

fn same_rules(a: &[AxisRule], b: &[AxisRule]) -> bool {
    let at = |rules: &[AxisRule], i: usize| rules.get(i).copied().unwrap_or_default();
    (0..a.len().max(b.len())).all(|i| at(a, i) == at(b, i))
}

/// What an alternate or in-between drawing is called: its kind, and where it applies.
pub fn name(font: &Font, reaches: &[Reach], layer: &Layer, words: &PaneWords) -> (String, String) {
    let attrs = &layer.info.attrs;
    let reach = |axis: usize| reaches.iter().find(|r| r.axis == axis);
    let (mut kind, mut applies) = (String::new(), String::new());
    if !attrs.axis_rules.is_empty() {
        let ranges = attrs.axis_rules.in_order(&font.axes);
        let ranges = ranges.iter().enumerate().filter_map(|(i, rule)| {
            let span = reach(i).map_or_else(|| (rule.min.map(number), rule.max.map(number)), |r| r.span(*rule));
            let range = match span {
                (Some(from), Some(to)) => format!("{from}\u{2013}{to}"),
                (Some(from), None) => format!("\u{2265} {from}"),
                (None, Some(to)) => format!("\u{2264} {to}"),
                (None, None) => return None,
            };
            Some(format!("{} {range}", axis_name(font, i)))
        });
        (kind, applies) = (words.range.as_str().to_string(), ranges.collect::<Vec<_>>().join(", "));
    }
    if !attrs.coordinates.is_empty() {
        let places = attrs.coordinates.in_order(&font.axes);
        let places = places.iter().enumerate().filter_map(|(i, v)| {
            let shown = v.map(|v| reach(i).map_or_else(|| number(v), |r| r.shown(v)))?;
            Some(format!("{} {shown}", axis_name(font, i)))
        });
        let places = places.collect::<Vec<_>>().join(", ");
        if kind.is_empty() {
            (kind, applies) = (words.intermediate.as_str().to_string(), places);
        } else {
            applies = format!("{applies} \u{00B7} {}", words.between.fill(&[("where", places.as_str())]));
        }
    }
    if !attrs.smart_poles.is_empty() {
        let end = |p: &SmartPole| {
            let word = if p.top { &words.end_max } else { &words.end_min };
            word.fill(&[("property", p.property.as_str())])
        };
        let ends = attrs.smart_poles.iter().map(end).collect::<Vec<_>>().join(", ");
        if kind.is_empty() {
            (kind, applies) = (words.smart.as_str().to_string(), ends);
        } else {
            applies = format!("{applies} \u{00B7} {ends}");
        }
    }
    if kind.is_empty() {
        let own = name_of(layer);
        kind = if own.is_empty() { words.other.as_str() } else { own }.to_string();
    }
    (kind, applies)
}

/// Whether `layer` is the in-between drawing at `place`, a design value for each axis of the font.
fn stands_at(font: &Font, layer: &Layer, place: &[f64]) -> bool {
    let there = |(axis, v): (usize, &f64)| place_on(font, layer, axis).is_some_and(|own| (own - v).abs() < APART);
    is_between(layer) && place.iter().enumerate().all(there)
}

/// The alternates of the range `rules`, in every weight.
fn alternates(font: &Font, glyph: &Glyph, rules: &[AxisRule]) -> Vec<String> {
    let own = |l: &Layer| same_rules(&l.info.attrs.axis_rules.in_order(&font.axes), rules);
    let fits = |l: &&Layer| !l.is_master_layer() && !l.info.attrs.axis_rules.is_empty() && own(l);
    glyph.layers.iter().filter(fits).map(|l| l.id.clone()).collect()
}

/// The drawings that are renamed, used and removed together with `id`: the versions of its name, or the alternates of its
/// range, in every weight. An in-between drawing stands alone, also one of an alternate.
pub fn together(font: &Font, glyph: &Glyph, id: &str) -> Vec<String> {
    let Some(layer) = glyph.layers.iter().find(|l| l.id == id) else { return Vec::new() };
    let attrs = &layer.info.attrs;
    if !attrs.axis_rules.is_empty() && attrs.coordinates.is_empty() && !layer.is_master_layer() {
        return alternates(font, glyph, &attrs.axis_rules.in_order(&font.axes));
    }
    let name = name_of(layer);
    let named = is_version(layer) && !name.is_empty();
    let fits = |l: &&Layer| l.id == id || (named && is_version(l) && name_of(l) == name);
    glyph.layers.iter().filter(fits).map(|l| l.id.clone()).collect()
}

/// The name of a version kept now, in English like every name the app gives in the font.
pub fn next_name(glyph: &Glyph) -> String {
    let now = crate::app::clock::local_day_and_minute();
    version_name(PaneWords::english().version.as_str(), now.as_deref(), |name| glyph.layers.iter().any(|l| name_of(l) == name))
}

/// `word` with the time `when` for its `{when}`, and a number after it when that name is `taken`: versions of one name go
/// together ([`together`]). Without a time, on the web, versions are counted.
pub fn version_name(word: &str, when: Option<&str>, taken: impl Fn(&str) -> bool) -> String {
    let Some(when) = when else {
        return (1u32..).map(|n| word.replace("{when}", &n.to_string())).find(|name| !taken(name)).unwrap_or_default();
    };
    let name = word.replace("{when}", when);
    if !taken(&name) {
        return name;
    }
    (2u32..).map(|n| format!("{name} ({n})")).find(|name| !taken(name)).unwrap_or_default()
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

impl Layers {
    /// The reply to what was asked under [`TAG`]: the new drawing is shown as soon as it is there.
    pub fn answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let reply = match out {
            Ok(reply) => reply,
            Err(why) => {
                let why = refused(cx, why);
                cx.say(why);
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

    /// Shows the drawing that was just made or asked for. One of another weight, as one made at a calculated weight is, is
    /// shown at the drawn weight it belongs to.
    pub(super) fn show_new(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph) {
        let Some(new) = self.new.take() else { return };
        let Some((drawn, nearest)) = cx.view.weight().map(|w| (w.drawn.clone(), w.nearest().map(str::to_string))) else { return };
        let of = |master: Option<&str>| glyph.layers.iter().find(|l| new.layers.contains(&l.id) && master.is_none_or(|m| m == l.master));
        if let Some(layer) = drawn.as_deref().and_then(|master| of(Some(master))) {
            edit_sketch(cx, false);
            cx.run("layers.select", json!({ "glyphs": [glyph.name], "layer": layer.id }));
            act::select(cx, Selection::new());
            self.rows.clear();
            self.selected = has_place(layer).then(|| Chosen::Range(layer.id.clone()));
            return;
        }
        if let Some(layer) = nearest.as_deref().and_then(|master| of(Some(master))).or_else(|| of(None)) {
            cx.move_to_master(&layer.master);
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
        let (Some(glyph), Some(weight)) = (doc.font.glyph(&cx.glyph), cx.view.weight().cloned()) else { return };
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

/// The in-between drawing that stands already where [`place_between`] would put a new one.
pub(super) fn standing<'g>(font: &Font, glyph: &'g Glyph, cx: &PlaceCx<'_>, reaches: &[Reach]) -> Option<&'g Layer> {
    let place = place_between(cx, reaches, cx.view.weight()?)?;
    glyph.layers.iter().find(|layer| stands_at(font, layer, &place))
}

/// The in-between drawing and the alternate one can add at the held weight, by their names.
pub(super) fn adds(cx: &PlaceCx<'_>, reaches: &[Reach], words: &PaneWords) -> Vec<(Add, String)> {
    let mut out = Vec::new();
    let font = &cx.view.doc.font;
    let (Some(glyph), Some(weight)) = (font.glyph(&cx.glyph), cx.view.weight()) else { return out };
    // A weight that is drawn, but not in this letter.
    if weight.drawn.as_ref().is_some_and(|master| glyph.layer(master).is_none()) {
        return out;
    }
    if let Some(place) = place_between(cx, reaches, weight) {
        let mut params = json!({ "glyph": glyph.name, "location": location(reaches, &place) });
        if let (Some(master), Some(params)) = (weight.nearest(), params.as_object_mut()) {
            params.insert("master".into(), json!(master));
        }
        let there = standing(font, glyph, cx, reaches).map(|layer| Add::Show(vec![layer.id.clone()]));
        let add = there.unwrap_or(Add::Ask("layers.addIntermediate", params));
        out.push((add, words.add_between.as_str().to_string()));
    }
    if glyph.layers.iter().any(Layer::is_master_layer)
        && let Some(rules) = range_here(font, reaches, weight, cx.view.doc.along)
    {
        let there = alternates(font, glyph, &rules);
        let add = if there.is_empty() {
            Add::Ask("layers.setAlternate", json!({ "glyph": glyph.name, "allMasters": true, "ranges": ranges(font, &rules) }))
        } else {
            Add::Show(there)
        };
        out.push((add, words.add_alternate.as_str().to_string()));
    }
    out
}

impl Layers {
    /// Card L5: where the range or intermediate drawing `id` applies.
    pub(crate) fn range_form(&mut self, ui: &mut Ui, id: &str, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let Some(glyph) = font.glyph(&cx.glyph).cloned() else { return };
        let Some(layer) = glyph.layers.iter().find(|l| l.id == id) else { return };
        let words = Env::of(ui).words::<PaneWords>();
        let reaches = reaches(&font);
        let off = glyph.info.locked;
        let (ranged, placed) = (!layer.info.attrs.axis_rules.is_empty(), !layer.info.attrs.coordinates.is_empty());
        let (icon, title) = if ranged { (Icon::Range, words.range.as_str()) } else { (Icon::Axis, words.intermediate.as_str()) };
        what(ui, Kind::Icon(icon), title, "", Vec::new());
        if ranged {
            for reach in &reaches {
                let mut turned = None;
                ui.push_id(("range", &reach.tag), |ui| {
                    Section::new("range.axis", &reach.name)
                        .show(ui, cx, |ui, _| turned = from_to(ui, reach, rule_of(&font, layer, reach.axis), off, &words));
                });
                let Some((first, turn)) = turned else { continue };
                // On its way the range may become that of another drawing, which stays what it is.
                let before = self.counted(&turn, &glyph);
                follow(cx, StepWords::english().change_range.as_str(), turn, |v| set_range(&font, &before, id, reach, first, v));
            }
        }
        if placed {
            let turned = Section::bare(ui, "range.place", |ui| {
                let mut turned = None;
                for reach in &reaches {
                    let field = row(ui, &reach.name);
                    let name = words.place_on.fill(&[("axis", reach.name.as_str())]);
                    let now = place_on(&font, layer, reach.axis).map(|at| reach.map.to_user(at));
                    let (least, most) = reach.ends();
                    if let Some(turn) = Number::new(&name, now).range(least..=most).off(off).show(ui, field) {
                        turned = Some((reach, turn));
                    }
                }
                turned
            });
            if let Some((reach, turn)) = turned {
                follow(cx, StepWords::english().change_place.as_str(), turn, |v| {
                    let own = |axis: usize| layer.info.attrs.coordinates.at_place(&font.axes, axis);
                    let at = |axis: usize| if axis == reach.axis { reach.design(v) } else { own(axis) };
                    let places: Map<String, Value> = font.axes.iter().enumerate().map(|(axis, a)| (a.tag.clone(), json!(at(axis)))).collect();
                    CommandRef::with_params("layers.setIntermediate", json!({ "glyph": glyph.name, "layers": [id], "coordinates": places }))
                });
            }
        }
    }
}

/// The place of the in-between drawing `layer` on an axis: its own, or that of the weight it belongs to.
fn place_on(font: &Font, layer: &Layer, axis: usize) -> Option<f64> {
    let own = layer.info.attrs.coordinates.at_place(&font.axes, axis);
    own.or_else(|| font.master(&layer.master).ok().map(|m| m.location.design(&font.axes, axis)))
}

/// Whether `layer` is an in-between drawing, which stands at a place of its own.
fn is_between(layer: &Layer) -> bool {
    !layer.info.attrs.coordinates.is_empty() && layer.info.attrs.axis_rules.is_empty()
}

/// The in-between drawing the canvas is to show of the letter one holds, whatever weight is held.
fn picked<'f>(font: &'f Font, cx: &mut PlaceCx<'_>) -> Option<&'f Layer> {
    let glyph = font.glyph(&cx.glyph)?;
    let id = super::shown(font, cx, glyph)?;
    glyph.layers.iter().find(|layer| layer.id == id && is_between(layer))
}

/// Where the in-between drawing stands that shows in place of the one of the held weight, a design value for each axis.
pub fn place_shown(cx: &mut PlaceCx<'_>) -> Option<Vec<f64>> {
    let font = Arc::clone(&cx.view.doc.font);
    let layer = picked(&font, cx)?;
    if cx.view.weight()?.drawn.as_deref() != Some(layer.master.as_str()) {
        return None;
    }
    (0..font.axes.len()).map(|axis| place_on(&font, layer, axis)).collect()
}

/// The weight of the master `id` was chosen: the letter shows its drawing, and not the in-between one of that master.
pub fn show_own(cx: &mut PlaceCx<'_>, id: &str) {
    let font = Arc::clone(&cx.view.doc.font);
    if picked(&font, cx).is_some_and(|layer| layer.master == id) {
        let glyph = Arc::clone(&cx.glyph);
        cx.run("layers.select", json!({ "glyphs": [&*glyph], "layer": id }));
    }
}

/// The fields From and To of `rule`, and what was done with one of them: `true` with From.
fn from_to(ui: &mut Ui, reach: &Reach, rule: AxisRule, off: bool, words: &PaneWords) -> Option<(bool, Turn<f64>)> {
    let ((from, to), (least, most)) = (reach.user_range(rule), reach.ends());
    let mut turned = None;
    // From goes no further than To, and To begins at From.
    for (first, label, title, now, ends) in [(true, &words.from, &words.from_on, from, least..=to), (false, &words.to, &words.to_on, to, from..=most)]
    {
        let field = row(ui, label.as_str());
        let name = title.fill(&[("axis", reach.name.as_str())]);
        if let Some(turn) = Number::new(&name, Some(now)).range(ends).off(off).show(ui, field) {
            turned = Some((first, turn));
        }
    }
    turned
}

/// Sets From (`first`) or To of the alternate `id` of `glyph` on one axis, in every weight.
fn set_range(font: &Font, glyph: &Glyph, id: &str, reach: &Reach, first: bool, v: f64) -> CommandRef {
    let old = glyph.layers.iter().find(|l| l.id == id).map(|l| l.info.attrs.axis_rules.clone()).unwrap_or_default();
    let mut rules: Vec<AxisRule> = (0..font.axes.len()).map(|i| old.at_place(&font.axes, i)).collect();
    if let Some(rule) = rules.get_mut(reach.axis) {
        *rule = reach.with(*rule, first, v);
    }
    let layers = alternates(font, glyph, &old.in_order(&font.axes));
    CommandRef::with_params("layers.setAlternate", json!({ "glyph": glyph.name, "layers": layers, "ranges": ranges(font, &rules) }))
}

/// Makes versions of the drawings that go together with `layer`. Those without a name get the next one, the same in every
/// weight.
pub(super) fn back_to_version(cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer) {
    let ids = together(&cx.view.doc.font, glyph, &layer.id);
    let all: Vec<&Layer> = glyph.layers.iter().filter(|l| ids.contains(&l.id)).collect();
    let on = json!({ "glyph": glyph.name, "layers": ids });
    let mut steps = Vec::new();
    if all.iter().any(|l| !l.info.attrs.axis_rules.is_empty()) {
        steps.push(step("layers.clearAlternate", on.clone()));
    }
    if all.iter().any(|l| !l.info.attrs.coordinates.is_empty()) {
        steps.push(step("layers.clearIntermediate", on));
    }
    let name = next_name(glyph);
    let unnamed = all.iter().filter(|l| name_of(l).is_empty());
    steps.extend(unnamed.map(|l| step("layers.rename", json!({ "glyph": glyph.name, "layer": l.id, "name": name }))));
    batch(cx, PaneWords::english().to_version.as_str(), steps);
}
