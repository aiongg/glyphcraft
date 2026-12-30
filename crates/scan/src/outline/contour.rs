//! The ink's contour below a pixel, moved outward or inward by the offset.

use glyphcraft_geom::Point;

use super::{SPECK_SHARE, Scale, Settings};
use crate::raster::{Field, parts};
use crate::{Error, Picture};

/// The least type height, in working pixels: a smaller picture is enlarged to it, which places the
/// contour more finely.
const LEAST_TYPE_PX: f64 = 420.0;
/// The most: a larger picture is made smaller, which costs less and loses nothing a node can show.
const MOST_TYPE_PX: f64 = 900.0;
/// Most enlargement.
const MOST_ZOOM: f64 = 16.0;
/// Most working pixels.
const WORK_PIXELS: f64 = 6e6;
/// The blur before the contour, as a share of the type height: larger removes more tremble of
/// the edge and rounds corners and thin joints more.
const BLUR_SHARE: f64 = 0.007;
/// The least blur in working pixels, which removes the pixel steps.
const LEAST_BLUR: f64 = 0.6;
/// The least blur in pixels of the picture: less keeps the steps of small type.
const LEAST_PICTURE_BLUR: f64 = 0.55;
/// Most offset, as a share of the type height.
const MOST_OFFSET_SHARE: f64 = 0.25;
/// Halvings that find the largest offset that breaks nothing.
const OFFSET_SEARCH: usize = 8;
/// Most contours.
const MAX_LOOPS: usize = 10_000;
/// Most points over all contours.
const MAX_POINTS: usize = 1_000_000;

pub(super) struct Soft {
    /// Closed contours in working pixels, y up, ink on the left.
    pub loops: Vec<Vec<Point>>,
    /// The type height in working pixels.
    pub type_px: f64,
    /// Working pixels of one pixel of the picture.
    pub zoom: f64,
    /// The offset applied, in working pixels.
    pub offset: f64,
}

pub(super) fn loops(picture: &Picture, scale: &Scale, settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Soft, Error> {
    let pixels = f64::from(picture.width()) * f64::from(picture.height());
    let zoom = (scale.type_px.clamp(LEAST_TYPE_PX, MOST_TYPE_PX) / scale.type_px).min(MOST_ZOOM).min((WORK_PIXELS / pixels).sqrt());
    let h = scale.type_px * zoom;
    let wanted = (settings.offset / scale.type_units * h).clamp(-MOST_OFFSET_SHARE * h, MOST_OFFSET_SHARE * h);
    let pad = 3 + wanted.max(0.0).ceil() as usize;
    let scaled = Field::of(picture).scaled(zoom);
    if cancel() {
        return Err(Error::Cancelled);
    }
    let mut field = scaled.padded(pad).blurred((BLUR_SHARE * h).max(LEAST_PICTURE_BLUR * zoom).max(LEAST_BLUR));
    if cancel() {
        return Err(Error::Cancelled);
    }
    let level = settings.threshold as f32;
    let speck = settings.speck.map_or(SPECK_SHARE * h * h, |a| a * (h / scale.type_units) * (h / scale.type_units));
    let mut offset = 0.0;
    let mut cut = level;
    if wanted.abs() > 0.01 {
        let distance = signed_distance(&field, level, wanted.abs() + 2.0)?;
        offset = safe_offset(&distance, wanted, speck, cancel)?;
        field = Field { w: distance.w, h: distance.h, v: distance.v.iter().map(|d| d + offset as f32).collect() };
        cut = 0.0;
    }
    let mut loops = march(&field, cut)?;
    // Field pixels (rows down, centres whole) to working pixels of the picture, y up.
    let height = scaled.h as f64;
    for points in &mut loops {
        for p in points.iter_mut() {
            *p = Point::new(p.x - pad as f64 + 0.5, height - (p.y - pad as f64 + 0.5));
        }
    }
    loops.retain(|points| points.len() >= 8 && area(points).abs() > speck);
    if loops.len() > MAX_LOOPS || loops.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
        return Err(Error::TooDetailed);
    }
    Ok(Soft { loops, type_px: h, zoom, offset })
}

/// Signed area: positive counter-clockwise (y up).
fn area(points: &[Point]) -> f64 {
    points.iter().zip(points.iter().cycle().skip(1)).map(|(p, q)| p.x * q.y - q.x * p.y).sum::<f64>() / 2.0
}

/// Distance of every pixel from the contour, positive in the ink, no further than `reach`.
fn signed_distance(field: &Field, level: f32, reach: f64) -> Result<Field, Error> {
    let mut distance = Field::new(field.w, field.h, reach as f32);
    for points in march(field, level)? {
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let low = |u: f64, v: f64| (u.min(v) - reach).floor().max(0.0) as usize;
            let high = |u: f64, v: f64, n: usize| ((u.max(v) + reach).ceil().max(0.0) as usize).min(n.saturating_sub(1));
            let along = *b - *a;
            let length = along.hypot2();
            for y in low(a.y, b.y)..=high(a.y, b.y, field.h) {
                for x in low(a.x, b.x)..=high(a.x, b.x, field.w) {
                    let p = Point::new(x as f64, y as f64);
                    let t = if length > 0.0 { ((p - *a).dot(along) / length).clamp(0.0, 1.0) } else { 0.0 };
                    let d = (p - (*a + along * t)).hypot() as f32;
                    if d < distance.get(x as isize, y as isize) {
                        distance.set(x, y, d);
                    }
                }
            }
        }
    }
    for (d, v) in distance.v.iter_mut().zip(&field.v) {
        if *v <= level {
            *d = -*d;
        }
    }
    Ok(distance)
}

