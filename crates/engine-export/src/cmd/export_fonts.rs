//! The window Export: static fonts and variable fonts as one export. `file.exportFonts`, its check `file.exportFontsCheck`, the
//! choices of the window (`file.keepExportChoices`) and the test fonts there are (`file.testInstalls`).
//!
//! The runs are those of `file.exportStatic` and `file.exportVariable` and share one [`Sink`]: every file of every run is written
//! under a temporary name beside its place before the first one moves. A run that fails leaves the folder as it was. When a move
//! fails halfway, the files moved before it are taken out again and those they replaced are put back.

use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_compile::{Flavour, information};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Map, Value, json};

use super::compile::{self, Container, Dest, Sink};
use super::export_check::{self, Build, MAX_JOBS, Problems, Subject};
use super::export_palettes;
use super::export_settings::{self, Tab};
use super::export_split::{self, Makes};
use super::file_io::same_file_key;
use super::own_hinting::OwnHinting;
use super::test_install::{self, Built};
use super::*;
use crate::params::Params;
use crate::preview_shapers::{PreviewPlace, text_shaper};

/// Most runs of static fonts in one export: one for each outline format.
const MAX_STATIC_RUNS: usize = 2;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.exportFonts",
            "Export Fonts",
            [],
            None,
            "{static?: [parameters of file.exportStatic] (at most 2: one for each outline format), variable?: parameters of file.exportVariable, destination?: folder, keptDestination?: folder, testInstall?: bool} static fonts and variable fonts as one export: every file of every run is written under a temporary name first, and all of them take their places together, or none does and the folder stays as it was. destination and testInstall hold for every run, whatever a run says itself. Without a destination the fonts are returned as dataBase64, or only installed with testInstall. Refused before a file is replaced: a run that fails, a font with an error that file.exportStatic would leave out, and two fonts with one file name, across the runs too. Afterwards the settings of the runs are kept as those commands keep them; keptDestination is the folder kept with them in place of destination, for files that are moved on. testInstall: the plain fonts of all runs are installed together, in place of the document's earlier test copy → {fonts: [as file.exportStatic and file.exportVariable give them, with tab: \"otf\"|\"variable\"], skipped, warnings, installed?: [path]}",
            has_doc,
            export_fonts
        )
        .files(const { &[FileParam::write("destination"), FileParam::write("keptDestination")] })
        .writes_files(),
        cmd!(
            query "file.exportFontsCheck",
            "Check Export of Fonts",
            [],
            None,
            "{static?: […], variable?: {…}, destination?: folder, testInstall?: bool} what would stop file.exportFonts with these parameters, without writing anything → {errors: [as in file.exportCheck, each once for all runs; kind \"file\" with file: two fonts get this file name], skipped, warnings: [text], files: how many font files it would write, color: whether the font has color, palettes: how many color palettes it has, empty: [names of the glyphs that are exported and have a character, but no drawing in any layer; not space and others that are empty by nature], marksWithoutPlace: [{glyph, mark, anchor, on: names of the letter and of the mark; the anchor that is missing and which of the two lacks it, for the letters with a mark that a language of the font writes, in any master; at most 500}], installedElsewhere?: as in file.exportCheck}",
            has_doc,
            check
        )
        // Looked at only for whether it is a folder.
        .files(const { &[FileParam::read("destination")] }),
        cmd!(
            "file.keepExportChoices",
            "Keep Export Choices",
            [],
            None,
            "{choices: {…}} keeps what was chosen in the window Export for the active document, beside the settings of its last export; file.exportSettings gives it back as window. Keys: static, variable, color, removeOverlap, autohint, webPage, eachPalette, variableEachPalette, variableColor, variableAutohint, variableWebPage, nameList, collection, splitCollection, selected (true or false), leftOut and variableOut (names of instances and of variable fonts not to export), without (glyphs left out, each with a mark of its drawing as it was), formats (of \"otf\", \"ttf\", \"woff2\", \"woff\"), variableFormats (of \"ttf\", \"woff2\", \"woff\"), curves (\"truetype\" or \"cff2\"), picture (\"svg\", \"pdf\" or \"png\"), metrics (\"metrics\" or \"afm\"), pixels (1 to 16384), split (the files of a font with too many glyphs for one, each {name?, blocks?}, as in file.exportStatic), folder → {warning?: why they were not kept}",
            has_doc,
            keep_choices
        ),
        cmd!(
            query "file.testInstalls",
            "List Test Installs",
            [],
            None,
            "{} the fonts Test Install put in the user's font folder that are still there, for every document → {files: [name]}. Refused like Test Install for a caller confined to automation folders",
            has_doc,
            test_installs
        ),
        cmd!(
            query "font.markPlaced",
            "Is Mark Placed",
            [],
            None,
            "{master: id, glyphs: [name]} whether the finished font at the master puts the last glyph, a mark, on those before it, also where their anchors give it no place (the font's own code can) → {placed: bool}",
            has_doc,
            mark_placed
        ),
    ]
}

