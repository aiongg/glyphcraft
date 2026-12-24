//! The part Members of the large view: the glyphs of the group in a grid, and under them glyphs of other groups, or of
//! none, whose side has the same shape. A press on one of those takes it in.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, PointerButton, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::super::reading::measured;
use super::{GroupWords, Page};
use crate::places::PlaceCx;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, icon, say};
use crate::places::properties::p28_groups::{ALIKE, Both, Group, Pick, group_side};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::tokens::{Look, bold, font, part, size};

/// A cell is so many times as wide and as high as its glyph is large, at least this wide, with the line of its name below.
const WIDE: f32 = 1.45;
const HIGH: f32 = 1.5;
const LEAST: f32 = 64.0;
const NAME: f32 = 20.0;
/// The room between two cells, around the grid, and the height of the head over the similar glyphs.
const GAP: f32 = 2.0;
const AROUND: f32 = 8.0;
const HEAD: f32 = 34.0;
/// Most glyphs that are compared with the one the group goes by, and most that show.
const COMPARED: usize = 1_000;
const SIMILAR: usize = 16;

/// The similar glyphs of a group: the font, the glyph the group goes by and the side they were looked for, and their names.
pub(super) type Near = (Arc<Font>, Arc<str>, Side, Rc<Vec<Arc<str>>>);

/// Where the cells stand.
struct Grid {
    cell: egui::Vec2,
    /// How many stand beside each other, and how far their middles are from each other.
    across: usize,
    step: egui::Vec2,
}

impl Grid {
    fn new(size: f32, room: f32) -> Grid {
        let cell = vec2((size * WIDE).round().max(LEAST), (size * HIGH).round() + NAME);
        let room = (room - 2.0 * AROUND).max(cell.x);
        let across = ((room + GAP) / (cell.x + GAP)).floor().max(1.0);
        Grid { cell, across: across as usize, step: vec2((room + GAP) / across, cell.y + GAP) }
    }

    fn high(&self, count: usize) -> f32 {
        count.div_ceil(self.across.max(1)) as f32 * self.step.y
    }

    /// The room of the cell at the place `nth`, from the corner of the grid.
    fn at(&self, nth: usize) -> Rect {
        let across = self.across.max(1);
        let min = vec2((nth % across) as f32 * self.step.x + (self.step.x - GAP - self.cell.x) / 2.0, (nth / across) as f32 * self.step.y);
        Rect::from_min_size(min.to_pos2(), self.cell)
    }

    /// The places of the cells between two heights.
    fn seen(&self, from: f32, to: f32, count: usize) -> std::ops::Range<usize> {
        let row = |y: f32| (y / self.step.y).max(0.0).floor() as usize;
        let across = self.across.max(1);
        let end = row(to).saturating_add(1).saturating_mul(across).min(count);
        row(from).saturating_mul(across).min(end)..end
    }
}

impl Page {
    pub(super) fn grid(&mut self, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) {
        let view = cx.view.clone();
        let names = self.names(all, &view);
        let near = self.near(all, cx);
        let grid = Grid::new(self.size as f32, ui.available_width());
        let own = grid.high(names.len());
        let others = if near.is_empty() { 0.0 } else { HEAD + grid.high(near.len()) };
        kit::bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt(("kerning group", self.side == Side::Left, self.shown())).auto_shrink([false, false]);
        let (mut pressed, mut dragged, mut added) = (None, None, None);
        scroll.show_viewport(ui, |ui, seen| {
            let corner = ui.max_rect().min + vec2(AROUND, AROUND);
            ui.set_height(own + others + 2.0 * AROUND);
            for nth in grid.seen(seen.top() - AROUND, seen.bottom() - AROUND, names.len()) {
                let Some(name) = names.get(nth) else { continue };
                let on = self.glyphs.contains(name);
                let rect = grid.at(nth).translate(corner.to_vec2());
                let response = self.cell(ui, cx, rect, (("member", nth), name, &**name, on));
                if response.clicked() {
                    pressed = Some(Arc::clone(name));
                }
                if response.drag_started_by(PointerButton::Primary) {
                    dragged = Some(Arc::clone(name));
                }
            }
            if near.is_empty() {
                return;
            }
            let look = Look::of(ui);
            let head = Rect::from_min_size(corner + vec2(0.0, own), vec2(ui.max_rect().width() - 2.0 * AROUND, HEAD));
            let title =
                say(ui, pos2(head.left() + part::S, head.center().y), Align2::LEFT_CENTER, words.similar.as_str(), bold(part::TEXT), look.text);
            say(ui, pos2(title.right() + part::M, head.center().y), Align2::LEFT_CENTER, &near.len().to_string(), font(part::TEXT), look.quiet);
            let there = all.of(self.side);
            for (nth, name) in near.iter().enumerate() {
                let group = there.of(name).and_then(|nth| there.groups.get(nth));
                let below = match group {
                    Some(group) => super::super::fill(words.in_group.as_str(), "group", &group.name),
                    None => words.no_group.as_str().to_string(),
                };
                let rect = grid.at(nth).translate(corner.to_vec2() + vec2(0.0, own + HEAD));
                let response = self.cell(ui, cx, rect, (("similar", nth), name, below.as_str(), false));
                let plus = Rect::from_min_size(rect.right_top() - vec2(size::icon() + part::XS, -part::XS), vec2(size::icon(), size::icon()));
                icon::paint(ui.painter(), plus, Icon::Plus, part::L, if response.hovered() { look.hold } else { look.quiet });
                if response.on_hover_text(words.add_glyph.as_str()).clicked() {
                    added = Some(Arc::clone(name));
                }
            }
        });
        if let Some(name) = pressed {
            self.press(&name, ui.input(|i| i.modifiers), &names);
        }
        if let Some(name) = dragged {
            self.drag(&name, &view);
        }
        if let (Some(name), Some(group)) = (added, self.shown().map(str::to_string)) {
            self.put_along(&[name], &Pick::Into(group), cx, words);
        }
    }

