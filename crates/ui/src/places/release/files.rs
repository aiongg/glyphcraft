//! Files: what an export writes and where, what stops it, writing it all in one go, and what came of it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`page`] | the middle: the files, what stops them, how far an export is and what came of it |
//! | [`pane`] | the panel Export at the right: formats, styles, options, the buttons |
//!
//! The list of files and what stops them come from the engine's plan and check, worked out again when the font, the
//! formats or the folder change. Writing runs `font.compile` once per kind of file; each run writes all its files or
//! none.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_model::{Font, Instance};
use serde_json::{Map, Value, json};

use super::work::{Checked, Desk, Running};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, size};
use crate::places::weights::family;

mod page;
mod pane;

pub use pane::show_errors;

craft::ui::words! {
    /// The words of Export.
    pub struct FilesWords {
        /// The menu at the three dots.
        menu: "glyphcraftReleaseFiles.menu" = "Panel Menu";
        profiles: "glyphcraftReleaseFiles.profiles" = "Export with Profiles…";
        settings: "glyphcraftReleaseFiles.settings" = "All Settings…";
        remove: "glyphcraftReleaseFiles.remove" = "Remove Test Fonts";
        compare: "glyphcraftReleaseFiles.compare" = "Compare Versions…";
        errors: template "glyphcraftReleaseFiles.errors" = "Errors: {n}";
        no_errors: "glyphcraftReleaseFiles.noErrors" = "No errors";
        not_checked: "glyphcraftReleaseFiles.notChecked" = "Not checked";
        show_errors: "glyphcraftReleaseFiles.showErrors" = "Show Errors";
        formats: "glyphcraftReleaseFiles.formats" = "Formats";
        otf: "glyphcraftReleaseFiles.otf" = "OpenType (OTF)";
        ttf: "glyphcraftReleaseFiles.ttf" = "TrueType (TTF)";
        /// The format, and the row of the font with all masters in one file.
        variable: "glyphcraftReleaseFiles.variable" = "Variable font";
        web: "glyphcraftReleaseFiles.web" = "Web (WOFF2)";
        web_variable: "glyphcraftReleaseFiles.webVariable" = "Variable (WOFF2)";
        variable_settings: "glyphcraftReleaseFiles.variableSettings" = "Variable Font Settings";
        styles: "glyphcraftReleaseFiles.styles" = "Styles";
        /// The check that says whether a style becomes a file, in Font Info and in the panel Styles.
        exports: template "glyphcraftReleaseFiles.exports" = "Becomes a file: {style}";
        options: "glyphcraftReleaseFiles.options" = "Options";
        overlaps: "glyphcraftReleaseFiles.overlaps" = "Remove overlaps";
        hint: "glyphcraftReleaseFiles.hint" = "Hint automatically";
        folder: "glyphcraftReleaseFiles.folder" = "Folder";
        choose: "glyphcraftReleaseFiles.choose" = "Choose Folder…";
        folder_title: "glyphcraftReleaseFiles.folderTitle" = "Export Folder";
        no_window: "glyphcraftReleaseFiles.noWindow" = "No folder window on this system";
        install: "glyphcraftReleaseFiles.install" = "Install Test Font";
        export: template "glyphcraftReleaseFiles.export" = "Export {n} Files";
        export_one: "glyphcraftReleaseFiles.exportOne" = "Export 1 File";
        /// While there is nothing to export.
        export_none: "glyphcraftReleaseFiles.exportNone" = "Export Files";
        /// Where no folder can be written to: the button opens the dialog.
        export_dialog: "glyphcraftReleaseFiles.exportDialog" = "Export…";
        files: "glyphcraftReleaseFiles.files" = "Files";
        /// Files of the same names that are in the folder already.
        there: template "glyphcraftReleaseFiles.there" = "Existing files: {n}";
        checking: "glyphcraftReleaseFiles.checking" = "Checking…";
        no_format: "glyphcraftReleaseFiles.noFormat" = "No format selected";
        no_files: "glyphcraftReleaseFiles.noFiles" = "No files";
        more: template "glyphcraftReleaseFiles.more" = "+{n}";
        left_out: template "glyphcraftReleaseFiles.leftOut" = "Not exported: {styles}";
        problems: "glyphcraftReleaseFiles.problems" = "Problems";
        blend: "glyphcraftReleaseFiles.blend" = "Incompatible masters";
        /// Why a file is not written, in place of its size.
        unmatched: template "glyphcraftReleaseFiles.unmatched" = "Incompatible masters: {glyphs}";
        /// A glyph and what keeps it from blending.
        why: template "glyphcraftReleaseFiles.why" = "{letter}: {why}";
        /// Asked before files are written: glyphs without a drawing, which show as blanks where people type them.
        empty: template "glyphcraftReleaseFiles.empty" = "Empty glyphs: {n}";
        /// Those of them that hand-written feature code names, so that the files need them.
        in_code: template "glyphcraftReleaseFiles.inCode" = "Used by features: {letters}";
        leave_out: "glyphcraftReleaseFiles.leaveOut" = "Leave Out";
        leave_others: "glyphcraftReleaseFiles.leaveOthers" = "Leave Others Out";
        export_anyway: "glyphcraftReleaseFiles.exportAnyway" = "Export Anyway";
        cancel: "glyphcraftReleaseFiles.cancel" = "Cancel";
        exporting: "glyphcraftReleaseFiles.exporting" = "Exporting";
        exporting_what: template "glyphcraftReleaseFiles.exportingWhat" = "Exporting: {what}";
        stop: "glyphcraftReleaseFiles.stop" = "Stop";
        last: "glyphcraftReleaseFiles.last" = "Last Export";
        exported: template "glyphcraftReleaseFiles.exported" = "Files exported: {n}";
        stopped: "glyphcraftReleaseFiles.stopped" = "Stopped";
        changed: "glyphcraftReleaseFiles.changed" = "Font changed since";
        show: "glyphcraftReleaseFiles.show" = "Show Folder";
        test: "glyphcraftReleaseFiles.test" = "Test Font";
        installed: template "glyphcraftReleaseFiles.installed" = "Installed: {font}";
        not_installed: "glyphcraftReleaseFiles.notInstalled" = "Not installed";
        removed: template "glyphcraftReleaseFiles.removed" = "Test fonts removed: {n}";
    }
}

