//! `document.setDisplayStrings` and `document.displayStrings`: the Edit View tab texts a document
//! stores, as data. The window writes its open tabs through the same `Session::set_display_strings`.

use serde_json::{Value, json};

use super::*;
use crate::params::Params;

/// Most strings one request stores.
const MAX_STRINGS: usize = 256;
/// Most bytes in one string.
const MAX_STRING_BYTES: usize = 64 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "document.setDisplayStrings",
            "Set Display Strings",
            [],
            None,
            "{strings: [string] (at most 256, each at most 64 KB; the texts of the Edit View tabs, a glyph with no character written as `/name`)} replaces the active document's display strings. It is document state the file keeps, not an undo step, and an unmodified document stays unmodified. A font whose Write DisplayStrings parameter is off holds them but does not write them → {changed: bool, written: bool}",
            has_doc,
            set_strings
        ),
        cmd!(
            query "document.displayStrings",
            "Display Strings",
            [],
            None,
            "{} the active document's display strings → {strings: [string], written: bool} (written: false when the Write DisplayStrings parameter is off, so saving leaves them out)",
            has_doc,
            get_strings
        ),
    ]
}

/// Whether saving writes the document's display strings (the Write DisplayStrings parameter is not off).
fn written(font: &glyphcraft_model::Font) -> bool {
    font.info.params.get("Write DisplayStrings").and_then(glyphcraft_model::param_flag) != Some(false)
}

fn set_strings(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("document.setDisplayStrings", v)?;
    let strings: Vec<String> = p.strings("strings")?.into_iter().map(str::to_string).collect();
    if strings.len() > MAX_STRINGS {
        return Err(p.bad(format!("`strings` holds at most {MAX_STRINGS} strings, got {}", strings.len())));
    }
    if strings.iter().any(|t| t.len() > MAX_STRING_BYTES) {
        return Err(p.bad(format!("each of `strings` is at most {} KB", MAX_STRING_BYTES / 1024)));
    }
    let changed = *s.font()?.display_strings != strings;
    s.set_display_strings(strings)?;
    Ok(json!({"changed": changed, "written": written(s.font()?)}))
}

fn get_strings(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("document.displayStrings", v)?;
    let font = s.font()?;
    Ok(json!({"strings": *font.display_strings, "written": written(font)}))
}
