//! What an answer may tell a confined request: [`told`], which every answer to one passes through.
//!
//! A path is told only when it lies inside the automation roots. Any other is left out: a value that is a path becomes
//! `null` (in a list of paths it goes), and a message ends where such a path begins, with [`ELSEWHERE`] in its place, since
//! nothing says where a path in a sentence stops and what follows it is news of the file. The words are the same whatever
//! stands at the path, or whether anything does.
//!
//! What is a path is told by the name or the kind of the value that holds it, and elsewhere by the look of the text, never by
//! asking the disk: a text that is cut only where its folder exists would tell that it does. So `/work/out` in a value whose
//! name says nothing of paths stays, for it could be two glyphs. The font's own texts are handed back as they are
//! ([`CommandSpec::own_text`](crate::cmd::CommandSpec::own_text)).
//!
//! This is the last look at an answer, not the first. Whether a file outside exists, was read or has changed is no path: what
//! knows such a thing asks [`may_tell`] or keeps its [`Reader`](super::Reader), and says nothing.

use std::path::Path;

use serde_json::Value;

use super::{Reader, check_read, check_write, current};

/// What a confined request gets in place of a message to the person, which may name files outside the roots and say what
/// became of them.
pub const TO_THE_PERSON: &str = "a message for the person at the computer: it is not told to requests confined to folders";

/// What stands in a message for a path outside the roots, and for what followed it.
pub const ELSEWHERE: &str = "(a path outside the folders this request may use)";

/// Deepest nesting of an answer looked through; what lies deeper is left out. Beyond the depth `serde_json` reads.
const MAX_DEPTH: usize = 200;

/// [`CommandSpec::own_text`](crate::cmd::CommandSpec::own_text) of the window's commands, which have no such mark.
const WINDOW_OWN_TEXT: &[(&str, &[&str])] = &[("editView.getFeatures", &["code"])];

/// The font's custom parameters, some of which name files, are the font's own text in every answer.
const PARAMETERS: &str = "customParameters";

/// The names of values that hold a path, or a list or map of paths, whatever the path looks like.
const PATH_KEYS: &[&str] = &[
    "destination",
    "directory",
    "exportPath",
    "file",
    "files",
    "folder",
    "folders",
    "font",
    "lastExport",
    "path",
    "paths",
    "recent",
    "recentDocuments",
    "savePath",
    "written",
];

/// The names of values that are sentences, or lists of them. No glyphs are written there, so an absolute path of two names is
/// one, whatever its folders are called.
const MESSAGE_KEYS: &[&str] =
    &["error", "errors", "message", "messages", "problem", "problems", "reason", "refused", "status", "warning", "warnings", "why"];

/// The kinds of a dialog's fields that hold a path, in `value` and `default`.
const PATH_KINDS: &[&str] = &["folder", "openFile", "saveFile"];

/// The folders at the top of a disk, by which an absolute path is told from glyphs written with slashes (`/A/B.sc`).
const TOPS: &[&str] = &[
    "Applications",
    "Library",
    "Network",
    "System",
    "Users",
    "Volumes",
    "bin",
    "boot",
    "data",
    "dev",
    "etc",
    "home",
    "lib",
    "media",
    "mnt",
    "nix",
    "opt",
    "private",
    "proc",
    "root",
    "run",
    "sbin",
    "snap",
    "srv",
    "storage",
    "sys",
    "tmp",
    "usr",
    "var",
];

/// Endings of the files this app and its neighbours read and write, for a path below any other folder.
const ENDINGS: &[&str] = &[
    "ai",
    "csv",
    "designspace",
    "eps",
    "fcmacro",
    "fea",
    "glif",
    "glyphcraft",
    "glyphcraftproject",
    "glyphs",
    "glyphspackage",
    "html",
    "jpeg",
    "jpg",
    "json",
    "log",
    "md",
    "otc",
    "otf",
    "pdf",
    "plist",
    "png",
    "sfd",
    "sfdir",
    "svg",
    "tif",
    "tiff",
    "toml",
    "ttc",
    "ttf",
    "ttx",
    "txt",
    "ufo",
    "ufoz",
    "vfb",
    "vfc",
    "vfj",
    "woff",
    "woff2",
    "xml",
    "yaml",
    "yml",
    "zip",
];

/// May an answer name `path`? Always, without roots in force; with them when it lies inside the read root or the write root.
pub fn may_tell(path: &Path) -> bool {
    check_read(path).is_ok() || check_write(path).is_ok()
}

/// `text`, which was said to `to`, as this thread may know it: [`TO_THE_PERSON`] when it was said to somebody else.
/// Whatever keeps such a text for a later look keeps the [`Reader`] with it.
pub fn as_told<'a>(text: &'a str, to: &Reader) -> &'a str {
    if text.is_empty() || to.tells_here() { text } else { TO_THE_PERSON }
}

