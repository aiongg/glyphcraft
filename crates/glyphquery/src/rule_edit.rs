//! Edits to a smart-filter rule tree in its JSON form (`{all | any | none: [rule or group]}`), as the Smart Filter
//! editor makes them: one edit gives a new tree, or says why it does not apply.
//!
//! A path lists node indexes from the top group; the top group's path is empty. An edit keeps to the limits of
//! [`MAX_GROUP_DEPTH`] and [`MAX_RULES`]. It does not check the rules' values (a value is being typed while it is
//! edited): [`crate::RuleTree::from_json`] does that when the filter is made.

use serde_json::{Map, Value, json};

use crate::rules::{GroupKind, Property, RuleOp};
use crate::{MAX_GROUP_DEPTH, MAX_RULES, MAX_VALUE_BYTES};

/// Most bytes of a rule tree, as JSON, an edit takes.
const MAX_TREE_BYTES: usize = 1 << 20;

/// One change to a rule tree.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleEdit {
    /// The group at the path matches all, any or none of its nodes.
    SetMatch {
        path: Vec<usize>,
        kind: GroupKind,
    },
    /// The rule at the path inspects another property. Its comparison stays when the new property takes it, else it
    /// becomes the property's default; its value is reset unless the new property's value means the same kind of thing.
    SetProperty {
        path: Vec<usize>,
        property: Property,
    },
    SetOp {
        path: Vec<usize>,
        op: RuleOp,
    },
    /// `None` removes the value. Text that reads as a number becomes the number for the count rules.
    SetValue {
        path: Vec<usize>,
        value: Option<Value>,
    },
    /// Removes the rule or group at the path (not the top group).
    Remove {
        path: Vec<usize>,
    },
    /// Adds a rule (every glyph matches it) at `at` in the group at the path; `None` is the end.
    AddRule {
        path: Vec<usize>,
        at: Option<usize>,
    },
    /// Adds a nested group holding one such rule.
    AddGroup {
        path: Vec<usize>,
        at: Option<usize>,
    },
}

