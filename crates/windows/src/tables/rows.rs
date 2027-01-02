//! Features and classes as rows: the name at the left and all of the glyphs beside it, on as many lines as they need. The
//! places are worked out once for an answer and a width; only what is seen is drawn, and its outlines are asked for a page
//! at a time where the answer came without them.

use std::collections::HashSet;
use std::rc::Rc;

use egui::{Align2, Color32, FontId, Rect, ScrollArea, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Look, Value, Way, gap, size, told, told_as};

use super::asked::Got;
use super::views::{Looked, color, items, lines, paint, text, width_of};

/// The height of a chip and the points of an em in it.
const CHIP: f32 = 50.0;
const CHIP_EM: f32 = 38.0;
/// Where the letters stand in a chip, and the least room over and under them.
const FOOT: f32 = 34.0;
const INSET: f32 = 3.0;
/// The room of the names of the features.
const NAMES: f32 = 150.0;
/// The room above and under what a row holds.
const AROUND: f32 = 6.0;
/// The room of the count of rules that no chip shows.
const SAID: f32 = 140.0;
/// From one color of a palette to the next.
const COLOR: f32 = 28.0;
/// How many outlines are asked for at once, and how many of these pages are kept.
const PAGE: usize = 600;
const PAGES: usize = 16;

/// A chip: where it stands in its row, counted from the left, and which picture of which file it shows.
struct Chip {
    at: Vec2,
    wide: f32,
    side: usize,
    nth: usize,
}

/// What stands after the chips of a file.
struct After {
    at: Vec2,
    side: usize,
    colors: Vec<Color32>,
    /// The right edge of the file's column.
    right: f32,
}

struct Row {
    top: f32,
    high: f32,
    chips: Vec<Chip>,
    after: Vec<After>,
}

#[derive(Default)]
pub struct Rows {
    /// The answer and the width the places are for.
    of: Option<(Rc<Value>, u32)>,
    rows: Vec<Row>,
    total: f32,
    /// The outlines that came later.
    pages: Vec<Rc<Got>>,
    /// The glyphs whose outlines are to be asked for.
    wanted: Vec<String>,
}

const SIDES: [&str; 2] = ["a", "b"];

