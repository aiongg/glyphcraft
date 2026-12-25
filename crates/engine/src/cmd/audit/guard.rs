//! What a repair of `audit.fix` may not do to a glyph: leave more faults than there were, stop its masters from
//! interpolating, or, among the safe ones, draw another shape. A repair that does is taken back.

use std::collections::{BTreeMap, HashSet};

use glyphcraft_audit::profile::DocumentSettings;
use glyphcraft_audit::{self as audit, CHECKS, CheckGroup, CheckScope, CheckSpec, Finding, Severity};
use glyphcraft_interp::compat::{MasterPairs, check_outlines};
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::{Font, Shape};

use super::EngineServices;
use super::ink::Ink;
use super::{Facts, Run, context, find_layer};
use crate::audit_grade::{AuditGrade, Writing};

/// What may move by this part of the em, or by two steps of the grid, still shows the same.
const SAME_SHAPE: f64 = 0.002;
/// The steps that turn or move what is drawn on purpose: a hole that runs the wrong way opens, a component goes back to
/// its place, a side changes. Those of anchors draw nothing. All others leave a glyph as it shows.
const CHANGES_SHAPE: [&str; 6] =
    ["correctPathDirection", "realignComponents", "updateMetrics", "zeroMarkWidths", "removeDuplicateAnchors", "addAnchors"];

/// The checks and the masters a call measures its repairs by.
pub(super) struct Guard<'r> {
    /// Those of a layer.
    checks: Vec<&'static CheckSpec>,
    /// Those that compare the layers of a glyph.
    across: Vec<&'static CheckSpec>,
    run: &'r Run,
    facts: Facts,
    /// `None` when the font has one master, or its masters can't be placed on the axes.
    masters: Option<(Designspace, MasterPairs)>,
    /// Whether the drawings are compared.
    shapes: bool,
    least: f64,
    /// Of the document, for what somebody ignores.
    pub(super) settings: DocumentSettings,
}

/// The results on some layers by [`AuditGrade`], the worst first.
type Counts = [usize; 3];

/// The results on a layer, or between the layers of a glyph.
#[derive(Clone, Default)]
struct Tally {
    grades: Counts,
    /// The errors and warnings of each check; its notes are left out.
    checks: BTreeMap<&'static str, usize>,
}

/// What the checks find on a glyph.
#[derive(Clone)]
pub(super) struct Faults {
    /// Of each layer; `None` for one with components, whose faults come to light once it is decomposed.
    layers: Vec<Option<Tally>>,
    /// Between the layers.
    across: Tally,
}

/// A check with more errors and warnings on a glyph after its repairs than before.
pub(super) struct Raised {
    pub(super) check: &'static str,
    pub(super) before: usize,
    pub(super) after: usize,
}

/// A glyph as it stands between two repairs.
pub(super) struct Seen {
    pub(super) faults: Faults,
    /// Of each layer; `None` when it can't be measured.
    ink: Vec<Option<Ink>>,
    blends: Option<bool>,
}

/// Why a repair was taken back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Harm {
    Faults { before: usize, after: usize },
    Shape,
    Blending,
}

fn counted(findings: &[Finding]) -> Tally {
    let mut tally = Tally::default();
    let [stops, faults, details] = &mut tally.grades;
    for f in findings {
        if f.severity != Severity::Info {
            *tally.checks.entry(f.check).or_default() += 1;
        }
        match AuditGrade::of(f.check, f.severity == Severity::Fail, Writing::default()) {
            AuditGrade::Stop => *stops += 1,
            AuditGrade::Fault => *faults += 1,
            AuditGrade::Detail => *details += 1,
        }
    }
    tally
}

impl Faults {
    /// The parts of a glyph that could be counted both times, `self` before its repairs and `after` them.
    fn beside<'f>(&'f self, after: &'f Faults) -> impl Iterator<Item = (&'f Tally, &'f Tally)> {
        let layers = self.layers.iter().zip(&after.layers).filter_map(|(a, b)| a.as_ref().zip(b.as_ref()));
        std::iter::once((&self.across, &after.across)).chain(layers)
    }

    /// The checks that find more errors and warnings on the glyph `after` its repairs than there were, by their ids.
    pub(super) fn raised(&self, after: &Faults) -> Vec<Raised> {
        let mut sums: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
        for (then, now) in self.beside(after) {
            for (check, n) in &then.checks {
                sums.entry(*check).or_default().0 += n;
            }
            for (check, n) in &now.checks {
                sums.entry(*check).or_default().1 += n;
            }
        }
        let more = sums.into_iter().filter(|(_, (before, after))| after > before);
        more.map(|(check, (before, after))| Raised { check, before, after }).collect()
    }
}