/// Whether `text`, which is no message, names a path outside a confined request's folders.
pub fn names_outside(text: &str) -> bool {
    current().is_some() && path_outside(text, false).is_some()
}

/// The answer of `command` as the reader this thread works for may know it. `command` is an engine command's id, or a method's
/// name.
pub fn told(command: &str, answer: Value) -> Value {
    if current().is_none() {
        return answer;
    }
    let own_text = crate::find_command(command)
        .map_or(WINDOW_OWN_TEXT.iter().find(|(id, _)| *id == command).map_or(&[][..], |(_, names)| names), |spec| spec.own_text);
    let mut filter = Filter { own_text, named: Vec::new() };
    filter.note_fields(&answer, 0);
    filter.value(answer, Holds::Anything, 0)
}

/// The answer of `command`, or its error, as the reader this thread works for may know it: what a host sends to a request.
pub fn tell(command: &str, answer: Result<Value, String>) -> Result<Value, String> {
    answer.map(|answer| told(command, answer)).map_err(told_error)
}

/// [`told`] for an error.
pub fn told_error(error: String) -> String {
    if current().is_none() { error } else { message(error, true) }
}

/// What the name of a value says of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Paths,
    Messages,
    Anything,
}

struct Filter {
    /// The names of values that are the font's own text.
    own_text: &'static [&'static str],
    /// The paths outside that fields of a dialog hold: the same text stands in its parameters under any name.
    named: Vec<String>,
}

impl Filter {
    /// Notes the paths outside in the fields of dialogs ([`PATH_KINDS`]).
    fn note_fields(&mut self, answer: &Value, depth: usize) {
        let deeper = depth.saturating_add(1);
        match answer {
            _ if depth > MAX_DEPTH => {}
            Value::Array(items) => items.iter().for_each(|item| self.note_fields(item, deeper)),
            Value::Object(map) => {
                if map.get("kind").and_then(Value::as_str).is_some_and(|kind| PATH_KINDS.contains(&kind)) {
                    let texts = ["value", "default"].iter().filter_map(|key| map.get(*key)).filter_map(Value::as_str);
                    self.named.extend(texts.filter(|text| is_absolute(text) && outside(text)).map(str::to_string));
                }
                map.values().for_each(|item| self.note_fields(item, deeper));
            }
            _ => {}
        }
    }

    fn value(&self, answer: Value, holds: Holds, depth: usize) -> Value {
        if depth > MAX_DEPTH {
            return Value::Null;
        }
        let deeper = depth.saturating_add(1);
        match answer {
            Value::String(text) => self.text(text, holds),
            // A list of paths is shorter by those left out; in any other the places of the rest count.
            Value::Array(items) => Value::Array(
                items
                    .into_iter()
                    .filter_map(|item| {
                        let was_text = item.is_string();
                        let item = self.value(item, holds, deeper);
                        (holds != Holds::Paths || !was_text || !item.is_null()).then_some(item)
                    })
                    .collect(),
            ),
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .filter(|(key, _)| !((holds == Holds::Paths && is_absolute(key) || starts_path(key, false)) && outside(key)))
                    .map(|(key, item)| {
                        if key == PARAMETERS || self.own_text.contains(&key.as_str()) {
                            return (key, item);
                        }
                        let holds = if holds == Holds::Paths && is_absolute(&key) || PATH_KEYS.contains(&key.as_str()) {
                            Holds::Paths
                        } else if MESSAGE_KEYS.contains(&key.as_str()) {
                            Holds::Messages
                        } else {
                            Holds::Anything
                        };
                        let item = self.value(item, holds, deeper);
                        (key, item)
                    })
                    .collect(),
            ),
            other => other,
        }
    }

    fn text(&self, text: String, holds: Holds) -> Value {
        // Outside the values that hold paths, one with a space may be a sentence that begins with a path.
        let path = match holds {
            Holds::Paths => is_absolute(&text),
            Holds::Messages => false,
            Holds::Anything => starts_path(&text, false) && !text.contains(char::is_whitespace),
        };
        if path && outside(&text) || self.named.contains(&text) {
            return Value::Null;
        }
        Value::String(message(text, holds == Holds::Messages))
    }
}

/// `text` up to the first path in it that lies outside, and [`ELSEWHERE`]. `sentence`: as [`starts_path`] takes it.
fn message(mut text: String, sentence: bool) -> String {
    if let Some(at) = path_outside(&text, sentence) {
        text.truncate(at);
        text.push_str(ELSEWHERE);
    }
    text
}

/// Where in `text` the first path that lies outside begins.
fn path_outside(text: &str, sentence: bool) -> Option<usize> {
    beginnings(text).find(|&at| {
        let rest = text.get(at..).unwrap_or_default();
        starts_path(rest, sentence) && !named_inside(rest)
    })
}

