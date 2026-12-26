//! Stroked glyphs whose sources differ, drawn with the same points (`stroke.variableFonts`,
//! `docs/spec/03a-edit-view-drawing.md` § 17).
//!
//! A static outline subdivides each offset curve as that one source needs and unites the pieces,
//! so two sources rarely get the same points, and equal point types do not say that point `n` is
//! the same place in both. So a stroked glyph whose composite differs at all between its sources
//! has each stroked path replaced, in every source, by the contours of
//! [`glyphcraft_pathops::stroke_outlines_compatible`]: ordinary paths that overlap and are not
//! united. A glyph whose composite is the same everywhere keeps it.

use std::collections::HashSet;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::{Font, Layer, Node, NodeKind, Path, Shape, node_width};
use glyphcraft_pathops::{StrokeSource, stroke_outlines_compatible};

use crate::CompileError;
use crate::drawing::{format_version, layer_outline, mask_mode, stroke_style};

/// One source glyphs are drawn from: their layers of `master` in the font at `font`.
pub(super) struct Drawn {
    pub font: usize,
    pub master: String,
    /// What a message calls the source.
    pub label: String,
}

/// One layer's new shapes.
struct Edit {
    font: usize,
    glyph: String,
    layer: String,
    shapes: Vec<Shape>,
}

/// The names of the exported glyphs of `font` (those not in `left_out`) and of every glyph they
/// take as a component in a layer that is not a backup.
pub(crate) fn drawn_glyphs(font: &Font, left_out: &HashSet<String>) -> HashSet<String> {
    let mut used: HashSet<String> = font.glyphs.iter().filter(|g| g.export && !left_out.contains(&g.name)).map(|g| g.name.clone()).collect();
    let mut todo: Vec<String> = used.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        let Some(glyph) = font.glyph(&name) else { continue };
        for shape in glyph.layers.iter().filter(|l| !l.is_backup_layer()).flat_map(|l| &l.shapes) {
            let Shape::Component(c) = shape else { continue };
            if used.insert(c.glyph.clone()) {
                todo.push(c.glyph.clone());
            }
        }
    }
    used
}

/// Expands the strokes of the glyphs named in `used` whose composites differ between the sources
/// `drawn`, in every one of those layers, and gives their names. `fonts[0]` holds every glyph.
/// Refuses a glyph whose composites have different points and cannot be built together: a mask,
/// a stroke on some sources only, or strokes that differ in join, cap or fill. Nothing is changed
/// when a glyph is refused.
pub(super) fn expand_strokes(
    fonts: &mut [Font],
    drawn: &[Drawn],
    used: &HashSet<String>,
    warnings: &mut Vec<String>,
) -> Result<HashSet<String>, CompileError> {
    let names: Vec<String> = fonts.first().map_or_else(Vec::new, |f| f.glyphs.iter().map(|g| g.name.clone()).filter(|n| used.contains(n)).collect());
    let mut edits = Vec::new();
    let mut expanded = HashSet::new();
    for name in names {
        crate::check_stop()?;
        let made = glyph_edits(fonts, drawn, &name, warnings)?;
        if !made.is_empty() {
            edits.extend(made);
            expanded.insert(name);
        }
    }
    for edit in edits {
        let Some(font) = fonts.get_mut(edit.font) else { continue };
        let Ok(mut glyph) = font.glyph_mut(&edit.glyph) else { continue };
        if let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == edit.layer) {
            layer.shapes = edit.shapes;
        }
    }
    Ok(expanded)
}

