//! SVG pictures of glyph artwork: the [`Item`]s of [`super::artwork::collect`] written as an SVG
//! document. Rows: `glyph.exportArtwork`, `filter.glyphAsImage`, `color.fullColor.imageOnlyEffects`.
//!
//! Everything is drawn in font units inside one group that turns y up, so clip paths, gradients,
//! filters and patterns all work in font units:
//!
//! | Piece | SVG |
//! |---|---|
//! | one-colour fill | a path with `fill` (and `fill-opacity`), inside a `clip-path` group per further outline |
//! | linear gradient | a `linearGradient` in user space |
//! | radial gradient | a `radialGradient` in user space: the start circle is the focal circle (`fx`, `fy`, `fr`), the end circle `cx`, `cy`, `r` |
//! | sweep gradient, and a radial gradient whose start circle does not lie inside its end circle | a PNG of the gradient at the export's pixels per em, clipped by the outlines |
//! | shadow | a filter on the outlines: their alpha moved by the offset, blurred, filled with the shadow colour |
//! | inner shadow | a filter on the path: the outside of the path moved by the offset, blurred, kept inside the path |
//! | pattern image | a `pattern` tile holding the image as a PNG, from the glyph origin, one image pixel per `unit` |
//!
//! Gradient stops are cut to offsets 0 to 1 (the colours at 0 and 1 interpolated), because the
//! renderer wraps or clamps the gradient position into that range before reading the stops.

use std::fmt::Write as _;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape as _};
use glyphcraft_imagery::Rgba8;
use glyphcraft_model::Extend;

use super::artwork::{self, Drawable, Effect, Item, Leaf, Pattern, Stops};
use crate::{MAX_SIDE, RenderError, closed_contours};

/// Most bytes of PNG images embedded in one picture.
pub const MAX_EMBEDDED_BYTES: usize = 256 << 20;

