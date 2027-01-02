//! Choosing glyphs for a column: groups that new glyphs join at the left, single glyphs at the right.

use glyphcraft_glyphquery::closeness;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use egui::{Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_glyphquery::{Filter, feature_classes};
use glyphcraft_kit::controls::{button, check_box, fresh, search, words_in};
use glyphcraft_kit::dialog::{Button, Dialog, Given};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::font_view::{font_filters, stored_filters};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Label, Look, Room, Value, Way, count, gap, json, own, plain, size, way};
use glyphcraft_widgets::Beside;

use crate::draw::{Pen, under};
use crate::model::{END, Member, START, character};

const LEFT: f32 = 236.0;
const ROW: f32 = 28.0;
const CELL: f32 = 40.0;
const HIGH: f32 = 470.0;
/// The classes that only the rules for the start and end of a word need.
const OWN_CLASSES: [&str; 2] = ["WordLetters", "InsideWord"];

/// The column the glyphs go into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Before,
    After,
    Changes,
}

#[derive(Clone)]
struct Group {
    section: &'static str,
    member: Member,
}

pub struct Picker {
    pub target: Target,
    title: &'static str,
    rtl: bool,
    ticked: BTreeSet<String>,
    chosen: BTreeSet<String>,
    words: String,
    last: Option<usize>,
}

/// The groups of a font, as [`groups`] reads them.
pub type Groups = Beside<Vec<GroupRow>>;

pub struct GroupRow(Group);

