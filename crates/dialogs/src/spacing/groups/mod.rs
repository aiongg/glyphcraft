//! 22.2.14 Kerning Groups: a row for each group of one side of the letters, and beside them the glyphs without a group, or
//! all. Glyphs are dragged onto a row, onto the place for a new group, or back to the right, out of their group.

mod read;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use egui::{
    Align, Align2, DragAndDrop, Event, FontId, Id, Key, LayerId, Layout, Modifiers, Order, Rect, Shape, Stroke, StrokeKind, UiBuilder, pos2, vec2,
};
use glyphcraft_kit::controls::{button, field_escape, fresh, icon_button, longer, no_cut, search, words_in};
use glyphcraft_kit::engine::cmd::KERNING_GROUP_FORMAT;
use glyphcraft_kit::menu::{menu_row, submenu};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Direction, Label, Look, Part, Ui, Value, Way, count, gap, json, own, size, way};
use glyphcraft_widgets::blocks::{Drawn, Edge, GridSaid, GroupRow, GroupRows, LetterGrid, RowSaid, segments, side_switch, whole_glyph};
use glyphcraft_widgets::{Asked, kern_pairs};

use read::Group;

/// The side of a letter in the engine's word, in the order of the switch: for the first glyph of a pair it is its right one
/// in a line and its bottom in a column, and the other way round.
const SIDES: [&str; 4] = ["right", "left", "bottom", "top"];
/// The first of the sides in [`SIDES`] that are of columns.
const COLUMNS: usize = 2;
/// The row at the top, the foot, the row over the glyphs at the right, and how wide the right part is.
const TOP: f32 = 46.0;
const FOOT: f32 = 34.0;
const HEAD: f32 = 38.0;
const RIGHT: f32 = 300.0;
/// The place for a new group at the foot of the list while something is dragged.
const NEW: f32 = 44.0;

/// The glyphs that are dragged, and whether the drag began among the groups.
struct Dragged {
    glyphs: Vec<String>,
    grouped: bool,
}

/// Where dragged glyphs would go.
enum Target {
    Group(String),
    New,
    /// Back among the glyphs.
    Out,
}

/// What the lists were made from: the font and its state, the master and the side.
type Stamp = (u64, u64, String, usize);

#[derive(Default)]
pub struct Groups {
    /// The place in [`SIDES`].
    side: usize,
    /// All glyphs at the right, not only those without a group.
    all: bool,
    search: String,
    list: Asked,
    from: Option<Rc<Value>>,
    groups: Vec<Group>,
    /// The rows that the search leaves, the glyphs at the right and the group of each that has one.
    rows: Vec<GroupRow>,
    grid: Vec<String>,
    tags: HashMap<String, String>,
    made_from: Option<Stamp>,
    /// `rows` and `grid` are to be made again.
    stale: bool,
    chosen: Option<String>,
    /// The groups whose rows a person folded.
    closed: BTreeSet<String>,
    /// The glyphs in hand, and the group whose row they were taken in; `None` among those at the right.
    picked: BTreeSet<String>,
    picked_in: Option<String>,
    /// Where a selection with Shift begins.
    anchor: Option<String>,
    /// The group whose name is being changed, and what is typed.
    renaming: Option<(String, String)>,
    /// The group to scroll to.
    reveal: Option<String>,
    /// For how many frames of the list it was scrolled there.
    settled: u8,
    /// A new group was asked for: the next list shows it.
    new_asked: bool,
}

