//! 22.2.1 Export: which files are made, where, and what is still wrong.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use craft::ui::choice::Segmented;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _};
use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, check, list_row, number, pick, segments, text, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, plain, size};
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs, form};

use crate::opened::Opened;

const PAGES: [&str; 4] = ["Static", "Variable", "Images", "Metrics"];
const STATIC: usize = 0;
const VARIABLE: usize = 1;
const IMAGES: usize = 2;

const FORMATS: [&str; 4] = ["OTF", "TTF", "WOFF2", "WOFF"];
const PICTURES: [(&str, &str); 3] = [("SVG", "svg"), ("PDF", "pdf"), ("PNG", "png")];
const METRICS: [(&str, &str); 2] = [("Text File", "metrics"), ("AFM", "afm")];
/// The problems shown; the rest are counted.
const PROBLEMS: usize = 200;
const PROBLEMS_HIGH: f32 = 112.0;

/// What an export came to.
#[derive(Default)]
struct Outcome {
    done: bool,
    refused: Option<String>,
    /// The folder chosen in the file window.
    folder: Option<String>,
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
        let destination = |tab: &str| kept.get(tab)?.get("destination")?.as_str().filter(|folder| !folder.is_empty());
        if let Some(folder) = destination("otf").or_else(|| destination("variable")) {
            self.folder = folder.to_owned();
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
        let outcome = Rc::clone(&self.outcome);
        let after = After {
            web_page: !install && self.web_page && self.page <= VARIABLE,
            name_list: !install && self.name_list && self.page == STATIC,
            install,
            folder: self.folder.trim().to_owned(),
            family: cx.font().map(|font| font.family_name.clone()).unwrap_or_default(),
        };
        cx.work(move |session, _, _| match export(session, runs, &after) {
            Ok(words) => {
                outcome.borrow_mut().done = !after.install;
                Some(words)
            }
            Err(words) => {
                outcome.borrow_mut().refused = Some(words);
                None
            }
        });
    }

    fn static_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, names: &[String]) {
        columns(
            ui,
            |ui| {
                title(ui, "Instances");
                let family = cx.font().map(|font| font.family_name.clone()).unwrap_or_default();
                if names.is_empty() {
                    quiet(ui, "No instances: one file of the first master.");
                }
                ScrollArea::vertical().id_salt("instances").auto_shrink(false).show(ui, |ui| {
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
            },
            |ui| {
                title(ui, "Formats");
                ui.horizontal(|ui| ticks(ui, &FORMATS, &mut self.formats));
                ui.add_space(gap::M);
                title(ui, "Options");
                switch(ui, "Remove Overlap", &mut self.remove_overlap);
                switch(ui, "Autohint", &mut self.autohint);
                switch(ui, "Web Page", &mut self.web_page);
                switch(ui, "List of Names and Codes", &mut self.name_list);
            },
        );
    }

    fn variable_page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let settings = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({}));
        columns(
            ui,
            |ui| {
                title(ui, "Files");
                let all = settings.as_ref().and_then(|answer| answer.get("settings")?.as_array());
                for one in all.into_iter().flatten() {
                    let stem = one.get("stem").and_then(Value::as_str).unwrap_or_default();
                    ui.label(stem);
                }
            },
            |ui| {
                title(ui, "Curves");
                if let Some(at) = segments(ui, "Curves", usize::from(!self.truetype), &["TrueType", "PostScript"], 220.0) {
                    self.truetype = at == 0;
                }
                ui.add_space(gap::M);
                title(ui, "Formats");
                ui.horizontal(|ui| ticks(ui, &["TTF", "WOFF2", "WOFF"], &mut self.variable));
                ui.add_space(gap::M);
                title(ui, "Options");
                switch(ui, "Web Page", &mut self.web_page);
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
        let look = Look::of(ui);
        ScrollArea::vertical().id_salt("problems").max_height(PROBLEMS_HIGH).auto_shrink([false, true]).show(ui, |ui| {
            if let Some(old) = &old {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("The features are older than the glyphs.").color(look.warn)).on_hover_text(old);
                    if button(ui, "Update") {
                        cx.run("font.features.update", json!({}));
                    }
                });
            }
            for (at, error) in errors.iter().take(PROBLEMS).enumerate() {
                self.problem(ui, cx, at, error);
            }
            for (at, warning) in warnings.iter().take(PROBLEMS).enumerate() {
                line(ui, ("warning", at), warning, look.warn);
            }
            let more = errors.len().saturating_sub(PROBLEMS) + warnings.len().saturating_sub(PROBLEMS);
            if more > 0 {
                quiet(ui, &format!("{more} more"));
            }
        });
        stops
    }

    fn problem(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, error: &Value) {
        let message = error.get("message").and_then(Value::as_str).unwrap_or_default();
        let glyph = error.get("glyph").and_then(Value::as_str);
        let code = error.get("entry").is_some_and(|entry| !entry.is_null());
        let bad = Look::of(ui).bad;
        if error.get("kind").and_then(Value::as_str) == Some("incompatible")
            && let Some(glyph) = glyph
        {
            ui.horizontal(|ui| {
                ui.push_id(at, |ui| {
                    if button(ui, "Export Without It") {
                        self.without.insert(glyph.to_owned());
                    }
                });
                if line(ui, at, message, bad) {
                    self.opened.glyph(cx, glyph);
                }
            });
        } else if line(ui, at, message, bad) {
            if let Some(glyph) = glyph {
                self.opened.glyph(cx, glyph);
            } else if code {
                cx.open("22.1");
            }
        }
    }
}

