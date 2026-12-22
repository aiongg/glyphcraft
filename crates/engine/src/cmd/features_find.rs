//! Find and replace in feature code (Font Info › Features find bar, M8.27).
//!
//! Commands: `font.features.find`, `font.features.replace`. Rows: `spec/inventory/06-font-info.toml`.
//!
//! The query is plain text unless `regex` is set. Both forms compile to one regular expression of
//! the `regex` crate, which finds one match in time linear in the text and never backtracks; the
//! pattern's length and compiled size are capped, so a hostile pattern is refused rather than run. A
//! pattern whose every match reads to the end of a long line (`.*x|a`) takes longer with each match:
//! the search stops between two matches when the command is cancelled. A match of
//! no characters is skipped. Whole Word keeps a match only when no name character (a letter, a
//! digit, `_` or `.`) touches either end. The scope is one entry when `kind` and `name` are given
//! (in `code`, the editor's unsaved text, when that is given too), else every entry in sidebar
//! order: prefixes, classes, features.
//!
//! Replace All over every entry is one undo step and leaves automatic entries alone (they are
//! regenerated from the font, so an edit there would not last); they are listed as skipped.

use std::sync::Arc;

use glyphcraft_features::{EntryKind, EntryRef, MAX_ENTRY_BYTES};
use glyphcraft_model::Features;
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};

use super::features::{entry_param, group, kind_name, snippet_mut};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most bytes of a query.
pub const MAX_QUERY_BYTES: usize = 1_000;
/// Most bytes of a replacement.
pub const MAX_REPLACEMENT_BYTES: usize = 64 * 1024;
/// Most matches one find lists.
pub const MAX_MATCHES: usize = 10_000;
/// Most parts of replacements one Replace All writes (a replacement has one more part for each group it takes).
const MAX_REPLACED_PARTS: usize = 20_000_000;
/// Most bytes the compiled pattern may take.
const MAX_PATTERN_SIZE: usize = 1 << 20;
/// The groups in sidebar order.
const ORDER: [EntryKind; 3] = [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.features.find",
            "Find in Feature Code",
            [],
            None,
            "{query: string (at most 1,000 bytes), matchCase?: bool (default false), wholeWord?: bool (default false), regex?: bool (default false: the query is plain text), kind?: \"prefix\"|\"class\"|\"feature\", name?: string, index?: number, code?: string} the matches of the query, as the find bar lists them: in the entry `kind` and `name` (in `code`, the editor's unsaved text, when given), else in every entry in sidebar order. Whole Word keeps a match no letter, digit, `_` or `.` touches; an empty match is skipped. A regular expression runs in linear time; an invalid or oversized one is refused. At most 10,000 matches → {matches: [{kind, name, index, start, end, line}] (start and end are byte offsets of the entry's code, line counts from 1), count, truncated}",
            has_doc,
            find
        ),
        cmd!(
            "font.features.replace",
            "Replace in Feature Code",
            [],
            None,
            "{query: string (at most 1,000 bytes), matchCase?: bool, wholeWord?: bool, regex?: bool, replacement: string (at most 64 KB; with regex, $1, ${name} and \\1 take a group and \\\\ is one backslash), all?: bool (default false), kind?: \"prefix\"|\"class\"|\"feature\", name?: string, index?: number, code?: string, start?: number} replace the match that begins at byte `start` of the entry `kind` and `name` (Replace), or every match in that entry or, without `kind` and `name`, in every entry (Replace All). With `code` the entry's text is the editor's unsaved text, and the result is stored. One undo step. Replace All over every entry leaves automatic entries alone and lists them as skipped; naming an automatic entry is refused. Refused: no match at `start`, an invalid pattern, a result over 4 MB in one entry → {replaced: number of matches replaced, entries: [{kind, name, index, count}], skipped: [{kind, name, index}], caret?: byte offset after the replacement (Replace)}",
            has_doc,
            replace
        ),
    ]
}

/// A compiled query.
pub(crate) struct Search {
    regex: Regex,
    whole_word: bool,
    /// The replacement expands `$1`, `${name}` and `\1`.
    expands: bool,
}

/// Whether `c` may be part of a glyph, class or lookup name, for Whole Word.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

impl Search {
    /// The query of the parameters `query`, `matchCase`, `wholeWord` and `regex`.
    pub(crate) fn parse(p: &Params) -> Result<Search> {
        let query = p.str("query")?;
        if query.is_empty() {
            return Err(p.bad("`query` is empty"));
        }
        if query.len() > MAX_QUERY_BYTES {
            return Err(p.bad(format!("`query` has {} bytes, more than {MAX_QUERY_BYTES}", query.len())));
        }
        let match_case = p.bool_or("matchCase", false)?;
        let whole_word = p.bool_or("wholeWord", false)?;
        let regex = p.bool_or("regex", false)?;
        let pattern = if regex { glyphcraft_glyphquery::ascii_classes(query).into_owned() } else { regex::escape(query) };
        let compiled = RegexBuilder::new(&pattern)
            .case_insensitive(!match_case)
            .size_limit(MAX_PATTERN_SIZE)
            .dfa_size_limit(MAX_PATTERN_SIZE)
            .build()
            .map_err(|e| p.bad(format!("the query is not a regular expression this editor can run: {e}")))?;
        Ok(Search { regex: compiled, whole_word, expands: regex })
    }

