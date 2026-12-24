//! The right pane of the sheet: the held combination large, what holds each of its marks, what is missing, and words
//! with it. The same combination stands at every weight in the row of weights.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Ui, pos2, vec2};
use glyphcraft_engine::cmd::text_preview_lines::LineText;
use glyphcraft_model::Shape as Part;
use serde_json::{Value, json};

use super::grid::Sign;
use super::known::{Known, live};
use super::pane::note;
use super::ready::whole;
use super::shaped::{Hold, Laid, State};
use super::sheet::shown;
use super::{Marks, MarksWords, Mode, edit, fill, table};
use crate::places::kit::{self, number};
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

/// The glyphs a glyph is put together from; `None` when it has an outline of its own.
fn parts(known: &Known, glyph: &str) -> Option<Vec<Arc<str>>> {
    let layer = known.font.glyph(glyph)?.layers.first()?;
    let part = |shape: &Part| match shape {
        Part::Component(c) => Some(Arc::from(c.glyph.as_str())),
        _ => None,
    };
    layer.shapes.iter().map(part).collect::<Option<Vec<_>>>().filter(|p| p.len() > 1)
}

impl Marks {
    /// What holds each mark of the held combination. A letter with a glyph of its own is held as its parts are.
    pub(super) fn holding(&self, known: &Known, cx: &PlaceCx<'_>) -> Vec<Hold> {
        let Some(shape) = self.sheet.shapes.get(&self.sheet.line()) else { return Vec::new() };
        let mut out = Vec::new();
        for name in shape.names() {
            let Some((weight, parts)) = cx.view.weight().zip(parts(known, name)) else { continue };
            let puts = known.compose(weight, &parts).unwrap_or_default();
            out.extend(puts.iter().filter_map(|put| {
                let on = put.on.as_ref()?;
                let holder = Arc::clone(&puts.get(on.glyph)?.name);
                Some(Hold { mark: Arc::clone(&put.name), by: Arc::clone(&on.by), holder, at: Arc::clone(&on.at) })
            }));
        }
        out.extend(shape.holds());
        out
    }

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
            let rect = ui.allocate_space(vec2(ui.available_width(), 22.0)).1;
            kit::text::lay_line(ui, rect.left_center(), &shown(&signs, &known, &cx.view.doc), bold(size::TITLE), look.text, rect.width());
            let codes: Vec<String> = signs.iter().filter_map(|s| s.code).map(|c| format!("U+{c:04X}")).collect();
            note(ui, &codes.join(" + "));
        });
        match shape.state {
            State::Sits => {}
            State::Loose => self.no_place(ui, cx, &known, shape.loose(&known), words),
            State::Lacks => self.not_there(ui, cx, &known, &signs, words),
            State::Unwritten => inset(ui, gap::L, |ui| note(ui, words.unwritten_text.as_str())),
        }
        self.held_by(ui, cx, &known, words);
        self.as_one(ui, cx, &known, &signs, &shape, words);
        self.in_words(ui, cx, &known, &signs, words);
    }

    /// The mark has nowhere to sit: which place is missing, and the way to give it.
    fn no_place(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, loose: Option<(Arc<str>, Arc<str>)>, words: &MarksWords) {
        let lack = loose.and_then(|(letter, mark)| known.lack(&letter, &mark));
        let mut give = false;
        inset(ui, gap::L, |ui| {
            let Some((glyph, spot)) = &lack else {
                note(ui, words.mark_loose.as_str());
                return;
            };
            note(ui, &fill(&fill(words.lacks_place.as_str(), "letter", &self.name(known, glyph, cx)), "place", &words.place(spot)));
            give = kit::button(ui, words.give_one.as_str(), true, true).clicked();
        });
        if give && let Some((glyph, spot)) = lack {
            self.finish(cx);
            let label = fill(&fill(words.added.as_str(), "place", &words.place(&spot)), "letter", &self.name(known, &glyph, cx));
            if let Some(command) = edit::give(known, &[glyph], &spot, &label) {
                cx.edit(command);
            }
        }
    }

    /// The font lacks a letter or a mark of the combination.
    fn not_there(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, signs: &[Sign], words: &MarksWords) {
        inset(ui, gap::L, |ui| {
            for code in signs.iter().filter(|s| s.glyph.is_none()).filter_map(|s| s.code) {
                note(ui, &fill(words.font_lacks.as_str(), "letter", &known.data.nice_name(code)));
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

    /// Each mark with the two places that hold it; a press opens that place, where one moves it.
    fn held_by(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, words: &MarksWords) {
        let holds = self.holding(known, cx);
        if holds.is_empty() {
            return;
        }
        let Some(weight) = cx.view.weight().cloned() else { return };
        let mut open = None;
        cx.section(ui, "marks holds", words.held_by.as_str(), None, false, |ui, cx| {
            note(ui, words.held_by_text.as_str());
            for (i, hold) in holds.iter().enumerate() {
                ui.push_id(i, |ui| {
                    let height = |glyph: &str, at: &str| known.spot(&weight, glyph, at).map(|s| number(s.y)).unwrap_or_default();
                    let letter = fill(words.all_marks_on.as_str(), "letter", &self.name(known, &hold.holder, cx));
                    let end = format!("{} {}", words.place(&hold.at), height(&hold.holder, &hold.at));
                    if kit::row(ui, None, &letter, &end, false).clicked() {
                        open = Some((Arc::clone(&hold.holder), Arc::clone(&hold.at)));
                    }
                    let mark = fill(words.on_all_letters.as_str(), "mark", &self.name(known, &hold.mark, cx));
                    if kit::row(ui, None, &mark, &height(&hold.mark, &hold.by), false).clicked() {
                        open = Some((Arc::clone(&hold.mark), Arc::clone(&hold.by)));
                    }
                });
            }
        });
        if let Some((glyph, spot)) = open {
            self.open_place(&glyph, Some(spot), cx);
        }
    }

    /// The letter with a code of its own that is written the same: it is there, or can be built.
    fn as_one(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, signs: &[Sign], shape: &super::shaped::Shape, words: &MarksWords) {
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
                note(ui, &fill(words.one_letter.as_str(), "name", name));
                draw = kit::button(ui, words.draw.as_str(), true, true).clicked();
            } else if ready.is_some() && shape.state == State::Sits {
                note(ui, words.not_one_letter.as_str());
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
    fn in_words(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Rc<Known>, signs: &[Sign], words: &MarksWords) {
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

    /// The held combination at a weight of the row: in the sheet the cell, in Places the letter with the one mark shown.
    pub(super) fn cluster(&self, view: &View, cx: &PlaceCx<'_>) -> Option<Cluster> {
        let known = self.keeper.last().filter(|_| self.mode != Mode::Table)?;
        let weight = view.weight()?;
        if self.mode == Mode::Sheet {
            let laid: Laid = self.sheet.shapes.get(&self.sheet.line())?.lay(known, weight);
            let glyphs = laid.puts.into_iter().map(|p| (p.name, p.dx, p.dy)).collect();
            return Some(Cluster { glyphs, width: laid.width });
        }
        let (at, mark) = (self.spot.as_ref()?, self.only.as_ref()?);
        let held = &cx.focus.glyph;
        // While the place moves, what is known is from before.
        let spots = |glyph: &Arc<str>| match cx.app.session.interaction() {
            Some(_) => live(&view.doc.font, &known.data, weight, glyph),
            None => known.spots(weight, glyph),
        };
        let own = spots(mark);
        let by = super::known::partner(&own, at)?;
        let there = spots(held).into_iter().find(|s| s.name == *at)?;
        let glyphs = vec![(Arc::clone(held), 0.0, 0.0), (Arc::clone(mark), there.x - by.x, there.y - by.y)];
        Some(Cluster { glyphs, width: view.get(held).width })
    }
}
