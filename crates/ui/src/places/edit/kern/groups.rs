//! Glyphs that change their kerning group, with what becomes of the pairs ([`moved`]):
//!
//! - In another group a glyph has the kerning of that group. What it has by itself, 0 too, stays as an exception.
//! - A new group of glyphs that have one gets a copy of its pairs, so that nothing moves.
//! - A new group of glyphs that have none gets the pairs of the first of them, and the others keep theirs. When its name was
//!   typed, it begins without pairs.
//! - A group that loses its last glyph goes with its pairs, and the window says how many went ([`Gone`]).
//! - Out of every group a glyph keeps the kerning it had, as pairs of its own.
//!
//! The engine's commands take the pairs along when glyphs come into a group. For letters that leave one, [`Groups`] works
//! the pairs out, in every drawing and direction, and gives the commands that make the font so in one step.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, side_group};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing, group_exists};
use serde_json::{Value, json};

use super::reading::{free_forms, free_letter};
use super::values;
use crate::app::font_view::listed;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::properties::p28_groups::Pick;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Flow, Kind};
use crate::places::shared::scripts::plain_of;
use crate::places::shared::store::View;

/// How far an accented letter's width may differ from its letter's, in parts of the em, for both to have the same sides.
const AS_WIDE: f64 = 0.01;
/// How far the left sides of an accented letter that is wider and of its letter may differ, in parts of the em, for both to
/// have the same one.
const AS_FAR: f64 = 0.004;
/// How many accented letters an accented letter is looked through, each made of the next.
const DEEP: usize = 8;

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
                work.detach(letter);
            }
        });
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
    /// Takes a letter out of its group. The values it had there become its own.
    fn detach(&mut self, letter: &str) {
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
            let row = if last { rows.remove(&shared) } else { rows.get(&shared).cloned() };
            let Some(row) = row else { continue };
            let own = rows.entry((false, letter.to_string())).or_default();
            // The letter's own pair with a whole group applies before a pair of its group with one letter of that.
            let hidden = |other: &End| *first && group_of(across, other).is_some_and(|g| own.contains_key(&g));
            let more: Vec<(End, f64)> = row.into_iter().filter(|(other, _)| !own.contains_key(other) && !hidden(other)).collect();
            own.extend(more);
        }
    }
}

/// Whether the accent of `c` changes the right side of its letter: a horn, and a caron written as an apostrophe.
fn has_own_right(c: char) -> bool {
    matches!(c, 'ď' | 'Ľ' | 'ľ' | 'ť' | 'Ơ' | 'ơ' | 'Ư' | 'ư' | '\u{1EDA}'..='\u{1EE3}' | '\u{1EE8}'..='\u{1EF1}')
}

/// The letter that the glyph `name` is with an accent, by its character or, without one, by its parts; `None` for any
/// other glyph. Most Arabic letters that differ in their dots, and their forms, count as accented forms.
pub fn base_of(doc: &Doc, name: &str) -> Option<Arc<str>> {
    let mut entry = doc.order.entry(name)?;
    let mut found = None;
    for _ in 0..DEEP {
        let by_parts = match entry.kind {
            // An i is no accented form of the dotless one it is made of.
            Kind::UpperAccented | Kind::LowerAccented => entry.code.is_none(),
            Kind::Letter | Kind::Alternate => entry.flow == Flow::ToLeft,
            _ => false,
        };
        let plain = entry.code.and_then(char::from_u32).and_then(plain_of).and_then(|c| doc.letter(c));
        let base = plain.or(by_parts.then_some(&entry.base));
        let Some(next) = base.and_then(|base| doc.order.entry(base)).filter(|next| next.name != entry.name) else { break };
        found = Some(Arc::clone(&next.name));
        entry = next;
    }
    found
}

/// The accented forms of each letter, in the order of the font's list.
pub struct Families(HashMap<Arc<str>, Vec<Arc<str>>>);

impl Families {
    pub fn read(doc: &Doc) -> Families {
        let mut all: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
        for entry in &doc.order.entries {
            if let Some(base) = base_of(doc, &entry.name) {
                all.entry(base).or_default().push(Arc::clone(&entry.name));
            }
        }
        Families(all)
    }

    /// The accented forms that have the side `side` of `name`: as wide as it, or on the left beginning where it does.
    fn of(&self, view: &View, name: &str, side: GroupSide) -> Vec<Arc<str>> {
        let Some(family) = self.0.get(name) else { return Vec::new() };
        let doc = &view.doc;
        let width = |n: &str| doc.font.glyph(n).and_then(|g| g.layers.first()).map(|l| l.width);
        let Some(own) = width(name) else { return Vec::new() };
        let changes = |n: &str| {
            let code = doc.order.entry(n).and_then(|e| e.code).and_then(char::from_u32);
            side == GroupSide::Right && code.is_some_and(has_own_right)
        };
        let as_wide = |n: &str| width(n).is_some_and(|w| (w - own).abs() <= view.em() * AS_WIDE);
        let as_far = |n: &str| side == GroupSide::Left && (view.get(n).left() - view.get(name).left()).abs() <= view.em() * AS_FAR;
        family.iter().filter(|n| !changes(n) && (as_wide(n) || as_far(n))).cloned().collect()
    }
}