fn pics(cell: &Value) -> &[Value] {
    cell.get("pics").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// How wide a glyph stands in its chip.
fn part(pic: &Value, upm: f32) -> f32 {
    (width_of(pic) * CHIP_EM / upm).clamp(8.0, 260.0)
}

fn chip_width(pic: &Value, upm: f32) -> f32 {
    part(pic, upm) + pic.get("to").map_or(0.0, |to| part(to, upm) + 22.0) + 16.0
}

fn glyphs(pic: &Value) -> &[Value] {
    pic.get("g").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The refs of the glyphs of a picture.
fn refs(pic: &Value) -> impl Iterator<Item = &str> {
    glyphs(pic).iter().chain(pic.get("to").map_or(&[][..], glyphs)).filter_map(|glyph| glyph.get(0)?.as_str())
}

impl Rows {
    /// The glyphs whose outlines are still to be asked for, once some of them are seen.
    pub fn wanted(&self) -> &[String] {
        &self.wanted
    }

    /// Takes outlines that were asked for; `false` when there is nothing new in them.
    pub fn take(&mut self, got: &Rc<Got>) -> bool {
        if got.glyphs.is_empty() || self.pages.iter().any(|page| Rc::ptr_eq(page, got)) {
            return false;
        }
        if self.pages.len() >= PAGES {
            self.pages.remove(0);
        }
        self.pages.push(Rc::clone(got));
        true
    }

    fn lay(&mut self, looked: &Looked<'_>, answer: &Rc<Value>, full: f32) {
        if self.of.as_ref().is_some_and(|(of, width)| Rc::ptr_eq(of, answer) && *width == full.to_bits()) {
            return;
        }
        if !self.of.as_ref().is_some_and(|(of, _)| Rc::ptr_eq(of, answer)) {
            self.pages.clear();
        }
        self.of = Some((Rc::clone(answer), full.to_bits()));
        self.rows.clear();
        let columns = if looked.two { 2 } else { 1 };
        let names = names_room(full);
        let room = (full - names - gap::s() * columns as f32) / columns as f32;
        let mut top = 0.0;
        for item in items(looked.got) {
            let (mut chips, mut after) = (Vec::new(), Vec::new());
            let mut high = CHIP;
            for (side, name) in SIDES.into_iter().enumerate().take(columns) {
                let Some(cell) = item.get(name) else { continue };
                let upm = looked.upm(side);
                let left = names + side as f32 * (room + gap::s());
                let (mut x, mut y) = (0.0, 0.0);
                for (nth, pic) in pics(cell).iter().enumerate() {
                    let wide = chip_width(pic, upm).min(room);
                    if x + wide > room && x > 0.0 {
                        (x, y) = (0.0, y + CHIP + gap::s());
                    }
                    chips.push(Chip { at: vec2(left + x, y), wide, side, nth });
                    x += wide + gap::s();
                }
                let colors: Vec<Color32> = cell.get("colors").and_then(Value::as_array).into_iter().flatten().filter_map(color).collect();
                if !text(cell, "text").is_empty() && x > 0.0 && x + SAID.min(room / 2.0) > room {
                    (x, y) = (0.0, y + CHIP + gap::s());
                }
                high = high.max(y + CHIP).max(y + colors.len().div_ceil(across(room - x)) as f32 * COLOR);
                after.push(After { at: vec2(left + x, y), side, colors, right: left + room });
            }
            let high = high + 2.0 * AROUND;
            self.rows.push(Row { top, high, chips, after });
            top += high;
        }
        self.total = top;
    }

    pub fn show(&mut self, ui: &mut Ui, looked: &Looked<'_>) {
        let Ok(answer) = &looked.got.answer else { return };
        self.wanted.clear();
        ScrollArea::vertical().id_salt(("rows", looked.table)).auto_shrink(false).show_viewport(ui, |ui, seen| {
            let full = ui.available_width() - 10.0;
            self.lay(looked, answer, full);
            ui.set_height(self.total);
            let look = Look::of(ui);
            let (corner, way) = (ui.max_rect().min, Way::of(ui.max_rect()));
            let items = items(looked.got);
            let first = self.rows.partition_point(|row| row.top + row.high < seen.top());
            // Whether a glyph that is seen has no outline yet, and the glyphs from there on that have none.
            let (mut lacks, mut lacking, mut known) = (false, Vec::new(), HashSet::new());
            for (row, item) in self.rows.iter().zip(items).skip(first) {
                if row.top > seen.bottom() && (!lacks || lacking.len() >= PAGE) {
                    break;
                }
                let place = Rect::from_min_size(corner + vec2(0.0, row.top), vec2(full, row.high));
                if row.top <= seen.bottom() {
                    name(ui, &look, way.rect(place), item);
                }
                for chip in &row.chips {
                    let top = row.top + AROUND + chip.at.y;
                    if top + CHIP < seen.top() {
                        continue;
                    }
                    let is_seen = top <= seen.bottom();
                    if !is_seen && (!lacks || lacking.len() >= PAGE) {
                        // The chips of the second file begin at the top of the row again.
                        continue;
                    }
                    let Some(pic) = SIDES.get(chip.side).and_then(|side| item.get(*side)).and_then(|cell| pics(cell).get(chip.nth)) else { continue };
                    for key in refs(pic).filter(|key| !self.has(looked.got, key)) {
                        lacks |= is_seen;
                        if lacking.len() < PAGE && known.insert(key) {
                            lacking.push(key.to_owned());
                        }
                    }
                    if is_seen {
                        let rect = Rect::from_min_size(place.min + vec2(0.0, AROUND) + chip.at, vec2(chip.wide, CHIP));
                        self.chip(ui, looked, way.rect(rect), pic, looked.upm(chip.side));
                    }
                }
                for after in row.after.iter().filter(|_| row.top <= seen.bottom()) {
                    let said = SIDES.get(after.side).and_then(|side| item.get(*side)).map_or("", |cell| text(cell, "text"));
                    draw_after(ui, &look, way, place.min + vec2(0.0, AROUND), after, said);
                }
            }
            if lacks {
                self.wanted = lacking;
            }
        });
    }

    fn has(&self, got: &Got, key: &str) -> bool {
        got.glyphs.contains_key(key) || self.pages.iter().any(|page| page.glyphs.contains_key(key))
    }

    /// One chip: what a picture shows, and what it turns into.
    fn chip(&self, ui: &Ui, looked: &Looked<'_>, rect: Rect, pic: &Value, upm: f32) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        if pic.get("differs").and_then(Value::as_bool) == Some(true) {
            ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.5, look.bad), StrokeKind::Inside);
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let outline = |key: &str| looked.got.glyphs.get(key).or_else(|| self.pages.iter().find_map(|page| page.glyphs.get(key)));
        let (mut scale, mut base) = (CHIP_EM / upm, FOOT);
        // Letters that would leave the chip stand lower or higher in it, and those taller than the chip are smaller.
        let (top, bottom) = reach(&outline, pic)
            .chain(pic.get("to").into_iter().flat_map(|to| reach(&outline, to)))
            .fold((0.0_f32, 0.0_f32), |all, one| (all.0.max(one.0), all.1.min(one.1)));
        if top - bottom > 0.0 {
            scale = scale.min((CHIP - 2.0 * INSET) / (top - bottom));
            base = base.min(CHIP - INSET + bottom * scale).max(INSET + top * scale);
        }
        let base = rect.top() + base;
        let x = rect.left() + 8.0;
        paint(ui, &outline, &painter, pic, pos2(x, base), scale);
        if let Some(to) = pic.get("to") {
            let x = x + part(pic, upm);
            painter.text(pos2(x + 11.0, rect.center().y), Align2::CENTER_CENTER, "→", FontId::proportional(size::WORDS), look.quiet);
            paint(ui, &outline, &painter, to, pos2(x + 22.0, base), scale);
        }
    }
}

