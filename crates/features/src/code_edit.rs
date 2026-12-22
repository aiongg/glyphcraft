//! Editing keys of the feature code editor as pure functions on text: indent, outdent, toggle comment,
//! Return with auto-indent, bracket matching, gutter marks, and stepping through find matches.
//!
//! Every offset is a Unicode scalar index into the text (not bytes). [`utf16_offset`] converts to UTF-16
//! code units for front ends that count in those. Inputs are untrusted: the text an edit rewrites and the
//! distance a bracket scan looks are capped.

/// Most bytes of code one editing key rewrites.
pub const MAX_EDIT_BYTES: usize = 1 << 20;
/// The indentation one indent adds.
const INDENT: &str = "\t";
/// Most spaces one outdent removes where a line has no tab.
const OUTDENT_SPACES: usize = 4;
/// Most characters bracket matching looks through.
pub const MAX_BRACKET_SCAN: usize = 100_000;
/// Most lines the gutter marks.
pub const MAX_MARKS: usize = 1_000;

/// An editing key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOp {
    Indent,
    Outdent,
    ToggleComment,
    NewLine,
}

/// What an editing key does: `insert` goes in place of the characters `replace`, then `select` is selected in
/// the new text (a caret when both ends are equal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeEdit {
    pub replace: (usize, usize),
    pub insert: String,
    pub select: (usize, usize),
}

/// The byte of scalar index `chars` of `text`, or its end.
fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b)
}

/// The scalar indexes of `text` before byte `byte`.
fn chars_before(text: &str, byte: usize) -> usize {
    text.get(..byte).map_or(0, |s| s.chars().count())
}

/// The UTF-16 code unit offset of scalar index `chars` of `text`.
pub fn utf16_offset(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// A selection with its ends in order and inside the text.
fn ordered(text: &str, selection: (usize, usize)) -> (usize, usize) {
    let len = text.chars().count();
    let (a, b) = (selection.0.min(len), selection.1.min(len));
    (a.min(b), a.max(b))
}

/// The whole lines the selection touches, as bytes; a selection that ends at the start of a line leaves that line
/// out.
fn line_block(text: &str, range: (usize, usize)) -> (usize, usize) {
    let (lo, mut hi) = (byte_of(text, range.0), byte_of(text, range.1));
    if hi > lo && text.get(..hi).is_some_and(|t| t.ends_with('\n')) {
        hi -= 1;
    }
    let start = text.get(..lo).and_then(|t| t.rfind('\n')).map_or(0, |i| i + 1);
    let end = text.get(hi..).and_then(|t| t.find('\n')).map_or(text.len(), |i| hi + i);
    (start, end.max(start))
}

/// The edit that puts `lines(line)` in place of each line the selection touches. The new lines are selected after
/// it; for a caret the caret moves with its line. `None` when nothing changes or the lines are too long.
fn rewrite_lines(text: &str, range: (usize, usize), lines: impl Fn(&str) -> String) -> Option<CodeEdit> {
    let (start, end) = line_block(text, range);
    if end.saturating_sub(start) > MAX_EDIT_BYTES {
        return None;
    }
    let block = text.get(start..end)?;
    let insert = block.split('\n').map(&lines).collect::<Vec<_>>().join("\n");
    if insert == block {
        return None;
    }
    let first = chars_before(text, start);
    let old_len = block.chars().count();
    let new_len = insert.chars().count();
    let select = if range.0 == range.1 {
        let moved = range.0.saturating_add(new_len).saturating_sub(old_len).max(first);
        (moved, moved)
    } else {
        (first, first.saturating_add(new_len))
    };
    Some(CodeEdit { replace: (first, first.saturating_add(old_len)), insert, select })
}

/// A line's leading tabs and spaces.
fn indentation(line: &str) -> &str {
    let body = line.trim_start_matches([' ', '\t']);
    line.get(..line.len().saturating_sub(body.len())).unwrap_or_default()
}

/// The edit `op` makes to `text` with `selection` (scalar indexes, either order). `None`: the key does nothing.
///
/// - Indent adds one tab to each line the selection touches; Outdent takes one tab, else up to four spaces. Empty
///   lines stay empty.
/// - ToggleComment puts `# ` after each line's indentation, or, when every line with text already starts with `#`,
///   takes that `#` and one space after it away.
/// - NewLine breaks the line in place of the selection and repeats the indentation of the line the selection starts
///   in.
pub fn code_edit(text: &str, selection: (usize, usize), op: EditOp) -> Option<CodeEdit> {
    let range = ordered(text, selection);
    match op {
        EditOp::Indent => rewrite_lines(text, range, |line| if line.is_empty() { String::new() } else { format!("{INDENT}{line}") }),
        EditOp::Outdent => rewrite_lines(text, range, |line| {
            if line.is_empty() {
                String::new()
            } else if let Some(rest) = line.strip_prefix('\t') {
                rest.to_string()
            } else {
                let spaces = line.len().saturating_sub(line.trim_start_matches(' ').len());
                line.get(spaces.min(OUTDENT_SPACES)..).unwrap_or_default().to_string()
            }
        }),
        EditOp::ToggleComment => {
            let (start, end) = line_block(text, range);
            let block = text.get(start..end)?;
            let commented = block.split('\n').filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with('#'));
            rewrite_lines(text, range, |line| {
                if line.trim().is_empty() {
                    return line.to_string();
                }
                let lead = indentation(line);
                let body = line.get(lead.len()..).unwrap_or_default();
                if commented {
                    let rest = body.strip_prefix('#').unwrap_or(body);
                    format!("{lead}{}", rest.strip_prefix(' ').unwrap_or(rest))
                } else {
                    format!("{lead}# {body}")
                }
            })
        }
        EditOp::NewLine => {
            let lo = byte_of(text, range.0);
            let start = text.get(..lo).and_then(|t| t.rfind('\n')).map_or(0, |i| i + 1);
            let lead = indentation(text.get(start..lo).unwrap_or_default());
            let insert = format!("\n{lead}");
            let caret = range.0.saturating_add(insert.chars().count());
            Some(CodeEdit { replace: range, insert, select: (caret, caret) })
        }
    }
}

