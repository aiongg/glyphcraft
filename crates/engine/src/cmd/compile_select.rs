//! What `font.compile` and `font.compilePlan` build, and where each file goes (M2.8): the formats
//! (static, variable and interpolatable masters), the instances picked by name or by pattern,
//! the variable fonts `variableFonts` picks, `familyName`, and the folder layout and naming of
//! the files (`outputLayout`, `nameBy`).
//!
//! The by-format folder names, the full-match patterns of `instances` and `variableFonts` and the
//! rule of `familyName` follow fontmake 3.12.1's `font_project.py` (`_output_dir`,
//! `_search_instances`, `build_variable_fonts`) and glyphsLib's `filter_instances_by_family`
//! (both Apache-2.0, see `NOTICE`).

use std::collections::{BTreeSet, HashMap};

use glyphcraft_compile::cid::CidOptions;
use glyphcraft_compile::var::{self, VarFlavour, VariableOptions};
use glyphcraft_compile::{CffOptions, Flavour, Options};
use glyphcraft_glyphquery::Pattern;
use glyphcraft_model::{Font, Instance};
use serde_json::{Value, json};

use super::compile::{
    ByContainer, Container, Dest, Job, Pick, Report, Request, Sink, format_name, outlines_name, skip_refused, skip_variable, variable_folder,
    web_extras,
};
use crate::params::Params;
use crate::{EngineError, Result};

/// Most variable fonts one command builds.
pub const MAX_VARIABLE_FONTS: usize = 256;

/// How the files of a destination folder are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum OutputLayout {
    /// Every file in the destination folder; with both TrueType and CFF outlines, each in a
    /// `ttf` or `otf` subfolder, so their WOFF files do not overwrite each other.
    #[default]
    Flat,
    /// One subfolder per kind of font and extension, named as fontmake names them
    /// ([`by_format_folder`]).
    ByFormat,
}

/// Where the files of a compile go inside the destination, and what names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Naming {
    pub layout: OutputLayout,
    /// `nameBy: "postscript-name"`: name every file by the font's PostScript name, ignoring an
    /// instance's fileName parameter. Variable fonts: [`name_by_postscript`].
    pub postscript_names: bool,
    /// The files of static and variable fonts go into one folder.
    pub statics_beside_variable: bool,
    /// The request writes both TrueType and CFF outlines (static or variable): the flat layout
    /// then splits them into `ttf` and `otf` subfolders.
    pub split_outlines: bool,
    /// The request writes interpolatable masters besides other formats: the flat layout then puts
    /// them into subfolders named by their format, so they do not overwrite the static masters.
    pub split_masters: bool,
}

/// What a by-format folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FolderKind {
    /// Masters, built when no instance was asked for.
    Master,
    /// Instances, and masters built as instances.
    Instance,
    Variable,
    /// Master fonts that keep their overlaps and share their point structure.
    Interpolatable,
}

/// The folder fontmake writes a font of `kind` with the extension `ext` into: `master_ttf`,
/// `instance_otf`, `variable_ttf`, `master_ttf_interpolatable`.
pub(super) fn by_format_folder(kind: FolderKind, ext: &str) -> String {
    match kind {
        FolderKind::Master => format!("master_{ext}"),
        FolderKind::Instance => format!("instance_{ext}"),
        FolderKind::Variable => format!("variable_{ext}"),
        FolderKind::Interpolatable => format!("master_{ext}_interpolatable"),
    }
}

/// The by-format folder of a static font built for `job`: fontmake writes every static font of a
/// run into `instance_*` when the run builds instances or masters as instances, and into
/// `master_*` otherwise, which here is the first master a font without instances builds.
pub(super) fn static_folder(job: &Job) -> FolderKind {
    if job.source == "default" { FolderKind::Master } else { FolderKind::Instance }
}

