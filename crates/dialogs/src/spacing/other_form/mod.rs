//! 23.3.9 Use Another Form Here: one of the two letters at the cursor gets another form beside the other one. The rule for it
//! goes into `calt`, which apps have on by themselves.

mod found;

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Label, Layout, Rect, RichText, ScrollArea, Sense, pos2, vec2};
use glyphcraft_kit::controls::{button, button_if, fresh, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Caret, Cx, Front, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_textlayout::{Item, parse};
use glyphcraft_widgets::choose::radios_below;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::{Beside, form};

use super::preview::{counted, sentence};
use crate::glyphs::{character, picture};
use found::{FEATURE, Found, Question, Run, forms, found};

/// Where the rule counts, as places in [`WHERE`].
const HERE: usize = 0;
const ANY: usize = 1;
const EVERY: usize = 2;
const WHERE: [&str; 3] = ["Only Beside This Letter", "Beside Any of These Letters", "Every Letter That Has Such a Form"];

/// The letters on either side of the pair that are seen with it.
const AROUND: usize = 4;
/// The height of the two lines of letters, the part of it the em takes, and where the letters stand in it.
const LINE: f32 = 84.0;
const EM: f32 = 0.66;
const FOOT: f32 = 0.72;
const ARROW: f32 = 24.0;
/// A form: its cell, and the height of the name under its picture.
const CELL: egui::Vec2 = vec2(64.0, 68.0);
const NAME: f32 = 16.0;
/// A letter that changes in the list, and a letter it changes beside.
const ROW: f32 = 30.0;
/// The most letters the rule can be for in the field.
const MOST: usize = 1_000;

/// The two letters at the cursor.
#[derive(Clone, PartialEq)]
struct Pair {
    /// As they were typed, and as the features show them.
    typed: [String; 2],
    shown: [String; 2],
    right_to_left: bool,
}

/// `None` where the cursor doesn't stand between two letters.
fn pair(cx: &Cx<'_>) -> Option<Pair> {
    let tab = cx.tab()?;
    let Caret { line, at } = tab.caret();
    let place = |letter| glyphcraft_kit::Place { line, letter };
    let (before, after) = (place(at.checked_sub(1)?), place(at));
    let both = |of: &dyn Fn(glyphcraft_kit::Place) -> Option<String>| Some([of(before)?, of(after)?]);
    Some(Pair {
        typed: both(&|place| tab.letter(place).map(str::to_owned))?,
        shown: both(&|place| tab.shown_letter(place).map(str::to_owned))?,
        right_to_left: tab.shown.right_to_left,
    })
}

/// A letter as it is typed into a field.
fn as_typed(font: &Font, name: &str) -> String {
    match character(font, name).filter(|character| *character != '/' && !character.is_control() && !character.is_whitespace()) {
        Some(character) => character.to_string(),
        None => format!("/{name} "),
    }
}

#[derive(Default)]
pub struct OtherForm {
    /// The letters everything below is about.
    of: Option<Pair>,
    /// The letter that changes, 0 for the one before the cursor, and its form.
    chosen: Option<(usize, String)>,
    /// The place in [`WHERE`].
    reach: usize,
    /// The letters it changes beside, as typed.
    beside: String,
    cursor: Cursor,
    /// The letter that gets a new form, and the ending of its name.
    adding: Option<usize>,
    ending: String,
    /// The form that was just added.
    added: Rc<RefCell<Option<(usize, String)>>>,
    worked: Beside<Found>,
    /// What is seen, and what it was worked out for.
    seen: Option<((u64, u64), String, Rc<Result<Found, String>>)>,
}

impl OtherForm {
    /// The letters of the field with the one at the cursor, and the characters the font has none for.
    fn neighbors(&self, font: &Font, pair: &Pair, side: usize) -> (Vec<String>, String) {
        let mut names: Vec<String> = pair.typed.get(1_usize.saturating_sub(side)).cloned().into_iter().collect();
        let mut missing = String::new();
        if self.reach == HERE {
            return (names, missing);
        }
        for item in parse(font, &self.beside, MOST).unwrap_or_default() {
            match item {
                // Spaces stand between the letters; the glyph itself is `/space`.
                Item::Glyph { typed: Some(typed), .. } if typed.is_whitespace() => {}
                Item::Glyph { name, .. } if font.glyph(&name).is_some() => {
                    if !names.iter().any(|own| **own == *name) {
                        names.push(name.to_string());
                    }
                }
                Item::Glyph { name, .. } => missing.push_str(&format!(" {name}")),
                Item::Missing(character) if !character.is_whitespace() => missing.push_str(&format!(" {character}")),
                _ => {}
            }
        }
        (names, missing)
    }

    fn question(&self, cx: &Cx<'_>) -> Option<Question> {
        let (pair, tab, font) = (self.of.as_ref()?, cx.tab()?, cx.font()?);
        let Caret { line, at } = tab.caret();
        let from = at.saturating_sub(AROUND.saturating_add(1));
        let letters = tab.lines().get(line)?.letters.get(from..)?;
        let side = self.chosen.as_ref().map_or(0, |chosen| chosen.0);
        Some(Question {
            line: letters.iter().take(at.saturating_sub(from).saturating_add(AROUND).saturating_add(1)).cloned().collect(),
            at: at.saturating_sub(from),
            side,
            form: self.chosen.as_ref().map(|chosen| chosen.1.clone()),
            shown: pair.shown.clone(),
            neighbors: self.neighbors(font, pair, side).0,
            every: self.reach == EVERY,
            master: cx.master()?.to_owned(),
            right_to_left: pair.right_to_left,
            features: tab.features.on.clone(),
            language: tab.features.language.clone(),
        })
    }

    /// What came of the question as it is now.
    fn now(&self, cx: &Cx<'_>) -> Option<&Found> {
        let doc = cx.doc()?;
        let (font, about, worked) = self.seen.as_ref()?;
        let current = *font == (doc.id, doc.revision) && *about == format!("{:?}", self.question(cx)?);
        worked.as_ref().as_ref().ok().filter(|_| current)
    }

    /// Goes by the letters at the cursor, wherever it stands now.
    fn follow(&mut self, font: &Font, pair: Pair) {
        if let Some((side, form)) = self.added.borrow_mut().take() {
            (self.chosen, self.adding) = (Some((side, form)), None);
        }
        if self.of.as_ref().is_some_and(|of| of.typed == pair.typed) {
            self.of = Some(pair);
        } else {
            *self = OtherForm { of: Some(pair), reach: self.reach, worked: std::mem::take(&mut self.worked), ..OtherForm::default() };
            // The only form there is needs no click.
            let there: Vec<(usize, String)> =
                [0, 1].into_iter().flat_map(|side| self.forms(font, side).into_iter().map(move |form| (side, form))).collect();
            if let [one] = there.as_slice() {
                self.choose(font, one.clone());
            }
        }
        // A form that was deleted or renamed, or taken away by Undo.
        if self.chosen.as_ref().is_some_and(|(_, form)| font.glyph(form).is_none()) {
            self.chosen = None;
        }
    }

    fn forms(&self, font: &Font, side: usize) -> Vec<String> {
        let letters = self.of.as_ref().and_then(|of| of.typed.get(side).zip(of.shown.get(side)));
        letters.map(|(typed, shown)| forms(font, typed, shown)).unwrap_or_default()
    }

    fn choose(&mut self, font: &Font, chosen: (usize, String)) {
        // The letters in the field stand beside the one that changes.
        if self.chosen.as_ref().is_none_or(|before| before.0 != chosen.0) {
            let other = self.of.as_ref().and_then(|of| of.typed.get(1_usize.saturating_sub(chosen.0)));
            self.beside = other.map(|name| as_typed(font, name)).unwrap_or_default();
        }
        self.chosen = Some(chosen);
        if self.keeps() && self.reach == EVERY {
            self.reach = HERE;
        }
    }

    /// The letter stays as it was typed where a rule changes it now.
    fn keeps(&self) -> bool {
        let typed = |side: usize| self.of.as_ref().and_then(|of| of.typed.get(side));
        self.chosen.as_ref().is_some_and(|(side, form)| typed(*side) == Some(form))
    }

    /// The letters around the cursor as they are, and with the form.
    fn lines(&mut self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        let Some(master) = cx.master() else { return };
        let Some(Ok(found)) = self.seen.as_ref().map(|(.., worked)| worked.as_ref()) else { return };
        let half = (rect.width() - ARROW) / 2.0;
        let (left, right) = (rect.with_max_x(rect.left() + half), rect.with_min_x(rect.right() - half));
        let Some(then) = &found.then else {
            run(ui, cx, doc, rect, master, &found.now, None);
            return;
        };
        run(ui, cx, doc, left, master, &found.now, None);
        let between = Rect::from_x_y_ranges(left.right()..=right.left(), rect.y_range());
        words_in(ui, between, "→", FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
        run(ui, cx, doc, right, master, then, Some(found.place));
    }

    /// The forms of the letter at one side of the cursor.
    fn side(&mut self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, side: usize, height: f32) {
        let look = Look::of(ui);
        let Some(letter) = self.of.as_ref().and_then(|of| of.typed.get(side)).cloned() else { return };
        let forms = self.forms(&doc.font, side);
        if forms.is_empty() {
            self.no_form(ui, cx, &letter, side);
            return;
        }
        ui.add(Label::new(RichText::new(format!("Forms of {letter}")).size(size::SMALL).color(look.quiet)).truncate());
        let Some(master) = cx.master() else { return };
        let mut taken = None;
        ScrollArea::vertical().id_salt(("forms", side)).auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for name in &forms {
                    let (rect, response) = ui.allocate_exact_size(CELL, Sense::click());
                    let chosen = self.chosen.as_ref().is_some_and(|(own, form)| *own == side && form == name);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
                    let inner = rect.shrink(2.0);
                    if chosen || response.hovered() {
                        ui.painter().rect_filled(inner, size::RADIUS, if chosen { look.chosen } else { look.hover });
                    }
                    let (drawing, words) = inner.split_top_bottom_at_y(inner.bottom() - NAME);
                    picture(ui, drawing, cx.letters, doc, name, master, character(&doc.font, name));
                    let color = if chosen { look.text } else { look.quiet };
                    words_in(ui, words.shrink2(vec2(3.0, 0.0)), name, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
                    if response.clicked() {
                        taken = Some(name.clone());
                    }
                    response.on_hover_text(name);
                }
            });
        });
        if let Some(form) = taken.filter(|_| fresh(ui)) {
            self.choose(&doc.font, (side, form));
        }
    }

    /// A letter without another form gets one, a copy of itself to draw on.
    fn no_form(&mut self, ui: &mut Ui, cx: &Cx<'_>, letter: &str, side: usize) {
        let quiet = Look::of(ui).quiet;
        ui.add(Label::new(RichText::new(format!("{letter} has no other form")).size(size::SMALL).color(quiet)).truncate());
        ui.add_space(gap::XS);
        if self.adding != Some(side) {
            if button(ui, "Add Form…") && fresh(ui) {
                (self.adding, self.ending, self.cursor) = (Some(side), "alt".to_owned(), Cursor::default());
            }
            return;
        }
        let mut add = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{letter}.")).color(Look::of(ui).text));
            fields::typing(ui, "Ending", &mut self.ending, "alt", 32, Some(&self.cursor), 96.0);
            add = button_if(ui, "Add", !self.ending.trim().is_empty());
        });
        ui.label(RichText::new(format!("A copy of {letter}, to draw on")).size(size::SMALL).color(quiet));
        if add && fresh(ui) {
            let params = json!({ "glyphs": [letter], "suffix": self.ending.trim().trim_start_matches('.') });
            let added = Rc::clone(&self.added);
            cx.work(move |session, _, _| {
                let reply = match session.execute("glyph.duplicateGlyph", &params) {
                    Ok(reply) => reply,
                    Err(e) => return Some(plain(&e)),
                };
                let name = reply["glyphs"].get(0).and_then(Value::as_str)?.to_owned();
                let said = format!("Added {name}");
                *added.borrow_mut() = Some((side, name));
                Some(said)
            });
        }
    }

    /// Where the rule counts, and the letters it is for.
    fn place(&mut self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState) {
        let gray: &[usize] = if self.keeps() { &[EVERY] } else { &[] };
        form::tall_row(ui, "Where", size::CONTROL * WHERE.len() as f32, |ui| {
            if let Some(at) = radios_below(ui, "Where", self.reach, &WHERE, gray) {
                (self.reach, self.cursor) = (at, Cursor::default());
            }
        });
        let Some((pair, side)) = self.of.clone().zip(self.chosen.as_ref().map(|chosen| chosen.0)).filter(|_| self.reach != HERE) else { return };
        ui.add_space(gap::XS);
        form::row(ui, "Beside", |ui| {
            let width = ui.available_width();
            let cursor = (self.reach == ANY).then(|| self.cursor.clone());
            fields::typing(ui, "Beside", &mut self.beside, "", MOST, cursor.as_ref(), width);
        });
        let (names, missing) = self.neighbors(&doc.font, &pair, side);
        if !missing.is_empty() {
            form::warn(ui, &format!("The font has no{missing}"));
        }
        let Some(master) = cx.master() else { return };
        form::tall_row(ui, "", ROW, |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let room = (rect.width() / ROW).floor().max(1.0) as usize;
            for (at, name) in names.iter().take(room).enumerate() {
                let place = Rect::from_min_size(pos2(rect.left() + at as f32 * ROW, rect.top()), vec2(ROW, ROW));
                if at.saturating_add(1) == room && names.len() > room {
                    words_in(ui, place, "…", FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
                } else {
                    picture(ui, place.shrink(2.0), cx.letters, doc, name, master, character(&doc.font, name));
                }
            }
            response.on_hover_text(names.iter().take(MOST).cloned().collect::<Vec<_>>().join(", "));
        });
    }

    /// What changes, in a sentence, then each letter with its form, and the rule itself.
    fn result(&self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, found: &Found) {
        let look = Look::of(ui);
        let (Some(question), Some(master)) = (self.question(cx), cx.master()) else { return };
        let beside = match question.neighbors.as_slice() {
            [one] => one.clone(),
            several => counted(several.len(), "letter"),
        };
        let beside = format!("{} {beside}", if question.side == 0 { "before" } else { "after" });
        let words = match found.changes.as_slice() {
            [(from, to)] if from == to => format!("{from} stays as it is {beside}"),
            [(from, to)] => format!("{from} becomes {to} {beside}"),
            several => format!("{} change {beside}", counted(several.len(), "letter")),
        };
        ui.add(Label::new(RichText::new(words).color(look.text)).wrap());
        let rule =
            format!("{}  {}", if question.features.iter().any(|on| on == FEATURE) { FEATURE } else { "calt, switched on in this tab" }, found.rule);
        ui.add(Label::new(RichText::new(rule).size(size::SMALL).color(look.quiet)).truncate());
        if found.took_over {
            ui.add(
                Label::new(RichText::new(format!("{FEATURE} was made by the app. With this rule it becomes code of your own.")).color(look.warn))
                    .wrap(),
            );
        }
        if found.changes.len() < 2 {
            return;
        }
        ui.add_space(gap::XS);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, found.changes.len());
        scroll.show_rows(ui, height, found.changes.len(), |ui, seen| {
            for (from, to) in found.changes.get(seen).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let step = rect.width() / 2.0;
                for (at, name) in [from, to].into_iter().enumerate() {
                    let room = Rect::from_min_size(pos2(rect.left() + at as f32 * step, rect.top()), vec2(step, height));
                    let (drawing, words) = room.split_left_right_at_x(room.left() + height);
                    picture(ui, drawing.shrink(2.0), cx.letters, doc, name, master, character(&doc.font, name));
                    let color = if at == 0 { look.quiet } else { look.text };
                    words_in(ui, words.shrink2(vec2(gap::S, 0.0)), name, FontId::proportional(size::WORDS), color, Align2::LEFT_CENTER);
                }
            }
        });
    }
}

