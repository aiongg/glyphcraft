//! Why the drawings of a glyph don't match: one cause for each drawing that differs, for every place that names it
//! (`causes` in the reply of `interpolation.checkCompatibility`).
//!
//! The comparison node by node says "other kinds of nodes" of a path that only begins elsewhere or runs the other way.
//! Here whole shapes are compared, one [`Kind`] after the other, over all drawings of the glyph at once: the drawing that
//! differs from most of the others is at fault. The way a path runs is read from its area.
//!
//! A repair is given only where it was tried and settles that cause without a new drawing. Its steps name the drawing they
//! change and carry `matchLayers: false`, for a window that sends other changes to every master.

use std::cell::OnceCell;
use std::cmp::Reverse;

use glyphcraft_audit::{Leaders, StartPoint};
use glyphcraft_components::align;
use glyphcraft_fontinfo::target;
use glyphcraft_geom::{PathEl, Shape as _};
use glyphcraft_interp::astray::{Astray, AstrayPath};
use glyphcraft_interp::compat::{Crossing, Mismatch, MismatchKind};
use glyphcraft_interp::instance::{interpolate_layer, is_drawn, options_for, source_weights};
use glyphcraft_interp::{Designspace, GlyphSources, InterpOptions, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Path, Shape};
use glyphcraft_pathops::Contour;
use glyphcraft_pathops::weight::{self, Flaw};
use serde_json::{Map, Value, json};

use super::layer_display::resolved;
use super::match_masters::{compatible, match_layer};
use super::stem_filters::layer_contours;

/// A closed path with less area than this, in square units, runs neither way.
const MIN_AREA: f64 = 1.0;
/// The part of its area that a path has to lose in a style before the style counts as broken.
const LEAST_LOST: f64 = 0.15;
/// Most work on the flaws of one drawing, in the units of [`weight::flaws`].
const MAX_FLAW_WORK: usize = 100_000_000;

/// What differs, in the order in which it is said and repaired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Nothing is drawn.
    Empty,
    /// Paths here, components there.
    Kinds,
    /// Other components, or another number of them.
    Components,
    /// Another number of paths.
    Paths,
    /// The same shapes in another order.
    Order,
    /// A path with another number of nodes.
    Nodes,
    /// As many nodes, some of another kind: a line against a curve, or an open path against a closed one.
    Types,
    /// A path runs the other way.
    Direction,
    /// A path begins at another node.
    Start,
    /// The drawings match, and this one crosses itself, has closed up or has a handle that points back, where the others do
    /// not.
    Broken,
    /// Other anchors.
    Anchors,
    /// What the comparison says, for the rest.
    Other,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Empty => "empty",
            Kind::Kinds => "kinds",
            Kind::Components => "components",
            Kind::Paths => "paths",
            Kind::Order => "order",
            Kind::Nodes => "nodes",
            Kind::Types => "types",
            Kind::Direction => "direction",
            Kind::Start => "start",
            Kind::Broken => "broken",
            Kind::Anchors => "anchors",
            Kind::Other => "other",
        }
    }
}

/// A drawing that differs from another, and whether most of the drawings are like that other one.
#[derive(Clone, Copy)]
struct Apart<'a> {
    layer: &'a Layer,
    against: &'a Layer,
    majority: bool,
}

/// What the other comparisons found of the glyph.
pub(super) struct Told<'a> {
    pub starts: &'a [StartPoint],
    pub crossings: &'a [Crossing],
    pub mismatches: &'a [Mismatch],
    /// The paths that an export warns of.
    pub astray: &'a [AstrayPath],
}

/// A style that becomes a file, and where it is calculated.
struct Style {
    index: usize,
    name: String,
    designspace: Designspace,
    location: Location,
    options: InterpOptions,
}

/// The styles of a font, read when the first glyph asks for them.
#[derive(Default)]
pub(super) struct Styles(OnceCell<Vec<Style>>);

