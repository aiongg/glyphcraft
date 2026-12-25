//! `export.resultRows`: the rows of the Export Results list, read from an export's reply or from its error's data:
//! the errors, the fonts and glyphs it skipped, its warnings (each once) and the files it wrote, in that order, each
//! with what it is about when that can be shown (a glyph of an open document, a feature code entry at a line and
//! column, a file). Also the counts the status line gives.
//!
//! The reply is untrusted: lists are read up to [`MAX_LIST_ENTRIES`], nested documents and profiles to
//! [`MAX_REPLY_DEPTH`], at most [`MAX_ROWS`] rows are listed and each text is cut to [`MAX_ROW_TEXT`] characters.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::*;
use crate::DocState;
use crate::params::Params;

/// Most rows listed.
pub const MAX_ROWS: usize = 5_000;
/// Longest subject or text of a row, in characters.
pub const MAX_ROW_TEXT: usize = 2_000;
/// Deepest nesting of a reply's documents and profiles.
pub const MAX_REPLY_DEPTH: usize = 4;
/// Most entries read from one list of a reply.
pub const MAX_LIST_ENTRIES: usize = 100_000;
/// Longest file path a row shows, in bytes.
pub const MAX_PATH_BYTES: usize = 4_096;
/// Longest command id the query takes, in bytes.
const MAX_COMMAND_ID_BYTES: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "export.resultRows",
        "List Export Results",
        [],
        None,
        "{reply: value (what an export returned, or its error's data), command?: id (the export that ran; project.export reads glyphs from its own file, so its rows show no glyphs)} the rows of the Export Results list: errors, skipped fonts and glyphs, warnings (each subject and message once) and written files, in that order, at most 5000, each text at most 2000 characters; a row's target is a glyph of an open document (the document the reply names by `documentId` or title, else the active one), a feature code entry, or a file. With `command`, also the status line. → {rows: [{group: \"error\" | \"skipped\" | \"warning\" | \"file\", subject, text, target?: {glyph, layer: id | null, document} | {feature: entry name, kind: \"prefix\" | \"class\" | \"feature\", index, line, column, document} | {file: path}}], counts: {written, skipped, warnings}, truncated: bool (rows were left out), notice?: {key, args, text}}",
        always,
        result_rows
    )]
}

fn result_rows(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("export.resultRows", v)?;
    let reply = p.get("reply").ok_or_else(|| p.bad("`reply` is required: what the export returned or its error's data"))?;
    let command = p.opt_str("command")?;
    if command.is_some_and(|c| c.len() > MAX_COMMAND_ID_BYTES) {
        return Err(p.bad(format!("`command` is longer than {MAX_COMMAND_ID_BYTES} bytes")));
    }
    // A project's font is read from its file: the active document is another font.
    let doc = if command == Some("project.export") { None } else { s.active().map(|d| d.id) };
    let mut reader = Reader { docs: s.documents(), rows: Vec::new(), warned: HashSet::new(), truncated: false };
    reader.reply(reply, doc, 0);
    let truncated = reader.truncated;
    let mut rows = reader.rows;
    rows.sort_by_key(|r| r.group);
    let listed = |group: Group| rows.iter().filter(|r| r.group == group).count();
    let written = reply.get("written").and_then(Value::as_u64).unwrap_or_else(|| u64::try_from(listed(Group::File)).unwrap_or(u64::MAX));
    let skipped = skipped_fonts(reply, 0);
    let warnings = listed(Group::Warning);
    let mut out = Map::new();
    out.insert("rows".into(), Value::Array(rows.iter().map(Row::to_json).collect()));
    out.insert("counts".into(), json!({"written": written, "skipped": skipped, "warnings": warnings}));
    out.insert("truncated".into(), json!(truncated));
    if let Some(command) = command {
        out.insert("notice".into(), status(command, written, skipped, warnings));
    }
    Ok(Value::Object(out))
}

