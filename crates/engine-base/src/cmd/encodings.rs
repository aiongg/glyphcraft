//! Part of `cmd::encodings`: what more than one area uses of it.

use std::collections::BTreeMap;

use glyphcraft_model::glyphdata::validate;
use glyphcraft_model::{Glyph, MAX_NAME_LEN, Shape};

use super::*;

/// Largest encoding or name-list file read.
pub const MAX_FILE_BYTES: usize = 8 << 20;
/// Most lines in an encoding or name-list file.
pub const MAX_LINES: usize = 300_000;

/// Most entries in a name list (code points and bare names together).
pub const MAX_NAMES: usize = 200_000;
/// Longest title read from a file header, in bytes.
pub const MAX_TITLE_BYTES: usize = 256;

/// `bytes` as text: strict UTF-8 without a byte-order mark, within the size limit.
pub fn decode<'a>(bytes: &'a [u8], what: &str) -> std::result::Result<&'a str, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!("the {what} is {} bytes long; at most {MAX_FILE_BYTES} are read", bytes.len()));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let line = bytes.get(..e.valid_up_to()).map_or(1, |ok| ok.iter().filter(|b| **b == b'\n').count() + 1);
        format!("the {what} is not UTF-8 text (line {line})")
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// The lines of `text` numbered from 1, refusing more than [`MAX_LINES`].
pub fn numbered_lines<'a>(text: &'a str, what: &str) -> std::result::Result<Vec<(usize, &'a str)>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i >= MAX_LINES {
            return Err(format!("the {what} has more than {MAX_LINES} lines"));
        }
        out.push((i + 1, line));
    }
    Ok(out)
}

/// The title of a `%%FONTLAB <kind>: …` header line, after its `;` when there is one.
pub fn header_title(line: &str, kinds: &[&str]) -> std::result::Result<Option<String>, String> {
    let upper = line.to_ascii_uppercase();
    for kind in kinds {
        let prefix = format!("%%FONTLAB {kind}:"); // brand-ok: the file-format key
        if upper.starts_with(&prefix) {
            let rest = line.get(prefix.len()..).unwrap_or("");
            let title = rest.split_once(';').map_or(rest, |(_, t)| t).trim();
            if title.len() > MAX_TITLE_BYTES {
                return Err(format!("the title is longer than {MAX_TITLE_BYTES} bytes"));
            }
            return Ok((!title.is_empty()).then(|| title.to_string()));
        }
    }
    Ok(None)
}

/// A line without its comment (from the first `%` or `#`).
pub fn without_comment(line: &str) -> &str {
    line.find(['%', '#']).and_then(|i| line.get(..i)).unwrap_or(line).trim()
}

/// A Unicode scalar value written `U+00C0` or `0x00C0`.
pub fn code_point(token: &str) -> Option<u32> {
    let hex =
        token.strip_prefix("U+").or_else(|| token.strip_prefix("u+")).or_else(|| token.strip_prefix("0x")).or_else(|| token.strip_prefix("0X"))?;
    if !(1..=6).contains(&hex.len()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().filter(|cp| char::from_u32(*cp).is_some())
}

/// Hexadecimal code point digits, as the Adobe Glyph List writes them (`00C0`).
fn bare_code_point(token: &str) -> Option<u32> {
    if !(4..=6).contains(&token.len()) {
        return None;
    }
    u32::from_str_radix(token, 16).ok().filter(|cp| char::from_u32(*cp).is_some())
}

/// A glyph name the naming rules accept, at most [`MAX_NAME_LEN`] bytes.
pub fn glyph_name(token: &str) -> std::result::Result<String, String> {
    if token.len() > MAX_NAME_LEN {
        return Err(format!("a glyph name is longer than {MAX_NAME_LEN} bytes"));
    }
    validate(token, false).map_err(|e| format!("`{token}` is not a glyph name: {e}"))?;
    Ok(token.to_string())
}

// ── Name lists ──────────────────────────────────────────────────────────────────────────────────

/// A name list: names by code point, and names given without one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameList {
    pub title: Option<String>,
    pub names: BTreeMap<u32, String>,
    pub bare: Vec<String>,
}

/// Reads a name list (see the module docs for its line forms).
pub fn parse_namelist(bytes: &[u8]) -> std::result::Result<NameList, String> {
    let text = decode(bytes, "name list")?;
    let mut list = NameList::default();
    let mut entries = 0usize;
    for (n, raw) in numbered_lines(text, "name list")? {
        let at_line = |e: String| format!("line {n}: {e}");
        let trimmed = raw.trim();
        if trimmed.starts_with("%%") {
            if list.title.is_none() {
                list.title = header_title(trimmed, &["NAMETABLE"]).map_err(at_line)?;
            }
            continue;
        }
        let line = without_comment(trimmed);
        if line.is_empty() || line.get(..5).is_some_and(|k| k.eq_ignore_ascii_case("lang:")) {
            continue;
        }
        if line.get(..6).is_some_and(|k| k.eq_ignore_ascii_case("based:")) {
            return Err(at_line("this list extends another one (`Based:`), which is not supported; give the full list".into()));
        }
        entries += 1;
        if entries > MAX_NAMES {
            return Err(format!("the name list has more than {MAX_NAMES} entries"));
        }
        if let Some((name, codes)) = line.split_once(';') {
            let name = glyph_name(name.trim()).map_err(at_line)?;
            let codes: Vec<&str> = codes.split_whitespace().take(2).collect();
            match codes.as_slice() {
                [one] => {
                    let cp = bare_code_point(one).ok_or_else(|| at_line(format!("`{one}` is not a code point")))?;
                    list.names.entry(cp).or_insert(name);
                }
                // A name for a sequence of characters names no single code point.
                [_, _] => {}
                _ => return Err(at_line("a code point must follow the `;`".into())),
            }
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().take(3).collect();
        match tokens.as_slice() {
            [one] => list.bare.push(glyph_name(one).map_err(at_line)?),
            [code, name] => {
                let cp = code_point(code).ok_or_else(|| at_line(format!("`{code}` is not a code point (write it as 0x00C0 or U+00C0)")))?;
                let name = glyph_name(name).map_err(at_line)?;
                list.names.entry(cp).or_insert(name);
            }
            _ => return Err(at_line("expected a code point and a name".into())),
        }
    }
    Ok(list)
}

/// What a glyph set file lists.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GlyphSetLines {
    pub code_points: Vec<u32>,
    pub names: Vec<String>,
}

/// Reads a glyph set file: a name list ([`parse_namelist`]), where a line may also be a code
/// point alone (`U+00C0`).
pub fn parse_glyph_set(bytes: &[u8]) -> std::result::Result<GlyphSetLines, String> {
    let text = decode(bytes, "glyph set")?;
    let mut out = GlyphSetLines::default();
    let mut rest = String::new();
    for (_, line) in numbered_lines(text, "glyph set")? {
        // Each line stays, emptied when it is read here, so the list's line numbers hold.
        match code_point(without_comment(line.trim())) {
            Some(cp) => out.code_points.push(cp),
            None => rest.push_str(line),
        }
        rest.push('\n');
    }
    if out.code_points.len() > MAX_NAMES {
        return Err(format!("the glyph set has more than {MAX_NAMES} entries"));
    }
    let list = parse_namelist(rest.as_bytes())?;
    out.code_points.extend(list.names.into_keys());
    out.names = list.bare;
    Ok(out)
}