/// Whether files can be written to a folder here.
const FOLDERS: bool = cfg!(not(target_arch = "wasm32"));
/// Most fonts whose folder is kept, and the longest path kept: together less than a setup keeps of a place.
const FOLDERS_KEPT: usize = 24;
const PATH: usize = 1_000;
/// Most glyphs a line names.
const NAMED: usize = 12;

/// Which files a person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats {
    pub computers: bool,
    pub print: bool,
    pub whole: bool,
    pub web: bool,
    pub web_whole: bool,
}

impl Default for Formats {
    fn default() -> Self {
        Formats { computers: true, print: false, whole: true, web: true, web_whole: false }
    }
}

impl Formats {
    /// The formats by the names they are kept under.
    fn all(&mut self) -> [(&'static str, &mut bool); 5] {
        [
            ("computers", &mut self.computers),
            ("print", &mut self.print),
            ("whole", &mut self.whole),
            ("web", &mut self.web),
            ("webWhole", &mut self.web_whole),
        ]
    }
}

/// How the files are made. As it begins, they are made as `font.compile` makes them by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub overlaps: bool,
    pub hint: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { overlaps: true, hint: false }
    }
}

impl Options {
    /// The options by the names they are kept under, beside the formats.
    fn all(&mut self) -> [(&'static str, &mut bool); 2] {
        [("overlaps", &mut self.overlaps), ("hint", &mut self.hint)]
    }

    /// What they add to the parameters of `font.compile`: nothing as they begin.
    fn params(self) -> Map<String, Value> {
        let mut out = Map::new();
        if !self.overlaps {
            out.insert("outlines".into(), json!({ "removeOverlaps": false }));
        }
        if self.hint {
            out.insert("autohint".into(), json!(true));
        }
        out
    }
}

/// One run of the compiler: a format and the containers its files come in.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    format: &'static str,
    containers: Vec<&'static str>,
}

impl Step {
    /// It makes one file of all weights.
    fn whole(&self) -> bool {
        self.format == "variable"
    }

    /// The parameters of `font.compile` and `font.compilePlan`, with `more` beside them.
    fn params(&self, more: Value) -> Value {
        let mut out = Map::new();
        out.insert("formats".into(), json!([self.format]));
        out.insert("containers".into(), json!(self.containers));
        if let Value::Object(more) = more {
            out.extend(more);
        }
        Value::Object(out)
    }
}

/// The runs that write `formats`; `vary`: the font has several weights to put in one file.
fn steps(formats: Formats, vary: bool) -> Vec<Step> {
    let containers =
        |plain: bool, web: bool| -> Vec<&'static str> { [(plain, "plain"), (web, "woff2")].iter().filter(|c| c.0).map(|c| c.1).collect() };
    let mut out = Vec::new();
    if formats.computers || formats.web {
        out.push(Step { format: "ttf", containers: containers(formats.computers, formats.web) });
    }
    if formats.print {
        out.push(Step { format: "otf", containers: containers(true, false) });
    }
    if vary && (formats.whole || formats.web_whole) {
        out.push(Step { format: "variable", containers: containers(formats.whole, formats.web_whole) });
    }
    out
}

/// Something that stops files from being written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Blocker {
    /// The letter whose drawings do not match.
    letter: Option<Arc<str>>,
    message: String,
    /// The styles it was found in; none where the engine names none.
    styles: Vec<String>,
    /// It stops the file of all weights; else the files of single styles.
    whole: bool,
}

/// Why a file is not written.
#[derive(Clone, Debug, PartialEq)]
enum Why {
    /// The drawings of these letters do not match.
    Letters(Vec<Arc<str>>),
    Text(String),
}

impl Why {
    /// It in words.
    fn says(&self, doc: &Doc, words: &FilesWords) -> String {
        match self {
            Why::Letters(letters) => words.unmatched.fill(&[("glyphs", listed(doc, letters, words).as_str())]),
            Why::Text(text) => text.clone(),
        }
    }
}

/// The first of `letters` as one line, and how many more there are.
fn listed(doc: &Doc, letters: &[Arc<str>], words: &FilesWords) -> String {
    let mut out: Vec<String> = letters.iter().take(NAMED).map(|name| doc.show(name)).collect();
    if letters.len() > NAMED {
        out.push(words.more.fill(&[("n", (letters.len() - NAMED).to_string().as_str())]));
    }
    out.join(", ")
}

/// A file the formats ask for.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    /// Empty where the font does not say how the file would be called.
    name: String,
    /// The style it is of, as [`label`] names it; empty for a file of all weights.
    style: String,
    /// What keeps it from being written.
    why: Option<Why>,
}

/// How the engine names the style at `index` of the font's instances.
fn label(index: usize, style: &Instance) -> String {
    if style.name.is_empty() { format!("#{index}") } else { style.name.clone() }
}

