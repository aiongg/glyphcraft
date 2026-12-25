//! The list of the groups of a side: first the glyphs without one, then every group with its members and their number, and
//! with its name where that is not the name of the glyph it goes by. A search finds a group by its name or any member.
//! Glyphs that are dragged here go into the group under the pointer.

use std::rc::Rc;
use std::sync::Arc;

use craft_ext::ui::runtime::shown::passes;
use egui::style::ScrollAnimation;
use egui::{Key, Rect, Response, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::Kern;
use super::super::panel::{over_foot, room};
use super::{Act, GroupWords, Page};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, IconButton, MenuRow, Row, RowTurn, Section, Segment, Strip, StripPick};
use crate::places::kit::{self, Icon, Way, icon};
use crate::places::properties::p28_groups::{Both, Group, LEAD, Pick, draw_others, others, picture};
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, part, size};
use crate::places::used::{self, Thing};

/// How near the upper or the lower end of the list the pointer scrolls it while glyphs are dragged, and how far in a pass.
const EDGE: f32 = 24.0;
const PULL: f32 = 10.0;
/// The width of the popover with a glyph to choose, and most glyphs it shows.
const CHOOSER: f32 = 230.0;
const OFFERED: usize = 24;
/// Most glyphs a search for one looks at.
const SOUGHT: usize = 400;

/// The rows of the menu of a group while `chosen` of them are chosen.
fn menu(words: &GroupWords, chosen: usize) -> [MenuRow; 8] {
    [
        MenuRow::new("rename", words.rename.as_str()).off(chosen > 1),
        MenuRow::new("grid", words.show_in_grid.as_str()).icon(Icon::Grid),
        MenuRow::new("line", words.add_line.as_str()).icon(Icon::LineAdd),
        MenuRow::Line,
        MenuRow::new("join", words.join.as_str()).icon(Icon::Join).off(chosen != 2),
        MenuRow::new("other", words.other_side.as_str()),
        MenuRow::Line,
        MenuRow::new("delete", words.delete.as_str()).icon(Icon::Trash),
    ]
}

fn picked(row: &str) -> Option<Act> {
    Some(match row {
        "rename" => Act::Rename,
        "grid" => Act::Grid,
        "line" => Act::Line(None),
        "join" => Act::Join,
        "other" => Act::OtherSide,
        "delete" => Act::Delete,
        _ => return None,
    })
}

impl Kern {
    /// The list with its bottom row, in `rect`; `low` points over the bottom row stay free.
    pub(super) fn group_list(&mut self, ui: &mut Ui, rect: Rect, low: f32, all: &Rc<Both>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
        let page = &mut self.group;
        room(ui, rect, "kern.groups.column", |ui| {
            let (over, foot) = over_foot(ui);
            let over = Rect::from_min_max(over.min, pos2(over.right(), (over.bottom() - low).max(over.top())));
            let act = room(ui, over, "kern.groups.list", |ui| page.list(ui, all, cx, words));
            room(ui, foot, "kern.groups.foot", |ui| page.foot(ui, all, cx, words)).or(act)
        })
    }
}

impl Page {
    pub(super) fn list(&mut self, ui: &mut Ui, all: &Rc<Both>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
        ui.add_space(part::M);
        let side = Section::bare(ui, "kern.groups.find", |ui| {
            let rect = panel::one(ui);
            let sides = [Segment::words(Side::Left, words.left_side.as_str()), Segment::words(Side::Right, words.right_side.as_str())];
            let side = kit::way::as_it_is(|| panel::segments(ui, rect, Some(self.side), &sides));
            let rect = panel::one(ui);
            kit::find(ui, rect, cx.slot.with("kern find group"), words.find.as_str(), &mut self.find, false);
            side
        });
        if let Some(side) = side {
            self.turn(side, all);
        }
        let there = all.of(self.side);
        let find = self.find.trim().to_string();
        let seen: Vec<Option<usize>> = if find.is_empty() {
            std::iter::once(None).chain((0..there.groups.len()).map(Some)).collect()
        } else {
            there.find(&cx.view.doc, &find).into_iter().map(Some).collect()
        };
        let whole = ui.available_rect_before_wrap();
        ui.painter().hline(whole.x_range(), whole.top() + 0.5, Look::of(ui).rule());
        let below = if self.dragged.is_some() { part::row() } else { 0.0 };
        let rows = Rect::from_min_max(whole.min + vec2(0.0, 1.0), pos2(whole.right(), (whole.bottom() - below).max(whole.top())));
        let act = room(ui, rows, "kern.groups.rows", |ui| {
            Section::bare(ui, "kern.groups.rows", |ui| {
                if seen.is_empty() {
                    panel::empty(ui, words.no_results.as_str());
                }
                self.rows(ui, &seen, all, cx, words)
            })
        });
        if self.dragged.is_some() {
            let last = Rect::from_min_max(pos2(whole.left(), rows.bottom()), whole.max);
            room(ui, last, "kern.groups.new", |ui| {
                Section::bare(ui, "kern.groups.new", |ui| {
                    let on = self.takes(ui, next_row(ui), &Pick::New);
                    let (response, _) = Row::new("new group", words.new_group.as_str()).icon(Icon::Plus).on(on).show(ui);
                    frame(ui, &response, on);
                });
            });
        }
        self.drop_or_draw(ui, cx);
        act
    }

