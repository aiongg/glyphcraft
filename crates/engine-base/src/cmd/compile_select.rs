//! Part of `cmd::compile_select`: what more than one area uses of it.

use glyphcraft_glyphquery::Pattern;
use glyphcraft_model::{Font, Instance};

use super::compile::Job;

/// How the files of a destination folder are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputLayout {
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
pub struct Naming {
    pub layout: OutputLayout,
    /// `nameBy: "postscript-name"`: name every file by the font's PostScript name, ignoring an
    /// instance's fileName parameter. Variable fonts: [`name_by_postscript`].
    pub postscript_names: bool,
    /// A master of a designspace without a file name of its own is named after its UFO, as fontmake does, instead of by its
    /// family and style.
    pub ufo_names: bool,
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
pub enum FolderKind {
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
pub fn by_format_folder(kind: FolderKind, ext: &str) -> String {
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

/// The family an instance belongs to: its own family name (the familyNames property or the
/// familyName parameter), else the font's.
pub fn family_of<'f>(font: &'f Font, inst: &'f Instance) -> &'f str {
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
