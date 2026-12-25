//! `font.record.set`, `font.record.note`, `font.record.remove`, `font.record.get` and `font.record.list`: JSON values
//! the font carries under names ([`crate::font_record`] holds the format, the limits and the rule for undo).

use serde_json::{Value, json};

use super::*;
use crate::font_record::{self as record, Kind};
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.record.set",
            "Keep in Font",
            [],
            None,
            "{name: string (1 to 64 ASCII letters, digits, `.`, `_`, `-`), value: any (JSON but null; at most 256 KB as text, 16 levels deep, 50,000 parts)} keep a value a person made in the font, under a name, as one undo step; it is saved with the font in every source format. The value there is replaced; the same value again changes nothing. At most 64 values and 1 MB in one font. A name that holds a note (font.record.note) is refused → {name, changed: bool}",
            has_doc,
            set
        ),
        cmd!(
            "font.record.note",
            "Note in Font",
            [],
            None,
            "{name: string, value: any} as font.record.set, for what a program notes by itself, such as what was looked at: no undo step, undo and redo leave it as it is, and an unmodified document stays unmodified; the next save writes it. Refused while a change is being previewed, and for a name that holds a value a person made → {name, changed: bool}",
            has_doc,
            note
        ),
        cmd!(
            "font.record.remove",
            "Remove from Font Record",
            [],
            None,
            "{name: string} take a value out of the font: one undo step for a value a person made, none for a note. A name the font does not hold changes nothing → {name, removed: bool}",
            has_doc,
            remove
        ),
        cmd!(
            query "font.record.get",
            "Font Record Value",
            [],
            None,
            "{name: string} the value the font keeps under a name → {name, kind: \"made\"|\"noted\"|null, value} (kind and value are null when there is none, or none that can be read)",
            has_doc,
            get
        ).own_text(const { &["value"] }),
        cmd!(
            query "font.record.list",
            "Font Record",
            [],
            None,
            "{} the values the font keeps, those a person made first → {values: [{name, kind: \"made\"|\"noted\", bytes, readable: bool (false: not a value, or over a limit)}]}",
            has_doc,
            list
        ),
    ]
}

/// The name and the value a call gives.
fn given<'a>(p: &Params<'a>) -> Result<(&'a str, &'a Value)> {
    let name = p.str("name")?;
    let value = p.get("value").ok_or_else(|| p.bad("`value` is required and is not null; font.record.remove takes a value out"))?;
    Ok((name, value))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.record.set", v)?;
    let (name, value) = given(&p)?;
    let changed = s.edit("Keep in Font", |font| {
        let mut data = font.info.user_data.clone();
        let changed = record::put(&mut data, Kind::Made, name, value).map_err(|e| p.bad(e))?;
        if changed {
            std::sync::Arc::make_mut(&mut font.info).user_data = data;
        }
        Ok(changed)
    })?;
    Ok(json!({"name": name, "changed": changed}))
}

fn note(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.record.note", v)?;
    let (name, value) = given(&p)?;
    let changed = s.note_in_font(|data| {
        let changed = record::put(data, Kind::Noted, name, value).map_err(|e| p.bad(e))?;
        Ok((changed, changed))
    })?;
    Ok(json!({"name": name, "changed": changed}))
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.record.remove", v)?;
    let name = p.str("name")?;
    let removed = match record::kind_of(s.font()?, name) {
        None => false,
        Some(Kind::Made) => {
            s.edit("Remove from Font Record", |font| Ok(record::remove(&mut std::sync::Arc::make_mut(&mut font.info).user_data, name).is_some()))?
        }
        Some(Kind::Noted) => s.note_in_font(|data| {
            let removed = record::remove(data, name).is_some();
            Ok((removed, removed))
        })?,
    };
    Ok(json!({"name": name, "removed": removed}))
}

fn get(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.record.get", v)?;
    let name = p.str("name")?;
    let (kind, value) = record::get(s.font()?, name).map_or((None, Value::Null), |(kind, value)| (Some(kind.id()), value));
    Ok(json!({"name": name, "kind": kind, "value": value}))
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("font.record.list", v)?;
    let rows = record::list(s.font()?);
    let values: Vec<Value> =
        rows.into_iter().map(|r| json!({"name": r.name, "kind": r.kind.id(), "bytes": r.bytes, "readable": r.readable})).collect();
    Ok(json!({"values": values}))
}