    fn rows(&mut self, ui: &mut Ui, seen: &[Option<usize>], all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
        let there = all.of(self.side);
        let (view, ink) = (cx.view.clone(), cx.ink);
        let shown = self.shown().map(str::to_string);
        let place = seen.iter().position(|nth| nth.and_then(|nth| there.groups.get(nth)).map(|group| group.name.as_str()) == shown.as_deref());
        let mut reveal = std::mem::take(&mut self.reveal).then_some(place).flatten();
        let loose = self.loose(all, &view).len();
        let (mut act, mut first) = (None, true);
        let high = ui.available_height();
        panel::long_list(ui, ("kern groups", self.side == Side::Left), high, seen.len(), |ui, at| {
            let next = next_row(ui);
            if std::mem::take(&mut first) {
                if let Some(to) = reveal.take() {
                    let far = (to as f32 - at as f32) * part::row();
                    ui.scroll_to_rect_animation(next.translate(vec2(0.0, far)), None, ScrollAnimation::none());
                }
                self.pull(ui);
            }
            let group = seen.get(at).copied().flatten().and_then(|nth| there.groups.get(nth));
            let name = group.map(|group| group.name.as_str());
            let onto = group.map_or(Pick::Out, |group| Pick::Into(group.name.clone()));
            let target = name != shown.as_deref() && self.takes(ui, next, &onto);
            let on = target || group.map_or(self.chosen.is_empty(), |group| self.chosen.contains(&group.name));
            let (response, turn) = match group {
                Some(group) => {
                    let paint = |ui: &Ui, rect: Rect| {
                        if let Some(lead) = group.lead() {
                            picture(ui, &view, ink, lead, (rect, part::STRIP_GLYPH));
                        }
                    };
                    let (own, many) = (group.own_name().unwrap_or_default(), Tongue::of(ui).count(group.members.len()));
                    let others = others(&view, group);
                    let name = if own.is_empty() { others } else { format!("{own}  {others}") };
                    let drawn = |ui: &Ui, room: Rect| draw_others(ui, &view, ink, group, room);
                    Row::new(("group", &group.name), &name).paint(LEAD, &paint).before(own).drawn(&drawn).quiet(&many).on(on).show(ui)
                }
                None => {
                    let paint = |ui: &Ui, rect: Rect| icon::paint(ui.painter(), rect, Icon::Empty, size::icon(), Look::of(ui).icon);
                    let many = loose.to_string();
                    Row::new("no group", words.no_group.as_str()).paint(LEAD, &paint).quiet(&many).on(on).show(ui)
                }
            };
            frame(ui, &response, target);
            match turn {
                Some(RowTurn::Press(mods)) => {
                    self.press_group(name, mods.command || mods.ctrl);
                    used::picks(ui.ctx(), self.groups_thing());
                }
                Some(RowTurn::Open) => act = Some(Act::Large),
                _ => {}
            }
            let Some(group) = group else { return };
            if response.secondary_clicked() {
                if !self.chosen.contains(&group.name) {
                    self.choose(Some(group.name.clone()));
                    self.reveal = false;
                }
                self.glyphs.clear();
                used::picks(ui.ctx(), self.groups_thing());
            }
            let rows = menu(words, self.chosen.len());
            if let Some(row) = panel::context_menu(ui, &response, words.group_menu.as_str(), &rows) {
                act = picked(row);
            }
        });
        act
    }

    /// The chosen groups, for the key Delete.
    fn groups_thing(&self) -> Thing {
        Thing::of(("groups", self.side, &self.chosen))
    }

