//! Adding a weight. Beyond the drawings it begins as the engine draws it from two of them, so that it blends with them;
//! a font with one drawing gets a second one, made from the first with thicker or thinner strokes. Between two weights
//! it is a style that is calculated.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::stem_width;
use glyphcraft_model::{Font, Instance, Layer, Master, axes};
use serde_json::{Map, Value, json};

use super::axis::{APART, Axis};
use super::edit::{batch, step};
use super::family::Family;
use super::stem::Stems;
use super::{WeightsWords, family, fill, names, step_name};
use crate::app::tongue::Tongue;
use crate::places::edit::space::sides::monospaced;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// How much thicker a stroke is a hundred steps further on.
const RATIO: f64 = 1.2;
/// How much of the counter of a plain letter thicker strokes take, and of the room beside it where the letters keep their
/// width. The counter of the n is a quarter to a third smaller in the Bold of Oswald and Inter than in their Regular.
const OF_COUNTER: f64 = 0.4;
const OF_SIDES: f64 = 0.5;
/// The least part of a step that is made however little room there is: a Bold has to look like one.
const LEAST: f64 = 0.5;
/// How much of the change of an upright stroke a level one gets: 0.7 from the Regular to the Bold of Oswald and Inter.
pub(super) const LEVEL: f64 = 0.7;
/// The stroke of a font that has no letter to measure, as a part of the em.
const STEM: f64 = 0.08;
/// Most letters that are made thicker in one go.
const MAX_LETTERS: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Heavier,
    Lighter,
    Between,
}

/// What becomes of the room beside the letters when a second drawing gets thicker or thinner strokes from the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    /// It stays, and every letter gets wider or narrower by as much as a stem does. The sides of the n in the Bold of Oswald
    /// and Inter are a twentieth and a fifth smaller than in their Regular, and most of what the stems gain makes it wider.
    #[default]
    Stay,
    /// The strokes grow into it and into the letter, and every letter stays as wide as it is.
    Give,
}

/// A weight one can add.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    /// The number apps know it by.
    pub class: f64,
    /// Its place on the weight axis.
    pub at: f64,
    /// The calculated style that is this weight already, by its place in the font: it gets the drawing, and no other is added.
    pub style: Option<usize>,
    how: How,
}

#[derive(Clone, Debug, PartialEq)]
enum How {
    /// A calculated style.
    Style,
    /// A drawing beyond the others, begun from them.
    Beyond,
    /// A second drawing, begun from the only one, which lies at this place and has this number.
    Second { here: f64, class: f64 },
}

/// A command that adds a weight, and which of its steps makes what is added.
pub struct Adding {
    pub command: CommandRef,
    pub step: usize,
}

/// What the letter a font is judged by says of its strokes: how thick they are, the room between them, and the room beside the
/// letter that one stroke has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Plain {
    stem: Option<f64>,
    counter: Option<f64>,
    side: Option<f64>,
}

/// How much thicker strokes get from the number `class` to `to`, in units; less than nothing for thinner ones.
fn amount(plain: Plain, em: f64, class: f64, to: f64, sides: Sides) -> f64 {
    let wanted = plain.stem.unwrap_or(em * STEM) * (RATIO.powf((to - class) / 100.0) - 1.0);
    // Half of it goes into the counter from either side, and half outward, which is into the room beside a letter that stays as
    // wide as it is.
    let side = plain.side.filter(|_| sides == Sides::Give);
    let rooms = [plain.counter.map(|v| v * OF_COUNTER), side.map(|v| 2.0 * v * OF_SIDES)];
    let most = rooms.into_iter().flatten().fold(wanted, f64::min).max(wanted * LEAST);
    (if wanted > 0.0 { most } else { wanted }).round().clamp(-1000.0, 1000.0)
}

/// The usual weight after `from` on the way out, and past the usual ones a step of a hundred.
fn further(from: f64, heavier: bool) -> Option<f64> {
    let usual = || names::USUAL.iter().map(|(class, _)| *class);
    if heavier {
        usual().find(|c| *c > from + 25.0).or((from <= 975.0).then(|| (from + 100.0).min(1000.0)))
    } else {
        usual().rfind(|c| *c < from - 25.0).or((from >= 20.0).then(|| (from / 2.0).round()))
    }
}

