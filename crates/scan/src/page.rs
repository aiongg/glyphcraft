//! A scan or photo to a straight page on even paper.
//!
//! The paper is estimated by closing the ink and blurring what is left, and divided out. Then the
//! page is turned, and laid flat if it was photographed at an angle: of all angles and tilts the
//! ones are taken under which the rows of text stand out best from the space between them, and the
//! upright strokes from the space beside them.

use glyphcraft_geom::{Point, Vec2};

use crate::adjust::Straighten;
use crate::raster::{Field, cubic, each_part, extreme, filled, two_groups};
use crate::threads::{beside, each_band};
use crate::{Error, MAX_PIXELS, Picture};

/// The shorter side, in pixels, of the small picture in which the paper is estimated.
pub(crate) const PAPER_SIDE: f64 = 500.0;
/// Half the size, in pixels of that small picture, of the gap that is closed: must be more than
/// half the thickest stroke; larger evens out less of small stains.
const PAPER_GAP: usize = 12;
/// Blur of the paper in pixels of that small picture: larger evens out less of small stains.
const PAPER_BLUR: f64 = 8.0;
/// A solid shape larger than that gap is ink, not dark paper, from this share of the darkest ink on: smaller takes more
/// shadows and gray boxes for ink. The second is the least, for a picture with next to nothing on it.
const SOLID: f32 = 0.6;
const LEAST_SOLID: f32 = 0.3;
/// The share of the pixels that is darker than what counts as the darkest ink.
const DARKEST: f64 = 0.001;
/// It is dark paper with writing on it if more than this share of it is darker than the rest by at least the second.
const WRITTEN: f64 = 0.002;
const WRITING: f32 = 0.2;
/// The longer side, in pixels, of the small picture in which the angle is sought.
const ANGLE_SIDE: f64 = 1200.0;
/// Most inked pixels the angle is judged by: more is slower and finer.
const ANGLE_POINTS: usize = 40_000;
/// The same for the lean of the strokes, which few of them would show.
const STROKE_POINTS: usize = 200_000;
/// The widest angle, in degrees, found without help.
const MOST_ANGLE: f64 = 15.0;
/// Rows of the page that are drawn between two looks whether it is still wanted.
const ROWS: usize = 512;
/// The strongest tilt that is laid flat: 0.3 is a far edge at about half the size of the near one.
pub(crate) const MOST_TILT: f64 = 0.36;
/// The tilt is used only if the rows stand out better by this share: larger keeps more pages as
/// they were scanned.
const TILT_GAIN: f64 = 0.04;
/// The same for the upright strokes, which a tilt only leans a little.
const STROKE_GAIN: f64 = 0.004;
/// Weaker tilts are left alone.
const LEAST_TILT: f64 = 0.006;
/// The most that a photo leans the upright strokes.
const MOST_LEAN: f64 = 0.5;
/// The square of the distance to the camera in half diagonals, where the photo doesn't tell: a
/// telephone held over a page.
const USUAL_DISTANCE: f64 = 2.5;
/// Height of the bands in which upright strokes are compared, as a share of half the diagonal.
const BAND: f64 = 0.03;
/// Blocks along the longer side of a page, each judged alone for whether its letters are light, and how far the pixels of one differ
/// that has nothing but the grain of the paper.
const BLOCKS: usize = 16;
const GRAIN: f64 = 10.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    /// Degrees the page is turned by, counterclockwise; `None` finds it.
    pub angle: Option<f64>,
    /// Leave a page photographed at an angle as it is.
    pub keep_tilt: bool,
    /// Whether the letters are light on dark; `None` finds it ([`is_light_on_dark`]).
    pub invert: Option<bool>,
}

