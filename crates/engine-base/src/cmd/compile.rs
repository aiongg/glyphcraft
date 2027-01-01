//! Part of `cmd::compile`: what more than one area uses of it.

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::preflight::SharedCode;
use glyphcraft_compile::{AssetsRef, DataRef, Flavour, Options, woff_metadata};
use glyphcraft_container::Extras;
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_format::output;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Resolved, SourceFormat, Target};
use serde_json::{Value, json};

use super::shared::source_feature_dir;
use super::*;
use crate::params::Params;
use crate::{EngineError, work};

/// Most fonts (instances times outline formats) one command builds.
pub const MAX_FONTS: usize = 1_000;
/// Most bytes of font files one command returns in its result when it writes no files.
pub const MAX_RETURNED_BYTES: usize = 256 << 20;

/// Longest file name stem, in characters.
pub const MAX_STEM: usize = 200;

// ---------- the request ----------

/// What a container wraps the compiled font in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Plain,
    Woff,
    Woff2,
}

impl Container {
    const ALL: [Container; 3] = [Container::Plain, Container::Woff, Container::Woff2];

    pub fn name(self) -> &'static str {
        match self {
            Container::Plain => "plain",
            Container::Woff => "woff",
            Container::Woff2 => "woff2",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }

    pub fn extension(self, flavour: Flavour) -> &'static str {
        match self {
            Container::Plain => format_name(flavour),
            Container::Woff => "woff",
            Container::Woff2 => "woff2",
        }
    }

    /// `sfnt` in this container; a web container also gets `extras` ([`web_extras`]).
    pub fn wrap(self, sfnt: &[u8], extras: &Extras) -> Result<Vec<u8>> {
        use glyphcraft_container::{Error, woff, woff2};
        let wrapped = match self {
            Container::Plain => return Ok(sfnt.to_vec()),
            Container::Woff => woff::encode(sfnt, extras),
            Container::Woff2 => woff2::encode(sfnt, &woff2::Options { extras: extras.clone(), ..woff2::Options::default() }),
        };
        wrapped.map_err(|e| match e {
            Error::Unsupported { format, what } => EngineError::Unsupported(format!("{format}: {what}")),
            other => EngineError::Internal(format!("wrapping the compiled font: {other}")),
        })
    }
}

/// The version, metadata and private data of the web files of a font with the parameters
/// `params`, built from `font` ([`woff_metadata::blocks`]); nothing, and no warnings, when
/// `containers` asks for no web file.
pub fn web_extras(font: &Font, params: &glyphcraft_model::Params, containers: &[Container], warnings: &mut Vec<String>) -> Extras {
    if containers.iter().all(|c| *c == Container::Plain) {
        return Extras::default();
    }
    let mut found = Vec::new();
    let blocks = woff_metadata::blocks(font, params, glyphcraft_container::MAX_METADATA, &mut found);
    for warning in found {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    Extras { version: blocks.version, metadata: blocks.metadata, private: blocks.private }
}

/// The file extension of a plain font, and the format's name in `font.compile`.
pub fn format_name(flavour: Flavour) -> &'static str {
    match flavour {
        Flavour::TrueType => "ttf",
        Flavour::Cff => "otf",
    }
}

/// The outline format's name in `file.exportStatic` and `file.exportAll`.
pub fn outlines_name(flavour: Flavour) -> &'static str {
    match flavour {
        Flavour::TrueType => "truetype",
        Flavour::Cff => "cff",
    }
}

/// Where the files go.
#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// Nowhere: the fonts stay in memory.
    Memory,
    /// Into this folder, created when missing.
    Folder(std::path::PathBuf),
    /// To this one file.
    File(std::path::PathBuf),
}

/// The font extension of `path` (`ttf`, `otf`, `woff`, `woff2`), lower case.
fn font_extension(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    ["ttf", "otf", "woff", "woff2"].into_iter().find(|e| *e == ext)
}

impl Dest {
    /// `destination`: an existing folder, a path ending in a font extension (one file), or a
    /// folder to create.
    pub fn read(p: &Params) -> Result<Self> {
        let Some(d) = p.opt_str("destination")? else { return Ok(Dest::Memory) };
        if d.trim().is_empty() {
            return Err(p.bad("`destination` is empty"));
        }
        Ok(Self::at(std::path::PathBuf::from(d)))
    }

    /// A destination at `path`: a folder unless it ends in a font extension and is no folder.
    pub fn at(path: std::path::PathBuf) -> Self {
        if path.is_dir() || font_extension(&path).is_none() { Dest::Folder(path) } else { Dest::File(path) }
    }

    /// The extension of a one-file destination.
    pub fn extension(&self) -> Option<&'static str> {
        match self {
            Dest::File(path) => font_extension(path),
            _ => None,
        }
    }
}

/// Which instances to build.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// Every exportable static instance; the first master when the font has no static instance.
    Exportable,
    /// These instances, by name (`#n` for an unnamed one), exported or not.
    Named(Vec<String>),
    /// The exportable static instances whose name, or family and style name, the pattern
    /// matches in full.
    Pattern(glyphcraft_glyphquery::Pattern),
    /// No instance.
    None,
}

impl Pick {
    pub fn read(p: &Params, key: &str) -> Result<Self> {
        match p.get(key) {
            None | Some(Value::Bool(true)) => Ok(Pick::Exportable),
            Some(Value::Bool(false)) => Ok(Pick::None),
            Some(_) => {
                let names = p.opt_strings(key)?.unwrap_or_default();
                if names.len() > MAX_FONTS {
                    return Err(p.bad(format!("`{key}` names more than {MAX_FONTS} instances")));
                }
                Ok(Pick::Named(names.into_iter().map(str::to_string).collect()))
            }
        }
    }
}

/// One font to build, before its formats.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// The instance's name (`#n` when it has none), or the master's.
    pub label: String,
    /// "instance", "master", or "default" (the first master, for a font without instances).
    pub source: &'static str,
    pub target: Target,
}

fn instance_label(i: usize, name: &str) -> String {
    if name.is_empty() { format!("#{i}") } else { name.to_string() }
}

/// The fonts `pick` and `masters` ask for, in the font's order: instances, then masters.
pub fn jobs(font: &Font, pick: &Pick, masters: bool, p: &Params) -> Result<Vec<Job>> {
    jobs_noting(font, pick, masters, p, &mut Vec::new())
}

