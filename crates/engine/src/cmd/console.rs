//! The Command Console's input line as queries: reading a line into the commands it runs, and
//! completing the word at the caret. Both are pure functions of the line (and, for glyph names,
//! of the given list or the active document); the console's history stays with the host.
//!
//! A line is read as a macro text line (`crate::macros::text`): a command id followed by JSON
//! parameters or `key=value` pairs, or a run-style line (`run --cmd ID --params JSON`, repeated).

use serde_json::{Map, Value, json};

use super::*;
use crate::macros::text as macro_text;
use crate::params::Params;

/// Longest line either query reads, in bytes.
const MAX_LINE_BYTES: usize = macro_text::MAX_LINE_BYTES;
/// Most completion items one call lists.
const MAX_ITEMS: usize = 50;
/// Most glyph names the `glyphs` parameter may hold.
const MAX_GLYPH_NAMES: usize = 100_000;
/// Deepest JSON nesting the completion reads into.
const MAX_COMPLETION_DEPTH: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "console.parse",
            "Parse Console Line",
            [],
            None,
            "{line: string (at most 1 MiB)} → [{command, params}] | {error, at}: the commands a console line runs, in order, as the console and the Macro Panel read it. After the command id come JSON parameters (an object) or key=value pairs; a value is split off as a shell splits words (quotes group, backslashes escape) and read as JSON when it is a number, true, false, null, a list, an object or a JSON string, else as the text itself (`glyph.newGlyph name=A.alt` gives {name: \"A.alt\"}). A run-style line (`run --cmd ID --params JSON`, the pair repeated, optionally after `glyphcraft-cli`) gives one command per --cmd. A blank line gives []. A line that cannot be read gives the reason and `at`, the byte position in the line where the trouble starts",
            always,
            parse
        ).own_text(const { &["params"] }),
        cmd!(
            query "console.complete",
            "Complete Console Line",
            [],
            None,
            "{line: string (at most 1 MiB), caret?: byte position in line (default: the end), glyphs?: [name] (default: the active document's glyph names)} → {start, items: [{text, kind: \"command\"|\"param\"|\"glyph\"|\"value\", insert}], doc?: {command, label, params}}: what can replace the word that ends at the caret, which starts at byte `start`; `insert` is the text to put in its place. The first word completes to command ids (so does the word after --cmd in a run-style line); after the id, a word completes to the command's parameter names (insert `name=`), a value after `key=` to the choices its params doc lists, else to glyph names; inside JSON parameters, an object key completes to parameter names and a string value to glyph names. Command ids and names starting with the word come first, then those containing it in any case; at most 50 items. `doc` is the command the line names, or else the first command suggested",
            always,
            complete_line
        ),
    ]
}

fn parse(_s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("console.parse", v)?;
    let line = p.str("line")?;
    Ok(match macro_text::parse_line_at(line) {
        Ok(steps) => Value::Array(steps.into_iter().map(|s| json!({"command": s.command, "params": s.params})).collect()),
        Err(e) => json!({"error": e.message, "at": e.at}),
    })
}

fn complete_line(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("console.complete", v)?;
    let line = p.str("line")?;
    if line.len() > MAX_LINE_BYTES {
        return Err(p.bad(format!("`line` has {} bytes; at most {MAX_LINE_BYTES} are allowed", line.len())));
    }
    let caret = match p.opt_int("caret", 0, i64::try_from(MAX_LINE_BYTES).unwrap_or(i64::MAX))? {
        Some(c) => usize::try_from(c).map_err(|_| p.bad("`caret` must not be negative"))?,
        None => line.len(),
    };
    let Some(before) = line.get(..caret) else {
        return Err(p.bad(format!(
            "`caret` {caret} is not a character boundary in the line ({} {bytes})",
            line.len(),
            bytes = glyphcraft_model::noun(line.len(), "byte", "bytes")
        )));
    };
    let given = p.opt_strings("glyphs")?;
    if let Some(names) = &given
        && names.len() > MAX_GLYPH_NAMES
    {
        return Err(p.bad(format!("`glyphs` names {} glyphs; at most {MAX_GLYPH_NAMES} are allowed", names.len())));
    }
    let glyphs: Vec<&str> = match given {
        Some(names) => names,
        None => s.font().map(|f| f.glyphs.iter().map(|g| g.name.as_str()).collect()).unwrap_or_default(),
    };
    Ok(complete(before, &glyphs).to_json())
}

