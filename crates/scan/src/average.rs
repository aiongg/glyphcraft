//! Several pictures of one letter to one, leaving out those that do not agree, and the order of
//! the examples, best first.
//!
//! The pictures are laid on one canvas by their anchors, slid (not turned, not scaled) until
//! each lies best on the average so far, and averaged with the largest and smallest values left
//! out, so that a blot or a gap in one print does not count.

use glyphcraft_geom::{Point, Vec2};

pub use crate::Kind;
use crate::raster::{Field, parts, product};
use crate::threads::{beside, each_band};
use crate::{Error, Picture, progress};

/// Most pictures averaged or ordered at once.
pub const MAX_PRINTS: usize = 64;
/// Type height, in pixels, that the pictures are enlarged to before they are slid.
const WORK_TYPE_PX: f64 = 420.0;
/// Most enlargement.
const MOST_ZOOM: f64 = 6.0;
/// Most pixels of the canvas.
const MOST_CANVAS: f64 = 1e6;
/// Furthest a picture is slid sideways and up or down, as shares of the type height.
const SLIDE_X: f64 = 0.2;
const SLIDE_Y: f64 = 0.1;
/// Times the average is made and the pictures slid to it again.
const ROUNDS: usize = 4;
/// No more rounds once no picture moves further than this, in pixels of the canvas.
const STILL: f64 = 0.1;
/// Pictures whose likeness is this many median deviations below the median are left out:
/// larger leaves out fewer.
const AGREE: f64 = 3.0;
/// Part of the values left out at each end of the average, from six pictures on.
const TRIMMED: usize = 5;
/// Pale ink: the value this share of the way up the inked pixels counts as full ink.
const INK_LEVEL: f64 = 0.7;
/// Less than this in every picture is paper.
const NO_INK: f32 = 0.004;
/// A handwritten example worse than this is not clean.
const CLEAN: f64 = 0.9;
/// Side of the small picture by which examples are compared.
const THUMB: usize = 24;

/// One picture of a letter.
#[derive(Clone, Copy)]
pub struct Example<'a> {
    pub picture: &'a Picture,
    /// The same place of the letter in every picture, in pixels from the bottom left: the middle
    /// of its width on the baseline.
    pub anchor: Point,
    /// The letter was cut off from its neighbour.
    pub cut: bool,
}

pub struct Average {
    pub picture: Picture,
    pub anchor: Point,
    /// The type height in pixels of `picture`.
    pub type_px: f64,
    /// For each example: whether it went into the average.
    pub used: Vec<bool>,
    /// For each example: its likeness to the average, at most 1.
    pub likeness: Vec<f64>,
    /// For each example: how far it was slid from where the anchors meet, in pixels of `picture`, y up.
    pub slid: Vec<Vec2>,
}

impl Average {
    /// The order of the examples: nearest to the average first, those that do not agree last.
    pub fn best_first(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.used.len()).collect();
        let key = |i: usize| (self.used.get(i).copied().unwrap_or(false), self.likeness.get(i).copied().unwrap_or(0.0));
        all.sort_by(|&x, &y| key(y).0.cmp(&key(x).0).then(key(y).1.total_cmp(&key(x).1)));
        all
    }

    /// The same with the number of those that went into the average.
    pub fn ranked(&self) -> Ranked {
        Ranked { order: self.best_first(), clean: self.used.iter().filter(|used| **used).count() }
    }
}

/// The pictures on one canvas with full ink at 1, and how they lie on it.
struct Canvas {
    pictures: Vec<Field>,
    zoom: f64,
    anchor: Point,
    type_px: f64,
}

