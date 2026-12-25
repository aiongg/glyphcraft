//! Glyphs dragged to another place in the order of the font (`places.glyphs.order`): the drag begins on a selected glyph
//! while the grid stands in that order, and ends with `glyph.reorder`.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{CursorIcon, Id, LayerId, Order, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

use super::data::Item;
use super::grid::{BASE, Cell, Grid, Hit, How, TALL, scale_of, scroll_at_edge};
use crate::app::carry::Names;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::{self, gives_up, say};
use crate::places::shared::cell;
use crate::places::tokens::{Look, bold, gap, size};

/// How much of a dragged glyph shows at its old place.
pub const PALE: f32 = 0.35;
/// The first glyph of every export, which stays where it is.
const NOTDEF: &str = ".notdef";
/// The width of the bar that shows where the glyphs land.
const BAR: f32 = 3.0;
/// What hangs at the pointer: how far from it, how many glyphs, their size and the widest one, and the corner of the card.
const FROM: Vec2 = vec2(12.0, 10.0);
const FIRST: usize = 3;
const SIZE: f32 = 28.0;
const WIDEST: f32 = 64.0;
const CORNER: f32 = 7.0;

/// Glyphs on their way to another place.
pub struct Moving {
    /// All of them, in the order they stand.
    glyphs: Vec<Arc<str>>,
    /// The one that was pressed.
    held: Arc<str>,
    /// Where the button went down and where the pointer was last, on the screen.
    from: Pos2,
    at: Pos2,
    /// The pointer went farther than a click may. egui calls a press a drag too when it is only held for long.
    begun: bool,
    /// The glyph beside which the bar stood last, and whether it was taken out of the font since.
    onto: Option<Arc<str>>,
    lost: bool,
}

/// Whether a drag can take the letter along: the font has it, it is one of `picked`, and it is not `.notdef`.
pub fn movable(item: &Item, picked: &HashSet<Arc<str>>) -> bool {
    matches!(item, Item::Has(name) if &**name != NOTDEF && picked.contains(name))
}

impl Grid {
    /// The selected glyph at `at`, in the grid's own points, where a drag would move it.
    fn grip(&self, at: Pos2, picked: &HashSet<Arc<str>>) -> Option<&Cell> {
        if !self.in_font_order() {
            return None;
        }
        let (i, _) = self.letter_on(at)?;
        self.cells.get(i).filter(|c| at.x >= c.x && at.x <= c.x + c.width && movable(&c.item, picked))
    }

    /// The move that begins with a press at `at`, in the grid's own points, which is `pointer` on the screen. `None` where the
    /// drag selects.
    pub(super) fn begin_move(&self, at: Pos2, pointer: Pos2, picked: &HashSet<Arc<str>>) -> Option<Moving> {
        let held = Arc::clone(self.grip(at, picked)?.item.name());
        let mut seen = HashSet::new();
        let going = self.items().filter(|item| movable(item, picked)).map(Item::name);
        let glyphs = going.filter(|name| seen.insert(Arc::clone(name))).cloned().collect();
        Some(Moving { glyphs, held, from: pointer, at: pointer, begun: false, onto: None, lost: false })
    }

    /// The font changed during a drag: its glyphs go by their new names, and those that are gone are not dragged any more.
    pub(super) fn carry_moving(&mut self, names: &Names<'_>) {
        let Some(moving) = &mut self.moving else { return };
        moving.glyphs.retain(|name| !names.is_gone(name));
        moving.lost |= moving.onto.as_ref().is_some_and(|name| names.is_gone(name));
        moving.glyphs.iter_mut().chain([&mut moving.held]).chain(&mut moving.onto).for_each(|name| names.shared(name));
        if moving.glyphs.is_empty() {
            self.moving = None;
        }
    }

    /// Whether glyphs are on their way, and not only pressed.
    pub(super) fn moves(&self) -> bool {
        self.moving.as_ref().is_some_and(|moving| moving.begun)
    }

    /// The hand over a glyph that a drag would move.
    pub(super) fn show_hand(&self, ui: &Ui, (origin, way): (Pos2, kit::Way), picked: &HashSet<Arc<str>>) {
        let (now, plain) = ui.input(|i| (i.pointer.latest_pos(), !(i.pointer.any_down() || i.modifiers.shift || i.modifiers.command)));
        if let Some(now) = now
            && plain
            && ui.rect_contains_pointer(ui.clip_rect())
            && self.grip((way.pos(now) - origin).to_pos2(), picked).is_some()
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }

    /// Whether glyphs that are dragged have the key. Escape gives the drag up; no other key does anything meanwhile.
    pub(super) fn holds_keys(&mut self, key: egui::Key, now: f64) -> bool {
        if key == egui::Key::Escape {
            return self.moving.take().is_some() || self.escaped == Some(now);
        }
        self.moving.is_some()
    }

