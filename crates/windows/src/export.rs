//! 22.2.1 Export: which files are made, where, and what is still wrong.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{Heading, button, button_if, check, number, pick, section, text};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::blocks::{from_to, segments};
use glyphcraft_widgets::code_place::show_code;
use glyphcraft_widgets::page_tabs::page_tabs;
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs, changed_sign, form};

use crate::opened::Opened;
use crate::report::Report;

const PAGES: [&str; 4] = ["Static", "Variable", "Images", "Metrics"];
const STATIC: usize = 0;
const VARIABLE: usize = 1;
const IMAGES: usize = 2;

const FORMATS: [&str; 4] = ["OTF", "TTF", "WOFF2", "WOFF"];
const PICTURES: [(&str, &str); 3] = [("SVG", "svg"), ("PDF", "pdf"), ("PNG", "png")];
const METRICS: [(&str, &str); 2] = [("Text File", "metrics"), ("AFM", "afm")];
/// The problems shown; the rest are counted.
const PROBLEMS: usize = 200;
const PROBLEMS_HIGH: f32 = 140.0;
/// The start of the name of the folder for the fonts of a collection; a folder the engine kept with it is not offered.
const ASIDE: &str = "glyphcraft-collection-";

thread_local! {
    /// The folder each font was last exported into, while the app runs: the engine keeps only those of the fonts.
    static FOLDERS: RefCell<BTreeMap<u64, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// What an export came to.
#[derive(Default)]
struct Outcome {
    /// What the last export wrote; shown instead of the choices.
    report: Option<Report>,
    refused: Option<String>,
    /// The folder chosen in the file window.
    folder: Option<String>,
    /// A test install that was looked at.
    install: Option<Install>,
}

#[derive(Clone)]
struct Install {
    runs: Vec<Run>,
    /// The fonts of the family installed from elsewhere, and the version of the first.
    elsewhere: Vec<String>,
    version: Option<String>,
}

/// A version of a font as it is written: `1.004`.
fn version(major: u16, minor: u16) -> String {
    format!("{major}.{minor:03}")
}

/// The version of the installed font at `path`; `None` when it can't be read.
fn version_of(session: &Session, path: &str) -> Option<String> {
    let mut copy = Session::from(session.without_documents());
    copy.execute("file.open", &json!({ "path": path })).ok()?;
    let font = &copy.documents().first()?.font;
    Some(version(font.version_major, font.version_minor))
}

pub struct Export {
    /// The font the fields were filled for.
    of: Option<u64>,
    page: usize,
    /// The instances not to be written.
    left_out: BTreeSet<String>,
    /// OTF, TTF, WOFF2, WOFF of the static fonts.
    formats: [bool; 4],
    remove_overlap: bool,
    autohint: bool,
    web_page: bool,
    name_list: bool,
    /// One file for all instances of a format.
    collection: bool,
    /// TrueType curves in the variable font, else PostScript.
    truetype: bool,
    /// TTF, WOFF2, WOFF of the variable font.
    variable: [bool; 3],
    selected_only: bool,
    picture: usize,
    pixels: f64,
    metrics: usize,
    folder: String,
    /// The glyphs left out after "Export Without It".
    without: BTreeSet<String>,
    kept: Asked,
    instances: Asked,
    settings: Asked,
    changed: ChangedGlyphs,
    checked: Beside<Value>,
    filled: bool,
    outcome: Rc<RefCell<Outcome>>,
    opened: Opened,
}

impl Default for Export {
    fn default() -> Export {
        Export {
            of: None,
            page: STATIC,
            left_out: BTreeSet::new(),
            formats: [true, false, false, false],
            remove_overlap: true,
            autohint: true,
            web_page: false,
            name_list: false,
            collection: false,
            truetype: true,
            variable: [true, false, false],
            selected_only: false,
            picture: 0,
            pixels: 256.0,
            metrics: 0,
            folder: String::new(),
            without: BTreeSet::new(),
            kept: Asked::default(),
            instances: Asked::default(),
            settings: Asked::default(),
            changed: ChangedGlyphs::default(),
            checked: Beside::default(),
            filled: false,
            outcome: Rc::default(),
            opened: Opened::default(),
        }
    }
}

/// One run of an export command.
type Run = (&'static str, Value);

fn containers(plain: bool, woff2: bool, woff: bool) -> Vec<&'static str> {
    [(plain, "plain"), (woff2, "woff2"), (woff, "woff")].into_iter().filter_map(|(on, name)| on.then_some(name)).collect()
}

impl Export {
    /// Takes what the last export of this font was made with.
    fn fill(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if self.filled {
            return;
        }
        let Some(kept) = self.kept.get(ui, cx, "file.exportSettings", &json!({})) else { return };
        self.filled = true;
        if let Some(otf) = kept.get("otf").filter(|otf| otf.is_object()) {
            let has = |name: &str| otf.get("containers").and_then(Value::as_array).is_some_and(|all| all.iter().any(|one| one == name));
            let cff = otf.get("outlines").and_then(Value::as_str) != Some("truetype");
            self.formats = [cff && has("plain"), !cff && has("plain"), has("woff2"), has("woff")];
            self.remove_overlap = otf.get("removeOverlap").and_then(Value::as_bool).unwrap_or(true);
            self.autohint = otf.get("autohint").and_then(Value::as_bool).unwrap_or(true);
        }
        let destination = |tab: &str| kept.get(tab)?.get("destination")?.as_str().filter(|folder| !folder.is_empty() && !folder.contains(ASIDE));
        if let Some(folder) = destination("otf").or_else(|| destination("variable")) {
            self.folder = folder.to_owned();
        }
        if let Some(folder) = self.of.and_then(|font| FOLDERS.with_borrow(|all| all.get(&font).cloned())) {
            self.folder = folder;
        }
        if self.folder.is_empty() {
            let own = cx.doc().and_then(|doc| doc.path.as_deref()).and_then(|path| path.parent());
            self.folder = own.map(|folder| folder.display().to_string()).unwrap_or_default();
        }
    }

    /// The names of the instances of this kind that are active.
    fn names(&self, ui: &Ui, cx: &Cx<'_>) -> Vec<String> {
        let Some(answer) = self.instances.get(ui, cx, "font.instance.list", &json!({"type": "static", "activeOnly": true})) else {
            return Vec::new();
        };
        let all = answer.get("instances").and_then(Value::as_array);
        all.into_iter().flatten().filter_map(|one| one.get("name")?.as_str().map(str::to_owned)).collect()
    }

    /// The commands of the static fonts: one for each kind of curves, the web files with TrueType if that is made.
    fn static_runs(&self, names: &[String]) -> Vec<Run> {
        let [otf, ttf, woff2, woff] = self.formats;
        let web = woff2 || woff;
        let web_with = if ttf || !otf { "truetype" } else { "cff" };
        let mut runs = Vec::new();
        for (on, outlines) in [(otf, "cff"), (ttf, "truetype")] {
            let webbed = web && outlines == web_with;
            if !on && !webbed {
                continue;
            }
            let mut params = json!({
                "outlines": outlines,
                "containers": containers(on, webbed && woff2, webbed && woff),
                "removeOverlap": self.remove_overlap,
                "autohint": self.autohint,
            });
            let ticked: Vec<&String> = names.iter().filter(|name| !self.left_out.contains(*name)).collect();
            if ticked.len() < names.len() {
                set(&mut params, "instances", json!(ticked));
            }
            if !self.without.is_empty() {
                set(&mut params, "removeGlyphs", json!(self.without));
            }
            runs.push(("file.exportStatic", params));
        }
        runs
    }

    fn variable_runs(&self) -> Vec<Run> {
        let [ttf, woff2, woff] = self.variable;
        if !(ttf || woff2 || woff) {
            return Vec::new();
        }
        let mut params = json!({
            "outlines": if self.truetype { "truetype" } else { "cff2" },
            "containers": containers(ttf, woff2, woff),
        });
        if !self.without.is_empty() {
            set(&mut params, "removeGlyphs", json!(self.without));
        }
        vec![("file.exportVariable", params)]
    }

    /// What Export runs; empty while something is missing.
    fn runs(&self, cx: &Cx<'_>, names: &[String]) -> Vec<Run> {
        if self.folder.trim().is_empty() {
            return Vec::new();
        }
        let folder = self.folder.trim();
        match self.page {
            STATIC if !names.is_empty() && names.iter().all(|name| self.left_out.contains(name)) => Vec::new(),
            STATIC => with_folder(self.static_runs(names), "destination", folder),
            VARIABLE => with_folder(self.variable_runs(), "destination", folder),
            IMAGES => {
                let mut params = json!({"format": PICTURES.get(self.picture).map_or("svg", |one| one.1), "pixelsPerEm": self.pixels});
                if self.selected_only {
                    let selected = selected(cx);
                    if selected.is_empty() {
                        return Vec::new();
                    }
                    set(&mut params, "glyphs", json!(selected));
                }
                with_folder(vec![("glyph.exportArtwork", params)], "directory", folder)
            }
            _ => {
                let mut params = json!({"format": METRICS.get(self.metrics).map_or("metrics", |one| one.1)});
                if let Some(master) = cx.master() {
                    set(&mut params, "master", json!(master));
                }
                with_folder(vec![("file.exportMetrics", params)], "destination", folder)
            }
        }
    }

    /// Runs the export once the window is drawn.
    fn start(&self, cx: &Cx<'_>, runs: Vec<Run>, install: bool) {
        if let Some(font) = self.of
            && !install
        {
            FOLDERS.with_borrow_mut(|all| all.insert(font, self.folder.trim().to_owned()));
        }
        let outcome = Rc::clone(&self.outcome);
        let after = After {
            web_page: !install && self.web_page && self.page <= VARIABLE,
            name_list: !install && self.name_list && self.page == STATIC,
            install,
            collection: cfg!(not(target_arch = "wasm32")) && !install && self.page == STATIC && self.collection && self.collects(cx),
            folder: self.folder.trim().to_owned(),
            family: cx.font().map(|font| font.family_name.clone()).unwrap_or_default(),
        };
        cx.work_then(
            move |session, _, _| {
                let result = export(session, runs, &after);
                (result, after)
            },
            move |cx, (result, after)| match result {
                Ok(report) if after.install => cx.say(report.words),
                Ok(report) => outcome.borrow_mut().report = Some(report),
                Err(words) => outcome.borrow_mut().refused = Some(words),
            },
        );
    }

    /// Whether a collection can be made: several instances, and only plain font files.
    fn collects(&self, cx: &Cx<'_>) -> bool {
        let [_, _, woff2, woff] = self.formats;
        !woff2 && !woff && cx.font().is_some_and(|font| font.instances.len() > 1)
    }

    /// Asks the engine whether the family is installed from elsewhere; the answer is read in the next frame.
    fn look_before_install(&self, cx: &Cx<'_>, runs: Vec<Run>) {
        let Some((_, params)) = runs.first() else { return };
        let mut params = params.clone();
        set(&mut params, "testInstall", json!(true));
        let asked = json!({ "tab": "otf", "params": params });
        let outcome = Rc::clone(&self.outcome);
        cx.work(move |session, _, _| {
            // A check that fails finds nothing: the install then says what is wrong.
            let found = session.query("file.exportCheck", &asked).ok();
            let paths = found.as_ref().and_then(|found| found.get("installedElsewhere")?.as_array());
            let elsewhere: Vec<String> = paths.into_iter().flatten().filter_map(|path| path.as_str().map(str::to_owned)).collect();
            let version = elsewhere.first().and_then(|path| version_of(session, path));
            outcome.borrow_mut().install = Some(Install { runs, elsewhere, version });
            None
        });
    }

    /// Installs, or first asks when another font of the family is installed: that one stays as it is.
    fn installed_elsewhere(&self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(Install { runs, elsewhere, version: installed }) = self.outcome.borrow().install.clone() else { return };
        let mut answer = elsewhere.is_empty().then_some(true);
        if let Some(first) = elsewhere.first()
            && let Some(font) = cx.font()
        {
            let buttons = vec![Button::new("Install Anyway", Role::Aside), Button::action("Cancel")];
            let title = format!("{} is already installed", font.family_name);
            let from = installed.unwrap_or_else(|| "?".to_owned());
            let to = format!("{} Test", version(font.version_major, font.version_minor));
            let more = elsewhere.len().saturating_sub(1);
            let told = if more > 0 { format!("{first} +{more}") } else { first.clone() };
            match cx.dialog(ui, &Dialog::question("testInstalled", title, QUESTION, buttons), |ui| from_to(ui, &from, &to, &told)) {
                Given::Button(at) => answer = Some(at == 0),
                Given::Closed => answer = Some(false),
                Given::Nothing => {}
            }
        }
        if let Some(install) = answer {
            self.outcome.borrow_mut().install = None;
            if install {
                self.start(cx, runs, true);
            }
        }
    }

    fn static_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, names: &[String]) {
        // Counted here: the list of instances holds the set while the options are drawn.
        let several = names.iter().filter(|name| !self.left_out.contains(*name)).count() > 1;
        columns(
            ui,
            |ui| {
                let family = cx.font().map(|font| font.family_name.clone()).unwrap_or_default();
                ScrollArea::vertical().id_salt("instances").auto_shrink(false).show(ui, |ui| {
                    Heading::new("Instances").count(names.len()).show(ui, |ui| {
                        if names.is_empty() {
                            quiet(ui, "No instances: one file of the first master.");
                        }
                        for (at, name) in names.iter().enumerate() {
                            let on = !self.left_out.contains(name);
                            ui.push_id(at, |ui| {
                                if let Some(on) = check(ui, &format!("{family} {name}"), on) {
                                    if on {
                                        self.left_out.remove(name);
                                    } else {
                                        self.left_out.insert(name.clone());
                                    }
                                }
                            });
                        }
                    });
                });
            },
            |ui| {
                section(ui, "Formats", |ui| {
                    ui.horizontal(|ui| ticks(ui, &FORMATS, &mut self.formats));
                });
                section(ui, "Options", |ui| {
                    switch(ui, "Remove Overlap", &mut self.remove_overlap);
                    switch(ui, "Autohint", &mut self.autohint);
                    switch(ui, "Web Page", &mut self.web_page);
                    switch(ui, "List of Names and Codes", &mut self.name_list);
                    if several && !self.formats[2] && !self.formats[3] {
                        switch(ui, "Font Collection", &mut self.collection);
                    }
                });
            },
        );
    }

    fn variable_page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let settings = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({}));
        columns(
            ui,
            |ui| {
                let all = settings.as_ref().and_then(|answer| answer.get("settings")?.as_array());
                let stems: Vec<&str> = all.into_iter().flatten().filter_map(|one| one.get("stem")?.as_str()).collect();
                Heading::new("Files").count(stems.len()).show(ui, |ui| {
                    for stem in &stems {
                        ui.label(*stem);
                    }
                });
            },
            |ui| {
                section(ui, "Curves", |ui| {
                    if let Some(at) = segments(ui, "Curves", usize::from(!self.truetype), &["TrueType", "PostScript"], 220.0) {
                        self.truetype = at == 0;
                    }
                });
                section(ui, "Formats", |ui| {
                    ui.horizontal(|ui| ticks(ui, &["TTF", "WOFF2", "WOFF"], &mut self.variable));
                });
                section(ui, "Options", |ui| switch(ui, "Web Page", &mut self.web_page));
            },
        );
    }

    fn images_page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let count = selected(cx).len();
        form::row(ui, "Glyphs", |ui| {
            if let Some(at) = segments(ui, "Glyphs", usize::from(self.selected_only), &["All", "Selected"], 200.0) {
                self.selected_only = at == 1;
            }
            if self.selected_only {
                ui.label(egui::RichText::new(format!("{count} selected")).color(Look::of(ui).quiet));
            }
        });
        form::row(ui, "Format", |ui| {
            let names: Vec<&str> = PICTURES.iter().map(|one| one.0).collect();
            if let Some(at) = segments(ui, "Format", self.picture, &names, 200.0) {
                self.picture = at;
            }
        });
        if self.picture == 2 {
            form::row(ui, "Pixels per Em", |ui| {
                if let Some(pixels) = number(ui, "Pixels per Em", Some(self.pixels), true, 80.0) {
                    self.pixels = pixels.round().clamp(1.0, 16384.0);
                }
            });
        }
    }

    fn metrics_page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        form::row(ui, "Master", |ui| {
            let names: Vec<String> = font.masters.iter().map(|master| master.name.clone()).collect();
            let now = font.masters.iter().position(|master| cx.master() == Some(master.id.as_str())).unwrap_or(0);
            if let Some(id) = pick(ui, "Master", now, &names, 200.0).and_then(|at| font.masters.get(at)).map(|master| master.id.clone()) {
                cx.desk(move |desk, stand| desk.show_master(stand, &id));
            }
        });
        form::row(ui, "Format", |ui| {
            let names: Vec<String> = METRICS.iter().map(|one| one.0.to_owned()).collect();
            if let Some(at) = pick(ui, "Metrics format", self.metrics, &names, 200.0) {
                self.metrics = at;
            }
        });
    }

    /// What is wrong with the font for this export, and whether that stops it.
    fn problems(&mut self, ui: &mut Ui, cx: &Cx<'_>, names: &[String]) -> bool {
        let runs = match self.page {
            STATIC => self.static_runs(names),
            VARIABLE => self.variable_runs(),
            _ => return false,
        };
        let Some((command, params)) = runs.into_iter().next() else { return false };
        let tab = if command == "file.exportStatic" { "otf" } else { "variable" };
        let asked = json!({"tab": tab, "params": params});
        let about = asked.to_string();
        let answer = self.checked.get(ui, cx, &about, move |session| session.query("file.exportCheck", &asked).map_err(|e| plain(&e)));
        let old = self.changed.words(ui, cx);
        let Some(answer) = answer else {
            quiet(ui, "Checking…");
            return false;
        };
        let (errors, warnings): (Vec<Value>, Vec<String>) = match answer.as_ref() {
            Ok(found) => (
                found.get("errors").and_then(Value::as_array).cloned().unwrap_or_default(),
                found.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(|one| one.as_str().map(str::to_owned)).collect(),
            ),
            Err(words) => (vec![json!({ "message": words })], Vec::new()),
        };
        let stops = !errors.is_empty();
        if !stops && warnings.is_empty() && old.is_none() {
            return false;
        }
        let count = errors.len() + warnings.len() + usize::from(old.is_some());
        ScrollArea::vertical().id_salt("problems").max_height(PROBLEMS_HIGH).auto_shrink([false, true]).show(ui, |ui| {
            Heading::new("Problems").count(count).show(ui, |ui| {
                for (at, error) in errors.iter().take(PROBLEMS).enumerate() {
                    self.problem(ui, cx, at, error);
                }
                if let Some(old) = &old {
                    ui.horizontal(|ui| {
                        changed_sign(ui, old);
                        ui.label("The features are older than the glyphs.");
                        if button(ui, "Update") {
                            cx.run("font.features.update", json!({}));
                        }
                    });
                }
                for warning in warnings.iter().take(PROBLEMS) {
                    line(ui, warning, false, false);
                }
                let more = errors.len().saturating_sub(PROBLEMS) + warnings.len().saturating_sub(PROBLEMS);
                if more > 0 {
                    quiet(ui, &format!("{more} more"));
                }
            });
        });
        stops
    }

    fn problem(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, error: &Value) {
        let message = error.get("message").and_then(Value::as_str).unwrap_or_default();
        let first_of_several = || error.get("glyphs")?.as_array()?.first()?.as_str();
        let glyph = error.get("glyph").and_then(Value::as_str).or_else(first_of_several);
        let code = error.get("entry").is_some_and(|entry| !entry.is_null());
        let clicked = line(ui, message, true, glyph.is_some() || code);
        if error.get("kind").and_then(Value::as_str) == Some("incompatible")
            && let Some(glyph) = glyph
        {
            ui.push_id(at, |ui| {
                if button(ui, "Export Without It") {
                    self.without.insert(glyph.to_owned());
                }
            });
        }
        if clicked {
            if let Some(glyph) = glyph {
                self.opened.glyph(cx, glyph);
            } else if code {
                show_code(ui, cx, error);
            }
        }
    }
}

