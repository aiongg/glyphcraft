//! Joining and leaving kerning groups without losing a pair.
//!
//! The engine's group commands name the group of a letter and leave the pairs alone, so a letter that joins or leaves
//! would lose its kerning. [`Groups`] works the pairs out along with the groups, in every drawing and direction, and
//! gives the commands that make the font so in one step:
//!
//! - A letter that leaves takes the kerning it has with it, as pairs of its own.
//! - A letter that joins takes the kerning of the group. What only the letter had, it keeps as a value of its own.
//! - A letter without a group that others join gives its pairs to the new group.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Direction, GroupSide, MAX_GROUP_NAME_LEN, Position, Side, check_group_name, facing};
use serde_json::{Value, json};

use super::values;
use crate::places::shared::order::{Flow, Kind};
use crate::places::shared::store::View;

/// How far values may differ, in parts of the em, for a letter to take its group's when groups are made from the shapes.
const SAME: f64 = 0.01;
/// How far an accented letter's width may differ from its letter's, in parts of the em, for both to have the same sides.
const AS_WIDE: f64 = 0.01;
/// Room for a number after the name of a group.
const NUMBER: usize = 12;

/// One side of a pair: whether it is a group, and its name.
type End = (bool, String);
/// The values of one end with each other end.
type Row = BTreeMap<End, f64>;
/// The group of each letter that is in one.
type Of = BTreeMap<String, String>;

/// The groups of the right sides and of the left sides of the letters.
#[derive(Clone, Debug, Default)]
struct Sides {
    right: Of,
    left: Of,
}

impl Sides {
    fn of(&self, side: GroupSide) -> &Of {
        if side == GroupSide::Right { &self.right } else { &self.left }
    }

    fn of_mut(&mut self, side: GroupSide) -> &mut Of {
        if side == GroupSide::Right { &mut self.right } else { &mut self.left }
    }
}

/// The pairs of one drawing in one direction.
struct Table {
    direction: Direction,
    master: String,
    was: BTreeMap<(End, End), f64>,
    now: BTreeMap<(End, End), f64>,
}

/// Letters that come together on one side: in the group of `to`, or in a new one.
pub struct Join {
    pub letters: Vec<Arc<str>>,
    pub to: Option<Arc<str>>,
}

/// The groups of a font and its pairs, as they are and as they become.
pub struct Groups {
    glyphs: HashSet<String>,
    was: Sides,
    now: Sides,
    tables: Vec<Table>,
}

fn end(stored: &str) -> End {
    let side = Side::from_stored(stored);
    (side.is_group(), side.name().to_string())
}

fn opposite(side: GroupSide) -> GroupSide {
    if side == GroupSide::Right { GroupSide::Left } else { GroupSide::Right }
}

/// The group of the letter `end` is; `None` when it is a group itself or is in none.
fn group_of(of: &Of, (is_group, name): &End) -> Option<End> {
    if *is_group { None } else { of.get(name).map(|g| (true, g.clone())) }
}

impl Groups {
    /// The groups of `font`, with the pairs of the drawings `masters`.
    pub fn read(font: &Font, masters: &[String]) -> Groups {
        let mut was = Sides::default();
        let mut glyphs = HashSet::new();
        for glyph in font.glyphs.iter() {
            glyphs.insert(glyph.name.clone());
            for side in [GroupSide::Right, GroupSide::Left] {
                if let Some(group) = side.of(&glyph.kern_groups) {
                    was.of_mut(side).insert(glyph.name.clone(), group.to_string());
                }
            }
        }
        let mut tables = Vec::new();
        for direction in [Direction::Ltr, Direction::Rtl] {
            for m in direction.table(&font.kerning).0.iter().filter(|m| masters.contains(&m.master)) {
                let mut pairs: BTreeMap<(End, End), f64> = BTreeMap::new();
                for first in &m.firsts {
                    for (second, value) in &first.seconds {
                        // Of two spellings of one pair the first applies.
                        pairs.entry((end(&first.first), end(second))).or_insert(*value);
                    }
                }
                tables.push(Table { direction, master: m.master.clone(), now: pairs.clone(), was: pairs });
            }
        }
        Groups { glyphs, now: was.clone(), was, tables }
    }

