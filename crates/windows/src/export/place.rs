//! Where the files go: into a folder, or into the fonts of this computer to test them.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::{button, words};
use glyphcraft_kit::{Cx, Look, Value, gap, json, own, plain, size, t, unsorted};
use glyphcraft_widgets::blocks::{Tabs, folder_path};

use super::Export;

/// How long, in seconds, until a folder is looked for again.
const LOOKED: f64 = 1.0;

/// Whether the folder of the export is there, looked up once a second.
#[derive(Default)]
pub struct There(Option<(String, f64, bool)>);

impl There {
    pub fn is(&mut self, ui: &Ui, folder: &str) -> bool {
        let now = ui.input(|input| input.time);
        match &self.0 {
            Some((of, at, there)) if of == folder && now - at < LOOKED => *there,
            _ => {
                // The browser has no folders; there the files are downloaded.
                let there = cfg!(target_arch = "wasm32") || Path::new(folder).is_dir();
                self.0 = Some((folder.to_owned(), now, there));
                there
            }
        }
    }
}

fn home() -> Option<PathBuf> {
    let var = if cfg!(target_os = "windows") { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// The names of the folders on the way to `folder`, from the person's own folder on where it lies in that.
pub fn folders(folder: &str) -> Vec<String> {
    let path = Path::new(folder);
    let own = home().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)).filter(|rest| rest.components().next().is_some());
    let shown = own.as_deref().unwrap_or(path);
    let names: Vec<String> = shown
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            Component::Prefix(drive) => Some(drive.as_os_str().to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if names.is_empty() { vec![folder.to_owned()] } else { names }
}

/// A row with something at its left and buttons at its right end; `left` gets the room between.
pub fn ends(ui: &mut Ui, right: impl FnOnce(&mut Ui), left: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let mut end = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("end").layout(Layout::right_to_left(Align::Center)));
    right(&mut end);
    let used = end.min_rect();
    let room =
        if used.width() > 0.0 { Rect::from_min_max(rect.min, egui::pos2((used.left() - gap::m()).max(rect.left()), rect.bottom())) } else { rect };
    let mut start = ui.new_child(UiBuilder::new().max_rect(room).id_salt("start").layout(Layout::left_to_right(Align::Center)));
    left(&mut start);
}

impl Export {
    /// The row with the folder; `installs` when the fonts can be installed for testing instead.
    pub(super) fn place(&mut self, ui: &mut Ui, cx: &Cx<'_>, installs: bool) {
        let tested = if installs && self.install { self.installed(ui, cx) } else { 0 };
        let folder = self.choices.folder.clone();
        let there = folder.is_empty() || self.there.is(ui, &folder);
        let testing = installs && self.install;
        let mut pressed = false;
        let mut taken = None;
        ends(
            ui,
            |ui| {
                if !testing {
                    pressed = button(ui, "Choose…");
                } else if tested > 0 {
                    pressed = button(ui, "Remove");
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if installs {
                    taken = Tabs::new("Where the fonts go", &["Folder", "Test Install"], usize::from(self.install)).fitted().show(ui);
                    ui.add_space(gap::m() + 2.0);
                }
                let room = ui.available_width();
                if !testing {
                    let names = if folder.is_empty() { vec![t("No folder").to_owned()] } else { folders(&folder) };
                    let told = if there { folder.clone() } else { format!("{folder}\n{}", t("This folder isn’t there.")) };
                    folder_path(ui, &names, own(&told), !there, room);
                } else if tested > 0 {
                    let (rect, _) = ui.allocate_exact_size(vec2(room, size::control()), Sense::hover());
                    words(ui, rect, unsorted(format!("{tested} test font{} installed", if tested == 1 { "" } else { "s" })), Look::of(ui).quiet);
                }
            },
        );
        if let Some(at) = taken {
            self.install = at == 1;
            self.installs.forget();
        }
        if !pressed {
            return;
        }
        if testing {
            let installs = Rc::clone(&self.installs);
            cx.work_then(
                |session, _, _| session.execute("file.removeTestInstalls", &json!({})).map_err(|e| plain(&e)),
                move |cx, removed| {
                    installs.forget();
                    if let Err(words) = removed {
                        cx.say(words);
                    }
                },
            );
        } else {
            let outcome = Rc::clone(&self.outcome);
            cx.pick_folder(t("Export Folder"), move |_, path| {
                outcome.borrow_mut().folder = Some(path.display().to_string());
                None
            });
        }
    }

    /// How many test fonts there are.
    fn installed(&self, ui: &Ui, cx: &Cx<'_>) -> usize {
        let answer = self.installs.get(ui, cx, "file.testInstalls", &json!({}));
        answer.and_then(|answer| Some(answer.get("files").and_then(Value::as_array)?.len())).unwrap_or(0)
    }
}
