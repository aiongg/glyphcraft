//! 22.2.14 Kerning Groups: the groups of one side of the letters with their glyphs, and beside them all glyphs. Glyphs are
//! dragged onto a group, onto the place for a new group, or back to the right, out of their group.

mod panes;

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use egui::{Align, DragAndDrop, Key, Layout, Modifiers, Rect, UiBuilder, vec2};
use glyphcraft_kit::controls::{bare_slider, button, caption, escape, fresh, keys_free, search};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::segments;

/// The sides of a letter: the word on the button and that of the engine.
const SIDES: [(&str, &str); 2] = [("Left", "left"), ("Right", "right")];
/// The widths of the two switches in the top row.
const SWITCH: [f32; 2] = [140.0, 190.0];
/// The smallest and largest side of a cell.
const SIZES: std::ops::RangeInclusive<f64> = 40.0..=120.0;

struct Group {
    name: String,
    members: Vec<String>,
}

/// The glyphs that are dragged, and whether the drag began among the groups.
struct Dragged {
    glyphs: Vec<String>,
    grouped: bool,
}

/// Where dragged glyphs would go.
enum Target {
    Group(String),
    New,
    /// Back among all glyphs.
    Out,
}

pub struct Groups {
    side: usize,
    unassigned: bool,
    search: String,
    size: f32,
    list: Asked,
    from: Option<Rc<Value>>,
    groups: Rc<Vec<Group>>,
    /// The glyphs of the groups in `left`, one group after the other.
    members: Rc<Vec<String>>,
    /// The groups that the search leaves, by their places in `groups`, and the glyphs at the right.
    left: Vec<usize>,
    right: Vec<String>,
    /// `left` and `right` are to be made again.
    stale: bool,
    picked: BTreeSet<String>,
    /// Where a selection with Shift begins.
    anchor: Option<String>,
    /// The group whose name is being changed, and what is typed.
    renaming: Option<(String, String)>,
    /// The group to scroll to.
    reveal: Option<String>,
    /// A new group was asked for: the next list shows it.
    made: bool,
}

impl Default for Groups {
    fn default() -> Self {
        Groups {
            side: 0,
            unassigned: false,
            search: String::new(),
            size: 68.0,
            list: Asked::default(),
            from: None,
            groups: Rc::default(),
            members: Rc::default(),
            left: Vec::new(),
            right: Vec::new(),
            stale: true,
            picked: BTreeSet::new(),
            anchor: None,
            renaming: None,
            reveal: None,
            made: false,
        }
    }
}

impl Part for Groups {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.take_wish(ui, cx);
        let (Some(doc), Some(master)) = (cx.doc(), cx.master()) else { return };
        self.top(ui, cx);
        let Some(&(_, side)) = SIDES.get(self.side) else { return };
        self.read(ui, cx, side);
        if self.stale {
            self.narrow(doc);
        }
        ui.add_space(gap::S);
        let body = ui.available_rect_before_wrap();
        let (left, right) = body.split_left_right_at_x(body.left() + (body.width() * 0.45).max(180.0).min(body.width() * 0.6));
        ui.painter().vline(left.right(), body.y_range(), Look::of(ui).rule());
        let (right, foot) = right.split_top_bottom_at_y(right.bottom() - size::FOOT);

        let mut over = None;
        self.groups_pane(ui, left.with_max_x(left.right() - gap::S), cx, doc, master, side, &mut over);
        self.glyphs_pane(ui, right.with_min_x(right.left() + gap::S), cx, doc, master, side, &mut over);
        self.foot(ui, foot.with_min_x(foot.left() + gap::S));
        ui.allocate_rect(body, egui::Sense::hover());

        self.drop(ui, cx, doc, master, side, over);
        self.keys(ui, cx, side);
    }
}

impl Groups {
    fn new_group(&mut self, cx: &Cx<'_>, side: &str, glyphs: &[String]) {
        if !glyphs.is_empty() {
            cx.run("kerning.newGroup", json!({ "side": side, "glyphs": glyphs }));
            self.made = true;
        }
    }

    /// Shows the side and the group the window was opened for.
    fn take_wish(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some((side, group)) = &cx.stand.groups_at else { return };
        if !fresh(ui) {
            return;
        }
        let side = usize::from(*side == "right");
        if side != self.side {
            (self.side, self.stale) = (side, true);
        }
        if group.is_some() {
            self.search.clear();
            self.stale = true;
        }
        self.reveal.clone_from(group);
        cx.desk(|_, stand| stand.groups_at = None);
    }