impl Styles {
    fn of(&self, font: &Font) -> &[Style] {
        self.0.get_or_init(|| {
            let calculated = font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none() && i.exports);
            let one = |(index, instance): (usize, &glyphcraft_model::Instance)| {
                let (designspace, _) = Designspace::for_static(font, &instance.location.in_order(&font.axes)).ok()?;
                let location = designspace.instance_location(font, index).ok()?;
                let name = target::instance_name(instance).to_string();
                Some(Style { index, name, designspace, location, options: options_for(font, index).ok()? })
            };
            calculated.filter_map(one).collect()
        })
    }

    /// The styles in which a path of `glyph` loses area against its drawings: `shape`, or any path. A path that is a mean of
    /// drawings has about the mean of their sizes; one that folds between them has less.
    fn broken(&self, font: &Font, glyph: &Glyph, shape: Option<usize>) -> Vec<Value> {
        let mut out = Vec::new();
        for style in self.of(font) {
            let Ok(sources) = GlyphSources::of(font, &style.designspace, &glyph.name) else { continue };
            let Ok(weights) = source_weights(font, &sources, &style.location, &style.options) else { continue };
            let Ok(drawn) = interpolate_layer(font, &sources, &style.location, &style.options) else { continue };
            let lost = |(i, path): (usize, &Path)| -> Option<f64> {
                let mean = weights.iter().map(|(id, part)| {
                    let layer = glyph.layers.iter().find(|l| l.id == *id)?;
                    let Some(Shape::Path(path)) = layer.shapes.get(i) else { return None };
                    Some(signed_area(path)?.abs().sqrt() * part)
                });
                let whole = mean.sum::<Option<f64>>().filter(|side| *side > 0.0)?.powi(2);
                (whole >= MIN_AREA).then(|| 1.0 - signed_area(path).unwrap_or(0.0).abs() / whole)
            };
            let worst = paths(&drawn).filter(|(i, _)| shape.is_none_or(|s| s == *i)).filter_map(lost).fold(0.0, f64::max);
            if worst >= LEAST_LOST {
                out.push(json!({"index": style.index, "name": style.name, "lost": (worst.min(1.0) * 100.0).round() / 100.0}));
            }
        }
        out
    }
}

/// The causes of `glyph`, the one to show and to repair first at the front; none when its drawings match.
pub(super) fn causes(font: &Font, data: &GlyphData, leaders: &Leaders<'_>, glyph: &Glyph, told: &Told<'_>, styles: &Styles) -> Vec<Value> {
    let mut found: Vec<(Kind, Value)> = Vec::new();
    let row = leaders.compared(glyph);
    for group in groups(leaders, glyph) {
        of_group(font, data, glyph, group, &row, told, &mut found);
    }
    if found.is_empty() && told.mismatches.is_empty() {
        for group in groups(leaders, glyph) {
            found.extend(broken(font, data, glyph, &group));
        }
    }
    for (kind, value) in &mut found {
        let stops = value.get("stops") == Some(&Value::Bool(true));
        if !stops && matches!(kind, Kind::Order | Kind::Direction | Kind::Start) {
            let shape = value.get("shape").and_then(Value::as_u64).and_then(|s| usize::try_from(s).ok());
            let breaks = styles.broken(font, glyph, shape);
            if let Some(value) = value.as_object_mut().filter(|_| !breaks.is_empty()) {
                value.insert("breaks".into(), Value::Array(breaks));
            }
        }
    }
    // A cause that keeps the glyph from being calculated comes before one that does not.
    found.sort_by_key(|(kind, value)| (Reverse(value.get("stops") == Some(&Value::Bool(true))), *kind));
    let anchors = |kind: &MismatchKind| matches!(kind, MismatchKind::AnchorCount { .. } | MismatchKind::AnchorName { .. });
    for m in told.mismatches {
        let own = |id: &str| glyph.layers.iter().find(|l| l.id == id);
        let (Some(against), Some(layer)) = (own(&m.layer_a), own(&m.layer_b)) else { continue };
        let is = |key: &str, id: &str| found.iter().any(|(_, v)| v.get(key).and_then(Value::as_str) == Some(id));
        let named = is("layer", &layer.id) || is("layer", &against.id);
        let (kind, name) = match &m.kind {
            MismatchKind::AnchorName { name } => (Kind::Anchors, Some(name.clone())),
            kind if anchors(kind) => (Kind::Anchors, None),
            // Said already in better words.
            _ if named => continue,
            _ => (Kind::Other, None),
        };
        let mut value = written(font, data, glyph, kind, Apart { layer, against, majority: false }, Extra { name, ..Extra::default() });
        if let Some(value) = value.as_object_mut() {
            value.insert("stops".into(), json!(kind == Kind::Other));
            value.insert("message".into(), json!(m.to_string()));
        }
        found.push((kind, value));
    }
    // What keeps a part from being drawn comes first: nothing about the outlines can be judged without it.
    unpoled(font, glyph).into_iter().chain(found.into_iter().map(|(_, value)| value)).collect()
}

