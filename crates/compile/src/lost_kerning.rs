//! The kerning pairs that a font is made without because their glyphs are not exported.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use glyphcraft_model::{Font, side_group};
use glyphcraft_spacing::kerning::{Direction, Position, facing};

/// Most pairs the warning lists.
const MAX_LISTED_PAIRS: usize = 100;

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

/// How a pair's side is written in the warning: a group with `@` before its name.
fn shown(side: &str) -> String {
    side_group(side).map_or_else(|| side.to_string(), |group| format!("@{group}"))
}

/// One warning about the pairs of `font`, in any master, that an export of the glyphs named `exported` has not: how many, then
/// a line for each. `renamed` gives the glyphs that have another name in the export, by the font's name.
pub(crate) fn warning(font: &Font, exported: &HashSet<&str>, renamed: &BTreeMap<String, String>) -> Option<String> {
    let is_exported = |name: &str| exported.contains(renamed.get(name).map_or(name, String::as_str));
    if font.kerning.is_empty() || font.glyphs.iter().all(|glyph| is_exported(&glyph.name)) {
        return None;
    }
    let mut lost: BTreeSet<(&str, &str)> = BTreeSet::new();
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
            let gone = pairs.seconds.iter().filter(|(second, _)| first || is_left_out(font, second, &seconds, &is_exported));
            lost.extend(gone.map(|(second, _)| (pairs.first.as_str(), second.as_str())));
        }
    }
    if lost.is_empty() {
        return None;
    }
    let mut text = first_line(lost.len());
    for (first, second) in lost.iter().take(MAX_LISTED_PAIRS) {
        text.push_str(&format!("\n{} {}", shown(first), shown(second)));
    }
    if lost.len() > MAX_LISTED_PAIRS {
        text.push_str(&format!("\nand {} more", lost.len().saturating_sub(MAX_LISTED_PAIRS)));
    }
    Some(text)
}
