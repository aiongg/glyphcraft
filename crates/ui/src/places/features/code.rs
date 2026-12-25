//! The chosen entry (card F3): its rules or its code, and what is wrong with it. A chosen rule is marked in the code, and
//! the caret in the code chooses the rule it stands in.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align2, Layout, Pos2, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::due;
use super::files::Filed;
use super::words::RuleWords;
use super::{FeaturesPlace, FeaturesWords, fill};
use crate::app::models::font_features::{DiagnosticModel, EntryPane, FeaturesModel};
use crate::panels::font_info::code_editor::{self, ReadOnly, Room};
use crate::places::PlaceCx;
use crate::places::glyphs::data::STANDARD;
use crate::places::kit::panel::{Button, IconButton, Segment, segments};
use crate::places::kit::{self, Icon, lay_line, say};
use crate::places::proof::effects;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, bold, font, part};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The row over the rules, the choice between them and the code in it, and a row of a problem.
const HEAD: f32 = 46.0;
const VIEWS: f32 = 104.0;
pub(super) const PROBLEM: f32 = 22.0;
/// Most problems listed under the code; the editor marks all of them.
pub(super) const PROBLEMS: usize = 4;

/// What is wrong with the code as it stands in the editor.
fn problems<'a>(model: &'a FeaturesModel, entry: &'a EntryPane) -> Vec<&'a DiagnosticModel> {
    let own: &[DiagnosticModel] = match (&entry.base, &entry.check) {
        (Some(_), Some((checked, found))) if checked == entry.shown() => found,
        (None, _) if entry.compiled => &entry.diagnostics,
        _ => &[],
    };
    own.iter().chain(&model.unplaced).take(PROBLEMS).collect()
}

/// Lists `problems` below each other from `at`, the end of the code.
pub(super) fn problem_lines(ui: &Ui, problems: &[&DiagnosticModel], at: Pos2, width: f32, words: &FeaturesWords) {
    let look = Look::of(ui);
    for (i, problem) in problems.iter().enumerate() {
        let y = at.y + (i as f32 + 0.5) * PROBLEM;
        // What is about no line of its own says only what is wrong.
        let line = match problem.line {
            0 => problem.message.clone(),
            line => fill(&fill(words.problem.as_str(), "line", &line.to_string()), "message", &problem.message),
        };
        lay_line(ui, pos2(at.x, y), &line, font(part::TEXT), if problem.error { look.bad } else { look.warn }, width);
    }
}

impl FeaturesPlace {
    pub(super) fn entry(&mut self, ui: &mut Ui, model: &FeaturesModel, room: Rect, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let rule_words = Env::of(ui).words::<RuleWords>();
        let look = Look::of(ui);
        ui.painter().rect_filled(room, 0.0, look.pane);
        let room = self.unkept(ui, model, room, cx);
        let head = Rect::from_min_max(room.min, pos2(room.right(), room.top() + HEAD));
        if let Some(filed) = self.files.chosen.as_ref().and_then(|tag| self.files.of(tag)).cloned() {
            self.filed(ui, &filed, (head, room), cx, (&words, &rule_words));
            return;
        }
        if self.file_text(ui, (head, room), cx, &words) {
            return;
        }
        let Some(entry) = &model.entry else {
            say(ui, room.center(), Align2::CENTER_CENTER, words.choose.as_str(), font(part::TEXT), look.quiet);
            return;
        };
        self.entry_head(ui, entry, head, cx, (&words, &rule_words));
        let mut top = head.bottom();
        for (joined, single) in misnamed(&cx.view.doc, entry) {
            top += part::S;
            let name = says(&words, joined, &single);
            let button = Button::new(&name).icon(Icon::Joined);
            let rect = Rect::from_min_size(pos2(room.left() + part::L, top), vec2(button.width(ui), part::field()));
            if button.show(ui, rect).clicked() {
                self.rules.cancel();
                let command = renamed(&cx.view.doc.font.features, &entry.key, (joined, single.as_str()), &words);
                cx.edit(command);
            }
            top = rect.bottom();
        }

        let list = problems(model, entry);
        let under = list.len() as f32 * PROBLEM;
        let body = Rect::from_min_max(pos2(room.left(), top), pos2(room.right(), (room.bottom() - under).max(top + 40.0)));
        let inside = Rect::from_min_max(pos2(body.left() + part::L, body.top() + part::M), pos2(body.right() - part::L, body.bottom()));
        if self.shows_code(entry) {
            self.code(ui, entry, inside, cx);
        } else if self.rules.draft.is_some() {
            let weight = cx.focus.weight;
            let setting = self.shapers.of(cx, weight);
            self.rules.maker(ui, inside, &entry.key.name, &setting, cx, &rule_words);
        } else {
            self.rules.list(ui, body, cx, &rule_words);
        }
        problem_lines(ui, &list, pos2(inside.left(), body.bottom()), inside.width(), &words);
    }

