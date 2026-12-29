//! Rules that are switched off: they stand in the code as comments, each line behind [`OFF`], and keep their
//! place, their name and every letter of their text.
//!
//! ```text
//! # GlyphCraft off: sub f' [quoteright quotedblright] by f.short;
//! ```
//!
//! A compiler sees a comment. [`uncover`] gives the reader the code with the marks blanked out, byte for byte as
//! long as the stored code, so that a rule that is off has its place, its language and its range like any other.
//! Only whole rules count: each must begin right behind a mark and end before the next live code. What else stands
//! behind a mark stays a comment.
//!
//! Where live code or another rule that is off follows the rule on its line, a line break is put behind the rule, and the first mark is
//! [`OFF_JOINED`]: switching the rule on takes the break out again.

use std::borrow::Cow;
use std::ops::Range;

use super::comments;
use crate::glyph_refs::{Kind, Tok, text, tokenize};

/// What both marks begin with.
pub(super) const OFF_WORD: &str = "# GlyphCraft off";
/// The mark before each line of a rule that is off.
pub const OFF: &str = "# GlyphCraft off:";
/// The first mark of a rule that shared its line with a rule or other code behind it.
pub const OFF_JOINED: &str = "# GlyphCraft off, joined:";

/// The mark a rule that is off begins behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Off {
    /// The mark with the space behind it.
    pub mark: Range<usize>,
    pub joined: bool,
}

/// The mark `line` begins with, and how long it is with the space behind it.
fn mark_of(line: &str) -> Option<(bool, usize)> {
    let (joined, mark) = if line.starts_with(OFF) { (false, OFF) } else { (true, OFF_JOINED) };
    let rest = line.strip_prefix(mark)?;
    Some((joined, mark.len().saturating_add(usize::from(rest.starts_with(' ')))))
}

/// `code` with the marks before its rules blanked out, and the marks in their order; `None` when no rule is off.
pub(super) fn uncover(code: &str) -> Option<(String, Vec<Off>)> {
    if !code.contains(OFF_WORD) {
        return None;
    }
    let toks = tokenize(code);
    let marked: Vec<Off> = comments(code, &toks)
        .into_iter()
        .filter_map(|c| {
            let (joined, size) = mark_of(code.get(c.clone())?)?;
            Some(Off { mark: c.start..c.start.saturating_add(size), joined })
        })
        .collect();
    let mut taken: Vec<Off> = Vec::new();
    let mut left = marked.as_slice();
    while let Some(first) = left.first() {
        // The marks up to the next live code.
        let live = toks.partition_point(|t| t.start < first.mark.start);
        let end = toks.get(live).map_or(code.len(), |t| t.start);
        let count = left.partition_point(|o| o.mark.start < end);
        let (run, rest) = left.split_at(count.max(1));
        taken.extend(whole_rules(code, run, end));
        left = rest;
    }
    if taken.is_empty() {
        return None;
    }
    Some((blanked(code, &taken)?, taken))
}

/// `code` as the reader sees it, with the rules that are off laid open: as long as `code`, byte for byte.
pub(crate) fn shown(code: &str) -> Cow<'_, str> {
    uncover(code).map_or(Cow::Borrowed(code), |(shown, _)| Cow::Owned(shown))
}

/// `code` with spaces for the marks.
fn blanked(code: &str, marks: &[Off]) -> Option<String> {
    let mut out = String::with_capacity(code.len());
    let mut copied = 0usize;
    for off in marks {
        out.push_str(code.get(copied..off.mark.start)?);
        out.extend(std::iter::repeat_n(' ', off.mark.len()));
        copied = off.mark.end;
    }
    out.push_str(code.get(copied..)?);
    Some(out)
}

