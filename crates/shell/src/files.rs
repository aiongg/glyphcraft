//! Opening and saving, with the file windows of the system.

use std::path::{Path, PathBuf};

use craft::dialogs::service::{FilePanels, FileService};
use craft::host::{Files as _, PickId, PickRequest, Picked, Wake};
use glyphcraft_kit::engine::io::SaveFormat;
use glyphcraft_kit::json;

use crate::app::App;

/// What Open offers: sources first, then compiled fonts.
const FONTS: &[&str] = &["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace", "sfd", "otf", "ttf", "ttc", "otc", "woff", "woff2"];

/// The endings of finished fonts, which Export writes and Save doesn't.
const FINISHED: &[&str] = &["otf", "ttf", "ttc", "otc", "woff", "woff2"];

/// Whom a file command is for: the font that is saved, none when one is opened, and the window that asked.
#[derive(Clone, Copy, Debug)]
pub struct Whose {
    pub window: u64,
    pub font: Option<u64>,
}

pub struct Files {
    service: FileService,
    pub panels: FilePanels,
    /// The file window that is open.
    asked: Option<(PickId, Whose)>,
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

    fn ask(&mut self, whose: Whose, request: PickRequest) {
        if self.asked.is_none() {
            self.asked = Some((self.service.pick(request), whose));
        }
    }
}

impl App {
    /// The window in hand and its font.
    pub(crate) fn whose(&self) -> Whose {
        Whose { window: self.window.id, font: self.window.font }
    }

    pub(crate) fn ask_open(&mut self) {
        self.files.ask(self.whose(), PickRequest::open("document").title("Open").filter("Fonts", FONTS));
    }

    /// Saves to the font's own file; one without a file, or read from a compiled font, asks for a place.
    pub(crate) fn save(&mut self, whose: Whose) {
        let Some(doc) = whose.font.and_then(|font| self.doc_of(font)) else { return };
        if doc.path.is_none() || SaveFormat::of_source(doc.file_format()).is_none() {
            self.ask_save(whose, None);
        } else {
            self.file_command(whose, "file.save", json!({}));
        }
    }

    /// Asks where to save, with `format` or that of the font's own file chosen.
    pub(crate) fn ask_save(&mut self, whose: Whose, format: Option<SaveFormat>) {
        let Some(doc) = whose.font.and_then(|font| self.doc_of(font)) else { return };
        let own = format.or_else(|| SaveFormat::of_source(doc.file_format())).unwrap_or(SaveFormat::Native);
        let request = PickRequest::save("document").title("Save As");
        let request = SaveFormat::offered(own).into_iter().fold(request, |request, format| request.filter(format.label(), &[format.name()]));
        let request = request.file_name(format!("{}.{}", doc.file_name(), own.name())).suggested_extension(own.name());
        self.files.ask(whose, request);
    }

    /// Takes the answer of a file window, once it has come.
    pub(crate) fn take_picked(&mut self) {
        let Some((id, whose)) = self.files.asked else { return };
        let Some(picked) = self.files.service.take_answer(id) else { return };
        self.files.asked = None;
        match picked {
            Picked::Paths(paths) => {
                if let Some(path) = paths.first() {
                    self.file_command(whose, "file.open", json!({ "path": path }));
                }
            }
            Picked::Saved { path, .. } if path.extension().is_some_and(|ending| FINISHED.iter().any(|one| ending.eq_ignore_ascii_case(one))) => {
                self.save_given_up();
                self.say(whose.window, "Finished fonts are made with File › Export…, not with Save.".to_owned());
            }
            Picked::Saved { path, .. } => self.file_command(whose, "file.saveAs", json!({ "path": path })),
            Picked::Failed(e) | Picked::Unavailable(e) => {
                self.save_given_up();
                self.say(whose.window, e);
            }
            _ => self.save_given_up(),
        }
    }

    pub(crate) fn open_file(&mut self, file: &Path) {
        self.open_with("file.open", &json!({ "path": file }));
    }
}
