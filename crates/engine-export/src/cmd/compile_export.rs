//! File menu: the font exports, `file.exportStatic` and `file.exportAll`.
//!
//! On the web the shell takes the compiled fonts from `file.exportStatic` without a destination,
//! as dataBase64. Building and naming the exported fonts is shared with `font.compile`
//! (`compile.rs`).

use std::collections::HashSet;

use base64::Engine as _;
use glyphcraft_compile::{Flavour, Options};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::compile::{self, Dest, FontSource, Pick, Report, Request, Sink};
use super::export_check::{self, Build};
use super::export_fonts::{self, Together};
use super::export_palettes;
use super::export_settings::{self, Tab};
use super::export_split::{self, Makes};
use super::icon_names;
use super::test_install::{self, Built};
use super::*;
use crate::EngineError;
use crate::export_steps::with_space;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    let mut specs = vec![
        cmd!(
            "file.exportStatic",
            "Export Static Fonts",
            [],
            None,
            "{instances?: [string], keepGlyphs?: [names], removeGlyphs?: [names], outlines?: \"truetype\"|\"cff\", containers?: [\"plain\"|\"woff\"|\"woff2\"], destination?: string, removeOverlap?: bool, autohint?: bool, cidKeys?: bool, color?: bool, colorFormat?: \"auto\"|\"colr\"|\"svg\"|\"both\", svgPalette?: number, iconNames?: bool, eachPalette?: bool, split?: {files?: [{name?: string, blocks?: [names]}]}, cbdt?: bool, timestamp?: number|\"now\", versionStamp?: bool, strict?: bool, useDestination?: bool, testInstall?: bool} compile the active document's exportable instances (or the named ones; a font without instances exports its first master) to static fonts with TrueType (.ttf) or CFF (.otf) outlines, in each container asked for (default plain; WOFF and WOFF2 are .woff and .woff2). An instance between masters is built from the font interpolated at it. keepGlyphs: only these glyphs of the ones that export, with .notdef and space; removeGlyphs: all but these. The parts that a kept glyph is drawn with are built into it, and the document stays as it is. strict (default true): an instance to export whose glyphs have incompatible layers stops the export, naming the glyphs, and nothing is written; false skips and lists it and exports the others. A designspace without axes is refused when it states a location, or when it has two or more sources and instances to build. destination: a folder, created when missing, where each file is named by the instance's fileName parameter, else its PostScript name (with `Unnamed font` standing in for a missing family name in a .glyphs source, and the document's file name in any other), in the sub-folder an instance's Export Folder parameter names (`..` climbs out of the destination); or one file path ending in .ttf, .otf, .woff or .woff2, which sets the outlines and container when they are not given and receives the first instance that can be built (with strict, an incompatible one before it stops the export); without it the fonts are returned as dataBase64. Existing files are replaced; a failing export writes nothing. removeOverlap: merge overlapping contours in every glyph, and turn a composite whose components overlap into one outline unless the parameter Keep Overlapping Components is on (default true; a glyph whose overlaps cannot be removed keeps them, with a warning; a TrueType composite that keeps overlapping components is marked as overlapping). cidKeys (default true): a font with a character list (font.characterList) and CFF outlines is numbered by it; false writes glyph names. autohint: with CFF outlines, run the PostScript autohinter on every glyph without manual PostScript hints, except those the Disable autohinting for glyphs parameter lists; with TrueType outlines, run the TrueType autohinter on every glyph with the instance's TTFAutohint options and control instructions, in place of the manual TrueType instructions, and then, when the TTFAutohint binary path parameter names a program (desktop only), that program on the finished font (if it fails, the built-in result is written with a warning) (an instance's Autohint parameter overrides this option; default false). color: false leaves out every color table, whatever the font and its instances state, so the font has the normal drawings only (default true). colorFormat: with color, which color tables are written: auto (default) as the font and its instances state, colr COLR without SVG, svg the SVG table without COLR (a variable font has no SVG table), both. svgPalette: the palette, from 0, whose colors the SVG table holds. iconNames: typing the name of an icon (a glyph with codes of the private area only, and a name of two or more of a-z, A-Z, 0-9, hyphen, underscore and period) gives the icon, by the feature liga and blank glyphs for the characters the font lacks (default false). eachPalette: with color, write besides these fonts one more of each for every palette when there are two or more, holding that palette only, as its first; the family name gets the palette's name (`Palette 2` by its place without one), as do the PostScript, unique, typographic and WWS names and the file names; a master without that palette gives its first. Each such entry of `fonts` has palette: that name (default false). A font with more glyphs than one font file holds (65,535) becomes several fonts that are installed beside each other, each with a family name of its own: planes 2 and 3 of Unicode in a file each, everything else in the first, and where a plane doesn't fit its next blocks in another file. Each file has the glyphs its characters need, its own code page and Unicode range bits, and the features and kerning of its glyphs; each such entry of `fonts` has family: its family name. split says it otherwise (file.exportSplit tells how it is): the files in order, each with its family name and the Unicode blocks it holds; blocks that no file names go where they go by themselves. cbdt: also write CBDT and CBLC bitmap tables from the iColor layers (default false). timestamp: seconds since the Unix epoch for the head table (default SOURCE_DATE_EPOCH, else now). versionStamp: append `;GlyphCraft <version>` to the version string (name ID 5) unless the font states its own (default true). A successful export to a destination keeps its outline format, containers, removeOverlap, autohint, cbdt and destination folder for the document as the Export dialog's OTF settings (file.exportSettings), which file.exportAll reuses; useDestination: whether the dialog's Export Destination box was ticked, kept with them (default true) → {fonts: [{instance, source, format, outlines, glyphs, warnings, files: [{name, container, bytes, path? | dataBase64?}]}], skipped: [{instance, source, reason, error? (true: two of its glyphs have one code point, so it is not written, and the other fonts are), codepoints?: [{codepoint, glyphs: [name, name]}], files?: [{name, container}]}], warnings}; with one file also {path? | dataBase64?, bytes, glyphs, glyphOrder}",
            has_doc,
            export_static
        ).files(const { &[FileParam::write("destination")] }).writes_files(),
        cmd!(
            "file.exportAll",
            "Export All",
            ["File"],
            Some("Cmd+Alt+E"),
            "{documents?: [string], outlines?: [\"truetype\"|\"cff\"], containers?: [\"plain\"|\"woff\"|\"woff2\"], destination?: string, fallbackDestination?: string, removeOverlap?: bool, autohint?: bool, cbdt?: bool, timestamp?: number|\"now\", versionStamp?: bool, strict?: bool} export every exportable instance of every open document (or of the documents named by title, path or reference) without the Export dialog. Static fonts only; the row File › Export All repeats each font’s whole last export, variable fonts and all. What the parameters leave out comes, for each document, from the OTF settings of its last successful export (file.exportSettings: outline format, containers, removeOverlap, autohint, cbdt, and the folder while its Export Destination box was ticked), else from the defaults (truetype, plain, removeOverlap true, autohint and cbdt false); each document is written into its own folder, as file.exportStatic names the files, a font with more than 65,535 glyphs split as there; with both outline formats, the files go into ttf and otf subfolders. fallbackDestination: the folder for the documents with no folder from either (the desktop asks for it once); without it such a document is refused, naming it. strict (default true): an instance of any document whose glyphs have incompatible layers stops the whole export, naming the glyphs, and nothing is written; false skips and lists it. A designspace without axes is refused when it states a location, or when it has two or more sources and instances to build. removeOverlap, autohint: as in file.exportStatic. Existing files are replaced; a failing export writes nothing → {documents: [{title, documentId, destination, fonts, skipped}], written, warnings}",
            has_doc,
            export_all
        ).files(const { &[FileParam::write("destination"), FileParam::write("fallbackDestination")] }).writes_files(),
    ];
    specs.extend(export_fonts::specs());
    specs.extend(export_split::specs());
    specs.extend(character_list::specs());
    specs
}

