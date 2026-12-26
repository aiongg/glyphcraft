//! File pickers and file kinds as queries (H11.file.1): commands `file.pickerRequest` and
//! `file.classifyPath`.
//!
//! Rows: `file.pickerRequest`, `file.classifyPath`.
//!
//! `file.pickerRequest` says which picker a command needs when it arrives without its path: the
//! kind of picker, its title, the file types it offers, the name it suggests, the parameter the
//! answer goes into and how several chosen paths fill it. A front end shows that picker and runs
//! the command again with the answer; a command that runs as given answers `null`. Save asks like
//! Save As for a document without a file it can write back to (never saved, or a compiled font).
//!
//! `file.classifyPath` says what opening a path does, by its name only: a font or a project opens
//! as a document, a module or a macro installs, an image is placed on a glyph. Open, a drop on the
//! window and a launch argument all use it.

use std::path::Path;

use glyphcraft_model::SourceFormat;
use serde_json::{Map, Value, json};

use super::*;
use crate::imagery::ImageFormat;
use crate::io::SaveFormat;
use crate::params::Params;
use crate::{DocState, extensions, macros};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.pickerRequest",
            "Get File Picker Request",
            [],
            None,
            "{command: id, params?: {…}} the file picker the command needs before it runs, or null when it runs as given (its path parameter is filled, it is not a command that asks for a file, or what it acts on is missing) → null | {param: name (the parameter the chosen path goes into), mode: \"open\" | \"openMany\" | \"save\" | \"folder\", purpose: string (pickers of one purpose share a remembered folder), title, filters: [{name, extensions: [string]}], fileName?: string (the suggested name: the document's title with its format's extension), suggestedExtension?: string (added to a chosen name without one), fill: \"one\" (the first path) | \"each\" (the command runs once per path) | \"all\" (every path, as a list)}. Save asks as Save As for a document never saved or read from a format Save cannot write back (a compiled font). In an answer for a save picker with several filters, an ending of theirs that was typed counts: from `Copy.glyphcraft.designspace`, where the picker added or kept its own `.designspace`, the front end makes `Copy.glyphcraft`; a name with another ending or none gets that of the chosen filter. Where a file of the name made so exists, ask again with that name: the picker's question about replacing was about the other",
            always,
            picker_request
        ),
        cmd!(
            query "file.classifyPath",
            "Classify Path",
            [],
            None,
            "{path: string} what opening the path does, by its name only (the file is not read): `font` opens it as a document, `project` as a project, `extension` installs a module, `macro` installs a macro, `image` places it on a glyph, `none` leaves it alone → {opensAs: \"font\" | \"project\" | \"extension\" | \"macro\" | \"image\" | \"none\", format?: string (the file kind: its extension in lower case, `pcf.gz` or `bdf.gz` for a compressed bitmap font, `pk` or `gf` for a TeX bitmap font named by its resolution), saveFormat?: string (the format Save writes the opened font back in; absent where Save asks for a new file)}",
            always,
            classify_path
        ),
    ]
}

/// `(command, parameter)`: the commands that ask for a file when they arrive without one, and the
/// parameter the chosen path goes into.
pub const PICKED: &[(&str, &str)] = &[
    ("file.open", "path"),
    ("file.openFolder", "path"),
    ("file.saveAs", "path"),
    ("file.exportWithModule", "path"),
    ("file.save", "path"),
    ("file.importOutlines", "files"),
    ("file.print", "output"),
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
];

/// The extensions File › Open… offers: every format `file.open` reads. `gz` stands for the
/// gzip-compressed `.pcf.gz` and `.bdf.gz`, since a picker filters by the last extension only.
pub const OPEN_EXTENSIONS: &[&str] = &[
    // Sources and projects.
    "glyphcraft",
    "glyphs",
    "glyphspackage",
    "ufo",
    "ufoz",
    "designspace",
    "sfd",
    PROJECT_EXTENSION,
    // Compiled fonts.
    "otf",
    "ttf",
    "ttc",
    "otc",
    "woff",
    "woff2",
    "pfb",
    "pfa",
    "t1",
    "cff",
    "svg",
    // Bitmap fonts.
    "bdf",
    "pcf",
    "gz",
    "fnt",
    "fon",
    "pk",
    "gf",
    "dfont",
];