/// Where the value `class` lies, seen from a drawing at `from`, on an axis with the map `map`. The map goes on beyond its ends
/// at the pace it has between them, and beyond a drawing that lies past its end from there.
fn mapped(map: &axes::Mapping, from: f64, class: f64) -> f64 {
    let (Some(first), Some(last)) = (map.pairs().first(), map.pairs().last()) else { return class };
    if class >= first.0 && class <= last.0 {
        return map.to_design(class);
    }
    let pace = if last.0 - first.0 > APART { (last.1 - first.1) / (last.0 - first.0) } else { 1.0 };
    let (number, heavier) = (map.to_user(from), class > last.0);
    let past = if heavier { number > last.0 && class > number } else { number < first.0 && class < number };
    let end = if past {
        (number, from)
    } else if heavier {
        *last
    } else {
        *first
    };
    (end.1 + (class - end.0) * pace).round()
}

/// Whether `at` lies past the drawing at `from`: no weight goes between two drawings, or onto one, as one beyond them. A map
/// that turns back or stands still has no place for it.
fn past(from: f64, at: f64, heavier: bool) -> bool {
    if heavier { at - from > APART } else { from - at > APART }
}

/// The map the font itself gives its weight axis. `None` without one, or without the axis.
fn own_map(font: &Font) -> Option<axes::Mapping> {
    let axis = font.axes.iter().position(|a| a.tag == "wght")?;
    axes::mapping_parameter(font, "wght").filter(|own| !own.is_empty()).map(|_| axes::mapping(font, axis))
}

/// The step that takes the font's own map as far as `plan`. `None` where it reaches there, and without one.
fn new_end(font: &Font, plan: &Plan) -> Option<Value> {
    own_map(font).filter(|map| plan.class < map.minimum() || plan.class > map.maximum())?;
    Some(step("axisMappings.addPoint", json!({ "axis": "wght", "internal": plan.at, "external": plan.class })))
}

/// `plan`, or the calculated style that is this weight already: one past the drawing at `from` whose number is that of the
/// plan, or that lies at its place. The new drawing takes the name and the place of the style.
fn or_style(doc: &Doc, plan: Plan, from: f64, heavier: bool) -> Plan {
    let font = &doc.font;
    let axis = font.axes.iter().position(|a| a.tag == "wght");
    let Some((axis, start)) = axis.zip(doc.weights.get(doc.start)) else { return plan };
    let at = |i: &Instance| i.location.design(&font.axes, axis);
    let beside = |i: &Instance| {
        (0..font.axes.len()).any(|k| k != axis && (i.location.design(&font.axes, k) - axes::design_value(&start.location, k)).abs() >= APART)
    };
    let map = axes::mapping(font, axis);
    let ends = map.pairs().iter().fold((f64::MAX, f64::MIN), |(low, high), (_, d)| (low.min(*d), high.max(*d)));
    // Past its ends a map gives no number: there it is the one the style states, if that lies past them too.
    let number = |i: &Instance| match at(i) {
        v if v > ends.1 => axes::instance_stated_value(font, axis, i).filter(|n| *n > map.maximum()),
        v if v < ends.0 => axes::instance_stated_value(font, axis, i).filter(|n| *n < map.minimum()),
        _ => Some(axes::instance_axis_value(font, axis, i)),
    };
    let is_it = |i: &Instance| number(i).is_some_and(|n| (n - plan.class).abs() < 0.5) || (at(i) - plan.at).abs() < APART;
    let styles = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none() && !i.name.trim().is_empty());
    let found = styles.filter(|(_, i)| !beside(i) && past(from, at(i), heavier) && is_it(i));
    let off = |i: &Instance| (at(i) - plan.at).abs();
    match found.min_by(|(_, a), (_, b)| off(a).total_cmp(&off(b))) {
        Some((n, i)) => {
            let class = number(i).unwrap_or(plan.class).clamp(1.0, 1000.0);
            Plan { name: i.name.clone(), class, at: at(i), style: Some(n), how: plan.how }
        }
        None => plan,
    }
}

