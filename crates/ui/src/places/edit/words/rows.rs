//! Texts under each other, one line each, drawn in the font: joined letters, marks and both directions as on the canvas.
//!
//! Only the rows in view are looked at. The lines they lack are asked for together and kept until the font or the weight
//! changes.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk};
use glyphcraft_model::Font;
use glyphcraft_textlayout::Item;
use glyphcraft_textlayout::strings::{Shown, StringGlyph, StringLine};

use super::super::texts::spell;
use crate::places::PlaceCx;
use crate::places::kit::panel::IconButton;
use crate::places::kit::text::say_on;
use crate::places::kit::{Icon, Way, press_on};
use crate::places::shared::cell;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Flow;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::{Look, font, part, size};
use crate::shell::line_work::LinesNow;

/// The height of a row, and the size of its letters in points per em.
const ROW: f32 = 34.0;
const LETTERS: f32 = 21.0;
/// How far the baseline lies under the middle of a row, in ems.
const BASE: f32 = 0.35;
/// Most letters of a text a row looks at; the widest panel shows fewer.
const LOOKED_AT: usize = 80;
/// Most lines kept.
const KEPT: usize = 512;
/// The room of a character the font lacks, in ems.
const MISSING: f64 = 0.5;

/// The height of a row.
pub fn height() -> f32 {
    size::row(ROW)
}

/// How the rows of a list look.
#[derive(Clone, Copy, Default)]
pub struct Dress<'a> {
    /// The held letter: it stands for a placeholder.
    pub held: Option<&'a Item>,
    /// The held letter has the accent.
    pub marked: bool,
    /// The text that is on the canvas now.
    pub on: Option<&'a str>,
    /// The name of the button at the end of the row under the pointer.
    pub add: &'a str,
}

/// What the lines were made for.
struct Of {
    font: Arc<Font>,
    /// The files the feature code includes.
    includes: u64,
    weight: WeightKey,
}

/// A row in view: its place in the list, its items as [`spell`] writes them, and the items.
type Seen = (usize, String, Vec<Item>);

/// The kept lines, by what stands in them.
#[derive(Default)]
pub struct Lines {
    of: Option<Of>,
    kept: HashMap<String, Rc<StringLine>>,
    /// Those that stand in while a font is built, as the last one shaped them.
    before: HashMap<String, Rc<StringLine>>,
}

