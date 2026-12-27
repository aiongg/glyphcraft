//! What a person is asked before a file command, what a document opened with, and which open
//! documents' files changed (`roundtrip.lossReport`, `ttc.open`, `file.openReport`,
//! `io.watchSourceOnDisk`), as queries, so that a host can ask what the window asks.
//!
//! A question's answers carry the parameters of the command asked about, with the answer added.
//! The host asks again with them until no question is left, then runs the command with them.

pub use glyphcraft_engine_base::cmd::file_questions::*;

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::*;
use crate::file_access::{self};
use crate::params::Params;

/// Most members of a collection the question lists.
pub const MAX_MEMBERS: usize = 2_000;

/// The commands a person is asked questions before.
const ASKED: [&str; 4] = ["file.open", "file.save", "file.saveAs", "file.exportUfo"];

/// Records that `doc` was saved.
pub(super) fn report_saved(doc: &mut crate::DocState) {
    if let Some((warnings, reader)) = doc.ext::<OpenWarnings>().map(|w| (w.warnings.clone(), w.reader.clone())) {
        doc.set_ext(OpenWarnings { warnings, reader, saved: true });
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.questions",
            "Questions Before a File Command",
            [],
            None,
            "{command: \"file.open\"|\"file.save\"|\"file.saveAs\"|\"file.exportUfo\", params?: object} what a person is asked before the command runs with params; a request that runs the command itself is not asked. includedFiles (file.save and file.saveAs, before the others): feature files the font includes were changed here and not written, or go along into another folder where a different file has their place; `includes` names them, with conflict for one that changed on disk too and taken for one whose place is taken, which the answer Write replaces, and elsewhere for one the font does not read from where it is now, which is named by its whole path; asked unless includedFiles is given. changedOnDisk (file.save and file.saveAs): the file to be written is the document's own and changed since it was read, asked unless force is true or \"changed\". losses (file.save, file.saveAs, file.exportUfo): the format cannot hold part of the document that its file does not already leave out (the fresh entries of file.lossReport), asked unless strict is given; a UFO format with smart components also offers to draw them as outlines or keep them. newerVersion (file.save and file.saveAs to a .glyphcraft file): the document came from a file of a newer format version, and `keys` of its keys that this version does not know would be left out, asked until an answer sets dropNewer or a save has left them out. collection (file.open): the file is a font collection of several fonts, one answer per member (at most 2000), asked unless face or faces is given; to open several, run each chosen answer. A command that would have nothing to write yet (a Save of a document without a file it can write, or whose file was moved or deleted) asks nothing (file.pickerRequest asks for one), and neither does a save the format refuses whatever one answers (several masters into one UFO). Each answer has the params to run the command with, null to run nothing; ask again with them until no question is left → {command, questions: [{kind: \"includedFiles\"|\"changedOnDisk\"|\"newerVersion\"|\"losses\"|\"collection\", document?, title?, path?, version?, keys?, includes?, file?, format?, losses?, smartComponents?, members?, answers: [{id, label, params}]}]}",
            always,
            questions
        ),
        cmd!(
            query "document.openReport",
            "Document Open Warnings",
            [],
            None,
            "{document?: number} what the document (a session id; default the active one) opened with: the warnings of file.open or file.openRecovered (at most 5000, each at most 2000 characters; none for a document made otherwise), what a finished font lacks that a source has (notInFile; empty for a source and once saved as one), whether it is view-only, and obsolete once a save has written a file the warnings are not about → {document, title, warnings: [text], notInFile: [text], viewOnly, obsolete}",
            has_doc,
            open_report
        ),
        cmd!(
            query "file.changedOnDisk",
            "Files Changed on Disk",
            [],
            None,
            "{} the open documents whose files changed since they were last read or written here, told by file count, size and modification time, without reading a file; file.reviewExternalChanges says what changed. index is the position among the open documents → {documents: [{document, index, title, path, modified}]}",
            always,
            changed
        ),
    ]
}