    /// Whether the match `start..end` of `text` counts.
    fn keeps(&self, text: &str, start: usize, end: usize) -> bool {
        if start == end {
            return false;
        }
        if !self.whole_word {
            return true;
        }
        let before = text.get(..start).and_then(|s| s.chars().next_back());
        let after = text.get(end..).and_then(|s| s.chars().next());
        !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
    }

    /// The matches of `text` as byte ranges, at most `room` of them; the second value is whether more were left.
    /// Non-overlapping, left to right, in one pass. Fails when the command is cancelled.
    pub(crate) fn matches(&self, text: &str, room: usize) -> Result<(Vec<(usize, usize)>, bool)> {
        let mut out = Vec::new();
        for m in self.regex.find_iter(text) {
            crate::work::check()?;
            if !self.keeps(text, m.start(), m.end()) {
                continue;
            }
            if out.len() >= room {
                return Ok((out, true));
            }
            out.push((m.start(), m.end()));
        }
        Ok((out, false))
    }

    /// `text` with its matches replaced by `replacement`: every one, or only the one that begins at `only_at`. Returns
    /// the new text, the number replaced and the byte offset after the last replacement. A result over
    /// [`MAX_ENTRY_BYTES`] is refused as soon as it grows past it.
    fn replace(&self, p: &Params, text: &str, replacement: &str, only_at: Option<usize>) -> Result<(String, usize, usize)> {
        let too_big = || p.bad(format!("the replaced code would have more than the {MAX_ENTRY_BYTES} bytes one entry may hold"));
        let parts = if self.expands { replacement_parts(replacement).len().saturating_add(numbered(replacement).count()) } else { 1 };
        let mut written = 0usize;
        // How many places of the replacement may each take as much text as a match.
        let mut references = 0;
        if self.expands {
            let groups = self.regex.captures_len();
            if let Some(missing) = numbered(replacement).find(|n| *n >= groups) {
                return Err(
                    p.bad(format!("`replacement` refers to group \\{missing}, which the pattern does not have (write `\\\\` for a backslash)"))
                );
            }
            references = replacement.matches('$').count().saturating_add(numbered(replacement).count());
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut count = 0;
        let mut caret = 0;
        for caps in self.regex.captures_iter(text) {
            crate::work::check()?;
            let Some(m) = caps.get(0) else { continue };
            if !self.keeps(text, m.start(), m.end()) || only_at.is_some_and(|at| at != m.start()) {
                continue;
            }
            out.push_str(text.get(last..m.start()).unwrap_or_default());
            written = written.saturating_add(parts);
            if written > MAX_REPLACED_PARTS {
                return Err(p.bad("the replacement takes too many groups for this many matches"));
            }
            // A group can hold the whole match, so the size is bounded before the text is written.
            if m.len().saturating_mul(references).saturating_add(out.len()) > MAX_ENTRY_BYTES {
                return Err(too_big());
            }
            if self.expands {
                expand(&caps, replacement, &mut out);
            } else {
                out.push_str(replacement);
            }
            caret = out.len();
            last = m.end();
            count += 1;
            if out.len() > MAX_ENTRY_BYTES {
                return Err(too_big());
            }
            if only_at.is_some() {
                break;
            }
        }
        out.push_str(text.get(last..).unwrap_or_default());
        if out.len() > MAX_ENTRY_BYTES {
            return Err(too_big());
        }
        Ok((out, count, caret))
    }
}

/// The parts of a replacement between its backslashes: `\N` (one digit) is group N, `\\` one
/// backslash, and a backslash before anything else stays, as glyph names are written with one.
fn parts(replacement: &str) -> impl Iterator<Item = (&str, Option<usize>)> {
    let mut rest = Some(replacement);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some((before, after)) = text.split_once('\\') else {
            rest = None;
            return Some((text, None));
        };
        let next = after.chars().next();
        if let Some(digit) = next.and_then(|c| c.to_digit(10)) {
            rest = after.get(1..);
            return Some((before, usize::try_from(digit).ok()));
        }
        // The backslash that stays is the last byte of this part.
        let kept = text.get(..before.len().saturating_add(1)).unwrap_or(before);
        rest = if next == Some('\\') { after.get(1..) } else { Some(after) };
        Some((kept, None))
    })
}