    /// A press on the group `name`, or on the glyphs without one. With `adds` it is chosen beside the others, or no longer.
    fn press_group(&mut self, name: Option<&str>, adds: bool) {
        self.reveal = false;
        match name.filter(|_| adds && !self.chosen.is_empty()) {
            None => {
                if self.shown() != name || self.chosen.len() > 1 {
                    self.choose(name.map(str::to_string));
                    self.reveal = false;
                }
                self.glyphs.clear();
            }
            Some(name) => {
                self.glyphs.clear();
                match self.chosen.iter().position(|other| other == name) {
                    Some(nth) if self.chosen.len() > 1 => {
                        self.chosen.remove(nth);
                    }
                    Some(_) => {}
                    None => self.chosen.push(name.to_string()),
                }
            }
        }
    }

    /// Whether the dragged glyphs go to `onto` when the button comes up now, as the pointer is on the row in `rect`.
    fn takes(&mut self, ui: &Ui, rect: Rect, onto: &Pick) -> bool {
        let Some(dragged) = &mut self.dragged else { return false };
        let here = ui.input(|i| i.pointer.latest_pos()).is_some_and(|at| rect.intersect(ui.clip_rect()).contains(at));
        if here {
            dragged.onto = Some((onto.clone(), passes(ui.ctx())));
        }
        here
    }

    /// Scrolls the list while dragged glyphs are near one of its ends.
    fn pull(&self, ui: &mut Ui) {
        let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|_| self.dragged.is_some()) else { return };
        let clip = ui.clip_rect();
        if !clip.contains(at) {
            return;
        }
        let by = if at.y < clip.top() + EDGE {
            PULL
        } else if at.y > clip.bottom() - EDGE {
            -PULL
        } else {
            return;
        };
        ui.scroll_with_delta_animation(vec2(0.0, by), ScrollAnimation::none());
    }

    /// The bottom row of the list.
    fn foot(&mut self, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
        let (line, side) = (ui.available_rect_before_wrap(), part::slot());
        let square = |x: f32| Way::of(line).rect(Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side)));
        let (left, right) = (line.left() + part::S, line.right() - part::S - side);
        // With glyphs selected in the large view it makes the group of those at once.
        let selected = if self.open { self.glyphs.len() } else { 0 };
        let name = match selected {
            0 => words.new_group.as_str().to_string(),
            count => words.new_group_with.text(count as u64, &cx.app.tongue.count(count)),
        };
        let begins = IconButton::new(Icon::Plus, &name).show(ui, square(left));
        if selected == 0 {
            self.begin(ui, &begins, all, cx, words);
        } else if begins.clicked() {
            self.put_selected(&Pick::New, cx);
        }
        let shapes = IconButton::new(Icon::Similar, words.from_shapes.as_str()).show(ui, square(left + side)).clicked();
        let joins = IconButton::new(Icon::Join, words.join.as_str()).off(self.chosen.len() != 2).show(ui, square(right - side)).clicked();
        let trash = IconButton::new(Icon::Trash, words.delete.as_str()).key("Del").off(self.chosen.is_empty());
        let deletes = trash.deletes(ui, square(right), || self.groups_thing());
        let act = shapes.then_some(Act::Shapes).or(joins.then_some(Act::Join));
        act.or(deletes.then_some(Act::Delete))
    }

    /// The popover of New Group: the glyph it begins with, one without a group until another one is searched. It stays
    /// open, and the next glyphs go into the group it made. A glyph that is in a group begins none: its group shows, and
    /// the popover names it. Such a glyph leaves its group by [`Page::put_selected`] or a drag.
    fn begin(&mut self, ui: &mut Ui, opener: &Response, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) {
        let mut search = std::mem::take(&mut self.beginning);
        let there = all.of(self.side);
        let into = self.group(all).filter(|_| self.growing);
        let of = |name: &str| there.of(name).and_then(|nth| there.groups.get(nth));
        let free = |name: &str, find: &str| match into {
            Some(into) => of(name).is_none_or(|group| group.name != into.name),
            None => !find.is_empty() || there.of(name).is_none(),
        };
        let into = into.map(|group| Pick::Into(group.name.clone()));
        let title = match &self.grouped {
            _ if into.is_some() => "",
            Some(grouped) => grouped.as_str(),
            None => words.first_glyph.as_str(),
        };
        let picked = choose_glyph(ui, opener, (words.new_group.as_str(), title), &mut search, free, cx, words);
        self.beginning = search;
        match picked {
            None => (self.growing, self.grouped) = (false, None),
            Some(Some(glyph)) => match of(&glyph).filter(|_| into.is_none()) {
                Some(group) => {
                    self.grouped = Some(format!("{glyph}, {}", super::super::fill(words.in_group.as_str(), "group", &group.name)));
                    self.growing = false;
                    self.find.clear();
                    self.choose(Some(group.name.clone()));
                }
                None => {
                    self.put_along(&[glyph], into.as_ref().unwrap_or(&Pick::New), cx);
                    (self.growing, self.grouped) = (true, None);
                }
            },
            Some(None) => {}
        }
    }

    /// The popover of Add Glyph to Group. It stays open for the next one.
    pub(super) fn add(&mut self, ui: &mut Ui, opener: &Response, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) {
        let mut search = std::mem::take(&mut self.adding);
        let there = all.of(self.side);
        let into: Option<&Group> = self.group(all);
        let of = |name: &str| there.of(name).and_then(|nth| there.groups.get(nth));
        let other = |name: &str, _: &str| into.is_some_and(|into| of(name).is_none_or(|group| group.name != into.name));
        let picked = choose_glyph(ui, opener, (words.add_glyph.as_str(), ""), &mut search, other, cx, words);
        let into = into.map(|group| Pick::Into(group.name.clone()));
        self.adding = search;
        if let (Some(Some(glyph)), Some(into)) = (picked, into) {
            self.put_along(&[glyph], &into, cx);
        }
    }
}