/// A cause for each master in which a smart part of `glyph` has no drawings for its properties.
fn unpoled(font: &Font, glyph: &Glyph) -> Vec<Value> {
    let mut out = Vec::new();
    for (part, lacking) in glyphcraft_model::smart::parts_without_poles(font, glyph) {
        let has = font.masters.iter().filter(|m| !lacking.contains(&m.id.as_str())).find_map(|m| glyph.layer(&m.id));
        for master in font.masters.iter().filter(|m| lacking.contains(&m.id.as_str())) {
            let Some(layer) = glyph.layer(&master.id) else { continue };
            out.push(json!({
                "cause": "smart",
                "layer": layer.id,
                "against": has.unwrap_or(layer).id,
                "majority": true,
                "stops": true,
                "name": part,
                "message": format!("{} has no drawings for the properties of {part}", master.name),
            }));
        }
    }
    out
}

/// The master and intermediate layers of `glyph` that are compared with each other, the one the others follow first.
fn groups<'a>(leaders: &'a Leaders<'_>, glyph: &'a Glyph) -> Vec<Vec<&'a Layer>> {
    let mut out: Vec<Vec<&Layer>> = Vec::new();
    for (layer, lead) in leaders.of(glyph) {
        match out.iter_mut().find(|group| group.first().is_some_and(|first| first.id == lead.id)) {
            Some(group) => group.push(layer),
            None => out.push(vec![lead, layer]),
        }
    }
    out
}

/// The layers whose `key` differs from the one that most of `layers` have. Of several that are as frequent the first counts.
fn apart<'a, K: PartialEq>(layers: &[&'a Layer], key: impl Fn(&Layer) -> K) -> Vec<Apart<'a>> {
    let keys: Vec<K> = layers.iter().map(|layer| key(layer)).collect();
    let mut most: Option<(usize, usize)> = None;
    for (i, key) in keys.iter().enumerate() {
        let count = keys.iter().filter(|other| *other == key).count();
        if most.is_none_or(|(_, best)| count > best) {
            most = Some((i, count));
        }
    }
    let Some((rest, count)) = most else { return Vec::new() };
    let (Some(&against), Some(usual)) = (layers.get(rest), keys.get(rest)) else { return Vec::new() };
    let majority = count * 2 > layers.len();
    layers.iter().zip(&keys).filter(|(_, key)| *key != usual).map(|(&layer, _)| Apart { layer, against, majority }).collect()
}

/// What a comparison of each layer with the first one found (`pairs`: the layer, and what it found there). Where all the
/// others differ from the first, the first is the one at fault.
fn voted<'a, T: Copy>(layers: &[&'a Layer], pairs: &[(&'a Layer, &'a Layer, T)]) -> Vec<(Apart<'a>, T)> {
    let all = pairs.len() > 1 && pairs.len() + 1 == layers.len();
    if let Some(&(other, lead, what)) = pairs.first().filter(|(_, lead, _)| all && pairs.iter().all(|(_, l, _)| l.id == lead.id)) {
        return vec![(Apart { layer: lead, against: other, majority: true }, what)];
    }
    let majority = (layers.len() - pairs.len().min(layers.len())) * 2 > layers.len();
    pairs.iter().map(|&(layer, against, what)| (Apart { layer, against, majority }, what)).collect()
}

fn paths(layer: &Layer) -> impl Iterator<Item = (usize, &Path)> {
    layer.shapes.iter().enumerate().filter_map(|(i, shape)| if let Shape::Path(path) = shape { Some((i, path)) } else { None })
}

fn parts(layer: &Layer) -> Vec<&str> {
    let mut out: Vec<&str> =
        layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None }).collect();
    out.sort_unstable();
    out
}

