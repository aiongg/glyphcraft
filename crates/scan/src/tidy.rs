//! Tidies handwriting: the chosen examples of one letter are brought toward one height, one foot
//! line and one thickness of the pen, and their edges are smoothed.
//!
//! How far is one number from 0 (as written) to 1 (all alike).

use glyphcraft_geom::{Affine, Point};

use crate::average::{Example, MAX_PRINTS};
use crate::raster::{Field, distances};
use crate::{Error, Picture, progress};

/// How far, unless set.
pub const DEFAULT_AMOUNT: f64 = 0.75;
/// Type height, in pixels, that the examples are worked on at.
const WORK_TYPE_PX: f64 = 180.0;
const MOST_ZOOM: f64 = 8.0;
/// Most pixels of one picture while it is worked on.
const MOST_PIXELS: f64 = 4e6;
/// Blur, in type heights, before ink is told from paper: larger closes more gaps of the pen.
const CLOSE: f64 = 0.012;
/// Parts smaller than this share of the largest are dust, and above the largest, where a dot or
/// an accent may stand.
const DUST: f64 = 0.05;
const DUST_ABOVE: f64 = 0.012;
/// Blur of the edge, in type heights, at the full amount: larger is smoother and rounder.
const SMOOTH: f64 = 0.014;
/// The most a letter's height is changed, as a factor.
const MOST_STRETCH: f64 = 1.6;
/// Width of the soft edge of the result in pixels.
const EDGE: f32 = 3.0;

/// A tidied example.
#[derive(Clone, Debug)]
pub struct Tidied {
    pub picture: Picture,
    /// As in [`Example`]: pixels from the bottom left.
    pub anchor: Point,
    /// The type height in pixels of `picture`.
    pub type_px: f64,
    /// From a place in the example to the same place here, both in pixels from the bottom left.
    pub place: Affine,
}

/// The ink of an example, enlarged, without dust.
struct Clean {
    mask: Vec<bool>,
    w: usize,
    h: usize,
    /// Pixels from the top left.
    anchor: Point,
    /// Top and foot of the ink over the baseline, in pixels.
    top: f64,
    foot: f64,
}

fn clean(e: &Example, zoom: f64) -> Option<Clean> {
    let field = Field::of(e.picture).scaled(zoom).blurred(CLOSE * WORK_TYPE_PX);
    let mut inked: Vec<f32> = field.v.iter().copied().filter(|v| *v > 0.25).collect();
    inked.sort_by(f32::total_cmp);
    let full = inked.get(inked.len() * 7 / 10).copied()?.max(0.3);
    let (w, h) = (field.w, field.h);
    let mut mask: Vec<bool> = field.v.iter().map(|v| *v > 0.5 * full).collect();
    // Parts, as lists of pixels.
    let mut seen = mask.iter().map(|m| !m).collect::<Vec<bool>>();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    for start in 0..mask.len() {
        if seen.get(start) != Some(&false) {
            continue;
        }
        let mut part = vec![start];
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        let mut next = 0;
        while let Some(&i) = part.get(next) {
            next += 1;
            let (x, y) = (i % w, i / w);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if let Some(s) = seen.get_mut(ny * w + nx).filter(|s| !**s) {
                        *s = true;
                        part.push(ny * w + nx);
                    }
                }
            }
        }
        parts.push(part);
    }
    let largest = parts.iter().map(Vec::len).max()?;
    let head = parts.iter().find(|p| p.len() == largest).and_then(|p| p.iter().map(|i| i / w).min())?;
    for part in &parts {
        let above = part.iter().map(|i| i / w).max().is_some_and(|foot| foot < head);
        if (part.len() as f64) < if above { DUST_ABOVE } else { DUST } * largest as f64 {
            for &i in part {
                if let Some(m) = mask.get_mut(i) {
                    *m = false;
                }
            }
        }
    }
    let rows = || mask.chunks(w).enumerate().filter(|(_, r)| r.contains(&true)).map(|(y, _)| y as f64);
    let anchor = Point::new(e.anchor.x * zoom, (f64::from(e.picture.height()) - e.anchor.y) * zoom);
    let (top, foot) = (anchor.y - rows().next()?, anchor.y - rows().next_back()? - 1.0);
    Some(Clean { mask, w, h, anchor, top, foot })
}