/// What happens besides the fonts.
struct After {
    web_page: bool,
    name_list: bool,
    install: bool,
    collection: bool,
    folder: String,
    family: String,
}

/// Runs the commands and says what was written.
fn export(session: &mut Session, runs: Vec<Run>, after: &After) -> Result<Report, String> {
    let mut report = Report::to(after.folder.clone());
    let mut files: Vec<String> = Vec::new();
    let mut written = 0_usize;
    let mut installed = 0_usize;
    let mut skipped = 0_usize;
    // The single fonts of a collection are written aside and removed again.
    let aside = after.collection.then(aside);
    for (command, mut params) in runs {
        if let Some(aside) = &aside {
            set(&mut params, "destination", json!(aside));
        }
        if after.install {
            set(&mut params, "testInstall", json!(true));
            if let Some(map) = params.as_object_mut() {
                map.remove("destination");
            }
        }
        let reply = match session.execute(command, &params) {
            Ok(reply) => reply,
            Err(e) => {
                if let Some(aside) = &aside {
                    let _ = std::fs::remove_dir_all(aside);
                }
                return Err(plain(&e));
            }
        };
        installed += reply.get("installed").and_then(Value::as_array).map_or(0, Vec::len);
        skipped += reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len);
        let mut paths = Vec::new();
        collect_paths(&reply, 0, &mut paths);
        written += paths.len();
        report.add(&reply, &paths);
        files.extend(paths);
    }
    if after.install {
        report.words = format!("{installed} test font{} installed", s(installed));
        return Ok(report);
    }
    if let Some(aside) = aside {
        let packed = pack(session, &files, after);
        let _ = std::fs::remove_dir_all(aside);
        files = packed?;
        written = files.len();
        report.packed();
        files.iter().for_each(|path| report.file(path));
    }
    if after.web_page && !after.collection {
        let fonts: Vec<&String> = files.iter().filter(|path| [".ttf", ".otf", ".woff", ".woff2"].iter().any(|end| path.ends_with(end))).collect();
        let page = session
            .execute("file.exportWebPage", &json!({ "files": fonts }))
            .map_err(|e| format!("The fonts are written; the web page is not: {}", plain(&e)))?;
        let mut paths = Vec::new();
        collect_paths(&page, 0, &mut paths);
        paths.iter().for_each(|path| report.file(path));
        written += 1;
    }
    if after.name_list {
        let path = PathBuf::from(&after.folder).join(format!("{}.nam", file_stem(&after.family)));
        session
            .execute("font.exportNamelist", &json!({ "path": &path }))
            .map_err(|e| format!("The fonts are written; the list of names is not: {}", plain(&e)))?;
        report.file(&path.to_string_lossy());
        written += 1;
    }
    let left = if skipped > 0 { format!(", {skipped} left out") } else { String::new() };
    report.words = format!("{written} file{} written to {}{left}", s(written), after.folder);
    Ok(report)
}

