//! Components that do not follow the layer they are on: pinned to another master or layer of
//! their base glyph ([`Component::pinned_layer`]) or to a location on the font's axes
//! ([`Component::location`]), drawn as outlines for export.
//!
//! A location is an amount on each axis it names, in design coordinates; on the other axes the
//! component stays at its layer's master. The base glyph is interpolated there from its master
//! layers and intermediate layers, each drawn with its attachments, corners and components. A
//! component with both a location and a pin is drawn at the location, and a smart component by its
//! values.
//!
//! A compiled composite refers to its base glyph at the same place of the design space, so it
//! cannot hold such a component. [`draw_pinned_components`] writes it as the paths it draws,
//! nested components included, reversed for each of the components they are in that is
//! ([`Component::is_reversed`]). The other layers of the glyph get the paths of their components
//! of the same base glyph, so the glyph still interpolates when only some masters are pinned.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::variation::{MAX_AXES, VariationModel, normalize_value};
use glyphcraft_geom::{Affine, Point};
use glyphcraft_plist::{Dict, Num, Value};

use crate::stroke_scale::{place_stroke, turn_stroked};
use crate::{Component, Font, Glyph, Layer, MAX_COMPONENT_DEPTH, MAX_OUTLINE_ELEMENTS, Path, Shape, axes, fc_keys, in_range};

/// Most components looked at, nested ones included, while one layer's pinned components are drawn.
pub const MAX_PINNED_VISITS: usize = 4_096;
/// Most layers a base glyph is interpolated from. A component of one with more is not drawn at its location, and the
/// anchors and alignment of an intermediate layer that would read it there are left as they are.
pub const MAX_LOCATION_SOURCES: usize = 64;
/// Most nodes drawing the pinned components of one font may add.
pub const MAX_PINNED_NODES: usize = 5_000_000;

/// What [`draw_pinned_components`] did.
#[derive(Debug, Default)]
pub struct PinnedOutlines {
    /// Components written as paths.
    pub drawn: usize,
    /// Components left as components, each with the reason.
    pub kept: Vec<String>,
}

impl Component {
    /// The location the component is drawn at, by axis tag in design coordinates; `None` when it
    /// has none or when what is stored cannot be read.
    pub fn location(&self) -> Option<BTreeMap<String, f64>> {
        let d = self.info.user_data.get(fc_keys::COMPONENT_LOCATION)?.as_dict()?;
        if d.is_empty() || d.len() > MAX_AXES {
            return None;
        }
        d.entries.iter().map(|(tag, v)| Some((tag.as_str().to_string(), v.as_num().map(Num::as_f64).filter(|v| in_range(*v))?))).collect()
    }

    /// Sets the location the component is drawn at; an empty one takes it away. Values that are
    /// not numbers or beyond the coordinate limit are left out.
    pub fn set_location(&mut self, location: &BTreeMap<String, f64>) {
        let mut d = Dict::new();
        for (tag, v) in location.iter().take(MAX_AXES) {
            if let Some(v) = Some(*v).filter(|v| in_range(*v)).and_then(axes::number_value) {
                d.insert(tag.as_str(), v);
            }
        }
        let data = &mut self.info.user_data.0;
        if !d.is_empty() {
            data.insert(fc_keys::COMPONENT_LOCATION, Value::Dict(d));
        } else if let Some(i) = data.entries.iter().position(|(k, _)| k.as_str() == fc_keys::COMPONENT_LOCATION) {
            data.remove_at(i);
        }
    }

    /// Whether the paths it draws are reversed when it is decomposed and exported (its
    /// `reversePaths` attribute).
    pub fn is_reversed(&self) -> bool {
        self.info.attrs.reverse_paths
    }

    /// Takes on the reversal of `outer`, the component whose glyph it is taken out of: two
    /// reversals cancel.
    pub fn reverse_within(&mut self, outer: &Component) {
        if outer.is_reversed() {
            self.info.attrs.reverse_paths = !self.info.attrs.reverse_paths;
            self.info.tidy();
        }
    }
}

