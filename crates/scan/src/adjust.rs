//! A part of a scan as it is shown behind a letter: turned, on even paper, with its levels, and cut by a mask. Only the part is
//! calculated, from the file as it is; nothing of it is stored.
//!
//! | Step | What it does |
//! |---|---|
//! | [`Step::Straighten`] | turns the page and lays a photo flat, around the middle of the letter |
//! | [`Step::EvenPaper`] | divides the paper out, as [`crate::page`] does; what is left is gray |
//! | [`Step::Invert`] | light on dark becomes dark on light |
//! | [`Step::Levels`] | what is darker than one level becomes black, what is lighter than the other white |
//!
//! Places count in pixels of the scan from its top left, y down. The steps come in the order they are applied.

use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_geom::{Affine, Point, Rect, Vec2};

use crate::page::{self, Map, Page};
use crate::raster::Field;
use crate::{Error, MAX_PIXELS, Picture};

/// Most papers kept of one scan: each is for other steps below *Even Paper*.
const MAX_PAPERS: usize = 4;
/// Most pixels of a part: a whole scan.
pub const MAX_PART: u64 = MAX_PIXELS;
/// Rows of a part below which one thread does it all, and most threads for a larger one.
const FEW_ROWS: usize = 64;
const THREADS: usize = 6;
/// Lines each row of pixels is cut in to find how much of a pixel a mask covers.
const LINES: u32 = 4;
/// Most places where a mask crosses those lines; a letter crosses each some ten times.
const MAX_CROSSINGS: u64 = 1 << 26;
/// The strongest lean and the flattest page that are laid flat.
const MOST_LEAN: f64 = 1.0;
const FLAT: Range<f64> = 0.2..5.0;

/// How the page lies in the scan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Straighten {
    /// Degrees, counterclockwise.
    pub angle: f64,
    /// How strongly a photo was tilted, across and down.
    pub tilt: (f64, f64),
    /// How far a photo leans the upright strokes, and how much lower than wide it shows a square.
    pub lean: f64,
    pub flat: f64,
}

impl Straighten {
    /// With the lean and the height that usually come with such a tilt, for numbers that were typed.
    pub fn typed(angle: f64, tilt: (f64, f64)) -> Straighten {
        Straighten { angle, tilt, lean: 0.0, flat: page::usual_flat(tilt) }
    }

