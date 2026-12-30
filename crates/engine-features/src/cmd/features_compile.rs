//! Compiling feature code, its diagnostics and the editor's queries. The result is kept in
//! [`crate::feature_state`] (M8.15).
//!
//! Commands: `font.features.compile`, `listErrors`, `applyFix`, `jumpToError`, `showErrorDetails`,
//! `complete`, `previewName`, and the row of `evaluateToken` (`features_expand`).
//!
//! Compile assembles the entries for one master (the automatic ones written anew where an export
//! does, `glyphcraft_compile::automatic`; tokens expanded, extensions lowered) and builds the preview fonts (`crate::feature_state::build_previews`): one run of the feature
//! compiler over the whole code, substitutions and positioning, with the generated kerning and
//! marks, gives Edit View's font, Text Preview's font and the diagnostics. The result, errors
//! mapped to the entries, is the document's feature state. Compiling the same input again (the
//! same assembled files, glyph order, master and include folder) reuses the state instead of
//! running the compiler, so the Features tab may compile after each pause in typing; a build
//! Text Preview already made of the same revision and master is taken instead of compiling.
//!
//! When the full build fails for a reason outside the code's entries (a positioning table that
//! overflows, a glyph set the export refuses), the code is compiled on its own for its
//! diagnostics and Edit View's font is built without `GPOS`, as far as it can be.
//!
//! `targets` also checks the code of every other build (`super::features_targets`); a check of all of them is kept
//! beside the state, and `listErrors` gives what it found beyond the master's compile.
//!
//! A diagnostic's id is its index in the last compile. `listErrors`, `jumpToError` and
//! `showErrorDetails` return the data the Features tab draws (inline markers, sidebar icons,
//! the expanded message); `applyFix` changes the font, one undo step. Ranges are byte ranges of
//! the entry's stored code; lines and columns count from 1, columns in characters.
//!
//! The editor's queries read the active document: `complete` (`fontInfo.features.autocomplete`),
//! `previewName` (Alt-click on a glyph or class name).

pub use glyphcraft_engine_base::cmd::features_compile::*;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};

use std::sync::Arc;

use glyphcraft_compile::CompileError;
use glyphcraft_compile::layout::AssembledCode;
use glyphcraft_compile::preview::{self, PreviewBuild, PreviewFont, PreviewKind};
use glyphcraft_fea::{CompileRequest, LayoutTable, MAX_DIAGNOSTICS, MAX_GLYPHS};
use glyphcraft_features::edit::{self, Bodies, CompletionKind, CompletionNames, Definitions, Fix, MAX_FIXES};
use glyphcraft_features::tokens;
use glyphcraft_features::var_info::StaticLocation;
use glyphcraft_features::{EntryDiagnostic, EntryKind, EntryRef, FeatureError, MAX_ENTRY_BYTES, TargetValues};
use glyphcraft_model::{Features, Font, Snippet};
use serde_json::{Value, json};

use super::features_check::CheckContext;
use super::features_targets::{TargetDiagnostic, all_targets, check_targets, count, names_json, targets_json, targets_param};
use super::*;
use crate::feature_state::{AheadCompile, FeatureState, PreviewBuilds, SharedBuild};
use crate::params::Params;
use crate::prelude::*;
use crate::{EngineError, Result, Session};