/// Whether the component `c` of `layer` is drawn from another layer of its base glyph than the one
/// `layer` would give it.
pub fn is_redirected(font: &Font, c: &Component, layer: &Layer) -> bool {
    let Some(base) = font.glyph(&c.glyph) else { return false };
    if c.location().is_some() {
        return true;
    }
    let Some(pinned) = c.pinned_layer(base) else { return false };
    // An intermediate layer draws its components at its own place, not at its master's.
    pinned.id != layer.master || !layer.info.attrs.coordinates.is_empty()
}

/// The shapes of `layer` with its caps, other attachments and corners fitted; `None` when it has
/// none. One that cannot be fitted is left out; a layer past a work or node limit is as it was.
pub(crate) fn fitted(font: &Font, layer: &Layer) -> Option<Vec<Shape>> {
    crate::attach::fit_layer(font, layer).ok().flatten().map(|f| f.shapes)
}

/// `font` with the pinned components of its layers (not the backgrounds) written as paths, and
/// the components of the same base glyphs on the other layers of those glyphs.
pub fn draw_pinned_components(font: &Font) -> (Font, PinnedOutlines) {
    let (out, report) = draw_as_paths(font, |c, layer| is_redirected(font, c, layer));
    (out.into_owned(), report)
}

/// `font` with the components of its layers (not the backgrounds) that `wanted` accepts written as
/// paths, and the components of the same base glyphs on the other layers of those glyphs; borrowed
/// when it accepts none.
pub(crate) fn draw_as_paths(font: &Font, wanted: impl Fn(&Component, &Layer) -> bool) -> (Cow<'_, Font>, PinnedOutlines) {
    let mut report = PinnedOutlines::default();
    let mut changes: Vec<(usize, usize, Vec<Shape>)> = Vec::new();
    let mut nodes_left = MAX_PINNED_NODES;
    for (gi, glyph) in font.glyphs.iter().enumerate() {
        let bases: BTreeSet<&str> = glyph
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter().filter_map(move |s| if let Shape::Component(c) = s { Some((l, c)) } else { None }))
            .filter(|(l, c)| wanted(c, l))
            .map(|(_, c)| c.glyph.as_str())
            .collect();
        if bases.is_empty() {
            continue;
        }
        for (li, layer) in glyph.layers.iter().enumerate() {
            let budget = nodes_left.min(MAX_OUTLINE_ELEMENTS);
            let mut drawing = Drawing { font, nodes_left: budget, visits_left: MAX_PINNED_VISITS, read: 0 };
            let mut shapes = Vec::with_capacity(layer.shapes.len());
            let mut drawn = 0;
            for shape in &layer.shapes {
                if let Shape::Component(c) = shape
                    && bases.contains(c.glyph.as_str())
                {
                    let mut paths = Vec::new();
                    // An unpinned component of an intermediate layer is drawn at that layer's place.
                    let own = (!is_redirected(font, c, layer)).then(|| at_layer(font, c, layer)).flatten();
                    let drawn_as = own.as_ref().unwrap_or(c);
                    match drawing.component(drawn_as, drawn_as.outline_pen(), &layer.master, 1, &mut paths) {
                        Ok(()) => {
                            drawn += 1;
                            shapes.extend(paths.into_iter().map(Shape::Path));
                            continue;
                        }
                        Err(reason) => report.kept.push(format!(
                            "glyph `{}` layer `{}`: the component `{}` stays a component: {reason}",
                            glyph.name,
                            layer.info.name.as_deref().unwrap_or(&layer.id),
                            c.glyph
                        )),
                    }
                }
                shapes.push(shape.clone());
            }
            nodes_left = nodes_left.saturating_sub(budget.saturating_sub(drawing.nodes_left));
            if drawn > 0 {
                report.drawn += drawn;
                changes.push((gi, li, shapes));
            }
        }
    }
    if changes.is_empty() {
        return (Cow::Borrowed(font), report);
    }
    let mut out = font.clone();
    for (gi, li, shapes) in changes {
        if let Some(mut g) = out.glyphs.get_mut_at(gi)
            && let Some(l) = g.layers.get_mut(li)
        {
            l.shapes = shapes;
        }
    }
    (Cow::Owned(out), report)
}

