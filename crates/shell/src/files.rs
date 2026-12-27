//! Opening and saving, with the file windows of the system. A window shows one font: another one takes its
//! place, after the question about unsaved changes (`closing`).

use std::path::{Path, PathBuf};

use craft::dialogs::service::{FilePanels, FileService};
use craft::host::{Files as _, PickId, PickRequest, Picked, Wake};
use glyphcraft_kit::engine::io::SaveFormat;
use glyphcraft_kit::{Front, Value, json};

use crate::app::App;

/// What Open offers: sources first, then compiled fonts.
const FONTS: &[&str] = &["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace", "sfd", "otf", "ttf", "ttc", "otc", "woff", "woff2"];

/// The endings of finished fonts, which Export writes and Save doesn't.
const FINISHED: &[&str] = &["otf", "ttf", "ttc", "otc", "woff", "woff2"];

pub struct Files {
    service: FileService,
    pub panels: FilePanels,
    /// The file window that is open.
    asked: Option<PickId>,
}

impl Files {
    pub fn new(ctx: &egui::Context) -> Files {
        let ctx = ctx.clone();
        let (service, panels) = FileService::new(Wake::new(move || ctx.request_repaint()));
        Files { service, panels, asked: None }
    }

    /// Answers the next file window without showing it (the control channel).
    pub fn answer(&self, path: PathBuf, saves: bool) -> Result<(), String> {
        let picked = if saves { Picked::Saved { path, file_type: None } } else { Picked::Paths(vec![path]) };
        self.service.answer_next(picked).map_err(|e| e.to_string())
    }

    /// Whether a file window is open.
    pub fn is_open(&self) -> bool {
        self.asked.is_some()
    }

    fn ask(&mut self, request: PickRequest) {
        if self.asked.is_none() {
            self.asked = Some(self.service.pick(request));
        }
    }
}

impl App {
    pub(crate) fn ask_open(&mut self) {
        self.files.ask(PickRequest::open("document").title("Open").filter("Fonts", FONTS));
    }

    /// Saves to the font's own file; one without a file, or read from a compiled font, asks for a place.
    pub(crate) fn save(&mut self) {
        let Some(doc) = self.session.active() else { return };
        if doc.path.is_none() || SaveFormat::of_source(doc.file_format()).is_none() {
            self.ask_save(None);
        } else {
            self.file_command("file.save", json!({}));
        }
    }

    /// Asks where to save, with `format` or that of the font's own file chosen.
    pub(crate) fn ask_save(&mut self, format: Option<SaveFormat>) {
        let Some(doc) = self.session.active() else { return };
        let own = format.or_else(|| SaveFormat::of_source(doc.file_format())).unwrap_or(SaveFormat::Native);
        let request = PickRequest::save("document").title("Save As");
        let request = SaveFormat::offered(own).into_iter().fold(request, |request, format| request.filter(format.label(), &[format.name()]));
        let request = request.file_name(format!("{}.{}", doc.file_name(), own.name())).suggested_extension(own.name());
        self.files.ask(request);
    }

    /// Takes the answer of a file window, once it has come.
    pub(crate) fn take_picked(&mut self) {
        let Some(id) = self.files.asked else { return };
        let Some(picked) = self.files.service.take_answer(id) else { return };
        self.files.asked = None;
        match picked {
            Picked::Paths(paths) => {
                if let Some(path) = paths.first() {
                    self.file_command("file.open", json!({ "path": path }));
                }
            }
            Picked::Saved { path, .. } if path.extension().is_some_and(|ending| FINISHED.iter().any(|one| ending.eq_ignore_ascii_case(one))) => {
                self.save_given_up();
                "Finished fonts are made with File › Export…, not with Save.".clone_into(&mut self.window.say);
            }
            Picked::Saved { path, .. } => {
                self.file_command("file.saveAs", json!({ "path": path }));
            }
            Picked::Failed(e) | Picked::Unavailable(e) => {
                self.save_given_up();
                self.window.say = e;
            }
            _ => self.save_given_up(),
        }
    }

    pub(crate) fn open_file(&mut self, file: &Path) {
        self.show_font("file.open", &json!({ "path": file }));
    }

    /// Runs a command that brings a font, and shows that font in the place of the one before.
    pub(crate) fn show_font(&mut self, command: &str, params: &Value) {
        let before = self.session.active().map(|doc| doc.id);
        if let Err(e) = self.session.execute(command, params) {
            self.window.say = e.to_string();
            return;
        }
        let now = self.session.active().map(|doc| doc.id);
        if now == before {
            return;
        }
        if let (Some(before), Some(now)) = (before, now) {
            self.close_font(before, now);
        }
        let stand = &mut self.window.stand;
        (stand.front, stand.master) = (Front::Glyphs, None);
        stand.picked.clear();
        self.window.say.clear();
    }

    fn close_font(&mut self, id: u64, now: u64) {
        if !self.in_front(id) {
            return;
        }
        match self.session.execute("file.close", &json!({ "discard": [id] })) {
            Ok(_) => _ = self.desks.remove(&id),
            Err(e) => log::warn!("the font before stays open: {e}"),
        }
        self.in_front(now);
    }

    /// Brings the font `id` to the front: the commands work on that one. `false` when it isn't open.
    pub(crate) fn in_front(&mut self, id: u64) -> bool {
        let Some(at) = self.session.documents().iter().position(|doc| doc.id == id) else { return false };
        self.session.execute("document.activate", &json!({ "index": at })).is_ok()
    }
}
