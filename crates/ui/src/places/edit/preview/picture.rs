//! The picture of a page: its letters as pixels, turned, inverted and blurred.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, ColorImage};
use glyphcraft_engine::cmd::preview::{blur_pixels, blur_radius, turn_pixels};
use glyphcraft_engine::cmd::preview_line::line_picture;
use glyphcraft_engine::color_drawing::{ColorArt, PlacedColor};
use glyphcraft_geom::{Affine, BezPath};
use glyphcraft_render::Style;

use super::super::lay::{Laid, Letter, Line};
use super::fit::Fit;
use super::page::UNIT;
use crate::places::shared::store::WeightKey;
use crate::places::tokens::drawn_picture;

/// The least room of the box of a letter without a picture, in ems.
const NO_PICTURE: f64 = 0.3;

/// How the page is shown.
pub struct Sheet<'a> {
    pub laid: &'a Laid,
    /// The hinted letters, while it shows pixels.
    pub fit: Option<&'a Fit>,
    /// The size of the picture in pixels.
    pub size: [u32; 2],
    /// Pixels per em, the first row of pixels of the page that shows, and the room at the edges.
    pub em: f64,
    pub from: f64,
    pub edge: f64,
    pub ink: Color32,
    pub paper: Color32,
    pub turned: bool,
    /// How far it is blurred, in pixels.
    pub blur: f64,
}

/// What a picture is made of, in font units from its upper left corner, y up.
#[derive(Default)]
struct Parts {
    ink: BezPath,
    colors: Vec<PlacedColor>,
}

impl Sheet<'_> {
    /// Draws the page; `color` gives the drawing of a letter that has colors, at the weight of its line. `None` where there
    /// is no room for a picture.
    pub fn draw(&self, mut color: impl FnMut(&Line, &Letter) -> Option<ColorArt>) -> Option<ColorImage> {
        let [width, height] = self.size;
        let units = self.laid.lines.first().map_or(1000.0, |line| line.view.em());
        let scale = self.em / units;
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let mut parts = Parts::default();
        // The letters with colors, by the weight of their line and their name.
        let mut known: HashMap<WeightKey, HashMap<Arc<str>, Option<Arc<ColorArt>>>> = HashMap::new();
        let top = self.laid.lines.first().map_or(0.0, |line| line.top);
        // From the points a page is laid out at to pixels.
        let zoom = self.em / f64::from(UNIT);
        for line in &self.laid.lines {
            let y = |at: f64| self.edge - self.from + (at - top) * zoom;
            let high = (line.bottom - line.top) * zoom;
            // A letter may reach out of its line by as much as the line is high.
            if y(line.bottom) + high < 0.0 || y(line.top) - high > f64::from(height) {
                continue;
            }
            let left = if line.to_left { f64::from(width) - self.edge - line.width * scale } else { self.edge };
            let base = y(line.base).round();
            let fit = self.fit.map(|fit| (fit, line.view.key()));
            let known = known.entry(line.view.key()).or_default();
            for letter in &line.letters {
                let mut at = (left + letter.x * scale, base - letter.y * scale);
                if self.fit.is_some() {
                    at = (at.0.round(), at.1.round());
                }
                let at = (at.0 / scale, -at.1 / scale);
                if letter.missing.is_some() {
                    parts.ink.extend(Affine::translate(at) * lacking(letter.drawn.width, units));
                    continue;
                }
                let art = known.entry(Arc::clone(&letter.name)).or_insert_with(|| color(line, letter).map(Arc::new));
                if let Some(art) = art {
                    parts.colors.push(PlacedColor { at: [at.0, at.1], art: Arc::clone(art) });
                    continue;
                }
                if letter.drawn.lacks.is_some() {
                    parts.ink.extend(Affine::translate(at) * lacking(letter.drawn.width.max(units * NO_PICTURE), units));
                    continue;
                }
                let fitted = fit.as_ref().and_then(|(fit, weight)| fit.letter(weight, &letter.name, self.em.round().clamp(1.0, 400.0) as u16));
                match fitted {
                    Some(path) => parts.ink.extend(Affine::translate(at) * Affine::scale(1.0 / scale) * path),
                    None => parts.ink.extend(Affine::translate(at) * &letter.drawn.outline),
                }
            }
        }
        let style = Style { ink: self.ink.to_srgba_unmultiplied(), background: self.paper.to_srgba_unmultiplied(), anti_alias: true };
        let image = line_picture(&parts.ink, &parts.colors, Affine::scale_non_uniform(scale, -scale), width, height, &style).ok()?;
        let mut pixels = image.pixels;
        if self.turned {
            pixels = turn_pixels(&pixels);
        }
        let (width, height) = (width as usize, height as usize);
        if self.blur > 0.0 {
            blur_pixels(&mut pixels, width, height, blur_radius(self.blur));
        }
        Some(drawn_picture([width, height], &pixels))
    }
}

/// An empty box for a character the font lacks, or a letter without a picture at the weight.
fn lacking(width: f64, em: f64) -> BezPath {
    let (side, line) = (em * 0.06, em * 0.03);
    let mut out = BezPath::new();
    let mut frame = |x0: f64, y0: f64, x1: f64, y1: f64, inner: bool| {
        let mut corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        if inner {
            corners.reverse();
        }
        let [a, b, c, d] = corners;
        out.move_to(a);
        out.line_to(b);
        out.line_to(c);
        out.line_to(d);
        out.close_path();
    };
    frame(side, 0.0, width - side, em * 0.7, false);
    frame(side + line, line, width - side - line, em * 0.7 - line, true);
    out
}
