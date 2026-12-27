//! Guide Scope (M3.41, row `guides.globalScopeFilter`): the rules that limit a global guide to the glyphs matching
//! them, built like a smart filter's (the rule-tree field of [`common::field`]). Info for Selection opens it on a
//! global guide selected alone in Edit View, with the guide's address and stored `filter`.
//!
//! OK compiles the rules with `RuleTree::compile`, writes the predicate with `Expr`'s `Display` and runs
//! `guide.setProperties {filter}` once. The starter rule (every glyph) writes an empty filter, which shows the guide in
//! every glyph. A stored filter opens as one Custom rule holding its text. Rules that do not compile set nothing; the
//! Predicate line says so.

use glyphcraft_glyphquery::RuleTree;
use serde_json::{Map, Value, json};

use super::common;
use super::fields::{Custom, Field};
use super::spec::{DialogSpec, Fields, Shaped};
use glyphcraft_engine_base::Session;

/// The dialog's id, which `dialog.open` and Info for Selection open.
pub const DIALOG: &str = "dialog.guideScope";

const RULES: &str = "rules";
const PREDICATE: &str = "predicate";

const RULES_DOC: &str = "The glyphs the guide shows in: each group matches when all, any or none of its rows match";
const PREDICATE_DOC: &str = "The glyph predicate OK stores as the guide's filter, empty for every glyph";
/// Shown in the Predicate line while the rules do not compile.
const NOT_COMPILED: &str = "These rules do not make a glyph predicate: check the Custom and matches rules";
/// Longest predicate the line shows, in bytes.
const MAX_PREDICATE_BYTES: usize = 1 << 16;

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new(DIALOG, "Guide Scope", "guide.setProperties", Fields::Shaped(Shaped { fields, given, params, link }))
        .run_on_ok()
        .annotate(preview)];

/// The Predicate line: text the dialog sets, shown read only.
const PREDICATE_KIND: Custom = Custom { name: "predicate", check: predicate_check };

fn fields(_: &Session) -> Vec<Field> {
    vec![
        common::field(RULES, "Rules", RuleTree::starter().to_json(), RULES_DOC),
        Field::custom(PREDICATE, "Predicate", PREDICATE_KIND, Value::Null, json!(""), PREDICATE_DOC),
    ]
}

fn predicate_check(field: &Field, value: &Value) -> Result<Value, String> {
    match value {
        Value::String(s) if s.len() <= MAX_PREDICATE_BYTES => Ok(value.clone()),
        _ => Err(format!("`{}` is text the dialog fills in", field.key)),
    }
}

/// Field values from `{glyph, layer, side?, guide, filter?, rules?}`: given rules, else the stored filter as one Custom
/// rule, else the starter rule. The guide's address passes through as the targets.
fn given(_: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = p.clone();
    let filter = out.remove("filter");
    out.remove(PREDICATE);
    if !out.contains_key(RULES) {
        let text = match &filter {
            None | Some(Value::Null) => "",
            Some(Value::String(s)) => s.trim(),
            Some(_) => return Err("`filter` must be text: a glyph predicate".into()),
        };
        out.insert(RULES.into(), rules_for(text));
    }
    Ok(out)
}

/// The rule tree a stored filter opens as.
fn rules_for(filter: &str) -> Value {
    if filter.is_empty() { RuleTree::starter().to_json() } else { json!({"all": [{"property": "custom", "op": "is", "value": filter}]}) }
}

/// The predicate `rules` stand for: empty for the starter rule.
fn predicate_of(rules: &Value) -> Result<String, String> {
    let mut rules = rules.clone();
    common::tidy(&mut rules);
    let tree = RuleTree::from_json(&rules).map_err(|e| e.to_string())?;
    if tree.to_json() == RuleTree::starter().to_json() {
        return Ok(String::new());
    }
    tree.compile().map(|e| e.to_string()).map_err(|e| e.to_string())
}

/// `{filter}` from the rules; nothing when they do not compile.
fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(Ok(filter)) = v.get(RULES).map(predicate_of) {
        out.insert("filter".into(), json!(filter));
    }
    out
}

/// The Predicate line from the command's parameters.
fn preview(_: &Session, params: &Value) -> Map<String, Value> {
    let shown = match params.get("filter").and_then(Value::as_str) {
        Some(text) => text.chars().take(MAX_PREDICATE_BYTES / 4).collect(),
        None => NOT_COMPILED.to_string(),
    };
    let mut out = Map::new();
    out.insert(PREDICATE.into(), json!(shown));
    out
}

fn link(_: &mut Map<String, Value>, _: &str) {}