/// What would be written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plan {
    /// Every file the formats ask for, in the order of the styles and those of all weights at the end.
    files: Vec<Asked>,
    /// The runs that can write something.
    steps: Vec<Step>,
    blockers: Vec<Blocker>,
    /// The letters among them that match once their shapes and first points stand in one order.
    matchable: BTreeSet<Arc<str>>,
    /// How many of the files are in the folder already.
    there: usize,
    /// The letters that would be in the files without a drawing.
    empty: Vec<Arc<str>>,
    /// Those of them that hand-written feature code names: without them it does not compile.
    in_code: Vec<Arc<str>>,
}

impl Plan {
    /// The files that can be written.
    fn written(&self) -> impl Iterator<Item = &Asked> {
        self.files.iter().filter(|file| file.why.is_none())
    }

    /// Why a file of `style` is not written, or of all weights where that is empty; `None` while all of them are.
    fn stops(&self, style: &str) -> Option<&Why> {
        self.files.iter().filter(|file| file.style == style).find_map(|file| file.why.as_ref())
    }

    /// Why the files of `style` (`whole`: of all weights) are left out. `said`: what the engine says of it.
    fn why(&self, style: &str, whole: bool, said: String) -> Why {
        let kind = || self.blockers.iter().filter(move |b| b.whole == whole);
        let here = |b: &&Blocker| whole || b.styles.is_empty() || b.styles.iter().any(|name| name == style);
        let mut letters: Vec<Arc<str>> = Vec::new();
        for letter in kind().filter(here).filter_map(|b| b.letter.as_ref()) {
            if !letters.contains(letter) {
                letters.push(Arc::clone(letter));
            }
        }
        if !letters.is_empty() {
            return Why::Letters(letters);
        }
        let message = |b: &&Blocker| b.letter.is_none();
        let found = kind().filter(here).find(message).map(|b| b.message.clone());
        // A fault of one style stops the files of all styles.
        let found = found.or((!said.is_empty()).then_some(said)).or_else(|| kind().find(message).map(|b| b.message.clone()));
        Why::Text(found.unwrap_or_default())
    }

    /// The empty letters that the files can do without.
    fn spare(&self) -> Vec<Arc<str>> {
        self.empty.iter().filter(|name| !self.in_code.contains(name)).cloned().collect()
    }

    /// The letters that do not match, each once.
    fn letters(&self) -> Vec<Arc<str>> {
        let mut out: Vec<Arc<str>> = Vec::new();
        for letter in self.blockers.iter().filter_map(|b| b.letter.as_ref()) {
            if !out.contains(letter) {
                out.push(Arc::clone(letter));
            }
        }
        out
    }

    /// What else stops it, each once.
    fn messages(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for blocker in self.blockers.iter().filter(|b| b.letter.is_none()) {
            if !out.contains(&blocker.message.as_str()) {
                out.push(&blocker.message);
            }
        }
        out
    }

    fn count(&self) -> usize {
        self.letters().len() + self.messages().len()
    }
}

