//! SVG drawings as glyph paths.

use glyphcraft_geom::{BezPath, ParamCurve as _, Point, Shape as _};
use glyphcraft_model::{Dimension, MAX_COORDINATE, Node, NodeKind, Path};
use usvg::tiny_skia_path::{self, PathSegment};

use crate::sanitize::{Keep, Sanitized, sanitize};
use crate::{Dropped, MAX_SVG_BYTES, MAX_SVG_DEPTH, MAX_SVG_NODES, MAX_SVG_PATHS, SvgError};

/// Where a drawing lands in glyph coordinates. SVG's y axis points down and a glyph's points up,
/// so every placement flips y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// One SVG user unit per font unit, the scale vector apps use for the clipboard
    /// (`paste.onePointIsOneUnit`): a point at SVG `(x, y)` lands at `(x, top - y)`.
    Unscaled { top: f64 },
    /// The drawing's box (the root `viewBox`, or else its width and height) scaled to the em:
    /// the box's height becomes `units_per_em`, its top edge lands at `ascender` and its left
    /// edge at x = 0.
    FitEm { units_per_em: f64, ascender: f64 },
}

/// What [`read_svg`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgOutlines {
    /// The contours, in document order: closed or open, lines and cubic curves, on-curve nodes
    /// marked smooth where the curve runs through them without a corner. Coordinates are
    /// rounded to 0.001 units (SVG geometry is computed in 32-bit floats).
    pub paths: Vec<Path>,
    /// The root `viewBox` as `[x, y, width, height]`, in SVG user units, when it has one.
    pub view_box: Option<[f64; 4]>,
    /// The box of the drawing as `[x, y, width, height]`: the `viewBox`, or else its width and height from (0, 0).
    pub frame: [f64; 4],
    /// The document states that box. Without a `viewBox` or a size of its own `frame` is only the usual size of a
    /// drawing.
    pub artboard: bool,
    /// What was left out because it is not geometry.
    pub dropped: Dropped,
}

/// The parts of a colour from which on it counts as white.
const WHITE: u8 = 245;
/// The mask that takes a path away from those before it (`ShapeAttrs::mask`).
const SUBTRACT: u8 = 1;
/// Most contours, and most nodes, of one path whose nesting is worked out.
const MAX_NESTED: (usize, usize) = (400, 20_000);

/// The geometry of an SVG document (UTF-8 text) as glyph paths, placed by `placement`.
///
/// Paths and basic shapes (`rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`) are read,
/// through groups, `use` references, symbols and nested `svg` elements, with every transform
/// applied; arcs and quadratic segments become cubic ones. Parts hidden by a `display` or
/// `visibility` attribute, or by the same property in `style`, are not read. Other styling and
/// everything that is not geometry is left out and reported in [`SvgOutlines::dropped`]. A
/// stroked path gives its centre line, not the stroke's outline.
pub fn read_svg(data: &[u8], placement: Placement) -> Result<SvgOutlines, SvgError> {
    read(data, placement, Keep::Geometry)
}

/// [`read_svg`] of a drawing as it looks in the one colour of a font.
///
/// - What is filled is closed, as SVG fills it. Outer contours run counter-clockwise and holes clockwise, whichever fill rule
///   the drawing has and however it is drawn, so that shapes which overlap don't make a hole.
/// - A line has its thickness, caps and joins, as a stroke of the path.
/// - What is painted white takes away from what lies below it, as a mask of the path. White with nothing below it is not
///   there; a drawing that is all white is read as black.
/// - What has no paint is not read, such as the empty square many icons begin with.
///
/// Paint comes from attributes, `style` and the rules of a style sheet for classes. Any other colour, a gradient and a pattern
/// are black.
pub fn read_svg_painted(data: &[u8], placement: Placement) -> Result<SvgOutlines, SvgError> {
    read(data, placement, Keep::Paint)
}

