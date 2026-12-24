//! Status notices taken from a command's reply, after it ran.
//!
//! | Reply | Notice |
//! |---|---|
//! | `glyph.matchMasters`, `glyph.relocateStartPoints`, the two hinting Autohints, `document.mergeFromFile`, the edits that take `matchLayers`, the commands "in All Masters": `skipped` | the label, then each skipped glyph with its reason |
//! | `font.info.pasteRows`: `skipped` | the label, then each skipped row with its reason |
//! | `component.setTransform`, `component.setAnchor` on several components: `skipped` | the label, then the base glyph of each skipped component with its reason |
//! | the transformations: `freed` | that a part placed automatically is placed by hand from now on |
//! | `color.generateDarkPalette`: `palette`, `name` | the new palette's number and name |
//! | `kerning.buildGroups`, `font.buildFromConstructions` | how many groups or glyphs it built (`dialogs::font_questions::notice`) |
//! | `file.removeTestInstalls`: `removed`, `kept` | how many fonts were deleted and how many stayed |
//! | `font.features.compile`: `errors`, `warnings`, `targetErrors`, `targetWarnings` | how many errors and warnings the code has |
//! | `font.features.update`: `added`, `updated`, `removed` | how many entries it added, changed and removed |
//! | `document.compareWithFile`: `same` | that nothing differs |
//! | `file.exportEncodingFile`, `font.exportNamelist`: `skippedCount` | how many glyphs the file leaves out |
//! | a macro, an action set or macro text run: `named`, `changed` | the letters it names itself and changed, or that it changed nothing |
//! | any command: `formatWarnings` (what a UFO, UFOZ or designspace save would lose), else the command's own `warnings` | the first warning, and how many follow |
//!
//! The notices of the Font View commands (`font_view::incompatible_notice`) come first.

use craft::ui::runtime::env::WordSet as _;
use serde_json::Value;

use super::font_view::MAX_NOTICE_NAMES;
use super::tongue::Tongue;

craft::ui::words! {
    /// The status notices the app layer writes from a command's reply.
    pub struct ReplyNoticeWords {
        /// Before the glyphs or components a command left alone.
        skipped: "glyphcraftNotice.skipped" = "skipped";
        /// Before the new palette's number.
        dark_palette: "glyphcraftNotice.darkPalette" = "Added dark palette";
        error: "glyphcraftNotice.error" = "error";
        errors: "glyphcraftNotice.errors" = "errors";
        warning: "glyphcraftNotice.warning" = "warning";
        warnings: "glyphcraftNotice.warnings" = "warnings";
        no_errors: "glyphcraftNotice.noErrors" = "no errors";
        /// After the number of feature entries Update added, changed or removed.
        added: "glyphcraftNotice.entriesAdded" = "added";
        changed: "glyphcraftNotice.entriesChanged" = "changed";
        removed: "glyphcraftNotice.entriesRemoved" = "removed";
        /// After the name of a macro that names its letters itself, when none of them differs now.
        nothing_changed: "glyphcraftNotice.nothingChanged" = "nothing changed";
        /// After the name of a change that turned or moved a component which had been placed automatically.
        by_hand: "glyphcraftNotice.byHand" = "the component is placed by hand from now on";
        /// After the number of installed test fonts that stayed.
        kept: "glyphcraftNotice.kept" = "kept";
        nothing_to_update: "glyphcraftNotice.nothingToUpdate" = "every automatic entry is up to date";
        same: "glyphcraftNotice.same" = "the font and the file do not differ";
        /// After the number of glyphs a written list leaves out.
        left_out: "glyphcraftNotice.leftOut" = "glyphs left out: the file cannot hold their names";
        /// After the first warning, before how many follow.
        more_warnings: "glyphcraftNotice.moreWarnings" = "more warnings";
    }
}

/// A notice in two languages: the English goes to the status line, the other is what the window draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub english: String,
    pub shown: String,
    /// The language of `shown` (`Tongue::generation`).
    language: Option<u64>,
}

