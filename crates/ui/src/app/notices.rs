//! Status notices taken from a command's reply, after it ran.
//!
//! | Reply | Notice |
//! |---|---|
//! | `glyph.matchMasters`, `glyph.relocateStartPoints`, the two hinting Autohints, `document.mergeFromFile`, the edits that take `matchLayers`, the commands "in All Masters": `skipped` | the label, then each skipped glyph with its reason |
//! | `font.info.pasteRows`: `skipped` | the label, then each skipped row with its reason |
//! | `component.setTransform`, `component.setAnchor` on several components: `skipped` | the label, then the base glyph of each skipped component with its reason |
//! | `path.toggleSuperSmooth`: `refused`, `ordinary` | how many nodes stayed as they are and how many are drawn as ordinary ones, each with the first reason |
//! | `path.alignNodesToExtremes`: `aligned` | that nothing changed, where it moved no node in any master |
//! | the transformations: `freed` | that a part placed automatically is placed by hand from now on |
//! | `color.generateDarkPalette`: `palette`, `name` | the new palette's number and name |
//! | `kerning.buildGroups`, `font.buildFromConstructions` | how many groups or glyphs it built (`dialogs::font_questions::notice`) |
//! | `file.removeTestInstalls`: `removed`, `kept` | how many fonts were deleted and how many stayed |
//! | `font.features.compile`: `errors`, `warnings`, `targetErrors`, `targetWarnings` | how many errors and warnings the code has |
//! | `font.features.update`: `added`, `updated`, `removed` | how many entries it added, changed and removed |
//! | `file.importFeatures`: `features`, `replaced`, `sharedTags`, `tagsLeftOut`, `counts` | which features came in, took the place of the font's, stand twice now or stayed out |
//! | `file.save`, `file.saveAs`: `ufosMade` | the UFO folders the save made |
//! | the commands that rename glyphs: `stillUsed` | the old names, each with a place that keeps it, but for the entries Update writes |
//! | `document.compareWithFile`: `same` | that nothing differs |
//! | `file.exportEncodingFile`, `font.exportNamelist`: `skippedCount` | how many glyphs the file leaves out |
//! | a macro, an action set or macro text run: `named`, `changed` | the letters it names itself and changed, or that it changed nothing |
//! | any command: `formatWarnings` (what a UFO, UFOZ or designspace save would lose), else the command's own `warnings` | the first warning, and how many follow |
//!
//! The notices of the Font View commands (`font_view::incompatible_notice`) come first.
//!
//! A notice is written by a function that takes a [`Tongue`]: once in English for the status line and once in the language
//! of the window ([`Told::of`]). What it is made of:
//!
//! - its words: `t.words::<…>()`, whole templates and counts ([`counted`]), never pieces;
//! - the command it is about: [`of_command`], which writes `Rotate: …`;
//! - a reason or warning of the engine in it: [`why`];
//! - names out of the font as they are.
//!
//! In English that gives the text as the control channel has it. Whoever sets the status line leaves the [`Told`] in
//! `app.told` (`GlyphCraftApp::notify`, or just the field, where the status is set later): `places::frame::said` draws it as
//! long as the status line still says the same.

use craft::i18n::fmt;
use craft::ui::runtime::env::Count;
use glyphcraft_model::Font;
use serde_json::Value;

use super::font_view::MAX_NOTICE_NAMES;
use super::tongue::Tongue;
use super::{names, plain_text};

