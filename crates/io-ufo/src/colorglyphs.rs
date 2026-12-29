//! Full-colour layers whose shapes the colour layer list cannot name as they are: paths, several
//! shapes, and a master layer that is itself painted. glyphsLib (`builder/color_layers.py`,
//! Apache-2.0; see `NOTICE`) writes each such layer for ufo2ft as glyphs of the font, and this
//! module does the same, in both directions.
//!
//! | Model, per master | UFO |
//! |---|---|
//! | a full-colour layer of glyph `B` whose shapes are not one component | per run of consecutive shapes with the same fill (as the compiler merges them), a glyph `B.color<i>` in the default layer holding the run's shapes without their paint, and a `PaintGlyph` of it in `B`'s entry; `i` is the paint's position in the entry. Where a layer has several runs, the part `fullColorLayers` of the layer key of `B`'s master layer ([`crate::ownkeys`]) says how many paints of the entry each layer has |
//! | a master layer marked as full colour, with one fill | a `PaintGlyph` of `B` itself, first in its entry |
//! | a master layer marked as full colour, with any other runs | `B.color<i>` glyphs as above, first in the entry; `B` keeps its outline without paint, and the part `fullColorRuns` of its layer key says how many shapes each run has |
//!
//! The made glyphs have no code points, are not in `public.glyphOrder` and are numbered as glyphsLib
//! numbers them; a name already taken gets `.1`, `.2`… after it. The glyphs of a master layer's runs
//! have none of the identifiers of its shapes, which `B` has too. A run whose shapes have a stroke,
//! an invisible fill or a shape other than a path or component keeps its layer a UFO layer.
//!
//! The writer works on a copy of the font with these layers made into one-component layers and the
//! glyphs added ([`expand`]), which [`crate::colorkeys`] then writes. The reader, after typing the
//! list, folds them back ([`fold`]): a layer of one component of `B.color<i>` at position `i` takes
//! that glyph's shapes with its fill, and a `PaintGlyph` of `B` paints `B`'s master layer. Where
//! `fullColorRuns` is stated, the first paints of the entry become the fills of `B`'s master layer,
//! if their shapes are still that layer's ([`join`]). Where `fullColorLayers` is stated and its
//! numbers add up to the paints of the entry, the paints of each number become one layer
//! ([`join_layer`]); without it each paint is a layer of its own. The writer states both only where
//! the reader finds the runs again ([`records`]). The reader folds only where the writer gives back the
//! same layers and the same glyphs, and only glyphs nothing else uses (components, kerning, groups,
//! feature code, the rest of the list); the folded glyphs then leave the font. A glyph the UFO's
//! glyph order names stays. glyphsLib itself does not fold them when it reads a UFO.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_model::{Color, Component, Family, Font, Glyph, Gradient, Layer, MAX_GRADIENT_STOPS, PaletteEntry, Shape, ShapeAttrs};
use glyphcraft_plist::{Dict, Value};

use crate::colorkeys::{COLOR_LAYERS, DEFAULT_FILL, FULL_COLOR_NAME, MARK, Scope, as_read, transform_as_read};
use crate::glyphkeys::{array, synthetic_id};
use crate::ownkeys::{full_color_entry, full_color_runs};

/// The mark of a glyph [`expand`] made, in the copy the writer writes.
pub(crate) const GENERATED: &str = "colorLayerGlyph";
/// What a folded layer keeps of the glyph it was read from, for the writer to give it back: its
/// file name (`fileName`) and its UFO data and its layer's (`glyph`, `layer`). A master layer, and
/// another layer of several runs, has a list with one such record for each run, empty for the
/// component of a colour glyph.
const CARRY: &str = "colorLayerGlyph";
/// In the record ([`CARRY`]) of a run of a master layer: the file of the layer glyph spells its tags
/// as the master layer's file does.
const SPELLED: &str = "spelled";
/// Most runs one full-colour layer is split into.
pub(crate) const MAX_RUNS: usize = 1024;
/// Deepest plist value searched for a glyph name.
const MAX_SEARCH_DEPTH: usize = 32;
/// Longest word of feature code taken as a glyph name, in bytes; the feature syntax allows 63.
const MAX_WORD: usize = 255;

/// The fill one shape paints on a full-colour layer, as the compiler paints it.
#[derive(PartialEq)]
enum Look<'a> {
    Gradient(&'a Gradient),
    Color(Color),
}

/// The fill of `s` when the list can hold it: a path or component without a stroke whose fill is
/// visible (no fill colour and no gradient is the default grey).
fn look(s: &Shape) -> Option<(Look<'_>, &ShapeAttrs)> {
    let a = match s {
        Shape::Path(p) => &p.info.attrs,
        Shape::Component(c) => &c.info.attrs,
        Shape::Image(_) | Shape::Raw(_) => return None,
    };
    if a.stroke_width.is_some() {
        return None;
    }
    let look = match (&a.gradient, a.fill_color) {
        (Some(g), _) => {
            if g.stops.len() > MAX_GRADIENT_STOPS || !g.numbers().all(f64::is_finite) {
                return None;
            }
            Look::Gradient(g)
        }
        (None, Some(c)) => {
            let [_, _, _, alpha] = match c {
                Color::Rgba(v) if v.iter().all(|x| x.is_finite()) => v,
                Color::Palette { alpha, .. } if alpha.is_finite() => [0.0, 0.0, 0.0, alpha],
                _ => return None,
            };
            if alpha <= 0.0 {
                return None;
            }
            Look::Color(c)
        }
        (None, None) => Look::Color(Color::Rgba(DEFAULT_FILL)),
    };
    Some((look, a))
}

/// A run of a full-colour layer's shapes.
enum Run {
    /// Consecutive shapes with one fill: a fill colour or gradient, or neither for the default
    /// grey. One layer glyph holds them.
    Fill(Box<ShapeAttrs>, Vec<usize>),
    /// A component without paint of a glyph with full-colour layers (`coloured`), which paints
    /// that glyph's colour layers: a `PaintColrGlyph` of its own, as glyphsLib writes it.
    Colr(usize),
}

impl Run {
    /// How many shapes it has.
    fn len(&self) -> usize {
        match self {
            Run::Fill(_, shapes) => shapes.len(),
            Run::Colr(_) => 1,
        }
    }
}

/// The runs of `l`'s shapes; `None` when a shape cannot go to the list or there is none.
fn runs(l: &Layer, coloured: &dyn Fn(&str) -> bool) -> Option<Vec<Run>> {
    let mut out: Vec<(Option<Look<'_>>, Run)> = Vec::new();
    for (i, s) in l.shapes.iter().enumerate() {
        let (look, a) = look(s)?;
        if let Shape::Component(c) = s
            && a.is_empty()
            && coloured(&c.glyph)
        {
            out.push((None, Run::Colr(i)));
            continue;
        }
        match out.last_mut() {
            Some((Some(last), Run::Fill(_, shapes))) if *last == look => shapes.push(i),
            _ => out.push((
                Some(look),
                Run::Fill(Box::new(ShapeAttrs { fill_color: a.fill_color, gradient: a.gradient.clone(), ..Default::default() }), vec![i]),
            )),
        }
    }
    (!out.is_empty() && out.len() <= MAX_RUNS).then(|| out.into_iter().map(|(_, r)| r).collect())
}

fn no_colour(_: &str) -> bool {
    false
}

pub(crate) fn single_component(l: &Layer) -> bool {
    matches!(l.shapes.as_slice(), [Shape::Component(_)])
}

/// Whether the list can hold the shapes of the full-colour layer `l` as layer glyphs.
pub(crate) fn splits(l: &Layer) -> bool {
    runs(l, &no_colour).is_some()
}

/// Whether `l` is a full-colour layer other than a master layer that the writer splits into
/// layer glyphs of its own: its shapes are not one component, and the list can hold them.
pub(crate) fn expands(l: &Layer) -> bool {
    !l.is_master_layer() && full_color_layer(l) && l.anchors.is_empty() && !single_component(l) && splits(l)
}

/// Whether the list paints the master layer `l`: it is marked as full colour, and the list can hold
/// its shapes.
pub(crate) fn paints_master(l: &Layer) -> bool {
    l.is_master_layer() && full_color_layer(l) && splits(l)
}

/// The runs of the master layer at `place` of `g` when the list paints it and its paints are the
/// first of the glyph's entry.
fn leading_runs(font: &Font, g: &Glyph, place: usize, l: &Layer) -> Option<Vec<Run>> {
    if !paints_master(l) || g.layers.iter().take(place).any(|o| o.master == l.master && (expands(o) || list_shaped(o))) {
        return None;
    }
    runs(l, &|name| has_full_color(font, name, &l.master))
}

/// A layer whose runs are to be stated.
struct Candidate<'a> {
    /// The places of the glyph and the layer in the font.
    at: (usize, usize),
    glyph: &'a Glyph,
    layer: &'a Layer,
    /// The position of its first paint in the glyph's entry.
    first: usize,
    runs: Vec<Run>,
}

