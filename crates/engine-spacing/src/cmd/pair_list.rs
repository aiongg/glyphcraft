//! Kerning pair lists: the plain-text work lists that the Pairs and Phrases section of the
//! Palette steps through (`kerning.loadPairList`, `kerning.stepPairList`; the shell commands live
//! in `glyphcraft_ui::shell::kerning_review`). This module reads the files, holds the built-in
//! lists, and answers two queries a window needs: where a step through a list lands and what it
//! shows (`kerning.stepList`), and the glyphs a typed phrase stands for (`text.glyphsForString`).
//!
//! # Format
//! One row per line. A row is a pair or a phrase: words separated by spaces or tabs, each a glyph
//! name, an `@group` or plain characters (the shell decides which, against the font). The two
//! characters `\n` inside a row break it into lines, which the shell shows one at a time. Blank
//! lines and lines starting with `#` or `%%` are skipped. Text must be UTF-8; a byte-order mark
//! is skipped.
//!
//! In a pair row, a side may also be a Unicode glyph specifier: a character with a glyph name's
//! suffixes (`ä.alt` is `adieresis.alt`), or characters and names joined by `_` for a ligature.
//! `\uXXXX` (four hex digits) is a character.
//!
//! Two header lines change how the rows after them are read. After `#KPL:P` a row's two words are
//! such sides. After `#KPL:W` a row is one text, in which the first space marks the kerned pair
//! and is not drawn: characters, `/name` glyphs (a space ends the name) and `\uXXXX`.

use std::collections::HashMap;
use std::io::Read;

use glyphcraft_model::{Font, MAX_NAME_LEN};
use glyphcraft_spacing::kerning::Side;
use serde_json::{Value, json};

use super::{CommandSpec, cmd, has_doc};
use crate::Session;
use crate::params::Params;

/// Longest pair list file, in bytes.
pub const MAX_PAIR_LIST_BYTES: usize = 4 * 1024 * 1024;
/// Most lines a pair list may have, skipped lines included.
pub const MAX_PAIR_LIST_LINES: usize = 100_000;
/// Most words in one row, over all its lines.
pub const MAX_ROW_WORDS: usize = 1_000;
/// Most lines one row breaks into with `\n`.
pub const MAX_ROW_LINES: usize = 100;
/// Most characters a line of text maps to glyphs, and most glyphs a phrase line shows.
pub const MAX_LINE_GLYPHS: usize = 1_000;

/// The built-in pairs list: capital and lowercase pairs that usually need kerning in Latin.
pub const BUILTIN_PAIRS: &str = "\
A V\nA W\nA Y\nA T\nA v\nA y\nF A\nF a\nL T\nL V\nL Y\nP A\nP a\nT a\nT e\nT o\nT r\nV a\nV e\nV o\n\
W a\nW o\nY a\nY o\nr a\nv a\ny o\nf f\nL quoteright\nquoteleft A\n";

/// The built-in phrases list: spacing strings of straight and round letters.
pub const BUILTIN_PHRASES: &str = "\
nnonnonon\nHHOHHOHOH\nnnannbnncnndnnennfnngnn\nHHAHHBHHCHHDHHEHHFHHGHH\nminimum\nHamburgefonstiv\nHAMBURGEFONSTIV\n";

/// How a row's words are read, set by the header line above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowForm {
    /// No header: a pair's two sides, or a phrase of glyph names and words.
    #[default]
    Plain,
    /// After `#KPL:P`: a pair's two sides.
    Pairs,
    /// After `#KPL:W`: a text whose first space marks the kerned pair.
    Words,
}

/// One row of a pair list: its line in the file (from 1) and its words, line by line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairListRow {
    pub line: usize,
    pub lines: Vec<Vec<String>>,
    pub form: RowForm,
}

impl PairListRow {
    /// Whether the row is written as two words on one line, the form of a pair.
    pub fn is_pair(&self) -> bool {
        self.form != RowForm::Words && matches!(self.lines.as_slice(), [only] if only.len() == 2)
    }