fn texts(of: &Value, key: &str) -> Vec<String> {
    of.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn list<'a>(of: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    of.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn text(of: &Value, key: &str) -> String {
    of.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// What `asked` would write into `folder`, and what stops it.
fn plan(session: &mut Session, desk: &Desk, asked: Vec<Step>, folder: Option<PathBuf>) -> Plan {
    let mut out = Plan::default();
    for whole in [false, true] {
        if !asked.iter().any(|s| s.whole() == whole) {
            continue;
        }
        match desk.run(session, "file.exportCheck", &json!({ "tab": if whole { "variable" } else { "otf" } })) {
            Ok(reply) => {
                for error in list(&reply, "errors") {
                    match error.get("kind").and_then(Value::as_str) {
                        // The compiler writes a valid name in its place and says so.
                        Some("glyphName") => {}
                        Some("incompatible") => {
                            let letter = error.get("glyph").and_then(Value::as_str).map(Arc::from);
                            out.blockers.push(Blocker { letter, message: text(error, "message"), styles: texts(error, "instances"), whole });
                        }
                        _ => {
                            let (message, styles) = (text(error, "message"), texts(error, "instances"));
                            out.blockers.push(Blocker { letter: None, message, styles, whole });
                        }
                    }
                }
            }
            Err(message) => out.blockers.push(Blocker { message, whole, ..Blocker::default() }),
        }
    }
    let letters = out.letters();
    if !letters.is_empty() {
        let names: Vec<&str> = letters.iter().map(|name| &**name).collect();
        // Without an answer no repair is offered.
        let reply = desk.run(session, "interpolation.checkCompatibility", &json!({ "glyphs": names, "enforceAll": true })).unwrap_or_default();
        out.matchable = texts(&reply, "matchable").into_iter().map(Arc::from).collect();
    }
    for step in asked {
        // Letters that do not match cost the styles between the drawings, and the file of all weights.
        let whole = step.whole();
        let stopped = out.blockers.iter().any(|b| b.whole == whole && (whole || b.letter.is_none()));
        let more = if whole { json!({ "sections": ["outputs"] }) } else { json!({ "sections": ["outputs"], "strict": false }) };
        match desk.run(session, "font.compilePlan", &step.params(more)) {
            Ok(reply) => {
                let style = |of: &Value| if whole { String::new() } else { text(of, "instance") };
                let names = |of: &Value| -> Vec<String> { list(of, "files").map(|f| text(f, "name")).filter(|name| !name.is_empty()).collect() };
                for output in list(&reply, "outputs") {
                    let style = style(output);
                    let why = stopped.then(|| out.why(&style, whole, String::new()));
                    out.files.extend(names(output).into_iter().map(|name| Asked { name, style: style.clone(), why: why.clone() }));
                }
                for left in list(&reply, "skipped") {
                    let style = style(left);
                    let why = Some(out.why(&style, whole, text(left, "reason")));
                    let mut names = names(left);
                    // Without a name one row stands for all files of the style.
                    if names.is_empty() && !out.files.iter().any(|file| file.name.is_empty() && file.style == style) {
                        names.push(String::new());
                    }
                    out.files.extend(names.into_iter().map(|name| Asked { name, style: style.clone(), why: why.clone() }));
                }
                if !stopped && list(&reply, "outputs").next().is_some() {
                    out.steps.push(step);
                }
            }
            Err(message) => {
                // Letters that do not match, or what else stops these files, are named above.
                if !out.blockers.iter().any(|b| b.whole == whole) {
                    out.blockers.push(Blocker { message, whole, ..Blocker::default() });
                }
                if whole {
                    let why = Some(out.why("", whole, String::new()));
                    out.files.push(Asked { name: String::new(), style: String::new(), why });
                }
            }
        }
    }
    let order: Vec<String> = match session.font() {
        Ok(font) => font.instances.iter().enumerate().map(|(index, style)| label(index, style)).collect(),
        Err(_) => Vec::new(),
    };
    let place = |style: &str| order.iter().position(|name| name == style).unwrap_or(order.len());
    out.files.sort_by_key(|file| if file.style.is_empty() { usize::MAX } else { place(&file.style) });
    out.empty = super::letters::empty(session);
    if let Some(folder) = folder {
        out.there = out.written().filter(|file| folder.join(&file.name).exists()).count();
    }
    out.in_code = named_in_code(session, &out.empty);
    out
}

/// The letters among `of` that hand-written feature code names. Code the font makes itself goes by the letters there are.
/// It changes the font `session` holds, which is a copy.
fn named_in_code(session: &mut Session, of: &[Arc<str>]) -> Vec<Arc<str>> {
    const CHECK: &str = "check.layout.undefinedGlyphInFeatures";
    if of.is_empty() {
        return Vec::new();
    }
    let without = session.edit("without them", |font| {
        let code = Arc::make_mut(&mut font.features);
        for entries in [&mut code.prefixes, &mut code.classes, &mut code.features] {
            entries.retain(|entry| !entry.automatic);
        }
        for name in of {
            font.glyph_mut(name)?.export = false;
        }
        Ok(())
    });
    if without.is_err() {
        return Vec::new();
    }
    let params = json!({ "checks": [CHECK], "profile": "strict", "maxResults": 100_000 });
    let report = session.execute("audit.run", &params).unwrap_or_default();
    let named: HashSet<&str> = list(&report, "results").filter_map(|r| r.pointer("/location/glyph")?.as_str()).collect();
    of.iter().filter(|name| named.contains(&***name)).cloned().collect()
}

/// A file that was written.
#[derive(Clone, Debug, PartialEq)]
struct Written {
    name: String,
    path: PathBuf,
    bytes: u64,
}

/// What came of writing.
#[derive(Clone, Debug, Default, PartialEq)]
struct Outcome {
    files: Vec<Written>,
    /// What to look at, each once.
    warnings: Vec<String>,
    errors: Vec<String>,
    left_out: Vec<String>,
    /// The test copies among the fonts of this computer.
    installed: Vec<PathBuf>,
    stopped: bool,
}

impl Outcome {
    /// Adds the reply of a command that wrote fonts.
    fn read(&mut self, reply: &Value) {
        let mut warnings = texts(reply, "warnings");
        self.installed.extend(texts(reply, "installed").into_iter().map(PathBuf::from));
        for font in list(reply, "fonts") {
            warnings.extend(texts(font, "warnings"));
            self.files.extend(list(font, "files").filter_map(|f| {
                let path = PathBuf::from(f.get("path")?.as_str()?);
                Some(Written { name: text(f, "name"), path, bytes: f.get("bytes").and_then(Value::as_u64).unwrap_or(0) })
            }));
        }
        for (into, from) in
            [(&mut self.warnings, warnings), (&mut self.left_out, list(reply, "skipped").map(|s| text(s, "instance")).collect::<Vec<_>>())]
        {
            for one in from {
                if !into.contains(&one) {
                    into.push(one);
                }
            }
        }
    }

    /// Forgets the test copies that are gone, whoever took them away. Answers false when none of them is left.
    fn still_there(&mut self) -> bool {
        let had = !self.installed.is_empty();
        self.installed.retain(|path| path.exists());
        !had || !self.installed.is_empty()
    }

    fn take(&mut self, out: Result<Value, String>, desk: &Desk) {
        match out {
            Ok(reply) => self.read(&reply),
            Err(_) if desk.stopped() => self.stopped = true,
            // Every file of a run can fail for one reason.
            Err(message) if self.errors.contains(&message) => {}
            Err(message) => self.errors.push(message),
        }
    }
}

/// Gives the copy of the font that a run writes the prefix with its language systems when its code lists
/// none, before the other prefixes, where the compiler wants it. Someone who never opened the feature code
/// has no such prefix, and Hebrew marks would not attach in a font without Hebrew kerning. Code that lists language
/// systems, or may in a file it includes or a style's parameters, is left alone; an automatic prefix the
/// font has is brought up to date by the export itself.
fn list_scripts(session: &mut Session) {
    const NAME: &str = "Languagesystems";
    let Ok(font) = session.font() else { return };
    let code = &font.features;
    let mut entries = code.prefixes.iter().chain(&code.classes).chain(&code.features).filter(|e| !e.disabled);
    let mut params = std::iter::once(&font.info.params).chain(font.instances.iter().map(|i| &i.params));
    let listed = entries.any(|e| e.code.contains("languagesystem") || e.code.contains("include"))
        || params.any(|p| format!("{p:?}").contains("languagesystem"));
    if listed || code.prefixes.iter().any(|p| p.name == NAME) {
        return;
    }
    let count = code.prefixes.len();
    // Without the prefix the files are those of the font as it is.
    if session.execute("font.features.addPrefix", &json!({ "name": NAME, "automatic": true })).is_ok() && count > 0 {
        let order: Vec<usize> = std::iter::once(count).chain(0..count).collect();
        let _ = session.execute("font.features.reorder", &json!({ "kind": "prefix", "order": order }));
    }
}

/// What is written, where, how, and without which glyphs.
struct Order {
    steps: Vec<Step>,
    folder: String,
    options: Options,
    without: Vec<Arc<str>>,
}

/// Carries out `order`: `session` is a copy, so the font keeps the glyphs that are left out. A run that fails or is stopped
/// writes nothing; the ones before it stay.
fn write(session: &mut Session, desk: &Desk, order: &Order) -> Outcome {
    let Order { steps, folder, options, without } = order;
    let mut out = Outcome::default();
    if !without.is_empty() {
        let names: Vec<&str> = without.iter().map(|name| &**name).collect();
        if let Err(why) = session.execute("glyph.setExport", &json!({ "glyphs": names, "export": false })) {
            out.errors.push(why.to_string());
            return out;
        }
    }
    list_scripts(session);
    for (nth, step) in steps.iter().enumerate() {
        desk.begin(nth, steps.len());
        let mut more = options.params();
        more.insert("destination".into(), json!(folder));
        if !step.whole() {
            more.insert("strict".into(), json!(false));
        }
        let reply = desk.run(session, "font.compile", &step.params(Value::Object(more)));
        out.take(reply, desk);
        if out.stopped {
            break;
        }
    }
    out
}

/// Installs the styles among the fonts of this computer, for a test.
fn install(session: &mut Session, desk: &Desk, options: Options) -> Outcome {
    let mut out = Outcome::default();
    list_scripts(session);
    desk.begin(0, 1);
    let mut params = Map::new();
    for (key, value) in [("testInstall", json!(true)), ("outlines", json!("truetype")), ("containers", json!(["plain"])), ("strict", json!(false))] {
        params.insert(key.into(), value);
    }
    if !options.overlaps {
        params.insert("removeOverlap".into(), json!(false));
    }
    if options.hint {
        params.insert("autohint".into(), json!(true));
    }
    out.take(desk.run(session, "file.exportStatic", &Value::Object(params)), desk);
    out
}

/// What the plan was made for.
#[derive(Clone, Debug, PartialEq)]
struct Question {
    doc: (u64, u64),
    formats: Formats,
    vary: bool,
    folder: Option<PathBuf>,
}

impl Question {
    /// The question without the folder, which changes nothing of what can be written.
    fn anywhere(&self) -> Question {
        Question { folder: None, ..self.clone() }
    }
}

/// What came of the last run, and for which font at which revision.
struct Last {
    outcome: Outcome,
    of: (u64, u64),
}

/// Files being written: of which font at which revision, and whether it is a test.
struct Writing {
    running: Running<Outcome>,
    of: (u64, u64),
    test: bool,
}

/// The files of a font, and what is kept of them.
#[derive(Default)]
pub struct Files {
    pub formats: Formats,
    options: Options,
    folder: Option<PathBuf>,
    /// Somebody chose the folder, or none; else it is the one the font is in.
    chosen: bool,
    /// What was typed for a folder and is none.
    not_a_folder: Option<String>,
    /// The folders of fonts by their file, kept between runs.
    folders: BTreeMap<String, String>,
    /// The font's own file.
    file: Option<String>,
    plan: Checked<Question, Plan>,
    running: Option<Writing>,
    last: Option<Last>,
    /// What came of the last test copies.
    tested: Option<Last>,
    /// A folder was chosen to write into: the files are written as soon as it is known what they are.
    due: Option<Due>,
    /// The font and revision whose empty letters somebody has to decide on before the files are written.
    asks: Option<(u64, u64)>,
    /// What was decided: to leave them out, or not. It holds for that revision.
    decided: Option<((u64, u64), bool)>,
    /// The letters that match only once somebody draws, with what is wrong, for one state of the font and the letters
    /// that were looked at.
    by_hand: Option<ByHand>,
    /// How many test fonts were taken away just now.
    removed: Option<usize>,
    /// The places of the styles on the axes, for the glyph at each file.
    family: family::Kept,
    /// When it was last looked whether the test fonts are still there, in the window's seconds.
    looked: f64,
}

/// Files to write, for whoever asked for them.
struct Due(Scope);

/// What is wrong with the letters that somebody has to draw.
struct ByHand {
    font: Arc<Font>,
    of: Vec<Arc<str>>,
    told: Vec<(Arc<str>, String)>,
}

/// The font and its revision.
fn version(cx: &PlaceCx<'_>) -> (u64, u64) {
    (cx.view.doc.id, cx.view.doc.revision)
}

/// The font's own file.
fn own_file<'c>(cx: &'c mut PlaceCx<'_>) -> Option<Cow<'c, str>> {
    cx.old_window().session.active().and_then(|doc| doc.path.as_deref()).map(Path::to_string_lossy)
}

/// Whether the font has several weights to put in one file.
fn varies(cx: &PlaceCx<'_>) -> bool {
    let font = &cx.view.doc.font;
    font.masters.len() > 1 && !font.axes.is_empty()
}

impl Files {
    /// Another font came.
    pub fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        self.plan = Checked::default();
        (self.last, self.tested) = (None, None);
        self.due = None;
        (self.asks, self.decided) = (None, None);
        self.not_a_folder = None;
        self.file = own_file(cx).map(Cow::into_owned);
        self.find_folder(cx);
    }

    /// The font was saved for the first time, or in another place: a folder nobody chose goes along.
    pub fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        let now = own_file(cx);
        if now.as_deref() == self.file.as_deref() {
            return;
        }
        self.file = now.map(Cow::into_owned);
        if !self.chosen {
            self.find_folder(cx);
        }
    }

    /// The folder the files of the font went to last, else that of its settings, else the one the font is in.
    fn find_folder(&mut self, cx: &mut PlaceCx<'_>) {
        let kept = self.file.as_ref().and_then(|f| self.folders.get(f)).map(PathBuf::from);
        self.folder = kept.or_else(|| {
            let settings = cx.query("file.exportSettings", &json!({})).ok()?;
            let of = |tab: &str| settings.get(tab)?.get("destination")?.as_str().map(PathBuf::from);
            of("otf").or_else(|| of("variable"))
        });
        self.chosen = self.folder.is_some();
        if !self.chosen {
            let beside = self.file.as_deref().and_then(|file| Path::new(file).parent()).filter(|folder| FOLDERS && folder.is_absolute());
            self.folder = beside.map(Path::to_path_buf);
        }
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        if let (Some(file), Some(text)) = (&self.file, folder.to_str())
            && file.len() <= PATH
            && text.len() <= PATH
        {
            while self.folders.len() >= FOLDERS_KEPT && !self.folders.contains_key(file) {
                self.folders.pop_first();
            }
            self.folders.insert(file.clone(), text.to_string());
        }
        self.not_a_folder = None;
        (self.folder, self.chosen) = (Some(folder), true);
    }

    /// Takes a folder that was typed: a whole path, or nothing to be asked for one at the next export.
    fn type_folder(&mut self, typed: &str) {
        let typed = typed.trim();
        let path = PathBuf::from(typed);
        if path.is_absolute() && file_access::check_write(&path).is_ok() {
            self.set_folder(path);
            return;
        }
        (self.folder, self.chosen) = (None, true);
        if let Some(file) = &self.file {
            self.folders.remove(file);
        }
        self.not_a_folder = (!typed.is_empty()).then(|| typed.chars().take(PATH).collect());
    }

    /// Takes what came since the last pass: a chosen folder, files that were written.
    pub fn poll(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        if let Some(n) = self.removed.take() {
            cx.say(Env::of(ui).words::<FilesWords>().removed.fill(&[("n", n.to_string().as_str())]));
        }
        // Another window, the menu or a file manager can take them away too.
        let now = ui.input(|i| i.time);
        if (now - self.looked).abs() >= LOOK {
            self.looked = now;
            self.tested.take_if(|last| !last.outcome.still_there());
        }
        if self.due.is_some() && self.running.is_none() {
            let now = self.question(cx);
            let known = self.plan.known().is_some_and(|(of, _)| of.anywhere() == now.anywhere());
            // An answer that is no plan ends it too: the page says why.
            if (known || self.plan.fresh(&now))
                && let Some(Due(scope)) = self.due.take()
            {
                scope.run(|| self.write(ui, cx));
            }
        }
        if let Some(now) = self.running.take() {
            match now.running.take() {
                None => self.running = Some(now),
                Some(out) => {
                    let outcome = out.unwrap_or_else(|message| Outcome { errors: vec![message], ..Outcome::default() });
                    let last = Some(Last { outcome, of: now.of });
                    if now.test {
                        self.tested = last;
                    } else {
                        self.last = last;
                    }
                }
            }
        }
    }

    fn question(&self, cx: &PlaceCx<'_>) -> Question {
        Question { doc: version(cx), formats: self.formats, vary: varies(cx), folder: self.folder.clone() }
    }

    fn pick(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, then_write: bool) {
        let words = Env::of(ui).words::<FilesWords>();
        let mut request = PickRequest::folder("export").title(words.folder_title.as_str());
        if let Some(folder) = &self.folder {
            request = request.directory(folder.clone());
        }
        cx.pick_for(request, words.no_window.as_str(), "folder", json!({ "page": "files", "write": then_write }));
    }

    /// Whether the files are to be written into the folder that was just chosen.
    pub fn set_due(&mut self, due: bool) {
        self.due = due.then(|| Due(file_access::scope()));
    }

    /// Writes the files, after asking what becomes of empty letters, and for a folder when there is none.
    pub fn write(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        if !FOLDERS || self.running.is_some() {
            return;
        }
        let question = self.question(cx);
        let now = question.anywhere();
        let Some((_, plan)) = self.plan.known().filter(|(of, _)| of.anywhere() == now) else {
            // Something changed since the last check, such as a format while the question about empty letters stood: the
            // files are written once the check is through. The page says why where it failed.
            if !self.plan.fresh(&question) {
                self.set_due(true);
            }
            return;
        };
        if plan.steps.is_empty() {
            return;
        }
        let at = version(cx);
        let decided = self.decided.filter(|(of, _)| *of == at).map(|(_, leave_out)| leave_out);
        if decided.is_none() && !plan.empty.is_empty() {
            self.asks = Some(at);
            return;
        }
        let without = if decided == Some(true) { plan.spare() } else { Vec::new() };
        let steps = plan.steps.clone();
        match self.folder.clone() {
            Some(folder) => self.start(cx, steps, &folder, without),
            None => self.pick(ui, cx, true),
        }
    }

    fn start(&mut self, cx: &mut PlaceCx<'_>, steps: Vec<Step>, folder: &Path, without: Vec<Arc<str>>) {
        let Some(folder) = folder.to_str().map(str::to_string) else {
            cx.say(folder.to_string_lossy());
            return;
        };
        let of = version(cx);
        let order = Order { steps, folder, options: self.options, without };
        let running = Running::start(cx, "release files", move |session, desk| write(session, desk, &order));
        // The next files ask again.
        self.decided = None;
        self.running = running.map(|running| Writing { running, of, test: false });
    }

    /// Installs a test font, unless something is being written.
    fn install(&mut self, cx: &mut PlaceCx<'_>) {
        if !FOLDERS || self.running.is_some() {
            return;
        }
        let (of, options) = (version(cx), self.options);
        let running = Running::start(cx, "release test", move |session, desk| install(session, desk, options));
        self.running = running.map(|running| Writing { running, of, test: true });
    }

    /// How many things stop files from being written, as far as it is known.
    pub fn stopped_by(&self) -> usize {
        self.plan.last().map_or(0, Plan::count)
    }

    /// The reply to a command the page asked for.
    pub fn answer(&mut self, tag: &str, out: &Result<Value, String>) {
        if tag == REMOVED
            && let Ok(reply) = out
        {
            self.removed = Some(list(reply, "removed").count());
            self.tested.take_if(|last| !last.outcome.still_there());
        }
    }

    pub fn save(&self) -> Value {
        let (mut formats, mut options) = (self.formats, self.options);
        let all = formats.all().into_iter().chain(options.all());
        let formats: Map<String, Value> = all.map(|(id, on)| (id.to_string(), Value::Bool(*on))).collect();
        json!({ "formats": formats, "folders": self.folders })
    }

    pub fn restore(&mut self, state: &Value) {
        for (id, on) in self.formats.all().into_iter().chain(self.options.all()) {
            if let Some(kept) = state.get("formats").and_then(|f| f.get(id)).and_then(Value::as_bool) {
                *on = kept;
            }
        }
        let Some(folders) = state.get("folders") else { return };
        let folders = folders.as_object().into_iter().flatten();
        self.folders = folders
            .filter_map(|(file, folder)| Some((file.clone(), folder.as_str()?.to_string())))
            .filter(|(file, folder)| file.len() <= PATH && folder.len() <= PATH)
            .take(FOLDERS_KEPT)
            .collect();
    }
}