fn read(data: &[u8], placement: Placement, keep: Keep) -> Result<SvgOutlines, SvgError> {
    if data.len() > MAX_SVG_BYTES {
        return Err(SvgError::TooLarge { size: data.len() });
    }
    if data.starts_with(&[0x1f, 0x8b]) {
        return Err(SvgError::Compressed);
    }
    let text = std::str::from_utf8(data).map_err(|_| SvgError::NotUtf8)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Sanitized { text: clean, view_box, artboard, dropped } = sanitize(text, keep)?;

    let options = usvg::Options {
        // Nothing is loaded from outside the document. The sanitized document has no images;
        // this is the second guard.
        image_href_resolver: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(&clean, &options).map_err(|e| SvgError::Parse(e.to_string()))?;
    let size = tree.size();
    let frame = match view_box {
        Some(vb) => vb,
        None => [0.0, 0.0, f64::from(size.width()), f64::from(size.height())],
    };
    let mapping = Mapping::new(placement, frame)?;
    let paths = match keep {
        Keep::Geometry => {
            let mut out = Collected::default();
            each_path(tree.root(), 0, &mut |path| collect_path(path, &mapping, false, &mut out))?;
            out.paths
        }
        Keep::Paint => {
            let mut out = Painted::default();
            each_path(tree.root(), 0, &mut |path| out.add(path, &mapping))?;
            out.in_one_colour()
        }
    };
    Ok(SvgOutlines { paths, view_box, frame, artboard, dropped })
}

/// What a contour of a painted drawing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Ink,
    White,
    /// A hole in something white, through which one sees what is below.
    WhiteHole,
}

/// The contours of a drawing with their paint, from the bottom up.
#[derive(Default)]
struct Painted {
    parts: Vec<(Path, Part)>,
    nodes: usize,
}

impl Painted {
    fn add(&mut self, path: &usvg::Path, mapping: &Mapping) -> Result<(), SvgError> {
        if let Some(fill) = path.fill()
            && let Some(white) = tone(fill.paint(), fill.opacity())
        {
            let mut paths = self.collect(path, mapping, true)?;
            // Two points enclose nothing.
            paths.retain(|path| path.nodes.len() > 2);
            let holes = turn(&mut paths, fill.rule());
            let part = |hole: bool| match (white, hole) {
                (false, _) => Part::Ink,
                (true, false) => Part::White,
                (true, true) => Part::WhiteHole,
            };
            self.parts.extend(paths.into_iter().zip(holes).map(|(path, hole)| (path, part(hole))));
        }
        if let Some(stroke) = path.stroke()
            && let Some(white) = tone(stroke.paint(), stroke.opacity())
        {
            let t = path.abs_transform();
            let stretch = (f64::from(t.sx) * f64::from(t.sy) - f64::from(t.kx) * f64::from(t.ky)).abs().sqrt();
            let width = round(f64::from(stroke.width().get()) * stretch * mapping.scale);
            if !(width.is_finite() && width <= MAX_COORDINATE) {
                return Err(SvgError::CoordinateOutOfRange);
            }
            if width > 0.0 {
                let cap = match stroke.linecap() {
                    usvg::LineCap::Butt => 0,
                    usvg::LineCap::Round => 1,
                    usvg::LineCap::Square => 2,
                };
                let join = match stroke.linejoin() {
                    usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => 0,
                    usvg::LineJoin::Round => 1,
                    usvg::LineJoin::Bevel => 2,
                };
                for mut path in self.collect(path, mapping, false)? {
                    let attrs = &mut path.info.attrs;
                    attrs.stroke_width = Some(Dimension::Number(width));
                    (attrs.line_cap_start, attrs.line_cap_end, attrs.line_join) = (Some(cap), Some(cap), Some(join));
                    self.parts.push((path, if white { Part::White } else { Part::Ink }));
                }
            }
        }
        if self.parts.len() > MAX_SVG_PATHS { Err(SvgError::TooManyPaths) } else { Ok(()) }
    }