    fn check(&self) -> Result<(), Error> {
        if !(self.angle.abs() <= 180.0) {
            return Err(Error::BadSetting("the angle must be from -180 to 180 degrees"));
        }
        if !(self.tilt.0.abs() <= page::MOST_TILT && self.tilt.1.abs() <= page::MOST_TILT) {
            return Err(Error::BadSetting("the page is tilted too strongly to be laid flat"));
        }
        if !(self.lean.abs() <= MOST_LEAN && FLAT.contains(&self.flat)) {
            return Err(Error::BadSetting("the lean or the height of the page is out of range"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Brightness from 0 to 1; `black` is less than `white`.
    Levels {
        black: f64,
        white: f64,
    },
    Invert,
    EvenPaper,
    Straighten(Straighten),
}

impl Step {
    pub fn check(&self) -> Result<(), Error> {
        match self {
            Step::Levels { black, white } if !(0.0 <= *black && black < white && *white <= 1.0) => {
                Err(Error::BadSetting("black must be less than white, and both from 0 to 100 %"))
            }
            Step::Straighten(straighten) => straighten.check(),
            Step::Levels { .. } | Step::Invert | Step::EvenPaper => Ok(()),
        }
    }
}

/// Pixels of red, green, blue and alpha, rows from the top.
struct Sheet {
    w: usize,
    h: usize,
    v: Vec<u8>,
}

impl Sheet {
    /// A pixel; the nearest one of the edge outside.
    fn get(&self, x: isize, y: isize) -> [f32; 3] {
        let inside = |v: isize, n: usize| v.clamp(0, (n as isize - 1).max(0)) as usize;
        let at = (inside(y, self.h) * self.w + inside(x, self.w)) * 4;
        match self.v.get(at..at + 3) {
            Some(&[r, g, b]) => [f32::from(r), f32::from(g), f32::from(b)],
            _ => [255.0; 3],
        }
    }

    /// Between the centres of the pixels, in which pixel `(0, 0)` has its centre at `(0, 0)`. `smooth` keeps edges sharper.
    fn sample(&self, x: f64, y: f64, smooth: bool) -> [f32; 3] {
        // Beyond that every pixel is the nearest one of the edge.
        let (x, y) = (x.clamp(-1e9, 1e9), y.clamp(-1e9, 1e9));
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = ((x - left) as f32, (y - top) as f32);
        let (left, top) = (left as isize, top as isize);
        if fx == 0.0 && fy == 0.0 {
            return self.get(left, top);
        }
        let weights = |t: f32| {
            if smooth {
                [
                    0.5 * t * (-1.0 + t * (2.0 - t)),
                    1.0 + 0.5 * t * t * (3.0 * t - 5.0),
                    0.5 * t * (1.0 + t * (4.0 - 3.0 * t)),
                    0.5 * t * t * (t - 1.0),
                ]
            } else {
                [0.0, 1.0 - t, t, 0.0]
            }
        };
        let mut sum = [0.0f32; 3];
        for (j, down) in (top - 1..).zip(weights(fy)) {
            for (i, across) in (left - 1..).zip(weights(fx)) {
                let part = across * down;
                if part != 0.0 {
                    sum.iter_mut().zip(self.get(i, j)).for_each(|(sum, v)| *sum += part * v);
                }
            }
        }
        sum.map(|v| v.clamp(0.0, 255.0))
    }

    /// Half as large: each pixel is the mean of four.
    fn halved(&self) -> Sheet {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (x, y) = (2 * x as isize, 2 * y as isize);
                let four = [self.get(x, y), self.get(x + 1, y), self.get(x, y + 1), self.get(x + 1, y + 1)];
                let mut sum = [0.0f32; 3];
                four.iter().for_each(|one| sum.iter_mut().zip(one).for_each(|(sum, v)| *sum += v));
                v.extend(sum.map(|sum| (sum / 4.0).round() as u8));
                v.push(255);
            }
        }
        Sheet { w, h, v }
    }
}

fn brightness([r, g, b]: [f32; 3]) -> f32 {
    (77.0 * r + 150.0 * g + 29.0 * b) / 256.0
}

/// A decoded scan, for all letters that lie on it.
pub struct Scan {
    /// The scan, then each time half as large, down to the size in which the paper is estimated.
    sheets: Vec<Sheet>,
    /// The papers that were asked for, by the steps below *Even Paper*.
    papers: Mutex<Vec<(Vec<Step>, Arc<Field>)>>,
}

impl Scan {
    /// `pixels` are red, green, blue and alpha, rows from the top. What is clear shows white paper.
    pub fn new(width: u32, height: u32, mut pixels: Vec<u8>) -> Result<Scan, Error> {
        if width == 0 || height == 0 {
            return Err(Error::Empty);
        }
        let count = u64::from(width) * u64::from(height);
        if count > MAX_PIXELS {
            return Err(Error::TooLarge);
        }
        if u64::try_from(pixels.len()).ok() != Some(count * 4) {
            return Err(Error::BadPixels);
        }
        for pixel in pixels.chunks_exact_mut(4) {
            if let [r, g, b, a] = pixel
                && *a != 255
            {
                let alpha = u32::from(*a);
                for c in [r, g, b] {
                    *c = ((u32::from(*c) * alpha + 255 * (255 - alpha)) / 255) as u8;
                }
                *a = 255;
            }
        }
        let mut sheets = vec![Sheet { w: width as usize, h: height as usize, v: pixels }];
        while let Some(next) = sheets.last().filter(|sheet| sheet.w.min(sheet.h) as f64 >= 2.0 * page::PAPER_SIDE).map(Sheet::halved) {
            sheets.push(next);
        }
        Ok(Scan { sheets, papers: Mutex::default() })
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.sheets.first().map_or((0, 0), |sheet| (sheet.w as u32, sheet.h as u32))
    }

    /// The bytes it takes in memory.
    pub fn bytes(&self) -> usize {
        self.sheets.iter().map(|sheet| sheet.v.len()).sum()
    }

    /// The brightness of the paper once `below` were applied, in a small picture of the whole page.
    fn paper(&self, below: &[Step]) -> Arc<Field> {
        let kept = || self.papers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, paper)) = kept().iter().find(|(steps, _)| steps == below) {
            return Arc::clone(paper);
        }
        let mut bright = Field::new(1, 1, 1.0);
        if let (Some(whole), Some(sheet)) = (self.sheets.first(), self.sheets.last()) {
            // The papers below this one were asked for before.
            let steps = self.ready(below);
            let by = Vec2::new(whole.w as f64 / sheet.w.max(1) as f64, whole.h as f64 / sheet.h.max(1) as f64);
            bright = Field::new(sheet.w, sheet.h, 1.0);
            for y in 0..sheet.h {
                for x in 0..sheet.w {
                    let at = Point::new((x as f64 + 0.5) * by.x, (y as f64 + 0.5) * by.y);
                    let pixel = steps.iter().fold(sheet.get(x as isize, y as isize), |pixel, step| step.on(pixel, at));
                    bright.set(x, y, brightness(pixel) / 255.0);
                }
            }
            let scale = page::PAPER_SIDE / sheet.w.min(sheet.h).max(1) as f64;
            bright = bright.scaled(scale.min(1.0));
        }
        let paper = Arc::new(page::even_paper(&bright));
        let mut papers = kept();
        if papers.len() >= MAX_PAPERS {
            papers.remove(0);
        }
        papers.push((below.to_vec(), Arc::clone(&paper)));
        paper
    }