/// Where in `text` a path can begin: at its start, and after a character that ends a word.
fn beginnings(text: &str) -> impl Iterator<Item = usize> {
    let mut before = None;
    text.char_indices().filter_map(move |(at, c)| {
        let free = before.is_none_or(|b: char| b.is_whitespace() || "`'\"“”‘’«»„()[]{}<>=,;:|→".contains(b));
        before = Some(c);
        (free && (c == '/' || c == '\\' || c.is_ascii_alphabetic())).then_some(at)
    })
}

/// Whether the path that begins `rest` lies inside a root. What ends it is not known, so it is tried up to the end of its
/// quotes and its line first, then up to its first space or colon.
fn named_inside(rest: &str) -> bool {
    let rest = bare(rest);
    let line = rest.split(ENDS).next().unwrap_or_default();
    let word = line.split([' ', '\t', ':', ',', ';', ')']).next().unwrap_or_default();
    // A drive's colon belongs to the path.
    let word = if word.len() == 1 { line } else { word };
    [line, word].into_iter().any(|path| !outside(path))
}

/// Whether the whole of `text`, an absolute path, lies outside. One of another system does.
fn outside(text: &str) -> bool {
    let path = Path::new(bare(text));
    !(path.is_absolute() && may_tell(path))
}

/// `text` without the scheme of a file's address.
fn bare(text: &str) -> &str {
    text.strip_prefix("file://").unwrap_or(text)
}

/// Whether `text` begins as an absolute path of some system: not of this one only, since a font can come from another.
fn is_absolute(text: &str) -> bool {
    let text = bare(text);
    text.starts_with('/') && !text.starts_with("//") && text.len() > 1 || text.starts_with(r"\\") || on_a_drive(text)
}

/// `C:\` or `C:/`.
fn on_a_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic()) && !text.get(2..).is_some_and(|t| t.starts_with("//"))
}

/// What no path in a text goes beyond: the end of its line or its quotes, or markup.
const ENDS: [char; 8] = ['\n', '`', '"', '”', '“', '»', '<', '>'];

/// The names that begin a place in a request's parameters (`/steps/0/params`), where a number follows.
const POINTERS: &[&str] = &["edits", "layers", "params", "queries", "steps"];

