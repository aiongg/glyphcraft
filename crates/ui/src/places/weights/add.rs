//! Adding a weight. Beyond the drawings it begins as the engine draws it from two of them, so that it blends with them;
//! a font with one drawing gets a second one, made from the first with thicker or thinner strokes. Between two weights
//! it is a style that is calculated.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::stem_width;
use glyphcraft_model::{Font, Layer, Master, axes};
use serde_json::{Map, Value, json};

use super::axis::{APART, Axis};
use super::edit::{batch, step};
use super::family::Family;
use super::stem::Stems;
use super::{WeightsWords, family, fill, names, step_name};
use crate::app::tongue::Tongue;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// How much thicker a stroke is a hundred steps further on.
const RATIO: f64 = 1.2;
/// How much of the counter of a plain letter, and of the room beside it, thicker strokes take where the letters keep their
/// width. The counter of the n is a quarter to a third smaller in the Bold of Oswald and Inter than in their Regular, and
/// those letters are wider too.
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
    /// The strokes grow into it and into the letter, and every letter stays as wide as it is.
    #[default]
    Give,
    /// It stays, and the letters get wider or narrower.
    Stay,
}

/// A weight one can add.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    /// The number apps know it by.
    pub class: f64,
    /// Its place on the weight axis.
    pub at: f64,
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
    let mut most = wanted;
    if sides == Sides::Give {
        // Half of it goes into the counter from either side, and half into the room at each side.
        let rooms = [plain.counter.map(|v| v * OF_COUNTER), plain.side.map(|v| 2.0 * v * OF_SIDES)];
        most = rooms.into_iter().flatten().fold(wanted, f64::min).max(wanted * LEAST);
    }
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
        return Some(Plan { name: names::suggest(font, class), class, at, how: How::Style });
    }
    let heavier = which == Which::Heavier;
    if let Some(row) = row.filter(|a| a.high - a.low > APART) {
        let (low, high) = (row.shown(row.low), row.shown(row.high));
        let (end, from) = if heavier { (row.high, high) } else { (row.low, low) };
        let class = further(from, heavier)?;
        // The numbers go on beyond the end at the pace they have between the ends.
        let pace = if high - low > APART { (row.high - row.low) / (high - low) } else { 1.0 };
        let mapped = axes::mapping_parameter(font, "wght").unwrap_or_default();
        let known = mapped.first().zip(mapped.last()).is_some_and(|(first, last)| class >= first.0 && class <= last.0);
        let at = if known { row.design(class) } else { (end + (class - from) * pace).round() };
        return Some(Plan { name: names::suggest(font, class), class, at, how: How::Beyond });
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
    let class = instance.map(|i| axes::instance_class_value(i, "wght")).or_else(|| names::class_of(font.master_name(master))).unwrap_or(400.0);
    let to = match (heavier, class) {
        (true, c) if c < 675.0 => 700.0,
        (false, c) if c > 325.0 => 300.0,
        _ => further(class, heavier)?,
    };
    let here = weight_axis.map_or(class, |i| master.location.design(&font.axes, i));
    Some(Plan { name: names::suggest(font, to), class: to, at: here + to - class, how: How::Second { here, class } })
}

/// What one can add beside the weight `held` of the row, with the words for it. A second drawing is offered with either
/// kind of sides.
pub fn choices(doc: &Doc, held: usize, words: &WeightsWords) -> Vec<((Which, Sides), String)> {
    let kinds = [(Which::Heavier, &words.heavier), (Which::Lighter, &words.lighter), (Which::Between, &words.in_between)];
    let mut out = Vec::new();
    for (which, text) in kinds {
        let Some(plan) = plan(doc, which, held) else { continue };
        let text = fill(text.as_str(), "name", &plan.name);
        let stay = matches!(plan.how, How::Second { .. }).then(|| fill(words.with_sides.as_str(), "weight", &text));
        out.push(((which, Sides::Give), text));
        out.extend(stay.map(|text| ((which, Sides::Stay), text)));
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

/// The command that adds the weight, and its step that adds the style. `plain` is the n of the start.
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
            // An axis with a map of its own needs a point for the new end.
            let mapped = axes::mapping_parameter(font, "wght").unwrap_or_default();
            if mapped.first().zip(mapped.last()).is_some_and(|(first, last)| plan.class < first.0 || plan.class > last.0) {
                steps.push(step("axisMappings.addPoint", json!({ "axis": "wght", "internal": plan.at, "external": plan.class })));
            }
            steps.extend(of_drawings(font));
            made = steps.len();
            steps.push(added);
            steps.push(step("font.instance.toMaster", json!({ "instance": { "name": plan.name } })));
        }
        How::Second { here, class } => {
            let id = start.drawn.as_ref()?;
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
                let counters = if sides == Sides::Give { "squish" } else { "auto" };
                let level = (amount * LEVEL).round();
                thicker.push(step(
                    "filter.changeWeight",
                    json!({ "glyphs": letters, "layer": "$master", "amount": amount, "horizontal": level, "counters": counters }),
                ));
                // A stroke grows by half on either side. A mark without a width of its own keeps none.
                let wide = drawn(&|l| l.width > 0.0);
                if sides == Sides::Stay && !wide.is_empty() {
                    let left = (amount / 2.0).round();
                    for (command, more) in [("spacing.increaseLeftSidebearing", left), ("spacing.increaseRightSidebearing", amount - left)] {
                        thicker.push(step(command, json!({ "glyphs": wide, "layer": "$master", "amount": more, "keepComposites": true })));
                    }
                }
            }
            steps.push(step(
                "font.addVariation",
                json!({ "axis": "wght", "from": { "id": id }, "location": plan.at, "name": plan.name, "keepWidths": sides == Sides::Give, "commands": thicker }),
            ));
            made = steps.len();
            steps.push(added);
        }
    }
    Some(Adding { command: batch(label, steps), step: made })
}