/// Twice the middle distance of the pen's path from the edge.
fn thickness(mask: &[bool], w: usize) -> Option<f64> {
    let inside = Field { w, h: mask.len() / w.max(1), v: distances(mask, w, false) };
    let mut path: Vec<f32> = Vec::new();
    for y in 0..inside.h as isize {
        for x in 0..inside.w as isize {
            let v = inside.get(x, y);
            // On the path both ways across, along at least one direction, are nearer to the edge.
            let ridge = |dx: isize, dy: isize| v >= inside.get(x + dx, y + dy) && v >= inside.get(x - dx, y - dy);
            let steep = |dx: isize, dy: isize| v > inside.get(x + 2 * dx, y + 2 * dy) && v > inside.get(x - 2 * dx, y - 2 * dy);
            if v > 1.0 && [(1, 0), (0, 1), (1, 1), (1, -1)].iter().any(|&(dx, dy)| ridge(dx, dy) && steep(dx, dy)) {
                path.push(v);
            }
        }
    }
    path.sort_by(f32::total_cmp);
    path.get(path.len() / 2).map(|v| 2.0 * f64::from(*v) - 1.0)
}

fn check(examples: &[Example], type_px: f64) -> Result<f64, Error> {
    if examples.len() > MAX_PRINTS {
        return Err(Error::BadSetting("at most 64 examples of a letter are tidied at once"));
    }
    if !(type_px.is_finite() && (2.0..=1e5).contains(&type_px)) {
        return Err(Error::BadSetting("the type height in pixels must be from 2 to 100000"));
    }
    let mut zoom = (WORK_TYPE_PX / type_px).min(MOST_ZOOM);
    for e in examples {
        let (w, h) = (f64::from(e.picture.width()), f64::from(e.picture.height()));
        if !(e.anchor.x.abs() <= 4.0 * w && e.anchor.y.abs() <= 4.0 * h + 4.0 * type_px) {
            return Err(Error::BadSetting("an anchor lies far outside its picture"));
        }
        zoom = zoom.min((MOST_PIXELS / (w * h)).sqrt());
    }
    Ok(zoom)
}

/// The usual thickness of the pen in the examples, as a share of the type height. Of all letters
/// of a hand the middle one is what they are brought to.
pub fn pen(examples: &[Example], type_px: f64) -> Result<Option<f64>, Error> {
    let zoom = check(examples, type_px)?;
    let mut all: Vec<f64> = examples.iter().filter_map(|e| clean(e, zoom)).filter_map(|c| thickness(&c.mask, c.w)).collect();
    all.sort_by(f64::total_cmp);
    Ok(all.get(all.len() / 2).map(|t| t / (type_px * zoom)))
}

