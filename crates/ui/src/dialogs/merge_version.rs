//! File › Import › Compare and Merge Version…: two dialogs in a row.
//!
//! 1. `dialog.compareWithFile` over `document.compareWithFile`: the other version's file, which parts to compare and
//!    whether to compare only the selected glyphs. Nothing changes.
//! 2. `dialog.mergeFromFile` over `document.mergeFromFile`, asked when the two differ: the list of differences, all
//!    selected. Merge takes the selected ones from the file into the font as one undo step.
//!
//! The second dialog compares again when it opens, so its list is what the font and the file hold then. Without
//! differences the status line says so (`app::notices`), and it also names the locked glyphs a merge left alone.

use std::borrow::Cow;
use std::collections::HashSet;

use craft::behavior::{Selection, keyed};
use craft::ui::contract::{Bind, Props as _, ShowCollection as _};
use craft::ui::list::{List, ListRow};
use craft::ui::patterns::form_dialogs::{CustomContext, DialogFields, FieldValue};
use craft::ui::runtime::env::{Label, WordSet as _};
use egui::{Response, Ui};
use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use super::fields::{Custom, Field, Kind, MAX_LIST_ROWS};
use super::scope;
use super::spec::{After, DialogSpec, Fields, Shaped};
use crate::app::tongue::Tongue;

/// The command the first dialog runs, whose answer asks the second.
pub const COMPARE: &str = "document.compareWithFile";
/// The command the second dialog runs.
pub const MERGE: &str = "document.mergeFromFile";
/// The second dialog's field: the ids of the changes to take.
const TAKE: &str = "take";
/// Rows the list shows before it scrolls.
const LIST_ROWS: u16 = 16;
/// Longest value shown beside a change, in characters.
const MAX_VALUE_CHARS: usize = 40;

/// What the merge takes, with the platform's key for picking rows one by one.
const MERGE_MESSAGE: &str = if cfg!(target_os = "macos") {
    "The selected differences are taken from the file. Click a row with Command held to leave it out."
} else {
    "The selected differences are taken from the file. Click a row with Ctrl held to leave it out."
};

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        "dialog.compareWithFile",
        "Compare and Merge Version",
        COMPARE,
        Fields::Shaped(Shaped { fields: compare_fields, given: |_, given| Ok(given.clone()), params: compare_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Compare", "")
    .message("Compares the open font with another version of it. You choose what to take from the file next.")
    .from_window(scope::from_window),
    DialogSpec::new("dialog.mergeFromFile", "Merge Changes from File", MERGE, Fields::Targeted(merge_fields))
        .after(After { command: COMPARE, params: differences })
        .run_on_ok()
        .buttons("Merge", "")
        .message(MERGE_MESSAGE),
];

craft::ui::words! {
    /// The words of the list of differences.
    pub struct MergeWords {
        info: "glyphcraftMerge.info" = "Font Info";
        masters: "glyphcraftMerge.masters" = "Masters";
        instances: "glyphcraftMerge.instances" = "Instances";
        axes: "glyphcraftMerge.axes" = "Axes";
        kerning: "glyphcraftMerge.kerning" = "Kerning";
        features: "glyphcraftMerge.features" = "Features";
        glyphs: "glyphcraftMerge.glyphs" = "Glyphs";
    }
}

fn compare_fields(_: &Session) -> Vec<Field> {
    let parts = [
        ("glyphs", "Glyphs"),
        ("info", "Font Info"),
        ("masters", "Masters"),
        ("instances", "Instances"),
        ("axes", "Axes"),
        ("kerning", "Kerning"),
        ("features", "Features"),
    ];
    let all = parts.map(|(part, _)| part);
    vec![
        // A UFO and a .glyphspackage are folders, so their path is typed.
        Field::open_file(
            "path",
            "Other Version",
            &["glyphcraft", "glyphs", "ufoz", "designspace"],
            "The font source to compare with; type the path of a UFO or a .glyphspackage folder",
        ),
        Field::multi("parts", "Compare", &parts, &all, "The parts of the font to compare"),
        scope::field(),
    ]
}

fn compare_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["path", "parts"] {
        if let Some(v) = values.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    scope::apply(values, &mut out);
    out
}

/// What the second dialog opens with: the compared file, parts and glyphs; `None` when nothing differs.
fn differences(request: &Value, result: &Value) -> Option<Map<String, Value>> {
    if result.get("changes")?.as_array()?.is_empty() {
        return None;
    }
    let mut out = Map::new();
    out.insert("path".into(), request.get("path")?.clone());
    // A null `glyphs` is every glyph; it keeps the dialog from reading the selection.
    out.insert("glyphs".into(), request.get("glyphs").cloned().unwrap_or(Value::Null));
    for key in ["parts", "tolerance"] {
        if let Some(v) = request.get(key).filter(|v| !v.is_null()) {
            out.insert(key.into(), v.clone());
        }
    }
    Some(out)
}

/// The list of differences between the font and the file `targets` names.
fn merge_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let found = session.query(COMPARE, &Value::Object(targets.clone())).map_err(|e| e.to_string())?;
    let changes = found.get("changes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if changes.len() > MAX_LIST_ROWS {
        return Err(format!("Too many differences to list. Compare fewer parts or only the selected glyphs. Found: {n}", n = changes.len()));
    }
    let words = MergeWords::english();
    let rows: Vec<Value> = changes.iter().filter_map(|change| Some(describe(change, &words).row(change.get("id")?.as_str()?))).collect();
    let ids: Vec<Value> = rows.iter().filter_map(|row| row.get("id").cloned()).collect();
    Ok(vec![Field::custom(
        TAKE,
        "Differences",
        Custom { name: "changes", check, row: Some(row) },
        json!({ "rows": rows }),
        Value::Array(ids),
        "What the file has otherwise than the font; the selected ones are taken from the file",
    )])
}

