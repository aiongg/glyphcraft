//! Commands whose path parameter comes from a file picker.
//!
//! A command in [`PICKED`] that arrives without its path asks the host's file service instead of running. The
//! answer comes back on a later frame ([`Picks::poll`]) and posts the command again with the path filled: once per
//! chosen file for File › Open…, once with every chosen file for File › Import › Outlines….
//!
//! | Command | Picker |
//! |---|---|
//! | `file.open` | several files of every format `file.open` reads ([`super::open::OPEN_EXTENSIONS`]), and modules and macros, which install ([`super::dropped::open_as_install`]) |
//! | `file.openFolder` | a folder (a `.ufo`, `.glyphspackage` or `.sfdir` source) |
//! | `file.saveAs` | a file to write, offered under the document's name (`DocState::file_name`) with its format's extension; each format is a file type of its own |
//! | `file.exportWithModule` | a file to write, offered as the document's title with the format module's first extension |
//! | `file.save` | as Save As, for a document without a file it can write back to (never saved, or a compiled font) |
//! | `file.importOutlines` | several SVG, PDF or EPS files, into `files`; `canvas::images::drop::picked` shows them in the window Import Outlines |
//! | `bitmap.importStrikes` | several bitmap font files, into `paths` |
//! | `glyph.addImage` | several image files, into `files`; `canvas::images::drop::picked` says which glyphs they go on |
//! | `file.print` with `saveAs` | a PDF file to write the pages to, into `output` |
//! | `project.save` | a `.glyphcraftproject` file, for a project never saved |
//! | `project.linkFont` | a font source for the project to link, into `font` |
//! | `project.setExportDestination` | a folder to export into, into `folder` |
//! | `tableViewer.openFont`, `tableViewer.compareWithFile` | a compiled font for the Table Viewer ([`COMPILED_EXTENSIONS`]) |
//! | `plugin.installFromFile` | a `.wasm` module or `.fcmacro` macro, unless `dataBase64` or `name` names the file |
//! | `view.filterByEncodingFile` | an encoding file, unless `name` names a built-in encoding |
//! | `settings.importShortcuts`, `settings.exportShortcuts` | a JSON file of keyboard shortcuts to read, unless `shortcuts` gives them, or to write |
//! | `kerning.loadPairList` | a list file for the Pairs & Phrases panel, unless `text` or `reset` names the list |
//! | `layer.setIColorImage`, `layer.setSvgImage` | the picture of an iColor layer, or the SVG file of an svg layer |
//! | `attributes.addAttribute` with the pattern image | the picture, into `image` |
//! | `macroPanel.open`, `macroPanel.save` | a `.fcmacro` file to read into the Macro Panel's editor, or to write it to |
//!
//! Engine and shell commands alike: a shell command of the table asks before it runs, as an engine command does.
//!
//! The answer belongs to the font that was in front when the picker opened, or to the project the command is about: it
//! comes back as [`Msg::For`]. Only the commands of [`ANYWHERE`] go on without that font. A place opens a picker of its
//! own with [`Picks::pick`], under the same rule.
//!
//! A chosen save name without an extension gets the offered one (the file service's extension policy). Where the window
//! offered several file types, a typed ending of one of them decides, also when the window put or left the ending of
//! the chosen type behind it ([`meant_name`]). When a file of the name made so is there, the window opens again with that name:
//! what it asked about replacing was about the other one.

use std::path::{Path, PathBuf};

use craft::host::{Host, PickId, PickRequest, Picked};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::assets::MAX_ADD_IMAGE_FILES;
use glyphcraft_engine::cmd::file_picker::meant_name;
use glyphcraft_engine::cmd::import_drawings::MAX_IMPORT_FILES;
use glyphcraft_engine::io::SaveFormat;
use glyphcraft_engine::{DocState, Session};
use glyphcraft_model::SourceFormat;
use serde_json::{Value, json};

use super::about::About;
use super::tongue::Tongue;
use super::{GlyphCraftApp, Msg};

