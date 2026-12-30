//! Plain operations on a picture as a field of floats, rows from the top.

use crate::Picture;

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
        for y in 0..self.h {
            let at = |x: isize| self.get(x.clamp(0, last.max(0)), y as isize);
            for x in 0..w {
                let value = if step > 1.0 {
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
                out.set(x, y, value);
            }
        }
        out
    }

    /// Rows and columns swapped.
    fn turned(&self) -> Field {
        let mut out = Field::new(self.h, self.w, 0.0);
        for y in 0..self.h {
            for x in 0..self.w {
                out.set(y, x, self.get(x as isize, y as isize));
            }
        }
        out
    }

    /// Gaussian blur; paper outside.
    pub fn blurred(&self, sigma: f64) -> Field {
        if !(sigma > 0.05) {
            return Field { w: self.w, h: self.h, v: self.v.clone() };
        }
        let radius = ((3.0 * sigma).ceil() as isize).min(64);
        let mut kernel: Vec<f32> = (-radius..=radius).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp() as f32).collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let pass = |from: &Field| {
            let mut out = Field::new(from.w, from.h, 0.0);
            for (row, target) in from.v.chunks(from.w.max(1)).zip(out.v.chunks_mut(from.w.max(1))) {
                for (x, t) in target.iter_mut().enumerate() {
                    let first = x as isize - radius;
                    let skip = (-first).max(0) as usize;
                    *t = kernel.iter().skip(skip).zip(row.iter().skip(first.max(0) as usize)).map(|(k, v)| k * v).sum();
                }
            }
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

/// The areas, in pixels, of the connected parts of `mask` that equal `want`; `corners` counts
/// pixels that touch at a corner as connected.
pub(crate) fn parts(mask: &[bool], w: usize, want: bool, corners: bool) -> Vec<usize> {
    let mut seen = vec![false; mask.len()];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    for start in 0..mask.len() {
        if mask.get(start) != Some(&want) || seen.get(start) == Some(&true) {
            continue;
        }
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        stack.push(start);
        let mut area = 0;
        while let Some(i) = stack.pop() {
            area += 1;
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)].into_iter().take(if corners { 8 } else { 4 }) {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx as usize >= w {
                    continue;
                }
                let n = ny as usize * w + nx as usize;
                if mask.get(n) == Some(&want)
                    && let Some(s) = seen.get_mut(n)
                    && !*s
                {
                    *s = true;
                    stack.push(n);
                }
            }
        }
        out.push(area);
    }
    out
}
