//! A text set in both fonts: words with the letters that differ, or one the person types. Both are shaped on a thread
//! of its own, with the features and the kerning of each font.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Layout, Pos2, Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, lines};
use glyphcraft_model::Font;
use glyphcraft_textlayout::strings::{Shown, StringLine};

use super::{Answer, Compare, CompareWords, Way};
use crate::places::PlaceCx;
use crate::places::kit::{self, say};
use crate::places::release::work::{Checked, Desk};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;
use crate::places::shared::words::{PICKER, Words};
use crate::places::tokens::{Look, font, gap, size};

/// The letters words are looked for, and how many words of each.
const LETTERS: usize = 24;
const EACH: usize = 2;
/// Most lines, and the fewest and most characters of one.
const LINES: usize = 40;
const SHORT: usize = 8;
const LONG: usize = 160;
/// Longest text one types.
const TYPED: usize = 600;
/// The size of the text, in parts of the size of the letters.
const PART: f32 = 0.6;
/// How much smaller a line that is too long gets at most.
const LEAST: f32 = 0.35;
/// The height of a line, in parts of its size, and where its baseline is.
const HEIGHT: f32 = 1.5;
const BASE: f32 = 1.05;
/// The room of the controls over the text.
const TOP: f32 = 40.0;

/// What the lines were made for.
#[derive(Clone, PartialEq)]
struct Asked {
    /// The answer, and the revision of the font.
    of: (u64, u64),
    texts: Vec<String>,
    here: Place,
    there: Place,
}

/// A line in the other font and in this one.
type Both = (StringLine, StringLine);

/// The words that show the letters that differ, and what they were chosen by.
struct Chosen {
    serial: u64,
    list: String,
    long: usize,
    texts: Vec<String>,
}

/// The state of the page.
#[derive(Default)]
pub struct Text {
    typed: String,
    words: Words,
    chosen: Option<Chosen>,
    made: Checked<Asked, Result<Vec<Both>, String>>,
}

impl Text {
    /// Another font shows.
    pub fn forget(&mut self) {
        self.chosen = None;
        self.made = Checked::default();
    }

    /// The word list, as it is saved.
    pub fn choice(&self) -> &str {
        self.words.choice()
    }

    pub fn choose(&mut self, id: &str) {
        self.words.choose(id);
    }

    /// The lines to show: what one typed, or words with the letters that differ, about `long` characters each.
    fn texts(&mut self, answer: &Answer, cx: &PlaceCx<'_>, long: usize) -> Vec<String> {
        if !self.typed.trim().is_empty() {
            return packed(self.typed.split_whitespace().map(str::to_string), long);
        }
        let list = self.words.choice().to_string();
        if let Some(c) = self.chosen.as_ref().filter(|c| c.serial == answer.serial && c.list == list && c.long == long) {
            return c.texts.clone();
        }
        let order = &cx.view.doc.order;
        let code = |name: &str| order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
        let mut characters: Vec<char> = Vec::new();
        for letter in answer.found.letters.iter().filter(|l| l.here && l.there.is_some()) {
            // An alternate has no character: its plain letter leads to words it can stand in.
            let own = code(&letter.name).or_else(|| code(&order.entry(&letter.name)?.base));
            if let Some(c) = own.filter(|c| !characters.contains(c)) {
                characters.push(c);
                if characters.len() >= LETTERS {
                    break;
                }
            }
        }
        let mut words: Vec<String> = Vec::new();
        for c in characters {
            for word in self.words.holding(cx, &c.to_string()).iter().take(EACH) {
                if !words.contains(word) {
                    words.push(word.clone());
                }
            }
        }
        let texts = packed(words.into_iter(), long);
        self.chosen = Some(Chosen { serial: answer.serial, list, long, texts: texts.clone() });
        texts
    }
}

/// `words` in lines of about `long` characters.
fn packed(words: impl Iterator<Item = String>, long: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut count = 0;
    for word in words {
        let more = word.chars().count();
        if let Some(line) = lines.last_mut().filter(|_| count + 1 + more <= long) {
            line.push(' ');
            line.push_str(&word);
            count += 1 + more;
            continue;
        }
        if lines.len() >= LINES {
            break;
        }
        lines.push(word);
        count = more;
    }
    lines
}

/// Where the engine shapes a line for a weight.
fn place_of(weight: &Weight) -> Place {
    match &weight.drawn {
        Some(master) => Place::Master(master.clone()),
        None => Place::Location(weight.location.clone()),
    }
}

/// Shapes the lines with both fonts.
fn shaped(session: &mut Session, asked: &Asked, then: &Arc<Font>) -> Result<Vec<Both>, String> {
    let ask = |place: &Place| LinesAsk::new(asked.texts.iter().map(|t| LineText::Text(t.clone())).collect(), place.clone());
    let now = lines(session, &ask(&asked.here)).map_err(|e| e.to_string())?;
    let mut other = Session::new();
    other.add_document(Font::clone(then), None).map_err(|e| e.to_string())?;
    let then = lines(&mut other, &ask(&asked.there)).map_err(|e| e.to_string())?;
    Ok(then.lines.into_iter().zip(now.lines).collect())
}