/// The outline format named by `outlines` (one of them, or a list under `many`).
fn flavour(p: &Params, name: &str) -> Result<Flavour> {
    match name {
        "truetype" => Ok(Flavour::TrueType),
        "cff" => Ok(Flavour::Cff),
        other => Err(p.bad(format!("`outlines` must be \"truetype\" or \"cff\", got \"{other}\""))),
    }
}

/// The compile options of the export commands: `timestamp`, `removeOverlap` (default true),
/// `autohint` and `cbdt`.
fn export_options(p: &Params) -> Result<Options> {
    Ok(Options {
        cid: glyphcraft_compile::cid::CidOptions { keys: super::compile_cid::keys(p)?, ..Default::default() },
        hinting: glyphcraft_compile::HintingOptions { autohint: p.bool_or("autohint", false)?, strip: false },
        timestamp: compile::timestamp(p)?,
        remove_overlap: p.bool_or("removeOverlap", true)?,
        cbdt: p.bool_or("cbdt", false)? && p.bool_or("color", true)?,
        version_stamp: p.bool_or("versionStamp", true)?,
        ..Default::default()
    })
}

/// What `file.exportStatic` builds with the parameters `p` from `font`.
pub(super) struct StaticPlan {
    pub flavour: Flavour,
    pub jobs: Vec<compile::Job>,
    pub req: Request,
    /// The instances Ignore out of bounds instances leaves out (`{instance, source, reason}`).
    pub skipped: Vec<Value>,
}

