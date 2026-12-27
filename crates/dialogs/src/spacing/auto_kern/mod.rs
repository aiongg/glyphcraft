//! 23.3.5 Auto Kern: a first proposal for the values of many pairs, as a list to tick.

mod found;

use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Sense, UiBuilder, vec2};
use glyphcraft_kit::controls::{check, fresh, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::cmd::autokern_default_round;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::choose::{radios, radios_but};
use glyphcraft_widgets::fields::{self, Cursor, Num};
use glyphcraft_widgets::{Beside, acting, form, kern_pairs};

use super::pairs::{Change, ROW, TICK, change, sides, tick};
use super::preview::counted;
use found::{Found, MOST_LETTERS, Pairs, Question, Row, found};

/// Where the pairs come from.
const SOURCES: [&str; 3] = ["Selected Pairs", "Selected Letters", "My Text"];
const STORED: usize = 0;
const LETTERS: usize = 1;
const TEXT: usize = 2;

/// The room of a master's name.
const MASTER: f32 = 112.0;
/// The width of the fields with a number, and the most they take.
const FIELD: f32 = 64.0;
const MOST: f64 = 1_000.0;

/// A pair in a master, for the ticks.
type Key = (String, String, String);

fn key(row: &Row) -> Key {
    (row.master.clone(), row.left.clone(), row.right.clone())
}

#[derive(Default)]
pub struct AutoKern {
    /// The place in [`SOURCES`]; until one is taken, the first for which something is selected.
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
    fn source(&self, cx: &Cx<'_>) -> usize {
        self.source.filter(|at| *at != STORED || self.selected).unwrap_or_else(|| match () {
            () if self.selected => STORED,
            () if cx.tab().is_none() || acting::targets(cx).len() > 1 => LETTERS,
            () => TEXT,
        })
    }

    fn pairs(&self, cx: &Cx<'_>) -> Result<Pairs, String> {
        match self.source(cx) {
            STORED => {
                let chosen = &cx.stand.pairs;
                if chosen.direction == "vertical" {
                    return Err("Vertical pairs can’t be measured".to_owned());
                }
                Ok(Pairs::Stored(chosen.sides.clone(), chosen.direction))
            }
            LETTERS => {
                let letters = acting::targets(cx);
                if letters.len() < 2 {
                    return Err("Select two or more letters first".to_owned());
                }
                Ok(Pairs::Letters(letters))
            }
            _ => {
                let text = if self.text.trim().is_empty() { text_of_tab(cx) } else { self.text.clone() };
                if text.trim().is_empty() { Err("Type the letters that stand beside each other".to_owned()) } else { Ok(Pairs::Text(text)) }
            }
        }
    }

    fn round(&self, cx: &Cx<'_>) -> f64 {
        self.round.unwrap_or_else(|| cx.font().map_or(5.0, autokern_default_round))
    }

    fn question(&self, cx: &Cx<'_>) -> Result<Question, String> {
        let pairs = self.pairs(cx)?;
        let round = self.round(cx);
        if !(1.0..=MOST).contains(&round) {
            return Err(format!("Round to a number between 1 and {MOST}"));
        }
        if !(0.0..=MOST).contains(&self.least) {
            return Err(format!("Leave out values under a number between 0 and {MOST}"));
        }
        let masters = match cx.font() {
            Some(font) if self.every_master => font.masters.iter().map(|master| master.id.clone()).collect(),
            _ => cx.master().map(str::to_owned).into_iter().collect(),
        };
        let question = Question { pairs, masters, smallest_gap: self.smallest_gap, round, least: self.least };
        let most = question.most_pairs();
        match &question.pairs {
            Pairs::Letters(letters) if letters.len() > most.isqrt() => {
                Err(format!("Select at most {} letters: each is kerned with each", most.isqrt()))
            }
            Pairs::Stored(pairs, _) if pairs.len() > most => Err(format!("Select at most {most} pairs")),
            _ => Ok(question),
        }
    }

    /// What is found, when it is for the font as it is and for what is asked now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, revision, about, worked) = self.seen.as_ref()?;
        let current = (*font, *revision) == (doc.id, doc.revision) && *about == format!("{:?}", self.question(cx).ok()?);
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    fn settings(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let source = self.source(cx);
        form::row(ui, "Pairs", |ui| {
            let gray: &[usize] = if self.selected { &[] } else { &[STORED] };
            if let Some(at) = radios_but(ui, "Pairs", source, &SOURCES, gray) {
                self.source = Some(at);
                self.cursor = Cursor::default();
            }
        });
        if source == TEXT {
            let gray = text_of_tab(cx);
            form::row(ui, "Text", |ui| {
                let width = ui.available_width();
                fields::typing(ui, "Text", &mut self.text, &gray, MOST_LETTERS, Some(&self.cursor), width);
            });
        }
        if cx.font().is_some_and(|font| font.masters.len() > 1) {
            form::row(ui, "Masters", |ui| {
                if let Some(at) = radios(ui, "Masters", usize::from(self.every_master), &["This Master", "All"]) {
                    self.every_master = at == 1;
                }
            });
        }
        form::row(ui, "Method", |ui| {
            if let Some(at) = radios(ui, "Method", usize::from(self.smallest_gap), &["As Wide as n and n", "Same Smallest Gap"]) {
                self.smallest_gap = at == 1;
            }
        });
        let round = self.round(cx);
        form::row(ui, "Round to", |ui| {
            let cursor = (source != TEXT).then(|| self.cursor.clone());
            if let Some(round) = Num::new("Round to", round).cursor(cursor).live(ui, FIELD) {
                self.round = Some(round);
            }
        });
        form::row(ui, "Leave out values under", |ui| {
            if let Some(least) = Num::new("Leave out values under", self.least).live(ui, FIELD) {
                self.least = least;
            }
        });
    }

    fn is_ticked(&self, row: &Row) -> bool {
        self.left_out.is_empty() || !self.left_out.contains(&key(row))
    }

    /// The box for all, how many are ticked and how many pairs stay as they are.
    fn head(&mut self, ui: &mut Ui, found: &Found) {
        let ticked = found.rows.iter().filter(|row| self.is_ticked(row)).count();
        let stay: usize = found.stay.iter().map(|(_, count)| count).sum();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        let (left, right) = rect.split_left_right_at_x(rect.left() + rect.width() * 0.3);
        if !found.rows.is_empty() {
            let mut left = ui.new_child(UiBuilder::new().max_rect(left).id_salt("all").layout(Layout::left_to_right(Align::Center)));
            if check(&mut left, "All Pairs", ticked == found.rows.len()).is_some() && fresh(ui) {
                for key in found.rows.iter().map(key) {
                    if ticked == found.rows.len() {
                        self.left_out.insert(key);
                    } else {
                        self.left_out.remove(&key);
                    }
                }
                ui.ctx().request_repaint();
            }
        }
        let mut count = match found.rows.len() {
            0 => "Nothing changes".to_owned(),
            // In several masters a pair stands here once for each.
            all => format!("{ticked} of {}", counted(all, if self.every_master { "value" } else { "pair" })),
        };
        if stay > 0 {
            count.push_str(&format!(", {stay} stay as they are"));
            response.on_hover_ui(|ui| {
                for (why, count) in &found.stay {
                    ui.label(format!("{count}: {why}"));
                }
            });
        }
        words_in(ui, right, &count, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::RIGHT_CENTER);
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, found: &Found) {
        let look = Look::of(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, found.rows.len());
        let mut turned = None;
        scroll.show_rows(ui, height, found.rows.len(), |ui, shown| {
            for row in found.rows.get(shown).unwrap_or_default() {
                let own = key(row);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let response = ui.interact(rect, ui.scope_id().with(&own), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                let about = Change {
                    letters: [row.letters[0].as_deref(), row.letters[1].as_deref()],
                    master: &row.master,
                    right_to_left: found.right_to_left,
                    was: row.was,
                    then: row.then,
                };
                let rest = change(ui, cx, doc, rect, &about);
                let mut name = rest;
                if self.every_master {
                    let (left, right) = rest.split_left_right_at_x((rest.right() - MASTER).max(rest.left()));
                    let master = doc.font.masters.iter().find(|master| master.id == row.master).map_or("", |master| master.name.as_str());
                    words_in(ui, right, master, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                    name = left.with_max_x(left.right() - gap::S);
                }
                let label = format!("{}  {}", row.left, row.right);
                let clicked = tick(ui, name, &own, &label, !self.left_out.contains(&own));
                sides(ui, name.with_min_x(name.left() + TICK), &row.left, &row.right);
                if response.clicked() || clicked {
                    turned = Some(own);
                }
                response.on_hover_text(label);
            }
        });
        if let Some(own) = turned.filter(|_| fresh(ui)) {
            if !self.left_out.remove(&own) {
                self.left_out.insert(own);
            }
            ui.ctx().request_repaint();
        }
    }
}

impl Part for AutoKern {
    fn room(&self) -> Room {
        Room::Size([600.0, 600.0])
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
                // The buttons were drawn for the pairs before.
                ui.ctx().request_repaint();
            }
            self.seen = Some((doc.id, doc.revision, about, worked));
        }
        let Some((.., worked)) = self.seen.as_ref().filter(|(font, ..)| *font == doc.id) else { return };
        let worked = Rc::clone(worked);
        match worked.as_ref() {
            Err(problem) => form::warn(ui, &super::preview::sentence(problem)),
            Ok(found) => {
                for note in &found.notes {
                    form::warn(ui, note);
                }
                ui.add_space(gap::XS);
                self.head(ui, found);
                self.list(ui, cx, doc, found);
            }
        }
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
        cx.work(move |session, _, _| session.execute("kerning.autoKern", &params).err().map(|e| plain(&e)));
        true
    }
}
