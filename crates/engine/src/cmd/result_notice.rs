//! `commands.describeResult`: what the window says and selects after a command ran, from the command's id, its
//! parameters and its reply. A front end shows `notice.text` in its status line, or translates `notice.key` with
//! `notice.args`, and selects `selectGlyphs` in Font View.
//!
//! | Command | Reply | Notice / selection |
//! |---|---|---|
//! | Tidy up Paths, Round Coordinates (and their All Masters forms), also as steps of `command.batch`: `incompatible` | `glyphcraftNotice.incompatible`: the glyphs no longer compatible across masters |
//! | `widthKept` (also in batch `results`), as Copy Layer to Layer gives it | `glyphcraftNotice.widthKept`: the glyphs whose layer kept its width |
//! | the commands that add glyphs (Add Glyphs, Generate Missing Glyphs, Add to Font, Duplicate, Paste of glyphs, Paste Special) | `glyphcraftNotice.addedGlyphs`: how many glyphs were added, replaced, renamed, already there and skipped, the glyphs of `offByDefault`, then the first format warning |
//! | Make Alternate | `glyphcraftNotice.alternates`: the forms that were made and the stylistic set that switches them on |
//! | Make Ligature | `glyphcraftNotice.ligature`: the ligature that got its glyph or its rule, and its feature; `glyphcraftNotice.ligatureThere`: the ligature the font had |
//! | Match Masters, Relocate Start Points, the two glyph Autohints, Set Component Transform and Anchor, the edits that take `matchLayers`, the commands "in All Masters": `skipped` | `glyphcraftNotice.skipped`: each skipped glyph or component base, with its reason |
//! | the transformations: `freed` | `glyphcraftNotice.freed`: the components that were aligned automatically are placed by hand from now on |
//! | `font.info.pasteRows`: `skipped` | `glyphcraftNotice.skipped`: each skipped row key once, with its first reason |
//! | `font.features.compile`: `errors`, `warnings`, `targetErrors`, `targetWarnings` | `glyphcraftNotice.compiled`: how many errors and warnings |
//! | `font.features.update`: `added`, `updated`, `removed` | `glyphcraftNotice.updated`: how many entries it added, changed and removed |
//! | `file.importFeatures`: `features`, `replaced`, `sharedTags`, `tagsLeftOut`, `renamed`, `unread` | `glyphcraftNotice.featuresImported`: which features came in, took the place of the font's, stand twice now or stayed out, which classes got a number, and which lines can't be read |
//! | `file.save`, `file.saveAs`: `ufosMade` | `glyphcraftNotice.madeUfos`: the UFO folders the save made, then its first warning |
//! | `color.generateDarkPalette`: `palette`, `name` | `glyphcraftNotice.darkPalette`: the new palette's number and name |
//! | the commands that rename glyphs: `stillUsed` | `glyphcraftNotice.stillUsed`: the old names, each with a place that keeps it, but for the entries Update writes |
//! | any command: `formatWarnings`, else `warnings` | `glyphcraftNotice.firstWarning`: the first warning and how many follow |
//! | any command, last: `skipped` (also in batch `results`) naming locked glyphs of the active font | `glyphcraftNotice.locked` |
//! | New Glyph, Add Glyphs, Generate Missing Glyphs, Add to Font, Duplicate, Paste of glyphs, Paste Special | `selectGlyphs`: the glyphs it added or made |
//!
//! The reply is untrusted: every list is read up to a named limit and every quoted string is cut.

use std::collections::HashSet;

use glyphcraft_model::{Font, MAX_NAME_LEN};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;

/// Most names or items a notice spells out; more are shown as `…`.
pub const MAX_NOTICE_NAMES: usize = 20;
/// Most feature tags read from one list of a reply.
const MAX_TAGS: usize = 1_000;
/// Most glyphs `selectGlyphs` lists.
pub const MAX_SELECT_GLYPHS: usize = glyphcraft_model::MAX_GLYPHS;
/// Most entries read from one list of a reply.
pub const MAX_REPLY_ENTRIES: usize = glyphcraft_model::MAX_GLYPHS;
/// Longest reason or warning a notice quotes, in characters.
pub const MAX_NOTICE_TEXT: usize = 500;
/// Longest command id the query takes, in bytes.
pub const MAX_COMMAND_ID_BYTES: usize = 256;