/// The weight `which` asks for, `None` where the font has no room for one. `held` is the held weight of the row.
pub fn plan(doc: &Doc, which: Which, held: usize) -> Option<Plan> {
    let font = &doc.font;
    let weight_axis = font.axes.iter().position(|a| a.tag == "wght");
    let row = Axis::of(doc).filter(|a| Some(a.index) == weight_axis);
    if which == Which::Between {
        let row = row?;
        let next = if held + 1 < doc.weights.len() { held } else { held.checked_sub(1)? };
        let (a, b) = (row.value(doc.weights.get(next)?), row.value(doc.weights.get(next + 1)?));
        if b - a < 2.0 {
            return None;
        }
        let (from, to) = (row.shown(a), row.shown(b));
        let middle = (from + to) / 2.0;
        let usual = names::USUAL.iter().map(|(c, _)| *c).filter(|c| *c > from + 1.0 && *c < to - 1.0);
        let class = usual.min_by(|x, y| (x - middle).abs().total_cmp(&(y - middle).abs())).unwrap_or(middle).round().clamp(1.0, 1000.0);
        let at = Some(row.design(class)).filter(|v| *v > a + APART && *v < b - APART).unwrap_or((a + b) / 2.0);
        return Some(Plan { name: names::suggest(font, class), class, at, style: None, how: How::Style });
    }
    let heavier = which == Which::Heavier;
    if let Some(row) = row.filter(|a| a.high - a.low > APART) {
        let (low, high) = (row.shown(row.low), row.shown(row.high));
        let (end, from) = if heavier { (row.high, high) } else { (row.low, low) };
        let class = further(from, heavier)?;
        // The numbers go on beyond the end at the pace they have between the ends.
        let pace = if high - low > APART { (row.high - row.low) / (high - low) } else { 1.0 };
        let at = own_map(font).map_or_else(|| (end + (class - from) * pace).round(), |map| mapped(&map, end, class));
        let new = Plan { name: names::suggest(font, class), class, at, style: None, how: How::Beyond };
        return Some(or_style(doc, new, end, heavier)).filter(|plan| past(end, plan.at, heavier));
    }
    // Several drawings without an axis have no order one could go on from.
    if font.axes.is_empty() && font.masters.len() != 1 {
        return None;
    }
    let start = doc.weights.get(doc.start)?;
    let master = font.master(start.drawn.as_ref()?).ok()?;
    let own = font.instances.iter().filter(|i| i.kind.is_none());
    let instance =
        own.clone().find(|i| family::same(&family::full(font, &i.location), &family::full(font, &master.location))).or_else(|| own.clone().next());
    // The map says which number the drawing has, and where the new one goes.
    let map = own_map(font);
    let stated = map.as_ref().zip(weight_axis).map(|(map, i)| map.to_user(master.location.design(&font.axes, i)).clamp(1.0, 1000.0));
    let by_name = || instance.map(|i| axes::instance_class_value(i, "wght")).or_else(|| names::class_of(font.master_name(master)));
    let class = stated.or_else(by_name).unwrap_or(400.0);
    let to = match (heavier, class) {
        (true, c) if c < 675.0 => 700.0,
        (false, c) if c > 325.0 => 300.0,
        _ => further(class, heavier)?,
    };
    let here = weight_axis.map_or(class, |i| master.location.design(&font.axes, i));
    let at = map.map_or(here + to - class, |map| mapped(&map, here, to));
    let new = Plan { name: names::suggest(font, to), class: to, at, style: None, how: How::Second { here, class } };
    Some(or_style(doc, new, here, heavier)).filter(|plan| past(here, plan.at, heavier))
}

/// What one can add beside the weight `held` of the row, with the words for it. A second drawing is offered with either
/// kind of sides; in a font with one width for every letter it keeps that.
pub fn choices(doc: &Doc, held: usize, words: &WeightsWords) -> Vec<((Which, Sides), String)> {
    let kinds = [(Which::Heavier, &words.heavier), (Which::Lighter, &words.lighter), (Which::Between, &words.in_between)];
    let mut out = Vec::new();
    for (which, text) in kinds {
        let Some(plan) = plan(doc, which, held) else { continue };
        let text = |name: &str| fill(text.as_str(), "name", name);
        let second = matches!(plan.how, How::Second { .. });
        let give = second.then(|| {
            let row = names::row(&plan.name, |name| fill(words.with_widths.as_str(), "weight", &text(name)));
            ((which, Sides::Give), row)
        });
        if !second || !monospaced(&doc.font) {
            out.push(((which, Sides::Stay), names::row(&plan.name, text)));
        }
        out.extend(give);
    }
    out
}