    /// The row as it reads in a list: its lines joined by ` \n `.
    pub fn label(&self) -> String {
        self.lines.iter().map(|l| l.join(" ")).collect::<Vec<_>>().join(" \\n ")
    }
}

/// Reads a pair list file, refusing one over [`MAX_PAIR_LIST_BYTES`] without reading the rest.
pub fn read_pair_list_file(path: &str) -> Result<Vec<u8>, String> {
    let file = crate::file_access::open(std::path::Path::new(path)).map_err(|e| format!("cannot open {path}: {e}"))?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_PAIR_LIST_BYTES).unwrap_or(u64::MAX).saturating_add(1);
    file.take(cap).read_to_end(&mut bytes).map_err(|e| format!("cannot read {path}: {e}"))?;
    if bytes.len() > MAX_PAIR_LIST_BYTES {
        return Err(format!("{path} is longer than {MAX_PAIR_LIST_BYTES} bytes; a pair list may hold at most that"));
    }
    Ok(bytes)
}

/// Parses a pair list. An empty list (nothing but skipped lines) is an error, so loading one
/// never leaves the section without rows.
pub fn parse_pair_list(bytes: &[u8]) -> Result<Vec<PairListRow>, String> {
    if bytes.len() > MAX_PAIR_LIST_BYTES {
        return Err(format!("the pair list is {} bytes long; at most {MAX_PAIR_LIST_BYTES} are read", bytes.len()));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let line = bytes.get(..e.valid_up_to()).map_or(1, |ok| ok.iter().filter(|b| **b == b'\n').count() + 1);
        format!("the pair list is not UTF-8 text (line {line})")
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut form = RowForm::Plain;
    // The final line break ends the last line; it does not start one more.
    for (i, raw) in text.strip_suffix('\n').unwrap_or(text).split('\n').enumerate() {
        let number = i + 1;
        if number > MAX_PAIR_LIST_LINES {
            return Err(format!("the pair list has more than {MAX_PAIR_LIST_LINES} lines"));
        }
        let raw = raw.strip_suffix('\r').unwrap_or(raw).trim();
        if let Some(header) = header_form(raw) {
            form = header;
            continue;
        }
        if raw.is_empty() || raw.starts_with('#') || raw.starts_with("%%") {
            continue;
        }
        let mut lines = Vec::new();
        let mut words = 0usize;
        for part in raw.split("\\n") {
            // A `#KPL:W` word is decoded when it is read: there `\u002F` is a slash, not the start of a name.
            let line: Vec<String> = part.split_whitespace().map(|w| if form == RowForm::Words { w.to_string() } else { decode_escapes(w) }).collect();
            if line.is_empty() {
                continue;
            }
            words = words.saturating_add(line.len());
            if words > MAX_ROW_WORDS {
                return Err(format!("line {number} has more than {MAX_ROW_WORDS} words"));
            }
            lines.push(line);
            if lines.len() > MAX_ROW_LINES {
                return Err(format!("line {number} breaks into more than {MAX_ROW_LINES} lines"));
            }
        }
        if !lines.is_empty() {
            rows.push(PairListRow { line: number, lines, form });
        }
    }
    if rows.is_empty() {
        return Err("the pair list has no rows (every line is blank or a comment)".into());
    }
    Ok(rows)
}

/// The form a `#KPL:P` or `#KPL:W` header line sets.
fn header_form(line: &str) -> Option<RowForm> {
    let mut rest = line.strip_prefix("#KPL:")?.chars();
    let form = match rest.next()? {
        'P' => RowForm::Pairs,
        'W' => RowForm::Words,
        _ => return None,
    };
    matches!(rest.next(), None | Some(':')).then_some(form)
}

/// The character a `\uXXXX` escape at the start of `text` stands for, and what follows it.
fn escape(text: &str) -> Option<(char, &str)> {
    let rest = text.strip_prefix("\\u")?;
    let hex = rest.get(..4).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
    Some((c, rest.get(4..)?))
}

/// `word` with its `\uXXXX` escapes replaced; anything else stays as written.
fn decode_escapes(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(c) = rest.chars().next() {
        let (c, after) = escape(rest).unwrap_or_else(|| (c, rest.get(c.len_utf8()..).unwrap_or("")));
        out.push(c);
        rest = after;
    }
    out
}

/// The built-in list: pairs, or phrases.
pub fn builtin(pairs: bool) -> Vec<PairListRow> {
    parse_pair_list(if pairs { BUILTIN_PAIRS } else { BUILTIN_PHRASES }.as_bytes()).unwrap_or_default()
}

// ---------- words against a font ----------

/// The font's character map: each code point and the first glyph (in glyph order) that encodes it.
pub fn char_map(font: &Font) -> HashMap<u32, &str> {
    let mut map = HashMap::new();
    for g in font.glyphs.iter() {
        for code in &g.unicodes {
            map.entry(*code).or_insert(g.name.as_str());
        }
    }
    map
}

/// The glyphs that encode the characters of `text`, in order; at most [`MAX_LINE_GLYPHS`]
/// characters.
pub fn glyphs_for_text(map: &HashMap<u32, &str>, text: &str) -> Result<Vec<String>, String> {
    if text.chars().nth(MAX_LINE_GLYPHS).is_some() {
        return Err(format!("a line holds at most {MAX_LINE_GLYPHS} characters"));
    }
    text.chars()
        .map(|c| {
            let code = u32::from(c);
            map.get(&code).map(|name| (*name).to_string()).ok_or_else(|| format!("no glyph encodes U+{code:04X} `{c}`"))
        })
        .collect()
}

/// The glyph a specifier stands for: a glyph name, a character the font encodes, or either of
/// them with name suffixes or joined by `_` (`ä.alt`, `f_ä`).
fn specified_glyph(font: &Font, map: &HashMap<u32, &str>, word: &str) -> Option<String> {
    if word.len() > MAX_NAME_LEN {
        return None;
    }
    if font.glyph(word).is_some() {
        return Some(word.to_string());
    }
    let encoded = |part: &str| {
        let mut chars = part.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => map.get(&u32::from(c)).copied(),
            _ => None,
        }
    };
    if let Some(name) = encoded(word) {
        return Some(name.to_string());
    }
    let (stem, suffix) = word.find('.').and_then(|at| Some((word.get(..at)?, word.get(at..)?))).unwrap_or((word, ""));
    let parts: Vec<&str> = stem.split('_').map(|part| encoded(part).unwrap_or(part)).collect();
    let name = format!("{}{suffix}", parts.join("_"));
    font.glyph(&name).map(|_| name)
}

