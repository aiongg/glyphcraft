//! A parser for the params docs every command carries (`CommandSpec::params`).
//!
//! A doc reads `{key: type (note), opt?: type, …} prose → {result keys}`. The parser gives the
//! parameter keys with their types, choices and defaults, and the top-level keys of the result
//! object. It never fails and never panics: text it cannot read gives fewer keys, and nesting
//! deeper than [`MAX_DEPTH`] ends the scan of that object.
//!
//! Rules, in the order the parser meets them:
//! - The params object is the first `{…}` when the doc starts with `{` (after blanks).
//! - Braces, brackets and parentheses nest and quoted text is skipped. At the top level of the
//!   object `,`, `|` and ` or ` start a new piece, so `glyph?: name | glyphs?: [names]` and
//!   `target?: id or targets?: [id]` give two keys.
//! - A piece is a key when it starts with `name:` or `name?`; a bare `name` is a value
//!   (`name|"@group"`). The text of a key runs to the next key, so `"first"|"second"` after a
//!   key's colon belongs to that key.
//! - Keys joined by `|` or ` or ` (`glyph: name | glyphs: [names]`) are alternatives: a call
//!   gives one of them.
//! - `ty` is the key's text after the colon up to its first parenthesised note, and the further
//!   alternatives that follow a note (`"auto" (default) | "vertical"`). `choices` is set
//!   when every alternative of `ty` (split at `|` and ` or `) is a quoted literal. `default` is
//!   the text of a `(default …)` note, cut at the first `:` or `;` and stripped of quotes.
//! - Result keys are the top-level keys (split at `,` only) of the first `{…}` that follows an
//!   arrow (`→` or `->`) after the params object. A bare name is a key there.

use serde_json::{Map, Value, json};

/// Nesting deeper than this ends the scan of an object.
pub const MAX_DEPTH: usize = 32;

/// One parameter of a command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParamKey {
    pub name: String,
    /// The key is written `name?`.
    pub optional: bool,
    /// Joined to a neighbouring key by `|` or ` or `: a call gives one of them, so a key that is
    /// not `optional` is still not needed when the call has another of its alternatives.
    pub alternative: bool,
    /// The type as written, without its notes: `number`, `"first"|"second"`, `[{left, right}]`.
    pub ty: String,
    /// The allowed string values when `ty` is a union of string literals; empty otherwise.
    pub choices: Vec<String>,
    /// The text of a `(default …)` note.
    pub default: Option<String>,
}

/// One top-level key of the result object.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResultKey {
    pub name: String,
    pub optional: bool,
}

/// What a params doc says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParamsDoc {
    pub params: Vec<ParamKey>,
    pub result: Vec<ResultKey>,
    /// The text after the arrow of the result, trimmed; empty when the doc has no result object.
    pub result_text: String,
}

/// Reads one params doc. Any text is accepted.
pub fn parse(doc: &str) -> ParamsDoc {
    let lead = doc.len().saturating_sub(doc.trim_start().len());
    let has_params = doc.get(lead..).is_some_and(|d| d.starts_with('{'));
    let mut out = ParamsDoc::default();
    let mut from = 0;
    if has_params {
        let scan = scan_object(doc, lead, Split::Params);
        out.params = params_of(doc, &scan);
        from = scan.end;
    }
    if let Some((start, text_start)) = result_start(doc, from) {
        let scan = scan_object(doc, start, Split::Result);
        out.result = results_of(doc, &scan);
        out.result_text = doc.get(text_start..).unwrap_or("").trim().to_string();
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    /// `,`, `|` and ` or `.
    Params,
    /// `,` only: `source: "builtin"|"text"|path` is one key.
    Result,
}

struct Scan {
    /// Byte ranges of the pieces, in order.
    pieces: Vec<(usize, usize)>,
    /// The byte index just past the closing brace; the length of the doc when unclosed or too deep.
    end: usize,
}

/// Splits the object that opens at byte `start` (a `{`) into pieces at its top level.
fn scan_object(doc: &str, start: usize, split: Split) -> Scan {
    let mut pieces = Vec::new();
    let mut scan = Scan { pieces: Vec::new(), end: doc.len() };
    let Some(body) = doc.get(start..) else { return scan };
    let mut piece_start = start + 1;
    let (mut depth, mut quote, mut escaped, mut skip_to) = (0usize, false, false, 0usize);
    let mut closed = false;
    for (rel, c) in body.char_indices() {
        let i = start + rel;
        if i < skip_to {
            continue;
        }
        if quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quote = false;
            }
            continue;
        }
        match c {
            '"' => quote = true,
            '{' | '[' | '(' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    pieces.push((piece_start, i));
                    scan.end = i;
                    closed = true;
                    break;
                }
            }
            '}' | ']' | ')' => {
                if depth <= 1 {
                    pieces.push((piece_start, i));
                    scan.end = i + 1;
                    closed = true;
                    break;
                }
                depth -= 1;
            }
            ',' if depth == 1 => {
                pieces.push((piece_start, i));
                piece_start = i + 1;
            }
            '|' if depth == 1 && split == Split::Params => {
                pieces.push((piece_start, i));
                piece_start = i + 1;
            }
            ' ' if depth == 1 && split == Split::Params && body.get(rel..).is_some_and(|r| r.starts_with(" or ")) => {
                pieces.push((piece_start, i));
                piece_start = i + 4;
                skip_to = i + 4;
            }
            _ => {}
        }
    }
    if !closed {
        pieces.push((piece_start, doc.len()));
    }
    scan.pieces = pieces;
    scan
}

