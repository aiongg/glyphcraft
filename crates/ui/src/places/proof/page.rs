//! The page on the paper: its paragraphs, their sizes, and where each line stands.

use std::rc::Rc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Id, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_textlayout::WidthCache;
use glyphcraft_textlayout::preview::{FALLBACK_RAISE, Source};
use glyphcraft_textlayout::shaping::FeatureSetting;
use serde_json::json;

use super::lacking::{self, Lacking};
use super::set::{self, Letter, Room, SetLine, Setting, sooner};
use super::{Page, Proof, ProofWords, colors, styles, texts};
use crate::places::kit::{lay_line, number, say};
use crate::places::shared::ink::Ink;
use crate::places::shared::pan;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, size};
use crate::places::{PlaceCx, Seen};

/// The sizes of a page's paragraphs, in points per em: the headline, the first lines, the text, the small text.
const HEAD: f32 = 88.0;
const LEAD: f32 = 40.0;
pub const TEXT: f32 = 23.0;
const SMALL: f32 = 14.0;
/// The headline where every weight stands below the other, and the letters shown in words.
const HEAD_EACH: f32 = 48.0;
const LETTER: f32 = 32.0;
/// The sizes of one line shown in many.
const MANY: [f32; 9] = [80.0, 64.0, 50.0, 38.0, 28.0, 22.0, 18.0, 15.0, 12.0];
/// Most characters of a headline and of the lines under it; longer ones are text.
const HEAD_MOST: usize = 120;
const LEAD_MOST: usize = 260;
/// Most characters on either side of a letter that open with it.
const NEAR: usize = 24;
/// Most paragraphs of a page.
const MAX_BLOCKS: usize = 400;

/// The width of a page's text, the least margin beside it, and the room above it.
const WIDE: f32 = 860.0;
const MARGIN: f32 = 56.0;
const TOP: f32 = 36.0;
const FOOT: f32 = 60.0;
/// The room of a weight's name over its paragraphs, and between two weights.
const TITLE: f32 = 26.0;
const BETWEEN: f32 = 28.0;
/// The gap after a paragraph, in ems of its size.
const AFTER: f32 = 0.7;
/// Where the first baseline of a paragraph lies, and how far a line reaches over and under its baseline.
const FIRST: f32 = 0.95;
const OVER: f32 = 0.85;
const UNDER: f32 = 0.3;
/// The height of a line of what there is to say over the page.
const NOTICE: f32 = 32.0;
/// The largest letters drawn in place of ones the font lacks, in points.
const STAND_IN: f32 = 120.0;

/// A paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    /// Points per em.
    pub size: f32,
    pub wraps: bool,
    /// What stands beside it.
    pub note: String,
}

impl Block {
    fn of(text: impl Into<String>, size: f32) -> Block {
        Block { text: text.into(), size, wraps: true, note: String::new() }
    }

    /// Points from one baseline to the next.
    fn line(&self) -> f32 {
        let ratio = if self.size > 60.0 {
            1.08
        } else if self.size > 30.0 {
            1.25
        } else {
            1.42
        };
        self.size * ratio
    }
}

/// The paragraphs of `text`: an empty line begins a new one. The first is the headline, the second larger than the text
/// when more follows, the last small when there are four or more. A long first paragraph makes the whole page text.
pub fn blocks(text: &str) -> Vec<Block> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let parts: Vec<&str> = text.split("\n\n").map(|p| p.trim_matches('\n')).filter(|p| !p.trim().is_empty()).take(MAX_BLOCKS).collect();
    let count = parts.len();
    let short = |i: usize, most: usize| parts.get(i).is_some_and(|p| p.chars().count() <= most);
    let head = short(0, HEAD_MOST);
    let of = |(i, part): (usize, &&str)| {
        let size = match i {
            0 if head => HEAD,
            1 if head && count >= 3 && short(1, LEAD_MOST) => LEAD,
            i if head && count >= 4 && i + 1 == count => SMALL,
            _ => TEXT,
        };
        Block::of(*part, size)
    };
    parts.iter().enumerate().map(of).collect()
}

/// One line in many sizes.
fn many(text: &str) -> Vec<Block> {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    if line.is_empty() {
        return Vec::new();
    }
    MANY.iter().map(|s| Block { text: line.to_string(), size: *s, wraps: false, note: String::new() }).collect()
}

/// The headline and one paragraph: what is shown of a page in every weight.
fn short(page: &[Block]) -> Vec<Block> {
    let head = page.first().map(|b| Block { size: b.size.min(HEAD_EACH), ..b.clone() });
    let text = page.iter().skip(1).find(|b| b.size <= TEXT).cloned();
    head.into_iter().chain(text).collect()
}