/// The formats the save commands write (the `format` names of `file.saveAs`).
pub const SAVE_EXTENSIONS: [&str; 6] = ["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace"];
/// A new document's format, and the format a document Save cannot write back to is saved in.
const NATIVE_EXTENSION: &str = "glyphcraft";
/// A project file's extension.
const PROJECT_EXTENSION: &str = "glyphcraftproject";
/// The compiled fonts the Table Viewer reads.
pub const COMPILED_EXTENSIONS: [&str; 6] = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];
/// The file kinds `plugin.installFromFile` installs: modules and macros.
const EXTENSION_FILES: [&str; 2] = [extensions::MODULE_EXTENSION, macros::MACRO_EXTENSION];
/// The font sources a project can link.
pub const FONT_EXTENSIONS: [&str; 5] = ["glyphs", "glyphspackage", "ufo", "designspace", "glyphcraft"];

/// The extension of the format a document read from `source` is saved in (the name
/// `io::SaveFormat::of_source` gives it, which wasm builds lack); `None` for a source Save cannot
/// write back to (a compiled font).
pub fn save_extension(source: SourceFormat) -> Option<&'static str> {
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

/// The save commands' name of the format `name`'s extension names, in any case; `None` for any
/// other extension.
pub fn format_of(name: &str) -> Option<&'static str> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    SAVE_EXTENSIONS.into_iter().find(|e| *e == extension)
}

/// The name that is meant by `answered`, which a save window with several file types gave. `offered` is the name it opened
/// with, `endings` are those of its file types, and `added` is the one of the type chosen, which the window puts on, or
/// leaves on when only the part before it is typed over.
///
/// An ending of `endings` typed directly before the added one counts: `Copy.glyphcraft.designspace` is `Copy.glyphcraft`. A
/// name with another ending, or none, gets `added`; an ending alone goes on the offered name. The offered name stays as it
/// is, whatever it ends in.
pub fn meant_name(answered: &str, offered: &str, endings: &[&str], added: &str) -> String {
    if answered == offered {
        return answered.to_string();
    }
    let own = split_ending(offered, endings).map_or(offered, |(stem, _)| stem);
    // Windows takes these off the end of a name, and a name that ends in a dot has no ending.
    let named = answered.trim_end_matches(['.', ' ']);
    let Some((stem, last)) = split_ending(named, endings) else {
        return format!("{}.{added}", if named.is_empty() { own } else { named });
    };
    if stem.is_empty() {
        return format!("{own}.{last}");
    }
    if last.eq_ignore_ascii_case(added)
        && stem != own
        && let Some((before, typed)) = split_ending(stem, endings)
    {
        return format!("{}.{typed}", if before.is_empty() { own } else { before });
    }
    named.to_string()
}

/// `name` without its last ending, and that ending as `endings` spells it; `None` when it is none of them.
fn split_ending<'n, 'e>(name: &'n str, endings: &[&'e str]) -> Option<(&'n str, &'e str)> {
    let (stem, last) = name.rsplit_once('.')?;
    endings.iter().find(|ending| ending.eq_ignore_ascii_case(last)).map(|ending| (stem, *ending))
}

/// Whether saving `doc` needs a file chosen first: it was never saved, or Save cannot write its
/// format back.
pub fn needs_save_path(doc: &DocState) -> bool {
    doc.path.is_none() || save_extension(doc.file_format()).is_none()
}

/// A picker, as `file.pickerRequest` answers it.
struct Picker {
    mode: &'static str,
    purpose: &'static str,
    title: String,
    filters: Vec<(&'static str, Vec<String>)>,
    file_name: Option<String>,
    suggested_extension: Option<String>,
}

impl Picker {
    fn new(mode: &'static str, purpose: &'static str, title: &str) -> Self {
        Picker { mode, purpose, title: title.to_string(), filters: Vec::new(), file_name: None, suggested_extension: None }
    }