/// Letters as large as `room` allows, in the middle of it. The one that changes has another color.
fn run(ui: &Ui, cx: &Cx<'_>, doc: &DocState, room: Rect, master: &str, run: &Run, changed: Option<usize>) {
    let look = Look::of(ui);
    let room = room.shrink2(vec2(gap::S, 0.0));
    let wide = (run.to - run.from).max(1.0) as f32;
    let scale = (room.height() * EM / f32::from(doc.font.units_per_em.max(1))).min(room.width() / wide);
    let start = room.center().x - wide * scale / 2.0;
    let foot = room.top() + room.height() * FOOT;
    let painter = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
    for (at, glyph, x) in &run.letters {
        if let Some(path) = cx.letters.outline(doc, glyph, master) {
            let ink = if changed == Some(*at) { look.hold } else { look.ink };
            fill(&painter, &path, pos2(start + (x - run.from) as f32 * scale, foot), scale, ink);
        }
    }
}

impl Part for OtherForm {
    fn room(&self) -> Room {
        Room::Size([560.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (Some(doc), Some(pair)) = (cx.doc(), pair(cx)) else {
            ui.label(RichText::new("Put the cursor between two letters").color(Look::of(ui).quiet));
            return;
        };
        let right_to_left = pair.right_to_left;
        self.follow(&doc.font, pair);
        if let Some(question) = self.question(cx) {
            let about = format!("{question:?}");
            if let Some(worked) = self.worked.get(ui, cx, &about, move |session| found(session, &question)) {
                self.seen = Some(((doc.id, doc.revision), about, worked));
            }
        }
        self.lines(ui, cx, doc);
        ui.add_space(gap::S);
        let half = (ui.available_width() - gap::M) / 2.0;
        let columns = (half / CELL.x).floor().max(1.0) as usize;
        let rows = [0, 1].map(|side| self.forms(&doc.font, side).len().div_ceil(columns).clamp(1, 2));
        let height = CELL.y * rows.into_iter().max().unwrap_or(1) as f32;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap::M;
            // As they stand on the screen.
            for side in if right_to_left { [1, 0] } else { [0, 1] } {
                ui.allocate_ui_with_layout(vec2(half, height + size::CONTROL), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(half);
                    ui.push_id(side, |ui| self.side(ui, cx, doc, side, height));
                });
            }
        });
        ui.add_space(gap::S);
        self.place(ui, cx, doc);
        ui.add_space(gap::S);
        if self.chosen.is_none() {
            ui.label(RichText::new("Choose a form").color(Look::of(ui).quiet));
            return;
        }
        if let Some(problem) = self.seen.as_ref().and_then(|(.., worked)| worked.as_ref().as_ref().err()) {
            ui.add(Label::new(RichText::new(sentence(problem)).color(Look::of(ui).warn)).wrap());
        } else if let Some(found) = self.now(cx) {
            match &found.problem {
                Some(problem) => _ = ui.add(Label::new(RichText::new(sentence(problem)).color(Look::of(ui).warn)).wrap()),
                None => self.result(ui, cx, doc, found),
            }
        } else {
            ui.label(RichText::new("Trying the rule…").color(Look::of(ui).quiet));
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Use Form" || self.now(cx).is_some_and(|found| found.make.is_some())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Use Form" {
            return true;
        }
        let Some((command, params)) = self.now(cx).and_then(|found| found.make.clone()) else { return false };
        cx.work(move |session, desk, stand| {
            if let Err(e) = session.execute(command, &params) {
                return Some(plain(&e));
            }
            // Who makes such a rule expects to see it.
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
                && !tab.features.on.iter().any(|on| on == FEATURE)
            {
                tab.features.on.push(FEATURE.to_owned());
            }
            None
        });
        true
    }
}