impl Part for Groups {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.take_wish(ui, cx);
        let (Some(doc), Some(master)) = (cx.doc(), cx.master()) else { return };
        let look = Look::of(ui);
        // Its parts go to the edges of the window.
        let inside = ui.max_rect();
        let whole = inside.expand(gap::m());
        let (top, rest) = whole.split_top_bottom_at_y(whole.top() + size::row(TOP));
        let (body, foot) = rest.split_top_bottom_at_y(rest.bottom() - size::row(FOOT));
        self.top(ui, cx, top.shrink2(vec2(gap::l(), 0.0)));
        let Some(&side) = SIDES.get(self.side) else { return };
        self.read(ui, cx, side);
        let stamp = (doc.id, doc.revision, master.to_owned(), self.side);
        if self.stale || self.made_from.as_ref() != Some(&stamp) {
            self.narrow(doc, master, side);
            self.made_from = Some(stamp);
        }

        let right = RIGHT.min(body.width() * 0.45);
        let (left, right) = body.split_left_right_at_x(body.right() - right);
        let way = Way::of(body);
        let (between, left, right) = (way.x(left.right()), way.rect(left), way.rect(right));
        let dragged = DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|_| !row_drag_given_up(ui));
        let mut over = None;
        self.list_pane(ui, left, cx, side, dragged.is_some(), &mut over);
        self.glyph_pane(ui, right, cx, side, &mut over);
        for y in [body.top(), body.bottom()] {
            ui.painter().hline(body.x_range(), y, Stroke::new(1.0, look.line));
        }
        ui.painter().vline(between, body.y_range(), Stroke::new(1.0, look.line));
        self.foot(ui, foot.shrink2(vec2(gap::m(), 0.0)), cx, side);
        ui.allocate_rect(inside, egui::Sense::hover());

        if let Some(dragged) = dragged {
            self.drop(ui, cx, side, &dragged, over);
        }
        self.keys(ui, cx, side);
    }
}

impl Groups {
    /// Shows the side and the group the window was opened for.
    fn take_wish(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some((side, group)) = &cx.stand.groups_at else { return };
        if !fresh(ui) {
            return;
        }
        let side = SIDES.iter().position(|own| own == side).unwrap_or(0);
        if side != self.side {
            self.turn(side);
        }
        if group.is_some() {
            self.search.clear();
            self.stale = true;
            self.chosen.clone_from(group);
        }
        self.reveal.clone_from(group);
        cx.desk(|_, stand| stand.groups_at = None);
    }

    fn turn(&mut self, side: usize) {
        (self.side, self.stale, self.renaming, self.chosen) = (side, true, None, None);
        self.picked.clear();
        self.picked_in = None;
        self.closed.clear();
    }

