//! Another version of the font, which a step takes glyphs, groups or pairs from. Where it decides the value of two glyphs
//! as the font does after the step, that value is the one it has, and nothing is added for them.

use super::*;

/// The other version, with the masters both have: here and there.
pub(in crate::cmd) struct Version<'a> {
    pub font: &'a Font,
    pub masters: Vec<(String, String)>,
    /// The names there of glyphs that have another name here, by the name here.
    pub names: HashMap<&'a str, &'a str>,
}

impl<'a> Version<'a> {
    /// The same document at another time, where the masters have the same ids.
    pub fn of_same(font: &'a Font) -> Self {
        Version { font, masters: font.masters.iter().map(|m| (m.id.clone(), m.id.clone())).collect(), names: HashMap::new() }
    }
}

/// What decides the values in one master and direction.
struct Table<'a> {
    font: &'a Font,
    direction: Direction,
    own: Option<KernGroups>,
    pairs: HashMap<(Side, Side), f64>,
}

impl<'a> Table<'a> {
    fn read(font: &'a Font, master: &str, direction: Direction) -> Self {
        let mut pairs = HashMap::new();
        for f in direction.table(&font.kerning).0.iter().filter(|m| m.master == master).flat_map(|m| &m.firsts) {
            for (second, value) in &f.seconds {
                pairs.entry((Side::from_stored(&f.first), Side::from_stored(second))).or_insert(*value);
            }
        }
        Table { font, direction, own: own_kern_groups(font, master), pairs }
    }

    fn group(&self, glyph: &str, position: Position) -> Option<&str> {
        let side = facing(self.direction, position);
        match (&self.own, side) {
            (Some(own), GroupSide::Right) => own.first.get(glyph).map(String::as_str),
            (Some(own), GroupSide::Left) => own.second.get(glyph).map(String::as_str),
            _ => self.font.glyph(glyph).and_then(|g| side.of(&g.kern_groups)),
        }
    }

    /// The groups of two glyphs, and the pairs that the four lookup steps look for.
    fn deciding(&self, first: &str, second: &str) -> ([Option<&str>; 2], [Option<f64>; 4]) {
        let groups = [self.group(first, Position::First), self.group(second, Position::Second)];
        let sides = |glyph: &str, group: Option<&str>| (Side::Glyph(glyph.to_string()), group.map(|g| Side::Group(g.to_string())));
        let [first_group, second_group] = groups;
        let ((a, x), (b, y)) = (sides(first, first_group), sides(second, second_group));
        let pair = |a: Option<&Side>, b: Option<&Side>| self.pairs.get(&(a?.clone(), b?.clone())).copied();
        (groups, [pair(Some(&a), Some(&b)), pair(Some(&a), y.as_ref()), pair(x.as_ref(), Some(&b)), pair(x.as_ref(), y.as_ref())])
    }
}

/// The tables of the font as the step left it beside those of the other version.
pub(super) struct Beside<'a> {
    names: &'a HashMap<&'a str, &'a str>,
    tables: Vec<(&'a str, Table<'a>, Option<Table<'a>>)>,
}

impl<'a> Beside<'a> {
    /// The tables whose pairs `side` faces.
    pub fn read(font: &'a Font, version: &'a Version<'a>, side: GroupSide) -> Self {
        let mut tables = Vec::new();
        for direction in Direction::ALL.into_iter().filter(|d| [Position::First, Position::Second].iter().any(|at| facing(*d, *at) == side)) {
            for master in font.masters.iter() {
                let there = version.masters.iter().find(|(here, _)| *here == master.id).map(|(_, there)| there);
                let there = there.map(|there| Table::read(version.font, there, direction));
                tables.push((master.id.as_str(), Table::read(font, &master.id, direction), there));
            }
        }
        Beside { names: &version.names, tables }
    }

    /// Whether both decide the value of two glyphs by the same groups and pairs: in `master`, or in every master.
    pub fn alike(&self, direction: Direction, master: Option<&str>, first: &str, second: &str) -> bool {
        let name = |here: &str| self.names.get(here).map_or_else(|| here.to_string(), |there| (*there).to_string());
        let (first_there, second_there) = (name(first), name(second));
        let mut tables =
            self.tables.iter().filter(|(id, ours, _)| ours.direction == direction && master.is_none_or(|master| master == *id)).peekable();
        tables.peek().is_some()
            && tables.all(|(_, ours, theirs)| {
                theirs.as_ref().is_some_and(|theirs| ours.deciding(first, second) == theirs.deciding(&first_there, &second_there))
            })
    }
}