    /// One pass of a move: shows the glyphs at the pointer and where they land, and lets them go there with the button.
    pub(super) fn move_on(&mut self, ui: &mut Ui, canvas: &Response, cx: &PlaceCx<'_>, (origin, way): (Pos2, kit::Way), hits: &mut Vec<Hit>) {
        let Some(mut moving) = self.moving.take() else { return };
        // First: craft ends the drag for an Escape as if the button had come up.
        if gives_up(ui.ctx()) {
            self.escaped = Some(cx.now());
            return;
        }
        moving.at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(moving.at);
        moving.begun |= moving.at.distance(moving.from) > ui.ctx().options(|o| o.input_options.max_click_dist);
        let (up, down) = (canvas.drag_stopped_by(PointerButton::Primary), canvas.dragged_by(PointerButton::Primary));
        if !moving.begun {
            if up && let Some(i) = self.place_of(&moving.held) {
                hits.push(Hit::Press(i, How::Alone));
            } else if down {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                self.moving = Some(moving);
            }
            return;
        }
        let over = ui.clip_rect().contains(moving.at);
        let landing = if over { self.landing((way.pos(moving.at) - origin).to_pos2()) } else { None };
        if up {
            if !moving.lost
                && let Some((i, after)) = landing
                && let Some((side, beside)) = self.beside(i.saturating_add(usize::from(after)), &moving.glyphs)
            {
                hits.push(Hit::Move(moving.glyphs, side, beside));
            }
            return;
        }
        if !down {
            return;
        }
        moving.onto = landing.and_then(|(i, _)| self.item(i)).map(|item| Arc::clone(item.name()));
        moving.lost = false;
        if let Some((i, after)) = landing
            && let (Some(cell), Some(row)) = (self.cells.get(i), self.row_of(i))
        {
            let x = cell.x + if after { cell.width } else { 0.0 };
            let bar = Rect::from_min_size(origin + vec2(x - BAR / 2.0, row.y), vec2(BAR, row.height - gap::XS));
            ui.painter().rect_filled(way.rect(bar), BAR / 2.0, Look::of(ui).hold);
        }
        moving.draw(ui, cx);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        ui.ctx().request_repaint();
        scroll_at_edge(ui, moving.at);
        self.moving = Some(moving);
    }

    /// The letter beside which dragged glyphs land for the pointer at `at`, in the grid's own points, and whether they go
    /// after it. `None` over a title, under the last row and at a letter the font lacks.
    fn landing(&self, at: Pos2) -> Option<(usize, bool)> {
        let (i, _) = self.letter_on(at)?;
        let cell = self.cells.get(i)?;
        let Item::Has(name) = &cell.item else { return None };
        Some((i, at.x > cell.x + cell.width / 2.0 || &**name == NOTDEF))
    }

    /// What `glyphs`, let go before the cell `to`, go `after`, or `before` where no other glyph shows ahead of it. `None` when
    /// they stand there already, or nothing else shows.
    fn beside(&self, to: usize, glyphs: &[Arc<str>]) -> Option<(&'static str, Arc<str>)> {
        let going: HashSet<&str> = glyphs.iter().map(|name| &**name).collect();
        let goes = |cell: &Cell| matches!(&cell.item, Item::Has(name) if going.contains(&**name));
        let mut places = self.cells.iter().enumerate().filter(|(_, cell)| goes(cell)).map(|(i, _)| i);
        let first = places.next()?;
        let (last, count) = places.fold((first, 1), |(_, count), i| (i, count + 1));
        if last.saturating_sub(first) + 1 == count && (first..=last + 1).contains(&to) {
            return None;
        }
        let stays = |cell: &&Cell| matches!(cell.item, Item::Has(_)) && !goes(cell);
        let ahead = self.cells.get(..to).unwrap_or_default().iter().rev().find(stays).map(|cell| ("after", cell));
        let found = ahead.or_else(|| self.cells.get(to..).unwrap_or_default().iter().find(stays).map(|cell| ("before", cell)));
        found.map(|(side, cell)| (side, Arc::clone(cell.item.name())))
    }
}

impl Moving {
    /// The first glyphs on a card at the pointer, with the number of all where more are dragged.
    fn draw(&self, ui: &mut Ui, cx: &PlaceCx<'_>) {
        let look = Look::of(ui);
        let layer = LayerId::new(Order::Tooltip, Id::unique("glyphs dragged in the font order"));
        let whole = ui.ctx().content_rect();
        let mut above = ui.new_child(UiBuilder::new().layer_id(layer).max_rect(whole));
        above.set_clip_rect(whole);
        let scale = scale_of(&cx.view, SIZE);
        let wide = |name: &str| cell::width(above.painter(), look, &cx.view, name, SIZE, scale).max(size::icon()).min(WIDEST);
        let widths: Vec<(&Arc<str>, f32)> = self.glyphs.iter().take(FIRST).map(|name| (name, wide(name))).collect();
        let count = (self.glyphs.len() > FIRST).then(|| Tongue::of(ui).count(self.glyphs.len()));
        let face = bold(size::SMALL);
        let room = |text: &String| kit::lay(above.painter(), text, face.clone(), look.on_hold).size().x + 2.0 * gap::S;
        let pill = count.as_ref().map_or(0.0, room);
        let parts = widths.len() + usize::from(count.is_some());
        let inside = widths.iter().map(|(_, wide)| wide).sum::<f32>() + pill + gap::XS * parts.saturating_sub(1) as f32;
        let card = Rect::from_min_size(self.at + FROM, vec2(inside + 2.0 * gap::S, SIZE * TALL + 2.0 * gap::XS));
        above.painter().rect(card, CORNER, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Outside);
        let way = kit::Way::of(card);
        let mut x = card.left() + gap::S;
        let top = card.top() + gap::XS;
        for (name, wide) in widths {
            let room = way.rect(Rect::from_min_size(pos2(x, top), vec2(wide, SIZE * TALL)));
            cell::letter(above.painter(), look, &cx.view, cx.ink, name, cell::Cell { room, base: top + SIZE * BASE, scale }, look.ink);
            x += wide + gap::XS;
        }
        if let Some(count) = count {
            let high = size::icon();
            let room = way.rect(Rect::from_min_size(pos2(x, card.center().y - high / 2.0), vec2(pill, high)));
            above.painter().rect_filled(room, high / 2.0, look.hold);
            say(&above, room.center(), egui::Align2::CENTER_CENTER, &count, face, look.on_hold);
        }
    }
}