/// `Export Static Fonts: wrote 3 files, 1 skipped, 2 warnings`.
fn status(command: &str, written: u64, skipped: usize, warnings: usize) -> Value {
    let label = find_command(command).map_or(command, |spec| spec.label);
    let mut text = format!("{label}: wrote {written} {}", if written == 1 { "file" } else { "files" });
    if skipped > 0 {
        text.push_str(&format!(", {skipped} skipped"));
    }
    if warnings > 0 {
        text.push_str(&format!(", {warnings} {warnings_word}", warnings_word = glyphcraft_model::noun(warnings, "warning", "warnings")));
    }
    json!({
        "key": "glyphcraftExportStatus.wrote",
        "args": {"command": label, "written": written, "skipped": skipped, "warnings": warnings},
        "text": text,
    })
}

/// The groups of the list, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Error,
    Skipped,
    Warning,
    File,
}

impl Group {
    fn id(self) -> &'static str {
        match self {
            Group::Error => "error",
            Group::Skipped => "skipped",
            Group::Warning => "warning",
            Group::File => "file",
        }
    }
}

struct Row {
    group: Group,
    /// The glyph, instance, entry or file the row is about; may be empty.
    subject: String,
    text: String,
    target: Option<Value>,
}

impl Row {
    fn to_json(&self) -> Value {
        let mut row = json!({"group": self.group.id(), "subject": self.subject, "text": self.text});
        if let (Some(target), Some(o)) = (&self.target, row.as_object_mut()) {
            o.insert("target".into(), target.clone());
        }
        row
    }
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_ROW_TEXT).collect()
}

fn items<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten().take(MAX_LIST_ENTRIES)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The feature code entry an error names: its kind, name and index.
fn entry_of(entry: &Value) -> Option<(&str, &str, u64)> {
    let kind = entry.get("kind")?.as_str().filter(|k| ["prefix", "class", "feature"].contains(k))?;
    Some((kind, entry.get("name")?.as_str()?, entry.get("index")?.as_u64()?))
}

/// Reads rows out of a reply or an error's data.
struct Reader<'a> {
    docs: &'a [DocState],
    rows: Vec<Row>,
    /// The warnings listed, each once.
    warned: HashSet<String>,
    truncated: bool,
}

