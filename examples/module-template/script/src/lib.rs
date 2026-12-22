//! A script module: adds an empty `<name>.<suffix>` glyph for every lowercase letter that has
//! none, for the selected glyphs when there are any.
//!
//! To start a script of your own: rename the crate in `Cargo.toml`, give `manifest.json` your own
//! `id`, `name`, `commands` and parameters, and rewrite [`script`]. `abi.rs` stays as it is.
//!
//! Input: `{"round", "font", "layers"}`. Output: `{"layers"}` to ask for layers and be called
//! again, `{"steps"}` to end the run, or `{"error": "…"}`. This script decides from the font
//! summary alone, so it ends in the first round. `docs/plugins.md` describes both in full.

mod abi;

use std::collections::HashSet;

use serde_json::{Value, json};

/// The manifest `fc_manifest` returns.
pub const MANIFEST: &str = include_str!("../manifest.json");

/// One call: the input and parameter JSON in, the output JSON out. Called by `fc_run`.
pub fn run(input: &[u8], params: &[u8]) -> Vec<u8> {
    let output = script(input, params).unwrap_or_else(|message| json!({ "error": message }));
    serde_json::to_vec(&output).unwrap_or_default()
}

fn script(input: &[u8], params: &[u8]) -> Result<Value, String> {
    let input: Value = serde_json::from_slice(input).map_err(|e| format!("the input is not JSON: {e}"))?;
    let params: Value = serde_json::from_slice(params).map_err(|e| format!("the parameters are not JSON: {e}"))?;
    let suffix = params.get("suffix").and_then(Value::as_str).unwrap_or("sc");
    let font = input.get("font").ok_or("the input has no font")?;
    let glyphs = font.get("glyphs").and_then(Value::as_array).ok_or("the font has no glyph list")?;
    let name = |g: &Value| g.get("name").and_then(Value::as_str).map(str::to_string);
    let taken: HashSet<String> = glyphs.iter().filter_map(name).collect();
    let selected: HashSet<&str> =
        font.pointer("/selection/glyphs").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default();

    let is = |g: &Value, key: &str, value: &str| g.get(key).and_then(Value::as_str) == Some(value);
    let steps: Vec<Value> = glyphs
        .iter()
        .filter(|g| is(g, "category", "Letter") && is(g, "case", "lower"))
        .filter_map(name)
        // A name with a suffix is already a variant.
        .filter(|n| !n.contains('.') && (selected.is_empty() || selected.contains(n.as_str())))
        .map(|n| format!("{n}.{suffix}"))
        .filter(|n| !taken.contains(n))
        .map(|n| json!({ "command": "glyph.newGlyph", "params": { "name": n } }))
        .collect();
    let log = format!("adding {} glyphs", steps.len());
    Ok(json!({ "steps": steps, "log": [log] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(input: Value, params: Value) -> Value {
        serde_json::from_slice(&run(input.to_string().as_bytes(), params.to_string().as_bytes())).unwrap_or(Value::Null)
    }

    #[test]
    fn adds_the_missing_small_capitals_of_the_selection() {
        let glyph = |name: &str, case: &str| json!({"name": name, "category": "Letter", "case": case});
        let glyphs = json!([glyph("a", "lower"), glyph("b", "lower"), glyph("b.smcp", "lower"), glyph("c", "lower"), glyph("A", "upper")]);
        let input = |selected: Value| json!({"round": 1, "font": {"glyphs": glyphs.clone(), "selection": {"glyphs": selected}}, "layers": []});
        let names = |out: Value| -> Vec<Value> {
            out.get("steps").and_then(Value::as_array).into_iter().flatten().filter_map(|s| s.pointer("/params/name").cloned()).collect()
        };
        assert_eq!(names(output(input(json!([])), json!({"suffix": "smcp"}))), [json!("a.smcp"), json!("c.smcp")]);
        assert_eq!(names(output(input(json!(["c", "A"])), json!({}))), [json!("c.sc")]);
    }

    #[test]
    fn bad_input_is_an_error_not_a_trap() {
        let out = output(json!("not a script input"), json!({}));
        assert!(out.get("error").and_then(Value::as_str).is_some());
    }
}