fn no_glyph(word: &str) -> String {
    format!("the font has no glyph `{}`", word.chars().take(40).collect::<String>())
}

/// A pair row's word as a kerning side: `@group` as written, else the glyph it specifies.
pub fn side_for_word(font: &Font, map: &HashMap<u32, &str>, word: &str) -> Result<String, String> {
    if word.starts_with('@') {
        return Side::parse(word).map(|s| s.command()).map_err(|e| format!("`{}`: {e}", word.chars().take(40).collect::<String>()));
    }
    specified_glyph(font, map, word).ok_or_else(|| no_glyph(word))
}

/// Appends the glyphs of one `#KPL:W` word; whether it ends in a `/name`.
fn push_glyphtext(font: &Font, map: &HashMap<u32, &str>, word: &str, out: &mut Vec<String>) -> Result<bool, String> {
    let mut rest = word;
    let mut named = false;
    while let Some(first) = rest.chars().next() {
        let after = rest.get(first.len_utf8()..).unwrap_or("");
        let name_end = after.find('/').unwrap_or(after.len());
        let name = after.get(..name_end).unwrap_or("");
        named = first == '/' && !name.is_empty();
        if named {
            let name = decode_escapes(name);
            out.push(specified_glyph(font, map, &name).ok_or_else(|| no_glyph(&name))?);
            rest = after.get(name_end..).unwrap_or("");
        } else {
            // `//` is a slash.
            let (c, next) = match escape(rest) {
                Some(found) => found,
                None if first == '/' => (first, after.strip_prefix('/').unwrap_or(after)),
                None => (first, after),
            };
            out.extend(glyphs_for_text(map, c.encode_utf8(&mut [0; 4]))?);
            rest = next;
        }
        if out.len() > MAX_LINE_GLYPHS {
            return Err(format!("a line shows at most {MAX_LINE_GLYPHS} glyphs"));
        }
    }
    Ok(named)
}