/// Most glyph names the nearest-name fix looks at over all the diagnostics of one listing.
const MAX_NEAREST_LOOKS: usize = 500_000;
/// Most bytes of entry code read for the class and lookup names completion offers.
const MAX_NAME_SCAN_BYTES: usize = 4 << 20;
/// Most characters of a code line quoted in an error's details.
const MAX_QUOTED_CHARS: usize = 300;
/// How deep class entries that name other classes are followed for a preview.
const MAX_CLASS_DEPTH: usize = 64;
/// Most names a class preview lists as not in the font.
const MAX_UNKNOWN: usize = 1_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.features.compile",
            "Compile",
            [],
            None,
            "{master?: id|name (default: the first master; the Features tab passes the master of the active Edit View tab), targets?: \"all\"|\"variable\"|[{master: id|name}|{instance: index|id|name}|\"variable\"] (also check the code of these builds, the code on its own: an instance's parameters applied, tokens with its values, the variable font's `#ifdef VARIABLE` blocks and variable syntax; targets whose assembled code is the same text are compiled once; \"all\" is every master, every exported instance and the variable font, and is kept for font.features.listErrors), instance?: index|id|name (compile the code as that instance exports it: its Add, Replace and Remove feature parameters applied; nothing is kept, and a diagnostic in code a parameter wrote names it as param: {name, index}; the answer adds instance and refused: [{param, message}] for parameter values that cannot be applied), force?: bool (compile even when the code, glyph order and master are those of the last compile, or a preview build of this revision is kept; default false)} compiles the feature code of one master so Edit View can preview it, and keeps the result as the document's feature state (no undo step, never saved). Feature code with errors is not a failure: the errors come back → {master, ok: bool (no errors, in the targets either), cached: bool (the last compile's result, reused), errors: n, warnings: n, features: [{tag, table: \"GSUB\"|\"GPOS\", languageSystems: [[script, language]], lookups: n}], diagnostics: [as font.features.listErrors], preview: bool (the preview font was built), previewMessage?: string, with targets also targets: [name], targetsCompiled: n (compiles run), skippedTargets: n (past the limit of 256), targetErrors: n, targetWarnings: n and targetDiagnostics as font.features.listErrors}",
            has_doc,
            compile
        ),
        cmd!(
            query "font.features.listErrors",
            "List Feature Errors",
            [],
            None,
            "{kind?: \"prefix\"|\"class\"|\"feature\", name?: string, index?: position in the group (with kind and name: that entry's only)} the errors and warnings of the last compile → {compiled: bool, current: bool (the font has not changed since), master?, errors: n, warnings: n, diagnostics: [{id, severity: \"error\"|\"warning\", message, entry: {kind, name, index}|null (null: about no entry), range: [start, end]|null (bytes of the entry's code), line, column (from 1, columns in characters; of the entry, or of `file`), file?: string (the included file it is about, by its name in the code), glyph?: string (the name no glyph has), fixes: [label] (the wrench; empty when the font changed since), targets?: [name] (the builds it occurs in, when the last compile of every target found it in some only)}], previewMessage?: string (why the preview font could not be built), targets?: [name] (the builds the last compile of every target checked, while that check is current), targetDiagnostics: [{severity, message, entry, range, line, column, targets: [name]}] (what that check found beyond `diagnostics`)}",
            has_doc,
            list_errors
        ),
        cmd!(
            "font.features.applyFix",
            "Fix",
            [],
            None,
            "{error: id (from font.features.listErrors), fix?: index into its `fixes` (default 0)} makes the suggested correction: the font's spelling of a glyph or class name written in another case, a missing semicolon, or a class entry moved before the class that uses it. Refused when the font changed since the compile, when the error has no fix, or when the code is generated automatically → {label, entry: {kind, name, index}, code?: the entry's new code}",
            has_doc,
            apply_fix
        ).own_text(const { &["code"] }),
        cmd!(
            query "font.features.jumpToError",
            "Jump to Error",
            [],
            None,
            "{kind: \"prefix\"|\"class\"|\"feature\", name: string, index?: position in the group, error?: id (default: the entry's first error, else its first warning)} where the editor goes when the error icon of an entry is clicked in the sidebar → {id, severity, message, entry: {kind, name, index}, range: [start, end], line, column, fixes}, or for an error only another target has {severity, message, entry, range, line, column, targets: [name]}",
            has_doc,
            jump_to_error
        ),
        cmd!(
            query "font.features.showErrorDetails",
            "Show Error Details",
            [],
            None,
            "{error: id, kind?, name?, index? (checked against the error's entry when given)} the expanded description of an error, shown when its icon in the editor is clicked → {id, severity, message, entry, range, line, column, fixes, details: the message with its place and the line of code marked}",
            has_doc,
            show_error_details
        ),
        cmd!(
            query "font.features.evaluateToken",
            "Evaluate Token",
            [],
            None,
            "{token: string (`$name`, `${…}`, `$[…]`), master?: id|name (default: the first master; the Features tab passes the master of the active Edit View tab) or instance?: index|id|name, targets?: \"all\"|[{master: id|name}|{instance: index|id|name}] (also a number token's value in each of these builds; \"all\" is every master and every exported instance, the variable font left out)} what one feature-code token evaluates to → {token, master: id or instance: index, kind: \"number\", value: integer} or {token, master or instance, kind: \"glyphs\", glyphs: [name] (in the font's order)}; with targets and a number token also targets: [{target: {master} or {instance}, name, value: integer or problem: string}] and skippedTargets: n (past the limit of 256)",
            has_doc,
            super::features_expand::evaluate_token
        ),
        cmd!(
            query "font.features.complete",
            "Complete Feature Code",
            [],
            None,
            "{kind: \"prefix\"|\"class\"|\"feature\", name: string, index?: position in the group, position: byte offset in the code (on a character boundary), code?: string (the editor's text, when it differs from the stored code)} the names that fit at a position: glyphs in rules, classes after @, lookups after `lookup`, number values after $ and inside ${…}, feature tags after `feature`, keywords at the start of a statement; narrowed by the partial word before the position, at most 1,000 → {completions: [{label, kind: \"glyph\"|\"class\"|\"lookup\"|\"keyword\"|\"tag\"|\"number\", replace: [start, end] (the bytes the label replaces)}]}",
            has_doc,
            complete
        ),
        cmd!(
            query "font.features.previewName",
            "Preview Glyph or Class",
            [],
            None,
            "{name: string (a glyph name, a class name with or without @, or a lookup name), master?: id|name (for tokens in class code; default: the first master)} what the popover of an Alt-clicked name shows. Classes are class entries, `@Name = …;` definitions in prefix and feature code, and `markClass` classes → {kind: \"glyph\", name, unicodes: [hex], export: bool} or {kind: \"class\", name, glyphs: [name], unknown: [name] (members the font does not have), anchors?: [{glyphs: [name], anchor}] (a markClass class: each statement's glyphs and anchor)} or {kind: \"lookup\", name, rules: [string] (its first 50 rules), more: bool}",
            has_doc,
            preview_name
        ),
    ]
}

fn parse_kind(p: &Params, value: &str) -> Result<EntryKind> {
    match value {
        "prefix" => Ok(EntryKind::Prefix),
        "class" => Ok(EntryKind::Class),
        "feature" => Ok(EntryKind::Feature),
        other => Err(p.bad(format!("`kind` must be \"prefix\", \"class\" or \"feature\", got \"{other}\""))),
    }
}

pub(super) fn group_mut(f: &mut Features, kind: EntryKind) -> &mut Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &mut f.prefixes,
        EntryKind::Class => &mut f.classes,
        EntryKind::Feature => &mut f.features,
    }
}

/// The entry the parameters `kind`, `name` and `index?` name; `None` when `kind` is absent and
/// `required` is false.
pub(super) fn entry_param(p: &Params, f: &Features, required: bool) -> Result<Option<EntryRef>> {
    let kind = match p.opt_str("kind")? {
        Some(k) => parse_kind(p, k)?,
        None if required => return Err(p.bad("`kind` is required")),
        None => {
            if p.get("name").is_some() || p.get("index").is_some() {
                return Err(p.bad("`name` and `index` need `kind`"));
            }
            return Ok(None);
        }
    };
    let name = p.str("name")?;
    let name = if kind == EntryKind::Class { name.strip_prefix('@').unwrap_or(name) } else { name };
    let what = kind_name(kind);
    let entries = group(f, kind);
    let index = match p.opt_int("index", 0, glyphcraft_features::MAX_ENTRIES as i64)? {
        Some(i) => {
            let i = i as usize;
            let at = entries.get(i).ok_or_else(|| p.bad(format!("the font has no {what} at index {i}")))?;
            if at.name != name {
                return Err(p.bad(format!("the {what} at index {i} is `{}`, not `{name}`", at.name)));
            }
            i
        }
        None => entries.iter().position(|e| e.name == name).ok_or_else(|| p.bad(format!("the font has no {what} `{name}`")))?,
    };
    Ok(Some(EntryRef { kind, index }))
}

pub(super) fn master_id(p: &Params, font: &Font, value: Option<&str>) -> Result<String> {
    match value {
        None => Ok(font.default_master()?.id.clone()),
        Some(v) => font
            .masters
            .iter()
            .find(|m| m.id == v)
            .or_else(|| font.masters.iter().find(|m| m.name == v))
            .map(|m| m.id.clone())
            .ok_or_else(|| p.bad(format!("`master`: the font has no master `{v}`"))),
    }
}

/// The preview font of `master`, or `None` with the reason in `message`. `options` gives the
/// glyph database and the folder included files are read from, as the compile read them.
fn build_preview(font: &Font, master: &str, options: &glyphcraft_compile::Options, message: &mut Option<String>) -> Option<Arc<PreviewFont>> {
    match preview::layout_font_with(font, master, PreviewKind::GsubOnly, options) {
        Ok(built) => Some(Arc::new(built)),
        Err(e) => {
            *message = Some(e.to_string());
            None
        }
    }
}

