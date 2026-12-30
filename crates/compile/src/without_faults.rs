//! The preview font of feature code that has errors, for text that is shown while the code is being repaired: as little as
//! possible is left out.
//!
//! An error in a `lookup` block takes out that block, one at a statement `lookup NAME;` that statement, any other one the entry it
//! is in. What names something that went has an error in the next round and goes too, by the same rule; the rest stays.

use std::ops::Range;
use std::sync::Arc;

use glyphcraft_features::{EntryKind, EntryRange};
use glyphcraft_model::{Features, Font, Snippet, Target};

use crate::preview::{PreviewFont, PreviewKind, Stages};
use crate::{CompileError, Options};

/// Most rounds: each is a compile.
const MAX_ROUNDS: usize = 12;

/// A preview font of a part of the code.
#[derive(Clone, Debug)]
pub struct WithoutFaults {
    pub font: PreviewFont,
    /// What was left out: names of features, of lookups, and of classes with their `@`.
    pub left_out: Vec<String>,
}

/// The full preview font of `target` without what has errors in the feature code. An error that is in no entry, as in an included
/// file, comes back as it is.
pub fn without_faults(font: &Font, target: &Target, options: &Options) -> Result<WithoutFaults, CompileError> {
    let master = match target {
        Target::Master(id) => id.as_str(),
        Target::Instance(_) => "",
    };
    let mut rest = font.clone();
    let mut left_out: Vec<String> = Vec::new();
    for _ in 0..MAX_ROUNDS {
        let found = match Stages::run(&rest, target, options, true) {
            Ok(stages) => return Ok(WithoutFaults { font: stages.font(master, PreviewKind::Full)?, left_out }),
            Err(CompileError::Features(found)) => found,
            Err(e) => return Err(e),
        };
        let features = Arc::make_mut(&mut rest.features);
        let before = left_out.len();
        for place in found.iter().filter(|found| found.diagnostic.is_error()).filter_map(|found| found.place.as_ref()) {
            left_out.extend(leave_out(features, place).filter(|name| !left_out.contains(name)));
        }
        if left_out.len() == before {
            return Err(CompileError::Features(found));
        }
    }
    Err(CompileError::Features(Vec::new()))
}

/// Takes out what `place` is in and gives its name; `None` when it is gone already. What goes becomes spaces, so the places of
/// the other errors stay right.
fn leave_out(features: &mut Features, place: &EntryRange) -> Option<String> {
    let kind = place.entry.kind;
    let list = match kind {
        EntryKind::Prefix => &mut features.prefixes,
        EntryKind::Class => &mut features.classes,
        EntryKind::Feature => &mut features.features,
    };
    let entry: &mut Snippet = list.get_mut(place.entry.index).filter(|entry| !entry.disabled)?;
    // The code of an automatic entry is written again in every round.
    let part = if entry.automatic { None } else { lookup_at(&entry.code, place.range.start) };
    let Some((range, name)) = part else {
        entry.disabled = true;
        return Some(if kind == EntryKind::Class { format!("@{}", entry.name) } else { entry.name.clone() });
    };
    let blank = " ".repeat(range.len());
    if entry.code.get(range.clone()).is_none_or(|code| *code == blank) {
        return None;
    }
    entry.code.replace_range(range, &blank);
    Some(name)
}

/// The `lookup` block or the statement `lookup NAME;` that the byte `at` is in, with the name.
fn lookup_at(code: &str, at: usize) -> Option<(Range<usize>, String)> {
    let words = words(code);
    let word = |i: usize| words.get(i).and_then(|range| code.get(range.clone()));
    for (i, start) in words.iter().enumerate() {
        if start.start > at {
            return None;
        }
        if word(i) != Some("lookup") {
            continue;
        }
        let Some(name) = word(i + 1) else { continue };
        let open = if word(i + 2) == Some("useExtension") { i + 3 } else { i + 2 };
        let end = match word(open) {
            // A rule names a lookup without a semicolon behind it: that is the business of the block the rule is in.
            Some(";") => open,
            Some("{") => {
                let closes = |k: &usize| word(*k) == Some("}") && word(k + 1) == Some(name) && word(k + 2) == Some(";");
                (open..words.len()).find(closes)? + 2
            }
            _ => continue,
        };
        let range = start.start..words.get(end)?.end;
        if range.contains(&at) {
            return Some((range, name.to_owned()));
        }
    }
    None
}

/// The words and signs of feature code, without comments. A text in quotes is one of them.
fn words(code: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut signs = code.char_indices().peekable();
    // Whether the last word can go on.
    let mut open = false;
    while let Some((at, c)) = signs.next() {
        let end = at + c.len_utf8();
        match c {
            '#' => {
                while signs.next_if(|(_, c)| *c != '\n').is_some() {}
                open = false;
            }
            '"' => {
                let mut last = end;
                for (at, c) in signs.by_ref() {
                    last = at + c.len_utf8();
                    if c == '"' {
                        break;
                    }
                }
                out.push(at..last);
                open = false;
            }
            c if c.is_whitespace() => open = false,
            '{' | '}' | ';' | '[' | ']' | '\'' | '(' | ')' | '<' | '>' | ',' | '=' => {
                out.push(at..end);
                open = false;
            }
            _ => match out.last_mut().filter(|_| open) {
                Some(word) => word.end = end,
                None => {
                    out.push(at..end);
                    open = true;
                }
            },
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_takes_out_the_lookup_it_is_in() {
        let code = "lookup A { # } A;\n sub a by b;\n} A;\nlookup B useExtension {\n sub a' lookup A b;\n} B;\nlookup A;\nsub c by d;";
        let part = |text: &str| lookup_at(code, code.find(text).unwrap()).map(|(range, name)| (code[range].to_owned(), name));
        assert_eq!(part("sub a by"), Some(("lookup A { # } A;\n sub a by b;\n} A;".into(), "A".into())));
        assert_eq!(part("lookup A b").unwrap().1, "B", "a rule that names a lookup goes with its own block");
        assert_eq!(part("lookup A;"), Some(("lookup A;".into(), "A".into())));
        assert_eq!(part("sub c"), None);
        assert_eq!(lookup_at("lookup A { sub a by b;", 12), None, "a block without an end");
    }
}
