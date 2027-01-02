//! 19.1.8 Preview strip: the finished letters of the line, filled, at the foot of a tab or in a window of its own. The
//! letter one works in stands in the middle; a drag or the wheel moves along the line.

use std::collections::BTreeSet;

use egui::{Align2, Color32, CursorIcon, FontId, Id, Mesh, Painter, Rect, Response, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::state::Tab;
use glyphcraft_kit::{Caret, Direction, Look, Place, TabId, Tool, Way, gap, t, told};
use glyphcraft_widgets::pixels::{self, Pixels, Want};
use glyphcraft_widgets::styled::{Choices, Item, Shows, Styled, Text};

use crate::{PIXELS, Page, camera};

const HEIGHT: f32 = 120.0;
const LEAST: f32 = 48.0;
/// The strip never takes more than this share of the page.
const SHARE: f32 = 0.6;
/// The room of the edge that is dragged for the size.
const EDGE: f32 = 6.0;
/// The column of the axis sliders.
const SLIDERS: f32 = 290.0;
/// The height of a line and the place of its baseline, as shares of the em.
const LINE: f32 = 1.35;
const BASELINE: f32 = 1.0;
/// In a window of its own the em is at most this share of the width, so that letters show whole in a tall window.
const EM_OF_WIDTH: f32 = 0.6;
/// In pixels: the room of a line above its baseline and below it, as shares of the em, and between two lines.
const ABOVE: f32 = 0.8;
const BELOW: f32 = 0.25;
const BETWEEN: f32 = 2.0;
/// The column of the sizes, and how large its numbers are.
const NUMBERS: f32 = 44.0;
const NUMBER: f32 = 11.5;
/// The room before the first style when all of them don't fit.
const BEFORE: f32 = 16.0;

fn handed_key(doc: &DocState) -> Id {
    Id::unique(("preview choices", doc.id))
}

/// Leaves the choices of the strip for the window of its own.
pub(crate) fn hand(ui: &Ui, doc: &DocState, choices: Choices) {
    let key = handed_key(doc);
    ui.data_mut(|data| data.insert_temp(key, choices));
}

pub(crate) fn handed(ui: &Ui, doc: &DocState) -> Option<Choices> {
    let key = handed_key(doc);
    ui.data_mut(|data| {
        let choices = data.get_temp::<Choices>(key);
        data.remove::<Choices>(key);
        choices
    })
}

#[derive(Default)]
pub(crate) struct Strip {
    pub styled: Styled,
    pixels: Pixels,
    height: Option<f32>,
    /// How far the line was dragged from where the letter stands in the middle.
    along: f32,
    middle: Option<(TabId, Place)>,
}

/// A letter with its place in the tab, and its master; `false` when its masters don't match.
type Placed<'a> = (Place, Item, bool, &'a str);

impl Strip {
    pub fn height(&self, page: f32) -> f32 {
        self.height.unwrap_or(HEIGHT).clamp(LEAST, (page * SHARE).max(LEAST))
    }

    /// `alone`: in a window of its own, which has no edge to drag.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, page: &Page<'_>, tab: &Tab, alone: bool) {
        let (cx, look) = (page.cx, &page.look);
        let Some(doc) = cx.doc() else { return };
        self.styled.follow_palette(ui, cx);
        let (ground, ink) = self.styled.colors(look.paper, look.ink);
        let sliders = self.styled.shows == Shows::Sliders;
        let column = if sliders { SLIDERS.min(rect.width() / 2.0) } else { 0.0 };
        let (side, letters) = rect.split_left_right_at_x(rect.left() + column);
        let now = cx.line_now().unwrap_or_default();
        let Some(row) = page.plan.rows.iter().find(|row| row.line == now) else {
            ui.painter().rect_filled(rect, 0.0, ground);
            return;
        };
        let painter = ui.painter().with_clip_rect(letters);
        painter.rect_filled(letters, 0.0, ground);
        if sliders {
            glyphcraft_kit::theme::as_window(ui, side, |ui| {
                ui.painter().rect_filled(side, 0.0, glyphcraft_kit::Look::of(ui).frame);
                let mut inner = ui.new_child(UiBuilder::new().max_rect(side.shrink2(vec2(gap::m(), gap::s()))).id_salt("strip.axes"));
                ScrollArea::vertical().id_salt("strip.axes").show(&mut inner, |ui| self.styled.axes(ui, doc, &row.master));
            });
        }