/// [`jobs`], adding to `skipped` (`{instance, source, reason}`) the instances Ignore out of bounds
/// instances leaves out. Only instances chosen for the user (every exportable one, or those a
/// pattern matches) are left out; an instance named by the request is built.
pub fn jobs_noting(font: &Font, pick: &Pick, masters: bool, p: &Params, skipped: &mut Vec<Value>) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    match pick {
        Pick::Exportable => {
            let statics: Vec<(usize, &glyphcraft_model::Instance)> = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).collect();
            if statics.is_empty() && !masters {
                let m = font.default_master()?;
                jobs.push(Job { label: m.name.clone(), source: "default", target: Target::Master(m.id.clone()) });
            }
            for (i, inst) in statics.into_iter().filter(|(_, inst)| inst.makes_static_font()) {
                jobs.push(Job { label: instance_label(i, &inst.name), source: "instance", target: Target::Instance(i) });
            }
        }
        Pick::Named(names) => {
            for name in names {
                // A variable font setting may share its name with a static instance: the instance is meant.
                let called = |statics: bool| {
                    font.instances.iter().enumerate().find(|(i, inst)| inst.kind.is_none() == statics && instance_label(*i, &inst.name) == *name)
                };
                let Some((i, inst)) = called(true).or_else(|| called(false)) else {
                    return Err(p.bad(format!("the font has no instance named `{name}`")));
                };
                if inst.kind.is_some() {
                    return Err(p.bad(format!("`{name}` is a variable font setting, not a static instance")));
                }
                if !jobs.iter().any(|j: &Job| j.target == Target::Instance(i)) {
                    let same =
                        font.instances.iter().enumerate().filter(|(i, inst)| inst.kind.is_none() && instance_label(*i, &inst.name) == *name).count();
                    if same > 1 {
                        let why = format!("{same} instances have this name; the first is built, the others are not");
                        skipped.push(json!({ "instance": name, "source": "instance", "reason": why }));
                    }
                    jobs.push(Job { label: name.clone(), source: "instance", target: Target::Instance(i) });
                }
            }
        }
        Pick::Pattern(pattern) => {
            for (i, inst) in font.instances.iter().enumerate().filter(|(_, i)| i.makes_static_font()) {
                if super::compile_select::instance_matches(font, i, inst, pattern) {
                    jobs.push(Job { label: instance_label(i, &inst.name), source: "instance", target: Target::Instance(i) });
                }
            }
            if jobs.is_empty() {
                return Err(p.bad(format!("no exportable instance matches `instances` \"{}\"", pattern.source())));
            }
        }
        Pick::None => {}
    }
    if matches!(pick, Pick::Exportable | Pick::Pattern(_)) {
        let chosen: Vec<usize> = jobs.iter().filter_map(|j| if let Target::Instance(i) = &j.target { Some(*i) } else { None }).collect();
        let dropped = glyphcraft_interp::instance::out_of_bounds(font, &chosen);
        jobs.retain(|job| {
            let Target::Instance(i) = &job.target else { return true };
            let Some((_, why)) = dropped.iter().find(|(d, _)| d == i) else { return true };
            skipped.push(json!({ "instance": job.label, "source": job.source, "reason": why }));
            false
        });
    }
    if masters {
        jobs.extend(font.masters.iter().map(|m| Job { label: m.name.clone(), source: "master", target: Target::Master(m.id.clone()) }));
    }
    // As fontmake: a designspace without axes that states a location is refused; otherwise its
    // masters build, and its instances only when it has one source. A font saved as a
    // designspace from another format keeps no document and states no location.
    let interpolates = jobs.iter().any(|j| j.source == "instance");
    if let Some(why) = super::instance::without_axes(font, interpolates, false) {
        return Err(p.bad(why));
    }
    Ok(jobs)
}

/// What every export and compile command reads besides its selection.
pub struct Request {
    pub flavours: Vec<Flavour>,
    pub containers: Vec<Container>,
    pub options: Options,
    pub dest: Dest,
    /// The destination is one file and no instance was named: build the first font that can be
    /// built and skip the rest.
    pub first_only: bool,
    /// The user's trusted ttfautohint program (`crate::external_autohint::trusted`).
    pub autohinter: Option<String>,
    /// The folders and names of the files (`outputLayout`, `nameBy`).
    pub naming: super::compile_select::Naming,
    /// Save as TrueType and Webfont Formats choose the files of their instance. Off for the fonts
    /// of a collection, which all have its format, and for a preview.
    pub instance_outputs: bool,
    /// `strict`: an instance whose glyphs cannot be interpolated stops the build instead of being
    /// skipped.
    pub strict: bool,
}

impl Request {
    pub fn fonts(&self, jobs: usize) -> usize {
        jobs.saturating_mul(self.flavours.len())
    }

    /// The file the font of `job`, `stem` and `flavour` is written to, relative to the destination
    /// folder: in the flat layout, with both outline flavours each has a subfolder named by its
    /// extension; in the by-format layout, each kind of font has the folder fontmake gives it.
    pub fn file_name(&self, job: &Job, stem: &str, flavour: Flavour, container: Container) -> String {
        use super::compile_select::{OutputLayout, by_format_folder, static_folder};
        let ext = container.extension(flavour);
        match self.naming.layout {
            OutputLayout::ByFormat => format!("{}/{stem}.{ext}", by_format_folder(static_folder(job), format_name(flavour))),
            OutputLayout::Flat if self.flavours.len() > 1 || self.naming.split_outlines => format!("{}/{stem}.{ext}", format_name(flavour)),
            OutputLayout::Flat => format!("{stem}.{ext}"),
        }
    }

    /// The outline formats and containers of `job`'s files: the request's, or what its Save as
    /// TrueType and Webfont Formats parameters say ([`crate::export_steps::instance_outputs`]).
    /// The error says why the one file asked for cannot be written.
    pub fn outputs(&self, font: &Font, job: &Job, warnings: &mut Vec<String>) -> std::result::Result<(Vec<Flavour>, Vec<Container>), String> {
        if !self.instance_outputs {
            return Ok((self.flavours.clone(), self.containers.clone()));
        }
        let (flavours, containers) = crate::export_steps::instance_outputs(font, job, &self.flavours, &self.containers, warnings);
        if matches!(self.dest, Dest::File(_)) && (flavours != self.flavours || containers != self.containers) {
            return Err(
                "its Save as TrueType or Webfont Formats parameter asks for other files than the one to write: give a folder as the destination"
                    .into(),
            );
        }
        Ok((flavours, containers))
    }

    /// `name` inside the job's Export Folder; a one-file destination is written where it says.
    pub fn placed(&self, folder: Option<&std::path::Path>, name: String) -> String {
        match folder {
            Some(folder) if !matches!(self.dest, Dest::File(_)) => crate::export_steps::in_folder(folder, &name),
            _ => name,
        }
    }
}

/// The family name glyphsLib gives a Glyphs source without one.
const UNNAMED_GLYPHS_FAMILY: &str = "Unnamed font";

/// The name of the UFO a master of a designspace is read from, without its extension: what fontmake names the
/// master's font by. `None` for a layer of another master's UFO, where UFOs in several folders share the name, and in
/// any other source.
fn master_ufo_stem(font: &Font, target: &Target, format: SourceFormat) -> Option<String> {
    let Target::Master(id) = target else { return None };
    let master = font.masters.iter().find(|m| m.id == *id).filter(|_| format == SourceFormat::Designspace)?;
    let stem = ufo_stem(master)?;
    // File systems that ignore case hold one file of the two names.
    let shared = font.masters.iter().filter(|m| m.id != *id).filter_map(ufo_stem).any(|other| other.to_lowercase() == stem.to_lowercase());
    (!shared).then(|| stem.to_string())
}

/// The name of the UFO `master` is the main source of, without its folder and extension.
fn ufo_stem(master: &glyphcraft_model::Master) -> Option<&str> {
    use glyphcraft_model::Family;
    if master.extra.get(Family::Designspace, "layer").is_some() {
        return None;
    }
    let path = master.extra.get(Family::Designspace, "filename")?.as_str()?;
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    (!stem.trim().is_empty()).then_some(stem)
}