/// What a completion item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Command,
    Param,
    Glyph,
    Value,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Command => "command",
            Kind::Param => "param",
            Kind::Glyph => "glyph",
            Kind::Value => "value",
        }
    }
}

struct Item {
    text: String,
    kind: Kind,
    /// The text that replaces the word being completed.
    insert: String,
}

struct Completion {
    /// Byte position in the line where the word being completed starts.
    start: usize,
    items: Vec<Item>,
    doc: Option<&'static CommandSpec>,
}

impl Completion {
    fn empty(start: usize, doc: Option<&'static CommandSpec>) -> Self {
        Self { start, items: Vec::new(), doc }
    }

    fn to_json(&self) -> Value {
        let items: Vec<Value> = self.items.iter().map(|i| json!({"text": i.text, "kind": i.kind.as_str(), "insert": i.insert})).collect();
        let mut out = Map::new();
        out.insert("start".into(), json!(self.start));
        out.insert("items".into(), Value::Array(items));
        if let Some(c) = self.doc {
            out.insert("doc".into(), json!({"command": c.id, "label": c.label, "params": c.params}));
        }
        Value::Object(out)
    }
}

/// Whether `hay` contains `needle`, ignoring ASCII case.
fn contains_ignore_case(hay: &str, needle: &str) -> bool {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Up to [`MAX_ITEMS`] names matching `prefix`: those starting with it first (in list order),
/// then those containing it in any ASCII case.
fn matching<'a>(names: impl Iterator<Item = &'a str> + Clone, prefix: &str) -> Vec<&'a str> {
    let mut out: Vec<&str> = names.clone().filter(|n| n.starts_with(prefix)).take(MAX_ITEMS).collect();
    if out.len() < MAX_ITEMS && !prefix.is_empty() {
        let room = MAX_ITEMS - out.len();
        out.extend(names.filter(|n| !n.starts_with(prefix) && contains_ignore_case(n, prefix)).take(room));
    }
    out
}

/// Splits `line` at whitespace (no quoting): each word with its byte position.
fn words(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push((s, line.get(s..i).unwrap_or_default()));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, line.get(s..).unwrap_or_default()));
    }
    out
}

/// Whether `words` start a run-style line.
fn is_run_line(words: &[(usize, &str)]) -> bool {
    matches!(words, [(_, "run"), ..] | [(_, "glyphcraft-cli"), (_, "run"), ..])
}

/// Every command, sorted by id.
fn sorted_commands() -> Vec<&'static CommandSpec> {
    let mut specs: Vec<&'static CommandSpec> = super::registry::command_specs().iter().collect();
    specs.sort_unstable_by(|a, b| a.id.cmp(b.id));
    specs
}

