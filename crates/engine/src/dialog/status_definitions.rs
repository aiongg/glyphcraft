//! Status Definitions (row `dialog.statusDefinitions`): the dialog of Font › Status Definitions… over
//! `font.setStatusDefinitions`.
//!
//! Its one field, `statuses`, is the whole list as OK sends it, each colour as `#RRGGBBAA`:
//! `[{code, name, color, isDefault}]`; a colour finer than eight bits also keeps its four numbers as `exact`, which OK
//! sends while the colour is left as it was. `was` is the number a status had when the dialog opened, which OK sends
//! once the code differs, so that the glyphs take the new one. It opens on the font's definitions. Each status is a row of its name, code,
//! colour, a Default checkbox (ticking one unticks the others) and Remove; Add Status adds one with the next free
//! code ([`apply`] makes those edits). Nothing changes while the dialog is open (run on OK): OK runs the command once, one undo step, and a list the
//! command refuses (a code or name used twice) keeps the dialog open with the message. Cancel changes nothing.

use serde_json::{Map, Value, json};

use super::common::{Rgba8, hex, parse_hex};
use super::fields::{Custom, Field};
use super::spec::{DialogSpec, Fields, Shaped};
use crate::cmd::status::{MAX_STATUS_CODE, MAX_STATUS_DEFINITIONS, StatusDef, definitions};
use glyphcraft_engine_base::Session;

/// The field holding the list.
pub const STATUSES: &str = "statuses";
/// The colour a new status starts in.
const NEW_COLOR: Rgba8 = [0x88, 0x88, 0x88, 0xff];
/// Longest status name, in characters.
const MAX_NAME_CHARS: usize = 64;

pub const SPECS: &[DialogSpec] = &[DialogSpec::new(
    "dialog.statusDefinitions",
    "Status Definitions",
    "font.setStatusDefinitions",
    Fields::Shaped(Shaped { fields, given, params, link }),
)
.run_on_ok()];

/// The list editor.
pub const STATUSES_KIND: Custom = Custom { name: "statusDefinitions", check };

/// One status as the field keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub code: i64,
    pub name: String,
    pub color: Rgba8,
    pub is_default: bool,
    /// The font's own numbers where eight bits don't hold them.
    pub exact: Option<[f64; 4]>,
    /// The code the font has it under; `None` for a new status.
    pub was: Option<i64>,
}

/// A colour from four numbers from 0 to 1, in the eight bits the field writes.
fn bytes(color: [f64; 4]) -> Rgba8 {
    color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn unit(c: u8) -> f64 {
    f64::from(c) / 255.0
}

impl Entry {
    fn of(def: &StatusDef) -> Entry {
        let color = bytes(def.color);
        let exact = (color.map(unit) != def.color).then_some(def.color);
        Entry { code: def.code, name: def.name.clone(), color, is_default: def.is_default, exact, was: Some(def.code) }
    }

    fn to_json(&self) -> Value {
        let mut out = json!({"code": self.code, "name": self.name, "color": hex(self.color), "isDefault": self.is_default});
        if let (Some(exact), Some(out)) = (self.exact, out.as_object_mut()) {
            out.insert("exact".into(), json!(exact));
        }
        if let (Some(was), Some(out)) = (self.was, out.as_object_mut()) {
            out.insert("was".into(), json!(was));
        }
        out
    }

    /// The entry as `font.setStatusDefinitions` takes it: the colour as four numbers from 0 to 1.
    fn to_param(&self) -> Value {
        // A changed colour no longer rounds from the old numbers.
        let color = self.exact.filter(|exact| bytes(*exact) == self.color).unwrap_or_else(|| self.color.map(unit));
        let mut out = json!({"code": self.code, "name": self.name, "color": color, "isDefault": self.is_default});
        if let (Some(was), Some(out)) = (self.was.filter(|was| *was != self.code), out.as_object_mut()) {
            out.insert("was".into(), json!(was));
        }
        out
    }

    fn parse(v: &Value) -> Result<Entry, String> {
        let code = v.get("code").and_then(Value::as_i64).filter(|c| (0..=MAX_STATUS_CODE).contains(c));
        let code = code.ok_or_else(|| format!("`code` must be a whole number from 0 to {MAX_STATUS_CODE}"))?;
        let name = v.get("name").and_then(Value::as_str).ok_or("`name` must be text")?;
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("a name has at most {MAX_NAME_CHARS} characters"));
        }
        let color = v.get("color").and_then(Value::as_str).and_then(parse_hex).ok_or("`color` must be written #RRGGBB or #RRGGBBAA")?;
        let is_default = match v.get("isDefault") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("`isDefault` must be true or false".into()),
        };
        let exact = v.get("exact").and_then(|e| serde_json::from_value::<[f64; 4]>(e.clone()).ok());
        let exact = exact.filter(|e| e.iter().all(|c| (0.0..=1.0).contains(c)));
        let was = v.get("was").and_then(Value::as_i64).filter(|c| (0..=MAX_STATUS_CODE).contains(c));
        Ok(Entry { code, name: name.to_string(), color, is_default, exact, was })
    }
}

