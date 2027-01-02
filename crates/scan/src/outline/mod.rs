//! One picture of a letter to closed cubic paths in font units, with few nodes, nodes at the
//! extremes, straight stems and true corners.
//!
//! | Step | Module |
//! |---|---|
//! | The half-ink contour below a pixel, moved by the offset | [`contour`] |
//! | Corners, straight runs, nodes at the extremes, one cubic per piece, spare nodes out | [`shape`] |
//! | Lines made upright or level, stems measured and set to a width | [`stems`] |
//!
//! Every size is a share of the height of the type (not of the letter), so that an `m` and an `H`
//! of one page are treated alike.

mod contour;
mod shape;
mod stems;

use glyphcraft_geom::{BezPath, Point};

use crate::{Error, Picture, progress};

/// The tolerance, as a share of the type height: larger gives fewer nodes and a looser outline.
pub const TOLERANCE_SHARE: f64 = 0.0065;
/// The tolerance, in units, that goes without saying for letters whose small ones are `x_height` units high.
pub fn usual_tolerance(x_height: f64) -> f64 {
    (TOLERANCE_SHARE * crate::reading::TYPE_PER_X * x_height).round().max(1.0)
}

/// The least tolerance in pixels of the picture: a small picture cannot show finer detail.
const TOLERANCE_PIXELS: f64 = 0.45;
/// The angle, in degrees, over which a bend is a corner: larger gives fewer corners.
pub const DEFAULT_CORNERS: f64 = 38.0;
/// The ink, from 0 to 1, at which the outline runs.
pub const DEFAULT_THRESHOLD: f64 = 0.5;
/// Parts with less area than this share of the type height squared are dropped: larger drops more.
pub const SPECK_SHARE: f64 = 0.0022;

/// How the pixels of a picture lie in the font.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// The height of the type (the capitals) in pixels of the picture.
    pub type_px: f64,
    /// The same height in units.
    pub type_units: f64,
    /// The pixel, counted from the bottom left corner, that becomes the point `(0, 0)`.
    pub origin: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How far, in units, the outline may stray from the ink; `None` for [`TOLERANCE_SHARE`].
    pub tolerance: Option<f64>,
    /// Degrees, above 5 and below 175.
    pub corners: f64,
    /// Units the ink grows (below 0: shrinks). Stopped before a stroke breaks or a counter closes.
    pub offset: f64,
    /// A width, in units, for all upright stems; `None` leaves them.
    pub upright: Option<f64>,
    /// A width, in units, for all level stems; `None` leaves them.
    pub level: Option<f64>,
    pub threshold: f64,
    /// Parts with less area than this, in square units, are dropped; `None` for [`SPECK_SHARE`].
    pub speck: Option<f64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { tolerance: None, corners: DEFAULT_CORNERS, offset: 0.0, upright: None, level: None, threshold: DEFAULT_THRESHOLD, speck: None }
    }
}

/// A straight stem of the outline, in units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    pub upright: bool,
    pub width: f64,
    /// The middle of the stem: x of an upright one, y of a level one.
    pub at: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Outline {
    /// Closed paths, outer ones counter-clockwise.
    pub paths: Vec<BezPath>,
    /// The stems as they were measured, before a width was given to them.
    pub stems: Vec<Stem>,
    /// The offset that was applied, in units: less than asked where a stroke would have broken.
    pub offset: f64,
}

/// The outline of the letter in `picture`.
pub fn trace(picture: &Picture, scale: &Scale, settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Outline, Error> {
    let finite = |v: f64| v.is_finite();
    if !(finite(scale.type_px) && (2.0..=1e5).contains(&scale.type_px)) {
        return Err(Error::BadSetting("the type height in pixels must be from 2 to 100000"));
    }
    if !(finite(scale.type_units) && (1e-3..=1e6).contains(&scale.type_units) && finite(scale.origin.x) && finite(scale.origin.y)) {
        return Err(Error::BadSetting("the type height in units must be above 0"));
    }
    if !(settings.threshold > 0.0 && settings.threshold < 1.0) {
        return Err(Error::BadSetting("the threshold must be above 0 and below 1"));
    }
    if !(settings.corners > 5.0 && settings.corners < 175.0) {
        return Err(Error::BadSetting("the corner angle must be above 5 and below 175 degrees"));
    }
    if !finite(settings.offset) || [settings.tolerance, settings.upright, settings.level].into_iter().flatten().any(|v| !(finite(v) && v > 0.0)) {
        return Err(Error::BadSetting("tolerance and stem widths must be above 0"));
    }
    if settings.speck.is_some_and(|v| !(finite(v) && v >= 0.0)) {
        return Err(Error::BadSetting("the smallest speck must be 0 or more"));
    }

    let soft = contour::loops(picture, scale, settings, cancel)?;
    // Units of one working pixel.
    let unit = scale.type_units / soft.type_px;
    let tolerance = settings.tolerance.map_or((TOLERANCE_SHARE * soft.type_px).max(TOLERANCE_PIXELS * soft.zoom), |t| t / unit).max(0.05);
    let spec = shape::Spec { h: soft.type_px, pixel: soft.zoom, tolerance, corners: settings.corners };
    let mut shapes = Vec::with_capacity(soft.loops.len());
    for (i, points) in soft.loops.iter().enumerate() {
        progress::of(i, soft.loops.len());
        if cancel() {
            return Err(Error::Cancelled);
        }
        let segments = shape::fit(points, &spec);
        if segments.len() > 1 || segments.first().is_some_and(|s| s.curve) {
            shapes.push(segments);
        }
    }
    stems::straighten(&mut shapes, soft.type_px);
    let found = stems::measure(&shapes, soft.type_px);
    stems::set_widths(&mut shapes, &found, settings.upright.map(|w| w / unit), settings.level.map(|w| w / unit));

    let place = |p: Point| {
        Point::new(
            (p.x / soft.zoom - scale.origin.x) * scale.type_units / scale.type_px,
            (p.y / soft.zoom - scale.origin.y) * scale.type_units / scale.type_px,
        )
    };
    let paths = shapes
        .iter()
        .filter_map(|segments| {
            let mut path = BezPath::new();
            path.move_to(place(segments.first()?.p0));
            for s in segments {
                if s.curve {
                    path.curve_to(place(s.c1), place(s.c2), place(s.p3));
                } else {
                    path.line_to(place(s.p3));
                }
            }
            path.close_path();
            Some(path)
        })
        .collect();
    let stems = found
        .iter()
        .map(|s| {
            let middle = if s.upright { place(Point::new(s.at, 0.0)).x } else { place(Point::new(0.0, s.at)).y };
            Stem { upright: s.upright, width: s.width * unit, at: middle }
        })
        .collect();
    Ok(Outline { paths, stems, offset: soft.offset * unit })
}

#[cfg(test)]
mod tests;
