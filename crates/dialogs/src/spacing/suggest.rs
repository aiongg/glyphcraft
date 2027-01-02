//! 23.3.4 Suggest Groups: which letters could share their kerning, as rows to tick. Letters built from the same one are
//! gathered in one line; those whose sides are only similar have a row for each side.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, json, own, plain};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing};
use glyphcraft_widgets::blocks::{Drawn, Gathered, Gathering, LetterOverlay, LetterSet, Overlaid, OverlayCard, warning};
use glyphcraft_widgets::{Beside, form};

use super::preview::{reason, sentence};

/// The sides of a letter and the commands that put letters into a group there.
const SIDES: [(GroupSide, &str); 2] = [(GroupSide::Left, "kerning.setLeftGroup"), (GroupSide::Right, "kerning.setRightGroup")];
/// The letters a group of similar sides is named after, the first that is in it.
const NAMING: [&str; 7] = ["o", "n", "H", "O", "l", "v", "b"];
/// The kind of a row that goes to the line of the same letters, and of one that gets a card.
const SAME: usize = 0;
const ALIKE: usize = 1;

/// Letters of one side that can be in one group.
#[derive(Debug, PartialEq)]
struct Cluster {
    /// The place in [`SIDES`].
    side: usize,
    /// The group that others are in already.
    into: Option<String>,
    /// Those built from a letter that is in the group already.
    joining: Vec<String>,
    /// The others: each letter with those built from it, itself first.
    families: Vec<Vec<String>>,
}

/// What a row of the list says about a cluster.
#[derive(Clone, Copy, Debug, PartialEq)]
enum About {
    Joining,
    Family(usize),
    Similar,
}

struct Row {
    /// [`SAME`] or [`ALIKE`].
    kind: usize,
    /// The clusters it is about by their places: one, or one of each side with the same letters.
    of: Vec<(usize, About)>,
    sides: [bool; 2],
    name: String,
    joins: bool,
    letters: Vec<String>,
    /// Those in the group already, for a row that joins one.
    there: Vec<String>,
}

struct Found {
    clusters: Vec<Cluster>,
    rows: Vec<Row>,
    /// The names no new group can have, by the side.
    taken: [HashSet<String>; 2],
    /// Why letters are left out, in the words of the engine, and how many.
    left_out: Vec<(String, usize)>,
}

#[derive(Default)]
pub struct Suggest {
    worked: Beside<Found>,
    /// What is seen, and the font and the state of it that it was worked out for.
    seen: Option<(u64, u64, Rc<Result<Found, String>>)>,
    /// The places of the rows without a tick.
    unticked: BTreeSet<usize>,
    /// The letters left out of a card, by the place of its row.
    out: BTreeSet<(usize, String)>,
    /// Whether the line of the same letters shows its list.
    open: bool,
}

