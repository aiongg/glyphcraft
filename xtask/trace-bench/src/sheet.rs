//! The sheet: the picture pale, the outline over it with its nodes and handles.

use std::path::Path;

use glyphcraft_geom::{BezPath, PathEl, Point, Shape};
use glyphcraft_scan::Picture;
use glyphcraft_scan::outline::Scale;
use image::{Rgb, RgbImage};

use crate::draw::{cover, flatten, letter};

const TILE: u32 = 460;
const HEAD: u32 = 44;

fn paint(image: &mut RgbImage, polygons: &[Vec<Point>], color: [u8; 3]) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    for (cover, pixel) in cover(polygons, w, h).iter().zip(image.pixels_mut()) {
        let a = cover.clamp(0.0, 1.0);
        for (c, new) in pixel.0.iter_mut().zip(color) {
            *c = (f32::from(*c) * (1.0 - a) + f32::from(new) * a) as u8;
        }
    }
}

fn line(a: Point, b: Point, width: f64) -> Vec<Point> {
    let d = b - a;
    let n = if d.hypot() > 1e-9 { glyphcraft_geom::Vec2::new(-d.y, d.x) / d.hypot() * (width / 2.0) } else { glyphcraft_geom::Vec2::ZERO };
    vec![a + n, b + n, b - n, a - n]
}

fn square(p: Point, r: f64) -> Vec<Point> {
    vec![p + (-r, -r), p + (r, -r), p + (r, r), p + (-r, r)]
}

fn text(image: &mut RgbImage, font: &Path, s: &str, at: Point, size: f64) -> Result<(), String> {
    let mut x = at.x;
    for c in s.chars() {
        if c == ' ' {
            x += size * 0.4;
            continue;
        }
        let paths = letter(font, c, size)?;
        let right = paths.iter().map(|p| p.bounding_box().x1).fold(0.0, f64::max);
        let mut polygons = flatten(&paths, 0.1);
        for p in polygons.iter_mut().flatten() {
            *p = Point::new(p.x + x, at.y - p.y);
        }
        paint(image, &polygons, [20, 20, 20]);
        x += right + size * 0.18;
    }
    Ok(())
}

