//! Letters whose shapes and first points stand in another order from weight to weight, so that they don't blend: one
//! button with one number, wherever they are told of.
//!
//! The engine says which letters that repairs: `matchable` in the reply of `interpolation.checkCompatibility`, and the
//! results of [`UNMATCHED`] that have a fix. The others need somebody who draws, and get no button.

use std::collections::BTreeMap;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::digest::Digest;
use super::recorded;
use super::repairs::{Anew, Pressed};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::release::work::Desk;

/// The checks that find such letters. Which of them does depends on how the shapes differ, so a repair names them all.
pub const UNMATCHED: [&str; 3] = ["check.variations.nodeCount", "check.variations.nodeTypeMismatch", "check.variations.componentMismatch"];

/// The kinds of fault that go by their cause and not by the check that stumbled over it: a letter whose drawings match once
/// they are in order. Each stands for all of [`UNMATCHED`].
pub const ORDER: &str = "places.order";
pub const DIRECTION: &str = "places.direction";
pub const START: &str = "places.start";
/// The checks that say of such a letter once more where its shapes and first nodes would match better.
const AGAIN: [&str; 2] = ["check.variations.contourOrder", "check.variations.wrongStartPoint"];
/// What `maxResults` is in every `audit.fix` of the window: with fewer, some checks give only the number of what they still find,
/// and nothing would tell which glyphs that is ([`Digest`]). The engine lists 100,000 at most, whatever one asks for.
pub const ALL_RESULTS: usize = 1_000_000;
/// What a result has beside what the engine gave it: the kind it goes to.
pub const CAUSE: &str = "cause";

/// The checks of the engine behind the kind `check`.
pub fn checks(check: &str) -> Vec<&str> {
    if by_cause(check) { UNMATCHED.to_vec() } else { vec![check] }
}

/// Whether `check` says that the drawings of a letter don't match, or is a cause of that.
pub fn unmatched(check: &str) -> bool {
    UNMATCHED.contains(&check) || by_cause(check)
}

/// Whether `check` is a kind that goes by its cause.
pub fn by_cause(check: &str) -> bool {
    [ORDER, DIRECTION, START].contains(&check)
}

/// The `results` of a run, each of [`UNMATCHED`] that can be repaired with its cause, and without what [`AGAIN`] says of
/// the same letters. What can't be repaired is a fault of its nodes, paths or components, as its check says. The engine
/// names the causes; an error only when the run was stopped.
pub fn told(results: Option<&Value>, session: &mut Session, desk: &Desk) -> Result<Value, String> {
    let results = results.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let check = |r: &Value| r.get("check").and_then(Value::as_str).unwrap_or_default().to_string();
    let glyph = |r: &Value| r.pointer("/location/glyph").and_then(Value::as_str).unwrap_or_default().to_string();
    let mends = |r: &Value| UNMATCHED.contains(&check(r).as_str()) && r.pointer("/fix/available").and_then(Value::as_bool) == Some(true);
    let mut causes: BTreeMap<String, &str> = results.iter().filter(|r| mends(r)).map(|r| (glyph(r), ORDER)).collect();
    if !causes.is_empty() {
        let names: Vec<&String> = causes.keys().collect();
        let asked = json!({ "glyphs": names, "startPoints": true, "enforceAll": true });
        let reply = match desk.run(session, "interpolation.checkCompatibility", &asked) {
            Err(why) if desk.stopped() => return Err(why),
            reply => reply.unwrap_or_default(),
        };
        for one in reply.get("glyphs").and_then(Value::as_array).into_iter().flatten() {
            // The first cause is the one to repair first; a part without drawings for its properties is none to repair.
            let stated = one.get("causes").and_then(Value::as_array).into_iter().flatten();
            let first = stated.filter_map(|cause| cause.get("cause").and_then(Value::as_str)).find(|cause| *cause != "smart");
            let kind = match first {
                Some("direction") => DIRECTION,
                Some("start") => START,
                _ => continue,
            };
            if let Some(cause) = one.get("glyph").and_then(Value::as_str).and_then(|name| causes.get_mut(name)) {
                *cause = kind;
            }
        }
    }
    let left = results.iter().filter(|r| !(AGAIN.contains(&check(r).as_str()) && causes.contains_key(&glyph(r))));
    let named = left.map(|result| {
        let mut result = result.clone();
        if mends(&result)
            && let Some(cause) = causes.get(&glyph(&result))
            && let Some(o) = result.as_object_mut()
        {
            o.insert(CAUSE.into(), json!(cause));
        }
        result
    });
    Ok(Value::Array(named.collect()))
}

craft::ui::words! {
    /// The words of the button.
    pub struct BlendingWords {
        /// With the number of glyphs it repairs.
        fix: count "glyphcraftBlending.fix" = "Fix {n} Glyph" | "Fix {n} Glyphs";
        /// The step in the history.
        step: "glyphcraftBlending.step" = "Fix";
        tip: "glyphcraftBlending.tip" = "Puts the shapes and first nodes of these glyphs in the same order in all masters, so that they match. No outline changes.";
    }
}

/// What the button says for `n` glyphs.
pub fn name(ui: &Ui, n: usize) -> String {
    Env::of(ui).words::<BlendingWords>().fix.text(n as u64, &Tongue::of(ui).count(n))
}

/// The parameters of the `audit.fix` that repairs `letters`. No copy of a drawing is kept: none is drawn anew.
pub fn call<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>) -> Value {
    let letters: Vec<&str> = letters.into_iter().map(|name| &**name).collect();
    json!({ "checks": UNMATCHED, "glyphs": letters, "safeOnly": false, "keepOriginal": "none", "maxResults": ALL_RESULTS })
}

/// Repairs `letters`, which the engine called matchable, as the one undo step of the button.
pub fn fix(cx: &mut PlaceCx<'_>, letters: &[Arc<str>]) {
    repair(cx, BlendingWords::english().step.as_str(), vec![call(letters)]);
}

/// Runs `calls` of `audit.fix` as the one undo step `label`: beside the window, or at once where a macro takes them down.
pub fn repair(cx: &mut PlaceCx<'_>, label: &str, calls: Vec<Value>) {
    if !recorded(cx) {
        cx.repair(Pressed { label: label.to_string(), calls, anew: Anew::Calls, told: Digest::default(), ready: None });
    } else if let [call] = calls.as_slice() {
        cx.run("audit.fix", call.clone());
    } else {
        let steps: Vec<Value> = calls.iter().map(|call| json!({ "command": "audit.fix", "params": call })).collect();
        cx.run("command.batch", json!({ "label": label, "steps": steps }));
    }
}