/// `outputLayout` and `nameBy`.
pub(super) fn naming(p: &Params, formats: &Formats) -> Result<Naming> {
    let layout = match p.opt_str("outputLayout")? {
        None | Some("flat") => OutputLayout::Flat,
        Some("by-format") => OutputLayout::ByFormat,
        Some(other) => return Err(p.bad(format!("`outputLayout` is \"flat\" or \"by-format\", got \"{other}\""))),
    };
    let postscript_names = match p.opt_str("nameBy")? {
        None | Some("filename") => false,
        Some("postscript-name") => true,
        Some(other) => return Err(p.bad(format!("`nameBy` is \"filename\" or \"postscript-name\", got \"{other}\""))),
    };
    let truetype = formats.statics.contains(&Flavour::TrueType) || formats.variable.contains(&VarFlavour::TrueType);
    let cff = formats.statics.contains(&Flavour::Cff) || formats.variable.contains(&VarFlavour::Cff2);
    let several = formats.statics.len() + formats.variable.len() + formats.masters.len() > 1;
    let statics_beside_variable = layout == OutputLayout::Flat && !formats.statics.is_empty() && !formats.variable.is_empty();
    Ok(Naming { layout, postscript_names, statics_beside_variable, split_outlines: truetype && cff, split_masters: several })
}

// ---------- formats ----------

/// The formats a request builds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Formats {
    /// Static fonts, one per instance or master picked.
    pub statics: Vec<Flavour>,
    /// The static CFF fonts are written as CFF2 (`otf-cff2`, which does not go with `otf`).
    pub cff2: bool,
    /// Variable fonts, one per variable font picked.
    pub variable: Vec<VarFlavour>,
    /// Interpolatable masters, one font per master.
    pub masters: Vec<Flavour>,
}

impl Formats {
    /// The format name of a variable flavour in `formats`.
    pub(super) fn variable_name(flavour: VarFlavour) -> &'static str {
        match flavour {
            VarFlavour::TrueType => "variable",
            VarFlavour::Cff2 => "variable-cff2",
        }
    }

    /// The outline flavour of a variable font's file (its extension).
    pub(super) fn file_flavour(flavour: VarFlavour) -> Flavour {
        match flavour {
            VarFlavour::TrueType => Flavour::TrueType,
            VarFlavour::Cff2 => Flavour::Cff,
        }
    }

    /// The outline flavour of each format's files, static formats first: a static and a variable
    /// TrueType format give TrueType twice.
    pub(super) fn file_flavours(&self) -> Vec<Flavour> {
        self.statics.iter().copied().chain(self.variable.iter().map(|&v| Self::file_flavour(v))).chain(self.masters.iter().copied()).collect()
    }
}

/// The parameters that only static fonts take: refused with only variable formats.
const STATIC_REFUSED: &[&str] = &["instances", "mastersAsInstances", "interpolateBinaryLayout", "cbdt"];

/// The parameters that keep a font with several masters from defaulting to a variable font.
const STATIC_ONLY: &[&str] = &[
    "instances",
    "mastersAsInstances",
    "collection",
    "interpolateBinaryLayout",
    "cbdt",
    "passThroughTables",
    "keepOutlineTable",
    "deviceTables",
    "stubDsig",
    "subset",
];

/// The parameter of `STATIC_ONLY` the request gives, other than as `false`, if any.
fn static_only(p: &Params) -> Option<&'static str> {
    STATIC_ONLY.iter().copied().find(|k| p.get(k).is_some_and(|v| v != &Value::Bool(false)))
}

/// Whether `dest` names a collection file (`.ttc`, `.otc`), which holds static fonts.
fn collection_destination(dest: &Dest) -> bool {
    match dest {
        Dest::Folder(path) | Dest::File(path) => {
            path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"))
        }
        Dest::Memory => false,
    }
}