fn params_of(doc: &str, scan: &Scan) -> Vec<ParamKey> {
    // (index of the piece the key starts in, byte offset of the key, name, optional)
    let mut found: Vec<(usize, usize, String, bool)> = Vec::new();
    for (index, &(s, e)) in scan.pieces.iter().enumerate() {
        let Some(text) = doc.get(s..e) else { continue };
        let lead = text.len().saturating_sub(text.trim_start().len());
        if let Some((name, optional)) = piece_key(text.trim()) {
            found.push((index, s + lead, name, optional));
        }
    }
    // Whether the key at `n` of `found` is joined to the one before it.
    let joined = |n: usize| {
        let piece = n.checked_sub(1).and_then(|_| found.get(n)).and_then(|(index, ..)| scan.pieces.get(*index));
        piece.and_then(|p| doc.get(..p.0)).is_some_and(|before| before.ends_with('|') || before.ends_with(" or "))
    };
    let mut out = Vec::new();
    for (n, (_, from, name, optional)) in found.iter().enumerate() {
        let last_piece = match found.get(n + 1) {
            Some((next, ..)) => next.saturating_sub(1),
            None => scan.pieces.len().saturating_sub(1),
        };
        let to = scan.pieces.get(last_piece).map_or(*from, |p| p.1).max(*from);
        let text = doc.get(*from..to).unwrap_or("").trim();
        out.push(ParamKey { alternative: joined(n) || joined(n + 1), ..describe(name, *optional, text) });
    }
    out
}

/// `name:` or `name?` at the start of a piece. After a `?` the name may be followed by a blank,
/// a note or nothing, so `points?` and `segments? (with glyph)` are keys.
fn piece_key(piece: &str) -> Option<(String, bool)> {
    let name: String = piece.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let rest = piece.get(name.len()..)?;
    let (optional, rest) = match rest.strip_prefix('?') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let ok = rest.starts_with(':') || (optional && (rest.is_empty() || rest.starts_with(' ') || rest.starts_with('(')));
    ok.then_some((name, optional))
}

/// Builds the key from its whole text, `name?: type (note)`.
fn describe(name: &str, optional: bool, text: &str) -> ParamKey {
    let rest = text.get(name.len() + usize::from(optional)..).unwrap_or("");
    let (body, typed) = match rest.trim_start().strip_prefix(':') {
        Some(b) => (b, true),
        None => (rest, false),
    };
    let (ty, notes) = split_notes(body);
    let ty = if typed { ty } else { String::new() };
    ParamKey { name: name.to_string(), optional, alternative: false, choices: choices_of(&ty), default: default_of(&notes), ty }
}

