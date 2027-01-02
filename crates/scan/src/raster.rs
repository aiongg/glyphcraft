//! Plain operations on a picture as a field of floats, rows from the top.

use crate::Picture;
use crate::threads::each_band;

#[derive(Clone)]
pub(crate) struct Field {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Field {
    pub fn new(w: usize, h: usize, fill: f32) -> Self {
        Field { w, h, v: vec![fill; w.saturating_mul(h)] }
    }

    pub fn of(picture: &Picture) -> Self {
        Field { w: picture.width as usize, h: picture.height as usize, v: picture.ink.iter().map(|&b| f32::from(b) / 255.0).collect() }
    }

    /// The value at a pixel; 0 outside.
    pub fn get(&self, x: isize, y: isize) -> f32 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return 0.0;
        }
        self.v.get(y as usize * self.w + x as usize).copied().unwrap_or(0.0)
    }

    pub fn set(&mut self, x: usize, y: usize, value: f32) {
        if x < self.w
            && let Some(p) = self.v.get_mut(y * self.w + x)
        {
            *p = value;
        }
    }

    /// The value between pixel centres (pixel `(0, 0)` has its centre at `(0, 0)`).
    pub fn sample(&self, x: f64, y: f64) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let top = self.get(x0, y0) * (1.0 - fx) + self.get(x0 + 1, y0) * fx;
        let bottom = self.get(x0, y0 + 1) * (1.0 - fx) + self.get(x0 + 1, y0 + 1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// `self` at `scale` times the size: smaller by averaging the pixels a new one covers, larger
    /// by cubic interpolation.
    pub fn scaled(&self, scale: f64) -> Field {
        let w = ((self.w as f64 * scale).round() as usize).max(1);
        let h = ((self.h as f64 * scale).round() as usize).max(1);
        if w == self.w && h == self.h {
            return Field { w, h, v: self.v.clone() };
        }
        self.resize_rows(w).turned().resize_rows(h).turned()
    }

    /// Every row resized to `w` pixels.
    fn resize_rows(&self, w: usize) -> Field {
        let mut out = Field::new(w, self.h, 0.0);
        let step = self.w as f64 / w as f64;
        let last = self.w as isize - 1;
        each_band(&mut out.v, w, 8 + step as usize, |y, row| {
            let at = |x: isize| self.get(x.clamp(0, last.max(0)), y as isize);
            for (x, out) in row.iter_mut().enumerate() {
                *out = if step > 1.0 {
                    let (from, to) = (x as f64 * step, (x + 1) as f64 * step);
                    let mut sum = 0.0;
                    let mut i = from.floor() as isize;
                    while (i as f64) < to {
                        let part = (to.min(i as f64 + 1.0) - from.max(i as f64)).max(0.0);
                        sum += f64::from(at(i)) * part;
                        i += 1;
                    }
                    (sum / step) as f32
                } else {
                    let centre = (x as f64 + 0.5) * step - 0.5;
                    let i = centre.floor();
                    let t = (centre - i) as f32;
                    let i = i as isize;
                    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
                    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
                };
            }
        });
        out
    }

    /// Rows and columns swapped.
    pub fn turned(&self) -> Field {
        // So many columns at once stay near each other in memory.
        const BESIDE: usize = 16;
        let mut out = Field::new(self.h, self.w, 0.0);
        let h = self.h.max(1);
        each_band(&mut out.v, BESIDE * h, 2, |n, rows| {
            for (y, from) in self.v.chunks(self.w.max(1)).enumerate() {
                for (x, value) in from.iter().skip(n * BESIDE).take(BESIDE).enumerate() {
                    if let Some(to) = rows.get_mut(x * h + y) {
                        *to = *value;
                    }
                }
            }
        });
        out
    }

    /// Gaussian blur; paper outside.
    /// Moved by a part of a pixel or more; the size stays, and paper comes in.
    pub fn slid(&self, dx: f64, dy: f64) -> Field {
        let mut out = Field::new(self.w, self.h, 0.0);
        let (x, y) = (dx.floor(), dy.floor());
        let (px, py) = ((dx - x) as f32, (dy - y) as f32);
        let w = self.w.max(1);
        for (row, part_y) in [(y, 1.0 - py), (y + 1.0, py)] {
            for (column, part_x) in [(x, 1.0 - px), (x + 1.0, px)] {
                let part = part_x * part_y;
                if part == 0.0 {
                    continue;
                }
                let (to_x, from_x) = (column.max(0.0) as usize, (-column).max(0.0) as usize);
                let (to_y, from_y) = (row.max(0.0) as usize, (-row).max(0.0) as usize);
                for (target, source) in out.v.chunks_exact_mut(w).skip(to_y).zip(self.v.chunks_exact(w).skip(from_y)) {
                    for (t, s) in target.iter_mut().skip(to_x).zip(source.iter().skip(from_x)) {
                        *t += part * s;
                    }
                }
            }
        }
        out
    }

    pub fn blurred(&self, sigma: f64) -> Field {
        if !(sigma > 0.05) {
            return Field { w: self.w, h: self.h, v: self.v.clone() };
        }
        let radius = ((3.0 * sigma).ceil() as isize).min(64);
        let mut kernel: Vec<f32> = (-radius..=radius).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp() as f32).collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let pass = |from: &Field| {
            let (mut out, w) = (Field::new(from.w, from.h, 0.0), from.w.max(1));
            each_band(&mut out.v, w, kernel.len(), |y, target| {
                let Some(row) = from.v.chunks(w).nth(y) else { return };
                for (x, t) in target.iter_mut().enumerate() {
                    let first = x as isize - radius;
                    let skip = (-first).max(0) as usize;
                    *t = kernel.iter().skip(skip).zip(row.iter().skip(first.max(0) as usize)).map(|(k, v)| k * v).sum();
                }
            });
            out
        };
        pass(&pass(self).turned()).turned()
    }

    /// `self` with `pad` pixels of paper around it.
    pub fn padded(&self, pad: usize) -> Field {
        let mut out = Field::new(self.w + 2 * pad, self.h + 2 * pad, 0.0);
        for y in 0..self.h {
            for x in 0..self.w {
                out.set(x + pad, y + pad, self.get(x as isize, y as isize));
            }
        }
        out
    }
}