    /// The steps that change the color of a pixel, with what they need.
    fn ready(&self, steps: &[Step]) -> Vec<Ready> {
        let mut out = Vec::new();
        let mut below = Vec::new();
        for step in steps {
            match *step {
                Step::Levels { black, white } => out.push(Ready::Levels { black: 255.0 * black as f32, by: 1.0 / (white - black).max(1e-6) as f32 }),
                Step::Invert => out.push(Ready::Invert),
                Step::EvenPaper => {
                    let paper = self.paper(&below);
                    let (w, h) = self.size();
                    let scale = Vec2::new(paper.w as f64 / f64::from(w.max(1)), paper.h as f64 / f64::from(h.max(1)));
                    out.push(Ready::EvenPaper { paper, scale });
                }
                // The paper is estimated on the page as it lies in the scan.
                Step::Straighten(_) => continue,
            }
            below.push(*step);
        }
        out
    }

    /// The part `area` of the scan with `steps` applied, `width` × `height` pixels large. `pivot` stays where it is when the page
    /// is straightened, and so does the size of what lies there. What is outside the scan is clear. The pixels shown should be no
    /// smaller than those of the scan: there is nothing more to see.
    pub fn part(
        &self,
        steps: &[Step],
        pivot: Point,
        area: Rect,
        (width, height): (u32, u32),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Part, Error> {
        if width == 0 || height == 0 || !(area.width() > 0.0 && area.height() > 0.0) || !area.is_finite() || !pivot.is_finite() {
            return Err(Error::Empty);
        }
        if u64::from(width) * u64::from(height) > MAX_PART {
            return Err(Error::TooLarge);
        }
        for step in steps {
            step.check()?;
        }
        let whole = self.sheets.first().ok_or(Error::Empty)?;
        let size = Vec2::new(whole.w as f64, whole.h as f64);
        // Back from what is shown to the scan: the last one applied comes first.
        let turns: Vec<Turn> =
            steps.iter().rev().filter_map(|step| if let Step::Straighten(s) = step { Some(Turn::new(size, s, pivot)) } else { None }).collect();
        let by = Vec2::new(area.width() / f64::from(width), area.height() / f64::from(height));
        // The smallest sheet whose pixels are still no larger than those shown.
        let fits = |sheet: &&Sheet| size.x / sheet.w.max(1) as f64 <= by.x.min(by.y) * 1.001;
        let sheet = self.sheets.iter().rev().find(fits).unwrap_or(whole);
        let to_sheet = Vec2::new(sheet.w as f64 / size.x, sheet.h as f64 / size.y);
        // Of a sheet with up to twice the pixels, four are taken for one.
        let several = by.x * to_sheet.x > 1.2 || by.y * to_sheet.y > 1.2;
        let drawing = Drawing { sheet, size, to_sheet, several, turns, steps: self.ready(steps), area, by, smooth: !several };
        if cancel() {
            return Err(Error::Cancelled);
        }
        let row = width as usize * 4;
        let mut pixels = vec![0u8; row * height as usize];
        let threads = if cfg!(target_arch = "wasm32") || (height as usize) < FEW_ROWS { 1 } else { THREADS };
        if threads == 1 {
            drawing.rows(0, row, &mut pixels, cancel);
        } else {
            let rows = (height as usize).div_ceil(threads);
            std::thread::scope(|scope| {
                for (n, rows_of) in pixels.chunks_mut(rows * row).enumerate() {
                    let drawing = &drawing;
                    scope.spawn(move || drawing.rows(n * rows, row, rows_of, cancel));
                }
            });
        }
        if cancel() {
            return Err(Error::Cancelled);
        }
        Ok(Part { width, height, area, pixels })
    }
}

enum Ready {
    Levels { black: f32, by: f32 },
    Invert,
    EvenPaper { paper: Arc<Field>, scale: Vec2 },
}

impl Ready {
    /// A pixel after the step; `at` is its place in the scan.
    fn on(&self, pixel: [f32; 3], at: Point) -> [f32; 3] {
        match self {
            Ready::Levels { black, by } => pixel.map(|v| ((v - black) * by).clamp(0.0, 255.0)),
            Ready::Invert => pixel.map(|v| 255.0 - v),
            Ready::EvenPaper { paper, scale } => {
                let on_paper = |v: f64, scale: f64, n: usize| (v * scale - 0.5).clamp(0.0, (n as f64 - 1.0).max(0.0));
                let level = paper.sample(on_paper(at.x, scale.x, paper.w), on_paper(at.y, scale.y, paper.h));
                [255.0 * (1.0 - page::darkness(1.0 - brightness(pixel) / 255.0, level)); 3]
            }
        }
    }
}

/// From a place as it is shown to its place before the page was straightened.
struct Turn {
    map: Map,
    pivot: Point,
    on_page: Vec2,
    by: f64,
}

impl Turn {
    fn new(size: Vec2, straighten: &Straighten, pivot: Point) -> Turn {
        let map = Map::of(size, straighten);
        let on_page = map.to_page(pivot).to_vec2();
        // How much larger the scan is there than the page.
        let step = (size.hypot() * 1e-4).max(1e-3);
        let moved = |d: Vec2| map.to_scan((on_page + d).to_point()) - map.to_scan((on_page - d).to_point());
        let area = (moved(Vec2::new(step, 0.0)).cross(moved(Vec2::new(0.0, step))) / (4.0 * step * step)).abs();
        let by = if area.is_finite() && area > 1e-9 { area.sqrt().recip() } else { 1.0 };
        Turn { map, pivot, on_page, by }
    }