craft::ui::words! {
    /// The status notices the app layer writes from a command's reply.
    pub struct ReplyNoticeWords {
        /// The glyphs or components a command left alone.
        skipped: template "glyphcraftNotice.skipped" = "skipped {list}";
        /// One of several things in a list, and why it is there.
        because: template "glyphcraftNotice.because" = "{name} ({why})";
        /// After a rename: the old names, each with a place that still has it.
        still_used: template "glyphcraftNotice.stillUsed" = "old names still in use: {list}";
        dark_palette: template "glyphcraftNotice.darkPalette" = "Added dark palette {index}";
        dark_palette_named: template "glyphcraftNotice.darkPaletteNamed" = "Added dark palette {index}: {name}";
        errors: count "glyphcraftNotice.errors" = "{n} error" | "{n} errors";
        warnings: count "glyphcraftNotice.warnings" = "{n} warning" | "{n} warnings";
        no_errors: "glyphcraftNotice.noErrors" = "no errors";
        /// How many feature entries Update added, changed or removed.
        added: count "glyphcraftNotice.entriesAdded" = "{n} added" | "{n} added";
        changed: count "glyphcraftNotice.entriesChanged" = "{n} changed" | "{n} changed";
        removed: count "glyphcraftNotice.entriesRemoved" = "{n} removed" | "{n} removed";
        /// The letters a macro names itself.
        letters_changed: template "glyphcraftNotice.lettersChanged" = "{letters} changed";
        /// After the name of a command that found nothing to change, or of a macro that names its letters itself, when none of
        /// them differs now.
        nothing_changed: "glyphcraftNotice.nothingChanged" = "nothing changed";
        /// After the name of a change that turned or moved a component which had been placed automatically.
        by_hand: "glyphcraftNotice.byHand" = "the component is placed by hand from now on";
        /// How many installed test fonts stayed.
        kept: count "glyphcraftNotice.kept" = "{n} kept" | "{n} kept";
        nothing_to_update: "glyphcraftNotice.nothingToUpdate" = "every automatic entry is up to date";
        same: "glyphcraftNotice.same" = "the font and the file do not differ";
        /// What an import of feature code did: a list of the parts below.
        features_imported: template "glyphcraftNotice.featuresImported" = "Import Features: {list}";
        features_added: template "glyphcraftNotice.featuresAdded" = "added {tags}";
        features_replaced: template "glyphcraftNotice.featuresReplaced" = "replaced {tags}";
        /// Features the font has twice after the import.
        features_twice: template "glyphcraftNotice.featuresTwice" = "the font and the file both have {tags}: both apply";
        /// Features of the file that did not come in.
        features_kept: template "glyphcraftNotice.featuresKept" = "kept the font's own {tags}";
        /// How many classes and pieces of shared code came in, when no feature did.
        entries_in: count "glyphcraftNotice.featureEntriesIn" = "{n} entry added" | "{n} entries added";
        features_known: "glyphcraftNotice.featuresKnown" = "the font has all of it already";
        /// The UFO folders a save made beside its designspace.
        made_ufos: count "glyphcraftNotice.madeUfos" = "{n} new UFO folder: {names}" | "{n} new UFO folders: {names}";
        /// How many glyphs a written list leaves out.
        left_out: count "glyphcraftNotice.leftOutOfFile" =
            "{n} glyph left out: the file cannot hold its name" | "{n} glyphs left out: the file cannot hold their names";
        /// The nodes that cannot be super-smooth, and why.
        nodes_left: count "glyphcraftNotice.nodesLeft" = "{n} node left as it is: {why}" | "{n} nodes left as they are: {why}";
        /// The super-smooth nodes that are drawn as ordinary ones, and why.
        nodes_ordinary: count "glyphcraftNotice.nodesOrdinary" =
            "{n} node drawn as an ordinary one: {why}" | "{n} nodes drawn as ordinary ones: {why}";
        /// The first warning, and how many follow.
        more_warnings: count "glyphcraftNotice.moreWarnings" = "{first} (+{n} more warning)" | "{first} (+{n} more warnings)";
    }
}

/// A notice in two languages: the English goes to the status line, the other is what the window draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub english: String,
    pub shown: String,
    /// The language of `shown` (`Tongue::generation`).
    language: Option<u64>,
    /// The status line says `english` after the command that failed.
    refused: bool,
}