/// A path as a whole: whether it is closed, its nodes, and how many of them are lines, curves, quadratic curves, handles.
type Built = (bool, usize, [usize; 4]);

fn built(path: &Path) -> Built {
    let mut kinds = [0usize; 4];
    for node in path.from_start().skip(usize::from(!path.closed)) {
        let [line, curve, quadratic, handle] = &mut kinds;
        *match node.kind {
            NodeKind::Line => line,
            NodeKind::Curve => curve,
            NodeKind::QCurve => quadratic,
            NodeKind::OffCurve => handle,
        } += 1;
    }
    (path.closed, path.nodes.len(), kinds)
}

/// The area a closed path encloses, less than nothing for one that runs clockwise.
fn signed_area(path: &Path) -> Option<f64> {
    Some(path.closed.then(|| path.to_bez().ok()).flatten()?.area()).filter(|area| area.is_finite())
}

/// Whether the path runs counter-clockwise; `None` for one that encloses nothing.
fn counter_clockwise(path: &Path) -> Option<bool> {
    signed_area(path).filter(|area| area.abs() >= MIN_AREA).map(|area| area > 0.0)
}

/// The drawings of `group`, which match, that have a flaw the others do not have. A drawing the app or a person broke can
/// match the others node by node.
fn broken(font: &Font, data: &GlyphData, glyph: &Glyph, group: &[&Layer]) -> Vec<(Kind, Value)> {
    let Some((lead, others)) = group.split_first() else { return Vec::new() };
    let (of_lead, slots, _) = layer_contours(&lead.resolved());
    if of_lead.is_empty() {
        return Vec::new();
    }
    let em = f64::from(font.units_per_em);
    let flaw = |from: &[Contour], to: &[Contour]| -> Option<(usize, &'static str)> {
        let found = weight::flaws(from, to, em, &mut { MAX_FLAW_WORK }).ok()?;
        let one = found.iter().find_map(|flaw| match flaw {
            Flaw::Crosses(c) => Some((*c, "crosses")),
            Flaw::Closed(c) => Some((*c, "closed")),
            Flaw::Turned(_) | Flaw::Touch(..) => None,
        });
        let back = |(a, b): (&Contour, &Contour)| weight::turned_back(a, b).unwrap_or(false);
        let (c, how) = one.or_else(|| from.iter().zip(to).position(back).map(|c| (c, "handle")))?;
        Some((*slots.get(c)?, how))
    };
    let entry = |layer: &Layer, against: &Layer, (shape, how): (usize, &str)| {
        let apart = Apart { layer, against, majority: group.len() > 2 };
        let mut value = written(font, data, glyph, Kind::Broken, apart, Extra { shape: Some(shape), ..Extra::default() });
        if let Some(value) = value.as_object_mut() {
            value.insert("how".into(), json!(how));
        }
        (Kind::Broken, value)
    };
    let others: Vec<(&Layer, Vec<Contour>)> = others.iter().map(|layer| (*layer, layer_contours(&layer.resolved()).0)).collect();
    // What the first has against every other one is its own.
    let own: Vec<_> = others.iter().map_while(|(layer, drawn)| Some((*layer, flaw(drawn, &of_lead)?))).collect();
    if let Some((against, what)) = own.first().filter(|_| own.len() == others.len()) {
        return vec![entry(lead, against, *what)];
    }
    others.iter().filter_map(|(layer, drawn)| Some(entry(layer, lead, flaw(&of_lead, drawn)?))).collect()
}

/// The shape of `layer` where `of` differs from the path at the same place in `against`.
fn first_apart<K: PartialEq>(layer: &Layer, against: &Layer, of: impl Fn(&Path) -> K) -> Option<usize> {
    paths(layer).zip(paths(against)).find(|((_, a), (_, b))| of(a) != of(b)).map(|((shape, _), _)| shape)
}

/// The most paths of which [`changed_places`] looks for the order.
const MAX_PLACED: usize = 64;