/// The glyphs of one `#KPL:W` line, and where its kerned pair is: between the glyphs at `mark - 1`
/// and `mark`. The first space is the mark; a later one is the space glyph, unless it ends a `/name`.
fn marked_glyphs(font: &Font, map: &HashMap<u32, &str>, words: &[String]) -> Result<(Vec<String>, Option<usize>), String> {
    let mut out = Vec::new();
    let mut mark = None;
    let mut named = false;
    for (i, word) in words.iter().enumerate() {
        if i == 1 {
            mark = Some(out.len());
        } else if i > 1 && !named {
            out.extend(glyphs_for_text(map, " ")?);
        }
        named = push_glyphtext(font, map, word, &mut out)?;
    }
    Ok((out, mark))
}

/// The glyphs a row's line shows and, for a `#KPL:W` line, the mark of its kerned pair.
pub fn line_glyphs(font: &Font, map: &HashMap<u32, &str>, row: &PairListRow, line: usize) -> Result<(Vec<String>, Option<usize>), String> {
    let words = row.lines.get(line).ok_or("the row has no such line")?;
    match row.form {
        RowForm::Words => marked_glyphs(font, map, words),
        _ => phrase_glyphs(font, map, words).map(|glyphs| (glyphs, None)),
    }
}

/// The pair a row kerns, as command sides: a pair row's two words, or the two glyphs at the mark of
/// a `#KPL:W` row's first marked line. `None` for a row without a pair.
pub fn row_pair(font: &Font, map: &HashMap<u32, &str>, row: &PairListRow) -> Option<Result<(String, String), String>> {
    if row.form == RowForm::Words {
        let words = row.lines.iter().find(|l| l.len() > 1)?;
        return Some(marked_glyphs(font, map, words).and_then(|(glyphs, mark)| {
            let at = mark.ok_or("the row marks no pair")?;
            match (at.checked_sub(1).and_then(|i| glyphs.get(i)), glyphs.get(at)) {
                (Some(l), Some(r)) => Ok((l.clone(), r.clone())),
                _ => Err("the row marks no pair".into()),
            }
        }));
    }
    let [left, right] = row.lines.first().map(Vec::as_slice).filter(|_| row.is_pair())? else { return None };
    Some(side_for_word(font, map, left).and_then(|l| side_for_word(font, map, right).map(|r| (l, r))))
}

/// The glyphs of one phrase line: a word that names a glyph is that glyph, any other word its
/// characters; two words of characters in a row get the space glyph (the glyph encoding U+0020)
/// between them. At most [`MAX_LINE_GLYPHS`] glyphs.
pub fn phrase_glyphs<S: AsRef<str>>(font: &Font, map: &HashMap<u32, &str>, words: &[S]) -> Result<Vec<String>, String> {
    let space = map.get(&0x20).map(|name| (*name).to_string());
    let mut out = Vec::new();
    let mut after_chars = false;
    for word in words {
        let word = word.as_ref();
        if font.glyph(word).is_some() {
            out.push(word.to_string());
            after_chars = false;
        } else {
            if after_chars && let Some(s) = &space {
                out.push(s.clone());
            }
            out.extend(glyphs_for_text(map, word)?);
            after_chars = true;
        }
        if out.len() > MAX_LINE_GLYPHS {
            return Err(format!("a line shows at most {MAX_LINE_GLYPHS} glyphs"));
        }
    }
    Ok(out)
}

