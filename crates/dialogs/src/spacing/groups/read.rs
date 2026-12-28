//! What the two lists show: the rows with their letters and pairs, and the glyphs at the right.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Font, Glyph, Shape};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing};
use glyphcraft_widgets::blocks::GroupRow;

use super::Groups;

pub struct Group {
    pub name: String,
    pub members: Vec<String>,
}

impl Groups {
    /// Makes the two lists again.
    pub(super) fn narrow(&mut self, doc: &DocState, master: &str, side: &str) {
        self.stale = false;
        let typed = self.search.trim();
        let lower = typed.to_lowercase();
        // One character finds the glyph of that character; more find names that hold them.
        let one = typed.chars().next().filter(|_| typed.chars().count() == 1);
        let fits = |name: &str, codes: &[u32]| match one {
            Some(one) => name == typed || codes.contains(&u32::from(one)),
            None => lower.is_empty() || name.to_lowercase().contains(&lower),
        };
        let found: Option<HashSet<&str>> = (!typed.is_empty())
            .then(|| doc.font.glyphs.iter().filter(|glyph| fits(&glyph.name, &glyph.unicodes)).map(|glyph| &*glyph.name).collect());
        let found = |name: &str| found.as_ref().is_none_or(|found| found.contains(name));

        let pairs = GroupSide::from_name(side).map(|side| pairs(&doc.font, master, side)).unwrap_or_default();
        self.rows = self
            .groups
            .iter()
            .filter(|group| typed.is_empty() || group.name.to_lowercase().contains(&lower) || group.members.iter().any(|member| found(member)))
            .map(|group| {
                let members: HashSet<&str> = group.members.iter().map(String::as_str).collect();
                let codes: HashSet<u32> =
                    group.members.iter().filter_map(|member| doc.font.glyph(member)).flat_map(|glyph| glyph.unicodes.iter().copied()).collect();
                let (mut folded, mut shown): (Vec<String>, Vec<String>) = group
                    .members
                    .iter()
                    .cloned()
                    .partition(|member| built_on_one_of(&doc.font, master, member, &members) || accented_one_of(&doc.font, member, &codes));
                // Letters that are built from each other are all shown.
                if shown.is_empty() {
                    std::mem::swap(&mut shown, &mut folded);
                }
                // The letter the group is named after comes first.
                shown.sort_by_key(|member| *member != group.name);
                GroupRow { name: group.name.clone(), shown, folded, number: pairs.get(&group.name).copied().unwrap_or(0) }
            })
            .collect();
        self.rows.sort_by(|one, other| one.name.cmp(&other.name));

        let of: HashMap<&str, &str> =
            self.groups.iter().flat_map(|group| group.members.iter().map(move |member| (member.as_str(), group.name.as_str()))).collect();
        // What has no group is only worth a number where it could have one: in text, beside another letter.
        let wants = |glyph: &&std::sync::Arc<Glyph>| self.all || (!of.contains_key(&*glyph.name) && used_in_text(&doc.font, master, glyph));
        let shown = doc.font.glyphs.iter().filter(wants).map(|glyph| &*glyph.name).filter(|name| found(name));
        self.grid = shown.map(str::to_owned).collect();
        self.tags = if self.all { of.iter().map(|(member, group)| ((*member).to_owned(), format!("@{group}"))).collect() } else { HashMap::new() };
        if self.picked_in.is_none() {
            let there: HashSet<&str> = self.grid.iter().map(String::as_str).collect();
            self.picked.retain(|name| there.contains(name.as_str()));
        }
    }
}

/// Not a combining mark, a part that is not exported, or a glyph for a control character.
fn used_in_text(font: &Font, master: &str, glyph: &Glyph) -> bool {
    let combining = |code: &u32| matches!(code, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F);
    let control = |code: &u32| char::from_u32(*code).is_some_and(char::is_control);
    glyph.export
        && !matches!(&*glyph.name, ".notdef" | ".null" | "NULL" | "CR" | "nonmarkingreturn")
        && !glyph.unicodes.iter().any(|code| combining(code) || control(code))
        && !is_mark(font, master, &glyph.name)
}

/// Whether `name` is by its character one of the letters of `codes` with accents: also one that is drawn as outlines.
fn accented_one_of(font: &Font, name: &str, codes: &HashSet<u32>) -> bool {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    let Some(data) = DATA.get_or_init(|| GlyphData::new().ok()) else { return false };
    let Some(mut code) = font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied()) else { return false };
    // A letter with two accents can be one with the first of them and the second.
    for _ in 0..4 {
        let Some(base) = data.canonical_decomposition(code).and_then(|parts| parts.first().copied()).filter(|base| *base != code) else {
            return false;
        };
        if codes.contains(&base) {
            return true;
        }
        code = base;
    }
    false
}

/// Whether `name` is another of the `members` with nothing but marks added, as an accented letter is.
fn built_on_one_of(font: &Font, master: &str, name: &str, members: &HashSet<&str>) -> bool {
    let Some(layer) = font.glyph(name).and_then(|glyph| glyph.layer(master)) else { return false };
    let mut letters = 0;
    for shape in &layer.shapes {
        let Shape::Component(part) = shape else { return false };
        if is_mark(font, master, &part.glyph) {
            continue;
        }
        if &*part.glyph == name || !members.contains(&*part.glyph) {
            return false;
        }
        letters += 1;
    }
    letters == 1
}

/// A glyph that hangs on an anchor of another one, or is named as a mark.
fn is_mark(font: &Font, master: &str, name: &str) -> bool {
    let Some(glyph) = font.glyph(name) else { return false };
    glyph.info.category.as_deref() == Some("Mark")
        || name.contains("comb")
        || glyph.layer(master).is_some_and(|layer| layer.anchors.iter().any(|anchor| anchor.name.starts_with('_')))
}

/// How many pairs of `master` name each group of `side`.
fn pairs(font: &Font, master: &str, side: GroupSide) -> HashMap<String, usize> {
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut add = |stored: &str, more: usize| {
        if let Side::Group(group) = Side::from_stored(stored) {
            *count.entry(group).or_default() += more;
        }
    };
    for direction in Direction::ALL {
        let faces = |position| facing(direction, position) == side;
        for first in direction.table(&font.kerning).0.iter().filter(|table| table.master == master).flat_map(|table| &table.firsts) {
            if faces(Position::First) {
                add(&first.first, first.seconds.len());
            }
            if faces(Position::Second) {
                first.seconds.iter().for_each(|(second, _)| add(second, 1));
            }
        }
    }
    count
}
