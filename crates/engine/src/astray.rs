//! What an export says of paths that go astray between the drawings ([`glyphcraft_interp::astray`]).
//! It writes the files, as fonts in use have such paths, and warns before all other warnings: first
//! of the glyphs with a path that runs the other way round, then of those that fold.
//!
//! A person who means it says so on the result of `check.variations.wrongStartPoint`
//! (`audit.ignoreIssue`): the export then says nothing of that glyph.

use glyphcraft_audit::profile::{DocumentSettings, IgnoreEntry};
use glyphcraft_compile::Options;
use glyphcraft_interp::astray::{Astray, AstrayPath};
use glyphcraft_model::{Font, Target};

/// The check that finds such paths.
const CHECK: &str = "check.variations.wrongStartPoint";
/// Most glyphs told one by one.
const MAX_TOLD: usize = 20;

/// The glyphs of a whole export with a path that goes astray, each with its text.
#[derive(Default)]
pub(crate) struct Folds(Vec<Told>);

struct Told {
    glyph: String,
    text: String,
    /// The path runs the other way round.
    opposite: bool,
}

impl Folds {
    /// Adds those on the way to the static font `target` of `font`; `prepared` is what
    /// `glyphcraft_compile::prepare_source` makes of it. A failure is the build's to report.
    pub fn add_static(&mut self, font: &Font, prepared: &Font, target: &Target, options: &Options) {
        self.add(font, glyphcraft_compile::left_out::astray_at(font, prepared, target, options).unwrap_or_default());
    }

    /// Adds those in the variable font of `setting`. A failure is the build's to report.
    pub fn add_variable(&mut self, font: &Font, setting: Option<usize>) {
        self.add(font, glyphcraft_compile::var::astray_paths(font, setting).unwrap_or_default());
    }

    /// Adds the glyphs of `paths` that no person accepted, each once: with a path that runs the other
    /// way round, if it has one.
    fn add(&mut self, font: &Font, paths: Vec<AstrayPath>) {
        if paths.is_empty() {
            return;
        }
        let ignored = DocumentSettings::read(font).0.ignored;
        for path in paths.iter().filter(|path| !ignored.iter().any(|entry| accepts(font, entry, path))) {
            let opposite = path.how == Astray::Opposite;
            let does = if opposite { "turns inside out" } else { "folds" };
            let told = Told { glyph: path.glyph.clone(), text: format!("glyph `{}` {does} between its drawings: {path}", path.glyph), opposite };
            match self.0.iter_mut().find(|t| t.glyph == told.glyph) {
                Some(before) if opposite && !before.opposite => *before = told,
                Some(_) => {}
                None => self.0.push(told),
            }
        }
    }

    /// Puts them before `warnings`, those it has already left out.
    pub fn before(self, warnings: &mut Vec<String>) {
        let more = self.0.len().saturating_sub(MAX_TOLD);
        let (first, then): (Vec<Told>, Vec<Told>) = self.0.into_iter().partition(|t| t.opposite);
        let mut told: Vec<String> = first.into_iter().chain(then).map(|t| t.text).take(MAX_TOLD).collect();
        if more > 0 {
            told.push(format!(
                "{more} {glyphs}",
                glyphs = glyphcraft_model::noun(
                    more,
                    "more glyph turns inside out or folds between its drawings",
                    "more glyphs turn inside out or fold between their drawings"
                )
            ));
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
