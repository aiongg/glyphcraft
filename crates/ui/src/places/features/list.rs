//! The left pane of Features.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Id, PointerButton, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use super::arrange::{Act, PaneWords, READY};
use super::files::{Known, unnamed};
use super::line::try_features;
use super::{FeaturesPlace, FeaturesWords, Ready, fill};
use crate::app::models::font_features::{EntryRow, FeaturesModel};
use crate::places::kit::{self, Icon, lay_line, press_on, say};
use crate::places::proof::effects;
use crate::places::proof::pane::{TRACK, example, track};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// The rows of a feature, of other entries, and of a title.
const ROW: f32 = 54.0;
pub(super) const LOW: f32 = 32.0;
const HEAD: f32 = 36.0;
/// The letters of an example.
const LETTERS: f32 = 24.0;
/// How near the edge of the list dragged rows move it, and by how much in a pass.
const EDGE: f32 = 24.0;
const PULL: f32 = 8.0;

/// The entries of one kind, and which of them the search leaves.
struct Group<'a> {
    kind: EntryKind,
    entries: &'a [EntryRow],
    shown: Vec<usize>,
}

/// The title over a group.
pub(super) struct Head<'a> {
    pub id: &'static str,
    pub title: &'a str,
    pub count: usize,
    /// The kind its plus adds, and what the plus is called.
    pub plus: Option<(EntryKind, &'a str)>,
    /// How many entries are out of date, and what a press on the number is called.
    pub due: Option<(usize, &'a str)>,
}

impl FeaturesPlace {
    pub(super) fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let pane_words = Env::of(ui).words::<PaneWords>();
        let model = self.model(cx);
        self.read_files(cx);
        if try_features(self, &model, cx) {
            ui.ctx().request_repaint();
        }
        self.read_ready(cx);
        self.check_edit(&model);
        if let Some(wait) = self.pane.due.step(cx) {
            ui.ctx().request_repaint_after(Duration::try_from_secs_f64(wait).unwrap_or_default());
        }
        let room = ui.interact(ui.max_rect(), cx.slot.with("features pane"), Sense::hover());
        ui.add_space(gap::M);
        inset(ui, gap::M, |ui| self.top(ui, cx, &pane_words));
        ui.add_space(gap::XS);
        let mut acts = Vec::new();
        egui::ScrollArea::vertical().id_salt("features").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            inset(ui, gap::S, |ui| {
                self.groups(ui, &model, cx, (&words, &pane_words), &mut acts);
                ui.add_space(gap::L);
            });
        });
        self.pane.reveal = None;
        self.pane.ask_menu = false;
        for act in acts {
            self.act(act, &model, ui, cx, &words);
        }
        // Rows that were let go where no line shows stay where they are.
        if self.pane.drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.pane.drag = None;
        }
        self.entry_menu(ui, &room, &model, cx, &pane_words);
    }

    /// The search, and what concerns all of the code.
    fn top(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let end = rect.right() - size::icon_button();
        let field = Rect::from_min_max(rect.min, pos2(end - gap::XS, rect.bottom()));
        let typed = kit::find(ui, field, cx.slot.with("features find"), words.find.as_str(), &mut self.pane.find, self.pane.wish > 0);
        self.pane.wish = if typed.has_focus { 0 } else { self.pane.wish.saturating_sub(1) };
        let button = Rect::from_min_max(pos2(end, rect.top()), rect.max);
        kit::part(ui, button, "features more", egui::Layout::left_to_right(egui::Align::Center), |ui| Self::more(ui, cx, words));
    }

    /// The groups with their titles, then what the font can have.
    fn groups(&self, ui: &mut Ui, model: &FeaturesModel, cx: &PlaceCx<'_>, (words, pane_words): (&FeaturesWords, &PaneWords), acts: &mut Vec<Act>) {
        let searching = self.pane.searching();
        let due = self.pane.due.list().len();
        let mut found = false;
        let heads = [
            (EntryKind::Feature, words.in_font.as_str(), words.add.as_str()),
            (EntryKind::Prefix, words.shared.as_str(), pane_words.add_shared.as_str()),
            (EntryKind::Class, words.lists.as_str(), pane_words.add_list.as_str()),
        ];
        for (kind, title, plus) in heads {
            let feature = kind == EntryKind::Feature;
            let entries = model.groups.iter().find(|g| g.kind == kind).map(|g| g.entries.as_slice()).unwrap_or_default();
            let shown: Vec<usize> =
                entries.iter().enumerate().filter(|(i, row)| self.finds_entry(kind, row, *i, cx, words)).map(|(i, _)| i).collect();
            let filed = if feature { self.files.list.len() } else { 0 };
            let some_filed = feature && self.files.list.iter().any(|f| self.pane.finds(&[f.tag.as_str(), effects::name(&f.tag)]));
            if searching && shown.is_empty() && !some_filed {
                continue;
            }
            found = true;
            let due = (feature && due > 0).then_some((due, pane_words.update_all.as_str()));
            self.head(ui, &Head { id: kind.name(), title, count: entries.len() + filed, plus: Some((kind, plus)), due }, acts);
            if !self.pane.open(kind.name()) {
                continue;
            }
            self.group(ui, &Group { kind, entries, shown }, model, cx, (words, pane_words), acts);
            if feature {
                self.filed_rows(ui, cx, words, acts);
                let says = match self.files.known {
                    Known::Waits => pane_words.reading.as_str(),
                    Known::Failed => pane_words.not_read.as_str(),
                    Known::All if entries.is_empty() && filed == 0 => pane_words.none.as_str(),
                    Known::All => continue,
                };
                note(ui, says);
            }
        }
        found |= self.file_group(ui, acts);
        // What a file holds is not offered a second time, and nothing is while that is not known.
        let ready = self.ready.as_ref().filter(|_| self.files.known == Known::All).map(|r| r.list.as_slice()).unwrap_or_default();
        let ready: Vec<&(String, String)> =
            ready.iter().filter(|(tag, name)| self.files.of(tag).is_none() && self.pane.finds(&[tag.as_str(), name.as_str()])).collect();
        if !ready.is_empty() {
            found = true;
            self.head(ui, &Head { id: READY, title: words.ready.as_str(), count: ready.len(), plus: None, due: None }, acts);
            if self.pane.open(READY) {
                for (tag, name) in ready {
                    if kit::row(ui, Some(Icon::Plus), name, tag, false).clicked() {
                        acts.push(Act::Add(tag.clone()));
                    }
                }
            }
        }
        if !found {
            note(ui, pane_words.nothing.as_str());
        }
    }

    /// The title over a group, which folds it, with its plus at the end.
    pub(super) fn head(&self, ui: &mut Ui, head: &Head<'_>, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(HEAD))).1;
        let (high, base) = (size::control(), ui.scope_id().with(("head", head.id)));
        let top = rect.bottom() - high;
        let y = rect.bottom() - high / 2.0;
        let mut end = rect.right();
        if let Some((kind, name)) = head.plus {
            let at = Rect::from_min_max(pos2(end - size::icon_button(), top), pos2(end, rect.bottom()));
            if small(ui, at, base.with("plus"), (Icon::Plus, "", look.icon), name).clicked() {
                acts.push(Act::New(kind));
            }
            end = at.left();
        }
        if let Some((count, name)) = head.due {
            let text = count.to_string();
            let wide = kit::mark_width(ui, &text) + 2.0 * gap::XS;
            let at = Rect::from_min_max(pos2(end - wide, top), pos2(end, rect.bottom()));
            if small(ui, at, base.with("due"), (Icon::Refresh, text.as_str(), look.warn), name).clicked() {
                acts.push(Act::Update);
            }
            end = at.left();
        }
        let area = Rect::from_min_max(pos2(rect.left(), top), pos2(end, rect.bottom()));
        let open = self.pane.open(head.id);
        let response = press_on(ui, area, base, head.title, true, open);
        kit::controls::focus_ring(ui, &response, area, look);
        let left = rect.left() + gap::S;
        let room = (end - left - gap::XS).max(0.0);
        let wide = kit::lay(ui.painter(), head.title, bold(size::TEXT), look.text).size().x;
        lay_line(ui, pos2(left, y), head.title, bold(size::TEXT), look.text, room);
        let count = head.count.to_string();
        if head.count > 0 && wide + gap::S + kit::lay(ui.painter(), &count, font(size::SMALL), look.quiet).size().x <= room {
            say(ui, pos2(left + wide + gap::S, y), Align2::LEFT_CENTER, &count, font(size::SMALL), look.quiet);
        }
        if response.hovered() || response.has_focus() || !open {
            let at = Rect::from_center_size(pos2(rect.left(), y), egui::Vec2::splat(size::icon()));
            kit::icon::paint(ui.painter(), at, if open { Icon::Down } else { Icon::Fold }, size::icon(), look.quiet);
        }
        if response.clicked() {
            acts.push(Act::Fold(head.id));
        }
    }

    /// The entries of one kind, and the line where dragged ones land.
    fn group(
        &self,
        ui: &mut Ui,
        group: &Group<'_>,
        model: &FeaturesModel,
        cx: &PlaceCx<'_>,
        (words, pane_words): (&FeaturesWords, &PaneWords),
        acts: &mut Vec<Act>,
    ) {
        let kind = group.kind;
        let feature = kind == EntryKind::Feature;
        let high = if feature { size::row(ROW) } else { size::row(LOW) };
        let chosen = self.chosen(model);
        let top = ui.cursor().top();
        for index in group.shown.iter().copied() {
            let Some(row) = group.entries.get(index) else { continue };
            let rect = ui.allocate_space(vec2(ui.available_width(), high)).1;
            let key = EntryKey { kind, name: row.name.clone(), index };
            if self.pane.reveal.as_ref() == Some(&key) {
                ui.scroll_to_rect(rect, None);
            }
            if self.pane.ask_menu && chosen.last() == Some(&key) {
                acts.push(Act::Menu(key.clone(), pos2(rect.left() + gap::XL, rect.bottom())));
            }
            let y = if feature { rect.top() + 16.0 } else { rect.center().y };
            if let Some(edit) = self.pane.edit.as_ref().filter(|e| e.key == key) {
                let half = size::control() / 2.0;
                let field = Rect::from_min_max(pos2(rect.left(), y - half), pos2(rect.right(), y + half));
                let id = cx.slot.with(("features name", kind.name(), index));
                let name = pane_words.name.as_str();
                let typed = kit::typed(ui, field, id, name, &row.name, name, edit.fresh);
                if let Some(text) = typed.entered {
                    acts.push(Act::Typed(key, text));
                } else if typed.has_focus && edit.fresh {
                    acts.push(Act::Typing);
                } else if !typed.has_focus && !edit.fresh {
                    acts.push(Act::Left);
                }
            } else if ui.is_rect_visible(rect) {
                self.entry_row(ui, (rect, y), key, row, chosen, (cx, words), acts);
            }
        }
        if let Some((slot, let_go)) = self.landing(ui, kind, top, (high, group.shown.len()))
            && let_go
        {
            acts.push(Act::Drop(slot));
        }
    }

    /// Draws the line where the dragged rows of `kind` land; returns the place, and whether they were let go there.
    fn landing(&self, ui: &Ui, kind: EntryKind, top: f32, (high, count): (f32, usize)) -> Option<(usize, bool)> {
        self.pane.drag.as_ref().filter(|d| d.kind == kind)?;
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let slot = ((at?.y - top) / high).round().clamp(0.0, count as f32);
        let y = top + slot * high;
        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(2.0, Look::of(ui).hold));
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        // At its edge the list moves on.
        let (clip, y) = (ui.clip_rect(), at?.y);
        let pull = if y < clip.top() + EDGE {
            PULL
        } else if y > clip.bottom() - EDGE {
            -PULL
        } else {
            0.0
        };
        if down && pull != 0.0 {
            ui.scroll_with_delta_animation(vec2(0.0, pull), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        Some((slot as usize, !down))
    }

    /// One entry in `rect`, its name at the height `y`.
    #[allow(clippy::too_many_arguments)]
    fn entry_row(
        &self,
        ui: &mut Ui,
        (rect, y): (Rect, f32),
        key: EntryKey,
        row: &EntryRow,
        chosen: &[EntryKey],
        (cx, words): (&PlaceCx<'_>, &FeaturesWords),
        acts: &mut Vec<Act>,
    ) {
        let look = Look::of(ui);
        let feature = key.kind == EntryKind::Feature;
        let on = chosen.contains(&key);
        let title = name_of(cx, key.kind, row, key.index, words);
        let id = ui.scope_id().with(("entry", key.kind.name(), key.index));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{title} {}", row.name)));
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let dragged = self.pane.drag.as_ref().is_some_and(|d| d.kind == key.kind && d.moved.contains(&key.index));
        if on || dragged || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if on || dragged { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let left = rect.left() + gap::S;
        let mut right = rect.right() - gap::S;
        if self.pane.due.list().iter().any(|(kind, name)| *kind == key.kind && *name == row.name) {
            right -= size::icon();
            kit::mark(ui, pos2(right, y), Icon::Refresh, "", look.warn);
            right -= gap::XS;
        }
        // A feature that is off says so with its switch.
        let colour = if row.error {
            look.bad
        } else if row.disabled && !feature {
            look.pale
        } else if on {
            look.hold
        } else {
            look.text
        };
        let tag = if feature && title != row.name { row.name.as_str() } else { "" };
        let tag_wide = kit::lay(ui.painter(), tag, font(size::SMALL), look.quiet).size().x;
        let full = kit::lay(ui.painter(), &title, font(size::TEXT), colour).size().x;
        let wide = full.min(right - left - tag_wide - gap::S).max(0.0);
        let response = if wide < full { response.on_hover_text(title.as_str()) } else { response };
        lay_line(ui, pos2(left, y), &title, font(size::TEXT), colour, wide + 1.0);
        say(ui, pos2(left + wide + gap::S, y), Align2::LEFT_CENTER, tag, font(size::SMALL), look.quiet);
        if feature {
            if let Some(sample) = self.effects.of(&row.name) {
                let most = rect.width() - 2.0 * gap::S - TRACK.x - gap::M;
                example(ui, &cx.view, cx.ink, sample, pos2(left, rect.top() + 37.0), (LETTERS, most), look.ink);
            }
            let at = Rect::from_center_size(pos2(rect.right() - gap::S - TRACK.x / 2.0, rect.top() + 37.0), TRACK);
            let name = fill(words.switch.as_str(), "feature", &title);
            let switch = press_on(ui, at.expand(5.0), id.with("switch"), &name, true, !row.disabled);
            track(ui, at, !row.disabled);
            if switch.on_hover_text(name).clicked() {
                acts.push(Act::Switch(key, !row.disabled));
                return;
            }
        }
        if response.secondary_clicked() {
            acts.push(Act::Menu(key, response.interact_pointer_pos().unwrap_or(rect.center())));
        } else if response.double_clicked() {
            acts.push(Act::Rename(key));
        } else if response.clicked() {
            acts.push(Act::Choose(key, ui.input(|i| i.modifiers)));
        } else if response.drag_started_by(PointerButton::Primary) && !self.pane.searching() {
            // A place among the rows a search found is none in the group.
            acts.push(Act::Drag(key));
        }
    }

    /// The features that are no entries, each marked with where it stands.
    fn filed_rows(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &FeaturesWords, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        for filed in self.files.list.iter().filter(|f| self.pane.finds(&[f.tag.as_str(), effects::name(&f.tag)])) {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let on = self.files.chosen.as_ref() == Some(&filed.tag);
            let title = effects::name(&filed.tag);
            let mark = if filed.file { words.in_file.as_str() } else { words.in_shared.as_str() };
            let name = format!("{title} {}, {mark}", filed.tag);
            let response = press_on(ui, rect, ui.scope_id().with(("filed", &filed.tag)), &name, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            kit::controls::focus_ring(ui, &response, rect, look);
            let (left, room) = (rect.left() + gap::S, rect.width() - 2.0 * gap::S);
            let mark_wide = kit::lay(ui.painter(), mark, font(size::SMALL), look.quiet).size().x;
            let colour = if on { look.hold } else { look.text };
            let wide = (room - mark_wide - gap::S).max(0.0);
            lay_line(ui, pos2(left, rect.top() + 16.0), title, font(size::TEXT), colour, wide);
            let cut = kit::lay(ui.painter(), title, font(size::TEXT), colour).size().x > wide;
            let response = if cut { response.on_hover_text(title) } else { response };
            say(ui, pos2(left + room, rect.top() + 16.0), Align2::RIGHT_CENTER, mark, font(size::SMALL), look.quiet);
            if let Some(sample) = self.effects.of(&filed.tag) {
                example(ui, &cx.view, cx.ink, sample, pos2(left, rect.top() + 37.0), (LETTERS, room), look.ink);
            }
            if response.clicked() {
                acts.push(Act::Filed(filed.tag.clone()));
            }
        }
    }

    /// The features the font has the shapes for and does not have yet, read again when its letters or its features change.
    fn read_ready(&mut self, cx: &mut PlaceCx<'_>) {
        let (order, features) = (Rc::clone(&cx.view.doc.order), Arc::clone(&cx.view.doc.font.features));
        if self.ready.as_ref().is_some_and(|r| Rc::ptr_eq(&r.order, &order) && Arc::ptr_eq(&r.features, &features)) {
            return;
        }
        let answer = cx.query("font.features.listAvailable", &json!({})).unwrap_or_default();
        let flag = |v: &Value, name: &str| v.get(name).and_then(Value::as_bool).unwrap_or(false);
        let all = answer.get("features").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let list = all
            .iter()
            .filter(|f| flag(f, "canGenerate") && !flag(f, "inFont"))
            .filter_map(|f| f.get("tag").and_then(Value::as_str))
            .map(|tag| (tag.to_string(), effects::name(tag).to_string()))
            .collect();
        self.ready = Some(Ready { order, features, list });
    }
}

/// What an entry is called: a set by its own name in the font, shared code without a name by what it holds.
pub(super) fn name_of(cx: &PlaceCx<'_>, kind: EntryKind, row: &EntryRow, index: usize, words: &FeaturesWords) -> String {
    let own = || {
        let entry = kind.group(&cx.view.doc.font.features).get(index).filter(|e| e.name == row.name)?;
        entry.labels.first().map(|l| l.value.clone()).filter(|n| !n.trim().is_empty())
    };
    if kind == EntryKind::Prefix && row.name.trim().is_empty() {
        let code = kind.group(&cx.view.doc.font.features).get(index).map(|e| e.code.as_str());
        return unnamed(code.unwrap_or_default(), words);
    }
    if kind != EntryKind::Feature || row.title.is_empty() {
        return row.name.clone();
    }
    own().unwrap_or_else(|| row.title.clone())
}

/// A word or two in place of rows.
fn note(ui: &mut Ui, says: &str) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(LOW))).1;
    lay_line(ui, rect.left_center() + vec2(gap::S, 0.0), says, font(size::TEXT), Look::of(ui).quiet, rect.width() - gap::S);
}

/// A sign in `rect` one can press, called `name`.
fn small(ui: &Ui, rect: Rect, id: Id, (icon, text, colour): (Icon, &str, egui::Color32), name: &str) -> Response {
    let look = Look::of(ui);
    let response = kit::press(ui, rect, id, name, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let wide = kit::mark_width(ui, text);
    kit::mark(ui, pos2(rect.center().x - wide / 2.0, rect.center().y), icon, text, colour);
    response.on_hover_text(name)
}