/// The value of a picture between its pixel centres, by cubic interpolation; paper outside.
pub(crate) fn cubic(picture: &Picture, x: f64, y: f64) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let weights = |t: f32| {
        [0.5 * t * (-1.0 + t * (2.0 - t)), 1.0 + 0.5 * t * t * (3.0 * t - 5.0), 0.5 * t * (1.0 + t * (4.0 - 3.0 * t)), 0.5 * t * t * (t - 1.0)]
    };
    let (across, down) = (weights((x - x0) as f32), weights((y - y0) as f32));
    let (x0, y0) = (x0 as i64 - 1, y0 as i64 - 1);
    let (w, h) = (i64::from(picture.width), i64::from(picture.height));
    let mut sum = 0.0;
    for (j, wy) in (y0..).zip(down) {
        if j < 0 || j >= h {
            continue;
        }
        for (i, wx) in (x0..).zip(across) {
            if i >= 0 && i < w {
                sum += wx * wy * f32::from(picture.ink.get((j * w + i) as usize).copied().unwrap_or(0));
            }
        }
    }
    (sum / 255.0).clamp(0.0, 1.0)
}

/// The largest (or least) value within `radius` pixels, in a square.
pub(crate) fn extreme(field: &Field, radius: usize, largest: bool) -> Field {
    let pick = |a: f32, b: f32| if largest { a.max(b) } else { a.min(b) };
    let pass = |from: &Field| {
        let (mut out, w) = (Field::new(from.w, from.h, 0.0), from.w.max(1));
        each_band(&mut out.v, w, 2 * radius + 1, |y, target| {
            let Some(row) = from.v.chunks(w).nth(y) else { return };
            for (x, t) in target.iter_mut().enumerate() {
                let near = row.iter().skip(x.saturating_sub(radius)).take(x.min(radius) + radius + 1);
                *t = near.copied().reduce(pick).unwrap_or(0.0);
            }
        });
        out
    };
    pass(&pass(field).turned()).turned()
}

/// For each pixel the distance, in pixels, to the nearest pixel of `mask` that is `to`.
pub(crate) fn distances(mask: &[bool], w: usize, to: bool) -> Vec<f32> {
    const FAR: f64 = 1e12;
    let w = w.max(1);
    let h = mask.len() / w;
    let mut field = Field { w, h, v: mask.iter().map(|&m| if m == to { 0.0 } else { FAR as f32 }).collect() };
    for _ in 0..2 {
        let mut next = Field::new(field.w, field.h, 0.0);
        for (row, target) in field.v.chunks(field.w.max(1)).zip(next.v.chunks_mut(field.w.max(1))) {
            lower_envelope(row, target);
        }
        field = next.turned();
    }
    field.v.iter().map(|d| d.sqrt()).collect()
}

/// `out[x]` = the least `row[i] + (x - i)²`, by the lower envelope of the parabolas.
fn lower_envelope(row: &[f32], out: &mut [f32]) {
    // (middle, value, first place where it is the lowest)
    let mut hull: Vec<(f64, f64, f64)> = Vec::new();
    for (i, &v) in row.iter().enumerate() {
        let (i, v) = (i as f64, f64::from(v));
        let mut from = f64::MIN;
        while let Some(&(j, u, start)) = hull.last() {
            from = ((v + i * i) - (u + j * j)) / (2.0 * (i - j));
            if from > start {
                break;
            }
            hull.pop();
            from = f64::MIN;
        }
        hull.push((i, v, from));
    }
    let mut at = 0;
    for (x, o) in out.iter_mut().enumerate() {
        let x = x as f64;
        while hull.get(at + 1).is_some_and(|n| n.2 <= x) {
            at += 1;
        }
        if let Some(&(i, v, _)) = hull.get(at) {
            *o = (v + (x - i) * (x - i)) as f32;
        }
    }
}