        let at_work = at_work(tab, cx.tool());
        let mut line = in_one_line(page, now);
        if !self.styled.of_master() {
            let names: Vec<&str> = line.iter().map(|(_, item, ..)| item.glyph.as_str()).collect();
            let current = line.iter().find(|(place, ..)| Some(*place) == at_work).or(line.first()).map(|(_, item, ..)| item.glyph.as_str());
            let text = Text {
                shown: &names,
                typed: tab.lines().get(now).map_or(&[], |line| line.letters.as_slice()),
                features: &tab.features,
                right_to_left: row.right_to_left,
                mixed: tab.direction == Direction::Automatic,
            };
            let items = self.styled.line(ui, cx, doc, &row.master, &text, current).unwrap_or_default();
            line = if self.styled.shows == Shows::All {
                items.into_iter().map(|item| (Place::default(), item, true, row.master.as_str())).collect()
            } else {
                matched(line, items, |glyph| self.styled.fails(glyph))
            };
        }

        let middle = at_work.map(|place| (tab.id, place));
        if middle != self.middle {
            (self.middle, self.along) = (middle, 0.0);
        }
        let response = ui.interact(letters, ui.scope_id().with("strip"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, t("Preview")));
        if response.dragged() {
            self.along += response.drag_delta().x;
        }
        if response.hovered() {
            let wheel = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta));
            self.along += wheel.x + wheel.y;
        }
        if cx.is_on(PIXELS) {
            if let Some(place) = self.in_pixels(ui, (&painter, letters), page, &line, at_work, (ink, &response)) {
                go_to(page, place, alone);
            }
            if !alone {
                self.edge(ui, rect, look);
            }
            return;
        }
        let ends =
            line.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (_, item, ..)| (low.min(item.x), high.max(item.x + item.advance)));
        let units = f32::from(doc.font.units_per_em.max(1));
        let mut em = rect.height() / LINE;
        if let Some(size) = self.styled.size {
            em = size;
        } else if alone {
            em = em.min(rect.width() * EM_OF_WIDTH);
            // A line that is a little too wide gets smaller letters, down to a third, so that it shows whole.
            if self.styled.shows != Shows::All && ends.0 < ends.1 {
                em = em.min((letters.width() - 2.0 * BEFORE) * units / (ends.1 - ends.0) as f32).max(em / 3.0);
            }
        }
        let scale = em / units;
        // Styles that don't all fit are shown from the first one on.
        let many = self.styled.shows == Shows::All && (ends.1 - ends.0) as f32 * scale > letters.width() - 2.0 * BEFORE;
        // A line that fits shows whole in the middle.
        let whole = ends.0 < ends.1 && (ends.1 - ends.0) as f32 * scale <= letters.width() - 2.0 * BEFORE + 1.0;
        let center = match line.iter().find(|(place, ..)| Some(*place) == at_work && self.styled.shows != Shows::All) {
            _ if whole => (ends.0 + ends.1) / 2.0,
            _ if many => ends.0 + f64::from((letters.width() / 2.0 - BEFORE) / scale),
            Some((_, item, ..)) => item.x + item.advance / 2.0,
            None if ends.0 < ends.1 => (ends.0 + ends.1) / 2.0,
            None => 0.0,
        };
        // The line can't be dragged out of sight.
        if ends.0 < ends.1 {
            let (left, right) = (((ends.0 - center) as f32) * scale, ((ends.1 - center) as f32) * scale);
            self.along = if self.styled.turned { self.along.clamp(left, right) } else { self.along.clamp(-right, -left) };
        }
        let baseline = rect.center().y + em * (BASELINE - LINE / 2.0);
        for (_, item, whole, master) in &line {
            let mut at = pos2(letters.center().x + (item.x - center) as f32 * scale, baseline - item.y as f32 * scale);
            if self.styled.turned {
                at = pos2(2.0 * letters.center().x - at.x, 2.0 * letters.center().y - at.y);
            }
            at.x += self.along;
            let reach = em + item.advance as f32 * scale;
            if at.x < letters.left() - reach || at.x > letters.right() + reach {
                continue;
            }
            if *whole {
                self.styled.paint(&painter, cx, doc, master, item, at, scale, ink);
            } else {
                // Its masters don't match: the drawing of the master, marked red.
                cx.letters.paint(&painter, doc, &item.glyph, master, at, scale, look.bad);
            }
        }

        let clicked = response.clicked() && self.styled.shows != Shows::All && cx.tab().is_some();
        if let Some(at) = response.interact_pointer_pos().filter(|_| clicked) {
            let from = if self.styled.turned { -1.0 } else { 1.0 };
            let x = center + f64::from((at.x - self.along - letters.center().x) * from / scale);
            let hit = line.iter().find(|(_, item, ..)| (item.x..item.x + item.advance).contains(&x)).map(|(place, ..)| *place);
            if let Some(place) = hit {
                go_to(page, place, alone);
            }
        }

        if !alone {
            self.edge(ui, rect, look);
        }
    }

    /// The edge that is dragged for the size of the strip.
    fn edge(&mut self, ui: &Ui, rect: Rect, look: &Look) {
        let edge = Rect::from_x_y_ranges(rect.x_range(), rect.top() - EDGE / 2.0..=rect.top() + EDGE / 2.0);
        let grip = ui.interact(edge, ui.scope_id().with("strip.edge"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
        if let Some(at) = grip.interact_pointer_pos().filter(|_| grip.dragged()) {
            self.height = Some((rect.bottom() - at.y).max(LEAST));
        }
        let line = if grip.hovered() || grip.dragged() { Stroke::new(2.0, look.hold) } else { look.rule() };
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
    }

    /// The line in the chosen size and the ones after it, under each other, each with its number, as many as fit. Gives the
    /// letter that was clicked.
    fn in_pixels(
        &mut self,
        ui: &Ui,
        (painter, room): (&Painter, Rect),
        page: &Page<'_>,
        line: &[Placed<'_>],
        at_work: Option<Place>,
        (ink, response): (Color32, &Response),
    ) -> Option<Place> {
        let (cx, look) = (page.cx, &page.look);
        let doc = cx.doc()?;
        let grid = self.styled.grid;
        let per_point = ui.ctx().pixels_per_point();
        let snapped = |at: f32| (at * per_point).round() / per_point;
        // A pixel of the letters covers whole pixels of the screen.
        let pixel = (f32::from(grid.larger) * per_point).round().max(1.0) / per_point;
        // The room above the baseline of a line and below it.
        let above = |size: u16| (f32::from(size) * ABOVE).round() * pixel;
        let below = |size: u16| (f32::from(size) * BELOW).round() * pixel;
        let mut wants: Vec<Want> = Vec::new();
        let mut styles = Vec::with_capacity(line.len());
        for (_, item, whole, master) in line {
            let of = self.styled.style_of(doc, master, item);
            let style = wants.iter().position(|want| want.of == of).unwrap_or(wants.len());
            if style == wants.len() {
                wants.push(Want { of, glyphs: BTreeSet::new() });
            }
            // A letter whose masters don't match would keep the others from being drawn.
            if let Some(want) = wants.get_mut(style).filter(|_| *whole) {
                want.glyphs.insert(item.glyph.clone());
            }
            styles.push(style);
        }
        wants.iter_mut().filter(|want| want.glyphs.is_empty()).for_each(|want| drop(want.glyphs.insert(".notdef".to_owned())));
        let mut sizes = Vec::new();
        let mut y = room.top() + gap::m();
        for size in grid.sizes() {
            y += above(size) + below(size);
            if y > room.bottom() && !sizes.is_empty() {
                break;
            }
            sizes.push(size);
            y += BETWEEN;
        }
        if line.is_empty() {
            return None;
        }
        let (sheet, texture) = self.pixels.show(ui, cx, wants, sizes, grid)?;
        if let Some(fault) = &sheet.fault {
            let width = (room.width() - 2.0 * BEFORE).max(1.0);
            let words = painter.layout(told(fault), FontId::proportional(NUMBER), look.bad, width);
            let place = Way::of(room).rect(Rect::from_min_size(room.left_top() + vec2(BEFORE, gap::m()), words.size()));
            painter.galley(place.min, words, look.bad);
            return None;
        }

        let units = f64::from(doc.font.units_per_em.max(1));
        // Each letter begins on a whole pixel after the one before it; what stands over a letter goes with that.
        let begins = |size: u16| {
            let scale = f64::from(size) / units;
            let mut last = (0.0, 0.0);
            let place = |(_, item, ..): &Placed<'_>| {
                let x = last.1 + ((item.x - last.0) * scale).round();
                if item.advance != 0.0 {
                    last = (item.x, x);
                }
                (x as f32, (x + (item.advance * scale).round()) as f32, (item.y * scale).round() as f32)
            };
            line.iter().map(place).collect::<Vec<_>>()
        };
        let lines: Vec<_> = sheet.sizes.iter().map(|size| (*size, begins(*size))).collect();
        let ends = |places: &[(f32, f32, f32)]| {
            places.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), (left, right, _)| (low.min(*left), high.max(*right)))
        };
        let widest = lines.iter().map(|(_, places)| ends(places)).map(|(low, high)| high - low).fold(0.0, f32::max) * pixel;
        let fits = widest + NUMBERS + 2.0 * BEFORE <= room.width();
        let current = line.iter().position(|(place, ..)| Some(*place) == at_work && self.styled.shows != Shows::All);
        let middle = room.center().x;
        if fits {
            self.along = 0.0;
        } else {
            self.along = self.along.clamp(-widest, widest);
        }
        let numbers = if fits { middle - (widest + NUMBERS) / 2.0 + NUMBERS } else { room.left() + NUMBERS };
        let letters = painter.with_clip_rect(Rect::from_min_max(pos2(if fits { room.left() } else { numbers }, room.top()), room.max));
        let mut mesh = Mesh::with_texture(texture.id());
        let mut clicked = None;
        let click = response.interact_pointer_pos().filter(|_| response.clicked() && self.styled.shows != Shows::All && cx.tab().is_some());
        // Lighter on black, where the blue of the nodes is hard to read.
        let chosen = if self.styled.swapped { look.drawn.smooth.lerp_to_gamma(Color32::WHITE, 0.5) } else { look.drawn.smooth };
        let mut top = room.top() + gap::m();
        for (size, places) in &lines {
            let size = *size;
            let bottom = top + above(size) + below(size);
            let base = snapped(if self.styled.turned { top + below(size) } else { top + above(size) });
            let (low, high) = ends(places);
            // A long line stands so that the letter one works in is in the middle.
            let from = match current.and_then(|at| places.get(at)) {
                _ if fits => numbers - low * pixel,
                Some((left, right, _)) => middle - (left + right) / 2.0 * pixel + self.along,
                None => numbers + gap::s() - low * pixel + self.along,
            };
            let turned = |x: f32| if self.styled.turned { low + high - x } else { x };
            let color = if size == grid.size { chosen } else { look.quiet };
            painter.text(pos2(numbers - gap::l(), top + above(size)), Align2::RIGHT_BOTTOM, size.to_string(), FontId::proportional(NUMBER), color);
            for (((place, item, ..), style), (left, right, up)) in line.iter().zip(&styles).zip(places) {
                let up = if self.styled.turned { -up } else { *up };
                let at = pos2(snapped(from) + turned(*left) * pixel, base - up * pixel);
                let (start, end) = (turned(*left).min(turned(*right)), turned(*left).max(turned(*right)));
                if click.is_some_and(|click| (top..bottom + BETWEEN).contains(&click.y) && (start..end).contains(&((click.x - from) / pixel))) {
                    clicked = Some(*place);
                }
                let reach = f32::from(size) * pixel;
                let seen = at.x + (end - start) * pixel + reach >= room.left() && at.x - (end - start) * pixel - reach <= room.right();
                let Some(picture) = sheet.picture(*style, size, &item.glyph).filter(|_| seen) else { continue };
                for (at, share) in self.styled.copies(at, reach) {
                    pixels::put(&mut mesh, picture, at, pixel, ink.gamma_multiply(share), self.styled.turned);
                }
            }
            top = bottom + BETWEEN;
        }
        letters.add(mesh);
        clicked
    }
}

