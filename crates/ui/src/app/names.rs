//! What the window with places calls things: one name for one thing in the menus, the context menu, Search, the history
//! and the titles of dialogs. The labels of the commands keep the names of the reference app, which the window with panels
//! shows and Search still finds.
//!
//! To call a thing otherwise, change its line in [`WORDS`]; [`NAMES`] is for the commands whose whole label differs.

use std::borrow::Cow;
use std::sync::LazyLock;

use glyphcraft_engine::fontinfo::Scope;
use glyphcraft_engine::fontinfo::fields::field;
use serde_json::Value;

/// Commands with a name of their own here, without the "…" of a row that asks.
pub const NAMES: &[(&str, &str)] = &[
    ("audit.fix", "Fix Problems"),
    ("audit.toggleLiveAudit", "Check While Working"),
    ("audit.toggleMarkers", "Show Check Markers"),
    ("dialog.auditKerningExceptions", "Check Kerning Exceptions"),
    ("file.listVersions", "Earlier Versions of the File"),
    ("font.info.set", "Font Info"),
    ("glyph.componentFromSelection", "Make Component"),
    ("kerning.auditExceptions", "Check Kerning Exceptions"),
    ("layers.addBackupLayer", "New Version"),
    ("layers.setAlternate", "Alternate for Some Weights"),
    ("transform.mirrorHorizontal", "Flip Horizontal"),
    ("transform.mirrorVertical", "Flip Vertical"),
    ("path.makeNodeFirst", "Set Start Node"),
    ("path.makeNodeFirstInAllMasters", "Set Start Node in All Masters"),
    ("path.reverseContours", "Reverse Path Direction"),
    ("path.reverseContoursForAllMasters", "Reverse Path Direction for All Masters"),
    ("window.palette", "Side Panels"),
];

/// The words of the labels and ours, whole words only. A longer one stands before those it holds. The text is gone
/// through once: what a line gives is not looked up again.
pub const WORDS: &[(&str, &str)] = &[
    ("Font View", "Glyphs"),
    ("Font Audit", "Checks"),
    ("Audit Results", "Problems"),
    ("Audit Report", "Check Report"),
    ("Audit", "Checks"),
    ("Backup Layer", "Version"),
];

/// Plain words for the terms of a name: Search finds a thing by them too.
const PLAIN: &[(&str, &str)] = &[
    ("Components", "Parts"),
    ("components", "parts"),
    ("Component", "Part"),
    ("component", "part"),
    ("Anchors", "Mark Places"),
    ("anchors", "mark places"),
    ("Anchor", "Mark Place"),
    ("anchor", "mark place"),
    ("Glyphs", "Letters"),
    ("glyphs", "letters"),
    ("Glyph", "Letter"),
    ("glyph", "letter"),
    ("Nodes", "Points"),
    ("nodes", "points"),
    ("Node", "Point"),
    ("node", "point"),
    ("Background", "Sketch"),
    ("background", "sketch"),
];

/// `text` in the words of [`WORDS`].
pub fn words(text: &str) -> Cow<'_, str> {
    replaced(text, WORDS)
}

/// `name` in plain words, where it has a term of [`PLAIN`].
pub fn plain(name: &str) -> Option<String> {
    match replaced(name, PLAIN) {
        Cow::Owned(plain) => Some(plain),
        Cow::Borrowed(_) => None,
    }
}

/// `text` with the words of `table` in place of theirs.
fn replaced<'a>(text: &'a str, table: &[(&str, &str)]) -> Cow<'a, str> {
    let mut out = String::new();
    let mut rest = text;
    let mut begins = true;
    let mut changed = false;
    while let Some(first) = rest.chars().next() {
        let found = table.iter().filter(|_| begins).find_map(|(theirs, ours)| {
            let after = rest.strip_prefix(theirs)?;
            after.chars().next().is_none_or(|c| !c.is_alphanumeric()).then_some((ours, after))
        });
        if let Some((ours, after)) = found {
            out.push_str(ours);
            rest = after;
            begins = false;
            changed = true;
            continue;
        }
        out.push(first);
        begins = !first.is_alphanumeric();
        rest = rest.strip_prefix(first).unwrap_or_default();
    }
    if changed { Cow::Owned(out) } else { Cow::Borrowed(text) }
}

/// The name of the command `id`, whose label is `label`. A "…" at the end of the label stays.
pub fn label<'a>(id: &str, label: &'a str) -> Cow<'a, str> {
    match NAMES.iter().find(|(own, _)| *own == id) {
        Some((_, name)) if label.ends_with('…') => Cow::Owned(format!("{name}…")),
        Some((_, name)) => Cow::Borrowed(name),
        None => words(label),
    }
}

/// The labels of the commands in [`NAMES`], without the "…", and their ids.
static LABELS: LazyLock<Vec<(&'static str, &'static str)>> = LazyLock::new(|| {
    let label = |id: &str| {
        let engine = glyphcraft_engine::find_command(id).map(|spec| spec.label);
        engine.or_else(|| crate::shell::commands::find(id).map(|(_, own)| own.label))
    };
    NAMES.iter().filter_map(|(id, _)| label(id).map(|label| (label.trim_end_matches('…'), *id))).collect()
});

/// The name of a step of the history, or the title of a dialog, which carry the label of their command.
pub fn step(text: &str) -> Cow<'_, str> {
    let plain = text.trim_end_matches('…');
    match LABELS.iter().find(|(theirs, _)| *theirs == plain) {
        Some((_, id)) => label(id, text),
        None => words(text),
    }
}

/// What the field or the button said that ran the command `id` with `params`, where the command does several things.
pub fn said(id: &str, params: &Value) -> Option<String> {
    let has = |key: &str| params.get(key).is_some_and(|v| !v.is_null());
    let pair = |first: (&str, &str), second: (&str, &str), both: &str| match (has(first.0), has(second.0)) {
        (true, false) => Some(first.1.to_string()),
        (false, true) => Some(second.1.to_string()),
        (true, true) => Some(both.to_string()),
        (false, false) => None,
    };
    match id {
        "selection.setBoxSize" => pair(("width", "Width"), ("height", "Height"), "Size"),
        "selection.setPosition" => pair(("x", "X"), ("y", "Y"), "Position"),
        "font.info.set" => {
            let scope = match params.get("scope").and_then(Value::as_str) {
                Some("master") => Scope::Master,
                Some("instance") => Scope::Instance,
                _ => Scope::Font,
            };
            let mut keys = params.get("values")?.as_object()?.keys();
            let key = keys.next().filter(|_| keys.next().is_none())?;
            field(scope, key).map(|f| f.label.to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "names_tests.rs"]
mod tests;