/// The scalar indexes of the bracket beside the caret (the one before it first) and of its partner, when both are
/// there within [`MAX_BRACKET_SCAN`] characters.
pub fn bracket_pair(text: &str, caret: usize) -> Option<(usize, usize)> {
    let at = byte_of(text, caret);
    let before = text.get(..at).and_then(|t| t.char_indices().next_back());
    let after = text.get(at..).and_then(|t| t.chars().next()).map(|c| (at, c));
    for (byte, c) in [before, after].into_iter().flatten() {
        let partner = match c {
            '(' | '[' | '{' => scan(text, byte, c, true),
            ')' | ']' | '}' => scan(text, byte, c, false),
            _ => continue,
        };
        if let Some(p) = partner {
            return Some((chars_before(text, byte), chars_before(text, p)));
        }
    }
    None
}

/// The partner of the bracket `c` at byte `at`, forward from an opening one or back from a closing one.
fn scan(text: &str, at: usize, c: char, forward: bool) -> Option<usize> {
    let (open, close) = match c {
        '(' | ')' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        _ => ('{', '}'),
    };
    let mut depth = 0usize;
    let mut step = |ch: char| -> bool {
        let (deeper, shallower) = if forward { (open, close) } else { (close, open) };
        if ch == deeper {
            depth += 1;
        } else if ch == shallower {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        }
        false
    };
    if forward {
        let from = at.saturating_add(c.len_utf8());
        text.get(from..)?.char_indices().take(MAX_BRACKET_SCAN).find(|(_, ch)| step(*ch)).map(|(i, _)| from + i)
    } else {
        text.get(..at)?.char_indices().rev().take(MAX_BRACKET_SCAN).find(|(_, ch)| step(*ch)).map(|(i, _)| i)
    }
}

/// One diagnostic as the gutter needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    /// 1-based; 0 for a diagnostic without a line.
    pub line: u64,
    pub error: bool,
    pub fixable: bool,
    pub message: String,
}