/// Where a pixel of the page comes from in the scan. Both count from the top left, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Map {
    /// Middle of the scan, half its diagonal, and the page pixel that the middle becomes.
    middle: Vec2,
    unit: f64,
    middle_on_page: Vec2,
    angle: f64,
    tilt: Vec2,
    /// How far a photo leans the upright strokes, and how much lower than wide it shows a square.
    lean: f64,
    flat: f64,
}

impl Map {
    /// The middle of the scan lies at the origin of the page.
    pub(crate) fn of(size: Vec2, straighten: &Straighten) -> Map {
        let Straighten { angle, tilt, lean, flat } = *straighten;
        let (middle, unit) = (size / 2.0, size.hypot() / 2.0);
        Map { middle, unit, middle_on_page: Vec2::ZERO, angle: angle.to_radians(), tilt: tilt.into(), lean, flat }
    }

    pub(crate) fn to_scan(self, p: Point) -> Point {
        let q = (p.to_vec2() - self.middle_on_page) / self.unit;
        let q = Vec2::new(q.x, q.y * self.flat);
        let w = (1.0 + self.tilt.dot(q)).max(0.05);
        let q = Vec2::new(q.x + self.lean * q.y, q.y);
        let (sin, cos) = self.angle.sin_cos();
        (self.middle + Vec2::new(q.x * cos - q.y * sin, q.x * sin + q.y * cos) * (self.unit / w)).to_point()
    }

    pub(crate) fn to_page(self, p: Point) -> Point {
        let r = (p.to_vec2() - self.middle) / self.unit;
        let (sin, cos) = self.angle.sin_cos();
        let r = Vec2::new(r.x * cos + r.y * sin, r.y * cos - r.x * sin);
        let r = Vec2::new(r.x - self.lean * r.y, r.y);
        let q = r / (1.0 - self.tilt.dot(r)).max(0.05);
        (self.middle_on_page + Vec2::new(q.x, q.y / self.flat) * self.unit).to_point()
    }
}

/// A straight page on even paper.
#[derive(Clone, Debug)]
pub struct Page {
    pub ink: Picture,
    /// Degrees the scan was turned by, counterclockwise.
    pub angle: f64,
    /// How strongly a photo was tilted, across and down; `(0, 0)` for a flat scan.
    pub tilt: (f64, f64),
    map: Map,
}

impl Page {
    /// The pixel of the page (from the top left, y down) at a pixel of the scan.
    pub fn from_scan(&self, p: Point) -> Point {
        self.map.to_page(p)
    }

    pub fn to_scan(&self, p: Point) -> Point {
        self.map.to_scan(p)
    }

    /// Width and height of the scan in pixels.
    pub(crate) fn scan_size(&self) -> Vec2 {
        self.map.middle * 2.0
    }

    /// How the page lies in the scan, for [`crate::adjust`].
    pub fn straighten(&self) -> Straighten {
        Straighten { angle: self.angle, tilt: self.tilt, lean: self.map.lean, flat: self.map.flat }
    }
}

/// The brightness of the paper alone, in a small picture.
struct Paper {
    even: Field,
    /// The same with solid shapes larger than [`PAPER_GAP`] taken for paper. The angle is judged by it: one large shape
    /// would outweigh the lines of text.
    with_solids: Field,
    scale: f64,
}

fn paper(scan: &Picture) -> Paper {
    let scale = (PAPER_SIDE / f64::from(scan.width.min(scan.height))).min(1.0);
    let mut bright = Field::of(scan).scaled(scale);
    bright.v.iter_mut().for_each(|v| *v = 1.0 - *v);
    let (even, with_solids) = papers(&bright);
    Paper { even, with_solids, scale }
}

/// [`Paper::even`] and [`Paper::with_solids`] of a small picture.
fn papers(bright: &Field) -> (Field, Field) {
    let closed = extreme(&extreme(bright, PAPER_GAP, true), PAPER_GAP, false);
    let with_solids = smooth(&closed);
    let even = without_solids(bright, closed).map_or_else(|| with_solids.clone(), |f| smooth(&f));
    (even, with_solids)
}