    /// The letters `letters` leave their groups and keep the kerning they have.
    pub fn leave(&mut self, side: GroupSide, letters: &[Arc<str>]) {
        self.work(side, |work| {
            for letter in letters {
                work.detach(letter, true);
            }
        });
    }

    /// Letters come together. Where the group has a value the letter takes it; with `differs` it keeps its own when that
    /// is further off than so many units.
    pub fn join(&mut self, side: GroupSide, joins: &[Join], differs: Option<f64>) {
        self.work(side, |work| {
            for join in joins {
                work.join(join, differs);
            }
        });
    }

    /// How many pairs each letter has by itself on one side.
    fn own_pairs(&self, side: GroupSide) -> BTreeMap<String, usize> {
        let mut count = BTreeMap::new();
        for table in &self.tables {
            let first = facing(table.direction, Position::First) == side;
            for (a, b) in table.now.keys() {
                let (is_group, name) = if first { a } else { b };
                if !is_group {
                    *count.entry(name.clone()).or_default() += 1;
                }
            }
        }
        count
    }

    /// Runs `act` over the groups of one side, with the pairs sorted by their end on that side.
    fn work(&mut self, side: GroupSide, act: impl FnOnce(&mut Work)) {
        let of = std::mem::take(self.now.of_mut(side));
        let mut members: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (letter, group) in &of {
            members.entry(group.clone()).or_default().insert(letter.clone());
        }
        let mut tables = Vec::with_capacity(self.tables.len());
        for table in &mut self.tables {
            let first = facing(table.direction, Position::First) == side;
            let mut rows: BTreeMap<End, Row> = BTreeMap::new();
            for ((a, b), value) in std::mem::take(&mut table.now) {
                let (own, other) = if first { (a, b) } else { (b, a) };
                rows.entry(own).or_default().insert(other, value);
            }
            tables.push(Rows { first, rows });
        }
        let mut work = Work { of, members, across: self.now.of(opposite(side)).clone(), tables };
        act(&mut work);
        let Work { of, tables, .. } = work;
        *self.now.of_mut(side) = of;
        for (table, Rows { first, rows }) in self.tables.iter_mut().zip(tables) {
            for (own, row) in rows {
                for (other, value) in row {
                    let pair = if first { (own.clone(), other) } else { (other, own.clone()) };
                    table.now.insert(pair, value);
                }
            }
        }
    }

    /// The commands that make the font so.
    fn steps(&self) -> Vec<Value> {
        let spell = |(is_group, name): &End| if *is_group { format!("@{name}") } else { name.clone() };
        let mut steps = Vec::new();
        for t in &self.tables {
            let gone = t.was.keys().filter(|pair| !t.now.contains_key(*pair));
            let gone: Vec<Value> = gone.map(|(a, b)| json!({ "left": spell(a), "right": spell(b) })).collect();
            if !gone.is_empty() {
                let params = json!({ "pairs": gone, "master": t.master, "direction": t.direction.name() });
                steps.push(json!({ "command": "kerning.deletePairs", "params": params }));
            }
        }
        for (side, command) in [(GroupSide::Right, "kerning.setRightGroup"), (GroupSide::Left, "kerning.setLeftGroup")] {
            let (was, now) = (self.was.of(side), self.now.of(side));
            let mut into: BTreeMap<Option<&String>, Vec<&String>> = BTreeMap::new();
            for letter in was.keys().chain(now.keys().filter(|l| !was.contains_key(*l))) {
                if was.get(letter) != now.get(letter) {
                    into.entry(now.get(letter)).or_default().push(letter);
                }
            }
            steps.extend(into.into_iter().map(|(group, glyphs)| json!({ "command": command, "params": { "glyphs": glyphs, "group": group } })));
        }
        let right: HashSet<&String> = self.now.right.values().collect();
        let left: HashSet<&String> = self.now.left.values().collect();
        for t in &self.tables {
            // A pair with a group or a letter the font lost is not carried on: the engine takes no new one.
            let there = |(is_group, name): &End, position: Position| {
                if !*is_group {
                    self.glyphs.contains(name)
                } else if facing(t.direction, position) == GroupSide::Right {
                    right.contains(name)
                } else {
                    left.contains(name)
                }
            };
            let new = t.now.iter().filter(|(pair, _)| !t.was.contains_key(*pair));
            let new = new.filter(|((a, b), _)| there(a, Position::First) && there(b, Position::Second));
            let new: Vec<Value> = new.map(|((a, b), v)| json!({ "left": spell(a), "right": spell(b), "value": v })).collect();
            if !new.is_empty() {
                let params = json!({ "pairs": new, "master": t.master, "direction": t.direction.name() });
                steps.push(json!({ "command": "kerning.setPairs", "params": params }));
            }
        }
        steps
    }