/// The file name stem of a font: its `fileName` parameter as written (unless `postscript_names`),
/// else the UFO's name for a master of a designspace ([`master_ufo_stem`], with `ufo_names`),
/// else its PostScript name
/// with the text tokens of the names expanded in the context of `font` (the source `resolved`
/// comes from), else family and style; characters that cannot be in a file name are dropped. A missing family name is
/// glyphsLib's `Unnamed font` for a Glyphs source (fontmake then writes `Unnamedfont-Regular`),
/// else `source`, the document's file name without extension.
pub fn stem(font: &Font, target: &Target, resolved: &Resolved, options: &Options, source: &str, naming: super::compile_select::Naming) -> String {
    let source = if matches!(resolved.format, SourceFormat::Glyphs | SourceFormat::GlyphsPackage) { UNNAMED_GLYPHS_FAMILY } else { source };
    let wanted = resolved
        .params
        .get("fileName")
        .filter(|_| !naming.postscript_names)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| master_ufo_stem(font, target, resolved.format).filter(|_| naming.ufo_names))
        .or_else(|| glyphcraft_compile::plan::file_stem(Some(font), resolved, options, source))
        .unwrap_or_else(|| {
            let named = glyphcraft_compile::plan::with_expanded_names(Some(font), resolved);
            let family = if named.family_name.trim().is_empty() { source } else { named.family_name.as_str() };
            format!("{family}-{}", named.style_name)
        });
    file_stem_of(&wanted)
}

/// `wanted` as a file name stem: without the characters that cannot be in a file name, `font` when nothing is left.
pub fn file_stem_of(wanted: &str) -> String {
    let clean: String =
        wanted.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).take(MAX_STEM).collect();
    let clean = clean.trim().trim_start_matches('.');
    if clean.is_empty() { "font".to_string() } else { clean.to_string() }
}

// ---------- building ----------

/// One file built.
pub struct FileOut {
    pub name: String,
    pub container: Container,
    pub bytes: usize,
    pub path: Option<std::path::PathBuf>,
    /// The file itself, when it was not written.
    pub data: Option<Vec<u8>>,
}

/// One font built, in every container asked for.
pub struct FontOut {
    pub job: Job,
    pub flavour: Flavour,
    pub glyph_order: Vec<String>,
    pub warnings: Vec<String>,
    pub files: Vec<FileOut>,
}

/// What a build did.
#[derive(Default)]
pub struct Report {
    pub fonts: Vec<FontOut>,
    pub skipped: Vec<Value>,
    pub warnings: Vec<String>,
    /// The feature code the first font built with code compiled (`features.debugFile`).
    pub feature_code: Option<String>,
    /// How many files [`check`] found the build would write.
    pub planned: usize,
    /// The names of those files, for [`same_file_name`].
    pub names: std::collections::HashSet<String>,
}

impl Report {
    pub fn file_count(&self) -> usize {
        self.fonts.iter().map(|f| f.files.len()).sum()
    }

    pub fn fonts_json(&self, with_data: bool) -> Vec<Value> {
        self.fonts.iter().map(|f| font_json(f, with_data)).collect()
    }
}

pub fn skip(job: &Job, reason: &str) -> Value {
    json!({ "instance": job.label, "source": job.source, "reason": reason })
}

/// [`skip`] of a job with a fault that has to be repaired first, marked as an error.
fn skip_failed(job: &Job, reason: &str) -> Value {
    let mut entry = skip(job, reason);
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("error".into(), json!(true));
    }
    entry
}

/// `entry` marked as an error: the font was asked for and cannot be made as it should be. `key` tells what is wrong with it as
/// `what`, and `files` are those it would have, `(name, container)`.
pub fn as_error(mut entry: Value, key: &str, what: Value, files: impl Iterator<Item = (String, Container)>) -> Value {
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("error".into(), json!(true));
        entry.insert(key.into(), what);
        entry.insert("files".into(), json!(files.map(|(name, c)| json!({ "name": name, "container": c.name() })).collect::<Vec<_>>()));
    }
    entry
}

/// Most shared code points the reason of a skipped font spells out.
const MAX_SHARED_IN_REASON: usize = 8;

/// The entry of `skipped` of a font two of whose glyphs share a code point: an error ([`as_error`]) that names every such pair.
pub fn skip_shared(label: &str, source: &str, shared: &[SharedCode], files: impl Iterator<Item = (String, Container)>) -> Value {
    let text = |shared: &SharedCode| glyphcraft_compile::CompileError::from(shared.clone()).to_string();
    let mut reason = shared.iter().take(MAX_SHARED_IN_REASON).map(text).collect::<Vec<_>>().join("; ");
    if shared.len() > MAX_SHARED_IN_REASON {
        reason.push_str(&format!("; and {} more", shared.len() - MAX_SHARED_IN_REASON));
    }
    reason.push_str(": take the code from one of the two");
    let codepoints: Vec<Value> = shared.iter().map(|s| json!({ "codepoint": s.codepoint, "glyphs": [s.first, s.second] })).collect();
    as_error(json!({ "instance": label, "source": source, "reason": reason }), "codepoints", json!(codepoints), files)
}

/// Every code point two glyphs of the static font share that is made from `resolved` of `font` with `options`, when `e` says
/// that there is one; `None` for another error.
pub fn shared_codes(e: &EngineError, font: &Font, resolved: &Resolved, options: &Options) -> Option<Vec<SharedCode>> {
    let EngineError::Compile(glyphcraft_compile::CompileError::DuplicateCodepoint { codepoint, first, second }) = e else { return None };
    let all = glyphcraft_compile::left_out::shared_codes(font, resolved.clone(), options).unwrap_or_default();
    // A step of the compile that gives glyphs their code points by itself.
    let found = || vec![SharedCode { codepoint: *codepoint, first: first.clone(), second: second.clone() }];
    Some(if all.is_empty() { found() } else { all })
}

/// Whether `e` says that the layers of a glyph cannot be interpolated, which stops a strict build.
pub fn is_incompatible(e: &glyphcraft_compile::CompileError) -> bool {
    matches!(e, glyphcraft_compile::CompileError::Interp(glyphcraft_interp::InterpError::Incompatible { .. }))
}

/// [`skip`] of a job of `font` that could not be interpolated: with the glyphs that keep it from
/// being, when that is why. `font` is the job's source, `options` those it is built with.
fn skip_interpolated(job: &Job, e: &glyphcraft_compile::CompileError, font: &Font, options: &Options) -> Value {
    use glyphcraft_compile::CompileError;
    let mut skipped = skip(job, &format!("it cannot be interpolated: {e}"));
    if let (CompileError::Interp(glyphcraft_interp::InterpError::Incompatible { .. }), Some(entry)) = (e, skipped.as_object_mut()) {
        let glyphs = super::export_check::skipped_glyphs(font, job, options);
        if !glyphs.is_empty() {
            entry.insert("glyphs".into(), json!(glyphs));
        }
    }
    skipped
}

