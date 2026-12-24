//! The right pane of the sheet: the held combination large, what each of its marks moves with, what is missing, and words
//! with it. The same combination stands at every weight in the row of weights.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Ui, pos2, vec2};
use glyphcraft_engine::cmd::text_preview_lines::LineText;
use serde_json::{Value, json};

use super::badge::fact;
use super::grid::Sign;
use super::known::Known;
use super::ready::whole;
use super::shaped::{Laid, State};
use super::sheet::shown;
use super::{Marks, MarksWords, Mode, edit, fill, note, table};
use crate::places::kit::{self, Icon};
use crate::places::shared::line::Cluster;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, gap, size};
use crate::places::{PlaceCx, inset};

/// The height of the picture, and the size of its letters at most, in points per em.
const PICTURE: f32 = 200.0;
const LETTER: f32 = 190.0;
/// The words below: how many, their height, their size.
const WORDS: usize = 4;
const WORD: f32 = 52.0;
const WORD_LETTER: f32 = 34.0;
/// Longest word shown, in characters.
const LONGEST: usize = 16;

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
        match shape.state {
            State::Sits => {}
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

    /// The mark has nowhere to sit: which anchor is missing on what, and the way to give it.
    pub(super) fn no_place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, loose: Option<(Arc<str>, Arc<str>)>, words: &MarksWords) {
        let lack = loose.and_then(|(letter, mark)| known.lack(&letter, &mark));
        let mut give = false;
        inset(ui, gap::L, |ui| {
            let Some((glyph, spot)) = &lack else {
                fact(ui, Icon::Warning, words.no_place.as_str(), "");
                return;
            };
            fact(ui, Icon::Warning, &words.place(spot), &self.name(known, glyph, cx));
            give = kit::button(ui, words.give_one.as_str(), true, true).clicked();
        });
        if let Some((glyph, spot)) = lack.filter(|_| give) {
            self.give_one(known, glyph, &spot, cx, words);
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
    fn name(&self, known: &Known, glyph: &str, cx: &PlaceCx<'_>) -> String {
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
            self.to_one(Some(side), Some(mark), cx);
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
            } else if ready.is_some() && shape.state == State::Sits {
                build = kit::button(ui, words.build_one.as_str(), true, true).clicked();
            }
        });
        if let Some(name) = there.filter(|_| draw) {
            self.finish(cx);
            cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*name }));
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
        let sought = whole(&known.data, &codes).filter(|c| cx.view.doc.letter(*c).is_some()).map_or_else(|| typed.clone(), String::from);
        let found = self.sheet.words.holding(cx, &sought);
        // What stands in for a word is Latin: other scripts get their own letter around the combination.
        let latin = signs.first().and_then(|s| s.glyph.as_ref()).and_then(|g| known.script(g)).as_deref() == Some("latin");
        let fits = |w: &&String| w.chars().count() <= LONGEST && (latin || !w.chars().any(|c| c.is_ascii_alphabetic()));
        let mut list: Vec<String> = found.iter().filter(fits).take(WORDS).cloned().collect();
        if list.is_empty() {
            let letter: String = typed.chars().take(1).collect();
            list = vec![format!("{letter}{typed}{letter}"), format!("{typed}{typed}")];
        }
        let lines: Vec<LineText> = list.into_iter().map(LineText::Text).collect();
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