/// `formats`. Without it a font with one master, or with no axis, builds a static TTF, and one
/// with several masters a variable TTF, unless the request asks for static fonts
/// ([`STATIC_ONLY`], a project compile, a `.otf` or collection destination file).
pub(super) fn formats(p: &Params, font: &Font, project: bool, dest: &Dest) -> Result<Formats> {
    let Some(names) = p.opt_strings("formats")? else {
        let variable = font.masters.len() > 1
            && !font.axes.is_empty()
            && !project
            && static_only(p).is_none()
            && !matches!(dest.extension(), Some("otf"))
            && !collection_destination(dest);
        return Ok(if variable {
            Formats { variable: vec![VarFlavour::TrueType], ..Formats::default() }
        } else {
            Formats { statics: vec![Flavour::TrueType], ..Formats::default() }
        });
    };
    let mut out = Formats::default();
    let mut cff1 = false;
    for name in names {
        match name {
            "ttf" | "otf" | "otf-cff2" => {
                let flavour = if name == "ttf" { Flavour::TrueType } else { Flavour::Cff };
                cff1 |= name == "otf";
                out.cff2 |= name == "otf-cff2";
                if !out.statics.contains(&flavour) {
                    out.statics.push(flavour);
                }
            }
            "variable" | "variable-cff2" => {
                let flavour = if name == "variable" { VarFlavour::TrueType } else { VarFlavour::Cff2 };
                if !out.variable.contains(&flavour) {
                    out.variable.push(flavour);
                }
            }
            "ttf-interpolatable" | "otf-interpolatable" => {
                let flavour = if name == "ttf-interpolatable" { Flavour::TrueType } else { Flavour::Cff };
                if !out.masters.contains(&flavour) {
                    out.masters.push(flavour);
                }
            }
            other => {
                return Err(p.bad(format!(
                    "`formats` holds \"ttf\", \"otf\", \"variable\", \"variable-cff2\", \"otf-cff2\", \"ttf-interpolatable\" or \"otf-interpolatable\", got \"{other}\""
                )));
            }
        }
    }
    if out.statics.is_empty() && out.variable.is_empty() && out.masters.is_empty() {
        return Err(p.bad("`formats` names no format"));
    }
    if cff1 && out.cff2 {
        return Err(p.bad("\"otf\" and \"otf-cff2\" in `formats` would write the same files: build them in separate commands"));
    }
    if out.cff2 {
        if project {
            return Err(p.bad("a project compile writes CFF outlines in a CFF table: leave \"otf-cff2\" out of `formats`"));
        }
        if p.get("collection").is_some_and(|v| v != &Value::Bool(false)) || collection_destination(dest) {
            return Err(p.bad("a collection packs TrueType and CFF fonts: leave \"otf-cff2\" out of `formats`"));
        }
    }
    if !out.variable.is_empty() || !out.masters.is_empty() {
        if project {
            return Err(p.bad("a project compile builds static fonts: leave the variable and interpolatable formats out of `formats`"));
        }
        if out.statics.is_empty()
            && let Some(key) = STATIC_REFUSED.iter().copied().find(|k| p.get(k).is_some_and(|v| v != &Value::Bool(false)))
        {
            return Err(p.bad(format!("`{key}` applies to static fonts, and `formats` names none")));
        }
        for key in ["collection", "interpolateBinaryLayout"] {
            // Variable fonts alone can be packed together.
            if key == "collection" && out.statics.is_empty() && out.masters.is_empty() {
                continue;
            }
            if p.get(key).is_some_and(|v| v != &Value::Bool(false)) {
                return Err(p.bad(format!(
                    "`{key}` cannot go with a variable or interpolatable format in `formats`: build those fonts in a request of their own"
                )));
            }
        }
    }
    Ok(out)
}

// ---------- instances ----------

/// A pattern parameter (`instances`, `variableFonts`): a regular expression that must match a
/// whole name, as fontmake's `-i` and `--variable-fonts` match.
fn pattern(p: &Params, key: &str, source: &str) -> Result<Pattern> {
    Pattern::new(source, false).map_err(|e| p.bad(format!("`{key}`: {e}")))
}

