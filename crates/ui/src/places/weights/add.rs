//! Adding a weight. Beyond the drawings it begins as the engine draws it from two of them, so that it blends with them;
//! a font with one drawing gets a second one, made from the first with thicker or thinner strokes. Between two weights
//! it is a style that is calculated.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::axes;
use serde_json::{Map, Value, json};

use super::axis::{APART, Axis};
use super::edit::{batch, step};
use super::{family, names};
use crate::places::shared::doc::Doc;

/// How much thicker a stroke is a hundred steps further on.
const RATIO: f64 = 1.2;
/// The stroke of a font that has no letter to measure, as a part of the em.
const STEM: f64 = 0.08;
/// Most letters that are made thicker in one go.
pub const MAX_LETTERS: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Heavier,
    Lighter,
    Between,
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
    let instance = own.clone().find(|i| family::same(&i.location, &master.location)).or_else(|| own.clone().next());
    let class = instance.map(|i| axes::instance_class_value(i, "wght")).or_else(|| names::class_of(font.master_name(master))).unwrap_or(400.0);
    let to = match (heavier, class) {
        (true, c) if c < 675.0 => 700.0,
        (false, c) if c > 325.0 => 300.0,
        _ => further(class, heavier)?,
    };
    let here = weight_axis.map_or(class, |i| axes::design_value(&master.location, i));
    Some(Plan { name: names::suggest(font, to), class: to, at: here + to - class, how: How::Second { here, class } })
}

/// Whether the font has too many letters to begin the drawing here.
pub fn too_many(doc: &Doc, plan: &Plan) -> bool {
    matches!(plan.how, How::Second { .. }) && doc.font.glyphs.len() > MAX_LETTERS
}

/// The command that adds the weight. `stem` is how thick an n of the start is.
pub fn command(doc: &Doc, plan: &Plan, stem: Option<f64>, label: &str) -> Option<CommandRef> {
    let font = &doc.font;
    let start = doc.weights.get(doc.start)?;
    // Every other axis stays where the row of weights lies.
    let mut place: Map<String, Value> = font.axes.iter().zip(&start.location).map(|(axis, v)| (axis.tag.clone(), json!(v))).collect();
    place.insert("wght".into(), json!(plan.at));
    let style = step("font.instance.add", json!({ "styleName": plan.name, "axes": place, "weightClass": plan.class }));
    let mut steps = Vec::new();
    match plan.how {
        How::Style => steps.push(style),
        How::Beyond => {
            // An axis with a map of its own needs a point for the new end.
            let mapped = axes::mapping_parameter(font, "wght").unwrap_or_default();
            if mapped.first().zip(mapped.last()).is_some_and(|(first, last)| plan.class < first.0 || plan.class > last.0) {
                steps.push(step("axisMappings.addPoint", json!({ "axis": "wght", "internal": plan.at, "external": plan.class })));
            }
            steps.push(style);
            steps.push(step("font.instance.toMaster", json!({ "instance": { "index": font.instances.len() } })));
        }
        How::Second { here, class } => {
            let id = start.drawn.as_ref()?;
            let master = font.master(id).ok()?;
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
                let name = Some(font.master_name(master)).filter(|n| !n.is_empty()).unwrap_or("Regular");
                let mut at = place.clone();
                at.insert("wght".into(), json!(here));
                steps.push(step("font.instance.add", json!({ "styleName": name, "axes": at, "weightClass": class })));
            }
            let stem = stem.unwrap_or(f64::from(font.units_per_em) * STEM);
            let amount = (stem * (RATIO.powf((plan.class - class) / 100.0) - 1.0)).round().clamp(-1000.0, 1000.0);
            let letters: Vec<&str> =
                font.glyphs.iter().filter(|g| g.layer(id).is_some_and(|l| !l.shapes.is_empty())).map(|g| g.name.as_str()).collect();
            let thicker = if letters.is_empty() || amount == 0.0 {
                Vec::new()
            } else {
                vec![step("filter.changeWeight", json!({ "glyphs": letters, "layer": "$master", "amount": amount }))]
            };
            steps.push(step(
                "font.addVariation",
                json!({ "axis": "wght", "from": { "id": id }, "location": plan.at, "name": plan.name, "commands": thicker }),
            ));
            steps.push(style);
        }
    }
    Some(batch(label, steps))
}
