//! 23.3.6 Clean Up Kerning: the pairs of no use in every master, how many there are of each kind, and what applies in their
//! place.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, json, own, plain, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::blocks::{Drawn, Kern, PairRow, PairRows, Side, TickCount, warning};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::{Beside, form};

use super::pairs::letter;

const COMMAND: &str = "kerning.cleanUp";
const KINDS: [&str; 3] = ["Deleted glyphs", "Same as group", "Up to"];
const MISSING: usize = 0;
const COVERED: usize = 1;
const SMALL: usize = 2;

/// The most the field takes, and what it begins with.
const MOST: f64 = 1_000.0;
const LITTLE: f64 = 3.0;

struct Found {
    /// The pairs that go, each in the masters where it does.
    rows: Vec<PairRow>,
    /// In how many masters each goes, where neither one nor all.
    masters: Vec<Option<usize>>,
    /// How many pairs there are of each kind.
    counts: [usize; 3],
    /// How many pairs of groups come in place of pairs of their letters.
    made: usize,
    unread: u64,
    params: Value,
}

/// The font, the state of it and the question something was worked out for, and that.
type Seen = (u64, u64, String, Rc<Result<Found, String>>);

pub struct CleanUp {
    on: [bool; 3],
    up_to: f64,
    worked: Beside<Found>,
    seen: Option<Seen>,
}

impl Default for CleanUp {
    fn default() -> CleanUp {
        CleanUp { on: [true, true, false], up_to: LITTLE, worked: Beside::default(), seen: None }
    }
}

fn params(on: [bool; 3], up_to: f64) -> Value {
    let [missing, covered, small] = on;
    let mut params = json!({ "everywhere": true, "missing": missing, "covered": covered });
    if let Some(params) = params.as_object_mut().filter(|_| small) {
        params.insert("upTo".to_owned(), json!(up_to));
    }
    params
}

/// A pair by its direction and its sides, in whatever master.
type Key = (String, String, String);

fn key(pair: &Value) -> Option<Key> {
    let word = |key: &str| pair[key].as_str().map(str::to_owned);
    Some((word("direction")?, word("left")?, word("right")?))
}

/// The place in [`KINDS`] of the reason a pair goes for.
fn kind_of(reason: &Value) -> usize {
    match reason.as_str().unwrap_or_default() {
        "covered" => COVERED,
        "small" => SMALL,
        _ => MISSING,
    }
}

fn count_of(pairs: &Value) -> usize {
    pairs.as_array().into_iter().flatten().filter_map(key).collect::<BTreeSet<_>>().len()
}

/// The kind of each pair, as its row in the list says.
fn kinds(removed: &Value) -> HashMap<Key, usize> {
    let mut kinds = HashMap::new();
    for pair in removed.as_array().into_iter().flatten() {
        if let Some(key) = key(pair) {
            kinds.entry(key).or_insert_with(|| kind_of(&pair["reason"]));
        }
    }
    kinds
}

/// What the command would do with `params`.
fn asked(session: &mut Session, params: &Value) -> Result<Value, String> {
    let mut asked = params.clone();
    if let Some(asked) = asked.as_object_mut() {
        asked.insert("apply".to_owned(), json!(false));
    }
    session.execute(COMMAND, &asked).map_err(|e| plain(&e))
}

/// A pair that goes, as it is found: its value in each master where it does.
struct Gone {
    key: Key,
    kind: usize,
    /// The name of the glyph or group that is missing.
    missing: String,
    same_as: String,
    values: Vec<(String, f64)>,
}

/// What stands in the pair that applies in the place of this one: the sides that differ.
fn same_as(by: &Value, left: &str, right: &str) -> String {
    let others = [("left", left), ("right", right)].into_iter().filter_map(|(side, own)| by[side].as_str().filter(|other| *other != own));
    others.collect::<Vec<_>>().join(" ")
}

