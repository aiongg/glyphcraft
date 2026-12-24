//! The left pane of Features.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::files::{Known, unnamed};
use super::line::try_features;
use super::{FeaturesPlace, FeaturesWords, Ready, add, fill};
use crate::app::models::font_features::{EntryRow, FeaturesModel, GroupModel};
use crate::places::kit::{self, Icon, lay_line, press_on, say};
use crate::places::proof::effects;
use crate::places::proof::pane::{TRACK, example, track};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The rows of a feature, of other entries, and of a title.
const ROW: f32 = 54.0;
const LOW: f32 = 32.0;
const HEAD: f32 = 36.0;
/// The letters of an example.
const LETTERS: f32 = 24.0;

/// What a press in the list does.
enum Act {
    Choose(EntryKey),
    /// A feature that is no entry.
    Filed(String),
    Switch(EntryKey, bool),
    Add(String),
}

impl FeaturesPlace {
    pub(super) fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let model = self.model(cx);
        self.read_files(cx);
        if try_features(self, &model, cx) {
            ui.ctx().request_repaint();
        }
        self.read_ready(cx);
        ui.add_space(gap::M);
        inset(ui, gap::M, |ui| {
            if kit::button(ui, words.add.as_str(), true, true).clicked() {
                add(cx);
            }
        });
        ui.add_space(gap::S);
        let mut act = None;
        egui::ScrollArea::vertical().id_salt("features").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            inset(ui, gap::S, |ui| {
                for (kind, title) in [(EntryKind::Feature, &words.in_font), (EntryKind::Prefix, &words.shared), (EntryKind::Class, &words.lists)] {
                    let Some(group) = model.groups.iter().find(|g| g.kind == kind) else { continue };
                    let filed = kind == EntryKind::Feature && !self.files.list.is_empty();
                    if !group.entries.is_empty() || filed {
                        head(ui, title.as_str(), "");
                        act = self.group(ui, group, &model, cx, &words).or(act.take());
                    }
                    if filed {
                        act = self.filed_rows(ui, cx, &words).or(act.take());
                    }
                    if kind == EntryKind::Feature {
                        let says = match self.files.known {
                            Known::Waits => words.reading.as_str(),
                            Known::Failed => words.files_failed.as_str(),
                            Known::All if group.entries.is_empty() && !filed => words.none.as_str(),
                            Known::All => continue,
                        };
                        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(LOW))).1;
                        lay_line(ui, rect.left_center() + vec2(gap::S, 0.0), says, font(size::TEXT), Look::of(ui).quiet, rect.width());
                    }
                }
                // What a file holds is not offered a second time, and nothing is while that is not known.
                let ready = self.ready.as_ref().filter(|_| self.files.known == Known::All).map(|r| r.list.as_slice()).unwrap_or_default();
                let ready: Vec<&(String, String)> = ready.iter().filter(|(tag, _)| self.files.of(tag).is_none()).collect();
                if !ready.is_empty() {
                    head(ui, words.ready.as_str(), words.ready_tip.as_str());
                    for (tag, name) in ready {
                        if kit::row(ui, Some(Icon::Plus), name, tag, false).clicked() {
                            act = Some(Act::Add(tag.clone()));
                        }
                    }
                }
                ui.add_space(gap::L);
            });
        });
        match act {
            Some(Act::Choose(key)) => {
                self.files.chosen = None;
                cx.edit(select_entries(&[key]));
            }
            Some(Act::Filed(tag)) => self.choose_filed(tag),
            Some(Act::Switch(key, disabled)) => {
                cx.run("font.features.setDisabled", json!({ "entries": [Value::Object(key.params())], "disabled": disabled }));
            }
            Some(Act::Add(tag)) => cx.run("font.features.addFeature", json!({ "tag": tag, "automatic": true })),
            None => {}
        }
    }

    /// The entries of one kind; what was pressed there.
    fn group(&self, ui: &mut Ui, group: &GroupModel, model: &FeaturesModel, cx: &PlaceCx<'_>, words: &FeaturesWords) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        for (index, row) in group.entries.iter().enumerate() {
            let feature = group.kind == EntryKind::Feature;
            let rect = ui.allocate_space(vec2(ui.available_width(), if feature { size::row(ROW) } else { size::row(LOW) })).1;
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let key = EntryKey { kind: group.kind, name: row.name.clone(), index };
            let on = self.files.chosen.is_none() && model.selected.contains(&key);
            let title = name_of(cx, group.kind, row, index, words);
            let id = ui.scope_id().with(("entry", group.kind.name(), index));
            let response = press_on(ui, rect, id, &format!("{title} {}", row.name), true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            kit::controls::focus_ring(ui, &response, rect, look);
            let left = rect.left() + gap::S;
            let y = if feature { rect.top() + 16.0 } else { rect.center().y };
            let colour = if row.error {
                look.bad
            } else if on {
                look.hold
            } else {
                look.text
            };
            let tag = if feature && title != row.name { row.name.as_str() } else { "" };
            let tag_wide = kit::lay(ui.painter(), tag, font(size::SMALL), look.quiet).size().x;
            let room = rect.width() - 2.0 * gap::S;
            let wide = kit::lay(ui.painter(), &title, font(size::TEXT), colour).size().x.min(room - tag_wide - gap::S);
            lay_line(ui, pos2(left, y), &title, font(size::TEXT), colour, wide.max(0.0) + 1.0);
            say(ui, pos2(left + wide + gap::S, y), Align2::LEFT_CENTER, tag, font(size::SMALL), look.quiet);
            if feature {
                if let Some(sample) = self.effects.of(&row.name) {
                    let most = room - TRACK.x - gap::M;
                    example(ui, &cx.view, cx.ink, sample, pos2(left, rect.top() + 37.0), (LETTERS, most), look.ink);
                }
                let at = Rect::from_center_size(pos2(rect.right() - gap::S - TRACK.x / 2.0, rect.top() + 37.0), TRACK);
                let name = fill(words.switch.as_str(), "feature", &title);
                let switch = press_on(ui, at.expand(5.0), id.with("switch"), &name, true, !row.disabled);
                track(ui, at, !row.disabled);
                if switch.on_hover_text(name).clicked() {
                    act = Some(Act::Switch(key, !row.disabled));
                    continue;
                }
            }
            if response.clicked() {
                act = Some(Act::Choose(key));
            }
        }
        act
    }

    /// The features that are no entries, each marked with where it stands; the one that was pressed.
    fn filed_rows(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &FeaturesWords) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        for filed in &self.files.list {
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
            lay_line(ui, pos2(left, rect.top() + 16.0), title, font(size::TEXT), colour, (room - mark_wide - gap::S).max(0.0));
            say(ui, pos2(left + room, rect.top() + 16.0), Align2::RIGHT_CENTER, mark, font(size::SMALL), look.quiet);
            if let Some(sample) = self.effects.of(&filed.tag) {
                example(ui, &cx.view, cx.ink, sample, pos2(left, rect.top() + 37.0), (LETTERS, room), look.ink);
            }
            if response.clicked() {
                act = Some(Act::Filed(filed.tag.clone()));
            }
        }
        act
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
fn name_of(cx: &PlaceCx<'_>, kind: EntryKind, row: &EntryRow, index: usize, words: &FeaturesWords) -> String {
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

/// The title over a group.
fn head(ui: &mut Ui, words: &str, tip: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(HEAD))).1;
    say(ui, pos2(rect.left() + gap::S, rect.bottom() - 13.0), Align2::LEFT_CENTER, words, bold(size::TEXT), look.text);
    if !tip.is_empty() {
        let _ = ui.interact(rect, ui.scope_id().with(("head", words)), egui::Sense::hover()).on_hover_text(tip);
    }
}
