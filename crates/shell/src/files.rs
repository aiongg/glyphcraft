//! Opening and saving, with the file windows of the system.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::dialogs::service::{FilePanels, FileService};
use craft::host::{Files as _, PickId, PickRequest, Picked, Wake};
use glyphcraft_kit::cx::{FilesAsk, PickAsk};
use glyphcraft_kit::engine::io::{SaveFormat, font_path};
use glyphcraft_kit::{FilePick, Value, json, plain};

use crate::app::App;

/// What Open offers: sources first, then compiled fonts.
const FONTS: &[&str] = &["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace", "sfd", "otf", "ttf", "ttc", "otc", "woff", "woff2"];

/// The endings of finished fonts, which Export writes and Save doesn't.
const FINISHED: &[&str] = &["otf", "ttf", "ttc", "otc", "woff", "woff2"];

/// Whether the file is a finished font, by its ending.
pub(crate) fn is_finished(path: impl AsRef<Path>) -> bool {
    path.as_ref().extension().is_some_and(|ending| FINISHED.iter().any(|one| ending.eq_ignore_ascii_case(one)))
}

/// Whom a file command is for: the font that is saved, none when one is opened, and the window that asked.
#[derive(Clone, Copy, Debug)]
pub struct Whose {
    pub window: u64,
    pub font: Option<u64>,
}

/// What a file window is open for.
pub(crate) enum For {
    /// A font to open, or a place for the one that is saved.
    Font,
    /// A part of the window, which said what to do with the file.
    Part(PickAsk),
    /// The same for one or more files.
    Files(FilesAsk),
}

pub struct Files {
    service: Arc<FileService>,
    pub panels: FilePanels,
    /// The file window that is open.
    asked: Option<(PickId, Whose, For)>,
    /// The kinds of file Save As offered, in the order of its menu.
    offered: Vec<SaveFormat>,
}

impl Files {
    pub fn new(ctx: &egui::Context) -> Files {
        let ctx = ctx.clone();
        let (service, panels) = FileService::new(Wake::new(move || ctx.request_repaint()));
        let service = Arc::new(service);
        Files { service, panels, asked: None, offered: Vec::new() }
    }

    /// What craft's own steps open and read files with, such as adding a theme, and find their words in.
    pub fn host(&self, catalogs: Arc<craft::i18n::I18n>) -> Arc<craft::host::Host> {
        let app = craft::host::AppInfo { id: crate::themes::APP, name: "GlyphCraft", version: env!("CARGO_PKG_VERSION") };
        let files = Arc::clone(&self.service) as Arc<dyn craft::host::Files>;
        Arc::new(craft::host::Host::builder(app).files(files).i18n(catalogs).lang(craft::i18n::Lang::EN).build())
    }

    /// Answers the next file window without showing it (the control channel).
    pub fn answer(&self, paths: Vec<PathBuf>, saves: bool) -> Result<(), String> {
        let picked = match paths.first().filter(|_| saves) {
            Some(path) => Picked::Saved { path: path.clone(), file_type: None },
            None => Picked::Paths(paths),
        };
        self.service.answer_next(picked).map_err(|e| e.to_string())
    }

    /// Whether a file window is open.
    pub fn is_open(&self) -> bool {
        self.asked.is_some()
    }

    fn ask(&mut self, whose: Whose, request: PickRequest, what: For) {
        if self.asked.is_none() {
            self.asked = Some((self.service.pick(request), whose, what));
        }
    }
}

/// What Save As does with the place the system's dialog gave. The format chosen there decides, and the name ends in it.
/// The dialog has asked about a file that is there already, so that one is replaced; not one whose name was changed here.
fn saved(path: PathBuf, chosen: Option<SaveFormat>, offered: &[SaveFormat]) -> Value {
    let Some(format) = chosen.or_else(|| of_name(&path, offered)) else { return json!({ "path": path, "force": "path" }) };
    if SaveFormat::of_path(&path).is_some_and(|named| named.extension() == format.extension()) {
        return json!({ "path": path, "format": format.name(), "force": "path" });
    }
    let named = if SaveFormat::of_path(&path).is_some() {
        path.with_extension(format.extension())
    } else {
        let mut name = path.into_os_string();
        name.push(".");
        name.push(format.extension());
        PathBuf::from(name)
    };
    json!({ "path": named, "format": format.name() })
}

/// The format for a dialog that doesn't say which one was chosen: that of the font that is there, else the first one
/// `offered` with the ending of the name, since a folder and a single file share theirs.
fn of_name(path: &Path, offered: &[SaveFormat]) -> Option<SaveFormat> {
    let named = SaveFormat::of_path(path)?;
    if path.exists() {
        return Some(named);
    }
    offered.iter().copied().find(|format| format.extension() == named.extension()).or(Some(named))
}