/// `(command, parameter)`: the commands the app completes with a picker, and the parameter the path goes into.
pub const PICKED: &[(&str, &str)] = &[
    ("file.open", "path"),
    ("file.openFolder", "path"),
    ("file.saveAs", "path"),
    ("file.exportWithModule", "path"),
    ("file.save", "path"),
    ("file.importOutlines", "files"),
    ("bitmap.importStrikes", "paths"),
    ("file.print", "output"),
    ("glyph.addImage", "files"),
    ("project.save", "path"),
    ("project.linkFont", "font"),
    ("project.setExportDestination", "folder"),
    ("tableViewer.openFont", "path"),
    ("tableViewer.compareWithFile", "path"),
    ("plugin.installFromFile", "path"),
    ("view.filterByEncodingFile", "path"),
    ("settings.importShortcuts", "path"),
    ("settings.exportShortcuts", "path"),
    ("macroPanel.open", "path"),
    ("macroPanel.save", "path"),
    ("kerning.loadPairList", "path"),
    ("layer.setIColorImage", "path"),
    ("layer.setSvgImage", "path"),
    ("attributes.addAttribute", "image"),
];

/// The commands of [`PICKED`] that are about no open font: they open files, or read and write what belongs to the app.
const ANYWHERE: &[&str] = &[
    "file.open",
    "file.openFolder",
    "tableViewer.openFont",
    "tableViewer.compareWithFile",
    "plugin.installFromFile",
    "settings.importShortcuts",
    "settings.exportShortcuts",
    "macroPanel.open",
    "macroPanel.save",
    "kerning.loadPairList",
];

/// What the answer for `command` is about. A project command gets its project's id, so that it stays with that one.
fn about(session: &Session, command: &mut CommandRef) -> Option<About> {
    let id = command.id.as_str();
    if ANYWHERE.contains(&id) {
        return None;
    }
    if !id.starts_with("project.") {
        return About::active(session);
    }
    let project = match command.params.get("project").filter(|v| !v.is_null()) {
        Some(given) => given.as_u64()?,
        // As the request names it.
        None if id == "project.save" => session.projects().last()?.id,
        None => session.active_project()?.id,
    };
    let mut params = command.params.as_object().cloned().unwrap_or_default();
    params.insert("project".into(), json!(project));
    command.params = Value::Object(params);
    About::project(session, project)
}

/// Most files one picker answer opens; the rest are left alone.
pub const MAX_OPENED: usize = 64;

/// The formats the save commands write (the `format` names of `file.saveAs`).
const SAVE_EXTENSIONS: [&str; 6] = ["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace"];
/// A new document's format, and the format a document Save cannot write back to is saved in.
const NATIVE_EXTENSION: &str = "glyphcraft";
/// A project file's extension.
const PROJECT_EXTENSION: &str = "glyphcraftproject";
/// The compiled fonts the Table Viewer reads.
pub const COMPILED_EXTENSIONS: [&str; 6] = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];
/// The file kinds `plugin.installFromFile` installs: modules and macros.
const EXTENSION_FILES: [&str; 2] = ["wasm", "fcmacro"];
/// The images Glyph › Add Image… places.
const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"];
/// The picture files an iColor layer or a pattern takes.
pub const BITMAP_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];
/// The file kinds a project can link.
pub const FONT_EXTENSIONS: [&str; 5] = ["glyphs", "glyphspackage", "ufo", "designspace", "glyphcraft"];

/// The extension of the format a document read from `source` is saved in; `None` for a source Save cannot write back
/// to (a compiled font).
fn save_extension(source: SourceFormat) -> Option<&'static str> {
    match source {
        SourceFormat::Native => Some(NATIVE_EXTENSION),
        SourceFormat::Glyphs => Some("glyphs"),
        SourceFormat::GlyphsPackage => Some("glyphspackage"),
        SourceFormat::Ufo => Some("ufo"),
        SourceFormat::Designspace => Some("designspace"),
        SourceFormat::Ufoz => Some("ufoz"),
        SourceFormat::Binary => None,
    }
}

