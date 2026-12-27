//! Rename Glyphs by Name List (row `dialog.renameGlyphsByNamelist`): the dialog of Font › Rename Glyphs by Name List…
//! over `font.renameGlyphsByNamelist`.
//!
//! | Field | Parameter |
//! |---|---|
//! | Names From: A File, Pasted Text, Nice Names, Production Names | which of `namelist` or `text` is sent |
//! | Name List File | `namelist`, a file's path |
//! | Name List | `text`, the lines of a name list |
//! | Update References | `updateReferences` |
//! | Update Feature Code | `updateFeatureCode` |
//! | Renames | none: what OK will rename, old name, new name and the problem of a clash ([`preview`]) |
//!
//! Nothing changes while the dialog is open (run on OK): the Renames list is read from the font after every change
//! with `cmd::encodings::preview_renames`, the function the command itself checks with, so the list shows exactly what
//! OK does. A list with a problem is refused whole, and the dialog stays open with the message. From the menu it
//! renames the glyphs selected in Font View; with none selected, and without `glyphs` in the dialog's params, it
//! renames every glyph of the font (never only the glyph the edit view shows).

use serde_json::{Map, Value, json};

use super::fields::{Custom, Field};
use super::spec::{DialogSpec, Fields, Shaped};
use crate::cmd::encodings::{BUILTIN_NAMELISTS, NameSource, PlannedRename, preview_renames};
use glyphcraft_engine_base::Session;

/// The command the dialog runs.
pub const COMMAND: &str = "font.renameGlyphsByNamelist";
/// The field keys.
pub const SOURCE: &str = "source";
pub const FILE: &str = "file";
pub const TEXT: &str = "text";
pub const UPDATE: &str = "updateReferences";
pub const UPDATE_CODE: &str = "updateFeatureCode";
pub const PREVIEW: &str = "preview";
/// Longest pasted name list, in characters.
const MAX_TEXT_CHARS: usize = 1_000_000;
/// Most renames the Renames list holds; the count above it says how many there are in all.
pub const MAX_PREVIEW_ROWS: usize = 2_000;

pub const SPECS: &[DialogSpec] = &[DialogSpec::new(
    "dialog.renameGlyphsByNamelist",
    "Rename Glyphs by Name List",
    COMMAND,
    Fields::Shaped(Shaped { fields, given, params, link }),
)
.run_on_ok()
.buttons("Rename", "")
.annotate(preview)];

/// The Renames list: the value is `{renames: [{from, to, problem}], count, error}`, filled by [`preview`].
pub const PREVIEW_KIND: Custom = Custom { name: "renamePreview", check };

fn fields(_: &Session) -> Vec<Field> {
    let sources = [("file", "A File"), ("text", "Pasted Text"), ("nice", "Nice Names"), ("production", "Production Names")];
    vec![
        Field::choice(
            SOURCE,
            "Names From",
            &sources,
            "file",
            "Where the new names come from: a name-list file, pasted lines, or the glyph data's nice or production names",
        ),
        Field::open_file(FILE, "Name List File", &["nam", "txt"], "A name-list file: lines 0x0041 A, U+0041 A or A;0041"),
        Field::text_area(TEXT, "Name List", MAX_TEXT_CHARS, 6, "The lines of a name list, pasted: 0x0041 A, U+0041 A or A;0041"),
        Field::bool(UPDATE, "Update References", true, "Components, metrics keys, kerning, groups and the glyph order follow the new names"),
        Field::bool(UPDATE_CODE, "Update Feature Code", false, "Prefixes, classes and features written by hand follow the new names"),
        Field::custom(
            PREVIEW,
            "Renames",
            PREVIEW_KIND,
            Value::Null,
            json!({"renames": [], "count": 0, "error": null}),
            "What OK renames: each glyph's old and new name, and why a rename cannot be made",
        ),
    ]
}

/// The dialog's params in the command's shape: `namelist` (nice, production or a path) or `text` picks the
/// source; `glyphs` passes through, and without it every glyph is renamed.
fn given(_: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for (key, value) in p {
        match key.as_str() {
            "namelist" => match value.as_str() {
                Some(list @ ("nice" | "production")) => {
                    out.insert(SOURCE.into(), json!(list));
                }
                Some(path) => {
                    out.insert(SOURCE.into(), json!("file"));
                    out.insert(FILE.into(), json!(path));
                }
                None => return Err("`namelist` must be a path, nice or production".into()),
            },
            TEXT => {
                out.insert(SOURCE.into(), json!("text"));
                out.insert(TEXT.into(), value.clone());
            }
            SOURCE | FILE | UPDATE | UPDATE_CODE | "glyphs" => {
                out.insert(key.clone(), value.clone());
            }
            other => {
                return Err(format!("unknown parameter `{other}`: the dialog takes namelist, text, glyphs, updateReferences and updateFeatureCode"));
            }
        }
    }
    // A null `glyphs` is every glyph: it keeps the dialog from taking the selection as its targets.
    out.entry("glyphs").or_insert(Value::Null);
    Ok(out)
}

fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    match v.get(SOURCE).and_then(Value::as_str).unwrap_or("file") {
        "text" => {
            out.insert(TEXT.into(), v.get(TEXT).cloned().unwrap_or_else(|| json!("")));
        }
        list @ ("nice" | "production") => {
            out.insert("namelist".into(), json!(list));
        }
        _ => {
            if let Some(path) = v.get(FILE) {
                out.insert("namelist".into(), path.clone());
            }
        }
    }
    out.insert(UPDATE.into(), v.get(UPDATE).cloned().unwrap_or(json!(true)));
    out.insert(UPDATE_CODE.into(), v.get(UPDATE_CODE).cloned().unwrap_or(json!(false)));
    out
}

fn link(_: &mut Map<String, Value>, _: &str) {}

/// The Renames list for the command's parameters `params`: the renames OK would make, at most [`MAX_PREVIEW_ROWS`],
/// how many there are, and why the source cannot be used.
pub fn preview(session: &Session, params: &Value) -> Map<String, Value> {
    let shown = match planned(session, params) {
        Ok(list) => {
            let count = list.len();
            let rows: Vec<Value> =
                list.into_iter().take(MAX_PREVIEW_ROWS).map(|r| json!({"from": r.from, "to": r.to, "problem": r.problem})).collect();
            json!({"renames": rows, "count": count, "error": null})
        }
        Err(e) => json!({"renames": [], "count": 0, "error": e}),
    };
    let mut out = Map::new();
    out.insert(PREVIEW.into(), shown);
    out
}

fn planned(session: &Session, params: &Value) -> Result<Vec<PlannedRename>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let data = session.glyph_data().map_err(|e| e.to_string())?;
    let source = match (params.get("namelist").and_then(Value::as_str), params.get(TEXT).and_then(Value::as_str)) {
        (_, Some(text)) if text.trim().is_empty() => return Err("Paste the lines of a name list.".into()),
        (_, Some(text)) => NameSource::Text(text),
        (Some(list), None) => {
            // The dialog queries declare no file parameters, so the automation roots are checked here.
            if !BUILTIN_NAMELISTS.contains(&list) {
                crate::file_access::check_read(std::path::Path::new(list))?;
            }
            NameSource::List(list)
        }
        (None, None) => return Err("Choose a name-list file.".into()),
    };
    let targets: Option<Vec<String>> =
        params.get("glyphs").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect());
    preview_renames(font, &data, source, targets.as_deref()).map_err(|e| e.to_string())?
}

fn check(field: &Field, _: &Value) -> Result<Value, String> {
    Err(format!("`{}` shows what OK will rename; it is not set", field.key))
}
