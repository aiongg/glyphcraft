//! `export.resultRows`: the rows of the Export Results list, read from an export's reply or from its error's data:
//! the errors, the fonts and glyphs it skipped, its warnings (each once) and the files it wrote, in that order, each
//! with what it is about when that can be shown (a glyph of an open document, a feature code entry at a line and
//! column, a file). Also the counts the status line gives, and the same by file: which file was written or not, with
//! its own errors and warnings.
//!
//! The reply is untrusted: lists are read up to [`MAX_LIST_ENTRIES`], nested documents and profiles to
//! [`MAX_REPLY_DEPTH`], at most [`MAX_ROWS`] rows and files and [`MAX_FILE_MESSAGES`] messages of files are listed and
//! each text is cut to [`MAX_ROW_TEXT`] characters.

use std::collections::{HashMap, HashSet};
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
/// Most errors and warnings listed under the files, together.
pub const MAX_FILE_MESSAGES: usize = 20_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "export.resultRows",
        "List Export Results",
        [],
        None,
        "{reply: value (what an export returned, or its error's data), command?: id (the export that ran; project.export reads glyphs from its own file, so its rows show no glyphs)} the rows of the Export Results list: errors, skipped fonts and glyphs, warnings (each subject and message once) and written files, in that order, at most 5000, each text at most 2000 characters; a row's target is a glyph of an open document (the document the reply names by `documentId` or title, else the active one), a feature code entry, or a file. With `command`, also the status line. files lists the files of the export, those it did not write too, each with its own messages: at most 5000, and of a refused export those of the first 1000 fonts whose names can be made; an error that names no style belongs to every one of them, heldBack marks a file without an error that was not written because another one has one (an export with an error replaces no file), and general holds the warnings that name no file → {rows: [{group: \"error\" | \"skipped\" | \"warning\" | \"file\", subject, text, target?: {glyph, layer: id | null, document} | {feature: entry name, kind: \"prefix\" | \"class\" | \"feature\", index, line, column, document} | {file: path}}], counts: {written, skipped, warnings}, files: [{name, folder, path?, style, variable: bool, document?, written: bool, heldBack: bool, errors: [{text, target?}], warnings: [{text, target?}]}], general: [{text, target?}], truncated: bool (rows, files or messages were left out), notice?: {key, args, text}}",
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
    let mut reader = Reader {
        docs: s.documents(),
        rows: Vec::new(),
        warned: HashSet::new(),
        truncated: false,
        files: Vec::new(),
        title: None,
        general: Vec::new(),
        messages: 0,
    };
    reader.reply(reply, doc, 0);
    let files: Vec<Value> = reader.files.iter().map(ExportFile::to_json).collect();
    let general: Vec<Value> = reader.general.iter().map(Message::to_json).collect();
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
    out.insert("files".into(), Value::Array(files));
    out.insert("general".into(), Value::Array(general));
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

/// An error or a warning of a file.
#[derive(Clone)]
struct Message {
    text: String,
    target: Option<Value>,
}

impl Message {
    fn to_json(&self) -> Value {
        match &self.target {
            Some(target) => json!({ "text": self.text, "target": target }),
            None => json!({ "text": self.text }),
        }
    }
}

/// A file the export wrote, or would have written.
struct ExportFile {
    name: String,
    /// Empty while it is not known where the file would go.
    folder: String,
    path: Option<String>,
    /// The style, master or variable font setting it holds.
    style: String,
    variable: bool,
    document: Option<String>,
    written: bool,
    /// It has no error itself, and was not written because of another one's.
    held_back: bool,
    errors: Vec<Message>,
    warnings: Vec<Message>,
}

impl ExportFile {
    fn to_json(&self) -> Value {
        let list = |messages: &[Message]| messages.iter().map(Message::to_json).collect::<Vec<_>>();
        let mut out = json!({
            "name": self.name, "folder": self.folder, "style": self.style, "variable": self.variable, "written": self.written,
            "heldBack": self.held_back,
            "errors": list(&self.errors), "warnings": list(&self.warnings),
        });
        if let Some(out) = out.as_object_mut() {
            for (key, value) in [("path", &self.path), ("document", &self.document)] {
                if let Some(value) = value {
                    out.insert(key.into(), json!(value));
                }
            }
        }
        out
    }
}