/// The pairs of the rows among `rows` that have one ([`row_pair`]); the others are left out. `wanted` picks rows by index (every row when empty).
pub fn row_pairs(font: &Font, rows: &[PairListRow], wanted: &[usize]) -> Result<Vec<(String, String)>, String> {
    let map = char_map(font);
    let all: Vec<usize> = (0..rows.len()).collect();
    let picked = if wanted.is_empty() { all.as_slice() } else { wanted };
    let mut out = Vec::new();
    for &i in picked {
        let Some(found) = rows.get(i).and_then(|r| row_pair(font, &map, r)) else { continue };
        out.push(found.map_err(|e| format!("row {i}: {e}"))?);
    }
    if out.is_empty() {
        return Err("none of the rows is a pair".into());
    }
    Ok(out)
}

/// Most rows of the Kerning window `kerning.stepList` reads.
const MAX_WINDOW_ROWS: usize = 500_000;
/// Longest text `text.glyphsForString` reads, in bytes.
const MAX_PHRASE_BYTES: usize = 64 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "kerning.stepList",
            "Step Through Pair List",
            [],
            None,
            "{list?: \"pairs\"|\"phrases\"|\"window\" (default pairs), text?: pair-list text (pairs and phrases; default the built-in list), rows?: [{left, right}] (window: the rows the Kerning window lists), current?: {row, line?} (where the list stands; none: before the first row), direction?: \"next\"|\"previous\" (default next), index?: row (go to this row's first line instead of stepping)} where a step through a pair list or the Kerning window's rows lands and what it shows. A pair-list step goes through each row's lines before the next row; next on the last line and previous on the first stay where they are. A pair row shows its two sides (a glyph name, an @group, a single character a glyph encodes, or such a character with name suffixes or _ for a ligature); a phrase line shows its glyphs as text.glyphsForString reads them. In the text, \\uXXXX is a character; rows after a #KPL:P line are pairs, and rows after a #KPL:W line are texts whose first space marks the kerned pair, shown as a phrase with `mark`: the pair is the glyphs at mark-1 and mark. The Kerning window steps row by row and stops at either end → {list, row, line, lines, sourceLine: number|null, label, show: {kind: \"pair\", left, right} | {kind: \"phrase\", glyphs: [names], mark?: number}}",
            has_doc,
            step_list
        ),
        cmd!(
            query "text.glyphsForString",
            "Glyphs for Phrase",
            [],
            None,
            "{text: string (at most 64 KiB)} the glyphs a phrase line stands for: words are separated by white space; a word that names a glyph is that glyph, any other word maps character by character to the first glyph encoding each, and two such words in a row get the glyph encoding the space between them. A character no glyph encodes is refused; at most 1000 glyphs → {glyphs: [names], count}",
            has_doc,
            glyphs_for_string
        ),
    ]
}

/// The row and line a step goes to; `None` when the list has no rows. Next on the last line and
/// previous on the first stay where they are.
fn target(rows: &[PairListRow], current: Option<usize>, line: usize, forward: bool) -> Option<(usize, usize)> {
    let lines = |i: usize| rows.get(i).map_or(1, |r| r.lines.len().max(1));
    let last = rows.len().checked_sub(1)?;
    Some(match current.filter(|c| *c <= last) {
        None if forward => (0, 0),
        None => (last, lines(last) - 1),
        Some(c) if forward && line.saturating_add(1) < lines(c) => (c, line.saturating_add(1)),
        Some(c) if forward && c < last => (c + 1, 0),
        Some(c) if !forward && line > 0 => (c, line.min(lines(c)) - 1),
        Some(c) if !forward && c > 0 => (c - 1, lines(c - 1) - 1),
        Some(c) => (c, line.min(lines(c) - 1)),
    })
}