/// The commands whose reply lists, under `skipped`, the glyphs, layers or components they left alone. The last
/// six report it only when they ran with `matchLayers`, as every other command that takes it does ([`matched_layers`]).
const REPORTS_SKIPPED: [&str; 12] = [
    "glyph.matchMasters",
    "glyph.relocateStartPoints",
    "hint.tt.autohintGlyph",
    "hint.ps.autohintGlyph",
    "component.setTransform",
    "component.setAnchor",
    "path.insertNode",
    "edit.delete",
    "path.makeNodeFirst",
    "path.reverseContours",
    "selection.move",
    "path.reshapeSegment",
];

/// The commands whose reply lists, under `incompatible`, the glyphs the run left incompatible across masters.
const REPORTS_INCOMPATIBLE: [&str; 5] =
    ["path.tidyUpPaths", "path.tidyUpPathsForAllMasters", "path.simplify", "path.roundCoordinates", "path.roundCoordinatesForAllMasters"];

/// The commands that rename glyphs. Their replies list under `stillUsed` what keeps an old name.
const RENAMES_GLYPHS: [&str; 4] = ["glyph.rename", "edit.findAndReplace", "glyph.updateGlyphInfo", "font.renameGlyphsByNamelist"];

/// The commands that add glyphs and say how many.
const ADDS_GLYPHS: [&str; 7] =
    ["glyph.addGlyphs", "fontView.generateMissingGlyphs", "glyphInfo.addToFont", "glyph.duplicateGlyph", "edit.paste", "edit.pasteSpecial", OUTLINES];
const OUTLINES: &str = "file.importOutlines";

const BATCH: &str = "command.batch";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "commands.describeResult",
        "Describe Command Result",
        [],
        None,
        "{command: id, params?: object (the parameters it ran with; read for the steps of command.batch), reply: value (what it returned)} what the window says and selects after the command ran: a status notice for the glyphs it skipped or left locked or incompatible, the glyphs it added, the errors and warnings of Compile, the entries Update changed, the features an import added, replaced or left out, a new dark palette, the places that keep the old name of a renamed glyph and the first format warning; and the glyphs to select in Font View (New Glyph, Add Glyphs, Generate Missing Glyphs, Add to Font, Duplicate, Make Alternate, Paste of glyphs, Paste Special, Import Outlines with `as`). The reply is read leniently: what it lacks is left out. → {notice?: {key: catalog key, args: object, text: English sentence}, selectGlyphs?: [names]}",
        always,
        describe_result
    )]
}

fn describe_result(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("commands.describeResult", v)?;
    let id = p.str("command")?;
    if id.len() > MAX_COMMAND_ID_BYTES {
        return Err(p.bad(format!("`command` is longer than {MAX_COMMAND_ID_BYTES} bytes")));
    }
    let reply = p.get("reply").ok_or_else(|| p.bad("`reply` is required: the value the command returned"))?;
    let null = Value::Null;
    let params = p.get("params").unwrap_or(&null);
    let select = results(id, reply);
    let font = s.font().ok();
    let notice = incompatible_after(id, params, reply)
        .or_else(|| width_kept(reply))
        .or_else(|| added_with_warning(id, reply))
        .or_else(|| still_used(font, id, reply))
        .or_else(|| notice(id, reply))
        .or_else(|| font.and_then(|f| locked(f, reply)));
    let mut out = Map::new();
    if let Some(notice) = notice {
        out.insert("notice".into(), notice.to_json());
    }
    if !select.is_empty() {
        out.insert("selectGlyphs".into(), json!(select));
    }
    Ok(Value::Object(out))
}

/// A status notice: its catalogue key, the values it is built from and its English sentence.
struct Notice {
    key: &'static str,
    args: Value,
    text: String,
}