/// The type text of `body` (up to its first top-level parenthesis, then the alternatives that
/// follow a note) and the contents of every top-level parenthesised note.
fn split_notes(body: &str) -> (String, Vec<&str>) {
    let mut notes = Vec::new();
    // The texts between the notes.
    let mut between: Vec<&str> = Vec::new();
    let mut text_start = 0usize;
    let (mut depth, mut quote, mut escaped) = (0usize, false, false);
    let mut note_start = 0usize;
    for (i, c) in body.char_indices() {
        if quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quote = false;
            }
            continue;
        }
        match c {
            '"' => quote = true,
            '(' | '{' | '[' => {
                if c == '(' && depth == 0 {
                    between.push(body.get(text_start..i).unwrap_or(""));
                    text_start = body.len();
                    note_start = i + 1;
                }
                depth += 1;
                if depth > MAX_DEPTH {
                    break;
                }
            }
            ')' | '}' | ']' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0
                        && c == ')'
                        && let Some(note) = body.get(note_start..i)
                    {
                        notes.push(note);
                        text_start = i + 1;
                    }
                }
            }
            _ => {}
        }
    }
    between.push(body.get(text_start..).unwrap_or(""));
    let mut texts = between.into_iter().map(str::trim);
    let mut ty = texts.next().unwrap_or("").to_string();
    for text in texts.filter(|t| !t.is_empty()) {
        if !text.starts_with('|') && !text.starts_with("or ") {
            break;
        }
        ty.push(' ');
        ty.push_str(text);
    }
    (ty, notes)
}

/// The alternatives of a type, split at top-level `|` and ` or `; empty when nesting is too deep.
fn alternatives(ty: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let (mut depth, mut quote, mut escaped) = (0usize, false, false);
    let (mut start, mut skip_to) = (0usize, 0usize);
    for (i, c) in ty.char_indices() {
        if i < skip_to {
            continue;
        }
        if quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quote = false;
            }
            continue;
        }
        match c {
            '"' => quote = true,
            '{' | '[' | '(' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Vec::new();
                }
            }
            '}' | ']' | ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                out.push(ty.get(start..i).unwrap_or(""));
                start = i + 1;
            }
            ' ' if depth == 0 && ty.get(i..).is_some_and(|r| r.starts_with(" or ")) => {
                out.push(ty.get(start..i).unwrap_or(""));
                start = i + 4;
                skip_to = i + 4;
            }
            _ => {}
        }
    }
    out.push(ty.get(start..).unwrap_or(""));
    out
}

/// A quoted string literal, without its quotes.
fn literal(alternative: &str) -> Option<&str> {
    alternative.trim().strip_prefix('"').and_then(|r| r.strip_suffix('"')).filter(|inner| !inner.contains('"'))
}

/// The string literals of a type that is a union of nothing else.
fn choices_of(ty: &str) -> Vec<String> {
    let mut out = Vec::new();
    for alternative in alternatives(ty) {
        match literal(alternative) {
            Some(inner) => out.push(inner.to_string()),
            None => return Vec::new(),
        }
    }
    out
}

/// The JSON Schema type a type word names; `None` for a word that says nothing about the JSON type.
fn json_type(alternative: &str) -> Option<&'static str> {
    let alternative = alternative.trim();
    if literal(alternative).is_some() {
        return Some("string");
    }
    match alternative.chars().next()? {
        '[' => return Some("array"),
        '{' => return Some("object"),
        _ => {}
    }
    let word: String = alternative.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    match word.as_str() {
        "number" => Some("number"),
        "integer" | "int" => Some("integer"),
        "string" | "text" | "name" | "path" => Some("string"),
        "bool" | "boolean" => Some("boolean"),
        "array" => Some("array"),
        "object" => Some("object"),
        "null" => Some("null"),
        _ => None,
    }
}