/// The brightness of the paper alone, from that of a picture whose shorter side has [`PAPER_SIDE`] pixels.
pub(crate) fn even_paper(bright: &Field) -> Field {
    papers(bright).0
}

/// The paper under the solid shapes on it that are too large for [`PAPER_GAP`]; `None` if there are none. What reaches the edge
/// of the picture stays: that is the table around the page, or a shadow.
fn without_solids(bright: &Field, mut closed: Field) -> Option<Field> {
    let around = filled(&closed);
    let darker = |of: &Field| -> Vec<f32> { of.v.iter().zip(&around.v).map(|(&v, &a)| darkness(1.0 - v, a)).collect() };
    let (ink, solid) = (darker(bright), darker(&closed));
    let mut sorted = ink.clone();
    let at = ((sorted.len() as f64 * (1.0 - DARKEST)) as usize).min(sorted.len().saturating_sub(1));
    let darkest = if sorted.is_empty() { 0.0 } else { *sorted.select_nth_unstable_by(at, f32::total_cmp).1 };
    let least = (SOLID * darkest).max(LEAST_SOLID);
    let mask: Vec<bool> = solid.iter().map(|&d| d >= least).collect();
    let mut any = false;
    each_part(&mask, closed.w, true, true, &mut |part| {
        // By the shape as a whole: along a round edge the closed picture is paler than the ink there.
        let whole = part.iter().filter_map(|&i| solid.get(i)).sum::<f32>() / part.len().max(1) as f32;
        let written = part.iter().filter(|&&i| ink.get(i).is_some_and(|d| *d > whole + WRITING)).count();
        if written as f64 > WRITTEN * part.len() as f64 {
            return;
        }
        any = true;
        for &i in part {
            if let (Some(v), Some(a)) = (closed.v.get_mut(i), around.v.get(i)) {
                *v = *a;
            }
        }
    });
    any.then_some(closed)
}

/// Blurred with the edge carried on, so that the paper does not darken toward it.
fn smooth(paper: &Field) -> Field {
    let pad = (3.0 * PAPER_BLUR) as usize;
    let mut wide = Field::new(paper.w + 2 * pad, paper.h + 2 * pad, 0.0);
    for y in 0..wide.h {
        for x in 0..wide.w {
            let inside = |v: usize, n: usize| v.saturating_sub(pad).min(n.saturating_sub(1)) as isize;
            wide.set(x, y, paper.get(inside(x, paper.w), inside(y, paper.h)));
        }
    }
    let blurred = wide.blurred(PAPER_BLUR);
    let mut out = Field::new(paper.w, paper.h, 1.0);
    for y in 0..out.h {
        for x in 0..out.w {
            out.set(x, y, blurred.get((x + pad) as isize, (y + pad) as isize));
        }
    }
    out
}

/// How much darker than its paper.
pub(crate) fn darkness(ink: f32, paper: f32) -> f32 {
    (1.0 - (1.0 - ink) / paper.max(0.02)).clamp(0.0, 1.0)
}

/// Inked places from the middle of the scan in half diagonals, with their weight.
fn places(scan: &Picture, paper: &Field, paper_scale: f64) -> Vec<(f64, f64, f64)> {
    let scale = (ANGLE_SIDE / f64::from(scan.width.max(scan.height))).min(1.0);
    let mut small = Field::of(scan).scaled(scale);
    let to_paper = paper_scale / scale;
    for y in 0..small.h {
        for x in 0..small.w {
            let on_paper = |v: usize| (v as f64 + 0.5) * to_paper - 0.5;
            let level = paper.sample(on_paper(x).clamp(0.0, paper.w as f64 - 1.0), on_paper(y).clamp(0.0, paper.h as f64 - 1.0));
            small.set(x, y, darkness(small.get(x as isize, y as isize), level));
        }
    }
    let least = 0.7 * two_groups(small.v.iter().copied());
    let unit = (small.w as f64).hypot(small.h as f64) / 2.0;
    let all: Vec<(f64, f64, f64)> = small
        .v
        .iter()
        .enumerate()
        .filter(|(_, v)| f64::from(**v) > least.max(0.05))
        .map(|(i, &v)| {
            let (x, y) = ((i % small.w) as f64, (i / small.w) as f64);
            ((x - small.w as f64 / 2.0) / unit, (y - small.h as f64 / 2.0) / unit, f64::from(v))
        })
        .collect();
    thin(&all, STROKE_POINTS)
}