/// Where the paths of `layer`, each taken for the one of `against` that it is nearest to in place and size, run and are
/// built like those: the first shape of `layer` out of place, and the order of its shapes that puts them right.
fn changed_places(against: &Layer, layer: &Layer) -> Option<(usize, Vec<usize>)> {
    let bounds = |path: &Path| {
        path.nodes.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |[x0, y0, x1, y1], n| {
            [x0.min(n.x), y0.min(n.y), x1.max(n.x), y1.max(n.y)]
        })
    };
    let (there, here): (Vec<_>, Vec<_>) = (paths(against).collect(), paths(layer).collect());
    if there.len() != here.len() || here.len() > MAX_PLACED {
        return None;
    }
    let mut free: Vec<(usize, &Path)> = here.clone();
    let mut order: Vec<usize> = (0..layer.shapes.len()).collect();
    let mut first = None;
    for ((_, wanted), (at, _)) in there.iter().zip(&here) {
        let box_a = bounds(wanted);
        let far = |path: &Path| bounds(path).iter().zip(&box_a).map(|(a, b)| (a - b).abs()).sum::<f64>();
        let nearest = free.iter().enumerate().min_by(|(_, a), (_, b)| far(a.1).total_cmp(&far(b.1)))?.0;
        let (from, path) = free.remove(nearest);
        if built(path) != built(wanted) || counter_clockwise(path) != counter_clockwise(wanted) {
            return None;
        }
        *order.get_mut(*at)? = from;
        if from != *at && first.is_none() {
            first = Some(from);
        }
    }
    Some((first?, order))
}

/// What an entry says beside its cause and the two drawings.
#[derive(Default)]
struct Extra {
    shape: Option<usize>,
    /// How many paths, components or nodes there are, and how many in the others.
    counts: Option<(usize, usize)>,
    /// A component or an anchor.
    name: Option<String>,
    /// The order in which the shapes of the layer match, where only that is wrong.
    order: Option<Vec<usize>>,
}