/// The forms of the letters among `glyphs` that have the same side as their letter, each once and none of `glyphs`: the
/// accented ones, and the joined ones that are free there. With each stands whether it is kerned as its letter, in the same
/// group or in none. A form of several of `glyphs` is that when it is so for one of them. A form that changes `side` is left
/// out, and an accented form alone has none.
fn forms(view: &View, families: &Families, side: GroupSide, glyphs: &[Arc<str>]) -> Vec<(Arc<str>, bool)> {
    let doc = &view.doc;
    let group = |name: &str| doc.font.glyph(name).and_then(|glyph| side.of(&glyph.kern_groups));
    let given: HashSet<&Arc<str>> = glyphs.iter().collect();
    let mut out: Vec<(Arc<str>, bool)> = Vec::new();
    let mut at: HashMap<Arc<str>, usize> = HashMap::new();
    let mut add = |form: Arc<str>, alike: bool| {
        if given.contains(&form) {
            return;
        }
        let nth = *at.entry(Arc::clone(&form)).or_insert(out.len());
        match out.get_mut(nth) {
            Some((_, was)) => *was |= alike,
            None => out.push((form, alike)),
        }
    };
    for glyph in glyphs {
        let of_letter = group(glyph);
        for form in families.of(view, glyph, side) {
            let own = group(&form);
            add(form, own.is_none() || own == of_letter);
        }
    }
    let of_letters: HashSet<(String, Option<&str>)> =
        glyphs.iter().filter_map(|glyph| Some((free_letter(doc, glyph, side)?, group(glyph)))).collect();
    for form in free_forms(doc, glyphs, side) {
        let own = group(&form);
        let alike = own.is_none() || free_letter(doc, &form, side).is_some_and(|letter| of_letters.contains(&(letter, own)));
        add(form, alike);
    }
    out
}

/// `glyphs` with their [`forms`], whatever group those are in: for Groups from Shapes, which groups every glyph anew and
/// shows each one, to be taken out there.
pub fn along(view: &View, families: &Families, side: GroupSide, glyphs: &[Arc<str>]) -> Vec<Arc<str>> {
    let forms = forms(view, families, side, glyphs).into_iter().map(|(form, _)| form);
    glyphs.iter().cloned().chain(forms).collect()
}

/// Glyphs that go to another group together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Going {
    pub glyphs: Vec<Arc<str>>,
    /// The forms of them that are in another group than their letter. They stay there.
    pub stay: Vec<Arc<str>>,
}

impl Going {
    /// Exactly `glyphs`.
    pub fn alone(glyphs: &[Arc<str>]) -> Going {
        Going { glyphs: glyphs.to_vec(), stay: Vec::new() }
    }

    /// `glyphs` with their [`forms`] that are in the group of their letter or in none.
    pub fn with_forms(view: &View, families: &Families, side: GroupSide, glyphs: &[Arc<str>]) -> Going {
        let mut going = Going::alone(glyphs);
        for (form, alike) in forms(view, families, side, glyphs) {
            if alike { going.glyphs.push(form) } else { going.stay.push(form) }
        }
        going
    }
}

craft::ui::words! {
    /// What the window says of groups that lost their last glyph, and of the forms that did not go with their letter.
    pub struct RegroupWords {
        one: count "glyphcraftKernGroups.goneOne" =
            "Group {group} is gone, with its {n} pair. Undo brings them back." | "Group {group} is gone, with its {n} pairs. Undo brings them back.";
        groups: template "glyphcraftKernGroups.goneGroups" = "{groups} groups are gone, with {count} pairs. Undo brings them back.";
        stay: template "glyphcraftKernGroups.stay" = "Still in other groups: {glyphs}";
    }
}

/// The groups that go with a change, and their pairs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    /// Those that have pairs.
    groups: Vec<String>,
    /// How many pairs name them. One that several masters have counts once.
    pairs: usize,
}