/// The new layers of glyph `name`; none when it keeps its composites.
fn glyph_edits(fonts: &[Font], drawn: &[Drawn], name: &str, warnings: &mut Vec<String>) -> Result<Vec<Edit>, CompileError> {
    let layers: Vec<(&Drawn, &Font, &Layer)> = drawn
        .iter()
        .filter_map(|d| {
            let font = fonts.get(d.font)?;
            Some((d, font, font.glyph(name)?.layer(&d.master)?))
        })
        .collect();
    let Some(&(_, first_font, first)) = layers.first() else { return Ok(Vec::new()) };
    let version = format_version(first_font);
    let is_stroked = |shape: &Shape| matches!(shape, Shape::Path(p) if !matches!(stroke_style(&p.info.attrs), Ok(None)));
    let is_mask = |shape: &Shape| match shape {
        Shape::Path(p) => mask_mode(&p.info.attrs, version).is_some(),
        Shape::Component(c) => mask_mode(&c.info.attrs, version).is_some(),
        Shape::Image(_) | Shape::Raw(_) => false,
    };
    let mask = layers.iter().find_map(|(_, _, l)| l.shapes.iter().position(is_mask));
    let strokes = |l: &Layer| l.shapes.iter().enumerate().filter(|(_, s)| is_stroked(s)).map(|(i, _)| i).collect::<Vec<_>>();
    if mask.is_none() && layers.iter().all(|(_, _, l)| strokes(l).is_empty()) {
        return Ok(Vec::new());
    }

    // A composite that cannot be made is left to the compile, which says why.
    let mut composites = Vec::with_capacity(layers.len());
    for (_, font, layer) in &layers {
        match layer_outline(font, layer) {
            Ok(outline) => composites.push(outline),
            Err(_) => return Ok(Vec::new()),
        }
    }
    if composites.windows(2).all(|w| w.first() == w.last()) {
        return Ok(Vec::new());
    }
    let same_points = composites.windows(2).all(|w| matches!(w, [a, b] if same_structure(a, b)));
    let refused = |message: String| CompileError::Glyph { glyph: name.to_string(), message };
    if let Some(shape) = mask {
        if same_points {
            return Ok(Vec::new());
        }
        return Err(refused(format!("the mask (shape {shape}) cuts outlines with different points in its sources, so the glyph cannot vary")));
    }
    let wanted = strokes(first);
    if layers.iter().any(|(_, _, l)| strokes(l) != wanted) {
        let labels = |with: bool| {
            let found: Vec<&str> = layers.iter().filter(|(_, _, l)| strokes(l).is_empty() != with).map(|(d, _, _)| d.label.as_str()).collect();
            if found.is_empty() { "none".to_string() } else { found.join(", ") }
        };
        return Err(refused(format!(
            "its sources do not stroke the same paths, so it cannot vary (with a stroke: {}; without: {})",
            labels(true),
            labels(false)
        )));
    }

    let mut shapes: Vec<Vec<Shape>> = layers.iter().map(|_| Vec::new()).collect();
    for i in 0..layers.iter().map(|(_, _, l)| l.shapes.len()).max().unwrap_or(0) {
        if wanted.contains(&i) {
            let paths: Vec<&Path> =
                layers.iter().filter_map(|(_, _, l)| if let Some(Shape::Path(p)) = l.shapes.get(i) { Some(p) } else { None }).collect();
            match build(&paths) {
                Ok(built) => {
                    for ((out, contours), template) in shapes.iter_mut().zip(built).zip(&paths) {
                        out.extend(contours.iter().filter_map(|c| path_of(c, template)).map(Shape::Path));
                    }
                }
                Err(e) if same_points => {
                    warnings.push(format!(
                        "glyph `{name}`: its stroke could not be built for all sources together ({e}); its outlines are paired point by point, so check its instances"
                    ));
                    return Ok(Vec::new());
                }
                Err(e) => return Err(refused(format!("shape {i}: {e}"))),
            }
            continue;
        }
        for (out, (_, _, layer)) in shapes.iter_mut().zip(&layers) {
            match layer.shapes.get(i) {
                Some(Shape::Path(p)) if p.info.attrs.reverse_paths => out.push(Shape::Path(reversed(p).map_err(refused)?)),
                Some(shape) => out.push(shape.clone()),
                None => {}
            }
        }
    }
    Ok(layers
        .iter()
        .zip(shapes)
        .map(|((d, _, layer), shapes)| Edit { font: d.font, glyph: name.to_string(), layer: layer.id.clone(), shapes })
        .collect())
}

/// Do `a` and `b` have the same contours of the same segment types?
fn same_structure(a: &[BezPath], b: &[BezPath]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.elements().len() == b.elements().len()
                && a.elements().iter().zip(b.elements()).all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b))
        })
}

/// The stroke of one path as each source draws it (`paths`, one per source), built together.
fn build(paths: &[&Path]) -> Result<Vec<Vec<BezPath>>, String> {
    let mut beziers = Vec::with_capacity(paths.len());
    let mut styles = Vec::with_capacity(paths.len());
    let mut widths = Vec::with_capacity(paths.len());
    for path in paths {
        let knots = if node_width::has_any(path) { crate::thickness::knot_widths(path) } else { Vec::new() };
        let bez = path.to_bez()?;
        // Reversing the path swaps the stroke's sides and caps. A path with node widths is
        // stroked before it is reversed, which changes only the direction of its outline.
        beziers.push(if path.info.attrs.reverse_paths && knots.is_empty() { bez.reverse_subpaths() } else { bez });
        styles.push(stroke_style(&path.info.attrs)?.ok_or("a source has no stroke")?);
        widths.push(knots);
    }
    let sources: Vec<StrokeSource> =
        beziers.iter().zip(&styles).zip(&widths).map(|((path, style), widths)| StrokeSource { path, style: *style, widths }).collect();
    stroke_outlines_compatible(&sources).map_err(|e| e.to_string())
}

/// A closed path's `reverse_paths` applied to its nodes; an open one only loses the flag.
fn reversed(path: &Path) -> Result<Path, String> {
    let turned = if path.closed { path_of(&path.to_contour()?.reverse_subpaths(), path) } else { None };
    Ok(turned.unwrap_or_else(|| {
        let mut out = path.clone();
        out.info.attrs.reverse_paths = false;
        out
    }))
}

/// The closed contour `contour`, whose last segment returns to its start, as a path with
/// `template`'s attributes and no stroke. Every point is kept, however close to its neighbours,
/// so sources with the same segments get the same nodes. `None` for a contour without segments.
fn path_of(contour: &BezPath, template: &Path) -> Option<Path> {
    let node = |p: Point, kind| Node::new(p.x, p.y, kind);
    let mut nodes = Vec::new();
    for el in contour.elements() {
        match *el {
            PathEl::MoveTo(_) | PathEl::ClosePath => {}
            PathEl::LineTo(p) => nodes.push(node(p, NodeKind::Line)),
            PathEl::QuadTo(a, p) => nodes.extend([node(a, NodeKind::OffCurve), node(p, NodeKind::QCurve)]),
            PathEl::CurveTo(a, b, p) => nodes.extend([node(a, NodeKind::OffCurve), node(b, NodeKind::OffCurve), node(p, NodeKind::Curve)]),
        }
    }
    // A closed path's first node ends the segment that wraps round from its last nodes.
    let end = nodes.pop()?;
    nodes.insert(0, end);
    let mut path = Path::new(true, nodes);
    path.info = template.info.clone();
    path.info.attrs.stroke_width = None;
    path.info.attrs.stroke_height = None;
    path.info.attrs.reverse_paths = false;
    path.info.tidy();
    Some(path)
}