/// The value of the first `(default …)` note: `default 0`, `default: the first master`,
/// `default first: by …` give `0`, `the first master` and `first`.
fn default_of(notes: &[&str]) -> Option<String> {
    for note in notes {
        let Some(rest) = note.trim().strip_prefix("default") else { continue };
        if rest.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let rest = rest.trim().trim_start_matches(':').trim();
        let cut = rest.find([':', ';']).and_then(|i| rest.get(..i)).unwrap_or(rest).trim();
        let value = cut.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(cut).trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

/// Where the result object starts: the byte index of its `{` and of the text after the arrow.
fn result_start(doc: &str, from: usize) -> Option<(usize, usize)> {
    let tail = doc.get(from..)?;
    for (rel, c) in tail.char_indices() {
        let len = match c {
            '→' => c.len_utf8(),
            '-' if tail.get(rel..).is_some_and(|r| r.starts_with("->")) => 2,
            _ => continue,
        };
        let after = from + rel + len;
        let text = doc.get(after..)?;
        let blanks = text.len().saturating_sub(text.trim_start().len());
        if text.trim_start().starts_with('{') {
            return Some((after + blanks, after));
        }
    }
    None
}

fn results_of(doc: &str, scan: &Scan) -> Vec<ResultKey> {
    let mut out = Vec::new();
    for &(s, e) in &scan.pieces {
        let Some(text) = doc.get(s..e) else { continue };
        if let Some(key) = result_key(text.trim()) {
            out.push(key);
        }
    }
    out
}

/// `name`, `name?`, `name: …`, `name? …` or `name (note)`. Other prose starting with a word
/// (`more text`) is not a key.
fn result_key(piece: &str) -> Option<ResultKey> {
    let name: String = piece.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let rest = piece.get(name.len()..)?;
    let (optional, rest) = match rest.strip_prefix('?') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let ok = rest.is_empty() || rest.starts_with(':') || rest.trim_start().starts_with('(') || (optional && rest.starts_with(' '));
    ok.then_some(ResultKey { name, optional })
}

impl ParamKey {
    /// `{name, optional, type, alternative?, choices?, default?}`; `alternative` only when true.
    pub fn to_json(&self) -> Value {
        let mut out = json!({"name": self.name, "optional": self.optional, "type": self.ty});
        if let Some(map) = out.as_object_mut() {
            if self.alternative {
                map.insert("alternative".into(), json!(true));
            }
            if !self.choices.is_empty() {
                map.insert("choices".into(), json!(self.choices));
            }
            if let Some(default) = &self.default {
                map.insert("default".into(), json!(default));
            }
        }
        out
    }

    /// The JSON Schema of the key's value: `type` when every alternative of the type names the
    /// same JSON type (or several types, when they differ and all are known), `enum` from the
    /// choices. A type the parser cannot map leaves the value unconstrained.
    pub fn schema(&self) -> Value {
        let mut out = Map::new();
        if !self.choices.is_empty() {
            out.insert("type".into(), json!("string"));
            out.insert("enum".into(), json!(self.choices));
            return Value::Object(out);
        }
        let types: Option<Vec<&'static str>> = alternatives(&self.ty).into_iter().map(json_type).collect();
        if let Some(mut types) = types {
            types.sort_unstable();
            types.dedup();
            match types.as_slice() {
                [] => {}
                [one] => {
                    out.insert("type".into(), json!(one));
                }
                many => {
                    out.insert("type".into(), json!(many));
                }
            }
        }
        Value::Object(out)
    }
}

impl ParamsDoc {
    /// `[{name, optional, type, alternative?, choices?, default?}]`.
    pub fn param_keys_json(&self) -> Vec<Value> {
        self.params.iter().map(ParamKey::to_json).collect()
    }

    /// `[{name, optional}]`.
    pub fn result_keys_json(&self) -> Vec<Value> {
        self.result.iter().map(|k| json!({"name": k.name, "optional": k.optional})).collect()
    }

    /// A JSON Schema (draft 2020-12) for the parameter object: one property per key, the keys
    /// without `?` required, and further properties allowed (the docs list the keys a command
    /// reads, not every spelling it tolerates). Of alternatives (`glyph | glyphs`) none is
    /// required: a call gives one, and the tool schemas of some clients allow no `anyOf` here.
    pub fn input_schema(&self) -> Value {
        let mut properties = Map::new();
        let mut required: Vec<&str> = Vec::new();
        for key in &self.params {
            properties.insert(key.name.clone(), key.schema());
            if !key.optional && !key.alternative && !required.contains(&key.name.as_str()) {
                required.push(&key.name);
            }
        }
        let mut out = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": properties,
            "additionalProperties": true,
        });
        if let (Some(map), false) = (out.as_object_mut(), required.is_empty()) {
            map.insert("required".into(), json!(required));
        }
        out
    }
}