/// `picture` as `scale` places it, `paths` in units over it. The view is set by `truth`, or by
/// the picture when there is none.
pub fn tile(
    font: &Path,
    title: &str,
    numbers: &str,
    picture: &Picture,
    scale: &Scale,
    paths: &[BezPath],
    truth: &[BezPath],
) -> Result<RgbImage, String> {
    let px = scale.type_px / scale.type_units;
    let mut view = truth.iter().map(Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap_or_else(|| {
        let p0 = Point::new(-scale.origin.x / px, -scale.origin.y / px);
        glyphcraft_geom::Rect::from_points(p0, p0 + (f64::from(picture.width()) / px, f64::from(picture.height()) / px))
    });
    view = view.inflate(50.0, 50.0);
    let zoom = f64::from(TILE - 8) / view.width().max(view.height());
    let place = |p: Point| Point::new((p.x - view.x0) * zoom + 4.0, f64::from(HEAD) + (view.y1 - p.y) * zoom + 4.0);
    let mut out = RgbImage::from_pixel(TILE, TILE + HEAD, Rgb([255, 255, 255]));
    for y in HEAD..TILE + HEAD {
        for x in 0..TILE {
            let u = (f64::from(x) - 4.0) / zoom + view.x0;
            let v = view.y1 - (f64::from(y - HEAD) - 4.0) / zoom;
            let (i, j) = (u * px + scale.origin.x, f64::from(picture.height()) - (v * px + scale.origin.y));
            if i >= 0.0 && j >= 0.0 && i < f64::from(picture.width()) && j < f64::from(picture.height()) {
                let ink = picture.ink().get(j as usize * picture.width() as usize + i as usize).copied().unwrap_or(0);
                let g = 255 - (u16::from(ink) * 2 / 5) as u8;
                out.put_pixel(x, y, Rgb([g, g, g]));
            }
        }
    }
    let mut strokes = Vec::new();
    for c in flatten(paths, 0.3 / zoom) {
        for (a, b) in c.iter().zip(c.iter().cycle().skip(1)) {
            strokes.push(line(place(*a), place(*b), 1.4));
        }
    }
    let (mut handles, mut dots, mut nodes) = (Vec::new(), Vec::new(), Vec::new());
    for path in paths {
        let mut last = Point::ZERO;
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => last = p,
                PathEl::LineTo(p) => {
                    nodes.push(square(place(p), 3.0));
                    last = p;
                }
                PathEl::QuadTo(c, p) => {
                    handles.push(line(place(last), place(c), 0.8));
                    handles.push(line(place(p), place(c), 0.8));
                    dots.push(square(place(c), 1.6));
                    nodes.push(square(place(p), 3.0));
                    last = p;
                }
                PathEl::CurveTo(a, b, p) => {
                    handles.push(line(place(last), place(a), 0.8));
                    handles.push(line(place(p), place(b), 0.8));
                    dots.push(square(place(a), 1.6));
                    dots.push(square(place(b), 1.6));
                    nodes.push(square(place(p), 3.0));
                    last = p;
                }
                PathEl::ClosePath => {}
            }
        }
    }
    // One at a time: shapes that overlap would cancel out.
    for (shapes, color) in [(handles, [150, 150, 210]), (strokes, [0, 0, 0]), (dots, [90, 90, 190]), (nodes, [200, 30, 30])] {
        let (w, h) = (out.width() as usize, out.height() as usize);
        let mut all = vec![0.0f32; w * h];
        for s in shapes {
            let bounds = s.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.x), b.1.min(p.y), b.2.max(p.x), b.3.max(p.y)));
            let (x0, y0) = (bounds.0.floor().max(0.0) as usize, bounds.1.floor().max(0.0) as usize);
            let (bw, bh) = ((bounds.2.ceil() as usize).saturating_sub(x0) + 1, (bounds.3.ceil() as usize).saturating_sub(y0) + 1);
            let local: Vec<Point> = s.iter().map(|p| Point::new(p.x - x0 as f64, p.y - y0 as f64)).collect();
            for (i, c) in cover(&[local], bw, bh).iter().enumerate() {
                let (x, y) = (x0 + i % bw, y0 + i / bw);
                if x < w && y < h {
                    all[y * w + x] = all[y * w + x].max(*c);
                }
            }
        }
        for (a, pixel) in all.iter().zip(out.pixels_mut()) {
            let a = a.clamp(0.0, 1.0);
            for (c, new) in pixel.0.iter_mut().zip(color) {
                *c = (f32::from(*c) * (1.0 - a) + new as f32 * a) as u8;
            }
        }
    }
    text(&mut out, font, title, Point::new(8.0, 17.0), 11.0)?;
    text(&mut out, font, numbers, Point::new(8.0, 35.0), 9.0)?;
    Ok(out)
}

fn joined(parts: &[RgbImage], across: bool) -> RgbImage {
    let w = if across { parts.iter().map(|p| p.width() + 6).sum() } else { parts.iter().map(RgbImage::width).max().unwrap_or(1) };
    let h = if across { parts.iter().map(RgbImage::height).max().unwrap_or(1) } else { parts.iter().map(|p| p.height() + 6).sum() };
    let mut out = RgbImage::from_pixel(w.max(1), h.max(1), Rgb([120, 120, 120]));
    let mut at = 0;
    for p in parts {
        let (x, y) = if across { (at, 0) } else { (0, at) };
        image::imageops::replace(&mut out, p, i64::from(x), i64::from(y));
        at += 6 + if across { p.width() } else { p.height() };
    }
    out
}

pub fn beside(parts: &[RgbImage]) -> RgbImage {
    joined(parts, true)
}

pub fn below(parts: &[RgbImage]) -> RgbImage {
    joined(parts, false)
}
