//! 23.3.10 Scale Kerning: all values, or those of the selected pairs, stronger or weaker by one percentage.

use std::rc::Rc;

use egui::{Align2, FontId, Rect, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::choose::{radios, radios_but};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::kern_pairs::{self, pairs_of};
use glyphcraft_widgets::{Beside, form};

use super::pairs::{Change, ROW, change, letter, master_name, sides};

/// Which pairs: the places of the choices.
const ALL: usize = 0;
const SELECTED: usize = 1;
const DIRECTIONS: [Direction; 3] = [Direction::Ltr, Direction::Rtl, Direction::Vertical];

/// The width of the field with the percentage, the least and the most it takes, and what stands in it first.
const FIELD: f32 = 64.0;
const LEAST: f64 = 1.0;
const MOST: f64 = 1_000.0;
const FIRST: f64 = 90.0;
/// The room of a master's name.
const MASTER: f32 = 112.0;

type Sides = (String, String);

/// What is to be scaled. `only` holds the selected pairs and their direction; without it all pairs count, also those of
/// Context Kerning.
#[derive(Clone, Debug)]
struct Question {
    factor: f64,
    masters: Vec<String>,
    only: Option<(&'static str, Vec<Sides>)>,
}

/// One pair in the master where it changes most.
struct Row {
    left: String,
    right: String,
    letters: [Option<String>; 2],
    master: String,
    direction: Direction,
    was: f64,
    then: f64,
}

impl Row {
    fn size(&self) -> f64 {
        (self.then - self.was).abs()
    }
}

struct Found {
    /// The commands that make it.
    steps: Vec<(&'static str, Value)>,
    /// The largest change first.
    rows: Vec<Row>,
    /// Values of Context Kerning that change too.
    contexts: usize,
}

pub struct Scale {
    percent: f64,
    /// All pairs, or the selected ones; until one is taken, those that are selected.
    which: Option<usize>,
    /// Whether the panel Kerning shows pairs that are selected.
    selected: bool,
    every_master: bool,
    worked: Beside<Found>,
    /// What is seen, and the font, the state of it and the question it was worked out for.
    seen: Option<(u64, u64, String, Rc<Result<Found, String>>)>,
}

impl Default for Scale {
    fn default() -> Scale {
        Scale { percent: FIRST, which: None, selected: false, every_master: false, worked: Beside::default(), seen: None }
    }
}

/// The pairs of one master and direction that are to be scaled, as `kerning.setPairs` takes them; `None` without any.
fn wanted(session: &mut Session, master: &str, direction: Direction, only: Option<&[Sides]>) -> Result<Option<Value>, String> {
    let stored = session.query("kerning.listPairs", &json!({ "master": master, "direction": direction.name() })).map_err(|e| plain(&e))?;
    let listed = stored["pairs"].as_array().into_iter().flatten();
    let there: Vec<Value> = listed
        .filter_map(|pair| Some((pair["left"].as_str()?, pair["right"].as_str()?)))
        .filter(|(left, right)| only.is_none_or(|only| only.iter().any(|(one, other)| one == left && other == right)))
        .map(|(left, right)| json!({ "left": left, "right": right }))
        .collect();
    Ok((!there.is_empty()).then_some(Value::Array(there)))
}

fn found(session: &mut Session, question: &Question) -> Result<Found, String> {
    let (mut steps, mut rows, mut contexts) = (Vec::new(), Vec::<Row>::new(), 0);
    let mut at = std::collections::HashMap::new();
    // A master that shows the kerning of another one is scaled with that one.
    let (mut follows, mut own) = (None, false);
    for master in &question.masters {
        let shown = session.query("kerning.contexts", &json!({ "master": master })).map_err(|e| plain(&e))?;
        if let Some(from) = shown["from"].as_str().filter(|from| from != master) {
            let font = session.font().map_err(|e| plain(&e))?;
            let name = |id: &str| font.master(id).map_or_else(|_| id.to_owned(), |master| master.name.clone());
            follows = Some(format!("{} has the kerning of {}", name(master), name(from)));
            continue;
        }
        own = true;
        let index = KernIndex::new(session.font().map_err(|e| plain(&e))?);
        for direction in DIRECTIONS {
            let only = match &question.only {
                Some((way, _)) if *way != direction.name() => continue,
                Some((_, sides)) => Some(sides.as_slice()),
                None => None,
            };
            let Some(pairs) = wanted(session, master, direction, only)? else { continue };
            let params = json!({ "master": master, "direction": direction.name(), "pairs": pairs, "factor": question.factor });
            let reply = session.execute("kerning.setPairs", &params).map_err(|e| plain(&e))?;
            let mut changes = false;
            for pair in reply["pairs"].as_array().into_iter().flatten() {
                let (Some(left), Some(right)) = (pair["left"].as_str(), pair["right"].as_str()) else { continue };
                let (Some(was), Some(then)) = (pair["previous"].as_f64(), pair["value"].as_f64()) else { continue };
                if was == then {
                    continue;
                }
                changes = true;
                let row = |letters| Row { left: left.to_owned(), right: right.to_owned(), letters, master: master.clone(), direction, was, then };
                let place = *at.entry((direction.name(), left.to_owned(), right.to_owned())).or_insert(rows.len());
                match rows.get_mut(place) {
                    None => rows.push(row([letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)])),
                    Some(other) if (then - was).abs() > other.size() => *other = row(std::mem::take(&mut other.letters)),
                    Some(_) => {}
                }
            }
            if changes {
                steps.push(("kerning.setPairs", params));
            }
        }
        if question.only.is_some() {
            continue;
        }
        for one in shown["contexts"].as_array().into_iter().flatten() {
            let Some(was) = one["value"].as_f64() else { continue };
            let then = (was * question.factor + 0.5).floor();
            if then != was {
                let params = json!({
                    "first": one["first"], "second": one["second"], "before": one["before"], "after": one["after"], "value": then, "master": master,
                });
                // A context the engine can't write any more is said here, not when the button is pressed.
                session.execute("kerning.setContext", &params).map_err(|e| plain(&e))?;
                steps.push(("kerning.setContext", params));
                contexts += 1;
            }
        }
    }
    if let Some(follows) = follows.filter(|_| !own) {
        return Err(follows);
    }
    rows.sort_by(|one, other| other.size().total_cmp(&one.size()));
    Ok(Found { steps, rows, contexts })
}

impl Scale {
    fn which(&self) -> usize {
        self.which.filter(|at| *at != SELECTED || self.selected).unwrap_or(if self.selected { SELECTED } else { ALL })
    }

    fn question(&self, cx: &Cx<'_>) -> Result<Question, String> {
        if !(LEAST..=MOST).contains(&self.percent) {
            return Err(format!("A percentage between {LEAST} and {MOST}"));
        }
        let masters = match cx.font() {
            Some(font) if self.every_master => font.masters.iter().map(|master| master.id.clone()).collect(),
            _ => cx.master().map(str::to_owned).into_iter().collect(),
        };
        let chosen = &cx.stand.pairs;
        let only = (self.which() == SELECTED).then(|| (chosen.direction, chosen.sides.clone()));
        Ok(Question { factor: self.percent / 100.0, masters, only })
    }

    /// What is found, when it is for the font as it is and for what is asked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let about = format!("{:?}", self.question(cx).ok()?);
        let (font, revision, seen, worked) = self.seen.as_ref()?;
        worked.as_ref().as_ref().ok().filter(|_| (*font, *revision, seen) == (doc.id, doc.revision, &about))
    }

    fn settings(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        form::row(ui, "Scale to", |ui| {
            if let Some(percent) = Num::new("Scale to", self.percent).unit("%").live(ui, FIELD) {
                self.percent = percent;
            }
        });
        form::row(ui, "Pairs", |ui| {
            let gray: &[usize] = if self.selected { &[] } else { &[SELECTED] };
            if let Some(at) = radios_but(ui, "Pairs", self.which(), &["All Pairs", "Selected Pairs"], gray) {
                self.which = Some(at);
            }
        });
        if cx.font().is_some_and(|font| font.masters.len() > 1) {
            form::row(ui, "Masters", |ui| {
                if let Some(at) = radios(ui, "Masters", usize::from(self.every_master), &["This Master", "All"]) {
                    self.every_master = at == 1;
                }
            });
        }
    }

    fn list(ui: &mut Ui, cx: &Cx<'_>, found: &Found) {
        let Some(doc) = cx.doc() else { return };
        let look = Look::of(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, found.rows.len());
        scroll.show_rows(ui, height, found.rows.len(), |ui, shown| {
            for row in found.rows.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let about = Change {
                    letters: [row.letters[0].as_deref(), row.letters[1].as_deref()],
                    master: &row.master,
                    right_to_left: row.direction == Direction::Rtl,
                    was: Some(row.was),
                    then: Some(row.then),
                };
                let mut name = change(ui, cx, doc, rect, &about);
                let master = master_name(doc, &row.master);
                if !master.is_empty() {
                    let place = Rect::from_x_y_ranges((name.right() - MASTER).max(name.left())..=name.right(), name.y_range());
                    words_in(ui, place, master, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                    name = name.with_max_x(place.left() - gap::S);
                }
                sides(ui, name.with_min_x(name.left() + gap::S), &row.left, &row.right);
                response.on_hover_text(format!("{}  {}", row.left, row.right));
            }
        });
    }
}

impl Part for Scale {
    fn room(&self) -> Room {
        Room::Size([600.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.selected = kern_pairs::selected(ui.ctx(), cx).is_some();
        self.settings(ui, cx);
        let question = match self.question(cx) {
            Ok(question) => question,
            Err(problem) => {
                form::warn(ui, &problem);
                return;
            }
        };
        let Some(doc) = cx.doc() else { return };
        let about = format!("{question:?}");
        if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, &question)) {
            if self.now(cx).is_none() {
                // The buttons were drawn for what was asked before.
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
        let mut said = match (found.rows.len(), found.contexts) {
            (0, 0) => "Nothing changes".to_owned(),
            (1, _) => "1 pair changes".to_owned(),
            (count, _) => format!("{} change", pairs_of(count as u64)),
        };
        if found.contexts > 0 {
            said.push_str(&format!(", and {} of Context Kerning", super::preview::counted(found.contexts, "value")));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_in(ui, rect, &said, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::LEFT_CENTER);
        Scale::list(ui, cx, found);
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Scale" || self.now(cx).is_some_and(|found| !found.steps.is_empty())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Scale" {
            return true;
        }
        let Some(steps) = self.now(cx).map(|found| found.steps.clone()) else { return false };
        cx.work(move |session, _, _| {
            let done = session.one_step("Scale Kerning", |session| {
                for (command, params) in &steps {
                    session.execute(command, params)?;
                }
                Ok(())
            });
            done.err().map(|e| plain(&e))
        });
        true
    }
}
