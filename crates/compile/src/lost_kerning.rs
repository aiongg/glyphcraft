//! The kerning pairs that a font is made without because their glyphs are not exported.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use glyphcraft_model::{Font, side_group};
use glyphcraft_spacing::kerning::{Direction, Position, facing};

/// Most pairs the warning lists.
const MAX_LISTED_PAIRS: usize = 2_000;

/// Whether `warning` is the one of [`warning`].
pub fn tells_pairs_left_out(warning: &str) -> bool {
    let line = warning.lines().next().unwrap_or_default();
    line.split(' ').next().and_then(|count| count.parse().ok()).is_some_and(|count| first_line(count) == line)
}

/// The first line of the warning, each form a whole text for the translators.
fn first_line(count: usize) -> String {
    match count {
        1 => "1 kerning pair left out: it needs glyphs that aren't exported".to_string(),
        n => format!("{n} kerning pairs left out: they need glyphs that aren't exported"),
    }
}

/// Whether `warning` is the one of [`apart_warning`].
pub fn tells_pairs_apart(warning: &str) -> bool {
    let line = warning.lines().next().unwrap_or_default();
    line.split(' ').next().and_then(|count| count.parse().ok()).is_some_and(|count| apart_line(count) == line)
}

/// The first line of [`apart_warning`], each form a whole text for the translators.
fn apart_line(count: usize) -> String {
    match count {
        1 => "1 kerning pair left out: its glyphs are in different files".to_string(),
        n => format!("{n} kerning pairs left out: their glyphs are in different files"),
    }
}

/// The warning about the pairs that no file of a split font has ([`crate::split::Split::pairs_apart`]), listed as in
/// [`warning`]: a line for each first glyph or group, with its pairs.
pub fn apart_warning(pairs: &[(String, String)]) -> Option<String> {
    if pairs.is_empty() {
        return None;
    }
    let mut text = apart_line(pairs.len());
    let mut last = None;
    for (first, pair) in pairs.iter().take(MAX_LISTED_PAIRS) {
        let same = last.replace(first) == Some(first);
        text.push_str(&if same { format!(", {pair}") } else { format!("\n{first}: {pair}") });
    }
    if pairs.len() > MAX_LISTED_PAIRS {
        text.push_str(&format!("\nand {} more", pairs.len().saturating_sub(MAX_LISTED_PAIRS)));
    }
    Some(text)
}

/// The groups at one place of a pair: those a glyph of the font is in, and those an exported one is in.
#[derive(Default)]
struct Groups<'f> {
    all: HashSet<&'f str>,
    exported: HashSet<&'f str>,
}

/// Whether nothing is left of `side` in the export. A name that no glyph has, and a group without glyphs, were of no use
/// before.
fn is_left_out(font: &Font, side: &str, groups: &Groups, is_exported: &impl Fn(&str) -> bool) -> bool {
    match side_group(side) {
        Some(group) => groups.all.contains(group) && !groups.exported.contains(group),
        None => font.glyph(side).is_some() && !is_exported(side),
    }
}

/// A glyph, or a group with `@` before its name, that an export lacks, and its pairs, each as `first second`.
pub type Missing<'w> = (&'w str, Vec<&'w str>);

/// What the warning of [`warning`] or [`apart_warning`] lists, and how many pairs it doesn't name.
pub fn pairs_left_out(warning: &str) -> (Vec<Missing<'_>>, usize) {
    let mut more = 0;
    let mut out = Vec::new();
    for line in warning.lines().skip(1) {
        match line.split_once(": ") {
            Some((missing, pairs)) => out.push((missing, pairs.split(", ").collect())),
            None => more = line.split(' ').find_map(|word| word.parse().ok()).unwrap_or(more),
        }
    }
    (out, more)
}

/// How a pair's side is written in the warning: a group with `@` before its name.
pub(crate) fn shown(side: &str) -> String {
    side_group(side).map_or_else(|| side.to_string(), |group| format!("@{group}"))
}

/// One warning about the pairs of `font`, in any master, that an export of the glyphs named `exported` has not: how many, then
/// a line for each glyph or group that is missing, with its pairs: `f_i: f_i c, a f_i`. `renamed` gives the glyphs that have another name in the export, by the font's name.
pub(crate) fn warning(font: &Font, exported: &HashSet<&str>, renamed: &BTreeMap<String, String>) -> Option<String> {
    let is_exported = |name: &str| exported.contains(renamed.get(name).map_or(name, String::as_str));
    if font.kerning.is_empty() || font.glyphs.iter().all(|glyph| is_exported(&glyph.name)) {
        return None;
    }
    // The pairs by the side that is missing; one that lacks both stands under its first.
    let mut lost: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
    for direction in Direction::ALL {
        let table = direction.table(&font.kerning);
        if table.is_empty() {
            continue;
        }
        let groups = |position: Position| {
            let mut out = Groups::default();
            for glyph in font.glyphs.iter() {
                if let Some(group) = facing(direction, position).of(&glyph.kern_groups) {
                    out.all.insert(group);
                    if is_exported(&glyph.name) {
                        out.exported.insert(group);
                    }
                }
            }
            out
        };
        let (firsts, seconds) = (groups(Position::First), groups(Position::Second));
        for pairs in table.0.iter().flat_map(|master| &master.firsts) {
            let first = is_left_out(font, &pairs.first, &firsts, &is_exported);
            for (second, _) in pairs.seconds.iter() {
                let missing = if first {
                    pairs.first.as_str()
                } else if is_left_out(font, second, &seconds, &is_exported) {
                    second.as_str()
                } else {
                    continue;
                };
                lost.entry(missing).or_default().insert((pairs.first.as_str(), second.as_str()));
            }
        }
    }
    if lost.is_empty() {
        return None;
    }
    let count: usize = lost.values().map(BTreeSet::len).sum();
    let mut text = first_line(count);
    let mut room = MAX_LISTED_PAIRS;
    for (missing, pairs) in &lost {
        if room == 0 {
            break;
        }
        let listed: Vec<String> = pairs.iter().take(room).map(|(first, second)| format!("{} {}", shown(first), shown(second))).collect();
        room = room.saturating_sub(listed.len());
        text.push_str(&format!("\n{}: {}", shown(missing), listed.join(", ")));
    }
    if count > MAX_LISTED_PAIRS {
        text.push_str(&format!("\nand {} more", count.saturating_sub(MAX_LISTED_PAIRS)));
    }
    Some(text)
}
