//! The chosen entry: its name, its rules as pictures and as code beside each other, what is wrong with it. A chosen rule
//! is marked in the code, and the caret in the code chooses the rule it stands in.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align2, Layout, Pos2, Rect, ScrollArea, Ui, pos2, vec2};
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::due;
use super::files::{Filed, unnamed};
use super::line::title_of;
use super::rules::paragraph;
use super::words::RuleWords;
use super::{FeaturesPlace, FeaturesWords, SIDE, fill};
use crate::app::models::font_features::{DiagnosticModel, EntryPane, FeaturesModel};
use crate::panels::font_info::code_editor::{self, ReadOnly, Room};
use crate::places::PlaceCx;
use crate::places::glyphs::data::STANDARD;
use crate::places::kit::{self, lay_line, say};
use crate::places::proof::effects;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The width of the switch that shows the code.
const CODE: f32 = 56.0;
/// The row with the name, and a row of a problem.
pub(super) const HEAD: f32 = 44.0;
pub(super) const PROBLEM: f32 = 22.0;
/// The row with the name apps show for a set, and its field.
const NAME: f32 = 38.0;
const NAME_FIELD: f32 = 280.0;
/// From this width on pictures and code stand beside each other.
const BOTH: f32 = 720.0;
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
        lay_line(ui, pos2(at.x, y), &line, font(size::TEXT), if problem.error { look.bad } else { look.warn }, width);
    }
}

impl FeaturesPlace {
    pub(super) fn entry(&mut self, ui: &mut Ui, model: &FeaturesModel, room: Rect, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FeaturesWords>();
        let rule_words = Env::of(ui).words::<RuleWords>();
        let look = Look::of(ui);
        let room = self.unkept(ui, model, room, cx);
        if let Some(filed) = self.files.chosen.as_ref().and_then(|tag| self.files.of(tag)).cloned() {
            self.filed(ui, &filed, room, cx, &words);
            return;
        }
        if self.file_text(ui, room, cx, &words) {
            return;
        }
        let Some(entry) = &model.entry else {
            say(ui, room.center(), Align2::CENTER_CENTER, words.choose.as_str(), font(size::TITLE), look.quiet);
            return;
        };
        let inside = Rect::from_min_max(pos2(room.left() + SIDE, room.top()), pos2(room.right() - SIDE, room.bottom() - gap::M));
        let head = Rect::from_min_max(inside.min, pos2(inside.right(), inside.top() + HEAD));
        self.entry_head(ui, model, entry, head, cx, &words, &rule_words);
        let mut top = head.bottom();
        if entry.stylistic_set {
            let row = Rect::from_min_max(pos2(inside.left(), top), pos2(inside.right(), top + NAME));
            apps_name(ui, entry, row, cx, &rule_words);
            top = row.bottom();
        }
        for (joined, single) in misnamed(&cx.view.doc, entry) {
            let row = Rect::from_min_max(pos2(inside.left(), top), pos2(inside.right(), top + NAME));
            if rename_row(ui, row, (joined, single.as_str()), &words) {
                self.rules.cancel();
                let command = renamed(&cx.view.doc.font.features, &entry.key, (joined, single.as_str()), &words);
                cx.edit(command);
            }
            top = row.bottom();
        }

        let list = problems(model, entry);
        let under = list.len() as f32 * PROBLEM;
        let editor = Rect::from_min_max(pos2(inside.left(), top), pos2(inside.right(), (inside.bottom() - under).max(top + 40.0)));
        // A list of letters has no rules.
        let pictures = entry.key.kind != EntryKind::Class;
        let making = self.rules.draft.is_some();
        let both = editor.width() >= BOTH;
        let middle = editor.center().x.round();
        let shows_code = self.shows_code(entry, editor.width());
        if pictures && (both || !shows_code) {
            let end = if shows_code { middle - gap::M } else { editor.right() };
            let room = Rect::from_min_max(editor.min, pos2(end, editor.bottom()));
            if making {
                let weight = cx.focus.weight;
                let setting = self.shapers.of(cx, weight);
                self.rules.maker(ui, room, &entry.key.name, &setting, cx, &rule_words);
            } else {
                self.rules.list(ui, room, cx, &rule_words);
            }
        }
        if shows_code {
            let start = if pictures && both { middle + gap::M } else { editor.left() };
            if pictures && both {
                ui.painter().vline(middle + 0.5, editor.y_range(), look.rule());
            }
            self.code(ui, entry, Rect::from_min_max(pos2(start, editor.top()), editor.max), cx);
        }
        problem_lines(ui, &list, editor.left_bottom(), inside.width(), &words);
    }