/// A paragraph on the paper.
pub struct Piece {
    pub setting: usize,
    pub size: f32,
    line: f32,
    /// The top edge of its first line, from the top of the page.
    top: f32,
    pub lines: Vec<SetLine>,
    note: String,
    /// The weight's name above it.
    title: Option<String>,
}

impl Piece {
    fn baseline(&self, line: usize) -> f32 {
        self.top + FIRST * self.size + line as f32 * self.line
    }

    /// The lines that show between `from` and `to`.
    fn seen(&self, from: f32, to: f32) -> std::ops::Range<usize> {
        if self.top > to || self.top + self.lines.len() as f32 * self.line + self.size < from {
            return 0..0;
        }
        let at = |y: f32| ((y - self.top - FIRST * self.size) / self.line.max(1.0)).max(0.0);
        let first = at(from - UNDER * self.size).floor() as usize;
        let last = at(to + OVER * self.size).ceil() as usize;
        first.min(self.lines.len())..last.saturating_add(1).min(self.lines.len())
    }
}

/// What a page was set from.
pub struct Key {
    pub doc: (u64, u64),
    pub blocks: Rc<Vec<Block>>,
    pub settings: Vec<Setting>,
    /// Whether each weight has its name above it.
    pub named: bool,
    pub width: f32,
    pub zoom: f32,
    pub features: Vec<(String, bool)>,
    /// How many styles of the font do not show.
    pub left_out: usize,
}

impl Key {
    fn same(&self, other: &Key) -> bool {
        self.settings.len() == other.settings.len()
            && self.settings.iter().zip(&other.settings).all(|(a, b)| a.same(b))
            && self.left_out == other.left_out
            && self.same_text(other)
    }

    /// Whether a paragraph stands as in `other` where its setting is the same.
    fn same_text(&self, other: &Key) -> bool {
        self.doc == other.doc
            && (Rc::ptr_eq(&self.blocks, &other.blocks) || self.blocks == other.blocks)
            && self.named == other.named
            && self.width == other.width
            && self.zoom == other.zoom
            && self.features == other.features
    }
}

/// A page, set.
pub struct Sheet {
    pub key: Key,
    pub pieces: Vec<Piece>,
    height: f32,
}

impl Sheet {
    /// Sets the page. The settings that are as in `old` keep their lines: the preview fonts come one after the other, and
    /// each changes only the styles that are made of it.
    fn make(view: &View, key: Key, old: Option<Sheet>) -> Sheet {
        let mut before: Vec<Vec<Vec<SetLine>>> = Vec::new();
        if let Some(old) = old.filter(|old| old.key.same_text(&key)) {
            before.resize_with(old.key.settings.len(), Vec::new);
            for piece in old.pieces {
                if let Some(of) = before.get_mut(piece.setting) {
                    of.push(piece.lines);
                }
            }
            for (i, of) in before.iter_mut().enumerate() {
                if !old.key.settings.get(i).zip(key.settings.get(i)).is_some_and(|(a, b)| a.same(b)) {
                    of.clear();
                }
            }
        }
        let features: Vec<FeatureSetting> = settings_of(&key.features);
        let em = view.em() as f32;
        let mut pieces = Vec::new();
        let mut top = TOP;
        for (i, setting) in key.settings.iter().enumerate() {
            let cache = WidthCache::new();
            let mut title = Some(setting.weight.name.clone()).filter(|_| key.named);
            let mut kept = before.get_mut(i).map(std::mem::take).unwrap_or_default().into_iter();
            for block in key.blocks.iter() {
                let size = block.size * key.zoom;
                let room = Room { width: f64::from(key.width * em / size.max(1.0)), wraps: block.wraps };
                let lines = kept.next().unwrap_or_else(|| set::set(view, setting, &cache, &block.text, room, &features));
                if title.is_some() {
                    top += TITLE;
                }
                let line = block.line() * key.zoom;
                let height = lines.len() as f32 * line + AFTER * size;
                pieces.push(Piece { setting: i, size, line, top, lines, note: block.note.clone(), title: title.take() });
                top += height;
            }
            if key.named {
                top += BETWEEN;
            }
        }
        Sheet { key, pieces, height: top + FOOT }
    }

    /// The word the letter at `at` stands in, and its place there.
    fn word_at(&self, at: Mark) -> Option<(String, usize)> {
        let letter = self.pieces.get(at.piece)?.lines.get(at.line)?.letters.get(at.letter)?;
        // Every weight has all the paragraphs.
        let block = self.key.blocks.get(at.piece.checked_rem(self.key.blocks.len())?)?;
        word_around(&block.text, letter.item)
    }
}

