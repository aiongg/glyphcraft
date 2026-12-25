//! Templates: the settings of Proof under a name, kept on this computer for every font. A template has no text of its own: it
//! says which of My texts shows, or the path of the text file.

use std::rc::Rc;

use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use serde_json::{Map, Value};

use super::styles::{self, Styles};
use crate::places::{Place, PlaceCx};

/// The part of the window's work they are kept as, and the most bytes it takes.
pub const PART: &str = "proof.templates";
pub const MAX_BYTES: usize = 64 * 1024;
/// The command that takes, keeps and deletes one, and asks for a name without parameters.
pub const COMMAND: &str = "places.proofTemplate";
/// Its parameters: the name of the template to take, to keep the settings under, and to delete.
pub const TAKE: &str = "name";
pub const KEEP: &str = "saveAs";
pub const DELETE: &str = "remove";
/// Most characters of a name, and most templates.
pub const MAX_NAME: usize = 60;
const MOST: usize = 40;

/// What a template has of the state [`Place::save`] gives. How large the page shows and where a press leads are no settings
/// of the page.
const SETTINGS: [&str; 12] = ["page", "text", "language", "mine", "words", "points", "columns", "lead", "format", "paper", "black", "features"];

pub type Templates = Map<String, Value>;

/// The templates in `kept`. One that cannot be read is left out.
pub fn read(kept: &Value) -> Templates {
    let good = |(name, one): &(&String, &Value)| !name.trim().is_empty() && name.chars().count() <= MAX_NAME && one.is_object();
    kept.as_object().into_iter().flatten().filter(good).take(MOST).map(|(name, one)| (name.clone(), one.clone())).collect()
}

/// `all` with `one` under `name`, in place of a template of that name.
pub fn with(mut all: Templates, name: &str, one: Value) -> Result<Templates, String> {
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        return Err("a template needs a name".into());
    }
    all.insert(name, one);
    let bytes = serde_json::to_string(&all).map_or(usize::MAX, |text| text.len());
    if all.len() > MOST || bytes > MAX_BYTES {
        return Err(format!("there is room for {MOST} templates, {} KB together; delete one first", MAX_BYTES / 1024));
    }
    Ok(all)
}

/// The settings `proof` has now, as a template.
pub fn now(proof: &mut dyn Place, cx: &mut PlaceCx<'_>) -> Value {
    let doc = Rc::clone(&cx.view.doc);
    let all = Styles::default().of(&doc, || cx.old_window().session.designspace().ok());
    let instance = styles::held(&doc, &all, cx.view.weight).and_then(|nth| all.list.get(nth)).map(|style| style.name.as_str());
    let file = proof.work().into_iter().find(|(part, _)| *part == "proof.file").map(|(_, path)| path);
    of(&proof.save(), file, instance)
}

fn of(state: &Value, file: Option<Value>, instance: Option<&str>) -> Value {
    let mut one: Map<String, Value> = SETTINGS.iter().filter_map(|key| Some(((*key).to_string(), state.get(*key)?.clone()))).collect();
    if state.get("text").and_then(Value::as_str) == Some("file") {
        one.extend(file.map(|path| ("file".to_string(), path)));
    }
    one.extend(instance.map(|name| ("instance".to_string(), name.into())));
    Value::Object(one)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_damaged_template_is_left_out_and_too_many_are_refused() {
        let long = "x".repeat(MAX_NAME + 1);
        let kept = json!({ "One": {"page": "text"}, "Two": 7, " ": {}, long: {} });
        assert_eq!(Value::Object(read(&kept)), json!({ "One": {"page": "text"} }));
        assert!(read(&json!([1])).is_empty());

        assert!(with(Map::new(), "  ", json!({})).is_err());
        assert!(with(Map::new(), "One", json!("x".repeat(MAX_BYTES))).is_err());
        let full = (0..MOST).fold(Map::new(), |all, nth| with(all, &format!(" {nth} "), json!({})).unwrap());
        assert!(with(full.clone(), "One more", json!({})).is_err());
        assert_eq!(with(full, "0", json!({"lead": 120})).unwrap()["0"], json!({"lead": 120}), "the same name is replaced");
    }
}