impl Told {
    /// The notice `write` writes, once in English and once in the language of `t`.
    pub fn of(t: &Tongue, write: impl Fn(&Tongue) -> Option<String>) -> Option<Told> {
        let english = plain(write(&Tongue::default())?);
        let shown = if t.is_english() { None } else { write(t) }.unwrap_or_else(|| english.clone());
        Some(Told::both(t, english, shown))
    }

    /// A notice that is written already: in English, and in the language of `t`.
    pub fn both(t: &Tongue, english: String, shown: String) -> Told {
        Told { english, shown, language: t.generation(), refused: false }
    }

    /// Why the command `id` failed, for an error `write` writes: the status line has it after the command's name.
    pub fn refused(t: &Tongue, id: &str, write: impl Fn(&Tongue) -> String) -> Told {
        let english = plain(write(&Tongue::default()));
        let shown = if t.is_english() { english.clone() } else { of_command(t, id, &write(t)) };
        Told { english, shown, language: t.generation(), refused: true }
    }

    /// Whether this is the notice in the status line `status`, in the language of `t`.
    pub fn is(&self, status: &str, t: &Tongue) -> bool {
        let says = match status.strip_suffix(self.english.as_str()) {
            Some(before) => before.is_empty() || (self.refused && before.ends_with(": ")),
            None => false,
        };
        says && self.language == t.generation()
    }
}

/// The English `text` as everything but the drawn window has it: without the marks of direction that filling a template puts
/// around a Hebrew or Arabic value. What a template of `english()` or of `Tongue::default()` gives goes through this, or is
/// filled with `craft::i18n::fmt_plain`, before it becomes a status, a step, a tooltip of the menu or a reply.
pub fn plain(text: String) -> String {
    if text.is_ascii() { text } else { craft::i18n::strip_isolates(&text) }
}

const SUPER_SMOOTH: &str = "path.toggleSuperSmooth";
const TO_EXTREMES: &str = "path.alignNodesToExtremes";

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

/// The commands that rename glyphs. Their replies list under `stillUsed` what keeps an old name.
const RENAMES_GLYPHS: [&str; 4] = ["glyph.rename", "edit.findAndReplace", "glyph.updateGlyphInfo", "font.renameGlyphsByNamelist"];

/// Whether the `skipped` of `reply` is what command `id` left alone; every reply of `matchLayers` says so.
fn reports_skipped(id: &str, reply: &Value) -> bool {
    // The window names the weights a batch left alone by itself (`shell::every_weight`).
    id != "command.batch" && (REPORTS_SKIPPED.contains(&id) || id.ends_with("InAllMasters") || reply.get("matched").is_some_and(Value::is_array))
}

/// `n` things as `word` writes them.
pub fn counted(t: &Tongue, word: &Count, n: usize) -> String {
    word.text(n as u64, &t.count(n))
}

/// `said` by the command `id`: `Rotate: …`. The window calls the command by its own name ([`names`]).
pub fn of_command(t: &Tongue, id: &str, said: &str) -> String {
    let label = label(id);
    if t.is_english() {
        return format!("{label}: {said}");
    }
    let name = names::label(id, label.trim_end_matches('…'));
    t.of_command(&t.command(id, &name), said)
}

/// A reason or a warning of the engine, for a notice in the language of `t`. The names of `font` stand for its ids there. In
/// English it stays as it is: the notice becomes the status, which the window shows through [`plain_text::drawn_status`]. A place
/// that draws a notice by itself takes it through [`plain_text::notice`].
pub fn why(t: &Tongue, font: Option<&Font>, text: &str) -> String {
    if t.is_english() { text.to_string() } else { plain_text::reason(t, text, font) }
}

/// `B (paths differ)`: `name`, out of the font, in a list of what a command left alone, and why.
pub fn because(t: &Tongue, name: &str, reason: &str) -> String {
    t.words::<ReplyNoticeWords>().because.fill(&[("name", name), ("why", why(t, None, reason).as_str())])
}