/// What happens besides the fonts.
struct After {
    web_page: bool,
    name_list: bool,
    install: bool,
    folder: String,
    family: String,
}

/// Runs the commands and says what was written.
fn export(session: &mut Session, runs: Vec<Run>, after: &After) -> Result<String, String> {
    let mut files: Vec<String> = Vec::new();
    let mut written = 0_usize;
    let mut installed = 0_usize;
    let mut skipped = 0_usize;
    for (command, mut params) in runs {
        if after.install {
            set(&mut params, "testInstall", json!(true));
            if let Some(map) = params.as_object_mut() {
                map.remove("destination");
            }
        }
        let reply = session.execute(command, &params).map_err(|e| plain(&e))?;
        installed += reply.get("installed").and_then(Value::as_array).map_or(0, Vec::len);
        skipped += reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len);
        let mut paths = Vec::new();
        collect_paths(&reply, 0, &mut paths);
        written += paths.len();
        files.extend(paths);
    }
    if after.install {
        return Ok(format!("{installed} test font{} installed", s(installed)));
    }
    if after.web_page {
        let fonts: Vec<&String> = files.iter().filter(|path| [".ttf", ".otf", ".woff", ".woff2"].iter().any(|end| path.ends_with(end))).collect();
        session
            .execute("file.exportWebPage", &json!({ "files": fonts }))
            .map_err(|e| format!("The fonts are written; the web page is not: {}", plain(&e)))?;
        written += 1;
    }
    if after.name_list {
        let name: String = after.family.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let path = PathBuf::from(&after.folder).join(format!("{name}.nam"));
        session
            .execute("font.exportNamelist", &json!({ "path": path }))
            .map_err(|e| format!("The fonts are written; the list of names is not: {}", plain(&e)))?;
        written += 1;
    }
    let left = if skipped > 0 { format!(", {skipped} left out") } else { String::new() };
    Ok(format!("{written} file{} written to {}{left}", s(written), after.folder))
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
    let height = ui.available_height();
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

fn title(ui: &mut Ui, name: &str) {
    ui.label(egui::RichText::new(name).size(size::WORDS).strong().color(Look::of(ui).text));
    ui.add_space(gap::XS);
}

fn quiet(ui: &mut Ui, words: &str) {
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

/// A line of the problems; `true` when it was clicked.
fn line(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, message: &str, color: egui::Color32) -> bool {
    let (rect, response) = list_row(ui, id, false, size::CONTROL);
    let shown = message.replace('`', "");
    words(ui, rect, &shown, color);
    response.on_hover_text(shown).clicked()
}

impl Part for Export {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Export { of: Some(doc.id), page: self.page, ..Export::default() };
        }
        self.fill(ui, cx);
        if let Some(folder) = self.outcome.borrow_mut().folder.take() {
            self.folder = folder;
        }
        if std::mem::take(&mut self.outcome.borrow_mut().done) {
            cx.close("22.2.1");
        }
        let names = self.names(ui, cx);
        let pages: Vec<Entry<usize>> = PAGES.iter().enumerate().map(|(at, name)| Entry::new(at, (*name).to_owned())).collect();
        let mut chosen = None;
        ui.vertical_centered(|ui| {
            chosen = Segmented::new("Export pages", Bind::given(self.page), &pages).id_salt("export-pages").show(ui).events.committed().copied();
        });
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
                        self.start(cx, runs, true);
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