/// The layers of `g`, at `place` in `font`, whose paints alone do not say what layer they are of. A
/// master layer with one fill is painted in place, and another layer with one run is one paint.
/// The positions are counted as [`expand_glyph`] numbers the layer glyphs.
fn candidates<'a>(font: &Font, place: usize, g: &'a Glyph) -> Vec<Candidate<'a>> {
    let mut out = Vec::new();
    let mut next: HashMap<&str, usize> = HashMap::new();
    for (i, layer) in g.layers.iter().enumerate() {
        let split = paints_master(layer) || expands(layer);
        if !split && !list_shaped(layer) {
            continue;
        }
        let runs = if split { runs(layer, &|name| has_full_color(font, name, &layer.master)) } else { None };
        let slot = next.entry(layer.master.as_str()).or_insert(0);
        let first = *slot;
        *slot = first.saturating_add(runs.as_ref().map_or(usize::from(list_shaped(layer)), Vec::len));
        let Some(runs) = runs else { continue };
        let stated = if layer.is_master_layer() { first == 0 && !matches!(runs.as_slice(), [Run::Fill(..)]) } else { runs.len() > 1 };
        if stated {
            out.push(Candidate { at: (place, i), glyph: g, layer, first, runs });
        }
    }
    out
}

/// What the files say of the full-colour layers of a font beside the list, for the reader to put
/// the paints of the list together again.
#[derive(Default)]
pub(crate) struct Records<'a> {
    /// The number of shapes in each run of the master layers that the reader paints from several
    /// paints of the list, or from that of another colour glyph, by the places of the glyph and the
    /// layer.
    pub masters: HashMap<(usize, usize), Vec<usize>>,
    /// How many paints each layer has in the entries with a layer of several runs, in order, by the
    /// place of the glyph and the master. A paint of a master layer counts as a layer.
    pub entries: HashMap<(usize, &'a str), Vec<usize>>,
    /// The places of the layers of several runs that `entries` gives back.
    joined: HashSet<(usize, usize)>,
}

/// The [`Records`] of `font`, its colour layers settled ([`crate::colorsettle::settle`]). A layer
/// whose paints would not read back as its runs is left out. Call it without an open [`Scope`],
/// which would keep the boxes of a copy.
pub(crate) fn records(font: &Font) -> Records<'_> {
    let mut out = Records::default();
    let mut found: BTreeMap<&str, Vec<Candidate<'_>>> = BTreeMap::new();
    for (place, g) in font.glyphs.iter().enumerate() {
        for c in candidates(font, place, g) {
            found.entry(c.layer.master.as_str()).or_default().push(c);
        }
    }
    if found.is_empty() {
        return out;
    }
    let Some(written) = expand_settled(font) else { return out };
    for (master, layers) in found {
        // As the writer does, each master's layers share a scope of their own.
        let _boxes = Scope::enter();
        for of_glyph in layers.chunk_by(|a, b| a.at.0 == b.at.0) {
            let Some((place, g)) = of_glyph.first().map(|c| (c.at.0, c.glyph)) else { continue };
            let Some(paints) = as_read(&written, &g.name, master) else { continue };
            // The reader gives a layer of the list its master layer's width.
            let width = g.layer(master).map(|m| m.width);
            let mut numbers: Vec<usize> = Vec::new();
            let mut joined: Vec<(usize, usize)> = Vec::new();
            let mut counted = 0usize;
            for c in of_glyph.iter().filter(|c| paints.get(c.first..).is_some_and(|p| paint_runs(p, c))) {
                if c.layer.is_master_layer() {
                    out.masters.insert(c.at, c.runs.iter().map(Run::len).collect());
                } else if width == Some(c.layer.width) {
                    numbers.extend(std::iter::repeat_n(1, c.first.saturating_sub(counted)));
                    numbers.push(c.runs.len());
                    counted = c.first.saturating_add(c.runs.len());
                    joined.push(c.at);
                }
            }
            numbers.extend(std::iter::repeat_n(1, paints.len().saturating_sub(counted)));
            if !joined.is_empty() && numbers.len() <= MAX_RUNS {
                out.entries.insert((place, master), numbers);
                out.joined.extend(joined);
            }
        }
    }
    out
}

/// Whether the first of `paints`, the components read from the entry of the glyph from the layer's
/// first paint on, are the runs of the layer `c` in a form that [`join`] or [`join_layer`] takes, and
/// give the same runs when written again.
fn paint_runs(paints: &[Component], c: &Candidate<'_>) -> bool {
    let mut last: Option<&ShapeAttrs> = None;
    paints.len() >= c.runs.len()
        && c.runs.iter().zip(paints).enumerate().all(|(i, (run, paint))| {
            let fill = matches!(run, Run::Fill(..)).then_some(&paint.info.attrs);
            // Two fills that read as one would be one run.
            let apart = fill.is_none() || fill != last;
            last = fill;
            let ours = match run {
                Run::Fill(..) => paint.glyph == format!("{}.color{}", c.glyph.name, c.first.saturating_add(i)) && paint.extra.is_empty(),
                // A master layer has the component itself and no place for what the list says more.
                Run::Colr(s) => {
                    matches!(c.layer.shapes.get(*s), Some(Shape::Component(own)) if own.glyph == paint.glyph)
                        && (paint.extra.is_empty() || !c.layer.is_master_layer())
                }
            };
            apart && ours
        })
}

pub(crate) fn full_color_layer(l: &Layer) -> bool {
    let a = &l.info.attrs;
    a.full_color && a.color_palette.is_none() && a.coordinates.is_empty() && a.axis_rules.is_empty()
}

/// Whether `l` takes a place in its glyph's entry: a one-component colour layer the list holds.
fn list_shaped(l: &Layer) -> bool {
    let a = &l.info.attrs;
    !l.is_master_layer()
        && a.coordinates.is_empty()
        && l.anchors.is_empty()
        && single_component(l)
        && ((a.full_color && a.color_palette.is_none()) || (a.color_palette.is_some() && l.extra.get(Family::Ufo, MARK).is_some()))
}

/// Whether the master layer of `base` in `master` can be painted by `base`'s own entry: it has
/// shapes, all paths and components without paint of their own, and is not painted already.
pub(crate) fn can_paint_own(font: &Font, master: &str, base: &str) -> bool {
    font.glyph(base).and_then(|g| g.layer(master)).is_some_and(|l| {
        !l.info.attrs.full_color
            && l.info.attrs.color_palette.is_none()
            && !l.shapes.is_empty()
            && l.shapes.iter().all(|s| match s {
                Shape::Path(p) => p.info.attrs.is_empty(),
                Shape::Component(c) => c.info.attrs.is_empty(),
                Shape::Image(_) | Shape::Raw(_) => false,
            })
    })
}

fn clear_paint(mut s: Shape) -> Shape {
    match &mut s {
        Shape::Path(p) => p.info.attrs = ShapeAttrs::default(),
        Shape::Component(c) => c.info.attrs = ShapeAttrs::default(),
        Shape::Image(_) | Shape::Raw(_) => {}
    }
    s
}