    /// Whether the code of `entry` shows, not its rules.
    fn shows_code(&self, entry: &EntryPane) -> bool {
        // A list of glyphs has no rules.
        entry.key.kind == EntryKind::Class || (self.rules.code && self.rules.draft.is_none())
    }

    /// Lists above the rest what was typed in entries, was not taken and stands in no field, and returns the room below.
    fn unkept(&mut self, ui: &mut Ui, model: &FeaturesModel, room: Rect, cx: &mut PlaceCx<'_>) -> Rect {
        let entry = model.entry.as_ref().filter(|entry| !self.elsewhere() && self.shows_code(entry));
        let shown = entry.map(|entry| &entry.key);
        if !model.unkept.iter().any(|text| text.gone || shown != Some(&text.key)) {
            return room;
        }
        let list = Rect::from_min_max(pos2(room.left() + part::L, room.top() + part::M), pos2(room.right() - part::L, room.center().y));
        let mut sent = Vec::new();
        let out = kit::part(ui, list, "typed and not kept", Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(part::M, part::XS);
            ScrollArea::vertical()
                .id_salt("typed and not kept")
                .auto_shrink([false, true])
                .show(ui, |ui| code_editor::unkept(ui, &model.unkept, shown, &mut sent))
        });
        cx.old_window().sent.extend(sent);
        if let Some(key) = out.inner {
            self.rules.cancel();
            self.rules.code = true;
            self.choose(&[key], cx);
        }
        Rect::from_min_max(pos2(room.left(), out.inner_rect.bottom() + part::M), room.max)
    }

    /// The choice between the rules and the code, and the lock of what the app writes.
    fn entry_head(&mut self, ui: &mut Ui, entry: &EntryPane, rect: Rect, cx: &mut PlaceCx<'_>, (words, rule_words): (&FeaturesWords, &RuleWords)) {
        let look = Look::of(ui);
        let y = rect.center().y;
        let mut left = rect.left() + part::L;
        if entry.key.kind == EntryKind::Class {
            left = say(ui, pos2(left, y), Align2::LEFT_CENTER, &format!("@{}", entry.key.name), bold(part::TITLE), look.text).right();
        } else {
            let at = Rect::from_min_size(pos2(left, y - part::field() / 2.0), vec2(VIEWS, part::field()));
            let making = self.rules.draft.is_some();
            let views = [Segment::words(false, words.rules.as_str()).key("→"), Segment::words(true, words.code.as_str()).key("C").off(making)];
            if let Some(code) = segments(ui, at, Some(self.rules.code && !making), &views) {
                self.rules.code = code;
            }
            left = at.right();
        }
        if self.rules.book.cut {
            lay_line(ui, pos2(left + part::L, y), rule_words.cut.as_str(), font(part::TEXT), look.quiet, rect.right() - left - 60.0);
        }
        if entry.automatic {
            let at = Rect::from_center_size(pos2(rect.right() - part::L - part::slot() / 2.0, y), Vec2::splat(part::slot()));
            if IconButton::new(Icon::Lock, words.by_hand.as_str()).show(ui, at).clicked() {
                cx.run("font.features.setAutomatic", entry.key.with(&[("automatic", json!(false))]));
            }
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    }

    /// A feature that is no entry of the font: its rules or its code to read, where it is written, and the way there.
    fn filed(
        &mut self,
        ui: &mut Ui,
        filed: &Filed,
        (head, room): (Rect, Rect),
        cx: &mut PlaceCx<'_>,
        (words, rule_words): (&FeaturesWords, &RuleWords),
    ) {
        let look = Look::of(ui);
        let (left, y) = (head.left() + part::L, head.center().y);
        let views = Rect::from_min_size(pos2(left, y - part::field() / 2.0), vec2(VIEWS, part::field()));
        let both = [Segment::words(false, words.rules.as_str()).key("→"), Segment::words(true, words.code.as_str()).key("C")];
        if let Some(code) = segments(ui, views, Some(self.rules.code), &both) {
            self.rules.code = code;
        }
        let title = effects::name(&filed.tag);
        let end = say(ui, pos2(views.right() + part::L, y), Align2::LEFT_CENTER, title, bold(part::TITLE), look.text).right();
        let mark = match &self.rules.book.beyond.file {
            Some(file) => file.as_str(),
            None if filed.file => words.in_file.as_str(),
            None => words.in_shared.as_str(),
        };
        // The file that holds it, where one was found; else the entry that includes files, or holds the feature.
        let in_file = filed.file && self.rules.book.beyond.file.is_some();
        let button = Button::new(if in_file { words.go_file.as_str() } else { words.go_shared.as_str() });
        let wide = button.width(ui);
        let at = Rect::from_min_size(pos2(head.right() - part::L - wide, y - part::field() / 2.0), vec2(wide, part::field()));
        lay_line(ui, pos2(end + part::M, y), mark, font(part::TEXT), look.quiet, at.left() - end - 2.0 * part::M);
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, look.rule());
        if button.show(ui, at).clicked() {
            if in_file && let Some((name, at)) = self.included.holding(&filed.tag) {
                self.open_file(name, Some(at), cx);
                return;
            }
            self.files.chosen = None;
            self.rules.code = true;
            cx.edit(select_entries(std::slice::from_ref(&filed.entry)));
            return;
        }
        let body = Rect::from_min_max(pos2(room.left(), head.bottom()), room.max);
        if self.rules.code && self.rules.book.beyond.refused.is_none() {
            let inside = Rect::from_min_max(pos2(body.left() + part::L, body.top() + part::M), pos2(body.right() - part::L, body.bottom()));
            kit::part(ui, inside, "code of a file", Layout::top_down(egui::Align::Min), |ui| read_only(ui, &self.rules.book.beyond.code));
        } else {
            self.rules.list(ui, body, cx, rule_words);
        }
    }

    /// Today's code editor. It marks the chosen rule; a caret that moves chooses the rule it comes to.
    fn code(&mut self, ui: &mut Ui, entry: &EntryPane, rect: Rect, cx: &mut PlaceCx<'_>) {
        let chosen = self.rules.chosen.as_ref().filter(|c| c.rule.entry == entry.key);
        let mark = chosen.map(|c| c.rule.range);
        let out = kit::part(ui, rect, "code", Layout::top_down(egui::Align::Min), |ui| {
            let room = Room { top: ui.cursor().min.y, height: rect.height(), under: 0.0, mark, because: ReadOnly::Automatic };
            code_editor::view(ui, entry, room)
        });
        cx.old_window().sent.extend(out.sent);
        let caret = out.selection.map(|s| s.caret);
        if caret.is_none() || caret == self.rules.caret {
            return;
        }
        self.rules.caret = caret;
        // While the code is typed the rules are those of the code before.
        if let Some(caret) = caret.filter(|_| entry.base.is_none() && self.rules.draft.is_none() && entry.key.kind != EntryKind::Class) {
            let byte = entry.code.char_indices().nth(caret).map_or(entry.code.len(), |(at, _)| at);
            self.rules.choose_at(&entry.key, byte, cx);
            ui.ctx().request_repaint();
        }
    }
}