/// The plan for `which` with the command that adds its style, or why it cannot be done here. `None` where the font has no room for it.
pub fn ready(view: &View, (which, sides): (Which, Sides), held: usize, stems: &Stems, t: &Tongue) -> Option<Result<(Plan, Adding), String>> {
    let doc = &view.doc;
    let plan = plan(doc, which, held)?;
    if too_many(doc, &plan) {
        return Some(Err(t.words::<WeightsWords>().too_many.text(MAX_LETTERS as u64, &t.count(MAX_LETTERS))));
    }
    let start = view.at(doc.start);
    let plain = scripts::plain_letter(doc).map(|name| {
        let letter = start.get(&name);
        let stem = stems.of(&letter, start.em());
        // A letter without strokes, such as a box, says nothing of the room either.
        let strokes = stem.is_some();
        Plain {
            stem,
            counter: stem_width::counter(&letter.outline).filter(|_| strokes),
            side: strokes.then(|| (letter.left() + letter.right()) / 2.0),
        }
    });
    let label = step_name(WeightsWords::english().add_step.as_str(), "name", &plan.name);
    let adding = adding(doc, &plan, sides, plain.unwrap_or_default(), &label)?;
    Some(Ok((plan, adding)))
}

/// Where the weight of `plan` lies on every axis once it is added.
pub fn place(doc: &Doc, plan: &Plan) -> Vec<f64> {
    let mut place = doc.weights.get(doc.start).map(|w| w.location.clone()).unwrap_or_default();
    match doc.font.axes.iter().position(|a| a.tag == "wght") {
        Some(i) => {
            if let Some(slot) = place.get_mut(i) {
                *slot = plan.at;
            }
        }
        // The axis is added after the others.
        None => place.push(plan.at),
    }
    place
}

/// A style where the row of weights is held, by its name and the command that adds it. `None` where there is one.
pub fn here(doc: &Doc, family: &Family, held: usize) -> Option<(String, Adding)> {
    let font = &doc.font;
    let weight = doc.weights.get(held)?;
    let own = || family.styles.iter().filter(|s| s.row == Some(held));
    if own().any(|s| s.instance.is_some()) {
        return None;
    }
    let name = own().next().map_or_else(|| between(doc, weight), |s| s.weight.name.clone());
    let name = if name.trim().is_empty() { "Regular".to_string() } else { name };
    let at = |tag: &str| {
        let i = font.axes.iter().position(|a| a.tag == tag)?;
        Some((i, axes::design_value(&weight.location, i)))
    };
    // The number of the same weight at another width, else that of the place.
    let mut of_place = None;
    let class = match at("wght") {
        Some((i, v)) => {
            let alike = |s: &&family::Style| s.instance.is_some() && (axes::design_value(&s.weight.location, i) - v).abs() < APART;
            family.styles.iter().find(alike).map_or_else(|| *of_place.insert(axes::mapping(font, i).to_user(v)), |s| s.class)
        }
        None => names::class_of(&name).unwrap_or(400.0),
    };
    let label = step_name(WeightsWords::english().add_step.as_str(), "name", &name);
    let mut steps = of_drawings(font);
    // The drawing one holds may be among those already, which are one for each master.
    let mut made = weight.drawn.as_ref().and_then(|id| font.masters.iter().position(|m| m.id == *id)).unwrap_or_default();
    if steps.is_empty() || weight.drawn.is_none() {
        made = steps.len();
        let place = places(font, &weight.location);
        // A drawing keeps the number of its value.
        match of_place.filter(|_| weight.drawn.is_none()) {
            Some(value) => steps.extend(named_style(font, &name, place, value)),
            None => steps.push(style(font, &name, place, class)),
        }
    }
    Some((name, Adding { command: batch(&label, steps), step: made }))
}

/// `style`, which adds the calculated style `name`, with a master at its place: it begins as the others blend there. What is
/// added is that master.
pub fn drawn(style: &Adding, name: &str) -> Adding {
    let params = &style.command.params;
    let mut steps = params.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    let made = steps.len();
    steps.push(step("font.instance.toMaster", json!({ "instance": { "name": name } })));
    Adding { command: batch(params.get("label").and_then(Value::as_str).unwrap_or_default(), steps), step: made }
}

