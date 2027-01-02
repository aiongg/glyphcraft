//! 23.3.10 Scale Kerning: all values, or those of the selected pairs, stronger or weaker by one percentage.

use std::rc::Rc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::blocks::{Drawn, Kern, PairRow, PairRows, Tabs, grouped, ringed};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::{Beside, form, kern_pairs};

use super::pairs::{both, letter};
use super::preview::{Said, sentence};
use super::{masters, masters_row};

/// Which pairs: the places of the choices.
const ALL: usize = 0;
const SELECTED: usize = 1;
const DIRECTIONS: [Direction; 3] = [Direction::Ltr, Direction::Rtl, Direction::Vertical];

/// The least and the most percentage, and what stands in the field first.
const LEAST: f64 = 1.0;
const MOST: f64 = 1_000.0;
const FIRST: f64 = 90.0;
/// How many rows are kept free until the first pairs are found.
const ROWS: usize = 5;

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
    rows: Vec<PairRow>,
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
                    "direction": one["direction"],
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
    let font = session.font().map_err(|e| plain(&e))?;
    let several = question.masters.len() > 1;
    let rows = rows.into_iter().map(|row| PairRow {
        right_to_left: row.direction == Direction::Rtl,
        sides: both(&row.left, &row.right),
        kern: Kern::To(row.was, row.then),
        same_as: String::new(),
        note: font.masters.iter().find(|master| several && master.id == row.master).map_or_else(String::new, |master| master.name.clone()),
        letters: row.letters,
        master: row.master,
    });
    Ok(Found { steps, rows: rows.collect(), contexts })
}

impl Scale {
    fn which(&self) -> usize {
        self.which.filter(|at| *at != SELECTED || self.selected).unwrap_or(if self.selected { SELECTED } else { ALL })
    }

    /// `None` while the percentage can't be.
    fn question(&self, cx: &Cx<'_>) -> Option<Question> {
        let chosen = &cx.stand.pairs;
        let only = (self.which() == SELECTED).then(|| (chosen.direction, chosen.sides.clone()));
        let fits = (LEAST..=MOST).contains(&self.percent);
        fits.then(|| Question { factor: self.percent / 100.0, masters: masters(cx, self.every_master), only })
    }

    /// What is found, when it is for the font as it is and for what is asked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let about = format!("{:?}", self.question(cx)?);
        let (font, revision, seen, worked) = self.seen.as_ref()?;
        worked.as_ref().as_ref().ok().filter(|_| (*font, *revision, seen) == (doc.id, doc.revision, &about))
    }

    /// Works out what is asked for; what was found before stays until then.
    fn work(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<Rc<Result<Found, String>>> {
        let doc = cx.doc()?;
        if let Some(question) = self.question(cx) {
            let about = format!("{question:?}");
            if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, &question)) {
                if self.now(cx).is_none() {
                    // The buttons were drawn for what was asked before.
                    ui.ctx().request_repaint();
                }
                self.seen = Some((doc.id, doc.revision, about, worked));
            }
        }
        self.seen.as_ref().filter(|(font, ..)| *font == doc.id).map(|(.., worked)| Rc::clone(worked))
    }
}

impl Part for Scale {
    fn room(&self) -> Room {
        Room::Size([460.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.selected = kern_pairs::selected(ui.ctx(), cx).is_some();
        let worked = self.work(ui, cx);
        let top = ui.cursor().top();
        form::row(ui, "Scale", |ui| {
            let field = Num::new("Scale", self.percent).unit("%");
            if let Some(percent) = ringed(ui, self.question(cx).is_none(), |ui| field.live(ui, size::FIELD)) {
                self.percent = percent;
            }
        });
        form::row(ui, "Pairs", |ui| {
            let off: &[usize] = if self.selected { &[] } else { &[SELECTED] };
            if let Some(at) = Tabs::new("Pairs", &["All", "Selection"], self.which()).fitted().off(off).show(ui) {
                self.which = Some(at);
            }
        });
        let problem = worked.as_deref().and_then(|worked| worked.as_ref().err()).map(|problem| Said::Message(sentence(problem)));
        masters_row(ui, cx, top, &mut self.every_master, problem.as_slice());
        ui.add_space(gap::s());
        let (rows, empty) = match worked.as_deref() {
            Some(Ok(found)) if found.contexts > 0 => (found.rows.as_slice(), "Only Context Kerning"),
            Some(Ok(found)) => (found.rows.as_slice(), "Nothing changes"),
            Some(Err(_)) | None => (&[][..], ""),
        };
        PairRows::new(rows).empty(empty).waiting(if worked.is_some() { 1 } else { ROWS }).show(ui, Drawn::of(cx));
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let found = self.now(cx).filter(|found| button == "Scale" && !found.steps.is_empty())?;
        Some(glyphcraft_kit::fill!("Scale {value}", value = grouped((found.rows.len() + found.contexts) as u64)))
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