impl Told {
    /// The notice `write` writes, once in English and once in the language of `t`.
    pub fn of(t: &Tongue, write: impl Fn(&Tongue) -> Option<String>) -> Option<Told> {
        let english = write(&Tongue::default())?;
        let shown = if t.is_english() { None } else { write(t) }.unwrap_or_else(|| english.clone());
        Some(Told { english, shown, language: t.generation() })
    }

    /// Whether this is the notice in the status line `status`, in the language of `t`.
    pub fn is(&self, status: &str, t: &Tongue) -> bool {
        self.english == status && self.language == t.generation()
    }
}

/// The commands whose reply lists, under `skipped`, the glyphs, layers or components they left alone.
const REPORTS_SKIPPED: [&str; 7] = [
    "glyph.matchMasters",
    "glyph.relocateStartPoints",
    "hint.tt.autohintGlyph",
    "hint.ps.autohintGlyph",
    "component.setTransform",
    "component.setAnchor",
    "document.mergeFromFile",
];

/// Whether the `skipped` of `reply` is what command `id` left alone; every reply of `matchLayers` says so.
fn reports_skipped(id: &str, reply: &Value) -> bool {
    // The window names the weights a batch left alone by itself (`shell::every_weight`).
    id != "command.batch" && (REPORTS_SKIPPED.contains(&id) || id.ends_with("InAllMasters") || reply.get("matched").is_some_and(Value::is_array))
}

/// `Rotate Clockwise: the part is placed by hand from now on`, after a change alignment would have undone.
fn freed(id: &str, reply: &Value) -> Option<String> {
    reply.get("freed")?.as_array().filter(|list| !list.is_empty())?;
    Some(format!("{}: {}", label(id), ReplyNoticeWords::english().by_hand.as_str()))
}

/// The notice for `reply` of command `id`, or `None` when it has nothing to say.
pub fn notice(id: &str, reply: &Value) -> Option<String> {
    // What a change says of other weights stands beside what it says of the parts it took out of their places.
    let said: Vec<String> = [skipped(id, reply).filter(|_| reports_skipped(id, reply)), freed(id, reply)].into_iter().flatten().collect();
    if !said.is_empty() {
        return Some(said.join(". "));
    }
    if reports_skipped(id, reply) {
        return format_warning(reply);
    }
    if id == "font.features.compile" {
        return Some(compiled(reply));
    }
    if id == "font.features.update" {
        return Some(updated(reply));
    }
    if super::menus_dynamic::runs_macro(id) {
        return named_letters(reply).or_else(|| format_warning(reply));
    }
    if id == "font.info.pasteRows" {
        return skipped_rows(id, reply);
    }
    if id == "file.removeTestInstalls" {
        return Some(removed_installs(id, reply));
    }
    if id == crate::dialogs::merge_version::COMPARE && reply.get("same") == Some(&Value::Bool(true)) {
        return Some(ReplyNoticeWords::english().same.as_str().to_string());
    }
    if matches!(id, "file.exportEncodingFile" | "font.exportNamelist") {
        let count = reply.get("skippedCount").and_then(Value::as_u64).filter(|n| *n > 0)?;
        return Some(format!("{count} {}", ReplyNoticeWords::english().left_out.as_str()));
    }
    if id == "color.generateDarkPalette" {
        return dark_palette(reply);
    }
    crate::dialogs::font_questions::notice(id, reply).or_else(|| format_warning(reply))
}

fn label(id: &str) -> &str {
    glyphcraft_engine::find_command(id).map_or(id, |spec| spec.label)
}

