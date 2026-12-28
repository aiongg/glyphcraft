//! Where a TrueType composite glyph puts its components.
//!
//! - A component's offset is in the composite's units, or in the component's own scale when only
//!   `SCALED_COMPONENT_OFFSET` is set ([`offset`]); the document has the first kind.
//! - A component placed by point matching lies where its point meets a point of the components
//!   before it ([`Points::offsets`]). Points are counted as the format counts them: every point of
//!   the outline, components of components included.
//! - At a location of a variable font ([`Place`]) the points and the offsets have moved by their
//!   `gvar` deltas, in whole units as the layers of that location have them. The deltas of a
//!   component placed by point matching say nothing: it follows its points.
//!
//! Input is untrusted: at most [`MAX_POINTS`] points and components are looked at for the default
//! location of one font and for one glyph at another location, and components are followed
//! [`MAX_DEPTH`] deep. A matched component past either has no offset, and neither has one that
//! names a point which is not there or which comes after a component whose points are not known.

use skrifa::raw::tables::glyf::{Anchor, Component, CompositeGlyph, CompositeGlyphFlags, Glyf, Glyph, PointFlags, SimpleGlyph};
use skrifa::raw::tables::gvar::{DeltaBuffers, Gvar};
use skrifa::raw::tables::loca::{Loca, LocaGlyph};
use skrifa::raw::types::{F2Dot14, Fixed, GlyphId, Point};

/// Most points and components looked at to match points.
const MAX_POINTS: usize = 2_000_000;
/// Most levels of components inside one another.
const MAX_DEPTH: usize = 8;

/// The rounding of fontTools' `otRound`.
pub(crate) fn ot_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// The points of a simple glyph, then its four phantom points.
pub(crate) fn simple_points(glyph: &SimpleGlyph) -> Vec<Point<Fixed>> {
    let own = glyph.points().map(|p| Point::new(Fixed::from_i32(i32::from(p.x)), Fixed::from_i32(i32::from(p.y))));
    own.chain([Point::new(Fixed::ZERO, Fixed::ZERO); 4]).collect()
}

/// A location of a variable font.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a, 'f> {
    pub(crate) gvar: Option<&'a Gvar<'f>>,
    pub(crate) coords: &'a [F2Dot14],
    /// How many tuples a glyph has in `gvar`.
    pub(crate) tuples: &'a dyn Fn(GlyphId) -> usize,
}

impl<'a, 'f> Place<'a, 'f> {
    fn varies(&self, gid: GlyphId) -> Option<&'a Gvar<'f>> {
        self.gvar.filter(|_| (self.tuples)(gid) > 0)
    }

    /// Where the points of the simple glyph `gid` ([`simple_points`]) lie, without the phantom ones;
    /// `None` where its variations are damaged.
    pub(crate) fn points(&self, gid: GlyphId, points: &[Point<Fixed>], ends: &[u16]) -> Option<Vec<(f64, f64)>> {
        let mut deltas = vec![Point::new(Fixed::ZERO, Fixed::ZERO); points.len()];
        if let Some(gvar) = self.varies(gid) {
            let mut flags = vec![PointFlags::default(); points.len()];
            let mut iup = deltas.clone();
            let mut buffers = DeltaBuffers { deltas: &mut deltas, iup: &mut iup };
            gvar.simple_deltas(gid, self.coords, points, &mut flags, ends, &mut buffers)?;
        }
        let moved = |(p, d): (&Point<Fixed>, &Point<Fixed>)| (ot_round(p.x.to_f64() + d.x.to_f64()), ot_round(p.y.to_f64() + d.y.to_f64()));
        Some(points.iter().zip(&deltas).take(points.len().saturating_sub(4)).map(moved).collect())
    }

    /// How far each of the `count` components of the composite `gid` moves; `None` where its
    /// variations are damaged.
    fn deltas(&self, gid: GlyphId, count: usize) -> Option<Vec<(f64, f64)>> {
        let mut deltas = vec![Point::new(Fixed::ZERO, Fixed::ZERO); count.saturating_add(4)];
        if let Some(gvar) = self.varies(gid) {
            gvar.composite_deltas(gid, self.coords, &mut deltas)?;
        }
        Some(deltas.iter().take(count).map(|d| (d.x.to_f64(), d.y.to_f64())).collect())
    }
}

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
    /// The default location without one.
    place: Option<Place<'a, 'f>>,
    /// Points and components that may still be looked at.
    left: usize,
    /// Delta applications (points times tuples) that may still be made.
    pub(crate) work: usize,
}

impl<'a, 'f> Points<'a, 'f> {
    /// For every glyph of a font at its default location.
    pub(crate) fn new(glyf: &'a Glyf<'f>, loca: &'a Loca<'f>) -> Self {
        Self { glyf, loca, place: None, left: MAX_POINTS, work: usize::MAX }
    }

    /// For one glyph at `place`, with at most `work` delta applications.
    pub(crate) fn at(glyf: &'a Glyf<'f>, loca: &'a Loca<'f>, place: Place<'a, 'f>, work: usize) -> Self {
        Self { glyf, loca, place: Some(place), left: MAX_POINTS, work }
    }