/// Whether saving `doc` needs a file chosen first: it was never saved, or Save cannot write its format back.
pub fn needs_save_path(doc: &DocState) -> bool {
    doc.path.is_none() || save_extension(doc.file_format()).is_none()
}

/// The save commands' name of the format `path`'s extension names; `None` for any other extension.
pub fn format_of(path: &str) -> Option<&'static str> {
    let extension = std::path::Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    SAVE_EXTENSIONS.into_iter().find(|e| *e == extension)
}

/// How a picker's answer fills the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fill {
    /// The first path goes into the parameter.
    One,
    /// Each path runs the command once.
    Each,
    /// Every path goes into the parameter as a list.
    All,
}

/// Whether `command` opens a file picker before it runs.
pub fn asks(session: &Session, command: &CommandRef) -> bool {
    request(session, command).is_some()
}

/// The picker `command` needs, or `None` when it runs as given.
fn request(session: &Session, command: &CommandRef) -> Option<(PickRequest, &'static str, Fill)> {
    let &(_, param) = PICKED.iter().find(|(id, param)| *id == command.id && command.params.get(*param).is_none_or(Value::is_null))?;
    let save_as = |session: &Session, title: &str| {
        let doc = session.active()?;
        let own = SaveFormat::of_source(doc.file_format()).unwrap_or(SaveFormat::Native);
        // A type for each format: the panel gives the name the ending of the one chosen.
        let request = SaveFormat::offered(own)
            .into_iter()
            .fold(PickRequest::save("document").title(title), |request, format| request.filter(format.label(), &[format.name()]));
        Some(request.file_name(format!("{}.{}", doc.file_name(), own.name())).suggested_extension(own.name()))
    };
    let request = match command.id.as_str() {
        "file.open" => {
            let fonts = super::open::OPEN_EXTENSIONS;
            let all: Vec<&str> = fonts.iter().chain(EXTENSION_FILES.iter()).copied().collect();
            let request = PickRequest::open_many("document")
                .title("Open")
                .filter("Fonts, modules and macros", &all)
                .filter("Fonts", fonts)
                .filter("Modules and macros", &EXTENSION_FILES);
            (request, Fill::Each)
        }
        "file.openFolder" => (PickRequest::folder("document").title("Open Folder"), Fill::One),
        "file.saveAs" => (save_as(session, "Save As")?, Fill::One),
        "file.save" => {
            if !session.active().is_some_and(needs_save_path) {
                return None;
            }
            (save_as(session, "Save")?, Fill::One)
        }
        "file.exportWithModule" => {
            let module = command.params.get("module").and_then(Value::as_str)?;
            let manifest = session.extensions().registry.get(module)?.plugin.manifest();
            let first = manifest.extensions.first()?.as_str();
            let all: Vec<&str> = manifest.extensions.iter().map(String::as_str).collect();
            let request = PickRequest::save("export")
                .title("Export")
                .filter(manifest.name.clone(), &all)
                .file_name(format!("{}.{first}", session.active()?.file_name()))
                .suggested_extension(first);
            (request, Fill::One)
        }
        "file.importOutlines" => {
            (PickRequest::open_many("import").title("Import Outlines").filter("SVG, PDF or EPS", &["svg", "pdf", "eps"]), Fill::All)
        }
        // No filter: TeX files end in their resolution (`.300pk`), and Mac bitmap fonts often in nothing.
        "bitmap.importStrikes" => (PickRequest::open_many("import").title("Import Bitmap Strikes"), Fill::All),
        "glyph.addImage" => (PickRequest::open_many("image").title("Add Image").filter("Images", &IMAGE_EXTENSIONS), Fill::All),
        "file.print" => {
            if command.params.get("saveAs").and_then(Value::as_bool) != Some(true) {
                return None;
            }
            let title = session.active().map_or_else(|| "Proof".to_string(), |doc| doc.file_name());
            let request =
                PickRequest::save("print").title("Save as PDF").filter("PDF", &["pdf"]).file_name(format!("{title}.pdf")).suggested_extension("pdf");
            (request, Fill::One)
        }
        "project.save" => {
            let named = command.params.get("project").and_then(Value::as_u64);
            let project = match named {
                Some(id) => session.projects().iter().find(|p| p.id == id)?,
                None => session.projects().last()?,
            };
            if project.path.is_some() {
                return None;
            }
            let request = PickRequest::save("document")
                .title("Save Project")
                .filter("Project", &[PROJECT_EXTENSION])
                .file_name(format!("{}.{PROJECT_EXTENSION}", project.title))
                .suggested_extension(PROJECT_EXTENSION);
            (request, Fill::One)
        }
        "project.linkFont" => (PickRequest::open("document").filter("Font sources", &FONT_EXTENSIONS), Fill::One),
        "project.setExportDestination" => (PickRequest::folder("export"), Fill::One),
        "tableViewer.openFont" => (PickRequest::open("document").title("Open Font").filter("Fonts", &COMPILED_EXTENSIONS), Fill::One),
        "tableViewer.compareWithFile" => (PickRequest::open("document").title("Compare With").filter("Fonts", &COMPILED_EXTENSIONS), Fill::One),
        "plugin.installFromFile" => {
            if ["dataBase64", "name"].iter().any(|k| command.params.get(*k).is_some_and(|v| !v.is_null())) {
                return None;
            }
            (PickRequest::open("extension").title("Install from File").filter("Modules and macros", &EXTENSION_FILES), Fill::One)
        }
        "view.filterByEncodingFile" => {
            if command.params.get("name").is_some_and(|v| !v.is_null()) {
                return None;
            }
            (PickRequest::open("encoding").title("Filter by Encoding File"), Fill::One)
        }
        "settings.importShortcuts" => {
            if command.params.get("shortcuts").is_some_and(|v| !v.is_null()) {
                return None;
            }
            (PickRequest::open("shortcuts").title("Import Shortcuts").filter("Shortcuts", &["json"]), Fill::One)
        }
        "settings.exportShortcuts" => {
            let request = PickRequest::save("shortcuts")
                .title("Export Shortcuts")
                .filter("Shortcuts", &["json"])
                .file_name("Shortcuts.json")
                .suggested_extension("json");
            (request, Fill::One)
        }
        "kerning.loadPairList" => {
            if ["text", "reset"].iter().any(|k| command.params.get(*k).is_some_and(|v| !v.is_null())) {
                return None;
            }
            (PickRequest::open("pairList").title("Load Pair List"), Fill::One)
        }
        "layer.setIColorImage" => (PickRequest::open("image").title("Choose Image").filter("Pictures", &BITMAP_EXTENSIONS), Fill::One),
        "layer.setSvgImage" => (PickRequest::open("image").title("Choose Image").filter("SVG", &["svg"]), Fill::One),
        "attributes.addAttribute" => {
            if command.params.get("attribute").and_then(Value::as_str) != Some("patternImage") {
                return None;
            }
            (PickRequest::open("image").title("Choose Pattern Image").filter("Pictures", &BITMAP_EXTENSIONS), Fill::One)
        }
        "macroPanel.open" => {
            let filter = [crate::shell::macro_editor::EXTENSION];
            (PickRequest::open("macro").title("Open Macro").filter("Macros", &filter), Fill::One)
        }
        "macroPanel.save" => {
            let extension = crate::shell::macro_editor::EXTENSION;
            let request = PickRequest::save("macro")
                .title("Save Macro")
                .filter("Macros", &[extension])
                .file_name(format!("Macro.{extension}"))
                .suggested_extension(extension);
            (request, Fill::One)
        }
        _ => return None,
    };
    Some((request.0, param, request.1))
}

