//! Files: what will be written and where, what stops it, writing it all in one go, and what came of it.
//!
//! The list of files and what stops them come from the engine's plan and check, worked out again when the font, the
//! formats or the folder change. Writing runs `font.compile` once per kind of file; each run writes all its files or
//! none.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::parts::{self, Stand};
use super::work::{Checked, Desk, Running};
use crate::places::edit::checks::blending::{self, Repaired};
use crate::places::kit::{self, Chip};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::weights::faults::{self, What};
use crate::places::weights::pane::tell;
use crate::places::weights::{self, WeightsWords};
use crate::places::{PlaceCx, Seen, inset};

craft::ui::words! {
    /// The words of the page Files.
    pub struct FilesWords {
        title: "glyphcraftReleaseFiles.title" = "Files";
        write: template "glyphcraftReleaseFiles.write" = "Write {n} files";
        write_one: "glyphcraftReleaseFiles.writeOne" = "Write the file";
        write_rest: template "glyphcraftReleaseFiles.writeRest" = "Write the {n} that work";
        into: template "glyphcraftReleaseFiles.into" = "Into {folder}";
        no_folder: "glyphcraftReleaseFiles.noFolder" = "You choose the folder when you write them.";
        choose: "glyphcraftReleaseFiles.choose" = "Choose a folder…";
        folder_title: "glyphcraftReleaseFiles.folderTitle" = "Folder for the font files";
        no_window: "glyphcraftReleaseFiles.noWindow" = "This system shows no window to choose a folder. All settings has a field for it.";
        there: template "glyphcraftReleaseFiles.there" = "{n} of them are in that folder already and will be replaced.";
        checking: "glyphcraftReleaseFiles.checking" = "Checking the font…";
        nothing: "glyphcraftReleaseFiles.nothing" = "Choose at least one format at the right.";
        list: "glyphcraftReleaseFiles.list" = "What will be written";
        list_note: "glyphcraftReleaseFiles.listNote" = "The names come from the family and the styles. Change them in Names.";
        /// The check that says whether a style becomes a file, here and in the panel Styles.
        exports: template "glyphcraftReleaseFiles.exports" = "Becomes a file: {style}";
        more: template "glyphcraftReleaseFiles.more" = "and {n} more";
        left_out: template "glyphcraftReleaseFiles.leftOut" = "Not among them: {styles}";
        stops: "glyphcraftReleaseFiles.stops" = "What stops it";
        blend: "glyphcraftReleaseFiles.blend" = "The outlines of these letters do not match from weight to weight, so the styles between the drawings cannot be made, nor all weights in one file. Press a letter to draw it.";
        /// A letter and what keeps it from matching.
        why: template "glyphcraftReleaseFiles.why" = "{letter}: {why}";
        /// Under the button that repairs some of them.
        fix_note: "glyphcraftReleaseFiles.fixNote" = "Puts the shapes and first points of these letters in the same order in all weights. No outline changes, and you can undo it. Some may still turn between the weights: Weights shows them under Letters to look at.";
        /// Asked before files are written: letters without a drawing, which show as blanks where people type them.
        empty: template "glyphcraftReleaseFiles.empty" = "Empty letters: {n}";
        write_anyway: "glyphcraftReleaseFiles.writeAnyway" = "Write anyway";
        leave_out: "glyphcraftReleaseFiles.leaveOut" = "Leave them out";
        /// Some of the empty letters can't be left out: hand-written feature code names them.
        in_code: template "glyphcraftReleaseFiles.inCode" = "Your feature code names {letters}, so the files need them, empty or not.";
        leave_others: "glyphcraftReleaseFiles.leaveOthers" = "Leave the others out";
        cancel: "glyphcraftReleaseFiles.cancel" = "Cancel";
        /// Leads to the page Checks.
        checks: "glyphcraftReleaseFiles.checks" = "All checks";
        writing: "glyphcraftReleaseFiles.writing" = "Writing the files";
        writing_what: template "glyphcraftReleaseFiles.writingWhat" = "Writing the files: {what}";
        go_on: "glyphcraftReleaseFiles.goOn" = "A large font takes a few minutes. You can go on working: the files get the font as it was when you pressed the button.";
        stop: "glyphcraftReleaseFiles.stop" = "Stop";
        written: "glyphcraftReleaseFiles.written" = "Written";
        written_none: "glyphcraftReleaseFiles.writtenNone" = "Nothing was written";
        stopped: "glyphcraftReleaseFiles.stopped" = "You stopped it. The files listed here are complete.";
        changed: "glyphcraftReleaseFiles.changed" = "The font has changed since.";
        show: "glyphcraftReleaseFiles.show" = "Show the folder";
        to_look: "glyphcraftReleaseFiles.toLook" = "To look at";
        formats: "glyphcraftReleaseFiles.formats" = "Formats";
        computers: "glyphcraftReleaseFiles.computers" = "For computers  .ttf";
        print: "glyphcraftReleaseFiles.print" = "For print shops  .otf";
        whole: "glyphcraftReleaseFiles.whole" = "All weights in one  .ttf";
        web: "glyphcraftReleaseFiles.web" = "For the web  .woff2";
        web_whole: "glyphcraftReleaseFiles.webWhole" = "Web, all in one  .woff2";
        try_it: "glyphcraftReleaseFiles.tryIt" = "Try it in another app";
        try_note: "glyphcraftReleaseFiles.tryNote" = "Puts test copies among the fonts of this computer.";
        install: "glyphcraftReleaseFiles.install" = "Install a test";
        remove: "glyphcraftReleaseFiles.remove" = "Remove the tests";
        installed: template "glyphcraftReleaseFiles.installed" = "{font} is installed. Open the other app again if it does not list it.";
        not_installed: "glyphcraftReleaseFiles.notInstalled" = "The test was not installed";
        removed: template "glyphcraftReleaseFiles.removed" = "Test fonts removed: {n}";
        settings: "glyphcraftReleaseFiles.settings" = "All settings…";
        browser: "glyphcraftReleaseFiles.browser" = "In the browser, files are written one by one from All settings.";
        state_writing: "glyphcraftReleaseFiles.stateWriting" = "Being written";
        state_written: template "glyphcraftReleaseFiles.stateWritten" = "Files written: {n}";
        state_stops: template "glyphcraftReleaseFiles.stateStops" = "To settle first: {n}";
        state_ready: template "glyphcraftReleaseFiles.stateReady" = "Files to write: {n}";
        state_none: "glyphcraftReleaseFiles.stateNone" = "Nothing written yet";
    }
}

