//! 23.3.6 Clean Up Kerning: the pairs of no use in every master, how many there are of each kind, and what applies in their
//! place.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, RichText, Sense, UiBuilder, vec2};
use glyphcraft_kit::controls::{check, fresh, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::fields::{Num, trimmed};
use glyphcraft_widgets::kern_pairs::pairs_of;
use glyphcraft_widgets::{Beside, form};

use super::pairs::{Picture, letter, master_name, picture, sides};

const COMMAND: &str = "kerning.cleanUp";
const KINDS: [&str; 3] = ["Pairs of deleted glyphs", "Pairs a group covers", "Very small values"];
const MISSING: usize = 0;
const COVERED: usize = 1;
const SMALL: usize = 2;

/// The height of a row; the room of the pair, of its value, of why it goes, and of the masters.
const ROW: f32 = 36.0;
const PICTURE: f32 = 72.0;
const VALUE: f32 = 84.0;
const WHY: f32 = 170.0;
const MASTERS: f32 = 92.0;
/// The width of the field with a number, the most it takes, and what it begins with.
const FIELD: f32 = 64.0;
const MOST: f64 = 1_000.0;
const LITTLE: f64 = 3.0;

/// A pair that goes, in the masters where it does.
struct Row {
    left: String,
    right: String,
    letters: [Option<String>; 2],
    right_to_left: bool,
    /// Its value in each of these masters.
    values: Vec<(String, f64)>,
    kind: usize,
    why: String,
}

struct Found {
    rows: Vec<Row>,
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

fn found(session: &mut Session, on: [bool; 3], up_to: f64) -> Result<Found, String> {
    let params = params(on, up_to);
    let reply = asked(session, &params)?;
    let index = KernIndex::new(session.font().map_err(|e| plain(&e))?);
    let mut rows: Vec<Row> = Vec::new();
    let mut at: HashMap<Key, usize> = HashMap::new();
    for pair in reply["removed"].as_array().into_iter().flatten() {
        let (Some(key), Some(master), Some(value)) = (key(pair), pair["master"].as_str(), pair["value"].as_f64()) else { continue };
        if let Some(row) = at.get(&key).and_then(|place| rows.get_mut(*place)) {
            // The same two letters go twice in a master where a pair beside a third letter goes with them.
            if row.values.iter().all(|(other, _)| other != master) {
                row.values.push((master.to_owned(), value));
            }
            continue;
        }
        let (way, left, right) = &key;
        let direction = Direction::from_name(way).unwrap_or(Direction::Ltr);
        let name = pair["name"].as_str().unwrap_or_default();
        let by = |side: &str| pair["by"][side].as_str().unwrap_or_default();
        let why = match pair["reason"].as_str().unwrap_or_default() {
            "covered" => format!("same as {}  {}", by("left"), by("right")),
            "small" => "very small".to_owned(),
            "emptyGroup" => format!("@{name} has no letters"),
            _ => format!("no glyph {name}"),
        };
        rows.push(Row {
            letters: [letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)],
            left: left.clone(),
            right: right.clone(),
            right_to_left: direction == Direction::Rtl,
            values: vec![(master.to_owned(), value)],
            kind: kind_of(&pair["reason"]),
            why,
        });
        at.insert(key, rows.len() - 1);
    }
    let mut counts = [0; 3];
    for (kind, count) in counts.iter_mut().enumerate() {
        *count = if on.get(kind) == Some(&true) {
            rows.iter().filter(|row| row.kind == kind).count()
        } else {
            // As many as a tick would add: a pair that goes for what is ticked isn't counted twice.
            let with = std::array::from_fn(|one| one == kind || on.get(one) == Some(&true));
            kinds(&asked(session, &self::params(with, up_to))?["removed"]).values().filter(|one| **one == kind).count()
        };
    }
    let size = |row: &Row| row.values.iter().map(|(_, value)| value.abs()).fold(0.0, f64::max);
    rows.sort_by(|one, other| one.kind.cmp(&other.kind).then_with(|| size(other).total_cmp(&size(one))));
    Ok(Found { rows, counts, made: count_of(&reply["made"]), unread: reply["unread"].as_u64().unwrap_or(0), params })
}

impl CleanUp {
    fn about(&self) -> String {
        format!("{:?} {}", self.on, self.up_to)
    }

    fn problem(&self) -> Option<String> {
        (!(0.0..=MOST).contains(&self.up_to)).then(|| format!("Up to a number between 0 and {MOST}"))
    }

    /// What is found, when it is for the font as it is and for what is ticked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == self.about() && self.problem().is_none();
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    fn kinds(&mut self, ui: &mut Ui, counts: Option<[usize; 3]>) {
        for (kind, (name, on)) in KINDS.iter().zip(&mut self.on).enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(*name).layout(Layout::left_to_right(Align::Center)));
            if let Some(now) = check(&mut row, name, *on).filter(|_| fresh(ui)) {
                *on = now;
            }
            if kind == SMALL {
                row.add_space(gap::S);
                row.label(RichText::new("up to").color(Look::of(ui).quiet));
                if let Some(up_to) = Num::new("Up to", self.up_to).live(&mut row, FIELD) {
                    self.up_to = up_to;
                }
            }
            if let Some(count) = counts.and_then(|counts| counts.get(kind).copied()) {
                let colour = if *on { Look::of(ui).text } else { Look::of(ui).quiet };
                words_in(ui, rect, &count.to_string(), FontId::proportional(size::WORDS), colour, Align2::RIGHT_CENTER);
            }
        }
    }

    fn list(ui: &mut Ui, cx: &Cx<'_>, found: &Found) {
        let Some(doc) = cx.doc() else { return };
        let look = Look::of(ui);
        let small = FontId::proportional(size::SMALL);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, found.rows.len());
        scroll.show_rows(ui, height, found.rows.len(), |ui, shown| {
            for row in found.rows.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                // The master in view, where the pair goes there.
                let one = row.values.iter().find(|(master, _)| Some(master.as_str()) == cx.master()).or_else(|| row.values.first());
                let Some((master, value)) = one else { continue };
                let shown = Picture {
                    letters: [row.letters[0].as_deref(), row.letters[1].as_deref()],
                    master,
                    right_to_left: row.right_to_left,
                    value: *value,
                };
                picture(ui, cx, doc, rect.with_max_x(rect.left() + PICTURE), &shown, look.ink);
                let mut right = rect.right() - gap::S;
                let mut cell = |width: f32| {
                    let cell = Rect::from_x_y_ranges((right - width).max(rect.left())..=right, rect.y_range());
                    right = cell.left() - gap::S;
                    cell
                };
                if doc.font.masters.len() > 1 {
                    let masters = match row.values.len() {
                        1 => master_name(doc, master).to_owned(),
                        count if count == doc.font.masters.len() => "all masters".to_owned(),
                        count => format!("{count} masters"),
                    };
                    words_in(ui, cell(MASTERS), &masters, small.clone(), look.quiet, Align2::LEFT_CENTER);
                }
                words_in(ui, cell(WHY), &row.why, small.clone(), look.quiet, Align2::LEFT_CENTER);
                let values = row.values.iter().map(|(_, value)| *value);
                let (least, most) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), value| (least.min(value), most.max(value)));
                let text = if least == most { trimmed(least, 1) } else { format!("{} to {}", trimmed(least, 1), trimmed(most, 1)) };
                words_in(ui, cell(VALUE), &text, FontId::proportional(size::WORDS), look.text, Align2::RIGHT_CENTER);
                sides(ui, Rect::from_x_y_ranges(rect.left() + PICTURE + gap::S..=right, rect.y_range()), &row.left, &row.right);
                response.on_hover_text(format!("{}  {}: {}", row.left, row.right, row.why));
            }
        });
    }
}