fn font_json(f: &FontOut, with_data: bool) -> Value {
    let files: Vec<Value> = f
        .files
        .iter()
        .map(|file| {
            let mut v = json!({ "name": file.name, "container": file.container.name(), "bytes": file.bytes });
            if let (Some(path), Value::Object(m)) = (&file.path, &mut v) {
                m.insert("path".into(), json!(path.to_string_lossy()));
            }
            if let (true, Some(data), Value::Object(m)) = (with_data, &file.data, &mut v) {
                m.insert("dataBase64".into(), json!(base64::engine::general_purpose::STANDARD.encode(data)));
            }
            v
        })
        .collect();
    let mut out = json!({
        "instance": f.job.label, "source": f.job.source, "format": format_name(f.flavour), "outlines": outlines_name(f.flavour),
        "glyphs": f.glyph_order.len(), "warnings": f.warnings, "files": files,
    });
    // Two instances can have one name.
    if let (Target::Instance(i), Value::Object(m)) = (&f.job.target, &mut out) {
        m.insert("instanceIndex".into(), json!(i));
    }
    out
}

/// Where built files go while a command runs.
pub enum Sink {
    /// Kept in memory; `bytes` counts what is kept, at most `limit`.
    Memory { bytes: usize, keep: bool, limit: usize },
    #[cfg(not(target_arch = "wasm32"))]
    Disk(Stage),
}