impl Lines {
    /// Shows `texts`, a row for each, over the width of `ui`. `id` differs for each list. Returns the row that was pressed.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, id: usize, texts: &[String], dress: Dress<'_>) -> Option<usize> {
        let look = Look::of(ui);
        let high = height();
        let room = ui.allocate_space(vec2(ui.available_width(), high * texts.len() as f32)).1;
        let clip = ui.clip_rect();
        let first = ((clip.top() - room.top()) / high).floor().max(0.0) as usize;
        let end = (((clip.bottom() - room.top()) / high).ceil().max(0.0) as usize).min(texts.len());
        if first >= end {
            return None;
        }
        let doc = Rc::clone(&cx.view.doc);
        let seen = |(at, text): (usize, &String)| -> Seen {
            let items = short(&doc, text, dress.held);
            (at, spell(&items), items)
        };
        let seen: Vec<Seen> = texts.iter().enumerate().skip(first).take(end - first).map(seen).collect();
        self.shape(cx, &seen);
        let scale = LETTERS / cx.view.em() as f32;
        let data = cx.old_window().session.glyph_data().ok();
        let mut pressed = None;
        for (at, spelled, items) in &seen {
            let area = Rect::from_min_size(pos2(room.left(), room.top() + high * *at as f32), vec2(room.width(), high));
            let row = area.shrink2(vec2(part::SIDE, 0.0));
            let on = dress.on.is_some_and(|on| texts.get(*at).is_some_and(|text| text == on));
            let response = press_on(ui, area, ui.scope_id().with(("text", id, *at)), spelled.trim_end(), true, on);
            let over = response.contains_pointer();
            if on || over {
                ui.painter().rect_filled(area, 0.0, if on { look.soft } else { look.hover });
            }
            crate::places::kit::controls::focus_ring(ui, &response, area, look);
            let line = self.kept.get(spelled).or_else(|| self.before.get(spelled)).cloned().unwrap_or_else(|| Rc::new(plain(&cx.view, items)));
            // A text stands where its script begins, whatever the language of the window.
            let left = if line.rtl { row.right() - line.length as f32 * scale } else { row.left() };
            let base = row.center().y + LETTERS * BASE;
            let painter = ui.painter().with_clip_rect(clip.intersect(area));
            for glyph in &line.glyphs {
                let origin = pos2(left + glyph.x as f32 * scale, base - glyph.y as f32 * scale);
                match &glyph.shown {
                    Shown::Glyph(name) => {
                        let held = dress.marked && dress.held.is_some() && dress.held == items.get(glyph.item);
                        if cell::stands(&cx.view, name) {
                            let (letter, instead) = cx.view.shown(name);
                            let colour = if instead.is_some() { look.pale } else { look.ink };
                            cx.ink.letter(&painter, &letter, origin, scale, if held { look.hold } else { colour });
                        } else {
                            let across = origin.x..=origin.x + glyph.advance as f32 * scale;
                            let at = cell::Cell { room: Rect::from_x_y_ranges(across, row.y_range()), base: origin.y, scale };
                            cell::letter(&painter, look, &cx.view, cx.ink, name, at, look.ink);
                        }
                    }
                    Shown::Missing(c) => {
                        // A line with glyphs given by name does not say which character it lacks.
                        let c = match items.get(glyph.item) {
                            Some(Item::Missing(c)) => *c,
                            _ => *c,
                        };
                        let Some(sign) = cell::sign_of(&cx.view.doc, data.as_deref(), c) else { continue };
                        let wide = glyph.advance as f32 * scale;
                        let middle = pos2(origin.x + wide / 2.0, base);
                        if cell::is_number(&sign) {
                            // A number has no room here: a box says that there is something.
                            let high = LETTERS * 0.5;
                            let room = Rect::from_min_max(pos2(middle.x - wide * 0.3, base - high), pos2(middle.x + wide * 0.3, base));
                            painter.rect_stroke(room, 0.0, Stroke::new(1.0, look.pale), StrokeKind::Inside);
                        } else {
                            say_on(&painter, middle, Align2::CENTER_BOTTOM, &sign, font(LETTERS * 0.8), look.pale);
                        }
                    }
                }
            }
            let mut added = false;
            if over {
                let side = part::slot();
                let end = Rect::from_center_size(pos2(area.right() - part::S - side / 2.0, area.center().y), vec2(side, side));
                // Away from where the text begins.
                let end = if line.rtl { Way::of(area).rect(end) } else { end };
                ui.painter().rect_filled(end, 0.0, if on { look.soft } else { look.hover });
                added = ui.push_id(("add text", id, *at), |ui| IconButton::new(Icon::LineAdd, dress.add).show(ui, end).clicked()).inner;
            }
            if added || response.clicked() {
                pressed = Some(*at);
            }
        }
        pressed
    }

    /// Asks for the lines of `seen` that are not there, all at once. While a font is built for them they stand as the last
    /// one shaped them, and the next pass asks again.
    fn shape(&mut self, cx: &mut PlaceCx<'_>, seen: &[Seen]) {
        let doc = Rc::clone(&cx.view.doc);
        let weight = cx.view.key();
        let same = |of: &Of| Arc::ptr_eq(&of.font, &doc.font) && of.includes == doc.includes && of.weight == weight;
        if !self.of.as_ref().is_some_and(same) || self.kept.len() > KEPT {
            self.kept.clear();
            self.of = Some(Of { font: Arc::clone(&doc.font), includes: doc.includes, weight });
        }
        self.before.clear();
        let new: Vec<&Seen> = seen.iter().filter(|(_, spelled, _)| !self.kept.contains_key(spelled)).collect();
        let Some(at) = cx.view.weight().cloned().filter(|_| !new.is_empty()) else { return };
        let place = at.drawn.clone().map_or_else(|| Place::Location(at.location.clone()), Place::Master);
        let ask = LinesAsk::new(new.iter().map(|(_, _, items)| typed(items)).collect(), place);
        let lines = match cx.lines(&ask) {
            Ok(LinesNow::Ready(lines)) if lines.passing => {
                let lines = new.iter().zip(lines.lines).filter(|(_, line)| line.error.is_none());
                self.before = lines.map(|((_, spelled, _), line)| (spelled.clone(), Rc::new(line))).collect();
                return;
            }
            Ok(LinesNow::Ready(lines)) => lines.lines,
            Ok(LinesNow::Building) => {
                let lines = new.iter().zip(cx.lines_before(&ask));
                self.before = lines.filter_map(|((_, spelled, _), line)| Some((spelled.clone(), Rc::new(line?)))).collect();
                return;
            }
            Err(_) => Vec::new(),
        };
        let mut lines = lines.into_iter();
        for (_, spelled, items) in new {
            // The widths of a weight between two drawings come a pass later: a plain line of them is not kept.
            let line = lines.next().filter(|line| line.error.is_none());
            if let Some(line) = line.or_else(|| at.drawn.is_some().then(|| plain(&cx.view, items))) {
                self.kept.insert(spelled.clone(), Rc::new(line));
            }
        }
    }
}