/// `c` at the location of the intermediate layer `layer`; `None` for any other layer.
fn at_layer(font: &Font, c: &Component, layer: &Layer) -> Option<Component> {
    let coordinates = &layer.info.attrs.coordinates;
    if coordinates.is_empty() {
        return None;
    }
    let location = font
        .axes
        .iter()
        .zip(&*coordinates.in_order(&font.axes))
        .filter_map(|(a, v)| v.filter(|v| v.is_finite()).map(|v| (a.tag.clone(), v)))
        .collect::<BTreeMap<_, _>>();
    let mut c = c.clone();
    c.set_location(&location);
    Some(c)
}

/// The paths of `base` interpolated at `location` for a component on a layer of `master`, in
/// `base`'s coordinates. Takes one from `visits` for each component looked at, and adds to `read` what is read, also where the
/// drawing fails.
pub(crate) fn located_paths(
    font: &Font,
    base: &Glyph,
    location: &BTreeMap<String, f64>,
    master: &str,
    depth: usize,
    visits: &mut usize,
    read: &mut usize,
) -> Result<Vec<Path>, String> {
    let mut drawing = Drawing { font, nodes_left: MAX_OUTLINE_ELEMENTS, visits_left: *visits, read: 0 };
    let result = drawing.located(base, location, master, depth);
    *visits = drawing.visits_left;
    *read = read.saturating_add(drawing.read);
    result
}

/// The paths the component `c` draws on a layer of `master`, nested components included.
pub fn component_paths(font: &Font, c: &Component, master: &str) -> Result<Vec<Path>, String> {
    let mut out = Vec::new();
    let mut drawing = Drawing { font, nodes_left: MAX_OUTLINE_ELEMENTS, visits_left: MAX_PINNED_VISITS, read: 0 };
    drawing.component(c, c.outline_pen(), master, 1, &mut out)?;
    Ok(out)
}

/// [`component_paths`], adding to `read` what is read.
pub(crate) fn component_paths_counted(font: &Font, c: &Component, master: &str, read: &mut usize) -> Result<Vec<Path>, String> {
    let mut out = Vec::new();
    let mut drawing = Drawing { font, nodes_left: MAX_OUTLINE_ELEMENTS, visits_left: MAX_PINNED_VISITS, read: 0 };
    let result = drawing.component(c, c.outline_pen(), master, 1, &mut out);
    *read = read.saturating_add(drawing.read);
    result.map(|()| out)
}

/// Where the shapes of a base glyph go: its transform, and the pens of its strokes and of its outlines.
#[derive(Clone, Copy)]
struct Place {
    affine: Affine,
    pen: Affine,
    thick: Affine,
}

impl Place {
    const IDENTITY: Self = Self { affine: Affine::IDENTITY, pen: Affine::IDENTITY, thick: Affine::IDENTITY };
}

/// Turns components into paths, within the limits of one layer.
struct Drawing<'f> {
    font: &'f Font,
    nodes_left: usize,
    visits_left: usize,
    /// What was read so far. It has no limit of its own.
    read: usize,
}