/// What a finished font never holds, or this one lacks, that a source has; empty for a source.
fn not_in_file(font: &glyphcraft_model::Font) -> Vec<&'static str> {
    use glyphcraft_model::{Shape, SourceFormat};
    if font.source.format != SourceFormat::Binary {
        return Vec::new();
    }
    let mut out =
        vec!["A finished font holds no guides, notes or sidebearing links. Its features come in as code and are no longer made automatically."];
    let layers = || font.glyphs.iter().flat_map(|g| g.layers.iter());
    if !layers().any(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_)))) {
        out.push("No letter has components: accented letters are plain shapes.");
    }
    if layers().all(|l| l.anchors.is_empty()) {
        out.push("No letter has anchors.");
    }
    out
}

fn open_report(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("document.openReport", p)?;
    let doc = match p.opt_int("document", 0, i64::MAX)? {
        None => s.doc()?,
        Some(id) => s
            .documents()
            .iter()
            .find(|d| i64::try_from(d.id).ok() == Some(id))
            .ok_or_else(|| p.bad(format!("`document`: no open document has the id {id}")))?,
    };
    let kept = doc.ext::<OpenWarnings>();
    let warnings: Vec<&str> = match kept {
        // One sentence, however many there are of somebody else's, and also when there are none.
        Some(kept) if !kept.reader.tells_here() => vec![file_access::TO_THE_PERSON],
        Some(kept) => kept.warnings.iter().map(String::as_str).collect(),
        None => Vec::new(),
    };
    Ok(json!({
        "document": doc.id,
        "title": doc.title,
        "warnings": warnings,
        "notInFile": if kept.is_some_and(|k| k.saved) { Vec::new() } else { not_in_file(&doc.font) },
        "viewOnly": doc.view_only(),
        "obsolete": kept.is_some_and(|k| k.saved),
    }))
}

fn changed(s: &mut Session, p: &Value) -> Result<Value> {
    Params::new("file.changedOnDisk", p)?;
    let documents: Vec<Value> = super::external_changes::changed_on_disk(s)
        .into_iter()
        .filter(|c| s.documents().get(c.index).is_some_and(crate::DocState::tells_of_files))
        .map(|c| {
            let path = s.documents().get(c.index).and_then(|d| d.path.as_ref()).map(|p| p.to_string_lossy().into_owned());
            json!({ "document": c.doc, "index": c.index, "title": c.title, "path": path, "modified": c.modified })
        })
        .collect();
    Ok(json!({ "documents": documents }))
}

fn questions(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.questions", v)?;
    let command = p.str("command")?;
    if !ASKED.contains(&command) {
        return Err(p.bad(format!("`command` must be one of {}", ASKED.join(", "))));
    }
    let given = match p.get("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(p.bad("`params` must be an object")),
    };
    // The paths are inside `params`, which the check before the command does not see: they are
    // checked here as the command asked about declares them.
    let mut checked = Value::Object(given.clone());
    if let Some(roots) = crate::file_access::current() {
        let spec = super::registry::lookup(command)?;
        checked = crate::file_access::command::check_files(s, command, spec.files, &checked, &roots).map_err(|e| p.bad(e))?;
    }
    let found: Vec<Value> = match command {
        "file.open" => collection(s, &given, &checked)?.into_iter().collect(),
        _ => saving(s, command, &given, &checked)?,
    };
    Ok(json!({ "command": command, "questions": found }))
}

/// A parameter that is there and not null.
fn set<'a>(params: &'a Value, key: &str) -> Option<&'a Value> {
    params.get(key).filter(|v| !v.is_null())
}

fn answer(id: &str, label: &str, params: Map<String, Value>) -> Value {
    json!({ "id": id, "label": label, "params": params })
}

fn cancel() -> Value {
    json!({ "id": "cancel", "label": "Cancel", "params": null })
}

/// `map` with `key` set to `value`.
fn with(map: &Map<String, Value>, key: &str, value: Value) -> Map<String, Value> {
    let mut out = map.clone();
    out.insert(key.into(), value);
    out
}