    /// The contours of `path`; `filled`: each closed.
    fn collect(&mut self, path: &usvg::Path, mapping: &Mapping, filled: bool) -> Result<Vec<Path>, SvgError> {
        let mut out = Collected { paths: Vec::new(), nodes: self.nodes };
        collect_path(path, mapping, filled, &mut out)?;
        self.nodes = out.nodes;
        Ok(out.paths)
    }

    fn in_one_colour(self) -> Vec<Path> {
        // Nothing lies below what comes before the first ink.
        let Some(first) = self.parts.iter().position(|(_, part)| *part == Part::Ink) else {
            return self.parts.into_iter().map(|(path, _)| path).collect();
        };
        let paths = self.parts.into_iter().skip(first).map(|(mut path, part)| {
            match part {
                Part::Ink => {}
                Part::White => path.info.attrs.mask = Some(SUBTRACT),
                // What it was cut out of comes back.
                Part::WhiteHole => path.reverse(),
            }
            path
        });
        paths.collect()
    }
}

/// Whether `paint` is white; `None` for one that can't be seen.
fn tone(paint: &usvg::Paint, opacity: usvg::Opacity) -> Option<bool> {
    let white = matches!(paint, usvg::Paint::Color(c) if c.red >= WHITE && c.green >= WHITE && c.blue >= WHITE);
    (opacity.get() > 0.0).then_some(white)
}

/// Makes the contours of one filled path run counter-clockwise, and clockwise where they are holes by `rule`, and says which
/// are. More of them than [`MAX_NESTED`] stay as they are.
fn turn(paths: &mut [Path], rule: usvg::FillRule) -> Vec<bool> {
    if paths.len() > MAX_NESTED.0 || paths.iter().map(|path| path.nodes.len()).sum::<usize>() > MAX_NESTED.1 {
        return vec![false; paths.len()];
    }
    let measure = |path: &Path| -> Option<(BezPath, Point, f64)> {
        let curve = path.to_bez().ok()?;
        let first = curve.segments().next()?.start();
        let area = curve.area();
        Some((curve, first, area))
    };
    let all: Vec<_> = paths.iter().map(measure).collect();
    let is_hole = |at: usize, first: Point, area: f64| {
        let around = all.iter().enumerate().filter(|(other, _)| *other != at).filter_map(|(_, one)| one.as_ref());
        let around = around.filter(|(curve, _, size)| size.abs() > area.abs() && curve.winding(first) != 0);
        match rule {
            usvg::FillRule::EvenOdd => around.count() % 2 == 1,
            usvg::FillRule::NonZero => around.map(|(.., size)| size.signum()).sum::<f64>() + area.signum() == 0.0,
        }
    };
    let holes: Vec<bool> = all.iter().enumerate().map(|(at, one)| one.as_ref().is_some_and(|(_, first, area)| is_hole(at, *first, *area))).collect();
    for ((path, one), hole) in paths.iter_mut().zip(&all).zip(&holes) {
        if one.as_ref().is_some_and(|(.., area)| (*area > 0.0) == *hole) {
            path.reverse();
        }
    }
    holes
}

/// SVG user space to glyph coordinates: `x' = (x - x0) * scale`, `y' = top - (y - y0) * scale`.
struct Mapping {
    scale: f64,
    x0: f64,
    y0: f64,
    top: f64,
}

impl Mapping {
    fn new(placement: Placement, frame: [f64; 4]) -> Result<Self, SvgError> {
        let usable = |v: f64| v.is_finite() && v.abs() <= MAX_COORDINATE;
        match placement {
            Placement::Unscaled { top } => {
                if !usable(top) {
                    return Err(SvgError::BadPlacement(format!("the top {top} is not a number or is beyond ±{MAX_COORDINATE}")));
                }
                Ok(Mapping { scale: 1.0, x0: 0.0, y0: 0.0, top })
            }
            Placement::FitEm { units_per_em, ascender } => {
                if !(usable(units_per_em) && units_per_em > 0.0 && usable(ascender)) {
                    return Err(SvgError::BadPlacement(format!(
                        "units per em {units_per_em} and ascender {ascender} must be finite, with a positive em"
                    )));
                }
                let [x0, y0, _, height] = frame;
                if !(height.is_finite() && height > 0.0 && x0.is_finite() && y0.is_finite()) {
                    return Err(SvgError::BadPlacement("the drawing has no height to scale to the em".into()));
                }
                Ok(Mapping { scale: units_per_em / height, x0, y0, top: ascender })
            }
        }
    }