/// The name for a style at `weight`, a calculated one the row names by its place: `Condensed Bold` beside the drawing
/// `Condensed`, else the place, with the nearest usual weight in place of its numbers.
fn between(doc: &Doc, weight: &Weight) -> String {
    let place = || {
        let text = weight.name.replace(" \u{b7} ", " ").replace(',', "");
        let (numbers, mut own): (Vec<&str>, Vec<&str>) = text.split_whitespace().partition(|word| word.parse::<f64>().is_ok());
        if numbers.is_empty() {
            return text;
        }
        let at = doc.font.axes.iter().position(|a| a.tag == "wght");
        let value = at.map_or(400.0, |i| axes::mapping(&doc.font, i).to_user(axes::design_value(&weight.location, i)));
        if own.iter().all(|word| names::class_of(word).is_none()) {
            own.push(names::nearest(value).1);
        }
        names::free(&doc.font, &own.join(" "))
    };
    let Some((usual, _)) = weight.name.split_once(" \u{b7} ") else { return place() };
    let Some(drawing) = doc.weights.iter().find(|w| w.drawn.is_some()) else { return place() };
    let mut own: Vec<&str> = drawing.name.split_whitespace().filter(|word| names::class_of(word).is_none()).collect();
    if own.is_empty() {
        return place();
    }
    own.push(usual);
    Some(own.join(" ")).filter(|name| !names::taken(&doc.font, name)).unwrap_or_else(place)
}

/// Whether the font has styles. Then only they become files, and a drawing without one does not.
pub fn has_styles(font: &Font) -> bool {
    font.instances.iter().any(|i| i.kind.is_none())
}

/// The steps that give every drawing a style, before the first style of a font is added: until then every drawing becomes
/// a file. None for a font with styles.
pub fn of_drawings(font: &Font) -> Vec<Value> {
    if has_styles(font) {
        return Vec::new();
    }
    let weight_axis = font.axes.iter().position(|a| a.tag == "wght");
    let one = |m: &Master| {
        let name = font.master_name(m);
        let class = weight_axis.map(|i| axes::mapping(font, i).to_user(m.location.design(&font.axes, i))).or_else(|| names::class_of(name));
        style(font, name, places(font, &family::full(font, &m.location)), class.unwrap_or(400.0))
    };
    font.masters.iter().map(one).collect()
}

/// A place as commands take it: by the tag of each axis.
pub fn places(font: &Font, location: &[f64]) -> Map<String, Value> {
    font.axes.iter().enumerate().map(|(i, axis)| (axis.tag.clone(), json!(axes::design_value(location, i)))).collect()
}

/// The step that adds a style, with the numbers apps know its weight and its width by.
pub fn style(font: &Font, name: &str, place: Map<String, Value>, class: f64) -> Value {
    let wide = font.axes.iter().position(|a| a.tag == "wdth").zip(place.get("wdth").and_then(Value::as_f64));
    let name = if name.trim().is_empty() { "Regular" } else { name };
    let mut params = json!({ "styleName": name, "axes": place, "weightClass": class.round().clamp(1.0, 1000.0) });
    if let (Some((i, v)), Some(params)) = (wide, params.as_object_mut()) {
        params.insert("widthClass".into(), json!(names::width_class(axes::mapping(font, i).to_user(v))));
    }
    step("font.instance.add", params)
}

/// The steps that add a style named by [`names::suggest`] at the value `value`. Its weight class is that of its name; the
/// place keeps its value where the map follows from the styles and would take the class for it.
pub fn named_style(font: &Font, name: &str, place: Map<String, Value>, value: f64) -> Vec<Value> {
    let (class, _) = names::nearest(value);
    let mut steps = vec![style(font, name, place, class)];
    let axis = font.axes.iter().find(|a| a.tag == "wght");
    let own = axes::mapping_parameter(font, "wght").is_some_and(|own| !own.is_empty());
    if let Some(axis) = axis.filter(|_| !own && (class - value).abs() >= 0.5) {
        let at = json!([{ "Axis": axis.name, "Location": value }]);
        steps.push(step(
            "font.customParameters.set",
            json!({ "scope": "instance", "targets": { "name": name }, "name": axes::AXIS_LOCATION, "value": at, "addMissing": true }),
        ));
    }
    steps
}