impl Gone {
    /// What goes when the groups `emptied` do; `None` when no pair does.
    fn of(font: &Font, emptied: &[Emptied<'_>]) -> Option<Gone> {
        let none = emptied.iter().all(|(_, groups)| groups.is_empty());
        let goes = |on: GroupSide, group: &str| emptied.iter().any(|(side, groups)| *side == on && groups.contains(group));
        let (mut groups, mut pairs) = (BTreeSet::new(), HashSet::new());
        let kerning = &font.kerning;
        for (direction, table) in [(Direction::Ltr, &kerning.ltr), (Direction::Rtl, &kerning.rtl), (Direction::Vertical, &kerning.vertical)] {
            for first in table.0.iter().filter(|_| !none).flat_map(|master| &master.firsts) {
                for (second, _) in &first.seconds {
                    let ends = [(Position::First, &first.first), (Position::Second, second)];
                    for (side, stored) in ends.map(|(position, stored)| (facing(direction, position), stored)) {
                        if let Side::Group(group) = Side::from_stored(stored)
                            && goes(side, &group)
                        {
                            groups.insert((side.name(), group));
                            pairs.insert((direction, first.first.as_str(), second.as_str()));
                        }
                    }
                }
            }
        }
        (!pairs.is_empty()).then(|| Gone { groups: groups.into_iter().map(|(_, group)| group).collect(), pairs: pairs.len() })
    }

    fn told(&self, words: &RegroupWords, t: &Tongue) -> String {
        let pairs = t.count(self.pairs);
        match self.groups.as_slice() {
            [group] => super::fill(&words.one.text(self.pairs as u64, &pairs), "group", group),
            groups => words.groups.fill(&[("groups", &t.count(groups.len())), ("count", &pairs)]),
        }
    }
}

/// What the window says once glyphs have changed their group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regrouped {
    gone: Option<Gone>,
    /// The forms that did not go with their letter.
    stay: Vec<Arc<str>>,
}

impl Regrouped {
    pub fn told(&self, words: &RegroupWords, t: &Tongue) -> String {
        let names: Vec<&str> = self.stay.iter().map(|name| &**name).collect();
        let stay = (!names.is_empty()).then(|| words.stay.fill(&[("glyphs", listed(&names).as_str())]));
        self.gone.as_ref().map(|gone| gone.told(words, t)).into_iter().chain(stay).collect::<Vec<_>>().join(" ")
    }
}

/// Glyphs that change their group, as one undo step.
pub(crate) struct Regroup {
    command: CommandRef,
    gone: Option<Gone>,
}

impl Regroup {
    /// Makes the change. When pairs go with it, the window says so, with a button that takes it back.
    pub(crate) fn make(self, cx: &mut PlaceCx<'_>) {
        self.make_without(Vec::new(), cx);
    }

    /// [`Regroup::make`], where the window also names the forms `stay`, which did not go along.
    pub(crate) fn make_without(self, stay: Vec<Arc<str>>, cx: &mut PlaceCx<'_>) {
        let told = Regrouped { gone: self.gone, stay };
        cx.edit_regroup(self.command, (told.gone.is_some() || !told.stay.is_empty()).then_some(told));
    }
}

/// The change that puts `glyphs` where `to` says on `side`; `None` when they are there.
pub(crate) fn moved(view: &View, side: GroupSide, glyphs: &[Arc<str>], to: &Pick, label: &str) -> Option<Regroup> {
    let font = &view.doc.font;
    let group = |name: &str| font.glyph(name).and_then(|glyph| side.of(&glyph.kern_groups));
    let names: Vec<&str> = glyphs.iter().map(|glyph| &**glyph).collect();
    let plain = |command: CommandRef| Regroup { command, gone: None };
    // The groups that lose their last glyph when `moving` go.
    let emptied = |moving: &BTreeSet<&str>| {
        let mut emptied: BTreeSet<&str> = moving.iter().filter_map(|name| group(name)).collect();
        for glyph in font.glyphs.iter().filter(|glyph| !moving.contains(glyph.name.as_str())) {
            if let Some(stays) = side.of(&glyph.kern_groups) {
                emptied.remove(stays);
            }
        }
        emptied
    };
    // The new group, called `called`, has a copy of the pairs of `of`: those do not go.
    let new = |called: Option<&str>, of: Option<&str>| {
        let mut params = json!({ "side": side.name(), "glyphs": names, "pairsOf": of });
        if let (Some(called), Some(params)) = (called, params.as_object_mut()) {
            params.insert("group".to_string(), json!(called));
        }
        let mut emptied = emptied(&names.iter().copied().collect());
        if let Some(of) = of {
            emptied.remove(of);
        }
        let command = values::batch(label, vec![json!({ "command": "kerning.newGroup", "params": params })]);
        Regroup { command, gone: Gone::of(font, &[(side, emptied)]) }
    };
    let first = names.iter().find_map(|name| group(name));
    match to {
        Pick::Out => {
            let mut groups = Groups::read(font, &values::own_masters(view));
            groups.leave(side, glyphs);
            groups.command(label).map(plain)
        }
        Pick::New if first.is_none() => {
            let params = json!({ "side": side.name(), "glyphs": names, "pairsOfGlyph": names.first()? });
            Some(plain(values::batch(label, vec![json!({ "command": "kerning.newGroup", "params": params })])))
        }
        Pick::New => Some(new(None, first)),
        // A name that was typed and that no group has.
        Pick::Into(into) if !group_exists(font, side, into) => Some(new(Some(into), first)),
        Pick::Into(into) => {
            let into = into.as_str();
            let moving: BTreeSet<&str> = names.iter().copied().filter(|name| group(name) != Some(into)).collect();
            if moving.is_empty() {
                return None;
            }
            let gone = Gone::of(font, &[(side, emptied(&moving))]);
            let command = if side == GroupSide::Right { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
            let params = json!({ "glyphs": moving, "group": into, "deleteEmptied": true });
            Some(Regroup { command: values::batch(label, vec![json!({ "command": command, "params": params })]), gone })
        }
    }
}

/// How many pairs each letter has by itself on one side, in the drawings `masters`.
fn own_pairs<'f>(font: &'f Font, masters: &[String], side: GroupSide) -> HashMap<&'f str, usize> {
    let mut count = HashMap::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let first = facing(direction, Position::First) == side;
        for m in direction.table(&font.kerning).0.iter().filter(|m| masters.contains(&m.master)) {
            for (a, b) in m.firsts.iter().flat_map(|f| f.seconds.iter().map(move |(second, _)| (&f.first, second))) {
                let own = if first { a } else { b };
                if side_group(own).is_none() {
                    *count.entry(own.as_str()).or_default() += 1;
                }
            }
        }
    }
    count
}