/// `instances`: true (every exportable instance, the default), false, a list of names, or one
/// string, a regular expression matched against each exportable instance's name and its family
/// and style name (`Noto Sans Bold`).
pub(super) fn pick(p: &Params) -> Result<Pick> {
    match p.get("instances") {
        Some(Value::String(source)) => Ok(Pick::Pattern(pattern(p, "instances", source)?)),
        _ => Pick::read(p, "instances"),
    }
}

/// The family an instance belongs to: its own family name (the familyNames property or the
/// familyName parameter), else the font's.
pub(super) fn family_of<'f>(font: &'f Font, inst: &'f Instance) -> &'f str {
    inst.properties
        .value("familyNames")
        .or_else(|| inst.params.get("familyName").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(font.family_name.as_str())
}

/// Whether the static instance `inst` (number `i`) matches `pattern`, by its name or by its family
/// and style name.
pub(super) fn instance_matches(font: &Font, i: usize, inst: &Instance, pattern: &Pattern) -> bool {
    let label = if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() };
    pattern.is_match(&label) || pattern.is_match(&format!("{} {}", family_of(font, inst), inst.name))
}

/// `familyName`: the family name the masters and variable fonts are built with; only instances of
/// that family are built. Returns the name, after dropping from `jobs` the instances of other
/// families, which are added to `skipped`.
pub(super) fn family(p: &Params, font: &Font, jobs: &mut Vec<Job>, skipped: &mut Vec<Value>) -> Result<Option<String>> {
    let Some(family) = p.opt_str("familyName")? else { return Ok(None) };
    let family = family.trim();
    if family.is_empty() {
        return Err(p.bad("`familyName` is empty"));
    }
    jobs.retain(|job| {
        let glyphcraft_model::Target::Instance(i) = &job.target else { return true };
        let Some(inst) = font.instances.get(*i) else { return true };
        let own = family_of(font, inst);
        if own == family {
            return true;
        }
        skipped.push(json!({ "instance": job.label, "source": job.source, "reason": format!("its family is {own}, not the `familyName` {family}") }));
        false
    });
    Ok(Some(family.to_string()))
}

/// `font` with the family name `family`, as fontmake gives it to the masters.
pub(super) fn renamed(font: &Font, family: Option<&str>) -> Option<Font> {
    let family = family?;
    (font.family_name != family).then(|| Font { family_name: family.to_string(), ..font.clone() })
}

// ---------- variable fonts ----------

/// One variable font to build: a variable font setting (an index into `Font::instances`), or
/// `None` for the whole designspace.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct VariablePick {
    pub setting: Option<usize>,
    /// The setting's name, `default` for the whole designspace.
    pub label: String,
    /// The file name without extension.
    pub stem: String,
}

// A pick's `setting` indexes the font with its sub-space settings
// (`var::with_subspace_settings`), which every function here that takes picks adds the same way.

/// The variable fonts `variableFonts` picks: every one (the default), the settings a list
/// names, or those whose setting name or file name a regular expression matches in full. A
/// pattern that matches none is a warning, as in fontmake.
pub(super) fn variable_picks(p: &Params, font: &Font, warnings: &mut Vec<String>) -> Result<Vec<VariablePick>> {
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let targets = var::variable_targets(font);
    if targets.len() > MAX_VARIABLE_FONTS {
        return Err(EngineError::Unsupported(format!("a font with more than {MAX_VARIABLE_FONTS} variable font settings")));
    }
    let mut all = Vec::with_capacity(targets.len());
    for setting in targets {
        let stem = var::names::variable_names(font, setting)?.file_stem;
        let label = setting.and_then(|i| font.instances.get(i)).map_or_else(|| "default".to_string(), |i| i.name.clone());
        all.push(VariablePick { setting, label, stem });
    }
    Ok(match p.get("variableFonts") {
        None => all,
        Some(Value::String(source)) => {
            let pattern = pattern(p, "variableFonts", source)?;
            all.retain(|v| pattern.is_match(&v.label) || pattern.is_match(&v.stem));
            if all.is_empty() {
                warnings.push(format!("no variable font matches `variableFonts` \"{source}\""));
            }
            all
        }
        Some(_) => {
            let names = p.opt_strings("variableFonts")?.unwrap_or_default();
            if names.len() > MAX_VARIABLE_FONTS {
                return Err(p.bad(format!("`variableFonts` names more than {MAX_VARIABLE_FONTS} variable fonts")));
            }
            let mut out: Vec<VariablePick> = Vec::with_capacity(names.len());
            for name in names {
                let found = all.iter().find(|v| v.setting.is_some() && v.label == name);
                let found =
                    found.ok_or_else(|| p.bad(format!("`variableFonts` names \"{name}\", which is not a variable font setting of the font")))?;
                if !out.contains(found) {
                    out.push(found.clone());
                }
            }
            out
        }
    })
}