/// What a preview build is kept and found by.
struct BuildKey<'a> {
    doc: u64,
    revision: u64,
    master: &'a str,
    /// Stands for the included files ([`CheckContext::includes_key`]).
    includes: u64,
    /// Compile even when a build of this revision is kept.
    force: bool,
}

/// The preview build of `key`'s revision, master and included files: the one kept when there is one, else a new one,
/// kept for Text Preview.
fn shared_build(
    font: &Font,
    options: &glyphcraft_compile::Options,
    builds: &PreviewBuilds,
    key: &BuildKey,
) -> std::result::Result<Arc<PreviewBuild>, Arc<CompileError>> {
    let kept = builds.get(key.doc, key.revision, key.master, key.includes).filter(|_| !key.force);
    if let Some(kept) = kept {
        return kept.result.clone();
    }
    let result = crate::feature_state::build_previews(font, key.master, options).map(Arc::new).map_err(Arc::new);
    // A build that was stopped says nothing of the document.
    if !crate::work::cancelled() {
        builds.put(SharedBuild {
            doc: key.doc,
            revision: key.revision,
            master: key.master.to_string(),
            includes: key.includes,
            result: result.clone(),
        });
    }
    result
}

/// The diagnostics hold an error, and every error is in an entry's code: the code itself does
/// not compile, so compiling it again on its own would find the same errors.
fn in_entries(found: &[EntryDiagnostic]) -> bool {
    let mut errors = found.iter().filter(|d| d.diagnostic.is_error()).peekable();
    errors.peek().is_some() && errors.all(|d| d.place.is_some())
}

fn compile(s: &mut Session, raw: &Value) -> Result<Value> {
    if raw.get("instance").is_some_and(|v| !v.is_null()) {
        let cx = super::features_check::check_context(s)?;
        return super::features_check::compile_instance(s.font()?, &cx, raw);
    }
    let p = Params::new("font.features.compile", raw)?;
    let force = p.bool_or("force", false)?;
    let mut cx = super::features_check::check_context(s)?;
    let doc = s.doc()?;
    let (doc_id, revision) = (doc.id, doc.revision);
    let font = s.font()?;
    let master = master_id(&p, font, p.opt_str("master")?)?;
    let targets = targets_param(&p, font)?;
    let same = |a: &AheadCompile| a.revision == revision && a.state.master == master && a.state.includes == cx.includes_key;
    // One that is there was made a moment ago, for this command, from the files as the last look found them.
    let ahead = s.ahead_compile_of(doc_id).filter(|a| !force && same(a));
    if ahead.is_none() {
        // The person may have changed an included file in another program.
        s.look_at_all(doc);
        cx = super::features_check::check_context(s)?;
    }
    let check = match targets {
        None => None,
        Some((targets, all)) => Some(match ahead.as_ref().and_then(|a| a.targets.clone()).filter(|_| all) {
            Some(check) => (check, all),
            None => (Arc::new(check_targets(font, &font.features, &cx, targets)?), all),
        }),
    };
    let compiled = match ahead {
        Some(ahead) => ahead.as_ref().clone(),
        None => {
            let of = CompileOf { doc: doc_id, revision, master: &master, force, targets: false };
            compile_state(&p, font, &of, &cx, s.feature_state_of(doc_id), &s.preview_builds())?
        }
    };
    let AheadCompile { state, cached, .. } = compiled;
    let fixes = fix_labels(font, &state, true);
    let mut diagnostics: Vec<Value> = diagnostics_json(&font.features, &state, None, &fixes);
    crate::include_files::add_places(s, &state, true, &mut diagnostics);
    let features: Vec<Value> = state
        .features
        .iter()
        .map(|f| {
            json!({
                "tag": f.tag.to_string(),
                "table": match f.table { LayoutTable::Gsub => "GSUB", LayoutTable::Gpos => "GPOS" },
                "languageSystems": f.language_systems.iter().map(|(s, l)| json!([s.to_string(), l.to_string()])).collect::<Vec<_>>(),
                "lookups": f.lookups,
            })
        })
        .collect();
    let (errors, warnings) = counts(&state);
    let mut out = json!({
        "master": master,
        "ok": errors == 0,
        "cached": cached,
        "errors": errors,
        "warnings": warnings,
        "features": features,
        "diagnostics": diagnostics,
        "preview": state.preview.is_some(),
    });
    if let (Some(message), Some(obj)) = (&state.preview_message, out.as_object_mut()) {
        obj.insert("previewMessage".into(), json!(message));
    }
    if let (Some((check, _)), Some(obj)) = (&check, out.as_object_mut()) {
        let beyond = || check.beyond(&state.diagnostics);
        let (target_errors, target_warnings) = count(beyond());
        obj.insert("ok".into(), json!(errors == 0 && target_errors == 0));
        obj.insert("targets".into(), names_json(check));
        obj.insert("targetsCompiled".into(), json!(check.compiled));
        obj.insert("skippedTargets".into(), json!(check.skipped));
        obj.insert("targetErrors".into(), json!(target_errors));
        obj.insert("targetWarnings".into(), json!(target_warnings));
        obj.insert("targetDiagnostics".into(), json!(targets_json(&font.features, check, beyond())));
    }
    s.set_feature_state(doc_id, state);
    if let Some((check, true)) = check {
        s.keep_target_check(check);
    }
    Ok(out)
}

/// What one compile is of.
struct CompileOf<'a> {
    doc: u64,
    revision: u64,
    master: &'a str,
    /// Compile even when the last result still holds.
    force: bool,
    /// Also check the code for every target.
    targets: bool,
}

/// `font.features.compile` of a document's current revision, done without the session and changing nothing, for a
/// worker thread: the result goes to the session with `keep_ahead_compile`, where the command of the same revision and
/// master takes it. `previous` is the document's last compile and `builds` the session's preview builds. `None` when
/// the compile fails: the command then reports why.
#[allow(clippy::too_many_arguments, reason = "what a compile reads, without the session")]
pub fn compile_ahead(
    font: &Font,
    doc: u64,
    revision: u64,
    master: &str,
    cx: &CheckContext,
    previous: Option<Arc<FeatureState>>,
    builds: &PreviewBuilds,
    targets: bool,
) -> Option<AheadCompile> {
    let raw = json!({});
    let p = Params::new("font.features.compile", &raw).ok()?;
    compile_state(&p, font, &CompileOf { doc, revision, master, force: false, targets }, cx, previous, builds).ok()
}