/// The word around the character `at` of `text`, with a slash as Edit's texts write it, and the place of the character in it.
/// A script without spaces gives what stands near.
pub fn word_around(text: &str, at: usize) -> Option<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let within = |i: &usize| chars.get(*i).is_some_and(|c| !c.is_whitespace());
    if !within(&at) {
        return None;
    }
    let start = (0..at).rev().take(NEAR).take_while(within).last().unwrap_or(at);
    let end = (at..chars.len()).take(NEAR).take_while(within).last().unwrap_or(at);
    let mut word = String::new();
    for c in chars.get(start..=end)? {
        word.push(*c);
        if *c == '/' {
            word.push(' ');
        }
    }
    Some((word, at - start))
}

/// The switches as the shaper takes them.
pub fn settings_of(features: &[(String, bool)]) -> Vec<FeatureSetting> {
    features.iter().filter_map(|(t, on)| glyphcraft_textlayout::tag(t).map(|t| FeatureSetting::global(t, *on))).collect()
}

/// A letter one pressed: its paragraph and the character it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    piece: usize,
    line: usize,
    letter: usize,
}

/// The colours of the paper: the window's, or its letters and ground exchanged.
#[derive(Clone, Copy)]
struct Paper {
    ground: Color32,
    ink: Color32,
    note: Color32,
}

impl Paper {
    fn of(look: &Look, turned: bool) -> Paper {
        if turned {
            Paper { ground: look.ink, ink: look.paper, note: look.pale }
        } else {
            Paper { ground: look.paper, ink: look.ink, note: look.quiet }
        }
    }
}