    fn back(&self, p: Point) -> Point {
        self.map.to_scan((self.on_page + (p - self.pivot) * self.by).to_point())
    }
}

/// From a place on `page` to where the scan shows it once the page is straightened around `pivot`, a place of the scan. Both are
/// the same picture, at another size and place.
pub fn from_page(page: &Page, pivot: Point) -> Affine {
    let turn = Turn::new(page.scan_size(), &page.straighten(), pivot);
    Affine::translate(pivot.to_vec2()) * Affine::scale(turn.by.recip()) * Affine::translate(-page.from_scan(pivot).to_vec2())
}

/// How a page lies once `straighten` turned it around `pivot`. Letters on one page have pivots of their own, so the same picture of it
/// lies elsewhere and in another size behind each.
pub struct Lies(Turn);

impl Lies {
    /// For a scan of `size` pixels.
    pub fn new((width, height): (u32, u32), straighten: &Straighten, pivot: Point) -> Result<Lies, Error> {
        straighten.check()?;
        Ok(Lies(Turn::new(Vec2::new(f64::from(width), f64::from(height)), straighten, pivot)))
    }

    /// What holds the whole scan as it is shown.
    pub fn whole(&self, (width, height): (u32, u32)) -> Option<Rect> {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point::new(x * f64::from(width), y * f64::from(height)));
        let Turn { map, pivot, on_page, by } = &self.0;
        glyphcraft_geom::bounds(corners.map(|corner| *pivot + (map.to_page(corner).to_vec2() - *on_page) / *by)).filter(|whole| whole.is_finite())
    }