/// The notice for `reply` of command `id` in English and in the language of `t`, or `None` when it has nothing to say; `font` is
/// the font the command ran on.
pub fn told(t: &Tongue, font: Option<&Font>, id: &str, reply: &Value) -> Option<Told> {
    Told::of(t, |t| written(t, font, id, reply))
}

/// `Rotate Clockwise: the part is placed by hand from now on`, after a change alignment would have undone.
fn freed(t: &Tongue, id: &str, reply: &Value) -> Option<String> {
    reply.get("freed")?.as_array().filter(|list| !list.is_empty())?;
    Some(of_command(t, id, t.words::<ReplyNoticeWords>().by_hand.as_str()))
}

/// `2 nodes drawn as ordinary ones: a handle of the node has no length`, for super-smooth nodes; `reason` in English.
pub fn ordinary(t: &Tongue, n: usize, reason: &str) -> String {
    fmt(&counted(t, &t.words::<ReplyNoticeWords>().nodes_ordinary, n), &[("why", why(t, None, reason).as_str())])
}

/// What `path.toggleSuperSmooth` says of the nodes that did not become what was asked.
fn bends(t: &Tongue, id: &str, reply: &Value) -> Option<String> {
    let list = |key: &str| {
        let list = reply.get(key)?.as_array()?;
        Some((list.len(), list.first()?.get("why")?.as_str()?))
    };
    let left = |(n, reason): (usize, &str)| fmt(&counted(t, &t.words::<ReplyNoticeWords>().nodes_left, n), &[("why", why(t, None, reason).as_str())]);
    let said: Vec<String> = [list("refused").map(left), list("ordinary").map(|(n, reason)| ordinary(t, n, reason))].into_iter().flatten().collect();
    (id == SUPER_SMOOTH && !said.is_empty()).then(|| of_command(t, id, &said.join(". ")))
}

/// `Align Nodes to Extremes: nothing changed`; in a batch, one step for each master, when that holds for all of them.
fn none_aligned(t: &Tongue, id: &str, reply: &Value) -> Option<String> {
    let steps = match id {
        TO_EXTREMES => std::slice::from_ref(reply),
        "command.batch" => reply.get("results")?.as_array()?.as_slice(),
        _ => return None,
    };
    let none = |reply: &Value| reply.get("aligned").and_then(Value::as_u64) == Some(0);
    (!steps.is_empty() && steps.iter().all(none)).then(|| of_command(t, TO_EXTREMES, t.words::<ReplyNoticeWords>().nothing_changed.as_str()))
}

/// [`bends`] beside what the window says of the masters.
pub fn of_bends(t: &Tongue, id: &str, reply: &Value) -> Option<Told> {
    Told::of(t, |t| bends(t, id, reply))
}

/// The notice of [`told`] in the language of `t`.
pub fn written(t: &Tongue, font: Option<&Font>, id: &str, reply: &Value) -> Option<String> {
    // What a change says of other weights stands beside what it says of the parts it took out of their places.
    let skipped = skipped(t, font, id, reply).filter(|_| reports_skipped(id, reply));
    let said: Vec<String> = [skipped, freed(t, id, reply), bends(t, id, reply)].into_iter().flatten().collect();
    if !said.is_empty() {
        return Some(said.join(". "));
    }
    if reports_skipped(id, reply) {
        return format_warning(t, font, reply);
    }
    if let Some(said) = none_aligned(t, id, reply) {
        return Some(said);
    }
    if id == "font.features.compile" {
        return Some(compiled(t, reply));
    }
    if id == "font.features.update" {
        return Some(updated(t, reply));
    }
    if id == "file.importFeatures" {
        return imported_features(t, reply);
    }
    if matches!(id, "file.save" | "file.saveAs") {
        let said: Vec<String> = [made_ufos(t, reply), format_warning(t, font, reply)].into_iter().flatten().collect();
        return (!said.is_empty()).then(|| said.join(". "));
    }
    if super::menus_dynamic::runs_macro(id) {
        return named_letters(t, reply).or_else(|| format_warning(t, font, reply));
    }
    if id == "font.info.pasteRows" {
        return skipped_rows(t, id, reply);
    }
    if RENAMES_GLYPHS.contains(&id) {
        return still_used(t, font, id, reply).or_else(|| format_warning(t, font, reply));
    }
    if id == "file.removeTestInstalls" {
        return Some(removed_installs(t, id, reply));
    }
    if id == crate::dialogs::merge_version::COMPARE && reply.get("same") == Some(&Value::Bool(true)) {
        return Some(t.words::<ReplyNoticeWords>().same.as_str().to_string());
    }
    if matches!(id, "file.exportEncodingFile" | "font.exportNamelist") {
        let count = reply.get("skippedCount").and_then(Value::as_u64).filter(|n| *n > 0)?;
        return Some(counted(t, &t.words::<ReplyNoticeWords>().left_out, usize::try_from(count).ok()?));
    }
    if id == "color.generateDarkPalette" {
        return dark_palette(t, reply);
    }
    crate::dialogs::font_questions::written(t, id, reply).or_else(|| format_warning(t, font, reply))
}

