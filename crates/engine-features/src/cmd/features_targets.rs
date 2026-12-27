//! Part of `cmd::features_targets`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::features_targets::*;

use std::hash::{Hash, Hasher};

use glyphcraft_fontinfo::target as lists;
use glyphcraft_model::{Features, Font};
use serde_json::{Value, json};

use super::features_compile::{diagnostics_json, master_id};
use crate::Result;
use crate::feature_state::FeatureState;
use crate::params::Params;

/// Every target of `font`: its masters, its exported static instances (but those Ignore out of bounds instances leaves
/// out), and the variable font of a font with axes and several masters.
pub fn all_targets(font: &Font) -> Vec<CheckTarget> {
    let masters = font.masters.iter().map(|m| CheckTarget::Master(m.id.clone()));
    let exported: Vec<usize> = font.instances.iter().enumerate().filter(|(_, inst)| inst.exports && inst.kind.is_none()).map(|(i, _)| i).collect();
    let instances = glyphcraft_interp::instance::without_out_of_bounds(font, exported).0.into_iter().map(CheckTarget::Instance);
    let variable = (!font.axes.is_empty() && font.masters.len() > 1).then_some(CheckTarget::Variable);
    masters.chain(instances).chain(variable).collect()
}

/// The `targets` parameter: `"all"`, `"variable"`, or a list of `{master}`, `{instance}` and `"variable"`; with whether
/// it is every target. `None` when absent.
pub(super) fn targets_param(p: &Params, font: &Font) -> Result<Option<(Vec<CheckTarget>, bool)>> {
    let one = |v: &Value| -> Result<CheckTarget> {
        if v.as_str() == Some("variable") {
            return Ok(CheckTarget::Variable);
        }
        if let Some(master) = v.get("master") {
            let name = master.as_str().ok_or_else(|| p.bad("`targets`: `master` is an id or a name"))?;
            return Ok(CheckTarget::Master(master_id(p, font, Some(name))?));
        }
        if let Some(instance) = v.get("instance") {
            let at = lists::parse(instance).and_then(|r| lists::instance(font, &r)).map_err(|e| p.bad(format!("`targets`: `instance`: {e}")))?;
            if font.instances.get(at).is_some_and(|inst| inst.kind.is_some()) {
                return Err(p.bad("`targets`: name a static instance, or \"variable\" for the variable font"));
            }
            return Ok(CheckTarget::Instance(at));
        }
        Err(p.bad("each of `targets` is {master: id|name}, {instance: index|id|name} or \"variable\""))
    };
    match p.get("targets") {
        None => Ok(None),
        Some(Value::String(all)) if all == "all" => Ok(Some((all_targets(font), true))),
        Some(Value::Array(list)) => {
            if list.len() > MAX_TARGETS {
                return Err(p.bad(format!("`targets` holds more than {MAX_TARGETS} targets")));
            }
            let mut out = Vec::new();
            for v in list {
                let target = one(v)?;
                if !out.contains(&target) {
                    out.push(target);
                }
            }
            Ok(Some((out, false)))
        }
        Some(v) => Ok(Some((vec![one(v)?], false))),
    }
}

/// Diagnostics of targets as data: as `font.features.listErrors` gives them, with `targets` (names) and without `id` and
/// `fixes`.
pub(super) fn targets_json<'a>(features: &Features, check: &TargetCheck, found: impl Iterator<Item = &'a TargetDiagnostic>) -> Vec<Value> {
    let found: Vec<&TargetDiagnostic> = found.collect();
    let state = FeatureState { diagnostics: found.iter().map(|f| f.found.clone()).collect(), ..FeatureState::default() };
    let mut list = diagnostics_json(features, &state, None, &Default::default());
    for (value, f) in list.iter_mut().zip(&found) {
        if let Some(object) = value.as_object_mut() {
            object.remove("id");
            object.remove("fixes");
            object.insert("targets".into(), json!(check.names(f)));
        }
    }
    list
}

/// The errors and warnings of `found`.
pub(super) fn count<'a>(found: impl Iterator<Item = &'a TargetDiagnostic>) -> (usize, usize) {
    found.fold((0, 0), |(errors, warnings), f| if f.found.diagnostic.is_error() { (errors + 1, warnings) } else { (errors, warnings + 1) })
}

/// The names of the targets `check` read.
pub(super) fn names_json(check: &TargetCheck) -> Value {
    json!(check.targets.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>())
}