/// The room of the next row, over the margins as [`Row`] takes it.
fn next_row(ui: &Ui) -> Rect {
    let at = ui.available_rect_before_wrap();
    Rect::from_min_size(at.min, vec2(at.width(), part::row())).expand2(vec2(part::SIDE, 0.0))
}

/// The frame of the row that takes what is dragged.
fn frame(ui: &Ui, response: &Response, on: bool) {
    if on {
        ui.painter().rect_stroke(response.rect, 0.0, Stroke::new(2.0, Look::of(ui).hold), StrokeKind::Inside);
    }
}

/// The popover called `name` with `title` over a search and the glyphs `fits` lets through, by their names and what is
/// searched. `None` while it is closed; what was chosen while it is open.
fn choose_glyph(
    ui: &mut Ui,
    opener: &Response,
    (name, title): (&str, &str),
    search: &mut (String, bool),
    fits: impl Fn(&str, &str) -> bool,
    cx: &PlaceCx<'_>,
    words: &GroupWords,
) -> Option<Option<Arc<str>>> {
    let id = opener.id.with("find glyph");
    let doc = &cx.view.doc;
    let (text, held) = search;
    let picked = panel::popover(ui, opener, name, CHOOSER, |ui| {
        if !title.is_empty() {
            panel::over_list(ui, title, "");
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let rect = panel::one(ui);
        *held |= kit::find(ui, rect, id, words.find_glyph.as_str(), text, !*held).has_focus;
        // Enter leaves the field, which takes the keyboard again.
        *held &= !enter;
        let find = text.trim();
        let entries = &doc.order.entries;
        let found: Vec<Arc<str>> = if find.is_empty() {
            let letters = doc.order.letters().map(|entry| &entry.name);
            letters.filter(|name| fits(name, find)).take(OFFERED).cloned().collect()
        } else {
            let places = doc.order.search(find, SOUGHT);
            let names = places.into_iter().filter_map(|nth| entries.get(nth)).map(|entry| &entry.name);
            names.filter(|name| fits(name, find)).take(OFFERED).cloned().collect()
        };
        if found.is_empty() {
            panel::empty(ui, words.no_results.as_str());
        }
        // The first match is marked, and Enter takes it: the glyph called as searched, else the first of those found.
        let first = (!find.is_empty()).then(|| found.iter().find(|name| &***name == find).or(found.first())).flatten();
        let marked = first.map_or(&[][..], std::slice::from_ref);
        let pressed = match Strip::new("glyphs to choose", &found).held(marked).wrap().show(ui, &cx.view, cx.ink) {
            Some(StripPick::Glyph(name)) => Some(name),
            _ => None,
        };
        pressed.or_else(|| first.filter(|_| enter).cloned())
    });
    // A box that stays open is empty for the next search, and takes the keyboard again.
    if !matches!(picked, Some(None)) {
        *search = (String::new(), false);
    }
    picked
}