/// The file window with the title, the kinds of file and the name a part gave.
fn of_part(request: PickRequest, pick: FilePick) -> PickRequest {
    let request = request.title(pick.title);
    let request = match pick.kinds.first().and_then(|(_, endings)| endings.first()) {
        Some(ending) if pick.saves => request.suggested_extension(*ending),
        _ => request,
    };
    let request = pick.kinds.iter().fold(request, |request, (name, endings)| request.filter(name.clone(), endings));
    match pick.name {
        Some(name) => request.file_name(name),
        None => request,
    }
}

impl App {
    /// The window in hand and its font.
    pub(crate) fn whose(&self) -> Whose {
        Whose { window: self.window.id, font: self.window.font }
    }

    pub(crate) fn ask_open(&mut self) {
        self.files.ask(self.whose(), PickRequest::open("document").title("Open").filter("Fonts", FONTS), For::Font);
    }

    /// Saves to the font's own file; one without a file, whose file is gone, or read from a compiled font, asks for a place.
    pub(crate) fn save(&mut self, whose: Whose) {
        let Some(doc) = whose.font.and_then(|font| self.doc_of(font)) else { return };
        if doc.path.is_none() || doc.file_is_gone() || SaveFormat::of_source(doc.file_format()).is_none() {
            self.ask_save(whose, None);
        } else {
            self.file_command(whose, "file.save", json!({}));
        }
    }

    /// Why a font can't be a UFO: it has several masters.
    pub(crate) fn too_many_for_ufo(&self, font: u64) -> Option<String> {
        SaveFormat::Ufo.check_font(&self.doc_of(font)?.font).err().map(|e| plain(&e))
    }

    /// The same for a font whose own file is a UFO: it can only be saved in another format.
    pub(crate) fn outgrew_file(&self, font: u64) -> Option<String> {
        let own = SaveFormat::of_source(self.doc_of(font)?.file_format());
        self.too_many_for_ufo(font).filter(|_| matches!(own, Some(SaveFormat::Ufo | SaveFormat::Ufoz)))
    }

    /// Asks where to save, with `format` or that of the font's own file chosen. A format that can't hold the font isn't offered.
    pub(crate) fn ask_save(&mut self, whose: Whose, format: Option<SaveFormat>) {
        let Some(doc) = whose.font.and_then(|font| self.doc_of(font)) else { return };
        let own = format.unwrap_or_else(|| SaveFormat::first_for(doc));
        let holds = |format: &SaveFormat| format.check_font(&doc.font).is_ok();
        let own = if holds(&own) { own } else { SaveFormat::Designspace };
        let name = format!("{}.{}", doc.file_name(), own.extension());
        let request = PickRequest::save("document").title("Save As");
        self.files.offered = SaveFormat::offered(own).into_iter().filter(holds).collect();
        let request = self.files.offered.iter().fold(request, |request, format| request.filter(format.label(), &[format.extension()]));
        let request = request.file_name(name).suggested_extension(own.extension());
        self.files.ask(whose, request, For::Font);
    }

    /// Shows the file window a part of the window in hand asked for.
    pub(crate) fn pick_for_part(&mut self, pick: FilePick, then: PickAsk) {
        let request = if pick.saves { PickRequest::save("part") } else { PickRequest::open("part") };
        self.files.ask(self.whose(), of_part(request, pick), For::Part(then));
    }

    pub(crate) fn pick_files_for_part(&mut self, pick: FilePick, then: FilesAsk) {
        self.files.ask(self.whose(), of_part(PickRequest::open_many("part"), pick), For::Files(then));
    }

    pub(crate) fn pick_folder_for_part(&mut self, title: String, then: PickAsk) {
        self.files.ask(self.whose(), PickRequest::folder("part").title(title), For::Part(then));
    }

    pub(crate) fn pick_folder_then(&mut self, title: String, then: FilesAsk) {
        self.files.ask(self.whose(), PickRequest::folder("part").title(title), For::Files(then));
    }

    fn picked_for_part(&mut self, whose: Whose, picked: Picked, then: PickAsk) {
        let path = match picked {
            Picked::Paths(paths) => paths.into_iter().next().map(font_path),
            Picked::Saved { path, .. } => Some(path),
            Picked::Failed(e) | Picked::Unavailable(e) => return self.say(whose.window, e),
            _ => None,
        };
        let Some(path) = path else { return };
        if whose.font.is_some_and(|font| !self.in_front(font)) {
            return self.say(whose.window, "The file was not used: another font is being changed, or this one was closed.".to_owned());
        }
        if let Some(words) = then(&mut self.session, &path) {
            self.say(whose.window, words);
        }
        self.note_opened(whose.font);
        self.ctx.request_repaint();
    }

