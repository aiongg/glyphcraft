//! The colors of an SVG drawing that is imported as an icon ([`super::import_drawings`]).

use glyphcraft_color::paint::{ColorLine, ColorRef, Paint};
use glyphcraft_color::svg_draw::{self, SvgItem};
use glyphcraft_geom::{Affine, BezPath, Point, Rect, Shape as _};
use glyphcraft_model::paint::{Color, ColorStop, Gradient, GradientKind};
use glyphcraft_model::{Path, Shape};

use super::stroke::to_paths;

/// From this value on each of red, green and blue counts as white.
const WHITE: f64 = 0.99;
/// How far red, green and blue may differ in a gray.
const GRAY: f64 = 0.02;

/// What an SVG file paints, bottom first, each an outline with one color or gradient, in the units of the drawing it is
/// read with.
#[derive(Clone, Debug)]
pub(super) struct Colors {
    shapes: Vec<(BezPath, Paint)>,
}

impl Colors {
    /// The colors of the file `svg`, whose page lies at `page`, with a sentence about what of them can't be shown. `None` for
    /// a drawing in one color, or in one gray with white, which is cut out: such an icon takes the color of the text.
    pub(super) fn read(svg: &[u8], page: Rect) -> Option<(Colors, Option<String>)> {
        let place = |width: f64, height: f64| {
            let (x, y) = (page.width() / width, page.height() / height);
            Affine::new([x, 0.0, 0.0, y, page.x0, page.y0])
        };
        let drawing = svg_draw::drawing(svg, place).ok()?;
        let (mut shapes, mut cut) = (Vec::new(), false);
        flatten(drawing.items, &mut shapes, &mut cut);
        let finite = |path: &BezPath| path.bounding_box().is_finite();
        shapes.retain(|(outline, paint)| finite(outline) && is_visible(paint));
        let note = cut.then(|| "its clipped, masked and filtered parts are colored without that".to_string());
        is_colored(&shapes).then_some((Colors { shapes }, note))
    }

    pub(super) fn elements(&self) -> usize {
        self.shapes.iter().map(|(outline, _)| outline.elements().len()).sum()
    }

    /// The shapes of a full-color layer, with each point times `scale` and moved by `dx` and `dy`, rounded to `grid`.
    pub(super) fn placed(&self, scale: f64, dx: f64, dy: f64, grid: f64) -> std::result::Result<Vec<Shape>, String> {
        let place = Affine::new([scale, 0.0, 0.0, scale, dx, dy]);
        let mut out = Vec::new();
        for (at, (outline, paint)) in self.shapes.iter().enumerate() {
            let paths = to_paths(&[place * outline.clone()], &Path::new(true, Vec::new()), grid, false).map_err(|e| e.to_string())?;
            let boxes = paths.iter().filter_map(|path| path.to_bez().ok()).filter(|path| !path.elements().is_empty()).map(|path| path.bounding_box());
            let Some(area) = boxes.reduce(|a, b| a.union(b)) else { continue };
            let fill = Fill::of(paint, place, scale, area, at);
            for mut path in paths {
                match &fill {
                    Fill::Color(color) => path.info.attrs.fill_color = Some(*color),
                    Fill::Gradient(gradient) => path.info.attrs.gradient = Some(gradient.clone()),
                }
                out.push(Shape::Path(path));
            }
        }
        Ok(out)
    }
}

/// The shapes of `items` in paint order. `cut` tells that some of them are clipped, masked or filtered in the file, which a
/// color layer can't hold. Pictures are left out; the reader of the drawing names them.
fn flatten(items: Vec<SvgItem>, out: &mut Vec<(BezPath, Paint)>, cut: &mut bool) {
    let mut open = vec![items.into_iter()];
    while let Some(next) = open.last_mut().map(Iterator::next) {
        match next {
            None => {
                open.pop();
            }
            Some(SvgItem::Shape(shape)) => out.push((shape.outline, shape.paint)),
            Some(SvgItem::Image(_)) => {}
            Some(SvgItem::Group(group)) => {
                *cut = true;
                open.push(group.items.into_iter());
            }
        }
    }
}

/// The color of `color`, which an SVG file gives as red, green, blue and alpha.
fn rgba(color: &ColorRef) -> [f64; 4] {
    match color {
        ColorRef::Rgba(rgba) => *rgba,
        ColorRef::Palette { alpha, .. } | ColorRef::Foreground { alpha } => [0.0, 0.0, 0.0, *alpha],
    }
}

fn is_visible(paint: &Paint) -> bool {
    match paint {
        Paint::Solid(color) => rgba(color)[3] > 0.0,
        Paint::Linear { line, .. } | Paint::Radial { line, .. } => line.stops.iter().any(|stop| rgba(&stop.color)[3] > 0.0),
        _ => false,
    }
}

/// Whether `shapes` need a color layer: a gradient, two colors, or a color with white.
fn is_colored(shapes: &[(BezPath, Paint)]) -> bool {
    let (mut first, mut white) = (None::<[f64; 4]>, false);
    for (_, paint) in shapes {
        let Paint::Solid(color) = paint else { return true };
        let color = rgba(color);
        let [red, green, blue, _] = color;
        if red.min(green).min(blue) >= WHITE {
            white = true;
        } else if *first.get_or_insert(color) != color {
            return true;
        }
    }
    white && first.is_some_and(|[red, green, blue, _]| red.max(green).max(blue) - red.min(green).min(blue) > GRAY)
}

enum Fill {
    Color(Color),
    Gradient(Gradient),
}

impl Fill {
    /// `paint`, moved by `place`, which scales by `scale`, for the shape number `at` whose paths have the box `area`.
    fn of(paint: &Paint, place: Affine, scale: f64, area: Rect, at: usize) -> Fill {
        // Points are fractions of the box, radii of its width.
        let width = area.width().max(1.0);
        let within = |point: Point| {
            let point = place * point;
            Point::new((point.x - area.x0) / width, (point.y - area.y0) / area.height().max(1.0))
        };
        // Shapes next to each other that are painted alike count as one, with one box. This keeps their gradients apart.
        let apart = at as f64 * 1e-7;
        let gradient = |kind: GradientKind, line: &ColorLine| {
            let stops = line.stops.iter().map(|stop| ColorStop { offset: stop.offset, color: Color::Rgba(rgba(&stop.color)) }).collect();
            Fill::Gradient(Gradient { kind, stops, extend: line.extend })
        };
        match paint {
            Paint::Linear { p0, p1, line, .. } => {
                let end = within(*p1);
                gradient(GradientKind::Linear { start: within(*p0), end: Point::new(end.x + apart, end.y) }, line)
            }
            Paint::Radial { c0, r0, c1, r1, line, .. } => {
                let end = within(*c1);
                let radii = (r0 * scale / width, r1 * scale / width);
                let end = Point::new(end.x + apart, end.y);
                let kind = GradientKind::Radial { start: within(*c0), end, start_radius: radii.0, end_radius: radii.1, angle: 0.0, circle: true };
                gradient(kind, line)
            }
            Paint::Solid(color) => Fill::Color(Color::Rgba(rgba(color))),
            _ => Fill::Color(Color::Rgba([0.0, 0.0, 0.0, 1.0])),
        }
    }
}
