//! Files: what an export writes and where, what stops it, writing it all in one go, and what came of it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`breaks`] | the glyphs that break in calculated styles, which stop nothing |
//! | [`page`] | the middle: the files, how far an export is and what came of it |
//! | [`pane`] | the panel Export at the right: what stops it, formats, styles, options, the buttons |
//! | [`stops`] | what the engine refuses, by its causes |
//!
//! The list of files and what stops them come from the engine's plan and check, worked out again when the font, the
//! formats, the checks of the styles or the folder change. Those checks count for the export only: the copy of the font
//! that is written has them as its switches, and the font keeps its own. Writing runs `font.compile` once per kind of
//! file; each run writes all its files or none. The page to try the font in a browser is made last, of the files that were
//! written.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::web_page;
use glyphcraft_engine::features::registry;
use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_model::{Font, Instance};
use serde_json::{Map, Value, json};

use super::work::{Checked, Desk, Running};
use crate::app::tongue::{Tongue, host_of};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::proof::{Page, effects, texts as samples};
use crate::places::shared::doc::Doc;
use crate::places::shared::words::Words;
use crate::places::tokens::{Look, size};
use crate::places::weights::family;

mod breaks;
mod page;
mod pane;
mod stops;
mod variable;

pub use pane::show_checks;
use stops::{Blocker, Why};