/// With `nameBy: "postscript-name"`, names the files of `picks` by name ID 6, by the rule of the static fonts
/// ([`super::compile::file_stem_of`]). `built` lists the static fonts of the run, as the result of `font.compile` and
/// its plan do.
///
/// A variable font keeps its file name where its PostScript name could put it in the place of another font:
/// - another variable font of the run has that PostScript name or that file name, or a static font written beside it has
///   a file of that name, in either case;
/// - it has no PostScript name of its own, so its name ID 6 is that of a static font at its origin, and it is not the
///   only font of the run in its folder. (Whether that static font is in this run does not matter here.)
///
/// The plan compares with the static fonts it lists, the run with those it has built, so the two can differ when a
/// static font fails in the build.
///
/// `ttf` and `otf` subfolders count as one folder here, and the folders of the export entries are not told apart. A font whose name cannot be told keeps its file name too: its
/// build says what is wrong with it.
pub(super) fn name_by_postscript(font: &Font, naming: Naming, picks: &mut [VariablePick], built: &[Value]) -> Result<()> {
    if !naming.postscript_names {
        return Ok(());
    }
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let alone = picks.len() == 1 && !naming.statics_beside_variable;
    let mut wanted = Vec::with_capacity(picks.len());
    for pick in picks.iter() {
        let named = alone || var::names::variable_names(font, pick.setting)?.postscript_name.is_some();
        let name = if named { glyphcraft_compile::exported::variable_postscript_name(font, pick.setting).ok().flatten() } else { None };
        wanted.push(name.map(|name| super::compile::file_stem_of(&name)));
    }
    // File systems that ignore case hold one file of two names that differ in case.
    let mut fonts_of: HashMap<String, usize> = HashMap::new();
    for (pick, name) in picks.iter().zip(&wanted) {
        let names: BTreeSet<String> = name.iter().chain([&pick.stem]).map(|s| s.to_lowercase()).collect();
        names.into_iter().for_each(|name| *fonts_of.entry(name).or_default() += 1);
    }
    if naming.statics_beside_variable {
        static_stems(built).for_each(|name| *fonts_of.entry(name.to_lowercase()).or_default() += 1);
    }
    for (pick, name) in picks.iter_mut().zip(wanted) {
        if let Some(name) = name.filter(|name| fonts_of.get(&name.to_lowercase()) == Some(&1)) {
            pick.stem = name;
        }
    }
    Ok(())
}

/// The names of the files of `built`, without folder and extension.
fn static_stems(built: &[Value]) -> impl Iterator<Item = &str> {
    let files = built.iter().filter_map(|font| font.get("files").and_then(Value::as_array)).flatten();
    files.filter_map(|file| {
        let name = file.get("name")?.as_str()?.rsplit('/').next()?;
        Some(name.rsplit_once('.').map_or(name, |(stem, _)| stem))
    })
}

/// The file a variable font of `stem` is written to, relative to the destination folder.
pub(super) fn variable_file_name(req: &Request, stem: &str, flavour: VarFlavour, container: Container) -> String {
    let file_flavour = Formats::file_flavour(flavour);
    let ext = container.extension(file_flavour);
    match req.naming.layout {
        OutputLayout::ByFormat => format!("{}/{stem}.{ext}", by_format_folder(FolderKind::Variable, format_name(file_flavour))),
        OutputLayout::Flat if req.naming.split_outlines => format!("{}/{stem}.{ext}", format_name(file_flavour)),
        OutputLayout::Flat => format!("{stem}.{ext}"),
    }
}