/// The first [`MAX_ROW_TEXT`] characters of `text`.
fn head(text: &str) -> &str {
    text.char_indices().nth(MAX_ROW_TEXT).and_then(|(end, _)| text.get(..end)).unwrap_or(text)
}

fn cut(text: &str) -> String {
    head(text).to_string()
}

/// `all` without those whose text an earlier one has.
fn distinct(all: Vec<Message>) -> Vec<Message> {
    let mut seen = HashSet::new();
    all.into_iter().filter(|message| seen.insert(message.text.clone())).collect()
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

/// What became of a file of the export.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Written,
    /// Its font was left out, which is no fault.
    Skipped,
    /// Its font was left out for an error.
    Failed,
    /// The whole export was refused.
    Refused,
}

/// The document an entry of a reply is about. Two documents may have one title; their ids differ.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum DocKey<'a> {
    Id(u64),
    Title(&'a str),
    /// The entry names none.
    Any,
}

impl<'a> DocKey<'a> {
    /// The most exact one `v` states.
    fn of(v: &'a Value) -> Self {
        let title = || v.get("document").and_then(Value::as_str).map_or(DocKey::Any, DocKey::Title);
        v.get("documentId").and_then(Value::as_u64).map_or_else(title, DocKey::Id)
    }

    /// Each one under which an entry about the document of the planned font `v` may stand.
    fn all(v: &'a Value) -> [Self; 3] {
        [DocKey::of(v), v.get("document").and_then(Value::as_str).map_or(DocKey::Any, DocKey::Title), DocKey::Any]
    }
}

/// A font of a reply: its document, its style or setting, and whether it is a variable font.
type FontKey<'a> = (DocKey<'a>, &'a str, bool);

fn font_key<'a>(doc: DocKey<'a>, font: &'a Value) -> FontKey<'a> {
    (doc, style_of(font), text(font, "source") == "variable")
}

/// Each key under which a skipped font may name the planned font `v`.
fn font_keys(v: &Value) -> [FontKey<'_>; 3] {
    DocKey::all(v).map(|doc| font_key(doc, v))
}

/// The errors of a refused export by the document and the style they name (`None`: every style), each with its place among all;
/// of those with one text under a key, the first.
struct ErrorIndex<'a>(HashMap<(DocKey<'a>, Option<&'a str>), Vec<(usize, &'a Value)>>);