craft::ui::words! {
    /// The words of Export.
    pub struct FilesWords {
        /// The menu at the three dots.
        menu: "glyphcraftReleaseFiles.menu" = "Panel Menu";
        profiles: "glyphcraftReleaseFiles.profiles" = "Export with Profiles…";
        settings: "glyphcraftReleaseFiles.settings" = "All Settings…";
        remove: "glyphcraftReleaseFiles.remove" = "Remove Test Fonts";
        compare: "glyphcraftReleaseFiles.compare" = "Compare Versions…";
        /// The head over what keeps files from being written, and its rows.
        stops: "glyphcraftReleaseFiles.stops" = "Stops the Export";
        /// The same head while its rows are those found before the last change.
        stops_checking: "glyphcraftReleaseFiles.stopsChecking" = "Stops the Export (checking)";
        /// Over the files while they are those found before the last change.
        checking_again: "glyphcraftReleaseFiles.checkingAgain" = "Checking again: earlier result";
        /// The button meanwhile: the files are written once the check is through.
        export_after_check: "glyphcraftReleaseFiles.exportAfterCheck" = "Export After Checking";
        masters: template "glyphcraftReleaseFiles.masters" = "Masters don’t match: {masters}";
        /// Where the engine names no master.
        masters_bare: "glyphcraftReleaseFiles.mastersBare" = "Masters don’t match";
        no_folder: "glyphcraftReleaseFiles.noFolder" = "No folder";
        /// Leads to the cause.
        show_cause: "glyphcraftReleaseFiles.showCause" = "Show";
        /// The head over glyphs that break in calculated styles, and its rows.
        warnings: "glyphcraftReleaseFiles.warnings" = "Warnings";
        breaks: template "glyphcraftReleaseFiles.breaks" = "{glyph} breaks in {styles}: {master}";
        /// Where the engine names no master.
        breaks_bare: template "glyphcraftReleaseFiles.breaksBare" = "{glyph} breaks in {styles}";
        /// Styles that no master reaches, among the warnings, and the same at one file of such a style.
        beyond: template "glyphcraftReleaseFiles.beyond" = "{styles}: beyond the masters on {axes}, shapes are extrapolated";
        beyond_one: template "glyphcraftReleaseFiles.beyondOne" = "Beyond the masters on {axes}, shapes are extrapolated";
        fix_start: "glyphcraftReleaseFiles.fixStart" = "Fix Start Node";
        fix_direction: "glyphcraftReleaseFiles.fixDirection" = "Fix Direction";
        fix_order: "glyphcraftReleaseFiles.fixOrder" = "Fix Order";
        /// What the checks find beside that.
        others: count "glyphcraftReleaseFiles.others" = "{n} other problem" | "{n} other problems";
        no_others: "glyphcraftReleaseFiles.noOthers" = "No other problems";
        not_checked: "glyphcraftReleaseFiles.notChecked" = "Not checked";
        show_checks: "glyphcraftReleaseFiles.showChecks" = "Show Checks";
        formats: "glyphcraftReleaseFiles.formats" = "Formats";
        otf: "glyphcraftReleaseFiles.otf" = "OpenType (OTF)";
        ttf: "glyphcraftReleaseFiles.ttf" = "TrueType (TTF)";
        /// The format, and the row of the font with all masters in one file.
        variable: "glyphcraftReleaseFiles.variable" = "Variable font";
        web: "glyphcraftReleaseFiles.web" = "Web (WOFF2)";
        web_woff: "glyphcraftReleaseFiles.webWoff" = "Web (WOFF)";
        web_variable: "glyphcraftReleaseFiles.webVariable" = "Variable (WOFF2)";
        variable_settings: "glyphcraftReleaseFiles.variableSettings" = "Variable Font Settings";
        /// The fields of one setting.
        name: "glyphcraftReleaseFiles.name" = "Name";
        file_name: "glyphcraftReleaseFiles.fileName" = "File name";
        master_checks: "glyphcraftReleaseFiles.masterChecks" = "Masters";
        outlines: "glyphcraftReleaseFiles.outlines" = "Outlines";
        /// The outlines of several variable fonts, chosen once for all.
        variable_outlines: "glyphcraftReleaseFiles.variableOutlines" = "Variable outlines";
        true_type: "glyphcraftReleaseFiles.trueType" = "TrueType";
        cff2: "glyphcraftReleaseFiles.cff2" = "CFF2";
        styles: "glyphcraftReleaseFiles.styles" = "Instances";
        /// Has the checks of the styles be the switches of the font again.
        all: "glyphcraftReleaseFiles.all" = "All";
        /// At a style that the font's own switch leaves out.
        off: "glyphcraftReleaseFiles.off" = "Export off in Masters";
        /// The font's own switch, which says whether a style becomes a file.
        exports: template "glyphcraftReleaseFiles.exports" = "Becomes a file: {style}";
        options: "glyphcraftReleaseFiles.options" = "Options";
        overlaps: "glyphcraftReleaseFiles.overlaps" = "Remove overlaps";
        hint: "glyphcraftReleaseFiles.hint" = "Hint automatically";
        /// The option that puts a page to try the font beside the files, and the button that opens it.
        web_page: "glyphcraftReleaseFiles.webPage" = "Test page for the web";
        open_page: "glyphcraftReleaseFiles.openPage" = "Open Test Page";
        /// The words on that page: the choices, the sections, and the field for one's own text.
        page_styles: "glyphcraftReleaseFiles.pageStyles" = "Styles";
        page_variable: "glyphcraftReleaseFiles.pageVariable" = "Variable";
        page_size: "glyphcraftReleaseFiles.pageSize" = "Size";
        page_features: "glyphcraftReleaseFiles.pageFeatures" = "Features";
        page_dark: "glyphcraftReleaseFiles.pageDark" = "Dark";
        page_text: "glyphcraftReleaseFiles.pageText" = "Your text";
        page_reset: "glyphcraftReleaseFiles.pageReset" = "Reset";
        page_sizes: "glyphcraftReleaseFiles.pageSizes" = "Sizes";
        page_characters: "glyphcraftReleaseFiles.pageCharacters" = "Characters";
        folder: "glyphcraftReleaseFiles.folder" = "Folder";
        choose: "glyphcraftReleaseFiles.choose" = "Choose Folder…";
        folder_title: "glyphcraftReleaseFiles.folderTitle" = "Export Folder";
        no_window: "glyphcraftReleaseFiles.noWindow" = "No folder window on this system";
        /// The tooltip of the folder behind the chevron of the field.
        design_fonts: "glyphcraftReleaseFiles.designFonts" = "Font folder of design apps";
        install: "glyphcraftReleaseFiles.install" = "Install Test Font";
        export: count "glyphcraftReleaseFiles.export" = "Export {n} File" | "Export {n} Files";
        /// Where something stops the others.
        export_some: template "glyphcraftReleaseFiles.exportSome" = "Export {n} of {all} Files";
        /// While there is nothing to export.
        export_none: "glyphcraftReleaseFiles.exportNone" = "Export Files";
        /// Where no folder can be written to: the button opens the dialog.
        export_dialog: "glyphcraftReleaseFiles.exportDialog" = "Export…";
        files: "glyphcraftReleaseFiles.files" = "Files";
        /// The size of a file.
        kilobytes: template "glyphcraftReleaseFiles.kilobytes" = "{n} KB";
        megabytes: template "glyphcraftReleaseFiles.megabytes" = "{n} MB";
        /// Files of the same names that are in the folder already.
        there: template "glyphcraftReleaseFiles.there" = "Existing files: {n}";
        checking: "glyphcraftReleaseFiles.checking" = "Checking…";
        no_format: "glyphcraftReleaseFiles.noFormat" = "No format selected";
        no_files: "glyphcraftReleaseFiles.noFiles" = "No files";
        more: template "glyphcraftReleaseFiles.more" = "+{n}";
        left_out: template "glyphcraftReleaseFiles.leftOut" = "Not exported: {styles}";
        /// Why a file is not written, in place of its size and at its style: with the glyphs of each master.
        cant: template "glyphcraftReleaseFiles.cant" = "Unavailable: {what}";
        unmatched: template "glyphcraftReleaseFiles.unmatched" = "{glyphs} don’t match in {masters}";
        /// For one glyph.
        unmatched_one: template "glyphcraftReleaseFiles.unmatchedOne" = "{glyphs} doesn’t match in {masters}";
        /// Where the engine names no master.
        unmatched_bare: template "glyphcraftReleaseFiles.unmatchedBare" = "{glyphs} don’t match";
        unmatched_one_bare: template "glyphcraftReleaseFiles.unmatchedOneBare" = "{glyphs} doesn’t match";
        /// Asked before files are written: glyphs without a drawing, which show as blanks where people type them.
        empty: template "glyphcraftReleaseFiles.empty" = "Empty glyphs: {n}";
        leave_out: "glyphcraftReleaseFiles.leaveOut" = "Leave Out";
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
/// How faint what was found before the last change is drawn.
const STALE: f32 = 0.5;
/// Most features the test page gets names for, the longest name of one, and the longest family name its sample begins with,
/// in characters.
const FEATURES: usize = 1_000;
const NAME: usize = 200;
/// About the most characters of a row of the test page.
const ROW: usize = 60;

/// Which files a person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats {
    pub computers: bool,
    pub print: bool,
    pub whole: bool,
    pub web: bool,
    pub woff: bool,
    pub web_whole: bool,
    /// The files of all weights have CFF2 outlines, not TrueType.
    pub cff2: bool,
}

impl Default for Formats {
    fn default() -> Self {
        Formats { computers: true, print: false, whole: true, web: true, woff: false, web_whole: false, cff2: false }
    }
}

impl Formats {
    /// The formats by the names they are kept under.
    fn all(&mut self) -> [(&'static str, &mut bool); 7] {
        [
            ("computers", &mut self.computers),
            ("print", &mut self.print),
            ("whole", &mut self.whole),
            ("web", &mut self.web),
            ("woff", &mut self.woff),
            ("webWhole", &mut self.web_whole),
            ("cff2", &mut self.cff2),
        ]
    }
}

/// How the files are made. As it begins, they are made as `font.compile` makes them by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub overlaps: bool,
    pub hint: bool,
    /// A page to try the font in a browser goes beside the files.
    pub page: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { overlaps: true, hint: false, page: false }
    }
}