/// An answer with every chosen path under [`Picked::Paths`]: a save picker gives its one path as [`Picked::Saved`], with
/// the extension put on and the question about replacing a file already asked.
pub fn chosen(answer: Picked) -> Picked {
    match answer {
        Picked::Saved { path, .. } => Picked::Paths(vec![path]),
        other => other,
    }
}

/// The path a save window's answer `path` stands for ([`meant_name`]), with the type `file_type` chosen in it; `None` when
/// it is that one, or the window had one file type or offered no name. A file that is there under the answered name, with
/// an ending of the window's, is the one the person agreed to replace.
fn meant(request: &PickRequest, path: &Path, file_type: Option<usize>) -> Option<PathBuf> {
    if request.filters.len() < 2 {
        return None;
    }
    let endings: Vec<&str> = request.filters.iter().flat_map(|f| &f.extensions).map(String::as_str).filter(|e| !e.contains('*')).collect();
    let chosen = file_type.and_then(|at| request.filters.get(at)).and_then(|f| f.extensions.first());
    let added = chosen.or(request.suggested_extension.as_ref())?;
    let answered = path.file_name()?.to_str()?;
    let known = path.extension().and_then(|e| e.to_str()).is_some_and(|last| endings.iter().any(|e| e.eq_ignore_ascii_case(last)));
    if known && std::fs::symlink_metadata(path).is_ok() {
        return None;
    }
    let name = meant_name(answered, request.file_name.as_deref()?, &endings, added);
    (name != answered).then(|| path.with_file_name(name))
}