/// One difference: `A, Bold: width changed (500 → 520)`.
struct Difference {
    /// The glyph, or the part of the font in our words.
    of: String,
    ours: bool,
    /// The name of a master, or nothing.
    master: String,
    done: String,
}

impl Difference {
    fn row(&self, id: &str) -> Value {
        json!({"id": id, "text": self.line(), "of": self.of, "ours": self.ours, "master": self.master, "done": self.done})
    }

    /// In English.
    fn line(&self) -> String {
        format!("{}: {}", with_master(&self.of, &self.master), self.done)
    }
}

fn with_master(of: &str, master: &str) -> String {
    if master.is_empty() { of.to_owned() } else { format!("{of}, {master}") }
}

/// A row of the list ([`Difference::row`]) in the language of `t`. The names of a glyph and a master stay.
fn drawn(t: &Tongue, row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
    if t.is_english() {
        return text("text").to_owned();
    }
    let ours = row.get("ours").and_then(Value::as_bool).unwrap_or_default();
    let of = if ours { t.name(text("of")) } else { Cow::Borrowed(text("of")) };
    t.of_command(&with_master(&of, text("master")), &t.message(text("done")))
}

fn describe(change: &Value, words: &MergeWords) -> Difference {
    let text = |key: &str| change.get(key).and_then(Value::as_str).unwrap_or_default();
    let part = match text("part") {
        "info" => &words.info,
        "masters" => &words.masters,
        "instances" => &words.instances,
        "axes" => &words.axes,
        "kerning" => &words.kerning,
        "features" => &words.features,
        _ => &words.glyphs,
    };
    let (of, ours) = match text("glyph") {
        "" => (part.as_str(), true),
        glyph => (glyph, false),
    };
    Difference { of: of.to_owned(), ours, master: text("master").to_owned(), done: message(change) }
}