    fn top(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        ui.horizontal(|ui| {
            let names: Vec<&str> = SIDES.iter().map(|side| side.0).collect();
            ui.allocate_ui(vec2(SWITCH[0], size::CONTROL), |ui| {
                if let Some(side) = segments(ui, "Side of the Letters", self.side, &names, SWITCH[0]) {
                    (self.side, self.stale, self.renaming) = (side, true, None);
                    self.picked.clear();
                }
            });
            let width = (ui.available_width() - SWITCH[1] - 160.0).clamp(80.0, 220.0);
            if search(ui, "Find Glyph", &mut self.search, false, width) {
                self.stale = true;
            }
            ui.allocate_ui(vec2(SWITCH[1], size::CONTROL), |ui| {
                if let Some(now) = segments(ui, "Glyphs at the Right", usize::from(self.unassigned), &["All", "Unassigned"], SWITCH[1]) {
                    (self.unassigned, self.stale) = (now == 1, true);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Suggest Groups…") {
                    cx.open("23.3.4");
                }
            });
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
        if std::mem::take(&mut self.made) {
            let before: HashSet<&str> = self.groups.iter().map(|group| group.name.as_str()).collect();
            self.reveal = groups.iter().find(|group| !before.contains(group.name.as_str())).map(|group| group.name.clone());
        }
        self.groups = Rc::new(groups);
        self.from = Some(answer.value);
        self.stale = true;
    }

    /// Makes the two lists again, for the search and *Unassigned*.
    fn narrow(&mut self, doc: &DocState) {
        self.stale = false;
        let typed = self.search.trim();
        let lower = typed.to_lowercase();
        // One character finds the glyph of that character; more find names that hold them.
        let one = typed.chars().next().filter(|_| typed.chars().count() == 1);
        let fits = |name: &str, codes: &[u32]| match one {
            Some(one) => name == typed || codes.contains(&u32::from(one)),
            None => lower.is_empty() || name.to_lowercase().contains(&lower),
        };
        let found: Option<HashSet<&str>> = (!typed.is_empty())
            .then(|| doc.font.glyphs.iter().filter(|glyph| fits(&glyph.name, &glyph.unicodes)).map(|glyph| &*glyph.name).collect());
        let found = |name: &str| found.as_ref().is_none_or(|found| found.contains(name));
        self.left = (0..self.groups.len())
            .filter(|at| {
                let Some(group) = self.groups.get(*at) else { return false };
                typed.is_empty() || group.name.to_lowercase().contains(&lower) || group.members.iter().any(|member| found(member))
            })
            .collect();
        let members = self.left.iter().filter_map(|at| self.groups.get(*at)).flat_map(|group| group.members.iter().cloned());
        self.members = Rc::new(members.collect());
        let grouped: HashSet<&str> = self.groups.iter().flat_map(|group| group.members.iter().map(String::as_str)).collect();
        let shown = doc.font.glyphs.iter().map(|glyph| &*glyph.name).filter(|name| found(name) && !(self.unassigned && grouped.contains(name)));
        self.right = shown.map(str::to_owned).collect();
    }

    fn foot(&mut self, ui: &mut Ui, rect: Rect) {
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)).id_salt("foot"));
        let selected = if self.picked.is_empty() { String::new() } else { format!("{} selected · ", self.picked.len()) };
        caption(&mut row, &format!("{selected}{} glyphs", self.right.len()));
        let mut end = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)).id_salt("foot.end"));
        if let Some(size) = bare_slider(&mut end, "Size of the Cells", f64::from(self.size), SIZES, 110.0) {
            self.size = size as f32;
        }
    }

    fn drop(&mut self, ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, side: &'static str, over: Option<Target>) {
        let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        self.preview(ui, cx, doc, master, &dragged);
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
                }
            }
            Some(Target::New) => self.new_group(cx, side, &dragged.glyphs),
            Some(Target::Out) if dragged.grouped => self.remove(cx, side, &dragged.glyphs),
            _ => {}
        }
    }

    /// Takes the glyphs that are in a group out of it.
    fn remove(&self, cx: &Cx<'_>, side: &str, glyphs: &[String]) {
        let grouped: HashSet<&String> = self.groups.iter().flat_map(|group| group.members.iter()).collect();
        let glyphs: Vec<&String> = glyphs.iter().filter(|glyph| grouped.contains(glyph)).collect();
        if !glyphs.is_empty() {
            cx.run(setter(side), json!({ "glyphs": glyphs, "group": Value::Null }));
        }
    }

    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, side: &str) {
        if self.picked.is_empty() || self.renaming.is_some() || !fresh(ui) || !keys_free(ui) {
            return;
        }
        if escape(ui) {
            self.picked.clear();
            return;
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete) || input.consume_key(Modifiers::NONE, Key::Backspace)) {
            let picked: Vec<String> = self.picked.iter().cloned().collect();
            self.remove(cx, side, &picked);
        }
    }
}

/// The command that puts glyphs into a group of `side`, or takes them out.
fn setter(side: &str) -> &'static str {
    if side == "left" { "kerning.setLeftGroup" } else { "kerning.setRightGroup" }
}