    /// Whether the code of `entry` shows in a room `width` wide.
    fn shows_code(&self, entry: &EntryPane, width: f32) -> bool {
        // A list of letters has no rules.
        entry.key.kind == EntryKind::Class || self.rules.code && (width >= BOTH || self.rules.draft.is_none())
    }

    /// Lists above the rest what was typed in entries, was not taken and stands in no field, and returns the room below.
    fn unkept(&mut self, ui: &mut Ui, model: &FeaturesModel, room: Rect, cx: &mut PlaceCx<'_>) -> Rect {
        let entry = model.entry.as_ref().filter(|entry| !self.elsewhere() && self.shows_code(entry, room.width() - 2.0 * SIDE));
        let shown = entry.map(|entry| &entry.key);
        if !model.unkept.iter().any(|text| text.gone || shown != Some(&text.key)) {
            return room;
        }
        let list = Rect::from_min_max(pos2(room.left() + SIDE, room.top() + gap::S), pos2(room.right() - SIDE, room.center().y));
        let mut sent = Vec::new();
        let out = kit::part(ui, list, "typed and not kept", Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(gap::S, gap::XS);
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
        Rect::from_min_max(pos2(room.left(), out.inner_rect.bottom() + gap::S), room.max)
    }

    /// A feature that is no entry of the font: where it is written, and the way there.
    fn filed(&mut self, ui: &mut Ui, filed: &Filed, room: Rect, cx: &mut PlaceCx<'_>, words: &FeaturesWords) {
        let look = Look::of(ui);
        let y = room.top() + HEAD / 2.0;
        let title = effects::name(&filed.tag);
        let end = say(ui, pos2(room.left() + SIDE, y), Align2::LEFT_CENTER, title, bold(size::TITLE), look.text).right();
        let mark = if filed.file { &words.in_file } else { &words.in_shared };
        let says = if title == filed.tag { mark.as_str().to_string() } else { format!("{}   {}", filed.tag, mark.as_str()) };
        lay_line(ui, pos2(end + gap::S, y), &says, font(size::SMALL), look.quiet, room.right() - SIDE - end - gap::S);
        let below = Rect::from_min_max(pos2(room.left() + SIDE, room.top() + HEAD), pos2(room.right() - SIDE, room.bottom()));
        let place = if filed.file { self.included.holding(&filed.tag) } else { None };
        let go = kit::part(ui, below, "feature of a file", Layout::top_down(egui::Align::Min), |ui| {
            let says = match &place {
                Some((name, _)) => name.as_str(),
                None if filed.file => "",
                None => words.shared_says.as_str(),
            };
            if !says.is_empty() {
                paragraph(ui, says, look.quiet);
                ui.add_space(gap::M);
            }
            kit::button(ui, words.go_shared.as_str(), false, true).clicked()
        });
        if !go {
            return;
        }
        if let Some((name, at)) = place {
            self.open_file(name, Some(at), cx);
        } else {
            self.files.chosen = None;
            self.rules.code = true;
            cx.edit(select_entries(std::slice::from_ref(&filed.entry)));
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

    /// The name of the entry, and what one can do with all of it.
    #[allow(clippy::too_many_arguments)]
    fn entry_head(
        &mut self,
        ui: &mut Ui,
        model: &FeaturesModel,
        entry: &EntryPane,
        rect: Rect,
        cx: &mut PlaceCx<'_>,
        words: &FeaturesWords,
        rule_words: &RuleWords,
    ) {
        let look = Look::of(ui);
        let key = &entry.key;
        let title = match key.kind {
            EntryKind::Feature => title_of(model, &key.name),
            EntryKind::Prefix if key.name.trim().is_empty() => unnamed(&entry.code, words),
            _ => key.name.clone(),
        };
        let (mut remove, mut by_hand, mut update, mut make) = (false, false, false, false);
        let mut end = rect.right();
        kit::part(ui, rect, "entry", Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            remove = kit::button(ui, words.remove.as_str(), false, true).clicked();
            if entry.automatic {
                by_hand = kit::button(ui, words.by_hand.as_str(), false, true).clicked();
                update = kit::button(ui, words.update.as_str(), false, true).clicked();
            }
            if key.kind != EntryKind::Class {
                let rect = ui.allocate_space(vec2(CODE, size::control())).1;
                let code = kit::press_on(ui, rect, ui.scope_id().with("show code"), rule_words.code.as_str(), true, self.rules.code);
                if self.rules.code || code.hovered() {
                    ui.painter().rect_filled(code.rect, look.radius, if self.rules.code { look.soft } else { look.hover });
                }
                let colour = if self.rules.code { look.hold } else { look.text };
                say(ui, code.rect.center(), Align2::CENTER_CENTER, rule_words.code.as_str(), font(size::TEXT), colour);
                if code.on_hover_text(rule_words.code_tip.as_str()).clicked() {
                    self.rules.code = !self.rules.code;
                }
            }
            if key.kind == EntryKind::Feature && self.rules.draft.is_none() {
                make = kit::button(ui, rule_words.make.as_str(), false, true).clicked();
            }
            end = ui.cursor().right();
        });
        let y = rect.center().y;
        let name = say(ui, pos2(rect.left(), y), Align2::LEFT_CENTER, &title, bold(size::TITLE), look.text);
        let mut x = name.right() + gap::S;
        if title != key.name {
            x = say(ui, pos2(x, y), Align2::LEFT_CENTER, &key.name, font(size::SMALL), look.quiet).right() + gap::M;
        }
        let mut notes: Vec<String> = Vec::new();
        if key.kind != EntryKind::Class && self.rules.book.total > 1 {
            notes.push(fill(rule_words.count.as_str(), "count", &self.rules.book.total.to_string()));
        }
        if self.rules.book.cut {
            notes.push(rule_words.cut.as_str().to_string());
        }
        if entry.automatic {
            notes.push(words.automatic.as_str().to_string());
        }
        lay_line(ui, pos2(x, y), &notes.join("   "), font(size::SMALL), look.quiet, end - x - gap::S);
        if make {
            self.make(cx);
        } else if remove {
            cx.run("font.features.remove", json!({ "entries": [Value::Object(key.params())] }));
        } else if by_hand {
            cx.run("font.features.setAutomatic", key.with(&[("automatic", json!(false))]));
        } else if update {
            cx.run("font.features.updateEntry", Value::Object(key.params()));
        }
    }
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
        (doc.font.glyph(joined).is_some() && !taken && !used(*joined)).then_some((*joined, single))
    };
    STANDARD.iter().filter_map(single).collect()
}

/// Says under which name `joined` would be on by itself, with the button that gives it that name; whether it was pressed.
fn rename_row(ui: &mut Ui, row: Rect, (joined, single): (&str, &str), words: &FeaturesWords) -> bool {
    let with = |text: &str| fill(&fill(text, "joined", joined), "single", single);
    kit::part(ui, row, ("rename", joined), Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::M;
        let pressed = kit::button(ui, &with(words.rename.as_str()), false, true).clicked();
        let room = ui.available_rect_before_wrap();
        lay_line(ui, room.left_center(), &with(words.by_name.as_str()), font(size::TEXT), Look::of(ui).quiet, room.width());
        pressed
    })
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
    CommandRef::with_params("command.batch", json!({ "label": fill(words.rename.as_str(), "single", single), "steps": steps }))
}