pub(super) fn static_plan(s: &Session, p: &Params, font: &glyphcraft_model::Font) -> Result<StaticPlan> {
    let dest = Dest::read(p)?;
    let flavour = match p.opt_str("outlines")? {
        Some(name) => flavour(p, name)?,
        None if dest.extension() == Some("otf") => Flavour::Cff,
        None => Flavour::TrueType,
    };
    let containers = compile::containers(p, "containers", &dest)?;
    compile::check_file_destination(p, &dest, &[flavour], &containers)?;
    let options = export_options(p)?;
    let pick = Pick::read(p, "instances")?;
    let mut skipped = Vec::new();
    let jobs = compile::jobs_noting(font, &pick, false, p, &mut skipped)?;
    if jobs.is_empty() {
        if let Some(why) = skipped.first().and_then(|v| v.get("reason")).and_then(Value::as_str) {
            return Err(p.bad(format!("every chosen instance is left out: {why}")));
        }
        return Err(p.bad(match pick {
            Pick::Exportable => "no instance of the font exports: name the ones to build in `instances`",
            _ => "`instances` names no instance",
        }));
    }
    let named_several = matches!(pick, Pick::Named(_)) && jobs.len() > 1;
    if matches!(dest, Dest::File(_)) && named_several {
        return Err(p.bad("`destination` is one file, but several instances are named: give a folder"));
    }
    let first_only = matches!(dest, Dest::File(_));
    let req = Request {
        flavours: vec![flavour],
        containers,
        options,
        dest,
        first_only,
        autohinter: crate::external_autohint::trusted(s),
        naming: Default::default(),
        instance_outputs: true,
        strict: p.bool_or("strict", true)?,
    };
    compile::check_size(&req, jobs.len())?;
    Ok(StaticPlan { flavour, jobs, req, skipped })
}

/// Glyphs that are exported whatever `keepGlyphs` says, as the Keep Glyphs parameter never drops them.
const ALWAYS_KEPT: [&str; 2] = [".notdef", "space"];

/// `font` with the glyphs that `keepGlyphs` leaves out and those `removeGlyphs` names not exported, with a space when it has
/// none ([`with_space`]), the color tables that `color`, `colorFormat` and `svgPalette` ask for (an instance with a color format of its own
/// keeps it), and with `iconNames` the
/// ligatures of the icons’ names; `None` when nothing of that changes it. Parts that a kept glyph is drawn with are built into it, as those of any glyph that does not export.
pub(super) fn subset(p: &Params, font: &Font) -> Result<Option<Font>> {
    let mut chosen = chosen_glyphs(p, font)?;
    let format = color_format(p)?;
    let palette = p.opt_int("svgPalette", 0, 0xFFFF)?;
    if !p.bool_or("color", true)? {
        without_color(chosen.get_or_insert_with(|| font.clone()));
    } else if format.is_some() || palette.is_some() {
        let palette = palette.and_then(|palette| usize::try_from(palette).ok());
        glyphcraft_color::export::format_for_all(chosen.get_or_insert_with(|| font.clone()), format, palette);
    }
    if p.bool_or("iconNames", false)? {
        icon_names::add(chosen.get_or_insert_with(|| font.clone()))?;
    }
    Ok(chosen)
}

/// Whether `colorFormat` asks for the `COLR` table and for the `SVG ` table; `None` leaves them as the font states them.
fn color_format(p: &Params) -> Result<Option<(bool, bool)>> {
    Ok(match p.opt_str("colorFormat")? {
        None | Some("auto") => None,
        Some("colr") => Some((true, false)),
        Some("svg") => Some((false, true)),
        Some("both") => Some((true, true)),
        Some(other) => return Err(p.bad(format!("`colorFormat` must be \"auto\", \"colr\", \"svg\" or \"both\", got \"{other}\""))),
    })
}