impl Notice {
    fn to_json(&self) -> Value {
        json!({"key": self.key, "args": self.args, "text": self.text})
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn label(id: &str) -> &str {
    find_command(id).map_or(id, |spec| spec.label)
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten().take(MAX_REPLY_ENTRIES)
}

fn count(v: &Value, key: &str) -> usize {
    v.get(key).and_then(Value::as_array).map_or(0, Vec::len)
}

/// A glyph name as a reply gives it: a string no longer than a glyph name can be.
fn glyph_name(v: &Value) -> Option<&str> {
    v.as_str().filter(|n| !n.is_empty() && n.len() <= MAX_NAME_LEN)
}

/// `what: A, B, …` with at most [`MAX_NOTICE_NAMES`] names.
fn names_notice(key: &'static str, what: &str, names: &[&str]) -> Notice {
    let shown: Vec<&str> = names.iter().take(MAX_NOTICE_NAMES).copied().collect();
    let more = names.len() > MAX_NOTICE_NAMES;
    let mut text = format!("{what}: {}", shown.join(", "));
    if more {
        text.push_str(", …");
    }
    Notice { key, args: json!({"names": shown, "more": more}), text }
}

/// The glyphs a run of Tidy up Paths or Round Coordinates left incompatible across masters; for `command.batch`, those
/// of its steps that are one of them, each glyph once.
fn incompatible_after(id: &str, params: &Value, reply: &Value) -> Option<Notice> {
    let mut seen = HashSet::new();
    let names: Vec<&str> = if id == BATCH {
        let steps = params.get("steps").and_then(Value::as_array)?;
        let results = reply.get("results").and_then(Value::as_array)?;
        steps
            .iter()
            .zip(results)
            .take(MAX_REPLY_ENTRIES)
            .filter(|(step, _)| step.get("command").and_then(Value::as_str).is_some_and(|c| REPORTS_INCOMPATIBLE.contains(&c)))
            .flat_map(|(_, result)| list(result, "incompatible"))
            .take(MAX_REPLY_ENTRIES)
            .filter_map(glyph_name)
            .filter(|name| seen.insert(*name))
            .collect()
    } else if REPORTS_INCOMPATIBLE.contains(&id) {
        list(reply, "incompatible").filter_map(glyph_name).filter(|name| seen.insert(*name)).collect()
    } else {
        return None;
    };
    (!names.is_empty()).then(|| names_notice("glyphcraftNotice.incompatible", "Masters no longer match", &names))
}

/// The glyphs whose layer took a drawing and kept its own width, from the reply or from a batch's results.
fn width_kept(reply: &Value) -> Option<Notice> {
    let mut seen = HashSet::new();
    let names: Vec<&str> = std::iter::once(reply)
        .chain(list(reply, "results"))
        .flat_map(|r| list(r, "widthKept"))
        .take(MAX_REPLY_ENTRIES)
        .filter_map(glyph_name)
        .filter(|name| seen.insert(*name))
        .collect();
    (!names.is_empty()).then(|| names_notice("glyphcraftNotice.widthKept", "Width left as it was", &names))
}

/// The glyphs `id` added or made, from its reply.
fn results(id: &str, reply: &Value) -> Vec<String> {
    let names = |key: &str| -> Vec<String> { list(reply, key).filter_map(glyph_name).map(str::to_string).collect() };
    let mut out: Vec<String> = match id {
        "glyph.newGlyph" => reply.get("name").and_then(glyph_name).map(str::to_string).into_iter().collect(),
        "glyph.addGlyphs" => [names("added"), names("replaced")].concat(),
        OUTLINES if own_glyphs(reply) => [names("added"), names("replaced")].concat(),
        "fontView.generateMissingGlyphs" => names("added"),
        "glyphInfo.addToFont" => {
            let added = names("added");
            // Nothing new: the glyphs asked for are shown where they are.
            if added.is_empty() { names("existing") } else { added }
        }
        "glyph.duplicateGlyph" | "glyph.makeAlternate" => names("glyphs"),
        "edit.paste" if is_glyph_paste(reply) => names("glyphs"),
        "edit.pasteSpecial" => [names("glyphs"), names("added")].concat(),
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    out.retain(|n| seen.insert(n.clone()));
    out.truncate(MAX_SELECT_GLYPHS);
    out
}

/// Whether an import of outlines made glyphs of its files, instead of drawing in glyphs of the font.
fn own_glyphs(reply: &Value) -> bool {
    reply.get("replaced").is_some()
}

fn is_glyph_paste(reply: &Value) -> bool {
    reply.get("flavour").and_then(Value::as_str) == Some("glyphs")
}

/// `Add Glyphs: 3 added, 1 renamed, 2 skipped (reason)` for a command that adds glyphs, followed by what a save in the
/// document's format would lose; `None` for another command and when nothing happened.
fn added_with_warning(id: &str, reply: &Value) -> Option<Notice> {
    if !ADDS_GLYPHS.contains(&id) || (id == "edit.paste" && !is_glyph_paste(reply)) || (id == OUTLINES && !own_glyphs(reply)) {
        return None;
    }
    let added = match id {
        "glyph.duplicateGlyph" | "edit.paste" => count(reply, "glyphs"),
        _ => count(reply, "added"),
    };
    let replaced = if id == "edit.pasteSpecial" { count(reply, "glyphs") } else { count(reply, "replaced") };
    let (renamed, existing, skipped) = (count(reply, "renamed"), count(reply, "existing"), count(reply, "skipped"));
    let parts = [(added, "added"), (replaced, "replaced"), (renamed, "renamed"), (existing, "already in the font"), (skipped, "skipped")];
    let mut said: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, word)| format!("{n} {word}")).collect();
    let reason = list(reply, "skipped").next().and_then(|s| s.get("reason")).and_then(Value::as_str).map(|r| cut(r, MAX_NOTICE_TEXT));
    if let (Some(last), Some(reason)) = (said.last_mut(), reason.as_deref()) {
        last.push_str(&format!(" ({reason})"));
    }
    if said.is_empty() {
        return None;
    }
    // Ligatures that programs show only when somebody turns their feature on.
    let hidden: Vec<&str> = list(reply, "offByDefault").filter_map(glyph_name).take(MAX_NOTICE_NAMES).collect();
    let hidden_more = count(reply, "offByDefault") > hidden.len();
    // The menu row says it in the submenu Import.
    let command = if id == OUTLINES { "Import Outlines" } else { label(id) };
    let mut text = format!("{command}: {}", said.join(", "));
    if !hidden.is_empty() {
        text.push_str(&format!(" · off by default: {}{}", hidden.join(", "), if hidden_more { ", …" } else { "" }));
    }
    let warning = notice(id, reply);
    if let Some(warning) = &warning {
        text.push_str(" · ");
        text.push_str(&warning.text);
    }
    let args = json!({
        "command": command,
        "added": added,
        "replaced": replaced,
        "renamed": renamed,
        "existing": existing,
        "skipped": skipped,
        "reason": reason,
        "offByDefault": hidden,
        "warning": warning.as_ref().map(Notice::to_json),
    });
    Some(Notice { key: "glyphcraftNotice.addedGlyphs", args, text })
}

/// The notice the window takes from the reply of `id` alone.
/// Whether a reply tells of the layers `matchLayers` matched.
fn matched_layers(reply: &Value) -> bool {
    reply.get("matched").is_some_and(Value::is_array)
}

/// That components which were aligned automatically are placed by hand from now on (`freed` of the transformations).
fn freed(id: &str, reply: &Value) -> Option<Notice> {
    reply.get("freed")?.as_array().filter(|list| !list.is_empty())?;
    let label = find_command(id).map_or(id, |spec| spec.label);
    let text = format!("{label}: the components it moved are placed by hand from now on");
    Some(Notice { key: "glyphcraftNotice.freed", args: json!({ "command": label }), text })
}

fn notice(id: &str, reply: &Value) -> Option<Notice> {
    if REPORTS_SKIPPED.contains(&id) || id.ends_with("InAllMasters") || matched_layers(reply) {
        return skipped(id, reply).or_else(|| freed(id, reply)).or_else(|| format_warning(reply));
    }
    match id {
        "font.features.compile" => Some(compiled(reply)),
        "font.features.update" => Some(updated(reply)),
        "file.importFeatures" => imported_features(reply),
        "file.save" | "file.saveAs" => made_ufos(reply),
        "glyph.makeAlternate" => alternates(reply),
        "glyph.makeLigature" => ligature(reply),
        "font.info.pasteRows" => skipped_rows(id, reply),
        "color.generateDarkPalette" => dark_palette(reply),
        _ => format_warning(reply),
    }
}

/// `Stylistic Set 1 (ss01): O.ss01, A.ss01`: the forms made and the feature that switches them on.
fn alternates(reply: &Value) -> Option<Notice> {
    let feature = reply.get("feature").and_then(Value::as_str)?;
    let names: Vec<&str> = list(reply, "glyphs").filter_map(glyph_name).collect();
    let set = feature.trim_start_matches("ss").trim_start_matches('0');
    let made = names_notice("glyphcraftNotice.alternates", &format!("Stylistic Set {set} ({feature})"), &names);
    (!names.is_empty()).then_some(made)
}

/// `Ligature t_t.liga in liga`, or `Already a ligature: t_t.liga (liga)` when the font had both the glyph and its rule.
fn ligature(reply: &Value) -> Option<Notice> {
    let glyph = reply.get("glyph").and_then(glyph_name)?;
    let feature = cut(reply.get("feature").and_then(Value::as_str)?, MAX_NOTICE_TEXT);
    let is = |key: &str| reply.get(key).and_then(Value::as_bool).unwrap_or_default();
    let off = is("off");
    let note = if off { ", off by default" } else { "" };
    let (key, text) = if is("made") || is("ruled") {
        ("glyphcraftNotice.ligature", format!("Ligature {glyph} in {feature}{note}"))
    } else {
        ("glyphcraftNotice.ligatureThere", format!("Already a ligature: {glyph} ({feature}{note})"))
    };
    Some(Notice { key, args: json!({"glyph": glyph, "feature": feature, "off": off}), text })
}

/// `Match Masters: skipped B (reason), C, …`.
fn skipped_notice(id: &str, items: &[(String, Option<String>)], more: bool) -> Option<Notice> {
    if items.is_empty() {
        return None;
    }
    let mut shown: Vec<String> = items
        .iter()
        .map(|(name, reason)| match reason {
            Some(reason) => format!("{name} ({reason})"),
            None => name.clone(),
        })
        .collect();
    if more {
        shown.push("…".into());
    }
    let command = label(id);
    let args = json!({
        "command": command,
        "items": items.iter().map(|(name, reason)| json!({"name": name, "reason": reason})).collect::<Vec<_>>(),
        "more": more,
    });
    Some(Notice { key: "glyphcraftNotice.skipped", args, text: format!("{command}: skipped {}", shown.join(", ")) })
}

/// The glyphs (or component bases) a command left alone, each with its reason.
fn skipped(id: &str, reply: &Value) -> Option<Notice> {
    let entries = reply.get("skipped")?.as_array()?;
    let items: Vec<(String, Option<String>)> = entries
        .iter()
        .take(MAX_NOTICE_NAMES)
        .filter_map(|e| {
            let glyph = e.get("glyph").or_else(|| e.get("base"))?.as_str()?;
            Some((cut(glyph, MAX_NAME_LEN), e.get("reason").and_then(Value::as_str).map(|r| cut(r, MAX_NOTICE_TEXT))))
        })
        .collect();
    skipped_notice(id, &items, entries.len() > MAX_NOTICE_NAMES)
}

/// The rows Paste Rows left alone: each key once, with its first reason.
fn skipped_rows(id: &str, reply: &Value) -> Option<Notice> {
    let mut items: Vec<(String, Option<String>)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut more = false;
    for entry in list(reply, "skipped") {
        let (Some(key), Some(reason)) = (entry.get("key").and_then(Value::as_str), entry.get("reason").and_then(Value::as_str)) else { continue };
        if seen.contains(key) {
            continue;
        }
        if items.len() < MAX_NOTICE_NAMES {
            seen.insert(key);
            items.push((cut(key, MAX_NOTICE_TEXT), Some(cut(reason, MAX_NOTICE_TEXT))));
        } else {
            more = true;
            break;
        }
    }
    skipped_notice(id, &items, more)
}

/// `Compile: 2 errors, 1 warning`, over the compiled master and the other targets.
fn compiled(reply: &Value) -> Notice {
    let sum = |a: &str, b: &str| [a, b].iter().filter_map(|key| reply.get(key)?.as_u64()).fold(0u64, u64::saturating_add);
    let (errors, warnings) = (sum("errors", "targetErrors"), sum("warnings", "targetWarnings"));
    let counted = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(counted(errors, "error", "errors"));
    }
    if warnings > 0 {
        parts.push(counted(warnings, "warning", "warnings"));
    }
    if parts.is_empty() {
        parts.push("no errors".to_string());
    }
    let command = label("font.features.compile");
    Notice {
        key: "glyphcraftNotice.compiled",
        args: json!({"command": command, "errors": errors, "warnings": warnings}),
        text: format!("{command}: {}", parts.join(", ")),
    }
}

