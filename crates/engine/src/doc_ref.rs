//! Which open font a parameter means.
//!
//! Inside the app a font is known by its document's id ([`DocState::id`]), written `document:12` where a parameter or a
//! dialog's value holds it ([`of`]). It keeps meaning that font whatever is opened, closed or renamed; once the font is
//! closed it means none. A script may also give the font's title, the path it was opened from, or, where the command says
//! so, its position among the open documents. A title or path of two open fonts is refused with both of them named, so
//! that nothing works on a font nobody meant.
//!
//! [`find`] and [`find_text`] are the only lookup. [`choices`] lists the open fonts for a dialog. Ids mean nothing in
//! another session, so what outlives this one (a recorded macro, the log) gets names instead ([`lasting`]).

use std::borrow::Cow;
use std::path::Path;

use serde_json::{Map, Value};

use crate::{DocState, Session};

/// What a reference starts with; the document's id follows.
const PREFIX: &str = "document:";
/// Most fonts a refusal lists.
const MAX_LISTED: usize = 8;
/// Why a reference to a closed font is refused.
const CLOSED: &str = "the font it means has been closed: choose an open one";

/// The reference to the document `id`.
pub fn of(id: u64) -> String {
    format!("{PREFIX}{id}")
}

/// The id `text` holds when it is a reference, whether or not that document is open.
pub fn id_in(text: &str) -> Option<u64> {
    let digits = text.strip_prefix(PREFIX)?;
    // `parse` takes a sign.
    if digits.bytes().all(|b| b.is_ascii_digit()) { digits.parse().ok() } else { None }
}

/// The open document `value` names: a reference, a title, a path, or a position among the open documents.
pub fn find(s: &Session, value: &Value) -> Result<u64, String> {
    match value {
        Value::Number(n) => n
            .as_u64()
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| s.documents().get(at))
            .map(|d| d.id)
            .ok_or_else(|| format!("there is no open document {n}")),
        Value::String(text) => find_text(s, text)?.ok_or_else(|| format!("no open document is called or saved as `{text}`")),
        _ => Err("an open document's position, title, path or reference is needed".into()),
    }
}

/// The open document `text` names: a reference, a title or a path. `None` when no open document has that title or path:
/// it may be a file. A reference to a closed document and a name two documents have are errors.
pub fn find_text(s: &Session, text: &str) -> Result<Option<u64>, String> {
    if let Some(id) = id_in(text) {
        return if s.position_of(id).is_some() { Ok(Some(id)) } else { Err(format!("`{text}`: {CLOSED}")) };
    }
    let path = Path::new(text);
    // Where a link leads is told only to who may read there.
    let real = |p: &Path| if may_be_told(p) { std::fs::canonicalize(p).ok() } else { None };
    let place = real(path);
    let named: Vec<&DocState> = s
        .documents()
        .iter()
        .filter(|d| {
            let saved_there = |p: &Path| p == path || (place.is_some() && real(p) == place);
            d.title == text || d.path.as_deref().is_some_and(saved_there)
        })
        .collect();
    match named.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one.id)),
        several => Err(ambiguous(text, several)),
    }
}

/// [`find`], as the reference a dialog holds.
pub fn reference(s: &Session, value: &Value) -> Result<String, String> {
    find(s, value).map(of)
}

/// How messages call the font `text` names: a reference by the font's label ([`choices`]), else as given.
pub(crate) fn spoken(s: &Session, text: &str) -> String {
    if id_in(text).is_none() {
        return text.to_string();
    }
    choices(s, |_| true).into_iter().find(|(reference, _)| reference == text).map_or_else(|| text.to_string(), |(_, label)| label)
}

fn may_be_told(path: &Path) -> bool {
    crate::file_access::check_read(path).is_ok()
}

fn ambiguous(text: &str, several: &[&DocState]) -> String {
    let listed: Vec<String> = several
        .iter()
        .take(MAX_LISTED)
        .map(|d| match d.path.as_deref().filter(|p| may_be_told(p)) {
            Some(path) => format!("`{}` ({})", of(d.id), path.display()),
            None => format!("`{}` ({})", of(d.id), d.title),
        })
        .collect();
    let more = if several.len() > MAX_LISTED { ", …" } else { "" };
    format!("{} open documents are called or saved as `{text}`: give one of {}{more}", several.len(), listed.join(", "))
}

/// The open documents `wanted` takes, as `(reference, label)`. No two labels are the same: a title that several have is
/// shown as the file's path, else counted.
pub fn choices(s: &Session, wanted: impl Fn(&DocState) -> bool) -> Vec<(String, String)> {
    let docs: Vec<&DocState> = s.documents().iter().filter(|d| wanted(d)).collect();
    let titles: Vec<&str> = docs.iter().map(|d| d.title.as_str()).collect();
    let mut taken = std::collections::HashSet::new();
    docs.iter()
        .map(|d| {
            let repeated = titles.iter().filter(|t| **t == d.title).count() > 1;
            let path = d.path.as_deref().filter(|p| repeated && may_be_told(p));
            let name = path.map_or_else(|| d.title.clone(), |p| p.display().to_string());
            let mut label = name.clone();
            // At most one try for each font listed before it, and one more.
            for n in 2..=docs.len().saturating_add(1) {
                if !taken.contains(&label) {
                    break;
                }
                label = format!("{name} ({n})");
            }
            taken.insert(label.clone());
            (of(d.id), label)
        })
        .collect()
}