/// Switches every color table of `font` off, whatever its masters and instances state.
fn without_color(font: &mut Font) {
    use glyphcraft_color::export::{EXPORT_COLR_TABLE, EXPORT_SBIX_TABLE, EXPORT_SVG_TABLE, switch_everywhere};
    for table in [EXPORT_COLR_TABLE, EXPORT_SBIX_TABLE, EXPORT_SVG_TABLE] {
        switch_everywhere(font, table, false);
    }
}

/// The part of [`subset`] that chooses the glyphs.
fn chosen_glyphs(p: &Params, font: &Font) -> Result<Option<Font>> {
    let list = |key: &str| Ok::<_, EngineError>(p.opt_glyphs(key, font)?.map(|names| names.into_iter().collect::<HashSet<String>>()));
    let (keep, remove) = (list("keepGlyphs")?, list("removeGlyphs")?);
    let spaced = with_space(font)?;
    if keep.is_none() && remove.is_none() {
        return Ok(spaced);
    }
    let kept = |name: &str| {
        keep.as_ref().is_none_or(|k| k.contains(name) || ALWAYS_KEPT.contains(&name)) && !remove.as_ref().is_some_and(|r| r.contains(name))
    };
    let left_out: Vec<&str> = font.glyphs.iter().filter(|g| g.export && !kept(&g.name)).map(|g| g.name.as_str()).collect();
    if font.glyphs.iter().filter(|g| g.export).count() == left_out.len() {
        return Err(p.bad("`keepGlyphs` and `removeGlyphs` leave no glyph to export"));
    }
    let mut out = spaced.unwrap_or_else(|| font.clone());
    for name in left_out {
        out.glyph_mut(name)?.export = false;
    }
    Ok(Some(out))
}

fn export_static(s: &mut Session, p: &Value) -> Result<Value> {
    static_fonts(s, p, None)
}