/// What the runs of one export share.
pub(super) struct Together {
    pub sink: Sink,
    /// The settings each run went with, to be kept once the files are in place.
    pub kept: Vec<(Tab, Map<String, Value>)>,
    /// The plain fonts are to be installed for testing.
    pub installs: bool,
    pub install: Vec<Built>,
}

/// The runs of one export, each with the destination of all.
struct Runs {
    list: Vec<(Tab, Value)>,
    dest: Dest,
}

fn read_runs(p: &Params) -> Result<Runs> {
    let dest = Dest::read(p)?;
    if matches!(dest, Dest::File(_)) {
        return Err(p.bad("`destination` must be a folder: an export of static and variable fonts writes several files"));
    }
    let destination = p.get("destination").cloned();
    let run = |given: &Map<String, Value>| {
        let mut run = given.clone();
        run.remove("testInstall");
        match &destination {
            Some(folder) => run.insert("destination".into(), folder.clone()),
            None => run.remove("destination"),
        };
        Value::Object(run)
    };
    let mut list = Vec::new();
    let statics = p.opt_array("static")?.map(Vec::as_slice).unwrap_or_default();
    if statics.len() > MAX_STATIC_RUNS {
        return Err(p.bad(format!("`static` holds at most {MAX_STATIC_RUNS} runs, one for each outline format")));
    }
    for given in statics {
        let given = given.as_object().ok_or_else(|| p.bad("`static` must hold the parameters of file.exportStatic"))?;
        list.push((Tab::Otf, run(given)));
    }
    if let Some(given) = p.opt_object("variable")? {
        list.push((Tab::Variable, run(given)));
    }
    if list.is_empty() {
        return Err(p.bad("nothing to export: give `static`, `variable` or both"));
    }
    Ok(Runs { list, dest })
}

/// The entries of the list `key` of a reply.
fn entries<'a>(reply: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    reply.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn export_fonts(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportFonts", v)?;
    let Runs { list, dest } = read_runs(&p)?;
    let install = test_install::request(s, &p, &[Container::Plain])?;
    let mut together =
        Together { sink: Sink::new(&dest, true, s.export_outside())?, kept: Vec::new(), installs: install.is_some(), install: Vec::new() };
    let (mut fonts, mut skipped, mut warnings) = (Vec::new(), Vec::new(), Vec::<String>::new());
    let mut named = HashSet::new();
    for (tab, params) in &list {
        let reply = match tab {
            Tab::Otf => super::compile_export::static_fonts(s, params, Some(&mut together))?,
            Tab::Variable => compile::variable_fonts(s, params, Some(&mut together))?,
        };
        // Alone, that command would write the other fonts.
        let failed: Vec<Value> = entries(&reply, "skipped").filter(|one| one.get("error") == Some(&Value::Bool(true))).cloned().collect();
        if !failed.is_empty() {
            return Err(export_check::nothing_built(&failed));
        }
        for file in entries(&reply, "fonts").flat_map(|font| entries(font, "files")) {
            let Some(place) = file.get("path").or_else(|| file.get("name")).and_then(Value::as_str) else { continue };
            if !named.insert(same_file_key(std::path::Path::new(place))) {
                return Err(p.bad(same_name(file.get("name").and_then(Value::as_str).unwrap_or(place))));
            }
        }
        fonts.extend(entries(&reply, "fonts").cloned().map(|mut font| {
            if let Some(font) = font.as_object_mut() {
                font.insert("tab".into(), json!(tab.id()));
            }
            font
        }));
        skipped.extend(entries(&reply, "skipped").cloned());
        for warning in entries(&reply, "warnings").filter_map(Value::as_str) {
            if !warnings.iter().any(|one| one == warning) {
                warnings.push(warning.to_owned());
            }
        }
    }
    let Together { sink, kept, install: built, .. } = together;
    sink.commit()?;
    if !matches!(dest, Dest::Memory) {
        let folder = p.opt_str("keptDestination")?.filter(|folder| folder.len() <= export_settings::MAX_PATH_BYTES);
        for (tab, mut set) in kept {
            if let Some(folder) = folder {
                set.insert("destination".into(), json!(compile::absolute(std::path::Path::new(folder)).to_string_lossy()));
            }
            warnings.extend(export_settings::remember(s, tab, set));
        }
    }
    let installed = match install {
        Some(install) => Some(install.finish(built, &dest, &mut warnings)?),
        None => None,
    };
    let mut out = json!({ "fonts": fonts, "skipped": skipped, "warnings": warnings });
    if let (Some(installed), Some(out)) = (installed, out.as_object_mut()) {
        out.insert("installed".into(), json!(installed));
    }
    Ok(out)
}