/// Reads every group with its glyphs on a copy of the font: a class it lacks is added there first.
fn groups(session: &mut Session, target: Target, rtl: bool) -> Result<Vec<GroupRow>, String> {
    let ready = [
        ("Uppercase", json!({"name": "Uppercase", "automatic": true})),
        ("Lowercase", json!({"name": "Lowercase", "automatic": true})),
        ("Figures", json!({"name": "Figures", "rules": {"all": [{"property": "category", "op": "is", "value": "Number"}]}})),
        ("Punctuation", json!({"name": "Punctuation", "rules": {"all": [{"property": "category", "op": "is", "value": "Punctuation"}]}})),
    ];
    let mut wanted: Vec<(&'static str, String, Option<Value>)> = Vec::new();
    let classes: Vec<String> =
        session.font().map_err(|e| plain(&e))?.features.classes.iter().filter(|c| !c.disabled).map(|c| c.name.clone()).collect();
    for (name, params) in ready {
        let there = classes.iter().any(|class| class == name);
        if !there && session.execute("font.features.addClass", &params).is_err() {
            continue;
        }
        wanted.push(("Glyphs", name.to_owned(), (!there).then_some(params)));
    }
    let own = |name: &str| OWN_CLASSES.contains(&name) || wanted.iter().any(|(_, of, _)| of == name);
    let others: Vec<String> = classes.iter().filter(|name| !own(name)).cloned().collect();
    wanted.extend(others.into_iter().map(|name| ("Classes", name, None)));
    let mut filters = stored_filters(session).unwrap_or_default();
    filters.extend(session.font().map(font_filters).unwrap_or_default());
    let mut lists = Vec::new();
    let mut left = filters;
    while let Some(filter) = left.pop() {
        match filter {
            Filter::Folder { children, .. } => left.extend(children),
            Filter::List { name, glyphs } => lists.push((name, glyphs)),
            Filter::Smart { name, rules } => {
                let class: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect();
                let params = json!({"name": class, "rules": rules.to_json()});
                if class.is_empty() || wanted.iter().any(|(_, of, _)| *of == class) || classes.contains(&class) {
                    continue;
                }
                if session.execute("font.features.addClass", &params).is_ok() {
                    wanted.push(("Filters", class, Some(params)));
                }
            }
        }
    }

    let data = session.glyph_data().map_err(|e| plain(&e))?;
    let font = session.font().map_err(|e| plain(&e))?;
    let in_order = |set: &HashSet<String>| -> Vec<String> {
        font.glyphs.iter().filter(|g| g.export && set.contains(&*g.name)).map(|g| g.name.to_string()).collect()
    };
    let mut out = Vec::new();
    for (section, name, make) in wanted {
        let Ok(members) = feature_classes(font, &data, None, Some(&[name.as_str()])) else { continue };
        let glyphs = members.get(&name).map(|set| in_order(set)).unwrap_or_default();
        if glyphs.is_empty() {
            continue;
        }
        let member = Member { text: format!("@{name}"), group: name, count: glyphs.len(), glyphs, make };
        out.push(GroupRow(Group { section, member }));
    }

    // The side of the letter that faces the one that changes.
    let right_side = (target == Target::Before) != rtl;
    let key = if right_side { "rightKerningGroup" } else { "leftKerningGroup" };
    let mut kerning: HashMap<String, Vec<String>> = HashMap::new();
    for glyph in font.glyphs.iter().filter(|g| g.export) {
        let group = if right_side { &glyph.kern_groups.right } else { &glyph.kern_groups.left };
        if let Some(group) = group.as_deref().filter(|group| !group.contains('"')) {
            kerning.entry(group.to_string()).or_default().push(glyph.name.to_string());
        }
    }
    let mut kerning: Vec<(String, Vec<String>)> = kerning.into_iter().collect();
    kerning.sort();
    for (name, glyphs) in kerning {
        let member = Member { text: format!("$[{key} == \"{name}\"]"), group: format!("@{name}"), count: glyphs.len(), glyphs, make: None };
        out.push(GroupRow(Group { section: "Kerning Groups", member }));
    }
    for (name, glyphs) in lists {
        let glyphs: Vec<String> = glyphs.into_iter().filter(|g| font.glyph(g).is_some()).collect();
        // Its names are what it is: they go in as single glyphs.
        let member = Member { text: String::new(), group: name, count: glyphs.len(), glyphs, make: None };
        out.push(GroupRow(Group { section: "Filters", member }));
    }
    Ok(out)
}

impl Picker {
    pub fn new(target: Target, rtl: bool) -> Picker {
        let left = (target == Target::Before) != rtl;
        let title = match target {
            Target::Changes => "Add Glyphs that Change",
            _ if left => "Add Glyphs on the Left",
            _ => "Add Glyphs on the Right",
        };
        Picker { target, title, rtl, ticked: BTreeSet::new(), chosen: BTreeSet::new(), words: String::new(), last: None }
    }

    /// `Some(Some(members))` once they are added, `Some(None)` once it is closed.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, read: &Groups) -> Option<Option<Vec<Member>>> {
        let (target, rtl) = (self.target, self.rtl);
        let about = format!("{target:?} {rtl}");
        let fresh_groups = read.get(ui, cx, &about, move |session| groups(session, target, rtl));
        let buttons = vec![Button::cancel(), Button::action("Add").ready(!self.ticked.is_empty() || !self.chosen.is_empty())];
        let dialog =
            Dialog { key: "contextual-glyphs", title: self.title.into(), question: false, aside: false, room: Room::Size([760.0, 580.0]), buttons };
        let empty = Rc::new(Ok(Vec::new()));
        let found = fresh_groups.or_else(|| read.last(cx)).unwrap_or(empty);
        let all: &[GroupRow] = found.as_ref().as_ref().map_or(&[], Vec::as_slice);
        let given = cx.dialog(ui, &dialog, |ui| self.body(ui, cx, all));
        match given {
            Given::Nothing => None,
            Given::Button(1) => Some(Some(self.picked(cx, all))),
            _ => Some(None),
        }
    }

    fn picked(&self, cx: &Cx<'_>, all: &[GroupRow]) -> Vec<Member> {
        let mut out = Vec::new();
        for (key, edge, name) in [("start", START, "Start of Word"), ("end", END, "End of Word")] {
            if self.ticked.contains(key) {
                out.push(Member { text: edge.to_owned(), group: name.to_owned(), ..Member::default() });
            }
        }
        let mut singles: Vec<&str> = Vec::new();
        for GroupRow(group) in all.iter().filter(|GroupRow(g)| self.ticked.contains(&key_of(g))) {
            if group.member.text.is_empty() {
                singles.extend(group.member.glyphs.iter().map(String::as_str));
            } else {
                out.push(group.member.clone());
            }
        }
        if let Some(font) = cx.font() {
            let names = font.glyphs.iter().map(|g| &*g.name).filter(|name| self.chosen.contains(*name));
            singles.extend(names);
        }
        let mut seen = HashSet::new();
        out.extend(singles.into_iter().filter(|name| seen.insert(*name)).map(Member::glyph));
        out
    }

    fn body(&mut self, ui: &mut Ui, cx: &Cx<'_>, all: &[GroupRow]) {
        let Some(pen) = Pen::of(cx) else { return };
        let look = Look::of(ui);
        let high = HIGH.min(ui.available_height().max(240.0));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high + size::row(ROW)), Sense::hover());
        let left = Rect::from_min_size(rect.min, vec2(LEFT.min(rect.width() / 2.0), high));
        let right = Rect::from_min_max(pos2(left.right() + gap::m(), rect.top()), pos2(rect.right(), left.bottom()));
        let way = Way::of(rect);
        if self.target == Target::Changes {
            self.glyphs(ui, left.union(right), pen);
        } else {
            ui.painter().vline(way.x(left.right() + gap::s()), left.y_range(), look.rule());
            ui.scope_builder(UiBuilder::new().max_rect(way.rect(left)), |ui| self.groups_at_left(ui, all, pen));
            self.glyphs(ui, way.rect(right), pen);
        }
        let foot = Rect::from_min_max(pos2(rect.left(), left.bottom() + gap::s()), rect.max);
        under(ui, Rect::from_min_max(rect.min, pos2(rect.right(), left.bottom() + gap::xs())));
        let picked = self.picked(cx, all);
        let glyphs: usize = picked.iter().filter(|m| !m.is_edge()).map(|m| m.count).sum();
        let glyphs = count!(glyphs, "{n} glyph", "{n} glyphs");
        let edges = picked.iter().filter(|m| m.is_edge()).map(|m| format!(", {}", m.name())).collect::<String>();
        words_in(ui, foot, own(format!("{glyphs}{edges}")), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
    }

    fn groups_at_left(&mut self, ui: &mut Ui, all: &[GroupRow], pen: Pen<'_>) {
        ScrollArea::vertical().id_salt("groups").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut section = "";
            // The start of a word stands before the letter in the code, the end behind it.
            let words = [("start", "Start of Word", self.target == Target::Before), ("end", "End of Word", self.target == Target::After)];
            for name in ["Glyphs", "Word", "Kerning Groups", "Classes", "Filters"] {
                if name == "Word" {
                    heading(ui, name);
                    for (key, label, can) in words {
                        self.group_row(ui, key, label, None, can, None, pen);
                    }
                    continue;
                }
                for GroupRow(group) in all.iter().filter(|GroupRow(g)| g.section == name) {
                    if section != group.section {
                        section = group.section;
                        heading(ui, section);
                    }
                    let key = key_of(group);
                    let sample = group.member.glyphs.first().map(String::as_str);
                    let sample = sample_of(&group.member.group, pen).or(sample);
                    self.group_row(ui, &key, group.member.name(), Some(group.member.count), true, sample, pen);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn group_row<'l>(
        &mut self,
        ui: &mut Ui,
        key: &str,
        label: impl Into<Label<'l>>,
        count: Option<usize>,
        can: bool,
        sample: Option<&str>,
        pen: Pen<'_>,
    ) {
        let (look, label) = (Look::of(ui), label.into());
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::click());
        let on = self.ticked.contains(key);
        if can && response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        let color = if can { look.text } else { look.pale };
        let way = Way::of(rect);
        let tick =
            Rect::from_center_size(pos2(rect.left() + gap::xs() + size::control() / 2.0, rect.center().y), vec2(size::control(), size::control()));
        let mut turned = can && response.clicked();
        ui.scope_builder(UiBuilder::new().max_rect(way.rect(tick)).layout(way::from_start(egui::Align::Center)), |ui| {
            ui.add_enabled_ui(can, |ui| turned |= check_box(ui, &label, on).is_some());
        });
        // The edge of a word: a line beside the letters, on the side where it stands.
        if let Some(side) = match key {
            "start" => Some(-1.0),
            "end" => Some(1.0),
            _ => None,
        } {
            let middle = way.pos(pos2(rect.left() + 45.0, rect.center().y));
            let stroke = egui::Stroke::new(1.5, color);
            ui.painter().vline(middle.x + side * 7.0, middle.y - 8.0..=middle.y + 6.0, stroke);
            ui.painter().hline(middle.x - 7.0..=middle.x + 7.0, middle.y + 6.0, stroke);
        }
        if let Some(sample) = sample {
            let place = Rect::from_min_size(pos2(rect.left() + 32.0, rect.top()), vec2(26.0, size::row(ROW)));
            pen.glyph(ui, way.rect(place), sample, 20.0, look.ink);
        }
        let name = Rect::from_min_max(pos2(rect.left() + 64.0, rect.top()), pos2(rect.right() - 36.0, rect.bottom()));
        words_in(ui, way.rect(name), &label, FontId::proportional(size::WORDS), color, Align2::LEFT_CENTER);
        if let Some(count) = count {
            words_in(
                ui,
                rect.shrink2(vec2(gap::s(), 0.0)),
                own(count.to_string()),
                FontId::proportional(size::SMALL),
                look.quiet,
                Align2::RIGHT_CENTER,
            );
        }
        if turned && fresh(ui) && !self.ticked.remove(key) {
            self.ticked.insert(key.to_owned());
        }
    }

    fn glyphs(&mut self, ui: &mut Ui, rect: Rect, pen: Pen<'_>) {
        let field = Rect::from_min_size(rect.min, vec2(rect.width(), size::control()));
        ui.scope_builder(UiBuilder::new().max_rect(field), |ui| {
            search(ui, "Find Glyph", &mut self.words, false, rect.width());
        });
        let names = found(&pen.doc.font, &self.words);
        let body = rect.with_min_y(field.bottom() + gap::s());
        let is = |_: usize, name: &str| self.chosen.contains(name);
        let (clicked, _) = grid(ui, body, &names, self.rtl, pen, None, is);
        if let Some(at) = clicked
            && let Some(name) = names.get(at)
        {
            let shift = ui.input(|input| input.modifiers.shift);
            if let Some(last) = self.last.filter(|_| shift) {
                let range = names.iter().skip(last.min(at)).take(last.abs_diff(at) + 1);
                self.chosen.extend(range.map(|name| (*name).to_owned()));
            } else if !self.chosen.remove(*name) {
                self.chosen.insert((*name).to_owned());
            }
            self.last = Some(at);
        }
    }
}