    /// A cell with the glyph `name` and the words `below` it.
    fn cell(&self, ui: &Ui, cx: &PlaceCx<'_>, rect: Rect, (id, name, below, on): ((&'static str, usize), &Arc<str>, &str, bool)) -> egui::Response {
        let look = Look::of(ui);
        let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &**name));
        if on || response.hovered() {
            ui.painter().rect_filled(rect, part::S, if on { look.soft } else { look.band });
        }
        let size = self.size as f32;
        let room = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - NAME)).shrink2(vec2(GAP, 0.0));
        let stand = Cell { room, base: room.center().y + size * 0.35, scale: size / cx.view.em() as f32 };
        cell::letter(ui.painter(), look, &cx.view, cx.ink, name, stand, look.ink);
        let ink = if on { look.hold } else { look.quiet };
        let words = lay_in(ui.painter(), below, font(part::OVER_LIST), ink, rect.width() - 2.0 * GAP);
        let at = Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - NAME / 2.0), words.size()).min;
        ui.painter().galley(at, words, ink);
        response
    }

    /// Glyphs that are not in the group although their side has the shape of the one it goes by, the most similar first.
    fn near(&mut self, all: &Both, cx: &mut PlaceCx<'_>) -> Rc<Vec<Arc<str>>> {
        let Some(group) = self.group(all) else { return Rc::default() };
        let Some(lead) = group.lead() else { return Rc::default() };
        let doc = Rc::clone(&cx.view.doc);
        if let Some((font, of, side, names)) = &self.near
            && of == lead
            && *side == self.side
            && (Arc::ptr_eq(font, &doc.font) || cx.changing())
        {
            return Rc::clone(names);
        }
        let there = all.of(self.side);
        let is_in = |name: &str| there.of(name).and_then(|nth| there.groups.get(nth)).is_some_and(|of: &Group| of.name == group.name);
        let entries = doc.order.entries.iter().filter(|entry| matches!(entry.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure));
        let free = entries.filter(|entry| entry.base == entry.name && !is_in(&entry.name) && measured(&doc, &entry.name));
        let glyphs: Vec<&str> = free.map(|entry| &*entry.name).take(COMPARED).collect();
        let mut names = Vec::new();
        if !glyphs.is_empty() && measured(&doc, lead) {
            let most = ALIKE * cx.view.em();
            let params = json!({ "glyph": &**lead, "side": group_side(self.side).name(), "maxDifference": most, "glyphs": glyphs });
            // A glyph that cannot be measured, as one without an outline, has none that are similar.
            let reply = cx.query("kerning.similarGlyphs", &params).unwrap_or_default();
            let list = reply.get("glyphs").and_then(Value::as_array).into_iter().flatten();
            names
                .extend(list.filter_map(|one| one.get("glyph").and_then(Value::as_str)).filter(|name| **name != **lead).map(Arc::from).take(SIMILAR));
        }
        let names = Rc::new(names);
        self.near = Some((Arc::clone(&doc.font), Arc::clone(lead), self.side, Rc::clone(&names)));
        names
    }
}