/// `Update: 2 added, 3 changed, 1 removed`.
fn updated(reply: &Value) -> Notice {
    let (added, changed, removed) = (count(reply, "added"), count(reply, "updated"), count(reply, "removed"));
    let parts: Vec<String> = [(added, "added"), (changed, "changed"), (removed, "removed")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| format!("{n} {word}"))
        .collect();
    let said = if parts.is_empty() { "every automatic entry is up to date".to_string() } else { parts.join(", ") };
    let command = label("font.features.update");
    Notice {
        key: "glyphcraftNotice.updated",
        args: json!({"command": command, "added": added, "changed": changed, "removed": removed}),
        text: format!("{command}: {said}"),
    }
}

/// `Import Features: added smcp; replaced liga`. `None` for a run that only asked.
fn imported_features(reply: &Value) -> Option<Notice> {
    let counts = reply.get("counts")?;
    let tags = |key: &str| -> Vec<String> { list(reply, key).filter_map(Value::as_str).take(MAX_TAGS).map(|tag| cut(tag, MAX_NAME_LEN)).collect() };
    let (replaced, twice, kept) = (tags("replaced"), tags("sharedTags"), tags("tagsLeftOut"));
    let mut added: Vec<String> = Vec::new();
    for tag in tags("features") {
        if ![&replaced, &twice, &added].iter().any(|list| list.contains(&tag)) {
            added.push(tag);
        }
    }
    let shown = |tags: &[String]| {
        let more = if tags.len() > MAX_NOTICE_NAMES { ", …" } else { "" };
        format!("{}{more}", tags.iter().take(MAX_NOTICE_NAMES).cloned().collect::<Vec<_>>().join(", "))
    };
    let mut parts = Vec::new();
    if !added.is_empty() {
        parts.push(format!("added {}", shown(&added)));
    }
    if !replaced.is_empty() {
        parts.push(format!("replaced {}", shown(&replaced)));
    }
    if !twice.is_empty() {
        parts.push(format!("the font and the file both have {}: both apply", shown(&twice)));
    }
    if !kept.is_empty() {
        parts.push(format!("kept the font's own {}", shown(&kept)));
    }
    // `Upper (now Upper2)`: the font has another class of the name.
    let numbered = list(reply, "renamed").filter(|row| row.get("kind").and_then(Value::as_str) == Some("class"));
    let word = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(|name| cut(name, MAX_NAME_LEN));
    let numbered: Vec<String> =
        numbered.filter_map(|row| Some(format!("{} (now {})", word(row, "from")?, word(row, "to")?))).take(MAX_TAGS).collect();
    if !numbered.is_empty() {
        parts.push(format!("the font has other classes with these names: {}", shown(&numbered)));
    }
    let unread = reply.get("unreadCount").and_then(Value::as_u64).unwrap_or(0);
    let lines: Vec<String> = list(reply, "unread").filter_map(|row| row.get("line")?.as_u64()).take(MAX_TAGS).map(|line| line.to_string()).collect();
    if unread > 0 {
        let at = if lines.is_empty() { String::new() } else { format!(" (line {})", shown(&lines)) };
        parts.push(format!("{} of the code can't be read{at}", if unread == 1 { "1 line".to_string() } else { format!("{unread} lines") }));
    }
    let count = |key: &str| counts.get(key).and_then(Value::as_u64).unwrap_or(0);
    let others = count("prefixes").saturating_add(count("classes"));
    if parts.is_empty() {
        parts.push(match others {
            0 => "the font has all of it already".to_string(),
            1 => "1 entry added".to_string(),
            n => format!("{n} entries added"),
        });
    }
    Some(Notice {
        key: "glyphcraftNotice.featuresImported",
        args: json!({
            "added": added, "replaced": replaced, "twice": twice, "kept": kept, "others": others, "numbered": numbered, "unread": unread, "lines": lines
        }),
        text: format!("Import Features: {}", parts.join("; ")),
    })
}