/// The compile of `of`, as [`FeatureState`] keeps it.
fn compile_state(
    p: &Params,
    font: &Font,
    of: &CompileOf,
    cx: &CheckContext,
    previous: Option<Arc<FeatureState>>,
    builds: &PreviewBuilds,
) -> Result<AheadCompile> {
    let CompileOf { revision, master, .. } = *of;
    let values = glyphcraft_compile::token_values(font, &cx.glyph_data, master).map_err(|e| feature_error(p, e))?;
    let mut preview_options = glyphcraft_compile::Options {
        glyph_data: glyphcraft_compile::DataRef(Some(cx.glyph_data.clone())),
        // The folder an export reads includes from; none outside the automation read root.
        feature_dir: cx.include_dir.clone(),
        include_check: crate::file_access::include_check(),
        include_texts: cx.include_texts.clone(),
        automatic: cx.automatic.clone(),
        ..glyphcraft_compile::Options::default()
    };
    let entries = Entries::exported(font, &glyphcraft_model::Target::Master(master.to_string()), &cx.glyph_data, &cx.automatic);

    let mut cached = false;
    let mut preview_message = None;
    let mut state = match prepare(font, &entries, master, &cx.includes(), &values) {
        Err(FeatureError::Code(found)) => {
            let diagnostics = found.into_iter().map(|d| entries.place(d)).collect();
            FeatureState { master: master.to_string(), diagnostics, ..FeatureState::default() }
        }
        Err(e @ (FeatureError::NotYetImplemented(_) | FeatureError::Unsupported(_))) => return Err(feature_error(p, e)),
        Err(other) => {
            FeatureState { master: master.to_string(), diagnostics: vec![request_diagnostic(other.to_string())], ..FeatureState::default() }
        }
        Ok(Prepared { assembly, files, hash, code_hash, keyed: includes_keyed }) => {
            preview_options.assembled = AssembledCode::new(entries.made(), master, Arc::clone(&assembly));
            let map = &assembly.map;
            let stored_hash = match &entries.written {
                Some(_) => prepare(font, &Entries::as_stored(&font.features), master, &cx.includes(), &values).map_or(0, |stored| stored.hash),
                None => hash,
            };
            let key = BuildKey { doc: of.doc, revision, master: of.master, includes: cx.includes_key, force: of.force };
            match previous.filter(|prev| !of.force && includes_keyed && prev.source_hash == hash && prev.master == master) {
                Some(prev) => {
                    cached = true;
                    // The stored code may differ where the assembled code does not (a token
                    // replaced by its value, an Update), so the places are mapped again. A message
                    // about code that was not stored names its entry, which it does again only
                    // while that is so.
                    let again = |d: &EntryDiagnostic| {
                        if prev.code_hash == code_hash {
                            return d.clone();
                        }
                        let mut found = map.map(d.diagnostic.clone());
                        let entry = found.place.as_ref().filter(|_| d.place.is_none()).and_then(|place| snippet_of(entries.made(), place.entry));
                        let said = entry.and_then(|e| found.diagnostic.message.strip_prefix(&e.name)?.strip_prefix(": ")).map(str::to_string);
                        if let Some(said) = said {
                            found.diagnostic.message = said;
                        }
                        entries.place(found)
                    };
                    let diagnostics: Vec<EntryDiagnostic> = prev.diagnostics.iter().map(again).collect();
                    // The compiled features depend only on the hashed code and glyph order; the
                    // preview font also holds outlines and widths, so it is reused only from the
                    // same revision of the document.
                    let preview = if diagnostics.iter().any(|d| d.diagnostic.is_error()) {
                        None
                    } else if prev.revision == revision && prev.includes == cx.includes_key {
                        preview_message.clone_from(&prev.preview_message);
                        prev.preview.clone()
                    } else {
                        match shared_build(font, &preview_options, builds, &key) {
                            Ok(build) => Some(build.gsub_only.clone()),
                            Err(_) => build_preview(font, master, &preview_options, &mut preview_message),
                        }
                    };
                    FeatureState { diagnostics, preview, code_hash, stored_hash, ..prev.as_ref().clone() }
                }
                None => match compiler_order(font, &cx.glyph_data) {
                    Err(d) => FeatureState {
                        master: master.to_string(),
                        diagnostics: vec![EntryDiagnostic { place: None, diagnostic: d }],
                        source_hash: hash,
                        stored_hash,
                        code_hash,
                        ..FeatureState::default()
                    },
                    Ok(order) => {
                        let built = shared_build(font, &preview_options, builds, &key);
                        let failed = built.as_ref().err().map(|e| e.as_ref());
                        let (preview, features, diagnostics) = match (&built, failed) {
                            (Ok(build), _) => (Some(build.gsub_only.clone()), build.code_features.clone(), build.diagnostics.clone()),
                            (Err(_), Some(CompileError::Features(found))) if in_entries(found) => (None, Vec::new(), found.clone()),
                            (Err(_), _) => {
                                // The code on its own, for its diagnostics, as the build could not
                                // give them; then Edit View's font without `GPOS`.
                                let at = StaticLocation::of_target(&values);
                                let mut request = CompileRequest::new(&files, &order);
                                request.instance = at.as_ref().map(StaticLocation::instance);
                                let (features, diagnostics): (_, Vec<EntryDiagnostic>) = match glyphcraft_fea::compile(&request) {
                                    Ok(compiled) => {
                                        (compiled.features, map.map_all(compiled.warnings).into_iter().map(|d| entries.place(d)).collect())
                                    }
                                    Err(found) => (Vec::new(), map.map_all(found).into_iter().map(|d| entries.place(d)).collect()),
                                };
                                let errors = diagnostics.iter().any(|d| d.diagnostic.is_error());
                                let preview = if errors { None } else { build_preview(font, master, &preview_options, &mut preview_message) };
                                (preview, features, diagnostics)
                            }
                        };
                        FeatureState {
                            master: master.to_string(),
                            preview,
                            features,
                            diagnostics,
                            source_hash: hash,
                            stored_hash,
                            code_hash,
                            ..FeatureState::default()
                        }
                    }
                },
            }
        }
    };
    state.preview_message = preview_message;
    (state.revision, state.includes) = (revision, cx.includes_key);
    let targets = if of.targets { Some(Arc::new(check_targets(font, &font.features, cx, all_targets(font))?)) } else { None };
    Ok(AheadCompile { doc: of.doc, revision, state, cached, reader: crate::file_access::Reader::here(), targets })
}

pub(super) fn counts(state: &FeatureState) -> (usize, usize) {
    let errors = state.diagnostics.iter().filter(|d| d.diagnostic.is_error()).count();
    (errors, state.diagnostics.len() - errors)
}