impl Proof {
    /// The paragraphs of the page that shows.
    pub(super) fn blocks(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Block>> {
        let text = self.text(cx);
        let words = self.words.drawn(cx);
        if let Some(made) = &self.made
            && made.page == self.page
            && made.text == text
            && Rc::ptr_eq(&made.words, &words)
        {
            return Rc::clone(&made.blocks);
        }
        let blocks = Rc::new(match self.page {
            Page::Letters => {
                let one = |(letter, line): (String, String)| Block { text: line, size: LETTER, wraps: false, note: letter };
                texts::letters(cx, &mut self.words).into_iter().map(one).collect()
            }
            Page::Sizes => many(&text),
            _ => blocks(&text),
        });
        self.made = Some(super::Made { page: self.page, text, words, blocks: Rc::clone(&blocks) });
        blocks
    }

    /// Whether every weight shows, of every width the font has: the page of letters is one of the held weight.
    pub(super) fn shows_all(&self, cx: &PlaceCx<'_>) -> bool {
        self.every && self.page != Page::Letters && cx.view.doc.facts.weights
    }

    /// Sets the page again if something it is made of changed.
    fn set(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, width: f32) {
        let all = self.shows_all(cx);
        let (settings, left_out): (Vec<Setting>, usize) = if all {
            let doc = Rc::clone(&cx.view.doc);
            let styles = self.styles.of(&doc, || cx.old_window().session.designspace().ok());
            (styles.list.iter().map(|style| self.shapers.at(cx, style)).collect(), styles.left_out)
        } else {
            let weight = cx.focus.weight;
            (vec![self.shapers.of(cx, weight)], 0)
        };
        if let Some(wake) = settings.iter().fold(None, |a, s| sooner(a, s.wake)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        let mut blocks = self.blocks(cx);
        if all {
            blocks = Rc::new(short(&blocks));
        }
        let features = self.features.iter().map(|(t, on)| (t.clone(), *on)).collect();
        let doc = (cx.view.doc.id, cx.view.doc.revision);
        let key = Key { doc, blocks, settings, named: all, width, zoom: self.zoom, features, left_out };
        if !self.sheet.as_ref().is_some_and(|sheet| sheet.key.same(&key)) {
            let old = self.sheet.take();
            self.sheet = Some(Sheet::make(&cx.view, key, old));
        }
    }

    pub(super) fn paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        let look = Look::of(ui);
        let paper = Paper::of(look, self.turned);
        let room = ui.max_rect();
        ui.painter().rect_filled(room, 0.0, paper.ground);
        let width = (room.width() - 2.0 * MARGIN).clamp(80.0, WIDE);
        self.set(ui, cx, width);
        self.colors.begin(paper.ink, look.dark != self.turned, cx);
        let Some(sheet) = &self.sheet else { return };
        if sheet.pieces.is_empty() {
            let hint = if self.page == Page::Own { words.empty.as_str() } else { words.nothing.as_str() };
            say(ui, room.center(), Align2::CENTER_CENTER, hint, font(size::TITLE), paper.note);
            return;
        }
        let left = room.center().x - width / 2.0;
        let pointer = canvas.hover_pos();
        let mut under = None;
        let mut lacking = Lacking::default();
        let slot = cx.slot;
        let ink = cx.ink;
        egui::ScrollArea::vertical().id_salt(("proof", self.page.id())).auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            pan::pages(ui, cx);
            let top = ui.max_rect().top();
            ui.set_height(sheet.height);
            for (p, piece) in sheet.pieces.iter().enumerate() {
                let Some(setting) = sheet.key.settings.get(piece.setting) else { continue };
                let shows = piece.seen(seen.top(), seen.bottom());
                self.colors.find(piece.lines.get(shows.clone()).unwrap_or_default(), &setting.weight, cx);
                let (view, weight) = (&cx.view, &setting.weight);
                let scale = piece.size / view.em() as f32;
                if let Some(title) = &piece.title {
                    say(ui, pos2(left, top + piece.top - TITLE / 2.0), Align2::LEFT_CENTER, title, bold(size::TEXT), paper.note);
                }
                for l in shows {
                    let Some(line) = piece.lines.get(l) else { continue };
                    let y = top + piece.baseline(l);
                    let (from, to) = line.span();
                    let area = Rect::from_min_max(
                        pos2(left + from as f32 * scale, y - OVER * piece.size),
                        pos2((left + to as f32 * scale).min(room.right()), y + UNDER * piece.size),
                    );
                    if area.is_positive() {
                        // Hover only: a press goes on to the paper.
                        let response = ui.interact(area, slot.with(("proof line", p, l)), Sense::hover());
                        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.text.as_str()));
                    }
                    if l == 0 {
                        // One line in many sizes has the size beside it.
                        let sizes = self.page == Page::Sizes && !sheet.key.named;
                        let note = if sizes { number(f64::from(piece.size.round())) } else { piece.note.clone() };
                        say(ui, pos2(left - 14.0, y + UNDER * font(size::SMALL).size), Align2::RIGHT_BOTTOM, &note, font(size::SMALL), paper.note);
                    }
                    for (i, letter) in line.letters.iter().enumerate() {
                        let x = left + letter.x as f32 * scale;
                        let wide = letter.advance as f32 * scale;
                        let at = Mark { piece: p, line: l, letter: i };
                        if pointer.is_some_and(|q| area.y_range().contains(q.y) && q.x >= x && q.x < x + wide)
                            && let Source::Glyph(name) = &letter.source
                        {
                            under = Some((at, piece.setting, name.clone()));
                        }
                        let held = self.mark == Some(at) || under.as_ref().is_some_and(|(u, ..)| *u == at);
                        let Some(art) = self.colors.of(letter, weight) else {
                            if let Source::Glyph(name) = &letter.source {
                                let drawn = view.letter_at(weight, name);
                                if let Some(why) = &drawn.lacks {
                                    lacking.add(&view.doc, name, why, &weight.name);
                                    let y = y - letter.y as f32 * scale;
                                    lacking::sign(ui.painter(), (x, y), wide, piece.size, if held { look.hold } else { look.warn });
                                    continue;
                                }
                            }
                            draw(ui, (view, weight), ink, letter, (x, y), scale, (if held { look.hold } else { paper.ink }, paper.note));
                            continue;
                        };
                        let y = y - letter.y as f32 * scale;
                        colors::draw(ui.painter(), art, (x, y), scale, paper.ink);
                        // A letter in color keeps it while it is held, with a line around.
                        if held && let Source::Glyph(name) = &letter.source {
                            ink.outline(ui.painter(), &view.letter_at(weight, name), pos2(x, y), scale, Stroke::new(1.5, look.hold));
                        }
                    }
                }
            }
            if sheet.key.left_out > 0 {
                let more = words.styles_more.as_str().replace("{count}", &sheet.key.left_out.to_string());
                say(ui, pos2(left, top + sheet.height - FOOT), Align2::LEFT_CENTER, &more, font(size::TEXT), paper.note);
            }
        });
        let error = sheet.key.settings.iter().find_map(|s| s.error.as_ref()).and_then(|error| error.lines().next());
        for (i, line) in error.map(str::to_string).into_iter().chain(lacking.says(&words)).enumerate() {
            // The page scrolls under it, and its bar beside it.
            let rect = Rect::from_min_size(room.left_top() + vec2(0.0, i as f32 * NOTICE), vec2(room.width() - 16.0, NOTICE));
            ui.painter().rect_filled(rect, 0.0, paper.ground);
            lay_line(ui, rect.left_center() + vec2(16.0, 0.0), &line, font(size::SMALL), look.warn, rect.width() - 16.0);
            let response = ui.interact(rect, slot.with(("proof notice", i)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.as_str()));
            response.on_hover_text(line.as_str());
        }
        let Some((mark, setting, name)) = under else { return };
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if canvas.clicked_by(egui::PointerButton::Primary) {
            let features = sheet.key.features.iter().map(|(tag, on)| if *on { tag.clone() } else { format!("-{tag}") }).collect();
            let style = sheet.key.settings.get(setting).map(|setting| &setting.weight);
            let row = style.and_then(|style| styles::in_row(&cx.view.doc, style));
            // The row of weights goes to a style of another width.
            let place = style.filter(|_| row.is_none()).map(|style| style.location.clone());
            let seen = Seen { word: sheet.word_at(mark), features, tool: self.to.tool(), place, ..Seen::letter(&name) };
            self.mark = Some(mark);
            if let Some(row) = row {
                cx.hold_weight(row);
            }
            cx.open_in_edit(seen);
        }
    }

    /// The page as the Print dialog takes it, and whether all of it fits there.
    pub(super) fn runs(&mut self, cx: &PlaceCx<'_>) -> (Vec<serde_json::Value>, bool) {
        /// What the dialog takes, with room to spare.
        const MAX_BYTES: usize = 15_000;
        const MAX_PARAGRAPHS: usize = 120;
        /// A page of paper is about half as wide as the page on the screen.
        const PART: f32 = 0.5;
        let blocks = self.blocks(cx);
        let features: Vec<String> = self.features.iter().map(|(t, on)| if *on { t.clone() } else { format!("-{t}") }).collect();
        let points = |size: f32| f64::from((size * self.zoom * PART).clamp(4.0, 400.0));
        let space = cx.view.doc.letter(' ').is_some();
        let (mut runs, mut bytes, mut whole) = (Vec::new(), 0usize, true);
        for (i, block) in blocks.iter().enumerate() {
            bytes = bytes.saturating_add(block.text.len() + 4);
            if i >= MAX_PARAGRAPHS || bytes > MAX_BYTES {
                whole = false;
                break;
            }
            // Runs follow each other in a line: each ends its own, and a small empty line makes the gap.
            runs.push(json!({ "text": format!("{}\n", block.text), "size": points(block.size), "features": features }));
            if space {
                runs.push(json!({ "text": " \n", "size": points(block.size * AFTER) }));
            }
        }
        (runs, whole)
    }
}