fn canvas(examples: &[Example], type_px: f64, cancel: &dyn Fn() -> bool) -> Result<Canvas, Error> {
    if examples.is_empty() {
        return Err(Error::Empty);
    }
    if examples.len() > MAX_PRINTS {
        return Err(Error::BadSetting("at most 64 pictures of a letter are compared at once"));
    }
    if !(type_px.is_finite() && (2.0..=1e5).contains(&type_px)) {
        return Err(Error::BadSetting("the type height in pixels must be from 2 to 100000"));
    }
    let (mut side, mut top, mut bottom) = (1.0f64, 1.0f64, 1.0f64);
    for e in examples {
        let (w, h) = (f64::from(e.picture.width()), f64::from(e.picture.height()));
        // An apostrophe stands several times its own height above the baseline.
        if !(e.anchor.x >= -w && e.anchor.x <= 2.0 * w && e.anchor.y.abs() <= 2.0 * h + 2.0 * type_px) {
            return Err(Error::BadSetting("an anchor lies far outside its picture"));
        }
        side = side.max(e.anchor.x).max(w - e.anchor.x);
        top = top.max(h - e.anchor.y);
        bottom = bottom.max(e.anchor.y);
    }
    let (side, top, bottom) = (side.ceil() + 4.0, top.ceil() + 4.0, bottom.ceil() + 4.0);
    let zoom = (WORK_TYPE_PX / type_px).ceil().clamp(1.0, MOST_ZOOM).min((MOST_CANVAS / (2.0 * side * (top + bottom))).sqrt());
    let (w, h) = ((2.0 * side * zoom).round() as usize, ((top + bottom) * zoom).round() as usize);
    let anchor = Point::new(side * zoom, bottom * zoom);
    if cancel() {
        return Err(Error::Cancelled);
    }
    let pictures = beside(examples.len(), |n| {
        let mut out = Field::new(w, h, 0.0);
        let Some(e) = examples.get(n) else { return out };
        let source = Field::of(e.picture);
        let level = ink_level(&source, 0.25, 0.3);
        let height = f64::from(e.picture.height());
        // Where the picture's left and top pixel centres land on the canvas.
        let left = anchor.x - e.anchor.x * zoom;
        let up = (h as f64 - anchor.y) - (height - e.anchor.y) * zoom;
        let scaled = source.scaled(zoom);
        for y in 0..h {
            for x in 0..w {
                let v = scaled.sample(x as f64 - left, y as f64 - up);
                out.set(x, y, (v / level).clamp(0.0, 1.1));
            }
        }
        out
    });
    Ok(Canvas { pictures, zoom, anchor, type_px: type_px * zoom })
}

/// The value of full ink in a picture of one letter, whose ink is darker than `paper`.
pub(crate) fn ink_level(f: &Field, paper: f32, least: f32) -> f32 {
    let mut inked: Vec<f32> = f.v.iter().copied().filter(|&v| v > paper).collect();
    inked.sort_by(f32::total_cmp);
    inked.get((inked.len() as f64 * INK_LEVEL) as usize).copied().unwrap_or(1.0).max(least)
}