/// Goes to a letter that was clicked, with the page.
fn go_to(page: &Page<'_>, place: Place, alone: bool) {
    let cx = page.cx;
    let typing = cx.tool() == Tool::Text;
    let own = page.plan.letter(place).filter(|_| !alone);
    let to = own.map(|(row, letter)| page.moved_to((letter.left(), row.head, letter.left() + letter.advance, row.deep)));
    cx.change_tab(move |tab| {
        if typing {
            tab.set_caret(Caret { line: place.line, at: place.letter.saturating_add(1) });
        } else {
            tab.open_at(place);
            tab.camera = to.or(tab.camera);
        }
    });
}

/// The letter one works in: the open one, with the Text tool the one before the cursor.
fn at_work(tab: &Tab, tool: Tool) -> Option<Place> {
    let caret = tab.caret();
    let typed = Place { line: caret.line, letter: caret.at.saturating_sub(1) };
    Some(tab.open_place().filter(|_| tool != Tool::Text).unwrap_or(typed))
}

/// The letters of a line as the page shows them, in font units, without its breaks.
fn in_one_line<'a>(page: &Page<'a>, line: usize) -> Vec<Placed<'a>> {
    let mut out = Vec::new();
    let mut end = 0.0;
    let rows = if page.plan.flow.columns() { &page.plan.level } else { &page.plan.rows };
    for row in rows.iter().filter(|row| row.line == line && row.scale > 0.0) {
        let (left, right) = row.ends();
        let width = (right - left) / row.scale;
        // A line that is read from the right goes on at the left.
        let start = if row.right_to_left { end - width } else { end };
        end = if row.right_to_left { start } else { end + width };
        for letter in row.letters.iter().filter(|letter| letter.part_of.is_none()) {
            let mut put = |glyph: &str, (x, baseline): (f64, f64), advance: f64| {
                let at = (start + (x - left) / row.scale, (row.baseline - baseline) / row.scale);
                out.push((letter.at, Item::of_master(glyph.to_owned(), at, advance / row.scale), true, letter.master.as_str()));
            };
            put(&letter.glyph, (letter.x, letter.baseline), letter.advance);
            for more in &letter.more {
                put(&more.glyph, (more.x, more.baseline), 0.0);
            }
        }
    }
    out
}

/// The letters between the masters with their places in the tab. One whose masters don't match stands in the line as in the
/// master.
fn matched(line: Vec<Placed<'_>>, items: Vec<Item>, fails: impl Fn(&str) -> bool) -> Vec<Placed<'_>> {
    let mut items = items.into_iter().peekable();
    let (mut out, mut end, mut by) = (Vec::with_capacity(line.len()), 0.0, 0.0);
    for (place, mut own, _, master) in line {
        if let Some(mut item) = items.next_if(|item| item.glyph == own.glyph) {
            item.x += by;
            end = item.x + item.advance;
            out.push((place, item, true, master));
        } else if fails(&own.glyph) {
            own.x = end;
            by += own.advance;
            end += own.advance;
            out.push((place, own, false, master));
        }
    }
    out
}