/// The glyphs of the font that a search finds, in its order: a part of the name, the character itself or its code point.
pub(crate) fn found<'a>(font: &'a Font, typed: &str) -> Vec<&'a str> {
    let typed = typed.trim();
    let words = typed.to_lowercase();
    let mut letters = typed.chars();
    let letter = letters.next().filter(|_| letters.next().is_none());
    let hex = words.strip_prefix("u+").unwrap_or(&words);
    let code = (4..=6).contains(&hex.len()).then(|| u32::from_str_radix(hex, 16).ok()).flatten();
    let fits = |name: &str, unicodes: &[u32]| {
        words.is_empty()
            || name.to_lowercase().contains(&words)
            || letter.is_some_and(|c| character(font, name) == Some(c))
            || code.is_some_and(|code| unicodes.contains(&code))
    };
    let mut found: Vec<(u8, &str)> = font
        .glyphs
        .iter()
        .filter(|g| g.export && fits(&g.name, &g.unicodes))
        // The glyph of the character or code typed is as exact as the name.
        .map(|g| {
            let coded = letter.is_some_and(|c| g.unicodes.contains(&u32::from(c))) || code.is_some_and(|code| g.unicodes.contains(&code));
            (if coded { 0 } else { closeness(&g.name, typed) }, &*g.name)
        })
        .collect();
    if !typed.is_empty() {
        found.sort_by_key(|(near, _)| *near);
    }
    found.into_iter().map(|(_, name)| name).collect()
}