/// `items` as elements to place inside another SVG picture: font units with y up, in one group that declares the
/// `xlink` namespace, with their definitions. Every id starts with `ids`, so fragments with different prefixes share a
/// document. Gradients SVG cannot hold are images at `scale` pixels per unit over their part of `frame`.
pub fn fragment(items: &[Item], frame: Rect, scale: f64, ids: &str) -> Result<String, RenderError> {
    let w = written(items, frame, scale, ids)?;
    let defs = if w.defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", w.defs) };
    Ok(format!(r#"<g xmlns:xlink="http://www.w3.org/1999/xlink">{defs}{}</g>"#, w.body))
}

/// The SVG document of `items` (font units, bottom first) over `frame`, one user unit per font
/// unit. Gradients SVG cannot hold are drawn as images at `scale` pixels per unit.
pub fn svg(items: &[Item], frame: Rect, scale: f64) -> Result<String, RenderError> {
    let w = written(items, frame, scale, "")?;
    let (x0, y0, x1, y1) = (frame.x0, frame.y0, frame.x1, frame.y1);
    let width = if (x1 - x0).is_finite() && x1 - x0 >= 0.001 { x1 - x0 } else { 1.0 };
    let height = if (y1 - y0).is_finite() && y1 - y0 >= 0.001 { y1 - y0 } else { 1.0 };
    let (ws, hs) = (num(width), num(height));
    let mut out = String::with_capacity(w.defs.len() + w.body.len() + 256);
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{ws}" height="{hs}" viewBox="{} {} {ws} {hs}">"#,
        num(x0),
        num(-y1)
    );
    if !w.defs.is_empty() {
        let _ = write!(out, "<defs>{}</defs>", w.defs);
    }
    if !w.body.is_empty() {
        let _ = write!(out, r#"<g transform="scale(1 -1)">{}</g>"#, w.body);
    }
    out.push_str("</svg>");
    Ok(out)
}

/// The definitions and elements of `items`.
fn written(items: &[Item], frame: Rect, scale: f64, ids: &str) -> Result<Writer, RenderError> {
    if !(scale.is_finite() && scale > 0.0) {
        return Err(RenderError::BadNumber("the pixels per unit"));
    }
    let mut w = Writer { frame, scale, ids: ids.to_string(), ..Writer::default() };
    for item in items {
        match item {
            Item::Fill(d) => w.fill(d)?,
            Item::Shadow { outlines, effect } => w.shadow(item, outlines, effect),
            Item::InnerShadow { outline, effect } => w.inner_shadow(outline, effect),
            Item::Pattern { outline, pattern } => w.pattern(outline, pattern)?,
        }
    }
    Ok(w)
}

#[derive(Default)]
struct Writer {
    /// What every id starts with.
    ids: String,
    frame: Rect,
    scale: f64,
    defs: String,
    body: String,
    next_id: usize,
    /// Pattern images written so far: the image, its unit's bits, the pattern's id.
    tiles: Vec<(Arc<Rgba8>, u64, String)>,
    embedded: usize,
}

/// How a fill is painted.
enum Fill {
    /// SVG fill attributes.
    Attrs(String),
    /// An image of the leaf, clipped by the outline.
    Image,
    Nothing,
}

impl Writer {
    fn id(&mut self, prefix: char) -> String {
        self.next_id += 1;
        format!("{}{prefix}{}", self.ids, self.next_id)
    }

    fn data_uri(&mut self, png: &[u8]) -> Result<String, RenderError> {
        self.embedded = self.embedded.saturating_add(png.len());
        if self.embedded > MAX_EMBEDDED_BYTES {
            return Err(RenderError::Model(format!(
                "the SVG would hold more than {} MB of images; choose fewer pixels per em",
                MAX_EMBEDDED_BYTES >> 20
            )));
        }
        Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
    }

    /// Opens a group clipped by `outline`.
    fn open_clip(&mut self, outline: &BezPath) {
        let id = self.id('c');
        let _ = write!(self.defs, r#"<clipPath id="{id}" clipPathUnits="userSpaceOnUse"><path d="{}"/></clipPath>"#, path_data(outline));
        let _ = write!(self.body, r#"<g clip-path="url(#{id})">"#);
    }

    fn fill(&mut self, d: &Drawable) -> Result<(), RenderError> {
        let Some((last, outer)) = d.clips.split_last() else { return Ok(()) };
        let shape = path_data(last);
        if shape.is_empty() {
            return Ok(());
        }
        let paint = self.paint(&d.leaf);
        if matches!(paint, Fill::Nothing) {
            return Ok(());
        }
        for clip in outer {
            self.open_clip(clip);
        }
        let mut open = outer.len();
        match paint {
            Fill::Attrs(attrs) => {
                let _ = write!(self.body, r#"<path d="{shape}"{attrs}/>"#);
            }
            Fill::Image => {
                self.open_clip(last);
                open += 1;
                let area = d.clips.iter().map(|c| c.bounding_box()).fold(self.frame, |a, b| a.intersect(b));
                self.leaf_image(&d.leaf, area)?;
            }
            Fill::Nothing => {}
        }
        for _ in 0..open {
            self.body.push_str("</g>");
        }
        Ok(())
    }

    fn paint(&mut self, leaf: &Leaf) -> Fill {
        if let Some([r, g, b, a]) = leaf.solid() {
            if a.is_nan() || a <= 0.0 {
                return Fill::Nothing;
            }
            return Fill::Attrs(format!(r#" fill="{}"{}"#, hex([r, g, b]), opacity(" fill-opacity", a)));
        }
        let (inner, transform) = match leaf {
            Leaf::Moved { to_leaf, leaf } => match invert(*to_leaf) {
                Some(back) => (leaf.as_ref(), Some(back)),
                None => return Fill::Image,
            },
            other => (other, None),
        };
        match self.gradient(inner, transform) {
            Some(id) => Fill::Attrs(format!(r#" fill="url(#{id})""#)),
            None => Fill::Image,
        }
    }

    /// A gradient definition for `leaf` (its units mapped to the drawn glyph's by `transform`);
    /// `None` when SVG cannot draw it as the renderer does.
    fn gradient(&mut self, leaf: &Leaf, transform: Option<Affine>) -> Option<String> {
        let (open, stops) = match leaf {
            Leaf::Linear { p0, v, stops } => {
                let vv = v.0 * v.0 + v.1 * v.1;
                if !(vv.is_finite() && vv > 1e-18 && p0.x.is_finite() && p0.y.is_finite()) {
                    return None;
                }
                let p1 = Point::new(p0.x + v.0 / vv, p0.y + v.1 / vv);
                if !(p1.x.is_finite() && p1.y.is_finite()) {
                    return None;
                }
                (format!(r#"<linearGradient x1="{}" y1="{}" x2="{}" y2="{}""#, num(p0.x), num(p0.y), num(p1.x), num(p1.y)), stops)
            }
            Leaf::Radial { c0, r0, c1, r1, stops } => {
                let all = [c0.x, c0.y, *r0, c1.x, c1.y, *r1];
                // Only nested circles: renderers differ on the others (SVG 1.1 moves the focal
                // point inside the end circle, SVG 2 draws a cone).
                let nested = c0.distance(*c1) + r0 <= *r1;
                if !all.iter().all(|v| v.is_finite()) || *r0 < 0.0 || *r1 <= 0.0 || !nested {
                    return None;
                }
                let mut open = format!(r#"<radialGradient cx="{}" cy="{}" r="{}""#, num(c1.x), num(c1.y), num(*r1));
                if c0 != c1 {
                    let _ = write!(open, r#" fx="{}" fy="{}""#, num(c0.x), num(c0.y));
                }
                if *r0 > 0.0 {
                    let _ = write!(open, r#" fr="{}""#, num(*r0));
                }
                (open, stops)
            }
            Leaf::Solid(_) | Leaf::Sweep { .. } | Leaf::Moved { .. } => return None,
        };
        let svg_stops = unit_stops(stops)?;
        let id = self.id('g');
        let element = if open.starts_with("<linear") { "linearGradient" } else { "radialGradient" };
        let spread = match stops.extend {
            Extend::Pad => "",
            Extend::Repeat => r#" spreadMethod="repeat""#,
            Extend::Reflect => r#" spreadMethod="reflect""#,
        };
        let _ = write!(self.defs, r#"{open} id="{id}" gradientUnits="userSpaceOnUse"{spread}"#);
        if let Some(t) = transform {
            let _ = write!(self.defs, r#" gradientTransform="{}""#, matrix(t));
        }
        self.defs.push('>');
        for (offset, [r, g, b, a]) in svg_stops {
            let _ = write!(self.defs, r#"<stop offset="{}" stop-color="{}"{}/>"#, num(offset), hex([r, g, b]), opacity(" stop-opacity", a));
        }
        let _ = write!(self.defs, "</{element}>");
        Some(id)
    }

    /// `leaf` drawn as an image over `area` (font units) at the export's pixels per unit.
    fn leaf_image(&mut self, leaf: &Leaf, area: Rect) -> Result<(), RenderError> {
        if !(area.width() > 0.0 && area.height() > 0.0) {
            return Ok(());
        }
        let (w, h) = ((area.width() * self.scale).ceil(), (area.height() * self.scale).ceil());
        let side = f64::from(MAX_SIDE);
        if !(w.is_finite() && h.is_finite()) || w > side || h > side {
            return Err(RenderError::Model(format!("a gradient would be larger than {side} pixels on a side; choose fewer pixels per em")));
        }
        let (w, h) = ((w as u32).max(1), (h as u32).max(1));
        let to_pixels = Affine::translate((-area.x0 * self.scale, area.y1 * self.scale)) * Affine::scale_non_uniform(self.scale, -self.scale);
        let png = artwork::leaf_image(leaf, to_pixels, w, h)?.png()?;
        let uri = self.data_uri(&png)?;
        let _ = write!(
            self.body,
            r#"<image width="{}" height="{}" preserveAspectRatio="none" transform="matrix(1 0 0 -1 {} {})" xlink:href="{uri}"/>"#,
            num(f64::from(w) / self.scale),
            num(f64::from(h) / self.scale),
            num(area.x0),
            num(area.y1)
        );
        Ok(())
    }

    fn shadow(&mut self, item: &Item, outlines: &[BezPath], e: &Effect) {
        let shapes: Vec<String> = outlines.iter().map(path_data).filter(|d| !d.is_empty()).collect();
        let Some(region) = item.bounds() else { return };
        if shapes.is_empty() || !visible(e) {
            return;
        }
        let id = self.id('f');
        self.filter_open(&id, region.inflate(1.0, 1.0));
        let sigma = e.blur.max(0.0) / 2.0;
        let source = if sigma > 0.0 {
            let _ = write!(self.defs, r#"<feGaussianBlur in="SourceAlpha" stdDeviation="{}"/>"#, num(sigma));
            ""
        } else {
            r#" in="SourceAlpha""#
        };
        let _ = write!(self.defs, r#"<feOffset{source} dx="{}" dy="{}" result="moved"/>"#, num(e.offset.0), num(e.offset.1));
        self.flood_into(e, "moved");
        self.defs.push_str("</filter>");
        let _ = write!(self.body, r#"<g filter="url(#{id})">"#);
        for d in shapes {
            let _ = write!(self.body, r#"<path d="{d}"/>"#);
        }
        self.body.push_str("</g>");
    }

    fn inner_shadow(&mut self, outline: &BezPath, e: &Effect) {
        let shape = path_data(outline);
        if shape.is_empty() || !visible(e) {
            return;
        }
        let sigma = e.blur.max(0.0) / 2.0;
        // The outside is clear beyond the filter region, so the region reaches past the path by
        // the offset and the blur's reach: no clear edge can then move or blur into the path.
        let (rx, ry) = (sigma * 3.0 + e.offset.0.abs() + 1.0, sigma * 3.0 + e.offset.1.abs() + 1.0);
        let id = self.id('f');
        self.filter_open(&id, outline.bounding_box().inflate(rx, ry));
        let _ = write!(
            self.defs,
            r##"<feFlood flood-color="#000000" result="all"/><feComposite in="all" in2="SourceAlpha" operator="out"/><feOffset dx="{}" dy="{}"/>"##,
            num(e.offset.0),
            num(e.offset.1)
        );
        if sigma > 0.0 {
            let _ = write!(self.defs, r#"<feGaussianBlur stdDeviation="{}"/>"#, num(sigma));
        }
        self.defs.push_str(r#"<feComposite in2="SourceAlpha" operator="in" result="shade"/>"#);
        self.flood_into(e, "shade");
        self.defs.push_str("</filter>");
        let _ = write!(self.body, r#"<path d="{shape}" filter="url(#{id})"/>"#);
    }

    fn filter_open(&mut self, id: &str, region: Rect) {
        let _ = write!(
            self.defs,
            r#"<filter id="{id}" filterUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}" color-interpolation-filters="sRGB">"#,
            num(region.x0),
            num(region.y0),
            num(region.width()),
            num(region.height())
        );
    }

    /// The effect's colour within the alpha of the filter result `alpha`.
    fn flood_into(&mut self, e: &Effect, alpha: &str) {
        let [r, g, b, a] = e.color;
        let _ = write!(
            self.defs,
            r#"<feFlood flood-color="{}"{}/><feComposite in2="{alpha}" operator="in"/>"#,
            hex([r, g, b]),
            opacity(" flood-opacity", a)
        );
    }

    fn pattern(&mut self, outline: &BezPath, p: &Pattern) -> Result<(), RenderError> {
        let shape = path_data(outline);
        let image = &p.image;
        let (tw, th) = (f64::from(image.width) * p.unit, f64::from(image.height) * p.unit);
        if shape.is_empty() || !(tw.is_finite() && th.is_finite() && tw > 0.0 && th > 0.0) {
            return Ok(());
        }
        let known = self.tiles.iter().find(|(i, u, _)| Arc::ptr_eq(i, image) && *u == p.unit.to_bits()).map(|(_, _, id)| id.clone());
        let id = match known {
            Some(id) => id,
            None => {
                let png = glyphcraft_imagery::to_png(image).map_err(|e| RenderError::Model(e.to_string()))?;
                let uri = self.data_uri(&png)?;
                let id = self.id('t');
                let (ws, hs) = (num(tw), num(th));
                // The image's bottom row sits on the baseline.
                let _ = write!(
                    self.defs,
                    r#"<pattern id="{id}" patternUnits="userSpaceOnUse" x="0" y="0" width="{ws}" height="{hs}"><image width="{ws}" height="{hs}" preserveAspectRatio="none" image-rendering="optimizeSpeed" style="image-rendering:pixelated" transform="matrix(1 0 0 -1 0 {hs})" xlink:href="{uri}"/></pattern>"#
                );
                self.tiles.push((image.clone(), p.unit.to_bits(), id.clone()));
                id
            }
        };
        let _ = write!(self.body, r#"<path d="{shape}" fill="url(#{id})"/>"#);
        Ok(())
    }
}

/// Whether an effect paints anything.
fn visible(e: &Effect) -> bool {
    e.color[3] > 0.0 && e.blur.is_finite() && e.offset.0.is_finite() && e.offset.1.is_finite()
}

/// `stops` cut to offsets 0 to 1, with the colours at 0 and 1 interpolated; `None` without stops.
fn unit_stops(stops: &Stops) -> Option<Vec<(f64, [f32; 4])>> {
    if stops.at.is_empty() {
        return None;
    }
    let mut out: Vec<(f64, [f32; 4])> = stops.at.iter().filter(|(o, _)| (0.0..=1.0).contains(o)).copied().collect();
    if out.first().is_none_or(|(o, _)| *o > 0.0) {
        out.insert(0, (0.0, artwork::color_at(stops, 0.0)));
    }
    if out.last().is_none_or(|(o, _)| *o < 1.0) {
        out.push((1.0, artwork::color_at(stops, 1.0)));
    }
    Some(out)
}

fn invert(a: Affine) -> Option<Affine> {
    (a.as_coeffs().iter().all(|v| v.is_finite()) && a.determinant().abs() > 1e-12).then(|| a.inverse())
}

fn matrix(a: Affine) -> String {
    let c = a.as_coeffs();
    format!("matrix({} {} {} {} {} {})", num(c[0]), num(c[1]), num(c[2]), num(c[3]), num(c[4]), num(c[5]))
}

fn hex([r, g, b]: [f32; 3]) -> String {
    let byte = |c: f32| if c.is_finite() { (c.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

/// ` name="a"` when `a` is below one, else nothing.
fn opacity(name: &str, a: f32) -> String {
    if a < 1.0 { format!(r#"{name}="{}""#, num(f64::from(a.max(0.0)))) } else { String::new() }
}

/// `v` rounded to three decimals, in its shortest form, with no negative zero.
fn num(v: f64) -> String {
    let r = if v.is_finite() { (v * 1000.0).round() / 1000.0 } else { 0.0 };
    if r == 0.0 || !r.is_finite() { "0".to_string() } else { format!("{r}") }
}

/// SVG path data of `path`'s closed contours in font units (y up): absolute commands.
fn path_data(path: &BezPath) -> String {
    let mut d = String::new();
    let pt = |d: &mut String, p: Point| {
        d.push_str(&num(p.x));
        d.push(' ');
        d.push_str(&num(p.y));
    };
    for el in closed_contours(path).elements() {
        match *el {
            PathEl::MoveTo(p) => {
                d.push('M');
                pt(&mut d, p);
            }
            PathEl::LineTo(p) => {
                d.push('L');
                pt(&mut d, p);
            }
            PathEl::QuadTo(c, p) => {
                d.push('Q');
                pt(&mut d, c);
                d.push(' ');
                pt(&mut d, p);
            }
            PathEl::CurveTo(c1, c2, p) => {
                d.push('C');
                pt(&mut d, c1);
                d.push(' ');
                pt(&mut d, c2);
                d.push(' ');
                pt(&mut d, p);
            }
            PathEl::ClosePath => d.push('Z'),
        }
    }
    d
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((x0, y0));
        p.line_to((x1, y0));
        p.line_to((x1, y1));
        p.line_to((x0, y1));
        p.close_path();
        p
    }

    fn frame() -> Rect {
        Rect::new(0.0, -200.0, 600.0, 800.0)
    }

    #[test]
    fn fills_gradients_and_effects_become_svg() {
        let stops = Stops { at: vec![(-0.5, [1.0, 0.0, 0.0, 1.0]), (0.5, [0.0, 0.0, 1.0, 0.5])], extend: Extend::Pad };
        let items = vec![
            Item::Shadow {
                outlines: vec![square(0.0, 0.0, 100.0, 100.0)],
                effect: Effect { blur: 10.0, offset: (20.0, -20.0), color: [0.0, 0.0, 0.0, 1.0] },
            },
            Item::Fill(Drawable { clips: vec![square(0.0, 0.0, 100.0, 100.0)], leaf: Leaf::Solid([1.0, 0.0, 0.0, 1.0]) }),
            Item::Fill(Drawable {
                clips: vec![square(0.0, 0.0, 300.0, 300.0), square(200.0, 0.0, 400.0, 100.0)],
                leaf: Leaf::Linear { p0: Point::new(200.0, 0.0), v: (0.01, 0.0), stops: stops.clone() },
            }),
            Item::Fill(Drawable {
                clips: vec![square(0.0, 0.0, 100.0, 100.0)],
                leaf: Leaf::Sweep { center: Point::new(50.0, 50.0), start: 0.0, end: 360.0, stops },
            }),
            Item::InnerShadow {
                outline: square(0.0, 0.0, 100.0, 100.0),
                effect: Effect { blur: 0.0, offset: (5.0, -5.0), color: [0.0, 0.0, 1.0, 1.0] },
            },
        ];
        let svg = svg(&items, frame(), 0.25).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains(r#"viewBox="0 -800 600 1000""#), "{svg}");
        assert!(svg.contains(r##"<path d="M0 0L100 0L100 100L0 100Z" fill="#ff0000"/>"##), "{svg}");
        // The linear gradient runs from x 200 to 300; the stop at -0.5 is cut to the colour at 0.
        assert!(svg.contains(r#"<linearGradient x1="200" y1="0" x2="300" y2="0""#), "{svg}");
        assert!(svg.contains(r##"<stop offset="0" stop-color="#800080" stop-opacity="0.75"/>"##), "{svg}");
        assert!(svg.contains(r##"<stop offset="1" stop-color="#0000ff" stop-opacity="0.5"/>"##), "{svg}");
        assert!(svg.contains(r#"clip-path="url(#"#), "the second outline clips the gradient");
        // The sweep gradient is an embedded image; the shadows are filters.
        assert_eq!(svg.matches("data:image/png;base64,").count(), 1, "{svg}");
        assert!(svg.contains(r#"<feGaussianBlur in="SourceAlpha" stdDeviation="5"/><feOffset dx="20" dy="-20""#), "{svg}");
        assert!(svg.contains(r#"operator="out"/><feOffset dx="5" dy="-5"/>"#), "{svg}");
        assert_eq!(svg.matches("<filter ").count(), 2);
    }

    #[test]
    fn a_repeating_gradient_keeps_its_last_colour_up_to_the_end() {
        let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
        let stops = Stops { at: vec![(0.0, red), (0.8, blue)], extend: Extend::Repeat };
        assert_eq!(unit_stops(&stops), Some(vec![(0.0, red), (0.8, blue), (1.0, blue)]));
    }

    #[test]
    fn a_pattern_image_is_one_tile_shared_by_its_paths() {
        let image = Arc::new(Rgba8 { width: 2, height: 1, pixels: vec![255, 0, 0, 255, 0, 255, 0, 255] });
        let p = Pattern { image, unit: 10.0, serial: 0 };
        let items = vec![
            Item::Pattern { outline: square(0.0, 0.0, 50.0, 50.0), pattern: p.clone() },
            Item::Pattern { outline: square(100.0, 0.0, 150.0, 50.0), pattern: p },
        ];
        let svg = svg(&items, frame(), 1.0).unwrap();
        assert_eq!(svg.matches("<pattern ").count(), 1, "{svg}");
        assert_eq!(svg.matches(r#"fill="url(#t1)""#).count(), 2, "{svg}");
        assert!(svg.contains(r#"width="20" height="10""#), "{svg}");
    }
}
