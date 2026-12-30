//! Letters of a font, drawn into pictures: clean, or as an old rough print.

use std::path::Path;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_scan::Picture;
use glyphcraft_scan::outline::Scale;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

struct Pen {
    path: BezPath,
    scale: f64,
}

impl Pen {
    fn p(&self, x: f32, y: f32) -> Point {
        Point::new(f64::from(x) * self.scale, f64::from(y) * self.scale)
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.p(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.p(x, y));
    }
    fn quad_to(&mut self, ax: f32, ay: f32, x: f32, y: f32) {
        self.path.quad_to(self.p(ax, ay), self.p(x, y));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.path.curve_to(self.p(ax, ay), self.p(bx, by), self.p(x, y));
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}

/// A font file, read once.
pub struct Face {
    data: Vec<u8>,
}

impl Face {
    pub fn open(path: &Path) -> Result<Face, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        FontRef::new(&data).map_err(|e| e.to_string())?;
        Ok(Face { data })
    }

    fn font(&self) -> Result<FontRef<'_>, String> {
        FontRef::new(&self.data).map_err(|e| e.to_string())
    }

    /// The height of the capitals in units of the font.
    pub fn cap(&self) -> f64 {
        self.font().map_or(700.0, |f| {
            let m = f.metrics(Size::unscaled(), LocationRef::default());
            f64::from(m.cap_height.unwrap_or(f32::from(m.units_per_em) * 0.7))
        })
    }

    /// The contours of `c`, one path each, and its advance; `None` if the font lacks it.
    pub fn letter(&self, c: char, scale: f64) -> Option<(Vec<BezPath>, f64)> {
        let font = self.font().ok()?;
        let glyph = font.charmap().map(c)?;
        let mut pen = Pen { path: BezPath::new(), scale };
        if let Some(outline) = font.outline_glyphs().get(glyph) {
            outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        }
        let mut contours: Vec<BezPath> = Vec::new();
        for el in pen.path.elements() {
            if matches!(el, PathEl::MoveTo(_)) {
                contours.push(BezPath::new());
            }
            if let Some(path) = contours.last_mut() {
                path.push(*el);
            }
        }
        let advance = font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(glyph)?;
        Some((contours, f64::from(advance) * scale))
    }
}

/// The contours of `c`, one path each, scaled to capitals `cap` high.
pub fn letter(font: &Path, c: char, cap: f64) -> Result<Vec<BezPath>, String> {
    let face = Face::open(font)?;
    Ok(face.letter(c, cap / face.cap()).ok_or("the font lacks the character")?.0)
}

/// The paths as polygons.
pub fn flatten(paths: &[BezPath], tolerance: f64) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = Vec::new();
    for path in paths {
        kurbo::flatten(path.iter(), tolerance, |el| match el {
            PathEl::MoveTo(p) => out.push(vec![p]),
            PathEl::LineTo(p) => {
                if let Some(c) = out.last_mut() {
                    c.push(p);
                }
            }
            _ => {}
        });
    }
    out
}

/// How much of each pixel the polygons (pixels, y down) cover, nonzero.
pub fn cover(polygons: &[Vec<Point>], w: usize, h: usize) -> Vec<f32> {
    const ROWS: usize = 4;
    let mut out = vec![0.0f32; w * h];
    for row in 0..h * ROWS {
        let y = (row as f64 + 0.5) / ROWS as f64;
        let mut crossings = Vec::new();
        for poly in polygons {
            for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
                if (a.y <= y) != (b.y <= y) {
                    crossings.push((a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x), if b.y > a.y { 1 } else { -1 }));
                }
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut wind = 0;
        for pair in crossings.windows(2) {
            wind += pair[0].1;
            if wind == 0 {
                continue;
            }
            let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(w as f64));
            for x in from as usize..(to.ceil().max(0.0) as usize).min(w) {
                let part = (to.min(x as f64 + 1.0) - from.max(x as f64)).max(0.0);
                out[row / ROWS * w + x] += (part / ROWS as f64) as f32;
            }
        }
    }
    out
}

/// A repeatable stream of numbers from 0 to 1.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    }
}

/// Smooth noise from -1 to 1 with a grain of `size` pixels.
pub struct Noise {
    values: Vec<f64>,
    cols: usize,
    size: f64,
}

impl Noise {
    pub fn new(r: &mut Random, w: usize, h: usize, size: f64) -> Self {
        let size = size.max(1.0);
        let cols = (w as f64 / size) as usize + 3;
        let rows = (h as f64 / size) as usize + 3;
        Noise { values: (0..cols * rows).map(|_| r.next() * 2.0 - 1.0).collect(), cols, size }
    }