/// Which members of a collection to open.
fn collection(s: &mut Session, given: &Map<String, Value>, checked: &Value) -> Result<Option<Value>> {
    if set(checked, "face").is_some() || set(checked, "faces").is_some() {
        return Ok(None);
    }
    let Some(path) = set(checked, "path").and_then(Value::as_str) else { return Ok(None) };
    if !super::collection::is_collection_file(Path::new(path)) {
        return Ok(None);
    }
    // A collection that cannot be listed goes to `file.open`, which says why it cannot be opened.
    let Ok(reply) = s.query("collection.list", &json!({ "file": path })) else { return Ok(None) };
    let listed = reply.get("members").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut members = Vec::new();
    let mut answers = Vec::new();
    for m in listed.iter().take(MAX_MEMBERS) {
        let Some(index) = m.get("index").and_then(Value::as_u64) else { continue };
        let text = |key: &str| m.get(key).and_then(Value::as_str).unwrap_or_default();
        let (family, style, postscript) = (text("family"), text("style"), text("postscriptName"));
        let label = match (family.is_empty(), postscript.is_empty()) {
            (false, _) => format!("{family} {style}").trim_end().to_string(),
            (true, false) => postscript.to_string(),
            (true, true) => format!("#{index}"),
        };
        answers.push(answer(&format!("face:{index}"), &label, with(given, "face", json!(index))));
        members.push(json!({ "index": index, "family": family, "style": style, "postscriptName": postscript, "glyphs": m.get("glyphs") }));
    }
    if members.len() < 2 {
        return Ok(None);
    }
    answers.push(cancel());
    let file = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Some(json!({ "kind": "collection", "file": file, "members": members, "answers": answers })))
}

/// The format `command` writes `doc` in, with the parameters `p` and the file `path` they name; `None` while it has no
/// file to write.
fn format_of(doc: &crate::DocState, command: &str, p: &Params, path: Option<&Path>) -> Result<Option<crate::io::SaveFormat>> {
    use crate::io::SaveFormat;
    Ok(match command {
        "file.exportUfo" => Some(SaveFormat::Ufo),
        "file.saveAs" => match p.opt_str("format")? {
            Some(f) => Some(SaveFormat::parse(f).ok_or_else(|| p.bad(format!("`format`: unknown format `{f}`")))?),
            None => path.and_then(SaveFormat::of_path),
        },
        _ => match path {
            Some(path) => super::file::named_format(doc, path),
            None => doc.path.as_ref().and_then(|_| SaveFormat::of_source(doc.file_format())),
        },
    })
}

/// Whether `command`, `file.save` or `file.saveAs`, refuses the active document whatever a person answers: its format
/// cannot hold the font. Then there is nothing to ask, and the command says why.
pub fn save_refused(s: &Session, command: &str, params: &Value) -> bool {
    let (Ok(doc), Ok(p)) = (s.doc(), Params::new("file.questions", params)) else { return false };
    let path = set(params, "path").and_then(Value::as_str).map(Path::new);
    format_of(doc, command, &p, path).is_ok_and(|format| format.is_some_and(|f| f.check_font(&doc.font).is_err()))
}