/// Glyphs as cells that scroll, only the rows in view drawn. Gives the place of the one clicked and where its first
/// row in view starts; `scroll` moves it. `rtl`: they run from the right, as they do where the window is read that way.
pub(crate) fn grid(
    ui: &mut Ui,
    body: Rect,
    names: &[&str],
    rtl: bool,
    pen: Pen<'_>,
    scroll: Option<f32>,
    is_chosen: impl Fn(usize, &str) -> bool,
) -> (Option<usize>, f32) {
    let look = Look::of(ui);
    let columns = columns(body.width());
    // Where the window is read from the right, `way` below turns them.
    let rtl = rtl && !way::from_right();
    let mut clicked = None;
    let mut offset = 0.0;
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let rows = names.len().div_ceil(columns);
        let mut area = ScrollArea::vertical().id_salt("glyphs").auto_shrink(false);
        if let Some(scroll) = scroll {
            area = area.vertical_scroll_offset(scroll);
        }
        area.show_rows(ui, CELL, rows, |ui, seen| {
            offset = seen.start as f32 * CELL;
            for row in seen {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), CELL), Sense::hover());
                let way = Way::of(line);
                for column in 0..columns {
                    let at = row * columns + column;
                    let Some(name) = names.get(at) else { break };
                    let shown = if rtl { columns - 1 - column } else { column };
                    let place = way.rect(Rect::from_min_size(pos2(line.left() + shown as f32 * CELL, line.top()), vec2(CELL, CELL)));
                    let response = ui.interact(place, ui.scope_id().with(("pick", at)), Sense::click());
                    let on = is_chosen(at, name);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, *name));
                    if on {
                        ui.painter().rect_filled(place.shrink(1.0), size::RADIUS, look.chosen);
                    } else if response.hovered() {
                        ui.painter().rect_filled(place.shrink(1.0), size::RADIUS, look.hover);
                    }
                    pen.glyph(ui, place, name, 26.0, look.ink);
                    if response.clicked() && fresh(ui) {
                        clicked = Some(at);
                    }
                    response.on_hover_text(*name);
                }
            }
        });
    });
    (clicked, offset)
}

