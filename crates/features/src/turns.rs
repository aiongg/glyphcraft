//! Alternates in turn: the rules that give a letter another of its drawings each time it comes again, so that the same one
//! doesn't stand twice in a row, as in handwriting.
//!
//! Row: 7.1.6. The rules stand in `calt` between the marks of [`crate::rules`], where a person can read and edit them. One
//! lookup for each letter:
//!
//! ```text
//! lookup turn_a {
//!   # a a.ss01 a.ss02
//!   sub a a' by a.ss01;                 the letter right before
//!   sub a.ss01 a' by a.ss02;
//!   ignore sub a.ss02 a';               after the last comes the first
//!   sub a @turn_any a' by a.ss01;       one letter or space between, and so on up to `reach`
//!   …
//! } turn_a;
//! ```
//!
//! The nearest one before counts, as its rules come first. Each letter turns on its own, whatever the number of its
//! drawings. Where none is within reach, the letter before says which drawing it is ([`groups`]): the first one would
//! otherwise stand in most places of a rare letter.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

use glyphcraft_model::{Features, Font, Snippet};

use crate::rules::{MARK, MARK_END, edit};
use crate::source_map::EntryKind;

pub const FEATURE: &str = "calt";
pub const MAKER: &str = "Alternates in Turn";
/// How many places back a letter is looked for.
pub const REACH: usize = 10;
pub const MAX_REACH: usize = 30;
/// Most drawings of one letter that take turns.
pub const MAX_FORMS: usize = 32;
/// Most rules of all letters.
pub const MAX_TURN_RULES: usize = 40_000;
const MOST_GROUPS: usize = 7;
const REACH_NOTE: &str = "# Reach: ";

/// A glyph and its alternates, in the order they take turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turning {
    pub glyph: String,
    pub forms: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turns {
    pub letters: Vec<Turning>,
    pub reach: usize,
}

impl Default for Turns {
    fn default() -> Self {
        Turns { letters: Vec::new(), reach: REACH }
    }
}

/// The place of an alternate among those of its glyph, by the ending of its name: `.ss01` to `.ss20`, then `.alt`,
/// `.alt2`….
fn place(ending: &str) -> Option<u32> {
    let number = |digits: &str| (digits.len() <= 4).then(|| digits.parse::<u32>().ok()).flatten();
    if let Some(digits) = ending.strip_prefix("ss").filter(|digits| digits.len() == 2) {
        return number(digits).filter(|n| (1..=20).contains(n));
    }
    let digits = ending.strip_prefix("alt")?;
    Some(100 + if digits.is_empty() { 1 } else { number(digits)? })
}

/// The glyphs of `font` that have alternates, by the names.
pub fn found(font: &Font) -> Vec<Turning> {
    let mut forms: BTreeMap<&str, Vec<(u32, &str)>> = BTreeMap::new();
    for glyph in font.glyphs.iter().filter(|glyph| glyph.export) {
        if let Some((base, ending)) = glyph.name.rsplit_once('.')
            && let Some(at) = place(ending)
        {
            forms.entry(base).or_default().push((at, glyph.name.as_str()));
        }
    }
    let glyphs = font.glyphs.iter().filter(|glyph| glyph.export);
    glyphs
        .filter_map(|glyph| {
            let mut own = forms.get(glyph.name.as_str())?.clone();
            own.sort_unstable();
            Some(Turning { glyph: glyph.name.clone(), forms: own.into_iter().take(MAX_FORMS - 1).map(|(_, name)| name.to_owned()).collect() })
        })
        .collect()
}

/// The part of `code` between the marks, these included.
fn block(code: &str) -> Option<Range<usize>> {
    let start = code.find(&format!("{MARK} {MAKER}"))?;
    let end = code.get(start..)?.find(MARK_END)? + start + MARK_END.len();
    Some(start..end)
}

/// The letters that take turns in `features`.
pub fn read(features: &Features) -> Option<Turns> {
    let entry = features.features.iter().find(|entry| entry.name == FEATURE && block(&entry.code).is_some())?;
    let code = entry.code.get(block(&entry.code)?)?;
    let mut turns = Turns::default();
    let mut opened = false;
    for line in code.lines().map(str::trim) {
        if let Some(reach) = line.strip_prefix(REACH_NOTE) {
            turns.reach = reach.trim().parse().unwrap_or(REACH).clamp(1, MAX_REACH);
        } else if let Some(names) = line.strip_prefix("# ").filter(|_| opened) {
            let mut names = names.split_whitespace().map(str::to_owned);
            if let Some(glyph) = names.next() {
                turns.letters.push(Turning { glyph, forms: names.collect() });
            }
        }
        opened = line.starts_with("lookup turn_");
    }
    Some(turns)
}

/// How many rules `turns` makes.
pub fn rules(turns: &Turns) -> usize {
    let own = turns.letters.iter().map(|letter| (letter.forms.len() + 1).saturating_mul(turns.reach).saturating_add(MOST_GROUPS));
    own.fold(0, usize::saturating_add)
}

/// Letters that call for different drawings after them where nothing else does. The space is one of them.
fn groups(letters: &[Turning]) -> Vec<Vec<&str>> {
    let count = letters.iter().map(|letter| letter.forms.len() + 1).max().unwrap_or(1).min(MOST_GROUPS);
    let mut out = vec![Vec::new(); count];
    if let Some(second) = out.get_mut(1) {
        second.push("space");
    }
    for (i, letter) in letters.iter().enumerate() {
        if let Some(group) = out.get_mut(i % count.max(1)) {
            group.push(letter.glyph.as_str());
            group.extend(letter.forms.iter().map(String::as_str));
        }
    }
    out
}

