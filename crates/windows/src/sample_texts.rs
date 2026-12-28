//! The page Sample Texts of 22.2.2 Settings: the lists of ready texts, one text per line.

use egui::{ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, icon_button, list_row, text, words};
use glyphcraft_kit::{Cx, Look, Value, gap, json, plain, size};
use glyphcraft_widgets::{Asked, asked, form};

use std::cell::RefCell;
use std::rc::Rc;

/// The room of the list of lists.
const LISTS: f32 = 6.0 * size::CONTROL;

#[derive(Default)]
struct Told {
    words: String,
    /// The list to show after a list was added or removed.
    group: Option<usize>,
}

#[derive(Default)]
pub struct SampleTexts {
    lists: Asked,
    group: usize,
    /// The list that is edited and its text as it is typed, empty lines included.
    draft: Option<(usize, String)>,
    told: Rc<RefCell<Told>>,
}

impl SampleTexts {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let answer = self.lists.get(ui, cx, "settings.listSampleStrings", &json!({}));
        if let Some(group) = self.told.borrow_mut().group.take() {
            self.group = group;
            self.draft = None;
        }
        let Some(answer) = answer else { return };
        let groups: Vec<&Value> = answer.get("groups").and_then(Value::as_array).into_iter().flatten().collect();
        self.group = self.group.min(groups.len().saturating_sub(1));
        let look = Look::of(ui);
        let mut chosen = None;
        ScrollArea::vertical().id_salt("sample lists").max_height(LISTS).min_scrolled_height(LISTS).auto_shrink(false).show(ui, |ui| {
            for (at, group) in groups.iter().enumerate() {
                let on = at == self.group;
                let name = group.get("name").and_then(Value::as_str).unwrap_or_default();
                let (rect, response) = list_row(ui, ("sample list", at), on, size::CONTROL);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
                words(ui, rect, name, look.text);
                if response.clicked() && !on {
                    chosen = Some(at);
                }
            }
        });
        if let Some(at) = chosen {
            self.group = at;
            self.draft = None;
            self.told.borrow_mut().words.clear();
        }
        ui.horizontal(|ui| {
            if icon_button(ui, "plus", "Add a list", true) {
                self.run(cx, "settings.addSampleStringGroup", json!({}));
            }
            if icon_button(ui, "minus", "Remove the list", !groups.is_empty()) {
                self.run(cx, "settings.removeSampleStringGroup", json!({ "group": self.group }));
            }
            ui.add_space(gap::M);
            if button(ui, "Reset Lists") {
                self.run(cx, "settings.resetSampleStrings", json!({}));
            }
        });
        let Some(group) = groups.get(self.group) else { return };
        ui.add_space(gap::M);
        let name = group.get("name").and_then(Value::as_str).unwrap_or_default();
        form::row(ui, "Name", |ui| {
            if let Some(new) = text(ui, "List name", name, true, 240.0) {
                self.run(cx, "settings.renameSampleStringGroup", json!({ "group": self.group, "name": new }));
            }
        });
        if self.draft.as_ref().is_none_or(|(at, _)| *at != self.group) {
            let lines: Vec<&str> = group.get("strings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            self.draft = Some((self.group, lines.join("\n")));
        }
        let told = self.told.borrow().words.clone();
        if !told.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(told).size(size::WORDS).color(look.warn)).wrap());
        }
        ui.label(egui::RichText::new("One text per line").size(size::WORDS).color(look.quiet));
        let room = vec2(ui.available_width(), form::listing_room(ui, gap::S));
        let mut changed = None;
        if let Some((_, draft)) = &mut self.draft {
            let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("sample text"));
            ScrollArea::vertical().id_salt("sample text").auto_shrink(false).show(&mut inside, |ui| {
                let rows = (rect.height() / ui.text_style_height(&egui::TextStyle::Body)).max(1.0) as usize;
                let field = egui::TextEdit::multiline(draft)
                    .font(egui::FontId::proportional(size::WORDS))
                    .background_color(look.paper)
                    .text_color(look.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows);
                let field = ui.add(field);
                field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Text"));
                if field.changed() {
                    changed = Some(draft.lines().filter(|line| !line.trim().is_empty()).map(str::to_owned).collect::<Vec<_>>());
                }
            });
        }
        if let Some(strings) = changed {
            self.run(cx, "settings.setSampleStrings", json!({ "group": self.group, "strings": strings }));
        }
    }

    fn run(&self, cx: &Cx<'_>, command: &'static str, params: Value) {
        let told = Rc::clone(&self.told);
        cx.work(move |session, _, _| {
            let mut told = told.borrow_mut();
            match session.execute(command, &params) {
                Ok(reply) => {
                    told.words.clear();
                    let moves = command != "settings.setSampleStrings" && command != "settings.renameSampleStringGroup";
                    if moves {
                        told.group = reply.get("group").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
                    }
                }
                Err(e) => told.words = plain(&e),
            }
            asked::settings_changed();
            None
        });
    }
}
