//! 23.3.5 Auto Kern: a first proposal for the values of many pairs, as a list to tick.

mod found;

use std::collections::BTreeSet;
use std::rc::Rc;

use glyphcraft_kit::engine::cmd::autokern_default_round;
use glyphcraft_kit::{Cx, Label, Part, Room, Slow, Ui, Value, gap, json, own, size};
use glyphcraft_widgets::blocks::{Drawn, PairRows, Tabs, Turned, grouped, ringed, warning};
use glyphcraft_widgets::fields::{self, Cursor, Num};
use glyphcraft_widgets::{Beside, acting, form, kern_pairs};

use super::preview::{Said, on_sign, sentence};
use super::{masters, masters_row};
use found::{Found, MOST_LETTERS, Pairs, Question, Row, found};

/// Where the pairs come from: the places of the choices.
const TEXT: usize = 0;
const SELECTION: usize = 1;

/// The most the fields with a number take.
const MOST: f64 = 1_000.0;
/// How many rows are kept free until the first pairs are found.
const ROWS: usize = 4;

/// A pair in a master, for the ticks.
type Key = (String, String, String);

fn key(row: &Row) -> Key {
    (row.master.clone(), row.left.clone(), row.right.clone())
}

#[derive(Default)]
pub struct AutoKern {
    /// [`TEXT`] or [`SELECTION`]; until one is taken, the selection when there is one.
    source: Option<usize>,
    /// Whether the panel Kerning shows pairs that are selected.
    selected: bool,
    text: String,
    every_master: bool,
    smallest_gap: bool,
    /// `None` for the usual one of a font with this em.
    round: Option<f64>,
    least: f64,
    cursor: Cursor,
    worked: Beside<Found>,
    /// What is seen, and the font, the state of it and the question it was worked out for.
    seen: Option<(u64, u64, String, Rc<Result<Found, String>>)>,
    left_out: BTreeSet<Key>,
}

/// The text of the tab: a glyph without a character by its name.
fn text_of_tab(cx: &Cx<'_>) -> String {
    let Some((tab, font)) = cx.tab().zip(cx.font()) else { return String::new() };
    let mut text = String::new();
    for line in tab.lines() {
        if !text.is_empty() {
            text.push(' ');
        }
        for name in line.letters.iter().take(MOST_LETTERS) {
            match crate::glyphs::character(font, name).filter(|character| *character != '/' && !character.is_control()) {
                Some(character) => text.push(character),
                None => text.push_str(&format!("/{name} ")),
            }
        }
        if text.len() > MOST_LETTERS {
            break;
        }
    }
    text
}

impl AutoKern {
    /// Pairs in the panel Kerning, or two letters or more.
    fn has_selection(&self, cx: &Cx<'_>) -> bool {
        self.selected || acting::targets(cx).len() > 1
    }

    fn source(&self, cx: &Cx<'_>) -> usize {
        let has = self.has_selection(cx);
        self.source.filter(|at| *at != SELECTION || has).unwrap_or(if has { SELECTION } else { TEXT })
    }

    /// The pairs to measure; `None` while there is no text.
    fn pairs(&self, cx: &Cx<'_>) -> Option<Pairs> {
        if self.source(cx) == TEXT {
            let text = if self.text.trim().is_empty() { text_of_tab(cx) } else { self.text.clone() };
            return (!text.trim().is_empty()).then_some(Pairs::Text(text));
        }
        let chosen = &cx.stand.pairs;
        Some(if self.selected { Pairs::Stored(chosen.sides.clone(), chosen.direction) } else { Pairs::Letters(acting::targets(cx)) })
    }

    fn round(&self, cx: &Cx<'_>) -> f64 {
        self.round.unwrap_or_else(|| cx.font().map_or(5.0, autokern_default_round))
    }

    /// `None` while there is no text or a number can't be; `Err` says what is wrong with the pairs.
    fn question(&self, cx: &Cx<'_>) -> Result<Option<Question>, String> {
        let Some(pairs) = self.pairs(cx) else { return Ok(None) };
        let question =
            Question { pairs, masters: masters(cx, self.every_master), smallest_gap: self.smallest_gap, round: self.round(cx), least: self.least };
        let most = question.most_pairs();
        match &question.pairs {
            Pairs::Stored(_, "vertical") => Err("Vertical pairs can’t be measured".to_owned()),
            Pairs::Stored(pairs, _) if pairs.len() > most => Err(format!("At most {} pairs", grouped(most as u64))),
            Pairs::Letters(letters) if letters.len() > most.isqrt() => Err(format!("At most {} letters", grouped(most.isqrt() as u64))),
            _ => Ok(Some(question).filter(|question| question.rounds() && question.leaves_out())),
        }
    }

