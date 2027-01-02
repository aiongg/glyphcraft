//! The rules at the left: number, picture and name. A row is dragged to another place; a right click has what else can be done.

use egui::{Align2, Color32, FontId, Key as Press, Modifiers, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Face, Typed, field_in_place, fresh, icon_button, keys_free, list_row, words_as, words_in};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Label, Look, Way, gap, icons, own, size, t};

use crate::change::Key;
use crate::draw::{Pen, under, wide};
use crate::model::{END, Member, Rule};

pub const HEAD: f32 = 44.0;
/// The room of the arrow before the heading.
const FOLD: f32 = 16.0;
const ROW: f32 = 62.0;
const EM: f32 = 28.0;

/// One row.
pub struct Row<'a> {
    pub key: &'a Key,
    pub rule: &'a Rule,
    /// Whether the rule before or behind it can trade places with it.
    pub up: bool,
    pub down: bool,
}

pub enum Did {
    Choose(Key),
    New,
    Rename(Key, String),
    Duplicate(Key),
    Active(Key, bool),
    /// The row at the first place goes to the second.
    Move(usize, usize),
    Delete(Key),
    Code(Key),
}

#[derive(Default)]
pub struct List {
    renaming: Option<(Key, String)>,
    /// The rows under the heading are put away.
    folded: bool,
    /// The last press was on a row: Delete takes the chosen one out.
    keys: bool,
    dragged: Option<usize>,
    /// The chosen row is to be seen.
    pub reveal: bool,
}