    /// The change as one undo step; `None` when nothing changed.
    pub fn command(&self, label: &str) -> Option<CommandRef> {
        let steps = self.steps();
        (!steps.is_empty()).then(|| values::batch(label, steps))
    }
}

/// The pairs of one table by their end on the side one works on.
struct Rows {
    /// That end is the first of a pair.
    first: bool,
    rows: BTreeMap<End, Row>,
}

/// The groups of one side while they change.
struct Work {
    of: Of,
    members: BTreeMap<String, BTreeSet<String>>,
    /// The groups on the other end of the pairs.
    across: Of,
    tables: Vec<Rows>,
}

impl Work {
    fn join(&mut self, join: &Join, differs: Option<f64>) {
        let mut letters = join.letters.iter().map(|l| &**l).peekable();
        let head: &str = match &join.to {
            Some(to) => &**to,
            None => {
                let Some(first) = letters.next() else { return };
                self.detach(first, true);
                first
            }
        };
        if join.to.is_some() && letters.peek().is_none() {
            return;
        }
        let group = match self.of.get(head) {
            Some(group) => group.clone(),
            None => self.begin(head),
        };
        for letter in letters {
            if self.of.get(letter) != Some(&group) {
                self.detach(letter, false);
                self.attach(letter, &group, differs);
            }
        }
    }

    /// Takes a letter out of its group. With `keep` the values it had there become its own; so do those of a group that
    /// ends with it.
    fn detach(&mut self, letter: &str, keep: bool) {
        let Some(group) = self.of.remove(letter) else { return };
        let last = self.members.get_mut(&group).is_none_or(|members| {
            members.remove(letter);
            members.is_empty()
        });
        if last {
            self.members.remove(&group);
        }
        let across = &self.across;
        let shared: End = (true, group);
        for Rows { first, rows } in &mut self.tables {
            let row = if last {
                rows.remove(&shared)
            } else if keep {
                rows.get(&shared).cloned()
            } else {
                None
            };
            let Some(row) = row else { continue };
            let own = rows.entry((false, letter.to_string())).or_default();
            // The letter's own pair with a whole group applies before a pair of its group with one letter of that.
            let hidden = |other: &End| *first && group_of(across, other).is_some_and(|g| own.contains_key(&g));
            let more: Vec<(End, f64)> = row.into_iter().filter(|(other, _)| !own.contains_key(other) && !hidden(other)).collect();
            own.extend(more);
        }
    }

    /// Puts a letter that is in no group into `group`.
    fn attach(&mut self, letter: &str, group: &str, differs: Option<f64>) {
        self.of.insert(letter.to_string(), group.to_string());
        self.members.entry(group.to_string()).or_default().insert(letter.to_string());
        let across = &self.across;
        let none = Row::new();
        for Rows { first, rows } in &mut self.tables {
            let Some(own) = rows.remove(&(false, letter.to_string())) else { continue };
            let shared = rows.get(&(true, group.to_string())).unwrap_or(&none);
            let stays = |other: &End, value: f64| {
                let theirs = shared.get(other).or_else(|| group_of(across, other).and_then(|g| shared.get(&g)));
                theirs.is_none_or(|t| differs.is_some_and(|d| (t - value).abs() > d))
            };
            let (whole, single): (Row, Row) = own.into_iter().partition(|(other, _)| other.0);
            let whole: Row = whole.into_iter().filter(|(other, v)| stays(other, *v)).collect();
            // A value with a whole group that stays would apply in place of the group's here: the single one stays too.
            let covered = |other: &End| group_of(across, other).is_some_and(|g| whole.contains_key(&g)) && (*first || !shared.contains_key(other));
            let single: Row = single.into_iter().filter(|(other, v)| covered(other) || stays(other, *v)).collect();
            let mut kept = whole;
            kept.extend(single);
            if !kept.is_empty() {
                rows.insert((false, letter.to_string()), kept);
            }
        }
    }