impl Drawing<'_> {
    fn count(&mut self, units: usize) {
        self.read = self.read.saturating_add(units);
    }

    /// Appends the paths the component `c` draws on a layer of `master`; `depth` is 1 for a
    /// component of the layer drawn. `thick` is the pen of the outlines of its glyph, all components around it taken in.
    fn component(&mut self, c: &Component, thick: Affine, master: &str, depth: usize, out: &mut Vec<Path>) -> Result<(), String> {
        if depth > MAX_COMPONENT_DEPTH {
            return Err(format!("components nest more than {MAX_COMPONENT_DEPTH} deep below `{}`, or a glyph uses itself", c.glyph));
        }
        self.visits_left = self.visits_left.checked_sub(1).ok_or_else(|| format!("drawing it visits more than {MAX_PINNED_VISITS} components"))?;
        if c.transform.numbers().iter().any(|v| !v.is_finite()) {
            return Err(format!("the transform of the component `{}` is not a number", c.glyph));
        }
        let font = self.font;
        let base = font.glyph(&c.glyph).ok_or_else(|| format!("the component's glyph `{}` does not exist", c.glyph))?;
        let start = out.len();
        // Each smart component drawn counts as a visit. What it draws is reversed already.
        if let Ok(Some(drawn)) = crate::smart::component_shapes_counted(font, c, master, &mut self.visits_left, &mut self.read) {
            for shape in &drawn {
                self.shape(shape, Place::IDENTITY, master, depth, out)?;
            }
            return Ok(());
        }
        if let Some(location) = c.location() {
            let shapes: Vec<Shape> = self.located(base, &location, master, depth)?.into_iter().map(Shape::Path).collect();
            self.shapes(&shapes, Place { affine: c.affine(), pen: c.stroke_pen(), thick }, master, depth, out)?;
        } else if let Some(layer) = c.pinned_layer(base).or_else(|| base.layer(master)) {
            self.layer(layer, Place { affine: c.affine(), pen: c.stroke_pen(), thick }, depth, out)?;
        }
        if c.is_reversed() {
            out.iter_mut().skip(start).for_each(turn_stroked);
        }
        Ok(())
    }

    /// The paths of `base` at `location`, interpolated from what its sources draw.
    fn located(&mut self, base: &Glyph, location: &BTreeMap<String, f64>, master: &str, depth: usize) -> Result<Vec<Path>, String> {
        self.visits_left = self.visits_left.checked_sub(1).ok_or_else(|| format!("drawing it visits more than {MAX_PINNED_VISITS} components"))?;
        self.count(base.layers.len().saturating_add(self.font.masters.len()).saturating_mul(self.font.axes.len().saturating_add(1)));
        let sources = LocationSources::of(self.font, base, location, master).map_err(|e| e.to_string())?;
        self.count(sources.layers.len().saturating_mul(sources.layers.len()).saturating_mul(self.font.axes.len()));
        let mut drawn: Vec<Vec<Path>> = Vec::with_capacity(sources.layers.len());
        for layer in &sources.layers {
            let mut paths = Vec::new();
            self.layer(layer, Place::IDENTITY, depth, &mut paths)?;
            drawn.push(paths);
        }
        let shape = |paths: &[Path]| paths.iter().map(|p| (p.closed, p.from_start().map(|n| n.on_curve()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let mut shapes = drawn.iter().map(|p| shape(p));
        if let Some(first) = shapes.next()
            && shapes.any(|s| s != first)
        {
            return Err(format!("the masters of `{}` do not match", base.name));
        }
        let rows: Vec<Vec<f64>> = drawn.iter().map(|paths| paths.iter().flat_map(|p| p.from_start().flat_map(|n| [n.x, n.y])).collect()).collect();
        let values = sources.model.interpolate(&sources.at, &rows).map_err(|e| format!("`{}` cannot be interpolated: {e}", base.name))?;
        let mut out = drawn.into_iter().next().unwrap_or_default();
        let nodes = out.iter_mut().flat_map(Path::from_start_mut);
        for (n, &[x, y]) in nodes.zip(values.as_chunks::<2>().0) {
            (n.x, n.y) = (x, y);
        }
        Ok(out)
    }

    /// Appends the paths of `layer`, moved and stroked as `place` says.
    fn layer(&mut self, layer: &Layer, place: Place, depth: usize, out: &mut Vec<Path>) -> Result<(), String> {
        self.count(crate::attach::fitting_cost(self.font, layer));
        let fitted = fitted(self.font, layer);
        self.shapes(fitted.as_deref().unwrap_or(&layer.shapes), place, &layer.master, depth, out)
    }

    fn shapes(&mut self, shapes: &[Shape], place: Place, master: &str, depth: usize, out: &mut Vec<Path>) -> Result<(), String> {
        let kept = crate::kept_outline::kept_shapes(self.font, master, shapes, place.affine, place.thick);
        for shape in kept.as_ref().map_or(shapes, |(kept, _)| kept) {
            self.shape(shape, place, master, depth, out)?;
        }
        Ok(())
    }

    fn shape(&mut self, shape: &Shape, Place { affine, pen, thick }: Place, master: &str, depth: usize, out: &mut Vec<Path>) -> Result<(), String> {
        self.count(1);
        match shape {
            Shape::Path(path) => {
                self.count(path.nodes.len());
                self.nodes_left = self.nodes_left.checked_sub(path.nodes.len()).ok_or_else(|| "the drawing would hold too many nodes".to_string())?;
                let mut path = path.resolved().into_owned();
                for n in &mut path.nodes {
                    let at = affine * Point::new(n.x, n.y);
                    (n.x, n.y) = (at.x, at.y);
                }
                if !path.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
                    return Err("the drawing lies beyond the coordinate limit".into());
                }
                place_stroke(&mut path, pen);
                if affine.determinant() < 0.0 {
                    turn_stroked(&mut path);
                }
                out.push(path);
                Ok(())
            }
            Shape::Component(inner) => {
                let thick = thick * inner.outline_pen();
                let mut inner = inner.clone();
                if affine != Affine::IDENTITY {
                    inner.take_out_of(affine, pen);
                }
                self.component(&inner, thick, master, depth + 1, out)
            }
            Shape::Image(_) | Shape::Raw(_) => Ok(()),
        }
    }
}

/// Why a glyph cannot be interpolated at a location ([`LocationSources::of`]).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LocationError {
    /// The glyph has more sources than are read. Unlike the other cases this says nothing about its layers fitting together.
    #[error("`{glyph}` has layers at more than {limit} locations", limit = MAX_LOCATION_SOURCES)]
    TooManyLocations { glyph: String },
    #[error("{0}")]
    Unusable(String),
}