    fn apply(&self, x: f64, y: f64) -> Result<(f64, f64), SvgError> {
        let fx = round((x - self.x0) * self.scale);
        let fy = round(self.top - (y - self.y0) * self.scale);
        if fx.is_finite() && fy.is_finite() && fx.abs() <= MAX_COORDINATE && fy.abs() <= MAX_COORDINATE {
            Ok((fx, fy))
        } else {
            Err(SvgError::CoordinateOutOfRange)
        }
    }
}

pub(crate) fn round(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    // No negative zero in the output.
    if r == 0.0 { 0.0 } else { r }
}

#[derive(Default)]
pub(crate) struct Collected {
    pub(crate) paths: Vec<Path>,
    pub(crate) nodes: usize,
}

/// usvg adds a few groups of its own (for `use`, nested `svg`, the root), so its tree may be
/// somewhat deeper than the source.
const MAX_TREE_DEPTH: usize = 2 * MAX_SVG_DEPTH + 8;

/// Hands each path of `group` that is not hidden to `visit`, in document order.
fn each_path(group: &usvg::Group, depth: usize, visit: &mut dyn FnMut(&usvg::Path) -> Result<(), SvgError>) -> Result<(), SvgError> {
    if depth > MAX_TREE_DEPTH {
        return Err(SvgError::TooDeep);
    }
    for child in group.children() {
        match child {
            usvg::Node::Group(g) => each_path(g, depth + 1, visit)?,
            usvg::Node::Path(p) if p.is_visible() => visit(p)?,
            // Hidden paths; images and text never reach here: the sanitized document has neither.
            _ => {}
        }
    }
    Ok(())
}

/// Adds the contours of `path` to `out`; `filled`: each closed, as a fill closes them.
fn collect_path(path: &usvg::Path, mapping: &Mapping, filled: bool, out: &mut Collected) -> Result<(), SvgError> {
    let t = path.abs_transform();
    let (sx, kx, tx, ky, sy, ty) = (f64::from(t.sx), f64::from(t.kx), f64::from(t.tx), f64::from(t.ky), f64::from(t.sy), f64::from(t.ty));
    let place = |p: tiny_skia_path::Point| {
        let (x, y) = (f64::from(p.x), f64::from(p.y));
        mapping.apply(sx * x + kx * y + tx, ky * x + sy * y + ty)
    };
    let mut contour = Contour::default();
    for segment in path.data().segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                if filled {
                    contour.close();
                }
                contour.finish(out)?;
                contour.start(place(p)?);
            }
            PathSegment::LineTo(p) => contour.line(place(p)?),
            PathSegment::QuadTo(c, p) => contour.quad(place(c)?, place(p)?),
            PathSegment::CubicTo(c1, c2, p) => contour.cubic(place(c1)?, place(c2)?, place(p)?),
            PathSegment::Close => {
                contour.close();
                contour.finish(out)?;
            }
        }
        if out.nodes.saturating_add(contour.nodes.len()) > MAX_SVG_NODES {
            return Err(SvgError::TooManyNodes);
        }
    }
    if filled {
        contour.close();
    }
    contour.finish(out)
}

pub(crate) type Pt = (f64, f64);

/// One contour being built. The first node is the start point; segments append their off-curve
/// nodes and end node. Closing removes an end node that repeats the start and gives its kind to
/// the start node, so the last segment wraps around as the model expects.
#[derive(Default)]
pub(crate) struct Contour {
    pub(crate) nodes: Vec<Node>,
    closed: bool,
    start: Option<Pt>,
    last: Option<Pt>,
}

