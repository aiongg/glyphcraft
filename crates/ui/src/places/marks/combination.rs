//! The right pane of the sheet: the held combination large, what each of its marks moves with, what is missing, and words
//! with it. The same combination stands at every weight in the row of weights.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Ui, pos2, vec2};
use glyphcraft_engine::cmd::text_preview_lines::LineText;
use serde_json::{Value, json};

use super::badge::{anchor, fact};
use super::grid::{Joint, Sign};
use super::known::Known;
use super::ready::{spelled, whole};
use super::shaped::{Laid, State};
use super::sheet::{Lead, shown};
use super::{Marks, MarksWords, Mode, edit, fill, note, table};
use crate::places::kit::{self, Icon};
use crate::places::shared::line::Cluster;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, gap, size};
use crate::places::{PlaceCx, Seen, inset};

/// The height of the picture, and the size of its letters at most, in points per em.
const PICTURE: f32 = 200.0;
const LETTER: f32 = 190.0;
/// The words below: how many, their height, their size.
const WORDS: usize = 4;
const WORD: f32 = 52.0;
const WORD_LETTER: f32 = 34.0;
/// Most letters tried beside one that joins, and most words made of them.
const BESIDE: usize = 24;
const MADE: usize = 2;
/// Longest word shown, in characters.
const LONGEST: usize = 16;

/// The places of `sought` in `word`, counted in characters.
fn places_in(word: &str, sought: &str) -> Vec<usize> {
    let starts = word.match_indices(sought).map(|(at, _)| at);
    starts.filter_map(|at| Some(word.get(..at)?.chars().count())).collect()
}

/// A word in which `typed`, a letter with its marks, stands as `joint` says if `beside` joins it, and where it stands there.
fn joined(typed: &str, beside: char, joint: Joint) -> (String, usize) {
    match joint {
        Joint::Start => (format!("{typed}{beside}"), 0),
        Joint::Middle => (format!("{beside}{typed}{beside}"), 1),
        Joint::Alone | Joint::End => (format!("{beside}{typed}"), 1),
    }
}

impl Marks {
    pub(super) fn combination_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        if self.sheet.held.is_empty() {
            return;
        }
        let line = self.sheet.line();
        self.sheet.shape(vec![line.clone()], &known, cx);
        let Some((shape, laid)) = self.sheet.laid(&line, &known, cx) else { return };
        let paper = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1;
        ui.painter().rect_filled(paper, 0.0, look.paper);
        let ink = if shape.state == State::Sits { look.ink } else { look.between };
        laid.draw_in(ui, cx, paper.shrink(gap::L), LETTER / cx.view.em() as f32, ink, look.pale);