/// How far each glyph of a picture reaches over its line and under it.
fn reach<'g>(outline: &impl Fn(&str) -> Option<&'g BezPath>, pic: &Value) -> impl Iterator<Item = (f32, f32)> {
    let glyphs = pic.get("g").and_then(Value::as_array).into_iter().flatten();
    glyphs.filter_map(move |glyph| {
        let ink = outline(glyph.get(0)?.as_str()?)?.control_box();
        let up = glyph.get(2).and_then(Value::as_f64).unwrap_or(0.0);
        ink.is_finite().then_some(((ink.y1 + up) as f32, (ink.y0 + up) as f32))
    })
}

fn names_room(full: f32) -> f32 {
    if full < 480.0 { 112.0 } else { NAMES }
}

/// How many colors stand side by side in `room`.
fn across(room: f32) -> usize {
    ((room / COLOR).floor() as usize).max(1)
}

/// The name of a row with its tag, beside its first line, and the line under the row.
fn name(ui: &Ui, look: &Look, place: Rect, item: &Value) {
    ui.painter().hline(place.x_range(), place.bottom(), look.rule());
    let label = Rect::from_min_size(place.min + vec2(0.0, AROUND), vec2(names_room(place.width()) - gap::s(), CHIP));
    let way = Way::of(place);
    let painter = ui.painter().with_clip_rect(way.rect(label).intersect(ui.clip_rect()));
    let galley = lines(ui, told(text(item, "label")), look.text, label.width());
    let tag = text(item, "tag");
    let tagged = if tag.is_empty() { 0.0 } else { 14.0 };
    let above = label.center().y - (galley.size().y + tagged) / 2.0;
    let below = above + galley.size().y;
    painter.galley(way.pos(pos2(label.left(), above)), galley, look.text);
    painter.text(way.pos(pos2(label.left(), below)), way.anchor(Align2::LEFT_TOP), tag, FontId::proportional(size::SMALL), look.quiet);
}

/// What stands after the chips of a file in a row that begins at `corner`, counted from the left; `way` is that of the rows.
fn draw_after(ui: &Ui, look: &Look, way: Way, corner: egui::Pos2, after: &After, said: &str) {
    let at = corner + after.at;
    if !said.is_empty() {
        let rect = Rect::from_min_max(pos2(at.x, at.y + 15.0), pos2((corner.x + after.right).max(at.x), at.y + 35.0));
        words_in(ui, way.rect(rect), told_as(said), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
    }
    let across = across(after.right - after.at.x);
    for (nth, color) in after.colors.iter().enumerate() {
        let corner = pos2(at.x + (nth % across) as f32 * COLOR, at.y + 14.0 + (nth / across) as f32 * COLOR);
        ui.painter().rect(way.rect(Rect::from_min_size(corner, vec2(22.0, 22.0))), 3.0, *color, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    }
}
