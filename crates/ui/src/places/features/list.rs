//! The left pane of Features (card F2).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::env::Env;
use egui::{CursorIcon, PointerButton, Rect, Sense, Stroke, Ui, Vec2, vec2};
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::arrange::{Act, PaneWords, SUGGESTED, section};
use super::files::{Known, unnamed};
use super::line::try_features;
use super::{FeaturesPlace, FeaturesWords, Ready, figures, picture};
use crate::app::models::font_features::{EntryRow, FeaturesModel};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, HeadIcon, MenuRow, Row, RowTurn, Section};
use crate::places::kit::{self, Icon, Way};
use crate::places::proof::effects::{self, Sample};
use crate::places::shared::order::Order;
use crate::places::tokens::{Look, part};
use crate::places::used::Thing;
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// The room of the picture of a feature, the size of its glyphs, and the room its grip has in the row, which other
/// pictures keep free.
const PICTURE: f32 = 28.0;
const GLYPHS: f32 = 18.0;
const GRIP: f32 = 16.0;
/// How near the edge of the list dragged rows move it, and by how much in a pass.
const EDGE: f32 = 24.0;
const PULL: f32 = 8.0;

/// The entries of one kind, and which of them the search leaves.
struct Group<'a> {
    kind: EntryKind,
    entries: &'a [EntryRow],
    shown: Vec<usize>,
}

/// How many glyphs the lists have, by their names, for the code and the glyphs they were counted with.
#[derive(Default)]
pub struct Counts {
    of: Option<(Arc<Features>, Rc<Order>)>,
    by: HashMap<String, Option<usize>>,
}

impl Counts {
    /// The number of the list `name`; `None` for one that cannot be read.
    fn of(&mut self, name: &str, cx: &mut PlaceCx<'_>) -> Option<usize> {
        let doc = &cx.view.doc;
        if !self.of.as_ref().is_some_and(|(features, order)| Arc::ptr_eq(features, &doc.font.features) && Rc::ptr_eq(order, &doc.order)) {
            self.of = Some((Arc::clone(&doc.font.features), Rc::clone(&doc.order)));
            self.by.clear();
        }
        if let Some(count) = self.by.get(name) {
            return *count;
        }
        let reply = cx.query("font.features.previewName", &json!({ "name": format!("@{name}") })).ok();
        let count = reply.and_then(|reply| reply.get("glyphs").and_then(Value::as_array).map(Vec::len));
        self.by.insert(name.to_string(), count);
        count
    }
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
        self.suggested.step();
        self.check_edit(&model);
        if let Some(wait) = self.pane.due.step(cx) {
            ui.ctx().request_repaint_after(Duration::try_from_secs_f64(wait).unwrap_or_default());
        }
        let room = ui.interact(ui.max_rect(), cx.slot.with("features pane"), Sense::hover());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut acts = Vec::new();
        let more = [
            MenuRow::new("import", pane_words.import.as_str()),
            MenuRow::new("export", pane_words.export.as_str()),
            MenuRow::new("update", pane_words.update_all.as_str()),
            MenuRow::Line,
            MenuRow::new("paste", pane_words.paste.as_str()),
            MenuRow::new("find", pane_words.find.as_str()).key("/"),
        ];
        let (_, picked) = panel::tabs(ui, cx.slot.with("features tabs"), &[words.title.as_str()], 0, (pane_words.more.as_str(), &more));
        acts.extend(picked.map(Act::More));
        let none = self.chosen(&model).is_empty();
        let thing = Thing::of(self.chosen(&model));
        let ((), pressed) = panel::body_and_foot(
            ui,
            "features",
            |ui| {
                self.find_field(ui, cx, &pane_words);
                self.groups(ui, &model, cx, (&words, &pane_words), &mut acts);
            },
            |ui| {
                let left = vec![
                    HeadIcon::new("add", Icon::Plus, pane_words.add.as_str()).key("A"),
                    HeadIcon::new("update", Icon::Refresh, pane_words.update_all.as_str()),
                ];
                panel::foot(ui, left, vec![HeadIcon::new("remove", Icon::Trash, pane_words.remove.as_str()).key("Del").off(none).deletes(thing)])
            },
        );
        acts.extend(pressed.map(|id| match id {
            "add" => Act::New(EntryKind::Feature),
            "remove" => Act::Remove,
            _ => Act::More(id),
        }));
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

    /// The search, while one looks for something.
    fn find_field(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &PaneWords) {
        if !self.pane.finding && !self.pane.searching() {
            return;
        }
        ui.add_space(part::M);
        Section::bare(ui, "features.find", |ui| {
            let rect = panel::one(ui);
            let typed = kit::find(ui, rect, cx.slot.with("features find"), words.find.as_str(), &mut self.pane.find, self.pane.wish > 0);
            self.pane.wish = if typed.has_focus { 0 } else { self.pane.wish.saturating_sub(1) };
            self.pane.finding = typed.has_focus || self.pane.wish > 0;
        });
    }