/// The files `pick` is written to, with their containers.
fn pick_files<'a>(
    req: &'a Request,
    pick: &'a VariablePick,
    folder: Option<&'a std::path::Path>,
    flavours: &'a [VarFlavour],
    containers: &'a [Container],
) -> impl Iterator<Item = (String, Container)> + 'a {
    let name = move |flavour: VarFlavour, c: Container| req.placed(folder, variable_file_name(req, &pick.stem, flavour, c));
    flavours.iter().flat_map(move |&f| containers.iter().map(move |&c| (name(f, c), c)))
}

/// The options of a variable build: the static request's, without what only static fonts take.
fn variable_options(req: &Request) -> Options {
    let o = &req.options;
    Options {
        timestamp: o.timestamp,
        conversion_error: o.conversion_error,
        keep_direction: o.keep_direction,
        glyph_data: o.glyph_data.clone(),
        components: o.components.clone(),
        assets: o.assets.clone(),
        skip_features: o.skip_features,
        feature_dir: o.feature_dir.clone(),
        include_check: o.include_check.clone(),
        include_texts: o.include_texts.clone(),
        version_stamp: o.version_stamp,
        curves: o.curves,
        stub_gsub: o.stub_gsub,
        post_format: o.post_format,
        subset: o.subset,
        stub_dsig: o.stub_dsig,
        pass_through_tables: o.pass_through_tables,
        debug_lookups: o.debug_lookups,
        hinting: o.hinting.clone(),
        // The other options of the two groups shape a static `CFF ` table.
        cff: CffOptions { warn_unhinted: o.cff.warn_unhinted, ..CffOptions::default() },
        cid: CidOptions { uvs: o.cid.uvs.clone(), ..CidOptions::default() },
        ..Options::default()
    }
}

/// The plan's description of the variable fonts a request builds, with the files they would be
/// written to. A font whose Export Folder cannot be used, or one that [`skip_refused`]
/// leaves out, goes to `skipped`.
pub(super) fn plan_variable(
    font: &Font,
    picks: &[VariablePick],
    flavours: &[VarFlavour],
    req: &Request,
    sink: &Sink,
    warnings: &mut Vec<String>,
    skipped: &mut Vec<Value>,
) -> Result<Vec<Value>> {
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let mut out = Vec::new();
    for pick in picks {
        let names = var::names::variable_names(font, pick.setting)?;
        let containers = crate::export_steps::setting_containers(font, pick.setting, &req.containers, warnings);
        let files = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| variable_file_name(req, &pick.stem, f, c)));
        let folder = match variable_folder(font, pick.setting, &req.dest, sink, files) {
            Ok(folder) => folder,
            Err(reason) => {
                skipped.push(skip_variable(&pick.label, &reason));
                continue;
            }
        };
        if let Some(entry) =
            skip_refused(font, pick.setting, &req.options, &pick.label, pick_files(req, pick, folder.as_deref(), flavours, &containers))
        {
            skipped.push(entry);
            continue;
        }
        for &flavour in flavours {
            let files: Vec<Value> = containers
                .iter()
                .map(|&c| {
                    let name = req.placed(folder.as_deref(), variable_file_name(req, &pick.stem, flavour, c));
                    match plan_path(&req.dest, &name) {
                        Some(path) => json!({ "name": name, "container": c.name(), "path": path.to_string_lossy() }),
                        None => json!({ "name": name, "container": c.name() }),
                    }
                })
                .collect();
            out.push(json!({
                "instance": pick.label, "source": "variable", "format": Formats::variable_name(flavour),
                "postscriptName": names.postscript_name, "style": names.style, "removeOverlap": false, "files": files,
            }));
        }
    }
    Ok(out)
}