/// What is different, as a whole sentence, for the list shows it translated.
fn message(change: &Value) -> String {
    let text = |key: &str| change.get(key).and_then(Value::as_str).unwrap_or_default();
    let field = spaced(text("field"));
    let named = !field.is_empty();
    match (text("kind"), change.get("a").and_then(short).zip(change.get("b").and_then(short))) {
        ("added", _) if named => format!("{field} added"),
        ("added", _) => "added".to_string(),
        ("removed", _) if named => format!("{field} removed"),
        ("removed", _) => "removed".to_string(),
        ("renamed", Some((a, b))) if named => format!("{field} renamed ({a} → {b})"),
        ("renamed", Some((a, b))) => format!("renamed ({a} → {b})"),
        ("renamed", None) if named => format!("{field} renamed"),
        ("renamed", None) => "renamed".to_string(),
        (_, Some((a, b))) if named => format!("{field} changed ({a} → {b})"),
        (_, Some((a, b))) => format!("changed ({a} → {b})"),
        (_, None) if named => format!("{field} changed"),
        (_, None) => "changed".to_string(),
    }
}

/// `kernGroups` as `kern groups`. A field with a space in it is a name or a pair and stays.
fn spaced(field: &str) -> String {
    if field.contains(' ') {
        return field.to_string();
    }
    let mut out = String::new();
    let mut before_lower = false;
    for c in field.chars() {
        if c.is_ascii_uppercase() && before_lower {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
        before_lower = c.is_ascii_lowercase();
    }
    out
}

/// A number, a switch or a short text; `None` for anything longer.
fn short(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(n.as_f64().map_or_else(|| n.to_string(), super::fields::format_number)),
        Value::Bool(b) => Some(b.to_string()),
        Value::String(s) if !s.is_empty() && s.chars().count() <= MAX_VALUE_CHARS && !s.contains('\n') => Some(s.clone()),
        _ => None,
    }
}

/// The rows of the list: id and text.
fn rows_of(field: &Field) -> Vec<(&str, &Value)> {
    let Kind::Custom { data, .. } = &field.kind else { return Vec::new() };
    let list = data.get("rows").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|r| Some((r.get("id")?.as_str()?, r))).collect()
}

/// The ids to take, each one of the list's, in the list's order.
fn check(field: &Field, value: &Value) -> Result<Value, String> {
    let bad = || format!("`{}` must be a list of ids of the listed differences", field.key);
    let rows = rows_of(field);
    let known: HashSet<&str> = rows.iter().map(|(id, _)| *id).collect();
    let mut chosen = HashSet::new();
    for id in value.as_array().ok_or_else(bad)? {
        chosen.insert(id.as_str().filter(|id| known.contains(id)).ok_or_else(bad)?);
    }
    Ok(json!(rows.iter().map(|(id, _)| *id).filter(|id| chosen.contains(id)).collect::<Vec<_>>()))
}