/// The clusters of one side in the answer of the engine.
fn clusters(side: usize, groups: &Value) -> Vec<Cluster> {
    let read = |group: &Value| {
        let letters: Vec<&str> = group["glyphs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mut cluster = Cluster { side, into: None, joining: Vec::new(), families: Vec::new() };
        if group["exists"].as_bool() == Some(true) {
            cluster.into = group["name"].as_str().map(str::to_owned);
        }
        let head = |letter: &str| group["from"][letter].as_str().map(str::to_owned);
        for letter in letters.iter().filter(|letter| head(letter).is_none()) {
            cluster.families.push(vec![(*letter).to_owned()]);
        }
        for letter in &letters {
            let Some(head) = head(letter) else { continue };
            match cluster.families.iter_mut().find(|family| family.first() == Some(&head)) {
                Some(family) => family.push((*letter).to_owned()),
                None => cluster.joining.push((*letter).to_owned()),
            }
        }
        cluster
    };
    groups.as_array().into_iter().flatten().map(read).collect()
}

/// A name for a new group of these letters that no group of that side has.
fn new_name(letters: &[String], taken: &HashSet<String>, most: usize, kind: usize) -> String {
    let named = NAMING.iter().find(|name| kind == ALIKE && letters.iter().any(|letter| letter == *name)).map(|name| (*name).to_owned());
    let head = named.or_else(|| letters.first().cloned()).unwrap_or_default();
    let mut names = std::iter::once(head.clone()).chain((2..=most + 2).map(|number| format!("{head}.{number}")));
    names.find(|name| !taken.contains(name)).unwrap_or(head)
}

fn rows(clusters: &[Cluster], taken: &[HashSet<String>; 2]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let empty = HashSet::new();
    // Sets of the same letters on both sides are one row of the list; a card is for one side.
    let mut at: BTreeMap<(usize, Vec<String>, String, bool, Option<usize>), usize> = BTreeMap::new();
    for (place, cluster) in clusters.iter().enumerate() {
        let mut add = |kind: usize, part: About, letters: Vec<String>| {
            let joins = cluster.into.is_some() && !matches!(part, About::Family(_));
            let name = match cluster.into.as_ref().filter(|_| joins) {
                Some(group) => group.clone(),
                None => new_name(&letters, taken.get(cluster.side).unwrap_or(&empty), clusters.len(), kind),
            };
            let side = (kind == ALIKE).then_some(cluster.side);
            let row = *at.entry((kind, letters.clone(), name.clone(), joins, side)).or_insert_with(|| {
                rows.push(Row { kind, of: Vec::new(), sides: [false; 2], name, joins, letters, there: Vec::new() });
                rows.len() - 1
            });
            if let Some(row) = rows.get_mut(row) {
                row.of.push((place, part));
                if let Some(side) = row.sides.get_mut(cluster.side) {
                    *side = true;
                }
            }
        };
        if !cluster.joining.is_empty() {
            add(SAME, About::Joining, cluster.joining.clone());
        }
        for (nth, family) in cluster.families.iter().enumerate().filter(|(_, family)| family.len() > 1) {
            add(SAME, About::Family(nth), family.clone());
        }
        if cluster.families.len() > 1 || (cluster.into.is_some() && !cluster.families.is_empty()) {
            let heads = cluster.families.iter().filter_map(|family| family.first().cloned()).collect();
            add(ALIKE, About::Similar, heads);
        }
    }
    // Small letters before capitals, and the cards for the left glyph of a pair before those for the right one.
    let order =
        |row: &Row| (row.kind, row.letters.first().is_some_and(|name| name.starts_with(char::is_uppercase)), row.sides.first() == Some(&true));
    rows.sort_by(|one, other| order(one).cmp(&order(other)).then_with(|| other.letters.len().cmp(&one.letters.len())));
    rows
}

/// The names a new group can't have: those of groups with letters, and those pairs still name.
fn taken(font: &Font, side: GroupSide) -> HashSet<String> {
    let mut taken: HashSet<String> = font.glyphs.iter().filter_map(|glyph| side.of(&glyph.kern_groups).map(str::to_owned)).collect();
    for direction in Direction::ALL {
        let faces = |position| facing(direction, position) == side;
        for pairs in direction.table(&font.kerning).0.iter().flat_map(|master| &master.firsts) {
            let first = faces(Position::First).then_some(&pairs.first);
            let seconds = pairs.seconds.iter().filter(|_| faces(Position::Second)).map(|(second, _)| second);
            taken.extend(first.into_iter().chain(seconds).filter_map(|name| match Side::from_stored(name) {
                Side::Group(group) => Some(group),
                Side::Glyph(_) => None,
            }));
        }
    }
    taken
}

fn found(session: &mut Session) -> Result<Found, String> {
    let reply = session.execute("kerning.buildGroups", &json!({ "toExisting": true })).map_err(|e| plain(&e))?;
    let font = session.font().map_err(|e| plain(&e))?;
    let groups = SIDES.iter().enumerate().flat_map(|(at, (side, _))| clusters(at, &reply["groups"][side.name()]));
    let clusters: Vec<Cluster> = groups.collect();
    let taken = SIDES.map(|(side, _)| taken(font, side));
    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    // One that keeps its group on a side is named with that side.
    for skipped in reply["skipped"].as_array().into_iter().flatten().filter(|skipped| skipped.get("side").is_none()) {
        *reasons.entry(skipped["reason"].as_str().unwrap_or_default()).or_default() += 1;
    }
    let left_out = reasons.into_iter().map(|(reason, count)| (reason.to_owned(), count)).collect();
    let mut rows = rows(&clusters, &taken);
    for row in rows.iter_mut().filter(|row| row.kind == ALIKE && row.joins) {
        let Some((side, _)) = row.sides.iter().position(|side| *side).and_then(|at| SIDES.get(at)) else { continue };
        let members = font.glyphs.iter().filter(|glyph| side.of(&glyph.kern_groups) == Some(row.name.as_str()));
        row.there = members.map(|glyph| glyph.name.to_string()).collect();
    }
    Ok(Found { rows, clusters, taken, left_out })
}

/// The groups that are made, by the side: the new ones with their names, and those that are there with what joins them. A
/// new group of letters built from one has no name here: it gets that of its first.
type Made = [(Vec<(Option<String>, Vec<String>)>, Vec<(String, Vec<String>)>); 2];

impl Found {
    fn made(&self, unticked: &BTreeSet<usize>, out: &BTreeSet<(usize, String)>) -> Made {
        let mut whole: HashSet<(usize, usize)> = HashSet::new();
        let mut joining = HashSet::new();
        // The clusters with a ticked card, and the row of it.
        let mut similar: BTreeMap<usize, usize> = BTreeMap::new();
        for (at, row) in self.rows.iter().enumerate().filter(|(at, _)| !unticked.contains(at)) {
            for (cluster, part) in &row.of {
                match part {
                    About::Joining => _ = joining.insert(*cluster),
                    About::Family(nth) => _ = whole.insert((*cluster, *nth)),
                    About::Similar => _ = similar.insert(*cluster, at),
                }
            }
        }
        let none = HashSet::new();
        let mut made = Made::default();
        for (at, cluster) in self.clusters.iter().enumerate() {
            let Some((sets, joins)) = made.get_mut(cluster.side) else { continue };
            let card = similar.get(&at).copied();
            let mut taking = Vec::new();
            let mut into = if joining.contains(&at) { cluster.joining.clone() } else { Vec::new() };
            for (nth, family) in cluster.families.iter().enumerate() {
                // Without a tick the letters built from one stay out, and it goes by itself.
                let keep = if whole.contains(&(at, nth)) { family.len() } else { 1 };
                let letters: Vec<String> = family.iter().take(keep).cloned().collect();
                if card.is_some_and(|row| family.first().is_some_and(|head| !out.contains(&(row, head.clone())))) {
                    taking.extend(letters);
                } else if letters.len() > 1 {
                    sets.push((None, letters));
                }
            }
            if cluster.into.is_some() {
                into.extend(taking);
            } else if taking.len() > 1 {
                let name = new_name(&taking, self.taken.get(cluster.side).unwrap_or(&none), self.clusters.len(), ALIKE);
                sets.push((Some(name), taking));
            }
            if let Some(group) = cluster.into.as_ref().filter(|_| !into.is_empty()) {
                joins.push((group.clone(), into));
            }
        }
        made
    }
}

impl Suggest {
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, worked) = self.seen.as_ref()?;
        worked.as_ref().as_ref().ok().filter(|_| (*font, *revision) == (doc.id, doc.revision))
    }

    fn count(&self, found: &Found) -> usize {
        found.made(&self.unticked, &self.out).iter().map(|(sets, joins)| sets.len() + joins.len()).sum()
    }

    fn turn(&mut self, row: usize) {
        if !self.unticked.remove(&row) {
            self.unticked.insert(row);
        }
    }

    fn same(&mut self, ui: &mut Ui, cx: &Cx<'_>, found: &Found) {
        let rows: Vec<(usize, &Row)> = found.rows.iter().enumerate().filter(|(_, row)| row.kind == SAME).collect();
        if rows.is_empty() {
            return;
        }
        let sets: Vec<LetterSet> = rows
            .iter()
            .map(|(at, row)| LetterSet {
                letters: row.letters.clone(),
                name: row.name.clone(),
                // The left side of a glyph is that of the right glyph of a pair.
                second: (row.sides != [true, true]).then_some(row.sides.first() == Some(&true)),
                on: !self.unticked.contains(at),
            })
            .collect();
        match Gathered::new("Same letter", &sets).open(self.open).show(ui, Drawn::of(cx)) {
            Some(Gathering::Open) => self.open = !self.open,
            Some(Gathering::One(at)) => {
                if let Some((row, _)) = rows.get(at) {
                    self.turn(*row);
                }
            }
            Some(Gathering::All) => {
                let all = sets.iter().all(|set| set.on);
                for (row, _) in &rows {
                    if all {
                        self.unticked.insert(*row);
                    } else {
                        self.unticked.remove(row);
                    }
                }
            }
            None => {}
        }
    }

    fn cards(&mut self, ui: &mut Ui, cx: &Cx<'_>, found: &Found) {
        let rows: Vec<(usize, &Row)> = found.rows.iter().enumerate().filter(|(_, row)| row.kind == ALIKE).collect();
        let none = HashSet::new();
        let cards: Vec<OverlayCard> = rows
            .iter()
            .map(|(at, row)| {
                let out: Vec<bool> = row.letters.iter().map(|letter| self.out.contains(&(*at, letter.clone()))).collect();
                let kept: Vec<String> = row.letters.iter().zip(&out).filter(|(_, out)| !**out).map(|(letter, _)| letter.clone()).collect();
                let taken = row.sides.iter().position(|side| *side).and_then(|side| found.taken.get(side)).unwrap_or(&none);
                let name = if row.joins { row.name.clone() } else { new_name(&kept, taken, found.clusters.len(), ALIKE) };
                let left = row.sides.first() != Some(&true);
                OverlayCard { name, letters: row.letters.clone(), there: row.there.clone(), left, on: !self.unticked.contains(at), out }
            })
            .collect();
        let empty = if found.rows.is_empty() { "Nothing to suggest" } else { "" };
        match LetterOverlay::new(&cards).empty(empty).show(ui, Drawn::of(cx)) {
            Some(Overlaid::Card(card)) => {
                if let Some((row, _)) = rows.get(card) {
                    self.turn(*row);
                }
            }
            Some(Overlaid::Letter(card, letter)) => {
                let name = cards.get(card).and_then(|card| card.letters.get(letter));
                if let Some(((row, _), name)) = rows.get(card).zip(name) {
                    let key = (*row, name.clone());
                    if !self.out.remove(&key) {
                        self.out.insert(key);
                    }
                }
            }
            None => {}
        }
    }
}