/// The check that says whether the style `index`, by its place among the font's instances, becomes a file. A press
/// changes it. The panel Styles and Font Info show the same one.
pub fn exports_check(ui: &mut Ui, cx: &mut PlaceCx<'_>, index: usize) -> egui::Response {
    let words = Env::of(ui).words::<FilesWords>();
    let look = Look::of(ui);
    let rect = ui.allocate_space(egui::vec2(size::icon_button(), size::control())).1;
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let style = doc.font.instances.get(index);
    let on = style.is_some_and(|i| i.exports);
    let name = words.exports.fill(&[("style", style.map_or("", |i| i.name.as_str()))]);
    let response = kit::press_on(ui, rect, ui.scope_id().with(("exports", index)), &name, style.is_some(), on);
    let mark = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(size::icon()));
    ui.painter().rect(
        mark,
        look.radius_chip,
        if on { look.soft } else { look.paper },
        look.control_edge(response.hovered()),
        egui::StrokeKind::Inside,
    );
    if on {
        kit::icon::paint(ui.painter(), mark, kit::Icon::Check, size::icon(), look.hold);
    }
    kit::controls::focus_ring(ui, &response, mark, look);
    if response.clicked() {
        cx.run("font.instance.set", json!({ "instances": [index], "active": !on }));
    }
    response
}