/// `Recorded Macro: E changed`, for a macro whose steps name letters themselves: they may be others than the chosen ones.
/// `None` for one that works on what is chosen.
fn named_letters(reply: &Value) -> Option<String> {
    let letters: Vec<&str> = reply.get("named")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let title = reply.get("title").and_then(Value::as_str).unwrap_or_default();
    let words = ReplyNoticeWords::english();
    if letters.is_empty() {
        let nothing = reply.get("changed").and_then(Value::as_bool) == Some(false);
        return nothing.then(|| format!("{title}: {}", words.nothing_changed.as_str()));
    }
    let mut shown: Vec<&str> = letters.iter().copied().take(MAX_NOTICE_NAMES).collect();
    if letters.len() > MAX_NOTICE_NAMES {
        shown.push("…");
    }
    Some(format!("{title}: {} {}", shown.join(", "), words.changed.as_str()))
}

/// `Remove Test Installs: 3 removed, 1 kept`.
fn removed_installs(id: &str, reply: &Value) -> String {
    let count = |key: &str| reply.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let words = ReplyNoticeWords::english();
    let removed = format!("{}: {} {}", label(id), count("removed"), words.removed.as_str());
    match count("kept") {
        0 => removed,
        kept => format!("{removed}, {kept} {}", words.kept.as_str()),
    }
}

/// `Paste Rows: skipped Filter (cannot be set on the font), …`; each key once, with its first reason.
fn skipped_rows(id: &str, reply: &Value) -> Option<String> {
    let entries = reply.get("skipped")?.as_array()?;
    let mut named: Vec<(&str, &str)> = Vec::new();
    let mut more = false;
    for entry in entries {
        let (Some(key), Some(reason)) = (entry.get("key").and_then(Value::as_str), entry.get("reason").and_then(Value::as_str)) else { continue };
        if named.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if named.len() < MAX_NOTICE_NAMES {
            named.push((key, reason));
        } else {
            more = true;
        }
    }
    if named.is_empty() {
        return None;
    }
    let mut list: Vec<String> = named.iter().map(|(key, reason)| format!("{key} ({reason})")).collect();
    if more {
        list.push("…".into());
    }
    let words = ReplyNoticeWords::english();
    Some(format!("{}: {} {}", label(id), words.skipped.as_str(), list.join(", ")))
}

/// `Match Masters: skipped B (reason), C …`.
fn skipped(id: &str, reply: &Value) -> Option<String> {
    let entries = reply.get("skipped")?.as_array()?;
    if entries.is_empty() {
        return None;
    }
    let mut named: Vec<String> = entries
        .iter()
        .take(MAX_NOTICE_NAMES)
        .filter_map(|e| {
            let glyph = e.get("glyph").or_else(|| e.get("base"))?.as_str()?;
            Some(match e.get("reason").and_then(Value::as_str) {
                Some(reason) => format!("{glyph} ({reason})"),
                None => glyph.to_string(),
            })
        })
        .collect();
    if entries.len() > MAX_NOTICE_NAMES {
        named.push("…".into());
    }
    Some(format!("{}: {} {}", label(id), ReplyNoticeWords::english().skipped.as_str(), named.join(", ")))
}

/// `Compile: 2 errors, 1 warning`, over the compiled master and the other targets.
fn compiled(reply: &Value) -> String {
    let words = ReplyNoticeWords::english();
    let sum = |a: &str, b: &str| [a, b].iter().filter_map(|key| reply.get(key)?.as_u64()).fold(0u64, u64::saturating_add);
    let (errors, warnings) = (sum("errors", "targetErrors"), sum("warnings", "targetWarnings"));
    let count = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(count(errors, words.error.as_str(), words.errors.as_str()));
    }
    if warnings > 0 {
        parts.push(count(warnings, words.warning.as_str(), words.warnings.as_str()));
    }
    if parts.is_empty() {
        parts.push(words.no_errors.as_str().to_string());
    }
    format!("{}: {}", label("font.features.compile"), parts.join(", "))
}

/// `Update: 2 entries added, 3 changed, 1 removed`.
fn updated(reply: &Value) -> String {
    let words = ReplyNoticeWords::english();
    let count = |key: &str| reply.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let parts: Vec<String> = [("added", &words.added), ("updated", &words.changed), ("removed", &words.removed)]
        .into_iter()
        .map(|(key, word)| (count(key), word))
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| format!("{n} {}", word.as_str()))
        .collect();
    let text = if parts.is_empty() { words.nothing_to_update.as_str().to_string() } else { parts.join(", ") };
    format!("{}: {text}", label("font.features.update"))
}

