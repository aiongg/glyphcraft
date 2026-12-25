//! The anchors of a variable font's glyphs at the locations of intermediate layers
//! (`intermediateLayer.sparseInExport`, `compile.markFeatureWriter`), for the mark writer to give
//! each anchor its position there.
//!
//! - A glyph with an intermediate layer has that layer's anchors there, passed on from its
//!   components as on a master layer.
//! - A composite without a layer there, whose components (nested ones included) have one, is drawn
//!   there from its own sources with its components drawn from theirs, so the anchors it takes
//!   from those components move with them. For the propagation it gets a temporary layer,
//!   interpolated from its own sources. Its other anchors have no position of their own there:
//!   they vary with its own sources only. So do all anchors of a composite that some master has
//!   no layer for: without the masters around it, a position between them would hold at that place
//!   alone. A component none of whose anchors moves there passes on none that does.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use glyphcraft_components::propagate::{AnchorSource, EffectiveAnchor, effective_anchors_of_layers, propagate_anchors_enabled};
use glyphcraft_interp::{InterpOptions, ModelKind};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::pinned::intermediate_location;
use glyphcraft_model::{Font, Layer, MAX_COMPONENT_DEPTH, PerAxis, Shape};

use crate::layout::VariableLayout;
use crate::var::reduce::key;

/// Most temporary layers one variable font gets; the composites past it keep the anchor positions
/// of their own sources, with a warning.
const MAX_TEMPORARY_LAYERS: usize = 65_536;
/// Most places held for the glyphs of one font while they are gathered.
const MAX_REACHED_PLACES: usize = 4_000_000;

/// The anchors by glyph name: at each place (an index into [`VariableLayout::locations`]) where
/// the glyph has anchors that do not follow from its master layers.
pub(crate) type Located = HashMap<String, Vec<(usize, Vec<EffectiveAnchor>)>>;

/// Where the glyphs of a font have intermediate layers, themselves or in their components.
struct Reach<'a> {
    font: &'a Font,
    origin: &'a str,
    /// Each glyph's intermediate layers that are sources: the place and the layer.
    own: HashMap<&'a str, Vec<(usize, &'a Layer)>>,
    memo: HashMap<&'a str, Rc<BTreeSet<usize>>>,
    left: usize,
    cut: bool,
}

/// The base glyphs of `name`'s layer for `master`.
fn bases<'a>(font: &'a Font, name: &str, master: &str) -> impl Iterator<Item = &'a str> {
    let layer = font.glyph(name).and_then(|g| g.layer(master));
    layer.into_iter().flat_map(|l| &l.shapes).filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    })
}

impl<'a> Reach<'a> {
    fn new(font: &'a Font, variable: &'a VariableLayout<'a>, origin: &'a str) -> Self {
        let places: HashMap<Vec<u64>, usize> = variable.locations.iter().enumerate().map(|(k, l)| (key(l), k)).collect();
        let mut own = HashMap::new();
        for g in font.glyphs.iter() {
            let Some(sources) = variable.glyph_sources.get(&g.name) else { continue };
            // A glyph the origin does not have does not vary.
            if sources.missing_masters.iter().any(|m| m == origin) {
                continue;
            }
            let layers: Vec<(usize, &Layer)> = sources
                .main
                .iter()
                .filter(|s| !s.is_master)
                .filter_map(|s| Some((*places.get(&key(&s.location))?, g.layers.iter().find(|l| l.id == s.layer_id)?)))
                .collect();
            if !layers.is_empty() {
                own.insert(g.name.as_str(), layers);
            }
        }
        Reach { font, origin, own, memo: HashMap::new(), left: MAX_REACHED_PLACES, cut: false }
    }