/// Adds `paramKeys`, `resultKeys` and `inputSchema` to a catalogue entry (an object with a
/// `params` text) that has none of them. Other values are left as they are.
pub fn add_detail(entry: &mut Value) {
    let Some(map) = entry.as_object_mut() else { return };
    if map.contains_key("inputSchema") {
        return;
    }
    let doc = parse(map.get("params").and_then(Value::as_str).unwrap_or(""));
    map.insert("paramKeys".into(), Value::Array(doc.param_keys_json()));
    map.insert("resultKeys".into(), Value::Array(doc.result_keys_json()));
    map.insert("inputSchema".into(), doc.input_schema());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(doc: &str) -> Vec<String> {
        parse(doc).params.iter().map(|k| format!("{}{}", k.name, if k.optional { "?" } else { "" })).collect()
    }

    fn result_names(doc: &str) -> Vec<String> {
        parse(doc).result.iter().map(|k| format!("{}{}", k.name, if k.optional { "?" } else { "" })).collect()
    }

    fn key<'a>(doc: &'a ParamsDoc, name: &str) -> &'a ParamKey {
        doc.params.iter().find(|k| k.name == name).unwrap_or_else(|| panic!("no key {name}"))
    }

    const PAIRS_PREVIEW: &str = r##"{master?: id (default: the first master), glyph?: name (only the pairs naming this glyph or a group it has on the side facing the pair), order?: "first"|"second"|"value"|"stored" (default first: by the first drawn glyph in glyph order, then the second; second: the other way round; value: size of the value, largest first; stored: the order kerning.listPairs lists; ties keep stored order), range?: {start?: number (default 0), count?: number (default 1000)}, select?: {left, right}, jump?: one character, since?: [{left, right, value}] (the values the preview opened with)} the stored left-to-right pairs of the master as the Kerning Pairs Preview lists them. At most 200000 pairs → {master, source, order, total, start, count, unitsPerEm, selected: row|null, jumpTo: row|null, rows: [{left, right, value, index, first, second, changed?, was?}], widths: {glyph: advance width}}"##;

    const GROUPS_EDITOR: &str = r##"{side?: "left"|"right" (default: the side that has `group`, else left), group?: name, master?: id (default: the first master), pair?: {left: name|"@group", right: name|"@group"}} what the Kerning Groups Editor shows. More than 2500 combinations are counted, not listed → {side, master, group, isNew, groups: [{name, count}], members, stacked: [{name, offset, width}], ascender, descender, combinations?: {left, right, count, listed, rows: [{first, second, value, pair: {left, right}|null, step: string|null}]}}"##;

    const FILE_OPEN: &str = r##"{path: string, face?: number, faces?: [number], keepGlyphNames?: bool, layer?: string} open a font as a new document, recognising it by content: a .glyphcraft file, a UFO folder (versions 2 and 3), or a compiled font. warnings lists what reading the file left out → {title, path, format, version?, glyphs, masters, viewOnly, face?, aligned, renamed, warnings}"##;

    #[test]
    fn the_pairs_preview_doc_gives_choices_defaults_and_result_keys() {
        let doc = parse(PAIRS_PREVIEW);
        assert_eq!(names(PAIRS_PREVIEW), ["master?", "glyph?", "order?", "range?", "select?", "jump?", "since?"]);
        let order = key(&doc, "order");
        assert_eq!(order.choices, ["first", "second", "value", "stored"]);
        assert_eq!(order.default.as_deref(), Some("first"));
        assert_eq!(order.ty, r#""first"|"second"|"value"|"stored""#);
        assert_eq!(key(&doc, "master").default.as_deref(), Some("the first master"));
        assert_eq!(key(&doc, "master").ty, "id");
        assert_eq!(key(&doc, "range").ty, "{start?: number (default 0), count?: number (default 1000)}");
        assert!(key(&doc, "range").default.is_none());
        assert_eq!(key(&doc, "jump").ty, "one character");
        assert_eq!(key(&doc, "since").ty, "[{left, right, value}]");
        assert!(key(&doc, "glyph").choices.is_empty());
        assert_eq!(
            result_names(PAIRS_PREVIEW),
            ["master", "source", "order", "total", "start", "count", "unitsPerEm", "selected", "jumpTo", "rows", "widths"]
        );
        assert!(doc.result_text.starts_with("{master, source"));
    }

    #[test]
    fn the_groups_editor_doc_gives_its_keys_and_optional_result_keys() {
        let doc = parse(GROUPS_EDITOR);
        assert_eq!(names(GROUPS_EDITOR), ["side?", "group?", "master?", "pair?"]);
        assert_eq!(key(&doc, "side").choices, ["left", "right"]);
        assert_eq!(key(&doc, "side").default.as_deref(), Some("the side that has `group`, else left"));
        assert!(key(&doc, "pair").choices.is_empty());
        assert_eq!(
            result_names(GROUPS_EDITOR),
            ["side", "master", "group", "isNew", "groups", "members", "stacked", "ascender", "descender", "combinations?"]
        );
    }

    #[test]
    fn the_file_open_doc_has_one_required_key() {
        let doc = parse(FILE_OPEN);
        assert_eq!(names(FILE_OPEN), ["path", "face?", "faces?", "keepGlyphNames?", "layer?"]);
        assert!(!key(&doc, "path").optional);
        assert_eq!(key(&doc, "faces").ty, "[number]");
        assert_eq!(
            result_names(FILE_OPEN),
            ["title", "path", "format", "version?", "glyphs", "masters", "viewOnly", "face?", "aligned", "renamed", "warnings"]
        );
    }

    #[test]
    fn a_union_with_a_non_literal_has_no_choices_and_a_quoted_default_loses_its_quotes() {
        let doc = parse(
            r#"{left: glyph name or "@group", origin?: "capHeight"|"baseline" | origin object (default baseline), direction?: "ltr"|"rtl" (default "ltr")}"#,
        );
        assert_eq!(names(r#"{left: glyph name or "@group", origin?: "a"|"b" | origin object}"#), ["left", "origin?"]);
        assert!(key(&doc, "left").choices.is_empty());
        assert_eq!(key(&doc, "left").ty, r#"glyph name or "@group""#);
        assert!(key(&doc, "origin").choices.is_empty());
        assert_eq!(key(&doc, "origin").default.as_deref(), Some("baseline"));
        assert_eq!(key(&doc, "direction").choices, ["ltr", "rtl"]);
        assert_eq!(key(&doc, "direction").default.as_deref(), Some("ltr"));
    }

    #[test]
    fn alternatives_after_a_note_belong_to_the_type_and_joined_keys_are_alternatives() {
        let doc = parse(
            r#"{glyph: name | glyphs: [names], layer?: id (default: the first) | layers?: [ids], axis?: "auto" (default) | "vertical" | "horizontal", unit?: "em" (thousandths) | "points" (at `size`) (default "em"), n: number (0 to 5) of units, to: text or toIndex: number}"#,
        );
        assert_eq!(key(&doc, "axis").choices, ["auto", "vertical", "horizontal"]);
        assert_eq!(key(&doc, "axis").ty, r#""auto" | "vertical" | "horizontal""#);
        assert_eq!(key(&doc, "unit").choices, ["em", "points"]);
        assert_eq!(key(&doc, "unit").default.as_deref(), Some("em"));
        assert_eq!(key(&doc, "n").ty, "number", "prose after a note is not a type");
        let joined: Vec<&str> = doc.params.iter().filter(|k| k.alternative).map(|k| k.name.as_str()).collect();
        assert_eq!(joined, ["glyph", "glyphs", "layer", "layers", "to", "toIndex"]);
    }

    #[test]
    fn a_doc_without_an_arrow_has_no_result_and_arrows_may_be_ascii() {
        let plain = parse("{a: number} does a thing");
        assert!(plain.result.is_empty());
        assert!(plain.result_text.is_empty());
        assert_eq!(result_names("{a: number} does a thing -> {ok: bool, n?: number}"), ["ok", "n?"]);
        assert_eq!(parse("no parameters → {done}").result.len(), 1);
        assert!(parse("no parameters → {done}").params.is_empty());
        assert_eq!(result_names("{} → {a, b: [x, y], c? (when set)}"), ["a", "b", "c?"]);
    }

    #[test]
    fn keys_ignore_braces_and_commas_inside_quotes_and_prose_docs_have_none() {
        assert_eq!(names("{a: \"x, y: {\", b?: [\"}\", c: d]} → {z: 1}"), ["a", "b?"]);
        assert_eq!(names("{target?: id or targets?: [id], left: name or \"@group\"}"), ["target?", "targets?", "left"]);
        assert!(names("no parameters").is_empty());
        assert!(names("{}").is_empty());
        assert!(names("text {a: b}").is_empty());
    }

    #[test]
    fn keys_of_a_doc_with_nested_objects_and_key_unions() {
        let doc = "{glyph?: name | glyphs?: [names], layer?: id, points?, segments? (with glyph), translate?: {x: number, y: number}, scale?: {x: percent, y?: percent}, args?: [string] | {name: value}, origin?: \"capHeight\"|\"baseline\" | origin object (default baseline), string?: text} → {text: string}";
        assert_eq!(names(doc), ["glyph?", "glyphs?", "layer?", "points?", "segments?", "translate?", "scale?", "args?", "origin?", "string?"]);
        let parsed = parse(doc);
        assert_eq!(key(&parsed, "args").ty, "[string] | {name: value}");
        assert_eq!(key(&parsed, "translate").ty, "{x: number, y: number}");
        assert_eq!(key(&parsed, "points").ty, "");
    }

    #[test]
    fn deep_nesting_and_broken_text_do_not_panic() {
        let deep = "{".repeat(10_000);
        assert!(parse(&deep).params.is_empty());
        let deep_value = format!("{{a: {}}} → {{b: {}}}", "[".repeat(10_000), "{".repeat(10_000));
        let parsed = parse(&deep_value);
        assert_eq!(parsed.params.len(), 1);
        for text in ["", "{", "}", "→", "{a: \"", "{a?: (", "{a: x} →", "{a: x} → {", "{é: ü} → {ß}", "{a: \"é\"|\"ü\" (default é)}"] {
            let _ = parse(text);
        }
        assert_eq!(parse("{a: \"é\"|\"ü\" (default é)}").params.first().map(|k| k.default.clone()), Some(Some("é".to_string())));
    }

    #[test]
    fn the_input_schema_types_required_keys_and_choices() {
        let doc = parse(PAIRS_PREVIEW);
        let schema = doc.input_schema();
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], true);
        assert!(schema.get("required").is_none());
        assert_eq!(schema["properties"]["order"], json!({"type": "string", "enum": ["first", "second", "value", "stored"]}));
        assert_eq!(schema["properties"]["range"]["type"], "object");
        assert_eq!(schema["properties"]["since"]["type"], "array");
        assert!(schema["properties"]["master"].get("type").is_none());
        let open = parse(FILE_OPEN).input_schema();
        assert_eq!(open["required"], json!(["path"]));
        assert_eq!(open["properties"]["path"]["type"], "string");
        assert_eq!(open["properties"]["face"]["type"], "number");
        assert_eq!(open["properties"]["keepGlyphNames"]["type"], "boolean");
        let union = parse("{propose?: bool|{the options of kerning.autoKern}, n?: number|null, w: glyph name}").input_schema();
        assert_eq!(union["properties"]["propose"]["type"], json!(["boolean", "object"]));
        assert_eq!(union["properties"]["n"]["type"], json!(["null", "number"]));
        assert!(union["properties"]["w"].get("type").is_none());
        let either = parse("{glyph: name | glyphs: [names], by: number}");
        assert_eq!(either.input_schema()["required"], json!(["by"]), "a call gives glyph or glyphs");
        assert_eq!(either.param_keys_json()[1], json!({"name": "glyphs", "optional": false, "type": "[names]", "alternative": true}));
    }

    #[test]
    fn add_detail_fills_a_catalogue_entry_once() {
        let mut entry = json!({"id": "x", "params": "{a: number, b?: \"p\"|\"q\" (default p)} → {ok}"});
        add_detail(&mut entry);
        assert_eq!(entry["paramKeys"][1], json!({"name": "b", "optional": true, "type": "\"p\"|\"q\"", "choices": ["p", "q"], "default": "p"}));
        assert_eq!(entry["resultKeys"], json!([{"name": "ok", "optional": false}]));
        assert_eq!(entry["inputSchema"]["required"], json!(["a"]));
        let before = entry.clone();
        add_detail(&mut entry);
        assert_eq!(entry, before);
        let mut none = json!({"id": "y"});
        add_detail(&mut none);
        assert_eq!(none["inputSchema"]["type"], "object");
        let mut not_object = json!(3);
        add_detail(&mut not_object);
        assert_eq!(not_object, json!(3));
    }
}