    fn top(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect) {
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(way::from_start(Align::Center)).id_salt("top"));
        row.spacing_mut().item_spacing.x = gap::xs();
        if let Some(side) = side_switch(&mut row, self.side, self.side >= COLUMNS || has_columns(cx)) {
            self.turn(side);
        }
        row.add_space(gap::m());
        let width = (row.available_width() - 180.0 - longer(&row, &[Label::from("Suggest Groups…")])).clamp(80.0, 230.0);
        if search(&mut row, "Find", &mut self.search, false, width) {
            self.stale = true;
        }
        row.with_layout(way::from_end(Align::Center), |ui| {
            // Groups are suggested for the sides of a line.
            if self.side < COLUMNS && button(ui, "Suggest Groups…") {
                cx.open("23.3.4");
            }
        });
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str) {
        let Some(answer) = self.list.get(ui, cx, "kerning.listGroups", &json!({ "side": side })) else { return };
        // An answer of the other side can still be there for a frame.
        if answer.asked.get("side").and_then(Value::as_str) != Some(side) || self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let listed = answer["groups"].as_array().into_iter().flatten();
        let groups = listed.filter_map(|group| {
            let members = group["members"].as_array().into_iter().flatten();
            Some(Group { name: group["name"].as_str()?.to_owned(), members: members.filter_map(Value::as_str).map(str::to_owned).collect() })
        });
        let groups: Vec<Group> = groups.collect();
        if std::mem::take(&mut self.new_asked) {
            let before: HashSet<&str> = self.groups.iter().map(|group| group.name.as_str()).collect();
            let new = groups.iter().find(|group| !before.contains(group.name.as_str())).map(|group| group.name.clone());
            if new.is_some() {
                self.reveal.clone_from(&new);
                self.chosen = new;
                self.picked.clear();
                self.picked_in = None;
            }
        }
        self.groups = groups;
        self.from = Some(answer.value);
        self.stale = true;
    }

    fn list_pane(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, side: &str, dragging: bool, over: &mut Option<Target>) {
        let look = Look::of(ui);
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let (list, new) = if dragging { rect.split_top_bottom_at_y(rect.bottom() - NEW) } else { (rect, Rect::NOTHING) };
        if self.rows.is_empty() {
            ui.painter().rect_filled(rect, 0.0, look.paper);
            let wide = 160.0 + longer(ui, &[Label::from("Suggest Groups…"), Label::from("No groups found")]);
            let line = Rect::from_center_size(list.center(), vec2(wide.min(list.width()).max(160.0), size::control()));
            if self.groups.is_empty() && self.from.is_some() {
                let mut middle = ui.new_child(UiBuilder::new().max_rect(line).layout(Layout::top_down(Align::Center)).id_salt("none"));
                if self.side < COLUMNS && button(&mut middle, "Suggest Groups…") {
                    cx.open("23.3.4");
                }
            } else if !self.groups.is_empty() {
                words_in(ui, line, "No groups found", FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
            }
        } else {
            let renaming = self.renaming.as_mut().map(|(name, typed)| (name.as_str(), typed));
            let block = GroupRows {
                rows: &self.rows,
                heading: "Pairs",
                edge: edge(side),
                closed: &self.closed,
                chosen: self.chosen.as_deref(),
                picked: &self.picked,
                picked_in: self.picked_in.as_deref(),
                reveal: self.reveal.as_deref(),
                renaming,
                dragging,
            };
            let (groups, rows) = (&self.groups, &self.rows);
            let mut wanted = None;
            let (said, row) = block.show(ui, list, Drawn::of(cx), |ui, at, glyph| {
                let Some(name) = rows.get(at).map(|row| row.name.as_str()) else { return };
                if let Some(glyph) = glyph
                    && menu_row(ui, "Remove from Group", true)
                {
                    wanted = Some(Wanted::Out(glyph.to_owned()));
                }
                if menu_row(ui, "Rename", true) {
                    wanted = Some(Wanted::Rename(name.to_owned()));
                }
                if groups.len() > 1 {
                    submenu(ui, "Merge Into", |ui| {
                        for other in groups.iter().filter(|other| other.name != name) {
                            if menu_row(ui, own(format!("@{}", other.name)), true) {
                                wanted = Some(Wanted::Merge(name.to_owned(), other.name.clone()));
                            }
                        }
                    });
                }
                if menu_row(ui, "Delete Group", true) {
                    wanted = Some(Wanted::Delete(name.to_owned()));
                }
            });
            // A window just opened has no list yet, and then not its height: the wish is kept for some frames that show it.
            if self.reveal.is_some() && !self.rows.is_empty() {
                self.settled = self.settled.saturating_add(u8::from(fresh(ui)));
                if self.settled < 3 {
                    ui.ctx().request_repaint();
                } else {
                    (self.reveal, self.settled) = (None, 0);
                }
            }
            if let Some(row) = row.and_then(|at| self.rows.get(at)) {
                *over = Some(Target::Group(row.name.clone()));
            }
            for said in said {
                self.row_said(ui, cx, side, said);
            }
            match wanted {
                Some(Wanted::Out(glyph)) => {
                    let glyphs = if self.picked.contains(&glyph) { self.picked.iter().cloned().collect() } else { vec![glyph] };
                    self.remove(cx, side, &glyphs);
                }
                Some(Wanted::Rename(name)) => self.renaming = Some((name.clone(), name)),
                // The name of another group asks whether to merge the two.
                Some(Wanted::Merge(from, into)) => kern_pairs::rename_group(cx, direction(side), first(side), &from, &into),
                Some(Wanted::Delete(name)) => cx.run("kerning.deleteGroup", json!({ "side": side, "group": name })),
                None => {}
            }
        }
        if dragging {
            let on = pointer.is_some_and(|at| new.contains(at));
            ui.painter().rect_filled(new, 0.0, if on { look.soft } else { look.paper });
            let new = new.shrink(gap::s());
            let corners = [new.left_top(), new.right_top(), new.right_bottom(), new.left_bottom(), new.left_top()];
            ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(1.0, if on { look.hold } else { look.quiet }), 4.0, 4.0));
            words_in(ui, new, "+", FontId::proportional(20.0), if on { look.hold } else { look.quiet }, Align2::CENTER_CENTER);
            if on {
                *over = Some(Target::New);
            }
        }
    }

    fn row_said(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str, said: RowSaid) {
        let name = |rows: &[GroupRow], at: usize| rows.get(at).map(|row| row.name.clone());
        match said {
            RowSaid::Chosen(at) => {
                self.chosen = name(&self.rows, at);
                self.picked.clear();
                self.picked_in = None;
            }
            RowSaid::Open(at, open) => {
                if let Some(name) = name(&self.rows, at) {
                    if open {
                        self.closed.remove(&name);
                    } else {
                        self.closed.insert(name);
                    }
                }
            }
            RowSaid::Clicked(at, glyph) => self.take(ui, at, &glyph),
            // The second button keeps a selection that the glyph is part of.
            RowSaid::Menued(at, glyph) => {
                let own = self.rows.get(at).is_some_and(|row| self.picked_in.as_ref() == Some(&row.name));
                if !own || !self.picked.contains(&glyph) {
                    self.take(ui, at, &glyph);
                }
            }
            RowSaid::Dragged(at, glyph) => {
                let Some(row) = self.rows.get(at) else { return };
                if self.picked_in.as_ref() != Some(&row.name) || !self.picked.contains(&glyph) {
                    self.picked.clear();
                    self.picked.insert(glyph.clone());
                    self.picked_in = Some(row.name.clone());
                    self.anchor = Some(glyph.clone());
                }
                let order = row.shown.iter().chain(&row.folded);
                let glyphs = order.filter(|own| self.picked.contains(*own)).cloned().collect();
                DragAndDrop::set_payload(ui.ctx(), Dragged { glyphs, grouped: true });
            }
            RowSaid::Rename(at) => {
                if let Some(name) = name(&self.rows, at).filter(|_| fresh(ui)) {
                    self.renaming = Some((name.clone(), name));
                }
            }
            RowSaid::Renamed(keep) => {
                let Some((from, to)) = self.renaming.take() else { return };
                let to = to.trim().trim_start_matches('@');
                if keep && !to.is_empty() && to != from {
                    // The left side of a letter faces the pair where it is the second one.
                    kern_pairs::rename_group(cx, direction(side), first(side), &from, to);
                    self.chosen = Some(to.to_owned());
                }
            }
        }
    }

    /// A click on a letter of the row at `at`.
    fn take(&mut self, ui: &Ui, at: usize, glyph: &str) {
        let Some(row) = self.rows.get(at) else { return };
        let order: Vec<String> = row.shown.iter().chain(&row.folded).cloned().collect();
        let group = row.name.clone();
        self.chosen = Some(group.clone());
        if self.picked_in.as_ref() != Some(&group) {
            self.picked.clear();
            self.picked_in = Some(group);
        }
        self.pick(ui, glyph, &order);
    }

    /// A click on a glyph: ⇧ takes those from the last one, ⌘ takes or leaves one.
    fn pick(&mut self, ui: &Ui, name: &str, order: &[String]) {
        let keys = ui.input(|input| input.modifiers);
        let place = |of: &str| order.iter().position(|own| own == of);
        if keys.shift
            && let Some((from, to)) = self.anchor.as_deref().and_then(place).zip(place(name))
        {
            self.picked.extend(order.iter().skip(from.min(to)).take(from.abs_diff(to) + 1).cloned());
            return;
        }
        if !keys.command {
            self.picked.clear();
            self.picked.insert(name.to_owned());
        } else if !self.picked.remove(name) {
            self.picked.insert(name.to_owned());
        }
        self.anchor = Some(name.to_owned());
    }

    fn glyph_pane(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, side: &str, over: &mut Option<Target>) {
        let look = Look::of(ui);
        if ui.input(|input| input.pointer.interact_pos()).is_some_and(|at| rect.contains(at)) {
            *over = Some(Target::Out);
        }
        let (head, grid) = rect.split_top_bottom_at_y(rect.top() + size::row(HEAD));
        let mut row =
            ui.new_child(UiBuilder::new().max_rect(head.shrink2(vec2(gap::m(), 0.0))).layout(way::from_start(Align::Center)).id_salt("head"));
        // Both are as wide as the longer one, and the count stands at the end of the row.
        let wide = 150.0 + 2.0 * longer(&row, &[Label::from("No Group"), Label::from("All")]);
        let wide = wide.min(row.available_width() - size::CODE).max(150.0);
        if let Some(now) = segments(&mut row, "Glyphs at the Right", usize::from(self.all), &["No Group", "All"], wide) {
            (self.all, self.stale) = (now == 1, true);
            if self.picked_in.is_none() {
                self.picked.clear();
            }
        }
        words_in(
            ui,
            head.shrink2(vec2(gap::m(), 0.0)),
            own(self.grid.len().to_string()),
            FontId::proportional(size::SMALL),
            look.quiet,
            Align2::RIGHT_CENTER,
        );
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, look.line));

        let here = self.picked_in.is_none();
        let block = LetterGrid { names: &self.grid, tags: &self.tags, picked: &self.picked, here, edge: edge(side) };
        let (picked, tags) = (&self.picked, &self.tags);
        let mut wanted = None;
        let said = block.show(ui, grid.with_min_y(head.bottom() + 1.0), Drawn::of(cx), |ui| {
            if menu_row(ui, "New Group", here && !picked.is_empty()) {
                wanted = Some(true);
            }
            let grouped = self.groups.iter().any(|group| group.members.iter().any(|member| picked.contains(member)));
            if menu_row(ui, "Remove from Group", grouped && !tags.is_empty()) {
                wanted = Some(false);
            }
        });
        for said in said {
            let (name, drag) = match &said {
                GridSaid::Clicked(name) | GridSaid::Turned(name) => (name, false),
                GridSaid::Menued(name) => (name, false),
                GridSaid::Dragged(name) => (name, true),
            };
            if self.picked_in.take().is_some() {
                self.picked.clear();
            }
            match said {
                GridSaid::Turned(_) => {
                    if !self.picked.remove(name) {
                        self.picked.insert(name.clone());
                    }
                }
                GridSaid::Clicked(_) => {
                    let order = std::mem::take(&mut self.grid);
                    self.pick(ui, name, &order);
                    self.grid = order;
                }
                GridSaid::Menued(_) | GridSaid::Dragged(_) => {
                    if !self.picked.contains(name) {
                        self.picked.clear();
                        self.picked.insert(name.clone());
                        self.anchor = Some(name.clone());
                    }
                }
            }
            if drag {
                let glyphs = self.grid.iter().filter(|own| self.picked.contains(*own)).cloned().collect();
                DragAndDrop::set_payload(ui.ctx(), Dragged { glyphs, grouped: false });
            }
        }
        match wanted {
            Some(true) => self.new_group(cx, side),
            Some(false) => {
                let picked: Vec<String> = self.picked.iter().cloned().collect();
                self.remove(cx, side, &picked);
            }
            None => {}
        }
    }

    fn foot(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, side: &str) {
        let look = Look::of(ui);
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(way::from_start(Align::Center)).id_salt("foot"));
        let can_make = self.picked_in.is_none() && !self.picked.is_empty();
        if icon_button(&mut row, "plus", "New Group", can_make) {
            self.new_group(cx, side);
        }
        let chosen = self.chosen.clone().filter(|chosen| self.rows.iter().any(|row| &row.name == chosen));
        if icon_button(&mut row, "minus", "Delete Group", chosen.is_some())
            && let Some(group) = chosen
        {
            cx.run("kerning.deleteGroup", json!({ "side": side, "group": group }));
        }
        let words = count!(self.groups.len(), "{n} group", "{n} groups");
        words_in(ui, rect.shrink2(vec2(gap::xs(), 0.0)), words, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
    }

    /// A new group of the glyphs in hand at the right.
    fn new_group(&mut self, cx: &Cx<'_>, side: &str) {
        let glyphs: Vec<String> = self.grid.iter().filter(|name| self.picked.contains(*name)).cloned().collect();
        self.make_group(cx, side, &glyphs);
    }

    fn make_group(&mut self, cx: &Cx<'_>, side: &str, glyphs: &[String]) {
        if !glyphs.is_empty() {
            cx.run("kerning.newGroup", json!({ "side": side, "glyphs": glyphs }));
            self.new_asked = true;
        }
    }

    fn drop(&mut self, ui: &Ui, cx: &Cx<'_>, side: &'static str, dragged: &Dragged, over: Option<Target>) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        preview(ui, cx, dragged);
        if !ui.input(|input| input.pointer.any_released()) || !fresh(ui) {
            return;
        }
        DragAndDrop::clear_payload(ui.ctx());
        match over {
            Some(Target::Group(name)) => {
                let members = self.groups.iter().find(|group| group.name == name).map(|group| group.members.as_slice()).unwrap_or_default();
                let glyphs: Vec<&String> = dragged.glyphs.iter().filter(|glyph| !members.contains(glyph)).collect();
                if !glyphs.is_empty() {
                    cx.run(setter(side), json!({ "glyphs": glyphs, "group": name }));
                    self.chosen = Some(name);
                    self.picked.clear();
                    self.picked_in = None;
                }
            }
            Some(Target::New) => self.make_group(cx, side, &dragged.glyphs),
            Some(Target::Out) if dragged.grouped => self.remove(cx, side, &dragged.glyphs),
            _ => {}
        }
    }

    /// Takes the glyphs that are in a group out of it.
    fn remove(&mut self, cx: &Cx<'_>, side: &str, glyphs: &[String]) {
        let grouped: HashSet<&String> = self.groups.iter().flat_map(|group| group.members.iter()).collect();
        let glyphs: Vec<&String> = glyphs.iter().filter(|glyph| grouped.contains(glyph)).collect();
        if !glyphs.is_empty() {
            cx.run(setter(side), json!({ "glyphs": glyphs, "group": Value::Null }));
            self.picked.clear();
            self.picked_in = None;
        }
    }

    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str) {
        self.clipboard(ui, cx, side);
        // The list and the grid have the keys themselves: only a field takes these away.
        if self.picked.is_empty() || self.renaming.is_some() || !fresh(ui) || ui.ctx().text_edit_focused() {
            return;
        }
        if field_escape(ui) {
            self.picked.clear();
            return;
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete) || input.consume_key(Modifiers::NONE, Key::Backspace)) {
            let picked: Vec<String> = self.picked.iter().cloned().collect();
            self.remove(cx, side, &picked);
        }
    }
}