    fn own(&self, name: &str) -> &[(usize, &'a Layer)] {
        self.own.get(name).map_or(&[][..], Vec::as_slice)
    }

    /// The places where `name` or a glyph it reaches through its components has a layer.
    fn of(&mut self, name: &'a str, depth: usize) -> Rc<BTreeSet<usize>> {
        if let Some(found) = self.memo.get(name) {
            return found.clone();
        }
        // A glyph that reaches itself adds nothing.
        self.memo.insert(name, Rc::default());
        let mut parts: Vec<Rc<BTreeSet<usize>>> = Vec::new();
        if depth < MAX_COMPONENT_DEPTH {
            let bases: BTreeSet<&'a str> = bases(self.font, name, self.origin).collect();
            for base in bases {
                let part = self.of(base, depth + 1);
                if !part.is_empty() {
                    parts.push(part);
                }
            }
        }
        let own: BTreeSet<usize> = self.own(name).iter().map(|(k, _)| *k).collect();
        // Most composites have one base with layers: they share its set.
        let found = match (parts.as_slice(), own.is_empty()) {
            ([], _) => Rc::new(own),
            ([one], true) => one.clone(),
            _ => {
                let mut all = own;
                for part in &parts {
                    if part.len() > self.left {
                        self.cut = true;
                        break;
                    }
                    self.left -= part.len();
                    all.extend(part.iter().copied());
                }
                Rc::new(all)
            }
        };
        self.memo.insert(name, found.clone());
        found
    }
}

/// The anchors of the glyphs `names` (source names) of `font` at `variable`'s intermediate
/// locations. `passes` says which glyphs take anchors from their components.
pub(crate) fn located<'a>(
    font: &'a Font,
    data: Option<&GlyphData>,
    variable: &'a VariableLayout<'a>,
    names: &[&'a str],
    passes: impl Fn(&str) -> bool,
    warnings: &mut Vec<String>,
) -> Located {
    let mut out = Located::new();
    let Some(origin) = variable.designspace.origin().map(|m| m.id.as_str()) else { return out };
    if variable.locations.is_empty() || font.glyphs.iter().all(|g| g.layers.iter().all(|l| l.anchors.is_empty())) {
        return out;
    }
    let mut reach = Reach::new(font, variable, origin);
    if reach.own.is_empty() {
        return out;
    }
    let passes = |name: &str| passes(name) && propagate_anchors_enabled(font);

    // The temporary layers, in a copy of the font.
    let mut prefix = String::from("located ");
    while font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.id.starts_with(&prefix))) {
        prefix.push(' ');
    }
    let mut coordinates: HashMap<usize, PerAxis<Option<f64>>> = HashMap::new();
    for (k, layer) in font.glyphs.iter().flat_map(|g| reach.own(&g.name)) {
        if let Entry::Vacant(slot) = coordinates.entry(*k)
            && let Some(at) = intermediate_location(font, layer)
        {
            slot.insert(font.axes.at(at.into_iter().map(Some)));
        }
    }
    let options = InterpOptions { model: ModelKind::Variable, hoi: false, ..InterpOptions::default() };
    let mut with_layers = font.clone();
    let mut made: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut left = MAX_TEMPORARY_LAYERS;
    let mut cut = false;
    if names.iter().any(|n| passes(n)) {
        for g in font.glyphs.iter() {
            let (Some(sources), true) = (variable.glyph_sources.get(&g.name), bases(font, &g.name, origin).next().is_some()) else { continue };
            if !sources.missing_masters.is_empty() {
                continue;
            }
            let mut layers = Vec::new();
            for &k in reach.of(&g.name, 0).iter().filter(|k| !reach.own(&g.name).iter().any(|(own, _)| own == *k)) {
                let (Some(location), Some(at)) = (variable.locations.get(k), coordinates.get(&k)) else { continue };
                if left == 0 {
                    cut = true;
                    break;
                }
                left -= 1;
                // Layers that do not fit together have no drawing between them.
                let Ok(mut layer) = glyphcraft_interp::instance::interpolate_layer_in(font, variable.designspace, sources, location, &options) else {
                    break;
                };
                layer.id = format!("{prefix}{k}");
                layer.info.attrs.coordinates.clone_from(at);
                layers.push(layer);
                made.entry(g.name.as_str()).or_default().push(k);
            }
            if !layers.is_empty()
                && let Ok(mut copy) = with_layers.glyph_mut(&g.name)
            {
                copy.layers.extend(layers);
            }
        }
    }
    if cut || reach.cut {
        warnings.push(format!(
            "the components of the font's glyphs have too many intermediate layers: past {MAX_TEMPORARY_LAYERS}, the anchors of composites follow their masters only"
        ));
    }

    // Per layer asked for: the glyph, the place and whether the layer is a temporary one.
    let mut asked: Vec<(&'a str, usize, bool)> = Vec::new();
    let mut layers: Vec<(&str, String)> = Vec::new();
    for &name in names {
        if !passes(name) {
            let own: Vec<(usize, Vec<EffectiveAnchor>)> = reach.own(name).iter().map(|(k, l)| (*k, stored(l))).collect();
            if !own.is_empty() {
                out.insert(name.to_string(), own);
            }
            continue;
        }
        for (k, layer) in reach.own(name) {
            asked.push((name, *k, false));
            layers.push((name, layer.id.clone()));
        }
        for k in made.get(name).into_iter().flatten() {
            asked.push((name, *k, true));
            layers.push((name, format!("{prefix}{k}")));
        }
    }
    let wanted: Vec<(&str, &str)> = layers.iter().map(|(g, l)| (*g, l.as_str())).collect();
    let found = effective_anchors_of_layers(&with_layers, data, &wanted);
    if let Some((glyph, e)) = found.failed.first() {
        warnings.push(format!(
            "anchors were not passed on from components on {} {layers} one of `{glyph}`, so {anchors}: {e}",
            found.failed.len(),
            layers = glyphcraft_model::noun(found.failed.len(), "intermediate layer,", "intermediate layers, such as"),
            anchors = glyphcraft_model::noun(found.failed.len(), "it uses its own anchors", "those use their own anchors")
        ));
    }
    let at: HashMap<(&str, usize), &[EffectiveAnchor]> =
        asked.iter().zip(&found.anchors).filter(|((_, _, temporary), _)| *temporary).map(|((name, k, _), a)| ((*name, *k), a.as_slice())).collect();
    let mut memo = HashMap::new();
    // Of a temporary layer only what moves with a component that has a layer here.
    let kept: Vec<Vec<bool>> = asked
        .iter()
        .zip(&found.anchors)
        .map(|((_, k, temporary), anchors)| anchors.iter().map(|a| !temporary || follows(a, *k, 0, &reach, &at, &mut memo)).collect())
        .collect();
    for (((name, k, temporary), mut anchors), kept) in asked.into_iter().zip(found.anchors).zip(kept) {
        if temporary {
            let mut kept = kept.into_iter();
            anchors.retain(|_| kept.next().unwrap_or(false));
            if anchors.is_empty() {
                continue;
            }
        }
        out.entry(name.to_string()).or_default().push((k, anchors));
    }
    out
}

