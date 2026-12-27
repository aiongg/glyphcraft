//! 23.3.4 Suggest Groups: which letters could share their kerning, as a list to tick. Letters built from the same one stand
//! apart from those whose sides are only similar.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use egui::{Align2, FontId, Rect, Sense, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, icons, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing};
use glyphcraft_widgets::{Beside, form};

use super::pairs::{TICK, tick};
use super::preview::{counted, sentence};

/// The sides of a letter, their icons and the commands that put letters into a group there.
const SIDES: [(GroupSide, &str, &str); 2] =
    [(GroupSide::Left, "kern-group-left", "kerning.setLeftGroup"), (GroupSide::Right, "kern-group-right", "kerning.setRightGroup")];
const HEADINGS: [&str; 2] = ["Built from the Same Letter", "Similar Side"];

/// The height of a row; the room of an icon, of a group's name, of a letter and of the count.
const ROW: f32 = 30.0;
const ICON: f32 = 20.0;
const NAME: f32 = 120.0;
const LETTER: f32 = 28.0;
const COUNT: f32 = 76.0;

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
    /// The place in [`HEADINGS`].
    kind: usize,
    /// The clusters it is about by their places: one, or one of each side with the same letters.
    of: Vec<(usize, About)>,
    sides: [bool; 2],
    name: String,
    joins: bool,
    /// The letters to show, and how many come into the group.
    letters: Vec<String>,
    count: usize,
}

struct Found {
    clusters: Vec<Cluster>,
    rows: Vec<Row>,
    /// Why letters are left out, and how many.
    left_out: Vec<(String, usize)>,
}