fn code(turns: &Turns, has_space: bool) -> String {
    let mut out = format!("{MARK} {MAKER}\n{REACH_NOTE}{}\n@turn_any = [$[name like \"*\"]];\n", turns.reach);
    let mut groups = groups(&turns.letters);
    if !has_space {
        groups.iter_mut().for_each(|group| group.retain(|name| *name != "space"));
    }
    for (n, group) in groups.iter().enumerate().skip(1).filter(|(_, group)| !group.is_empty()) {
        let _ = writeln!(out, "@turn_{n} = [{}];", group.join(" "));
    }
    let mut taken = HashSet::new();
    for letter in &turns.letters {
        let plain: String = letter.glyph.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect();
        let mut name = format!("turn_{plain}");
        let mut n = 2;
        while !taken.insert(name.clone()) {
            name = format!("turn_{plain}_{n}");
            n += 1;
        }
        let first = letter.glyph.as_str();
        let all: Vec<&str> = std::iter::once(first).chain(letter.forms.iter().map(String::as_str)).collect();
        let _ = writeln!(out, "lookup {name} {{\n  # {}", all.join(" "));
        for between in 0..turns.reach {
            let any = "@turn_any ".repeat(between);
            for (before, next) in all.iter().zip(all.iter().skip(1)) {
                let _ = writeln!(out, "  sub {before} {any}{first}' by {next};");
            }
            if let Some(last) = all.last() {
                let _ = writeln!(out, "  ignore sub {last} {any}{first}';");
            }
        }
        let any = "@turn_any ".repeat(turns.reach);
        for (n, _) in groups.iter().enumerate().skip(1).filter(|(_, group)| !group.is_empty()) {
            if let Some(next) = all.get(n % all.len()).filter(|next| **next != first) {
                let _ = writeln!(out, "  sub {any}@turn_{n} {first}' by {next};");
            }
        }
        let _ = writeln!(out, "}} {name};");
    }
    out.push_str(MARK_END);
    out
}

/// `features` with the rules for `turns` in place of those that are there; without letters they go. Code by hand in the
/// same feature stays. What cannot be written in feature code, or is not in the font, is left out.
pub fn write(features: &Features, turns: &Turns, font: &Font) -> Features {
    let there = |name: &str| edit::letter(name).is_some() && font.glyph(name).is_some_and(|glyph| glyph.export);
    let mut seen = HashSet::new();
    let letters: Vec<Turning> = turns
        .letters
        .iter()
        .filter(|letter| there(&letter.glyph) && seen.insert(letter.glyph.as_str()))
        .map(|letter| {
            let forms = letter.forms.iter().filter(|form| **form != letter.glyph && there(form)).take(MAX_FORMS - 1).cloned();
            Turning { glyph: letter.glyph.clone(), forms: forms.collect() }
        })
        .filter(|letter| !letter.forms.is_empty())
        .collect();
    let turns = Turns { letters, reach: turns.reach.clamp(1, MAX_REACH) };
    let mut out = features.clone();
    let new = (!turns.letters.is_empty()).then(|| code(&turns, font.glyph("space").is_some_and(|glyph| glyph.export)));
    let held = out.features.iter().position(|entry| entry.name == FEATURE && block(&entry.code).is_some());
    let at = held.or_else(|| out.features.iter().position(|entry| entry.name == FEATURE));
    match (at, new) {
        (Some(at), new) => {
            let Some(entry) = out.features.get_mut(at) else { return out };
            match (block(&entry.code), new) {
                (Some(range), new) => entry.code.replace_range(range, &new.unwrap_or_default()),
                (None, Some(new)) => {
                    let end = entry.code.trim_end().len();
                    entry.code.truncate(end);
                    if end > 0 {
                        entry.code.push('\n');
                    }
                    entry.code.push_str(&new);
                }
                (None, None) => return out,
            }
            entry.automatic = false;
            if entry.code.trim().is_empty() {
                out.features.remove(at);
            }
        }
        (None, Some(code)) => {
            let entry = Snippet { name: FEATURE.to_owned(), code, ..Snippet::default() };
            let at = crate::auto::place_of(&out.features, EntryKind::Feature, FEATURE);
            out.features.insert(at, entry);
        }
        (None, None) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Glyph;

    use super::*;

    fn font() -> Font {
        let mut font = Font::new("Turns");
        for name in ["space", "a", "a.ss02", "a.ss01", "b", "b.alt", "c", "c.sc"] {
            // A new font has some of them.
            if font.glyph(name).is_none() {
                font.glyphs.push(Glyph::new(name));
            }
        }
        font
    }

    #[test]
    fn code_by_hand_in_the_same_feature_stays_when_the_rules_are_written_again_and_taken_away() {
        let font = font();
        let mut features = Features::default();
        features.features.push(Snippet { name: FEATURE.into(), code: "sub c' c by c.sc;".into(), ..Snippet::default() });
        let turns = Turns { letters: found(&font), reach: 3 };
        assert_eq!(turns.letters.iter().map(|l| l.forms.join(" ")).collect::<Vec<_>>(), ["a.ss01 a.ss02", "b.alt"]);
        let once = write(&features, &turns, &font);
        assert_eq!(read(&once).as_ref(), Some(&turns));
        let twice = write(&once, &turns, &font);
        assert_eq!(once, twice);
        let gone = write(&twice, &Turns::default(), &font);
        assert_eq!(gone.features.first().map(|entry| entry.code.trim()), Some("sub c' c by c.sc;"));
    }
}