impl Harm {
    pub(super) fn id(self) -> &'static str {
        match self {
            Harm::Faults { .. } => "faults",
            Harm::Shape => "shape",
            Harm::Blending => "blending",
        }
    }

    pub(super) fn reason(self) -> String {
        match self {
            Harm::Faults { before, after } if after > before => format!("taken back: it leaves {after} problems where there were {before}"),
            Harm::Faults { .. } => "taken back: it makes a worse problem than those it solves".into(),
            Harm::Shape => "taken back: the glyph would not show the same any more; safeOnly: false makes the fix all the same".into(),
            Harm::Blending => "taken back: the glyph's masters would not interpolate any more".into(),
        }
    }
}

impl<'r> Guard<'r> {
    /// Faults count by the outline checks of the run's profile, whichever of them the call selects, and by those selected.
    pub(super) fn new(font: &Font, run: &'r Run, facts: Facts, safe_only: bool) -> Guard<'r> {
        let ids: HashSet<&str> = run.resolved.checks.iter().filter(|c| c.group == CheckGroup::Outlines).chain(&run.checks).map(|c| c.id).collect();
        let of = |scope: CheckScope| -> Vec<&'static CheckSpec> { CHECKS.iter().filter(|c| c.scope == scope && ids.contains(c.id)).collect() };
        let space = if font.masters.len() > 1 { Designspace::new(font).ok() } else { None };
        // All of them, also where no style between them is exported yet.
        let all = || MasterPairs { masters: font.masters.iter().map(|m| m.id.clone()).collect(), indicators: true };
        let masters = space.map(|space| (space, all()));
        let em = f64::from(font.units_per_em);
        let least = (em * SAME_SHAPE).max(2.0 * super::super::common::grid(font));
        Guard {
            checks: of(CheckScope::Layer),
            across: of(CheckScope::Glyph),
            run,
            facts,
            masters,
            shapes: safe_only,
            least,
            settings: DocumentSettings::read(font).0,
        }
    }

    /// Measures `layers` (ids) of `glyph`.
    pub(super) fn look(&self, font: &Font, glyph: &str, layers: &[&str]) -> Seen {
        let ctx = context(font, self.facts);
        let faults = Faults { layers: Vec::with_capacity(layers.len()), across: Tally::default() };
        let mut seen = Seen { faults, ink: Vec::new(), blends: None };
        if let Some(g) = font.glyph(glyph).filter(|_| !self.across.is_empty()) {
            let services = EngineServices::with_glyph_data(self.run.data.clone());
            let gctx = audit::GlyphCtx::new(&ctx, g, &services);
            seen.faults.across = counted(&audit::audit_glyph(&gctx, &self.across, &self.run.config).findings);
        }
        for id in layers {
            let Some((g, layer)) = find_layer(font, glyph, id) else {
                seen.faults.layers.push(None);
                seen.ink.push(None);
                continue;
            };
            let whole = !layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(_)));
            seen.faults.layers.push(whole.then(|| counted(&audit::audit_layer(&ctx, g, layer, &self.checks, &self.run.config).findings)));
            let drawn = || glyphcraft_compile::drawing::layer_outline(font, layer).ok();
            seen.ink.push(if self.shapes { drawn().and_then(|outline| Ink::of(&outline)) } else { None });
        }
        seen.blends = self.masters.as_ref().and_then(|(space, pairs)| {
            let sources = GlyphSources::of(font, space, glyph).ok()?;
            Some(check_outlines(font, &sources, pairs).ok)
        });
        seen
    }

    /// What the repair `fix` did to a glyph that it may not do. `counts`: the faults it repairs are among those counted.
    pub(super) fn harm(&self, fix: &str, counts: bool, before: &Seen, after: &Seen) -> Option<Harm> {
        if before.blends == Some(true) && after.blends == Some(false) {
            return Some(Harm::Blending);
        }
        let (mut then, mut now) = (Counts::default(), Counts::default());
        for (a, b) in before.faults.beside(&after.faults) {
            for (sum, one) in then.iter_mut().zip(&a.grades).chain(now.iter_mut().zip(&b.grades)) {
                *sum += one;
            }
        }
        // One worse fault outweighs any number of lesser ones.
        if counts && now > then {
            return Some(Harm::Faults { before: then.iter().sum(), after: now.iter().sum() });
        }
        let same = |(a, b): (&Option<Ink>, &Option<Ink>)| matches!((a, b), (Some(a), Some(b)) if !a.differs(b, self.least));
        if self.shapes && !CHANGES_SHAPE.contains(&fix) && !before.ink.iter().zip(&after.ink).all(same) {
            return Some(Harm::Shape);
        }
        None
    }
}
