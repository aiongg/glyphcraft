//! The view transform between font units and screen points.

use glyphcraft_components::placed::has_inverse;
use glyphcraft_geom::{Affine, Point};

/// How font units map to the screen: `screen = origin + (x · scale, −y · scale)`. The y axis
/// flips because font units grow upwards and screen points downwards. A glyph that is open where a
/// copy of it stands in another glyph goes through the copy's place first ([`View::placed`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Screen points per font unit, before the place. Read it through [`View::scale`], which repairs bad values.
    pub scale: f64,
    /// Where the font origin (0, 0) sits on screen, before the place.
    pub origin: Point,
    /// The units of the edited glyph to those `scale` and `origin` are for; `None` where they are the same.
    place: Option<Affine>,
}

impl Default for View {
    fn default() -> Self {
        Self { scale: 1.0, origin: Point::ZERO, place: None }
    }
}

impl View {
    /// Smallest and largest scale the tools work with; anything else is clamped.
    pub const SCALE_RANGE: std::ops::RangeInclusive<f64> = 1e-4..=1e4;

    pub fn new(scale: f64, origin: Point) -> Self {
        Self { scale, origin, place: None }
    }

    /// This view of a glyph whose copy stands in the viewed one by `place`: its points are in the original's units. A
    /// place that points can't be taken back through is left out.
    pub fn placed(self, place: Affine) -> Self {
        Self { place: Some(place).filter(|place| has_inverse(*place)), ..self }
    }

    /// Screen points per unit of the edited glyph, on average where its place stretches it, within [`View::SCALE_RANGE`].
    pub fn scale(&self) -> f64 {
        let stretch = self.place.map_or(1.0, |place| place.determinant().abs().sqrt());
        (self.zoom() * stretch).clamp(*Self::SCALE_RANGE.start(), *Self::SCALE_RANGE.end())
    }

    /// The scale before the place, clamped to [`View::SCALE_RANGE`]; 1 when it is not a positive number.
    fn zoom(&self) -> f64 {
        if self.scale.is_finite() && self.scale > 0.0 { self.scale.clamp(*Self::SCALE_RANGE.start(), *Self::SCALE_RANGE.end()) } else { 1.0 }
    }

    fn origin(&self) -> Point {
        if self.origin.x.is_finite() && self.origin.y.is_finite() { self.origin } else { Point::ZERO }
    }

    /// Font units to screen points.
    pub fn to_screen(self, p: Point) -> Point {
        let s = self.zoom();
        let o = self.origin();
        let p = self.place.map_or(p, |place| place * p);
        Point::new(o.x + p.x * s, o.y - p.y * s)
    }

    /// Screen points to font units.
    pub fn to_font(self, p: Point) -> Point {
        let s = self.zoom();
        let o = self.origin();
        let p = Point::new((p.x - o.x) / s, (o.y - p.y) / s);
        self.place.map_or(p, |place| place.inverse() * p)
    }

    /// A distance in screen points as units of the edited glyph. Negative or non-finite distances count as 0.
    pub fn units(&self, screen_points: f64) -> f64 {
        if screen_points.is_finite() && screen_points > 0.0 { screen_points / self.scale() } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_view_goes_through_the_place_and_back() {
        let plain = View::new(2.0, Point::new(300.0, 500.0));
        let places = [
            Affine::translate((120.0, -30.0)),
            Affine::new([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0]),
            Affine::rotate(std::f64::consts::FRAC_PI_2),
            Affine::translate((40.0, 90.0)) * Affine::rotate(30f64.to_radians()),
            Affine::scale(0.5),
        ];
        for place in places {
            let view = plain.placed(place);
            for p in [Point::ZERO, Point::new(120.0, -40.0), Point::new(-7.0, 700.0)] {
                assert!((view.to_screen(p) - plain.to_screen(place * p)).hypot() < 1e-9, "{place:?} {p:?}");
                assert!((view.to_font(view.to_screen(p)) - p).hypot() < 1e-9, "{place:?} {p:?}");
            }
            let one = (view.to_screen(Point::new(1.0, 0.0)) - view.to_screen(Point::ZERO)).hypot();
            assert!((view.scale() - one).abs() < 1e-9 && (view.units(one) - 1.0).abs() < 1e-9, "{place:?}");
        }
    }

    #[test]
    fn a_place_without_a_way_back_is_left_out() {
        let plain = View::new(2.0, Point::new(300.0, 500.0));
        for place in [Affine::scale(0.0), Affine::scale(f64::NAN), Affine::translate((f64::INFINITY, 0.0))] {
            assert_eq!(plain.placed(place), plain, "{place:?}");
        }
    }
}