    fn picked_files(&mut self, whose: Whose, picked: Picked, then: FilesAsk) {
        let files = match picked {
            Picked::Paths(files) if !files.is_empty() => files.into_iter().map(font_path).collect(),
            Picked::Failed(e) | Picked::Unavailable(e) => return self.say(whose.window, e),
            _ => return,
        };
        let here = self.window.id;
        if whose.font.is_some_and(|font| !self.in_front(font)) || !self.turn_to(whose.window) {
            return self.say(whose.window, "The files were not used: another font is being changed, or this one was closed.".to_owned());
        }
        self.with_cx(|cx| then(cx, files));
        // Unless the files brought another window to the front.
        if self.window.id == whose.window {
            self.turn_to(here);
        }
        self.ctx.request_repaint();
    }

    /// Gives a part the files it asked for.
    pub(crate) fn use_picked(&mut self, whose: Whose, picked: Picked, then: For) {
        match then {
            For::Font => {}
            For::Part(then) => self.act("a chosen file", |app| app.picked_for_part(whose, picked, then)),
            For::Files(then) => self.picked_files(whose, picked, then),
        }
    }

    /// Takes the answer of a file window, once it has come.
    pub(crate) fn take_picked(&mut self) {
        let Some((id, whose, _)) = &self.files.asked else { return };
        let (id, whose) = (*id, *whose);
        let Some(picked) = self.files.service.take_answer(id) else { return };
        if let Some((_, _, then @ (For::Part(_) | For::Files(_)))) = self.files.asked.take() {
            // The file is for the font: it waits until that can be changed.
            if self.is_busy(whose.font) {
                return self.wait_with_file(whose, picked, then);
            }
            return self.use_picked(whose, picked, then);
        }
        match picked {
            Picked::Paths(paths) => {
                if let Some(path) = paths.first() {
                    self.file_command(whose, "file.open", json!({ "path": path }));
                }
            }
            Picked::Saved { path, .. } if is_finished(&path) => {
                self.save_given_up();
                self.say(whose.window, "Finished fonts are made with File › Export…, not with Save.".to_owned());
            }
            Picked::Saved { path, file_type } => {
                let chosen = file_type.and_then(|at| self.files.offered.get(at)).copied();
                self.file_command(whose, "file.saveAs", saved(path, chosen, &self.files.offered));
            }
            Picked::Failed(e) | Picked::Unavailable(e) => {
                self.save_given_up();
                self.say(whose.window, e);
            }
            _ => self.save_given_up(),
        }
    }

    pub(crate) fn open_file(&mut self, file: &Path) {
        self.file_command(self.whose(), "file.open", json!({ "path": file }));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Replace in the system's dialog replaces the font that is there, in the format chosen in it.
    #[test]
    fn save_as_over_a_font_replaces_it() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-replace-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Old.glyphcraft");
        std::fs::write(&path, "not this").unwrap();
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));

        app.files.answer(vec![path.clone()], true).unwrap();
        app.ask_save(Whose { window, font: Some(font) }, Some(SaveFormat::Native));
        let began = Instant::now();
        while app.files.is_open() && began.elapsed() < Duration::from_secs(10) {
            // What the app does at the end of each frame: without it no answer arrives.
            app.files.panels.pump(None::<&eframe::Frame>);
            app.take_picked();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.notices.is_empty(), "{:?}", app.notices);
        assert_ne!(std::fs::read(&path).unwrap(), b"not this");
        assert_eq!(saved(path.clone(), Some(SaveFormat::Glyphs), &[])["path"], json!(folder.join("Old.glyphs")));
        // A dialog that doesn't say which was chosen: the form that is there, else the first one offered.
        let offered = SaveFormat::offered(SaveFormat::Folder);
        assert_eq!(saved(path, None, &offered)["format"], json!("glyphcraft"));
        assert_eq!(saved(folder.join("New.glyphcraft"), None, &offered)["format"], json!("glyphcraftfolder"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A UFO that got a second master: Save says so and offers a format that holds both, and no file is written.
    #[test]
    fn a_ufo_with_two_masters_is_saved_as_another_format() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-two-masters-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.session.execute("file.saveAs", &json!({ "path": folder.join("One.ufo") })).unwrap();
        app.session.execute("font.axes.add", &json!({})).unwrap();
        app.session.execute("font.master.add", &json!({ "axes": { "wght": 700 }, "name": "Bold" })).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));

        let whose = Whose { window, font: Some(font) };
        app.save(whose);
        assert_eq!(app.notices.len(), 1);
        assert!(app.doc_of(font).unwrap().modified());
        app.files.answer(vec![folder.join("Two.designspace")], true).unwrap();
        app.ask_save(whose, None);
        assert_eq!(app.files.offered.first(), Some(&SaveFormat::Designspace));
        assert!(!app.files.offered.contains(&SaveFormat::Ufo));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