/// The name of a stylistic set in the menus of apps: a field for the one every language falls back on.
fn apps_name(ui: &mut Ui, entry: &EntryPane, row: Rect, cx: &mut PlaceCx<'_>, words: &RuleWords) {
    let look = Look::of(ui);
    let label = say(ui, row.left_center(), Align2::LEFT_CENTER, words.apps_name.as_str(), font(size::TEXT), look.quiet);
    let (language, now) = entry.labels.first().cloned().unwrap_or_else(|| ("dflt".to_string(), String::new()));
    let width = NAME_FIELD.min(row.right() - label.right() - gap::S).max(40.0);
    let field = Rect::from_min_size(pos2(label.right() + gap::S, row.center().y - 15.0), vec2(width, 30.0));
    let id = cx.slot.with(("set name", &entry.key.name, entry.key.index));
    let Some(name) = kit::typed(ui, field, id, words.apps_name.as_str(), &now, &title_tag(&entry.key.name), false).entered else { return };
    let name = name.trim();
    let of = json!({ "tag": entry.key.name, "index": entry.key.index, "language": language });
    let Value::Object(mut params) = of else { return };
    if !name.is_empty() {
        params.insert("name".into(), json!(name));
        cx.run("font.features.setLabel", Value::Object(params));
    } else if !now.is_empty() {
        cx.run("font.features.removeLabel", Value::Object(params));
    }
}

/// What apps show for a set without a name of its own.
fn title_tag(tag: &str) -> String {
    effects::name(tag).to_string()
}