/// Whether files can be written to a folder here.
const FOLDERS: bool = cfg!(not(target_arch = "wasm32"));
/// Most files, letters and messages a list shows.
const SHOWN: usize = 60;
const LETTERS: usize = 80;
/// Most letters a sentence names.
const NAMED: usize = 12;
const MESSAGES: usize = 12;
/// Most fonts whose folder is kept, and the longest path kept: together less than a setup keeps of a place.
const FOLDERS_KEPT: usize = 24;
const PATH: usize = 1_000;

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
    /// It stops the file of all weights; else the files of single styles.
    whole: bool,
}

/// What would be written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plan {
    files: Vec<String>,
    /// The same files with the style each is of; the name of its setting for a file of all weights.
    of: Vec<(String, String)>,
    /// The runs that can write something.
    steps: Vec<Step>,
    blockers: Vec<Blocker>,
    /// The letters among them that match once their shapes and first points stand in one order, and their paths run the same
    /// way.
    repaired: Repaired,
    /// The styles that are left out while something stops them.
    left_out: Vec<String>,
    /// How many of the files are in the folder already.
    there: usize,
    /// The letters that would be in the files without a drawing.
    empty: Vec<Arc<str>>,
    /// Those of them that hand-written feature code names: without them it does not compile.
    in_code: Vec<Arc<str>>,
}

