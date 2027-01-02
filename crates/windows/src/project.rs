//! 22.2.13 Export Project: export setups for a font, kept in a file of their own.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Layout, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, check, icon_button, longer, number, text};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, count, gap, json, plain, size, t, told, way};
use glyphcraft_widgets::form;
use glyphcraft_widgets::side_list::{self, Did, Item};

/// The width of the list of instances.
const LIST: f32 = 280.0;
/// The buttons under it.
const DUPLICATE: &str = "Duplicate";
const TAKE: &str = "Take from Font";

/// The width of the list where its buttons have longer words than in English.
fn list_wide(ui: &Ui) -> f32 {
    LIST + longer(ui, &[DUPLICATE.into()]) + longer(ui, &[TAKE.into()])
}

/// The room of the sentences and the buttons at the foot.
fn foot_high() -> f32 {
    2.0 * size::control() + 2.0 * gap::m()
}

#[derive(Default)]
struct View {
    /// What `project.describe` says; `None` while no project is open.
    told: Option<Value>,
    /// The chosen entries, by their place in the list.
    chosen: Vec<usize>,
    /// What the last command said, in English.
    words: String,
    failed: bool,
}

#[derive(Default)]
pub struct ExportProject {
    /// The project was asked about.
    asked: bool,
    /// TrueType and PostScript curves.
    outlines: Option<[bool; 2]>,
    view: Rc<RefCell<View>>,
}

/// Reads the active project again.
fn describe(session: &mut Session, view: &mut View) {
    let mut params = json!({});
    if !view.chosen.is_empty()
        && let Some(map) = params.as_object_mut()
    {
        map.insert("select".to_owned(), json!(view.chosen));
    }
    // A chosen entry can be gone: ask again for the first.
    let told = session.query("project.describe", &params).or_else(|_| session.query("project.describe", &json!({})));
    view.told = told.ok();
    view.chosen = match view.told.as_ref().and_then(|told| told.get("selected")?.as_array()) {
        Some(all) => all.iter().filter_map(|one| one.as_u64().and_then(|at| usize::try_from(at).ok())).collect(),
        None => Vec::new(),
    };
}

/// Runs `command`, keeps what `say` makes of its answer, and reads the project again.
fn act(cx: &Cx<'_>, view: &Rc<RefCell<View>>, command: &'static str, params: Value, choose: Option<Vec<usize>>) {
    let view = Rc::clone(view);
    cx.work(move |session, _, _| {
        let result = session.execute(command, &params);
        let mut view = view.borrow_mut();
        match result {
            Ok(reply) => {
                view.failed = false;
                view.words = said(command, &reply);
                if let Some(choose) = choose {
                    view.chosen = choose;
                }
            }
            Err(e) => {
                view.failed = true;
                view.words = plain(&e);
            }
        }
        describe(session, &mut view);
        None
    });
}

/// The sentence after a command: what was written, or the first warning.
fn said(command: &str, reply: &Value) -> String {
    if command == "project.export" {
        let written = reply.get("written").and_then(Value::as_u64).unwrap_or(0);
        let folder = reply.get("destination").and_then(Value::as_str).unwrap_or_default();
        let left = reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len);
        return match left {
            0 => format!("{written} file{} written to {folder}", if written == 1 { "" } else { "s" }),
            _ => format!("{written} file{} written to {folder}, {left} left out", if written == 1 { "" } else { "s" }),
        };
    }
    reply.get("warnings").and_then(Value::as_array).and_then(|all| all.first()?.as_str()).unwrap_or_default().to_owned()
}

/// Asks for a file and runs `command` with its path under `key`.
fn with_file(cx: &Cx<'_>, view: &Rc<RefCell<View>>, pick: FilePick, command: &'static str, key: &'static str) {
    let view = Rc::clone(view);
    cx.pick(pick, move |session, path| {
        let result = session.execute(command, &json!({ key: path }));
        let mut view = view.borrow_mut();
        view.failed = result.is_err();
        view.words = match result {
            Ok(reply) => said(command, &reply),
            Err(e) => plain(&e),
        };
        describe(session, &mut view);
        None
    });
}

fn project_file(saves: bool, title: &'static str) -> FilePick {
    let kinds = vec![(t("Export Project").to_owned(), vec!["glyphcraftproject"])];
    FilePick { saves, title: t(title).to_owned(), kinds, name: saves.then(|| "Export.glyphcraftproject".to_owned()) }
}