/// `Added dark palette 2: Dark`.
fn dark_palette(reply: &Value) -> Option<String> {
    let index = reply.get("palette")?.as_u64()?;
    let words = ReplyNoticeWords::english();
    Some(match reply.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
        Some(name) => format!("{} {index}: {name}", words.dark_palette.as_str()),
        None => format!("{} {index}", words.dark_palette.as_str()),
    })
}

/// The first warning of a reply: from `formatWarnings` when the reply has it, else from the command's own
/// `warnings`, whose entries are texts or hold one in `message` (`anchor.setExpressions`).
fn format_warning(reply: &Value) -> Option<String> {
    let list = reply.get("formatWarnings").or_else(|| reply.get("warnings"))?.as_array()?;
    let texts: Vec<&str> = list.iter().filter_map(|w| w.as_str().or_else(|| w.get("message")?.as_str())).collect();
    let first = texts.first()?;
    Some(match texts.len() {
        1 => first.to_string(),
        n => format!("{first} (+{} {})", n - 1, ReplyNoticeWords::english().more_warnings.as_str()),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::notice;
    use crate::app::{APP, GlyphCraftApp, Msg};

    /// Match Masters names the glyphs it skipped, a dark palette its number and name, and an edit its first format
    /// warning; a reply with none of them says nothing.
    #[test]
    fn replies_become_status_notices() {
        let reply = json!({"glyphs": ["A"], "skipped": [{"glyph": "B", "layer": "m2", "reason": "paths differ"}]});
        assert_eq!(notice("glyph.matchMasters", &reply).as_deref(), Some("Match Masters: skipped B (paths differ)"));
        assert_eq!(notice("glyph.relocateStartPoints", &json!({"glyphs": ["A"], "skipped": []})), None);
        let reply = json!({"components": [0], "skipped": [{"component": 1, "base": "acutecomb", "reason": "is locked"}]});
        assert_eq!(notice("component.setTransform", &reply).as_deref(), Some("Set Component Transform: skipped acutecomb (is locked)"));
        let reply = json!({"selection": {}, "matched": [], "skipped": [{"glyph": "A", "layer": "m2", "reason": "Bold: paths differ"}]});
        assert_eq!(notice("path.insertNodeInAllMasters", &reply).as_deref(), Some("Add Node in All Masters: skipped A (Bold: paths differ)"));
        assert_eq!(notice("color.generateDarkPalette", &json!({"palette": 1, "name": "Dark"})).as_deref(), Some("Added dark palette 1: Dark"));
        assert_eq!(
            notice("glyph.newGlyph", &json!({"name": "a", "warnings": ["UFO drops x", "UFO drops y"]})).as_deref(),
            Some("UFO drops x (+1 more warnings)")
        );
        assert_eq!(notice("glyph.newGlyph", &json!({"name": "a"})), None);
        let reply = json!({"anchor": "top", "warnings": [{"anchor": "top", "axis": "x", "message": "there is no anchor `mid`"}]});
        assert_eq!(notice("anchor.setExpressions", &reply).as_deref(), Some("there is no anchor `mid`"));
        let reply = json!({"hinted": [], "skipped": [{"glyph": "l", "reason": "no stems"}], "warnings": []});
        assert_eq!(notice("hint.tt.autohintGlyph", &reply).as_deref(), Some("Autohint: skipped l (no stems)"));
    }

    /// Generate Dark Palette from its Font menu row adds a palette and says so in the status line.
    #[test]
    fn generate_dark_palette_reports_the_new_palette() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.session.execute("colorPalette.addColor", &json!({"color": "#FF0000"})).unwrap();
        app.sent.push(Msg::run("color.generateDarkPalette", json!({})));
        app.drain();
        assert!(app.status.starts_with("Added dark palette"), "{}", app.status);
    }
}