/// How often the page looks whether the test fonts are still there, in seconds.
const LOOK: f64 = 1.0;

/// What the page calls the command that takes the test fonts away.
const REMOVED: &str = "release.removed";

#[cfg(test)]
mod tests {
    use super::*;

    /// A test install sends no list of files, only where its copies are.
    #[test]
    fn an_installed_test_is_something_that_was_done() {
        let mut out = Outcome::default();
        out.read(&json!({"fonts": [{"instance": "Regular"}], "installed": ["/fonts/GlyphCraftTest-1-Toldo.ttf"], "warnings": ["one"]}));
        assert_eq!((out.files.len(), out.installed.len(), out.warnings.len()), (0, 1, 1));
    }

    /// Taken away one by one: the page says "installed" as long as one is there. A test that failed keeps its message.
    #[test]
    fn the_page_says_installed_as_long_as_a_test_font_is_there() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-tests-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let both = ["Regular.ttf", "Bold.ttf"].map(|name| dir.join(name));
        both.iter().for_each(|path| std::fs::write(path, "font").unwrap());
        let mut out = Outcome { installed: both.to_vec(), ..Outcome::default() };
        assert!(out.still_there());
        std::fs::remove_file(&both[0]).unwrap();
        assert!(out.still_there());
        assert_eq!(out.installed, both[1..]);
        std::fs::remove_file(&both[1]).unwrap();
        assert!(!out.still_there());
        let mut failed = Outcome { errors: vec!["why".into()], ..Outcome::default() };
        assert!(failed.still_there());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_formats_become_one_run_each_and_one_weight_has_no_file_of_all_weights() {
        let all = Formats { computers: true, print: true, whole: true, web: true, web_whole: true };
        let named = |f: Formats, vary: bool| steps(f, vary).iter().map(|s| format!("{} {}", s.format, s.containers.join("+"))).collect::<Vec<_>>();
        assert_eq!(named(all, true), ["ttf plain+woff2", "otf plain", "variable plain+woff2"]);
        assert_eq!(named(all, false), ["ttf plain+woff2", "otf plain"]);
        let web = Formats { computers: false, print: false, whole: false, web: false, web_whole: true };
        assert_eq!((named(web, true), named(web, false)), (vec!["variable woff2".to_string()], Vec::new()));
    }