impl Sink {
    /// A sink for `dest`. `keep`: hold the files of a memory build (for the result), or only
    /// count them.
    /// `outside`: files may land outside a destination folder where an Export Folder parameter
    /// climbs out of it ([`crate::Session::export_outside`]).
    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    pub fn new(dest: &Dest, keep: bool, outside: bool) -> Result<Self> {
        match dest {
            Dest::Memory => Ok(Sink::Memory { bytes: 0, keep, limit: MAX_RETURNED_BYTES }),
            #[cfg(not(target_arch = "wasm32"))]
            Dest::Folder(path) => Ok(Sink::Disk(Stage::new(path.clone(), false, outside))),
            #[cfg(not(target_arch = "wasm32"))]
            Dest::File(path) => Ok(Sink::Disk(Stage::new(path.clone(), true, outside))),
            #[cfg(target_arch = "wasm32")]
            _ => Err(EngineError::Unsupported("writing to a path in the browser; omit `destination` to get the fonts in the result".into())),
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    pub fn put(&mut self, name: String, container: Container, data: Vec<u8>, warnings: &mut Vec<String>) -> Result<FileOut> {
        let bytes = data.len();
        match self {
            Sink::Memory { bytes: total, keep, limit } => {
                if !*keep {
                    return Ok(FileOut { name, container, bytes, path: None, data: None });
                }
                *total = total.saturating_add(bytes);
                if *total > *limit {
                    return Err(EngineError::Unsupported(if *limit == MAX_RETURNED_BYTES {
                        format!("returning more than {} MB of fonts in one result; give a `destination` to write them to files", *limit >> 20)
                    } else {
                        format!("packing more than {} MB of fonts of one format into a collection; build fewer instances into it", *limit >> 20)
                    }));
                }
                Ok(FileOut { name, container, bytes, path: None, data: Some(data) })
            }
            #[cfg(not(target_arch = "wasm32"))]
            Sink::Disk(stage) => {
                let path = stage.put(&name, &data, warnings)?;
                Ok(FileOut { name, container, bytes, path: Some(path), data: None })
            }
        }
    }

    /// Whether the file `name` (relative to the destination) lands outside the destination folder,
    /// and whether that is refused.
    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    fn outside(&self, name: &str) -> (bool, bool) {
        match self {
            Sink::Memory { .. } => (false, false),
            #[cfg(not(target_arch = "wasm32"))]
            Sink::Disk(stage) => {
                let out = stage.outside(name);
                (out, out && !stage.outside_allowed)
            }
        }
    }

    /// Why a font whose files are `names` (relative to the destination) may not be written: the
    /// first one its Export Folder puts outside the destination, where that is refused.
    pub fn refusal(&self, mut names: impl Iterator<Item = String>) -> Option<String> {
        names.find(|name| self.outside(name).1).map(|name| {
            format!("the Export Folder parameter puts {name} outside the export destination; only an export run in the app may write there")
        })
    }

    /// [`Sink::put`] of a file an Export Folder may have placed: one written outside the
    /// destination is named in a warning.
    pub fn put_placed(&mut self, name: String, container: Container, data: Vec<u8>, warnings: &mut Vec<String>) -> Result<FileOut> {
        let outside = self.outside(&name).0;
        let file = self.put(name, container, data, warnings)?;
        if outside {
            let at = file.path.as_ref().map_or_else(|| file.name.clone(), |p| p.to_string_lossy().into_owned());
            warnings.push(format!("{at} is written outside the export destination, as the Export Folder parameter asks"));
        }
        Ok(file)
    }

    /// Moves the staged files into place.
    pub fn commit(self) -> Result<()> {
        match self {
            Sink::Memory { .. } => Ok(()),
            #[cfg(not(target_arch = "wasm32"))]
            Sink::Disk(stage) => {
                work::check()?;
                stage.commit()
            }
        }
    }
}

/// Where a font that is built comes from. An open document's is [`FontSource::of`].
#[derive(Clone, Copy)]
pub struct FontSource<'a> {
    /// The document's title (its file name without extension), which names the files of a font without a family name (a
    /// Glyphs source's are named as glyphsLib names them, see [`stem`]).
    pub title: &'a str,
    /// Its file, beside which linked files and included feature files are found.
    pub path: Option<&'a std::path::Path>,
    /// The included files changed in the document and not written yet, which are read in place of the files.
    pub include_texts: &'a glyphcraft_fea::IncludeTexts,
}

impl<'a> FontSource<'a> {
    pub fn of(doc: &'a crate::DocState) -> Self {
        Self { title: &doc.title, path: doc.path.as_deref(), include_texts: doc.changed_includes() }
    }
}

/// Builds `jobs` of `font`, which comes from `source`, into `sink`, adding to `report`. `data` is the
/// document's glyph data, which gives production names and categories.
#[allow(clippy::too_many_arguments)]
pub fn build(
    font: &Font,
    source: FontSource<'_>,
    data: Arc<GlyphData>,
    jobs: &[Job],
    req: &Request,
    sink: &mut Sink,
    report: &mut Report,
) -> Result<()> {
    build_with(font, source, data, jobs, req, sink, report, None, None)
}

/// What a check says when a font gets the file name of one before it, whose file the export would
/// replace. `named`: the names so far; some file systems ignore case.
pub fn same_file_name(named: &mut std::collections::HashSet<String>, name: String) -> Option<String> {
    (!named.insert(name.to_lowercase()))
        .then(|| format!("two fonts get the file name {name}: the export keeps the later one (give instances a fileName parameter to keep both)"))
}

/// A step that rewrites each compiled font of a job and format before it is written.
pub type Rewrite<'a> = &'a dyn Fn(&Job, Flavour, Vec<u8>) -> Result<Vec<u8>>;

/// [`build`], with `rewrite` run on each compiled font. With `found` it checks the jobs instead of
/// building them ([`check`]).
#[allow(clippy::too_many_arguments)]
pub fn build_with(
    font: &Font,
    source: FontSource<'_>,
    data: Arc<GlyphData>,
    jobs: &[Job],
    req: &Request,
    sink: &mut Sink,
    report: &mut Report,
    rewrite: Option<Rewrite<'_>>,
    mut found: Option<&mut super::export_check::Problems>,
) -> Result<()> {
    let path = source.path;
    font.check()?;
    let linked = crate::export_steps::linked(font, path, &data, &mut report.warnings)?;
    // A `[]` layer takes the place of its master layer, for the anchors as for the drawing.
    let plain = glyphcraft_model::alternates::in_plain_form(&linked);
    let filtered = glyphcraft_compile::source_filters::apply(plain.as_ref().unwrap_or(&linked), &mut report.warnings)?;
    let font: &Font = &filtered;
    let ctx = crate::export_steps::StepContext { data: &data };
    let include_texts = source.include_texts.clone();
    let mut options = Options { glyph_data: DataRef(Some(data.clone())), include_texts, ..req.options.clone() };
    // A project compile has set its include folder already (its feature file's folder), and a
    // request may have (`compile_request`: the source's folder or `features.includeDir`).
    if options.project.is_none() && options.feature_dir.is_none() {
        source_includes(&mut options, path, source.include_texts);
    }
    let prepared = glyphcraft_compile::prepare_source(font, &mut report.warnings);
    if found.is_none() {
        // The progress counts files.
        work::plan(jobs.len().saturating_mul(req.flavours.len()).saturating_mul(req.containers.len()));
    }
    let whole = font;
    let mut folds = crate::astray::Folds::default();
    let already = report.fonts.len();
    // Why the first font whose feature code has errors is not made: the others are, unless there are none.
    let mut code_error: Option<EngineError> = None;
    'jobs: for job in jobs {
        work::check()?;
        if req.first_only && (!report.fonts.is_empty() || report.planned > 0) {
            report.skipped.push(skip(job, "the destination is one file: give a folder to export every instance"));
            continue;
        }
        folds.add_static(whole, &prepared, &job.target, &options);
        // Propagation reads the job's source as stored; the drawing reads it prepared.
        let crate::export_steps::JobFonts { source: job_source, drawn } =
            match crate::export_steps::job_fonts(whole, &prepared, job, &options, &ctx, &mut report.warnings)? {
                Ok(fonts) => fonts,
                Err(e) => {
                    if req.strict && is_incompatible(&e) {
                        let Some(found) = found.as_deref_mut() else { return Err(e.into()) };
                        super::export_check::add_incompatible(found, whole, whole, job, &options, e);
                        continue;
                    }
                    report.skipped.push(skip_interpolated(job, &e, whole, &options));
                    continue;
                }
            };
        let font: &Font = &job_source;
        let resolved = glyphcraft_compile::drawing::resolve(&drawn, &job.target)?;
        let job_options = glyphcraft_compile::with_instance_feature_axes(&options, whole, &job.target);
        let stem = stem(font, &job.target, &resolved, &options, source.title, req.naming);
        let folder = match crate::export_steps::export_folder(&resolved, &options) {
            Ok(folder) => folder,
            Err(e) => {
                report.skipped.push(skip(job, &e.to_string()));
                continue;
            }
        };
        let (flavours, containers) = match req.outputs(whole, job, &mut report.warnings) {
            Ok(outputs) => outputs,
            Err(reason) => {
                report.skipped.push(skip(job, &reason));
                continue;
            }
        };
        let names = |flavour: Flavour, container: Container| req.placed(folder.as_deref(), req.file_name(job, &stem, flavour, container));
        let files = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| (f, c)));
        if let Some(reason) = sink.refusal(files.map(|(f, c)| names(f, c))) {
            report.skipped.push(skip(job, &reason));
            continue;
        }
        if let Some(found) = found.as_deref_mut() {
            let files = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| (f, c)));
            report.warnings.extend(files.filter_map(|(f, c)| same_file_name(&mut report.names, names(f, c))));
            let mut written = flavours.len();
            for &flavour in &flavours {
                work::check()?;
                let e = match glyphcraft_compile::plan::plan_resolved_from(font, resolved.clone(), flavour, job_options.as_ref()) {
                    Ok(mut plan) => {
                        report.warnings.append(&mut plan.warnings);
                        continue;
                    }
                    Err(e) => EngineError::from(e),
                };
                if matches!(e, EngineError::Cancelled) {
                    return Err(e);
                }
                match shared_codes(&e, font, &resolved, job_options.as_ref()) {
                    Some(shared) => {
                        super::export_check::add_shared(found, Some(&job.label), &shared);
                        written = written.saturating_sub(1);
                    }
                    None => super::export_check::add_error(found, whole, Some(job), &e),
                }
            }
            report.planned = report.planned.saturating_add(written.saturating_mul(containers.len()));
            continue;
        }
        let build_one = |flavour: Flavour, web_container: bool| -> Result<glyphcraft_compile::Compiled> {
            let web_options;
            let options = if web_container {
                web_options = Options { web_container, ..job_options.as_ref().clone() };
                &web_options
            } else {
                job_options.as_ref()
            };
            let mut compiled = glyphcraft_compile::compile_resolved_from(font, resolved.clone(), flavour, options)?;
            if flavour == Flavour::TrueType
                && let Some(external) =
                    crate::external_autohint::External::wanted(font, &resolved, job_options.hinting.autohint, req.autohinter.as_deref())
            {
                match external.and_then(|external| external.run(&compiled.bytes)) {
                    Ok(bytes) => compiled.bytes = bytes,
                    Err(e) => compiled.warnings.push(format!(
                        "the TTFAutohint binary path parameter asks for an autohinter that did not hint the font: {e}; the built-in TrueType autohinter's result was written"
                    )),
                }
            }
            if let Some(rewrite) = rewrite {
                compiled.bytes = rewrite(job, flavour, std::mem::take(&mut compiled.bytes))?;
            }
            Ok(compiled)
        };
        let extras = web_extras(whole, &resolved.params, &containers, &mut report.warnings);
        for &flavour in &flavours {
            work::check()?;
            let mut built = ByContainer::new(glyphcraft_compile::export_params::differs_by_container(&resolved.params));
            let mut files = Vec::with_capacity(containers.len());
            // The containers whose font has a code point on two glyphs. The other files are written.
            let mut refused: Option<(Vec<SharedCode>, Vec<Container>)> = None;
            for &container in &containers {
                let one = match built.get(container, |web| build_one(flavour, web)) {
                    Ok(made) => made,
                    // Every format has the same code, so no file of this font is made yet.
                    Err(e @ EngineError::Compile(glyphcraft_compile::CompileError::Features(_))) if files.is_empty() => {
                        report.skipped.push(skip_failed(job, &super::export_check::told(whole, job, &e)));
                        code_error.get_or_insert(e);
                        continue 'jobs;
                    }
                    Err(e) => {
                        let Some(shared) = shared_codes(&e, font, &resolved, job_options.as_ref()) else { return Err(e) };
                        refused.get_or_insert((shared, Vec::new())).1.push(container);
                        continue;
                    }
                };
                let data = container.wrap(&one.bytes, &extras)?;
                files.push(sink.put_placed(names(flavour, container), container, data, &mut report.warnings)?);
            }
            if let Some((shared, containers)) = refused {
                let files = containers.into_iter().map(|c| (names(flavour, c), c));
                report.skipped.push(skip_shared(&job.label, job.source, &shared, files));
            }
            let Some((mut compiled, warnings)) = built.finish() else { continue };
            if report.feature_code.is_none() {
                report.feature_code = compiled.feature_code.take();
            }
            let made = files.len();
            report.fonts.push(FontOut { job: job.clone(), flavour, glyph_order: compiled.glyph_order, warnings, files });
            work::advance(made, &job.label);
        }
    }
    if let Some(e) = code_error.filter(|_| report.fonts.len() == already) {
        return Err(e);
    }
    folds.before(&mut report.warnings);
    Ok(())
}

