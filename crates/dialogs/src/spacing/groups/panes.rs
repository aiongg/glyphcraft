//! The two halves of the window: the groups at the left, with the place for a new one under them, and all glyphs.

use egui::{Align2, FontId, Id, LayerId, Order, PointerButton, Rect, ScrollArea, Sense, Shape, Stroke, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{fresh, rename_field, words, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Ui, gap, json, size};
use glyphcraft_widgets::{GlyphCell, Signs, kern_pairs};

use super::{Dragged, Groups, Target};

/// The height of a group's name.
const HEAD: f32 = 26.0;
/// The height of the place for a new group.
const NEW: f32 = 56.0;
/// From this side on a cell has its name.
const NAMED: f32 = 56.0;

/// How the cells of a pane are laid out.
#[derive(Clone, Copy)]
struct Cells {
    columns: usize,
    cell: egui::Vec2,
    named: bool,
}

impl Cells {
    fn new(width: f32, side: f32) -> Cells {
        let named = side >= NAMED;
        // Room for the scroll bar.
        let width = (width - 12.0).max(side);
        let columns = (width / side).floor().max(1.0) as usize;
        let cell = vec2(width / columns as f32, side + GlyphCell::signs_height(named) + GlyphCell::words_height(named, 0));
        Cells { columns, cell, named }
    }

    /// Where cell `at` of a block stands.
    fn rect(&self, origin: egui::Pos2, at: usize) -> Rect {
        Rect::from_min_size(origin + vec2((at % self.columns) as f32 * self.cell.x, (at / self.columns) as f32 * self.cell.y), self.cell)
    }
}

impl Groups {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn groups_pane(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &Cx<'_>,
        doc: &DocState,
        master: &str,
        side: &'static str,
        over: &mut Option<Target>,
    ) {
        let look = Look::of(ui);
        let (rect, new) = rect.split_top_bottom_at_y(rect.bottom() - NEW);
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let dragging = egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx());

        let new = new.with_min_y(new.top() + gap::XS);
        let on_new = dragging && pointer.is_some_and(|at| new.contains(at));
        if on_new {
            ui.painter().rect_filled(new, size::RADIUS, look.soft);
            *over = Some(Target::New);
        }
        let corners = [new.left_top(), new.right_top(), new.right_bottom(), new.left_bottom(), new.left_top()];
        ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(1.0, if on_new { look.hold } else { look.quiet }), 4.0, 4.0));
        words_in(ui, new, "Drag glyphs here for a new group", FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);

        if self.left.is_empty() {
            let line = Rect::from_center_size(rect.center(), vec2(rect.width(), size::CONTROL));
            let nothing = if self.groups.is_empty() { "No groups on this side" } else { "No groups found" };
            words_in(ui, line, nothing, FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
            return;
        }
        let cells = Cells::new(rect.width(), self.size);
        let height = |members: usize| HEAD + members.div_ceil(cells.columns) as f32 * cells.cell.y + gap::S;
        let mut tops = Vec::with_capacity(self.left.len());
        let mut total = 0.0;
        let mut reveal = None;
        for group in self.left.iter().filter_map(|at| self.groups.get(*at)) {
            if self.reveal.as_deref() == Some(group.name.as_str()) {
                reveal = Some(total);
            }
            tops.push(total);
            total += height(group.members.len());
        }
        let (order, groups) = (self.members.clone(), self.groups.clone());

        let mut area = ScrollArea::vertical().id_salt("groups").auto_shrink(false);
        if let Some(top) = reveal {
            area = area.vertical_scroll_offset(top);
            self.reveal = None;
        }
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("groups"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let left = std::mem::take(&mut self.left);
        let mut renamed = None;
        area.show_viewport(&mut inner, |ui, seen| {
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
            let first = tops.partition_point(|top| *top <= seen.top()).saturating_sub(1);
            for (at, top) in left.iter().zip(&tops).skip(first) {
                if *top > seen.bottom() {
                    break;
                }
                let Some(group) = groups.get(*at) else { continue };
                let block = Rect::from_min_size(all.min + vec2(0.0, *top), vec2(all.width(), height(group.members.len())));
                if dragging && pointer.is_some_and(|at| rect.contains(at) && block.contains(at)) {
                    ui.painter().rect_filled(block, size::RADIUS, look.soft);
                    *over = Some(Target::Group(group.name.clone()));
                }
                let head = Rect::from_min_size(block.min, vec2(block.width(), HEAD)).shrink2(vec2(gap::XS, 0.0));
                // A group is often named like one of its glyphs, whose cell has the plain name.
                let response = ui.interact(head, ui.scope_id().with(("group", &group.name)), Sense::click());
                words_in(ui, head, &group.members.len().to_string(), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                let name = head.with_max_x(head.right() - 40.0);
                match self.renaming.as_mut().filter(|renaming| renaming.0 == group.name) {
                    Some((_, typed)) => renamed = rename_field(ui, name.shrink2(vec2(0.0, 2.0)), typed),
                    None => words(ui, name, &group.name, look.text),
                }
                let mut rename = response.double_clicked();
                context_menu(ui, &response, "Group in Kerning Groups", |ui| {
                    rename |= menu_row(ui, "Rename", true);
                    if menu_row(ui, "Delete Group", true) {
                        cx.run("kerning.deleteGroup", json!({ "side": side, "group": group.name }));
                    }
                });
                if rename && fresh(ui) {
                    self.renaming = Some((group.name.clone(), group.name.clone()));
                }
                let origin = pos2(block.left(), block.top() + HEAD);
                for (at, member) in group.members.iter().enumerate() {
                    let own = cells.rect(origin, at);
                    if own.top() - all.top() <= seen.bottom() && own.bottom() - all.top() >= seen.top() {
                        self.cell(ui, own, cx, doc, master, side, member, cells.named, &order, true);
                    }
                }
            }
            // A drag near the top or the bottom moves the list.
            if dragging && let Some(at) = pointer.filter(|at| rect.x_range().contains(at.x)) {
                let step = if (rect.top()..rect.top() + 32.0).contains(&at.y) {
                    12.0
                } else if (rect.bottom() - 32.0..rect.bottom()).contains(&at.y) {
                    -12.0
                } else {
                    0.0
                };
                if step != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, step));
                    ui.ctx().request_repaint();
                }
            }
        });
        self.left = left;

        if let Some(keep) = renamed
            && let Some((from, to)) = self.renaming.take()
        {
            let to = to.trim().trim_start_matches('@');
            if keep && !to.is_empty() && to != from {
                // The left side of a letter faces the pair where it is the second one.
                kern_pairs::rename_group(cx, "ltr", side != "left", &from, to);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn glyphs_pane(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &Cx<'_>,
        doc: &DocState,
        master: &str,
        side: &'static str,
        over: &mut Option<Target>,
    ) {
        if ui.input(|input| input.pointer.interact_pos()).is_some_and(|at| rect.contains(at)) {
            *over = Some(Target::Out);
        }
        let cells = Cells::new(rect.width(), self.size);
        let order = std::mem::take(&mut self.right);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("all"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let rows = order.len().div_ceil(cells.columns);
        ScrollArea::vertical().id_salt("all").auto_shrink(false).show_rows(&mut inner, cells.cell.y, rows, |ui, seen| {
            for row in seen {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), cells.cell.y), Sense::hover());
                for (column, name) in order.iter().skip(row.saturating_mul(cells.columns)).take(cells.columns).enumerate() {
                    self.cell(ui, cells.rect(line.min, column), cx, doc, master, side, name, cells.named, &order, false);
                }
            }
        });
        self.right = order;
    }

    /// One glyph. `order` is what a selection with Shift and a drag go along, `grouped` whether it stands among the groups.
    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &Cx<'_>,
        doc: &DocState,
        master: &str,
        side: &str,
        name: &str,
        named: bool,
        order: &[String],
        grouped: bool,
    ) {
        let Some(glyph) = doc.font.glyph(name) else { return };
        let cell =
            GlyphCell { glyph, chosen: self.picked.contains(name), current: false, named, more: &[], nameless: false, signs: Signs::default() };
        let response = cell.show(ui, rect, cx, master);
        if response.clicked() {
            let keys = ui.input(|input| input.modifiers);
            let place = |of: &str| order.iter().position(|own| own == of);
            if keys.shift
                && let Some((from, to)) = self.anchor.as_deref().and_then(place).zip(place(name))
            {
                self.picked.extend(order.iter().skip(from.min(to)).take(from.abs_diff(to) + 1).cloned());
            } else {
                if !keys.command {
                    self.picked.clear();
                    self.picked.insert(name.to_owned());
                } else if !self.picked.remove(name) {
                    self.picked.insert(name.to_owned());
                }
                self.anchor = Some(name.to_owned());
            }
        }
        if (response.secondary_clicked() || response.drag_started_by(PointerButton::Primary)) && !self.picked.contains(name) {
            self.picked.clear();
            self.picked.insert(name.to_owned());
            self.anchor = Some(name.to_owned());
        }
        if response.drag_started_by(PointerButton::Primary) {
            let glyphs = order.iter().filter(|own| self.picked.contains(*own)).cloned().collect();
            response.dnd_set_drag_payload(Dragged { glyphs, grouped });
        }
        context_menu(ui, &response, "Glyph in Kerning Groups", |ui| {
            let picked: Vec<String> = self.picked.iter().cloned().collect();
            if menu_row(ui, "New Group", true) {
                self.new_group(cx, side, &picked);
            }
            let any = picked.iter().any(|name| self.groups.iter().any(|group| group.members.contains(name))) || grouped;
            if menu_row(ui, "Remove from Group", any) {
                self.remove(cx, side, &picked);
            }
        });
    }

    /// The first of the dragged glyphs under the pointer, and how many there are.
    pub(super) fn preview(&self, ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, dragged: &Dragged) {
        let Some(at) = ui.input(|input| input.pointer.interact_pos()) else { return };
        let Some(first) = dragged.glyphs.first() else { return };
        let look = Look::of(ui);
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("kerning groups drag")));
        let card = Rect::from_min_size(at + vec2(10.0, 10.0), vec2(44.0, 44.0));
        painter.rect_filled(card, size::RADIUS, look.pane);
        painter.rect_stroke(card, size::RADIUS, look.rule(), egui::StrokeKind::Inside);
        cx.letters.paint_in(&painter, doc, first, master, card.shrink(6.0), look.ink);
        if dragged.glyphs.len() > 1 {
            let galley = painter.layout_no_wrap(dragged.glyphs.len().to_string(), FontId::proportional(size::SMALL), look.on_hold);
            let badge = Rect::from_center_size(card.right_top(), galley.size() + vec2(8.0, 4.0));
            painter.rect_filled(badge, badge.height() / 2.0, look.fill);
            painter.galley(badge.center() - galley.size() / 2.0, galley, look.on_hold);
        }
    }
}