impl Plan {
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
                            out.blockers.push(Blocker { letter, message: text(error, "message"), whole });
                        }
                        _ => out.blockers.push(Blocker { letter: None, message: text(error, "message"), whole }),
                    }
                }
            }
            Err(message) => out.blockers.push(Blocker { letter: None, message, whole }),
        }
    }
    let letters = out.letters();
    if !letters.is_empty() {
        let names: Vec<&str> = letters.iter().map(|name| &**name).collect();
        // Without an answer no repair is offered.
        let reply = desk
            .run(session, "interpolation.checkCompatibility", &json!({ "glyphs": names, "enforceAll": true, "startPoints": true }))
            .unwrap_or_default();
        let open = |name: &String| session.font().is_ok_and(|font| font.glyph(name).is_some_and(|g| !g.info.locked));
        // Whether the point each path that stops the files should begin at is known.
        let turned = |name: &String| {
            let report = list(&reply, "glyphs").find(|r| r.get("glyph").and_then(Value::as_str) == Some(name));
            let mut stops = report.into_iter().flat_map(|r| list(r, "starts")).filter(|s| s.get("stops") == Some(&json!(true))).peekable();
            stops.peek().is_some() && stops.all(|s| s.get("node").is_some_and(Value::is_u64))
        };
        out.repaired = Repaired {
            matchable: texts(&reply, "matchable").into_iter().filter(open).map(Arc::from).collect(),
            opposite: texts(&reply, "opposite").into_iter().filter(|name| open(name) && turned(name)).map(Arc::from).collect(),
        };
    }
    for step in asked {
        // Letters that do not match cost the styles between the drawings, and the file of all weights.
        let stopped = out.blockers.iter().any(|b| b.whole == step.whole() && (step.whole() || b.letter.is_none()));
        if stopped {
            continue;
        }
        let more = if step.whole() { json!({ "sections": ["outputs"] }) } else { json!({ "sections": ["outputs"], "strict": false }) };
        match desk.run(session, "font.compilePlan", &step.params(more)) {
            Ok(reply) => {
                for output in list(&reply, "outputs") {
                    let style = text(output, "instance");
                    let names = list(output, "files").map(|f| text(f, "name")).filter(|n| !n.is_empty());
                    out.of.extend(names.map(|name| (if step.whole() { String::new() } else { style.clone() }, name)));
                }
                for style in list(&reply, "skipped").map(|s| text(s, "instance")) {
                    if !out.left_out.contains(&style) {
                        out.left_out.push(style);
                    }
                }
                if list(&reply, "outputs").next().is_some() {
                    out.steps.push(step);
                }
            }
            // No style is left without the letters named above.
            Err(_) if out.blockers.iter().any(|b| b.whole == step.whole() && b.letter.is_some()) => {}
            Err(message) => out.blockers.push(Blocker { letter: None, message, whole: step.whole() }),
        }
    }
    out.empty = super::letters::empty(session);
    out.files = out.of.iter().map(|(_, file)| file.clone()).collect();
    if let Some(folder) = folder {
        out.there = out.files.iter().filter(|name| folder.join(name).exists()).count();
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

/// Runs `steps` into `folder`, without the letters `without`: `session` is a copy, so the font keeps them. A run that fails
/// or is stopped writes nothing; the ones before it stay.
fn write(session: &mut Session, desk: &Desk, steps: &[Step], folder: &str, without: &[Arc<str>]) -> Outcome {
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
        let more = if step.whole() { json!({ "destination": folder }) } else { json!({ "destination": folder, "strict": false }) };
        let reply = desk.run(session, "font.compile", &step.params(more));
        out.take(reply, desk);
        if out.stopped {
            break;
        }
    }
    out
}