/// `file.exportStatic`. As one run of an export `together` with others it only stages its files there: moving them into place,
/// keeping the settings and installing are that export's.
pub(super) fn static_fonts(s: &mut Session, p: &Value, mut together: Option<&mut Together>) -> Result<Value> {
    let p = Params::new("file.exportStatic", p)?;
    let doc = s.doc()?;
    let chosen = subset(&p, &doc.font)?;
    let font = chosen.as_ref().unwrap_or(&doc.font);
    let StaticPlan { flavour, jobs, req, skipped } = static_plan(s, &p, font)?;
    let options = &req.options;
    let switches = [("removeOverlap", options.remove_overlap), ("autohint", options.hinting.autohint), ("cbdt", options.cbdt)];
    let kept = export_settings::ran_with(&p, Tab::Otf, compile::outlines_name(flavour), &req.containers, &switches, &req.dest)?;
    let install = test_install::request(s, &p, &req.containers)?;
    let mut report = Report { skipped, ..Report::default() };
    let data = s.glyph_data_of(doc)?;
    let parts = export_split::parts(&p, font, &data, &doc.title, &[Makes::Static(&jobs)])?;
    let count = parts.as_ref().map_or(1, export_split::Parts::len);
    if let Some(parts) = &parts {
        if matches!(req.dest, Dest::File(_)) {
            return Err(
                p.bad(format!("`destination` is one file, but the font has too many glyphs for one and is split into {count}: give a folder"))
            );
        }
        parts.check(&p)?;
        compile::check_size(&req, jobs.len().saturating_mul(count))?;
        report.warnings.extend(parts.warnings(&data));
    }
    let mut own = None;
    let sink = match together.as_mut() {
        Some(together) => &mut together.sink,
        None => own.insert(Sink::new(&req.dest, true, s.export_outside())?),
    };
    // The fonts beside the first ones: of which file of a split font they are, and of which palette. What they skip, the first
    // fonts have skipped and listed.
    let mut palettes: Vec<(Option<String>, Option<String>, Report)> = Vec::new();
    for at in 0..count {
        let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
        let font = part.as_ref().unwrap_or(font);
        let family = parts.as_ref().map(|parts| parts.name(at).to_owned());
        let subjects = [export_check::Subject { font, ..export_check::subject(s, doc, Build::Static { jobs: &jobs, req: &req })? }];
        export_check::refuse_names(&subjects)?;
        let mut build = |font: &Font, one: &mut Report| -> Result<()> {
            compile::build(font, FontSource::of(doc), data.clone(), &jobs, &req, sink, one).map_err(|e| export_check::refusal(&subjects, Some(e)))?;
            if family.is_some() {
                one.warnings.retain(|warning| !export_split::of_one_file(warning));
                one.fonts.iter_mut().for_each(|font| font.warnings.retain(|warning| !export_split::of_one_file(warning)));
            }
            Ok(())
        };
        let mut first = Report::default();
        build(font, &mut first)?;
        if first.fonts.is_empty() {
            return Err(export_check::nothing_written(&subjects, &first.skipped));
        }
        let new = |from: &mut Report, report: &mut Report| {
            for warning in from.warnings.drain(..) {
                if !report.warnings.contains(&warning) {
                    report.warnings.push(warning);
                }
            }
        };
        new(&mut first, &mut report);
        for skipped in first.skipped.drain(..) {
            if !report.skipped.contains(&skipped) {
                report.skipped.push(skipped);
            }
        }
        if family.is_none() {
            report.fonts.append(&mut first.fonts);
        } else {
            palettes.push((family.clone(), None, first));
        }
        let variants = export_palettes::asked(&p, font, &doc.title, &mut report.warnings)?;
        if !variants.is_empty() {
            if matches!(req.dest, Dest::File(_)) {
                return Err(p.bad("`destination` is one file, but `eachPalette` writes several: give a folder"));
            }
            compile::check_size(&req, jobs.len().saturating_mul(variants.len().saturating_add(1)).saturating_mul(count))?;
        }
        for variant in variants {
            let mut one = Report::default();
            build(&variant.font, &mut one)?;
            new(&mut one, &mut report);
            palettes.push((family.clone(), Some(variant.palette), one));
        }
    }
    let built = |report: &Report| -> Vec<Built> {
        let all = std::iter::once(report).chain(palettes.iter().map(|(.., one)| one));
        let files = all.flat_map(|one| &one.fonts).flat_map(|f| &f.files).filter(|f| f.container == compile::Container::Plain);
        files.map(|f| Built { name: f.name.clone(), path: f.path.clone(), data: f.data.clone() }).collect()
    };
    if let Some(own) = own {
        own.commit()?;
        // Fonts asked for in memory are a preview or a test: the person's next export is not set up by them.
        if !matches!(req.dest, Dest::Memory)
            && let Some(warning) = export_settings::remember(s, Tab::Otf, kept)
        {
            report.warnings.push(warning);
        }
    } else if let Some(together) = together.as_mut() {
        together.kept.push((Tab::Otf, kept));
        if together.installs {
            together.install.extend(built(&report));
        }
    }
    let installed = match &install {
        Some(install) => Some(install.finish(built(&report), &req.dest, &mut report.warnings)?),
        None => None,
    };
    // The bytes of fonts that were only installed are not sent back.
    let in_reply = installed.is_none() && !together.is_some_and(|together| together.installs);
    let mut fonts = report.fonts_json(in_reply);
    for (family, palette, one) in &palettes {
        fonts.extend(one.fonts_json(in_reply).into_iter().map(|mut font| {
            for (key, name) in [("family", family), ("palette", palette)] {
                if let Some((font, name)) = font.as_object_mut().zip(name.as_ref()) {
                    font.insert(key.into(), json!(name));
                }
            }
            font
        }));
    }
    let mut result = json!({ "fonts": fonts, "skipped": report.skipped, "warnings": report.warnings });
    if let (Some(installed), Value::Object(m)) = (installed, &mut result) {
        m.insert("installed".into(), json!(installed));
    }
    // One file: its path or data, size and glyph order at the top, as callers that export a
    // single font read them.
    if let (Some(font), Value::Object(m)) = (report.fonts.first().filter(|_| report.file_count() == 1 && palettes.is_empty()), &mut result) {
        if let Some(file) = font.files.first() {
            match (&file.path, &file.data) {
                (Some(path), _) => m.insert("path".into(), json!(path.to_string_lossy())),
                (None, Some(data)) if in_reply => m.insert("dataBase64".into(), json!(base64::engine::general_purpose::STANDARD.encode(data))),
                _ => None,
            };
            m.insert("bytes".into(), json!(file.bytes));
        }
        m.insert("glyphs".into(), json!(font.glyph_order.len()));
        m.insert("glyphOrder".into(), json!(font.glyph_order));
    }
    Ok(result)
}