        let signs = self.sheet.held.clone();
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::line(22.0))).1;
            kit::text::lay_line(ui, rect.left_center(), &shown(&signs, &known, &cx.view.doc), bold(size::TITLE), look.text, rect.width());
            let codes: Vec<String> = signs.iter().filter_map(|s| s.code).map(|c| format!("U+{c:04X}")).collect();
            note(ui, &codes.join(" + "));
        });
        let dots = self.keeps_dot(ui, cx, &known, (&line, &shape), words);
        match shape.state {
            State::Sits => {}
            State::Loose if dots => {}
            State::Loose => self.no_place(ui, cx, &known, shape.loose(&known), words),
            State::Lacks => self.not_there(ui, cx, &known, &signs, words),
            State::Unwritten => inset(ui, gap::L, |ui| fact(ui, Icon::Warning, words.unwritten.as_str(), "")),
        }
        if shape.state == State::Sits {
            self.held_by(ui, cx, words);
        }
        self.as_one(ui, cx, &known, &signs, &shape, words);
        self.in_words(ui, cx, &known, &signs, words);
    }

    /// The mark has nowhere to sit: which anchor is missing on what, and the way to give it, also to all letters of the
    /// sheet that lack it for this mark. When none is, the features leave
    /// out the two, or the form of the mark that sits on the letter.
    pub(super) fn no_place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, loose: Option<(Arc<str>, Arc<str>)>, words: &MarksWords) {
        let lack = loose.as_ref().and_then(|(letter, mark)| known.lack(letter, mark));
        let alike = match &lack {
            Some((glyph, spot)) if !spot.starts_with('_') => Some(self.sheet.alike(spot, known, cx)).filter(|a| a.len() > 1 && a.contains(glyph)),
            _ => None,
        };
        let (mut give, mut all, mut features) = (false, false, false);
        inset(ui, gap::L, |ui| {
            let Some((glyph, spot)) = &lack else {
                let pair = loose.as_ref().map(|(letter, mark)| {
                    let form = known.form_for(letter, mark);
                    format!("{} + {}", self.name(known, letter, cx), form.as_ref().unwrap_or(mark))
                });
                fact(ui, Icon::Warning, words.no_rule.as_str(), "");
                note(ui, &pair.unwrap_or_default());
                features = kit::button(ui, words.to_features.as_str(), true, true).clicked();
                return;
            };
            let line = anchor(ui, cx, Icon::Warning, &words.place(spot), words.sign(known, spot), &self.name(known, glyph, cx));
            kit::tip(ui, "anchor", line, words.anchor_tip.as_str());
            give = kit::button(ui, words.give_one.as_str(), true, true).clicked();
            if let Some(alike) = &alike {
                all = kit::button(ui, &fill(words.give.as_str(), "count", &alike.len().to_string()), false, true).clicked();
            }
        });
        if let Some((alike, (_, spot))) = alike.zip(lack.as_ref()).filter(|_| all) {
            self.finish(cx);
            let label = fill(&fill(words.gave.as_str(), "place", &words.place(spot)), "count", &alike.len().to_string());
            if let Some(command) = edit::give(known, &alike, spot, &label) {
                cx.edit(command);
            }
        }
        if let Some((glyph, spot)) = lack.filter(|_| give) {
            self.give_one(known, glyph, &spot, cx, words);
        }
        if features {
            self.finish(cx);
            cx.go(crate::places::features::DEF.id, Value::Null);
        }
    }

    /// Gives `glyph` the anchor `spot` in every drawing that lacks it.
    pub(super) fn give_one(&mut self, known: &Known, glyph: Arc<str>, spot: &str, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        self.finish(cx);
        let label = fill(&fill(words.added.as_str(), "place", &words.place(spot)), "letter", &self.name(known, &glyph, cx));
        if let Some(command) = edit::give(known, &[glyph], spot, &label) {
            cx.edit(command);
        }
    }

    /// The font lacks a letter or a mark of the combination.
    pub(super) fn not_there(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, signs: &[Sign], words: &MarksWords) {
        inset(ui, gap::L, |ui| {
            for code in signs.iter().filter(|s| s.glyph.is_none()).filter_map(|s| s.code) {
                fact(ui, Icon::Warning, &known.data.nice_name(code), &format!("U+{code:04X}"));
            }
            if kit::button(ui, words.add_letters.as_str(), true, true).clicked() {
                cx.go(crate::places::glyphs::DEF.id, Value::Null);
            }
        });
    }

    /// A letter by its character, a mark by its name.
    pub(super) fn name(&self, known: &Known, glyph: &str, cx: &PlaceCx<'_>) -> String {
        if known.stands_on(glyph) { table::title(known, glyph) } else { cx.view.doc.show(glyph) }
    }

    /// What each mark can move with; a press opens the combination large, where one moves the mark so.
    fn held_by(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(mut open) = self.opened(cx) else { return };
        let marks: Vec<usize> = open.still.marks().collect();
        if marks.is_empty() {
            return;
        }
        let mut go = None;
        cx.section(ui, "marks holds", words.moves.as_str(), None, false, |ui, cx| {
            for mark in marks {
                open.held = Some(mark);
                let side = ui.push_id(mark, |ui| self.moves(ui, cx, &open, None, words)).inner;
                if let Some((side, piece)) = side.zip(open.piece()) {
                    go = Some((side, Arc::clone(&piece.name)));
                }
            }
        });
        if let Some((side, mark)) = go {
            self.turn_to_one(Some(side), Some(mark), cx);
        }
    }

    /// The letter with a code of its own that is written the same: it is there, or can be built.
    pub(super) fn as_one(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        known: &Rc<Known>,
        signs: &[Sign],
        shape: &super::shaped::Shape,
        words: &MarksWords,
    ) {
        let codes: Vec<u32> = signs.iter().filter_map(|s| s.code).collect();
        if codes.len() < 2 || codes.len() != signs.len() {
            return;
        }
        let Some(one) = whole(&known.data, &codes) else { return };
        let there = cx.view.doc.letter(one).cloned();
        let ready = self.unbuilt(known, cx).iter().find(|u| u.code == u32::from(one)).map(|u| Arc::clone(&u.name));
        let mut build = false;
        let mut draw = false;
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            if let Some(name) = &there {
                fact(ui, Icon::Joined, name, "");
                draw = kit::button(ui, words.draw.as_str(), true, true).clicked();
            } else if ready.is_some() && matches!(shape.state, State::Sits | State::Loose) {
                build = kit::button(ui, words.build_one.as_str(), true, true).clicked();
            }
        });
        if let Some(name) = there.filter(|_| draw) {
            self.finish(cx);
            cx.open_in_edit(self.as_seen(&name));
        } else if let Some(name) = ready.filter(|_| build) {
            self.build(&[&*name], cx);
        }
    }

    /// Words that hold the combination, shaped.
    pub(super) fn in_words(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, signs: &[Sign], words: &MarksWords) {
        let codes: Vec<u32> = signs.iter().filter_map(|s| s.code).collect();
        if codes.len() != signs.len() || signs.iter().any(|s| s.glyph.is_none()) {
            return;
        }
        let typed: String = codes.iter().filter_map(|c| char::from_u32(*c)).collect();
        let sought = spelled(&known.data, &codes, |c| cx.view.doc.letter(c).is_some());
        let held = self.sheet.line();
        let grid = self.sheet.grid(known, cx);
        self.sheet.shape(vec![held.clone()], known, cx);
        let form = self.sheet.shapes.get(&held).and_then(|s| s.letter(known).cloned());
        let found = self.sheet.words.holding(cx, &sought);
        // What stands in for a word is Latin: other scripts get their own letter around the combination.
        let latin = signs.first().and_then(|s| s.glyph.as_ref()).and_then(|g| known.script(g)).as_deref() == Some("latin");
        let fits = |w: &&String| w.chars().count() <= LONGEST && (latin || !w.chars().any(|c| c.is_ascii_alphabetic()));
        let mut list: Vec<(String, usize)> = Vec::new();
        if let Some(form) = form.as_ref().filter(|_| grid.joins) {
            // A letter that joins has the form one looks at only in some words, and only at some of its places there.
            let all: Vec<(String, Vec<usize>)> = found.iter().filter(fits).map(|w| (w.clone(), places_in(w, &sought))).collect();
            list = self.in_form(all, form, WORDS, known, cx);
            if list.is_empty() {
                let mut beside: Vec<char> = typed.chars().take(1).collect();
                beside.extend(grid.rows.iter().filter_map(|r| r.first()?.char()).take(BESIDE));
                let joint = self.sheet.joint;
                let all = beside.into_iter().map(|c| joined(&typed, c, joint)).map(|(word, at)| (word, vec![at])).collect();
                list = self.in_form(all, form, MADE, known, cx);
            }
        } else {
            list.extend(found.iter().filter(fits).take(WORDS).map(|w| (w.clone(), places_in(w, &sought).first().copied().unwrap_or(0))));
        }
        if list.is_empty() {
            let letter: String = typed.chars().take(1).collect();
            list = match self.sheet.joint {
                Joint::Alone => vec![(format!("{letter}{typed}{letter}"), 1), (format!("{typed}{typed}"), 0)],
                // No letter here joins it so: by itself, in its form.
                _ => match &held {
                    LineText::Text(line) => vec![(line.clone(), line.chars().position(|c| typed.starts_with(c)).unwrap_or(0))],
                    LineText::Glyphs(_) => Vec::new(),
                },
            };
        }
        self.sheet.lead = form.zip(list.first().cloned()).map(|(glyph, (word, item))| Lead { line: held, glyph, word, item });
        let lines: Vec<LineText> = list.into_iter().map(|(word, _)| LineText::Text(word)).collect();
        self.sheet.shape(lines.clone(), known, cx);
        cx.section(ui, "marks words", words.in_words.as_str(), None, false, |ui, cx| {
            let look = Look::of(ui);
            for line in &lines {
                let Some((_, laid)) = self.sheet.laid(line, known, cx) else { continue };
                let rect = ui.allocate_space(vec2(ui.available_width(), WORD)).1;
                let scale = (WORD_LETTER / cx.view.em() as f32).min(rect.width() / (laid.width as f32).max(1.0));
                laid.draw(ui, cx, pos2(rect.left(), rect.top() + WORD * 0.68), scale, look.ink, look.pale);
            }
        });
    }

    /// Those of `all`, each a word with the places the combination stands at, where its letter shows as the glyph `form`:
    /// at most `most`, with the first such place.
    fn in_form(&mut self, all: Vec<(String, Vec<usize>)>, form: &str, most: usize, known: &Rc<Known>, cx: &mut PlaceCx<'_>) -> Vec<(String, usize)> {
        self.sheet.shape(all.iter().map(|(word, _)| LineText::Text(word.clone())).collect(), known, cx);
        let at = |word: &str, places: &[usize]| {
            let shape = self.sheet.shapes.get(&LineText::Text(word.to_string()))?;
            places.iter().copied().find(|item| shape.shows(*item, form))
        };
        all.into_iter().filter_map(|(word, places)| at(&word, &places).map(|item| (word, item))).take(most).collect()
    }

    /// The combination in the form and the word it is looked at. The words are in the pane, which may be hidden: then there
    /// is only the letter one holds.
    fn leading(&self) -> Option<&Lead> {
        let line = self.sheet.line();
        self.sheet.lead.as_ref().filter(|lead| matches!(self.mode, Mode::Sheet | Mode::One) && lead.line == line)
    }

    /// Where Edit opens from here when nobody names a letter.
    pub(super) fn lead(&self) -> Value {
        match self.leading() {
            Some(lead) => json!({ "glyph": &*lead.glyph, "word": lead.word, "item": lead.item }),
            None => Value::Null,
        }
    }

    /// The letter `name` as one sees it here: in the word, when the combination shows as this letter.
    pub(super) fn as_seen(&self, name: &Arc<str>) -> Seen {
        let word = self.leading().filter(|lead| lead.glyph == *name).map(|lead| (lead.word.clone(), lead.item));
        Seen { word, ..Seen::letter(name) }
    }

    /// The held combination at a weight of the row.
    pub(super) fn cluster(&self, view: &View, cx: &PlaceCx<'_>) -> Option<Cluster> {
        match self.mode {
            Mode::Sheet => {
                let known = self.keeper.last()?;
                let laid: Laid = self.sheet.shapes.get(&self.sheet.line())?.lay(known, view.weight()?);
                let glyphs = laid.puts.into_iter().map(|p| (p.name, p.dx, p.dy)).collect();
                Some(Cluster { glyphs, width: laid.width })
            }
            Mode::One => self.one_cluster(view, cx),
            Mode::Gaps | Mode::Table => None,
        }
    }
}