/// What one line of a row shows: a pair row its two sides, any other line its glyphs.
fn show_row(font: &Font, row: &PairListRow, line: usize) -> Result<Value, String> {
    let words = row.lines.get(line).ok_or("the row has no such line")?;
    let map = char_map(font);
    if let ([left, right], true) = (words.as_slice(), row.is_pair()) {
        let (left, right) = (side_for_word(font, &map, left)?, side_for_word(font, &map, right)?);
        return Ok(json!({"kind": "pair", "left": left, "right": right}));
    }
    let (glyphs, mark) = line_glyphs(font, &map, row, line)?;
    if glyphs.is_empty() {
        return Err("the line shows no glyph".into());
    }
    let mut out = json!({"kind": "phrase", "glyphs": glyphs});
    if let (Some(mark), Some(map)) = (mark, out.as_object_mut()) {
        map.insert("mark".into(), json!(mark));
    }
    Ok(out)
}

fn step_list(s: &mut Session, v: &Value) -> crate::Result<Value> {
    let p = Params::new("kerning.stepList", v)?;
    let list = p.opt_str("list")?.unwrap_or("pairs");
    let forward = match p.opt_str("direction")? {
        None | Some("next") => true,
        Some("previous") => false,
        Some(other) => return Err(p.bad(format!("`direction` must be next or previous, got `{}`", other.chars().take(40).collect::<String>()))),
    };
    let (current, line) = match p.opt_object("current")? {
        None => (None, 0),
        Some(c) => {
            let number = |key: &str| -> crate::Result<Option<usize>> {
                match c.get(key).filter(|v| !v.is_null()) {
                    None => Ok(None),
                    Some(v) => v
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .map(Some)
                        .ok_or_else(|| p.bad(format!("`current.{key}` must be a whole number from 0"))),
                }
            };
            (number("row")?, number("line")?.unwrap_or(0))
        }
    };
    let index = p.opt_int("index", 0, i64::MAX)?.and_then(|i| usize::try_from(i).ok());
    match list {
        "window" => {
            let rows = p.opt_array("rows")?.ok_or_else(|| p.bad("list window needs `rows`, the pairs the Kerning window lists"))?;
            if rows.len() > MAX_WINDOW_ROWS {
                return Err(p.bad(format!("`rows` holds {} rows; at most {MAX_WINDOW_ROWS} are read", rows.len())));
            }
            let last = rows.len().checked_sub(1).ok_or_else(|| p.bad("the Kerning window lists no pairs"))?;
            let at = match (index, current) {
                (Some(i), _) if i <= last => i,
                (Some(_), _) => {
                    return Err(p.bad(format!(
                        "the list has {} {rows}; `index` is out of range",
                        rows.len(),
                        rows = glyphcraft_model::noun(rows.len(), "row", "rows")
                    )));
                }
                (None, Some(i)) if forward => i.saturating_add(1).min(last),
                (None, Some(i)) => i.min(last).saturating_sub(1),
                (None, None) if forward => 0,
                (None, None) => last,
            };
            let row = rows.get(at).ok_or_else(|| p.bad("the Kerning window lists no such row"))?;
            let side = |key: &str| -> crate::Result<String> {
                let text = row.get(key).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`rows[{at}].{key}` must be a glyph name or @group")))?;
                Side::parse(text).map_err(|e| p.bad(format!("`rows[{at}].{key}`: {e}")))?;
                Ok(text.to_string())
            };
            let (left, right) = (side("left")?, side("right")?);
            let label = format!("{left} {right}");
            Ok(json!({"list": list, "row": at, "line": 0, "lines": 1, "sourceLine": null, "label": label,
                      "show": {"kind": "pair", "left": left, "right": right}}))
        }
        "pairs" | "phrases" => {
            let rows = match p.opt_str("text")? {
                Some(text) => parse_pair_list(text.as_bytes()).map_err(|e| p.bad(format!("`text`: {e}")))?,
                None => builtin(list == "pairs"),
            };
            let (row, line) = match index {
                Some(i) if i < rows.len() => (i, 0),
                Some(_) => {
                    return Err(p.bad(format!(
                        "the list has {} {rows}; `index` is out of range",
                        rows.len(),
                        rows = glyphcraft_model::noun(rows.len(), "row", "rows")
                    )));
                }
                None => target(&rows, current, line, forward).ok_or_else(|| p.bad("the list has no rows"))?,
            };
            let entry = rows.get(row).ok_or_else(|| p.bad("the list has no such row"))?;
            let font = s.font()?;
            let show = show_row(font, entry, line).map_err(|e| p.bad(format!("row {row} (line {} of the list): {e}", entry.line)))?;
            Ok(
                json!({"list": list, "row": row, "line": line, "lines": entry.lines.len(), "sourceLine": entry.line, "label": entry.label(), "show": show}),
            )
        }
        other => Err(p.bad(format!("`list` must be pairs, phrases or window, got `{}`", other.chars().take(40).collect::<String>()))),
    }
}