fn label(id: &str) -> &str {
    glyphcraft_engine::find_command(id).map_or(id, |spec| spec.label)
}

/// `Recorded Macro: E changed`, for a macro whose steps name letters themselves: they may be others than the chosen ones.
/// `None` for one that works on what is chosen.
fn named_letters(t: &Tongue, reply: &Value) -> Option<String> {
    let letters: Vec<&str> = reply.get("named")?.as_array()?.iter().filter_map(Value::as_str).collect();
    // What a macro calls itself.
    let title = reply.get("title").and_then(Value::as_str).unwrap_or_default();
    let words = t.words::<ReplyNoticeWords>();
    if letters.is_empty() {
        let nothing = reply.get("changed").and_then(Value::as_bool) == Some(false);
        return nothing.then(|| t.of_command(title, words.nothing_changed.as_str()));
    }
    let mut shown: Vec<&str> = letters.iter().copied().take(MAX_NOTICE_NAMES).collect();
    if letters.len() > MAX_NOTICE_NAMES {
        shown.push("…");
    }
    Some(t.of_command(title, &words.letters_changed.fill(&[("letters", shown.join(", ").as_str())])))
}

/// `Remove Test Installs: 3 removed, 1 kept`.
fn removed_installs(t: &Tongue, id: &str, reply: &Value) -> String {
    let count = |key: &str| reply.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let words = t.words::<ReplyNoticeWords>();
    let removed = counted(t, &words.removed, count("removed"));
    let said = match count("kept") {
        0 => removed,
        kept => format!("{removed}, {}", counted(t, &words.kept, kept)),
    };
    of_command(t, id, &said)
}

/// `Paste Rows: skipped Filter (cannot be set on the font), …`; each key once, with its first reason.
fn skipped_rows(t: &Tongue, id: &str, reply: &Value) -> Option<String> {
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
    let words = t.words::<ReplyNoticeWords>();
    let mut list: Vec<String> = named.iter().map(|(key, reason)| because(t, key, reason)).collect();
    if more {
        list.push("…".into());
    }
    Some(of_command(t, id, &words.skipped.fill(&[("list", list.join(", ").as_str())])))
}

/// `Match Masters: skipped B (reason), C …`.
fn skipped(t: &Tongue, font: Option<&Font>, id: &str, reply: &Value) -> Option<String> {
    let entries = reply.get("skipped")?.as_array()?;
    if entries.is_empty() {
        return None;
    }
    let words = t.words::<ReplyNoticeWords>();
    let mut named: Vec<String> = entries
        .iter()
        .take(MAX_NOTICE_NAMES)
        .filter_map(|e| {
            let glyph = e.get("glyph").or_else(|| e.get("base"))?.as_str()?;
            Some(match e.get("reason").and_then(Value::as_str) {
                Some(reason) => words.because.fill(&[("name", glyph), ("why", why(t, font, reason).as_str())]),
                None => glyph.to_string(),
            })
        })
        .collect();
    if entries.len() > MAX_NOTICE_NAMES {
        named.push("…".into());
    }
    Some(of_command(t, id, &words.skipped.fill(&[("list", named.join(", ").as_str())])))
}

