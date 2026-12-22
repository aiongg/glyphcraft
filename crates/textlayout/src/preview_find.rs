//! Find and replace in the Text Preview's text, and base-direction ranges kept through edits.
//!
//! Ported from the window's Text Preview shell so every front end finds, replaces and keeps ranges the same way.
//! All positions are character (Unicode scalar) indexes; a line break is one character.
//!
//! The search holds plain characters and pattern tokens: `\s` any space (white space other than a line break),
//! `\d` any digit, `\l` any letter, `\n` a line end, and `\\` a backslash. Each token matches one character.
//! Matches are leftmost and do not overlap. Everything here takes untrusted text and queries: the work is bounded
//! by the text's length times the query's length over 64, and a replacement is refused before it is built when the
//! result would pass the limit.

use std::collections::HashMap;

use crate::MAX_PREVIEW_ITEMS;
use crate::bidi::MAX_EMBEDDINGS;

/// Longest search or replacement, in characters.
pub const MAX_QUERY_CHARS: usize = 1_000;
/// Most characters the preview holds.
pub const MAX_CHARS: usize = MAX_PREVIEW_ITEMS;
/// Most runs with their own writing direction.
pub const MAX_RUNS: usize = MAX_EMBEDDINGS;

/// A pattern token of the search: it matches one character of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pattern {
    /// White space other than a line break.
    Space,
    Digit,
    Letter,
    LineEnd,
}

impl Pattern {
    pub const ALL: [Pattern; 4] = [Pattern::Space, Pattern::Digit, Pattern::Letter, Pattern::LineEnd];

    pub fn name(self) -> &'static str {
        match self {
            Pattern::Space => "space",
            Pattern::Digit => "digit",
            Pattern::Letter => "letter",
            Pattern::LineEnd => "lineEnd",
        }
    }

    pub fn from_name(name: &str) -> Option<Pattern> {
        Pattern::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The token the search holds.
    pub fn token(self) -> &'static str {
        match self {
            Pattern::Space => "\\s",
            Pattern::Digit => "\\d",
            Pattern::Letter => "\\l",
            Pattern::LineEnd => "\\n",
        }
    }

    fn from_letter(c: char) -> Option<Pattern> {
        match c {
            's' => Some(Pattern::Space),
            'd' => Some(Pattern::Digit),
            'l' => Some(Pattern::Letter),
            'n' => Some(Pattern::LineEnd),
            _ => None,
        }
    }

    fn matches(self, c: char) -> bool {
        match self {
            Pattern::Space => c.is_whitespace() && c != '\n',
            Pattern::Digit => c.is_numeric(),
            Pattern::Letter => c.is_alphabetic(),
            Pattern::LineEnd => c == '\n',
        }
    }
}

/// One element of a search: a character, or a pattern token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Element {
    Char(char),
    Pattern(Pattern),
}

/// The elements of `query`: `\\` is a backslash, `\` before `s`, `d`, `l` or `n` a pattern token, and any other
/// backslash itself.
fn elements(query: &str) -> Vec<Element> {
    let mut out = Vec::new();
    let mut chars = query.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(Element::Char(c));
            continue;
        }
        let element = match chars.peek().copied() {
            Some('\\') => Some(Element::Char('\\')),
            Some(letter) => Pattern::from_letter(letter).map(Element::Pattern),
            None => None,
        };
        match element {
            Some(e) => {
                chars.next();
                out.push(e);
            }
            None => out.push(Element::Char('\\')),
        }
    }
    out
}

/// The characters one match of `query` spans: each pattern token matches one.
pub fn match_len(query: &str) -> usize {
    elements(query).len()
}

/// What a search matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Matching {
    /// Anywhere.
    #[default]
    Contains,
    /// Where no word character comes just before.
    StartsWith,
    /// Where no word character comes just before or after.
    FullWord,
}

impl Matching {
    pub const ALL: [Matching; 3] = [Matching::Contains, Matching::StartsWith, Matching::FullWord];