    /// What is found, when it is for the font as it is and for what is asked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == format!("{:?}", self.question(cx).ok()??);
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    /// Works out what is asked for; what was found before stays until then.
    fn work(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<Rc<Result<Found, String>>> {
        let doc = cx.doc()?;
        self.pairs(cx)?;
        if let Some(question) = self.question(cx).ok()? {
            let about = format!("{question:?}");
            if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, &question)) {
                if self.now(cx).is_none() {
                    // The buttons were drawn for the pairs before.
                    ui.ctx().request_repaint();
                }
                self.seen = Some((doc.id, doc.revision, about, worked));
            }
        }
        self.seen.as_ref().filter(|(font, ..)| *font == doc.id).map(|(.., worked)| Rc::clone(worked))
    }

    fn settings(&mut self, ui: &mut Ui, cx: &Cx<'_>, said: &[Said]) {
        let source = self.source(cx);
        let top = ui.cursor().top();
        form::row(ui, "Pairs", |ui| {
            let off: &[usize] = if self.has_selection(cx) { &[] } else { &[SELECTION] };
            if let Some(at) = Tabs::new("Pairs", &["Text", "Selection"], source).fitted().off(off).show(ui) {
                self.source = Some(at);
                self.cursor = Cursor::default();
                ui.ctx().request_repaint();
            }
            if let Some(said) = on_sign(said) {
                warning(ui, said);
            }
        });
        if source == TEXT {
            let gray = text_of_tab(cx);
            form::row(ui, "", |ui| {
                let width = ui.available_width();
                fields::typing(ui, "Text", &mut self.text, own(&gray), MOST_LETTERS, Some(&self.cursor), width);
            });
        }
        masters_row(ui, cx, top, &mut self.every_master, &[]);
        form::row(ui, "Match", |ui| {
            let ways = Tabs::new("Match", &[own("n n"), Label::from("Smallest gap")], usize::from(self.smallest_gap));
            if let Some(at) = ways.letters(Drawn::of(cx), &[&["n", "n"], &[]]).show(ui) {
                self.smallest_gap = at == 1;
            }
        });
        let round = self.round(cx);
        form::row(ui, "Round to", |ui| {
            let cursor = (source != TEXT).then(|| self.cursor.clone());
            let field = Num::new("Round to", round).cursor(cursor);
            if let Some(round) = ringed(ui, !(1.0..=MOST).contains(&round), |ui| field.live(ui, size::FIELD)) {
                self.round = Some(round);
            }
        });
        form::row(ui, "Minimum", |ui| {
            let field = Num::new("Minimum", self.least);
            if let Some(least) = ringed(ui, !(0.0..=MOST).contains(&self.least), |ui| field.live(ui, size::FIELD)) {
                self.least = least;
            }
        });
    }

    fn is_ticked(&self, row: &Row) -> bool {
        self.left_out.is_empty() || !self.left_out.contains(&key(row))
    }

    fn ticked(&self, found: &Found) -> usize {
        found.rows.iter().filter(|row| self.is_ticked(row)).count()
    }

    fn turn(&mut self, found: &Found, turned: Turned) {
        match turned {
            Turned::One(at) => {
                let Some(own) = found.rows.get(at).map(key) else { return };
                if !self.left_out.remove(&own) {
                    self.left_out.insert(own);
                }
            }
            Turned::All if self.ticked(found) == found.rows.len() => self.left_out.extend(found.rows.iter().map(key)),
            Turned::All => {
                for own in found.rows.iter().map(key) {
                    self.left_out.remove(&own);
                }
            }
        }
    }
}

impl Question {
    fn rounds(&self) -> bool {
        (1.0..=MOST).contains(&self.round)
    }

    fn leaves_out(&self) -> bool {
        (0.0..=MOST).contains(&self.least)
    }
}

impl Part for AutoKern {
    fn room(&self) -> Room {
        Room::Size([440.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.selected = kern_pairs::selected(ui.ctx(), cx).is_some();
        let problem = self.question(cx).err();
        let worked = self.work(ui, cx);
        let said = match (&problem, worked.as_deref()) {
            (Some(problem), _) => vec![Said::Message(problem.clone())],
            (None, Some(Err(problem))) => vec![Said::Message(sentence(problem))],
            (None, Some(Ok(found))) => found.notes.clone(),
            (None, None) => Vec::new(),
        };
        self.settings(ui, cx, &said);
        ui.add_space(gap::s());
        let drawn = Drawn::of(cx);
        let Some(Ok(found)) = worked.as_deref() else {
            PairRows::new(&[]).waiting(if worked.is_some() || problem.is_some() { 1 } else { ROWS }).show(ui, drawn);
            return;
        };
        let ticked = |at: usize| found.rows.get(at).is_some_and(|row| self.is_ticked(row));
        let turned = PairRows::new(&found.shown).ticks(&ticked).empty(found.why_none()).show(ui, drawn);
        if let Some(turned) = turned {
            self.turn(found, turned);
        }
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let found = self.now(cx).filter(|_| button == "Kern")?;
        let ticked = Some(self.ticked(found)).filter(|count| *count > 0)?;
        Some(glyphcraft_kit::fill!("Kern {ticked}", ticked = grouped(ticked as u64)))
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Kern" || self.now(cx).is_some_and(|found| found.rows.iter().any(|row| self.is_ticked(row)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Kern" {
            return true;
        }
        let Some(found) = self.now(cx).filter(|_| self.ready(button, cx)) else { return false };
        let unticked = found.rows.iter().filter(|row| !self.is_ticked(row));
        let skip: Vec<Value> = unticked.chain(&found.small).map(Row::named).collect();
        let mut params = found.params.clone();
        if let Some(params) = params.as_object_mut() {
            params.insert("skip".to_owned(), json!(skip));
        }
        cx.slow(Slow::new("Auto Kern", "kerning.autoKern", params));
        true
    }
}