/// `Rename Glyph: old names still in use: l (included file `classes.fea`, line 3)`. An entry that Update writes gets the new
/// names by itself and is left out.
fn still_used(t: &Tongue, font: Option<&Font>, id: &str, reply: &Value) -> Option<String> {
    let automatic = |place: &str| font.is_some_and(|font| glyphcraft_engine::features::rename::is_automatic(&font.features, place));
    let uses = reply.get("stillUsed")?.as_array()?.iter();
    let uses = uses.filter_map(|one| Some((one.get("name")?.as_str()?, one.get("place")?.as_str()?)));
    let left: Vec<(&str, &str)> = uses.filter(|&(_, place)| !automatic(place)).collect();
    if left.is_empty() {
        return None;
    }
    let words = t.words::<ReplyNoticeWords>();
    let line = |(name, place): &(&str, &str)| words.because.fill(&[("name", *name), ("why", why(t, font, place).as_str())]);
    let mut named: Vec<String> = left.iter().take(MAX_NOTICE_NAMES).map(line).collect();
    if left.len() > MAX_NOTICE_NAMES {
        named.push("…".into());
    }
    Some(of_command(t, id, &words.still_used.fill(&[("list", named.join(", ").as_str())])))
}

/// `Compile: 2 errors, 1 warning`, over the compiled master and the other targets.
fn compiled(t: &Tongue, reply: &Value) -> String {
    let words = t.words::<ReplyNoticeWords>();
    let sum = |a: &str, b: &str| {
        let sum = [a, b].iter().filter_map(|key| reply.get(key)?.as_u64()).fold(0u64, u64::saturating_add);
        usize::try_from(sum).unwrap_or(usize::MAX)
    };
    let (errors, warnings) = (sum("errors", "targetErrors"), sum("warnings", "targetWarnings"));
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(counted(t, &words.errors, errors));
    }
    if warnings > 0 {
        parts.push(counted(t, &words.warnings, warnings));
    }
    if parts.is_empty() {
        parts.push(words.no_errors.as_str().to_string());
    }
    of_command(t, "font.features.compile", &parts.join(", "))
}

/// `Update: 2 added, 3 changed, 1 removed`.
fn updated(t: &Tongue, reply: &Value) -> String {
    let words = t.words::<ReplyNoticeWords>();
    let count = |key: &str| reply.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let parts: Vec<String> = [("added", &words.added), ("updated", &words.changed), ("removed", &words.removed)]
        .into_iter()
        .map(|(key, word)| (count(key), word))
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| counted(t, word, n))
        .collect();
    let text = if parts.is_empty() { words.nothing_to_update.as_str().to_string() } else { parts.join(", ") };
    of_command(t, "font.features.update", &text)
}

