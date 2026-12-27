//! Fields several dialog packages share: the master pop-up and the rule-tree field of smart filters and guide scopes.

use glyphcraft_glyphquery::{MAX_GROUP_DEPTH, MAX_RULES};
use serde_json::{Value, json};

use super::fields::{Custom, Field, Kind, MAX_CHOICES};
use glyphcraft_engine_base::Session;

/// A pop-up of the active document's masters by name; the value is the master id, the first master at first.
/// `dialog.describe {master}` opens a field keyed `master` on the master given.
pub fn master_field(session: &Session, key: &str, label: &str, doc: &str) -> Field {
    let masters: Vec<(String, String)> =
        session.font().map(|f| f.masters.iter().take(MAX_CHOICES).map(|m| (m.id.clone(), m.name.clone())).collect()).unwrap_or_default();
    Field {
        key: key.into(),
        label: label.into(),
        default: json!(masters.first().map(|(id, _)| id.clone()).unwrap_or_default()),
        kind: Kind::Choice { choices: masters.iter().map(|(id, _)| id.clone()).collect(), labels: masters.into_iter().map(|(_, n)| n).collect() },
        doc: doc.into(),
        group: None,
        same_as: None,
    }
}

// ── Rule trees ──

/// The field kind of a rule tree: `{all | any | none: [rule or group]}` with rules `{property, op, value}`, the shape
/// `fontView.addSmartFilter` takes. The engine checks the rules themselves when the command runs.
pub const RULES: Custom = Custom { name: "ruleTree", check: rules_check };

/// The group kinds with the labels a Match pop-up shows.
pub const MATCH: [(&str, &str); 3] = [("all", "All"), ("any", "Any"), ("none", "None")];

/// Most bytes of a rule tree, as JSON, the field takes.
const MAX_TREE_BYTES: usize = 1 << 20;

/// A rule-tree field starting as `tree`.
pub fn field(key: &str, label: &str, tree: Value, doc: &str) -> Field {
    Field::custom(key, label, RULES, Value::Null, tree, doc)
}

/// The kind of a rule group and its rows, when `tree` is a group.
pub fn group_of(tree: &Value) -> Option<(&'static str, &Vec<Value>)> {
    let m = tree.as_object().filter(|m| m.len() == 1)?;
    let (kind, list) = m.iter().next()?;
    let kind = MATCH.iter().map(|(k, _)| *k).find(|k| *k == kind.as_str())?;
    Some((kind, list.as_array()?))
}

/// `value` when it is a rule tree within the limits, else why not.
fn rules_check(field: &Field, value: &Value) -> Result<Value, String> {
    let key = &field.key;
    let bytes = serde_json::to_string(value).map_or(usize::MAX, |s| s.len());
    if bytes > MAX_TREE_BYTES {
        return Err(format!("`{key}` is {bytes} bytes long; at most {MAX_TREE_BYTES} are allowed"));
    }
    let mut count = 0;
    walk(value, 1, &mut count).map_err(|e| format!("`{key}`: {e}"))?;
    Ok(value.clone())
}

fn walk(group: &Value, depth: usize, count: &mut usize) -> Result<(), String> {
    if depth > MAX_GROUP_DEPTH {
        return Err(format!("rule groups are nested more than {MAX_GROUP_DEPTH} levels deep"));
    }
    let (_, nodes) = group_of(group).ok_or("a rule group is an object with one key, `all`, `any` or `none`, holding a list of rules")?;
    for node in nodes {
        *count += 1;
        if *count > MAX_RULES {
            return Err(format!("a rule tree holds at most {MAX_RULES} rules and groups"));
        }
        let m = node.as_object().ok_or("each rule is an object {property, op, value} or a nested group")?;
        match m.get("property") {
            Some(Value::String(_)) => {}
            Some(_) => return Err("a rule's `property` is text".into()),
            None => walk(node, depth + 1, count)?,
        }
    }
    Ok(())
}

/// A count rule's value typed as text that reads as a number becomes the number. The rule field's check capped the
/// tree's depth, so this recurses within it.
pub fn tidy(node: &mut Value) {
    let Some(m) = node.as_object_mut() else { return };
    if m.contains_key("property") {
        let counts = matches!(m.get("property").and_then(Value::as_str), Some("countOfPaths" | "countOfComponents"));
        if counts && let Some(n) = m.get("value").and_then(Value::as_str).and_then(|t| t.trim().parse::<f64>().ok()).filter(|n| n.is_finite()) {
            m.insert("value".into(), json!(n));
        }
        return;
    }
    for list in m.values_mut() {
        if let Some(nodes) = list.as_array_mut() {
            nodes.iter_mut().for_each(tidy);
        }
    }
}

// ── Colours ──

/// A colour as red, green, blue and alpha bytes.
pub type Rgba8 = [u8; 4];

/// `#RRGGBBAA`.
pub fn hex([r, g, b, a]: Rgba8) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// `#RRGGBB` or `#RRGGBBAA`, either case.
pub fn parse_hex(text: &str) -> Option<Rgba8> {
    glyphcraft_color::palette::Rgba::parse_hex(text.trim()).map(|c| [c.r, c.g, c.b, c.a])
}