    pub fn name(self) -> &'static str {
        match self {
            Matching::Contains => "contains",
            Matching::StartsWith => "startsWith",
            Matching::FullWord => "fullWord",
        }
    }

    pub fn from_name(name: &str) -> Option<Matching> {
        Matching::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The start of every match of `query` in `text`, without overlaps, as character indexes. The query's pattern tokens
/// match one character of their kind.
pub fn find_matches(text: &str, query: &str, ignore_case: bool, matching: Matching) -> Vec<usize> {
    let fold = |c: char| if ignore_case { c.to_lowercase().next().unwrap_or(c) } else { c };
    let needle: Vec<Element> = elements(query)
        .into_iter()
        .map(|e| match e {
            Element::Char(c) => Element::Char(fold(c)),
            other => other,
        })
        .collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = text.chars().map(fold).collect();
    let word = |i: Option<usize>| i.and_then(|i| hay.get(i)).is_some_and(|c| c.is_alphanumeric() || *c == '_');
    let mut out = Vec::new();
    // The end of the last match kept: matches do not overlap, and the leftmost one wins.
    let mut free = 0;
    for start in occurrences(&hay, &needle) {
        if start < free {
            continue;
        }
        let end = start + needle.len();
        let starts = !word(start.checked_sub(1));
        let ends = !word(Some(end));
        let ok = match matching {
            Matching::Contains => true,
            Matching::StartsWith => starts,
            Matching::FullWord => starts && ends,
        };
        if ok {
            out.push(start);
            free = end;
        }
    }
    out
}

/// The start of every occurrence of `needle` in `hay`, overlapping ones included, in order. Bit-parallel
/// (shift-and), so a hostile query costs the text's length times the query's length over 64, at most.
fn occurrences(hay: &[char], needle: &[Element]) -> Vec<usize> {
    let Some(last) = needle.len().checked_sub(1) else { return Vec::new() };
    let words = needle.len().div_ceil(64);
    // For each character and each pattern: the bits of the needle's elements it matches.
    let mut literal: HashMap<char, Vec<u64>> = HashMap::new();
    let mut patterns: Vec<(Pattern, Vec<u64>)> = Vec::new();
    for (i, e) in needle.iter().enumerate() {
        let mask = match e {
            Element::Char(c) => Some(literal.entry(*c).or_insert_with(|| vec![0; words])),
            Element::Pattern(p) => {
                let at = match patterns.iter().position(|(q, _)| q == p) {
                    Some(at) => at,
                    None => {
                        patterns.push((*p, vec![0; words]));
                        patterns.len() - 1
                    }
                };
                patterns.get_mut(at).map(|(_, m)| m)
            }
        };
        if let Some(word) = mask.and_then(|m| m.get_mut(i / 64)) {
            *word |= 1 << (i % 64);
        }
    }
    let (last_word, last_bit) = (last / 64, 1u64 << (last % 64));
    let mut state = vec![0u64; words];
    let mut mask = vec![0u64; words];
    let mut out = Vec::new();
    for (i, c) in hay.iter().enumerate() {
        mask.iter_mut().for_each(|m| *m = 0);
        let sources = literal.get(c).into_iter().chain(patterns.iter().filter(|(p, _)| p.matches(*c)).map(|(_, m)| m));
        for source in sources {
            for (m, s) in mask.iter_mut().zip(source) {
                *m |= s;
            }
        }
        // Every partial match moves on one element, and a new one starts here.
        let mut carry = 1u64;
        for (s, m) in state.iter_mut().zip(&mask) {
            let next = *s >> 63;
            *s = ((*s << 1) | carry) & m;
            carry = next;
        }
        if state.get(last_word).is_some_and(|s| s & last_bit != 0) {
            out.push((i + 1).saturating_sub(needle.len()));
        }
    }
    out
}

/// `text` with the matches at `starts` (each `len` characters, not overlapping, in order) replaced by `with`, or
/// `None` when the result would hold more than `limit` characters. The length is worked out before anything is
/// built: a short text and replacement can multiply past memory.
pub fn replaced(text: &str, starts: &[usize], len: usize, with: &str, limit: usize) -> Option<String> {
    let removed = starts.len().saturating_mul(len);
    let added = starts.len().saturating_mul(with.chars().count());
    if text.chars().count().saturating_sub(removed).saturating_add(added) > limit {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut next = starts.iter().peekable();
    let mut skip = 0;
    for (i, c) in text.chars().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if next.next_if(|s| **s == i).is_some() {
            out.push_str(with);
            skip = len.saturating_sub(1);
            continue;
        }
        out.push(c);
    }
    Some(out)
}

/// Why a replacement was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplaceError {
    #[error("there are {found} matches, no match {index}")]
    NoSuchMatch { index: usize, found: usize },
    #[error("replacing would make the text longer than {MAX_CHARS} characters")]
    TooLong,
}