/// Completes the end of `line` (the text before the caret).
fn complete(line: &str, glyphs: &[&str]) -> Completion {
    let specs = sorted_commands();
    let ws = words(line);
    let ends_in_space = line.chars().last().is_some_and(char::is_whitespace);
    let current = if ends_in_space { None } else { ws.last().copied() };
    let id_completion = |(start, prefix): (usize, &str)| {
        let items: Vec<Item> = matching(specs.iter().map(|c| c.id), prefix)
            .into_iter()
            .map(|id| Item { text: id.to_string(), kind: Kind::Command, insert: format!("{id} ") })
            .collect();
        let doc = super::find_command(prefix).or_else(|| items.first().and_then(|i| super::find_command(&i.text)));
        Completion { start, items, doc }
    };
    if is_run_line(&ws) {
        let before = if current.is_some() { ws.len().saturating_sub(1) } else { ws.len() };
        let prior = ws.get(..before).unwrap_or_default();
        if prior.last().is_some_and(|w| w.1 == "--cmd") {
            return id_completion(current.unwrap_or((line.len(), "")));
        }
        let named = prior.iter().rposition(|w| w.1 == "--cmd").and_then(|i| prior.get(i + 1)).and_then(|w| super::find_command(w.1));
        let params_at = ws.iter().rposition(|w| w.1 == "--params").and_then(|i| ws.get(i + 1)).map(|w| w.0);
        if let Some(at) = params_at {
            let tail = line.get(at..).unwrap_or_default();
            // The parameters may be quoted for the shell; the JSON starts at the first brace.
            if let Some(brace) = tail.find('{') {
                return json_completion(tail.get(brace..).unwrap_or_default(), at + brace, named, glyphs);
            }
        }
        return Completion::empty(line.len(), named);
    }
    match ws.as_slice() {
        [] => id_completion((line.len(), "")),
        [only] if current.is_some() => id_completion(*only),
        [(_, id), ..] => {
            let doc = super::find_command(id);
            let after_id = ws.get(1).map_or(line.len(), |w| w.0);
            let tail = line.get(after_id..).unwrap_or_default();
            if tail.starts_with('{') { json_completion(tail, after_id, doc, glyphs) } else { key_value_completion(tail, after_id, doc, glyphs) }
        }
    }
}

/// Where the end of some JSON parameters stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JsonEnd {
    /// Inside a string that holds a value; its text starts at this byte position.
    Value(usize),
    /// Inside a key of the outermost object; its text starts at this byte position.
    Key(usize),
}

/// Where the end of `json` (the parameters typed so far) stands; `None` outside a string or
/// inside a key of a nested object.
fn json_end(json: &str) -> Option<JsonEnd> {
    let mut stack: Vec<u8> = Vec::new();
    let mut in_string: Option<(usize, Option<bool>)> = None;
    let mut escaped = false;
    let mut last_significant = 0u8;
    for (i, b) in json.bytes().enumerate() {
        if in_string.is_some() {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = None;
                last_significant = b'"';
            }
            continue;
        }
        match b {
            b'"' => {
                let role = if last_significant == b':' || stack.last() == Some(&b'[') {
                    Some(true)
                } else if stack.len() == 1 && stack.last() == Some(&b'{') && matches!(last_significant, b'{' | b',') {
                    Some(false)
                } else {
                    None
                };
                in_string = Some((i + 1, role));
            }
            b'{' | b'[' => {
                if stack.len() >= MAX_COMPLETION_DEPTH {
                    return None;
                }
                stack.push(b);
                last_significant = b;
            }
            b'}' | b']' => {
                stack.pop();
                last_significant = b;
            }
            b' ' | b'\t' | b'\n' | b'\r' => {}
            other => last_significant = other,
        }
    }
    match in_string {
        Some((start, Some(true))) => Some(JsonEnd::Value(start)),
        Some((start, Some(false))) => Some(JsonEnd::Key(start)),
        _ => None,
    }
}

/// `name` as the rest of a JSON string whose opening quote is typed: escaped, with the closing quote.
fn json_string_rest(name: &str) -> String {
    serde_json::to_string(name).ok().and_then(|q| q.get(1..).map(str::to_string)).unwrap_or_default()
}