/// How alike two pictures of one size are, at most 1.
fn likeness(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().max(1) as f64;
    let mean = |v: &[f32]| v.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (f64::from(x) - ma, f64::from(y) - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa > 0.0 && bb > 0.0 { ab / (aa * bb).sqrt() } else { 0.0 }
}

/// The sum of products of `picture`, slid by `(dx, dy)` pixels, with `reference`, on every
/// `every`-th pixel. Both have one size.
fn overlap(picture: &Field, reference: &Field, dx: isize, dy: isize, every: usize) -> f64 {
    let w = reference.w.max(1);
    let (left, right) = (dx.max(0) as usize, (-dx).max(0) as usize);
    let (top, bottom) = (dy.max(0) as usize, (-dy).max(0) as usize);
    let mut sum = 0.0;
    let width = w.saturating_sub(left.max(right));
    for (r, p) in reference.v.chunks_exact(w).skip(top).zip(picture.v.chunks_exact(w).skip(bottom)).step_by(every) {
        if let (Some(r), Some(p)) = (r.get(left..left + width), p.get(right..right + width)) {
            sum += if every == 1 { product(r, p) } else { r.iter().step_by(every).zip(p.iter().step_by(every)).map(|(a, b)| f64::from(a * b)).sum() };
        }
    }
    sum
}

/// The slide, to a part of a pixel, that lays `picture` best on `reference`: found from `near`, or
/// among all up to `most`.
fn best_slide(picture: &Field, reference: &Field, most: (isize, isize), near: Option<Vec2>) -> Vec2 {
    let search = |around: (isize, isize), reach: (isize, isize), step: usize| {
        let mut best = (f64::MIN, around);
        for dy in (-reach.1..=reach.1).step_by(step) {
            for dx in (-reach.0..=reach.0).step_by(step) {
                let (dx, dy) = (around.0 + dx, around.1 + dy);
                let score = overlap(picture, reference, dx, dy, step);
                if score > best.0 {
                    best = (score, (dx, dy));
                }
            }
        }
        best.1
    };
    let coarse = near.map_or_else(|| search((0, 0), most, 4), |n| (n.x.round() as isize, n.y.round() as isize));
    let (x, y) = search(search(coarse, (4, 4), 2), (1, 1), 1);
    let part = |a: f64, b: f64, c: f64| {
        let curve = a - 2.0 * b + c;
        if curve < 0.0 { (0.5 * (a - c) / curve).clamp(-0.5, 0.5) } else { 0.0 }
    };
    let at = |dx, dy| overlap(picture, reference, dx, dy, 1);
    let middle = at(x, y);
    Vec2::new(x as f64 + part(at(x - 1, y), middle, at(x + 1, y)), y as f64 + part(at(x, y - 1), middle, at(x, y + 1)))
}

/// Pixel by pixel: the median, or the mean without the largest and smallest.
fn combine(pictures: &[&Field], median: bool) -> Vec<f32> {
    const BAND: usize = 1 << 12;
    let mut out = vec![0.0; pictures.first().map_or(0, |p| p.v.len())];
    each_band(&mut out, BAND, 2 * pictures.len(), |n, band| {
        let mut values = Vec::with_capacity(pictures.len());
        for (i, out) in (n * BAND..).zip(band) {
            values.clear();
            values.extend(pictures.iter().map(|p| p.v.get(i).copied().unwrap_or(0.0)));
            // Most of the canvas is paper.
            if values.iter().all(|v| *v < NO_INK) {
                continue;
            }
            values.sort_by(f32::total_cmp);
            let count = values.len();
            let cut = if median {
                (count.saturating_sub(1)) / 2
            } else if count >= 6 {
                count / TRIMMED
            } else {
                0
            };
            let kept = values.get(cut..count - cut).unwrap_or(&values);
            *out = kept.iter().sum::<f32>() / kept.len().max(1) as f32;
        }
    });
    out
}

fn median_of(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match (v.get(n.saturating_sub(1) / 2), v.get(n / 2)) {
        (Some(a), Some(b)) => (a + b) / 2.0,
        _ => 0.0,
    }
}

/// One picture from several of the same letter; `type_px` is the type height in their pixels.
pub fn average(examples: &[Example], type_px: f64, cancel: &dyn Fn() -> bool) -> Result<Average, Error> {
    averaged(&canvas(examples, type_px, cancel)?, cancel)
}

fn averaged(canvas: &Canvas, cancel: &dyn Fn() -> bool) -> Result<Average, Error> {
    let pictures = &canvas.pictures;
    let (w, h) = pictures.first().map_or((1, 1), |p| (p.w, p.h));
    let most = ((SLIDE_X * canvas.type_px) as isize, (SLIDE_Y * canvas.type_px) as isize);
    let sigma = 0.5 * canvas.zoom;
    let soft: Vec<Field> = beside(pictures.len(), |i| pictures.get(i).map_or_else(|| Field::new(w, h, 0.0), |p| p.blurred(sigma)));
    let mut reference = Field { w, h, v: combine(&pictures.iter().collect::<Vec<_>>(), true) };
    let mut used = vec![true; pictures.len()];
    let mut scores = vec![1.0; pictures.len()];
    let mut places: Vec<Option<Vec2>> = vec![None; pictures.len()];
    for round in 0..ROUNDS {
        let target = reference.blurred(sigma);
        if cancel() {
            return Err(Error::Cancelled);
        }
        progress::of(round, ROUNDS);
        let laid: Vec<(Vec2, Field, f64)> = beside(pictures.len(), |i| {
            let (Some(picture), Some(soft)) = (pictures.get(i), soft.get(i)) else { return (Vec2::ZERO, Field::new(w, h, 0.0), 0.0) };
            let by = best_slide(soft, &target, most, places.get(i).copied().flatten());
            let slid = picture.slid(by.x, by.y);
            let score = likeness(&slid.v, &reference.v);
            (by, slid, score)
        });
        let moved = laid.iter().zip(&places).map(|((by, ..), place)| place.map_or(f64::MAX, |p| (p - *by).hypot())).fold(0.0, f64::max);
        places = laid.iter().map(|(by, ..)| Some(*by)).collect();
        scores = laid.iter().map(|(.., score)| *score).collect();
        let middle = median_of(scores.clone());
        let spread = median_of(scores.iter().map(|s| (s - middle).abs()).collect());
        used = scores.iter().map(|&s| s >= middle - AGREE * spread - 0.01).collect();
        let kept: Vec<&Field> = laid.iter().zip(&used).filter(|(_, u)| **u).map(|((_, p, _), _)| p).collect();
        reference.v = combine(&kept, false);
        if moved < STILL {
            break;
        }
    }
    let ink = reference.v.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
    Ok(Average {
        picture: Picture::new(w as u32, h as u32, ink)?,
        anchor: canvas.anchor,
        type_px: canvas.type_px,
        used,
        likeness: scores,
        slid: places.into_iter().map(|by| by.map_or(Vec2::ZERO, |by| Vec2::new(by.x, -by.y))).collect(),
    })
}

/// The examples of a letter, best first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranked {
    /// The places of the examples.
    pub order: Vec<usize>,
    /// The first so many of them are clean: not stained, broken, cut or unlike the others.
    pub clean: usize,
}