#[derive(Default)]
pub struct Suggest {
    worked: Beside<Found>,
    /// What is seen, and the font and the state of it that it was worked out for.
    seen: Option<(u64, u64, Rc<Result<Found, String>>)>,
    /// The places of the rows without a tick.
    unticked: BTreeSet<usize>,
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

fn rows(clusters: &[Cluster], taken: &[HashSet<String>; 2]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    // Rows of both sides with the same letters become one.
    let mut at: BTreeMap<(usize, Vec<String>, String, bool, usize), usize> = BTreeMap::new();
    for (place, cluster) in clusters.iter().enumerate() {
        let new_name = |head: &str| {
            let taken = taken.get(cluster.side);
            let is_free = |name: &String| taken.is_none_or(|taken| !taken.contains(name));
            let mut names = std::iter::once(head.to_owned()).chain((2..=clusters.len() + 2).map(|number| format!("{head}.{number}")));
            names.find(is_free).unwrap_or_else(|| head.to_owned())
        };
        let mut add = |kind: usize, part: About, letters: Vec<String>, count: usize| {
            let joins = cluster.into.is_some() && !matches!(part, About::Family(_));
            let name = match cluster.into.as_ref().filter(|_| joins) {
                Some(group) => group.clone(),
                None => new_name(letters.first().map_or("", String::as_str)),
            };
            let row = *at.entry((kind, letters.clone(), name.clone(), joins, count)).or_insert_with(|| {
                rows.push(Row { kind, of: Vec::new(), sides: [false; 2], name, joins, letters, count });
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
            add(0, About::Joining, cluster.joining.clone(), cluster.joining.len());
        }
        for (nth, family) in cluster.families.iter().enumerate().filter(|(_, family)| family.len() > 1) {
            add(0, About::Family(nth), family.clone(), family.len());
        }
        if cluster.families.len() > 1 || (cluster.into.is_some() && !cluster.families.is_empty()) {
            let heads = cluster.families.iter().filter_map(|family| family.first().cloned()).collect();
            add(1, About::Similar, heads, cluster.families.iter().map(Vec::len).sum());
        }
    }
    rows.sort_by(|one, other| one.kind.cmp(&other.kind).then_with(|| other.count.cmp(&one.count)));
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
    let groups = SIDES.iter().enumerate().flat_map(|(at, (side, ..))| clusters(at, &reply["groups"][side.name()]));
    let clusters: Vec<Cluster> = groups.collect();
    let taken = SIDES.map(|(side, ..)| taken(font, side));
    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    // One that keeps its group on a side is named with that side.
    for skipped in reply["skipped"].as_array().into_iter().flatten().filter(|skipped| skipped.get("side").is_none()) {
        *reasons.entry(skipped["reason"].as_str().unwrap_or_default()).or_default() += 1;
    }
    let left_out = reasons.into_iter().map(|(reason, count)| (sentence(reason), count)).collect();
    Ok(Found { rows: rows(&clusters, &taken), clusters, left_out })
}

/// The letters that come into groups, by the side: the new groups, and those that are there with what joins them.
type Made = [(Vec<Vec<String>>, Vec<(String, Vec<String>)>); 2];

impl Found {
    fn made(&self, unticked: &BTreeSet<usize>) -> Made {
        let mut ticked: HashSet<(usize, usize)> = HashSet::new();
        let (mut joining, mut similar) = (HashSet::new(), HashSet::new());
        for (_, row) in self.rows.iter().enumerate().filter(|(at, _)| !unticked.contains(at)) {
            for (cluster, part) in &row.of {
                match part {
                    About::Joining => _ = joining.insert(*cluster),
                    About::Family(nth) => _ = ticked.insert((*cluster, *nth)),
                    About::Similar => _ = similar.insert(*cluster),
                }
            }
        }
        let mut made = Made::default();
        for (at, cluster) in self.clusters.iter().enumerate() {
            let Some((sets, joins)) = made.get_mut(cluster.side) else { continue };
            // Without a tick the letters built from one stay out, and it goes by itself.
            let families = cluster.families.iter().enumerate().map(|(nth, family)| {
                let whole = ticked.contains(&(at, nth));
                family.iter().take(if whole { family.len() } else { 1 }).cloned().collect::<Vec<String>>()
            });
            let mut into = if joining.contains(&at) { cluster.joining.clone() } else { Vec::new() };
            if !similar.contains(&at) {
                sets.extend(families.filter(|family| family.len() > 1));
            } else if cluster.into.is_some() {
                into.extend(families.flatten());
            } else {
                sets.push(families.flatten().collect());
            }
            if let Some(group) = cluster.into.as_ref().filter(|_| !into.is_empty()) {
                joins.push((group.clone(), into));
            }
        }
        made
    }
}

/// The icon of a group's side, its name and its letters, as many as there is room for.
fn group_in(ui: &Ui, cx: &Cx<'_>, rect: Rect, sides: [bool; 2], name: &str, letters: &[&str]) {
    let look = Look::of(ui);
    let mut x = rect.left();
    for ((_, icon, _), on) in SIDES.iter().zip(sides) {
        if on {
            icons::paint(ui.painter(), pos2(x + 8.0, rect.center().y), icon, 16.0, look.quiet);
        }
        x += ICON;
    }
    let (named, shown) = rect.with_min_x(x).split_left_right_at_x((x + NAME).min(rect.right()));
    words(ui, named, name, look.text);
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let mut fit = (shown.width() / LETTER) as usize;
    if letters.len() > fit {
        fit = fit.saturating_sub(1);
    }
    for (at, letter) in letters.iter().take(fit).enumerate() {
        let cell = Rect::from_min_size(pos2(shown.left() + at as f32 * LETTER, shown.top()), vec2(LETTER, shown.height()));
        cx.letters.paint_in(ui.painter(), doc, letter, master, cell, look.ink);
    }
    if letters.len() > fit {
        let rest = shown.with_min_x(shown.left() + fit as f32 * LETTER + gap::XS);
        words_in(ui, rest, &format!("+{}", letters.len() - fit), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
    }
}

/// A row with one group of the font.
pub fn group_line(ui: &mut Ui, cx: &Cx<'_>, side: GroupSide, name: &str, letters: &[&str]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    group_in(ui, cx, rect, SIDES.map(|one| one.0 == side), name, letters);
}

/// A line of the list.
enum Line {
    /// A section and the places of its rows.
    Heading(usize, std::ops::Range<usize>),
    Row(usize),
}

impl Suggest {
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, worked) = self.seen.as_ref()?;
        worked.as_ref().as_ref().ok().filter(|_| (*font, *revision) == (doc.id, doc.revision))
    }

    fn head(&self, ui: &mut Ui, found: &Found) {
        let made = found.made(&self.unticked);
        let groups: usize = made.iter().map(|(sets, joins)| sets.len() + joins.len()).sum();
        let letters: HashSet<&String> =
            made.iter().flat_map(|(sets, joins)| sets.iter().flatten().chain(joins.iter().flat_map(|join| &join.1))).collect();
        let mut said = match found.rows.len() {
            0 => "No groups to suggest".to_owned(),
            _ => format!("{}, {}", counted(groups, "group"), counted(letters.len(), "letter")),
        };
        let left_out: usize = found.left_out.iter().map(|(_, count)| count).sum();
        if left_out > 0 {
            said.push_str(&format!(", {left_out} left out"));
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_in(ui, rect, &said, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::RIGHT_CENTER);
        if left_out > 0 {
            response.on_hover_ui(|ui| {
                for (why, count) in &found.left_out {
                    ui.label(format!("{count}: {why}"));
                }
            });
        }
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, found: &Found) {
        let look = Look::of(ui);
        let mut lines = Vec::new();
        for kind in 0..HEADINGS.len() {
            let from = found.rows.partition_point(|row| row.kind < kind);
            let to = found.rows.partition_point(|row| row.kind <= kind);
            if from < to {
                lines.push(Line::Heading(kind, from..to));
                lines.extend((from..to).map(Line::Row));
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, lines.len());
        // The rows clicked, and whether they get a tick.
        let mut turned = None;
        scroll.show_rows(ui, height, lines.len(), |ui, shown| {
            for line in lines.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (places, id, name) = match line {
                    Line::Heading(kind, places) => (places.clone(), ("section", *kind), HEADINGS.get(*kind).copied().unwrap_or_default()),
                    Line::Row(at) => (*at..at + 1, ("row", *at), found.rows.get(*at).map_or("", |row| row.name.as_str())),
                };
                let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                let on = !places.clone().any(|place| self.unticked.contains(&place));
                let ticked = tick(ui, rect, id, name, on);
                let rest = rect.with_min_x(rect.left() + TICK);
                match line {
                    Line::Heading(..) => {
                        words_in(ui, rest, name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                        let count = rest.with_max_x(rest.right() - gap::S);
                        words_in(ui, count, &places.len().to_string(), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                    }
                    Line::Row(at) => {
                        if let Some(row) = found.rows.get(*at) {
                            let letters: Vec<&str> = row.letters.iter().map(String::as_str).collect();
                            let (group, count) = rest.split_left_right_at_x(rest.right() - COUNT);
                            group_in(ui, cx, group, row.sides, &row.name, &letters);
                            let text = if row.joins { format!("+{}", row.count) } else { counted(row.count, "letter") };
                            let count = count.with_max_x(count.right() - gap::S);
                            words_in(ui, count, &text, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                        }
                    }
                }
                if response.clicked() || ticked {
                    turned = Some((places, !on));
                }
                let row = if let Line::Row(at) = line { found.rows.get(*at) } else { None };
                if let Some(row) = row {
                    response.on_hover_ui(|ui| {
                        let group = if row.joins { format!("Join the group {}", row.name) } else { format!("New group {}", row.name) };
                        ui.label(group);
                        ui.label(row.letters.join(", "));
                    });
                }
            }
        });
        if let Some((places, on)) = turned.filter(|_| fresh(ui)) {
            for place in places {
                if on {
                    self.unticked.remove(&place);
                } else {
                    self.unticked.insert(place);
                }
            }
            ui.ctx().request_repaint();
        }
    }
}

impl Part for Suggest {
    fn room(&self) -> Room {
        Room::Size([640.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if let Some(worked) = self.worked.get(ui, cx, "", found) {
            if self.now(cx).is_none() {
                self.unticked.clear();
                // The buttons were drawn without the list.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, worked));
        }
        let Some((.., worked)) = self.seen.as_ref().filter(|(font, ..)| *font == doc.id) else {
            form::note(ui, "Comparing the sides of the letters…", Look::of(ui).quiet);
            return;
        };
        let worked = Rc::clone(worked);
        match worked.as_ref() {
            Err(problem) => form::warn(ui, &sentence(problem)),
            Ok(found) => {
                self.head(ui, found);
                self.list(ui, cx, found);
            }
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Make Groups" || self.now(cx).is_some_and(|found| (0..found.rows.len()).any(|place| !self.unticked.contains(&place)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Make Groups" {
            return true;
        }
        let Some(made) = self.now(cx).map(|found| found.made(&self.unticked)) else { return false };
        cx.work(move |session, _, _| {
            let done = session.one_step("Suggest Groups", |session| {
                for ((side, _, command), (sets, joins)) in SIDES.iter().zip(&made) {
                    for (group, letters) in joins {
                        session.execute(command, &json!({ "glyphs": letters, "group": group }))?;
                    }
                    if !sets.is_empty() {
                        let sets: Vec<Value> = sets.iter().map(|letters| json!({ "glyphs": letters })).collect();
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