impl<'a> ErrorIndex<'a> {
    fn of(v: &'a Value) -> Self {
        let mut by: HashMap<(DocKey<'a>, Option<&'a str>), Vec<(usize, &'a Value)>> = HashMap::new();
        // The texts by number, so that a long one is compared once.
        let mut texts: HashMap<&str, usize> = HashMap::new();
        let mut seen = HashSet::new();
        for (at, error) in items(v, "errors").enumerate() {
            let next = texts.len();
            let number = *texts.entry(head(text(error, "message"))).or_insert(next);
            let doc = DocKey::of(error);
            let mut styles = items(error, "instances").filter_map(Value::as_str).map(Some).peekable();
            let every = styles.peek().is_none().then_some(None);
            for style in styles.chain(every) {
                if seen.insert((doc, style, number)) {
                    by.entry((doc, style)).or_default().push((at, error));
                }
            }
        }
        Self(by)
    }

    /// The errors about the font `planned`, in their order: at least the first `most` of them, where there are so many.
    fn concerning(&self, planned: &'a Value, most: usize) -> Vec<&'a Value> {
        let style = Some(style_of(planned));
        let lists = DocKey::all(planned).into_iter().flat_map(|doc| [(doc, None), (doc, style)]).filter_map(|key| self.0.get(&key));
        let mut found: Vec<(usize, &'a Value)> = lists.flat_map(|list| list.iter().take(most)).copied().collect();
        found.sort_unstable_by_key(|(at, _)| *at);
        found.dedup_by_key(|(at, _)| *at);
        found.into_iter().map(|(_, error)| error).collect()
    }
}

/// Reads rows out of a reply or an error's data.
struct Reader<'a> {
    docs: &'a [DocState],
    rows: Vec<Row>,
    /// The warnings listed, each once.
    warned: HashSet<String>,
    truncated: bool,
    files: Vec<ExportFile>,
    /// The title of the document whose files are read, where the reply gives it.
    title: Option<String>,
    /// The warnings that name no file.
    general: Vec<Message>,
    /// How many messages the files and `general` hold.
    messages: usize,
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

    /// What the error `v` is about, when that can be shown.
    fn error_target(&self, v: &Value, doc: Option<u64>) -> Option<Value> {
        let doc = self.document(v, "document", doc);
        let entry = v.get("entry").filter(|e| !e.is_null());
        let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(1);
        match (entry.and_then(entry_of), doc) {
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
                None => self.named_glyph(doc, text(v, "message")),
            },
        }
    }

    fn error(&mut self, v: &Value, doc: Option<u64>) {
        if self.full() {
            self.truncated = true;
            return;
        }
        let target = self.error_target(v, doc);
        let entry = v.get("entry").filter(|e| !e.is_null());
        let subject = match (entry, v.get("glyph").and_then(Value::as_str)) {
            (Some(entry), _) => text(entry, "name").to_string(),
            (None, Some(glyph)) => glyph.to_string(),
            (None, None) => cut(&items(v, "instances").filter_map(Value::as_str).take(MAX_ROWS).collect::<Vec<_>>().join(", ")),
        };
        self.push(Group::Error, &subject, text(v, "message"), target);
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

    /// The messages among `all` there is still room for.
    fn within_limit(&mut self, all: &[Message]) -> Vec<Message> {
        let room = MAX_FILE_MESSAGES.saturating_sub(self.messages);
        if all.len() > room {
            self.truncated = true;
        }
        let out: Vec<Message> = all.iter().take(room).cloned().collect();
        self.messages = self.messages.saturating_add(out.len());
        out
    }

    fn warning_messages(&self, v: &Value, doc: Option<u64>) -> Vec<Message> {
        let texts = items(v, "warnings").filter_map(Value::as_str).map(cut);
        distinct(texts.map(|text| Message { target: self.named_glyph(doc, &text), text }).collect())
    }

    /// The file `v`, `{name?, path?}`, of the font `font`, with its `messages`. `place` holds the `destination` the font's files
    /// go to, or the `path` of its one file. False when there is no room for it, nor for any other.
    fn export_file(&mut self, v: &Value, font: &Value, place: &Value, fate: Fate, messages: &[Message]) -> bool {
        if self.files.len() >= MAX_ROWS {
            self.truncated = true;
            return false;
        }
        let listed = self.within_limit(messages);
        let (errors, warnings) = match fate {
            Fate::Written | Fate::Skipped => (Vec::new(), listed),
            Fate::Failed | Fate::Refused => (listed, Vec::new()),
        };
        let within = |path: &&str| !path.is_empty() && path.len() <= MAX_PATH_BYTES;
        let name = Some(text(v, "name")).filter(within);
        let stated = [text(v, "path"), text(place, "path")].into_iter().find(within);
        let placed = || Some(Path::new(Some(text(place, "destination")).filter(within)?).join(name?));
        let path = stated.map(Path::new).map(Path::to_path_buf).or_else(placed);
        let part = |part: Option<&std::ffi::OsStr>| part.map(|n| n.to_string_lossy().into_owned());
        let shown = path.as_deref().and_then(|path| part(path.file_name())).or_else(|| name.map(str::to_string)).unwrap_or_default();
        let source = text(font, "source");
        self.files.push(ExportFile {
            name: shown,
            folder: path.as_deref().and_then(|path| part(path.parent().map(Path::as_os_str))).unwrap_or_default(),
            path: path.map(|path| path.to_string_lossy().into_owned()),
            style: cut(style_of(font)),
            variable: source == "variable" || font.get("setting").is_some(),
            document: font.get("document").and_then(Value::as_str).map(cut).or_else(|| self.title.clone()),
            written: fate == Fate::Written,
            held_back: fate == Fate::Refused && messages.is_empty(),
            errors,
            warnings,
        });
        true
    }

    /// The files of a reply or an error's data: written ones, those of skipped fonts, and those of a refused export; and the
    /// warnings that name no file.
    fn export_files(&mut self, v: &Value, doc: Option<u64>) {
        self.title = v.get("title").and_then(Value::as_str).map(cut);
        self.written_files(v, doc);
        self.unwritten_files(v, doc);
        let general = self.warning_messages(v, doc);
        let general = self.within_limit(&general);
        self.general.extend(general);
    }

    /// The files of the fonts that were made, while there is room for them.
    fn written_files(&mut self, v: &Value, doc: Option<u64>) {
        for font in items(v, "fonts") {
            let mut files = items(font, "files").peekable();
            if files.peek().is_none() {
                continue;
            }
            let warnings = self.warning_messages(font, doc);
            for file in files {
                if !self.export_file(file, font, font, Fate::Written, &warnings) {
                    return;
                }
            }
        }
    }

    /// The files of skipped fonts and of a refused export, while there is room for them.
    fn unwritten_files(&mut self, v: &Value, doc: Option<u64>) {
        let nothing = json!({});
        let mut plan: HashMap<FontKey<'_>, &Value> = HashMap::new();
        for planned in items(v, "planned") {
            for key in font_keys(planned) {
                plan.entry(key).or_insert(planned);
            }
        }
        let mut left_out: HashSet<FontKey<'_>> = HashSet::new();
        for skipped in items(v, "skipped") {
            let key = font_key(DocKey::of(skipped), skipped);
            left_out.insert(key);
            let planned = plan.get(&key).copied();
            let own = self.document(skipped, "document", doc);
            let mut messages = vec![Message { text: cut(text(skipped, "reason")), target: None }];
            for g in items(skipped, "glyphs") {
                let target = self.glyph(own, text(g, "glyph"), g.get("layer").and_then(Value::as_str));
                messages.push(Message { text: cut(text(g, "message")), target });
            }
            let messages = distinct(messages);
            let failed = skipped.get("error").and_then(Value::as_bool).unwrap_or(false);
            let fate = if failed { Fate::Failed } else { Fate::Skipped };
            let given = items(skipped, "files").next().is_some();
            let mut files = items(if given { skipped } else { planned.unwrap_or(&nothing) }, "files").peekable();
            // A font whose files are not known is listed all the same.
            let unnamed = files.peek().is_none().then_some(&nothing);
            for file in files.chain(unnamed) {
                // The place the files would have is known from the plan alone.
                if !self.export_file(file, planned.unwrap_or(skipped), planned.unwrap_or(&nothing), fate, &messages) {
                    return;
                }
            }
        }
        let errors = ErrorIndex::of(v);
        for planned in items(v, "planned") {
            let mut files = items(planned, "files").peekable();
            if files.peek().is_none() || font_keys(planned).iter().any(|key| left_out.contains(key)) {
                continue;
            }
            // One more than there is room for: a file has an error even where it cannot be listed.
            let most = MAX_FILE_MESSAGES.saturating_sub(self.messages).saturating_add(1);
            let concerning = errors.concerning(planned, most).into_iter();
            let messages = concerning.map(|e| Message { text: cut(text(e, "message")), target: self.error_target(e, doc) }).collect();
            let messages = distinct(messages);
            for file in files {
                if !self.export_file(file, planned, planned, Fate::Refused, &messages) {
                    return;
                }
            }
        }
    }

    /// A reply, or one document or profile of it.
    fn reply(&mut self, v: &Value, doc: Option<u64>, depth: usize) {
        if depth > MAX_REPLY_DEPTH {
            return;
        }
        let doc = self.document(v, "title", doc);
        self.export_files(v, doc);
        for e in items(v, "errors") {
            self.error(e, doc);
        }
        for skipped in items(v, "skipped") {
            self.push(Group::Skipped, text(skipped, "instance"), text(skipped, "reason"), None);
            let own = self.document(skipped, "document", doc);
            for g in items(skipped, "glyphs") {
                let target = self.glyph(own, text(g, "glyph"), g.get("layer").and_then(Value::as_str));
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

/// The style, master or variable font setting a font of a reply is about.
fn style_of(font: &Value) -> &str {
    font.get("instance").or_else(|| font.get("setting")).and_then(Value::as_str).unwrap_or_default()
}

/// How many fonts a reply says were skipped, its documents and profiles included.
fn skipped_fonts(v: &Value, depth: usize) -> usize {
    if depth > MAX_REPLY_DEPTH {
        return 0;
    }
    let here = items(v, "skipped").count();
    items(v, "documents").chain(items(v, "profiles")).map(|part| skipped_fonts(part, depth.saturating_add(1))).fold(here, usize::saturating_add)
}