/// What the gutter shows at one line with diagnostics: an error mark if one of them is an error (else a warning),
/// a fix mark if one of them has a fix, and the first one's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMark {
    pub line: u64,
    pub error: bool,
    pub fixable: bool,
    pub message: String,
}

/// The marks of `diagnostics`, one per line, in line order, at most [`MAX_MARKS`]; a diagnostic without a line
/// gets none.
pub fn line_marks(diagnostics: &[Diag]) -> Vec<LineMark> {
    let mut sorted: Vec<&Diag> = diagnostics.iter().filter(|d| d.line > 0).collect();
    sorted.sort_by_key(|d| d.line);
    let mut out: Vec<LineMark> = Vec::new();
    for d in sorted {
        if let Some(mark) = out.last_mut().filter(|mark| mark.line == d.line) {
            mark.error |= d.error;
            mark.fixable |= d.fixable;
            continue;
        }
        if out.len() >= MAX_MARKS {
            break;
        }
        out.push(LineMark { line: d.line, error: d.error, fixable: d.fixable, message: d.message.clone() });
    }
    out
}

/// Byte ranges of `text` in increasing order, as scalar-index ranges and as UTF-16 ranges, in one pass.
/// A range that starts before the previous one ended, or ends before it starts, is left out.
pub fn match_offsets(text: &str, ranges: &[(usize, usize)]) -> Vec<MatchRange> {
    let mut out = Vec::with_capacity(ranges.len());
    // How far the text is counted: a byte offset, and the characters and UTF-16 units before it.
    let mut at = (0usize, 0usize, 0usize);
    let count_to = |target: usize, at: &mut (usize, usize, usize)| -> (usize, usize) {
        if target > at.0 {
            if let Some(s) = text.get(at.0..target) {
                at.1 += s.chars().count();
                at.2 += s.chars().map(char::len_utf16).sum::<usize>();
            }
            at.0 = target;
        }
        (at.1, at.2)
    };
    for &(start, end) in ranges {
        if start < at.0 || end < start {
            continue;
        }
        let (s, s16) = count_to(start, &mut at);
        let (e, e16) = count_to(end, &mut at);
        out.push(MatchRange { start: s, end: e, start_utf16: s16, end_utf16: e16 });
    }
    out
}

/// A match in scalar indexes and in UTF-16 code units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRange {
    pub start: usize,
    pub end: usize,
    pub start_utf16: usize,
    pub end_utf16: usize,
}

/// Which way Find steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

/// The match Find steps to inside one entry: the first one starting at or after the selection's end (Next), or
/// the last one ending at or before its start (Previous). `matches` are in text order; `selection` is ordered.
pub fn step_in(matches: &[(usize, usize)], selection: (usize, usize), step: Step) -> Option<(usize, usize)> {
    match step {
        Step::Next => matches.iter().find(|m| m.0 >= selection.1).copied(),
        Step::Previous => matches.iter().rev().find(|m| m.1 <= selection.0).copied(),
    }
}

/// The match Find wraps to inside one entry: its first (Next) or last (Previous).
pub fn wrap_in(matches: &[(usize, usize)], step: Step) -> Option<(usize, usize)> {
    match step {
        Step::Next => matches.first().copied(),
        Step::Previous => matches.last().copied(),
    }
}