/// Where a file named `name` (relative to the destination folder) lands; `None` in memory.
pub(super) fn plan_path(dest: &Dest, name: &str) -> Option<std::path::PathBuf> {
    match dest {
        Dest::Memory => None,
        Dest::File(path) => Some(path.clone()),
        Dest::Folder(root) => Some(name.split('/').fold(root.clone(), |p, part| p.join(part))),
    }
}

/// What a variable build takes from the request besides the static one's.
pub(super) struct VariableBuild<'a> {
    pub optimize_deltas: Option<bool>,
    /// The byte rewrite (`postFormat`, `excludeTables`, `tables`) and the filters.
    pub output: &'a super::compile_outlines::OutputRequest,
    pub data: &'a std::sync::Arc<glyphcraft_model::glyphdata::GlyphData>,
}

/// Builds the variable fonts `picks` of `font` (its linked sources already read) in each of
/// `flavours` into `sink`, adding their results to `fonts`, the raw tables asked for to `tables`
/// and the sink's warnings to `report`, with the fonts skipped for their Export Folder
/// or by [`skip_refused`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_variable(
    font: &Font,
    picks: &[VariablePick],
    flavours: &[VarFlavour],
    req: &Request,
    build: &VariableBuild<'_>,
    sink: &mut Sink,
    report: &mut Report,
    fonts: &mut Vec<Value>,
    tables: &mut Vec<Value>,
) -> Result<()> {
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let options = variable_options(req);
    let optimize_deltas = build.optimize_deltas;
    crate::work::plan(picks.len().saturating_mul(flavours.len()));
    let mut folds = crate::astray::Folds::default();
    for pick in picks {
        let containers = crate::export_steps::setting_containers(font, pick.setting, &req.containers, &mut report.warnings);
        let names = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| variable_file_name(req, &pick.stem, f, c)));
        let folder = match variable_folder(font, pick.setting, &req.dest, sink, names) {
            Ok(folder) => folder,
            Err(reason) => {
                report.skipped.push(skip_variable(&pick.label, &reason));
                continue;
            }
        };
        if matches!(req.dest, Dest::File(_)) && containers != req.containers {
            let reason = "its Webfont Formats parameter asks for other files than the one to write: give a folder as the destination";
            report.skipped.push(json!({ "instance": pick.label, "source": "variable", "reason": reason }));
            continue;
        }
        if let Some(entry) =
            skip_refused(font, pick.setting, &req.options, &pick.label, pick_files(req, pick, folder.as_deref(), flavours, &containers))
        {
            report.skipped.push(entry);
            continue;
        }
        folds.add_variable(font, pick.setting);
        let ctx = crate::export_steps::StepContext { data: build.data };
        let filtered = crate::export_steps::prepare_variable(font, pick.setting, build.output.filters(), &ctx, &mut report.warnings)?;
        let font: &Font = &filtered;
        let extras = web_extras(font, &glyphcraft_compile::woff_metadata::variable_params(font, pick.setting), &containers, &mut report.warnings);
        for &flavour in flavours {
            crate::work::check()?;
            let mut built = ByContainer::new(glyphcraft_compile::export_params::may_differ_by_container(font));
            let mut files = Vec::with_capacity(containers.len());
            let mut raw = Vec::new();
            for &container in &containers {
                let compiled = built.get(container, |web_container| {
                    let mut v = var::compile_variable(
                        font,
                        pick.setting,
                        &Options { web_container, ..options.clone() },
                        &VariableOptions { flavour, optimize_deltas },
                    )?;
                    let mut notes = Vec::new();
                    let (bytes, found) = build.output.rewrite(std::mem::take(&mut v.compiled.bytes), &mut notes)?;
                    v.compiled.bytes = bytes;
                    v.compiled.warnings.append(&mut notes);
                    if raw.is_empty() {
                        raw = found;
                    }
                    Ok(v.compiled)
                })?;
                let data = container.wrap(&compiled.bytes, &extras)?;
                let name = req.placed(folder.as_deref(), variable_file_name(req, &pick.stem, flavour, container));
                let file = sink.put_placed(name, container, data, &mut report.warnings)?;
                let mut v = json!({ "name": file.name, "container": container.name(), "bytes": file.bytes });
                if let (Some(path), Value::Object(m)) = (&file.path, &mut v) {
                    m.insert("path".into(), json!(path.to_string_lossy()));
                }
                files.push(v);
            }
            let Some((compiled, warnings)) = built.finish() else { continue };
            let first = variable_file_name(req, &pick.stem, flavour, containers.first().copied().unwrap_or(Container::Plain));
            let first = req.placed(folder.as_deref(), first);
            for (tag, bytes) in raw {
                let file = sink.put(super::compile_outlines::raw_name(&first, &tag), Container::Plain, bytes, &mut report.warnings)?;
                let mut v = json!({ "font": first, "table": super::compile_outlines::tag_text(&tag), "name": file.name, "bytes": file.bytes });
                if let (Some(path), Value::Object(m)) = (&file.path, &mut v) {
                    m.insert("path".into(), json!(path.to_string_lossy()));
                }
                tables.push(v);
            }
            if report.feature_code.is_none() {
                report.feature_code = compiled.feature_code;
            }
            fonts.push(json!({
                "instance": pick.label, "source": "variable", "format": Formats::variable_name(flavour),
                "outlines": outlines_name(Formats::file_flavour(flavour)), "fileName": pick.stem,
                "glyphs": compiled.glyph_order.len(), "warnings": warnings, "files": files,
            }));
            crate::work::advance(1, &pick.label);
        }
    }
    folds.before(&mut report.warnings);
    Ok(())
}