/// Where commands take an open font: the command and its parameters. `[]` stands for every item of a list, `.` leads into
/// an object. A `*` at the end of a command takes any rest.
pub const PARAMS: &[(&str, &[&str])] = &[
    ("cid.editSubfonts", &["insert"]),
    ("compareFamily.report", &["documents[]"]),
    ("compareFonts.*", &["left.document", "right.document"]),
    ("file.exportAll", &["documents[]"]),
    ("file.exportCheck", &["document"]),
    ("file.exportSettings", &["document"]),
    ("file.exportWithProfiles", &["fonts[]"]),
    ("file.importMetrics", &["sourceDocument"]),
    ("file.reviewExternalChanges", &["font"]),
    ("font.compareGlyphs", &["a", "b"]),
    ("font.compareTable", &["fonts[]"]),
    ("font.interpolateFonts", &["a", "b"]),
    ("font.master.addFromOtherFont", &["sources[].font"]),
    ("font.mergeFontsToMasters", &["fonts[]"]),
    ("font.overlayFonts", &["layers[].font"]),
    ("font.overlayPreview", &["layers[].font"]),
    ("font.proof", &["runs[].font"]),
    ("path.assignBackground", &["font"]),
];

/// The parameters of `command` that take an open font ([`PARAMS`]).
fn params_of(command: &str) -> &'static [&'static str] {
    let is = |pattern: &str| pattern.strip_suffix('*').map_or(pattern == command, |start| command.starts_with(start));
    PARAMS.iter().find(|(pattern, _)| is(pattern)).map(|(_, params)| *params).unwrap_or_default()
}

/// `params` of `command` with every reference to an open font replaced by its file's path, or by its title when it has
/// none: what a macro or the log keeps. The steps of a batch or macro have theirs replaced too.
pub(crate) fn lasting<'a>(docs: &[DocState], command: &str, params: &'a Value) -> Cow<'a, Value> {
    if !holds_reference(params, 0) {
        return Cow::Borrowed(params);
    }
    let mut out = params.clone();
    name_fonts(docs, command, &mut out, 0);
    Cow::Owned(out)
}

/// Deepest nesting looked through: as deep as JSON text may nest.
const MAX_NESTED: u32 = 128;

fn holds_reference(value: &Value, depth: u32) -> bool {
    if depth > MAX_NESTED {
        return false;
    }
    match value {
        Value::String(text) => id_in(text).is_some(),
        Value::Array(items) => items.iter().any(|v| holds_reference(v, depth + 1)),
        Value::Object(map) => map.values().any(|v| holds_reference(v, depth + 1)),
        _ => false,
    }
}

fn name_fonts(docs: &[DocState], command: &str, params: &mut Value, depth: u32) {
    for place in params_of(command) {
        at_place(params, place, &mut |value| {
            let Some(id) = value.as_str().and_then(id_in) else { return };
            let name = docs.iter().find(|d| d.id == id).map(|d| match d.path.as_deref().filter(|p| may_be_told(p)) {
                Some(path) => path.display().to_string(),
                None => d.title.clone(),
            });
            // Another session gives the number to another font.
            *value = Value::String(name.unwrap_or_else(|| format!("{PREFIX}closed")));
        });
    }
    let steps = crate::extensions::steps_at(command);
    if steps.is_empty() || depth >= crate::MAX_DEPTH {
        return;
    }
    let Some(steps) = steps.iter().try_fold(params, |at, key| at.get_mut(*key)).and_then(Value::as_array_mut) else { return };
    for step in steps.iter_mut().filter_map(Value::as_object_mut) {
        let Some(command) = step.get("command").and_then(Value::as_str).map(str::to_string) else { continue };
        if let Some(params) = step.get_mut("params") {
            name_fonts(docs, &command, params, depth + 1);
        }
    }
}