    /// The features, then what the font is ready for, the lists of glyphs and the shared code.
    fn groups(
        &mut self,
        ui: &mut Ui,
        model: &FeaturesModel,
        cx: &mut PlaceCx<'_>,
        (words, pane_words): (&FeaturesWords, &PaneWords),
        acts: &mut Vec<Act>,
    ) {
        let group = |kind: EntryKind, cx: &PlaceCx<'_>, place: &FeaturesPlace| {
            let entries = model.groups.iter().find(|g| g.kind == kind).map(|g| g.entries.as_slice()).unwrap_or_default();
            let shown = entries.iter().enumerate().filter(|(i, row)| place.finds_entry(kind, row, *i, cx, words)).map(|(i, _)| i).collect();
            Group { kind, entries, shown }
        };
        let features = group(EntryKind::Feature, cx, self);
        let mut found = !features.shown.is_empty();
        Section::bare(ui, "features.rows", |ui| {
            panel::list(ui, |ui| {
                self.group(ui, &features, model, cx, (words, pane_words), acts);
                found |= self.filed_rows(ui, cx, acts);
            });
            match self.files.known {
                Known::Waits => panel::empty(ui, pane_words.reading.as_str()),
                Known::Failed => panel::empty(ui, pane_words.not_read.as_str()),
                Known::All if features.entries.is_empty() && self.files.list.is_empty() => panel::empty(ui, pane_words.none.as_str()),
                Known::All => {}
            }
        });
        found |= self.suggestions(ui, cx, pane_words, acts);
        let searching = self.pane.searching();
        for (kind, title, plus) in [
            (EntryKind::Class, pane_words.lists.as_str(), pane_words.add_list.as_str()),
            (EntryKind::Prefix, pane_words.shared.as_str(), pane_words.add_shared.as_str()),
        ] {
            let group = group(kind, cx, self);
            found |= !group.shown.is_empty();
            let empty = group.shown.is_empty();
            let added = under(ui, cx, (section(kind).unwrap_or_default(), title), Some(plus), (searching, empty), |ui, cx| {
                panel::list(ui, |ui| self.group(ui, &group, model, cx, (words, pane_words), acts));
            });
            if added {
                acts.push(Act::New(kind));
            }
        }
        found |= self.file_group(ui, cx, acts);
        if !found && searching {
            Section::bare(ui, "features.nothing", |ui| panel::empty(ui, pane_words.nothing.as_str()));
        }
    }

    /// The features the font has the glyphs for and does not have; whether there are any.
    fn suggestions(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords, acts: &mut Vec<Act>) -> bool {
        // What a file holds is not offered a second time, and nothing is while that is not known.
        let ready = self.ready.as_ref().filter(|_| self.files.known == Known::All).map(|r| r.list.as_slice()).unwrap_or_default();
        let ready: Vec<&(String, String)> = ready
            .iter()
            .filter(|(tag, name)| self.files.of(tag).is_none() && self.pane.finds(&[tag.as_str(), name.as_str(), &cx.app.tongue.name(name)]))
            .collect();
        if ready.is_empty() {
            return false;
        }
        let searching = self.pane.searching();
        under(ui, cx, (SUGGESTED, words.suggested.as_str()), None, (searching, false), |ui, cx| {
            let (look, t) = (Look::of(ui), Tongue::of(ui));
            panel::list(ui, |ui| {
                for (tag, name) in &ready {
                    let name = t.name(name);
                    let forms = self.suggested.of(tag);
                    let count = forms.map(|forms| t.count(forms.count)).unwrap_or_default();
                    let paint = |ui: &Ui, rect: Rect| {
                        if let Some(forms) = forms {
                            picture::small(ui, right_of(rect), (&cx.view, cx.ink), &forms.few, GLYPHS, look.between);
                        }
                    };
                    let row = Row::new(("suggested", tag), &name).quiet(&count).paint(GRIP + PICTURE, &paint);
                    let row = if ui.rect_contains_pointer(next_row(ui)) {
                        row.icons(vec![HeadIcon::new("add", Icon::Plus, words.add_this.as_str())])
                    } else {
                        row.sign(Icon::Plus, look.icon, words.add_this.as_str())
                    };
                    if row.show(ui).1.is_some() {
                        acts.push(Act::Add(tag.clone()));
                    }
                }
            });
        });
        true
    }

    /// The entries of one kind, and the line where dragged ones land.
    fn group(
        &mut self,
        ui: &mut Ui,
        group: &Group<'_>,
        model: &FeaturesModel,
        cx: &mut PlaceCx<'_>,
        (words, pane_words): (&FeaturesWords, &PaneWords),
        acts: &mut Vec<Act>,
    ) {
        let kind = group.kind;
        let (top, high) = (ui.cursor().top(), part::row());
        for index in group.shown.iter().copied() {
            let Some(row) = group.entries.get(index) else { continue };
            let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), high));
            let key = EntryKey { kind, name: row.name.clone(), index };
            if self.pane.reveal.as_ref() == Some(&key) {
                ui.scroll_to_rect(rect, None);
            }
            if self.pane.ask_menu && self.chosen(model).last() == Some(&key) {
                acts.push(Act::Menu(key.clone(), Way::of(rect).pos(rect.left_bottom())));
            }
            if let Some(fresh) = self.pane.edit.as_ref().filter(|e| e.key == key).map(|e| e.fresh) {
                ui.allocate_space(rect.size());
                let id = cx.slot.with(("features name", kind.name(), index));
                let name = pane_words.name.as_str();
                let typed = kit::typed(ui, rect, id, name, &row.name, name, fresh);
                if let Some(text) = typed.entered {
                    acts.push(Act::Typed(key, text));
                } else if typed.has_focus && fresh {
                    acts.push(Act::Typing);
                } else if !typed.has_focus && !fresh {
                    acts.push(Act::Left);
                }
            } else if ui.is_rect_visible(rect) {
                self.entry_row(ui, key, row, model, cx, (words, pane_words), acts);
            } else {
                ui.allocate_space(rect.size());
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

    /// One entry. The sign of export shows at rest, and is a button on the row under the pointer and on the chosen one.
    #[allow(clippy::too_many_arguments)]
    fn entry_row(
        &mut self,
        ui: &mut Ui,
        key: EntryKey,
        row: &EntryRow,
        model: &FeaturesModel,
        cx: &mut PlaceCx<'_>,
        (words, pane_words): (&FeaturesWords, &PaneWords),
        acts: &mut Vec<Act>,
    ) {
        let look = Look::of(ui);
        let feature = key.kind == EntryKind::Feature;
        let title = name_of(cx, key.kind, row, key.index, words);
        let count = if key.kind == EntryKind::Class { self.counts.of(&row.name, cx).map(|n| cx.app.tongue.count(n)) } else { None };
        let quiet = match &count {
            Some(count) => count.as_str(),
            None if feature && title != row.name => row.name.as_str(),
            None => "",
        };
        let chosen = self.chosen(model).contains(&key);
        let dragged = self.pane.drag.as_ref().is_some_and(|d| d.kind == key.kind && d.moved.contains(&key.index));
        let lit = chosen || ui.rect_contains_pointer(next_row(ui));
        let sample = self.effects.of(&row.name).filter(|_| feature);
        let forms = self.suggested.of(&row.name).filter(|_| feature && row.disabled);
        // A feature switched off keeps its own sign; its open entry still says what is lacking.
        let lacking = figures::lack(&cx.view.doc.font, &key).filter(|_| !row.disabled).map(|lack| lack.lines(words).join("\n"));
        let paint = |ui: &Ui, rect: Rect| match forms {
            Some(forms) => picture::small(ui, rect, (&cx.view, cx.ink), &forms.few, GLYPHS, look.ink),
            None => example(ui, rect, sample, cx, look.ink),
        };
        let mut line = Row::new((key.kind.name(), key.index), &title).quiet(quiet).on(chosen || dragged);
        if feature {
            line = line.grip().paint(PICTURE, &paint);
        }
        let (icon, name) =
            if row.disabled { (Icon::ExportOff, pane_words.not_exported.as_str()) } else { (Icon::Export, pane_words.exported.as_str()) };
        if feature && lit {
            line = line.icons(vec![HeadIcon::new("export", icon, name)]);
        }
        if row.error {
            line = line.sign(Icon::Fault, look.bad, pane_words.wrong.as_str());
        } else if self.pane.due.list().iter().any(|(kind, name)| *kind == key.kind && *name == row.name) {
            line = line.sign(Icon::Refresh, look.warn, pane_words.outdated.as_str());
        } else if let Some(lacking) = &lacking {
            line = line.sign(Icon::Fault, look.warn, lacking);
        } else if (feature && !lit) || (row.disabled && !feature) {
            line = line.sign(icon, look.icon, name);
        }
        let (response, turn) = line.show(ui);
        match turn {
            Some(RowTurn::Icon(_)) => acts.push(Act::Switch(key, !row.disabled)),
            Some(RowTurn::Open) => acts.push(Act::Rename(key)),
            Some(RowTurn::Press(mods)) => acts.push(Act::Choose(key, mods)),
            Some(RowTurn::Check(_)) | None => {
                if response.secondary_clicked() {
                    acts.push(Act::Menu(key, response.interact_pointer_pos().unwrap_or(response.rect.center())));
                } else if response.drag_started_by(PointerButton::Primary) && !self.pane.searching() {
                    // A place among the rows a search found is none in the group.
                    acts.push(Act::Drag(key));
                }
            }
        }
    }

    /// The features that are no entries; whether there are any. The head over the paper says where one stands.
    fn filed_rows(&self, ui: &mut Ui, cx: &PlaceCx<'_>, acts: &mut Vec<Act>) -> bool {
        let look = Look::of(ui);
        let (mut some, t) = (false, &*cx.app.tongue);
        for filed in self.files.list.iter().filter(|f| self.pane.finds(&[f.tag.as_str(), effects::name(&f.tag), &effects::name_in(t, &f.tag)])) {
            some = true;
            let name = effects::name_in(t, &filed.tag);
            let tag = if *name == *filed.tag { "" } else { filed.tag.as_str() };
            let sample = self.effects.of(&filed.tag);
            let ink = if self.files.off.contains(&filed.tag) { look.quiet } else { look.ink };
            let paint = |ui: &Ui, rect: Rect| example(ui, right_of(rect), sample, cx, ink);
            let on = self.files.chosen.as_ref() == Some(&filed.tag);
            let row = Row::new(("filed", &filed.tag), &name).quiet(tag).paint(GRIP + PICTURE, &paint).on(on);
            if row.show(ui).1.is_some() {
                acts.push(Act::Filed(filed.tag.clone()));
            }
        }
        some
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
        let list: Vec<(String, String)> = all
            .iter()
            .filter(|f| flag(f, "canGenerate") && !flag(f, "inFont"))
            .filter_map(|f| f.get("tag").and_then(Value::as_str))
            .map(|tag| (tag.to_string(), effects::name(tag).to_string()))
            .collect();
        // The preview font lacks a feature that is not exported, so its picture comes from its rules too.
        let off = features.features.iter().filter(|e| e.disabled).map(|e| e.name.clone());
        self.suggested.begin(list.iter().map(|(tag, _)| tag.clone()).chain(off).collect(), cx);
        self.ready = Some(Ready { order, features, list });
    }
}