fn glyphs_for_string(s: &mut Session, v: &Value) -> crate::Result<Value> {
    let p = Params::new("text.glyphsForString", v)?;
    let text = p.str("text")?;
    if text.len() > MAX_PHRASE_BYTES {
        return Err(p.bad(format!("`text` is {} bytes long; at most {MAX_PHRASE_BYTES} are read", text.len())));
    }
    let font = s.font()?;
    let words: Vec<&str> = text.split_whitespace().collect();
    let glyphs = phrase_glyphs(font, &char_map(font), words.as_slice()).map_err(|e| p.bad(e))?;
    Ok(json!({"count": glyphs.len(), "glyphs": glyphs}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(row: &PairListRow) -> Vec<Vec<&str>> {
        row.lines.iter().map(|l| l.iter().map(String::as_str).collect()).collect()
    }

    #[test]
    fn a_pair_list_reads_pairs_phrases_and_line_breaks_and_skips_comments() {
        let text = "\u{feff}# kerning work\r\nA V\r\n\n%%FONTLAB\n@T @o\nHamburg\\nnonon\n  T  a  \n";
        let rows = parse_pair_list(text.as_bytes()).unwrap();
        assert_eq!(rows.iter().map(|r| r.line).collect::<Vec<_>>(), vec![2, 5, 6, 7]);
        assert_eq!(words(&rows[0]), vec![vec!["A", "V"]]);
        assert!(rows[0].is_pair() && rows[1].is_pair() && rows[3].is_pair());
        assert_eq!(words(&rows[2]), vec![vec!["Hamburg"], vec!["nonon"]]);
        assert!(!rows[2].is_pair());
        assert_eq!(rows[2].label(), "Hamburg \\n nonon");
    }

    #[test]
    fn a_pair_list_over_a_limit_or_without_rows_is_refused() {
        assert!(parse_pair_list(b"# only a comment\n\n").is_err());
        assert!(parse_pair_list(&[0x41, 0x20, 0xff, 0x0a]).unwrap_err().contains("line 1"));
        let many = "A V\n".repeat(MAX_PAIR_LIST_LINES + 1);
        assert!(parse_pair_list(many.as_bytes()).unwrap_err().contains("lines"));
        let wide = "a ".repeat(MAX_ROW_WORDS + 1);
        assert!(parse_pair_list(wide.as_bytes()).unwrap_err().contains("line 1"));
        assert!(parse_pair_list(&vec![b'a'; MAX_PAIR_LIST_BYTES + 1]).is_err());
    }

    #[test]
    fn the_builtin_lists_parse() {
        assert!(builtin(true).len() >= 20 && builtin(true).iter().all(PairListRow::is_pair));
        assert!(!builtin(false).is_empty() && builtin(false).iter().all(|r| !r.is_pair()));
    }
}