/// `items` with the held letter for each placeholder; without a held letter those are left out.
pub fn filled(items: Vec<Item>, held: Option<&Item>) -> Vec<Item> {
    items.into_iter().filter_map(|item| if item == Item::Placeholder { held.cloned() } else { Some(item) }).collect()
}

/// The first letters of `text` on one line.
fn short(doc: &Doc, text: &str, held: Option<&Item>) -> Vec<Item> {
    let space = || super::typed(doc, ' ');
    let items = filled(doc.items(text, LOOKED_AT), held);
    items.into_iter().map(|item| if item == Item::LineBreak { space() } else { item }).collect()
}

/// A line as the engine takes it: by its characters, or by names when one of its letters was given by name.
fn typed(items: &[Item]) -> LineText {
    let char_of = |item: &Item| match item {
        Item::Glyph { typed, .. } => *typed,
        Item::Missing(c) => Some(*c),
        Item::Placeholder | Item::LineBreak => None,
    };
    if let Some(text) = items.iter().map(char_of).collect::<Option<String>>() {
        return LineText::Text(text);
    }
    let name = |item: &Item| match item {
        Item::Glyph { name, .. } => name.to_string(),
        Item::Missing(c) => c.to_string(),
        Item::Placeholder | Item::LineBreak => String::new(),
    };
    LineText::Glyphs(items.iter().map(name).collect())
}

/// The letters side by side, where no font for shaping is there yet.
fn plain(view: &View, items: &[Item]) -> StringLine {
    let flow = |item: &Item| match item {
        Item::Glyph { name, .. } => view.doc.order.flow(name),
        _ => Flow::Either,
    };
    let rtl = items.iter().map(flow).find(|flow| *flow != Flow::Either) == Some(Flow::ToLeft);
    let mut order: Vec<(usize, &Item)> = items.iter().enumerate().collect();
    if rtl {
        order.reverse();
    }
    let mut line = StringLine { rtl, ..StringLine::default() };
    for (at, item) in order {
        let (shown, advance) = match item {
            Item::Glyph { name, .. } if view.doc.font.glyph(name).is_some() => (Shown::Glyph(Arc::clone(name)), view.get(name).width),
            // The font may have the letter since it was typed.
            Item::Missing(c) => match view.doc.letter(*c) {
                Some(name) => (Shown::Glyph(Arc::clone(name)), view.get(name).width),
                None => (Shown::Missing(*c), view.em() * MISSING),
            },
            _ => (Shown::Missing(' '), view.em() * MISSING),
        };
        line.glyphs.push(StringGlyph { shown, item: at, x: line.length, y: 0.0, advance, on: None });
        line.length += advance;
    }
    line
}