/// The room of the row that comes next, as wide as it can be pressed.
fn next_row(ui: &Ui) -> Rect {
    Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::row())).expand2(vec2(part::SIDE, 0.0))
}

/// The room of a picture beside a grip that is not there.
fn right_of(rect: Rect) -> Rect {
    Way::of(rect).rect(rect.with_min_x(rect.left() + GRIP))
}

/// Draws what a feature makes of a few glyphs, or those it takes where nothing comes of them.
fn example(ui: &Ui, rect: Rect, sample: Option<&Sample>, cx: &PlaceCx<'_>, colour: egui::Color32) {
    if let Some(sample) = sample {
        let names = if sample.after.is_empty() { &sample.before } else { &sample.after };
        picture::small(ui, rect, (&cx.view, cx.ink), names, GLYPHS, colour);
    }
}

/// `rows` under the head `title` of the section `id`, whose plus is called `plus`; whether that was pressed. What a search
/// finds shows also where the section is folded.
pub(super) fn under(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    (id, title): (&'static str, &str),
    plus: Option<&str>,
    (searching, empty): (bool, bool),
    rows: impl FnOnce(&mut Ui, &mut PlaceCx<'_>),
) -> bool {
    if searching {
        if !empty {
            Section::bare(ui, id, |ui| {
                panel::over_list(ui, title, "");
                rows(ui, cx);
            });
        }
        return false;
    }
    let mut section = Section::new(id, title).empty(empty);
    if let Some(plus) = plus {
        section = section.icon(HeadIcon::new("add", Icon::Plus, plus));
    }
    section.show(ui, cx, rows).is_some()
}

/// What an entry is called: a set by its own name in the font, shared code without a name by what it holds, a list of
/// glyphs as the code writes it.
pub(super) fn name_of(cx: &PlaceCx<'_>, kind: EntryKind, row: &EntryRow, index: usize, words: &FeaturesWords) -> String {
    let own = || {
        let entry = kind.group(&cx.view.doc.font.features).get(index).filter(|e| e.name == row.name)?;
        entry.labels.first().map(|l| l.value.clone()).filter(|n| !n.trim().is_empty())
    };
    if kind == EntryKind::Prefix && row.name.trim().is_empty() {
        let code = kind.group(&cx.view.doc.font.features).get(index).map(|e| e.code.as_str());
        return unnamed(code.unwrap_or_default(), words);
    }
    if kind == EntryKind::Class {
        return format!("@{}", row.name);
    }
    if kind != EntryKind::Feature || row.title.is_empty() {
        return row.name.clone();
    }
    own().unwrap_or_else(|| cx.app.tongue.name(&row.title).into_owned())
}