fn with_paint(mut s: Shape, attrs: &ShapeAttrs) -> Shape {
    match &mut s {
        Shape::Path(p) => p.info.attrs = attrs.clone(),
        Shape::Component(c) => c.info.attrs = attrs.clone(),
        Shape::Image(_) | Shape::Raw(_) => {}
    }
    s
}

/// A shape of a master layer as the glyph made of its run has it. The GLIFs of the two say what
/// identifiers and spellings of numbers they have each for itself: `B` has one of two equal
/// identifiers and its glyph the other, and `100.0` is the usual form in one file and not in the
/// other. So the made glyph has no identifiers, and the spellings only when `spelled`.
fn of_run(mut s: Shape, spelled: bool) -> Shape {
    let tidy = |x: &mut glyphcraft_model::Extra| {
        x.retain(|e| e.family != Family::Ufo || !(e.key.as_str() == "!identifier" || (e.key.as_str() == "<" && !spelled)));
    };
    match &mut s {
        Shape::Path(p) => {
            if p.info.identifier.is_some() {
                p.info.identifier = None;
                p.info.tidy();
            }
            tidy(&mut p.extra);
            for n in p.nodes.iter_mut().filter(|n| !n.info.is_default()) {
                n.info.identifier = None;
                tidy(&mut n.info.extra);
                n.info.tidy();
            }
        }
        Shape::Component(c) => {
            if c.info.identifier.is_some() {
                c.info.identifier = None;
                c.info.tidy();
            }
            tidy(&mut c.extra);
        }
        Shape::Image(_) | Shape::Raw(_) => {}
    }
    s
}

/// A layer id the glyph does not use yet, as the reader numbers the layers of an entry.
fn fresh_id(ids: &mut HashSet<String>, master: &str, i: usize) -> String {
    let mut id = synthetic_id(master, &format!("{MARK}.{i}"));
    while ids.contains(&id) {
        id.push('#');
    }
    ids.insert(id.clone());
    id
}

/// The name of the layer glyph at position `i` of `base`'s entry: `base.color<i>`, or with `.1`,
/// `.2`… after it while `taken` says the name is used. `limit` is more than the names `taken` can
/// refuse, so a name is always found.
fn layer_glyph_name(base: &str, i: usize, taken: &dyn Fn(&str) -> bool, limit: usize) -> String {
    let name = format!("{base}.color{i}");
    if !taken(&name) {
        return name;
    }
    (1..=limit).map(|k| format!("{name}.{k}")).find(|n| !taken(n)).unwrap_or_else(|| format!("{name}.{}", limit.saturating_add(1)))
}

/// Adds to `made` the layer of glyph `name` in `master`: `shapes` without their paint, and what a
/// folded layer kept of the glyph it came from (`carry`).
fn add_layer_glyph(made: &mut Vec<Glyph>, name: &str, master: &str, width: f64, shapes: Vec<Shape>, carry: Option<&Dict>) {
    let at = match made.iter().position(|g| g.name == name) {
        Some(i) => i,
        None => {
            let mut g = Glyph::new(name);
            if let Some(c) = carry {
                g.file_name = c.get("fileName").and_then(Value::as_str).map(str::to_string);
                for (k, v) in c.get("glyph").and_then(Value::as_dict).map(|d| d.entries.as_slice()).unwrap_or_default() {
                    g.extra.push(Family::Ufo, k.as_str(), v.clone());
                }
            }
            made.push(g);
            made.len().saturating_sub(1)
        }
    };
    let mut layer = Layer::new(master, width);
    layer.shapes = shapes.into_iter().map(clear_paint).collect();
    for (k, v) in carry.and_then(|c| c.get("layer")).and_then(Value::as_dict).map(|d| d.entries.as_slice()).unwrap_or_default() {
        layer.extra.push(Family::Ufo, k.as_str(), v.clone());
    }
    if let Some(g) = made.get_mut(at) {
        g.layers.push(layer);
    }
}

/// `g` with its full-colour layers made into one-component layers the list holds, and the layer
/// glyphs they name; `None` when nothing changes. `taken` says which names other glyphs use,
/// `coloured` which glyphs have full-colour layers in a master.
pub(crate) fn expand_glyph(
    g: &Glyph,
    taken: &dyn Fn(&str) -> bool,
    coloured: &dyn Fn(&str, &str) -> bool,
    limit: usize,
) -> Option<(Glyph, Vec<Glyph>)> {
    if !g.layers.iter().any(|l| l.info.attrs.full_color) {
        return None;
    }
    let mut layers = Vec::with_capacity(g.layers.len());
    let mut made: Vec<Glyph> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut ids: HashSet<String> = g.layers.iter().map(|l| l.id.clone()).collect();
    let mut next = |master: &str| {
        let slot = index.entry(master.to_string()).or_insert(0);
        let i = *slot;
        *slot = slot.saturating_add(1);
        i
    };
    let mut changed = false;
    // The colour layers of a painted master layer go before the master's first other list layer,
    // where the reader puts the layers of one entry.
    let mut pending: Vec<Layer> = Vec::new();
    for l in &g.layers {
        let painted_master = l.is_master_layer() && full_color_layer(l);
        let split = expands(l);
        if !l.is_master_layer() && (split || list_shaped(l)) {
            let (now, later): (Vec<Layer>, Vec<Layer>) = std::mem::take(&mut pending).into_iter().partition(|p| p.master == l.master);
            layers.extend(now);
            pending = later;
        }
        let Some(runs) = (painted_master || split).then(|| runs(l, &|name| coloured(name, &l.master))).flatten() else {
            if list_shaped(l) {
                next(&l.master);
            }
            layers.push(l.clone());
            continue;
        };
        changed = true;
        // The template of the one-component layers: the layer itself, or for a master layer a
        // full-colour layer as the reader makes one.
        let mut template = if painted_master {
            let mut t = Layer::new(&l.master, l.width);
            t.info.name = Some(FULL_COLOR_NAME.to_string());
            t.info.attrs.full_color = true;
            if let Some(form) = l.extra.get(Family::Ufo, MARK) {
                t.extra.insert(Family::Ufo, MARK, form.clone());
            }
            t
        } else {
            l.clone()
        };
        let kept = if painted_master { l.extra.get(Family::Ufo, CARRY).cloned() } else { template.extra.remove(Family::Ufo, CARRY) };
        // The records of the layer glyphs, while there are as many of them as when they were read.
        let carry: Vec<Option<&Dict>> = match &kept {
            Some(Value::Array(a)) if a.items.len() == runs.len() => a.items.iter().map(Value::as_dict).collect(),
            Some(Value::Dict(d)) if !painted_master && matches!(runs.as_slice(), [Run::Fill(..)]) => vec![Some(d)],
            _ => Vec::new(),
        };
        if painted_master {
            let mut stripped = l.clone();
            stripped.info.attrs.full_color = false;
            stripped.extra.remove(Family::Ufo, MARK);
            stripped.extra.remove(Family::Ufo, CARRY);
            stripped.shapes = stripped.shapes.into_iter().map(clear_paint).collect();
            layers.push(stripped);
        }
        if painted_master && let [Run::Fill(attrs, _)] = runs.as_slice() {
            // The master layer is painted by its own glyph. A component without a fill would
            // paint its glyph's colour layers, so the default grey is stated.
            let mut attrs = attrs.clone();
            if attrs.fill_color.is_none() && attrs.gradient.is_none() {
                attrs.fill_color = Some(Color::Rgba(DEFAULT_FILL));
            }
            let i = next(&l.master);
            let mut c = Component::new(g.name.as_str(), 0.0, 0.0);
            c.info.attrs = *attrs;
            let mut item = template;
            item.id = fresh_id(&mut ids, &l.master, i);
            item.shapes = vec![Shape::Component(c)];
            pending.push(item);
            continue;
        }
        for (k, run) in runs.iter().enumerate() {
            let i = next(&l.master);
            let shape = match run {
                Run::Fill(attrs, shapes) => {
                    let name = layer_glyph_name(&g.name, i, taken, limit);
                    let carry = carry.get(k).copied().flatten();
                    let spelled = carry.is_some_and(|c| c.get(SPELLED).is_some());
                    let run = shapes.iter().filter_map(|&s| l.shapes.get(s)).cloned();
                    let run: Vec<Shape> = if painted_master { run.map(|s| of_run(s, spelled)).collect() } else { run.collect() };
                    add_layer_glyph(&mut made, &name, &l.master, l.width, run, carry);
                    let mut c = Component::new(name.as_str(), 0.0, 0.0);
                    c.info.attrs = (**attrs).clone();
                    Shape::Component(c)
                }
                Run::Colr(s) => {
                    match l.shapes.get(*s) {
                        // The master layer keeps the component itself, the list its place.
                        Some(Shape::Component(own)) if painted_master => {
                            let mut c = Component::new(own.glyph.as_str(), 0.0, 0.0);
                            c.transform = transform_as_read(own.affine().as_coeffs());
                            Shape::Component(c)
                        }
                        Some(shape) => shape.clone(),
                        None => continue,
                    }
                }
            };
            let mut item = template.clone();
            if k > 0 || painted_master {
                item.id = fresh_id(&mut ids, &l.master, i);
            }
            item.shapes = vec![shape];
            if painted_master {
                pending.push(item);
            } else {
                layers.push(item);
            }
        }
    }
    layers.extend(pending);
    let mut out = g.clone();
    out.layers = layers;
    changed.then_some((out, made))
}