fn same_name(file: &str) -> String {
    format!("two fonts of the export have the file name {file}: give one of them another file name")
}

/// The file name in the warning of [`compile::same_file_name`], which a check of one run gives where two of its fonts share it.
fn shared_in_run(warning: &str) -> Option<&str> {
    warning.strip_prefix("two fonts get the file name ")?.split_once(": the export keeps").map(|(name, _)| name)
}

/// The most glyphs that are named one by one for having colour in some masters only.
const MAX_PARTLY: usize = 100;

fn check(s: &mut Session, v: &Value) -> Result<Value> {
    let (mut out, unanchored) = looked_at(s, v)?;
    // Shaping needs the finished font, which is built and kept in the session.
    let mut without = Vec::new();
    for one in unanchored {
        if !placed(s, &one.master, &one.text)? {
            without.push(one.entry);
        }
    }
    out.insert("marksWithoutPlace".into(), Value::Array(without));
    Ok(Value::Object(out))
}

/// The files of a font as a check goes through them.
struct Files {
    count: usize,
    /// Those with too many glyphs, which is all there is to say about them.
    large: BTreeSet<usize>,
    is_split: bool,
}

impl Files {
    fn of(parts: Option<&export_split::Parts<'_>>, data: &GlyphData, found: &mut Problems, warnings: &mut Vec<String>) -> Files {
        let Some(parts) = parts else { return Files { count: 1, large: BTreeSet::new(), is_split: false } };
        let mut large = BTreeSet::new();
        for (at, why) in parts.too_large() {
            large.insert(at);
            found.add("font", why, None, Value::Null);
        }
        if let Some(name) = parts.same_name() {
            found.add("font", format!("two files have the family name {name}"), None, Value::Null);
        }
        let new: Vec<String> = parts.warnings(data).into_iter().filter(|warning| !warnings.contains(warning)).collect();
        warnings.extend(new);
        Files { count: parts.len(), large, is_split: true }
    }

    /// Adds what the check of one file found to that of all.
    fn add(&self, all: &mut export_check::Checked, one: export_check::Checked) {
        all.skipped.extend(one.skipped.into_iter().filter(|entry| !all.skipped.contains(entry)).collect::<Vec<_>>());
        all.warnings.extend(one.warnings.into_iter().filter(|warning| !(self.is_split && export_split::of_one_file(warning))));
        all.without_color.extend(one.without_color);
    }
}