/// The compiles of one font: one for all its containers, or, when its parameters tell web
/// containers from plain files ([`glyphcraft_compile::export_params::differs_by_container`]), one
/// for each kind asked for.
pub struct ByContainer {
    split: bool,
    /// What was compiled, the plain files' first.
    built: [Option<glyphcraft_compile::Compiled>; 2],
}

impl ByContainer {
    pub fn new(split: bool) -> Self {
        Self { split, built: [None, None] }
    }

    /// The font for `container`, made by `make` (told whether it is for a web container) the
    /// first time.
    pub fn get(
        &mut self,
        container: Container,
        make: impl FnOnce(bool) -> Result<glyphcraft_compile::Compiled>,
    ) -> Result<&glyphcraft_compile::Compiled> {
        let web = self.split && container != Container::Plain;
        let [plain, web_font] = &mut self.built;
        let slot = if web { web_font } else { plain };
        match slot {
            Some(built) => Ok(built),
            None => Ok(slot.insert(make(web)?)),
        }
    }

    /// The first compile and the warnings of all, each once; `None` when nothing was compiled.
    pub fn finish(self) -> Option<(glyphcraft_compile::Compiled, Vec<String>)> {
        let mut built = self.built.into_iter().flatten();
        let mut first = built.next()?;
        let mut warnings = std::mem::take(&mut first.warnings);
        for other in built {
            for w in other.warnings {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
        }
        Some((first, warnings))
    }
}

// ---------- staging files on disk ----------

/// Files written under temporary names, renamed into place by [`Stage::commit`]. Dropping a stage
/// that was not committed removes its temporary files and the folders it created.
#[cfg(not(target_arch = "wasm32"))]
pub struct Stage {
    /// Absolute, without `.` or `..`, so that an Export Folder's `..` climbs out of the folder the
    /// user named whatever text named it.
    root: std::path::PathBuf,
    /// `root` is the one file to write, not a folder.
    single: bool,
    /// Files may land outside `root` ([`Sink::new`]).
    outside_allowed: bool,
    /// (temporary, final) paths.
    staged: Vec<(std::path::PathBuf, std::path::PathBuf)>,
    /// Index into `staged` by [`same_file_key`](super::file_io::same_file_key) of the final path, so a repeated name is found
    /// without comparing it with every staged file.
    by_output: std::collections::HashMap<String, usize>,
    /// Folders this stage created, outermost first.
    pub made: Vec<std::path::PathBuf>,
    /// The font folder of design apps: where it is missing, no export makes it or a folder in it.
    never: Option<std::path::PathBuf>,
}

/// `path` from the root of the file system, with `.` dropped and `..` taking off the folder before
/// it (by the text, as the Export Folder's `..` is read). Left as given when the working folder
/// is unknown.
pub fn absolute(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let Ok(full) = std::path::absolute(path) else { return path.to_path_buf() };
    let mut out = std::path::PathBuf::new();
    for c in full.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// The folder that holds `path`.
#[cfg(not(target_arch = "wasm32"))]
fn folder_of(path: &std::path::Path) -> std::path::PathBuf {
    path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new(".")).to_path_buf()
}

/// Whether `path` is `folder` or lies in it, as the disk has them: links are followed as far as the two are there, and
/// case counts for nothing, since many disks take two such names for one folder.
#[cfg(not(target_arch = "wasm32"))]
fn lies_in(path: &std::path::Path, folder: &std::path::Path) -> bool {
    let parts = |path: &std::path::Path| {
        let real = path.ancestors().find_map(|base| Some(base.canonicalize().ok()?.join(path.strip_prefix(base).ok()?)));
        real.as_deref().unwrap_or(path).components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>()
    };
    parts(path).starts_with(&parts(folder))
}

/// How many names [`scratch_path`] tries before giving up.
#[cfg(not(target_arch = "wasm32"))]
const SCRATCH_TRIES: usize = 16;

/// A path in `dir` for a temporary file of an export. The name never depends on the final file name, so two long
/// names cannot shorten to the same one.
#[cfg(not(target_arch = "wasm32"))]
fn scratch_path(dir: &std::path::Path) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".glyphcraft-export-{}-{n}.tmp", std::process::id()))
}

/// Creates a new temporary file in `dir`, never opening one that exists.
#[cfg(not(target_arch = "wasm32"))]
fn create_scratch(dir: &std::path::Path) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    for _ in 0..SCRATCH_TRIES {
        let path = scratch_path(dir);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
}

#[cfg(not(target_arch = "wasm32"))]
impl Stage {
    pub fn new(root: std::path::PathBuf, single: bool, outside_allowed: bool) -> Self {
        let never = super::export_setup::system_folder();
        let (staged, by_output, made) = (Vec::new(), std::collections::HashMap::new(), Vec::new());
        Self { root: absolute(&root), single, outside_allowed, staged, by_output, made, never }
    }

    /// Where the file `name` (relative to the destination folder) goes. `..` (an Export Folder
    /// above the destination) is resolved here, so no folder is created on the way up.
    fn target(&self, name: &str) -> std::path::PathBuf {
        if self.single {
            return self.root.clone();
        }
        name.split('/').fold(self.root.clone(), |mut p, part| {
            match part {
                ".." => {
                    p.pop();
                }
                "" | "." => {}
                part => p.push(part),
            }
            p
        })
    }

    /// Whether the file `name` lands outside the destination folder.
    fn outside(&self, name: &str) -> bool {
        !self.single && !self.target(name).starts_with(&self.root)
    }

