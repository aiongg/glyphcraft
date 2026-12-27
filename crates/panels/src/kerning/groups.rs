//! The kerning groups of one side of the letters, each with its letters. A letter dragged onto a group joins it; a double
//! click on a name changes it.

use std::rc::Rc;

use egui::{Align2, CursorIcon, DragAndDrop, FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, rename_field, segments, words, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Value, gap, icons, json, size};
use glyphcraft_widgets::Asked;

use super::Dragged;

/// The height of a row: a group's name, or some of its letters.
const ROW: f32 = 28.0;
/// The width of a letter at least; the letters of a row share its width.
const CELL: f32 = 28.0;
/// The sides of a letter as the panel names them, with the engine's word and the icon of its groups.
const SIDES: [(&str, &str, &str); 2] = [("Left Side", "left", "kern-group-left"), ("Right Side", "right", "kern-group-right")];

struct Group {
    name: String,
    members: Vec<String>,
}

enum Row {
    Name(usize),
    /// A group and the range of its members shown in this row.
    Letters(usize, usize, usize),
}

#[derive(Default)]
pub struct Groups {
    side: usize,
    list: Asked,
    from: Option<Rc<Value>>,
    groups: Vec<Group>,
    rows: Vec<Row>,
    /// The letters in a row of `rows`.
    columns: usize,
    /// The group whose name is being changed, and what is typed.
    renaming: Option<(String, String)>,
}

impl Groups {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let names: Vec<&str> = SIDES.iter().map(|side| side.0).collect();
        let width = ui.available_width();
        if let Some(side) = segments(ui, "Side of the Letters", self.side, &names, width) {
            self.side = side;
            self.renaming = None;
        }
        let Some(&(_, side, icon)) = SIDES.get(self.side) else { return };
        self.read(ui, cx, side);
        if self.groups.is_empty() {
            if self.from.is_some() {
                ui.label(egui::RichText::new("No groups on this side").color(Look::of(ui).quiet));
            }
            return;
        }
        let room = ui.available_width();
        let columns = (((room - 2.0 * gap::S) / CELL) as usize).max(1);
        if columns != self.columns {
            self.columns = columns;
            self.rows = rows(&self.groups, columns);
        }
        let dragging = DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx());
        if dragging {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // The group under a dragged letter, and one that was dropped there.
        let mut over = None;
        let mut renamed = None;
        ScrollArea::vertical().id_salt("groups").auto_shrink(false).show_rows(ui, ROW, self.rows.len(), |ui, seen| {
            for row in self.rows.iter().skip(seen.start).take(seen.len()) {
                let (rect, response) = ui.allocate_exact_size(vec2(room, ROW), Sense::click());
                let look = Look::of(ui);
                let (at, range) = match row {
                    Row::Name(at) => (*at, None),
                    Row::Letters(at, from, to) => (*at, Some((*from, *to))),
                };
                let Some(group) = self.groups.get(at) else { continue };
                if dragging && ui.rect_contains_pointer(rect) {
                    over = Some(at);
                }
                if dragging && ui.data(|data| data.get_temp::<usize>(ui.scope_id().with("over"))) == Some(at) {
                    ui.painter().rect_filled(rect, 0.0, look.soft);
                }
                let inner = rect.shrink2(vec2(gap::S, 0.0));
                let Some((from, to)) = range else {
                    icons::paint(ui.painter(), pos2(inner.left() + 8.0, inner.center().y), icon, 16.0, look.quiet);
                    let count = group.members.len().to_string();
                    words_in(ui, inner, &count, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                    let name = inner.with_min_x(inner.left() + 16.0 + gap::S).with_max_x(inner.right() - 28.0);
                    match self.renaming.as_mut().filter(|renaming| renaming.0 == group.name) {
                        Some((_, typed)) => {
                            if let Some(keep) = rename_field(ui, name.shrink2(vec2(0.0, 3.0)), typed) {
                                renamed = Some(keep);
                            }
                        }
                        None => words(ui, name, &group.name, look.text),
                    }
                    let mut rename = response.double_clicked();
                    context_menu(ui, &response, "Row in Kerning", |ui| rename |= menu_row(ui, "Rename", true));
                    if rename && fresh(ui) {
                        self.renaming = Some((group.name.clone(), group.name.clone()));
                    }
                    continue;
                };
                let Some((doc, master)) = cx.doc().zip(cx.master()) else { continue };
                let side = (inner.width() / columns as f32).max(1.0);
                for (column, member) in group.members.iter().skip(from).take(to - from).enumerate() {
                    let cell = Rect::from_min_size(pos2(inner.left() + column as f32 * side, rect.top()), vec2(side, ROW));
                    let response = ui.interact(cell, ui.scope_id().with((at, from + column)), Sense::click_and_drag());
                    if response.hovered() && !dragging {
                        ui.painter().rect_filled(cell, size::RADIUS, look.hover);
                    }
                    cx.letters.paint_in(ui.painter(), doc, member, master, cell, look.ink);
                    response.dnd_set_drag_payload(Dragged(vec![member.clone()]));
                    response.on_hover_text(member);
                }
            }
        });

        // Painted a frame later, since the rows of the group above the pointer are drawn before it is found.
        let id = ui.scope_id().with("over");
        ui.data_mut(|data| {
            data.remove::<usize>(id);
            if let Some(over) = over {
                data.insert_temp(id, over);
            }
        });
        if let Some(group) = over.and_then(|at| self.groups.get(at))
            && ui.input(|input| input.pointer.any_released())
            && fresh(ui)
            && let Some(dragged) = DragAndDrop::take_payload::<Dragged>(ui.ctx())
        {
            let glyphs: Vec<&String> = dragged.0.iter().filter(|name| !group.members.contains(name)).collect();
            if !glyphs.is_empty() {
                let command = if side == "left" { "kerning.setLeftGroup" } else { "kerning.setRightGroup" };
                cx.run(command, json!({"glyphs": glyphs, "group": group.name}));
            }
        }
        if let Some(keep) = renamed
            && let Some((from, to)) = self.renaming.take()
        {
            let to = to.trim().trim_start_matches('@');
            if keep && !to.is_empty() && to != from {
                // The engine names a group by the column of the pair list: the left side of a letter faces the pair where it
                // is the right one.
                let column = if side == "left" { "right" } else { "left" };
                cx.run("kerning.renameGroup", json!({"side": column, "from": from, "to": to, "scope": "font", "direction": "ltr"}));
            }
        }
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str) {
        // A drag changes the font in each step, and the list would be made anew each time.
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let Some(answer) = self.list.get(ui, cx, "kerning.listGroups", &json!({"side": side})) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let listed = answer["groups"].as_array().into_iter().flatten();
        self.groups = listed
            .filter_map(|group| {
                let members = group["members"].as_array().into_iter().flatten();
                Some(Group { name: group["name"].as_str()?.to_owned(), members: members.filter_map(Value::as_str).map(str::to_owned).collect() })
            })
            .collect();
        self.rows = rows(&self.groups, self.columns.max(1));
        self.from = Some(answer.value);
    }
}

fn rows(groups: &[Group], columns: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        rows.push(Row::Name(at));
        let mut from = 0;
        while from < group.members.len() {
            let to = from.saturating_add(columns.max(1)).min(group.members.len());
            rows.push(Row::Letters(at, from, to));
            from = to;
        }
    }
    rows
}
