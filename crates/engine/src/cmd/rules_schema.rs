//! The smart-filter rule editor as data: which properties, comparisons and values a rule takes
//! (`rules.schema`), and one edit of a rule tree (`rules.apply`).
//!
//! Neither reads the document: they describe and edit the JSON tree that `fontView.addSmartFilter` takes.

use glyphcraft_glyphquery::{MAX_GROUP_DEPTH, MAX_RULES, Property, RuleEdit, RuleOp, RuleTree, apply_rule_edit};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "rules.schema",
            "Smart Filter Rule Schema",
            [],
            None,
            "{} what a smart filter's rules take → {properties: [{key, label, valueKind: text|category|case|number|bool|color|glyph|custom, ops: [{key, label}] (the default first), default, choices?: [{value, label}]}], groupOps: [{key, label}], limits: {depth, rules}}",
            always,
            schema
        ),
        cmd!(
            query "rules.apply",
            "Edit Smart Filter Rules",
            [],
            None,
            "{tree: {all|any|none: [rule or group]}, edit: {op: setMatch|setProperty|setOp|setValue|remove|addRule|addGroup, path?: [node index from the top group], match?: all|any|none (setMatch), property?: key (setProperty), comparison?: key (setOp), value?: any (setValue; none removes it), at?: position (addRule, addGroup; default the end)}} make one edit to a rule tree; a changed property fixes the comparison and value to fit it, a group added holds one rule every glyph matches. Refuses a stale path, the wrong kind of node and the limits of depth and size; values are not checked while edited → {tree, problem?: why the tree does not make a filter yet}",
            always,
            apply
        ),
    ]
}

const GROUPS: [(&str, &str); 3] = [("all", "All"), ("any", "Any"), ("none", "None")];

const CASES: [(&str, &str); 6] =
    [("upper", "Uppercase"), ("lower", "Lowercase"), ("smallCaps", "Small Caps"), ("minor", "Minor"), ("other", "Other"), ("noCase", "No Case")];

const COLORS: [&str; 12] =
    ["Red", "Orange", "Brown", "Yellow", "Light Green", "Dark Green", "Cyan", "Blue", "Purple", "Pink", "Light Gray", "Dark Gray"];

fn op_json(op: RuleOp) -> Value {
    json!({"key": op.as_str(), "label": op.label()})
}

fn choices(property: Property) -> Option<Value> {
    match property.value_kind() {
        "case" => Some(CASES.iter().map(|(v, l)| json!({"value": v, "label": l})).collect()),
        "color" => {
            let mut list = vec![json!({"value": "notSet", "label": "No Label"})];
            list.extend(COLORS.iter().enumerate().map(|(i, l)| json!({"value": i, "label": l})));
            Some(Value::Array(list))
        }
        "bool" => Some(json!([{"value": true, "label": "Yes"}, {"value": false, "label": "No"}])),
        _ => None,
    }
}

fn schema(_: &mut Session, raw: &Value) -> Result<Value> {
    Params::new("rules.schema", raw)?;
    let properties: Vec<Value> = Property::ALL
        .iter()
        .map(|p| {
            let mut v = json!({
                "key": p.as_str(),
                "label": p.label(),
                "valueKind": p.value_kind(),
                "ops": p.ops().iter().map(|o| op_json(*o)).collect::<Vec<_>>(),
                "default": p.default_value(),
            });
            if let (Some(list), Some(m)) = (choices(*p), v.as_object_mut()) {
                m.insert("choices".into(), list);
            }
            v
        })
        .collect();
    Ok(json!({
        "properties": properties,
        "groupOps": GROUPS.iter().map(|(k, l)| json!({"key": k, "label": l})).collect::<Vec<_>>(),
        "limits": {"depth": MAX_GROUP_DEPTH, "rules": MAX_RULES},
    }))
}

fn apply(_: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("rules.apply", raw)?;
    let tree = p.get("tree").ok_or_else(|| p.bad("`tree` is required"))?;
    let edit = p.get("edit").ok_or_else(|| p.bad("`edit` is required"))?;
    let edit = RuleEdit::from_json(edit).map_err(|e| p.bad(e))?;
    let next = apply_rule_edit(tree, &edit).map_err(|e| p.bad(e))?;
    let mut out = json!({"tree": next});
    if let (Err(e), Some(m)) = (RuleTree::from_json(&next), out.as_object_mut()) {
        m.insert("problem".into(), json!(e.to_string()));
    }
    Ok(out)
}