impl Contour {
    pub(crate) fn start(&mut self, p: Pt) {
        self.nodes.push(Node::new(p.0, p.1, NodeKind::Line));
        self.start = Some(p);
        self.last = Some(p);
    }

    /// A segment that follows a close without a move starts at the closed contour's start.
    fn ensure_started(&mut self) -> Pt {
        let from = self.last.unwrap_or((0.0, 0.0));
        if self.nodes.is_empty() {
            self.start(from);
        }
        from
    }

    pub(crate) fn line(&mut self, p: Pt) {
        self.ensure_started();
        self.nodes.push(Node::new(p.0, p.1, NodeKind::Line));
        self.last = Some(p);
    }

    /// Degree elevation: the cubic with the same shape as the quadratic.
    fn quad(&mut self, c: Pt, p: Pt) {
        let from = self.ensure_started();
        let c1 = (round(from.0 + 2.0 / 3.0 * (c.0 - from.0)), round(from.1 + 2.0 / 3.0 * (c.1 - from.1)));
        let c2 = (round(p.0 + 2.0 / 3.0 * (c.0 - p.0)), round(p.1 + 2.0 / 3.0 * (c.1 - p.1)));
        self.cubic(c1, c2, p);
    }

    pub(crate) fn cubic(&mut self, c1: Pt, c2: Pt, p: Pt) {
        self.ensure_started();
        self.nodes.push(Node::new(c1.0, c1.1, NodeKind::OffCurve));
        self.nodes.push(Node::new(c2.0, c2.1, NodeKind::OffCurve));
        self.nodes.push(Node::new(p.0, p.1, NodeKind::Curve));
        self.last = Some(p);
    }

    pub(crate) fn close(&mut self) {
        let repeats_start = self.nodes.len() > 1 && self.nodes.last().map(|n| (n.x, n.y)) == self.start;
        if repeats_start
            && let Some(end) = self.nodes.pop()
            && let Some(first) = self.nodes.first_mut()
        {
            first.kind = end.kind;
        }
        self.closed = true;
        self.last = self.start;
    }

    /// Moves the contour into `out` when it has at least two nodes, and starts afresh.
    pub(crate) fn finish(&mut self, out: &mut Collected) -> Result<(), SvgError> {
        let closed = self.closed;
        let mut nodes = std::mem::take(&mut self.nodes);
        self.closed = false;
        if nodes.len() < 2 {
            return Ok(());
        }
        if out.paths.len() >= MAX_SVG_PATHS {
            return Err(SvgError::TooManyPaths);
        }
        out.nodes = out.nodes.saturating_add(nodes.len());
        if out.nodes > MAX_SVG_NODES {
            return Err(SvgError::TooManyNodes);
        }
        mark_smooth(&mut nodes, closed);
        out.paths.push(Path::new(closed, nodes));
        Ok(())
    }
}

/// Marks an on-curve node smooth when a curve passes through it without a corner: at least one
/// neighbour is an off-curve node, and the incoming and outgoing directions agree to within
/// about 0.06°.
fn mark_smooth(nodes: &mut [Node], closed: bool) {
    let count = nodes.len();
    let flags: Vec<bool> = (0..count)
        .map(|i| {
            let open_end = !closed && (i == 0 || i + 1 == count);
            let prev = nodes.get((i + count - 1) % count);
            let next = nodes.get((i + 1) % count);
            match (nodes.get(i), prev, next) {
                (Some(n), Some(a), Some(b)) if !open_end && n.on_curve() && (!a.on_curve() || !b.on_curve()) => {
                    let (ix, iy) = (n.x - a.x, n.y - a.y);
                    let (ox, oy) = (b.x - n.x, b.y - n.y);
                    let lengths = ix.hypot(iy) * ox.hypot(oy);
                    lengths > 0.0 && ix * ox + iy * oy > 0.0 && (ix * oy - iy * ox).abs() <= 1e-3 * lengths
                }
                _ => false,
            }
        })
        .collect();
    for (node, smooth) in nodes.iter_mut().zip(flags) {
        node.smooth = smooth;
    }
}