/// `request` for the same window once more, with the name and the folder of `path` and the type of its ending first.
fn once_more(request: &PickRequest, path: &Path) -> PickRequest {
    let mut again = request.clone();
    again.directory = path.parent().map(Path::to_path_buf);
    again.file_name = path.file_name().map(|name| name.to_string_lossy().into_owned());
    if let Some(ending) = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) {
        // The window starts with the first type, and gives the offered name the ending of the type.
        again.filters.sort_by_key(|f| !f.extensions.contains(&ending));
        again.suggested_extension = Some(ending);
    }
    again
}

/// Whether only the window can give the name `path`: something of that name is there, which it has to ask about, or the
/// path is one of the document portal, which passes on no file but the one named in the window.
fn needs_window(path: &Path) -> bool {
    let parts: Vec<_> = path.iter().skip(1).take(4).map(|part| part.to_str().unwrap_or_default()).collect();
    std::fs::symlink_metadata(path).is_ok() || matches!(parts.as_slice(), ["run", "flatpak", "doc", ..] | ["run", "user", _, "doc"])
}

/// Said after a command's name when no file window could be shown for it; the cause goes to the log.
const NO_FILE_WINDOW: &str = "the file window could not be opened. Click the main window and try again";

/// What a picker's answer does.
enum Then {
    /// Runs the command with the path in the parameter.
    Run(CommandRef, &'static str, Fill),
    /// Posts what the place that asked makes of the path, or says the words when no picker could be shown.
    Post(Box<dyn Fn(PathBuf) -> Option<Msg>>, String),
}

struct Waiting {
    id: PickId,
    request: PickRequest,
    about: Option<About>,
    then: Then,
}

/// The pickers waiting for an answer.
#[derive(Default)]
pub struct Picks {
    waiting: Vec<Waiting>,
    done: u64,
}

impl Picks {
    /// Asks for the path `command` lacks and returns true, or returns false when it runs as given.
    pub fn ask(&mut self, host: &Host, session: &Session, command: &CommandRef) -> bool {
        let Some((mut request, param, fill)) = request(session, command) else { return false };
        // The picker stands only while it is asked, so it can have its names in the language of the window.
        let t = Tongue::new(host);
        request.title = request.title.map(|title| t.name(&title).into_owned());
        for filter in &mut request.filters {
            filter.name = t.name(&filter.name).into_owned();
        }
        let mut command = command.clone();
        let about = about(session, &mut command);
        self.waiting.push(Waiting { id: host.files().pick(request.clone()), request, about, then: Then::Run(command, param, fill) });
        true
    }

    /// Opens a picker for one path about the font in front. `then` makes the message that is posted for the path;
    /// `no_picker` is said when none can be shown.
    pub fn pick(&mut self, host: &Host, session: &Session, request: PickRequest, no_picker: &str, then: impl Fn(PathBuf) -> Option<Msg> + 'static) {
        let then = Then::Post(Box::new(then), no_picker.to_string());
        self.waiting.push(Waiting { id: host.files().pick(request.clone()), request, about: About::active(session), then });
    }