/// The number of ink parts and of paper parts larger than a speck.
fn topology(distance: &Field, offset: f64, speck: f64) -> (usize, usize) {
    let mask: Vec<bool> = distance.v.iter().map(|d| d + offset as f32 > 0.0).collect();
    let count = |want: bool, corners: bool| parts(&mask, distance.w, want, corners).into_iter().filter(|&a| a as f64 > speck).count();
    (count(true, true), count(false, false))
}

/// `wanted`, or the largest part of it that keeps every part of ink and paper as it is.
fn safe_offset(distance: &Field, wanted: f64, speck: f64, cancel: &dyn Fn() -> bool) -> Result<f64, Error> {
    let before = topology(distance, 0.0, speck);
    if topology(distance, wanted, speck) == before {
        return Ok(wanted);
    }
    let (mut good, mut bad) = (0.0, wanted);
    for _ in 0..OFFSET_SEARCH {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let middle = (good + bad) / 2.0;
        if topology(distance, middle, speck) == before {
            good = middle;
        } else {
            bad = middle;
        }
    }
    Ok(good)
}

/// The closed contours of `field` at `level` (marching squares), ink on the left as seen on
/// screen; the field's border must be below the level. Saddles are decided by the middle of the
/// cell.
fn march(field: &Field, level: f32) -> Result<Vec<Vec<Point>>, Error> {
    const NONE: u32 = u32::MAX;
    let (w, h) = (field.w, field.h);
    if w < 2 || h < 2 {
        return Ok(Vec::new());
    }
    // An edge is its left or upper pixel times two, plus one for an upright edge.
    let edges = w.saturating_mul(h).saturating_mul(2);
    if edges >= NONE as usize {
        return Err(Error::TooLarge);
    }
    let mut next = vec![NONE; edges];
    let mut crossings = 0usize;
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let at = |dx: usize, dy: usize| field.get((x + dx) as isize, (y + dy) as isize);
            let (tl, tr, br, bl) = (at(0, 0), at(1, 0), at(1, 1), at(0, 1));
            let inside = [tl > level, tr > level, br > level, bl > level];
            if inside.iter().all(|&i| i) || !inside.iter().any(|&i| i) {
                continue;
            }
            // Top, right, bottom, left, each from one corner to the next clockwise.
            let ids = [2 * (y * w + x), 2 * (y * w + x + 1) + 1, 2 * ((y + 1) * w + x), 2 * (y * w + x) + 1];
            let ends = [(inside[0], inside[1]), (inside[1], inside[2]), (inside[2], inside[3]), (inside[3], inside[0])];
            let connected = (tl + tr + br + bl) / 4.0 > level;
            for (i, (from, to)) in ends.into_iter().enumerate() {
                // Starts where the walk round the cell enters the ink.
                if from || !to {
                    continue;
                }
                let leaves = |j: &usize| ends.get(*j).is_some_and(|&(a, b)| a && !b);
                let found = if connected { (1..4).map(|k| (i + 4 - k) % 4).find(leaves) } else { (1..4).map(|k| (i + k) % 4).find(leaves) };
                if let (Some(&a), Some(&b)) = (ids.get(i), found.and_then(|j| ids.get(j)))
                    && let Some(slot) = next.get_mut(a)
                {
                    *slot = b as u32;
                    crossings += 1;
                }
            }
        }
    }
    if crossings > MAX_POINTS.saturating_mul(4) {
        return Err(Error::TooDetailed);
    }
    let point = |id: usize| {
        let (cell, upright) = (id / 2, id % 2 == 1);
        let (x, y) = (cell % w, cell / w);
        let (x2, y2) = if upright { (x, y + 1) } else { (x + 1, y) };
        let (a, b) = (field.get(x as isize, y as isize), field.get(x2 as isize, y2 as isize));
        let t = if (b - a).abs() > 1e-12 { f64::from((level - a) / (b - a)).clamp(0.0, 1.0) } else { 0.5 };
        Point::new(x as f64 + t * (x2 - x) as f64, y as f64 + t * (y2 - y) as f64)
    };
    let mut loops = Vec::new();
    for start in 0..edges {
        let mut id = start;
        let mut points = Vec::new();
        while let Some(slot) = next.get_mut(id)
            && *slot != NONE
        {
            points.push(point(id));
            id = *slot as usize;
            *slot = NONE;
        }
        if !points.is_empty() && id == start {
            loops.push(points);
            if loops.len() > MAX_LOOPS * 10 {
                return Err(Error::TooDetailed);
            }
        }
    }
    Ok(loops)
}