/// `font` as the writer writes it: its colour layers settled for the list
/// ([`crate::colorsettle::settle`]), then [`expand_glyph`] on every glyph, the layer glyphs added
/// after the font's glyphs with [`GENERATED`]. `None` when nothing changes.
pub(crate) fn expand(font: &Font) -> Option<Font> {
    let settled = crate::colorsettle::settle(font).font;
    expand_settled(settled.as_ref().unwrap_or(font)).or(settled)
}

/// [`expand`] of a font whose colour layers are settled.
fn expand_settled(font: &Font) -> Option<Font> {
    if !font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.info.attrs.full_color)) {
        return None;
    }
    let mut out = font.clone();
    let mut names: HashSet<String> = HashSet::new();
    let mut any = false;
    for (at, g) in font.glyphs.iter().enumerate() {
        let taken = |n: &str| font.glyph(n).is_some() || names.contains(n);
        let limit = font.glyphs.len().saturating_add(names.len()).saturating_add(1);
        let Some((new, made)) = expand_glyph(g, &taken, &|name, master| has_full_color(font, name, master), limit) else { continue };
        any = true;
        if let Some(mut slot) = out.glyphs.get_mut_at(at) {
            *slot = new;
        }
        for mut m in made {
            if !names.insert(m.name.clone()) {
                continue;
            }
            m.extra.insert(Family::Ufo, GENERATED, Value::Bool(true));
            out.glyphs.push(m);
        }
    }
    any.then_some(out)
}

/// Whether glyph `name` has a full-colour layer in `master`, as [`crate::colorkeys`] decides a
/// `PaintColrGlyph`.
fn has_full_color(font: &Font, name: &str, master: &str) -> bool {
    font.glyph(name).is_some_and(|g| full_color_in(g, master))
}

pub(crate) fn full_color_in(g: &Glyph, master: &str) -> bool {
    g.layers.iter().any(|l| l.master == master && l.info.attrs.full_color && l.info.attrs.coordinates.is_empty())
}

pub(crate) fn is_generated(g: &Glyph) -> bool {
    g.extra.get(Family::Ufo, GENERATED).is_some()
}

/// Folds the layer glyphs of the colour layers just read from the list back into those layers,
/// glyph by glyph, where the writer gives back the same ([`expand_glyph`]). Warnings when a record of
/// the runs of a master layer or of the layers of an entry does not fit what the files have.
pub(crate) fn fold(font: &mut Font) -> Vec<String> {
    let read_from_list = |l: &Layer| !l.is_master_layer() && l.info.attrs.full_color && l.extra.get(Family::Ufo, MARK).is_some();
    let folds = |l: &Layer| read_from_list(l) || full_color_runs(l).is_some() || full_color_entry(l).is_some();
    let bases: Vec<String> = font.glyphs.iter().filter(|g| g.layers.iter().any(folds)).map(|g| g.name.clone()).collect();
    if bases.is_empty() {
        return Vec::new();
    }
    let mut uses = Uses::new(font);
    let (mut masters, mut layers): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for base in bases {
        let fits = fold_glyph(font, &mut uses, &base);
        if !fits.masters {
            masters.push(base.clone());
        }
        if !fits.layers {
            layers.push(base);
        }
    }
    if !uses.gone.is_empty() {
        font.glyphs.retain(|g| !uses.gone.contains(&g.name));
    }
    let mut warnings = Vec::new();
    if !masters.is_empty() {
        warnings.push(format!(
            "GlyphCraft's record of the fills of full-color master layers no longer fits the color layer list or the outlines and was dropped; the master layers open without color, their paints as the list has them: {}",
            crate::ufo::listed(&masters)
        ));
    }
    if !layers.is_empty() {
        warnings.push(format!(
            "GlyphCraft's record of the full-color layers with several fills no longer fits the color layer list; the paints it does not fit open as the list has them, each as a layer of its own: {}",
            crate::ufo::listed(&layers)
        ));
    }
    warnings
}

/// Whether the records of a glyph fit the files: those of its master layers' runs, and those of the
/// layers of its entries.
struct Fits {
    masters: bool,
    layers: bool,
}

/// What [`fold_layers`] gives: the glyph with folded layers, the layer glyphs it took in and the
/// masters each was taken in, the masters whose master layer it painted, and the masters with a
/// list layer of the glyph itself. When some layers cannot be joined, only those (`refused`, by
/// master for the master layers, and `refused_layers`) count.
struct Folded {
    glyph: Glyph,
    used: Vec<(String, Vec<String>)>,
    own: Vec<String>,
    selfs: Vec<String>,
    refused: Vec<String>,
    refused_layers: Vec<LayerJoin>,
}

/// The paints of an entry to be joined into one layer: `count` of them from position `first` on.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LayerJoin {
    master: String,
    first: usize,
    count: usize,
}

/// The layers that the paints of a glyph's entries are to be joined into.
#[derive(Clone, Default)]
struct Joins {
    /// The masters whose master layer the first paints of its entry make, and the number of shapes in
    /// each paint ([`full_color_runs`]).
    masters: BTreeMap<String, Vec<usize>>,
    /// The other layers of several paints ([`full_color_entry`]).
    layers: BTreeSet<LayerJoin>,
}

impl Joins {
    fn len(&self) -> usize {
        self.masters.len().saturating_add(self.layers.len())
    }

    /// Takes out what `f` refused; `false` when that is nothing.
    fn refuse(&mut self, f: &Folded) -> bool {
        let before = self.len();
        self.masters.retain(|m, _| !f.refused.contains(m));
        self.layers.retain(|j| !f.refused_layers.contains(j));
        self.len() < before
    }

    /// Takes out the joined layers of `masters`, their master layers only when there are no others.
    fn drop_in(&mut self, masters: &[String]) {
        let before = self.layers.len();
        self.layers.retain(|j| !masters.contains(&j.master));
        if self.layers.len() == before {
            self.masters.retain(|m, _| !masters.contains(m));
        }
    }
}

/// The layers of several paints among those that have `numbers` of paints in the entry of `read` in
/// `master`, whose first `own` paints are its master layer's; `None` when the entry has not as many
/// paints, or a layer has one of the master layer's.
fn layer_joins(read: &Glyph, master: &str, numbers: &[usize], own: usize) -> Option<Vec<LayerJoin>> {
    let listed = read.layers.iter().filter(|l| l.master == master && list_shaped(l)).count();
    let mut out = Vec::new();
    let mut first = 0usize;
    for &count in numbers {
        if count > 1 {
            if first < own {
                return None;
            }
            out.push(LayerJoin { master: master.to_string(), first, count });
        }
        first = first.checked_add(count)?;
    }
    (first == listed).then_some(out)
}