/// The questions before a Save, Save As or UFO export of the active document.
fn saving(s: &mut Session, command: &str, given: &Map<String, Value>, checked: &Value) -> Result<Vec<Value>> {
    use crate::io::SaveFormat;
    let p = Params::new("file.questions", checked)?;
    let doc = s.doc()?;
    let (id, title) = (doc.id, doc.title.clone());
    // `file.save` refuses another document than the active one.
    if command == "file.save"
        && let Some(named) = set(checked, "document")
        && named.as_u64() != Some(id)
    {
        return Err(p.bad(format!("`document` is not the active document ({title})")));
    }
    let export = command == "file.exportUfo";
    // The command takes the document's own file by any name for it.
    let path = set(checked, "path").and_then(Value::as_str).map(|path| super::file::own_spelling(s, PathBuf::from(path)));
    let Some(format) = format_of(doc, command, &p, path.as_deref())? else { return Ok(Vec::new()) };
    if !export && format.check_font(&doc.font).is_err() {
        return Ok(Vec::new());
    }
    // The save asks for a place first.
    let forced = matches!(set(checked, "force"), Some(Value::Bool(true))) || set(checked, "force").and_then(Value::as_str) == Some("changed");
    if command == "file.save" && path.is_none() && !forced && doc.file_is_gone() {
        return Ok(Vec::new());
    }
    let mut base = given.clone();
    if command == "file.save" {
        base.insert("document".into(), json!(id));
    }
    let mut out = Vec::new();
    let includes = if export || set(checked, "includedFiles").is_some() { Vec::new() } else { crate::include_files::waiting(s, checked)? };
    if !includes.is_empty() {
        let listed: Vec<Value> = includes.iter().map(crate::include_files::Waiting::json).collect();
        out.push(json!({
            "kind": "includedFiles", "document": id, "title": title, "includes": listed,
            "answers": [
                answer("write", "Write", crate::include_files::write_with(&base, &includes)),
                answer("fontOnly", "Font Only", with(&base, "includedFiles", json!("leave"))),
                cancel(),
            ],
        }));
    }
    let target = match command {
        "file.save" => path.or_else(|| doc.path.clone()),
        "file.saveAs" => path,
        _ => None,
    };
    if let Some(target) = &target
        && !forced
        && super::file::changed_since_read(doc, target)
    {
        out.push(json!({
            "kind": "changedOnDisk", "document": id, "title": title, "path": target.to_string_lossy(),
            "answers": [answer("replace", "Replace", with(&base, "force", json!("changed"))), cancel()],
        }));
    }
    // Refused without the answer, whatever `strict` says. The newer file itself is never written over.
    if format == SaveFormat::Native
        && target != doc.path
        && set(checked, "dropNewer") != Some(&Value::Bool(true))
        && let Some((_, keys, newer)) = super::file::newer_loss(doc)?
        && !newer.drop_accepted
    {
        out.push(json!({
            "kind": "newerVersion", "document": id, "title": title, "version": newer.version, "keys": keys,
            "answers": [answer("dropNewer", "Save Without Them", with(&base, "dropNewer", json!(true))), cancel()],
        }));
    }
    // The browser writes no files by path, so there is no report to ask about.
    if cfg!(target_arch = "wasm32") || set(checked, "strict").is_some() {
        return Ok(out);
    }
    let mut asked = Map::new();
    let keys: &[&str] = if export { &["productionNames", "decomposeSmartStuff"] } else { &["version", "smartComponents"] };
    for key in keys {
        if let Some(value) = set(checked, key) {
            asked.insert((*key).into(), value.clone());
        }
    }
    if export {
        asked.insert("exportUfo".into(), json!(true));
    } else {
        asked.insert("format".into(), json!(format.name()));
    }
    let report = s.query("file.lossReport", &Value::Object(asked))?;
    let Some(fresh) = report.get("fresh").and_then(Value::as_array).filter(|f| !f.is_empty()) else { return Ok(out) };
    let smart = if !export && format.is_ufo() { report.get("smartComponents").and_then(Value::as_u64).unwrap_or(0) } else { 0 };
    let proceed = with(&base, "strict", json!(false));
    let label = if export { "Export Anyway" } else { "Save Anyway" };
    let mut answers = vec![answer("proceed", label, proceed.clone())];
    if smart > 0 {
        if set(checked, "smartComponents").and_then(Value::as_str) == Some("outlines") {
            let params = with(&proceed, "smartComponents", json!("components"));
            answers.push(answer("components", "Save Anyway, Keeping Smart Components", params));
        } else {
            let params = with(&proceed, "smartComponents", json!("outlines"));
            answers.push(answer("outlines", "Save Anyway, Smart Components as Outlines", params));
        }
    }
    answers.push(cancel());
    out.push(json!({
        "kind": "losses", "document": id, "title": title, "format": format.name(), "losses": fresh,
        "smartComponents": smart, "answers": answers,
    }));
    Ok(out)
}