    pub fn put(&mut self, name: &str, bytes: &[u8], warnings: &mut Vec<String>) -> Result<std::path::PathBuf> {
        use std::io::Write as _;
        let target = self.target(name);
        if !self.outside_allowed && self.outside(name) {
            return Err(EngineError::Io(format!("{} is outside the export destination {}", target.display(), self.root.display())));
        }
        output::check_clobber(&target)?;
        // The names are compared as text above; a folder link on the way can still lead out of
        // the automation write root.
        crate::file_access::check_write(&target).map_err(|e| EngineError::Io(format!("cannot write {}: {e}", target.display())))?;
        glyphcraft_format::includes::check(&target, bytes).map_err(|e| EngineError::Io(format!("cannot write {}: {e}", target.display())))?;
        let key = super::file_io::same_file_key(&target);
        let earlier = self.by_output.get(&key).copied();
        if let Some((tmp, _)) = earlier.and_then(|i| self.staged.get(i)) {
            if !output::diverted(&target) {
                let _ = std::fs::remove_file(tmp);
            }
            warnings.push(format!(
                "two fonts are written to {}: the later one is kept (give instances a fileName parameter to keep both)",
                target.display()
            ));
        }
        if target.file_name().is_none() {
            return Err(EngineError::Io(format!("{} is not a file path", target.display())));
        }
        let dir = folder_of(&target);
        self.make_dir(&dir)?;
        let cannot = |e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", target.display()));
        let tmp = if output::diverted(&target) {
            output::plan_write(&target, bytes)?;
            target.clone()
        } else {
            let (tmp, mut f) = create_scratch(&dir).map_err(cannot)?;
            let written = f.write_all(bytes).and_then(|()| f.sync_all());
            drop(f);
            if let Err(e) = written {
                let _ = std::fs::remove_file(&tmp);
                if let Some(i) = earlier {
                    self.forget(i);
                }
                return Err(cannot(e));
            }
            tmp
        };
        match earlier.and_then(|i| self.staged.get_mut(i)) {
            Some(slot) => *slot = (tmp, target.clone()),
            None => {
                self.by_output.insert(key, self.staged.len());
                self.staged.push((tmp, target.clone()));
            }
        }
        Ok(target)
    }

    /// Drops staged file `i`, whose temporary file is gone.
    fn forget(&mut self, i: usize) {
        if i < self.staged.len() {
            self.staged.remove(i);
        }
        self.reindex();
    }

    /// Rebuilds [`Self::by_output`] after `staged` changed other than at its end.
    fn reindex(&mut self) {
        self.by_output = self.staged.iter().enumerate().map(|(i, (_, target))| (super::file_io::same_file_key(target), i)).collect();
    }

    /// Creates `dir` and the folders above it that are missing, remembering each.
    fn make_dir(&mut self, dir: &std::path::Path) -> Result<()> {
        if output::is_dir(dir) {
            return Ok(());
        }
        if let Some(never) = self.never.as_deref().filter(|never| !output::is_dir(never) && lies_in(dir, never)) {
            let (dir, never) = (dir.display(), never.display());
            return Err(EngineError::Io(format!("cannot create {dir}: an export never makes the font folder of design apps, {never}")));
        }
        let missing: Vec<&std::path::Path> = dir.ancestors().take_while(|d| !d.as_os_str().is_empty() && !d.exists() && !output::is_dir(d)).collect();
        for d in missing.into_iter().rev() {
            match output::create_dir(d) {
                Ok(()) => self.made.push(d.to_path_buf()),
                // Another build into the same folder made it meanwhile.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && output::is_dir(d) => {}
                Err(e) => return Err(EngineError::Io(format!("cannot create {}: {e}", d.display()))),
            }
        }
        if !output::is_dir(dir) {
            return Err(EngineError::Io(format!("{} is not a folder", dir.display())));
        }
        Ok(())
    }

    pub fn commit(mut self) -> Result<()> {
        self.check()?;
        swap(std::slice::from_mut(&mut self))?;
        self.made.clear();
        Ok(())
    }

    /// Refuses, before anything moves, a final path that cannot take a file. Each temporary file
    /// was written next to its final path, so that folder exists and takes new files.
    pub fn check(&self) -> Result<()> {
        for (tmp, target) in &self.staged {
            if target.is_dir() {
                return Err(EngineError::Io(format!("cannot write {}: a folder has that name", target.display())));
            }
            // Moving a file over it would replace it all the same.
            if !output::diverted(target) && std::fs::metadata(target).is_ok_and(|m| m.permissions().readonly()) {
                return Err(EngineError::Io(format!("cannot write {}: the file is write-protected", target.display())));
            }
            if !output::diverted(target) && !tmp.is_file() {
                return Err(EngineError::Io(format!("cannot write {}: its temporary file is gone", target.display())));
            }
        }
        Ok(())
    }
}