/// The examples' indices, best first; see [`ranked`].
pub fn order(examples: &[Example], type_px: f64, kind: Kind, cancel: &dyn Fn() -> bool) -> Result<Vec<usize>, Error> {
    Ok(ranked(examples, type_px, kind, cancel)?.order)
}

/// Print: nearest to the average first; then those with a gap or a filled counter where the average has none; those that do
/// not agree last. Handwriting: the cleanest first, then each time the
/// clean one least like those already taken; then the rest, the less damaged first.
pub fn ranked(examples: &[Example], type_px: f64, kind: Kind, cancel: &dyn Fn() -> bool) -> Result<Ranked, Error> {
    let mut all: Vec<usize> = (0..examples.len()).collect();
    if kind == Kind::Print {
        let canvas = canvas(examples, type_px, cancel)?;
        let made = averaged(&canvas, cancel)?;
        let built = |p: &Field| {
            let look = Look::of(p, &canvas, false);
            (look.parts, look.holes)
        };
        let usual = built(&Field::of(&made.picture));
        let whole: Vec<bool> = canvas.pictures.iter().map(|p| built(p) == usual).collect();
        let Ranked { mut order, clean } = made.ranked();
        let is_whole = |i: &usize| whole.get(*i).copied().unwrap_or(false);
        if let Some(agreeing) = order.get_mut(..clean) {
            agreeing.sort_by_key(|i| !is_whole(i));
        }
        let clean = order.iter().take(clean).filter(|i| is_whole(i)).count();
        return Ok(Ranked { order, clean });
    }
    let canvas = canvas(examples, type_px, cancel)?;
    let looks: Vec<Look> = canvas.pictures.iter().zip(examples).map(|(p, e)| Look::of(p, &canvas, e.cut)).collect();
    let bad = rate(&looks);
    let worse = |i: usize| bad.get(i).copied().unwrap_or(f64::MAX);
    all.sort_by(|&a, &b| worse(a).total_cmp(&worse(b)));
    let thumb = |i: usize| looks.get(i).map_or(&[][..], |l| l.thumb.as_slice());
    let found = all.iter().filter(|&&i| worse(i) < CLEAN).count();
    let clean = found.max(1);
    let mut chosen: Vec<usize> = all.iter().take(1).copied().collect();
    while chosen.len() < clean.min(all.len()) {
        let unlike = |i: usize| chosen.iter().map(|&j| 1.0 - likeness(thumb(i), thumb(j))).fold(f64::MAX, f64::min) - 0.08 * worse(i);
        let next = all.iter().take(clean).copied().filter(|i| !chosen.contains(i)).max_by(|&a, &b| unlike(a).total_cmp(&unlike(b)));
        let Some(next) = next else { break };
        chosen.push(next);
    }
    chosen.extend(all.iter().skip(clean).copied());
    Ok(Ranked { order: chosen, clean: found })
}

/// What an example is judged by.
struct Look {
    thumb: Vec<f32>,
    /// Parts of ink and counters.
    parts: usize,
    holes: usize,
    /// Top and bottom from the baseline, and width, in type heights.
    size: [f64; 3],
    /// Mean ink within the letter.
    pale: f64,
    cut: bool,
}

impl Look {
    fn of(p: &Field, canvas: &Canvas, cut: bool) -> Look {
        let mask: Vec<bool> = p.v.iter().map(|&v| v > 0.5).collect();
        let areas = parts(&mask, p.w, true, true);
        let largest = areas.iter().copied().max().unwrap_or(0);
        let small = (0.012 * largest as f64) as usize;
        let least_hole = (0.0005 * canvas.type_px * canvas.type_px) as usize;
        let holes = parts(&mask, p.w, false, false).into_iter().filter(|&a| a > least_hole).count().saturating_sub(1);
        let (mut x0, mut x1, mut y0, mut y1) = (p.w, 0, p.h, 0);
        let (mut ink, mut count) = (0.0, 0usize);
        for (i, &m) in mask.iter().enumerate() {
            if m {
                let (x, y) = (i % p.w, i / p.w);
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                ink += f64::from(p.v.get(i).copied().unwrap_or(0.0).min(1.0));
                count += 1;
            }
        }
        let baseline = p.h as f64 - canvas.anchor.y;
        let (bw, bh) = (x1.saturating_sub(x0) as f64 + 1.0, y1.saturating_sub(y0) as f64 + 1.0);
        let mut thumb = vec![0.0; THUMB * THUMB];
        for (i, t) in thumb.iter_mut().enumerate() {
            let (u, v) = ((i % THUMB) as f64 + 0.5, (i / THUMB) as f64 + 0.5);
            *t = p.sample(x0 as f64 + u / THUMB as f64 * bw, y0 as f64 + v / THUMB as f64 * bh);
        }
        let size = if count == 0 {
            [0.0; 3]
        } else {
            [(baseline - y0 as f64) / canvas.type_px, (baseline - y1 as f64) / canvas.type_px, bw / canvas.type_px]
        };
        Look { thumb, parts: areas.into_iter().filter(|&a| a > small).count(), holes, size, pale: ink / count.max(1) as f64, cut }
    }
}