/// Installs the styles among the fonts of this computer, for a test.
fn install(session: &mut Session, desk: &Desk) -> Outcome {
    let mut out = Outcome::default();
    list_scripts(session);
    desk.begin(0, 1);
    let params = json!({ "testInstall": true, "outlines": "truetype", "containers": ["plain"], "strict": false });
    out.take(desk.run(session, "file.exportStatic", &params), desk);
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

/// The page and what it keeps.
#[derive(Default)]
pub struct Files {
    pub formats: Formats,
    folder: Option<PathBuf>,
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
    /// When it was last looked whether the test fonts are still there, in the window's seconds.
    looked: f64,
}

/// Files to write, for whoever asked for them.
struct Due(Scope);

/// What [`by_hand`] found.
struct ByHand {
    font: Arc<Font>,
    of: Vec<Arc<str>>,
    told: Vec<(Arc<str>, String)>,
}

/// The size of a file in words.
fn weight(bytes: u64) -> String {
    let kb = bytes as f64 / 1_000.0;
    if kb < 1_000.0 { format!("{:.0} KB", kb.max(1.0)) } else { format!("{:.1} MB", kb / 1_000.0) }
}

/// The font and its revision.
fn version(cx: &PlaceCx<'_>) -> (u64, u64) {
    (cx.view.doc.id, cx.view.doc.revision)
}

/// Whether the font has several weights to put in one file.
fn varies(cx: &PlaceCx<'_>) -> bool {
    let font = &cx.view.doc.font;
    font.masters.len() > 1 && !font.axes.is_empty()
}

impl Files {
    /// Another font came: its folder is the one its files went to last.
    pub fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        self.plan = Checked::default();
        (self.last, self.tested) = (None, None);
        self.due = None;
        (self.asks, self.decided) = (None, None);
        self.file = cx.old_window().session.active().and_then(|d| d.path.as_deref()).map(|p| p.to_string_lossy().into_owned());
        let kept = self.file.as_ref().and_then(|f| self.folders.get(f)).map(PathBuf::from);
        self.folder = kept.or_else(|| {
            let settings = cx.query("file.exportSettings", &json!({})).ok()?;
            let of = |tab: &str| settings.get(tab)?.get("destination")?.as_str().map(PathBuf::from);
            of("otf").or_else(|| of("variable"))
        });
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
        self.folder = Some(folder);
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
        let running = Running::start(cx, "release files", move |session, desk| write(session, desk, &steps, &folder, &without));
        // The next files ask again.
        self.decided = None;
        self.running = running.map(|running| Writing { running, of, test: false });
    }

    /// The line and the mark of this page in the list at the left.
    pub fn stand(&self, cx: &PlaceCx<'_>, words: &FilesWords) -> (String, Stand) {
        let n = |n: usize| n.to_string();
        if self.running.is_some() {
            return (words.state_writing.as_str().to_string(), Stand::Unknown);
        }
        if let Some(Last { outcome: out, .. }) = self.last.as_ref().filter(|l| l.of == version(cx)) {
            if !out.files.is_empty() {
                let whole = out.left_out.is_empty() && !out.stopped && out.errors.is_empty();
                return (words.state_written.fill(&[("n", n(out.files.len()).as_str())]), if whole { Stand::Done } else { Stand::Open });
            }
            if !out.errors.is_empty() {
                return (words.written_none.as_str().to_string(), Stand::Open);
            }
        }
        match self.plan.last() {
            Some(plan) if plan.count() > 0 => (words.state_stops.fill(&[("n", n(plan.count()).as_str())]), Stand::Open),
            Some(plan) if !plan.files.is_empty() => (words.state_ready.fill(&[("n", n(plan.files.len()).as_str())]), Stand::Unknown),
            _ => (words.state_none.as_str().to_string(), Stand::Unknown),
        }
    }

    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FilesWords>();
        let question = self.question(cx);
        let (asked, folder) = (steps(self.formats, question.vary), self.folder.clone());
        if self.running.is_none() {
            self.plan.keep(cx, ui.ctx(), &question, "release plan", move |session, desk| plan(session, desk, asked, folder));
        }
        parts::page(ui, words.title.as_str(), |ui| {
            if let Some(now) = &self.running {
                progress(ui, &now.running, &words);
                return;
            }
            self.ready(ui, cx, &words, self.plan.fresh(&question));
            self.test_came(ui, cx, &words);
            self.came(ui, cx, &words);
            self.stops(ui, cx, &words, self.plan.fresh(&question));
            self.names(ui, cx, &words);
        });
    }

    /// The button that writes, and where it writes to.
    fn ready(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        ui.add_space(gap::M);
        if !FOLDERS {
            parts::note(ui, words.browser.as_str());
            return;
        }
        if self.asks.is_some_and(|of| of == version(cx)) {
            self.ask_empty(ui, cx, words);
            return;
        }
        let look = Look::of(ui);
        let (count, stopped, there) = self.plan.last().map_or((0, false, 0), |p| (p.files.len(), p.count() > 0, p.there));
        let n = count.to_string();
        let button = match count {
            1 if !stopped => words.write_one.as_str().to_string(),
            _ if stopped => words.write_rest.fill(&[("n", n.as_str())]),
            _ => words.write.fill(&[("n", n.as_str())]),
        };
        let (mut write, mut choose) = (false, false);
        parts::beside(ui, "write", |ui| {
            write = parts::main_button(ui, &button, fresh && count > 0).clicked();
            choose = kit::button(ui, words.choose.as_str(), false, true).clicked();
        });
        ui.add_space(gap::S);
        let steps = steps(self.formats, varies(cx));
        if steps.is_empty() {
            parts::note(ui, words.nothing.as_str());
        } else if let Some(why) = self.plan.failure() {
            parts::told(ui, "check", why, font(size::SMALL), look.bad);
        } else {
            // The line is empty once the font is checked, so nothing below it moves.
            parts::note(ui, if fresh { " " } else { words.checking.as_str() });
        }
        match &self.folder {
            Some(folder) => parts::note(ui, words.into.fill(&[("folder", &*folder.to_string_lossy())]).as_str()),
            None => parts::note(ui, words.no_folder.as_str()),
        }
        if there > 0 {
            parts::note(ui, words.there.fill(&[("n", there.to_string().as_str())]).as_str());
        }
        if write {
            self.write(ui, cx);
        } else if choose {
            self.pick(ui, cx, false);
        }
    }

    /// What becomes of the letters without a drawing, in place of the button that writes.
    fn ask_empty(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let empty = self.plan.last().map(|plan| plan.empty.clone()).unwrap_or_default();
        parts::lines(ui, &words.empty.fill(&[("n", empty.len().to_string().as_str())]), bold(size::TEXT), Look::of(ui).text);
        ui.add_space(gap::S);
        let chip =
            |name: &Arc<str>| Chip { name: Arc::clone(name), under: cx.view.doc.show(name), loose: true, tip: name.to_string(), ..Chip::default() };
        let chips: Vec<Chip> = empty.iter().take(LETTERS).map(chip).collect();
        let picked = kit::chips(ui, "release.empty", &cx.view, cx.ink, &chips, 24.0, |_| ());
        and_more(ui, empty.len(), LETTERS, words);
        let in_code = self.plan.last().map(|plan| plan.in_code.clone()).unwrap_or_default();
        if !in_code.is_empty() {
            let mut letters: Vec<String> = in_code.iter().take(NAMED).map(|name| cx.view.doc.show(name)).collect();
            if in_code.len() > NAMED {
                letters.push(words.more.fill(&[("n", (in_code.len() - NAMED).to_string().as_str())]));
            }
            ui.add_space(gap::S);
            parts::note(ui, words.in_code.fill(&[("letters", letters.join(", ").as_str())]).as_str());
        }
        ui.add_space(gap::S);
        let (mut leave_out, mut anyway, mut cancel) = (false, false, false);
        parts::beside(ui, "empty", |ui| {
            if in_code.is_empty() {
                leave_out = parts::main_button(ui, words.leave_out.as_str(), true).clicked();
            } else if in_code.len() < empty.len() {
                leave_out = parts::main_button(ui, words.leave_others.as_str(), true).clicked();
            }
            anyway = kit::button(ui, words.write_anyway.as_str(), false, true).clicked();
            cancel = kit::button(ui, words.cancel.as_str(), false, true).clicked();
        });
        if leave_out || anyway || cancel {
            self.asks = None;
        }
        if leave_out || anyway {
            self.decided = Some((version(cx), leave_out));
            self.write(ui, cx);
        } else if let Some(name) = picked {
            cx.open_in_edit(Seen::letter(&name));
        }
    }

    /// What came of the last test copies. The files that were written before stay listed below it.
    fn test_came(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(last) = self.tested.as_ref().filter(|l| l.of.0 == cx.view.doc.id) else { return };
        let out = &last.outcome;
        if out.stopped && out.installed.is_empty() {
            return;
        }
        let head = match out.installed.is_empty() {
            true => words.not_installed.as_str().to_string(),
            false => words.installed.fill(&[("font", cx.view.doc.font.family_name.as_str())]),
        };
        parts::told_head(ui, "test", &head);
        for (nth, error) in out.errors.iter().take(MESSAGES).enumerate() {
            parts::told(ui, ("test", nth), error, font(size::TEXT), Look::of(ui).bad);
            ui.add_space(gap::XS);
        }
        left_out(ui, out, words);
        warned(ui, out, words);
        show_folder(ui, cx, out.installed.first(), "test", words);
    }

    /// What came of the last run.
    fn came(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(last) = self.last.as_ref().filter(|l| l.of.0 == cx.view.doc.id) else { return };
        let look = Look::of(ui);
        let out = &last.outcome;
        parts::told_head(ui, "files", if out.files.is_empty() { words.written_none.as_str() } else { words.written.as_str() });
        for (nth, error) in out.errors.iter().take(MESSAGES).enumerate() {
            parts::told(ui, ("files", nth), error, font(size::TEXT), look.bad);
            ui.add_space(gap::XS);
        }
        if out.stopped {
            parts::note(ui, words.stopped.as_str());
        }
        if last.of != version(cx) {
            parts::note(ui, words.changed.as_str());
        }
        for file in out.files.iter().take(SHOWN) {
            parts::line(ui, &file.name, &weight(file.bytes));
        }
        and_more(ui, out.files.len(), SHOWN, words);
        left_out(ui, out, words);
        show_folder(ui, cx, out.files.first().map(|file| &file.path), "files", words);
        if !out.warnings.is_empty() {
            parts::head(ui, words.to_look.as_str());
            warned(ui, out, words);
        }
    }

    /// What stops files from being written, and the ways out of it. `fresh`: that is known of the font as it is now.
    fn stops(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        let Some(plan) = self.plan.last().filter(|p| !p.blockers.is_empty()) else { return };
        parts::head(ui, words.stops.as_str());
        let letters = plan.letters();
        if !letters.is_empty() {
            parts::note(ui, words.blend.as_str());
            ui.add_space(gap::S);
            let chips: Vec<Chip> = letters
                .iter()
                .take(LETTERS)
                .map(|name| Chip { name: Arc::clone(name), under: cx.view.doc.show(name), loose: true, tip: name.to_string(), ..Chip::default() })
                .collect();
            if let Some(name) = kit::chips(ui, "release.stops", &cx.view, cx.ink, &chips, 40.0, |_| ()) {
                cx.open_in_edit(Seen::letter(&name));
            }
            and_more(ui, letters.len(), LETTERS, words);
            ui.add_space(gap::S);
            let doc = Rc::clone(&cx.view.doc);
            let repaired = plan.repaired.clone();
            let left: Vec<Arc<str>> =
                letters.into_iter().filter(|name| !repaired.matchable.contains(name) && !repaired.opposite.contains(name)).collect();
            let known = self.by_hand.take().filter(|known| Arc::ptr_eq(&known.font, &doc.font) && known.of == left);
            let known = known.unwrap_or_else(|| {
                let told = by_hand(cx, &left, &Env::of(ui).words::<WeightsWords>());
                ByHand { font: Arc::clone(&doc.font), of: left, told }
            });
            for (name, why) in known.told.iter().take(MESSAGES) {
                let text = words.why.fill(&[("letter", doc.show(name).as_str()), ("why", why.as_str())]);
                if kit::row(ui, None, &text, "", false).clicked() {
                    cx.go(weights::DEF.id, json!({ "glyph": &**name, "view": "letter" }));
                }
            }
            and_more(ui, known.told.len(), MESSAGES, words);
            if !repaired.is_empty() {
                ui.add_space(gap::S);
                blending::button(ui, cx, &repaired, false, fresh);
                ui.add_space(gap::XS);
                parts::note(ui, words.fix_note.as_str());
            }
            self.by_hand = Some(known);
        }
        ui.add_space(gap::S);
        if kit::button(ui, words.checks.as_str(), false, true).clicked() {
            cx.go(super::DEF.id, json!({ "page": "checks" }));
        }
        let messages = plan.messages();
        for message in messages.iter().take(MESSAGES) {
            ui.add_space(gap::XS);
            parts::lines(ui, message, font(size::TEXT), Look::of(ui).bad);
        }
        and_more(ui, messages.len(), MESSAGES, words);
    }

    /// Every style with its check and the names of its files, and the files of all weights.
    fn names(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(plan) = self.plan.last() else { return };
        let doc = std::rc::Rc::clone(&cx.view.doc);
        let styles = || doc.font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none());
        if plan.files.is_empty() && styles().next().is_none() {
            return;
        }
        parts::head(ui, words.list.as_str());
        parts::note(ui, words.list_note.as_str());
        ui.add_space(gap::XS);
        let look = Look::of(ui);
        for (index, style) in styles().take(SHOWN) {
            let rect = ui.allocate_space(egui::vec2(ui.available_width(), size::row(28.0))).1;
            if !ui.is_rect_visible(rect) {
                continue;
            }
            kit::part(ui, rect, ("style", index), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                exports_check(ui, cx, index);
            });
            let x = rect.left() + size::icon_button() + gap::S;
            let wide = (rect.width() * 0.3).min(200.0);
            kit::lay_line(
                ui,
                egui::pos2(x, rect.center().y),
                &style.name,
                font(size::TEXT),
                if style.exports { look.text } else { look.quiet },
                wide,
            );
            let files = plan.of.iter().filter(|(of, _)| style.exports && *of == style.name).map(|(_, file)| file.as_str());
            let files = files.collect::<Vec<_>>().join("   ");
            let from = x + wide + gap::S;
            kit::lay_line(ui, egui::pos2(from, rect.center().y), &files, font(size::SMALL), look.quiet, rect.right() - from);
        }
        and_more(ui, styles().count(), SHOWN, words);
        // What belongs to no style of the list: the files of all weights.
        let rest: Vec<&str> = plan.of.iter().filter(|(of, _)| styles().all(|(_, s)| s.name != *of)).map(|(_, file)| file.as_str()).collect();
        for pair in rest.get(..rest.len().min(SHOWN)).unwrap_or_default().chunks(2) {
            let rect = ui.allocate_space(egui::vec2(ui.available_width(), 22.0)).1;
            for (nth, name) in pair.iter().enumerate() {
                let x = rect.left() + nth as f32 * rect.width() / 2.0;
                kit::lay_line(ui, egui::pos2(x, rect.center().y), name, font(size::TEXT), look.text, rect.width() / 2.0 - gap::S);
            }
        }
        and_more(ui, rest.len(), SHOWN, words);
        if !plan.left_out.is_empty() {
            parts::note(ui, words.left_out.fill(&[("styles", plan.left_out.join(", ").as_str())]).as_str());
        }
    }

    /// The formats, trying the font elsewhere, and the way to today's dialog.
    pub fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FilesWords>();
        let vary = varies(cx);
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M + 2.0);
            parts::lines(ui, words.formats.as_str(), bold(size::TEXT), Look::of(ui).text);
            ui.add_space(gap::XS);
            for (id, on) in self.formats.all() {
                let name = match id {
                    "computers" => &words.computers,
                    "print" => &words.print,
                    "web" => &words.web,
                    "whole" if vary => &words.whole,
                    "webWhole" if vary => &words.web_whole,
                    _ => continue,
                };
                if kit::switch(ui, name.as_str(), *on) {
                    *on = !*on;
                }
            }
            ui.add_space(gap::S);
            if kit::button(ui, words.settings.as_str(), true, true).clicked() {
                cx.fire(CommandRef::new("file.export"));
            }
            if FOLDERS {
                ui.add_space(gap::XL);
                parts::lines(ui, words.try_it.as_str(), bold(size::TEXT), Look::of(ui).text);
                ui.add_space(gap::XS);
                parts::note(ui, words.try_note.as_str());
                ui.add_space(gap::S);
                if kit::button(ui, words.install.as_str(), true, self.running.is_none()).clicked() {
                    let of = version(cx);
                    self.running = Running::start(cx, "release test", install).map(|running| Writing { running, of, test: true });
                }
                ui.add_space(gap::S);
                if kit::button(ui, words.remove.as_str(), true, true).clicked() {
                    cx.ask(REMOVED, "file.removeTestInstalls", json!({}));
                }
            }
        });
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
        let mut formats = self.formats;
        let formats: Map<String, Value> = formats.all().into_iter().map(|(id, on)| (id.to_string(), Value::Bool(*on))).collect();
        json!({ "formats": formats, "folders": self.folders })
    }

    pub fn restore(&mut self, state: &Value) {
        for (id, on) in self.formats.all() {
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

/// What is wrong with each of `letters`, which no order and no first point makes match.
fn by_hand(cx: &mut PlaceCx<'_>, letters: &[Arc<str>], words: &WeightsWords) -> Vec<(Arc<str>, String)> {
    let doc = Rc::clone(&cx.view.doc);
    let mut out = Vec::new();
    for name in letters.iter().take(LETTERS) {
        let Some(glyph) = doc.font.glyph(name) else { continue };
        let faults = faults::of_one(cx, glyph);
        let worst = faults.iter().find(|f| f.begins_again() || matches!(f.what, What::Anchors(_))).or_else(|| faults.first());
        if let Some(fault) = worst {
            out.push((Arc::clone(name), tell(words, &doc, fault)));
        }
    }
    out
}

/// The check that says whether the style `index`, by its place among the font's instances, becomes a file. A press
/// changes it. Release, the panel Styles and Font Info show the same one.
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

fn and_more(ui: &mut Ui, count: usize, shown: usize, words: &FilesWords) {
    if count > shown {
        parts::note(ui, words.more.fill(&[("n", (count - shown).to_string().as_str())]).as_str());
    }
}

/// The styles that were not written.
fn left_out(ui: &mut Ui, out: &Outcome, words: &FilesWords) {
    if !out.left_out.is_empty() {
        parts::note(ui, words.left_out.fill(&[("styles", out.left_out.join(", ").as_str())]).as_str());
    }
}

fn warned(ui: &mut Ui, out: &Outcome, words: &FilesWords) {
    for warning in out.warnings.iter().take(MESSAGES) {
        parts::note(ui, warning);
        ui.add_space(gap::XS);
    }
    and_more(ui, out.warnings.len(), MESSAGES, words);
}

/// The button that shows the folder `file` is in, where the system can. `of` tells the buttons of a page apart.
fn show_folder(ui: &mut Ui, cx: &mut PlaceCx<'_>, file: Option<&PathBuf>, of: &str, words: &FilesWords) {
    let Some(file) = file.filter(|_| cx.old_window().opener.can_reveal()) else { return };
    ui.add_space(gap::S);
    let pressed = ui.push_id(("folder", of), |ui| kit::button(ui, words.show.as_str(), false, true).clicked()).inner;
    if pressed && let Err(why) = cx.old_window().opener.reveal(file) {
        cx.say(why);
    }
}

/// How far the files are.
fn progress(ui: &mut Ui, running: &Running<Outcome>, words: &FilesWords) {
    let now = running.desk.progress();
    ui.add_space(gap::L);
    let said = if now.what.is_empty() { words.writing.as_str().to_string() } else { words.writing_what.fill(&[("what", now.what.as_str())]) };
    parts::lines(ui, &said, bold(size::TEXT), Look::of(ui).text);
    ui.add_space(gap::S);
    parts::bar(ui, words.writing.as_str(), now.part());
    ui.add_space(gap::S);
    parts::note(ui, words.go_on.as_str());
    ui.add_space(gap::M);
    if kit::button(ui, words.stop.as_str(), false, !running.desk.stopped()).clicked() {
        running.desk.stop();
    }
}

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

    #[test]
    fn formats_and_folders_are_kept_and_nonsense_is_left_alone() {
        let mut files = Files { file: Some("/a/My.glyphs".into()), ..Files::default() };
        files.formats.print = true;
        files.set_folder("/out".into());
        let mut again = Files::default();
        again.restore(&files.save());
        assert_eq!((again.formats, again.folders.get("/a/My.glyphs").map(String::as_str)), (files.formats, Some("/out")));
        again.restore(&json!({ "formats": { "print": "no" }, "folders": [1, 2] }));
        assert!(again.formats.print && again.folders.is_empty());
    }
}