    fn filter(mut self, name: &'static str, extensions: &[&str]) -> Self {
        self.filters.push((name, extensions.iter().map(|e| (*e).to_string()).collect()));
        self
    }

    /// A save picker that offers `file_name` and adds `extension` to a name typed without one.
    fn named(mut self, file_name: String, extension: &str) -> Self {
        self.file_name = Some(file_name);
        self.suggested_extension = Some(extension.to_string());
        self
    }

    fn to_json(&self, param: &str, fill: &str) -> Value {
        let filters: Vec<Value> = self.filters.iter().map(|(name, extensions)| json!({"name": name, "extensions": extensions})).collect();
        let mut out = Map::new();
        out.insert("param".into(), json!(param));
        out.insert("mode".into(), json!(self.mode));
        out.insert("purpose".into(), json!(self.purpose));
        out.insert("title".into(), json!(self.title));
        out.insert("filters".into(), Value::Array(filters));
        if let Some(name) = &self.file_name {
            out.insert("fileName".into(), json!(name));
        }
        if let Some(extension) = &self.suggested_extension {
            out.insert("suggestedExtension".into(), json!(extension));
        }
        out.insert("fill".into(), json!(fill));
        Value::Object(out)
    }
}

/// The Save As picker for the active document, offered as its title with its format's extension, with a file type for
/// each format, its own first; `None` without a document.
fn save_as(s: &Session, title: &str) -> Option<Picker> {
    let doc = s.active()?;
    let own = SaveFormat::of_source(doc.file_format()).unwrap_or(SaveFormat::Native);
    let picker = SaveFormat::offered(own).into_iter().fold(Picker::new("save", "document", title), |picker, f| picker.filter(f.label(), &[f.name()]));
    Some(picker.named(format!("{}.{}", doc.file_name(), own.name()), own.name()))
}

fn picker_request(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("file.pickerRequest", raw)?;
    let command = p.str("command")?;
    let empty = Map::new();
    let params = p.opt_object("params")?.unwrap_or(&empty);
    let given = |key: &str| params.get(key).is_some_and(|v| !v.is_null());
    let Some(&(_, param)) = PICKED.iter().find(|(id, _)| *id == command) else { return Ok(Value::Null) };
    if given(param) {
        return Ok(Value::Null);
    }
    let one = |picker: Picker| Some((picker, "one"));
    let request = match command {
        "file.open" => {
            let modules = super::format_module::open_extensions(s);
            let fonts: Vec<&str> = OPEN_EXTENSIONS.iter().copied().chain(modules.iter().map(String::as_str)).collect();
            let all: Vec<&str> = fonts.iter().copied().chain(EXTENSION_FILES).collect();
            let picker = Picker::new("openMany", "document", "Open")
                .filter("Fonts, modules and macros", &all)
                .filter("Fonts", &fonts)
                .filter("Modules and macros", &EXTENSION_FILES);
            Some((picker, "each"))
        }
        "file.openFolder" => one(Picker::new("folder", "document", "Open Folder")),
        "file.saveAs" => save_as(s, "Save As").and_then(one),
        "file.exportWithModule" => params.get("module").and_then(Value::as_str).zip(s.active()).and_then(|(id, doc)| {
            let man = s.extensions().registry.get(id)?.plugin.manifest();
            let first = man.extensions.first()?;
            let all: Vec<&str> = man.extensions.iter().map(String::as_str).collect();
            one(Picker::new("save", "export", "Export").filter("Module format", &all).named(format!("{}.{first}", doc.file_name()), first))
        }),
        "file.save" if s.active().is_some_and(needs_save_path) => save_as(s, "Save").and_then(one),
        "file.importOutlines" => {
            Some((Picker::new("openMany", "import", "Import Outlines").filter("SVG, PDF or EPS", &["svg", "pdf", "eps"]), "all"))
        }
        "file.print" if params.get("saveAs").and_then(Value::as_bool) == Some(true) => {
            let title = s.active().map_or_else(|| "Proof".to_string(), |doc| doc.file_name());
            one(Picker::new("save", "print", "Save as PDF").filter("PDF", &["pdf"]).named(format!("{title}.pdf"), "pdf"))
        }
        "project.save" => {
            let project = match params.get("project").and_then(Value::as_u64) {
                Some(id) => s.projects().iter().find(|pr| pr.id == id),
                None => s.projects().last(),
            };
            project.filter(|pr| pr.path.is_none()).and_then(|pr| {
                let picker = Picker::new("save", "document", "Save Project")
                    .filter("Project", &[PROJECT_EXTENSION])
                    .named(format!("{}.{PROJECT_EXTENSION}", pr.title), PROJECT_EXTENSION);
                one(picker)
            })
        }
        "project.linkFont" => one(Picker::new("open", "document", "Link Font").filter("Font sources", &FONT_EXTENSIONS)),
        "project.setExportDestination" => one(Picker::new("folder", "export", "Export Destination")),
        "tableViewer.openFont" => one(Picker::new("open", "document", "Open Font").filter("Fonts", &COMPILED_EXTENSIONS)),
        "tableViewer.compareWithFile" => one(Picker::new("open", "document", "Compare With").filter("Fonts", &COMPILED_EXTENSIONS)),
        "plugin.installFromFile" if !given("dataBase64") && !given("name") => {
            one(Picker::new("open", "extension", "Install from File").filter("Modules and macros", &EXTENSION_FILES))
        }
        "view.filterByEncodingFile" if !given("name") => one(Picker::new("open", "encoding", "Filter by Encoding File")),
        "settings.importShortcuts" if !given("shortcuts") => one(Picker::new("open", "shortcuts", "Import Shortcuts").filter("Shortcuts", &["json"])),
        "settings.exportShortcuts" => {
            one(Picker::new("save", "shortcuts", "Export Shortcuts").filter("Shortcuts", &["json"]).named("Shortcuts.json".into(), "json"))
        }
        "kerning.loadPairList" if !given("text") && !given("reset") => one(Picker::new("open", "pairList", "Load Pair List")),
        "macroPanel.open" => one(Picker::new("open", "macro", "Open Macro").filter("Macros", &[macros::MACRO_EXTENSION])),
        "macroPanel.save" => {
            let extension = macros::MACRO_EXTENSION;
            let picker = Picker::new("save", "macro", "Save Macro").filter("Macros", &[extension]).named(format!("Macro.{extension}"), extension);
            one(picker)
        }
        _ => None,
    };
    Ok(request.map_or(Value::Null, |(picker, fill)| picker.to_json(param, fill)))
}

/// What opening a file named `name` does, and the file kind: see `file.classifyPath`.
fn classify(name: &str) -> (&'static str, Option<String>) {
    if extensions::is_module_file(name) {
        return ("extension", Some(extensions::MODULE_EXTENSION.to_string()));
    }
    if macros::is_macro_file(name) {
        return ("macro", Some(macros::MACRO_EXTENSION.to_string()));
    }
    let lower = name.to_ascii_lowercase();
    for compressed in ["pcf.gz", "bdf.gz"] {
        if lower.strip_suffix(compressed).is_some_and(|stem| stem.ends_with('.')) {
            return ("font", Some(compressed.to_string()));
        }
    }
    let Some((stem, ext)) = lower.rsplit_once('.') else { return ("none", None) };
    if stem.is_empty() || ext.is_empty() {
        return ("none", None);
    }
    if ext == PROJECT_EXTENSION {
        return ("project", Some(ext.to_string()));
    }
    // An SVG file is placed as an image; File › Open… still reads one as an SVG font.
    if ImageFormat::from_extension(&lower) != ImageFormat::Other {
        return ("image", Some(ext.to_string()));
    }
    if ext == "gz" {
        return ("none", None);
    }
    if ext == "sfdir" || OPEN_EXTENSIONS.contains(&ext) {
        return ("font", Some(ext.to_string()));
    }
    // A TeX bitmap font named by its resolution: `cmr10.600pk`, `cmr10.600gf`.
    for kind in ["pk", "gf"] {
        if ext.strip_suffix(kind).is_some_and(|dpi| !dpi.is_empty() && dpi.bytes().all(|b| b.is_ascii_digit())) {
            return ("font", Some(kind.to_string()));
        }
    }
    ("none", None)
}

fn classify_path(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("file.classifyPath", raw)?;
    let path = p.str("path")?;
    // A folder path may end in a separator (`Font.ufo/`); its name is the last component.
    let trimmed = path.trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let (mut opens_as, mut format) = classify(name);
    if opens_as == "none" {
        let claimed = super::format_module::extension_of(name).filter(|e| super::format_module::open_extensions(s).contains(e));
        if claimed.is_some() {
            (opens_as, format) = ("font", claimed);
        }
    }
    let mut out = Map::new();
    out.insert("opensAs".into(), json!(opens_as));
    if let Some(format) = format {
        out.insert("format".into(), json!(format));
    }
    if opens_as == "font"
        && let Some(save) = format_of(name)
    {
        out.insert("saveFormat".into(), json!(save));
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::{SAVE_EXTENSIONS, meant_name};

    /// What a name typed into the Save As window of a designspace, or of a UFO, stands for.
    #[test]
    fn a_typed_ending_decides_the_format() {
        for (answered, offered, added, meant) in [
            // The window leaves the ending of its file type behind what is typed over the rest.
            ("Copy.glyphcraft.designspace", "Duo.designspace", "designspace", "Copy.glyphcraft"),
            ("Copy.GlyphCraft.DESIGNSPACE", "Duo.designspace", "designspace", "Copy.glyphcraft"),
            ("Copy.designspace.designspace", "Duo.designspace", "designspace", "Copy.designspace"),
            ("Font.glyphs.ufo", "Duo.ufo", "ufo", "Font.glyphs"),
            ("Duo.glyphs.designspace", "Duo.designspace", "designspace", "Duo.glyphs"),
            // Only the ending directly before it counts.
            ("Copy.ufo.v2.designspace", "Duo.designspace", "designspace", "Copy.ufo.v2.designspace"),
            ("Copy.ufo.glyphs.designspace", "Duo.designspace", "designspace", "Copy.ufo.glyphs"),
            // The file type did not add this one: both endings were typed.
            ("Font.glyphs.ufo", "Duo.designspace", "designspace", "Font.glyphs.ufo"),
            ("Copy.glyphcraft", "Duo.designspace", "designspace", "Copy.glyphcraft"),
            ("Copy.GLYPHS", "Duo.designspace", "designspace", "Copy.GLYPHS"),
            ("Copy.designspace", "Duo.designspace", "designspace", "Copy.designspace"),
            // The font's own name has two endings.
            ("Duo.glyphs.designspace", "Duo.glyphs.designspace", "designspace", "Duo.glyphs.designspace"),
            ("Duo.glyphs.ufo", "Duo.glyphs.designspace", "ufo", "Duo.glyphs.ufo"),
            // No ending of a source format.
            ("Font.txt", "Duo.designspace", "designspace", "Font.txt.designspace"),
            ("Font 1.2", "Duo.designspace", "ufo", "Font 1.2.ufo"),
            ("Font", "Duo.designspace", "designspace", "Font.designspace"),
            ("Font.", "Duo.designspace", "designspace", "Font.designspace"),
            // An ending and no name.
            (".glyphcraft", "Duo.designspace", "designspace", "Duo.glyphcraft"),
            (".glyphcraft.designspace", "Duo.designspace", "designspace", "Duo.glyphcraft"),
            ("..", "Duo.designspace", "designspace", "Duo.designspace"),
        ] {
            assert_eq!(meant_name(answered, offered, &SAVE_EXTENSIONS, added), meant, "{answered} for {offered}, {added}");
        }
    }
}