fn of_group<'a>(
    font: &Font,
    data: &GlyphData,
    glyph: &'a Glyph,
    group: Vec<&'a Layer>,
    row: &[(&'a Layer, Option<&'a Layer>)],
    told: &Told<'_>,
    out: &mut Vec<(Kind, Value)>,
) {
    // A drawing is looked at until something is found: what comes after can only be told once that is repaired.
    let mut left = group;
    let mut add = |left: &mut Vec<&'a Layer>, kind: Kind, found: Vec<(Apart<'a>, Extra)>| {
        left.retain(|layer| !found.iter().any(|(apart, _)| apart.layer.id == layer.id));
        out.extend(found.into_iter().map(|(apart, extra)| (kind, written(font, data, glyph, kind, apart, extra))));
    };

    if let Some(against) = left.iter().copied().find(|layer| is_drawn(layer)) {
        let empty = left.iter().copied().filter(|layer| !is_drawn(layer)).map(|layer| (Apart { layer, against, majority: true }, Extra::default()));
        let empty = empty.collect();
        add(&mut left, Kind::Empty, empty);
    } else {
        return;
    }

    let only_parts = |layer: &Layer| paths(layer).next().is_none();
    let pure: Vec<&Layer> = left.iter().copied().filter(|layer| only_parts(layer) || parts(layer).is_empty()).collect();
    let kinds = apart(&pure, only_parts).into_iter().map(|apart| (apart, Extra::default())).collect();
    add(&mut left, Kind::Kinds, kinds);

    let owned = |layer: &Layer| parts(layer).into_iter().map(str::to_string).collect::<Vec<_>>();
    let found = apart(&left, owned).into_iter().map(|apart| {
        let (own, others) = (parts(apart.layer), parts(apart.against));
        let name = lacks(&own, &others).or_else(|| lacks(&others, &own)).map(str::to_string);
        (apart, Extra { counts: Some((own.len(), others.len())), name, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Components, found);

    let count = |layer: &Layer| paths(layer).count();
    let found =
        apart(&left, count).into_iter().map(|apart| (apart, Extra { counts: Some((count(apart.layer), count(apart.against))), ..Extra::default() }));
    let found = found.collect();
    add(&mut left, Kind::Paths, found);

    // Which shapes there are, before the order they stand in.
    let nodes = |layer: &Layer| {
        let mut out: Vec<usize> = paths(layer).map(|(_, path)| path.nodes.len()).collect();
        out.sort_unstable();
        out
    };
    let found = apart(&left, nodes).into_iter().map(|apart| {
        let shape = first_apart(apart.layer, apart.against, |path| path.nodes.len());
        let counts = paths(apart.layer).zip(paths(apart.against)).map(|((_, a), (_, b))| (a.nodes.len(), b.nodes.len())).find(|(a, b)| a != b);
        (apart, Extra { shape, counts, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Nodes, found);

    let all_built = |layer: &Layer| {
        let mut out: Vec<Built> = paths(layer).map(|(_, path)| built(path)).collect();
        out.sort_unstable();
        out
    };
    let types = |apart: Apart<'a>| (apart, Extra { shape: first_apart(apart.layer, apart.against, built), ..Extra::default() });
    let found = apart(&left, all_built).into_iter().map(types).collect();
    add(&mut left, Kind::Types, found);

    let in_order = |layer: &Layer| -> Vec<(Option<Built>, Option<String>)> {
        let one = |shape: &Shape| match shape {
            Shape::Path(path) => Some((Some(built(path)), None)),
            Shape::Component(c) => Some((None, Some(c.glyph.clone()))),
            _ => None,
        };
        layer.shapes.iter().filter_map(one).collect()
    };
    let found = apart(&left, in_order).into_iter().map(|apart| (apart, Extra::default())).collect();
    add(&mut left, Kind::Order, found);
    // Shapes that are built alike and stand crosswise.
    let own = |left: &[&'a Layer], id: &str| left.iter().copied().find(|layer| layer.id == id);
    let pairs: Vec<_> =
        told.crossings.iter().filter_map(|c| Some((own(&left, &c.layer_b)?, own(&left, &c.layer_a)?, (c.shape_b, c.order.as_slice())))).collect();
    let crossed = |(apart, (shape, order)): (Apart<'a>, (usize, &[usize]))| {
        // The order was found for the layer that was compared, not for the one it was compared with.
        let own = pairs.iter().any(|(layer, ..)| layer.id == apart.layer.id);
        (apart, Extra { shape: own.then_some(shape), order: own.then(|| order.to_vec()), ..Extra::default() })
    };
    let found = voted(&left, &pairs).into_iter().map(crossed).collect();
    add(&mut left, Kind::Order, found);
    let ways = |layer: &Layer| paths(layer).map(|(_, path)| counter_clockwise(path)).collect::<Vec<_>>();
    // An outline and a counter that changed places turn other ways, which is not a way they run wrong.
    let found = apart(&left, ways).into_iter().filter_map(|apart| {
        let (shape, order) = changed_places(apart.against, apart.layer)?;
        Some((apart, Extra { shape: Some(shape), order: Some(order), ..Extra::default() }))
    });
    let found = found.collect();
    add(&mut left, Kind::Order, found);

    let found = apart(&left, ways).into_iter().map(|apart| {
        let shape = first_apart(apart.layer, apart.against, counter_clockwise);
        (apart, Extra { shape, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Direction, found);

    // The kinds of the nodes, one after the other from where the path begins.
    let sequence = |path: &Path| path.from_start().map(|node| node.kind).collect::<Vec<_>>();
    let sequences = |layer: &Layer| paths(layer).map(|(_, path)| sequence(path)).collect::<Vec<_>>();
    let (begin, differ): (Vec<_>, Vec<_>) = apart(&left, sequences)
        .into_iter()
        .map(|apart| (apart, Extra { shape: first_apart(apart.layer, apart.against, sequence), ..Extra::default() }))
        .partition(|(apart, _)| paths(apart.layer).zip(paths(apart.against)).all(|((_, a), (_, b))| turned(&sequence(a), &sequence(b))));
    add(&mut left, Kind::Types, differ);
    add(&mut left, Kind::Start, begin);
    let begun = |(apart, shape): (Apart<'a>, usize)| -> (Apart<'a>, Extra) { (apart, Extra { shape: Some(shape), ..Extra::default() }) };
    let found: Vec<_> = begun_apart(&left, row, told.starts).into_iter().map(begun).collect();
    add(&mut left, Kind::Start, found);
    // What only an export finds: a path that folds on the way to another drawing, wherever the others say it begins.
    let mut folds: Vec<(Apart<'a>, usize)> = Vec::new();
    for path in told.astray.iter().filter(|path| path.how == Astray::Elsewhere) {
        if let (Some(layer), Some(against)) = (own(&left, &path.layer_b), own(&left, &path.layer_a))
            && let Some((shape, _)) = layer.shapes.iter().enumerate().filter(|(_, s)| !matches!(s, Shape::Image(_))).nth(path.shape)
            && !folds.iter().any(|(apart, _)| apart.layer.id == layer.id)
        {
            folds.push((Apart { layer, against, majority: left.len() > 2 }, shape));
        }
    }
    // Two drawings that were told apart above are said once.
    if !told.starts.iter().any(|start| !start.reverse && start.node.is_some()) {
        add(&mut left, Kind::Start, folds.into_iter().map(begun).collect());
    }
}

/// The layers in which a path begins elsewhere than in most, each with one of those and the path. `starts` compares a layer
/// with the one before it (`row`): where only the second of three begins elsewhere, it names the second and the third. The
/// steps from start to start are added up along the row, so the third begins where the first does.
fn begun_apart<'a>(layers: &[&'a Layer], row: &[(&Layer, Option<&Layer>)], starts: &[StartPoint]) -> Vec<(Apart<'a>, usize)> {
    let mut out: Vec<(Apart<'a>, usize)> = Vec::new();
    let mut shapes: Vec<usize> = starts.iter().filter(|start| !start.reverse).map(|start| start.shape).collect();
    shapes.sort_unstable();
    shapes.dedup();
    for shape in shapes {
        let mut begins: Vec<(&str, usize)> = Vec::new();
        let step = |layer: &Layer| {
            let start = starts.iter().find(|start| !start.reverse && start.shape == shape && start.layer_b == layer.id)?;
            let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
            let by = path.indices_from_start().position(|node| Some(node) == start.node)?;
            Some((by, path.nodes.len()))
        };
        for (layer, before) in row {
            let before = before.and_then(|before| begins.iter().find(|(id, _)| *id == before.id)).map_or(0, |(_, at)| *at);
            let at = step(layer).map_or(before, |(by, nodes)| before.saturating_add(by).checked_rem(nodes).unwrap_or(0));
            begins.push((layer.id.as_str(), at));
        }
        let at = |layer: &Layer| begins.iter().find(|(id, _)| *id == layer.id).map_or(0, |(_, at)| *at);
        for apart in apart(layers, at) {
            if !out.iter().any(|(other, _)| other.layer.id == apart.layer.id) {
                out.push((apart, shape));
            }
        }
    }
    out
}

/// Whether `b` is `a` begun at another place.
fn turned(a: &[NodeKind], b: &[NodeKind]) -> bool {
    // As many places as the audit tries for a start.
    const MOST: usize = 2_000;
    a.len() == b.len() && a.len() <= MOST && (a.is_empty() || (0..a.len()).any(|by| a.iter().cycle().skip(by).zip(b).all(|(a, b)| a == b)))
}

/// The first of `others` that `own` has fewer of; both are sorted.
fn lacks<'s>(own: &[&'s str], others: &[&'s str]) -> Option<&'s str> {
    let count = |list: &[&str], name: &str| list.iter().filter(|n| **n == name).count();
    others.iter().copied().find(|name| count(own, name) < count(others, name))
}

fn written(font: &Font, data: &GlyphData, glyph: &Glyph, kind: Kind, apart: Apart<'_>, extra: Extra) -> Value {
    let Apart { layer, against, majority } = apart;
    let mut out = Map::new();
    out.insert("cause".into(), json!(kind.name()));
    out.insert("layer".into(), json!(layer.id));
    out.insert("against".into(), json!(against.id));
    out.insert("majority".into(), json!(majority));
    out.insert("stops".into(), json!(!compatible(against, layer)));
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    };
    put("shape", extra.shape.map(|shape| json!(shape)));
    put("count", extra.counts.map(|(own, _)| json!(own)));
    put("others", extra.counts.map(|(_, others)| json!(others)));
    put("name", extra.name.map(|name| json!(name)));
    if let Some(shape) = extra.shape.filter(|_| kind == Kind::Start) {
        let nth = paths(layer).position(|(own, _)| own == shape);
        put("begin", nth.and_then(|nth| begin(layer, against, nth)).map(|node| json!(node)));
        if !majority {
            put("beginAgainst", nth.and_then(|nth| begin(against, layer, nth)).map(|node| json!(node)));
        }
    }
    if glyph.info.locked {
        return Value::Object(out);
    }
    let ordered = extra.order.map(|order| vec![step("glyph.setShapeOrder", json!({ "glyph": glyph.name, "layer": layer.id, "order": order }))]);
    put("repair", ordered.or_else(|| repair(font, data, glyph, kind, layer, against)).map(Value::Array));
    if !majority {
        put("repairAgainst", repair(font, data, glyph, kind, against, layer).map(Value::Array));
    }
    Value::Object(out)
}

/// The node of path `nth` of `layer` at which that path begins in `against`.
fn begin(layer: &Layer, against: &Layer, nth: usize) -> Option<usize> {
    let there = Layer { shapes: match_layer(against, layer).ok()??, ..layer.clone() };
    let (now, then) = (paths(layer).nth(nth)?.1, paths(&there).nth(nth)?.1);
    let start = then.nodes.get(then.start())?;
    now.nodes.iter().position(|node| node.on_curve() && (node.x, node.y) == (start.x, start.y))
}

fn step(command: &str, mut params: Value) -> Value {
    if let Some(params) = params.as_object_mut() {
        params.insert("matchLayers".into(), json!(false));
    }
    json!({ "command": command, "params": params })
}

/// The steps that make `layer` like `against` where the cause is `kind`; `None` where somebody has to draw, or where it is
/// not certain.
fn repair(font: &Font, data: &GlyphData, glyph: &Glyph, kind: Kind, layer: &Layer, against: &Layer) -> Option<Vec<Value>> {
    let name = glyph.name.as_str();
    match kind {
        Kind::Empty if !is_drawn(layer) => {
            Some(vec![step("edit.copyLayerToLayer", json!({ "glyphs": [name], "from": against.id, "to": layer.id, "mode": "replace" }))])
        }
        Kind::Kinds => {
            // Both ways the components become paths; that helps only when these are built like the paths of the others.
            let drawn = |layer: &Layer| subpaths(font, layer);
            if drawn(layer) != drawn(against) {
                return None;
            }
            let of_parts =
                glyph.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()).filter(|l| !parts(l).is_empty());
            Some(of_parts.map(|l| step("glyph.decomposeGlyph", json!({ "glyph": name, "layer": l.id }))).collect())
        }
        Kind::Components => {
            let (own, others) = (parts(layer), parts(against));
            let one = lacks(&own, &others).filter(|_| own.len() + 1 == others.len() && lacks(&others, &own).is_none())?;
            // Only a component that is put into its place by itself comes to stand where it belongs.
            let aligned = align::aligned_components(font, data, glyph, against);
            let is = |i: &usize| matches!(against.shapes.get(*i), Some(Shape::Component(c)) if c.glyph == one);
            aligned
                .iter()
                .any(|(i, _)| is(i))
                .then(|| vec![step("glyph.addComponent", json!({ "glyph": name, "layer": layer.id, "component": one }))])
        }
        Kind::Order | Kind::Direction | Kind::Start | Kind::Types => {
            let shapes = match_layer(against, layer).ok()??;
            let there = Layer { shapes, ..layer.clone() };
            let params = json!({ "glyph": name, "reference": against.id, "layers": [layer.id], "strong": true });
            compatible(against, &there).then(|| vec![step("glyph.matchMasters", params)])
        }
        _ => None,
    }
}

/// The pieces of each contour that `layer` draws, components resolved, by their kinds: lines, quadratic and cubic curves.
fn subpaths(font: &Font, layer: &Layer) -> Vec<[usize; 3]> {
    let mut out: Vec<[usize; 3]> = Vec::new();
    for element in resolved(font, &layer.shapes, &layer.master).elements() {
        if matches!(element, PathEl::MoveTo(_)) {
            out.push([0; 3]);
        }
        let Some([lines, quads, curves]) = out.last_mut() else { continue };
        match element {
            PathEl::LineTo(_) => *lines += 1,
            PathEl::QuadTo(..) => *quads += 1,
            PathEl::CurveTo(..) => *curves += 1,
            PathEl::MoveTo(_) | PathEl::ClosePath => {}
        }
    }
    out.sort_unstable();
    out
}