    pub fn at(&self, x: f64, y: f64) -> f64 {
        let (x, y) = ((x / self.size).max(0.0), (y / self.size).max(0.0));
        let (i, j) = (x as usize, y as usize);
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (ease(x - i as f64), ease(y - j as f64));
        let v = |i: usize, j: usize| self.values.get(j * self.cols + i).copied().unwrap_or(0.0);
        (v(i, j) * (1.0 - fx) + v(i + 1, j) * fx) * (1.0 - fy) + (v(i, j + 1) * (1.0 - fx) + v(i + 1, j + 1) * fx) * fy
    }
}

/// The letter as `scale` places it; with a seed, as an old print: a trembling and slightly
/// tilted edge, spread and blurred ink, paper grain, stains and specks.
pub fn picture(truth: &[BezPath], w: u32, h: u32, scale: &Scale, seed: Option<u64>) -> Result<Picture, String> {
    let (wu, hu) = (w as usize, h as usize);
    let px = scale.type_px / scale.type_units;
    let height = scale.type_px;
    let mut polygons = flatten(truth, 0.2 / px);
    for p in polygons.iter_mut().flatten() {
        *p = Point::new(p.x * px + scale.origin.x, f64::from(h) - (p.y * px + scale.origin.y));
    }
    let Some(seed) = seed else {
        let ink = cover(&polygons, wu, hu).iter().map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        return Picture::new(w, h, ink).map_err(|e| e.to_string());
    };
    let mut r = Random(seed);
    let angle = (r.next() - 0.5) * 0.8f64.to_radians();
    let middle = Point::new(f64::from(w) / 2.0, f64::from(h) / 2.0);
    let (dx, dy) = (Noise::new(&mut r, wu, hu, 0.035 * height), Noise::new(&mut r, wu, hu, 0.035 * height));
    let tremble = 0.007 * height;
    for p in polygons.iter_mut() {
        // Short steps, so that long straight sides tremble too.
        let mut fine = Vec::new();
        for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
            let n = ((*b - *a).hypot() / (0.01 * height).max(0.5)).ceil().max(1.0) as usize;
            fine.extend((0..n).map(|k| *a + (*b - *a) * (k as f64 / n as f64)));
        }
        for q in &mut fine {
            let d = *q - middle;
            let turned = middle + glyphcraft_geom::Vec2::new(d.x * angle.cos() - d.y * angle.sin(), d.x * angle.sin() + d.y * angle.cos());
            *q = Point::new(turned.x + tremble * dx.at(q.x, q.y), turned.y + tremble * dy.at(q.x, q.y));
        }
        *p = fine;
    }
    let sharp = cover(&polygons, wu, hu);
    let soft = blur(&sharp, wu, hu, (0.008 * height).max(0.5));
    let mottle = Noise::new(&mut r, wu, hu, 0.09 * height);
    let grain = Noise::new(&mut r, wu, hu, 0.012 * height);
    let stain = Noise::new(&mut r, wu, hu, 0.3 * height);
    let mut ink: Vec<f64> = soft
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let (x, y) = ((i % wu) as f64, (i / wu) as f64);
            // Spread: the edge lies a little outside the true one.
            let v = ((f64::from(v) - 0.20) / 0.5).clamp(0.0, 1.0);
            let dark = 0.85 + 0.12 * mottle.at(x, y);
            let paper = 0.07 + 0.07 * stain.at(x, y) + 0.05 * grain.at(x, y);
            paper + v * (dark - paper) + 0.14 * grain.at(y, x) + 0.06 * (r.next() - 0.5)
        })
        .collect();
    for _ in 0..(6 + (r.next() * 8.0) as usize) {
        let (cx, cy, radius) = (r.next() * f64::from(w), r.next() * f64::from(h), (0.004 + 0.008 * r.next()) * height);
        for (i, v) in ink.iter_mut().enumerate() {
            if ((i % wu) as f64 - cx).hypot((i / wu) as f64 - cy) < radius {
                *v = 0.9;
            }
        }
    }
    let ink = ink.iter().map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
    Picture::new(w, h, ink).map_err(|e| e.to_string())
}

pub fn blur(v: &[f32], w: usize, h: usize, sigma: f64) -> Vec<f32> {
    let radius = (3.0 * sigma).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp() as f32).collect();
    let sum: f32 = kernel.iter().sum();
    let pass = |from: &[f32], across: bool| -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let value = |d: isize| {
                    let (x, y) = if across { (x + d, y) } else { (x, y + d) };
                    if x < 0 || y < 0 || x as usize >= w || y as usize >= h { 0.0 } else { from[y as usize * w + x as usize] }
                };
                kernel.iter().zip(-radius..).map(|(k, d)| k * value(d)).sum::<f32>() / sum
            })
            .collect()
    };
    pass(&pass(v, true), false)
}
