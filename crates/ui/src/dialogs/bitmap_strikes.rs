//! Bitmap Strikes (`dialog.bitmapStrikes`): Font › Bitmap Strikes… adds sizes to the font's bitmap strikes and removes
//! the ticked ones (`bitmap.setStrikes`). Export Bitmap Strikes (`dialog.exportBitmapStrikes`): File › Export › Export
//! Bitmap Strikes…, a tab per kind of file (`bitmap.exportStrikes`): one bitmap font file per strike in a folder, a
//! bitmap-only font, the open font as TrueType with the strikes in it, or one Windows font file.
//!
//! Nothing runs until OK, which runs the command once. A strike's word in the fields is its label: `12`, or `12@4` for
//! one with 4 bits a pixel.

use glyphcraft_engine::Session;
use glyphcraft_engine::model::strike::{BitmapStrike, valid_depth};
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::layers::short_choice;
use super::spec::{DialogSpec, Fields, Shaped, Tab};

const SET: &str = "bitmap.setStrikes";
const EXPORT: &str = "bitmap.exportStrikes";
/// Longest list of sizes the field takes, in characters.
const MAX_SIZES_TEXT: usize = 512;
/// The size offered for a font without strikes.
const FIRST_SIZE: &str = "16";

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        "dialog.bitmapStrikes",
        "Bitmap Strikes",
        SET,
        Fields::Shaped(Shaped { fields: set_fields, given: set_given, params: set_params, link: no_link }),
    )
    .run_on_ok()
    .message("Sizes are in pixels per em. Separate several with commas."),
    DialogSpec::new("dialog.exportBitmapStrikes", "Export Bitmap Strikes", EXPORT, Fields::Tabs(&TABS)),
];

/// The tabs of Export Bitmap Strikes, by the kind of file.
pub const TABS: [Tab; 4] = [
    Tab { id: "files", label: "One File per Strike", dialog: export("dialog.exportStrikeFiles", files_fields, files_params) },
    Tab { id: "otb", label: "Bitmap-Only Font", dialog: export("dialog.exportStrikeFont", otb_fields, otb_params) },
    Tab { id: "embedded", label: "TrueType with Strikes", dialog: export("dialog.exportStrikesEmbedded", embedded_fields, embedded_params) },
    Tab { id: "fon", label: "Windows FON", dialog: export("dialog.exportStrikesFon", fon_fields, fon_params) },
];

const fn export(id: &'static str, fields: fn(&Session) -> Vec<Field>, params: super::spec::Shape) -> DialogSpec {
    DialogSpec::new(id, "Export Bitmap Strikes", EXPORT, Fields::Shaped(Shaped { fields, given: export_given, params, link: no_link }))
        .run_on_ok()
        .buttons("Export", "")
}

fn no_link(_: &mut Map<String, Value>, _: &str) {}

/// `16 pixels`, or `16 pixels, 4 bits` for a grey strike.
fn caption(ppem: u16, depth: u8) -> String {
    if depth == 1 { format!("{ppem} pixels") } else { format!("{ppem} pixels, {depth} bits") }
}

/// Checkboxes for the font's strikes; `None` for a font without any.
fn strikes_field(session: &Session, key: &str, label: &str, ticked: bool, doc: &str) -> Option<Field> {
    let strikes: Vec<(String, String)> =
        session.font().map(|f| f.bitmap_strikes.iter().map(|s| (s.label(), caption(s.ppem, s.depth))).collect()).unwrap_or_default();
    if strikes.is_empty() {
        return None;
    }
    let choices: Vec<(&str, &str)> = strikes.iter().map(|(word, caption)| (word.as_str(), caption.as_str())).collect();
    let words: Vec<&str> = if ticked { choices.iter().map(|(word, _)| *word).collect() } else { Vec::new() };
    Some(Field::multi(key, label, &choices, &words, doc))
}

/// The `{ppem, depth}` a strike's label stands for.
fn spec_of(label: &str) -> Option<Value> {
    let (ppem, depth) = label.split_once('@').unwrap_or((label, "1"));
    let (ppem, depth) = (ppem.parse::<u16>().ok()?, depth.parse::<u8>().ok()?);
    Some(json!({"ppem": ppem, "depth": depth}))
}

/// The labels of the font's strikes that the `[{ppem, depth?}]` list `specs` names.
fn labels_of(session: &Session, specs: &Value) -> Vec<String> {
    let named = |s: &BitmapStrike| {
        specs.as_array().is_some_and(|list| {
            list.iter().any(|v| {
                v.get("ppem").and_then(Value::as_u64) == Some(u64::from(s.ppem))
                    && v.get("depth").and_then(Value::as_u64).is_none_or(|d| d == u64::from(s.depth))
            })
        })
    };
    session.font().map(|f| f.bitmap_strikes.iter().filter(|s| named(s)).map(BitmapStrike::label).collect()).unwrap_or_default()
}

/// The strikes ticked in the field `key`, as the commands take them.
fn ticked(v: &Map<String, Value>, key: &str) -> Vec<Value> {
    v.get(key).and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).filter_map(spec_of).collect()).unwrap_or_default()
}

// ── Bitmap Strikes ─────────────────────────────────────────────────────────────────────────────