/// Completes inside JSON parameters; `base` is the byte position of `json` in the line.
fn json_completion(json: &str, base: usize, doc: Option<&'static CommandSpec>, glyphs: &[&str]) -> Completion {
    match json_end(json) {
        Some(JsonEnd::Value(start)) => {
            let prefix = json.get(start..).unwrap_or_default();
            let items = matching(glyphs.iter().copied(), prefix)
                .into_iter()
                .map(|g| Item { text: g.to_string(), kind: Kind::Glyph, insert: json_string_rest(g) })
                .collect();
            Completion { start: base + start, items, doc }
        }
        Some(JsonEnd::Key(start)) => {
            let prefix = json.get(start..).unwrap_or_default();
            let params = doc.map(|c| doc_params(c.params)).unwrap_or_default();
            let items = matching(params.iter().map(|p| p.0.as_str()), prefix)
                .into_iter()
                .map(|k| Item { text: k.to_string(), kind: Kind::Param, insert: format!("{k}\": ") })
                .collect();
            Completion { start: base + start, items, doc }
        }
        None => Completion::empty(base + json.len(), doc),
    }
}

/// Where the word at the end of `text` starts, reading quotes as a shell does: a word that ends
/// in whitespace outside quotes gives the end of the text (a new, empty word).
fn last_word_start(text: &str) -> usize {
    let mut start: Option<usize> = None;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('"'), '\\') | (None, '\\') => escaped = true,
            (Some(_), _) => {}
            (None, '\'' | '"') => {
                quote = Some(c);
                if start.is_none() {
                    start = Some(i);
                }
            }
            (None, c) if c.is_whitespace() => start = None,
            (None, _) => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    start.unwrap_or(text.len())
}