/// The marks of `run` that stand before whole rules, up to the first that does not.
fn whole_rules(code: &str, run: &[Off], end: usize) -> Vec<Off> {
    let mut out: Vec<Off> = Vec::new();
    let Some(from) = run.first().map(|o| o.mark.start) else { return out };
    let Some(shown) = code.get(..end).and_then(|head| blanked(head, run)) else { return out };
    let Some(part) = shown.get(from..) else { return out };
    let toks = tokenize(part);
    let mut start = 0usize;
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Kind::Punct(b'{') => depth = depth.saturating_add(1),
            Kind::Punct(b'}') => match depth.checked_sub(1) {
                Some(less) => depth = less,
                None => return out,
            },
            Kind::Punct(b';') if depth == 0 => {
                let statement = toks.get(start..=i).unwrap_or_default();
                let (Some(first), true) = (statement.first(), is_rule(part, statement)) else { return out };
                let (first, last) = (from.saturating_add(first.start), from.saturating_add(t.end));
                if !run.iter().any(|o| o.mark.end == first) {
                    return out;
                }
                out.extend(run.iter().filter(|o| o.mark.end >= first && o.mark.start < last).cloned());
                start = i.saturating_add(1);
            }
            _ => {}
        }
    }
    out
}

/// Whether the statement is a rule, or a named lookup with nothing but rules and flags in it.
fn is_rule(code: &str, toks: &[Tok]) -> bool {
    let rule = |word: &str| {
        matches!(word, "sub" | "substitute" | "rsub" | "reversesub" | "ignore" | "pos" | "position" | "enum" | "enumerate" | "delete" | "del")
    };
    let word = |t: Option<&Tok>| t.map_or("", |t| text(code, t));
    let is = |t: Option<&Tok>, c: u8| t.is_some_and(|t| t.kind == Kind::Punct(c));
    if word(toks.first()) != "lookup" {
        return rule(word(toks.first()));
    }
    if !is(toks.get(2), b'{') {
        // `lookup x;`
        return toks.len() == 3;
    }
    let Some(close) = toks.iter().position(|t| t.kind == Kind::Punct(b'}')) else { return false };
    let inside = toks.get(3..close).unwrap_or_default();
    let ends = close.saturating_add(3) == toks.len();
    ends && inside.split(|t| t.kind == Kind::Punct(b';')).all(|s| s.is_empty() || word(s.first()) == "lookupflag" || rule(word(s.first())))
}

/// The lines of `text`, each with its line break.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut left = text;
    std::iter::from_fn(move || {
        if left.is_empty() {
            return None;
        }
        let at = left.find(['\n', '\r']).map_or(left.len(), |i| {
            let both = left.get(i..).is_some_and(|rest| rest.starts_with("\r\n"));
            i.saturating_add(if both { 2 } else { 1 })
        });
        let (line, rest) = left.split_at_checked(at)?;
        left = rest;
        Some(line)
    })
}

/// The text of a rule with a mark before each of its lines; `joined`: live code follows it on its line.
pub(super) fn cover(text: &str, joined: bool) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(OFF_JOINED.len()));
    for (n, line) in lines(text).enumerate() {
        let body = line.trim_start();
        if body.is_empty() || (n > 0 && body.starts_with('#')) {
            out.push_str(line);
            continue;
        }
        out.push_str(line.get(..line.len().saturating_sub(body.len())).unwrap_or_default());
        out.push_str(if n == 0 && joined { OFF_JOINED } else { OFF });
        out.push(' ');
        out.push_str(body);
    }
    out
}

/// The text of a rule without the marks before its lines.
pub fn bare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in lines(text) {
        let body = line.trim_start();
        let size = mark_of(body).map_or(0, |(_, size)| size);
        out.push_str(line.get(..line.len().saturating_sub(body.len())).unwrap_or_default());
        out.push_str(body.get(size..).unwrap_or_default());
    }
    out
}

/// How long the mark is that `text` begins with.
pub(super) fn mark_len(text: &str) -> usize {
    mark_of(text).map_or(0, |(_, size)| size)
}