    /// Where `area`, shown as `other` has it, is as this one has it, and how much larger.
    pub fn of(&self, other: &Lies, area: Rect) -> (Rect, f64) {
        let (to, from) = (&self.0, &other.0);
        let by = from.by / to.by;
        let place = |p: Point| to.pivot + (from.on_page - to.on_page) / to.by + (p - from.pivot) * by;
        let (low, high) = (place(Point::new(area.x0, area.y0)), place(Point::new(area.x1, area.y1)));
        (Rect::new(low.x, low.y, high.x, high.y), by)
    }
}

struct Drawing<'a> {
    sheet: &'a Sheet,
    size: Vec2,
    to_sheet: Vec2,
    several: bool,
    smooth: bool,
    turns: Vec<Turn>,
    steps: Vec<Ready>,
    area: Rect,
    by: Vec2,
}

impl Drawing<'_> {
    fn rows(&self, first: usize, row: usize, pixels: &mut [u8], cancel: &(dyn Fn() -> bool + Sync)) {
        for (y, row) in pixels.chunks_exact_mut(row.max(4)).enumerate() {
            if y % 32 == 0 && cancel() {
                return;
            }
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                if let Some([r, g, b]) = self.pixel(x as f64 + 0.5, (first + y) as f64 + 0.5) {
                    pixel.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }

    /// `None` outside the scan.
    fn pixel(&self, x: f64, y: f64) -> Option<[u8; 3]> {
        let back = |x: f64, y: f64| {
            let shown = Point::new(self.area.x0 + x * self.by.x, self.area.y0 + y * self.by.y);
            self.turns.iter().fold(shown, |p, turn| turn.back(p))
        };
        let at = back(x, y);
        if !(at.x >= 0.0 && at.y >= 0.0 && at.x <= self.size.x && at.y <= self.size.y) {
            return None;
        }
        let of = |at: Point| self.sheet.sample(at.x * self.to_sheet.x - 0.5, at.y * self.to_sheet.y - 0.5, self.smooth);
        let found = if self.several {
            let mut sum = [0.0f32; 3];
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                sum.iter_mut().zip(of(back(x + dx, y + dy))).for_each(|(sum, v)| *sum += v / 4.0);
            }
            sum
        } else {
            of(at)
        };
        Some(self.steps.iter().fold(found, |pixel, step| step.on(pixel, at)).map(|v| v.round().clamp(0.0, 255.0) as u8))
    }
}

/// A line of a mask in pixels of a part, and the lines across that it crosses.
struct Edge {
    crossed: Range<usize>,
    top: Point,
    bottom: Point,
    /// 1 where it runs down, -1 where it runs up.
    way: i32,
}

impl Edge {
    /// Where it is at the height `y`.
    fn at(&self, y: f64) -> f64 {
        self.top.x + (self.bottom.x - self.top.x) * (y - self.top.y) / (self.bottom.y - self.top.y)
    }
}