/// A folder of its own for files that are not kept.
fn aside() -> PathBuf {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let at = MADE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{ASIDE}{}-{at}", std::process::id()))
}

/// One collection for the TrueType fonts of `files`, one for the PostScript fonts.
fn pack(session: &mut Session, files: &[String], after: &After) -> Result<Vec<String>, String> {
    let mut packed = Vec::new();
    for (end, collection) in [(".ttf", "ttc"), (".otf", "otc")] {
        let fonts: Vec<&String> = files.iter().filter(|path| path.ends_with(end)).collect();
        if fonts.is_empty() {
            continue;
        }
        let output = PathBuf::from(&after.folder).join(format!("{}.{collection}", file_stem(&after.family)));
        session.execute("collection.pack", &json!({ "fonts": fonts, "output": output })).map_err(|e| plain(&e))?;
        packed.push(output.display().to_string());
    }
    Ok(packed)
}

fn file_stem(family: &str) -> String {
    family.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn s(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Every file a reply names.
fn collect_paths(value: &Value, depth: usize, paths: &mut Vec<String>) {
    if depth > 6 {
        return;
    }
    match value {
        Value::Object(map) => {
            if let Some(path) = map.get("path").and_then(Value::as_str) {
                paths.push(path.to_owned());
            }
            for (key, inner) in map {
                if key == "files"
                    && let Some(all) = inner.as_array()
                {
                    paths.extend(all.iter().filter_map(|one| one.as_str().map(str::to_owned)));
                }
                collect_paths(inner, depth + 1, paths);
            }
        }
        Value::Array(all) => all.iter().for_each(|inner| collect_paths(inner, depth + 1, paths)),
        _ => {}
    }
}

fn set(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}

fn with_folder(runs: Vec<Run>, key: &str, folder: &str) -> Vec<Run> {
    runs.into_iter()
        .map(|(command, mut params)| {
            set(&mut params, key, json!(folder));
            (command, params)
        })
        .collect()
}

fn selected(cx: &Cx<'_>) -> Vec<String> {
    match cx.tab() {
        Some(tab) => tab.open_letter().map(str::to_owned).into_iter().collect(),
        None => cx.stand.picked.iter().cloned().collect(),
    }
}

/// A list at the left, the choices at the right.
fn columns(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let height = ui.available_height().max(0.0);
    let width = ui.available_width();
    let first = (width * 0.42).floor();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(first, height), Layout::top_down(Align::Min), |ui| {
            ui.set_width(first);
            left(ui);
        });
        let (rule, _) = ui.allocate_exact_size(vec2(gap::L, height), Sense::hover());
        ui.painter().vline(rule.center().x, rule.y_range(), Look::of(ui).rule());
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), right);
    });
}

