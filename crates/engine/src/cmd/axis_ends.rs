//! The ends of the axes: `font.axes.setEnds`, and what a command that moved them replies
//! (`glyphcraft_interp::reach` has the rules).

use std::collections::BTreeSet;

use glyphcraft_interp::reach::{self, Reach};
use glyphcraft_model::Font;
use serde_json::{Map, json};

use super::*;
use crate::params::Params;

/// Most styles a sentence names.
const MAX_NAMED: usize = 12;

/// `v` as a person writes it, with three decimals at most.
fn number_text(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    // Adding 0 makes -0 a plain 0.
    (v + 0.0).to_string()
}

fn axis_name(font: &Font, i: usize) -> &str {
    font.axes.get(i).map_or("", |a| a.name.as_str())
}

/// `reach` in words, a sentence for each axis, for the styles, and for the master the font starts from.
pub(super) fn sentences(font: &Font, reach: &Reach) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for end in &reach.ends {
        let does = if end.low { "begins" } else { "ends" };
        out.push(format!("{} now {does} at {}.", axis_name(font, end.axis), number_text(end.user)));
    }
    for (axis, user) in &reach.single {
        out.push(format!("{} now has one place, {}.", axis_name(font, *axis), number_text(*user)));
    }
    if let Some(start) = reach.start.as_ref().and_then(|id| font.masters.iter().find(|m| m.id == *id)) {
        out.push(format!("The font now starts from {}.", font.master_name(start)));
    }
    let names: Vec<&str> = reach.off.iter().filter_map(|i| font.instances.get(*i)).map(|i| i.name.as_str()).collect();
    if !names.is_empty() {
        let more = names.len().saturating_sub(MAX_NAMED);
        let mut text = names.iter().take(MAX_NAMED).copied().collect::<Vec<_>>().join(", ");
        if more > 0 {
            text.push_str(&format!(" and {more} more"));
        }
        out.push(format!("Off for export: {text}."));
    }
    out
}

/// `reach` as a reply has it: `axes`, `off` and `start`.
pub(super) fn reach_json(font: &Font, reach: &Reach) -> Value {
    let moved: BTreeSet<usize> = reach.ends.iter().map(|e| e.axis).chain(reach.single.iter().map(|(axis, _)| *axis)).collect();
    let axes: Vec<Value> = moved
        .into_iter()
        .map(|axis| {
            let mut entry = Map::new();
            entry.insert("axis".into(), json!(font.axes.get(axis).map(|a| a.tag.as_str())));
            for end in reach.ends.iter().filter(|e| e.axis == axis) {
                let key = if end.low { "minimum" } else { "maximum" };
                entry.insert(key.into(), json!(end.user));
            }
            if let Some((_, user)) = reach.single.iter().find(|(a, _)| *a == axis) {
                entry.insert("minimum".into(), json!(user));
                entry.insert("maximum".into(), json!(user));
            }
            Value::Object(entry)
        })
        .collect();
    let off: Vec<Value> = reach.off.iter().filter_map(|i| Some(json!({"index": i, "name": font.instances.get(*i)?.name}))).collect();
    json!({"axes": axes, "off": off, "start": reach.start})
}

pub(super) fn set_ends(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.axes.setEnds", v)?;
    let axis = super::axes::axis_index(&p, s.font()?)?;
    let (minimum, maximum) = (p.opt_f64("minimum")?, p.opt_f64("maximum")?);
    if minimum.is_none() && maximum.is_none() {
        return Err(p.bad("give `minimum`, `maximum` or both"));
    }
    let reach = s.edit("Change Axis Range", |font| reach::set_ends(font, axis, minimum, maximum).map_err(|e| p.bad(e.to_string())))?;
    let font = s.font()?;
    let range = glyphcraft_model::axes::range(font, axis);
    let mut out = reach_json(font, &reach);
    if let Some(out) = out.as_object_mut() {
        out.insert("range".into(), json!({"minimum": range.minimum, "default": range.default, "maximum": range.maximum}));
        out.insert("warnings".into(), json!(sentences(font, &reach)));
    }
    Ok(out)
}