/// The line and column of the start of each diagnostic that has a place, by id.
pub(super) fn diagnostic_positions(features: &Features, state: &FeatureState, only: Option<&[usize]>) -> BTreeMap<usize, (usize, usize)> {
    let mut by_entry: BTreeMap<EntryRef, Vec<(usize, usize)>> = BTreeMap::new();
    for (id, d) in state.diagnostics.iter().enumerate() {
        if only.is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        if let Some(place) = &d.place {
            by_entry.entry(place.entry).or_default().push((id, place.range.start));
        }
    }
    let mut out = BTreeMap::new();
    for (entry, items) in by_entry {
        let Some(snippet) = snippet_of(features, entry) else { continue };
        let offsets: Vec<usize> = items.iter().map(|(_, at)| *at).collect();
        for ((id, _), position) in items.iter().zip(positions(&snippet.code, &offsets)) {
            out.insert(*id, position);
        }
    }
    out
}

/// The names fixes and completions are drawn from: every glyph, the class entries and the
/// classes and lookups the code defines (reading at most [`MAX_NAME_SCAN_BYTES`] of code), the
/// number values. `replace` stands in for the stored code of one entry.
struct Names {
    glyphs: Vec<String>,
    definitions: Definitions,
    numbers: Vec<String>,
    /// The glyph names the nearest-name fix may still look at, over every diagnostic these names
    /// serve.
    nearest: Cell<usize>,
}

impl Names {
    fn of(font: &Font, replace: Option<(EntryRef, &str)>) -> Self {
        let glyphs = font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
        let mut definitions = Definitions::default();
        // As the compiler reads them, a disabled entry defines nothing, save in the text being edited.
        for class in font.features.classes.iter().filter(|c| !c.disabled) {
            definitions.add_class(&class.name);
        }
        let mut budget = MAX_NAME_SCAN_BYTES;
        let f = &font.features;
        for (kind, list) in [(EntryKind::Prefix, &f.prefixes), (EntryKind::Feature, &f.features)] {
            for (index, e) in list.iter().enumerate() {
                let code = match replace {
                    Some((entry, text)) if entry == (EntryRef { kind, index }) => text,
                    _ if e.disabled => continue,
                    _ => e.code.as_str(),
                };
                if code.is_empty() || code.len() > budget {
                    continue;
                }
                budget -= code.len();
                edit::definitions(code, &mut definitions);
            }
        }
        let numbers = font.numbers.iter().map(|n| n.name.clone()).collect();
        Self { glyphs, definitions, numbers, nearest: Cell::new(MAX_NEAREST_LOOKS) }
    }

    fn completion(&self) -> CompletionNames<'_> {
        CompletionNames {
            glyphs: &self.glyphs,
            classes: self.definitions.classes(),
            lookups: self.definitions.lookups(),
            numbers: &self.numbers,
            nearest_budget: Some(&self.nearest),
        }
    }
}

/// A correction for one diagnostic.
enum Remedy {
    /// Edits to the code of the diagnostic's entry.
    Code(EntryRef, Fix),
    /// The class entry at `from` moved to `to` (before the class that uses it).
    MoveClass { from: usize, to: usize, label: String },
}

impl Remedy {
    fn label(&self) -> &str {
        match self {
            Remedy::Code(_, fix) => &fix.label,
            Remedy::MoveClass { label, .. } => label,
        }
    }
}

/// The corrections offered for `d`.
fn remedies(font: &Font, d: &EntryDiagnostic, names: &Names) -> Vec<Remedy> {
    let Some(place) = &d.place else { return Vec::new() };
    let Some(snippet) = snippet_of(&font.features, place.entry) else { return Vec::new() };
    let mut out: Vec<Remedy> = edit::fixes(&snippet.code, d, &names.completion()).into_iter().map(|f| Remedy::Code(place.entry, f)).collect();
    // A class used by a class entry above its own: classes are compiled in sidebar order.
    if place.entry.kind == EntryKind::Class && d.diagnostic.is_error() && d.message().to_ascii_lowercase().contains("undefined glyph class") {
        let used = snippet.code.get(place.range.clone()).unwrap_or("").trim_start_matches('@');
        let later = font.features.classes.iter().enumerate().find(|(i, c)| *i > place.entry.index && c.name == used && !c.disabled);
        if let Some((from, class)) = later {
            out.push(Remedy::MoveClass { from, to: place.entry.index, label: format!("Move the class @{} before @{}", class.name, snippet.name) });
        }
    }
    out.truncate(MAX_FIXES);
    out
}

/// The fix labels of each diagnostic that has fixes, by id; none when the font changed since
/// the compile (`current` false), as the places no longer fit the code.
pub(super) fn fix_labels(font: &Font, state: &FeatureState, current: bool) -> BTreeMap<usize, Vec<String>> {
    let mut out = BTreeMap::new();
    if !current || !state.diagnostics.iter().any(|d| d.diagnostic.is_error() && d.place.is_some()) {
        return out;
    }
    let names = Names::of(font, None);
    for (id, d) in state.diagnostics.iter().enumerate() {
        let labels: Vec<String> = remedies(font, d, &names).iter().map(|r| r.label().to_string()).collect();
        if !labels.is_empty() {
            out.insert(id, labels);
        }
    }
    out
}

fn diagnostic_json(features: &Features, id: usize, d: &EntryDiagnostic, position: Option<(usize, usize)>, fixes: &[String]) -> Value {
    let severity = if d.diagnostic.is_error() { "error" } else { "warning" };
    let (entry, range) = match &d.place {
        Some(place) => (entry_json(features, place.entry), json!([place.range.start, place.range.end])),
        None => (Value::Null, Value::Null),
    };
    let (line, column) = match position {
        Some((l, c)) => (json!(l), json!(c)),
        None => (Value::Null, Value::Null),
    };
    let mut out = json!({
        "id": id,
        "severity": severity,
        "message": d.message(),
        "entry": entry,
        "range": range,
        "line": line,
        "column": column,
        "fixes": fixes,
    });
    if let (Some(glyph), Some(object)) = (&d.diagnostic.glyph, out.as_object_mut()) {
        object.insert("glyph".into(), json!(glyph));
    }
    out
}

/// The diagnostics of `state` as data, those of `entry` only when given.
pub(super) fn diagnostics_json(
    features: &Features,
    state: &FeatureState,
    entry: Option<EntryRef>,
    fixes: &BTreeMap<usize, Vec<String>>,
) -> Vec<Value> {
    let ids: Vec<usize> = state
        .diagnostics
        .iter()
        .enumerate()
        .filter(|(_, d)| entry.is_none() || d.place.as_ref().map(|p| p.entry) == entry)
        .map(|(id, _)| id)
        .collect();
    let positions = diagnostic_positions(features, state, Some(&ids));
    ids.iter()
        .filter_map(|&id| {
            let d = state.diagnostics.get(id)?;
            Some(diagnostic_json(features, id, d, positions.get(&id).copied(), fixes.get(&id).map(Vec::as_slice).unwrap_or(&[])))
        })
        .collect()
}