    #[test]
    fn the_copy_that_is_written_lists_the_kerned_scripts_of_a_font_with_marks() {
        let font = |prefix: Option<&str>| {
            let mut s = Session::with_document();
            s.edit("letters", |font| {
                font.add_glyph("acutecomb", vec![0x0301], 0.0)?;
                for (name, anchor) in [("A", "top"), ("acutecomb", "_top")] {
                    for layer in &mut font.glyph_mut(name)?.layers {
                        layer.anchors.push(glyphcraft_model::Anchor::new(anchor, 40.0, 500.0));
                    }
                }
                Arc::make_mut(&mut font.kerning).ltr.set("m01", "A", "V", -80.0);
                Ok(())
            })
            .unwrap();
            if let Some(code) = prefix {
                s.execute("font.features.addPrefix", &json!({ "name": "Mine", "code": code })).unwrap();
            }
            list_scripts(&mut s);
            s.font().unwrap().features.prefixes.iter().map(|p| (p.name.clone(), p.code.clone())).collect::<Vec<_>>()
        };
        let listed = ("Languagesystems".to_string(), "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\n".to_string());
        let mine = |code: &str| ("Mine".to_string(), code.to_string());
        assert_eq!(font(None), std::slice::from_ref(&listed));
        assert_eq!(font(Some("@x = [A];")), [listed, mine("@x = [A];")]);
        // Hand-written language systems stay as they are, those of an included file too.
        for own in ["languagesystem DFLT dflt;", "include(systems.fea);"] {
            assert_eq!(font(Some(own)), [mine(own)]);
        }
    }