impl Reader<'_> {
    fn full(&self) -> bool {
        self.rows.len() >= MAX_ROWS
    }

    fn push(&mut self, group: Group, subject: &str, text: &str, target: Option<Value>) {
        if self.full() {
            self.truncated = true;
            return;
        }
        self.rows.push(Row { group, subject: cut(subject), text: cut(text), target });
    }

    /// The document `v` names by its id, or by the title under `key`; else `doc`.
    fn document(&self, v: &Value, key: &str, doc: Option<u64>) -> Option<u64> {
        match (v.get("documentId").and_then(Value::as_u64), v.get(key).and_then(Value::as_str)) {
            (Some(id), _) => self.docs.iter().find(|d| d.id == id).map(|d| d.id),
            // A title two fonts have tells neither.
            (None, Some(title)) => {
                let mut titled = self.docs.iter().filter(|d| d.title == title);
                titled.next().filter(|_| titled.next().is_none()).map(|d| d.id)
            }
            (None, None) => doc,
        }
    }

    /// The glyph `name` of `doc`, when the document has it; `layer` only when the glyph has that layer.
    fn glyph(&self, doc: Option<u64>, name: &str, layer: Option<&str>) -> Option<Value> {
        let doc = doc?;
        let font = &self.docs.iter().find(|d| d.id == doc)?.font;
        let glyph = font.glyph(name)?;
        let layer = layer.filter(|l| glyph.layers.iter().any(|known| known.id.as_str() == *l));
        Some(json!({"glyph": name, "layer": layer, "document": doc}))
    }

    /// The glyph a compiler message names (glyph `NAME` …).
    fn named_glyph(&self, doc: Option<u64>, message: &str) -> Option<Value> {
        let (_, rest) = message.split_once("glyph `")?;
        let (name, _) = rest.split_once('`')?;
        self.glyph(doc, name, None)
    }

    fn error(&mut self, v: &Value, doc: Option<u64>) {
        if self.full() {
            self.truncated = true;
            return;
        }
        let doc = self.document(v, "document", doc);
        let message = text(v, "message");
        let entry = v.get("entry").filter(|e| !e.is_null());
        let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(1);
        let target = match (entry.and_then(entry_of), doc) {
            (Some((kind, name, index)), Some(doc)) => Some(json!({
                "feature": cut(name),
                "kind": kind,
                "index": index,
                "line": number("line"),
                "column": number("column"),
                "document": doc,
            })),
            _ => match v.get("glyph").and_then(Value::as_str) {
                Some(glyph) => self.glyph(doc, glyph, v.get("layer").and_then(Value::as_str)),
                None => self.named_glyph(doc, message),
            },
        };
        let subject = match (entry, v.get("glyph").and_then(Value::as_str)) {
            (Some(entry), _) => text(entry, "name").to_string(),
            (None, Some(glyph)) => glyph.to_string(),
            (None, None) => cut(&items(v, "instances").filter_map(Value::as_str).take(MAX_ROWS).collect::<Vec<_>>().join(", ")),
        };
        self.push(Group::Error, &subject, message, target);
    }

    fn warning(&mut self, subject: &str, message: &str, doc: Option<u64>) {
        let (subject, message) = (cut(subject), cut(message));
        let key = format!("{subject}\n{message}");
        if self.warned.contains(&key) {
            return;
        }
        if self.full() {
            self.truncated = true;
            return;
        }
        self.warned.insert(key);
        let target = self.named_glyph(doc, &message);
        self.push(Group::Warning, &subject, &message, target);
    }

    fn file(&mut self, v: &Value) {
        let Some(path) = v.get("path").and_then(Value::as_str).filter(|p| !p.is_empty() && p.len() <= MAX_PATH_BYTES) else { return };
        let as_path = Path::new(path);
        let name = as_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = as_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        self.push(Group::File, &name, &folder, Some(json!({"file": path})));
    }

    /// A reply, or one document or profile of it.
    fn reply(&mut self, v: &Value, doc: Option<u64>, depth: usize) {
        if depth > MAX_REPLY_DEPTH {
            return;
        }
        let doc = self.document(v, "title", doc);
        for e in items(v, "errors") {
            self.error(e, doc);
        }
        for skipped in items(v, "skipped") {
            self.push(Group::Skipped, text(skipped, "instance"), text(skipped, "reason"), None);
            for g in items(skipped, "glyphs") {
                let target = self.glyph(doc, text(g, "glyph"), g.get("layer").and_then(Value::as_str));
                self.push(Group::Skipped, text(g, "glyph"), text(g, "message"), target);
            }
        }
        for font in items(v, "fonts") {
            let name = font.get("instance").or_else(|| font.get("setting")).and_then(Value::as_str).unwrap_or_default();
            for w in items(font, "warnings").filter_map(Value::as_str) {
                self.warning(name, w, doc);
            }
            for f in items(font, "files") {
                self.file(f);
            }
        }
        for w in items(v, "warnings").filter_map(Value::as_str) {
            self.warning("", w, doc);
        }
        for f in items(v, "files") {
            self.file(f);
        }
        if v.get("fonts").is_none() && v.get("files").is_none() {
            self.file(v);
        }
        for part in items(v, "documents").chain(items(v, "profiles")) {
            self.reply(part, doc, depth.saturating_add(1));
        }
    }
}

/// How many fonts a reply says were skipped, its documents and profiles included.
fn skipped_fonts(v: &Value, depth: usize) -> usize {
    if depth > MAX_REPLY_DEPTH {
        return 0;
    }
    let here = items(v, "skipped").count();
    items(v, "documents").chain(items(v, "profiles")).map(|part| skipped_fonts(part, depth.saturating_add(1))).fold(here, usize::saturating_add)
}