fn row(ui: &mut Ui, fields: &mut DialogFields, _: &mut CustomContext, field: &Field) -> Response {
    let rows = rows_of(field);
    let current = match fields.get(&field.key) {
        Some(FieldValue::Json(v)) => v.clone(),
        _ => field.default.clone(),
    };
    let chosen: HashSet<&str> = current.as_array().map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let before: Vec<usize> = rows.iter().enumerate().filter(|(_, (id, _))| chosen.contains(id)).map(|(at, _)| at).collect();
    let lead = before.last().copied();
    let mut picked = Selection::new(before.clone(), lead, lead);
    let positions: Vec<usize> = (0..rows.len()).collect();
    let t = Tongue::of(ui);
    let text = |at: &usize| rows.get(*at).map(|(_, row)| drawn(&t, row)).unwrap_or_default();
    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(text(at)));
    let out = List::<usize>::new(Label::from(field.shown_label(&t).into_owned()))
        .max_rows(LIST_ROWS)
        .selection(Bind::bound(&mut picked))
        .id_salt(("glyphcraftMergeList", field.key.as_str()))
        .show_items(ui, &source, &mut |at, _| ListRow::new(text(at)));
    let after: HashSet<usize> = picked.items.iter().copied().collect();
    if after != before.iter().copied().collect::<HashSet<_>>() {
        let next: Vec<&str> = rows.iter().enumerate().filter(|(at, _)| after.contains(at)).map(|(_, (id, _))| *id).collect();
        fields.set(field.key.clone(), FieldValue::Json(json!(next)));
    }
    out.response
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use craft::ui::runtime::env::WordSet as _;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{MergeWords, describe};
    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    fn width(app: &GlyphCraftApp, glyph: &str) -> f64 {
        app.session.font().unwrap().glyph(glyph).unwrap().layers[0].width
    }

    /// Two glyphs differ in the other version: the differences are listed after the comparison, only the one left
    /// selected is taken, and a comparison with an equal file asks nothing.
    #[test]
    fn only_the_selected_differences_are_merged() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Other.glyphcraft");
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut other = Session::with_document();
        for (glyph, value) in [("A", 321), ("B", 432)] {
            other.execute("spacing.setWidth", &json!({"glyphs": [glyph], "value": value})).unwrap();
        }
        other.execute("file.saveAs", &json!({"path": file.to_string_lossy()})).unwrap();
        let (a, b) = (width(&app, "A"), width(&app, "B"));
        assert!(a != 321.0 && b != 432.0);

        let compare = |app: &mut GlyphCraftApp| {
            app.fire(CommandRef::new(super::COMPARE));
            form::set(app, "path", &json!(file.to_string_lossy())).unwrap();
            form::set(app, "parts", &json!(["glyphs"])).unwrap();
            form::confirm(app).unwrap();
        };
        compare(&mut app);
        let shown = form::inspect(&app);
        assert_eq!(shown["dialog"], "dialog.mergeFromFile", "{}", app.status);
        let rows = shown["fields"][0]["rows"].as_array().unwrap().clone();
        assert_eq!(rows.len(), 2, "{rows:?}");
        let of_b = rows.iter().find(|r| r["text"].as_str().unwrap().starts_with("B,")).unwrap();
        form::set(&mut app, "take", &json!([of_b["id"]])).unwrap();
        form::confirm(&mut app).unwrap();
        assert_eq!((width(&app, "A"), width(&app, "B")), (a, 432.0));

        app.session.execute("spacing.setWidth", &json!({"glyphs": ["A"], "value": 321})).unwrap();
        compare(&mut app);
        assert!(app.dialogs.open.is_none(), "nothing differs");

        // A difference changes while the dialog is open: OK shows the new list, and what was left out stays out.
        let set = |app: &mut GlyphCraftApp, glyph: &str, value: u32| {
            app.session.execute("spacing.setWidth", &json!({"glyphs": [glyph], "value": value})).unwrap();
        };
        set(&mut app, "A", 500);
        set(&mut app, "B", 501);
        compare(&mut app);
        let rows = form::inspect(&app)["fields"][0]["rows"].as_array().unwrap().clone();
        let of_b = rows.iter().find(|r| r["text"].as_str().unwrap().starts_with("B,")).unwrap();
        form::set(&mut app, "take", &json!([of_b["id"]])).unwrap();
        set(&mut app, "B", 502);
        assert!(form::confirm(&mut app).is_err(), "the list has changed");
        assert_eq!(form::inspect(&app)["fields"][0]["value"], json!([]), "nothing is chosen for the person");
        assert_eq!((width(&app, "A"), width(&app, "B")), (500.0, 502.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_difference_reads_as_a_line() {
        let words = MergeWords::english();
        let line = |change| describe(&change, &words).line();
        assert_eq!(
            line(json!({"part": "glyphs", "kind": "changed", "glyph": "A", "master": "Bold", "field": "width", "a": 500, "b": 520})),
            "A, Bold: width changed (500 → 520)"
        );
        assert_eq!(line(json!({"part": "glyphs", "kind": "added", "glyph": "B", "b": {}})), "B: added");
        assert_eq!(
            line(json!({"part": "info", "kind": "changed", "field": "familyName", "a": "One", "b": "Two"})),
            "Font Info: family name changed (One → Two)"
        );
    }
}