/// `2 new UFO folders: Copy-Bold.ufo, Copy-Regular.ufo`, for a save that made some beside its designspace, then its first
/// warning; the warning alone for one that made none.
fn made_ufos(reply: &Value) -> Option<Notice> {
    let warning = format_warning(reply);
    let names: Vec<String> = list(reply, "ufosMade").filter_map(Value::as_str).map(|name| cut(name, MAX_NAME_LEN)).collect();
    if names.is_empty() {
        return warning;
    }
    let shown: Vec<&str> = names.iter().take(MAX_NOTICE_NAMES).map(String::as_str).collect();
    let more = names.len() > shown.len();
    let folders = glyphcraft_model::noun(names.len(), "UFO folder", "UFO folders");
    let mut text = format!("{} new {folders}: {}{}", names.len(), shown.join(", "), if more { ", …" } else { "" });
    if let Some(warning) = &warning {
        text.push_str(". ");
        text.push_str(&warning.text);
    }
    let args = json!({"n": names.len(), "names": shown, "more": more, "warning": warning.as_ref().map(Notice::to_json)});
    Some(Notice { key: "glyphcraftNotice.madeUfos", args, text })
}

/// `Added dark palette 2: Dark`.
fn dark_palette(reply: &Value) -> Option<Notice> {
    let index = reply.get("palette")?.as_u64()?;
    let name = reply.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map(|n| cut(n, MAX_NOTICE_TEXT));
    let text = match &name {
        Some(name) => format!("Added dark palette {index}: {name}"),
        None => format!("Added dark palette {index}"),
    };
    Some(Notice { key: "glyphcraftNotice.darkPalette", args: json!({"palette": index, "name": name}), text })
}