    /// The sign at a style in the panel says this: the letters found in that style, else the fault that stops all styles.
    #[test]
    fn a_style_says_what_stops_its_files() {
        let letter = |name: &str, style: &str| Blocker { letter: Some(name.into()), styles: vec![style.into()], ..Blocker::default() };
        let file = |style: &str, why: Option<Why>| Asked { name: format!("{style}.ttf"), style: style.into(), why };
        let mut plan = Plan { blockers: vec![letter("j", "Light"), letter("o", "Bold"), letter("j", "Light")], ..Plan::default() };
        plan.blockers.push(Blocker { letter: Some("n".into()), whole: true, ..Blocker::default() });
        let light = plan.why("Light", false, "it cannot be interpolated".into());
        assert_eq!(light, Why::Letters(vec!["j".into()]));
        assert_eq!(plan.why("Book", false, "its folder is refused".into()), Why::Text("its folder is refused".into()));
        assert_eq!(plan.why("", true, String::new()), Why::Letters(vec!["n".into()]));
        plan.files = vec![file("Light", Some(light.clone())), file("Book", None)];
        assert_eq!((plan.stops("Light"), plan.stops("Book"), plan.stops("")), (Some(&light), None, None));
        assert_eq!(plan.written().count(), 1);
        plan.blockers.push(Blocker { message: "two glyphs have one name".into(), styles: vec!["Bold".into()], ..Blocker::default() });
        assert_eq!(plan.why("Book", false, String::new()), Why::Text("two glyphs have one name".into()));
    }

    /// As they begin, the options ask nothing of the compiler, so the files are those of the font's own settings.
    #[test]
    fn only_an_option_that_was_changed_goes_to_the_compiler() {
        assert!(Options::default().params().is_empty());
        let changed = Options { overlaps: false, hint: true }.params();
        assert_eq!(Value::Object(changed), json!({ "outlines": { "removeOverlaps": false }, "autohint": true }));
    }

    #[test]
    fn a_typed_folder_is_a_whole_path_or_none() {
        let mut files = Files { file: Some("/a/My.glyphs".into()), ..Files::default() };
        let out = std::env::temp_dir().join("out");
        files.type_folder(&format!(" {} ", out.display()));
        assert_eq!((files.folder.as_deref(), files.folders.len()), (Some(&*out), 1));
        files.type_folder("fonts/out");
        assert_eq!((files.folder.as_deref(), files.not_a_folder.as_deref(), files.folders.len()), (None, Some("fonts/out"), 0));
        files.type_folder("");
        assert_eq!((files.folder.as_deref(), files.not_a_folder.as_deref()), (None, None));
    }

    #[test]
    fn formats_and_folders_are_kept_and_nonsense_is_left_alone() {
        let mut files = Files { file: Some("/a/My.glyphs".into()), ..Files::default() };
        files.formats.print = true;
        files.options = Options { overlaps: false, hint: true };
        files.set_folder("/out".into());
        let mut again = Files::default();
        again.restore(&files.save());
        assert_eq!((again.formats, again.options), (files.formats, files.options));
        assert_eq!(again.folders.get("/a/My.glyphs").map(String::as_str), Some("/out"));
        again.restore(&json!({ "formats": { "print": "no" }, "folders": [1, 2] }));
        assert!(again.formats.print && again.folders.is_empty());
    }
}