/// At most so many of the places, spread evenly.
fn thin(places: &[(f64, f64, f64)], most: usize) -> Vec<(f64, f64, f64)> {
    // Every n-th one would fall into step with the rows: a stride without a common factor.
    let step = places.len().div_ceil(most).max(1);
    let step = if step.is_multiple_of(2) { step + 1 } else { step };
    places.iter().step_by(step).copied().collect()
}

/// How sharply the rows stand out.
fn rows_stand_out(places: &[(f64, f64, f64)], angle: f64, across: f64, bins: &mut Vec<f64>) -> f64 {
    let (sin, cos) = angle.sin_cos();
    bins.clear();
    bins.resize(ANGLE_SIDE as usize * 2, 0.0);
    let half = ANGLE_SIDE / 2.0;
    for &(x, y, weight) in places {
        let (u, v) = (x * cos + y * sin, y * cos - x * sin);
        let row = (v / (1.0 - across * u).max(0.2) + 1.0) * half + half / 2.0;
        // Shared between two bins, so that the score changes smoothly.
        let part = row - row.floor();
        if row >= 0.0 {
            if let Some(b) = bins.get_mut(row as usize) {
                *b += weight * (1.0 - part);
            }
            if let Some(b) = bins.get_mut(row as usize + 1) {
                *b += weight * part;
            }
        }
    }
    bins.iter().zip(bins.iter().skip(2)).map(|(a, b)| (a - b) * (a - b)).sum()
}

/// How sharply the upright strokes stand out within narrow bands.
fn strokes_stand_out(places: &[(f64, f64, f64)], angle: f64, across: f64, down: f64, lean: f64, bins: &mut Vec<f64>) -> f64 {
    let (sin, cos) = angle.sin_cos();
    let bands = (2.6 / BAND) as usize;
    let columns = ANGLE_SIDE as usize;
    bins.clear();
    bins.resize(bands * columns, 0.0);
    for &(x, y, weight) in places {
        let (u, v) = (x * cos + y * sin, y * cos - x * sin);
        // Rows by the page without the tilt down, so that every trial has the same bands.
        let band = ((v / (1.0 - across * u).max(0.2) + 1.3) / BAND).max(0.0) as usize;
        let u = u - lean * v;
        let w = (1.0 - across * u - down * v).max(0.2);
        // Each band keeps its width: a band drawn together would seem to have sharper strokes.
        let width = 1.0 - down * ((band as f64 + 0.5) * BAND - 1.3);
        let column = (u / w * width + 1.2) / 2.4 * columns as f64;
        if band < bands && column >= 0.0 && (column as usize) + 1 < columns {
            let part = column - column.floor();
            let at = band * columns + column as usize;
            if let Some(b) = bins.get_mut(at) {
                *b += weight * (1.0 - part);
            }
            if let Some(b) = bins.get_mut(at + 1) {
                *b += weight * part;
            }
        }
    }
    bins.iter().zip(bins.iter().skip(2)).map(|(a, b)| (a - b) * (a - b)).sum()
}

/// What `score` gives for each of `all` with each of `each`, one row after the other.
fn tried(all: &[f64], each: &[f64], score: impl Fn(f64, f64, &mut Vec<f64>) -> f64 + Sync) -> Vec<f64> {
    let row = |n: usize| -> Vec<f64> {
        let (Some(one), mut bins) = (all.get(n), Vec::new()) else { return Vec::new() };
        each.iter().map(|other| score(*one, *other, &mut bins)).collect()
    };
    beside(all.len(), row).concat()
}