/// A part of a scan as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub width: u32,
    pub height: u32,
    /// Where it lies in the scan.
    pub area: Rect,
    /// Red, green, blue and alpha, not premultiplied, rows from the top.
    pub pixels: Vec<u8>,
}

impl Part {
    /// Clears what lies outside `mask`: closed lines, in pixels of the scan. They cover what letters of that outline would fill.
    pub fn cut(&mut self, mask: &[Vec<Point>], cancel: &dyn Fn() -> bool) -> Result<(), Error> {
        let scale = Vec2::new(f64::from(self.width) / self.area.width(), f64::from(self.height) / self.area.height());
        let on = |p: &Point| Point::new((p.x - self.area.x0) * scale.x, (p.y - self.area.y0) * scale.y);
        let (lines, count) = (f64::from(LINES), f64::from(self.height) * f64::from(LINES));
        let line = |y: f64| (y * lines - 0.5).ceil().clamp(0.0, count) as usize;
        let mut edges: Vec<Edge> = Vec::new();
        for contour in mask {
            let next = contour.iter().cycle().skip(1);
            for (a, b) in contour.iter().zip(next).map(|(a, b)| (on(a), on(b))) {
                if a.y == b.y || !(a.is_finite() && b.is_finite()) {
                    continue;
                }
                let (top, bottom, way) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
                let crossed = line(top.y)..line(bottom.y);
                if !crossed.is_empty() {
                    edges.push(Edge { crossed, top, bottom, way });
                }
            }
        }
        if edges.iter().map(|edge| edge.crossed.len() as u64).sum::<u64>() > MAX_CROSSINGS {
            return Err(Error::BadSetting("the mask has too many lines to be drawn"));
        }
        edges.sort_by_key(|edge| edge.crossed.start);
        let mut ahead = edges.iter().peekable();
        // The edges that cross the line at hand, and where, with the direction.
        let (mut here, mut crossings): (Vec<&Edge>, Vec<(f64, i32)>) = (Vec::new(), Vec::new());
        let wide = self.width as usize;
        let mut cover = vec![0.0f32; wide];
        for (y, row) in self.pixels.chunks_exact_mut((wide * 4).max(4)).enumerate() {
            if y % 32 == 0 && cancel() {
                return Err(Error::Cancelled);
            }
            cover.fill(0.0);
            for n in (y * LINES as usize..).take(LINES as usize) {
                while let Some(edge) = ahead.next_if(|edge| edge.crossed.start <= n) {
                    here.push(edge);
                }
                here.retain(|edge| edge.crossed.end > n);
                crossings.clear();
                crossings.extend(here.iter().map(|edge| (edge.at((n as f64 + 0.5) / lines), edge.way)));
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                for (&(from, way), next) in crossings.iter().zip(crossings.iter().skip(1)) {
                    winding += way;
                    let (from, to) = (from.clamp(0.0, wide as f64), next.0.clamp(0.0, wide as f64));
                    if winding == 0 || to <= from {
                        continue;
                    }
                    for (x, cover) in cover.iter_mut().enumerate().take(to.ceil() as usize).skip(from.floor() as usize) {
                        *cover += (to.min(x as f64 + 1.0) - from.max(x as f64)).max(0.0) as f32 / LINES as f32;
                    }
                }
            }
            for (pixel, cover) in row.chunks_exact_mut(4).zip(&cover) {
                if let Some(alpha) = pixel.last_mut() {
                    *alpha = (f32::from(*alpha) * cover.clamp(0.0, 1.0)).round() as u8;
                }
            }
        }
        Ok(())
    }

