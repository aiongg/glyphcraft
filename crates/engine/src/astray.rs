//! What an export does about paths that go astray between the drawings ([`glyphcraft_interp::astray`]):
//! a glyph with one that runs the other way round is refused like one whose layers are not
//! compatible, and one that begins elsewhere and folds, or is turned over, gives a warning, which
//! stands before all others. Fonts in use have paths of these kinds, so they stop nothing.
//!
//! A person who means a path to turn inside out says so on the result of
//! `check.variations.wrongStartPoint` (`audit.ignoreIssue`): the export then says nothing of that
//! glyph.

use glyphcraft_audit::profile::{DocumentSettings, IgnoreEntry};
use glyphcraft_compile::{CompileError, Options};
use glyphcraft_interp::astray::{Astray, AstrayPath};
use glyphcraft_interp::{InterpError, Mismatch};
use glyphcraft_model::{Font, Layer, Target};

/// The check that finds such paths.
pub(crate) const CHECK: &str = "check.variations.wrongStartPoint";
/// Most glyphs whose folds are told one by one.
const MAX_TOLD: usize = 20;

/// The paths of one export that go astray, without those a person accepted.
#[derive(Default)]
pub(crate) struct Found(Vec<AstrayPath>);

impl Found {
    /// Those on the way to a static font of `font`; `prepared` is what
    /// `glyphcraft_compile::prepare_source` makes of it. A failure is the build's to report.
    pub fn at(font: &Font, prepared: &Font, target: &Target, options: &Options) -> Self {
        Self::kept(font, glyphcraft_compile::left_out::astray_at(font, prepared, target, options).unwrap_or_default())
    }

    /// Those in the variable font of `setting`. A failure is the build's to report.
    pub fn variable(font: &Font, setting: Option<usize>) -> Self {
        Self::kept(font, glyphcraft_compile::var::astray_paths(font, setting).unwrap_or_default())
    }

    /// `paths` of `font` without those a person accepted.
    pub fn kept(font: &Font, mut paths: Vec<AstrayPath>) -> Self {
        if !paths.is_empty() {
            let ignored = DocumentSettings::read(font).0.ignored;
            paths.retain(|path| !ignored.iter().any(|entry| accepts(font, entry, path)));
        }
        Self(paths)
    }

    /// Those that stop the export, of the glyph `name` between the layers `a` and `b`.
    pub fn stopping(font: &Font, name: &str, a: &Layer, b: &Layer) -> Vec<AstrayPath> {
        let mut found = Self::kept(font, glyphcraft_interp::astray::between(font, name, a, b)).0;
        found.retain(|path| path.how == Astray::Opposite);
        found
    }

    /// The glyphs that stop the export, each with what differs.
    pub fn stops(&self) -> Vec<(String, Vec<Mismatch>)> {
        let mut out: Vec<(String, Vec<Mismatch>)> = Vec::new();
        for mismatch in self.0.iter().filter_map(AstrayPath::mismatch) {
            match out.iter_mut().find(|(glyph, _)| *glyph == mismatch.glyph) {
                Some((_, list)) => list.push(mismatch),
                None => out.push((mismatch.glyph.clone(), vec![mismatch])),
            }
        }
        out
    }

    /// The error of a static font these stop.
    pub fn refusal(&self) -> Option<CompileError> {
        let (glyph, mismatches) = self.stops().into_iter().next()?;
        Some(InterpError::Incompatible { glyph, mismatches }.into())
    }

    /// The error of a variable font these stop.
    pub fn variable_refusal(&self) -> Option<CompileError> {
        let stops = self.stops();
        let names: Vec<&str> = stops.iter().map(|(glyph, _)| glyph.as_str()).take(MAX_TOLD).collect();
        let more = stops.len().saturating_sub(names.len());
        let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
        (!names.is_empty()).then(|| CompileError::Incompatible(format!("{}{rest}", names.join(", "))))
    }

    /// Adds to `to` what a person has to know of the glyphs that fold, each text once.
    pub fn tell(&self, to: &mut Folds) {
        for path in self.0.iter().filter(|p| p.how != Astray::Opposite) {
            let text = format!("glyph `{}` folds between its drawings: {path}", path.glyph);
            if !to.0.iter().any(|(glyph, _)| *glyph == path.glyph) {
                to.0.push((path.glyph.clone(), text));
            }
        }
    }
}

/// The glyphs of a whole export that fold, each with its text.
#[derive(Default)]
pub(crate) struct Folds(Vec<(String, String)>);

impl Folds {
    /// Puts them before `warnings`, those it has already left out.
    pub fn before(self, warnings: &mut Vec<String>) {
        let more = self.0.len().saturating_sub(MAX_TOLD);
        let mut told: Vec<String> = self.0.into_iter().map(|(_, text)| text).take(MAX_TOLD).collect();
        if more > 0 {
            told.push(format!("{more} more glyphs fold between their drawings"));
        }
        told.retain(|text| !warnings.contains(text));
        warnings.splice(0..0, told);
    }
}

/// Whether `entry` accepts `path`: it names the check, and the glyph and one of the two masters
/// where it names any.
fn accepts(font: &Font, entry: &IgnoreEntry, path: &AstrayPath) -> bool {
    let of_layer = |id: &str| font.glyph(&path.glyph).and_then(|g| g.layers.iter().find(|l| l.id == id)).map(|l| l.master.as_str());
    let masters = [of_layer(&path.layer_a), of_layer(&path.layer_b)];
    masters.into_iter().any(|master| entry.covers(CHECK, Some(&path.glyph), master, &Default::default()))
}