/// Packs the variable fonts `picks` of `font` into one collection per flavour, stored tables
/// shared. Each is `(file name stem, flavour, bytes, fonts)`; the fonts' results go to `fonts`.
pub(super) fn pack_variable(
    font: &Font,
    picks: &[VariablePick],
    flavours: &[VarFlavour],
    req: &Request,
    build: &VariableBuild<'_>,
    report: &mut Report,
    fonts: &mut Vec<Value>,
) -> Result<Vec<(VarFlavour, Vec<u8>, usize)>> {
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let options = variable_options(req);
    let mut out = Vec::with_capacity(flavours.len());
    let mut folds = crate::astray::Folds::default();
    for pick in picks {
        crate::work::check()?;
        folds.add_variable(font, pick.setting);
    }
    for &flavour in flavours {
        let mut members = Vec::with_capacity(picks.len());
        let mut kept = 0usize;
        for pick in picks {
            crate::work::check()?;
            let ctx = crate::export_steps::StepContext { data: build.data };
            let filtered = crate::export_steps::prepare_variable(font, pick.setting, build.output.filters(), &ctx, &mut report.warnings)?;
            let var_options = VariableOptions { flavour, optimize_deltas: build.optimize_deltas };
            let v = var::compile_variable(&filtered, pick.setting, &options, &var_options)?;
            kept = kept.saturating_add(v.compiled.bytes.len());
            if kept > super::compile::MAX_COLLECTION_BYTES {
                return Err(EngineError::Unsupported(format!(
                    "packing more than {} MB of fonts of one format into a collection; build fewer variable fonts into it",
                    super::compile::MAX_COLLECTION_BYTES >> 20
                )));
            }
            members.push(glyphcraft_tables::read(&v.compiled.bytes, 0)?);
            fonts.push(json!({
                "instance": pick.label, "source": "variable", "format": Formats::variable_name(flavour),
                "outlines": outlines_name(Formats::file_flavour(flavour)), "fileName": pick.stem,
                "glyphs": v.compiled.glyph_order.len(), "warnings": v.compiled.warnings, "files": [],
            }));
        }
        if members.is_empty() {
            continue;
        }
        let packed = glyphcraft_tables::collection::pack(&members, &glyphcraft_tables::collection::PackOptions::default())?;
        out.push((flavour, packed, members.len()));
    }
    folds.before(&mut report.warnings);
    Ok(out)
}