/// Draws a letter with its origin at `(x, y)`; one the font lacks in the window's own face.
fn draw(ui: &Ui, (view, weight): (&View, &Weight), ink: &Ink, letter: &Letter, (x, y): (f32, f32), scale: f32, (colour, pale): (Color32, Color32)) {
    match &letter.source {
        Source::Glyph(name) => ink.letter(ui.painter(), &view.letter_at(weight, name), pos2(x, y - letter.y as f32 * scale), scale, colour),
        Source::Fallback(c) => {
            let em = view.em() as f32 * scale;
            let at = pos2(x + letter.advance as f32 * scale / 2.0, y - FALLBACK_RAISE as f32 * em);
            say(ui, at, Align2::CENTER_CENTER, &c.to_string(), font((em * 0.8).clamp(4.0, STAND_IN)), pale);
        }
    }
}

/// The id of the field a page's text is typed in.
pub fn field(slot: Id, page: Page) -> Id {
    slot.with(("proof text", page.id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_becomes_a_page_with_a_headline_text_and_small_text() {
        let sizes = |t: &str| blocks(t).iter().map(|b| b.size).collect::<Vec<_>>();
        assert_eq!(sizes("Head\ntwo lines\n\nLead\n\nText\n\n\n\nSmall"), [HEAD, LEAD, TEXT, SMALL]);
        assert_eq!(sizes("Head\r\n\r\nLead\r\n\r\nText"), [HEAD, LEAD, TEXT]);
        assert_eq!(sizes("Head\n\nText"), [HEAD, TEXT]);
        assert_eq!(sizes(&format!("{}\n\nb\n\nc\n\nd", "long ".repeat(30))), [TEXT; 4], "a long first paragraph is no headline");
        assert!(blocks(" \n\n\n").is_empty());
    }
}