#[cfg(test)]
thread_local! {
    /// Glyphs [`Uses`] has counted the components of, for the test that the fold stays linear.
    pub(crate) static COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Who names each glyph, gathered once for the whole fold and kept up to date as glyphs fold, so
/// that deciding whether a layer glyph can leave the font is a lookup, not a pass over the font.
struct Uses {
    /// How many components in layers and their backgrounds name each glyph.
    components: HashMap<String, usize>,
    kerned: HashSet<String>,
    grouped: HashSet<String>,
    /// The names in the feature code.
    coded: Named,
    /// What the masters' colour layer lists mention.
    listed: Mentions,
    /// What the UFOs' glyph orders mention.
    ordered: Mentions,
    /// Layer glyphs folded so far. They count as gone at once and leave the font when the fold
    /// ends, so that the font is filtered once.
    gone: HashSet<String>,
    /// How many glyphs of the font the gone names cover.
    gone_glyphs: usize,
    /// The positions of the second and later glyphs that share a name.
    repeats: HashMap<String, Vec<usize>>,
}

impl Uses {
    fn new(font: &Font) -> Self {
        let mut uses = Uses {
            components: HashMap::new(),
            kerned: HashSet::new(),
            grouped: HashSet::new(),
            coded: Named::default(),
            listed: Mentions::default(),
            ordered: Mentions::default(),
            gone: HashSet::new(),
            gone_glyphs: 0,
            repeats: HashMap::new(),
        };
        for (i, g) in font.glyphs.iter().enumerate() {
            uses.count(g, true);
            if font.glyphs.position(&g.name) != Some(i) {
                uses.repeats.entry(g.name.clone()).or_default().push(i);
            }
        }
        for table in [&font.kerning.ltr, &font.kerning.rtl, &font.kerning.vertical] {
            for f in table.0.iter().flat_map(|m| m.firsts.iter()) {
                uses.kerned.insert(f.first.clone());
                uses.kerned.extend(f.seconds.iter().map(|(s, _)| s.clone()));
            }
        }
        uses.grouped = font.groups.iter().flat_map(|g| g.members.iter().cloned()).collect();
        let f = &font.features;
        for s in f.prefixes.iter().chain(&f.classes).chain(&f.features) {
            uses.coded.add(&s.code);
        }
        for m in font.masters.iter() {
            // A master's own feature code, beside the default master's.
            if let Some(v) = m.extra.get(Family::Ufo, crate::ufo::FEATURES_KEY).and_then(Value::as_array) {
                for code in v.items.iter().filter_map(Value::as_str) {
                    uses.coded.add(code);
                }
            }
            if let Some(v) = m.user_data.get(COLOR_LAYERS) {
                uses.listed.tally(v, 0, true);
            }
            // A glyph the UFO's glyph order names is one of the font's own: glyphsLib leaves its
            // layer glyphs out of the order.
            if let Some(v) = crate::ufo::kept_dict(m, "lib.plist").0.get("public.glyphOrder") {
                uses.ordered.tally(v, 0, true);
            }
        }
        uses
    }

    /// The glyph called `name` unless it has folded away.
    fn live<'a>(&self, font: &'a Font, name: &str) -> Option<&'a Glyph> {
        if self.gone.contains(name) { None } else { font.glyph(name).map(|g| &**g) }
    }

    fn live_glyphs(&self, font: &Font) -> usize {
        font.glyphs.len().saturating_sub(self.gone_glyphs)
    }

    /// Adds (or takes away) the components of `g`.
    fn count(&mut self, g: &Glyph, add: bool) {
        #[cfg(test)]
        COUNTED.with(|c| c.set(c.get().saturating_add(1)));
        for l in &g.layers {
            let background = l.info.background.as_ref().map(|b| b.shapes.as_slice()).unwrap_or_default();
            for s in l.shapes.iter().chain(background) {
                let Shape::Component(c) = s else { continue };
                match self.components.get_mut(&c.glyph) {
                    Some(n) => *n = if add { n.saturating_add(1) } else { n.saturating_sub(1) },
                    None if add => {
                        self.components.insert(c.glyph.clone(), 1);
                    }
                    None => {}
                }
            }
        }
    }

    /// Marks the glyphs called `name` as gone.
    fn go(&mut self, font: &Font, name: &str) {
        if !self.gone.insert(name.to_string()) {
            return;
        }
        let first = font.glyphs.position(name);
        let repeats = self.repeats.get(name).cloned().unwrap_or_default();
        for i in first.into_iter().chain(repeats) {
            if let Some(g) = font.glyphs.as_arcs().get(i).cloned() {
                self.count(&g, false);
                self.gone_glyphs = self.gone_glyphs.saturating_add(1);
            }
        }
    }

    /// [`crate::colorkeys::unread`], keeping the counts of `base`'s components and of what the
    /// colour layer lists mention.
    fn unread(&mut self, font: &mut Font, master: &str, base: &str) {
        let before = font.glyph(base).cloned();
        let whole = !matches!(list_of(font, master), Some(Value::Dict(_)));
        let part = |font: &Font| match list_of(font, master) {
            Some(Value::Dict(d)) if !whole => {
                Some(Value::Dict(Dict { entries: d.entries.iter().filter(|(k, _)| k.as_str() == base).cloned().collect(), ..Default::default() }))
            }
            other => other.cloned(),
        };
        if let Some(v) = part(font) {
            self.listed.tally(&v, 0, false);
        }
        crate::colorkeys::unread(font, master, base);
        if let Some(v) = part(font) {
            self.listed.tally(&v, 0, true);
        }
        if let Some(g) = before {
            self.count(&g, false);
        }
        if let Some(g) = font.glyph(base).cloned() {
            self.count(&g, true);
        }
    }
}

/// The words of feature code that may be glyph names, comments and strings included: naming a glyph
/// too many keeps it in the font, one too few leaves the code without its glyph.
#[derive(Default)]
struct Named {
    names: HashSet<String>,
    /// The ranges (`a.color0 - a.color9`), each by the length and the punctuation its glyphs share.
    ranges: HashSet<(usize, String)>,
}

impl Named {
    /// What the glyphs of a range have in common, besides the letters or digits that count.
    fn range_of(name: &str) -> (usize, String) {
        (name.len(), name.chars().filter(|c| !c.is_ascii_alphanumeric()).collect())
    }

    fn has(&self, name: &str) -> bool {
        self.names.contains(name) || self.ranges.contains(&Self::range_of(name))
    }

    fn add(&mut self, code: &str) {
        let mut last: Option<&str> = None;
        let mut dash = false;
        for word in code.split(|c: char| c.is_whitespace() || "[](){}<>;,'\"@=#\\".contains(c)).filter(|w| !w.is_empty() && w.len() <= MAX_WORD) {
            let name = word.trim_matches('-');
            // `a-z`, `a - z`, `a- z` or `a -z`: a range, unless the hyphen belongs to a name.
            if let Some(first) = last.filter(|_| dash || word.starts_with('-')) {
                self.ranges.insert(Self::range_of(first));
            }
            for (i, _) in name.match_indices('-') {
                let (Some(from), Some(to)) = (name.get(..i), name.get(i.saturating_add(1)..)) else { continue };
                self.names.insert(from.to_string());
                self.names.insert(to.to_string());
                if from.len() == to.len() {
                    self.ranges.insert(Self::range_of(from));
                }
            }
            for n in [word, name] {
                if !n.is_empty() && !self.names.contains(n) {
                    self.names.insert(n.to_string());
                }
            }
            dash = word.ends_with('-');
            if !name.is_empty() {
                last = Some(name);
            }
        }
    }
}

