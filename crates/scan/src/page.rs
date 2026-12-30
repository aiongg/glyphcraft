//! A scan or photo to a straight page on even paper.
//!
//! The paper is estimated by closing the ink and blurring what is left, and divided out. Then the
//! page is turned, and laid flat if it was photographed at an angle: of all angles and tilts the
//! ones are taken under which the rows of text stand out best from the space between them, and the
//! upright strokes from the space beside them.

use glyphcraft_geom::{Point, Vec2};

use crate::raster::{Field, cubic, extreme, two_groups};
use crate::{Error, MAX_PIXELS, Picture};

/// The shorter side, in pixels, of the small picture in which the paper is estimated.
const PAPER_SIDE: f64 = 500.0;
/// Half the size, in pixels of that small picture, of the gap that is closed: must be more than
/// half the thickest stroke; larger evens out less of small stains.
const PAPER_GAP: usize = 12;
/// Blur of the paper in pixels of that small picture: larger evens out less of small stains.
const PAPER_BLUR: f64 = 8.0;
/// The longer side, in pixels, of the small picture in which the angle is sought.
const ANGLE_SIDE: f64 = 1200.0;
/// Most inked pixels the angle is judged by: more is slower and finer.
const ANGLE_POINTS: usize = 40_000;
/// The same for the lean of the strokes, which few of them would show.
const STROKE_POINTS: usize = 200_000;
/// The widest angle, in degrees, found without help.
const MOST_ANGLE: f64 = 15.0;
/// The strongest tilt that is laid flat: 0.3 is a far edge at about half the size of the near one.
const MOST_TILT: f64 = 0.36;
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    /// Degrees the page is turned by, counterclockwise; `None` finds it.
    pub angle: Option<f64>,
    /// Leave a page photographed at an angle as it is.
    pub keep_tilt: bool,
}

/// Where a pixel of the page comes from in the scan. Both count from the top left, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Map {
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
    fn to_scan(self, p: Point) -> Point {
        let q = (p.to_vec2() - self.middle_on_page) / self.unit;
        let q = Vec2::new(q.x, q.y * self.flat);
        let w = (1.0 + self.tilt.dot(q)).max(0.05);
        let q = Vec2::new(q.x + self.lean * q.y, q.y);
        let (sin, cos) = self.angle.sin_cos();
        (self.middle + Vec2::new(q.x * cos - q.y * sin, q.x * sin + q.y * cos) * (self.unit / w)).to_point()
    }

    fn to_page(self, p: Point) -> Point {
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
}

/// The brightness of the paper alone, in a small picture, and its scale.
fn paper(scan: &Picture) -> (Field, f64) {
    let scale = (PAPER_SIDE / f64::from(scan.width.min(scan.height))).min(1.0);
    let mut bright = Field::of(scan).scaled(scale);
    bright.v.iter_mut().for_each(|v| *v = 1.0 - *v);
    let closed = extreme(&extreme(&bright, PAPER_GAP, true), PAPER_GAP, false);
    // Blurred with the edge carried on, so that the paper does not darken toward it.
    let pad = (3.0 * PAPER_BLUR) as usize;
    let mut wide = Field::new(closed.w + 2 * pad, closed.h + 2 * pad, 0.0);
    for y in 0..wide.h {
        for x in 0..wide.w {
            let inside = |v: usize, n: usize| v.saturating_sub(pad).min(n.saturating_sub(1)) as isize;
            wide.set(x, y, closed.get(inside(x, closed.w), inside(y, closed.h)));
        }
    }
    let blurred = wide.blurred(PAPER_BLUR);
    let mut out = Field::new(closed.w, closed.h, 1.0);
    for y in 0..out.h {
        for x in 0..out.w {
            out.set(x, y, blurred.get((x + pad) as isize, (y + pad) as isize));
        }
    }
    (out, scale)
}