/// The last compile, and whether the font is as it read it.
fn state_of(s: &Session, p: &Params) -> Result<(Arc<FeatureState>, bool)> {
    let doc = s.doc()?;
    let state = s.feature_state_of(doc.id).ok_or_else(|| p.bad("the feature code has not been compiled yet"))?;
    let current = state.is_current(s, doc);
    Ok((state, current))
}

fn error_param(p: &Params, state: &FeatureState) -> Result<usize> {
    let id = p.opt_int("error", 0, MAX_DIAGNOSTICS as i64)?.ok_or_else(|| p.bad("`error` is required"))? as usize;
    if id >= state.diagnostics.len() {
        return Err(p.bad(format!("the last compile has no error {id}")));
    }
    Ok(id)
}

fn list_errors(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.listErrors", raw)?;
    let font = s.font()?;
    let entry = entry_param(&p, &font.features, false)?;
    let Some(state) = s.feature_state() else {
        return Ok(json!({ "compiled": false, "current": false, "errors": 0, "warnings": 0, "diagnostics": [], "targetDiagnostics": [] }));
    };
    let current = state.is_current(s, s.doc()?);
    let fixes = fix_labels(font, &state, current);
    let mut diagnostics = diagnostics_json(&font.features, &state, entry, &fixes);
    crate::include_files::add_places(s, &state, current, &mut diagnostics);
    let (errors, warnings) = counts(&state);
    let check = s.target_check();
    let mut beyond = Vec::new();
    if let Some(check) = &check {
        for value in &mut diagnostics {
            let id = value.get("id").and_then(Value::as_u64).and_then(|id| usize::try_from(id).ok());
            let limited = id.and_then(|id| state.diagnostics.get(id)).and_then(|d| check.limited_to(d));
            if let (Some(names), Some(object)) = (limited, value.as_object_mut()) {
                object.insert("targets".into(), json!(names));
            }
        }
        // A compile the font has moved on from knows nothing of the code as it is.
        let known: &[EntryDiagnostic] = if current { &state.diagnostics } else { &[] };
        let in_entry = |d: &&TargetDiagnostic| entry.is_none() || d.found.place.as_ref().map(|p| p.entry) == entry;
        beyond = targets_json(&font.features, check, check.beyond(known).filter(in_entry));
    }
    let mut out = json!({
        "compiled": true,
        "current": current,
        "master": state.master,
        "errors": errors,
        "warnings": warnings,
        "diagnostics": diagnostics,
        "targetDiagnostics": beyond,
    });
    if let Some(object) = out.as_object_mut() {
        if let Some(message) = &state.preview_message {
            object.insert("previewMessage".into(), json!(message));
        }
        if let Some(check) = &check {
            object.insert("targets".into(), names_json(check));
        }
    }
    Ok(out)
}

/// One diagnostic as data, with its position and fixes.
fn one_json(font: &Font, state: &FeatureState, id: usize, current: bool) -> Value {
    let Some(d) = state.diagnostics.get(id) else { return Value::Null };
    let position = diagnostic_positions(&font.features, state, Some(std::slice::from_ref(&id))).get(&id).copied();
    let labels: Vec<String> =
        if current { remedies(font, d, &Names::of(font, None)).iter().map(|r| r.label().to_string()).collect() } else { Vec::new() };
    diagnostic_json(&font.features, id, d, position, &labels)
}

fn jump_to_error(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.jumpToError", raw)?;
    let (state, current) = state_of(s, &p)?;
    if !current {
        return Err(p.bad("the font changed since the last compile: compile again to find the errors"));
    }
    let font = s.font()?;
    let Some(entry) = entry_param(&p, &font.features, true)? else { return Err(p.bad("`kind` is required")) };
    let in_entry = |d: &EntryDiagnostic| d.place.as_ref().is_some_and(|place| place.entry == entry);
    let id = match p.get("error") {
        Some(_) => {
            let id = error_param(&p, &state)?;
            if !state.diagnostics.get(id).is_some_and(in_entry) {
                return Err(p.bad(format!("error {id} is not in this {}", kind_name(entry.kind))));
            }
            id
        }
        None => state
            .diagnostics
            .iter()
            .position(|d| in_entry(d) && d.diagnostic.is_error())
            .or_else(|| state.diagnostics.iter().position(in_entry))
            .unwrap_or(usize::MAX),
    };
    let base_error = state.diagnostics.get(id).is_some_and(|d| d.diagnostic.is_error());
    if p.get("error").is_none() && !base_error {
        // An error only some other target has comes before a warning of this one.
        let check = s.target_check();
        let found = check.as_deref().and_then(|check| {
            let mine = || check.found.iter().filter(|f| in_entry(&f.found));
            let found = mine().find(|f| f.found.diagnostic.is_error()).or_else(|| mine().next().filter(|_| id == usize::MAX))?;
            targets_json(&font.features, check, std::iter::once(found)).pop()
        });
        match found {
            Some(found) => return Ok(found),
            None if id == usize::MAX => return Err(p.bad(format!("the last compile found nothing in this {}", kind_name(entry.kind)))),
            None => {}
        }
    }
    Ok(one_json(font, &state, id, current))
}

/// The message about an included file with its place there, for `out` with the place added.
fn in_file(out: &Value, d: &EntryDiagnostic) -> Option<String> {
    let severity = if d.diagnostic.is_error() { "Error" } else { "Warning" };
    let (file, line, column) = (out.get("file")?.as_str()?, out.get("line")?.as_u64()?, out.get("column")?.as_u64()?);
    let glyph = d.diagnostic.glyph.as_ref().map(|name| format!(" (`{name}`)")).unwrap_or_default();
    Some(format!("{severity} in {file}, line {line}, column {column}: {}{glyph}", d.message()))
}