/// The result of [`replace`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub text: String,
    /// Matches replaced.
    pub replaced: usize,
}

/// Replaces every match of `query` in `text` with `with`, or only match number `only` (from 0) when given.
/// Nothing matching leaves the text as it is.
pub fn replace(text: &str, query: &str, with: &str, ignore_case: bool, matching: Matching, only: Option<usize>) -> Result<Replacement, ReplaceError> {
    let starts = find_matches(text, query, ignore_case, matching);
    let chosen: Vec<usize> = match only {
        Some(i) => vec![starts.get(i).copied().ok_or(ReplaceError::NoSuchMatch { index: i, found: starts.len() })?],
        None => starts,
    };
    if chosen.is_empty() {
        return Ok(Replacement { text: text.to_string(), replaced: 0 });
    }
    let text = replaced(text, &chosen, match_len(query), with, MAX_CHARS).ok_or(ReplaceError::TooLong)?;
    Ok(Replacement { text, replaced: chosen.len() })
}

/// A base writing direction. `Default` takes it from the text (for the whole text) or from the text around it (for
/// a range).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BaseDirection {
    #[default]
    Default,
    Ltr,
    Rtl,
}

impl BaseDirection {
    pub const ALL: [BaseDirection; 3] = [BaseDirection::Default, BaseDirection::Ltr, BaseDirection::Rtl];

    pub fn name(self) -> &'static str {
        match self {
            BaseDirection::Default => "default",
            BaseDirection::Ltr => "ltr",
            BaseDirection::Rtl => "rtl",
        }
    }

    pub fn from_name(name: &str) -> Option<BaseDirection> {
        BaseDirection::ALL.into_iter().find(|d| d.name() == name)
    }
}

/// A range of the text with its own direction (`Ltr` or `Rtl`), in character indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub direction: BaseDirection,
}

/// Runs moved through an edit from `old` to `new`: the characters before the first difference and after the last one
/// keep their runs; a run reaching into the changed part ends (or starts) at its edge.
pub fn shift_runs(old: &str, new: &str, runs: &[Run]) -> Vec<Run> {
    if runs.is_empty() {
        return Vec::new();
    }
    let (old_len, new_len) = (old.chars().count(), new.chars().count());
    let prefix = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
    let room = old_len.min(new_len).saturating_sub(prefix);
    let suffix = old.chars().rev().zip(new.chars().rev()).take(room).take_while(|(a, b)| a == b).count();
    let old_tail = old_len.saturating_sub(suffix);
    let new_tail = new_len.saturating_sub(suffix);
    // At an insertion point (`prefix == old_tail`) a run that starts there moves with the text after it, and a run
    // that ends there keeps its end.
    let map = |pos: usize, end: bool| {
        if (end && pos <= prefix) || (!end && pos < old_tail && pos <= prefix) {
            pos
        } else if pos >= old_tail {
            (pos - old_tail) + new_tail
        } else if end {
            new_tail
        } else {
            prefix
        }
    };
    runs.iter()
        .map(|r| Run { start: map(r.start, false), end: map(r.end, true), direction: r.direction })
        .filter(|r| r.start < r.end && r.end <= new_len)
        .collect()
}