/// The colour layer list of the first master with the id `master`, which
/// [`crate::colorkeys::unread`] changes.
fn list_of<'a>(font: &'a Font, master: &str) -> Option<&'a Value> {
    font.masters.iter().find(|m| m.id == master).and_then(|m| m.user_data.get(COLOR_LAYERS))
}

/// How often each string and dictionary key of some plist values appears, searched at most
/// [`MAX_SEARCH_DEPTH`] deep; a value nested deeper counts as mentioning every name.
#[derive(Default)]
struct Mentions {
    names: HashMap<String, usize>,
    too_deep: usize,
}

impl Mentions {
    fn has(&self, name: &str) -> bool {
        self.too_deep > 0 || self.names.get(name).is_some_and(|n| *n > 0)
    }

    fn tally(&mut self, v: &Value, depth: usize, add: bool) {
        let step = |n: &mut usize| *n = if add { n.saturating_add(1) } else { n.saturating_sub(1) };
        if depth > MAX_SEARCH_DEPTH {
            step(&mut self.too_deep);
            return;
        }
        let name = |s: &str, names: &mut HashMap<String, usize>| match names.get_mut(s) {
            Some(n) => step(n),
            None if add => {
                names.insert(s.to_string(), 1);
            }
            None => {}
        };
        match v {
            Value::String(s) => name(s.as_str(), &mut self.names),
            Value::Array(a) => {
                for v in &a.items {
                    self.tally(v, depth + 1, add);
                }
            }
            Value::Dict(d) => {
                for (k, v) in &d.entries {
                    name(k.as_str(), &mut self.names);
                    self.tally(v, depth + 1, add);
                }
            }
            _ => {}
        }
    }
}

/// Folds the glyph `base`. The record of a master layer's runs fits when they, or one fill in place,
/// paint the layer; the record of an entry's layers fits when each layer of several paints is joined.
fn fold_glyph(font: &mut Font, uses: &mut Uses, base: &str) -> Fits {
    let Some(read) = uses.live(font, base).cloned() else { return Fits { masters: true, layers: true } };
    let mut joins =
        Joins { masters: read.layers.iter().filter_map(|l| Some((l.master.clone(), full_color_runs(l)?))).collect(), ..Default::default() };
    let mut entries_fit = true;
    for (master, numbers) in read.layers.iter().filter_map(|l| Some((&l.master, full_color_entry(l)?))) {
        match layer_joins(&read, master, &numbers, joins.masters.get(master).map_or(0, Vec::len)) {
            Some(layers) => joins.layers.extend(layers),
            None => entries_fit = false,
        }
    }
    let asked = joins.clone();
    let mut all = fold_layers(font, uses, &read, &|_| true, &joins);
    while joins.refuse(&all) {
        all = fold_layers(font, uses, &read, &|_| true, &joins);
    }
    let mut exclude: HashSet<String> =
        all.used.iter().filter(|(name, masters)| !removable(font, uses, base, name, masters)).map(|(n, _)| n.clone()).collect();
    // Each try that fails leaves out at least one more layer glyph or joins one layer less.
    for _ in 0..=all.used.len().saturating_add(joins.len()) {
        let f = fold_layers(font, uses, &read, &|name| !exclude.contains(name), &joins);
        if joins.refuse(&f) {
            continue;
        }
        // A layer of a component of the glyph itself stays only folded into its master layer.
        if f.own.len() != f.selfs.len() || (f.used.is_empty() && f.own.is_empty() && joins.len() == 0) {
            break;
        }
        let before = (exclude.len(), joins.len());
        match comes_back(font, uses, &read, &f) {
            Ok(()) => {
                if let Ok(mut g) = font.glyph_mut(base) {
                    uses.count(&read, false);
                    uses.count(&f.glyph, true);
                    *g = f.glyph;
                }
                for (name, _) in &f.used {
                    uses.go(font, name);
                }
                return Fits {
                    masters: asked.masters.keys().all(|m| joins.masters.contains_key(m) || f.own.contains(m)),
                    layers: entries_fit && joins.layers.len() == asked.layers.len(),
                };
            }
            Err(Differs::Layers(masters)) => {
                joins.drop_in(&masters);
                if joins.len() == before.1 {
                    exclude.extend(f.used.into_iter().map(|(n, _)| n));
                }
            }
            Err(Differs::Glyphs(names)) => exclude.extend(names),
        }
        if (exclude.len(), joins.len()) == before {
            break;
        }
    }
    // A layer painting the glyph's own outline cannot stay a component of the glyph itself.
    for master in all.selfs {
        uses.unread(font, &master, base);
    }
    Fits { masters: asked.masters.is_empty(), layers: entries_fit && asked.layers.is_empty() }
}

/// What a list layer takes of the layer glyph it paints.
struct Taken {
    name: String,
    /// The paint of the list.
    attrs: ShapeAttrs,
    /// The glyph's shapes, without paint.
    shapes: Vec<Shape>,
    /// What the writer needs to give the glyph back ([`CARRY`]).
    carry: Dict,
}

/// What the list layer `l`, at position `i` of the entry of `base`, takes of `base.color<i>`; `None`
/// when it does not paint that glyph in place with a fill, `fold` refuses the glyph, or the glyph
/// has more than a layer can keep.
fn layer_glyph(font: &Font, uses: &Uses, base: &str, l: &Layer, i: usize, fold: &dyn Fn(&str) -> bool) -> Option<Taken> {
    let [Shape::Component(c)] = l.shapes.as_slice() else { return None };
    if !plain_fill(c) || c.glyph != format!("{base}.color{i}") || !fold(&c.glyph) {
        return None;
    }
    let source = uses.live(font, &c.glyph)?;
    let sl = source.layer(&l.master)?;
    let plain = |s: &Shape| match s {
        Shape::Path(p) => p.info.attrs.is_empty(),
        Shape::Component(c) => c.info.attrs.is_empty(),
        Shape::Image(_) | Shape::Raw(_) => false,
    };
    let ufo_only = |x: &glyphcraft_model::Extra| x.iter().all(|e| e.family == Family::Ufo);
    if sl.shapes.is_empty() || !sl.shapes.iter().all(plain) || !ufo_only(&source.extra) || !ufo_only(&sl.extra) {
        return None;
    }
    let mut carry = Dict::new();
    if let Some(f) = &source.file_name {
        carry.insert("fileName", Value::String(f.as_str().into()));
    }
    let as_dict = |x: &glyphcraft_model::Extra| {
        Value::Dict(Dict { entries: x.iter().map(|e| (e.key.clone(), e.value.clone())).collect(), ..Default::default() })
    };
    carry.insert("glyph", as_dict(&source.extra));
    carry.insert("layer", as_dict(&sl.extra));
    Some(Taken { name: c.glyph.clone(), attrs: c.info.attrs.clone(), shapes: sl.shapes.clone(), carry })
}

/// Whether the list paints the glyph of `c` in place with a fill of its own.
fn plain_fill(c: &Component) -> bool {
    c.transform.is_identity() && c.extra.is_empty() && (c.info.attrs.fill_color.is_some() || c.info.attrs.gradient.is_some())
}

/// Whether `l` is a full-colour layer read from the list.
fn paint_of_list(l: &Layer) -> bool {
    list_shaped(l) && l.info.attrs.full_color && l.extra.get(Family::Ufo, MARK).is_some()
}

/// A layer painted by several paints of its entry.
struct Joined {
    layer: Layer,
    /// The ids of the list layers it stands for.
    ids: Vec<String>,
    /// The layer glyphs it takes in.
    names: Vec<String>,
}