/// The message with its place and the line of code marked under it.
fn details(font: &Font, d: &EntryDiagnostic, position: Option<(usize, usize)>) -> String {
    let severity = if d.diagnostic.is_error() { "Error" } else { "Warning" };
    let Some(place) = &d.place else {
        return match d.diagnostic.file.as_str() {
            "" => format!("{severity}: {}", d.message()),
            file => format!("{severity} in {file}: {}", d.message()),
        };
    };
    let Some(snippet) = snippet_of(&font.features, place.entry) else { return format!("{severity}: {}", d.message()) };
    let what = match place.entry.kind {
        EntryKind::Prefix => format!("prefix `{}`", snippet.name),
        EntryKind::Class => format!("class @{}", snippet.name),
        EntryKind::Feature => format!("feature `{}`", snippet.name),
    };
    // Without a position the code changed since the compile, so the place no longer fits it.
    let Some((line, column)) = position else { return format!("{severity} in {what}: {}", d.message()) };
    let mut text = format!("{severity} in {what}, line {line}, column {column}: {}", d.message());
    let code = snippet.code.as_str();
    let start = place.range.start.min(code.len());
    let line_start = code.get(..start).and_then(|b| b.rfind('\n')).map_or(0, |i| i + 1);
    let line_end = code.get(start..).and_then(|a| a.find('\n')).map_or(code.len(), |i| start + i);
    if let Some(quoted) = code.get(line_start..line_end) {
        let shown: String = quoted.chars().take(MAX_QUOTED_CHARS).collect();
        let lead = column.saturating_sub(1).min(MAX_QUOTED_CHARS);
        let width = code.get(start..place.range.end.min(line_end).max(start)).map_or(1, |s| s.chars().count().max(1));
        let width = width.min(MAX_QUOTED_CHARS.saturating_sub(lead).max(1));
        text.push_str(&format!("\n\n{shown}\n{}{}", " ".repeat(lead), "^".repeat(width)));
    }
    text
}

fn show_error_details(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.showErrorDetails", raw)?;
    let (state, current) = state_of(s, &p)?;
    let id = error_param(&p, &state)?;
    let font = s.font()?;
    let d = state.diagnostics.get(id).ok_or_else(|| p.bad(format!("the last compile has no error {id}")))?;
    if let Some(entry) = entry_param(&p, &font.features, false)?
        && d.place.as_ref().map(|place| place.entry) != Some(entry)
    {
        return Err(p.bad(format!("error {id} is not in this {}", kind_name(entry.kind))));
    }
    let mut out = one_json(font, &state, id, current);
    let position = if current { diagnostic_positions(&font.features, &state, Some(std::slice::from_ref(&id))).get(&id).copied() } else { None };
    let text = details(font, d, position);
    crate::include_files::add_places(s, &state, current, std::slice::from_mut(&mut out));
    let text = in_file(&out, d).unwrap_or(text);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("details".into(), Value::String(text));
        obj.insert("current".into(), Value::Bool(current));
    }
    Ok(out)
}

fn apply_fix(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.applyFix", raw)?;
    let (state, current) = state_of(s, &p)?;
    let id = error_param(&p, &state)?;
    if !current {
        return Err(p.bad("the font changed since the last compile: compile again before fixing"));
    }
    let which = p.opt_int("fix", 0, MAX_FIXES as i64)?.unwrap_or(0) as usize;
    let font = s.font()?;
    let d = state.diagnostics.get(id).ok_or_else(|| p.bad(format!("the last compile has no error {id}")))?;
    let mut offered = remedies(font, d, &Names::of(font, None));
    if offered.is_empty() {
        return Err(p.bad(format!("error {id} has no fix")));
    }
    if which >= offered.len() {
        return Err(p.bad(format!(
            "error {id} has {} {fixes}; there is no fix {which}",
            offered.len(),
            fixes = glyphcraft_model::noun(offered.len(), "fix", "fixes")
        )));
    }
    let remedy = offered.swap_remove(which);
    let label = remedy.label().to_string();
    match remedy {
        Remedy::Code(entry, fix) => {
            let snippet = snippet_of(&font.features, entry).ok_or_else(|| p.bad("the entry is gone"))?;
            if snippet.automatic {
                return Err(p.bad(format!(
                    "the {} `{}` is generated automatically: turn off Generate Feature Automatically to edit its code",
                    kind_name(entry.kind),
                    snippet.name
                )));
            }
            let code = fix.apply(&snippet.code).ok_or_else(|| p.bad("the fix no longer fits the code"))?;
            if code.len() > MAX_ENTRY_BYTES {
                return Err(p.bad(format!("the fixed code would be longer than the {MAX_ENTRY_BYTES} bytes one entry may hold")));
            }
            let new_code = code.clone();
            let command = p.command();
            s.edit("Fix Feature Code", |font| {
                let target = group_mut(Arc::make_mut(&mut font.features), entry.kind)
                    .get_mut(entry.index)
                    .ok_or_else(|| EngineError::BadParams { command: command.into(), message: "the entry is gone".into() })?;
                target.code = new_code;
                Ok(())
            })?;
            Ok(json!({ "label": label, "entry": entry_json(&s.font()?.features, entry), "code": code }))
        }
        Remedy::MoveClass { from, to, .. } => {
            let count = font.features.classes.len();
            if from >= count || to >= count || to > from {
                return Err(p.bad("the fix no longer fits the classes"));
            }
            let command = p.command();
            s.edit("Fix Feature Code", |font| {
                let classes = &mut Arc::make_mut(&mut font.features).classes;
                if from >= classes.len() || to > from {
                    return Err(EngineError::BadParams { command: command.into(), message: "the fix no longer fits the classes".into() });
                }
                let moved = classes.remove(from);
                classes.insert(to, moved);
                Ok(())
            })?;
            Ok(json!({ "label": label, "entry": entry_json(&s.font()?.features, EntryRef { kind: EntryKind::Class, index: to }) }))
        }
    }
}

// ── Editor queries ──────────────────────────────────────────────────────────────────────────────

fn completion_kind(kind: CompletionKind) -> &'static str {
    match kind {
        CompletionKind::Glyph => "glyph",
        CompletionKind::Class => "class",
        CompletionKind::Lookup => "lookup",
        CompletionKind::Keyword => "keyword",
        CompletionKind::Tag => "tag",
        CompletionKind::Number => "number",
    }
}

fn complete(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.complete", raw)?;
    let font = s.font()?;
    let Some(entry) = entry_param(&p, &font.features, true)? else { return Err(p.bad("`kind` is required")) };
    let stored = snippet_of(&font.features, entry).map(|e| e.code.as_str()).unwrap_or("");
    let code = p.opt_str("code")?.unwrap_or(stored);
    if code.len() > MAX_ENTRY_BYTES {
        return Err(p.bad(format!("the code has {} bytes, more than the {MAX_ENTRY_BYTES} one entry may hold", code.len())));
    }
    let position = p.opt_int("position", 0, MAX_ENTRY_BYTES as i64)?.ok_or_else(|| p.bad("`position` is required"))? as usize;
    if code.get(..position).is_none() {
        return Err(p.bad(format!(
            "`position` {position} is not a character boundary of the code ({} {bytes})",
            code.len(),
            bytes = glyphcraft_model::noun(code.len(), "byte", "bytes")
        )));
    }
    let names = Names::of(font, Some((entry, code)));
    let completions: Vec<Value> = edit::complete(code, position, &names.completion())
        .into_iter()
        .map(|c| json!({ "label": c.label, "kind": completion_kind(c.kind), "replace": [c.replace.start, c.replace.end] }))
        .collect();
    Ok(json!({ "completions": completions }))
}