impl Groups {
    /// Copy takes the name of the chosen group; Paste puts the picked glyphs into the group that was copied.
    fn clipboard(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str) {
        if self.renaming.is_some() || !fresh(ui) || ui.ctx().text_edit_focused() {
            return;
        }
        no_cut(ui);
        for event in ui.input(|input| input.events.clone()) {
            match event {
                Event::Copy => {
                    if let Some(name) = &self.chosen {
                        ui.ctx().copy_text(json!({ "format": KERNING_GROUP_FORMAT, "side": side, "name": name }).to_string());
                        let said = format!("Copied @{name}");
                        cx.say(said);
                    }
                }
                Event::Paste(text) => {
                    let copied: Option<Value> = serde_json::from_str(&text).ok().filter(|copied: &Value| copied["format"] == KERNING_GROUP_FORMAT);
                    if let Some(name) = copied.as_ref().and_then(|copied| copied["name"].as_str())
                        && !self.picked.is_empty()
                    {
                        let picked: Vec<String> = self.picked.iter().cloned().collect();
                        cx.run(setter(side), json!({ "glyphs": picked, "group": name }));
                        self.picked.clear();
                        self.picked_in = None;
                    }
                }
                _ => {}
            }
        }
    }
}

/// What a row of a context menu asks for.
enum Wanted {
    Out(String),
    Rename(String),
    Merge(String, String),
    Delete(String),
}