impl Part for CleanUp {
    fn room(&self) -> Room {
        Room::Size([640.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let counts = self.seen.as_ref().and_then(|(.., worked)| worked.as_ref().as_ref().ok()).map(|found| found.counts);
        self.kinds(ui, counts);
        if let Some(problem) = self.problem() {
            form::warn(ui, &problem);
            return;
        }
        let Some(doc) = cx.doc() else { return };
        let (about, on, up_to) = (self.about(), self.on, self.up_to);
        if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, on, up_to)) {
            if self.now(cx).is_none() {
                // The numbers and the buttons were drawn for what was ticked before.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, about, worked));
        }
        let Some((.., worked)) = self.seen.as_ref().filter(|(font, ..)| *font == doc.id) else { return };
        let worked = Rc::clone(worked);
        let found = match worked.as_ref() {
            Ok(found) => found,
            Err(problem) => {
                form::warn(ui, &super::preview::sentence(problem));
                return;
            }
        };
        ui.add_space(gap::S);
        let mut said = match found.rows.len() {
            0 => "Nothing to clean up".to_owned(),
            1 => "1 pair goes".to_owned(),
            count => format!("{count} pairs go"),
        };
        if found.made > 0 {
            let come = if found.made == 1 { "comes" } else { "come" };
            said.push_str(&format!(", {} of groups {come} in place of pairs of their letters", pairs_of(found.made as u64)));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_in(ui, rect, &said, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::LEFT_CENTER);
        if found.unread > 0 {
            form::warn(ui, &format!("{} not compared: their groups have too many letters", pairs_of(found.unread)));
        }
        CleanUp::list(ui, cx, found);
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Clean Up" || self.now(cx).is_some_and(|found| !found.rows.is_empty())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Clean Up" {
            return true;
        }
        let Some(params) = self.now(cx).map(|found| found.params.clone()) else { return false };
        cx.work(move |session, _, _| session.execute(COMMAND, &params).err().map(|e| plain(&e)));
        true
    }
}