impl List {
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, rows: &[Row<'_>], chosen: Option<&Key>, pen: Pen<'_>) -> Option<Did> {
        let look = Look::of(ui);
        let mut did = None;
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), size::row(HEAD)));
        under(ui, head);
        let inner = head.shrink2(vec2(gap::m(), 0.0));
        let words = inner.with_min_x(inner.left() + FOLD);
        let way = Way::of(head);
        let number = rows.len().to_string();
        let (heading, apart) = (Label::from("Contextual Alternates"), gap::m() + gap::xs());
        // A longer heading than the English one leaves the number and the button their room.
        let room = words.width() - size::control() - gap::xs() - wide(ui, &number) - apart;
        let room = room.max(wide(ui, heading.english()));
        let long = wide(ui, heading.shown());
        words_as(ui, way.rect(if long > room { words.with_max_x(words.left() + room) } else { words }), &heading, Face::Bold, look.text);
        let count = words.with_min_x(words.left() + long.min(room) + apart);
        let chevron = if self.folded { "chevron-right" } else { "chevron-down" };
        icons::paint(ui.painter(), way.pos(pos2(inner.left() + FOLD / 2.0 - gap::xs(), inner.center().y)), chevron, 10.0, look.icon);
        let title = head.with_max_x(inner.right() - size::control() - gap::s());
        let fold = ui.interact(way.rect(title), ui.scope_id().with("fold"), egui::Sense::click());
        fold.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Fold Contextual Alternates")));
        if fold.clicked() && fresh(ui) {
            self.folded = !self.folded;
        }
        words_in(ui, way.rect(count), own(number), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
        let plus = Rect::from_center_size(pos2(inner.right() - size::control() / 2.0, inner.center().y), vec2(size::control(), size::control()));
        ui.scope_builder(UiBuilder::new().max_rect(way.rect(plus)), |ui| {
            if icon_button(ui, "plus", "New Rule", true) && fresh(ui) {
                did = Some(Did::New);
            }
        });

        // A row to be seen opens the list.
        self.folded &= !self.reveal;
        if self.folded {
            return did;
        }
        let body = rect.with_min_y(head.bottom());
        if ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !body.contains(at))) {
            self.keys = false;
        }
        if let Some(key) = chosen.filter(|_| self.keys && self.renaming.is_none() && keys_free(ui))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Press::Delete) || input.consume_key(Modifiers::NONE, Press::Backspace))
        {
            did = Some(Did::Delete(key.clone()));
        }
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical().id_salt("rules").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap::xs();
                ui.add_space(gap::xs());
                let mut places = Vec::with_capacity(rows.len());
                for (at, row) in rows.iter().enumerate() {
                    let is = chosen == Some(row.key);
                    let (place, response) = list_row(ui, ("rule", at), is, size::row(ROW));
                    places.push(response.rect);
                    let title = row.rule.title(&pen.doc.font);
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, is, title.shown()));
                    if is && std::mem::take(&mut self.reveal) {
                        response.scroll_to_me(None);
                    }
                    if !ui.is_rect_visible(response.rect) {
                        continue;
                    }
                    if let Some(picked) = self.row(ui, place, at, row, &title, pen) {
                        did = Some(picked);
                    }
                    if response.clicked() || response.secondary_clicked() {
                        did = Some(Did::Choose(row.key.clone()));
                        self.keys = true;
                    }
                    if response.double_clicked() {
                        self.renaming = Some((row.key.clone(), title.shown().to_owned()));
                    }
                    if response.drag_started() {
                        self.dragged = Some(at);
                    }
                    context_menu(ui, &response, "Rule", |ui| {
                        if menu_row(ui, "Rename", true) {
                            self.renaming = Some((row.key.clone(), title.shown().to_owned()));
                        }
                        if menu_row(ui, "Duplicate", true) {
                            did = Some(Did::Duplicate(row.key.clone()));
                        }
                        if menu_check(ui, "Active", Some(row.rule.active)) {
                            did = Some(Did::Active(row.key.clone(), !row.rule.active));
                        }
                        menu_line(ui);
                        if menu_row(ui, "Move Up", row.up) {
                            did = Some(Did::Move(at, at.saturating_sub(1)));
                        }
                        if menu_row(ui, "Move Down", row.down) {
                            did = Some(Did::Move(at, at.saturating_add(1)));
                        }
                        menu_line(ui);
                        if menu_row(ui, "Show in Features", row.rule.id.is_some()) {
                            did = Some(Did::Code(row.key.clone()));
                        }
                        menu_line(ui);
                        if menu_row(ui, "Delete", true) {
                            did = Some(Did::Delete(row.key.clone()));
                        }
                    });
                }
                if self.dragged.is_some() && row_drag_given_up(ui) {
                    self.dragged = None;
                }
                if let Some(from) = self.dragged {
                    let (pointer, down) = ui.input(|input| (input.pointer.interact_pos(), input.pointer.primary_down()));
                    let to = pointer.and_then(|at| places.iter().position(|place| place.y_range().contains(at.y)));
                    if let Some(place) = to.filter(|to| *to != from).and_then(|to| places.get(to).map(|place| (to, place))) {
                        let y = if place.0 < from { place.1.top() } else { place.1.bottom() };
                        ui.painter().hline(place.1.x_range(), y, egui::Stroke::new(2.0, look.hold));
                    }
                    if !down {
                        self.dragged = None;
                        if let Some(to) = to.filter(|to| *to != from) {
                            did = Some(Did::Move(from, to));
                        }
                    }
                }
            });
        });
        did
    }

    fn row(&mut self, ui: &mut Ui, place: Rect, at: usize, row: &Row<'_>, title: &Label<'_>, pen: Pen<'_>) -> Option<Did> {
        let look = Look::of(ui);
        let rule = row.rule;
        let way = Way::of(place);
        let left = place.left() + 20.0;
        let picture = Rect::from_min_max(pos2(left, place.top() + 2.0), pos2(place.right() - size::ICON - gap::xs(), place.top() + 40.0));
        let (ink, pale) = if rule.active { (look.ink, look.quiet) } else { (look.pale, look.pale) };
        let o = pen.doc.font.glyphs.iter().find(|g| g.unicodes.first() == Some(&u32::from('o'))).map_or("", |g| &*g.name);
        let letters = picture_of(rule, o, rule.is_rtl(&pen.doc.font), ink, pale);
        let name = Rect::from_min_max(pos2(left, place.top() + 40.0), pos2(place.right(), place.bottom() - 4.0));
        // Beside the picture; on the line of the name while there is nothing to picture.
        let middle = if letters.is_empty() { name.center().y } else { place.top() + 26.0 };
        let number = Rect::from_center_size(pos2(place.left() + 10.0, middle), vec2(20.0, 16.0));
        words_in(ui, way.rect(number), own((at + 1).to_string()), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        // The letters stand at the beginning of their room, each where it is in the word.
        let wide = pen.width(letters.iter().map(|(name, _)| *name), EM) + 2.0;
        pen.row(ui, if way.turns() { way.rect(picture.with_max_x((picture.left() + wide).min(picture.right()))) } else { picture }, &letters, EM);
        let name = way.rect(name);
        let mut did = None;
        match &mut self.renaming {
            Some((key, words)) if key == row.key => match field_in_place(ui, name, "Name", words) {
                Some(Typed::Left) => self.renaming = None,
                Some(_) => {
                    if words.trim() != title.shown() {
                        did = Some(Did::Rename(row.key.clone(), words.trim().to_owned()));
                    }
                    self.renaming = None;
                }
                None => {}
            },
            _ => {
                let color = if rule.active { look.text } else { look.quiet };
                words_in(ui, name, title, FontId::proportional(size::WORDS), color, Align2::LEFT_CENTER);
            }
        }
        let sign = way.pos(pos2(place.right() - size::ICON / 2.0, place.center().y - gap::xs()));
        if !rule.never.is_empty() {
            icons::paint(ui.painter(), sign, "warning", size::ICON, look.bad);
        } else if !rule.fits {
            icons::paint(ui.painter(), sign, "code", size::ICON, look.icon);
        }
        did
    }
}

/// The letters of a rule's small picture: what changes in ink, what stands beside it pale.
fn picture_of<'r>(rule: &'r Rule, o: &'r str, rtl: bool, ink: Color32, pale: Color32) -> Vec<(&'r str, Color32)> {
    let first = |members: &'r [Member]| members.iter().find_map(|m| m.glyphs.first()).map(|glyph| (glyph.as_str(), pale));
    let mut out: Vec<(&str, Color32)> = Vec::new();
    if rule.fits {
        if rule.form.has_before() {
            out.extend(first(&rule.before));
        }
        out.extend(rule.changes.first().map(|(from, to)| (to.as_deref().unwrap_or(from), ink)));
        // The end of a word has no glyph: a letter before shows that the word goes on to the left.
        if rule.before.is_empty() && rule.after.iter().any(|m| m.text == END) && !o.is_empty() {
            out.insert(0, (o, pale));
        }
        if rule.form.has_after() {
            out.extend(first(&rule.after));
        }
    } else {
        let [before, input, after] = &rule.places;
        let plain = |places: &'r [Vec<String>]| places.iter().filter_map(|p| p.first()).map(|g| (g.as_str(), pale));
        out.extend(plain(before));
        let changed = rule.results.first().or_else(|| input.first()).and_then(|p| p.first());
        out.extend(changed.map(|glyph| (glyph.as_str(), ink)));
        out.extend(plain(after));
    }
    if rtl {
        out.reverse();
    }
    out
}