/// A value as `key=value` takes it: as it is when that reads back as the same text, else quoted.
fn key_value_text(text: &str) -> String {
    // A value that reads as JSON (a number, true, a list…) is written as a JSON string to stay text.
    let text = if serde_json::from_str::<Value>(text).is_ok() { serde_json::to_string(text).unwrap_or_default() } else { text.to_string() };
    let plain = !text.is_empty() && !text.chars().any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\'));
    if plain {
        text
    } else if !text.contains('\'') {
        format!("'{text}'")
    } else {
        let mut out = String::from("\"");
        for c in text.chars() {
            if matches!(c, '"' | '\\' | '$' | '`') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    }
}

/// Completes `key=value` parameters; `base` is the byte position of `tail` in the line.
fn key_value_completion(tail: &str, base: usize, doc: Option<&'static CommandSpec>, glyphs: &[&str]) -> Completion {
    let params = doc.map(|c| doc_params(c.params)).unwrap_or_default();
    let start = last_word_start(tail);
    let word = tail.get(start..).unwrap_or_default();
    if let Some((key, value)) = word.split_once('=')
        && !key.contains(['\'', '"'])
    {
        let value_start = start + key.len() + 1;
        let prefix = value.trim_start_matches(['\'', '"']);
        let kind_of = params.iter().find(|p| p.0 == key).map(|p| p.1.as_str()).unwrap_or_default();
        let choices = doc_choices(kind_of);
        let numeric = ["number", "int", "integer", "bool", "units"].iter().any(|t| kind_of.trim_start().starts_with(t));
        let (names, kind): (Vec<&str>, Kind) = if !choices.is_empty() {
            (choices, Kind::Value)
        } else if numeric {
            (Vec::new(), Kind::Glyph)
        } else {
            (glyphs.to_vec(), Kind::Glyph)
        };
        // `true` and `false` of a bool stay unquoted: quoted, they would read back as text.
        let plain = kind_of.trim_start().starts_with("bool");
        let items = matching(names.iter().copied(), prefix)
            .into_iter()
            .map(|n| Item { text: n.to_string(), kind, insert: if plain { format!("{n} ") } else { format!("{} ", key_value_text(n)) } })
            .collect();
        return Completion { start: base + value_start, items, doc };
    }
    let given: Vec<&str> = words(tail.get(..start).unwrap_or_default()).iter().filter_map(|w| w.1.split_once('=').map(|kv| kv.0)).collect();
    let open = params.iter().map(|p| p.0.as_str()).filter(|k| !given.contains(k));
    let items = matching(open, word).into_iter().map(|k| Item { text: k.to_string(), kind: Kind::Param, insert: format!("{k}=") }).collect();
    Completion { start: base + start, items, doc }
}

/// The parameters in a params doc, each with the text of its type: the names before `:` or `?:`
/// in its first `{…}` group. `"{glyphs: [names], view?: \"a\"|\"b\"}"` →
/// `[("glyphs", "[names]"), ("view", "\"a\"|\"b\"")]`.
fn doc_params(doc: &str) -> Vec<(String, String)> {
    let head = doc.split('→').next().unwrap_or_default();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    let mut in_type = false;
    let mut in_quote = false;
    let push = |out: &mut Vec<(String, String)>, c: char| {
        if let Some(last) = out.last_mut() {
            last.1.push(c);
        }
    };
    for c in head.chars() {
        if in_quote {
            if in_type {
                push(&mut out, c);
            }
            if c == '"' {
                in_quote = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_quote = true;
                if in_type {
                    push(&mut out, c);
                }
                word.clear();
            }
            '{' | '[' | '(' => {
                if in_type && depth >= 1 {
                    push(&mut out, c);
                }
                depth += 1;
                word.clear();
            }
            '}' | ']' | ')' => {
                if depth <= 1 {
                    // The first group is closed.
                    break;
                }
                depth -= 1;
                if in_type {
                    push(&mut out, c);
                }
                word.clear();
            }
            ':' if depth == 1 => {
                let key = word.trim_end_matches('?').to_string();
                if !key.is_empty() && !out.iter().any(|p| p.0 == key) {
                    out.push((key, String::new()));
                    in_type = true;
                } else {
                    in_type = false;
                }
                word.clear();
            }
            ',' if depth == 1 => {
                in_type = false;
                word.clear();
            }
            c => {
                if in_type {
                    push(&mut out, c);
                }
                if c.is_alphanumeric() || c == '?' || c == '_' {
                    word.push(c);
                } else {
                    word.clear();
                }
            }
        }
    }
    for p in &mut out {
        p.1 = p.1.trim().to_string();
    }
    out
}

/// The values a parameter's type text lists: the quoted strings outside brackets
/// (`"edit"|"fontView" (default edit)` → edit, fontView), or true and false for `bool`.
fn doc_choices(kind: &str) -> Vec<&str> {
    let kind = kind.trim();
    if kind.starts_with("bool") {
        return vec!["true", "false"];
    }
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote_start: Option<usize> = None;
    for (i, c) in kind.char_indices() {
        match (quote_start, c) {
            (Some(s), '"') => {
                if depth == 0
                    && let Some(text) = kind.get(s..i)
                    && !text.is_empty()
                    && !out.contains(&text)
                {
                    out.push(text);
                }
                quote_start = None;
            }
            (Some(_), _) => {}
            (None, '"') => quote_start = Some(i + 1),
            (None, '{' | '[' | '(') => depth += 1,
            (None, '}' | ']' | ')') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_docs_give_names_types_and_choices() {
        let params = doc_params("{glyphs: [names], view?: \"edit\"|\"fontView\" (default: edit), on?: bool} does it → {a: b}");
        let names: Vec<&str> = params.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, ["glyphs", "view", "on"]);
        assert_eq!(doc_choices(&params[1].1), ["edit", "fontView"]);
        assert_eq!(doc_choices(&params[2].1), ["true", "false"]);
        assert!(doc_choices(&params[0].1).is_empty());
        assert_eq!(doc_params("{nodes: [{x, y, type?: \"line\"}], closed?: bool}").len(), 2);
    }

    #[test]
    fn values_are_quoted_only_when_they_would_not_read_back() {
        assert_eq!(key_value_text("A.alt"), "A.alt");
        assert_eq!(key_value_text("a b"), "'a b'");
        assert_eq!(key_value_text("true"), "'\"true\"'");
        assert_eq!(key_value_text("it's"), "\"it's\"");
    }

    #[test]
    fn the_word_at_the_end_reads_quotes() {
        assert_eq!(last_word_start("name='a b"), 0);
        assert_eq!(last_word_start("x=1 name=a"), 4);
        assert_eq!(last_word_start("x=1 "), 4);
    }
}