/// How damaged each example looks beside the others: 0 is clean.
fn rate(looks: &[Look]) -> Vec<f64> {
    let mode = |of: fn(&Look) -> usize| {
        looks.iter().map(of).max_by_key(|&v| (looks.iter().filter(|l| of(l) == v).count(), std::cmp::Reverse(v))).unwrap_or(0)
    };
    let (parts_usual, holes_usual) = (mode(|l| l.parts), mode(|l| l.holes));
    let n = looks.first().map_or(0, |l| l.thumb.len());
    let middle: Vec<f32> =
        (0..n).map(|i| median_of(looks.iter().map(|l| f64::from(l.thumb.get(i).copied().unwrap_or(0.0))).collect()) as f32).collect();
    let away: Vec<f64> = looks.iter().map(|l| 1.0 - likeness(&l.thumb, &middle)).collect();
    let usual_away = median_of(away.clone());
    let away_spread = median_of(away.iter().map(|a| (a - usual_away).abs()).collect()) + 0.01;
    let sizes: Vec<(f64, f64)> = (0..3)
        .map(|k| {
            let of = |l: &Look| l.size.get(k).copied().unwrap_or(0.0);
            let usual = median_of(looks.iter().map(of).collect());
            (usual, median_of(looks.iter().map(|l| (of(l) - usual).abs()).collect()) + 0.05)
        })
        .collect();
    let usual_pale = median_of(looks.iter().map(|l| l.pale).collect());
    looks
        .iter()
        .zip(&away)
        .map(|(l, &a)| {
            let odd_size = l.size.iter().zip(&sizes).map(|(v, (usual, spread))| (v - usual).abs() / spread).fold(0.0, f64::max);
            0.5 * ((a - usual_away) / away_spread - 1.0).max(0.0)
                + 0.35 * (odd_size - 2.0).max(0.0)
                + 0.5 * l.parts.abs_diff(parts_usual) as f64
                + if l.holes == holes_usual { 0.0 } else { 0.7 }
                + if l.cut { 1.0 } else { 0.0 }
                + 6.0 * (usual_pale - 0.06 - l.pale).max(0.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bar with a gap or a blot, in a picture shifted by `dx` pixels.
    fn bar(dx: usize, blot: bool) -> Picture {
        let mut ink = vec![0u8; 40 * 60];
        for (i, v) in ink.iter_mut().enumerate() {
            let (x, y) = (i % 40, i / 40);
            let in_bar = (14 + dx..22 + dx).contains(&x) && (10..50).contains(&y);
            let in_blot = blot && (2..38).contains(&x) && (20..40).contains(&y);
            if in_bar || in_blot {
                *v = 255;
            }
        }
        Picture::new(40, 60, ink).unwrap()
    }

    #[test]
    fn prints_are_slid_together_and_the_odd_one_is_left_out() {
        let pictures = [bar(0, false), bar(3, false), bar(1, false), bar(0, true), bar(2, false)];
        let examples: Vec<Example> = pictures.iter().map(|picture| Example { picture, anchor: Point::new(18.0, 10.0), cut: false }).collect();
        let a = average(&examples, 40.0, &|| false).unwrap();
        assert_eq!(a.used, [true, true, true, false, true]);
        let soft = a.picture.ink().iter().filter(|&&v| v > 40 && v < 215).count();
        let full = a.picture.ink().iter().filter(|&&v| v >= 215).count();
        assert!(soft < full / 3, "the bars lie on each other: {soft} soft of {full}");
        let print = ranked(&examples, 40.0, Kind::Print, &|| false).unwrap();
        assert_eq!((print.order.last(), print.clean), (Some(&3), 4));
        assert_eq!(order(&examples, 40.0, Kind::Handwriting, &|| false).unwrap().last(), Some(&3));
        assert!(matches!(average(&[], 40.0, &|| false), Err(Error::Empty)));
    }
}