pub(crate) fn quiet(ui: &mut Ui, words: &str) {
    ui.label(egui::RichText::new(words).size(size::WORDS).color(Look::of(ui).quiet));
}

fn switch(ui: &mut Ui, label: &str, on: &mut bool) {
    if let Some(now) = check(ui, label, *on) {
        *on = now;
    }
}

fn ticks(ui: &mut Ui, names: &[&str], on: &mut [bool]) {
    for (name, on) in names.iter().zip(on) {
        switch(ui, name, on);
        ui.add_space(gap::M);
    }
}

/// A sentence of the engine as it stands in the list: a capital first, without the marks around names.
fn sentence(message: &str) -> String {
    let plain = message.replace('`', "");
    let mut letters = plain.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// A problem: the triangle, then all of its text. `true` when a row that leads somewhere was clicked.
pub(crate) fn line(ui: &mut Ui, message: &str, error: bool, leads: bool) -> bool {
    let look = Look::of(ui);
    let indent = size::ICON + gap::S;
    let room = (ui.available_width() - indent).max(80.0);
    let text = sentence(message);
    let galley = ui.fonts_mut(|fonts| fonts.layout(text.clone(), egui::FontId::proportional(size::WORDS), look.text, room));
    let height = (galley.size().y + gap::XS * 2.0).max(size::CONTROL);
    let sense = if leads { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
    if leads && response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    let top = rect.top() + (height - galley.size().y) / 2.0;
    let sign = egui::pos2(rect.left() + size::ICON / 2.0, top + size::WORDS * 0.6);
    icons::paint(ui.painter(), sign, "warning", size::ICON, if error { look.bad } else { look.warn });
    ui.painter().galley(egui::pos2(rect.left() + indent, top), galley, look.text);
    leads && response.clicked()
}

impl Part for Export {
    fn closed(&mut self, _cx: &Cx<'_>) {
        self.outcome.borrow_mut().report = None;
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Export { of: Some(doc.id), page: self.page, ..Export::default() };
        }
        self.fill(ui, cx);
        if let Some(folder) = self.outcome.borrow_mut().folder.take() {
            self.folder = folder;
        }
        let shown = self.outcome.borrow_mut().report.as_mut().map(|report| report.show(ui, cx));
        if let Some(done) = shown {
            if done {
                self.outcome.borrow_mut().report = None;
                cx.close("22.2.1");
            }
            return;
        }
        let names = self.names(ui, cx);
        let chosen = page_tabs(ui, &PAGES, self.page);
        if let Some(page) = chosen {
            self.page = page;
            self.outcome.borrow_mut().refused = None;
        }
        ui.add_space(gap::M);
        ui.push_id(doc.id, |ui| {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                let runs = self.runs(cx, &names);
                let ready = !runs.is_empty();
                // Whether the font stops the export is known once the problems are drawn, so the last frame's word counts.
                let stops_id = ui.scope_id().with("stops");
                let stops = ui.data(|data| data.get_temp::<bool>(stops_id)).unwrap_or(false);
                let buttons =
                    [FooterButton::new("Cancel", DialogRole::Cancel), FooterButton::new("Export", DialogRole::Accept).enabled(ready && !stops)];
                let testable = self.page == STATIC && self.formats.iter().take(2).any(|on| *on) && !stops;
                let (foot, pressed) = FooterBar::buttons(buttons).show_footer_leading(ui, |ui, _| {
                    let mut pressed = None;
                    if button_if(ui, "Install for Testing", testable) {
                        pressed = Some(true);
                    }
                    if button(ui, "Remove Test Fonts") {
                        pressed = Some(false);
                    }
                    pressed
                });
                match foot.picked {
                    Some(0) => cx.close("22.2.1"),
                    Some(1) if ready && !stops => self.start(cx, runs, false),
                    _ => {}
                }
                match pressed.flatten() {
                    Some(true) => {
                        // Test fonts are the plain files.
                        let [otf, ttf, ..] = self.formats;
                        let formats = self.formats;
                        self.formats = [otf, ttf, false, false];
                        let runs = self.static_runs(&names);
                        self.formats = formats;
                        self.look_before_install(cx, runs);
                    }
                    Some(false) => cx.run("file.removeTestInstalls", json!({})),
                    None => {}
                }
                ui.add_space(gap::S);
                ui.horizontal(|ui| {
                    form::row(ui, "Folder", |ui| {
                        let width = (ui.available_width() - 100.0).max(120.0);
                        if let Some(folder) = text(ui, "Folder", &self.folder, true, width) {
                            self.folder = folder;
                        }
                        if button(ui, "Choose…") {
                            let outcome = Rc::clone(&self.outcome);
                            cx.pick_folder("Export Folder", move |_, path| {
                                outcome.borrow_mut().folder = Some(path.display().to_string());
                                None
                            });
                        }
                    });
                });
                if let Some(words) = self.outcome.borrow().refused.clone() {
                    ui.add(egui::Label::new(egui::RichText::new(words).color(Look::of(ui).bad)).wrap());
                }
                self.installed_elsewhere(ui, cx);
                if !self.without.is_empty() {
                    let names = self.without.iter().cloned().collect::<Vec<_>>().join(", ");
                    ui.horizontal(|ui| {
                        quiet(ui, &format!("Left out: {names}"));
                        if button(ui, "Put Back") {
                            self.without.clear();
                        }
                    });
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    let room = (ui.available_height() - PROBLEMS_HIGH - gap::S).max(120.0);
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), room), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_height(room);
                        match self.page {
                            STATIC => self.static_page(ui, cx, &names),
                            VARIABLE => self.variable_page(ui, cx),
                            IMAGES => self.images_page(ui, cx),
                            _ => self.metrics_page(ui, cx),
                        }
                    });
                    ui.add_space(gap::S);
                    let stops_now = self.problems(ui, cx, &names);
                    if stops_now != stops {
                        ui.data_mut(|data| data.insert_temp(stops_id, stops_now));
                        ui.ctx().request_repaint();
                    }
                });
            });
        });
    }
}