/// The chosen examples of one letter, each tidied by its amount in `amounts`; the last of them counts for the examples after it.
/// The common height and foot are those of all examples, however far each is tidied. `pen`: the thickness for all letters, as
/// a share of the type height; `None` takes that of these examples.
pub fn tidy(examples: &[Example], type_px: f64, pen: Option<f64>, amounts: &[f64], cancel: &dyn Fn() -> bool) -> Result<Vec<Tidied>, Error> {
    if !amounts.iter().all(|amount| (0.0..=1.0).contains(amount)) {
        return Err(Error::BadSetting("tidying is set from 0 to 100 %"));
    }
    if pen.is_some_and(|p| !(0.001..=1.0).contains(&p)) {
        return Err(Error::BadSetting("the thickness of the pen must be a share of the type height"));
    }
    let as_written = |e: &Example| Tidied { picture: e.picture.clone(), anchor: e.anchor, type_px, place: Affine::IDENTITY };
    let zoom = check(examples, type_px)?;
    let amount_of = |i: usize| amounts.get(i).or(amounts.last()).copied().unwrap_or(DEFAULT_AMOUNT);
    if (0..examples.len()).all(|i| amount_of(i) == 0.0) {
        return Ok(examples.iter().map(as_written).collect());
    }
    let cleaned: Vec<Option<Clean>> = examples.iter().map(|e| clean(e, zoom)).collect();
    let middle = |of: &dyn Fn(&Clean) -> f64| {
        let mut all: Vec<f64> = cleaned.iter().flatten().map(of).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(0.0)
    };
    let (height, foot) = (middle(&|c| c.top - c.foot), middle(&|c| c.foot));
    let mut pens: Vec<f64> = cleaned.iter().flatten().filter_map(|c| thickness(&c.mask, c.w)).collect();
    pens.sort_by(f64::total_cmp);
    let pen = pen.map(|p| p * type_px * zoom).or(pens.get(pens.len() / 2).copied());
    let mut out = Vec::with_capacity(examples.len());
    for (i, (e, c)) in examples.iter().zip(&cleaned).enumerate() {
        progress::of(i, examples.len());
        if cancel() {
            return Err(Error::Cancelled);
        }
        let amount = amount_of(i);
        let Some(c) = c.as_ref().filter(|_| amount > 0.0) else {
            out.push(as_written(e));
            continue;
        };
        let stretch = (height / (c.top - c.foot).max(1.0)).clamp(1.0 / MOST_STRETCH, MOST_STRETCH).powf(amount);
        let new_foot = c.foot + amount * (foot - c.foot);
        let pad = 12.0;
        let (w, h) = ((c.w as f64 * stretch + 2.0 * pad).ceil(), ((c.top - c.foot) * stretch + 2.0 * pad).ceil());
        // The foot of the ink lies `pad` over the lower edge.
        let base = h - pad + new_foot;
        let source = Field { w: c.w, h: c.h, v: c.mask.iter().map(|m| f32::from(u8::from(*m))).collect() };
        let mut mask = Vec::with_capacity((w * h) as usize);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let from = Point::new((x as f64 + 0.5 - pad) / stretch - 0.5, c.anchor.y - c.foot - (h - pad - y as f64 - 0.5) / stretch - 0.5);
                mask.push(source.sample(from.x, from.y) > 0.5);
            }
        }
        let thick = thickness(&mask, w as usize);
        let grow = amount * pen.zip(thick).map_or(0.0, |(want, is)| (want - is) / 2.0);
        let (inside, outside) = (distances(&mask, w as usize, false), distances(&mask, w as usize, true));
        let edge: Vec<f32> = inside.iter().zip(&outside).map(|(i, o)| (i - o).clamp(-40.0, 40.0)).collect();
        // Paper goes on outside: without the pad a blur would thin the ink at the border.
        let mut edge = Field { w: w as usize, h: h as usize, v: edge.iter().map(|v| v + 40.0).collect() }.blurred(SMOOTH * amount * type_px * zoom);
        for v in &mut edge.v {
            *v = (0.5 + (*v - 40.0 + grow as f32) / (2.0 * EDGE)).clamp(0.0, 1.0);
        }
        let ink = edge.v.iter().map(|v| (v * 255.0).round() as u8).collect();
        let picture = Picture::new(edge.w as u32, edge.h as u32, ink)?;
        let (across, up) = (zoom * stretch, pad - (e.anchor.y * zoom + c.foot) * stretch);
        let place = Affine::new([across, 0.0, 0.0, across, pad, up]);
        out.push(Tidied { picture, anchor: Point::new(c.anchor.x * stretch + pad, h - base), type_px: type_px * zoom, place });
    }
    Ok(out)
}
