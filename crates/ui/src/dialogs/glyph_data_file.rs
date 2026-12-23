//! Custom glyph data files, from the Glyph Info panel.
//!
//! - Save as File… (`dialog.saveGlyphData`, `glyphData.writeFile`): the built-in data of the glyphs selected in the
//!   panel, or all of it, as a file to edit.
//! - Edit File… (`dialog.editGlyphData`, `glyphData.setEntries`): adds, changes or removes one glyph's entry in such a
//!   file. A field left empty is not written; in a change it keeps what the file has.
//!
//! The app reads `Info/GlyphData.xml` of its settings folder when it starts; neither dialog changes the data in use.

use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::spec::{DialogSpec, Fields, Shaped};

pub const SAVE: &str = "dialog.saveGlyphData";
pub const EDIT: &str = "dialog.editGlyphData";

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        SAVE,
        "Save Glyph Data File",
        "glyphData.writeFile",
        Fields::Shaped(Shaped { fields: save_fields, given: save_given, params: save_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Save", "")
    .message("The file Info/GlyphData.xml in the settings folder is read when the app starts."),
    DialogSpec::new(
        EDIT,
        "Edit Glyph Data File",
        "glyphData.setEntries",
        Fields::Shaped(Shaped { fields: edit_fields, given: |_, given| Ok(given.clone()), params: edit_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Save", "")
    .message("Fields left empty are not written; in a change they keep what the file has."),
];

/// The glyph's categories, as the file spells them; the first leaves the category out.
const CATEGORIES: [(&str, &str); 9] = [
    ("", "Not Set"),
    ("Letter", "Letter"),
    ("Mark", "Mark"),
    ("Number", "Number"),
    ("Punctuation", "Punctuation"),
    ("Separator", "Separator"),
    ("Symbol", "Symbol"),
    ("Space", "Space"),
    ("Other", "Other"),
];

/// The text fields of an entry: key, label, help.
const TEXTS: [(&str, &str, &str); 6] = [
    ("subCategory", "Subcategory", "Such as Ligature or Nonspacing"),
    ("script", "Script", "Such as latin or cyrillic"),
    ("unicode", "Code Point", "In hexadecimal, such as 00E4"),
    ("production", "Production Name", "The glyph's name in exported fonts"),
    ("sortName", "Sort Name", "The name the glyph sorts under"),
    ("description", "Description", "What the glyph is"),
];
/// Longest text of an entry's field, in characters.
const MAX_TEXT: usize = 1024;

fn save_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::choice(
            "contents",
            "Contents",
            &[("selected", "The Selected Glyphs"), ("all", "All Built-in Glyph Data"), ("empty", "No Glyphs")],
            "all",
            "Which glyphs' built-in data the file starts with",
        ),
        Field::save_file("path", "File", &["xml"], "The glyph data file (.xml) to write"),
    ]
}

/// `names`, the glyphs selected in the panel, picks The Selected Glyphs and stays the target.
fn save_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = given.clone();
    let names = out.entry("names").or_insert_with(|| json!([]));
    if names.as_array().is_some_and(|n| !n.is_empty()) {
        out.entry("contents").or_insert(json!("selected"));
    }
    Ok(out)
}

fn save_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(path) = values.get("path") {
        out.insert("path".into(), path.clone());
    }
    let contents = values.get("contents").and_then(Value::as_str).unwrap_or("all");
    out.insert("from".into(), json!(if contents == "empty" { "empty" } else { "builtin" }));
    if contents != "selected" {
        out.insert("names".into(), Value::Null);
    }
    out
}

fn edit_fields(_: &Session) -> Vec<Field> {
    let mut fields = vec![
        Field::open_file("path", "File", &["xml"], "The glyph data file (.xml) to edit"),
        Field::choice(
            "action",
            "Action",
            &[("add", "Add a Glyph"), ("change", "Change a Glyph"), ("remove", "Remove a Glyph")],
            "add",
            "What to do with the glyph named below",
        ),
        Field::text("name", "Glyph Name", MAX_TEXT, "The glyph's name in the file"),
        Field::choice("category", "Category", &CATEGORIES, "", "The glyph's category; an added glyph needs one"),
    ];
    fields.extend(TEXTS.iter().map(|(key, label, doc)| Field::text(key, label, MAX_TEXT, doc)));
    fields
}

fn edit_params(values: &Map<String, Value>) -> Map<String, Value> {
    let text = |key: &str| values.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let mut out = Map::new();
    if let Some(path) = values.get("path") {
        out.insert("path".into(), path.clone());
    }
    let mut entry = Map::new();
    for key in std::iter::once("category").chain(TEXTS.iter().map(|(key, ..)| *key)) {
        if !text(key).is_empty() {
            entry.insert(key.into(), json!(text(key)));
        }
    }
    match text("action") {
        "remove" => out.insert("remove".into(), json!([text("name")])),
        "change" => out.insert("change".into(), json!([{"name": text("name"), "fields": entry}])),
        _ => {
            entry.insert("name".into(), json!(text("name")));
            out.insert("add".into(), json!([entry]))
        }
    };
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use super::{EDIT, SAVE};
    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    /// The file starts with the selected glyphs' data; one entry is then added, one changed and one removed.
    #[test]
    fn a_file_of_the_selected_glyphs_is_saved_and_edited() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-glyph-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("GlyphData.xml").to_string_lossy().into_owned();
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut confirm = |dialog: &str, params: Value, values: Value| {
            form::open_command(&mut app, &json!({"dialog": dialog, "params": params})).unwrap();
            for (key, value) in values.as_object().unwrap() {
                form::set(&mut app, key, value).unwrap();
            }
            form::confirm(&mut app).unwrap();
            let read = app.session.query("glyphData.readFile", &json!({"path": path})).unwrap();
            read["entries"].as_array().unwrap().clone()
        };
        let names = |entries: &[Value]| entries.iter().map(|e| e["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(&confirm(SAVE, json!({"names": ["A", "B"]}), json!({"path": path}))), ["A", "B"]);
        let edit = |action: &str, name: &str, category: &str| json!({"path": path, "action": action, "name": name, "category": category});
        assert_eq!(names(&confirm(EDIT, json!({}), edit("add", "my-logo", "Symbol"))), ["A", "B", "my-logo"]);
        assert_eq!(confirm(EDIT, json!({}), edit("change", "my-logo", "Letter"))[2]["category"], "Letter");
        assert_eq!(names(&confirm(EDIT, json!({}), edit("remove", "B", ""))), ["A", "my-logo"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