/// `Rename Glyph: old names still in use: l (included file `classes.fea`, line 3)`. An entry of `font` that Update writes
/// gets the new names by itself and is left out.
fn still_used(font: Option<&Font>, id: &str, reply: &Value) -> Option<Notice> {
    if !RENAMES_GLYPHS.contains(&id) {
        return None;
    }
    let automatic = |place: &str| font.is_some_and(|f| glyphcraft_features::rename::is_automatic(&f.features, place));
    let mut uses = list(reply, "stillUsed")
        .filter_map(|one| Some((glyph_name(one.get("name")?)?, one.get("place")?.as_str()?)))
        .filter(|&(_, place)| !automatic(place))
        .map(|(name, place)| (name, cut(place, MAX_NOTICE_TEXT)));
    let items: Vec<(&str, String)> = uses.by_ref().take(MAX_NOTICE_NAMES).collect();
    let more = uses.next().is_some();
    if items.is_empty() {
        return None;
    }
    let mut shown: Vec<String> = items.iter().map(|(name, place)| format!("{name} ({place})")).collect();
    if more {
        shown.push("…".into());
    }
    let command = label(id);
    let args = json!({
        "command": command,
        "items": items.iter().map(|(name, place)| json!({"name": name, "place": place})).collect::<Vec<_>>(),
        "more": more,
    });
    Some(Notice { key: "glyphcraftNotice.stillUsed", args, text: format!("{command}: old names still in use: {}", shown.join(", ")) })
}