/// Whether `anchor` comes from a component with anchors that move at place `k`: one with a layer
/// there, or a composite of which `at` has the anchors on its temporary layer and one follows such a
/// component in turn. A composite `at` does not have counts when its components reach a layer there.
fn follows<'a>(
    anchor: &'a EffectiveAnchor,
    k: usize,
    depth: usize,
    reach: &Reach<'_>,
    at: &HashMap<(&'a str, usize), &'a [EffectiveAnchor]>,
    memo: &mut HashMap<(&'a str, usize), bool>,
) -> bool {
    let AnchorSource::Component { base, .. } = &anchor.source else { return false };
    let base = base.as_str();
    if reach.own(base).iter().any(|(own, _)| *own == k) {
        return true;
    }
    if let Some(known) = memo.get(&(base, k)) {
        return *known;
    }
    if depth >= MAX_COMPONENT_DEPTH {
        return false;
    }
    // A glyph that reaches itself adds nothing.
    memo.insert((base, k), false);
    let moves = match at.get(&(base, k)) {
        Some(anchors) => anchors.iter().any(|a| follows(a, k, depth + 1, reach, at, memo)),
        None => reach.memo.get(base).is_some_and(|places| places.contains(&k)),
    };
    memo.insert((base, k), moves);
    moves
}

/// A layer's anchors as stored.
fn stored(layer: &Layer) -> Vec<EffectiveAnchor> {
    layer.anchors.iter().map(|a| EffectiveAnchor { name: a.name.clone(), x: a.x, y: a.y, source: AnchorSource::Own, turned: false }).collect()
}

#[cfg(test)]
#[path = "marks_located_tests.rs"]
mod tests;