/// Adds the members of class entry `name` to `out`, following classes it names.
/// Where a class the name previews resolve is defined.
enum ClassSource<'a> {
    /// A class entry.
    Entry(&'a Snippet),
    /// `@Name = body;` in the code of a prefix or feature entry.
    Code(&'a str),
    /// `markClass` statements: each one's glyphs and anchor.
    Mark(&'a [(String, String)]),
}

/// The classes the name previews resolve, by name: the enabled class entries (the first where
/// names repeat), then the classes the code of prefix and feature entries defines, then its mark
/// classes, and last the disabled class entries, which compile to nothing but can be looked at.
fn class_sources<'a>(features: &'a Features, bodies: &'a Bodies) -> HashMap<&'a str, ClassSource<'a>> {
    let mut out: HashMap<&str, ClassSource<'_>> = HashMap::new();
    for c in features.classes.iter().filter(|c| !c.disabled) {
        out.entry(c.name.as_str()).or_insert(ClassSource::Entry(c));
    }
    for (name, body) in &bodies.classes {
        out.entry(name.as_str()).or_insert(ClassSource::Code(body.as_str()));
    }
    for (name, statements) in &bodies.mark_classes {
        out.entry(name.as_str()).or_insert(ClassSource::Mark(statements.as_slice()));
    }
    for c in &features.classes {
        out.entry(c.name.as_str()).or_insert(ClassSource::Entry(c));
    }
    out
}

/// The bodies of the classes, mark classes and lookups that the code of the enabled prefix and
/// feature entries defines, reading at most [`MAX_NAME_SCAN_BYTES`] of code.
fn code_bodies(features: &Features) -> Bodies {
    let mut out = Bodies::default();
    let mut budget = MAX_NAME_SCAN_BYTES;
    for e in features.prefixes.iter().chain(&features.features).filter(|e| !e.disabled) {
        if e.code.is_empty() || e.code.len() > budget {
            continue;
        }
        budget -= e.code.len();
        edit::bodies(&e.code, &mut out);
    }
    out
}

struct ClassWalk<'a> {
    classes: &'a HashMap<&'a str, ClassSource<'a>>,
    values: &'a dyn TargetValues,
    glyphs: &'a HashSet<&'a str>,
    seen_classes: HashSet<String>,
    seen_glyphs: HashSet<String>,
    out: Vec<String>,
    unknown: Vec<String>,
    /// The `markClass` statements walked: their glyphs and anchor.
    anchors: Vec<Value>,
}

impl ClassWalk<'_> {
    fn walk(&mut self, name: &str, depth: usize) {
        if depth > MAX_CLASS_DEPTH || !self.seen_classes.insert(name.to_string()) {
            return;
        }
        let classes = self.classes;
        let Some(source) = classes.get(name) else {
            if self.unknown.len() < MAX_UNKNOWN {
                self.unknown.push(format!("@{name}"));
            }
            return;
        };
        let code = match source {
            ClassSource::Entry(entry) => entry.code.as_str(),
            ClassSource::Code(body) => *body,
            ClassSource::Mark(statements) => {
                for (glyphs, anchor) in statements.iter() {
                    let before = self.out.len();
                    self.words(glyphs, depth);
                    if self.anchors.len() < MAX_UNKNOWN {
                        let members = self.out.get(before..).map(<[String]>::to_vec).unwrap_or_default();
                        self.anchors.push(json!({ "glyphs": members, "anchor": anchor }));
                    }
                }
                return;
            }
        };
        let expanded = tokens::expand(code, self.values, EntryKind::Class).map(|(text, _)| text).unwrap_or_else(|_| code.to_string());
        self.words(&expanded, depth);
    }

    /// The glyphs and classes of `text`, a class's code with its tokens expanded.
    fn words(&mut self, text: &str, depth: usize) {
        for word in text.split(|c: char| c.is_whitespace() || c == '[' || c == ']') {
            if word.is_empty() || word.starts_with('#') {
                continue;
            }
            if let Some(class) = word.strip_prefix('@') {
                self.walk(class, depth + 1);
            } else {
                let glyph = word.strip_prefix('\\').unwrap_or(word);
                if self.glyphs.contains(glyph) {
                    if self.out.len() < MAX_GLYPHS && self.seen_glyphs.insert(glyph.to_string()) {
                        self.out.push(glyph.to_string());
                    }
                } else if self.unknown.len() < MAX_UNKNOWN {
                    self.unknown.push(glyph.to_string());
                }
            }
        }
    }
}

fn preview_name(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.previewName", raw)?;
    let name = p.str("name")?.trim();
    let data = s.glyph_data()?;
    let font = s.font()?;
    let bodies = code_bodies(&font.features);
    let classes = class_sources(&font.features, &bodies);
    let is_class = |n: &str| classes.contains_key(n);
    let class = match name.strip_prefix('@') {
        Some(rest) => Some(rest),
        None if font.glyphs.get(name).is_none() && is_class(name) => Some(name),
        None => None,
    };
    let Some(class) = class else {
        let glyph = name.strip_prefix('\\').unwrap_or(name);
        if let Some(g) = font.glyphs.get(glyph) {
            let unicodes: Vec<String> = g.unicodes.iter().map(|u| format!("{u:04X}")).collect();
            return Ok(json!({ "kind": "glyph", "name": g.name, "unicodes": unicodes, "export": g.export }));
        }
        let (rules, more) =
            bodies.lookups.get(name).ok_or_else(|| p.bad(format!("the font has no glyph or class `{name}`, and the code no such lookup")))?;
        return Ok(json!({ "kind": "lookup", "name": name, "rules": rules, "more": more }));
    };
    if !is_class(class) {
        return Err(p.bad(format!("the font has no class `@{class}`")));
    }
    let master = master_id(&p, font, p.opt_str("master")?)?;
    let values = glyphcraft_compile::token_values(font, &data, &master).map_err(|e| feature_error(&p, e))?;
    let glyphs: HashSet<&str> = font.glyphs.as_arcs().iter().map(|g| g.name.as_str()).collect();
    let mut walk = ClassWalk {
        classes: &classes,
        values: &values,
        glyphs: &glyphs,
        seen_classes: HashSet::new(),
        seen_glyphs: HashSet::new(),
        out: Vec::new(),
        unknown: Vec::new(),
        anchors: Vec::new(),
    };
    walk.walk(class, 0);
    let mut reply = json!({ "kind": "class", "name": class, "glyphs": walk.out, "unknown": walk.unknown });
    if !walk.anchors.is_empty()
        && let Some(object) = reply.as_object_mut()
    {
        object.insert("anchors".into(), Value::Array(walk.anchors));
    }
    Ok(reply)
}
