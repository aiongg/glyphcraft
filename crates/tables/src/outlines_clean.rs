//! The classic outline check's repairs on `glyf` outlines ([`OutlineAction::Clean`]; rows
//! `check outlines` and `audit.checkOutlines`): coincident points, flat curves and collinear
//! points, then overlap removal and tiny contours, then the first three again.

use std::collections::BTreeSet;

use glyphcraft_pathops as po;

use super::{
    Anchor, CUBIC_MESSAGE, GlyphFailure, Outline, OutlineOptions, Parsed, Pt, Report, Work, area_of_bounds, from_po, limited, reversed, same_ordered,
    same_unordered, signed_area, to_po,
};
use crate::Result;

/// Why a glyph whose points are numbered from elsewhere stays as it is.
const PINNED: &str = "a composite places a component by point numbers that this repair would change";

/// `(overlaps, basic, keep_order)`, as in [`super::OutlineAction::Clean`].
type Steps = (bool, bool, bool);

impl Work {
    pub(super) fn clean(&mut self, selected: &[usize], steps: Steps, options: &OutlineOptions, report: &mut Report) -> Result<()> {
        let pinned = self.point_matched();
        // Base glyphs first, so a composite is judged on its repaired components.
        let depths = self.depths();
        let mut order: Vec<(usize, usize)> = selected.iter().map(|&gid| (depths.get(gid).copied().unwrap_or(0), gid)).collect();
        order.sort_unstable();
        for (_, gid) in order {
            let drawn = match self.glyphs.get(gid).map(|g| &g.parsed) {
                Some(Parsed::Simple { cubic: true, .. }) => Err(CUBIC_MESSAGE.into()),
                Some(Parsed::Simple { outline, .. }) if !outline.is_empty() => Ok(outline.clone()),
                Some(Parsed::Composite { comps, .. }) if steps.0 => match self.components_overlap(comps) {
                    Ok(true) => self.draw(gid),
                    Ok(false) => continue,
                    Err(why) => Err(why),
                },
                Some(Parsed::Bad(why)) => Err(why.clone()),
                _ => continue,
            };
            let result = drawn.and_then(|d| cleaned(&d, steps, options));
            match result {
                Ok(None) => {}
                Ok(Some(_)) if pinned.contains(&gid) => report.failed.push(GlyphFailure { glyph: self.name(gid), reason: PINNED.into() }),
                Ok(Some(outline)) => match self.set_simple(gid, outline, Vec::new(), !steps.0 && self.may_overlap(gid)) {
                    Ok(()) => {
                        report.changed.insert(gid);
                    }
                    Err(why) => self.fail(gid, why, options, report)?,
                },
                Err(why) => self.fail(gid, why, options, report)?,
            }
        }
        Ok(())
    }

    /// The glyphs a composite that matches points refers to, and that composite.
    fn point_matched(&self) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for (gid, g) in self.glyphs.iter().enumerate() {
            if let Parsed::Composite { comps, .. } = &g.parsed
                && comps.iter().any(|c| matches!(c.anchor, Anchor::Points(..)))
            {
                out.insert(gid);
                out.extend(comps.iter().map(|c| usize::from(c.gid)));
            }
        }
        out
    }
}

/// The repaired outline, or `None` when nothing changes.
fn cleaned(drawn: &Outline, (overlaps, basic, keep_order): Steps, options: &OutlineOptions) -> std::result::Result<Option<Outline>, String> {
    let flat = options.tolerance.unwrap_or(0.0);
    let mut current = drawn.clone();
    if basic {
        current = tidied(&current, flat)?;
    }
    if overlaps {
        let contours: Vec<po::Contour> = current.iter().map(|c| to_po(c)).collect();
        let union = po::OverlapOptions { grid: 1.0, open_paths: po::OpenPaths::Remove };
        let result = limited(move || po::remove_overlap(&contours, union))?;
        let mut merged = from_po(&result)?;
        if signed_area(&current) < 0.0 {
            merged = merged.iter().map(|c| reversed(c)).collect();
        }
        if !same_unordered(&current, &merged) {
            current = merged;
        }
        current.retain(|c| c.iter().filter(|p| p.on).count() > 4 || area_of_bounds(c) >= options.min_area);
        if basic {
            current = tidied(&current, flat)?;
        }
    }
    if keep_order {
        let at = |p: &Pt, q: &Pt| p.x == q.x && p.y == q.y;
        current.sort_by_key(|c| c.first().and_then(|p| drawn.iter().position(|old| old.iter().any(|q| at(p, q)))).unwrap_or(usize::MAX));
    }
    Ok((!same_ordered(drawn, &current)).then_some(current))
}

/// Each contour without its coincident points, flat curves and collinear points; a contour that
/// loses no point stays as it is.
fn tidied(outline: &Outline, flat: f64) -> std::result::Result<Outline, String> {
    let mut out = Vec::with_capacity(outline.len());
    for c in outline {
        // A contour with no on-curve point has no segment these tests look at.
        if c.len() < 2 || !c.iter().any(|p| p.on) {
            out.push(c.clone());
            continue;
        }
        let tidy = po::tidy_up_straightening(&to_po(c), None, flat).map_err(|e| e.to_string())?;
        if tidy.nodes.len() == c.len() {
            out.push(c.clone());
        } else {
            out.extend(from_po(std::slice::from_ref(&tidy))?);
        }
    }
    Ok(out)
}