/// The keys of `file.exportAll` that a document's kept OTF settings stand in for.
const KEPT_KEYS: [&str; 6] = ["outlines", "containers", "removeOverlap", "autohint", "cbdt", "destination"];

/// `file.exportAll`'s parameters for one document: what the call gives, else the document's kept OTF
/// settings (the kept folder only while its Export Destination box was ticked).
fn document_params(given: &Value, kept: &serde_json::Map<String, Value>) -> Value {
    let mut out = serde_json::Map::new();
    for key in KEPT_KEYS {
        let Some(value) = kept.get(key) else { continue };
        match key {
            "outlines" => {
                out.insert(key.into(), json!([value]));
            }
            "destination" if kept.get("useDestination") == Some(&Value::Bool(false)) => {}
            _ => {
                out.insert(key.into(), value.clone());
            }
        }
    }
    if let Value::Object(given) = given {
        for (key, value) in given.iter().filter(|(k, v)| !v.is_null() && k.as_str() != "fallbackDestination") {
            out.insert(key.clone(), value.clone());
        }
        if !out.contains_key("destination")
            && let Some(fallback) = given.get("fallbackDestination").filter(|v| !v.is_null())
        {
            out.insert("destination".into(), fallback.clone());
        }
    }
    Value::Object(out)
}

/// One document's request of `file.exportAll`, read from its [`document_params`].
fn document_request(p: &Params, title: &str, timestamp: i64, autohinter: Option<String>) -> Result<Request> {
    let dest = Dest::read(p)?;
    match &dest {
        // A kept folder comes from the settings file, not from the caller's parameters, so the automation roots are
        // checked here as well.
        Dest::Folder(folder) => crate::file_access::check_write(folder).map_err(|e| p.bad(format!("`{title}`: {e}")))?,
        Dest::Memory => {
            return Err(p.bad(format!(
                "`{title}` has no export folder: give a `destination` folder, or export it once from the Export dialog with its Export Destination ticked"
            )));
        }
        Dest::File(_) => return Err(p.bad("`destination` must be a folder: Export All writes several files")),
    }
    let mut flavours = Vec::new();
    for name in p.opt_strings("outlines")?.unwrap_or_else(|| vec!["truetype"]) {
        let f = flavour(p, name)?;
        if !flavours.contains(&f) {
            flavours.push(f);
        }
    }
    if flavours.is_empty() {
        return Err(p.bad("`outlines` names no outline format"));
    }
    let containers = compile::containers(p, "containers", &dest)?;
    let mut options = export_options(p)?;
    options.timestamp = timestamp;
    let strict = p.bool_or("strict", true)?;
    Ok(Request { flavours, containers, options, dest, first_only: false, autohinter, naming: Default::default(), instance_outputs: true, strict })
}

/// The entry `skipped` of a font of `doc` with its document: fonts of several documents may have one style name.
fn in_document(mut skipped: Value, doc: &crate::DocState) -> Value {
    if let Some(entry) = skipped.as_object_mut() {
        entry.insert("document".into(), json!(doc.title));
        entry.insert("documentId".into(), json!(doc.id));
    }
    skipped
}