/// Runs `f` on every value of `params` at `place`, written as in [`PARAMS`].
fn at_place(params: &mut Value, place: &str, f: &mut dyn FnMut(&mut Value)) {
    let (key, rest) = place.split_once('.').map_or((place, None), |(key, rest)| (key, Some(rest)));
    let (key, list) = key.strip_suffix("[]").map_or((key, false), |key| (key, true));
    let Some(value) = params.as_object_mut().and_then(|map: &mut Map<String, Value>| map.get_mut(key)) else { return };
    let mut each = |value: &mut Value| match rest {
        Some(rest) => at_place(value, rest, f),
        None => f(value),
    };
    match value {
        Value::Array(items) if list => items.iter_mut().for_each(each),
        value => each(value),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use glyphcraft_model::Font;
    use serde_json::json;

    use super::*;

    /// Two fonts of one title from two files, and one never saved.
    fn session() -> Session {
        let mut s = Session::new();
        s.add_document(Font::new("One"), Some("/fonts/a/Brand.glyphcraft".into())).unwrap();
        s.add_document(Font::new("Two"), Some("/fonts/b/Brand.glyphcraft".into())).unwrap();
        s.add_document(Font::new("Three"), None).unwrap();
        s
    }

    #[test]
    fn a_name_finds_the_one_font_that_has_it() {
        let s = session();
        let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
        for (value, wanted) in [
            (json!(of(ids[1])), ids[1]),
            (json!(1), ids[1]),
            (json!("/fonts/b/Brand.glyphcraft"), ids[1]),
            (json!("/fonts/./b/Brand.glyphcraft"), ids[1]),
            (json!("Untitled"), ids[2]),
        ] {
            assert_eq!(find(&s, &value), Ok(wanted), "{value}");
        }
        let two = find(&s, &json!("Brand")).unwrap_err();
        for part in [of(ids[0]), of(ids[1]), "/fonts/a/".into(), "/fonts/b/".into()] {
            assert!(two.contains(&part), "{two}");
        }
        for nothing in [json!("Other"), json!(3), json!(-1), json!(null), json!("document:"), json!("document:+1")] {
            assert!(find(&s, &nothing).is_err(), "{nothing}");
        }
        assert_eq!(find_text(&s, "/fonts/c.ttf"), Ok(None), "it may be a file");
    }

    #[test]
    fn a_reference_means_its_font_or_none() {
        let mut s = session();
        let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
        s.set_active(0).unwrap();
        s.execute("file.close", &json!({"discard": true})).unwrap();
        assert_eq!(find(&s, &json!(of(ids[1]))), Ok(ids[1]));
        assert_eq!(find(&s, &json!("Brand")), Ok(ids[1]), "one font has the title now");
        assert!(find(&s, &json!(of(ids[0]))).unwrap_err().contains("closed"));
        assert!(find_text(&s, &of(ids[0])).is_err(), "it is no file name");
    }

    #[test]
    fn no_two_choices_look_the_same() {
        let mut s = session();
        s.add_document(Font::new("Four"), Some("/fonts/b/Brand.glyphcraft".into())).unwrap();
        s.add_document(Font::new("Five"), Some("/fonts/Untitled.glyphcraft".into())).unwrap();
        let labels: Vec<String> = choices(&s, |_| true).into_iter().map(|(_, label)| label).collect();
        assert_eq!(
            labels,
            ["/fonts/a/Brand.glyphcraft", "/fonts/b/Brand.glyphcraft", "Untitled", "/fonts/b/Brand.glyphcraft (2)", "/fonts/Untitled.glyphcraft"]
        );
        assert_eq!(choices(&s, |d| d.path.is_none()), [(of(s.documents()[2].id), "Untitled".to_string())]);
    }

    #[test]
    fn what_outlives_the_session_names_the_font() {
        let s = session();
        let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
        let (b, untitled) = (of(ids[1]), of(ids[2]));
        let kept = |command: &str, params: Value| lasting(s.documents(), command, &params).into_owned();
        assert_eq!(
            kept("font.mergeFontsToMasters", json!({"fonts": [b, untitled, "document:99"], "family": b})),
            json!({"fonts": ["/fonts/b/Brand.glyphcraft", "Untitled", "document:closed"], "family": b}),
            "a family name is no font"
        );
        let nested = json!({"steps": [
            {"command": "compareFonts.useLeft", "params": {"left": {"document": b}, "right": {"document": 0}}},
            {"command": "font.overlayFonts", "params": {"layers": [{"font": untitled}, {"font": 1}]}},
        ]});
        assert_eq!(
            kept("command.batch", nested),
            json!({"steps": [
                {"command": "compareFonts.useLeft", "params": {"left": {"document": "/fonts/b/Brand.glyphcraft"}, "right": {"document": 0}}},
                {"command": "font.overlayFonts", "params": {"layers": [{"font": "Untitled"}, {"font": 1}]}},
            ]})
        );
    }

    /// The table names commands and parameters that exist.
    #[test]
    fn every_place_is_a_documented_parameter() {
        for (command, places) in PARAMS {
            let start = command.trim_end_matches('*');
            let mut specs =
                crate::command_specs().iter().filter(|c| if start == *command { c.id == start } else { c.id.starts_with(start) }).peekable();
            assert!(specs.peek().is_some(), "{command}");
            for spec in specs {
                for key in places.iter().flat_map(|p| p.split('.')).map(|k| k.trim_end_matches("[]")) {
                    assert!(spec.params.contains(key), "{}: {key}", spec.id);
                }
            }
        }
    }
}