impl From<String> for LocationError {
    fn from(message: String) -> Self {
        Self::Unusable(message)
    }
}

/// The layers a glyph is interpolated from, with the variation model over their locations and
/// the wanted location in it.
pub struct LocationSources<'a> {
    /// The origin master's layer first, then the other master layers and the intermediate layers.
    pub layers: Vec<&'a Layer>,
    pub model: VariationModel,
    /// The wanted location, normalized for `model`.
    pub at: Vec<f64>,
}

/// The design location of the intermediate layer `layer`, one value per font axis: its
/// coordinates, an empty or unusable one taking its master's value. `None` for a layer without
/// coordinates or whose master is missing.
pub fn intermediate_location(font: &Font, layer: &Layer) -> Option<Vec<f64>> {
    let coords = &layer.info.attrs.coordinates;
    if coords.is_empty() || font.axes.len() > MAX_AXES {
        return None;
    }
    let master = font.master(&layer.master).ok()?;
    let own = |i: usize| coords.at_place(&font.axes, i).filter(|v| v.is_finite());
    Some((0..font.axes.len()).map(|i| own(i).unwrap_or_else(|| master.location.design(&font.axes, i))).collect())
}

impl<'a> LocationSources<'a> {
    /// The sources of `base` and the location `location` (axis tag to design value) in them; an
    /// axis `location` does not name takes the value of the master `master`.
    pub fn of(font: &Font, base: &'a Glyph, location: &BTreeMap<String, f64>, master: &str) -> Result<Self, LocationError> {
        let count = font.axes.len();
        if count > MAX_AXES {
            return Err(format!("the font has more than {MAX_AXES} axes").into());
        }
        let place = |m: &crate::Master| (0..count).map(|i| m.location.design(&font.axes, i)).collect::<Vec<f64>>();
        let origin = axes::origin(font).ok_or_else(|| "the font has no masters".to_string())?;
        let home = font.master(master).unwrap_or(origin);
        let masters: Vec<(&str, Vec<f64>)> = font.masters.iter().map(|m| (m.id.as_str(), place(m))).collect();
        // The origin's layer first: its paths give the result its nodes' kinds.
        let mut found: Vec<(&'a Layer, Vec<f64>)> = Vec::new();
        let mut too_many = false;
        let mut add = |layer: &'a Layer, at: Vec<f64>| {
            if found.iter().any(|(_, l)| *l == at) {
                return;
            }
            if found.len() < MAX_LOCATION_SOURCES {
                found.push((layer, at));
            } else {
                too_many = true;
            }
        };
        let no_layer = || format!("`{}` has no layer for master `{}`", base.name, font.master_label(origin));
        add(base.layer(&origin.id).ok_or_else(no_layer)?, place(origin));
        for (id, at) in &masters {
            if let Some(layer) = base.layer(id) {
                add(layer, at.clone());
            }
        }
        for layer in base.layers.iter().filter(|l| !l.is_master_layer() && is_outline_layer(l) && l.info.attrs.axis_rules.is_empty()) {
            let Some(at) = intermediate_location(font, layer) else { continue };
            add(layer, at);
        }
        // Drawn from some of its layers only, the glyph would have another shape.
        if too_many {
            return Err(LocationError::TooManyLocations { glyph: base.name.clone() });
        }
        let default = place(origin);
        let wanted: Vec<f64> = place(home)
            .into_iter()
            .enumerate()
            .map(|(i, v)| font.axes.get(i).and_then(|a| location.get(&a.tag)).copied().filter(|v| in_range(*v)).unwrap_or(v))
            .collect();
        // Each axis runs from −1 at its lowest source to 1 at its highest, 0 at the origin.
        let range = |i: usize| {
            let values = || found.iter().filter_map(move |(_, l)| l.get(i).copied());
            (values().fold(f64::INFINITY, f64::min), values().fold(f64::NEG_INFINITY, f64::max))
        };
        let ranges: Vec<(f64, f64)> = (0..count).map(range).collect();
        let normalized = |at: &[f64]| -> Result<Vec<f64>, String> {
            at.iter()
                .zip(&ranges)
                .zip(&default)
                .map(|((v, (low, high)), d)| normalize_value(*v, *low, *d, *high, true).filter(|v| v.is_finite()))
                .collect::<Option<Vec<f64>>>()
                .ok_or_else(|| "a location is not a usable number".to_string())
        };
        let locations = found.iter().map(|(_, l)| normalized(l)).collect::<Result<Vec<_>, _>>()?;
        let model = VariationModel::new(&locations, true).map_err(|e| format!("`{}` cannot be interpolated: {e}", base.name))?;
        Ok(Self { at: normalized(&wanted)?, layers: found.into_iter().map(|(l, _)| l).collect(), model })
    }
}

/// Whether `layer` holds an outline drawing: not a colour, SVG, bitmap or smart-glyph pole layer.
pub fn is_outline_layer(layer: &Layer) -> bool {
    let a = &layer.info.attrs;
    a.color_palette.is_none() && !a.full_color && !a.svg && a.sbix_size.is_none() && a.smart_poles.is_empty()
}

#[cfg(test)]
#[path = "pinned_tests.rs"]
mod tests;