fn export_all(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportAll", v)?;
    let docs = s.documents();
    let chosen: Vec<usize> = match super::shared::font_names(&p, "documents")? {
        None => (0..docs.len()).collect(),
        Some(names) => {
            let mut out = Vec::new();
            for name in names {
                let i = super::shared::document_index(s, &p, "documents", name)?;
                if !out.contains(&i) {
                    out.push(i);
                }
            }
            out
        }
    };
    if chosen.is_empty() {
        return Err(EngineError::NoDocument);
    }
    if let Dest::File(_) = Dest::read(&p)? {
        return Err(p.bad("`destination` must be a folder: Export All writes several files"));
    }
    let timestamp = compile::timestamp(&p)?;
    let autohinter = crate::external_autohint::trusted(s);
    let mut given = v.clone();
    if let Value::Object(m) = &mut given {
        m.remove("documents");
    }
    let mut plans: Vec<(usize, Request, Vec<compile::Job>, Vec<Value>)> = Vec::with_capacity(chosen.len());
    let mut fonts = 0usize;
    for &i in &chosen {
        let doc = docs.get(i).ok_or(EngineError::NoDocument)?;
        let merged = document_params(&given, &export_settings::kept_otf(s, doc));
        let dp = Params::new("file.exportAll", &merged)?;
        let req = document_request(&dp, &doc.title, timestamp, autohinter.clone())?;
        let mut dropped = Vec::new();
        let jobs = compile::jobs_noting(&doc.font, &Pick::Exportable, false, &p, &mut dropped)?;
        compile::check_size(&req, jobs.len())?;
        fonts = fonts.saturating_add(jobs.len().saturating_mul(req.flavours.len()));
        plans.push((i, req, jobs, dropped));
    }
    if fonts > compile::MAX_FONTS {
        return Err(EngineError::Unsupported(format!(
            "building {fonts} fonts in one command (at most {}); choose fewer documents or formats",
            compile::MAX_FONTS
        )));
    }
    let mut subjects = Vec::with_capacity(plans.len());
    for (i, req, jobs, _) in &plans {
        let doc = docs.get(*i).ok_or(EngineError::NoDocument)?;
        subjects.push(export_check::subject(s, doc, Build::Static { jobs, req })?);
    }
    export_check::refuse_names(&subjects)?;
    // Documents that share a folder share a sink, so their files are checked against each other.
    let outside = s.export_outside();
    let mut sinks: Vec<(std::path::PathBuf, Sink)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut reports = Vec::with_capacity(plans.len());
    for (i, req, jobs, dropped) in &plans {
        let doc = docs.get(*i).ok_or(EngineError::NoDocument)?;
        let Dest::Folder(folder) = &req.dest else { return Err(EngineError::Internal("Export All without a folder".into())) };
        let folder = compile::absolute(folder);
        let at = match sinks.iter().position(|(f, _)| *f == folder) {
            Some(at) => at,
            None => {
                sinks.push((folder.clone(), Sink::new(&req.dest, false, outside)?));
                sinks.len() - 1
            }
        };
        let (_, sink) = sinks.get_mut(at).ok_or_else(|| EngineError::Internal("Export All lost a sink".into()))?;
        let mut report = Report { skipped: dropped.clone(), ..Report::default() };
        if !jobs.is_empty() {
            let spaced = with_space(&doc.font)?;
            let font = spaced.as_ref().unwrap_or(&doc.font);
            let data = s.glyph_data_of(doc)?;
            let parts = export_split::parts(&p, font, &data, &doc.title, &[Makes::Static(jobs)])?;
            if let Some(parts) = &parts {
                parts.check(&p)?;
            }
            for at in 0..parts.as_ref().map_or(1, export_split::Parts::len) {
                let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
                compile::build(part.as_ref().unwrap_or(font), FontSource::of(doc), data.clone(), jobs, req, sink, &mut report)
                    .map_err(|e| export_check::refusal(&subjects, Some(e)))?;
            }
            if let Some(parts) = &parts {
                report.warnings.retain(|warning| !export_split::of_one_file(warning));
                report.warnings.extend(parts.warnings(&data));
                // Each file skips the same fonts.
                let mut left = Vec::new();
                for entry in report.skipped.drain(..) {
                    if !left.contains(&entry) {
                        left.push(entry);
                    }
                }
                report.skipped = left;
            }
        }
        warnings.append(&mut report.warnings);
        reports.push((doc, folder, report));
    }
    let written: usize = reports.iter().map(|(_, _, r)| r.file_count()).sum();
    if written == 0 {
        let skipped: Vec<Value> =
            reports.into_iter().flat_map(|(doc, _, r)| r.skipped.into_iter().map(move |entry| in_document(entry, doc))).collect();
        return Err(export_check::nothing_written(&subjects, &skipped));
    }
    let mut sinks: Vec<Sink> = sinks.into_iter().map(|(_, sink)| sink).collect();
    match sinks.len() {
        1 => sinks.pop().map_or(Ok(()), Sink::commit)?,
        _ => compile::commit_all(sinks)?,
    }
    let documents: Vec<Value> = reports
        .iter()
        .map(|(doc, folder, r)| {
            json!({ "title": doc.title, "documentId": doc.id, "destination": folder.to_string_lossy(), "fonts": r.fonts_json(false), "skipped": r.skipped })
        })
        .collect();
    Ok(json!({ "documents": documents, "written": written, "warnings": warnings }))
}
