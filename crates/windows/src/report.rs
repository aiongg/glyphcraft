//! What an export wrote: each file with its messages.

use std::collections::BTreeSet;
use std::path::Path;

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::button;
use glyphcraft_kit::{Cx, Look, Value, gap, icons, size};

use crate::export::{line, quiet};

/// One font or file of an export.
struct Entry {
    name: String,
    files: Vec<String>,
    messages: Vec<String>,
    /// It was asked for and is not there.
    failed: bool,
}

#[derive(Default)]
pub struct Report {
    pub words: String,
    pub folder: String,
    entries: Vec<Entry>,
    /// The messages about no file in particular.
    general: Vec<String>,
    /// The entries folded otherwise than they start.
    turned: BTreeSet<usize>,
}

impl Report {
    pub fn to(folder: String) -> Report {
        Report { folder, ..Report::default() }
    }

    /// Takes what a reply of an export command says about its files; `paths` are all the files it names.
    pub fn add(&mut self, reply: &Value, paths: &[String]) {
        match reply.get("fonts").and_then(Value::as_array) {
            Some(fonts) => {
                for font in fonts {
                    let files = list(font, "files").filter_map(|file| word(file, "path").or_else(|| word(file, "name"))).map(file_name).collect();
                    let messages = list(font, "warnings").filter_map(|one| one.as_str().map(str::to_owned)).collect();
                    let name = word(font, "instance").unwrap_or_default().to_owned();
                    self.entries.push(Entry { name, files, messages, failed: false });
                }
            }
            None => paths.iter().for_each(|path| self.file(path)),
        }
        for warning in list(reply, "warnings").filter_map(Value::as_str) {
            if !self.general.iter().any(|one| one == warning) {
                self.general.push(warning.to_owned());
            }
        }
        for skipped in list(reply, "skipped") {
            let name = skipped.as_str().or_else(|| ["instance", "glyph", "name"].iter().find_map(|key| word(skipped, key))).unwrap_or_default();
            let messages = word(skipped, "reason").map(str::to_owned).into_iter().collect();
            self.entries.push(Entry { name: name.to_owned(), files: Vec::new(), messages, failed: true });
        }
    }

    /// A file without messages.
    pub fn file(&mut self, path: &str) {
        let name = file_name(path);
        self.entries.push(Entry { name: name.clone(), files: vec![name], messages: Vec::new(), failed: false });
    }

    /// The files named so far were put into others and removed; their messages stay.
    pub fn packed(&mut self) {
        self.entries.iter_mut().for_each(|entry| entry.files.clear());
        self.entries.retain(|entry| !entry.messages.is_empty());
    }

    /// Draws the report; `true` when it is done with.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        let mut done = false;
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let buttons = [FooterButton::new("Done", DialogRole::Accept)];
            let (foot, in_folder) = FooterBar::buttons(buttons).show_footer_leading(ui, |ui, _| button(ui, "Show in Folder"));
            done = foot.picked == Some(0);
            if in_folder == Some(true) {
                cx.show_in_folder(&self.folder);
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&self.words).size(size::WORDS).color(Look::of(ui).text)).wrap());
                ui.add_space(gap::S);
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.list(ui));
            });
        });
        done
    }

    fn list(&mut self, ui: &mut Ui) {
        for message in &self.general {
            line(ui, message, false, false);
        }
        let alone = self.entries.len() == 1;
        for (at, entry) in self.entries.iter().enumerate() {
            let title = match entry.files.as_slice() {
                [file] => file,
                _ => &entry.name,
            };
            let count = entry.messages.len();
            let heading = match (entry.failed, count) {
                (true, _) => format!("{title}: not written"),
                (false, 0) => title.clone(),
                (false, 1) => format!("{title}: 1 message"),
                (false, _) => format!("{title}: {count} messages"),
            };
            if count == 0 && entry.files.len() < 2 {
                ui.horizontal(|ui| {
                    ui.add_space(size::ICON + gap::S);
                    quiet(ui, &heading);
                });
                continue;
            }
            // What is wrong or alone is open at the start.
            let open = (entry.failed || alone) != self.turned.contains(&at);
            if fold(ui, &heading, open) && !self.turned.remove(&at) {
                self.turned.insert(at);
            }
            if !open {
                continue;
            }
            ui.indent(("report", at), |ui| {
                if entry.files.len() > 1 {
                    entry.files.iter().for_each(|file| quiet(ui, file));
                }
                for message in &entry.messages {
                    line(ui, message, entry.failed, false);
                }
            });
        }
    }
}

/// The heading of a group that folds; `true` when it was clicked.
pub(crate) fn fold(ui: &mut Ui, words: &str, open: bool) -> bool {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
    let arrow = if open { "chevron-down" } else { "chevron-right" };
    icons::paint(ui.painter(), egui::pos2(rect.left() + size::ICON / 2.0, rect.center().y), arrow, 12.0, look.icon);
    let text = rect.with_min_x(rect.left() + size::ICON + gap::S);
    glyphcraft_kit::controls::words(ui, text, words, look.quiet);
    response.clicked()
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn word<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}