/// `Import Features: added smcp, replaced liga`. `None` for a run that only asked.
fn imported_features(t: &Tongue, reply: &Value) -> Option<String> {
    let counts = reply.get("counts")?;
    let words = t.words::<ReplyNoticeWords>();
    let tags = |key: &str| -> Vec<&str> { reply.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let (replaced, twice, kept) = (tags("replaced"), tags("sharedTags"), tags("tagsLeftOut"));
    let mut added: Vec<&str> = Vec::new();
    for tag in tags("features") {
        if ![&replaced, &twice, &added].iter().any(|list| list.contains(&tag)) {
            added.push(tag);
        }
    }
    let list = |tags: &[&str]| {
        let mut shown: Vec<&str> = tags.iter().copied().take(MAX_NOTICE_NAMES).collect();
        if tags.len() > MAX_NOTICE_NAMES {
            shown.push("…");
        }
        shown.join(", ")
    };
    let parts =
        [(&added, &words.features_added), (&replaced, &words.features_replaced), (&twice, &words.features_twice), (&kept, &words.features_kept)];
    let mut parts: Vec<String> =
        parts.into_iter().filter(|(tags, _)| !tags.is_empty()).map(|(tags, word)| word.fill(&[("tags", list(tags).as_str())])).collect();
    if parts.is_empty() {
        let count = |key: &str| counts.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        parts.push(match count("prefixes").saturating_add(count("classes")) {
            0 => words.features_known.as_str().to_string(),
            n => counted(t, &words.entries_in, n),
        });
    }
    Some(words.features_imported.fill(&[("list", parts.join("; ").as_str())]))
}

/// `2 new UFO folders: Copy-Bold.ufo, Copy-Regular.ufo`.
fn made_ufos(t: &Tongue, reply: &Value) -> Option<String> {
    let names: Vec<&str> = reply.get("ufosMade")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let mut shown: Vec<&str> = names.iter().copied().take(MAX_NOTICE_NAMES).collect();
    if names.len() > shown.len() {
        shown.push("…");
    }
    let words = counted(t, &t.words::<ReplyNoticeWords>().made_ufos, names.len());
    (!names.is_empty()).then(|| fmt(&words, &[("names", shown.join(", ").as_str())]))
}

/// `Added dark palette 2: Dark`.
fn dark_palette(t: &Tongue, reply: &Value) -> Option<String> {
    let index = reply.get("palette")?.as_u64()?.to_string();
    let words = t.words::<ReplyNoticeWords>();
    Some(match reply.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
        Some(name) => words.dark_palette_named.fill(&[("index", index.as_str()), ("name", name)]),
        None => words.dark_palette.fill(&[("index", index.as_str())]),
    })
}

