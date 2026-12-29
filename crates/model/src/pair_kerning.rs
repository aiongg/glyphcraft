//! The kerning between two glyphs, read straight from the stored pairs.
//!
//! In a text the pair that applies is found in the order of [`Step`]: the two glyphs, then a glyph and a group, then the two
//! groups. A master linked to another ([`metrics_source`]) has that master's kerning. [`pair_value`] reads the tables for one
//! pair, for what asks about a few pairs of a font: automatic alignment of letters that stand in a row. For a whole text or a
//! list of pairs the spacing crate has an index that gives the same answers.

use crate::link::metrics_source;
use crate::{Font, Glyph, KernGroups, KernTable, Kerning, side_group};

/// A kerning direction: each has its own pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Direction {
    Ltr,
    Rtl,
    Vertical,
}

impl Direction {
    pub const ALL: [Direction; 3] = [Direction::Ltr, Direction::Rtl, Direction::Vertical];

    /// The name used in command parameters: `ltr`, `rtl`, `vertical`.
    pub fn name(self) -> &'static str {
        match self {
            Direction::Ltr => "ltr",
            Direction::Rtl => "rtl",
            Direction::Vertical => "vertical",
        }
    }

    pub fn from_name(name: &str) -> Option<Direction> {
        Direction::ALL.into_iter().find(|d| d.name() == name)
    }

    /// This direction's pairs.
    pub fn table(self, kerning: &Kerning) -> &KernTable {
        match self {
            Direction::Ltr => &kerning.ltr,
            Direction::Rtl => &kerning.rtl,
            Direction::Vertical => &kerning.vertical,
        }
    }

    pub fn table_mut(self, kerning: &mut Kerning) -> &mut KernTable {
        match self {
            Direction::Ltr => &mut kerning.ltr,
            Direction::Rtl => &mut kerning.rtl,
            Direction::Vertical => &mut kerning.vertical,
        }
    }
}

/// A side's place in a pair, in logical order (the `left` and `right` of a command).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Position {
    First,
    Second,
}

/// A glyph's side, as far as kerning groups go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GroupSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl GroupSide {
    pub const ALL: [GroupSide; 4] = [GroupSide::Left, GroupSide::Right, GroupSide::Top, GroupSide::Bottom];

    /// `left`, `right`, `top`, `bottom`.
    pub fn name(self) -> &'static str {
        match self {
            GroupSide::Left => "left",
            GroupSide::Right => "right",
            GroupSide::Top => "top",
            GroupSide::Bottom => "bottom",
        }
    }

    pub fn from_name(name: &str) -> Option<GroupSide> {
        GroupSide::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The glyph's group on this side.
    pub fn of(self, groups: &KernGroups) -> Option<&str> {
        match self {
            GroupSide::Left => groups.left.as_deref(),
            GroupSide::Right => groups.right.as_deref(),
            GroupSide::Top => groups.top.as_deref(),
            GroupSide::Bottom => groups.bottom.as_deref(),
        }
    }

    /// Its place in [`GroupSide::ALL`].
    pub fn slot(self) -> usize {
        match self {
            GroupSide::Left => 0,
            GroupSide::Right => 1,
            GroupSide::Top => 2,
            GroupSide::Bottom => 3,
        }
    }
}

/// The side of a glyph that faces the pair when the glyph is at `position`. Right-to-left pairs
/// are in logical order, so their first glyph stands on the right and faces the pair with its
/// left side.
pub fn facing(direction: Direction, position: Position) -> GroupSide {
    match (direction, position) {
        (Direction::Ltr, Position::First) | (Direction::Rtl, Position::Second) => GroupSide::Right,
        (Direction::Ltr, Position::Second) | (Direction::Rtl, Position::First) => GroupSide::Left,
        (Direction::Vertical, Position::First) => GroupSide::Bottom,
        (Direction::Vertical, Position::Second) => GroupSide::Top,
    }
}

/// The kind of stored pair that supplied a value, in lookup order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    GlyphGlyph,
    GlyphGroup,
    GroupGlyph,
    GroupGroup,
}

impl Step {
    /// `glyphGlyph`, `glyphGroup`, `groupGlyph`, `groupGroup`.
    pub fn name(self) -> &'static str {
        match self {
            Step::GlyphGlyph => "glyphGlyph",
            Step::GlyphGroup => "glyphGroup",
            Step::GroupGlyph => "groupGlyph",
            Step::GroupGroup => "groupGroup",
        }
    }

    /// Whether the glyph at `position` is named itself, not by its group.
    pub fn names_glyph(self, position: Position) -> bool {
        match position {
            Position::First => matches!(self, Step::GlyphGlyph | Step::GlyphGroup),
            Position::Second => matches!(self, Step::GlyphGlyph | Step::GroupGlyph),
        }
    }

    /// The kind of a pair whose sides are groups or glyphs.
    pub fn of(first_is_group: bool, second_is_group: bool) -> Step {
        match (first_is_group, second_is_group) {
            (false, false) => Step::GlyphGlyph,
            (false, true) => Step::GlyphGroup,
            (true, false) => Step::GroupGlyph,
            (true, true) => Step::GroupGroup,
        }
    }
}

/// The value of the pair that applies between the glyphs `first` and `second` (logical order) in `master`; `None` when no pair
/// applies, so the kerning is 0. Of two stored pairs with the same sides the first counts. Contexts are not looked at: they
/// need the letters around the pair.
pub fn pair_value(font: &Font, direction: Direction, master: &str, first: &Glyph, second: &Glyph) -> Option<f64> {
    let table = &direction.table(&font.kerning).0;
    if table.is_empty() {
        return None;
    }
    let source = metrics_source(font, master)?;
    // Whether a stored side is one of the glyph's, and then whether it is the group.
    let side = |stored: &str, glyph: &Glyph, position: Position| -> Option<bool> {
        match side_group(stored) {
            Some(group) => (facing(direction, position).of(&glyph.kern_groups) == Some(group)).then_some(true),
            None => (stored == glyph.name).then_some(false),
        }
    };
    let mut found = [None; 4];
    for pairs in table.iter().filter(|m| m.master == source.id).flat_map(|m| &m.firsts) {
        let Some(first_is_group) = side(&pairs.first, first, Position::First) else { continue };
        for (stored, value) in pairs.seconds.iter().filter(|(_, value)| value.is_finite()) {
            let Some(second_is_group) = side(stored, second, Position::Second) else { continue };
            if let Some(slot) = found.get_mut(Step::of(first_is_group, second_is_group) as usize) {
                *slot = slot.or(Some(*value));
            }
        }
    }
    found.into_iter().flatten().next()
}