impl Part for ExportProject {
    fn room(&self) -> Room {
        Room::Size([760.0, 520.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !self.asked {
            self.asked = true;
            let view = Rc::clone(&self.view);
            cx.work(move |session, _, _| {
                describe(session, &mut view.borrow_mut());
                None
            });
        }
        let told = self.view.borrow().told.clone();
        let Some(told) = told else {
            self.none(ui, cx);
            return;
        };
        let height = (ui.available_height() - foot_high()).max(0.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_min_height(height);
            self.body(ui, cx, &told);
        });
        self.foot(ui, cx, &told);
    }
}

impl ExportProject {
    fn none(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        ui.label(egui::RichText::new(t("No export project is open.")).size(size::WORDS).color(look.quiet));
        ui.add_space(gap::s());
        ui.horizontal(|ui| {
            if button(ui, "New Project") {
                let font = cx.doc().and_then(|doc| doc.path.clone());
                let params = font.map_or_else(|| json!({}), |font| json!({ "font": font }));
                act(cx, &self.view, "file.newProject", params, None);
            }
            if button(ui, "Open…") {
                with_file(cx, &self.view, project_file(false, "Open Export Project"), "project.open", "path");
            }
        });
        self.words(ui);
    }

    fn words(&self, ui: &mut Ui) {
        let view = self.view.borrow();
        if !view.words.is_empty() {
            let look = Look::of(ui);
            let ink = if view.failed { look.bad } else { look.quiet };
            ui.add(egui::Label::new(egui::RichText::new(told(&view.words)).size(size::WORDS).color(ink)).wrap());
        }
    }

    fn body(&mut self, ui: &mut Ui, cx: &Cx<'_>, told: &Value) {
        let project = |key: &str| told.get("project").and_then(|project| project.get(key)).and_then(Value::as_str).map(str::to_owned);
        let rows = [("Font", project("font"), "project.linkFont"), ("Export Folder", project("destination"), "project.setExportDestination")];
        for (name, value, command) in rows {
            form::row(ui, name, |ui| {
                ui.push_id(command, |ui| {
                    if button(ui, "Choose…") {
                        if command == "project.linkFont" {
                            let kinds = vec![(t("Fonts").to_owned(), vec!["glyphcraft", "glyphs", "ufo", "designspace"])];
                            let pick = FilePick { saves: false, title: t("Choose Font").to_owned(), kinds, name: None };
                            with_file(cx, &self.view, pick, command, "font");
                        } else {
                            let view = Rc::clone(&self.view);
                            cx.pick_folder(t("Export Folder"), move |session, path| {
                                let result = session.execute("project.setExportDestination", &json!({ "folder": path }));
                                let mut view = view.borrow_mut();
                                view.failed = result.is_err();
                                view.words = result.err().map(|e| plain(&e)).unwrap_or_default();
                                describe(session, &mut view);
                                None
                            });
                        }
                    }
                });
                ui.add(egui::Label::new(egui::RichText::new(value.as_deref().unwrap_or(t("None"))).size(size::WORDS)).truncate());
            });
        }
        ui.add_space(gap::m());
        let height = ui.available_height().max(0.0);
        ui.horizontal_top(|ui| {
            let wide = list_wide(ui);
            ui.allocate_ui_with_layout(vec2(wide, height), way::layout(Layout::top_down(Align::Min)), |ui| {
                ui.set_width(wide);
                self.list(ui, cx, told);
            });
            let (rule, _) = ui.allocate_exact_size(vec2(gap::l(), height), Sense::hover());
            ui.painter().vline(rule.center().x, rule.y_range(), Look::of(ui).rule());
            let fields = way::layout(Layout::top_down(Align::Min));
            ui.allocate_ui_with_layout(vec2(ui.available_width(), height), fields, |ui| self.fields(ui, cx, told));
        });
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, told: &Value) {
        let all = told.get("project").and_then(|project| project.get("instances")?.as_array());
        let entries: Vec<(&str, bool)> = all
            .into_iter()
            .flatten()
            .map(|one| {
                let name = one.get("name").and_then(Value::as_str).unwrap_or_default();
                (name, one.get("active").and_then(Value::as_bool).unwrap_or(true))
            })
            .collect();
        let items: Vec<Item<'_>> = entries.iter().map(|(name, active)| Item { name, off: !active }).collect();
        let chosen = self.view.borrow().chosen.clone();
        let count = items.len();
        let view = Rc::clone(&self.view);
        let did = side_list::show(ui, "project entries", &items, &chosen, None, |ui| {
            if icon_button(ui, "plus", "Add an instance", true) {
                act(cx, &view, "project.addInstance", json!({}), Some(vec![count]));
            }
            if icon_button(ui, "minus", "Remove the instance", !chosen.is_empty()) {
                act(cx, &view, "project.removeInstances", json!({ "instances": chosen }), Some(Vec::new()));
            }
            if button_if(ui, DUPLICATE, !chosen.is_empty()) {
                act(cx, &view, "project.duplicateInstances", json!({ "instances": chosen }), None);
            }
            if button(ui, TAKE) {
                act(cx, &view, "project.revertInstances", json!({}), Some(Vec::new()));
            }
        });
        match did {
            Some(Did::Chose(now)) => {
                let view = Rc::clone(&self.view);
                cx.work(move |session, _, _| {
                    let mut view = view.borrow_mut();
                    view.chosen = now;
                    describe(session, &mut view);
                    None
                });
            }
            Some(Did::Moved(from, to)) => {
                // Its place in the new list, with the row itself taken out.
                let at = if to > from { to.saturating_sub(1) } else { to };
                act(cx, &self.view, "project.moveInstances", json!({ "instances": [from], "to": at }), Some(vec![at]));
            }
            None => {}
        }
    }