impl RuleEdit {
    /// Reads `{op: "setMatch" | "setProperty" | "setOp" | "setValue" | "remove" | "addRule" | "addGroup", path?:
    /// [index], match?, property?, comparison?, value?, at?}`. The key `op` names the edit, so a rule's comparison is
    /// `comparison` here.
    pub fn from_json(v: &Value) -> Result<RuleEdit, String> {
        let m = v.as_object().ok_or("an edit is an object {op, path, …}")?;
        let name =
            m.get("op").and_then(Value::as_str).ok_or("an edit has an `op`: setMatch, setProperty, setOp, setValue, remove, addRule or addGroup")?;
        let path = path_of(m.get("path"))?;
        let text = |key: &str| m.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{name}` needs a text `{key}`"));
        let at = || match m.get("at") {
            None | Some(Value::Null) => Ok(None),
            Some(n) => n.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| "`at` is a position, 0 or more".to_string()),
        };
        Ok(match name {
            "setMatch" => {
                let kind = match text("match")? {
                    "all" => GroupKind::All,
                    "any" => GroupKind::Any,
                    "none" => GroupKind::None,
                    other => return Err(format!("`match` is all, any or none, not `{}`", crate::short(other))),
                };
                RuleEdit::SetMatch { path, kind }
            }
            "setProperty" => {
                let p = text("property")?;
                RuleEdit::SetProperty { path, property: Property::parse(p).ok_or_else(|| format!("unknown rule property `{}`", crate::short(p)))? }
            }
            "setOp" => {
                let o = text("comparison")?;
                RuleEdit::SetOp { path, op: RuleOp::parse(o).ok_or_else(|| format!("unknown comparison `{}`", crate::short(o)))? }
            }
            "setValue" => RuleEdit::SetValue { path, value: m.get("value").filter(|v| !v.is_null()).cloned() },
            "remove" => RuleEdit::Remove { path },
            "addRule" => RuleEdit::AddRule { path, at: at()? },
            "addGroup" => RuleEdit::AddGroup { path, at: at()? },
            other => return Err(format!("unknown edit `{}`", crate::short(other))),
        })
    }
}

fn path_of(v: Option<&Value>) -> Result<Vec<usize>, String> {
    let bad = || format!("`path` lists node positions from the top group, at most {MAX_GROUP_DEPTH} of them");
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= MAX_GROUP_DEPTH => {
            items.iter().map(|i| i.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)).collect()
        }
        Some(_) => Err(bad()),
    }
}

fn is_rule(node: &Value) -> bool {
    node.get("property").is_some()
}

fn list_mut(group: &mut Value) -> Option<&mut Vec<Value>> {
    group.as_object_mut()?.values_mut().next()?.as_array_mut()
}

fn node_mut<'a>(tree: &'a mut Value, path: &[usize]) -> Result<&'a mut Value, String> {
    let mut at = tree;
    for (depth, i) in path.iter().enumerate() {
        at = list_mut(at).and_then(|nodes| nodes.get_mut(*i)).ok_or_else(|| format!("no node at position {i} of the path (step {})", depth + 1))?;
    }
    Ok(at)
}

fn group_at<'a>(tree: &'a mut Value, path: &[usize]) -> Result<&'a mut Value, String> {
    let node = node_mut(tree, path)?;
    if is_rule(node) {
        return Err("the path leads to a rule, not a group".into());
    }
    Ok(node)
}

fn rule_at<'a>(tree: &'a mut Value, path: &[usize]) -> Result<&'a mut Map<String, Value>, String> {
    let node = node_mut(tree, path)?;
    if !is_rule(node) {
        return Err("the path leads to a group, not a rule".into());
    }
    node.as_object_mut().ok_or_else(|| "a rule is an object".to_string())
}

/// Checks the shape and the limits of `group`; returns the count of rules and groups below it.
fn check(group: &Value, depth: usize, count: &mut usize) -> Result<(), String> {
    if depth > MAX_GROUP_DEPTH {
        return Err(format!("rule groups are nested more than {MAX_GROUP_DEPTH} levels deep"));
    }
    let shape = "a rule group is an object with one key, `all`, `any` or `none`, holding a list of rules";
    let m = group.as_object().filter(|m| m.len() == 1).ok_or(shape)?;
    let nodes = m.iter().next().filter(|(k, _)| matches!(k.as_str(), "all" | "any" | "none")).and_then(|(_, l)| l.as_array()).ok_or(shape)?;
    for node in nodes {
        *count += 1;
        if *count > MAX_RULES {
            return Err(format!("a rule tree holds at most {MAX_RULES} rules and groups"));
        }
        let fields = node.as_object().ok_or("each rule is an object {property, op, value} or a nested group")?;
        match fields.get("property") {
            Some(Value::String(_)) => {}
            Some(_) => return Err("a rule's `property` is text".into()),
            None => check(node, depth + 1, count)?,
        }
    }
    Ok(())
}

fn starter_rule() -> Value {
    json!({"property": "glyphName", "op": "contains", "value": ""})
}

fn check_size(tree: &Value) -> Result<(), String> {
    let bytes = serde_json::to_string(tree).map_or(usize::MAX, |s| s.len());
    if bytes > MAX_TREE_BYTES {
        return Err(format!("the rule tree is {bytes} bytes long; at most {MAX_TREE_BYTES} are allowed"));
    }
    Ok(())
}

/// Puts `node` into the group at `path` of `tree`, which holds `count` rules and groups.
fn insert(tree: &mut Value, mut count: usize, path: &[usize], at: Option<usize>, node: Value) -> Result<(), String> {
    // A group counts with the rules it brings.
    check(&json!({"all": [&node]}), 1, &mut count)?;
    let nodes = list_mut(group_at(tree, path)?).ok_or("a rule group holds a list")?;
    nodes.insert(at.unwrap_or(nodes.len()).min(nodes.len()), node);
    Ok(())
}

/// `tree` with `edit` made. Fails with the reason when the tree is no rule tree within the limits, the path leads
/// nowhere or to the wrong kind of node, or the edit would pass a limit; nothing is changed then.
pub fn apply_rule_edit(tree: &Value, edit: &RuleEdit) -> Result<Value, String> {
    check_size(tree)?;
    let mut count = 0;
    check(tree, 1, &mut count)?;
    let mut t = tree.clone();
    match edit {
        RuleEdit::SetMatch { path, kind } => {
            let group = group_at(&mut t, path)?;
            let nodes = std::mem::take(list_mut(group).ok_or("a rule group holds a list")?);
            let mut m = Map::new();
            m.insert(kind.key().to_string(), Value::Array(nodes));
            *group = Value::Object(m);
        }
        RuleEdit::SetProperty { path, property } => {
            let rule = rule_at(&mut t, path)?;
            let old = rule.get("property").and_then(Value::as_str).and_then(Property::parse);
            rule.insert("property".into(), json!(property.as_str()));
            let op = rule.get("op").and_then(Value::as_str).and_then(RuleOp::parse);
            if !op.is_some_and(|o| property.ops().contains(&o)) {
                rule.insert("op".into(), json!(property.ops().first().map_or("is", |o| o.as_str())));
            }
            if !old.is_some_and(|o| o.keeps_value_for(*property)) {
                rule.insert("value".into(), property.default_value());
            }
        }
        RuleEdit::SetOp { path, op } => {
            let rule = rule_at(&mut t, path)?;
            let property = rule.get("property").and_then(Value::as_str).and_then(Property::parse);
            if let Some(p) = property.filter(|p| !p.ops().contains(op)) {
                return Err(format!("{} does not take the comparison `{}`", p.label(), op.as_str()));
            }
            rule.insert("op".into(), json!(op.as_str()));
        }
        RuleEdit::SetValue { path, value } => {
            let rule = rule_at(&mut t, path)?;
            let counts = matches!(rule.get("property").and_then(Value::as_str), Some("countOfPaths" | "countOfComponents"));
            match value {
                Some(Value::String(s)) if s.len() > MAX_VALUE_BYTES => {
                    return Err(format!("a rule's value is at most {MAX_VALUE_BYTES} bytes long"));
                }
                Some(Value::String(s)) if counts && s.trim().parse::<f64>().is_ok_and(f64::is_finite) => {
                    let n = s.trim().parse::<f64>().unwrap_or_default();
                    rule.insert("value".into(), json!(n));
                }
                Some(v) => {
                    rule.insert("value".into(), v.clone());
                }
                None => {
                    rule.remove("value");
                }
            }
        }
        RuleEdit::Remove { path } => {
            let (last, parent) = path.split_last().ok_or("the top group cannot be removed")?;
            let nodes = list_mut(group_at(&mut t, parent)?).ok_or("a rule group holds a list")?;
            if *last >= nodes.len() {
                return Err(format!("no node at position {last} to remove"));
            }
            nodes.remove(*last);
        }
        RuleEdit::AddRule { path, at } => insert(&mut t, count, path, *at, starter_rule())?,
        RuleEdit::AddGroup { path, at } => {
            // The group at `path` is `path.len() + 1` levels deep, so the new one is `path.len() + 2`.
            if path.len() + 2 > MAX_GROUP_DEPTH {
                return Err(format!("rule groups are nested at most {MAX_GROUP_DEPTH} levels deep"));
            }
            insert(&mut t, count, path, *at, json!({"any": [starter_rule()]}))?;
        }
    }
    // A tree past the limit would take no further edit, not even one that makes it smaller.
    check_size(&t)?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Value {
        json!({"all": [
            {"property": "glyphName", "op": "contains", "value": "a"},
            {"any": [{"property": "countOfPaths", "op": "==", "value": 1}]}
        ]})
    }

    fn edit(v: Value) -> RuleEdit {
        RuleEdit::from_json(&v).unwrap()
    }

    #[test]
    fn match_keeps_the_nodes() {
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "setMatch", "path": [1], "match": "none"}))).unwrap();
        assert_eq!(t["all"][1]["none"][0]["property"], "countOfPaths");
    }

    #[test]
    fn a_property_change_fixes_the_comparison_and_value() {
        // Text to number: the comparison `contains` is no number comparison, and the value restarts.
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "setProperty", "path": [0], "property": "countOfPaths"}))).unwrap();
        assert_eq!(t["all"][0], json!({"property": "countOfPaths", "op": "==", "value": 0}));
        // Text to text keeps both.
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "setProperty", "path": [0], "property": "script"}))).unwrap();
        assert_eq!(t["all"][0], json!({"property": "script", "op": "contains", "value": "a"}));
        // Into Category the value restarts.
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "setProperty", "path": [0], "property": "category"}))).unwrap();
        assert_eq!(t["all"][0], json!({"property": "category", "op": "is", "value": "Letter"}));
    }

    #[test]
    fn a_comparison_the_property_does_not_take_is_refused() {
        let err = apply_rule_edit(&tree(), &edit(json!({"op": "setOp", "path": [1, 0], "comparison": "contains"}))).unwrap_err();
        assert!(err.contains("Count of Paths"), "{err}");
    }

    #[test]
    fn count_values_typed_as_text_become_numbers() {
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "setValue", "path": [1, 0], "value": " 3 "}))).unwrap();
        assert_eq!(t["all"][1]["any"][0]["value"], json!(3.0));
    }

    #[test]
    fn add_and_remove() {
        let t = apply_rule_edit(&tree(), &edit(json!({"op": "addRule", "path": [], "at": 0}))).unwrap();
        assert_eq!(t["all"].as_array().unwrap().len(), 3);
        assert_eq!(t["all"][0]["value"], "");
        // Removes the Glyph Name rule, leaving the new rule and the group.
        let t = apply_rule_edit(&t, &edit(json!({"op": "remove", "path": [1]}))).unwrap();
        assert_eq!(t["all"].as_array().unwrap().len(), 2);
        assert!(t["all"][1].get("any").is_some());
        assert!(apply_rule_edit(&t, &edit(json!({"op": "remove", "path": []}))).is_err());
        assert!(apply_rule_edit(&t, &edit(json!({"op": "remove", "path": [9]}))).is_err());
        // A rule is no group to add to; a group is no rule to edit.
        assert!(apply_rule_edit(&t, &edit(json!({"op": "addRule", "path": [1]}))).is_ok());
        assert!(apply_rule_edit(&t, &edit(json!({"op": "addRule", "path": [0]}))).is_err());
        assert!(apply_rule_edit(&t, &edit(json!({"op": "setValue", "path": [1], "value": 1}))).is_err());
    }

    #[test]
    fn depth_and_size_limits_hold() {
        let mut t = tree();
        let mut path = vec![1];
        // Nest groups until the limit; the group that passes it is refused, and nothing changes.
        loop {
            match apply_rule_edit(&t, &RuleEdit::AddGroup { path: path.clone(), at: Some(0) }) {
                Ok(next) => {
                    t = next;
                    path.insert(path.len(), 0);
                }
                Err(e) => {
                    assert!(e.contains("levels deep"), "{e}");
                    break;
                }
            }
            assert!(path.len() <= MAX_GROUP_DEPTH);
        }
        let flat = json!({"all": (0..MAX_RULES).map(|_| starter_rule()).collect::<Vec<_>>()});
        assert!(apply_rule_edit(&flat, &RuleEdit::AddRule { path: vec![], at: None }).unwrap_err().contains("at most"));
    }

    /// What an edit makes can be edited again, so an edit never leaves a tree past a limit.
    #[test]
    fn an_edit_that_would_pass_a_limit_is_refused() {
        let rules = |n: usize| json!({"all": (0..n).map(|_| starter_rule()).collect::<Vec<_>>()});
        let add_group = RuleEdit::AddGroup { path: vec![], at: None };
        // A new group comes with one rule: two nodes.
        assert!(apply_rule_edit(&rules(MAX_RULES - 1), &add_group).unwrap_err().contains("at most"));
        let full = apply_rule_edit(&rules(MAX_RULES - 2), &add_group).unwrap();
        assert!(apply_rule_edit(&full, &RuleEdit::Remove { path: vec![0] }).is_ok());
        let full = apply_rule_edit(&rules(MAX_RULES - 1), &RuleEdit::AddRule { path: vec![], at: None }).unwrap();
        assert!(apply_rule_edit(&full, &RuleEdit::Remove { path: vec![0] }).is_ok());

        // Control characters take six bytes each in the tree's text.
        let mut t = rules(200);
        let long = json!("\u{1}".repeat(MAX_VALUE_BYTES));
        let refused = (0..200).find_map(|i| match apply_rule_edit(&t, &RuleEdit::SetValue { path: vec![i], value: Some(long.clone()) }) {
            Ok(next) => {
                t = next;
                None
            }
            Err(e) => Some(e),
        });
        assert!(refused.is_some_and(|e| e.contains("bytes long")));
        assert!(apply_rule_edit(&t, &RuleEdit::Remove { path: vec![0] }).is_ok());
    }

    #[test]
    fn hostile_edits_fail_to_read() {
        for bad in [
            json!(3),
            json!({}),
            json!({"op": "nope"}),
            json!({"op": "setMatch", "match": "some"}),
            json!({"op": "remove", "path": [-1]}),
            json!({"op": "remove", "path": "x"}),
        ] {
            assert!(RuleEdit::from_json(&bad).is_err(), "{bad}");
        }
        assert!(RuleEdit::from_json(&json!({"op": "remove", "path": vec![0; MAX_GROUP_DEPTH + 1]})).is_err());
        assert!(apply_rule_edit(&json!({"all": 3}), &RuleEdit::Remove { path: vec![0] }).is_err());
    }
}