fn columns(width: f32) -> usize {
    ((width / CELL).floor() as usize).max(1)
}

/// What the pop-over of one glyph gave.
pub(crate) enum Chosen {
    Glyph(String),
    New,
}

const ACROSS: f32 = 8.0;
const DOWN: f32 = 6.0;

/// One glyph out of the font, with a search field: its own alternates first, then all others.
#[derive(Default)]
pub(crate) struct One {
    words: String,
    /// The cell the arrow keys stand on; `None` until the first frame has found the glyph chosen before.
    at: Option<usize>,
    frames: u8,
    scrolled: f32,
}

impl One {
    pub(crate) fn show(&mut self, ui: &mut Ui, from: &str, to: Option<&str>, own: &[String], rtl: bool, pen: Pen<'_>) -> Option<Chosen> {
        let font = &pen.doc.font;
        let width = ACROSS * CELL + gap::m();
        let high = size::control() + gap::s() + DOWN * CELL + gap::s() + size::control();
        let (rect, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
        let field = Rect::from_min_size(rect.min, vec2(width, size::control()));
        let body = Rect::from_min_size(pos2(rect.left(), field.bottom() + gap::s()), vec2(width, DOWN * CELL));
        let across = columns(width);
        // The keys are read before the field, which would use them for its cursor.
        let mut step = 0isize;
        let mut enter = false;
        if fresh(ui) {
            ui.input_mut(|input| {
                let (ahead, back) = if rtl || way::from_right() { (Key::ArrowLeft, Key::ArrowRight) } else { (Key::ArrowRight, Key::ArrowLeft) };
                for (key, by) in [(ahead, 1), (back, -1), (Key::ArrowDown, across as isize), (Key::ArrowUp, -(across as isize))] {
                    if input.consume_key(Modifiers::NONE, key) {
                        step += by;
                    }
                }
                enter = input.consume_key(Modifiers::NONE, Key::Enter);
            });
        }
        let before = self.words.clone();
        let first = self.frames < 2;
        ui.scope_builder(UiBuilder::new().max_rect(field), |ui| {
            search(ui, "Find Glyph", &mut self.words, first, width);
        });
        let all = found(font, &self.words);
        let is_own = |name: &str| own.iter().any(|o| o == name);
        let mut names: Vec<&str> = all.iter().copied().filter(|name| is_own(name)).collect();
        names.extend(all.iter().copied().filter(|name| *name != from && !is_own(name)));
        // The glyph whose name was typed leads, so that Enter takes it.
        let wanted = self.words.trim();
        names.sort_by_key(|name| *name != wanted);
        let typed = before != self.words;
        let chosen = to.and_then(|to| names.iter().position(|name| *name == to)).unwrap_or(0);
        let at = if typed { 0 } else { self.at.unwrap_or(chosen) };
        let at = at.saturating_add_signed(step).min(names.len().saturating_sub(1));
        // The cell under the keys stays in view.
        let top = (at / across) as f32 * CELL;
        let moved = step != 0 || typed || self.at.is_none();
        let scroll = moved.then(|| self.scrolled.clamp((top + CELL - body.height()).max(0.0), top));
        let (clicked, scrolled) = grid(ui, body, &names, rtl, pen, scroll, |cell, _| cell == at);
        if fresh(ui) {
            self.frames = self.frames.saturating_add(1);
            self.at = Some(at);
            self.scrolled = scrolled;
        }
        let foot = Rect::from_min_max(pos2(rect.left(), body.bottom() + gap::s()), rect.max);
        let mut new = false;
        ui.scope_builder(UiBuilder::new().max_rect(foot).layout(way::from_start(egui::Align::Center)), |ui| {
            new = button(ui, "New Alternate") && fresh(ui);
        });
        if new {
            return Some(Chosen::New);
        }
        clicked.or(enter.then_some(at)).and_then(|at| names.get(at)).map(|name| Chosen::Glyph((*name).to_owned()))
    }
}

fn heading(ui: &mut Ui, name: &'static str) {
    let color = Look::of(ui).text;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
    words_in(ui, rect.shrink2(vec2(gap::xs(), 0.0)), name, FontId::proportional(size::SMALL), color, Align2::LEFT_CENTER);
}

fn key_of(group: &Group) -> String {
    format!("{}/{}", group.section, group.member.group)
}

/// The letter that stands for a group in its row.
fn sample_of<'a>(group: &str, pen: Pen<'a>) -> Option<&'a str> {
    let wanted = match group {
        "Uppercase" => 'H',
        "Lowercase" => 'n',
        "Figures" => '1',
        "Punctuation" => '!',
        _ => return None,
    };
    pen.doc.font.glyphs.iter().find(|g| g.unicodes.first() == Some(&u32::from(wanted))).map(|g| &*g.name)
}