/// Everything the check says but the marks, and the marks the anchors give no place.
fn looked_at(s: &Session, v: &Value) -> Result<(Map<String, Value>, Vec<mark_places::Unanchored>)> {
    let p = Params::new("file.exportFontsCheck", v)?;
    let Runs { list, .. } = read_runs(&p)?;
    let doc = s.doc()?;
    let data = s.glyph_data_of(doc)?;
    let mut found = Problems::default();
    let (mut skipped, mut warnings) = (Vec::new(), Vec::<String>::new());
    let mut named: HashSet<String> = HashSet::new();
    let mut shared: BTreeSet<String> = BTreeSet::new();
    let mut files = 0usize;
    let mut exported: HashSet<String> = HashSet::new();
    let mut hinting = OwnHinting::default();
    for (tab, params) in &list {
        let (checked, names, idle) = match tab {
            Tab::Otf => {
                let p = Params::new("file.exportStatic", params)?;
                let chosen = super::compile_export::subset(&p, &doc.font)?;
                let font = chosen.as_ref().unwrap_or(&doc.font);
                let glyphs: HashSet<String> = exported_glyphs(font).collect();
                let autohint = p.bool_or("autohint", false)?;
                hinting.add(font, &glyphs, !matches!(p.opt_str("outlines")?, Some("cff" | "cff2")), autohint);
                exported.extend(glyphs);
                let plan = super::compile_export::static_plan(s, &p, font)?;
                let parts = export_split::parts(&p, font, &data, &doc.title, &[Makes::Static(&plan.jobs)])?;
                let split = Files::of(parts.as_ref(), &data, &mut found, &mut warnings);
                let (mut checked, mut names) = (export_check::Checked::default(), Vec::new());
                for at in 0..split.count {
                    if split.large.contains(&at) {
                        continue;
                    }
                    let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
                    let font = part.as_ref().unwrap_or(font);
                    let build = || Build::Static { jobs: &plan.jobs, req: &plan.req };
                    let mut own = Subject { font, ..export_check::subject(s, doc, build())? }.check(&mut found, MAX_JOBS)?;
                    files = files.saturating_add(own.files);
                    names.extend(std::mem::take(&mut own.names));
                    for variant in export_palettes::asked(&p, font, &doc.title, &mut warnings)? {
                        let subject = Subject { font: &variant.font, ..export_check::subject(s, doc, build())? };
                        // Its problems are those of the fonts with every palette, which are listed above.
                        let one = subject.check(&mut Problems::default(), MAX_JOBS)?;
                        files = files.saturating_add(one.files);
                        names.extend(one.names);
                    }
                    split.add(&mut checked, own);
                }
                checked.skipped.splice(0..0, plan.skipped.iter().cloned());
                let builds = plan.jobs.iter().map(|job| information::Build::Static(job.target.clone()));
                let idle = export_check::idle_parameters(doc, &*s.glyph_data()?, builds)?;
                (checked, names, idle)
            }
            Tab::Variable => {
                let p = Params::new("file.exportVariable", params)?;
                let dest = Dest::read(&p)?;
                let containers = compile::containers(&p, "containers", &dest)?;
                let plain = if p.opt_str("outlines")? == Some("cff2") { "otf" } else { "ttf" };
                let chosen = super::compile_export::subset(&p, &doc.font)?;
                let font = chosen.as_ref().unwrap_or(&doc.font);
                let glyphs: HashSet<String> = exported_glyphs(font).collect();
                hinting.add(font, &glyphs, plain == "ttf", p.bool_or("autohint", false)?);
                exported.extend(glyphs);
                let settings = compile::picked_settings(&p, font)?;
                let parts = export_split::parts(&p, font, &data, &doc.title, &[Makes::Variable(&settings)])?;
                let split = Files::of(parts.as_ref(), &data, &mut found, &mut warnings);
                let mut names = Vec::new();
                let mut add = |font: &glyphcraft_model::Font, stems: &[(Option<usize>, String)]| {
                    for (setting, stem) in stems {
                        for container in crate::export_steps::setting_containers(font, *setting, &containers, &mut Vec::new()) {
                            let extension = if container == Container::Plain { plain } else { container.name() };
                            names.push(format!("{stem}.{extension}"));
                        }
                    }
                };
                let mut checked = export_check::Checked::default();
                for at in 0..split.count {
                    if split.large.contains(&at) {
                        continue;
                    }
                    let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
                    let font = part.as_ref().unwrap_or(font);
                    let build = || Build::Variable { settings: &settings, dest: &dest, flavours: &[Flavour::TrueType], containers: &containers };
                    let one = Subject { font, ..export_check::subject(s, doc, build())? }.check(&mut found, MAX_JOBS)?;
                    let own = glyphcraft_compile::var::with_subspace_settings(font)?;
                    let own = own.as_ref().unwrap_or(font);
                    add(own, &one.stems);
                    for variant in export_palettes::asked(&p, own, &doc.title, &mut warnings)? {
                        let subject = Subject { font: &variant.font, ..export_check::subject(s, doc, build())? };
                        add(&variant.font, &subject.check(&mut Problems::default(), MAX_JOBS)?.stems);
                    }
                    split.add(&mut checked, one);
                }
                files = files.saturating_add(names.len());
                let idle = export_check::idle_parameters(doc, &*s.glyph_data()?, settings.iter().map(|i| information::Build::Variable(*i)))?;
                (checked, names, idle)
            }
        };
        shared.extend(names.into_iter().filter(|name| !named.insert(name.to_lowercase())));
        skipped.extend(checked.skipped);
        for warning in checked.warnings.into_iter().chain(checked.without_color.into_iter().map(String::from)).chain(idle) {
            if let Some(name) = shared_in_run(&warning) {
                shared.insert(name.to_owned());
            } else if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    for name in shared {
        found.add("file", same_name(&name), None, json!({ "file": name }));
    }
    if list.iter().any(|(_, params)| params.get("color").and_then(Value::as_bool) != Some(false)) {
        let partly = glyphcraft_color::export::partly_colored(&doc.font);
        warnings.extend(partly.iter().take(MAX_PARTLY).map(|name| format!("`{name}` has a color drawing in some masters only")));
        if partly.len() > MAX_PARTLY {
            warnings.push(format!("{} more glyphs have a color drawing in some masters only", partly.len() - MAX_PARTLY));
        }
    }
    let mut out = found.json();
    out.insert("skipped".into(), json!(skipped));
    out.insert("warnings".into(), json!(warnings));
    out.insert("files".into(), json!(files));
    out.insert("hinting".into(), hinting.json());
    out.insert("empty".into(), json!(empty_glyphs(&doc.font, &exported)));
    let unanchored = mark_places::missing(&doc.font, &*s.glyph_data()?, &exported);
    let color = glyphcraft_color::export::has_color_layers(&doc.font);
    out.insert("color".into(), json!(color));
    out.insert("palettes".into(), json!(export_palettes::count(&doc.font)));
    if p.bool_or("testInstall", false)?
        && let Some(found) = export_check::installed_elsewhere(s, &p, doc)?
    {
        out.insert("installedElsewhere".into(), json!(found));
    }
    Ok((out, unanchored))
}

/// Whether the finished font at `master` places the mark that ends `text`.
fn placed(s: &mut Session, master: &str, text: &str) -> Result<bool> {
    crate::work::check()?;
    Ok(text_shaper(s, &PreviewPlace::Master(master.to_owned()))?.is_ok_and(|made| made.shaper.places_mark(text)))
}

fn mark_placed(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.markPlaced", v)?;
    let master = p.opt_str("master")?.ok_or_else(|| p.bad("`master` is required"))?.to_owned();
    let glyphs = p.opt_strings("glyphs")?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    let made = text_shaper(s, &PreviewPlace::Master(master))?;
    let font = &s.doc()?.font;
    let placed = made.is_ok_and(|made| {
        let text: Option<String> = glyphs.iter().map(|name| made.shaper.char_of(font, name, None)).collect();
        text.is_some_and(|text| made.shaper.places_mark(&text))
    });
    Ok(json!({ "placed": placed }))
}

fn exported_glyphs(font: &Font) -> impl Iterator<Item = String> {
    font.glyphs.iter().filter(|glyph| glyph.export).map(|glyph| glyph.name.to_string())
}

/// The glyphs of `exported` that have a character but nothing drawn, in the order of the font. A glyph made only of empty ones
/// is empty too. Color, SVG and pixel layers count as drawings, kept versions don't.
fn empty_glyphs(font: &Font, exported: &HashSet<String>) -> Vec<String> {
    let mut drawn: HashSet<String> = HashSet::new();
    let mut used_in: HashMap<String, Vec<String>> = HashMap::new();
    let mut next: Vec<String> = Vec::new();
    for glyph in font.glyphs.iter() {
        let mut own = false;
        for layer in glyph.layers.iter().filter(|layer| !layer.is_backup_layer()) {
            let pictured = layer.info.attrs.svg || layer.info.attrs.sbix_size.is_some();
            own |= pictured && layer.info.image.is_some();
            for shape in &layer.shapes {
                match shape {
                    Shape::Component(part) => used_in.entry(part.glyph.clone()).or_default().push(glyph.name.to_string()),
                    _ => own = true,
                }
            }
        }
        if own {
            next.push(glyph.name.to_string());
        }
    }
    while let Some(name) = next.pop() {
        next.extend(used_in.remove(&name).unwrap_or_default());
        drawn.insert(name);
    }
    let blank = |glyph: &Glyph| glyph.unicodes.iter().all(|code| glyphcraft_model::glyphdata::is_blank(*code));
    font.glyphs
        .iter()
        .filter(|glyph| !blank(glyph) && !drawn.contains(glyph.name.as_str()) && exported.contains(glyph.name.as_str()))
        .map(|glyph| glyph.name.to_string())
        .collect()
}

fn keep_choices(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.keepExportChoices", v)?;
    let choices = p.opt_object("choices")?.ok_or_else(|| p.bad("`choices` is required"))?;
    let choices = export_settings::check_choices(choices).map_err(|e| p.bad(e))?;
    Ok(json!({ "warning": export_settings::remember_choices(s, choices) }))
}

fn test_installs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.testInstalls", v)?;
    let folder = test_install::folder(s, &p)?;
    let record = test_install::read_record(&folder).map_err(|e| p.bad(e))?;
    let files: BTreeSet<&str> = record.files.iter().map(|file| file.name.as_str()).filter(|name| folder.join(name).is_file()).collect();
    Ok(json!({ "files": files }))
}