/// How much darker than its paper.
fn darkness(ink: f32, paper: f32) -> f32 {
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
        for k in -steps..=steps {
            let a = f64::from(k) * 0.25f64.to_radians();
            let s = rows_stand_out(places, a, 0.0, &mut bins);
            if s > flat {
                (flat, angle) = (s, a);
            }
            if cancel() {
                return Err(Error::Cancelled);
            }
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
    for &a in &angles {
        if cancel() {
            return Err(Error::Cancelled);
        }
        for k in -14..=14 {
            let t = f64::from(k) * 0.025;
            let s = rows_stand_out(&few, a, t, &mut bins);
            if s > best.0 {
                best = (s, a, t);
            }
        }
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
    let mut look = |down: f64, lean: f64| strokes_stand_out(&rough, angle, tilt.x, down, lean, &mut bins);
    let (mut best, mut down, mut lean) = (look(0.0, 0.0), 0.0, 0.0);
    for l in -10..=10 {
        if cancel() {
            return Err(Error::Cancelled);
        }
        for k in -9..=9 {
            let (t, l) = (f64::from(k) * 0.04, f64::from(l) * 0.04);
            let s = look(t, l);
            if s > best {
                (best, down, lean) = (s, t, l);
            }
        }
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
        straight.flat = (1.0 + distance * tilt.x * tilt.x).sqrt() / (1.0 + straight.lean * straight.lean + distance * tilt.y * tilt.y).sqrt();
    }
    Ok(straight)
}

/// The scan (ink as in [`Picture`]: 255 is black) as a straight page on even paper.
pub fn page(scan: &Picture, settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Page, Error> {
    if settings.angle.is_some_and(|a| !(a.abs() <= 180.0)) {
        return Err(Error::BadSetting("the angle must be from -180 to 180 degrees"));
    }
    let (paper, paper_scale) = paper(scan);
    if cancel() {
        return Err(Error::Cancelled);
    }
    let Straight { angle, tilt, lean, flat } = straighten(&places(scan, &paper, paper_scale), settings, cancel)?;
    let size = Vec2::new(f64::from(scan.width), f64::from(scan.height));
    let mut map = Map { middle: size / 2.0, unit: size.hypot() / 2.0, middle_on_page: Vec2::ZERO, angle, tilt, lean, flat };
    let corners = [(0.0, 0.0), (size.x, 0.0), (0.0, size.y), (size.x, size.y)].map(|c| map.to_page(c.into()));
    let least = corners.iter().fold(Point::new(f64::MAX, f64::MAX), |m, c| Point::new(m.x.min(c.x), m.y.min(c.y)));
    let most = corners.iter().fold(Point::new(f64::MIN, f64::MIN), |m, c| Point::new(m.x.max(c.x), m.y.max(c.y)));
    // A strong tilt would blow up the far corners: the page keeps to twice the pixels of the scan.
    let (w, h) = ((most.x - least.x).ceil().max(1.0), (most.y - least.y).ceil().max(1.0));
    let shrink = (2.2 * size.x * size.y / (w * h)).min(MAX_PIXELS as f64 / (w * h)).sqrt().min(1.0);
    let (w, h) = ((w * shrink).floor().max(1.0), (h * shrink).floor().max(1.0));
    map.middle_on_page = Vec2::new(w, h) / 2.0 - (least.midpoint(most)).to_vec2();
    let mut ink = Vec::with_capacity((w * h) as usize);
    let still = angle == 0.0 && tilt == Vec2::ZERO;
    for y in 0..h as u32 {
        if y % 64 == 0 && cancel() {
            return Err(Error::Cancelled);
        }
        for x in 0..w as u32 {
            let p = map.to_scan(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5)) - Vec2::new(0.5, 0.5);
            let value = if still {
                f32::from(scan.ink.get(y as usize * scan.width as usize + x as usize).copied().unwrap_or(0)) / 255.0
            } else if p.x < -0.5 || p.y < -0.5 || p.x > size.x - 0.5 || p.y > size.y - 0.5 {
                ink.push(0);
                continue;
            } else {
                cubic(scan, p.x.clamp(1.0, (size.x - 2.0).max(1.0)), p.y.clamp(1.0, (size.y - 2.0).max(1.0)))
            };
            let on_paper = |v: f64, n: usize| ((v + 0.5) * paper_scale - 0.5).clamp(0.0, n as f64 - 1.0);
            let level = paper.sample(on_paper(p.x, paper.w), on_paper(p.y, paper.h));
            ink.push((darkness(value, level) * 255.0).round() as u8);
        }
    }
    Ok(Page { ink: Picture::new(w as u32, h as u32, ink)?, angle: angle.to_degrees(), tilt: (tilt.x, tilt.y), map })
}