    /// Begins a group with a letter that is in none, and gives it the letter's pairs.
    fn begin(&mut self, letter: &str) -> String {
        let name = self.fresh(letter);
        self.of.insert(letter.to_string(), name.clone());
        self.members.entry(name.clone()).or_default().insert(letter.to_string());
        for Rows { rows, .. } in &mut self.tables {
            if let Some(row) = rows.remove(&(false, letter.to_string())) {
                rows.insert((true, name.clone()), row);
            }
        }
        name
    }

    /// A name for a group, after a letter, that no letter and no pair uses.
    fn fresh(&self, letter: &str) -> String {
        let plain = letter.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' });
        let mut plain: String = plain.take(MAX_GROUP_NAME_LEN.saturating_sub(NUMBER)).collect();
        if check_group_name(&plain).is_err() {
            plain = "group".to_string();
        }
        let taken = |name: &str| {
            let end: End = (true, name.to_string());
            self.members.contains_key(name) || self.tables.iter().any(|t| t.rows.contains_key(&end))
        };
        let mut name = plain.clone();
        let mut number = 2usize;
        while taken(&name) {
            name = format!("{plain}.{number}");
            number += 1;
        }
        name
    }
}

/// The accented letters that have the sides of `name`: made of it, and as wide. So are most Arabic letters that differ
/// in their dots, and their forms.
pub fn forms(view: &View, name: &str) -> Vec<Arc<str>> {
    let doc = &view.doc;
    let Some(family) = doc.order.family.get(name) else { return Vec::new() };
    let width = |n: &str| doc.font.glyph(n).and_then(|g| g.layers.first()).map(|l| l.width);
    let Some(own) = width(name) else { return Vec::new() };
    let accented = |n: &str| {
        doc.order.entry(n).is_some_and(|e| match e.kind {
            Kind::UpperAccented | Kind::LowerAccented => true,
            Kind::Letter | Kind::Alternate => e.flow == Flow::ToLeft,
            _ => false,
        })
    };
    let same = |n: &str| width(n).is_some_and(|w| (w - own).abs() <= view.em() * AS_WIDE);
    family.iter().filter(|n| accented(n) && same(n)).cloned().collect()
}

/// `letters` with their accented forms that are in the same group as them.
pub fn with_forms(view: &View, side: GroupSide, letters: &[Arc<str>]) -> Vec<Arc<str>> {
    let group = |n: &str| view.doc.font.glyph(n).and_then(|g| side.of(&g.kern_groups).map(str::to_string));
    let mut out: Vec<Arc<str>> = letters.to_vec();
    let mut seen: HashSet<Arc<str>> = letters.iter().cloned().collect();
    for letter in letters {
        let own = group(letter);
        for form in forms(view, letter) {
            if group(&form) == own && seen.insert(Arc::clone(&form)) {
                out.push(form);
            }
        }
    }
    out
}

/// What the shapes gave: the change, how many groups are new, and how many letters are in a group that were in none.
pub struct Shaped {
    pub groups: Groups,
    pub made: usize,
    pub letters: usize,
}