fn set_fields(session: &Session) -> Vec<Field> {
    let remove = strikes_field(session, "remove", "Remove", false, "The strikes to delete with their bitmaps");
    let first = if remove.is_none() { FIRST_SIZE } else { "" };
    let mut fields: Vec<Field> = remove.into_iter().collect();
    fields.push(Field {
        default: json!(first),
        ..Field::text("add", "Add Sizes", MAX_SIZES_TEXT, "The sizes to add, in pixels per em, separated by commas")
    });
    fields.push(short_choice(
        "depth",
        "Pixels",
        &[("1", "Black and White"), ("2", "4 Grays"), ("4", "16 Grays"), ("8", "256 Grays")],
        "1",
        "What a pixel of the added strikes can hold",
    ));
    fields.push(Field::bool("rasterize", "Draw from the Outlines", true, "Fill the added strikes from the outlines; off: the strikes start empty"));
    fields
}

/// Field values from the command's parameters: the sizes of `add` as text, with the depth of the first.
fn set_given(session: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = given.clone();
    if let Some(Value::Array(list)) = given.get("add") {
        let sizes: Vec<String> = list.iter().filter_map(|v| v.get("ppem").and_then(Value::as_u64)).map(|n| n.to_string()).collect();
        out.insert("add".into(), json!(sizes.join(", ")));
        let depth = list.first().and_then(|v| v.get("depth")).and_then(Value::as_u64).and_then(|d| u8::try_from(d).ok());
        if let Some(depth) = depth.filter(|d| valid_depth(*d)) {
            out.insert("depth".into(), json!(depth.to_string()));
        }
    }
    if let Some(remove) = out.remove("remove") {
        let labels = labels_of(session, &remove);
        if !labels.is_empty() {
            out.insert("remove".into(), json!(labels));
        }
    }
    Ok(out)
}

/// What is no size stays as it was typed, so the command refuses it and the dialog stays open.
fn set_params(v: &Map<String, Value>) -> Map<String, Value> {
    let depth = v.get("depth").and_then(Value::as_str).and_then(|d| d.parse::<u8>().ok()).unwrap_or(1);
    let typed = v.get("add").and_then(Value::as_str).unwrap_or_default();
    let add: Vec<Value> = typed
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|size| !size.is_empty())
        .map(|size| match size.parse::<u16>() {
            Ok(ppem) => json!({"ppem": ppem, "depth": depth}),
            Err(_) => json!({"ppem": size, "depth": depth}),
        })
        .collect();
    let mut out = Map::new();
    out.insert("add".into(), Value::Array(add));
    out.insert("remove".into(), Value::Array(ticked(v, "remove")));
    out.insert("rasterize".into(), v.get("rasterize").cloned().unwrap_or(Value::Bool(true)));
    out
}

// ── Export Bitmap Strikes ──────────────────────────────────────────────────────────────────────

fn export_strikes_field(session: &Session) -> Vec<Field> {
    strikes_field(session, "strikes", "Strikes", true, "The strikes to write").into_iter().collect()
}

fn files_fields(session: &Session) -> Vec<Field> {
    let mut fields = export_strikes_field(session);
    fields.push(Field::choice(
        "format",
        "Format",
        &[("bdf", "BDF"), ("pcf", "PCF"), ("pcf.gz", "PCF, Compressed"), ("fnt", "Windows FNT"), ("pk", "TeX PK")],
        "bdf",
        "The format of the files; all but BDF hold black-and-white strikes only",
    ));
    fields.push(Field::folder("destination", "Folder", "The folder the files go into, named after the family and the size"));
    fields
}

fn one_file(session: &Session, extension: &str, doc: &str) -> Vec<Field> {
    let mut fields = export_strikes_field(session);
    fields.push(Field::save_file("path", "File", &[extension], doc));
    fields
}

fn otb_fields(session: &Session) -> Vec<Field> {
    one_file(session, "otb", "The font file to write, with the strikes and no outlines")
}

fn embedded_fields(session: &Session) -> Vec<Field> {
    one_file(session, "ttf", "The TrueType font to write, with the outlines and the strikes")
}

fn fon_fields(session: &Session) -> Vec<Field> {
    one_file(session, "fon", "The Windows font file to write; it holds black-and-white strikes only")
}

/// Field values from the command's parameters: the strikes by their labels.
fn export_given(session: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    if session.font().is_ok_and(|f| f.bitmap_strikes.is_empty()) {
        return Err("Export Bitmap Strikes: the font has no bitmap strikes; add one with Font › Bitmap Strikes… first".into());
    }
    let mut out = given.clone();
    if let Some(strikes) = given.get("strikes") {
        out.insert("strikes".into(), json!(labels_of(session, strikes)));
    }
    Ok(out)
}

fn export_params(v: &Map<String, Value>, format: Option<&str>) -> Map<String, Value> {
    let mut out = v.clone();
    out.insert("strikes".into(), Value::Array(ticked(v, "strikes")));
    if let Some(format) = format {
        out.insert("format".into(), json!(format));
    }
    out
}

fn files_params(v: &Map<String, Value>) -> Map<String, Value> {
    export_params(v, None)
}

fn otb_params(v: &Map<String, Value>) -> Map<String, Value> {
    export_params(v, Some("otb"))
}

fn embedded_params(v: &Map<String, Value>) -> Map<String, Value> {
    export_params(v, Some("embedded"))
}

fn fon_params(v: &Map<String, Value>) -> Map<String, Value> {
    export_params(v, Some("fon"))
}