/// The entry Find goes on to when the current one has nothing further: of `with_matches` (positions in sidebar
/// order of the entries that have matches), the first after `current` going forward, or the last before it going
/// back, wrapping round and never `current` itself. `None` when no other entry has matches.
pub fn next_entry(with_matches: &[usize], current: usize, step: Step) -> Option<usize> {
    let others = || with_matches.iter().copied().filter(move |e| *e != current);
    match step {
        Step::Next => others().find(|e| *e > current).or_else(|| others().next()),
        Step::Previous => others().rfind(|e| *e < current).or_else(|| others().next_back()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, e: &CodeEdit) -> String {
        let chars: Vec<char> = text.chars().collect();
        let head: String = chars.iter().take(e.replace.0).collect();
        let tail: String = chars.iter().skip(e.replace.1).collect();
        format!("{head}{}{tail}", e.insert)
    }

    #[test]
    fn indent_two_lines_and_select_them() {
        let text = "a\nb\nc";
        let e = code_edit(text, (0, 3), EditOp::Indent).unwrap();
        assert_eq!(apply(text, &e), "\ta\n\tb\nc");
        assert_eq!(e.select, (0, 5));
        // A caret stays on its line.
        let e = code_edit(text, (2, 2), EditOp::Indent).unwrap();
        assert_eq!(apply(text, &e), "a\n\tb\nc");
        assert_eq!(e.select, (3, 3));
    }

    #[test]
    fn outdent_takes_a_tab_or_up_to_four_spaces() {
        let text = "\ta\n      b\n c\n\nd";
        let e = code_edit(text, (0, text.chars().count()), EditOp::Outdent).unwrap();
        assert_eq!(apply(text, &e), "a\n  b\nc\n\nd");
        assert_eq!(code_edit("a", (0, 0), EditOp::Outdent), None);
    }

    #[test]
    fn toggle_comment_on_a_mixed_block_comments_every_line() {
        let text = "# a\n\tb\n\nc";
        let e = code_edit(text, (0, text.chars().count()), EditOp::ToggleComment).unwrap();
        assert_eq!(apply(text, &e), "# # a\n\t# b\n\n# c");
        let e2 = code_edit("# a\n\t# b", (0, 8), EditOp::ToggleComment).unwrap();
        assert_eq!(apply("# a\n\t# b", &e2), "a\n\tb");
    }

    #[test]
    fn new_line_repeats_the_indentation_and_replaces_the_selection() {
        let text = "\t  sub a by b;";
        let e = code_edit(text, (5, 8), EditOp::NewLine).unwrap();
        assert_eq!(e.insert, "\n\t  ");
        assert_eq!(e.replace, (5, 8));
        assert_eq!(e.select, (9, 9));
    }

    #[test]
    fn bracket_pairs_nest_and_count_scalars() {
        let text = "é{ a { b } c }";
        // Caret just after the outer `{` (index 1 is `{`).
        assert_eq!(bracket_pair(text, 2), Some((1, 13)));
        // Caret right after the outer closing brace matches back to it.
        assert_eq!(bracket_pair(text, 14), Some((13, 1)));
        assert_eq!(bracket_pair("( a", 1), None);
        assert_eq!(bracket_pair("abc", 1), None);
    }

    #[test]
    fn marks_merge_per_line_and_skip_lineless() {
        let d = |line, error, fixable, m: &str| Diag { line, error, fixable, message: m.into() };
        let marks = line_marks(&[d(3, false, false, "w"), d(0, true, false, "x"), d(1, false, true, "a"), d(3, true, false, "b")]);
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].line, marks[0].fixable, marks[0].error), (1, true, false));
        assert_eq!((marks[1].line, marks[1].error, marks[1].message.as_str()), (3, true, "w"));
    }

    #[test]
    fn find_steps_wrap_and_hop_entries() {
        let m = [(2, 4), (10, 12)];
        assert_eq!(step_in(&m, (4, 4), Step::Next), Some((10, 12)));
        assert_eq!(step_in(&m, (10, 12), Step::Next), None);
        assert_eq!(step_in(&m, (10, 12), Step::Previous), Some((2, 4)));
        assert_eq!(wrap_in(&m, Step::Previous), Some((10, 12)));
        assert_eq!(next_entry(&[0, 2, 5], 2, Step::Next), Some(5));
        assert_eq!(next_entry(&[0, 2, 5], 5, Step::Next), Some(0));
        assert_eq!(next_entry(&[0, 2, 5], 0, Step::Previous), Some(5));
        assert_eq!(next_entry(&[2], 2, Step::Next), None);
    }

    #[test]
    fn match_offsets_count_scalars_and_utf16() {
        let text = "😀 ab";
        let m = match_offsets(text, &[(5, 7)]);
        assert_eq!(m, vec![MatchRange { start: 2, end: 4, start_utf16: 3, end_utf16: 5 }]);
        assert_eq!(utf16_offset(text, 1), 2);
    }
}