/// The first warning of a reply, from `formatWarnings` when the reply has it, else from the command's own `warnings`,
/// and how many follow.
fn format_warning(reply: &Value) -> Option<Notice> {
    let entries = reply.get("formatWarnings").or_else(|| reply.get("warnings"))?.as_array()?;
    let mut texts = entries.iter().take(MAX_REPLY_ENTRIES).filter_map(Value::as_str);
    let first = cut(texts.next()?, MAX_NOTICE_TEXT);
    let more = texts.count();
    let text = if more == 0 {
        first.clone()
    } else {
        format!("{first} (+{more} {warnings})", warnings = glyphcraft_model::noun(more, "more warning", "more warnings"))
    };
    Some(Notice { key: "glyphcraftNotice.firstWarning", args: json!({"first": first, "more": more}), text })
}

/// The locked glyphs of `font` among those the reply (or a batch's results) lists under `skipped`, as names or as
/// objects with a `glyph`.
fn locked(font: &Font, reply: &Value) -> Option<Notice> {
    let batched = list(reply, "results");
    let mut seen = HashSet::new();
    let names: Vec<&str> = std::iter::once(reply)
        .chain(batched)
        .flat_map(|r| list(r, "skipped"))
        .take(MAX_REPLY_ENTRIES)
        .filter_map(|entry| entry.as_str().or_else(|| entry.get("glyph").and_then(Value::as_str)))
        .filter(|name| font.glyph(name).is_some_and(|g| g.info.locked) && seen.insert(*name))
        .collect();
    (!names.is_empty()).then(|| names_notice("glyphcraftNotice.locked", "Locked, left as they were", &names))
}