impl Part for Suggest {
    fn room(&self) -> Room {
        Room::Size([680.0, 640.0])
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(found) = self.now(cx).filter(|found| !found.left_out.is_empty()) else { return };
        let why: Vec<String> = found.left_out.iter().map(|(why, count)| format!("{count}: {}", reason(why))).collect();
        warning(ui, own(why.join("\n")));
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let count = self.now(cx).map_or(0, |found| self.count(found));
        (button == "Create" && count > 0).then(|| glyphcraft_kit::fill!("Create {count}", count))
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if let Some(worked) = self.worked.get(ui, cx, "", found) {
            if self.now(cx).is_none() {
                self.unticked.clear();
                self.out.clear();
                // The buttons were drawn without the cards.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, worked));
        }
        let Some((.., worked)) = self.seen.as_ref().filter(|(font, ..)| *font == doc.id) else {
            LetterOverlay::new(&[]).empty("Comparing letters…").show(ui, None);
            return;
        };
        let worked = Rc::clone(worked);
        match worked.as_ref() {
            Err(problem) => form::warn(ui, &sentence(problem)),
            Ok(found) => {
                self.same(ui, cx, found);
                // The open list takes the place of the cards.
                if !self.open {
                    self.cards(ui, cx, found);
                }
            }
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Create" || self.now(cx).is_some_and(|found| self.count(found) > 0)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Create" {
            return true;
        }
        let Some(made) = self.now(cx).map(|found| found.made(&self.unticked, &self.out)) else { return false };
        cx.work(move |session, _, _| {
            let done = session.one_step("Suggest Groups", |session| {
                for ((side, command), (sets, joins)) in SIDES.iter().zip(&made) {
                    for (group, letters) in joins {
                        session.execute(command, &json!({ "glyphs": letters, "group": group }))?;
                    }
                    if !sets.is_empty() {
                        let sets: Vec<Value> = sets
                            .iter()
                            .map(|(name, letters)| match name {
                                Some(name) => json!({ "glyphs": letters, "group": name }),
                                None => json!({ "glyphs": letters }),
                            })
                            .collect();
                        session.execute("kerning.newGroups", &json!({ "side": side.name(), "sets": sets }))?;
                    }
                }
                Ok(())
            });
            done.err().map(|e| plain(&e))
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use super::{Cluster, Found, rows};

    /// A letter left out of a card joins no group of that card; the letters built from it still make their own group, and
    /// one letter alone makes none.
    #[test]
    fn a_letter_left_out_stays_out() {
        let names = |letters: &[&str]| letters.iter().map(|letter| (*letter).to_owned()).collect::<Vec<_>>();
        let families = vec![names(&["m"]), names(&["n", "nacute"]), names(&["r"])];
        let clusters = vec![Cluster { side: 0, into: None, joining: Vec::new(), families }];
        let taken = [HashSet::new(), HashSet::new()];
        let found = Found { rows: rows(&clusters, &taken), clusters, taken, left_out: Vec::new() };
        let card = found.rows.iter().position(|row| row.letters == names(&["m", "n", "r"])).expect("the card");

        let [left, _] = found.made(&BTreeSet::new(), &BTreeSet::from([(card, "n".to_owned())]));
        assert_eq!(left.0, vec![(None, names(&["n", "nacute"])), (Some("m".to_owned()), names(&["m", "r"]))]);

        let out = BTreeSet::from([(card, "n".to_owned()), (card, "r".to_owned())]);
        let [left, _] = found.made(&BTreeSet::new(), &out);
        assert_eq!(left.0, vec![(None, names(&["n", "nacute"]))]);
    }
}