/// The entries of a `statuses` value.
pub fn entries(value: &Value) -> Result<Vec<Entry>, String> {
    let list = value.as_array().ok_or("the statuses are not a list")?;
    if list.len() > MAX_STATUS_DEFINITIONS {
        return Err(format!("at most {MAX_STATUS_DEFINITIONS} statuses can be defined"));
    }
    list.iter().enumerate().map(|(i, v)| Entry::parse(v).map_err(|e| format!("status {}: {e}", i + 1))).collect()
}

fn to_value(list: &[Entry]) -> Value {
    Value::Array(list.iter().map(Entry::to_json).collect())
}

fn fields(session: &Session) -> Vec<Field> {
    let defs = session.font().map(definitions).unwrap_or_default();
    let list: Vec<Entry> = defs.iter().map(Entry::of).collect();
    vec![Field::custom(
        STATUSES,
        "",
        STATUSES_KIND,
        Value::Null,
        to_value(&list),
        "The font's statuses: [{code, name, color (#RRGGBBAA), isDefault, was?: the code its glyphs have, so that they take `code`}]; codes and names unique, at most one default",
    )]
}

fn given(_: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    if let Some(key) = p.keys().find(|k| k.as_str() != STATUSES) {
        return Err(format!("unknown parameter `{key}`: the dialog takes `{STATUSES}`"));
    }
    Ok(p.clone())
}

fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let list = v.get(STATUSES).map(entries).and_then(Result::ok).unwrap_or_default();
    let mut out = Map::new();
    out.insert(STATUSES.into(), Value::Array(list.iter().map(Entry::to_param).collect()));
    out
}

fn link(_: &mut Map<String, Value>, _: &str) {}

fn check(field: &Field, value: &Value) -> Result<Value, String> {
    entries(value).map(|list| to_value(&list)).map_err(|e| format!("`{}`: {e}", field.key))
}

/// A new status after `list`: the next free code and a name no other status has.
pub fn added(list: &[Entry]) -> Entry {
    let code = list.iter().map(|e| e.code).max().map_or(0, |c| c.saturating_add(1)).min(MAX_STATUS_CODE);
    let mut n = list.len() + 1;
    let name = loop {
        let name = format!("Status {n}");
        if !list.iter().any(|e| e.name == name) || n > MAX_STATUS_DEFINITIONS * 2 {
            break name;
        }
        n += 1;
    };
    Entry { code, name, color: NEW_COLOR, is_default: false, exact: None, was: None }
}

/// One edit of the list, as a row's controls make it.
pub enum Edit {
    Name(usize, String),
    Code(usize, i64),
    Color(usize, Rgba8),
    Default(usize),
    Remove(usize),
    Add,
}

/// `list` after `edit`: one default at most, codes in range, names trimmed.
pub fn apply(mut list: Vec<Entry>, edit: Edit) -> Vec<Entry> {
    match edit {
        Edit::Name(i, name) => {
            if let Some(e) = list.get_mut(i) {
                e.name = name.trim().chars().take(MAX_NAME_CHARS).collect();
            }
        }
        Edit::Code(i, code) => {
            if let Some(e) = list.get_mut(i) {
                e.code = code.clamp(0, MAX_STATUS_CODE);
            }
        }
        Edit::Color(i, color) => {
            if let Some(e) = list.get_mut(i) {
                e.color = color;
            }
        }
        Edit::Default(i) => {
            let was = list.get(i).is_some_and(|e| e.is_default);
            for (at, e) in list.iter_mut().enumerate() {
                e.is_default = at == i && !was;
            }
        }
        Edit::Remove(i) => {
            if i < list.len() {
                list.remove(i);
            }
        }
        Edit::Add => {
            if list.len() < MAX_STATUS_DEFINITIONS {
                let next = added(&list);
                list.push(next);
            }
        }
    }
    list
}