    /// The offset of each component of `glyph`, which is glyph `gid`, matched points worked out;
    /// `None` for one that names a point the outlines do not have. No list at all where the
    /// variations of the glyph are damaged or need too much work.
    pub(crate) fn offsets(&mut self, gid: GlyphId, glyph: &CompositeGlyph) -> Option<Vec<Option<(f64, f64)>>> {
        let stated = self.stated(gid, glyph)?;
        if stated.iter().all(Option::is_some) {
            return Some(stated);
        }
        Some(self.matched(glyph, stated, 0).0)
    }

    /// Counts `n` points or components of glyph `gid`; `false`, and nothing left of what ran out, past a limit.
    fn charge(&mut self, gid: GlyphId, n: usize) -> bool {
        let tuples = self.place.map_or(0, |place| (place.tuples)(gid));
        let (left, work) = (self.left.checked_sub(n), self.work.checked_sub(n.saturating_mul(tuples.saturating_add(1))));
        (self.left, self.work) = (left.unwrap_or(0), work.unwrap_or(0));
        left.is_some() && work.is_some()
    }

    /// The offset each component states; `None` for one placed by point matching.
    fn stated(&mut self, gid: GlyphId, glyph: &CompositeGlyph) -> Option<Vec<Option<(f64, f64)>>> {
        let stated: Vec<_> = glyph.components().map(|c| offset(&c)).collect();
        let Some(place) = self.place else { return Some(stated) };
        // Only the deltas are counted: a glyph is within the limit of points at every location or at none.
        self.work = self.work.checked_sub(stated.len().saturating_add(4).saturating_mul((place.tuples)(gid))).unwrap_or(0);
        if self.work == 0 {
            return None;
        }
        let deltas = place.deltas(gid, stated.len())?;
        Some(stated.into_iter().zip(deltas).map(|(at, (dx, dy))| at.map(|(x, y)| (ot_round(x + dx), ot_round(y + dy)))).collect())
    }

    /// `offsets` with those of the matched components, and the composite's points; `None` for the
    /// points where those of a component are not known, since the ones after it have other numbers then.
    #[allow(clippy::type_complexity)]
    fn matched(
        &mut self,
        glyph: &CompositeGlyph,
        mut offsets: Vec<Option<(f64, f64)>>,
        depth: usize,
    ) -> (Vec<Option<(f64, f64)>>, Option<Vec<(f64, f64)>>) {
        let mut placed: Vec<(f64, f64)> = Vec::new();
        let mut whole = true;
        for (comp, at) in glyph.components().zip(&mut offsets) {
            // Nothing after it can be counted, but what is matched to a point before it still can.
            if !whole && at.is_some() {
                continue;
            }
            let t = comp.transform;
            let (xx, yx, xy, yy) = (t.xx.to_f64(), t.yx.to_f64(), t.xy.to_f64(), t.yy.to_f64());
            let own: Option<Vec<(f64, f64)>> = self
                .points(GlyphId::new(comp.glyph.to_u32()), depth.saturating_add(1))
                .map(|points| points.into_iter().map(|(x, y)| (x * xx + y * xy, x * yx + y * yy)).collect());
            if let Anchor::Point { base, component } = comp.anchor {
                *at = own.as_ref().and_then(|own| {
                    let (to, from) = (placed.get(usize::from(base))?, own.get(usize::from(component))?);
                    Some((to.0 - from.0, to.1 - from.1))
                });
            }
            match (own, *at) {
                (Some(own), Some((dx, dy))) if whole => placed.extend(own.into_iter().map(|(x, y)| (x + dx, y + dy))),
                _ => whole = false,
            }
        }
        (offsets, whole.then_some(placed))
    }

    /// The points of glyph `gid`; `None` past a limit or for a glyph that cannot be read.
    fn points(&mut self, gid: GlyphId, depth: usize) -> Option<Vec<(f64, f64)>> {
        if !self.charge(gid, 1) {
            return None;
        }
        match self.loca.get(gid, self.glyf)? {
            LocaGlyph::Glyph(Glyph::Simple(s)) => {
                if !self.charge(gid, s.num_points()) {
                    return None;
                }
                match self.place {
                    Some(place) => {
                        let ends: Vec<u16> = s.end_pts_of_contours().iter().map(|e| e.get()).collect();
                        place.points(gid, &simple_points(&s), &ends)
                    }
                    None => Some(s.points().map(|p| (f64::from(p.x), f64::from(p.y))).collect()),
                }
            }
            LocaGlyph::Glyph(Glyph::Composite(c)) if depth < MAX_DEPTH => {
                let stated = self.stated(gid, &c)?;
                let points = self.matched(&c, stated, depth).1?;
                // They are copied at each level.
                self.charge(gid, points.len()).then_some(points)
            }
            LocaGlyph::Glyph(Glyph::Composite(_)) => None,
            _ => Some(Vec::new()),
        }
    }
}

#[cfg(test)]
#[path = "composite_tests.rs"]
mod tests;