/// `runs` with `start..end` set to `direction` (`Default` clears it). Runs stay sorted and apart.
pub fn set_run(runs: &[Run], start: usize, end: usize, direction: BaseDirection) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len() + 2);
    for r in runs {
        if r.end <= start || r.start >= end {
            out.push(*r);
            continue;
        }
        if r.start < start {
            out.push(Run { start: r.start, end: start, direction: r.direction });
        }
        if r.end > end {
            out.push(Run { start: end, end: r.end, direction: r.direction });
        }
    }
    if direction != BaseDirection::Default && start < end {
        out.push(Run { start, end, direction });
    }
    out.sort_by_key(|r| r.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_starts_with_and_whole_word() {
        let text = "cat concat cat_x cat";
        assert_eq!(find_matches(text, "cat", true, Matching::Contains), vec![0, 7, 11, 17]);
        assert_eq!(find_matches(text, "cat", true, Matching::StartsWith), vec![0, 11, 17]);
        assert_eq!(find_matches(text, "cat", true, Matching::FullWord), vec![0, 17]);
        assert_eq!(find_matches("Cat", "cat", false, Matching::Contains), Vec::<usize>::new());
    }

    #[test]
    fn pattern_tokens_match_one_character_each() {
        assert_eq!(find_matches("a1 b22 c", "\\l\\d", true, Matching::Contains), vec![0, 3]);
        assert_eq!(find_matches("a b\nc", "\\s", true, Matching::Contains), vec![1]);
        assert_eq!(find_matches("a b\nc", "\\n", true, Matching::Contains), vec![3]);
        assert_eq!(find_matches("a\\b", "\\\\", true, Matching::Contains), vec![1]);
        assert_eq!(match_len("a\\d\\\\"), 3);
    }

    #[test]
    fn matches_are_leftmost_and_do_not_overlap() {
        assert_eq!(find_matches("aaaa", "aa", true, Matching::Contains), vec![0, 2]);
        assert_eq!(find_matches("abc", "", true, Matching::Contains), Vec::<usize>::new());
        let long = "a".repeat(200);
        assert_eq!(find_matches(&"a".repeat(300), &long, true, Matching::Contains), vec![0]);
    }

    #[test]
    fn replace_all_replaces_every_match_or_the_chosen_one() {
        let r = replace("a1b22", "\\d", "#", true, Matching::Contains, None).unwrap();
        assert_eq!((r.text.as_str(), r.replaced), ("a#b##", 3));
        let r = replace("a1b22", "\\d", "#", true, Matching::Contains, Some(2)).unwrap();
        assert_eq!(r.text, "a1b2#");
        assert_eq!(replace("a", "x", "y", true, Matching::Contains, None).unwrap().replaced, 0);
        assert_eq!(replace("a1", "\\d", "#", true, Matching::Contains, Some(4)), Err(ReplaceError::NoSuchMatch { index: 4, found: 1 }));
    }

    #[test]
    fn replace_all_over_the_cap_is_refused_before_it_is_built() {
        assert_eq!(replaced("aaaa", &[0, 1, 2, 3], 1, "bb", 7), None);
        assert_eq!(replaced("aaaa", &[0, 1, 2, 3], 1, "bb", 8).as_deref(), Some("bbbbbbbb"));
    }

    #[test]
    fn runs_keep_their_characters_through_an_edit() {
        let runs = [Run { start: 3, end: 6, direction: BaseDirection::Rtl }];
        // Two characters inserted before the run move it.
        assert_eq!(shift_runs("abcdefgh", "xxabcdefgh", &runs), vec![Run { start: 5, end: 8, direction: BaseDirection::Rtl }]);
        // Text changed after the run leaves it.
        assert_eq!(shift_runs("abcdefgh", "abcdefXX", &runs), runs.to_vec());
        // A run reaching into the changed part ends at its edge.
        assert_eq!(shift_runs("abcdefgh", "abXh", &runs), vec![Run { start: 2, end: 3, direction: BaseDirection::Rtl }]);
        // A run inside the changed part goes.
        assert!(shift_runs("abcdefgh", "abh", &runs).is_empty());
    }

    #[test]
    fn set_run_splits_the_runs_it_overlaps() {
        let runs = [Run { start: 0, end: 10, direction: BaseDirection::Rtl }];
        let out = set_run(&runs, 3, 5, BaseDirection::Ltr);
        assert_eq!(out.len(), 3);
        assert_eq!((out[1].start, out[1].end, out[1].direction), (3, 5, BaseDirection::Ltr));
        let cleared = set_run(&out, 0, 10, BaseDirection::Default);
        assert!(cleared.is_empty());
    }
}