/// Code one can read and not change, of which only the lines in view are drawn.
fn read_only(ui: &mut Ui, code: &str) {
    let mono = egui::FontId::monospace(font(part::TEXT).size);
    let high = ui.ctx().fonts_mut(|fonts| fonts.row_height(&mono));
    let lines: Vec<&str> = code.lines().collect();
    kit::bare_scroll(ui);
    egui::ScrollArea::both().id_salt("lines").auto_shrink([false, false]).show_rows(ui, high, lines.len(), |ui, seen| {
        for line in lines.get(seen).unwrap_or_default() {
            ui.add(egui::Label::new(egui::RichText::new(*line).font(mono.clone())).selectable(true).extend());
        }
    });
}

/// The joined letters that Standard Ligatures would have under the name of their character, each with that name: the font
/// has them as `f_i` and has no `fi`, and the code of `entry` does not use them.
fn misnamed(doc: &Doc, entry: &EntryPane) -> Vec<(&'static str, String)> {
    if entry.key.kind != EntryKind::Feature || entry.key.name != "liga" {
        return Vec::new();
    }
    let used = |name: &str| entry.code.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))).any(|word| word == name);
    let single = |(joined, sign): &(&'static str, char)| {
        let single = joined.replace('_', "");
        let taken = doc.font.glyph(&single).is_some() || doc.letter(*sign).is_some_and(|name| **name != **joined);
        (doc.font.glyph(joined).is_some() && !taken && !used(joined)).then_some((*joined, single))
    };
    STANDARD.iter().filter_map(single).collect()
}

/// What the button is called that gives `joined` the name `single`.
fn says(words: &FeaturesWords, joined: &str, single: &str) -> String {
    fill(&fill(words.rename.as_str(), "joined", joined), "single", single)
}

/// Gives the letter `joined` the name `single` and brings what the app writes up to date, in one step. Standard Ligatures
/// without code of its own is written by the app from then on.
fn renamed(features: &Features, liga: &EntryKey, (joined, single): (&str, &str), words: &FeaturesWords) -> CommandRef {
    let step = |command: &str, params: Value| json!({ "command": command, "params": params });
    let mut steps = vec![step("glyph.rename", json!({ "glyph": joined, "newName": single, "updateFeatureCode": true }))];
    let empty = liga.snippet(features).is_some_and(|entry| !entry.automatic && entry.code.trim().is_empty());
    if empty {
        steps.push(step("font.features.setAutomatic", liga.with(&[("automatic", json!(true))])));
    }
    if empty || features.prefixes.iter().chain(&features.classes).chain(&features.features).any(|entry| entry.automatic) {
        steps.push(step(due::UPDATE, due::params()));
    }
    CommandRef::with_params("command.batch", json!({ "label": says(words, joined, single), "steps": steps }))
}