/// The groups `proposal` names, the reply of `kerning.buildGroups`, for letters that have none; each accented letter
/// goes with its letter. A group begins with the letter that has the most pairs, so the others get them.
pub fn from_shapes(view: &View, proposal: &Value) -> Shaped {
    let mut groups = Groups::read(&view.doc.font, &values::own_masters(view));
    let (mut made, mut letters) = (0usize, 0usize);
    for side in [GroupSide::Right, GroupSide::Left] {
        let before = groups.now.of(side).clone();
        let pairs = groups.own_pairs(side);
        let mut joins: Vec<Join> = Vec::new();
        let list = proposal.get("groups").and_then(|g| g.get(side.name())).and_then(Value::as_array);
        for group in list.into_iter().flatten() {
            let names = group.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            let mut names: Vec<Arc<str>> = names.filter(|n| !before.contains_key(*n)).map(Arc::from).collect();
            let most = names.iter().enumerate().max_by_key(|(i, n)| (pairs.get(&***n).copied().unwrap_or(0), std::cmp::Reverse(*i)));
            if let Some(head) = most.map(|(i, _)| i) {
                let to = names.remove(head);
                joins.push(Join { letters: names, to: Some(to) });
            }
        }
        for entry in view.doc.order.entries.iter().filter(|e| e.base == e.name) {
            let mut free = forms(view, &entry.name);
            free.retain(|n| !before.contains_key(&**n));
            joins.push(Join { letters: free, to: Some(Arc::clone(&entry.name)) });
        }
        groups.join(side, &joins, Some(view.em() * SAME));
        let now = groups.now.of(side);
        let old: HashSet<&String> = before.values().collect();
        made += now.values().filter(|g| !old.contains(g)).collect::<HashSet<_>>().len();
        letters += now.len().saturating_sub(before.len());
    }
    Shaped { groups, made, letters }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_engine::Session;
    use glyphcraft_spacing::kerning::KernIndex;

    use super::*;

    const LETTERS: [&str; 6] = ["A", "B", "C", "V", "W", "Y"];

    /// A, B and C share their right side, V and W their left one, with pairs of every kind.
    fn font() -> Session {
        let mut s = Session::with_document();
        let mut run = |id: &str, params: Value| s.execute(id, &params).unwrap();
        for name in LETTERS {
            run("path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 700}));
        }
        run("kerning.setRightGroup", json!({"glyphs": ["A", "B", "C"], "group": "A"}));
        run("kerning.setLeftGroup", json!({"glyphs": ["V", "W"], "group": "V"}));
        let pairs =
            [("@A", "@V", -50), ("@A", "W", -41), ("B", "@V", -32), ("C", "V", -23), ("Y", "@V", 14), ("Y", "W", 9), ("@A", "Y", -5), ("Y", "A", 3)];
        for (left, right, value) in pairs {
            run("kerning.setPair", json!({"left": left, "right": right, "value": value}));
        }
        s
    }

    /// What applies between each two letters.
    fn all(s: &Session) -> Vec<(&'static str, &'static str, f64)> {
        let font = s.font().unwrap();
        let index = KernIndex::new(font);
        let master = &font.masters.first().unwrap().id;
        let value = |a: &str, b: &str| index.lookup(Direction::Ltr, master, a, b).unwrap().map_or(0.0, |p| p.value);
        LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| (a, b, value(a, b)))).collect()
    }

    fn change(s: &mut Session, act: impl FnOnce(&mut Groups)) {
        let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        let mut groups = Groups::read(s.font().unwrap(), &masters);
        act(&mut groups);
        s.execute("command.batch", &json!({"label": "Groups", "steps": groups.steps()})).unwrap();
    }

    fn names(list: &[&str]) -> Vec<Arc<str>> {
        list.iter().map(|n| Arc::from(*n)).collect()
    }

    #[test]
    fn a_letter_that_leaves_changes_no_value_on_either_side() {
        for (side, letters) in [
            (GroupSide::Right, vec!["A"]),
            (GroupSide::Right, vec!["B"]),
            (GroupSide::Right, vec!["C", "A"]),
            (GroupSide::Right, vec!["A", "B", "C"]),
            (GroupSide::Left, vec!["V"]),
            (GroupSide::Left, vec!["W"]),
            (GroupSide::Left, vec!["V", "W"]),
        ] {
            let mut s = font();
            let before = all(&s);
            change(&mut s, |g| g.leave(side, &names(&letters)));
            assert_eq!(all(&s), before, "{letters:?} on the {}", side.name());
            for letter in letters {
                assert_eq!(side.of(&s.font().unwrap().glyph(letter).unwrap().kern_groups), None);
            }
        }
    }

    /// From right to left the first letter of a pair has its left side at the gap.
    #[test]
    fn letters_read_from_right_to_left_leave_and_join_with_their_values() {
        let mut s = Session::with_document();
        let mut run = |id: &str, params: Value| s.execute(id, &params).unwrap();
        for name in LETTERS {
            run("path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 700}));
        }
        run("kerning.setLeftGroup", json!({"glyphs": ["A", "B", "C"], "group": "A"}));
        run("kerning.setRightGroup", json!({"glyphs": ["V", "W"], "group": "V"}));
        for (first, second, value) in [("@A", "@V", -50), ("B", "@V", -32), ("C", "W", -23), ("Y", "@V", 14)] {
            run("kerning.setPair", json!({"left": first, "right": second, "value": value, "direction": "rtl"}));
        }
        let all = |s: &Session| -> Vec<f64> {
            let font = s.font().unwrap();
            let index = KernIndex::new(font);
            let master = &font.masters.first().unwrap().id;
            let value = |a: &str, b: &str| index.lookup(Direction::Rtl, master, a, b).unwrap().map_or(0.0, |p| p.value);
            LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| value(a, b))).collect()
        };
        let before = all(&s);
        change(&mut s, |g| g.leave(GroupSide::Left, &names(&["C", "A"])));
        change(&mut s, |g| g.leave(GroupSide::Right, &names(&["W"])));
        assert_eq!(all(&s), before);
        change(&mut s, |g| g.join(GroupSide::Left, &[Join { letters: names(&["Y"]), to: Some("B".into()) }], None));
        let font = s.font().unwrap();
        let index = KernIndex::new(font);
        let value = index.lookup(Direction::Rtl, &font.masters.first().unwrap().id, "Y", "V").unwrap().unwrap().value;
        assert_eq!(value, -50.0, "Y takes the group's");
    }

    #[test]
    fn a_new_group_gives_the_first_letters_values_and_the_rest_keeps_what_only_it_had() {
        let mut s = font();
        s.execute("kerning.setPair", &json!({"left": "V", "right": "A", "value": -60})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "W", "right": "A", "value": -44})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "W", "right": "Y", "value": 7})).unwrap();
        let before = all(&s);
        change(&mut s, |g| g.join(GroupSide::Right, &[Join { letters: names(&["V", "W"]), to: None }], None));
        let expected: Vec<_> = before.into_iter().map(|(a, b, v)| (a, b, if (a, b) == ("W", "A") { -60.0 } else { v })).collect();
        assert_eq!(all(&s), expected);
    }

    #[test]
    fn a_letter_that_joins_takes_the_groups_values() {
        let mut s = font();
        change(&mut s, |g| g.join(GroupSide::Left, &[Join { letters: names(&["Y"]), to: Some("V".into()) }], None));
        let now = all(&s);
        let of = |a: &str, b: &str| now.iter().find(|(x, y, _)| (*x, *y) == (a, b)).unwrap().2;
        assert_eq!((of("A", "Y"), of("B", "Y"), of("Y", "Y")), (-50.0, -32.0, 14.0));
        assert_eq!((of("A", "V"), of("A", "W"), of("Y", "W")), (-50.0, -41.0, 9.0), "the others stay");
    }

    #[test]
    fn a_value_that_differs_stays_when_asked() {
        let mut s = font();
        s.execute("kerning.setPair", &json!({"left": "V", "right": "A", "value": -60})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "W", "right": "A", "value": -20})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "Y", "right": "B", "value": -20})).unwrap();
        let before = all(&s);
        change(&mut s, |g| g.join(GroupSide::Right, &[Join { letters: names(&["W"]), to: Some("V".into()) }], Some(10.0)));
        assert_eq!(all(&s), before);
    }
}