/// Whether the font has too many letters to begin the drawing here.
fn too_many(doc: &Doc, plan: &Plan) -> bool {
    matches!(plan.how, How::Second { .. }) && doc.font.glyphs.len() > MAX_LETTERS
}

/// The command that adds the weight, and its step that adds the style, or the drawing of a style that is there. `plain` is the n of the start.
fn adding(doc: &Doc, plan: &Plan, sides: Sides, plain: Plain, label: &str) -> Option<Adding> {
    let font = &doc.font;
    let start = doc.weights.get(doc.start)?;
    // Every other axis stays where the row of weights lies.
    let mut place = places(font, &start.location);
    place.insert("wght".into(), json!(plan.at));
    let added = style(font, &plan.name, place.clone(), plan.class);
    let mut steps = Vec::new();
    let made;
    match plan.how {
        How::Style => {
            steps.extend(of_drawings(font));
            made = steps.len();
            steps.extend(named_style(font, &plan.name, place, plan.class));
        }
        How::Beyond => {
            steps.extend(new_end(font, plan));
            steps.extend(of_drawings(font));
            made = steps.len();
            let style = match plan.style {
                Some(index) => json!({ "index": index }),
                None => {
                    steps.push(added);
                    json!({ "name": plan.name })
                }
            };
            steps.push(step("font.instance.toMaster", json!({ "instance": style })));
        }
        How::Second { here, class } => {
            let id = start.drawn.as_ref()?;
            steps.extend(new_end(font, plan));
            let styles: Vec<Value> =
                font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).map(|(i, _)| json!({ "index": i })).collect();
            if !font.axes.iter().any(|a| a.tag == "wght") {
                let all: Vec<Value> = font.masters.iter().map(|m| json!({ "id": m.id })).collect();
                steps.push(step("font.axes.add", json!({ "tag": "wght", "name": "Weight" })));
                steps.push(step("font.master.set", json!({ "masters": all, "axes": { "wght": here } })));
                if !styles.is_empty() {
                    steps.push(step("font.instance.set", json!({ "instances": styles, "axes": { "wght": here } })));
                }
            }
            if styles.is_empty() {
                for master in font.masters.iter() {
                    let mut at = places(font, &family::full(font, &master.location));
                    at.entry("wght").or_insert(json!(here));
                    let name = font.master_name(master);
                    let own = if master.id == *id { class } else { names::class_of(name).unwrap_or(class) };
                    steps.push(style(font, name, at, own));
                }
            }
            let amount = amount(plain, f64::from(font.units_per_em), class, plan.class, sides);
            let drawn = |is: &dyn Fn(&Layer) -> bool| -> Vec<&str> {
                font.glyphs.iter().filter(|g| g.layer(id).is_some_and(|l| !l.shapes.is_empty() && is(l))).map(|g| g.name.as_str()).collect()
            };
            let letters = drawn(&|_| true);
            let mut thicker = Vec::new();
            if !letters.is_empty() && amount != 0.0 {
                let level = (amount * LEVEL).round();
                thicker.push(step(
                    "filter.changeWeight",
                    json!({ "glyphs": letters, "layer": "$master", "amount": amount, "horizontal": level, "counters": "squish" }),
                ));
                // A stroke grows by half on either side. Every letter gets the same, so that figures of one width still have
                // one. A mark without a width of its own keeps none, and none falls below nothing.
                let wide = drawn(&|l| l.width > 0.0 && l.width + amount > 0.0);
                if sides == Sides::Stay && !wide.is_empty() {
                    let left = (amount / 2.0).round();
                    for (command, more) in [("spacing.increaseLeftSidebearing", left), ("spacing.increaseRightSidebearing", amount - left)] {
                        thicker.push(step(command, json!({ "glyphs": wide, "layer": "$master", "amount": more, "keepComposites": true })));
                    }
                }
            }
            let drawn_at = steps.len();
            steps.push(step(
                "font.addVariation",
                json!({ "axis": "wght", "from": { "id": id }, "location": plan.at, "name": plan.name, "keepWidths": sides == Sides::Give, "commands": thicker }),
            ));
            // The style that is there already is no longer calculated once the drawing stands at its place.
            made = if plan.style.is_some() { drawn_at } else { steps.len() };
            if plan.style.is_none() {
                steps.push(added);
            }
        }
    }
    Some(Adding { command: batch(label, steps), step: made })
}
