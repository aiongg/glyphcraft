//! 22.2.12 Extensions: find, install, switch off and remove modules and macros.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Layout, ScrollArea, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, search};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, json, plain, size};
use glyphcraft_widgets::blocks::segments;
/// The kinds of entries to show, each with the engine's name.
const STATES: [(&str, &str); 3] = [("All", "all"), ("Installed", "installed"), ("Not Installed", "notInstalled")];
/// The entries drawn; the search finds the rest.
const ENTRIES: usize = 200;

#[derive(Default)]
struct View {
    /// What `pluginManager.list` says.
    told: Option<Value>,
    words: String,
}

#[derive(Default)]
pub struct Extensions {
    search: String,
    state: usize,
    /// What the list was asked with.
    asked: Option<Value>,
    view: Rc<RefCell<View>>,
}

fn list(session: &mut Session, view: &mut View, asked: &Value) {
    match session.query("pluginManager.list", asked) {
        Ok(told) => view.told = Some(told),
        Err(e) => view.words = plain(&e),
    }
}

impl Extensions {
    /// Runs `command` and reads the list again.
    fn act(&self, cx: &Cx<'_>, command: &'static str, params: Value) {
        let (view, asked) = (Rc::clone(&self.view), self.asked.clone().unwrap_or_else(|| json!({})));
        cx.work(move |session, _, _| {
            let result = session.execute(command, &params);
            let mut view = view.borrow_mut();
            view.words = result.err().map(|e| plain(&e)).unwrap_or_default();
            list(session, &mut view, &asked);
            None
        });
    }

    fn install_file(&self, cx: &Cx<'_>) {
        let (view, asked) = (Rc::clone(&self.view), self.asked.clone().unwrap_or_else(|| json!({})));
        let kinds = vec![("Extensions".to_owned(), vec!["wasm", "fcmacro"])];
        let pick = FilePick { saves: false, title: "Install from File".to_owned(), kinds, name: None };
        cx.pick(pick, move |session, path| {
            let result = session.execute("plugin.installFromFile", &json!({ "path": path }));
            let mut view = view.borrow_mut();
            view.words = result.err().map(|e| plain(&e)).unwrap_or_default();
            list(session, &mut view, &asked);
            None
        });
    }

    fn entry(&self, ui: &mut Ui, cx: &Cx<'_>, entry: &Value) {
        let look = Look::of(ui);
        let words = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let on = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
        let id = words("id");
        let installed = on("installed");
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(words("title")).size(size::WORDS).strong());
            let version = if installed { words("installedVersion") } else { words("version") };
            let by = [words("vendor"), version].into_iter().filter(|one| !one.is_empty()).collect::<Vec<_>>().join(", ");
            ui.label(egui::RichText::new(by).size(size::SMALL).color(look.quiet));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if installed {
                    if button(ui, "Remove") {
                        self.act(cx, "pluginManager.remove", json!({ "id": id }));
                    }
                    // Only a module has a switch.
                    if let Some(enabled) = entry.get("enabled").and_then(Value::as_bool)
                        && words("kind") != "macro"
                        && button(ui, if enabled { "Turn Off" } else { "Turn On" })
                    {
                        self.act(cx, "plugin.setEnabled", json!({ "id": id, "enabled": !enabled }));
                    }
                }
                let update = installed && on("update");
                if (!installed || update) && button_if(ui, if update { "Update" } else { "Install" }, !on("network")) {
                    self.act(cx, "pluginManager.install", json!({ "id": id }));
                }
                let page = words("homepage");
                if page.starts_with("https://") && button(ui, "Website") {
                    cx.open_page(page);
                }
            });
        });
        for (words, ink) in [(words("description"), look.quiet), (words("lastError"), look.bad)] {
            if !words.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(words).size(size::SMALL).color(ink)).wrap());
            }
        }
        ui.add_space(gap::M);
    }
}

impl Part for Extensions {
    fn room(&self) -> Room {
        Room::Size([640.0, 520.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        ui.horizontal(|ui| {
            search(ui, "Search", &mut self.search, false, 200.0);
            let names: Vec<&str> = STATES.iter().map(|state| state.0).collect();
            if let Some(at) = segments(ui, "Show", self.state, &names, 320.0) {
                self.state = at;
            }
        });
        let asked = json!({ "state": STATES.get(self.state).map_or("all", |state| state.1), "query": self.search.trim() });
        if self.asked.as_ref() != Some(&asked) {
            self.asked = Some(asked.clone());
            let view = Rc::clone(&self.view);
            cx.work(move |session, _, _| {
                list(session, &mut view.borrow_mut(), &asked);
                None
            });
        }
        ui.add_space(gap::M);
        let words = "Extensions add filters, checks, drawing views, file formats and macros.";
        ui.label(egui::RichText::new(words).size(size::WORDS).color(Look::of(ui).quiet));
        ui.add_space(gap::S);
        let (told, said) = {
            let view = self.view.borrow();
            (view.told.clone(), view.words.clone())
        };
        let look = Look::of(ui);
        if !said.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(said).size(size::WORDS).color(look.warn)).wrap());
        }
        let entries: Vec<&Value> = told.as_ref().and_then(|told| told.get("entries")?.as_array()).into_iter().flatten().collect();
        let height = (ui.available_height() - size::CONTROL - gap::M).max(size::CONTROL);
        ScrollArea::vertical().id_salt("extensions").auto_shrink(false).max_height(height).show(ui, |ui| {
            if told.is_some() && entries.is_empty() {
                ui.label(egui::RichText::new("No extensions.").size(size::WORDS).color(look.quiet));
            }
            for (at, entry) in entries.iter().take(ENTRIES).enumerate() {
                ui.push_id(at, |ui| self.entry(ui, cx, entry));
            }
            let more = entries.len().saturating_sub(ENTRIES);
            if more > 0 {
                ui.label(egui::RichText::new(format!("{more} more")).size(size::WORDS).color(look.quiet));
            }
        });
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::CONTROL), Layout::left_to_right(Align::Center), |ui| {
            if button(ui, "Install from File…") {
                self.install_file(cx);
            }
            if button(ui, "Reload") {
                self.act(cx, "pluginManager.reloadIndexes", json!({}));
            }
        });
    }
}