    /// The settings of the chosen entries; a change goes to all of them.
    fn fields(&mut self, ui: &mut Ui, cx: &Cx<'_>, told: &Value) {
        let chosen = self.view.borrow().chosen.clone();
        let Some(first) = told.get("fields").and_then(Value::as_array).and_then(|all| all.first()) else { return };
        let change = |changes: Value| {
            act(cx, &self.view, "project.editInstance", json!({ "instance": chosen.first(), "changes": changes.clone() }), None);
        };
        let change_all = |changes: Value| {
            if chosen.len() > 1 {
                act(cx, &self.view, "project.editInstance", json!({ "instances": chosen, "changes": changes }), None);
            } else {
                change(changes);
            }
        };
        ui.push_id(chosen.first(), |ui| {
            form::row(ui, "Export", |ui| {
                let on = first.get("active").and_then(Value::as_bool).unwrap_or(true);
                if let Some(on) = check(ui, "Active", on) {
                    change_all(json!({ "active": on }));
                }
            });
            if chosen.len() > 1 {
                let words = count!(chosen.len(), "{n} instance chosen", "{n} instances chosen");
                ui.label(egui::RichText::new(words.shown()).size(size::WORDS).color(Look::of(ui).quiet));
                return;
            }
            form::row(ui, "Style Name", |ui| {
                let name = first.get("name").and_then(Value::as_str).unwrap_or_default();
                if let Some(name) = text(ui, "Style Name", name, true, 180.0) {
                    change(json!({ "styleName": name }));
                }
            });
            for (name, key, most) in [("Weight Class", "weightClass", 1000.0), ("Width Class", "widthClass", 9.0)] {
                if first.get("type").and_then(Value::as_str) == Some("variable") {
                    break;
                }
                form::row(ui, name, |ui| {
                    if let Some(value) = number(ui, name, first.get(key).and_then(Value::as_f64), true, 80.0) {
                        change(json!({ key: value.round().clamp(1.0, most) as u64 }));
                    }
                });
            }
        });
    }

    /// Why Export is not possible or what the last command said, over the buttons.
    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, told: &Value) {
        let project = told.get("project");
        let saved = project.and_then(|project| project.get("path")).is_some_and(|path| !path.is_null());
        let modified = project.and_then(|project| project.get("modified")).and_then(Value::as_bool).unwrap_or(false);
        let blocked: Vec<(&str, &str)> = told
            .get("blocked")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|one| Some((one.get("code")?.as_str()?, one.get("message")?.as_str()?)))
            .collect();
        // Export saves first, so these two do not stop it.
        let stop = blocked.iter().find(|(code, _)| !matches!(*code, "neverSaved" | "unsaved"));
        let why = match stop {
            Some((_, message)) => Some((*message).to_owned()),
            None if !saved => Some("Save the project before exporting.".to_owned()),
            None => None,
        };
        if let Some(why) = why {
            let mut letters = why.chars();
            let why: String = letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect());
            ui.label(egui::RichText::new(glyphcraft_kit::told(&why)).size(size::WORDS).color(Look::of(ui).warn));
        }
        self.words(ui);
        ui.add_space(gap::s());
        let mut outlines = self.outlines.unwrap_or([true, false]);
        ui.horizontal(|ui| {
            if button(ui, "Open…") {
                with_file(cx, &self.view, project_file(false, "Open Export Project"), "project.open", "path");
            }
            if button_if(ui, "Save", modified || !saved) {
                self.save(cx, saved);
            }
            if button_if(ui, "Close Project", !modified) {
                act(cx, &self.view, "project.close", json!({}), Some(Vec::new()));
            }
            ui.add_space(gap::m());
            for (at, name) in [(0, "TTF"), (1, "OTF")] {
                if let Some(slot) = outlines.get_mut(at)
                    && let Some(on) = check(ui, name, *slot)
                {
                    *slot = on;
                }
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                let chosen: Vec<&str> =
                    [("truetype", outlines[0]), ("cff", outlines[1])].iter().filter_map(|(name, on)| on.then_some(*name)).collect();
                let ready = stop.is_none() && saved && !chosen.is_empty();
                if button_if(ui, "Export", ready) {
                    if modified {
                        act(cx, &self.view, "project.save", json!({}), None);
                    }
                    act(cx, &self.view, "project.export", json!({ "outlines": chosen }), None);
                }
            });
        });
        self.outlines = Some(outlines);
    }

    fn save(&self, cx: &Cx<'_>, saved: bool) {
        if saved {
            act(cx, &self.view, "project.save", json!({}), None);
        } else {
            with_file(cx, &self.view, project_file(true, "Save Export Project"), "project.save", "path");
        }
    }
}