/// The group numbers a replacement names as `\N`.
fn numbered(replacement: &str) -> impl Iterator<Item = usize> {
    parts(replacement).filter_map(|(_, group)| group)
}

/// Writes `replacement` for the match `caps`: [`parts`], with `$1` and `${name}` in the text.
fn expand(caps: &regex::Captures<'_>, replacement: &str, out: &mut String) {
    for (text, group) in parts(replacement) {
        // A kept backslash ends its part, so `$` references never span two parts.
        caps.expand(text, out);
        if let Some(n) = group {
            out.push_str(caps.get(n).map_or("", |m| m.as_str()));
        }
    }
}

/// `replacement` cut so that each part takes at most one group; expanded one after the other the parts give what the whole
/// gives.
fn replacement_parts(replacement: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = replacement;
    while !rest.is_empty() {
        let end = if rest.starts_with("$$") {
            2
        } else if let Some(close) = rest.strip_prefix("${").and_then(|r| r.find('}')) {
            close + 3
        } else {
            let skip = usize::from(rest.starts_with('$'));
            rest.get(skip..).and_then(|r| r.find('$')).map_or(rest.len(), |i| i + skip)
        };
        let Some((part, tail)) = rest.split_at_checked(end) else {
            parts.push(rest);
            break;
        };
        parts.push(part);
        rest = tail;
    }
    parts
}

/// The entry the parameters name, when they name one (`kind` given). `name`, `index` or `code` without `kind` is refused:
/// taken for every entry, Replace All would change code the caller did not mean.
fn scope(p: &Params, f: &Features) -> Result<Option<EntryRef>> {
    if p.get("kind").is_none() {
        return match ["name", "index", "code"].into_iter().find(|key| p.get(key).is_some()) {
            Some(key) => Err(p.bad(format!("`{key}` needs the entry it belongs to (`kind`, `name`)"))),
            None => Ok(None),
        };
    }
    entry_param(p, f).map(Some)
}

/// Every entry of `f`, in sidebar order.
pub(super) fn every_entry(f: &Features) -> Vec<EntryRef> {
    ORDER.iter().flat_map(|kind| (0..group(f, *kind).len()).map(|index| EntryRef { kind: *kind, index })).collect()
}

pub(super) fn entry_json(f: &Features, r: EntryRef) -> Value {
    let name = group(f, r.kind).get(r.index).map(|e| e.name.as_str()).unwrap_or_default();
    json!({ "kind": kind_name(r.kind), "name": name, "index": r.index })
}

/// The code `code` names, checked against the entry size cap.
pub(super) fn unsaved_code<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    let code = p.opt_str("code")?;
    if let Some(c) = code
        && c.len() > MAX_ENTRY_BYTES
    {
        return Err(p.bad(format!("`code` has {} bytes, more than the {MAX_ENTRY_BYTES} one entry may hold", c.len())));
    }
    Ok(code)
}

// ── font.features.find ───────────────────────────────────────────────────────────────────────────

fn find(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.find", raw)?;
    let search = Search::parse(&p)?;
    let f = &s.font()?.features;
    let code = unsaved_code(&p)?;
    let target = scope(&p, f)?;
    let only = target.is_some();
    let entries: Vec<EntryRef> = match target {
        Some(r) => vec![r],
        None => every_entry(f),
    };
    let mut matches = Vec::new();
    let mut truncated = false;
    for r in entries {
        let Some(e) = group(f, r.kind).get(r.index) else { continue };
        let text = if only { code.unwrap_or(&e.code) } else { &e.code };
        let (found, more) = search.matches(text, MAX_MATCHES.saturating_sub(matches.len()))?;
        let mut line = 1usize;
        let mut counted = 0usize;
        for (start, end) in found {
            line += text.get(counted..start).map_or(0, |s| s.bytes().filter(|b| *b == b'\n').count());
            counted = start;
            matches.push(json!({ "kind": kind_name(r.kind), "name": e.name, "index": r.index, "start": start, "end": end, "line": line }));
        }
        if more {
            truncated = true;
            break;
        }
    }
    Ok(json!({ "count": matches.len(), "matches": matches, "truncated": truncated }))
}

// ── font.features.replace ────────────────────────────────────────────────────────────────────────