/// The master layer of `read` in `master` with the fills of the first layers of its entry, as many
/// as `counts` has numbers, each for that many of its shapes; `None` when the shapes of those
/// layers, joined in order, are not the master layer's as its runs have them ([`of_run`]), or one of them is neither a layer
/// glyph ([`layer_glyph`]) nor the component of a colour glyph.
fn join(font: &Font, uses: &Uses, read: &Glyph, master: &str, counts: &[usize], fold: &dyn Fn(&str) -> bool) -> Option<Joined> {
    let l = read.layers.iter().find(|l| l.is_master_layer() && l.master == master)?;
    let total = counts.iter().try_fold(0usize, |n, c| n.checked_add(*c))?;
    if total != l.shapes.len() || !can_paint_own(font, master, &read.name) {
        return None;
    }
    let list: Vec<&Layer> = read.layers.iter().filter(|o| o.master == master && list_shaped(o)).take(counts.len()).collect();
    if list.len() != counts.len() || !list.iter().all(|o| paint_of_list(o)) {
        return None;
    }
    let mut layer = l.clone();
    layer.shapes.clear();
    let mut names = Vec::new();
    let mut carry = Vec::with_capacity(counts.len());
    let mut rest = l.shapes.as_slice();
    for (i, (item, count)) in list.iter().zip(counts).enumerate() {
        let (run, after) = rest.split_at_checked(*count)?;
        rest = after;
        if let Some(mut t) = layer_glyph(font, uses, &read.name, item, i, fold) {
            let made = |spelled: bool| run.iter().map(|s| of_run(s.clone(), spelled)).collect::<Vec<_>>();
            if t.shapes != made(false) {
                if t.shapes != made(true) {
                    return None;
                }
                t.carry.insert(SPELLED, Value::Bool(true));
            }
            layer.shapes.extend(run.iter().map(|s| with_paint(s.clone(), &t.attrs)));
            carry.push(Value::Dict(t.carry));
            names.push(t.name);
            continue;
        }
        let ([Shape::Component(c)], [Shape::Component(own)]) = (item.shapes.as_slice(), run) else { return None };
        if !c.info.attrs.is_empty() || !c.extra.is_empty() || c.glyph != own.glyph || c.affine().as_coeffs() != own.affine().as_coeffs() {
            return None;
        }
        layer.shapes.push(Shape::Component(own.clone()));
        carry.push(Value::Dict(Dict::new()));
    }
    layer.info.attrs.full_color = true;
    if let Some(form) = list.first().and_then(|o| o.extra.get(Family::Ufo, MARK)) {
        layer.extra.insert(Family::Ufo, MARK, form.clone());
    }
    layer.extra.insert(Family::Ufo, CARRY, array(carry));
    Some(Joined { layer, ids: list.iter().map(|o| o.id.clone()).collect(), names })
}

/// The layer that the list layers `items` of `read` make, the first of them at position `first` of the
/// entry; `None` when one of them is neither a layer glyph ([`layer_glyph`]) nor a component of a
/// colour glyph, or when the layer would be written as another number of paints (two of them have
/// one fill now, say).
fn join_layer(font: &Font, uses: &Uses, read: &Glyph, items: &[&Layer], first: usize, fold: &dyn Fn(&str) -> bool) -> Option<Joined> {
    let mut layer = Layer::clone(items.first()?);
    layer.shapes.clear();
    let mut names = Vec::new();
    let mut carry = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if !paint_of_list(item) {
            return None;
        }
        if let Some(t) = layer_glyph(font, uses, &read.name, item, first.saturating_add(i), fold) {
            layer.shapes.extend(t.shapes.into_iter().map(|s| with_paint(s, &t.attrs)));
            carry.push(Value::Dict(t.carry));
            names.push(t.name);
            continue;
        }
        let [Shape::Component(c)] = item.shapes.as_slice() else { return None };
        if !c.info.attrs.is_empty() || c.glyph == read.name {
            return None;
        }
        layer.shapes.push(Shape::Component(c.clone()));
        carry.push(Value::Dict(Dict::new()));
    }
    let coloured = |name: &str| uses.live(font, name).is_some_and(|g| full_color_in(g, &layer.master));
    if runs(&layer, &coloured)?.len() != items.len() {
        return None;
    }
    layer.extra.insert(Family::Ufo, CARRY, array(carry));
    Some(Joined { layer, ids: items.iter().map(|o| o.id.clone()).collect(), names })
}

/// `read` with its list layers folded: the paints that `joins` names are joined into the master layer,
/// or into one layer in the place of the first of them; one-component layers of `read.color<i>` glyphs
/// that `fold` allows take the glyph's shapes; and a layer of the glyph itself paints its master layer.
fn fold_layers(font: &Font, uses: &Uses, read: &Glyph, fold: &dyn Fn(&str) -> bool, joins: &Joins) -> Folded {
    let mut out =
        Folded { glyph: read.clone(), used: Vec::new(), own: Vec::new(), selfs: Vec::new(), refused: Vec::new(), refused_layers: Vec::new() };
    let mut drop_ids: HashSet<String> = HashSet::new();
    let mut painted: Vec<Layer> = Vec::new();
    let mut taken: Vec<(String, String)> = Vec::new();
    for (master, counts) in &joins.masters {
        match join(font, uses, read, master, counts, fold) {
            Some(j) => {
                drop_ids.extend(j.ids);
                taken.extend(j.names.into_iter().map(|n| (n, master.clone())));
                painted.push(j.layer);
            }
            None => out.refused.push(master.clone()),
        }
    }
    let mut lists: HashMap<&str, Vec<&Layer>> = HashMap::new();
    if !joins.layers.is_empty() {
        for l in read.layers.iter().filter(|l| list_shaped(l)) {
            lists.entry(l.master.as_str()).or_default().push(l);
        }
    }
    // The joined layers, by the id of the first list layer of each.
    let mut joined: HashMap<String, Layer> = HashMap::new();
    for j in &joins.layers {
        let items = lists.get(j.master.as_str()).and_then(|list| list.get(j.first..j.first.checked_add(j.count)?));
        match items.and_then(|items| join_layer(font, uses, read, items, j.first, fold)) {
            Some(made) => {
                taken.extend(made.names.into_iter().map(|n| (n, j.master.clone())));
                drop_ids.extend(made.ids.into_iter().skip(1));
                joined.insert(made.layer.id.clone(), made.layer);
            }
            None => out.refused_layers.push(j.clone()),
        }
    }
    if !(out.refused.is_empty() && out.refused_layers.is_empty()) {
        return out;
    }
    let mut index: HashMap<String, usize> = HashMap::new();
    for l in out.glyph.layers.iter_mut() {
        if !list_shaped(l) {
            continue;
        }
        let slot = index.entry(l.master.clone()).or_insert(0);
        let i = *slot;
        *slot = slot.saturating_add(1);
        if let Some(j) = joined.remove(&l.id) {
            *l = j;
            continue;
        }
        if drop_ids.contains(&l.id) || !paint_of_list(l) {
            continue;
        }
        let Some(Shape::Component(c)) = l.shapes.first() else { continue };
        if c.glyph == read.name {
            out.selfs.push(l.master.clone());
            if plain_fill(c)
                && i == 0
                && can_paint_own(font, &l.master, &read.name)
                && let Some(m) = read.layers.iter().find(|m| m.is_master_layer() && m.master == l.master)
            {
                let mut m = m.clone();
                m.info.attrs.full_color = true;
                m.shapes = std::mem::take(&mut m.shapes).into_iter().map(|s| with_paint(s, &c.info.attrs)).collect();
                if let Some(form) = l.extra.get(Family::Ufo, MARK) {
                    m.extra.insert(Family::Ufo, MARK, form.clone());
                }
                painted.push(m);
                drop_ids.insert(l.id.clone());
                out.own.push(l.master.clone());
            }
            continue;
        }
        let Some(t) = layer_glyph(font, uses, &read.name, l, i, fold) else { continue };
        l.shapes = t.shapes.into_iter().map(|s| with_paint(s, &t.attrs)).collect();
        l.extra.insert(Family::Ufo, CARRY, Value::Dict(t.carry));
        taken.push((t.name, l.master.clone()));
    }
    out.glyph.layers.retain(|l| !drop_ids.contains(&l.id));
    for p in painted {
        if let Some(m) = out.glyph.layers.iter_mut().find(|l| l.is_master_layer() && l.master == p.master) {
            *m = p;
        }
    }
    let mut at: HashMap<String, usize> = HashMap::new();
    for (name, master) in taken {
        let i = *at.entry(name.clone()).or_insert(out.used.len());
        match out.used.get_mut(i) {
            Some((_, masters)) => masters.push(master),
            None => out.used.push((name, vec![master])),
        }
    }
    out
}