/// The level that parts values from 0 to 1 best into two groups.
pub(crate) fn two_groups(values: impl Iterator<Item = f32>) -> f64 {
    let mut counts = [0.0f64; 256];
    for v in values {
        if let Some(c) = counts.get_mut((v.clamp(0.0, 1.0) * 255.0) as usize) {
            *c += 1.0;
        }
    }
    let total: f64 = counts.iter().sum();
    let all: f64 = counts.iter().enumerate().map(|(i, c)| i as f64 * c).sum();
    let (mut below, mut sum, mut best) = (0.0, 0.0, (0.0, 0.0));
    for (i, c) in counts.iter().enumerate() {
        below += c;
        sum += i as f64 * c;
        let above = total - below;
        if below > 0.0 && above > 0.0 {
            let apart = sum / below - (all - sum) / above;
            let score = below * above * apart * apart;
            if score > best.0 {
                best = (score, i as f64 / 255.0);
            }
        }
    }
    best.1
}

/// The areas, in pixels, of the connected parts of `mask` that equal `want`; `corners` counts
/// pixels that touch at a corner as connected.
pub(crate) fn parts(mask: &[bool], w: usize, want: bool, corners: bool) -> Vec<usize> {
    let mut out = Vec::new();
    each_part(mask, w, want, corners, &mut |part| out.push(part.len()));
    out
}

/// The pixels of each of those parts.
pub(crate) fn each_part(mask: &[bool], w: usize, want: bool, corners: bool, each: &mut dyn FnMut(&[usize])) {
    let mut seen = vec![false; mask.len()];
    let mut part = Vec::new();
    for start in 0..mask.len() {
        if mask.get(start) != Some(&want) || seen.get(start) == Some(&true) {
            continue;
        }
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        part.clear();
        part.push(start);
        let mut next = 0;
        while let Some(&i) = part.get(next) {
            next += 1;
            for n in beside(i, w, corners) {
                if mask.get(n) == Some(&want)
                    && let Some(s) = seen.get_mut(n)
                    && !*s
                {
                    *s = true;
                    part.push(n);
                }
            }
        }
        each(&part);
    }
}

/// The pixels at the sides of one, with `corners` also those at its corners. Under the last row they don't exist.
fn beside(i: usize, w: usize, corners: bool) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % w.max(1)) as isize, (i / w.max(1)) as isize);
    [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)].into_iter().take(if corners { 8 } else { 4 }).filter_map(
        move |(dx, dy)| {
            let (nx, ny) = (x + dx, y + dy);
            (nx >= 0 && ny >= 0 && (nx as usize) < w).then(|| ny as usize * w + nx as usize)
        },
    )
}

/// Every hollow filled up to the lowest place of its rim; what slopes down to the edge stays.
pub(crate) fn filled(field: &Field) -> Field {
    use std::cmp::Reverse;
    let height = |v: f32| (v * 65_535.0) as u32;
    let mut out = field.clone();
    let mut seen = vec![false; field.v.len()];
    let mut rim = std::collections::BinaryHeap::new();
    for (i, (s, &v)) in seen.iter_mut().zip(&field.v).enumerate() {
        let (x, y) = (i % field.w.max(1), i / field.w.max(1));
        if x == 0 || y == 0 || x + 1 == field.w || y + 1 == field.h {
            *s = true;
            rim.push(Reverse((height(v), i)));
        }
    }
    while let Some(Reverse((_, i))) = rim.pop() {
        let level = out.v.get(i).copied().unwrap_or(0.0);
        for n in beside(i, field.w, true) {
            if let (Some(s), Some(v)) = (seen.get_mut(n), out.v.get_mut(n))
                && !*s
            {
                *s = true;
                *v = v.max(level);
                rim.push(Reverse((height(*v), n)));
            }
        }
    }
    out
}

/// The sum of products of two rows. Sixteen sums side by side: the compiler makes one step of them.
pub(crate) fn product(a: &[f32], b: &[f32]) -> f64 {
    let mut sums = [0.0f32; 16];
    let (first, second) = (a.chunks_exact(16), b.chunks_exact(16));
    let rest: f32 = first.remainder().iter().zip(second.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in first.zip(second) {
        for ((s, a), b) in sums.iter_mut().zip(a).zip(b) {
            *s += a * b;
        }
    }
    f64::from(rest + sums.iter().sum::<f32>())
}