fn replace(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.replace", raw)?;
    let search = Search::parse(&p)?;
    let replacement = p.str("replacement")?;
    if replacement.len() > MAX_REPLACEMENT_BYTES {
        return Err(p.bad(format!("`replacement` has {} bytes, more than {MAX_REPLACEMENT_BYTES}", replacement.len())));
    }
    let all = p.bool_or("all", false)?;
    let start = p.opt_int("start", 0, MAX_ENTRY_BYTES as i64)?.map(|i| i as usize);
    let f = &s.font()?.features;
    let target = scope(&p, f)?;
    let code = unsaved_code(&p)?;
    if !all && (target.is_none() || start.is_none()) {
        return Err(p.bad("Replace needs the entry (`kind`, `name`) and the match's `start`; set `all` to replace every match"));
    }
    let only_at = if all { None } else { start };
    let mut changes: Vec<(EntryRef, String, usize)> = Vec::new();
    let mut skipped = Vec::new();
    let mut caret = None;
    let refs: Vec<EntryRef> = match target {
        Some(r) => vec![r],
        None => every_entry(f),
    };
    for r in refs {
        let Some(e) = group(f, r.kind).get(r.index) else { continue };
        if e.automatic {
            if target.is_some() {
                return Err(p.bad(format!(
                    "the {} `{}` is generated automatically: turn off Generate Feature Automatically to edit its code",
                    kind_name(r.kind),
                    e.name
                )));
            }
            skipped.push(entry_json(f, r));
            continue;
        }
        let text = if target.is_some() { code.unwrap_or(&e.code) } else { &e.code };
        let (next, count, after) = search.replace(&p, text, replacement, only_at)?;
        if !all && count == 0 {
            return Err(p.bad(format!("no match of the query begins at byte {} of the {} `{}`", start.unwrap_or(0), kind_name(r.kind), e.name)));
        }
        if !all {
            caret = Some(after);
        }
        if count > 0 || (code.is_some() && next != e.code) {
            changes.push((r, next, count));
        }
    }
    let entries: Vec<Value> = changes
        .iter()
        .map(|(r, _, count)| {
            let mut v = entry_json(f, *r);
            if let Some(o) = v.as_object_mut() {
                o.insert("count".into(), json!(count));
            }
            v
        })
        .collect();
    let replaced: usize = changes.iter().map(|(_, _, count)| count).sum();
    if !changes.is_empty() {
        let command = p.command();
        let label = if all { "Replace All in Feature Code" } else { "Replace in Feature Code" };
        s.edit(label, |font| {
            let features = Arc::make_mut(&mut font.features);
            for (r, text, _) in changes {
                snippet_mut(features, r, command)?.code = text;
            }
            Ok(())
        })?;
    }
    let mut reply = json!({ "replaced": replaced, "entries": entries, "skipped": skipped });
    if let (Some(c), Some(o)) = (caret, reply.as_object_mut()) {
        o.insert("caret".into(), json!(c));
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str, regex: bool, whole_word: bool) -> Search {
        let raw = json!({ "query": query, "regex": regex, "wholeWord": whole_word });
        let p = Params::new("font.features.find", &raw).unwrap();
        Search::parse(&p).unwrap()
    }

    #[test]
    fn whole_word_skips_a_match_inside_a_glyph_name() {
        let s = search("a", false, true);
        assert_eq!(s.matches("sub a a.sc ba by a;", 100).unwrap().0, vec![(4, 5), (17, 18)]);
    }

    #[test]
    fn a_pattern_that_matches_nothing_finds_no_empty_matches_and_large_text_stays_linear() {
        let s = search("x*", true, false);
        assert!(s.matches("abc", 100).unwrap().0.is_empty());
        let s = search("(a|aa)*b", true, false);
        let hostile = "a".repeat(1 << 20);
        let started = std::time::Instant::now();
        assert!(s.matches(&hostile, 100).unwrap().0.is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_replacement_in_parts_expands_as_the_whole_does() {
        let regex = Regex::new("(?P<first>a)(b)").unwrap();
        let caps = regex.captures("ab").unwrap();
        for replacement in ["", "x", "$1", "é$1é$2", "$$1", "$$$1", "${first}$first ${2}", "${a$b}$1", "${1", "$", "$$", "$ $1x"] {
            let (mut whole, mut parts) = (String::new(), String::new());
            caps.expand(replacement, &mut whole);
            replacement_parts(replacement).iter().for_each(|part| caps.expand(part, &mut parts));
            assert_eq!(parts, whole, "{replacement}");
        }
    }

    #[test]
    fn groups_that_take_no_text_count_as_parts_in_either_spelling() {
        let raw = json!({});
        let p = Params::new("font.features.replace", &raw).unwrap();
        let s = search("()a", true, false);
        let text = "a".repeat(MAX_REPLACED_PARTS / 20_000 + 1);
        for group in ["$1", r"\1"] {
            let e = s.replace(&p, &text, &group.repeat(20_000), None).unwrap_err().to_string();
            assert!(e.contains("too many groups"), "{group}: {e}");
        }
    }

    #[test]
    fn an_oversized_pattern_is_refused() {
        let raw = json!({ "query": "a{1000}{1000}", "regex": true });
        let p = Params::new("font.features.find", &raw).unwrap();
        assert!(Search::parse(&p).is_err());
    }
}