impl Compare {
    pub(super) fn text_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, room: Rect, words: &CompareWords) {
        let look = Look::of(ui);
        let way = self.way_now();
        let (then_name, now_name) = self.sides(words);
        let Some(answer) = &self.answer else { return };
        // The text and the word list.
        let bar = Rect::from_min_max(pos2(room.left() + gap::XL, room.top()), pos2(room.right() - gap::XL, room.top() + size::control()));
        kit::part(ui, bar, "compare.type", Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let wide = (ui.available_width() - PICKER - gap::S).clamp(80.0, 360.0);
            let rect = ui.allocate_space(vec2(wide, size::control())).1;
            let id = cx.slot.with(("compare", "text"));
            let _ = kit::find(ui, rect, id, words.type_here.as_str(), &mut self.text.typed, false);
            if self.text.typed.chars().count() > TYPED {
                self.text.typed = self.text.typed.chars().take(TYPED).collect();
            }
            if self.text.typed.trim().is_empty() {
                self.text.words.picker(ui, cx);
            }
        });
        let room = Rect::from_min_max(pos2(room.left(), room.top() + TOP), room.max);
        let Some(weight) = cx.view.weight().cloned() else { return };
        let Some(other) = answer.other.weight(&weight, &answer.found.masters) else {
            let text = words.no_weight.fill(&[("weight", weight.name.as_str())]);
            say(ui, room.center(), Align2::CENTER_CENTER, &text, font(size::TITLE), look.quiet);
            return;
        };
        let points = self.size * PART;
        let wide = room.width() - 2.0 * gap::XL;
        let long = ((wide / (points * 0.5).max(1.0)) as usize).clamp(SHORT, LONG);
        let texts = self.text.texts(answer, cx, long);
        if texts.is_empty() {
            say(ui, room.center(), Align2::CENTER_CENTER, words.no_words.as_str(), font(size::TITLE), look.quiet);
            return;
        }
        let asked = Asked { of: (answer.serial, cx.view.doc.revision), texts, here: place_of(&weight), there: place_of(&other) };
        let (job, then) = (asked.clone(), Arc::clone(&answer.other.doc.font));
        self.text.made.keep(cx, ui.ctx(), &asked, "compare a text", move |session: &mut Session, _: &Desk| shaped(session, &job, &then));
        let made = match self.text.made.last() {
            Some(Ok(made)) => made,
            Some(Err(why)) => {
                say(ui, room.center(), Align2::CENTER_CENTER, why, font(size::TEXT), look.quiet);
                return;
            }
            None => {
                if let Some(why) = self.text.made.failure() {
                    say(ui, room.center(), Align2::CENTER_CENTER, why, font(size::TEXT), look.quiet);
                }
                return;
            }
        };
        let em = cx.view.em() as f32;
        let row = points * HEIGHT;
        let rows = if way == Way::Beside { 2.0 } else { 1.0 };
        let step = row * rows + if way == Way::Beside { gap::L } else { 0.0 };
        kit::part(ui, room, "compare.lines", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("lines").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                let origin = ui.max_rect().min;
                ui.set_height(made.len() as f32 * step + gap::XL);
                let first = (seen.top() / step.max(1.0)).floor().max(0.0) as usize;
                let count = (seen.height() / step.max(1.0)).ceil() as usize + 1;
                for (i, (then, now)) in made.iter().enumerate().skip(first).take(count) {
                    let y = origin.y + i as f32 * step + points * BASE;
                    // Both at one size, so that a wider one is seen to be wider.
                    let whole = then.length.max(now.length).max(1.0) as f32;
                    let scale = (points / em).min((wide / whole).max(points / em * LEAST));
                    let start = |line: &StringLine| {
                        // A text that reads from right to left begins at the right.
                        if line.rtl { origin.x + gap::XL + wide - line.length as f32 * scale } else { origin.x + gap::XL }
                    };
                    let theirs = |ui: &Ui, y: f32, colour| {
                        let letter = |name: &str| answer.other.letter(&other, name);
                        draw(ui, cx, then, pos2(start(then), y), scale, colour, letter);
                    };
                    let ours = |ui: &Ui, y: f32, colour| draw(ui, cx, now, pos2(start(now), y), scale, colour, |name| cx.view.get(name));
                    match way {
                        Way::Over => {
                            theirs(ui, y, look.bad);
                            ours(ui, y, look.ink);
                        }
                        Way::Then => theirs(ui, y, look.ink),
                        Way::Now => ours(ui, y, look.ink),
                        Way::Beside => {
                            theirs(ui, y, look.ink);
                            ours(ui, y + row, look.ink);
                            for (name, y) in [(then_name, y), (now_name, y + row)] {
                                say(ui, pos2(origin.x + gap::S, y - points * 0.85), Align2::LEFT_CENTER, name, font(size::CAPTION), look.quiet);
                            }
                        }
                    }
                }
            });
        });
    }
}

/// Draws a shaped line with its start on the baseline at `at`. A character the font lacks shows pale in the window's own
/// type.
fn draw(ui: &Ui, cx: &PlaceCx<'_>, line: &StringLine, at: Pos2, scale: f32, colour: egui::Color32, letter: impl Fn(&str) -> Rc<Drawn>) {
    for glyph in &line.glyphs {
        let spot = pos2(at.x + glyph.x as f32 * scale, at.y - glyph.y as f32 * scale);
        match &glyph.shown {
            Shown::Glyph(name) => cx.ink.letter(ui.painter(), &letter(name), spot, scale, colour),
            Shown::Missing(c) => {
                let points = (cx.view.em() as f32 * scale * 0.8).clamp(8.0, 200.0);
                say(ui, spot, Align2::LEFT_BOTTOM, &c.to_string(), font(points), Look::of(ui).pale);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::packed;

    #[test]
    fn words_fill_lines_and_a_long_one_stands_alone() {
        let words = ["one", "two", "threefour", "five"].map(str::to_string);
        assert_eq!(packed(words.into_iter(), 8), ["one two", "threefour", "five"]);
        assert!(packed(std::iter::empty(), 8).is_empty());
    }
}