    /// Whether a picker is still waiting for its answer.
    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Moves whenever a picker was answered or given up.
    pub fn done(&self) -> u64 {
        self.done
    }

    /// What the first picker that answered with a path posts; cancelled pickers are dropped. A picker that could not be shown
    /// ends with a message in `failed`. Until the app is `settled`, answers about a font or a project wait.
    pub fn poll(&mut self, host: &Host, settled: bool, failed: &mut Vec<String>) -> Vec<Msg> {
        let mut ready = Vec::new();
        let before = self.waiting.len();
        self.waiting.retain_mut(|Waiting { id, request, about, then }| {
            if !ready.is_empty() || (about.is_some() && !settled) {
                return true;
            }
            let Some(answer) = host.files().take_answer(*id) else { return true };
            let other = match &answer {
                Picked::Saved { path, file_type } => meant(request, path, *file_type),
                _ => None,
            };
            if let Some(path) = other.as_deref().filter(|path| needs_window(path)) {
                *request = once_more(request, path);
                *id = host.files().pick(request.clone());
                return true;
            }
            let as_answered = other.is_none();
            let answer = other.map_or_else(|| chosen(answer), |path| Picked::Paths(vec![path]));
            let msgs: Vec<Msg> = match then {
                Then::Run(command, param, fill) => {
                    commands(command, param, *fill, answer, as_answered, failed).into_iter().map(GlyphCraftApp::route).collect()
                }
                Then::Post(then, no_picker) => match answer {
                    Picked::Paths(paths) => paths.into_iter().next().and_then(then).into_iter().collect(),
                    Picked::Cancelled => Vec::new(),
                    _ => {
                        failed.push(no_picker.clone());
                        Vec::new()
                    }
                },
            };
            ready.extend(msgs.into_iter().map(|msg| match about {
                Some(about) => Msg::For(about.clone(), Box::new(msg)),
                None => msg,
            }));
            false
        });
        if self.waiting.len() < before {
            self.done = self.done.wrapping_add(1);
        }
        ready
    }
}

/// `command` with what its picker answered: once, once per path, or not at all. `as_answered`: the picker itself gave the
/// path.
fn commands(command: &CommandRef, param: &str, fill: Fill, answer: Picked, as_answered: bool, failed: &mut Vec<String>) -> Vec<CommandRef> {
    let mut ready = Vec::new();
    match answer {
        Picked::Paths(paths) => {
            let with = |value: Value| {
                let mut params = match &command.params {
                    Value::Object(map) => map.clone(),
                    _ => serde_json::Map::new(),
                };
                params.insert(param.into(), value);
                // The save chooser asked before it answered with a file that is there. Another name made of the answer
                // was free, so there is nothing it could have agreed to replace.
                if as_answered && matches!(command.id.as_str(), "file.save" | "file.saveAs") {
                    params.entry("force").or_insert_with(|| json!("path"));
                }
                CommandRef::with_params(command.id.clone(), Value::Object(params))
            };
            let most = match command.id.as_str() {
                "glyph.addImage" => MAX_ADD_IMAGE_FILES,
                "file.importOutlines" => MAX_IMPORT_FILES,
                _ => MAX_OPENED,
            };
            let paths: Vec<String> = paths.iter().take(most).map(|p| p.to_string_lossy().into_owned()).collect();
            match fill {
                Fill::One => ready.extend(paths.first().map(|p| with(json!(p)))),
                Fill::Each => ready.extend(paths.iter().map(|p| with(json!(p)))),
                Fill::All if !paths.is_empty() => ready.push(with(json!(paths))),
                Fill::All => {}
            }
        }
        Picked::Contents(files) if matches!(command.id.as_str(), "file.open" | "plugin.installFromFile") => {
            ready.extend(read_installs(&command.id, files, failed));
        }
        // The browser hands a saved file out as a download: nothing is left to run.
        Picked::Cancelled | Picked::Downloaded(_) => {}
        Picked::Failed(why) => failed.push(format!("{}: {why}", command.id)),
        Picked::Contents(files) if files.len() == 1 => failed.push(format!("{}: this build cannot open a file the browser read", command.id)),
        Picked::Contents(files) => failed.push(format!("{}: this build cannot open files the browser read ({} files)", command.id, files.len())),
        other => {
            log::warn!("{}: no file window: {other:?}", command.id);
            failed.push(format!("{}: {NO_FILE_WINDOW}", command.id));
        }
    }
    ready
}

/// The installs of the modules and macros among the files the browser read for `command` (File › Open… or Install
/// from File), at most [`MAX_OPENED`]. The browser gives names and bytes, no paths; a file that is neither, or is over
/// the module size limit, is named in `failed`.
fn read_installs(command: &str, files: Vec<(String, Vec<u8>)>, failed: &mut Vec<String>) -> Vec<CommandRef> {
    let mut installs = Vec::new();
    for (name, bytes) in files.into_iter().take(MAX_OPENED) {
        let install = if super::dropped::is_extension_name(&name) { super::dropped::install_bytes(&name, &bytes) } else { None };
        match install {
            Some(install) => installs.push(install),
            None => failed.push(format!(
                "{command}: {name} was not installed: this build installs modules and macros the browser reads, within the size limit"
            )),
        }
    }
    installs
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod answer_tests;

#[cfg(test)]
mod tests {
    use glyphcraft_model::SourceFormat;

    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_engine::plugins::fixtures;
    use serde_json::json;

    use super::{SAVE_EXTENSIONS, request, save_extension};
    use crate::app::menus_dynamic::{EXPORT_FORMAT, rows};

    /// A format module that writes files has a File › Export row, and the row asks for a file with the module's extension.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_format_module_is_exported_from_its_menu_row() {
        let mut session = Session::with_document();
        let manifest = r#"{"id":"org.test.toy","name":"Toy Format","version":"1","kind":"format","extensions":["toy"]}"#;
        session.extensions_mut().registry.install_bytes(&fixtures::returning_abi(2, manifest, "{}"), None).unwrap();
        let rows = rows(&session, &[], None);
        let row = rows.iter().find(|r| r.command.id == EXPORT_FORMAT).unwrap();
        assert_eq!((row.path.clone(), row.label.as_str()), (vec!["File".to_string(), "Export".to_string()], "Toy Format"));
        assert!(request(&session, &row.command).is_some());
        assert!(request(&session, &CommandRef::with_params(EXPORT_FORMAT, json!({"module": "org.test.toy", "path": "a.toy"}))).is_none());
    }

    /// Save As has a file type of its own for each format it writes, and starts with that of the name it offers: the panel
    /// gives a name left alone the ending of the chosen type.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn save_as_offers_each_format_by_name() {
        let (asked, ..) = request(&Session::with_document(), &CommandRef::new("file.saveAs")).unwrap();
        let types: Vec<(&str, Vec<&str>)> =
            asked.filters.iter().map(|f| (f.name.as_str(), f.extensions.iter().map(String::as_str).collect())).collect();
        assert_eq!(types.first().unwrap().1, [asked.suggested_extension.as_deref().unwrap()]);
        for (name, extension) in [("GlyphCraft", "glyphcraft"), ("Glyphs", "glyphs"), ("UFO", "ufo"), ("Designspace with UFOs", "designspace")] {
            assert!(types.contains(&(name, vec![extension])), "{name}: {types:?}");
        }
        let mut offered: Vec<&str> = types.iter().flat_map(|(_, extensions)| extensions.iter().copied()).collect();
        let mut written = SAVE_EXTENSIONS.to_vec();
        offered.sort_unstable();
        written.sort_unstable();
        assert_eq!(offered, written);
    }

    /// A UFOZ document saves back to a UFOZ, and the save chooser offers the format (M1.11).
    #[test]
    fn ufoz_is_a_save_format() {
        assert_eq!(save_extension(SourceFormat::Ufoz), Some("ufoz"));
        assert!(SAVE_EXTENSIONS.contains(&"ufoz"));
        assert_eq!(save_extension(SourceFormat::Binary), None);
    }
}
