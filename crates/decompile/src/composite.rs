//! Where a TrueType composite glyph puts its components.
//!
//! - A component's offset is in the composite's units, or in the component's own scale when only
//!   `SCALED_COMPONENT_OFFSET` is set ([`offset`]); the document has the first kind.
//! - A component placed by point matching lies where its point meets a point of the components
//!   before it ([`Points::offsets`]). Points are counted as the format counts them: every point of
//!   the outline, components of components included.
//!
//! Input is untrusted: at most [`MAX_POINTS`] points are looked at for one font and components are
//! followed [`MAX_DEPTH`] deep; a component past either has no offset.

use skrifa::raw::tables::glyf::{Anchor, Component, CompositeGlyph, CompositeGlyphFlags, Glyf, Glyph};
use skrifa::raw::tables::loca::{Loca, LocaGlyph};
use skrifa::raw::types::GlyphId;

/// Most points looked at to match points, for the whole font.
const MAX_POINTS: usize = 2_000_000;
/// Most levels of components inside one another.
const MAX_DEPTH: usize = 8;

/// A component's offset in the composite's units; `None` for one placed by point matching.
pub(crate) fn offset(comp: &Component) -> Option<(f64, f64)> {
    let Anchor::Offset { x, y } = comp.anchor else { return None };
    let (x, y) = (f64::from(x), f64::from(y));
    let scaled = CompositeGlyphFlags::SCALED_COMPONENT_OFFSET;
    if !comp.flags.contains(scaled) || comp.flags.contains(CompositeGlyphFlags::UNSCALED_COMPONENT_OFFSET) {
        return Some((x, y));
    }
    // The length of a matrix row as FreeType works it out, which other renderers follow.
    let length = |a: f64, b: f64| {
        let (a, b) = (a.abs(), b.abs());
        if a > b { a + b * 3.0 / 8.0 } else { b + a * 3.0 / 8.0 }
    };
    let t = comp.transform;
    Some((x * length(t.xx.to_f64(), t.xy.to_f64()), y * length(t.yy.to_f64(), t.yx.to_f64())))
}

/// Reads the points components are matched by.
pub(crate) struct Points<'a, 'f> {
    glyf: &'a Glyf<'f>,
    loca: &'a Loca<'f>,
    left: usize,
}

impl<'a, 'f> Points<'a, 'f> {
    pub(crate) fn new(glyf: &'a Glyf<'f>, loca: &'a Loca<'f>) -> Self {
        Self { glyf, loca, left: MAX_POINTS }
    }

    /// The offset of each component of `glyph`, matched points worked out; `None` for one that
    /// names a point the outlines do not have.
    pub(crate) fn offsets(&mut self, glyph: &CompositeGlyph) -> Vec<Option<(f64, f64)>> {
        if !glyph.components().any(|c| matches!(c.anchor, Anchor::Point { .. })) {
            return glyph.components().map(|c| offset(&c)).collect();
        }
        self.place(glyph, 0).0
    }

    /// Each component's offset, and the composite's points.
    #[allow(clippy::type_complexity)]
    fn place(&mut self, glyph: &CompositeGlyph, depth: usize) -> (Vec<Option<(f64, f64)>>, Vec<(f64, f64)>) {
        let (mut offsets, mut placed) = (Vec::new(), Vec::new());
        for comp in glyph.components() {
            let t = comp.transform;
            let (xx, yx, xy, yy) = (t.xx.to_f64(), t.yx.to_f64(), t.xy.to_f64(), t.yy.to_f64());
            let own: Option<Vec<(f64, f64)>> = self
                .points(GlyphId::new(comp.glyph.to_u32()), depth + 1)
                .map(|points| points.into_iter().map(|(x, y)| (x * xx + y * xy, x * yx + y * yy)).collect());
            let at = match comp.anchor {
                Anchor::Offset { .. } => offset(&comp),
                Anchor::Point { base, component } => own.as_ref().and_then(|own| {
                    let (to, from): (&(f64, f64), &(f64, f64)) = (placed.get(usize::from(base))?, own.get(usize::from(component))?);
                    Some((to.0 - from.0, to.1 - from.1))
                }),
            };
            let (dx, dy) = at.unwrap_or_default();
            placed.extend(own.unwrap_or_default().into_iter().map(|(x, y)| (x + dx, y + dy)));
            offsets.push(at);
        }
        (offsets, placed)
    }

    /// The points of glyph `gid`; `None` past a limit or for a glyph that cannot be read.
    fn points(&mut self, gid: GlyphId, depth: usize) -> Option<Vec<(f64, f64)>> {
        let points = match self.loca.get(gid, self.glyf)? {
            LocaGlyph::Glyph(Glyph::Simple(s)) => {
                self.left = self.left.checked_sub(s.num_points())?;
                s.points().map(|p| (f64::from(p.x), f64::from(p.y))).collect()
            }
            LocaGlyph::Glyph(Glyph::Composite(c)) if depth < MAX_DEPTH => {
                let points = self.place(&c, depth).1;
                self.left = self.left.checked_sub(points.len().saturating_add(1))?;
                points
            }
            LocaGlyph::Glyph(Glyph::Composite(_)) => return None,
            _ => Vec::new(),
        };
        Some(points)
    }
}

#[cfg(test)]
#[path = "composite_tests.rs"]
mod tests;