/// The first of the dragged glyphs at the pointer, and how many others there are.
fn preview(ui: &Ui, cx: &Cx<'_>, dragged: &Dragged) {
    let (Some(doc), Some(master)) = (cx.doc(), cx.master()) else { return };
    let Some(at) = ui.input(|input| input.pointer.interact_pos()) else { return };
    let Some(first) = dragged.glyphs.first() else { return };
    let look = Look::of(ui);
    let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("kerning groups drag")));
    let room = Rect::from_center_size(at - vec2(14.0, 8.0), vec2(52.0, 56.0));
    whole_glyph(&painter, Drawn { letters: cx.letters, doc, master }, first, room, look.ink);
    if dragged.glyphs.len() > 1 {
        let words = format!("+{}", dragged.glyphs.len() - 1);
        let galley = painter.layout_no_wrap(words, FontId::proportional(size::SMALL), look.on_hold);
        let badge = Rect::from_min_size(pos2(at.x + 10.0, at.y - 22.0), galley.size() + vec2(10.0, 4.0));
        painter.rect(badge, badge.height() / 2.0, look.fill, Stroke::NONE, StrokeKind::Inside);
        painter.galley(badge.center() - galley.size() / 2.0, galley, look.on_hold);
    }
}

/// The command that puts glyphs into a group of `side`, or takes them out.
fn setter(side: &str) -> &'static str {
    match side {
        "left" => "kerning.setLeftGroup",
        "right" => "kerning.setRightGroup",
        "top" => "kerning.setTopGroup",
        _ => "kerning.setBottomGroup",
    }
}

/// The writing direction whose pairs the groups of `side` are for.
/// The edge of a letter that meets the neighbor, for a side in the engine's word.
fn edge(side: &str) -> Edge {
    match side {
        "right" => Edge::Right,
        "bottom" => Edge::Bottom,
        "top" => Edge::Top,
        _ => Edge::Left,
    }
}

fn direction(side: &str) -> &'static str {
    if matches!(side, "top" | "bottom") { "vertical" } else { "ltr" }
}

/// Whether `side` is the one of the first glyph of a pair.
fn first(side: &str) -> bool {
    matches!(side, "right" | "bottom")
}

/// Whether columns are at hand: the tab stands in them, or the font has kerning or groups for them.
fn has_columns(cx: &Cx<'_>) -> bool {
    cx.tab().is_some_and(|tab| tab.direction == Direction::TopToBottom)
        || cx.font().is_some_and(|font| {
            !font.kerning.vertical.is_empty() || font.glyphs.iter().any(|g| g.kern_groups.top.is_some() || g.kern_groups.bottom.is_some())
        })
}