/// Moves every staged file of `stages` into place, or none: what a failed move leaves behind it is put back
/// ([`super::file_io::write_together`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn swap(stages: &mut [Stage]) -> Result<()> {
    // Files that stay off the disk were handed over when they were staged.
    for stage in stages.iter_mut() {
        stage.staged.retain(|(_, target)| !output::diverted(target));
        stage.reindex();
    }
    super::file_io::write_together(|| {
        for (tmp, target) in stages.iter().flat_map(|stage| &stage.staged) {
            output::put(tmp, target).map_err(|e| EngineError::Io(format!("cannot write {}: {e}", target.display())))?;
        }
        Ok(())
    })?;
    for stage in stages.iter_mut() {
        stage.staged.iter().for_each(|(_, target)| glyphcraft_format::written::record(target));
        stage.staged.clear();
        stage.by_output.clear();
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Stage {
    fn drop(&mut self) {
        for (tmp, target) in &self.staged {
            if output::diverted(target) {
                output::unplan(target);
            } else {
                let _ = std::fs::remove_file(tmp);
            }
        }
        for d in self.made.iter().rev() {
            let _ = output::remove_dir(d);
        }
    }
}

/// Sets where the feature code of the source at `path` reads its `include` files from, and which
/// of them may be read, and gives them the `texts` an open document has for them. Every compile and
/// export path calls this, so a source's includes resolve the same way whichever command builds it.
pub fn source_includes(options: &mut Options, path: Option<&std::path::Path>, texts: &glyphcraft_fea::IncludeTexts) {
    options.feature_dir = path.and_then(source_feature_dir);
    options.include_check = crate::file_access::include_check();
    options.include_texts = texts.clone();
}

/// The options for a compile in memory of the source at `path`, where the fonts themselves are not wanted: the
/// defaults, with its includes. `texts` is empty for a file; an open document has [`document_options`].
pub fn source_options(path: Option<&std::path::Path>, texts: &glyphcraft_fea::IncludeTexts) -> Options {
    let mut options = Options::default();
    source_includes(&mut options, path, texts);
    options
}

/// [`source_options`] of an open document, with the included files changed in it and not written yet.
pub fn document_options(doc: &crate::DocState) -> Options {
    source_options(doc.path.as_deref(), doc.changed_includes())
}

/// The TrueType variable font `file.exportVariable` writes for the first variable font setting of
/// `font`, built in memory for a preview, with that setting and the build's warnings. `font` is
/// the open font with the settings export adds where it has none (`with_subspace_settings`).
pub fn variable_preview(s: &Session, font: &Font, autohint: bool) -> Result<(Option<usize>, glyphcraft_compile::Compiled, Vec<String>)> {
    use glyphcraft_compile::var::{self, VariableOptions};
    let data = s.glyph_data()?;
    let mut options = Options {
        glyph_data: DataRef(Some(data.clone())),
        assets: AssetsRef(Some(s.assets())),
        hinting: glyphcraft_compile::HintingOptions { autohint, ..Default::default() },
        ..Options::default()
    };
    let doc = s.doc()?;
    source_includes(&mut options, doc.path.as_deref(), doc.changed_includes());
    let setting = var::variable_targets(font).first().copied().flatten();
    let mut warnings = Vec::new();
    let linked = crate::export_steps::linked(font, doc.path.as_deref(), &data, &mut warnings)?;
    let ctx = crate::export_steps::StepContext { data: &data };
    let filtered = crate::export_steps::prepare_variable(&linked, setting, &[], &ctx, &mut warnings)?;
    let mut built = var::compile_variable(&filtered, setting, &options, &VariableOptions::default())?.compiled;
    warnings.append(&mut built.warnings);
    Ok((setting, built, warnings))
}

/// The error of a command that built nothing: why each font was skipped.
pub fn nothing_built(report: &Report) -> EngineError {
    super::export_check::nothing_built(&report.skipped)
}

#[cfg(test)]
mod ufo_name_tests {
    use super::*;
    use glyphcraft_model::SourceFormat;
    use glyphcraft_model::{Family, plist::Value as Plist};

    #[test]
    fn masters_whose_ufos_share_a_name_are_not_named_by_it() {
        let mut font = Font::new("Stems");
        let masters = Arc::make_mut(&mut font.masters);
        let master = masters.first().cloned().unwrap_or_default();
        *masters = ["a/Regular.ufo", "b/regular.ufo", "b/Bold.ufo"]
            .into_iter()
            .map(|file| {
                let mut m = glyphcraft_model::Master { id: file.into(), ..master.clone() };
                m.extra.push(Family::Designspace, "filename", Plist::String(file.into()));
                m
            })
            .collect();
        let name = |file: &str| master_ufo_stem(&font, &Target::Master(file.into()), SourceFormat::Designspace);
        assert_eq!((name("a/Regular.ufo"), name("b/regular.ufo"), name("b/Bold.ufo").as_deref()), (None, None, Some("Bold")));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod stage_tests {
    #![allow(clippy::unwrap_used)]
    use super::{Stage, swap};

    #[test]
    fn a_failed_move_puts_back_the_files_it_replaced() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("A.ttf"), b"old").unwrap();
        let mut stage = Stage::new(dir.clone(), false, false);
        let mut warnings = Vec::new();
        stage.put("A.ttf", b"new", &mut warnings).unwrap();
        stage.put("sub/B.ttf", b"new", &mut warnings).unwrap();
        // The second file's folder disappears after staging, so its move fails after `A.ttf`
        // was already replaced.
        std::fs::remove_dir_all(dir.join("sub")).unwrap();
        assert!(swap(std::slice::from_mut(&mut stage)).is_err());
        drop(stage);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["A.ttf"]);
        assert_eq!(std::fs::read(dir.join("A.ttf")).unwrap(), b"old");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The font folder of design apps is not made, however a destination leads there.
    #[test]
    fn a_missing_design_folder_is_not_made() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-stage-never-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("apps")).unwrap();
        let never = dir.join("apps/Fonts");
        let mut ways =
            vec![(dir.join("apps"), "fonts/A.ttf"), (dir.join("apps/x/../Fonts"), "A.ttf"), (dir.join("apps/Other"), "../Fonts/sub/A.ttf")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("apps"), dir.join("link")).unwrap();
            ways.push((dir.join("link/Fonts"), "A.ttf"));
        }
        for (root, name) in ways {
            let mut stage = Stage::new(root.clone(), false, true);
            stage.never = Some(never.clone());
            assert!(stage.put(name, b"font", &mut Vec::new()).is_err(), "{}: {name}", root.display());
        }
        assert!(!never.exists());
        // Once the folder is there, files and folders go into it.
        std::fs::create_dir_all(&never).unwrap();
        let mut stage = Stage::new(never.clone(), false, false);
        stage.never = Some(never.clone());
        stage.put("sub/A.ttf", b"font", &mut Vec::new()).unwrap();
        stage.commit().unwrap();
        assert!(never.join("sub/A.ttf").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Builds that write the same file at the same time all succeed, whichever replaces the earlier file.
    #[test]
    fn builds_at_once_into_one_file_all_succeed() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-stage-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let build = || {
            for _ in 0..200 {
                let mut stage = Stage::new(dir.clone(), false, false);
                stage.put("A.ttf", b"font", &mut Vec::new()).unwrap();
                stage.commit().unwrap();
            }
        };
        std::thread::scope(|scope| (0..4).for_each(|_| drop(scope.spawn(build))));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["A.ttf"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder link inside the destination that leads out of the automation write root is
    /// refused, though the file's name stays inside the destination.
    #[cfg(unix)]
    #[test]
    fn a_folder_link_out_of_the_write_root_is_refused() {
        let base = std::env::temp_dir().join(format!("glyphcraft-stage-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("out")).unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::os::unix::fs::symlink(base.join("outside"), base.join("out/sub")).unwrap();
        let roots = crate::file_access::AutomationRoots::new(None, Some(&base.join("out"))).unwrap().unwrap();
        let mut stage = Stage::new(base.join("out"), false, false);
        let put = crate::file_access::confine(Some(&roots), || stage.put("sub/B.ttf", b"new", &mut Vec::new()));
        assert!(put.is_err_and(|e| e.to_string().contains("outside the write root")));
        drop(stage);
        assert_eq!(std::fs::read_dir(base.join("outside")).unwrap().count(), 0, "nothing was written through the link");
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Stages committed together are undone together: a move that fails in the second stage takes
    /// back the files the first one already moved in and puts back the file it replaced.
    #[test]
    fn a_failed_move_in_one_stage_undoes_the_stages_before_it() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-stages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("one")).unwrap();
        std::fs::write(dir.join("one/A.ttf"), b"old").unwrap();
        let mut warnings = Vec::new();
        let mut first = Stage::new(dir.join("one"), false, false);
        first.put("A.ttf", b"new", &mut warnings).unwrap();
        first.put("B.ttf", b"new", &mut warnings).unwrap();
        let mut second = Stage::new(dir.join("two"), false, false);
        second.put("sub/C.ttf", b"new", &mut warnings).unwrap();
        std::fs::remove_dir_all(dir.join("two/sub")).unwrap();
        let mut stages = vec![first, second];
        let e = swap(&mut stages).unwrap_err().to_string();
        assert!(e.contains("C.ttf"), "{e}");
        while let Some(stage) = stages.pop() {
            drop(stage);
        }
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["one"], "the second stage's folder is removed");
        let left: Vec<_> = std::fs::read_dir(dir.join("one")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["A.ttf"]);
        assert_eq!(std::fs::read(dir.join("one/A.ttf")).unwrap(), b"old");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A destination typed as `.` or with `..` in it is the folder it names: an Export Folder's
    /// `..` climbs out of that folder, not out of the typed text.
    #[test]
    fn export_folder_climbs_out_of_the_folder_a_relative_destination_names() {
        let cwd = std::env::current_dir().unwrap();
        let up = cwd.parent().unwrap().to_path_buf();
        let stage = Stage::new(".".into(), false, false);
        assert_eq!(stage.target("../Trial/F.ttf"), up.join("Trial/F.ttf"));
        assert!(stage.outside("../Trial/F.ttf"));
        assert!(!stage.outside("web/F.ttf"));
        let name = cwd.file_name().unwrap().to_string_lossy().into_owned();
        assert!(!stage.outside(&format!("../{name}/F.ttf")), "back into the destination is inside it");
        let stage = Stage::new(std::path::Path::new("a/../b").into(), false, false);
        assert_eq!(stage.target("../F.ttf"), cwd.join("F.ttf"));
    }
}