/// The change that makes a group of each set of glyphs, on the side it stands with, as one undo step; `None` when every set is
/// a group already.
pub(crate) fn from_shapes(view: &View, sides: &[(GroupSide, &[Vec<Arc<str>>])], label: &str) -> Option<Regroup> {
    let (steps, emptied): (Vec<Value>, Vec<_>) = sides.iter().filter_map(|(side, sets)| groups_of(view, *side, sets)).unzip();
    (!steps.is_empty()).then(|| Regroup { command: values::batch(label, steps), gone: Gone::of(&view.doc.font, &emptied) })
}

/// The groups of one side that go.
type Emptied<'f> = (GroupSide, BTreeSet<&'f str>);

/// The step that makes a group on `side` of each of `sets`, named after the first of its glyphs, and the groups that go;
/// `None` when every set is a group already.
///
/// A set with glyphs of a group gets a copy of the pairs of that group, by which those glyphs keep their kerning. In one
/// without, the glyph that has the most pairs by itself gives them to the others, which keep what they have by themselves
/// where it differs. A group that loses all its glyphs goes, and its name is free for the new group.
fn groups_of<'v>(view: &'v View, side: GroupSide, sets: &[Vec<Arc<str>>]) -> Option<(Value, Emptied<'v>)> {
    let font = &view.doc.font;
    let was: HashMap<&str, &str> = font.glyphs.iter().filter_map(|g| Some((g.name.as_str(), side.of(&g.kern_groups)?))).collect();
    let mut members: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for (letter, group) in &was {
        members.entry(*group).or_default().insert(*letter);
    }
    let is_group = |set: &[Arc<str>]| {
        let all = set.first().and_then(|first| was.get(&**first)).and_then(|group| members.get(*group));
        all.is_some_and(|all| all.len() == set.len() && set.iter().all(|letter| all.contains(&**letter)))
    };
    let sets = sets.iter().map(Vec::as_slice).filter(|set| !set.is_empty() && !is_group(set));
    // The sets with a letter that is in a group now, and those without.
    type Split<'a> = (Vec<&'a [Arc<str>]>, Vec<&'a [Arc<str>]>);
    let (grouped, free): Split<'_> = sets.partition(|set| set.iter().any(|letter| was.contains_key(&**letter)));
    let pairs = own_pairs(font, &values::own_masters(view), side);
    // The set each letter went to last, and for each set the group of now whose pairs it has a copy of.
    let mut into: HashMap<&str, usize> = HashMap::new();
    let mut copies: Vec<Option<&str>> = Vec::new();
    let mut made: Vec<Value> = Vec::new();
    for set in free.iter().chain(&grouped) {
        let kerned = set.iter().find(|letter| into.contains_key(&***letter) || was.contains_key(&***letter));
        let most = || set.iter().enumerate().max_by_key(|(i, letter)| (pairs.get(&***letter).copied().unwrap_or(0), Reverse(*i)));
        let Some(head) = kerned.or_else(|| most().map(|(_, letter)| letter)) else { continue };
        let copied = match into.get(&**head) {
            Some(nth) => copies.get(*nth).copied().flatten(),
            None => was.get(&**head).copied(),
        };
        into.extend(set.iter().map(|letter| (&**letter, copies.len())));
        copies.push(copied);
        let letters: Vec<&str> = set.iter().map(|letter| &**letter).collect();
        made.push(json!({ "glyphs": letters, "pairsOfGlyph": &**head }));
    }
    if made.is_empty() {
        return None;
    }
    // The pairs of a group go when all its letters do and no set that still has letters has a copy of them.
    let kept: HashSet<&str> = into.values().filter_map(|nth| copies.get(*nth).copied().flatten()).collect();
    let goes = |(group, all): &(&&str, &HashSet<&str>)| !kept.contains(**group) && all.iter().all(|letter| into.contains_key(*letter));
    let emptied: BTreeSet<&str> = members.iter().filter(goes).map(|(group, _)| *group).collect();
    let step = json!({ "command": "kerning.newGroups", "params": { "side": side.name(), "sets": made } });
    Some((step, (side, emptied)))
}