/// Whether the layer glyph `name`, taken in `masters` by `base`'s layers, can leave the font: it
/// has a master layer in exactly those masters and nothing else names it.
fn removable(font: &Font, uses: &Uses, base: &str, name: &str, masters: &[String]) -> bool {
    let Some(g) = uses.live(font, name) else { return false };
    if g.layers.len() != masters.len() || !g.layers.iter().all(|l| l.is_master_layer() && masters.contains(&l.master)) {
        return false;
    }
    // Every component of it is one of the folded layers of `base`.
    if uses.components.get(name).copied().unwrap_or(0) != masters.len() || uses.live(font, base).is_none() {
        return false;
    }
    !uses.kerned.contains(name) && !uses.grouped.contains(name) && !uses.coded.has(name) && !uses.listed.has(name) && !uses.ordered.has(name)
}

/// What the writer gives back otherwise than it was read.
enum Differs {
    /// The layers of the glyph itself in these masters; none when something else of it does.
    Layers(Vec<String>),
    /// These layer glyphs.
    Glyphs(Vec<String>),
}

/// Whether the writer gives back `read` and the layer glyphs `f` took in from the folded glyph.
fn comes_back(font: &Font, uses: &Uses, read: &Glyph, f: &Folded) -> Result<(), Differs> {
    let used: HashSet<&str> = f.used.iter().map(|(n, _)| n.as_str()).collect();
    let taken = |n: &str| uses.live(font, n).is_some() && !used.contains(n);
    let coloured = |name: &str, master: &str| {
        if name == read.name {
            f.glyph.layers.iter().any(|l| l.master == master && l.info.attrs.full_color)
        } else {
            uses.live(font, name).is_some_and(|g| full_color_in(g, master))
        }
    };
    let limit = uses.live_glyphs(font).saturating_add(1);
    let Some((glyph, made)) = expand_glyph(&f.glyph, &taken, &coloured, limit) else { return Err(Differs::Layers(Vec::new())) };
    if let Some(masters) = differing(&glyph, read) {
        return Err(Differs::Layers(masters));
    }
    if made.len() != used.len() || !made.iter().all(|m| used.contains(m.name.as_str())) {
        return Err(Differs::Glyphs(f.used.iter().map(|(n, _)| n.clone()).collect()));
    }
    let same = |m: &Glyph| uses.live(font, &m.name).is_some_and(|o| differing(m, o).is_none());
    let differ: Vec<String> = made.iter().filter(|m| !same(m)).map(|m| m.name.clone()).collect();
    if differ.is_empty() { Ok(()) } else { Err(Differs::Glyphs(differ)) }
}

/// The masters whose layers differ between `a` and `b`, none of them when only something else does;
/// `None` when the glyphs are the same. The files of each master hold its layers only, so the
/// order of layers of different masters is no difference.
fn differing(a: &Glyph, b: &Glyph) -> Option<Vec<String>> {
    fn by_master(g: &Glyph) -> BTreeMap<&str, Vec<&Layer>> {
        let mut out: BTreeMap<&str, Vec<&Layer>> = BTreeMap::new();
        for l in &g.layers {
            out.entry(l.master.as_str()).or_default().push(l);
        }
        out
    }
    if a == b {
        return None;
    }
    let (of_a, of_b) = (by_master(a), by_master(b));
    let masters: BTreeSet<&str> = of_a.keys().chain(of_b.keys()).copied().collect();
    let masters: Vec<String> = masters.into_iter().filter(|m| of_a.get(m) != of_b.get(m)).map(str::to_string).collect();
    let mut rest = a.clone();
    rest.layers.clone_from(&b.layers);
    if masters.is_empty() && rest == *b { None } else { Some(masters) }
}

/// What the list leaves out of the colour layers of `font`, as the model has them, and which of
/// them it does not hold, one line per kind with the number of shapes or layers.
pub(crate) fn losses(font: &Font) -> Vec<String> {
    let settled = crate::colorsettle::settle(font);
    let font = settled.font.as_ref().unwrap_or(font);
    let (mut attrs, mut layers, mut pairs, mut masters, mut split) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let stated = records(font);
    for (at, g) in font.glyphs.iter().enumerate() {
        for (place, l) in g.layers.iter().enumerate() {
            if l.extra.get(Family::Ufo, MARK).is_some()
                && let Some((_, entry)) = crate::colorkeys::pair(font, l)
            {
                let mut info = l.info.clone();
                let name = match entry {
                    PaletteEntry::Index(i) => format!("Color {i}"),
                    PaletteEntry::Foreground => "Color *".to_string(),
                };
                if info.name.as_ref() == Some(&name) {
                    info.name = None;
                }
                let mut plain = Layer::new(&l.master, g.layer(&l.master).map_or(l.width, |m| m.width));
                plain.info.attrs.color_palette = Some(entry);
                let kept = |e: &glyphcraft_model::ExtraEntry| e.family == Family::Ufo && e.key.as_str() == MARK;
                pairs += usize::from(info != plain.info || l.width != plain.width || !l.extra.iter().all(kept));
                continue;
            }
            let painted_master = paints_master(l);
            let in_place = || matches!(leading_runs(font, g, place, l).as_deref(), Some([Run::Fill(..)]));
            masters += usize::from(painted_master && !stated.masters.contains_key(&(at, place)) && !in_place());
            let listed = !l.is_master_layer() && full_color_layer(l) && l.anchors.is_empty() && splits(l);
            if !(painted_master || listed) {
                continue;
            }
            if painted_master || expands(l) {
                attrs += l
                    .shapes
                    .iter()
                    .filter_map(|s| look(s).map(|(_, a)| a))
                    .filter(|a| **a != ShapeAttrs { fill_color: a.fill_color, gradient: a.gradient.clone(), ..Default::default() })
                    .count();
            }
            split += usize::from(
                expands(l)
                    && !stated.joined.contains(&(at, place))
                    && runs(l, &|name| has_full_color(font, name, &l.master)).is_some_and(|r| r.len() > 1),
            );
            if listed {
                let mut plain = Layer::new(&l.master, g.layer(&l.master).map_or(l.width, |m| m.width));
                plain.info.name = Some(FULL_COLOR_NAME.to_string());
                plain.info.attrs.full_color = true;
                let mut info = l.info.clone();
                if info.name.is_none() {
                    info.name = plain.info.name.clone();
                }
                let kept = |e: &glyphcraft_model::ExtraEntry| e.family == Family::Ufo && (e.key.as_str() == MARK || e.key.as_str() == CARRY);
                layers += usize::from(info != plain.info || l.width != plain.width || !l.extra.iter().all(kept));
            }
        }
    }
    let mut out = Vec::new();
    if attrs > 0 {
        out.push(format!("extra paint settings of shapes in color drawings ({attrs})"));
    }
    if layers > 0 {
        out.push(format!("the names, widths and other layer data of full-color layers in the color layer list ({layers})"));
    }
    if pairs > 0 {
        out.push(format!("the names, widths and other layer data of color palette layers in the color layer list ({pairs})"));
    }
    if masters > 0 {
        out.push(format!("the full color of master layers whose paints the reader could not tell from the glyph's other color layers; they open as full-color layers of their own ({masters})"));
    }
    if split > 0 {
        out.push(format!("full-color layers of several fills, each fill of which opens as a full-color layer of its own ({split})"));
    }
    if settled.unlisted > 0 {
        out.push(format!(
            "color palette layers of the color layer list written as UFO layers, because the list cannot hold every palette layer of their glyph ({})",
            settled.unlisted
        ));
    }
    out
}

#[cfg(test)]
#[path = "colorglyphs_tests.rs"]
mod tests;