/// The first warning of a reply: from `formatWarnings` when the reply has it, else from the command's own
/// `warnings`, whose entries are texts or hold one in `message` (`anchor.setExpressions`).
fn format_warning(t: &Tongue, font: Option<&Font>, reply: &Value) -> Option<String> {
    let list = reply.get("formatWarnings").or_else(|| reply.get("warnings"))?.as_array()?;
    let texts: Vec<&str> = list.iter().filter_map(|w| w.as_str().or_else(|| w.get("message")?.as_str())).collect();
    let first = why(t, font, texts.first()?);
    Some(match texts.len() {
        1 => first,
        n => fmt(&counted(t, &t.words::<ReplyNoticeWords>().more_warnings, n - 1), &[("first", first.as_str())]),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::tongue::Tongue;
    use crate::app::{APP, GlyphCraftApp, Msg};

    /// A rename names what keeps the old name, and leaves out what Update writes.
    #[test]
    fn a_rename_says_where_the_old_name_stays() {
        use glyphcraft_model::{Features, Font, Snippet};
        let entry = |name: &str, automatic: bool| Snippet { name: name.into(), automatic, ..Snippet::default() };
        let mut font = Font::new("T");
        font.features = Arc::new(Features { features: vec![entry("kern", true), entry("liga", false)], ..Features::default() });
        let told = |places: &[&str]| {
            let uses: Vec<_> = places.iter().map(|place| json!({"name": "l", "place": place})).collect();
            super::told(&Tongue::default(), Some(&font), "glyph.rename", &json!({"glyph": "ell", "updated": [], "stillUsed": uses}))
                .map(|told| told.english)
        };
        assert_eq!(told(&["feature `kern`"]), None);
        assert_eq!(
            told(&["feature `kern`, line 2", "feature `liga`", "included file `classes.fea`, lines 1, 3"]).as_deref(),
            Some("Rename Glyph: old names still in use: l (feature `liga`), l (included file `classes.fea`, lines 1, 3)")
        );
    }

    /// The notice in English.
    fn notice(id: &str, reply: &serde_json::Value) -> Option<String> {
        super::told(&Tongue::default(), None, id, reply).map(|told| told.english)
    }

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
        let made = json!({"ufosMade": ["Copy-Bold.ufo", "Copy-Regular.ufo"], "warnings": ["a warning"]});
        assert_eq!(notice("file.save", &made).as_deref(), Some("2 new UFO folders: Copy-Bold.ufo, Copy-Regular.ufo. a warning"));
        assert_eq!(notice("color.generateDarkPalette", &json!({"palette": 1, "name": "Dark"})).as_deref(), Some("Added dark palette 1: Dark"));
        let (none, one) = (json!({"aligned": 0}), json!({"aligned": 1}));
        let said = Some("Align Nodes to Extremes: nothing changed");
        assert_eq!(notice("path.alignNodesToExtremes", &none).as_deref(), said);
        assert_eq!(notice("command.batch", &json!({"results": [none, none]})).as_deref(), said);
        assert_eq!(notice("command.batch", &json!({"results": [none, one]})), None);
        assert_eq!(
            notice("glyph.newGlyph", &json!({"name": "a", "warnings": ["UFO drops x", "UFO drops y"]})).as_deref(),
            Some("UFO drops x (+1 more warning)")
        );
        assert_eq!(notice("glyph.newGlyph", &json!({"name": "a"})), None);
        let reply = json!({"anchor": "top", "warnings": [{"anchor": "top", "axis": "x", "message": "there is no anchor `mid`"}]});
        assert_eq!(notice("anchor.setExpressions", &reply).as_deref(), Some("there is no anchor `mid`"));
        let reply = json!({"hinted": [], "skipped": [{"glyph": "l", "reason": "no stems"}], "warnings": []});
        assert_eq!(notice("hint.tt.autohintGlyph", &reply).as_deref(), Some("Autohint: skipped l (no stems)"));
    }

    /// Toggle Super Smooth names the nodes it left alone and those that show no difference.
    #[test]
    fn super_smooth_says_which_nodes_are_not() {
        let beside = json!({"point": [0, 0], "why": "the node is not between two curves"});
        let bare = json!({"point": [0, 3], "why": "a handle of the node has no length"});
        let left = "Toggle Super Smooth: 2 nodes left as they are: the node is not between two curves";
        let drawn = "1 node drawn as an ordinary one: a handle of the node has no length";
        let table = [
            (json!({"selection": {}}), None),
            (json!({"refused": [beside, beside]}), Some(left.to_string())),
            (json!({"ordinary": [bare]}), Some(format!("Toggle Super Smooth: {drawn}"))),
            (json!({"refused": [beside, beside], "ordinary": [bare], "matched": [], "skipped": []}), Some(format!("{left}. {drawn}"))),
        ];
        for (reply, said) in table {
            assert_eq!(notice("path.toggleSuperSmooth", &reply), said, "{reply}");
        }
    }

    /// An import of feature code says what became of the features the font had; one that only asks says nothing yet.
    #[test]
    fn an_import_of_features_says_what_it_did() {
        let said = |reply: serde_json::Value| notice("file.importFeatures", &reply);
        let reply = json!({
            "counts": {"prefixes": 0, "classes": 1, "features": 4},
            "features": ["liga", "locl", "smcp", "liga"],
            "replaced": ["liga"],
            "sharedTags": ["locl"],
            "tagsLeftOut": ["case"],
        });
        let text = "Import Features: added smcp; replaced liga; the font and the file both have locl: both apply; kept the font's own case";
        assert_eq!(said(reply).as_deref(), Some(text));
        let nothing = json!({"counts": {"prefixes": 0, "classes": 0, "features": 0}, "features": []});
        assert_eq!(said(nothing).as_deref(), Some("Import Features: the font has all of it already"));
        assert_eq!(said(json!({"sameTags": [{"tag": "liga"}], "missingGlyphs": []})), None);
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