    /// As ink on white paper, to be traced.
    pub fn ink(&self) -> Result<Picture, Error> {
        let dark = |pixel: &[u8]| {
            let &[r, g, b, a] = pixel else { return 0 };
            let ink = 1.0 - brightness([r, g, b].map(f32::from)) / 255.0;
            (ink * f32::from(a)).round().clamp(0.0, 255.0) as u8
        };
        Picture::new(self.width, self.height, self.pixels.chunks_exact(4).map(dark).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{Settings, page};

    /// Lines of short strokes on paper that darkens to the right, turned and seen from the side.
    fn photo() -> (u32, u32, Vec<u8>) {
        let (w, h) = (1600u32, 1200u32);
        let lies = Map::of(Vec2::new(1600.0, 1200.0), &Straighten { angle: 2.0, tilt: (0.12, 0.05), lean: 0.0, flat: 1.0 });
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let p = lies.to_page(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                let inked = p.y.rem_euclid(60.0) < 24.0 && p.x.rem_euclid(25.0) < 8.0 && p.x.abs() < 560.0 && p.y.abs() < 420.0;
                let paper = 235.0 - 90.0 * f64::from(x) / f64::from(w);
                let v = if inked { paper * 0.2 } else { paper } as u8;
                pixels.extend([v, v, v, 255]);
            }
        }
        (w, h, pixels)
    }

    #[test]
    fn a_part_is_what_trace_pages_reads_and_its_middle_stays() {
        let (w, h, pixels) = photo();
        let ink = pixels.chunks_exact(4).map(|p| 255 - p[0]).collect();
        let read = page(&Picture::new(w, h, ink).unwrap(), &Settings::default(), &|| false).unwrap();
        assert!(read.tilt.0.abs() > 0.02, "the photo is laid flat: {:?}", read.tilt);
        let scan = Scan::new(w, h, pixels).unwrap();
        for pivot in [Point::new(800.0, 600.0), Point::new(400.0, 350.0), Point::new(1150.0, 800.0)] {
            let area = Rect::from_center_size(pivot, (120.0, 120.0));
            let steps = [Step::Straighten(read.straighten()), Step::EvenPaper];
            let part = scan.part(&steps, pivot, area, (120, 120), &|| false).unwrap().ink().unwrap();
            // The page shows the same place at a size of its own.
            let (at, beside) = (read.from_scan(pivot), 20.0_f64);
            let (right, left) = (read.from_scan(pivot + Vec2::new(1.0, 0.0)), read.from_scan(pivot - Vec2::new(1.0, 0.0)));
            let (below, above) = (read.from_scan(pivot + Vec2::new(0.0, 1.0)), read.from_scan(pivot - Vec2::new(0.0, 1.0)));
            let by = ((right - left).cross(below - above) / 4.0).abs().sqrt();
            let mut apart = 0.0_f64;
            for dy in -beside as i32..=beside as i32 {
                for dx in -beside as i32..=beside as i32 {
                    let p = at + Vec2::new(f64::from(dx), f64::from(dy)) * by;
                    let there = crate::raster::cubic(&read.ink, p.x - 0.5, p.y - 0.5);
                    let here = crate::raster::cubic(&part, 59.5 + f64::from(dx), 59.5 + f64::from(dy));
                    apart += f64::from((there - here).abs());
                }
            }
            let apart = apart / (2.0 * beside + 1.0).powi(2);
            assert!(apart < 0.06, "at {pivot:?} the two differ by {apart}");
        }
    }

    #[test]
    fn a_mask_with_a_hole_leaves_the_ring() {
        let scan = Scan::new(40, 40, [10, 20, 30, 255].repeat(1600)).unwrap();
        let mut part = scan.part(&[], Point::ZERO, Rect::new(0.0, 0.0, 40.0, 40.0), (40, 40), &|| false).unwrap();
        let square = |from: f64, to: f64| vec![Point::new(from, from), Point::new(to, from), Point::new(to, to), Point::new(from, to)];
        let mut hole = square(15.0, 25.0);
        hole.reverse();
        part.cut(&[square(5.0, 35.5), hole], &|| false).unwrap();
        let alpha = |x: usize, y: usize| part.pixels[(y * 40 + x) * 4 + 3];
        assert_eq!([alpha(2, 20), alpha(10, 20), alpha(20, 20), alpha(30, 20), alpha(37, 20)], [0, 255, 0, 255, 0]);
        assert!((120..=136).contains(&alpha(35, 20)), "half of the pixel is covered: {}", alpha(35, 20));
    }
}