/// Whether what `text` begins with is a path by its look, and not glyphs written with slashes. In a `sentence` two names are
/// enough, but for places in JSON ([`POINTERS`]).
fn starts_path(text: &str, sentence: bool) -> bool {
    if !is_absolute(text) {
        return false;
    }
    let Some(inner) = bare(text).strip_prefix('/') else { return true };
    let path = inner.split(ENDS).next().unwrap_or_default();
    let path = path.split(": ").next().unwrap_or_default();
    let mut names = path.split('/');
    let first = names.next().unwrap_or_default();
    if first.is_empty() || first.starts_with(char::is_whitespace) {
        return false;
    }
    let word = |name: &str| name.split([' ', '\t', '\'', ':', ',', ';', ')']).next().unwrap_or_default().to_string();
    let top = word(first);
    if TOPS.contains(&top.as_str()) {
        return true;
    }
    let second = word(names.next().unwrap_or_default());
    let pointer = POINTERS.contains(&top.as_str()) && second.bytes().all(|b| b.is_ascii_digit());
    if sentence && !first.ends_with(char::is_whitespace) && !top.is_empty() && !second.is_empty() && !pointer {
        return true;
    }
    // Below another folder only a file's ending tells: `/work/Mine.glyphs`.
    path.split([':', ',', ')', ' ', '/'])
        .filter_map(|name| name.rsplit_once('.'))
        .any(|(name, ending)| !name.is_empty() && ENDINGS.contains(&ending.trim_end_matches('.').to_ascii_lowercase().as_str()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::super::{AutomationRoots, confine};
    use super::*;

    fn told_in(command: &str, answer: Value) -> (Value, String) {
        let folder = std::env::temp_dir().join(format!("glyphcraft-told-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("my fonts")).unwrap();
        // The folder as the roots know it: on the Mac the one for temporary files is behind a link.
        let folder = std::fs::canonicalize(folder).unwrap();
        let text = answer.to_string().replace("ROOT", &folder.to_string_lossy().replace('\\', "\\\\"));
        let roots = AutomationRoots::new(Some(&folder), None).unwrap();
        let out = confine(roots.as_ref(), || told(command, serde_json::from_str(&text).unwrap()));
        (out, folder.to_string_lossy().into_owned())
    }

    /// One table: what an answer holds, and what a confined request gets of it. `ROOT` is the read root.
    #[test]
    fn a_path_outside_is_left_out_of_every_kind_of_value() {
        let cut = |before: &str| json!(format!("{before}{ELSEWHERE}"));
        for (answer, expected) in [
            (json!({"path": "/home/ann/Mine.glyphs", "title": "Mine"}), json!({"path": null, "title": "Mine"})),
            (json!({"path": "ROOT/my fonts/Mine.glyphs"}), json!({"path": "ROOT/my fonts/Mine.glyphs"})),
            (json!({"path": "ROOT/../Mine.glyphs"}), json!({"path": null})),
            (json!({"path": r"C:\Users\Ann\Mine.glyphs"}), json!({"path": null})),
            (json!({"path": r"\\server\fonts\Mine.glyphs"}), json!({"path": null})),
            // A folder no list knows: the name of the value says what it is.
            (json!({"folder": "/work/fonts"}), json!({"folder": null})),
            (json!({"files": ["/work/a", "ROOT/a", "b"]}), json!({"files": ["ROOT/a", "b"]})),
            (json!({"folders": {"/work/Mine.glyphs": "/work/out", "ROOT/a.ufo": "ROOT/out"}}), json!({"folders": {"ROOT/a.ufo": "ROOT/out"}})),
            (json!({"any": "/work/Mine.glyphs"}), json!({"any": null})),
            (json!({"any": "file:///home/ann/x"}), json!({"any": null})),
            (json!({"any": "/home/ann/x.fea is gone"}), json!({"any": ELSEWHERE})),
            // In a sentence what follows goes too: it tells what became of the file.
            (json!("cannot read `/home/ann/My Fonts/x.fea`: not found"), cut("cannot read `")),
            (json!("ROOT/a.ufo includes /Volumes/x y/b.fea"), cut("ROOT/a.ufo includes ")),
            (
                json!("outside the read root ROOT, or it cannot be followed: /etc/passwd"),
                cut("outside the read root ROOT, or it cannot be followed: "),
            ),
            (json!("cannot read ROOT/my fonts/x.fea: not found"), json!("cannot read ROOT/my fonts/x.fea: not found")),
            // Glyphs, markup, addresses and names as written stay.
            (json!({"text": "/A/B.sc /C"}), json!({"text": "/A/B.sc /C"})),
            (
                json!("<g><path d='M0 0'/></g> https://example.com/home/x and/or 1/2"),
                json!("<g><path d='M0 0'/></g> https://example.com/home/x and/or 1/2"),
            ),
            (json!({"include": "../outside.fea"}), json!({"include": "../outside.fea"})),
            (json!("/ see OFL.txt"), json!("/ see OFL.txt")),
            (json!(r#"<image x="1"/><image href="a.png"/>"#), json!(r#"<image x="1"/><image href="a.png"/>"#)),
            (json!({"message": "no value at /steps/0/x"}), json!({"message": "no value at /steps/0/x"})),
            (json!("cannot read /work/My Fonts/a.ufo"), cut("cannot read ")),
            (json!({"error": "cannot write /work/2024/private"}), json!({"error": format!("cannot write {ELSEWHERE}")})),
            // A folder no list knows, in a sentence: by the name of the value, or by the field of a dialog that holds it too.
            (json!({"error": "cannot write /work/out"}), json!({"error": format!("cannot write {ELSEWHERE}")})),
            (json!({"any": "/work/out"}), json!({"any": "/work/out"})),
            (
                json!({"fields": [{"kind": "folder", "value": "/work/out"}], "params": {"output": "/work/out"}}),
                json!({"fields": [{"kind": "folder", "value": null}], "params": {"output": null}}),
            ),
            // In a list that is not one of paths the places of the rest count.
            (json!({"any": ["/home/a.ufo", 1]}), json!({"any": [null, 1]})),
        ] {
            let (got, folder) = told_in("any", answer.clone());
            let expected: Value = serde_json::from_str(&expected.to_string().replace("ROOT", &folder.replace('\\', "\\\\"))).unwrap();
            assert_eq!(got, expected, "{answer}");
        }
    }

    #[test]
    fn the_person_and_the_fonts_own_code_are_told_as_it_is() {
        let answer = json!({"code": "include(/home/ann/x.fea);", "path": "/home/ann/Mine.glyphs"});
        assert_eq!(told("any", answer.clone()), answer);
        let (code, _) = told_in("font.features.get", answer.clone());
        assert_eq!(code, json!({"code": "include(/home/ann/x.fea);", "path": null}));
        assert_eq!(told_in("any", answer).0["code"], json!(format!("include({ELSEWHERE}")));
        let parameters = json!({"customParameters": [{"name": "Import Font", "value": "/home/ann/Base.glyphs"}]});
        assert_eq!(told_in("any", parameters.clone()).0, parameters);
    }
}