/// The best of `from`, `from ± step` …, then around it with half the step, `halvings` times.
fn seek(best: &mut f64, value: &mut f64, mut step: f64, least_step: f64, limit: f64, score: &mut dyn FnMut(f64) -> f64) {
    while step >= least_step {
        let around = *value;
        for d in [-step, step] {
            let v = around + d;
            if v.abs() <= limit {
                let s = score(v);
                if s > *best {
                    (*best, *value) = (s, v);
                }
            }
        }
        if *value == around {
            step /= 2.0;
        }
    }
}

/// How the page lies in the scan. The angle in radians: positive for lines that fall to the right.
struct Straight {
    angle: f64,
    tilt: Vec2,
    lean: f64,
    flat: f64,
}

fn straighten(all: &[(f64, f64, f64)], settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Straight, Error> {
    let places = &thin(all, ANGLE_POINTS);
    let mut bins = Vec::new();
    let limit = MOST_ANGLE.to_radians();
    let mut angle = settings.angle.map_or(0.0, f64::to_radians);
    if places.is_empty() {
        return Ok(Straight { angle, tilt: Vec2::ZERO, lean: 0.0, flat: 1.0 });
    }
    let fixed = settings.angle.is_some();
    let mut flat = rows_stand_out(places, angle, 0.0, &mut bins);
    if !fixed {
        let steps = (limit / 0.25f64.to_radians()) as i32;
        let angles: Vec<f64> = (-steps..=steps).map(|k| f64::from(k) * 0.25f64.to_radians()).collect();
        for (s, a) in tried(&angles, &[0.0], |a, across, bins| rows_stand_out(places, a, across, bins)).into_iter().zip(&angles) {
            if s > flat {
                (flat, angle) = (s, *a);
            }
        }
        if cancel() {
            return Err(Error::Cancelled);
        }
        seek(&mut flat, &mut angle, 0.1f64.to_radians(), 0.01f64.to_radians(), limit, &mut |a| rows_stand_out(places, a, 0.0, &mut bins));
    }
    if settings.keep_tilt {
        return Ok(Straight { angle, tilt: Vec2::ZERO, lean: 0.0, flat: 1.0 });
    }
    // Rows that run together to one side.
    let few: Vec<(f64, f64, f64)> = thin(places, ANGLE_POINTS / 3);
    let mut best = (rows_stand_out(&few, angle, 0.0, &mut bins), angle, 0.0);
    let angles: Vec<f64> = if fixed { vec![angle] } else { (-30..=30).map(|k| f64::from(k) * 0.5f64.to_radians()).collect() };
    let tilts: Vec<f64> = (-14..=14).map(|k| f64::from(k) * 0.025).collect();
    let pairs = angles.iter().flat_map(|a| tilts.iter().map(move |t| (*a, *t)));
    for (s, (a, t)) in tried(&angles, &tilts, |a, t, bins| rows_stand_out(&few, a, t, bins)).into_iter().zip(pairs) {
        if s > best.0 {
            best = (s, a, t);
        }
    }
    if cancel() {
        return Err(Error::Cancelled);
    }
    let (mut a, mut across) = (best.1, best.2);
    let mut score = rows_stand_out(places, a, across, &mut bins);
    for _ in 0..4 {
        if !fixed {
            seek(&mut score, &mut a, 0.12f64.to_radians(), 0.01f64.to_radians(), limit, &mut |v| rows_stand_out(places, v, across, &mut bins));
        }
        seek(&mut score, &mut across, 0.008, 0.0005, MOST_TILT, &mut |v| rows_stand_out(places, a, v, &mut bins));
    }
    let mut tilt = Vec2::ZERO;
    if across.abs() >= LEAST_TILT && score > flat * (1.0 + TILT_GAIN) {
        (angle, tilt.x) = (a, across);
    }
    // Strokes that lean together toward the top or the bottom. All of them may lean alike too:
    // that is an italic, unless the photo explains it.
    let rough = thin(all, STROKE_POINTS / 3);
    let look = |lean: f64, down: f64, bins: &mut Vec<f64>| strokes_stand_out(&rough, angle, tilt.x, down, lean, bins);
    let (mut best, mut down, mut lean) = (look(0.0, 0.0, &mut bins), 0.0, 0.0);
    let steps = |most: i32| -> Vec<f64> { (-most..=most).map(|k| f64::from(k) * 0.04).collect() };
    let (leans, downs) = (steps(10), steps(9));
    let pairs = leans.iter().flat_map(|l| downs.iter().map(move |t| (*l, *t)));
    for (s, (l, t)) in tried(&leans, &downs, look).into_iter().zip(pairs) {
        if s > best {
            (best, down, lean) = (s, t, l);
        }
    }
    if cancel() {
        return Err(Error::Cancelled);
    }
    let mut look = |down: f64, lean: f64| strokes_stand_out(all, angle, tilt.x, down, lean, &mut bins);
    best = look(down, lean);
    for _ in 0..3 {
        seek(&mut best, &mut down, 0.02, 0.001, MOST_TILT, &mut |v| look(v, lean));
        seek(&mut best, &mut lean, 0.02, 0.002, MOST_LEAN, &mut |v| look(down, v));
    }
    let mut straight = Straight { angle, tilt, lean: 0.0, flat: 1.0 };
    let mut plain = look(0.0, lean);
    let mut still = lean;
    seek(&mut plain, &mut still, 0.02, 0.002, MOST_LEAN, &mut |v| look(0.0, v));
    if down.abs() >= LEAST_TILT && best > plain * (1.0 + STROKE_GAIN) {
        straight.tilt.y = down;
    }
    let tilt = straight.tilt;
    if tilt.hypot() > 0.03 {
        // Rows and strokes are square to each other on the page. In the photo that ties the lean to
        // the two tilts by the square of the distance to the camera.
        let product = tilt.x * tilt.y;
        let mut distance = USUAL_DISTANCE;
        if product.abs() > 0.002 && (0.7..16.0).contains(&(-lean / product)) {
            distance = -lean / product;
            straight.lean = lean;
        }
        straight.flat = flatness(tilt, straight.lean, distance);
    }
    Ok(straight)
}

/// How much lower than wide a photo shows a square.
fn flatness(tilt: Vec2, lean: f64, distance: f64) -> f64 {
    (1.0 + distance * tilt.x * tilt.x).sqrt() / (1.0 + lean * lean + distance * tilt.y * tilt.y).sqrt()
}

/// The same for a tilt alone, by the usual distance to the camera.
pub(crate) fn usual_flat(tilt: (f64, f64)) -> f64 {
    let tilt = Vec2::from(tilt);
    if tilt.hypot() > 0.03 { flatness(tilt, 0.0, USUAL_DISTANCE) } else { 1.0 }
}

/// Whether the letters of a dark page are lighter than what is around them. A page in a dim light is dark too, but its letters are darker
/// still. Each block of the page has one vote, so that a table around the page doesn't decide.
pub fn is_light_on_dark(scan: &Picture) -> bool {
    if 2 * scan.ink.iter().filter(|ink| **ink > 127).count() <= scan.ink.len() {
        return false;
    }
    let width = (scan.width as usize).max(1);
    let side = width.max(scan.height as usize) / BLOCKS + 1;
    let mut votes = 0.0;
    for rows in scan.ink.chunks(width * side) {
        for x in (0..width).step_by(side) {
            let mut counts = [0_usize; 256];
            let pixels = rows.chunks(width).filter_map(|row| row.get(x..(x + side).min(row.len()))).flatten();
            pixels.for_each(|ink| counts.iter_mut().skip(usize::from(*ink)).take(1).for_each(|count| *count += 1));
            let all: usize = counts.iter().sum();
            let mut below = 0;
            let paper = counts.iter().take_while(|count| {
                below += **count;
                2 * below < all
            });
            let paper = paper.count() as f64;
            let apart = |ink: usize, count: usize| (ink as f64 - paper).powi(3) * count as f64;
            let (mut darker, mut lighter) = (0.0, 0.0);
            for (ink, count) in counts.into_iter().enumerate() {
                let apart = apart(ink, count);
                darker += apart.max(0.0);
                lighter += (-apart).max(0.0);
            }
            if darker + lighter > GRAIN.powi(3) * all as f64 {
                votes += (lighter - darker) / (darker + lighter);
            }
        }
    }
    votes > 0.0
}

/// The scan (ink as in [`Picture`]: 255 is black) as a straight page on even paper.
pub fn page(scan: &Picture, settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Page, Error> {
    if settings.angle.is_some_and(|a| !(a.abs() <= 180.0)) {
        return Err(Error::BadSetting("the angle must be from -180 to 180 degrees"));
    }
    let inverted;
    let scan = if settings.invert == Some(true) {
        inverted = Picture { ink: scan.ink.iter().map(|ink| 255 - ink).collect(), ..*scan };
        &inverted
    } else {
        scan
    };
    let Paper { even: paper, with_solids, scale: paper_scale } = paper(scan);
    if cancel() {
        return Err(Error::Cancelled);
    }
    let Straight { angle, tilt, lean, flat } = straighten(&places(scan, &with_solids, paper_scale), settings, cancel)?;
    let size = Vec2::new(f64::from(scan.width), f64::from(scan.height));
    let mut map = Map::of(size, &Straighten { angle: angle.to_degrees(), tilt: tilt.into(), lean, flat });
    let corners = [(0.0, 0.0), (size.x, 0.0), (0.0, size.y), (size.x, size.y)].map(|c| map.to_page(c.into()));
    let least = corners.iter().fold(Point::new(f64::MAX, f64::MAX), |m, c| Point::new(m.x.min(c.x), m.y.min(c.y)));
    let most = corners.iter().fold(Point::new(f64::MIN, f64::MIN), |m, c| Point::new(m.x.max(c.x), m.y.max(c.y)));
    // A strong tilt would blow up the far corners: the page keeps to twice the pixels of the scan.
    let (w, h) = ((most.x - least.x).ceil().max(1.0), (most.y - least.y).ceil().max(1.0));
    let shrink = (2.2 * size.x * size.y / (w * h)).min(MAX_PIXELS as f64 / (w * h)).sqrt().min(1.0);
    let (w, h) = ((w * shrink).floor().max(1.0), (h * shrink).floor().max(1.0));
    map.middle_on_page = Vec2::new(w, h) / 2.0 - (least.midpoint(most)).to_vec2();
    let (w, h) = (w as usize, h as usize);
    let mut ink = vec![0u8; w * h];
    let still = angle == 0.0 && tilt == Vec2::ZERO;
    for (n, rows) in ink.chunks_mut(ROWS * w).enumerate() {
        if cancel() {
            return Err(Error::Cancelled);
        }
        each_band(rows, w, if still { 16 } else { 64 }, |y, row| {
            let y = n * ROWS + y;
            for (x, ink) in row.iter_mut().enumerate() {
                let p = map.to_scan(Point::new(x as f64 + 0.5, y as f64 + 0.5)) - Vec2::new(0.5, 0.5);
                let value = if still {
                    f32::from(scan.ink.get(y * scan.width as usize + x).copied().unwrap_or(0)) / 255.0
                } else if p.x < -0.5 || p.y < -0.5 || p.x > size.x - 0.5 || p.y > size.y - 0.5 {
                    continue;
                } else {
                    cubic(scan, p.x.clamp(1.0, (size.x - 2.0).max(1.0)), p.y.clamp(1.0, (size.y - 2.0).max(1.0)))
                };
                let on_paper = |v: f64, n: usize| ((v + 0.5) * paper_scale - 0.5).clamp(0.0, n as f64 - 1.0);
                let level = paper.sample(on_paper(p.x, paper.w), on_paper(p.y, paper.h));
                *ink = (darkness(value, level) * 255.0).round() as u8;
            }
        });
    }
    Ok(Page { ink: Picture::new(w as u32, h as u32, ink)?, angle: angle.to_degrees(), tilt: (tilt.x, tilt.y), map })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How dark the places of a picture of 1000 × 1000 pixels are on its page. `ink` is the darkness at a pixel.
    fn on_page(ink: impl Fn(f64, f64) -> f64, places: &[(usize, usize)]) -> Vec<u8> {
        let pixels = (0..1_000_000).map(|i| (ink(f64::from(i % 1000), f64::from(i / 1000)) * 255.0) as u8).collect();
        let still = Settings { angle: Some(0.0), keep_tilt: true, invert: None };
        let page = page(&Picture::new(1000, 1000, pixels).unwrap(), &still, &|| false).unwrap();
        places.iter().map(|&(x, y)| page.ink.ink[y * 1000 + x]).collect()
    }

    #[test]
    fn a_solid_shape_of_any_size_is_ink_to_its_middle() {
        type Shape<'a> = &'a dyn Fn(f64, f64) -> bool;
        let shapes: [(&str, Shape); 5] = [
            ("dot", &|x, y| (x - 500.0).hypot(y - 500.0) < 90.0),
            ("small dot", &|x, y| (x - 500.0).hypot(y - 500.0) < 50.0),
            ("large dot", &|x, y| (x - 500.0).hypot(y - 500.0) < 400.0),
            ("square", &|x, y| (x - 500.0).abs().max((y - 500.0).abs()) < 150.0),
            ("heavy l", &|x, y| (x - 500.0).abs() < 60.0 && (y - 500.0).abs() < 420.0),
        ];
        for (name, shape) in shapes {
            for shadow in [0.0, 0.4] {
                // Paper that darkens to the right.
                let ink = |x: f64, y: f64| if shape(x, y) { 0.88 } else { 0.05 + shadow * x / 1000.0 };
                let at = on_page(ink, &[(500, 500), (540, 500), (500, 535), (30, 30), (970, 500), (500, 970)]);
                assert!(at[..3].iter().all(|v| *v > 180) && at[3..].iter().all(|v| *v < 40), "{name}, shadow {shadow}: {at:?}");
            }
        }
    }

    #[test]
    fn a_dark_card_with_writing_and_a_dark_table_are_paper() {
        let writing = |x: f64, y: f64| (300.0..700.0).contains(&x) && (300.0..700.0).contains(&y) && y % 80.0 < 10.0;
        let card = |x: f64, y: f64| (150.0..850.0).contains(&x) && (150.0..850.0).contains(&y);
        let at = on_page(
            |x, y| {
                if writing(x, y) {
                    0.97
                } else if card(x, y) {
                    0.65
                } else {
                    0.05
                }
            },
            &[(500, 325), (500, 360), (250, 500)],
        );
        assert!(at[0] > 180 && at[1] < 40 && at[2] < 40, "card: {at:?}");
        let at = on_page(
            |x, y| {
                if writing(x, y) {
                    0.9
                } else if card(x, y) {
                    0.05
                } else {
                    0.85
                }
            },
            &[(500, 325), (500, 360), (40, 500)],
        );
        assert!(at[0] > 180 && at[1] < 40 && at[2] < 40, "table: {at:?}");
    }
}