fn found(session: &mut Session, on: [bool; 3], up_to: f64, in_view: &str) -> Result<Found, String> {
    let params = params(on, up_to);
    let reply = asked(session, &params)?;
    let mut gone: Vec<Gone> = Vec::new();
    let mut at: HashMap<Key, usize> = HashMap::new();
    for pair in reply["removed"].as_array().into_iter().flatten() {
        let (Some(key), Some(master), Some(value)) = (key(pair), pair["master"].as_str(), pair["value"].as_f64()) else { continue };
        if let Some(row) = at.get(&key).and_then(|place| gone.get_mut(*place)) {
            // The same two letters go twice in a master where a pair beside a third letter goes with them.
            if row.values.iter().all(|(other, _)| other != master) {
                row.values.push((master.to_owned(), value));
            }
            continue;
        }
        let same = if pair["reason"] == "covered" { same_as(&pair["by"], &key.1, &key.2) } else { String::new() };
        let missing = pair["name"].as_str().unwrap_or_default().to_owned();
        at.insert(key.clone(), gone.len());
        gone.push(Gone { key, kind: kind_of(&pair["reason"]), missing, same_as: same, values: vec![(master.to_owned(), value)] });
    }
    let mut counts = [0; 3];
    for (kind, count) in counts.iter_mut().enumerate() {
        *count = if on.get(kind) == Some(&true) {
            gone.iter().filter(|row| row.kind == kind).count()
        } else {
            // As many as a tick would add: a pair that goes for what is ticked isn't counted twice.
            let with = std::array::from_fn(|one| one == kind || on.get(one) == Some(&true));
            kinds(&asked(session, &self::params(with, up_to))?["removed"]).values().filter(|one| **one == kind).count()
        };
    }
    let size = |row: &Gone| row.values.iter().map(|(_, value)| value.abs()).fold(0.0, f64::max);
    gone.sort_by(|one, other| one.kind.cmp(&other.kind).then_with(|| size(other).total_cmp(&size(one))));
    let font = session.font().map_err(|e| plain(&e))?;
    let index = KernIndex::new(font);
    let masters = font.masters.len();
    let names: HashMap<&str, &str> = font.masters.iter().map(|master| (master.id.as_str(), master.name.as_str())).collect();
    let rows = gone.into_iter().filter_map(|row| {
        // The master in view, where the pair goes there.
        let one = row.values.iter().find(|(master, _)| master == in_view).or_else(|| row.values.first());
        let (master, value) = one?.clone();
        let (way, left, right) = &row.key;
        let direction = Direction::from_name(way).unwrap_or(Direction::Ltr);
        let side = |name: &str| {
            let gone = row.kind == MISSING && name.strip_prefix('@').unwrap_or(name) == row.missing;
            Side { gone, ..Side::new(name) }
        };
        let (note, several) = match row.values.len() {
            _ if masters < 2 => (String::new(), None),
            1 => (names.get(master.as_str()).map_or_else(String::new, |name| (*name).to_owned()), None),
            count => (String::new(), Some(count).filter(|count| *count != masters)),
        };
        let pair = PairRow {
            letters: [letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)],
            master,
            right_to_left: direction == Direction::Rtl,
            sides: [side(left), side(right)],
            kern: Kern::At(value),
            same_as: row.same_as,
            note,
        };
        Some((pair, several))
    });
    let (rows, masters) = rows.unzip();
    Ok(Found { rows, masters, counts, made: count_of(&reply["made"]), unread: reply["unread"].as_u64().unwrap_or(0), params })
}

impl CleanUp {
    fn about(&self, cx: &Cx<'_>) -> String {
        format!("{:?} {} {}", self.on, self.up_to, cx.master().unwrap_or_default())
    }

    fn problem(&self) -> Option<Label<'static>> {
        (!(0.0..=MOST).contains(&self.up_to)).then(|| glyphcraft_kit::fill!("{least} to {most}", least = 0.0_f64, most = MOST))
    }

    /// What is found, when it is for the font as it is and for what is ticked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == self.about(cx) && self.problem().is_none();
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    fn kinds(&mut self, ui: &mut Ui, found: Option<&Found>) {
        let made = found.map(|found| found.made).filter(|made| *made > 0);
        let made = made.map(|made| glyphcraft_kit::count!(made, "{n} pair of groups added", "{n} pairs of groups added"));
        for (kind, (&name, on)) in KINDS.iter().zip(&mut self.on).enumerate() {
            let count = found.and_then(|found| found.counts.get(kind).copied());
            let hint = made.as_ref().filter(|_| kind == COVERED).map_or_else(|| own(""), Label::from);
            let up_to = &mut self.up_to;
            let turned = TickCount::new(name, *on).count(count).hint(hint).show(ui, |row| {
                if kind == SMALL {
                    row.label("±");
                    if let Some(typed) = Num::new(name, *up_to).live(row, size::NUMBERS / 2.0) {
                        *up_to = typed;
                    }
                }
            });
            if let Some(turned) = turned {
                *on = turned;
            }
        }
    }
}

impl Part for CleanUp {
    fn room(&self) -> Room {
        Room::Size([540.0, 560.0])
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(found) = self.now(cx).filter(|found| found.unread > 0) {
            let unread = usize::try_from(found.unread).unwrap_or(usize::MAX);
            warning(ui, glyphcraft_kit::count!(unread, "{n} pair not compared: too many letters", "{n} pairs not compared: too many letters"));
        }
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let count = self.now(cx).map_or(0, |found| found.rows.len());
        (button == "Remove" && count > 0).then(|| glyphcraft_kit::fill!("Remove {count}", count))
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let before = self.seen.as_ref().map(|(.., worked)| Rc::clone(worked));
        self.kinds(ui, before.as_ref().and_then(|worked| worked.as_ref().as_ref().ok()));
        if let Some(problem) = self.problem() {
            form::warn(ui, problem.shown());
            return;
        }
        let Some(doc) = cx.doc() else { return };
        let (about, on, up_to) = (self.about(cx), self.on, self.up_to);
        let in_view = cx.master().unwrap_or_default().to_owned();
        if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, on, up_to, &in_view)) {
            if self.now(cx).is_none() {
                // The numbers and the buttons were drawn for what was ticked before.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, about, worked));
        }
        let worked = self.seen.as_ref().filter(|(font, ..)| *font == doc.id).map(|(.., worked)| Rc::clone(worked));
        let (rows, masters, empty) = match worked.as_deref() {
            None => (&[][..], &[][..], ""),
            Some(Ok(found)) => (found.rows.as_slice(), found.masters.as_slice(), "Nothing to remove"),
            Some(Err(problem)) => {
                form::warn(ui, &super::preview::sentence(problem));
                return;
            }
        };
        let several = |at: usize| masters.get(at).copied().flatten();
        PairRows::new(rows).masters(&several).waiting(5).empty(empty).show(ui, Drawn::of(cx));
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Remove" || self.now(cx).is_some_and(|found| !found.rows.is_empty())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Remove" {
            return true;
        }
        let Some(params) = self.now(cx).map(|found| found.params.clone()) else { return false };
        cx.work(move |session, _, _| session.execute(COMMAND, &params).err().map(|e| plain(&e)));
        true
    }
}