impl Options {
    /// The options by the names they are kept under, beside the formats.
    fn all(&mut self) -> [(&'static str, &mut bool); 3] {
        [("overlaps", &mut self.overlaps), ("hint", &mut self.hint), ("testPage", &mut self.page)]
    }

    /// What they add to the parameters of `font.compile`: nothing as they begin. The page is no matter of the compiler.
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
        self.format.starts_with("variable")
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
    let containers = |plain: bool, woff: bool, woff2: bool| -> Vec<&'static str> {
        [(plain, "plain"), (woff, "woff"), (woff2, "woff2")].iter().filter(|c| c.0).map(|c| c.1).collect()
    };
    let mut out = Vec::new();
    if formats.computers || formats.woff || formats.web {
        out.push(Step { format: "ttf", containers: containers(formats.computers, formats.woff, formats.web) });
    }
    if formats.print {
        out.push(Step { format: "otf", containers: containers(true, false, false) });
    }
    if vary && (formats.whole || formats.web_whole) {
        let format = if formats.cff2 { "variable-cff2" } else { "variable" };
        out.push(Step { format, containers: containers(formats.whole, false, formats.web_whole) });
    }
    out
}

/// The first of `letters` as one line, and how many more there are.
fn listed(t: &Tongue, doc: &Doc, letters: &[Arc<str>], words: &FilesWords) -> String {
    let mut out: Vec<String> = letters.iter().take(NAMED).map(|name| doc.show(name)).collect();
    if letters.len() > NAMED {
        out.push(words.more.fill(&[("n", t.count(letters.len() - NAMED).as_str())]));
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

/// The styles that become files of their own, with their places among the font's instances.
fn statics(font: &Font) -> impl Iterator<Item = (usize, &Instance)> {
    font.instances.iter().enumerate().filter(|(_, style)| style.kind.is_none())
}

/// What the check of the style at `index` is kept under while the font is open: its id, else its name and which of that name
/// it is.
fn key_of(font: &Font, index: usize) -> Option<String> {
    let style = font.instances.get(index)?;
    Some(style.id.clone().unwrap_or_else(|| {
        let before = font.instances.iter().take(index).filter(|other| other.id.is_none() && other.name == style.name).count();
        format!("{before} {}", style.name)
    }))
}

/// Has the font of `session`, which is a copy, make files of `styles` and of no other style.
fn choose(session: &mut Session, styles: &[usize]) -> Result<(), String> {
    let font = session.font().map_err(|e| e.to_string())?;
    if statics(font).all(|(index, style)| style.exports == styles.contains(&index)) {
        return Ok(());
    }
    let chosen = session.edit("the styles of this export", |font| {
        for (index, style) in Arc::make_mut(&mut font.instances).iter_mut().enumerate().filter(|(_, style)| style.kind.is_none()) {
            style.exports = styles.contains(&index);
        }
        Ok(())
    });
    chosen.map_err(|e| e.to_string())
}

/// What would be written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plan {
    /// Every file the formats ask for, in the order of the styles and those of all weights at the end.
    files: Vec<Asked>,
    /// The runs that can write something.
    steps: Vec<Step>,
    blockers: Vec<Blocker>,
    /// The styles, by their places, that something besides their letters stops: a run with one of them writes nothing.
    halted: Vec<usize>,
    /// The masters that keep the letters among the blockers from matching, by id.
    at_fault: BTreeMap<Arc<str>, Vec<String>>,
    /// The other letters that break in styles which are made.
    breaks: Vec<breaks::Break>,
    /// The styles with files that lie beyond the masters.
    beyond: Vec<breaks::Beyond>,
    /// The letters among them that match once their shapes and first points stand in one order.
    matchable: BTreeSet<Arc<str>>,
    /// How many of the files are in the folder already.
    there: usize,
    /// The test page is in the folder already.
    page_there: bool,
    /// The letters that would be in the files without a drawing.
    empty: Vec<Arc<str>>,
    /// What the files lose of the feature code because letters it needs aren't exported: for each kind of loss a line
    /// with the count, then a line for each rule.
    rules: Vec<String>,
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
        let message = |b: &&Blocker| b.letter.is_none() && !b.alone;
        let found = kind().filter(here).find(message).map(|b| b.message.clone());
        Why::Text(found.unwrap_or(said))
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
}

fn texts(of: &Value, key: &str) -> Vec<String> {
    of.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn list<'a>(of: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    of.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// Whether an entry of `skipped` is a font that was asked for and cannot be made as it should be.
fn is_error(left: &Value) -> bool {
    left.get("error").and_then(Value::as_bool) == Some(true)
}

fn text(of: &Value, key: &str) -> String {
    of.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// What `asked` would write of `styles` into `folder`, and what stops it. `session` holds a copy of the font.
fn plan(session: &mut Session, desk: &Desk, mut asked: Vec<Step>, styles: &[usize], folder: Option<PathBuf>) -> Plan {
    let mut out = Plan::default();
    if let Err(message) = choose(session, styles) {
        out.blockers.push(Blocker { message, ..Blocker::default() });
        return out;
    }
    // A font without styles makes files of its first master; one whose styles are all left out makes none.
    if styles.is_empty() && session.font().is_ok_and(|font| statics(font).next().is_some()) {
        asked.retain(Step::whole);
    }
    for whole in [false, true] {
        if !asked.iter().any(|s| s.whole() == whole) {
            continue;
        }
        match desk.run(session, "file.exportCheck", &json!({ "tab": if whole { "variable" } else { "otf" } })) {
            Ok(reply) => {
                out.blockers.extend(list(&reply, "errors").filter_map(|error| Blocker::read(error, whole)));
                for rules in texts(&reply, "rulesLeftOut") {
                    if !out.rules.contains(&rules) {
                        out.rules.push(rules);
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
        let glyph = |name: &Arc<str>| session.font().ok().and_then(|font| font.glyph(name)).map(|glyph| stops::at_fault(glyph, &reply));
        out.at_fault = letters.iter().map(|name| (Arc::clone(name), glyph(name).unwrap_or_default())).collect();
    }
    out.breaks = breaks::find(session, desk, styles, asked.iter().any(Step::whole));
    out.breaks.retain(|found| !out.at_fault.contains_key(&found.glyph));
    if let Ok(font) = session.font() {
        let halted = |(index, style): &(usize, &Instance)| styles.contains(index) && out.blockers.iter().any(|b| b.halts(&label(*index, style)));
        out.halted = statics(font).filter(halted).map(|(index, _)| index).collect();
    }
    for step in asked {
        // Letters that do not match cost the styles between the drawings, and the file of all weights.
        let whole = step.whole();
        let stopped = |out: &Plan, style: &str| out.blockers.iter().any(|b| if whole { b.whole && !b.alone } else { b.halts(style) });
        let mut writes = false;
        let more = if whole { json!({ "sections": ["outputs"] }) } else { json!({ "sections": ["outputs"], "strict": false }) };
        match desk.run(session, "font.compilePlan", &step.params(more)) {
            Ok(reply) => {
                let style = |of: &Value| if whole { String::new() } else { text(of, "instance") };
                let names = |of: &Value| -> Vec<String> { list(of, "files").map(|f| text(f, "name")).filter(|name| !name.is_empty()).collect() };
                for output in list(&reply, "outputs") {
                    let style = style(output);
                    let why = stopped(&out, &style).then(|| out.why(&style, whole, String::new()));
                    writes |= why.is_none();
                    out.files.extend(names(output).into_iter().map(|name| Asked { name, style: style.clone(), why: why.clone() }));
                }
                for left in list(&reply, "skipped") {
                    let style = style(left);
                    let reason = text(left, "reason");
                    let why = Some(if is_error(left) { Why::Text(reason) } else { out.why(&style, whole, reason) });
                    let mut names = names(left);
                    // Without a name one row stands for all files of the style.
                    if names.is_empty() && !out.files.iter().any(|file| file.name.is_empty() && file.style == style) {
                        names.push(String::new());
                    }
                    out.files.extend(names.into_iter().map(|name| Asked { name, style: style.clone(), why: why.clone() }));
                }
                if writes {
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
    if out.files.iter().any(|file| file.why.is_none() && !file.style.is_empty()) {
        out.beyond = breaks::beyond(session, desk, styles);
        for found in &mut out.beyond {
            found.styles.retain(|style| out.files.iter().any(|file| file.why.is_none() && file.style == *style));
        }
        out.beyond.retain(|found| !found.styles.is_empty());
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
        out.page_there = session.font().is_ok_and(|font| folder.join(web_page::file_name(&font.family_name)).exists());
    }
    out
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
    /// The test page, which is among the files too.
    page: Option<PathBuf>,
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
        let (failed, left): (Vec<&Value>, Vec<&Value>) = list(reply, "skipped").partition(|left| is_error(left));
        let failed = failed.into_iter().map(|one| format!("{}: {}", text(one, "instance"), text(one, "reason"))).collect();
        let left = left.into_iter().map(|one| text(one, "instance")).collect();
        for (into, from) in [(&mut self.warnings, warnings), (&mut self.errors, failed), (&mut self.left_out, left)] {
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
            Err(message) => self.failed(message, desk),
        }
    }

    /// Takes the reply of the command that wrote the test page.
    fn take_page(&mut self, out: Result<Value, String>, desk: &Desk) {
        let reply = match out {
            Ok(reply) => reply,
            Err(message) => return self.failed(message, desk),
        };
        let path = PathBuf::from(text(&reply, "path"));
        let bytes = reply.get("bytes").and_then(Value::as_u64).unwrap_or(0);
        self.files.push(Written { name: text(&reply, "name"), path: path.clone(), bytes });
        self.page = Some(path);
        for warning in texts(&reply, "warnings") {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
    }

    fn failed(&mut self, message: String, desk: &Desk) {
        if desk.stopped() {
            self.stopped = true;
        } else if !self.errors.contains(&message) {
            // Every file of a run can fail for one reason.
            self.errors.push(message);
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

/// The test page: its name, and the parameters of `file.exportWebPage` beside the files.
struct PageOrder {
    name: String,
    params: Map<String, Value>,
}

/// What is written, of which styles, where, how, and without which glyphs.
struct Order {
    steps: Vec<Step>,
    /// The styles that were asked for, and those of them that stay out because something stops them, by their places.
    styles: Vec<usize>,
    halted: Vec<usize>,
    folder: String,
    options: Options,
    without: Vec<Arc<str>>,
    /// The letters that break and have a row that says so.
    breaking: Vec<Arc<str>>,
    page: Option<PageOrder>,
}

/// Carries out `order`: `session` is a copy, so the font keeps the glyphs that are left out. A run that fails or is stopped
/// writes nothing; the ones before it stay. The test page is made of the files there are at the end. After a stop there is
/// none, and one from before stays as it is.
fn write(session: &mut Session, desk: &Desk, order: &Order) -> Outcome {
    let Order { steps, styles, halted, folder, options, without, breaking, page } = order;
    let mut out = Outcome::default();
    if steps.iter().any(|step| !step.whole())
        && let Ok(font) = session.font()
    {
        out.left_out = statics(font).filter(|(index, _)| halted.contains(index)).map(|(index, style)| label(index, style)).collect();
    }
    if !without.is_empty() {
        let names: Vec<&str> = without.iter().map(|name| &**name).collect();
        if let Err(why) = session.execute("glyph.setExport", &json!({ "glyphs": names, "export": false })) {
            out.errors.push(why.to_string());
            return out;
        }
    }
    list_scripts(session);
    let all = steps.len() + usize::from(page.is_some());
    for (nth, step) in steps.iter().enumerate() {
        desk.begin(nth, all);
        let mut more = options.params();
        more.insert("destination".into(), json!(folder));
        if !step.whole() {
            more.insert("strict".into(), json!(false));
        }
        // One style with a fault would keep the run from writing the others.
        let made = if step.whole() { styles.clone() } else { without_these(styles, halted) };
        let reply = choose(session, &made).and_then(|()| desk.run(session, "font.compile", &step.params(Value::Object(more))));
        out.take(reply, desk);
        if out.stopped {
            break;
        }
    }
    if let Some(page) = page {
        desk.begin(steps.len(), all);
        add_page(session, desk, page, folder, &mut out);
    }
    out.warnings.retain(|warning| !breaks::told(warning, breaking));
    out
}

/// Writes the test page of the files in `out` into `folder`, unless the export was stopped or wrote none.
fn add_page(session: &mut Session, desk: &Desk, page: &PageOrder, folder: &str, out: &mut Outcome) {
    if out.stopped || out.files.is_empty() {
        return;
    }
    let mut params = page.params.clone();
    params.insert("files".into(), out.files.iter().map(|file| Value::from(file.path.to_string_lossy())).collect());
    params.insert("output".into(), json!(Path::new(folder).join(&page.name)));
    let reply = desk.run(session, "file.exportWebPage", &Value::Object(params));
    out.take_page(reply, desk);
}

/// `styles` without those in `out`.
fn without_these(styles: &[usize], out: &[usize]) -> Vec<usize> {
    styles.iter().filter(|index| !out.contains(index)).copied().collect()
}

/// Installs `styles` among the fonts of this computer, for a test. `session` holds a copy of the font.
fn install(session: &mut Session, desk: &Desk, options: Options, styles: &[usize]) -> Outcome {
    let mut out = Outcome::default();
    if let Err(why) = choose(session, styles) {
        out.errors.push(why);
        return out;
    }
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
    /// Stands for the files the feature code includes. The plan reads no image.
    includes: u64,
    formats: Formats,
    vary: bool,
    /// The styles that are checked, by their places among the font's instances.
    styles: Vec<usize>,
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
    /// The folder design apps read fonts from, while it is there.
    design: Option<String>,
    /// The folders of fonts by their file, kept between runs.
    folders: BTreeMap<String, String>,
    /// The font's own file.
    file: Option<String>,
    /// The checks of the styles that somebody changed, of each open font by its id. They are nobody's but this export's: the
    /// font does not know of them.
    picks: BTreeMap<u64, BTreeMap<String, bool>>,
    plan: Checked<Question, Plan>,
    /// The settings of the variable fonts, of which font at which revision.
    variable: Option<((u64, u64), Vec<variable::Setting>)>,
    /// The places of the settings whose fields are unfolded.
    unfolded: BTreeSet<usize>,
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
    /// How many test fonts were taken away just now.
    removed: Option<usize>,
    /// The places of the styles on the axes, for the glyph at each file.
    family: family::Kept,
    /// When it was last looked whether the test fonts are still there, in the window's seconds.
    looked: f64,
    /// The words the sample of the test page is made of.
    sample: Words,
}

/// Files to write, for whoever asked for them.
struct Due(Scope);

/// The font and its revision.
fn version(cx: &PlaceCx<'_>) -> (u64, u64) {
    (cx.view.doc.id, cx.view.doc.revision)
}

/// The folder design apps on this computer read fonts from, where one is known, and whether it is there.
fn design_folder(cx: &mut PlaceCx<'_>) -> (Option<String>, bool) {
    let reply = cx.query("file.designAppsFontFolder", &json!({})).unwrap_or_default();
    (reply.get("folder").and_then(Value::as_str).map(str::to_string), reply.get("exists").and_then(Value::as_bool) == Some(true))
}

/// Whether `folder` is `outer` or lies in it. Case counts for nothing: on many disks two such paths are one folder.
fn within(folder: &Path, outer: &Path) -> bool {
    let parts = |path: &Path| path.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    parts(folder).starts_with(&parts(outer))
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
    /// Another font came. The checks of the styles stay until their font is closed.
    pub fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let open: Vec<u64> = cx.old_window().session.documents().iter().map(|doc| doc.id).collect();
        self.picks.retain(|id, _| open.contains(id));
        self.plan = Checked::default();
        self.variable = None;
        self.unfolded.clear();
        (self.last, self.tested) = (None, None);
        self.due = None;
        (self.asks, self.decided) = (None, None);
        self.not_a_folder = None;
        self.file = own_file(cx).map(Cow::into_owned);
        self.find_folder(cx);
        self.find_design_folder(cx);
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

    fn find_design_folder(&mut self, cx: &mut PlaceCx<'_>) {
        let (folder, exists) = design_folder(cx);
        self.design = folder.filter(|_| exists);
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
            cx.say(Env::of(ui).words::<FilesWords>().removed.fill(&[("n", Tongue::of(ui).count(n).as_str())]));
        }
        // Another window, the menu or a file manager can take them away too.
        let now = ui.input(|i| i.time);
        if (now - self.looked).abs() >= LOOK {
            self.looked = now;
            self.tested.take_if(|last| !last.outcome.still_there());
            self.find_design_folder(cx);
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

    /// Whether what shows was found for the font or the choices as they were: the new answer is not there yet.
    fn stale(&self, cx: &PlaceCx<'_>) -> bool {
        let shows = self.plan.last().is_some() || self.plan.failure().is_some();
        let now = self.question(cx);
        let current = self.plan.fresh(&now) || self.plan.known().is_some_and(|(of, _)| of.anywhere() == now.anywhere());
        self.running.is_none() && shows && !current
    }

    fn question(&self, cx: &PlaceCx<'_>) -> Question {
        let styles = self.chosen(&cx.view.doc);
        Question { doc: version(cx), includes: cx.view.doc.includes, formats: self.formats, vary: varies(cx), styles, folder: self.folder.clone() }
    }

    /// The styles this export makes, by their places among the font's instances: as somebody checked them here, else as the
    /// font's own switches say.
    fn chosen(&self, doc: &Doc) -> Vec<usize> {
        let picks = self.picks.get(&doc.id);
        let pick = |index: usize| picks.and_then(|picks| picks.get(&key_of(&doc.font, index)?)).copied();
        statics(&doc.font).filter(|(index, style)| pick(*index).unwrap_or(style.exports)).map(|(index, _)| index).collect()
    }

    /// Checks the style at `index` for this export, or takes its check away.
    fn check(&mut self, doc: &Doc, index: usize, on: bool) {
        if let Some(key) = key_of(&doc.font, index) {
            self.picks.entry(doc.id).or_default().insert(key, on);
        }
    }

    fn pick(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, then_write: bool) {
        let words = Env::of(ui).words::<FilesWords>();
        let mut request = PickRequest::folder("export").title(words.folder_title.as_str());
        if let Some(folder) = &self.folder {
            request = request.directory(folder.clone());
        }
        cx.pick_for(request, FilesWords::english().no_window.as_str(), "folder", json!({ "page": "files", "write": then_write }));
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
        // An export makes the folders that are missing, and this one is never made.
        if let (Some(design), false) = design_folder(cx)
            && self.folder.as_deref().is_some_and(|folder| within(folder, Path::new(&design)))
        {
            self.type_folder("");
            self.not_a_folder = Some(design);
            cx.say(Env::of(ui).words::<FilesWords>().no_folder.as_str());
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
        let without = if decided == Some(true) { plan.empty.clone() } else { Vec::new() };
        let (steps, halted, breaking) = (plan.steps.clone(), plan.halted.clone(), plan.breaking());
        let page = self.options.page.then(|| self.page_order(ui, cx));
        let order = Order { steps, styles: question.styles, halted, folder: String::new(), options: self.options, without, breaking, page };
        match self.folder.clone() {
            Some(folder) => self.start(cx, order, &folder),
            None => self.pick(ui, cx, true),
        }
    }

    /// The test page in the language of the window, with the sample text Proof has for the font and the names the features
    /// have in the app.
    fn page_order(&mut self, ui: &Ui, cx: &PlaceCx<'_>) -> PageOrder {
        let words = Env::of(ui).words::<FilesWords>();
        let doc = &cx.view.doc;
        let mut params = Map::new();
        let language = host_of(ui).and_then(|host| Some(host.i18n()?.code(host.lang()).to_string()));
        params.insert("language".into(), json!(language.unwrap_or_else(|| "en".to_string())));
        let said = json!({
            "styles": words.page_styles.as_str(),
            "variable": words.page_variable.as_str(),
            "size": words.page_size.as_str(),
            "features": words.page_features.as_str(),
            "dark": words.page_dark.as_str(),
            "text": words.page_text.as_str(),
            "reset": words.page_reset.as_str(),
            "sizes": words.page_sizes.as_str(),
            "characters": words.page_characters.as_str(),
        });
        params.insert("words".into(), said);

        let t = Tongue::of(ui);
        let own = doc.font.features.features.iter().filter(|entry| !entry.disabled).map(|entry| entry.name.trim());
        let known = registry::all().iter().map(|feature| feature.tag);
        let tags: BTreeSet<&str> = own.chain(known).filter(|tag| registry::optional(tag)).take(FEATURES).collect();
        let named = |tag: &str| (tag.to_string(), Value::String(effects::title_in(&t, doc, tag).chars().take(NAME).collect()));
        params.insert("featureNames".into(), Value::Object(tags.into_iter().map(named).collect()));

        let drawn = self.sample.drawn(cx);
        let phrase = samples::phrase(&samples::first(doc, Page::Text, &drawn), true);
        let family = doc.font.family_name.trim();
        let shows = family.chars().all(|c| c.is_whitespace() || drawn.letters.contains(&c)) && family.chars().nth(NAME).is_none();
        let sample = [family, phrase.as_str()].into_iter().skip(usize::from(!shows)).filter(|part| !part.is_empty()).collect::<Vec<_>>();
        // Without letters the command finds a sample in the files.
        if !sample.is_empty() {
            params.insert("sample".into(), json!(sample.join("\n")));
        }
        if !phrase.is_empty() {
            params.insert("line".into(), json!(samples::beginning(&phrase, ROW)));
        }
        PageOrder { name: web_page::file_name(&doc.font.family_name), params }
    }

    /// Carries out `order` in `folder`.
    fn start(&mut self, cx: &mut PlaceCx<'_>, order: Order, folder: &Path) {
        let Some(folder) = folder.to_str().map(str::to_string) else {
            cx.say(folder.to_string_lossy());
            return;
        };
        let of = version(cx);
        let order = Order { folder, ..order };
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
        let (of, options, question) = (version(cx), self.options, self.question(cx));
        let halted = self.plan.known().filter(|(of, _)| of.anywhere() == question.anywhere()).map(|(_, plan)| plan.halted.as_slice());
        let styles = without_these(&question.styles, halted.unwrap_or_default());
        let running = Running::start(cx, "release test", move |session, desk| install(session, desk, options, &styles));
        self.running = running.map(|running| Writing { running, of, test: true });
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

/// The font's own switch that says whether the style `index`, by its place among the font's instances, becomes a file. A
/// press changes it in the font.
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
        cx.run("font.instance.setActive", json!({ "instances": [index], "active": !on }));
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
        let all = Formats { computers: true, print: true, whole: true, web: true, woff: true, web_whole: true, cff2: false };
        let named = |f: Formats, vary: bool| steps(f, vary).iter().map(|s| format!("{} {}", s.format, s.containers.join("+"))).collect::<Vec<_>>();
        assert_eq!(named(all, true), ["ttf plain+woff+woff2", "otf plain", "variable plain+woff2"]);
        assert_eq!(named(all, false), ["ttf plain+woff+woff2", "otf plain"]);
        let cff2 = Formats { cff2: true, ..all };
        assert_eq!(named(cff2, true)[2], "variable-cff2 plain+woff2");
        assert!(steps(cff2, true).iter().map(Step::whole).eq([false, false, true]));
        let none = Formats { computers: false, print: false, whole: false, web: false, woff: false, web_whole: false, cff2: false };
        assert_eq!(named(Formats { woff: true, ..none }, false), ["ttf woff"]);
        let web = Formats { web_whole: true, ..none };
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
        assert_eq!(plan.why("Bold", false, String::new()), Why::Letters(vec!["o".into()]));
        // A fault of one style stops that style alone, and one that names no style all of them.
        let halts = |plan: &Plan, style: &str| plan.blockers.iter().any(|blocker| blocker.halts(style));
        assert!(halts(&plan, "Bold") && !halts(&plan, "Book"));
        plan.blockers.push(Blocker { message: "no memory".into(), ..Blocker::default() });
        assert!(halts(&plan, "Book"));
    }

    /// The checks hold for the copy that is written, and find their styles again after another one was put before them.
    #[test]
    fn the_checks_of_the_styles_change_the_copy_and_follow_their_styles() {
        let mut s = Session::with_document();
        let style = |name: &str, exports: bool| Instance { name: name.into(), exports, ..Instance::default() };
        s.edit("styles", |font| {
            font.instances = Arc::new(vec![style("Light", true), style("Bold", false)]);
            Ok(())
        })
        .unwrap();
        let bold = key_of(s.font().unwrap(), 1);
        choose(&mut s, &[1]).unwrap();
        assert_eq!(s.font().unwrap().instances.iter().map(|style| style.exports).collect::<Vec<_>>(), [false, true]);
        s.edit("one more", |font| {
            Arc::make_mut(&mut font.instances).insert(0, style("Thin", true));
            Ok(())
        })
        .unwrap();
        assert_eq!(key_of(s.font().unwrap(), 2), bold);
    }

    /// The style with a fault is not in the run of the single styles, which writes the others.
    #[test]
    fn a_style_with_a_fault_of_its_own_stays_out_and_the_others_are_written() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-tests-halted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::with_document();
        s.edit("styles", |font| {
            font.family_name = "Harbor".into();
            font.instances = Arc::new(["Light", "Bold"].map(|name| Instance { name: name.into(), ..Instance::default() }).to_vec());
            Ok(())
        })
        .unwrap();
        let steps = steps(Formats { whole: false, web: false, ..Formats::default() }, false);
        let folder = dir.to_str().unwrap().to_string();
        let order = Order {
            steps,
            styles: vec![0, 1],
            halted: vec![1],
            folder,
            options: Options::default(),
            without: Vec::new(),
            breaking: Vec::new(),
            page: None,
        };
        let out = write(&mut s, &Desk::alone(), &order);
        assert_eq!((out.files.len(), out.left_out, out.errors), (1, vec!["Bold".to_string()], Vec::new()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The page is made of the files there are. After a stop, and without files, the one of the last export stays.
    #[test]
    fn the_test_page_is_made_last_and_not_after_a_stop() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-tests-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::with_document();
        s.edit("styles", |font| {
            font.family_name = "Harbor".into();
            font.instances = Arc::new(["Light", "Bold"].map(|name| Instance { name: name.into(), ..Instance::default() }).to_vec());
            Ok(())
        })
        .unwrap();
        let order = |halted: Vec<usize>| Order {
            steps: steps(Formats { whole: false, web: false, ..Formats::default() }, false),
            styles: vec![0, 1],
            halted,
            folder: dir.to_str().unwrap().to_string(),
            options: Options::default(),
            without: Vec::new(),
            breaking: Vec::new(),
            page: Some(PageOrder { name: "Harbor-Test.html".into(), params: Map::new() }),
        };
        let page = dir.join("Harbor-Test.html");
        let out = write(&mut s, &Desk::alone(), &order(vec![1]));
        assert_eq!((out.files.len(), out.page.as_deref(), out.errors.len()), (2, Some(page.as_path()), 0));
        let html = std::fs::read_to_string(&page).unwrap();
        assert!(html.contains("Light.ttf") && !html.contains("Bold.ttf"));

        std::fs::write(&page, "old").unwrap();
        let fonts = || Outcome { files: out.files.iter().filter(|file| file.path != page).cloned().collect(), ..Outcome::default() };
        let folder = dir.to_str().unwrap();
        let new = || PageOrder { name: "Harbor-Test.html".into(), params: Map::new() };
        // Stopped after the fonts were written, and while the page is made.
        let mut after = Outcome { stopped: true, ..fonts() };
        add_page(&mut s, &Desk::alone(), &new(), folder, &mut after);
        assert_eq!((after.files.len(), after.page), (1, None));
        let mut during = fonts();
        let stopped = Desk::alone();
        stopped.stop();
        add_page(&mut s, &stopped, &new(), folder, &mut during);
        assert_eq!((during.stopped, during.files.len(), during.page, during.errors), (true, 1, None, Vec::new()));
        assert_eq!(std::fs::read(&page).unwrap(), b"old");

        let stopped = Desk::alone();
        stopped.stop();
        let out = write(&mut s, &stopped, &order(Vec::new()));
        assert_eq!((out.stopped, out.files.len(), out.page), (true, 0, None));
        let none = write(&mut s, &Desk::alone(), &Order { steps: Vec::new(), ..order(Vec::new()) });
        assert_eq!((none.page, none.errors), (None, Vec::new()));
        assert_eq!(std::fs::read(&page).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As they begin, the options ask nothing of the compiler, so the files are those of the font's own settings.
    #[test]
    fn only_an_option_that_was_changed_goes_to_the_compiler() {
        assert!(Options::default().params().is_empty());
        let changed = Options { overlaps: false, hint: true, page: true }.params();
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
        files.options = Options { overlaps: false, hint: true, page: true };
        files.set_folder("/out".into());
        let mut again = Files::default();
        again.restore(&files.save());
        assert_eq!((again.formats, again.options), (files.formats, files.options));
        assert_eq!(again.folders.get("/a/My.glyphs").map(String::as_str), Some("/out"));
        again.restore(&json!({ "formats": { "print": "no" }, "folders": [1, 2] }));
        assert!(again.formats.print && again.folders.is_empty());
    }
}