#[cfg(test)]
mod gone_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::rc::Rc;

    use glyphcraft_engine::Session;
    use glyphcraft_model::Param;
    use glyphcraft_model::plist::Value as Plist;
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
        for (first, second, value) in [("@A", "@V", -50), ("B", "@V", -32), ("C", "W", -23), ("@A", "Y", -5), ("Y", "@V", 14)] {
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
        put(&mut s, GroupSide::Left, &["Y"], &Pick::Into("A".into()));
        let font = s.font().unwrap();
        let index = KernIndex::new(font);
        let value = |second: &str| index.lookup(Direction::Rtl, &font.masters.first().unwrap().id, "Y", second).unwrap().unwrap().value;
        assert_eq!((value("V"), value("Y")), (14.0, -5.0), "Y keeps its own and takes the group's where it has none");
    }

    #[test]
    fn a_new_group_gives_the_first_letters_values_and_the_rest_keeps_its_own() {
        let mut s = font();
        for (left, right, value) in [("V", "A", -60), ("V", "B", -30), ("W", "A", -44), ("W", "Y", 7)] {
            s.execute("kerning.setPair", &json!({"left": left, "right": right, "value": value})).unwrap();
        }
        let before = all(&s);
        put(&mut s, GroupSide::Right, &["V", "W"], &Pick::New);
        let expected: Vec<_> = before.into_iter().map(|(a, b, v)| (a, b, if (a, b) == ("W", "B") { -30.0 } else { v })).collect();
        assert_eq!(all(&s), expected);
    }

    #[test]
    fn a_letter_that_joins_keeps_its_own_values_and_takes_the_groups_where_it_has_none() {
        let mut s = font();
        let before = all(&s);
        put(&mut s, GroupSide::Left, &["Y"], &Pick::Into("V".into()));
        // The group of A, B and C had a value with Y alone, which the pair of B with the group of V would hide.
        let expected: Vec<_> = before.into_iter().map(|(a, b, v)| (a, b, if (a, b) == ("Y", "Y") { 14.0 } else { v })).collect();
        assert_eq!(all(&s), expected);
    }

    /// Every way in the window by which glyphs come into a group, on both sides and in both drawings: n goes first, h has
    /// another value of its own in Light and the same in Bold, H has 0 in Light only, and T has none.
    #[test]
    fn glyphs_that_come_into_a_group_keep_the_values_they_have_by_themselves() {
        let glyphs = ["n", "h", "H", "T"];
        for (side, setter) in [(GroupSide::Right, "kerning.setRightGroup"), (GroupSide::Left, "kerning.setLeftGroup")] {
            for way in ["new", "into", "typed", "shapes"] {
                let what = format!("{way} on the {}", side.name());
                let mut s = crate::places::testing::font();
                let masters = crate::places::testing::masters(&s);
                let pairs = [("n", 0, -60), ("n", 1, -80), ("h", 0, -55), ("h", 1, -80), ("H", 0, 0)];
                for (glyph, master, value) in pairs {
                    let (left, right) = if side == GroupSide::Right { (glyph, "o") } else { ("o", glyph) };
                    s.execute("kerning.setPair", &json!({"left": left, "right": right, "value": value, "master": masters.get(master)})).unwrap();
                }
                if way == "into" {
                    s.execute(setter, &json!({"glyphs": ["n"], "group": "n"})).unwrap();
                    s.execute("kerning.setPairs", &json!({"pairs": [pair_of(side, "@n", -60)], "master": masters.first()})).unwrap();
                    s.execute("kerning.setPairs", &json!({"pairs": [pair_of(side, "@n", -80)], "master": masters.get(1)})).unwrap();
                }
                let values = |s: &Session| -> Vec<[Option<f64>; 2]> {
                    let index = KernIndex::new(s.font().unwrap());
                    let value = |glyph: &str, master: &String| {
                        let (left, right) = if side == GroupSide::Right { (glyph, "o") } else { ("o", glyph) };
                        index.lookup(Direction::Ltr, master, left, right).unwrap().map(|applied| applied.value)
                    };
                    glyphs.iter().map(|glyph| [0, 1].map(|nth| masters.get(nth).and_then(|master| value(glyph, master)))).collect()
                };
                let undo = s.active().unwrap().history.undo.len();
                match way {
                    "new" => put(&mut s, side, &glyphs, &Pick::New),
                    "into" => put(&mut s, side, &["h", "H", "T"], &Pick::Into("n".into())),
                    "typed" => put(&mut s, side, &glyphs, &Pick::Into("Fresh".into())),
                    _ => {
                        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
                        let made = from_shapes(&view, &[(side, &[names(&glyphs)])], "Groups").unwrap().command;
                        s.execute(&made.id, &made.params).unwrap();
                        None
                    }
                };
                // A group with a typed name begins without values.
                let given = if way == "typed" { [None, None] } else { [Some(-60.0), Some(-80.0)] };
                let [light, bold] = given;
                assert_eq!(values(&s), [[Some(-60.0), Some(-80.0)], [Some(-55.0), Some(-80.0)], [Some(0.0), bold], [light, bold]], "{what}");
                let group = |name: &str| side.of(&s.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string);
                assert!(group("n").is_some() && glyphs.iter().all(|name| group(name) == group("n")), "{what}");
                assert_eq!(s.active().unwrap().history.undo.len(), undo + 1, "{what}");
            }
        }
    }

    /// The pair of `own` on `side` with o.
    fn pair_of(side: GroupSide, own: &str, value: i32) -> Value {
        let (left, right) = if side == GroupSide::Right { (own, "o") } else { ("o", own) };
        json!({ "left": left, "right": right, "value": value })
    }

    /// What went with the change, as its groups and the number of their pairs.
    fn put(s: &mut Session, side: GroupSide, letters: &[&str], to: &Pick) -> Option<(Vec<String>, usize)> {
        let view = View { doc: Doc::read(s, None).unwrap(), weight: 0, store: Rc::default() };
        let Regroup { command, gone } = moved(&view, side, &names(letters), to, "Move").unwrap();
        s.execute(&command.id, &command.params).unwrap();
        gone.map(|gone| (gone.groups, gone.pairs))
    }

    /// Every way out of the group of Y, which only Y has, and which two pairs name: into a group that has glyphs its pairs go,
    /// and that is told; a group with a new name takes them along, and out of every group Y keeps them.
    #[test]
    fn the_pairs_of_a_group_never_go_without_being_counted() {
        let y = || {
            let mut s = font();
            s.execute("kerning.setRightGroup", &json!({"glyphs": ["Y"], "group": "Y"})).unwrap();
            for (right, value) in [("@V", 90), ("A", 70)] {
                s.execute("kerning.setPair", &json!({"left": "@Y", "right": right, "value": value})).unwrap();
            }
            s
        };
        let gone = Some((vec!["Y".to_string()], 2));
        assert_eq!(put(&mut y(), GroupSide::Right, &["Y"], &Pick::Into("A".into())), gone);
        for (letters, to) in [(vec!["Y"], Pick::New), (vec!["Y"], Pick::Into("Fresh".into())), (vec!["Y"], Pick::Out)] {
            let mut s = y();
            let before = all(&s);
            assert_eq!(put(&mut s, GroupSide::Right, &letters, &to), None, "{to:?}");
            assert_eq!(all(&s), before, "{to:?}");
        }
        // B goes first, so the new group has the pairs of A, which C keeps; those of Y go.
        assert_eq!(put(&mut y(), GroupSide::Right, &["B", "Y"], &Pick::New), gone);
        // Another glyph stays in the group.
        assert_eq!(put(&mut y(), GroupSide::Right, &["A", "B"], &Pick::Into("Y".into())), None);
        // No pair names the group.
        let mut s = font();
        s.execute("kerning.setLeftGroup", &json!({"glyphs": ["C"], "group": "C"})).unwrap();
        assert_eq!(put(&mut s, GroupSide::Left, &["C"], &Pick::Into("V".into())), None);
        // Of the two groups that lose their glyphs to the one from the shapes, it has the pairs of that of B.
        let mut s = y();
        s.execute("kerning.setRightGroup", &json!({"glyphs": ["A", "C"], "group": null})).unwrap();
        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
        let shaped = from_shapes(&view, &[(GroupSide::Right, &[names(&["B", "Y"])])], "Groups").unwrap().gone.unwrap();
        assert_eq!((shaped.groups, shaped.pairs), gone.clone().unwrap());
        // B is in two of the sets. The first empties the group of A and copies its pairs, and the second copies those.
        let mut s = y();
        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
        let Regroup { command, gone: told } =
            from_shapes(&view, &[(GroupSide::Right, &[names(&["A", "B", "C", "V"]), names(&["B", "Y"])])], "Groups").unwrap();
        s.execute(&command.id, &command.params).unwrap();
        assert_eq!(told.map(|told| (told.groups, told.pairs)), gone);
        let group = |name: &str| GroupSide::Right.of(&s.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string);
        assert_eq!(["A", "V", "B", "Y"].map(|name| group(name).unwrap()), ["A", "A", "B", "B"]);
        assert!(!serde_json::to_string(&s.font().unwrap().kerning).unwrap().contains("L_Y"), "the pairs of the group Y went");
    }

    /// Y goes from a group of its own, or one that C keeps, to that of V and W.
    #[test]
    fn a_letter_has_the_same_values_in_its_new_group_whether_its_old_one_goes_or_not() {
        for (old, gone) in [(vec!["Y"], Some((vec!["O".to_string()], 1))), (vec!["Y", "C"], None)] {
            let mut s = font();
            s.execute("kerning.setLeftGroup", &json!({"glyphs": old, "group": "O"})).unwrap();
            for (right, value) in [("@O", -50), ("@V", -70)] {
                s.execute("kerning.setPair", &json!({"left": "A", "right": right, "value": value})).unwrap();
            }
            assert_eq!(put(&mut s, GroupSide::Left, &["Y"], &Pick::Into("V".into())), gone, "{old:?}");
            let now = all(&s);
            let of = |a: &str| now.iter().find(|(x, y, _)| (*x, *y) == (a, "Y")).unwrap().2;
            // The pair with the group of A came after the one with O, so -5 was no value of A with Y; for B it was.
            assert_eq!((of("A"), of("B")), (-70.0, -5.0), "{old:?}");
        }
    }

    /// Bold shows the kerning of Light, and its own pairs, which nothing shows, name a group n.
    #[test]
    fn a_new_group_does_not_take_a_name_that_hidden_pairs_use() {
        for shapes in [false, true] {
            let mut s = crate::places::testing::font();
            s.edit("a linked master", |font| {
                let linked = Param::new("Link Metrics With First Master", Plist::Bool(true));
                Arc::make_mut(&mut font.masters).last_mut().unwrap().params.0.push(linked);
                Arc::make_mut(&mut font.kerning).ltr.set("m02", "@MMK_L_n", "o", -5.0);
                Ok(())
            })
            .unwrap();
            if shapes {
                let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
                let made = from_shapes(&view, &[(GroupSide::Right, &[names(&["n", "h"])])], "Groups").unwrap().command;
                s.execute(&made.id, &made.params).unwrap();
            } else {
                put(&mut s, GroupSide::Right, &["n", "h"], &Pick::New);
            }
            let group = |name: &str| GroupSide::Right.of(&s.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string);
            assert_eq!([group("n"), group("h")], [Some("n.2".to_string()), Some("n.2".to_string())], "from shapes: {shapes}");
        }
    }

    #[test]
    fn a_letter_takes_the_kerning_of_its_new_group_and_the_group_it_leaves_empty_goes_with_its_pairs() {
        let mut s = font();
        s.execute("kerning.setRightGroup", &json!({"glyphs": ["Y"], "group": "Y"})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "@Y", "right": "@V", "value": 90})).unwrap();
        let undo = s.active().unwrap().history.undo.len();
        put(&mut s, GroupSide::Right, &["Y"], &Pick::Into("A".into()));
        let now = all(&s);
        let of = |a: &str, b: &str| now.iter().find(|(x, y, _)| (*x, *y) == (a, b)).unwrap().2;
        assert_eq!((of("Y", "V"), of("Y", "W")), (14.0, 9.0), "its exceptions stay");
        assert_eq!(of("Y", "Y"), -5.0, "the value of the group");
        assert!(!serde_json::to_string(&s.font().unwrap().kerning).unwrap().contains("@Y"), "no pair names the group that went");
        assert_eq!(s.active().unwrap().history.undo.len(), undo + 1);
        // A group no pair names can go as well.
        s.execute("kerning.setLeftGroup", &json!({"glyphs": ["C"], "group": "C"})).unwrap();
        put(&mut s, GroupSide::Left, &["C"], &Pick::Into("V".into()));
        assert_eq!(GroupSide::Left.of(&s.font().unwrap().glyph("C").unwrap().kern_groups), Some("V"));
    }

    #[test]
    fn a_new_group_from_the_letters_of_one_moves_nothing() {
        let mut s = font();
        let before = all(&s);
        put(&mut s, GroupSide::Right, &["B", "C"], &Pick::New);
        assert_eq!(all(&s), before);
        let group = |name: &str| GroupSide::Right.of(&s.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string);
        assert!(group("B").is_some() && group("B") == group("C") && group("B") != group("A"));
    }

    /// A and B leave C, which keeps the group. V and Y had none: the pairs of Y are now those of both.
    #[test]
    fn sets_of_glyphs_become_groups_with_the_kerning_their_glyphs_had() {
        let mut s = font();
        let before = all(&s);
        let make = |s: &mut Session, sets: &[&[&str]]| {
            let view = View { doc: Doc::read(s, None).unwrap(), weight: 0, store: Rc::default() };
            let sets: Vec<Vec<Arc<str>>> = sets.iter().map(|set| names(set)).collect();
            from_shapes(&view, &[(GroupSide::Right, sets.as_slice())], "Groups")
                .map(|made| s.execute(&made.command.id, &made.command.params).unwrap())
        };
        let undo = s.active().unwrap().history.undo.len();
        make(&mut s, &[&["A", "B"], &["V", "Y"]]).unwrap();
        let group = |s: &Session, name: &str| GroupSide::Right.of(&s.font().unwrap().glyph(name).unwrap().kern_groups).map(str::to_string);
        assert_eq!(["A", "B", "C", "V", "Y"].map(|name| group(&s, name).unwrap()), ["A.2", "A.2", "A", "V", "V"]);
        let now = all(&s);
        let row = |of: &[(&str, &str, f64)], first: &str| of.iter().filter(|(a, ..)| *a == first).map(|(_, _, v)| *v).collect::<Vec<_>>();
        for (a, b) in [("A", "A"), ("B", "B"), ("C", "C"), ("Y", "Y"), ("V", "Y")] {
            assert_eq!(row(&now, a), row(&before, b), "{a}");
        }
        assert_eq!(s.active().unwrap().history.undo.len(), undo + 1);
        // Both groups go into new ones, so the name of the one of A is free again.
        make(&mut s, &[&["B", "C"], &["A", "W"]]).unwrap();
        assert_eq!(["A", "W", "B", "C"].map(|name| group(&s, name).unwrap()), ["A", "A", "B", "B"]);
        assert_eq!(row(&all(&s), "W"), row(&before, "A"));
        assert!(make(&mut s, &[&["B", "C"]]).is_none(), "they are a group");
    }

    /// Accents over a letter go with it on both sides; a horn and the caron of d change the right one.
    #[test]
    fn accented_forms_go_along_unless_their_accent_changes_the_side() {
        let mut s = Session::with_document();
        for (name, code, width) in
            [("o", "006F", 500), ("odieresis", "00F6", 500), ("ohorn", "01A1", 560), ("d", "0064", 520), ("dcaron", "010F", 520)]
        {
            if s.font().unwrap().glyph(name).is_none() {
                s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
            }
            s.execute("path.addRectangle", &json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500})).unwrap();
            s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": width})).unwrap();
            s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
        }
        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
        let with = |name: &str, side: GroupSide| {
            let mut all: Vec<String> = along(&view, &Families::read(&view.doc), side, &names(&[name])).iter().map(|n| n.to_string()).collect();
            all.sort();
            all
        };
        assert_eq!(with("o", GroupSide::Left), ["o", "odieresis", "ohorn"]);
        assert_eq!(with("o", GroupSide::Right), ["o", "odieresis"]);
        assert_eq!(with("d", GroupSide::Left), ["d", "dcaron"]);
        assert_eq!(with("d", GroupSide::Right), ["d"]);
        assert_eq!(with("odieresis", GroupSide::Left), ["odieresis"], "an accented form alone goes alone");
    }

    /// o and a go together, from two groups: each form is held against the group of its own letter.
    #[test]
    fn a_form_in_another_group_than_its_letter_stays_there() {
        let mut s = Session::with_document();
        let forms = [
            ("o", "006F", Some("round")),
            ("odieresis", "00F6", Some("round")),
            ("ograve", "00F2", Some("bowl")),
            ("oacute", "00F3", None),
            ("a", "0061", Some("bowl")),
            ("adieresis", "00E4", Some("round")),
            ("agrave", "00E0", Some("bowl")),
            ("n", "006E", None),
            ("ntilde", "00F1", Some("round")),
        ];
        for (name, code, group) in forms {
            if s.font().unwrap().glyph(name).is_none() {
                s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
            }
            s.execute("path.addRectangle", &json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500})).unwrap();
            s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": 500})).unwrap();
            s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
            if group.is_some() {
                s.execute("kerning.setLeftGroup", &json!({"glyphs": [name], "group": group})).unwrap();
            }
        }
        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::default() };
        let families = Families::read(&view.doc);
        let going = |glyphs: &[&str]| {
            let Going { mut glyphs, mut stay } = Going::with_forms(&view, &families, GroupSide::Left, &names(glyphs));
            glyphs.sort();
            stay.sort();
            (glyphs, stay)
        };
        assert_eq!(going(&["o"]), (names(&["o", "oacute", "odieresis"]), names(&["ograve"])));
        assert_eq!(going(&["o", "a"]), (names(&["a", "agrave", "o", "oacute", "odieresis"]), names(&["adieresis", "ograve"])));
        assert_eq!(going(&["n"]), (names(&["n"]), names(&["ntilde"])), "a letter without a group is in another one than its form");
        assert_eq!(going(&["o", "ograve"]), (names(&["o", "oacute", "odieresis", "ograve"]), names(&[])), "one that is selected goes");
    }
}
