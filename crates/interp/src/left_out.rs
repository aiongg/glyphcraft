//! Drawings left out of interpolation, as a variable font is made from them.
//!
//! Row: `glyph.setSourceActive`.
//!
//! A drawing that is missing, where the glyph has no layer for a master, counts as one that is left out. A master that is a
//! layer of a UFO ([`is_sparse`]) holds a few glyphs on purpose: there one is missing only where the master lies beyond the
//! drawings the glyph uses ([`past_the_used`]).
//!
//! A static style beyond the last drawing a glyph uses is extrapolated from the ones it uses. A variable font cannot
//! extrapolate: there its outlines go back to the origin's towards the end of the axis. So a glyph whose left-out
//! drawings lie beyond the ones it uses gets drawings at that end, as a static style there has them, and they count as
//! sources. Between two of them the variable font then moves as the static styles do:
//! - Each used source that stands away from the origin on such an axis gets a drawing at the end of the axis, and one at the
//!   last place used on it, with its own values on the other axes. A place a source already has gets none.
//! - At the place of a master it is the master's own layer. Elsewhere it is an intermediate layer.
//! - Each alternate set gets its own, from the sources it interpolates from ([`AlternateSet::sources`]).
//! - An axis on which the used sources all stand at the origin's place gets none: a static style does not change along it
//!   either.
//!
//! This holds where the used sources stand on a grid. With a source off the grid of two or more axes the two kinds of font can
//! differ between the drawings, since the extrapolating model divides the space in another way.
//!
//! Every other left-out master layer keeps its mark and shows the interpolation there, for what uses the glyph at that
//! master: a decomposed component, the mark positions. For the same use a missing one becomes a layer with that mark.
//!
//! [`AlternateSet::sources`]: crate::AlternateSet::sources

use std::collections::HashSet;

use glyphcraft_model::alternates::{has_range, normal_layer};
use glyphcraft_model::{Family, Font, Glyph, Hoi, Layer, Master, Rare, Shape};

use crate::InterpError;
use crate::designspace::{Designspace, Location, MasterInfo};
use crate::instance::{InterpOptions, interpolate_layer_in};
use crate::rules::RangeSet;
use crate::sources::{GlyphSources, Source, bits, range_box, set_inactive};

/// Whether the master `id` is a layer of a UFO, which holds only the glyphs that need a drawing there.
pub fn is_sparse(font: &Font, id: &str) -> bool {
    let of_layer = |m: &Master| m.extra.get(Family::Designspace, "layer").is_some() || m.own_layer().is_some() || font.gives_only_glyphs(m);
    font.masters.iter().any(|m| m.id == id && of_layer(m))
}

/// The masters that `glyph`, whose sources are `sources`, has no layer for and should have. `sparse` says of each master of
/// `designspace` whether it is one ([`is_sparse`]).
pub(crate) fn missing<'d>(designspace: &'d Designspace, sparse: &[bool], glyph: &Glyph, sources: &GlyphSources) -> Vec<&'d MasterInfo> {
    let without = designspace.masters().iter().zip(sparse).filter(|(m, _)| glyph.layer(&m.id).is_none());
    without.filter(|(m, sparse)| !**sparse || past_the_used(designspace, sources, &m.location)).map(|(m, _)| m).collect()
}

/// Whether `place` lies beyond the drawings that `sources`, or one of its alternate sets, uses on an axis along which they
/// change: a static style goes on past them there.
pub fn past_the_used(designspace: &Designspace, sources: &GlyphSources, place: &Location) -> bool {
    let there = Source { layer_id: String::new(), master: String::new(), location: place.clone(), is_master: true };
    let past = |used: &[Source]| !unreached_ends(designspace, used, &[&there]).is_empty();
    past(&sources.main) || sources.alternates.iter().any(|set| past(&set.sources))
}

/// Most drawings one glyph gets beyond the ones it uses, for its main sources and for each alternate set.
pub const MAX_ADDED_DRAWINGS: usize = 256;

/// Coordinates closer than this are one place.
const SAME_PLACE: f64 = 1e-6;

/// An end of an axis that left-out drawings reach and used ones do not, in internal coordinates.
struct End {
    axis: usize,
    /// Where the axis has its origin.
    origin: f64,
    /// The last place used on the way to the end.
    last: f64,
    end: f64,
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME_PLACE
}

fn same_place(a: &Location, b: &Location) -> bool {
    a.0.len() == b.0.len() && a.0.iter().zip(&b.0).all(|(a, b)| near(*a, *b))
}

/// The ends of the axes that a source of `out` lies towards, beyond every source of `used`.
fn unreached_ends(designspace: &Designspace, used: &[Source], out: &[&Source]) -> Vec<End> {
    let mut ends = Vec::new();
    for (axis, info) in designspace.axes().iter().enumerate() {
        let origin = info.internal.default;
        let on = |s: &Source| s.location.0.get(axis).copied().unwrap_or(origin);
        if used.iter().all(|s| near(on(s), origin)) {
            continue;
        }
        let (lowest, highest) = info.internal_span();
        for (side, span_end) in [(-1.0, lowest), (1.0, highest)] {
            let farthest = |a: f64, b: f64| if side * b > side * a { b } else { a };
            let last = used.iter().map(on).fold(origin, farthest);
            let left_out = out.iter().map(|s| on(s)).fold(last, farthest);
            if near(left_out, last) {
                continue;
            }
            // A master can stand past the end a stated range gives the axis; an intermediate layer there is no source.
            let master = out.iter().filter(|s| s.is_master).map(|s| on(s)).fold(last, farthest);
            let end = if near(master, span_end) { master } else { farthest(span_end, master) };
            if side * (end - last) > SAME_PLACE {
                ends.push(End { axis, origin, last, end });
            }
        }
    }
    ends
}

/// The places towards `ends` that need a drawing beside those of `used`, each with the master of the source it follows from.
fn added_places(used: &[Source], ends: &[End]) -> Result<Vec<(Location, String)>, InterpError> {
    let too_many = || InterpError::LimitExceeded { what: "drawings a glyph needs beyond the ones it uses", limit: MAX_ADDED_DRAWINGS };
    let key = |l: &Location| -> Vec<u64> { l.0.iter().map(|v| bits(*v)).collect() };
    let mut seen: HashSet<Vec<u64>> = used.iter().map(|s| key(&s.location)).collect();
    let mut out: Vec<(Location, String)> = Vec::new();
    for source in used {
        let mut places = vec![source.location.clone()];
        for end in ends {
            let moves = source.location.0.get(end.axis).is_some_and(|v| !near(*v, end.origin));
            if !moves {
                continue;
            }
            let to: Vec<f64> = [end.last, end.end].into_iter().filter(|v| !near(*v, end.origin)).collect();
            let moved: Vec<Location> = places
                .iter()
                .flat_map(|place| {
                    to.iter().filter_map(move |v| {
                        let mut place = place.clone();
                        let slot = place.0.get_mut(end.axis).filter(|slot| !near(**slot, *v))?;
                        *slot = *v;
                        Some(place)
                    })
                })
                .collect();
            places.extend(moved);
            if places.len() > MAX_ADDED_DRAWINGS {
                return Err(too_many());
            }
        }
        for place in places {
            let there = |s: &Source| same_place(&s.location, &place);
            if seen.insert(key(&place)) && !used.iter().any(there) && !out.iter().any(|(p, _)| same_place(p, &place)) {
                out.push((place, source.master.clone()));
            }
        }
        if out.len() > MAX_ADDED_DRAWINGS {
            return Err(too_many());
        }
    }
    Ok(out)
}

/// `glyph` interpolated from `used` alone at `place`; `None` when those do not match or have none at the origin, which the
/// check before an export reports.
fn drawing(
    font: &Font,
    designspace: &Designspace,
    glyph: &str,
    used: &[Source],
    place: &Location,
    options: &InterpOptions,
) -> Result<Option<Layer>, InterpError> {
    let sources = GlyphSources { glyph: glyph.to_string(), main: used.to_vec(), ..GlyphSources::default() };
    match interpolate_layer_in(font, designspace, &sources, place, options) {
        Ok(mut layer) => {
            set_inactive(&mut layer, false);
            straighten(&mut layer, None);
            Ok(Some(layer))
        }
        Err(e @ (InterpError::BadNumber { .. } | InterpError::LimitExceeded { .. } | InterpError::Cancelled)) => Err(e),
        Err(_) => Ok(None),
    }
}

/// Takes the interpolation curves off the nodes of `layer`: those of the axis `tag`, or all of them.
fn straighten(layer: &mut Layer, tag: Option<&str>) {
    for shape in &mut layer.shapes {
        let Shape::Path(path) = shape else { continue };
        for node in path.nodes.iter_mut().filter(|n| !n.info.hoi.is_empty()) {
            let mut info = (*node.info).clone();
            match tag {
                Some(tag) => info.hoi.0.retain(|curve| curve.axis != tag),
                None => info.hoi = Hoi::default(),
            }
            node.info = Rare::new(info);
        }
    }
}

/// Puts `new` into the place of `layer`, which keeps what it is in the glyph.
fn redraw(layer: &mut Layer, new: Layer) {
    let old = std::mem::replace(layer, new);
    layer.id = old.id;
    layer.master = old.master;
    let (info, was) = (&mut *layer.info, &*old.info);
    info.name.clone_from(&was.name);
    info.attrs.coordinates.clone_from(&was.attrs.coordinates);
    info.attrs.axis_rules.clone_from(&was.attrs.axis_rules);
}

/// The layers a glyph gets while it is redrawn.
struct Redrawn<'a> {
    font: &'a Font,
    designspace: &'a Designspace,
    glyph: Glyph,
    added: usize,
}

impl Redrawn<'_> {
    /// Adds `layer`, a source at `place` that belongs to `master`, or to the master that stands there. Gives that master's id.
    fn add(&mut self, mut layer: Layer, place: &Location, master: &str) -> Option<String> {
        let there = self.designspace.masters().iter().find(|m| same_place(&m.location, place)).map(|m| m.id.clone());
        layer.master = there.clone().unwrap_or_else(|| master.to_string());
        // A master layer can be a color or smart layer and a source at once; any other layer with these is no source.
        let attrs = &mut layer.info.attrs;
        (attrs.color_palette, attrs.full_color, attrs.svg, attrs.sbix_size) = (None, false, false, None);
        attrs.smart_poles.clear();
        if there.is_none() {
            let of_axis = |i: usize| self.designspace.axes().iter().position(|a| a.font_axis == i).and_then(|k| place.0.get(k)).copied();
            layer.info.attrs.coordinates = self.font.axes.at((0..self.font.axes.len()).map(of_axis));
        }
        loop {
            self.added += 1;
            layer.id = format!("{} past the used ones {}", layer.master, self.added);
            if !self.glyph.layers.iter().any(|l| l.id == layer.id) {
                break;
            }
        }
        self.glyph.layers.push(layer);
        there
    }

    /// Takes the curves on the axes of `ends` off the used sources that no other used one follows there with the same values
    /// on the other axes: the lower layer of a span keeps its curve, and a static style goes straight on past the last one.
    fn lead_straight(&mut self, used: &[Source], ends: &[End], of_set: bool) {
        for end in ends {
            let Some(info) = self.designspace.axes().get(end.axis) else { continue };
            let follows = |a: &Source, b: &Source| {
                a.location.0.iter().zip(&b.location.0).enumerate().all(
                    |(i, (a, b))| {
                        if i == end.axis { info.sign() * (b - a) > SAME_PLACE } else { near(*a, *b) }
                    },
                )
            };
            for source in used.iter().filter(|s| !used.iter().any(|other| follows(s, other))) {
                // A main source that stands in for the set keeps the curves it has as one.
                let own = |l: &&mut Layer| l.id == source.layer_id && (!of_set || has_range(l));
                if let Some(layer) = self.glyph.layers.iter_mut().find(own) {
                    straighten(layer, Some(&info.tag));
                }
            }
        }
    }
}

/// `glyph`, some sources of which are left out or `missing`, with the drawings of the module's rules; `None` when nothing
/// changes.
pub(crate) fn redrawn(
    font: &Font,
    designspace: &Designspace,
    glyph: &Glyph,
    sources: &GlyphSources,
    missing: &[&MasterInfo],
    options: &InterpOptions,
) -> Result<Option<Glyph>, InterpError> {
    let layer_of = |s: &Source| glyph.layers.iter().find(|l| l.id == s.layer_id);
    let is_main = |s: &Source| s.is_master && normal_layer(glyph, &s.master).is_some_and(|l| l.id == s.layer_id);
    let ranged = |s: &Source| layer_of(s).is_some_and(has_range);
    let no_layer = |m: &&MasterInfo| Source { layer_id: String::new(), master: m.id.clone(), location: m.location.clone(), is_master: true };
    let missing: Vec<Source> = missing.iter().map(no_layer).collect();
    let main_out: Vec<&Source> = sources.inactive.iter().filter(|s| is_main(s) || !ranged(s)).chain(&missing).collect();
    let draw = |used: &[Source], place: &Location| drawing(font, designspace, &glyph.name, used, place, options);

    let mut out = Redrawn { font, designspace, glyph: glyph.clone(), added: 0 };
    let mut changed = false;
    // The places of masters that have a source again.
    let mut again: Vec<(Location, String)> = Vec::new();
    let ends = unreached_ends(designspace, &sources.main, &main_out);
    let mut places = added_places(&sources.main, &ends)?;
    for source in main_out.iter().filter(|s| s.is_master) {
        let at = places.iter().position(|(place, _)| same_place(place, &source.location));
        let has_layer = !source.layer_id.is_empty();
        if !has_layer && at.is_some() {
            // It is drawn with the other places below.
            continue;
        }
        let new = match draw(&sources.main, &source.location) {
            Ok(Some(new)) => new,
            Err(e) if at.is_some() => return Err(e),
            _ => continue,
        };
        if !has_layer {
            out.add(new, &source.location, &source.master);
            if let Some(layer) = out.glyph.layers.last_mut() {
                layer.id.clone_from(&source.master);
                layer.master.clone_from(&source.master);
                set_inactive(layer, true);
            }
            changed = true;
            continue;
        }
        let Some(layer) = out.glyph.layers.iter_mut().find(|l| l.id == source.layer_id) else { continue };
        redraw(layer, new);
        changed = true;
        if let Some(at) = at {
            // A range on it made it an alternate layer too; each alternate set gets a drawing of its own below.
            if has_range(layer) {
                layer.info.attrs.axis_rules.clear();
            }
            again.push(places.swap_remove(at));
        } else {
            set_inactive(layer, true);
        }
    }
    for (place, master) in places {
        let Some(new) = draw(&sources.main, &place)? else { continue };
        if let Some(there) = out.add(new, &place, &master) {
            // The glyph had no layer for this master.
            if let Some(layer) = out.glyph.layers.last_mut() {
                layer.id = there;
            }
            again.push((place, master));
        }
        changed = true;
    }
    out.lead_straight(&sources.main, &ends, false);

    for set in &sources.alternates {
        let Some(rules) = set.sources.iter().find_map(|s| layer_of(s).filter(|l| has_range(l))).map(|l| l.info.attrs.axis_rules.clone()) else {
            continue;
        };
        let same_ranges = |s: &Source| {
            let own = layer_of(s).filter(|l| has_range(l)).map(|l| l.info.attrs.axis_rules.in_order(&font.axes).into_owned());
            own.and_then(|rules| RangeSet::from_rules(designspace, &rules).ok())
                .is_some_and(|ranges| range_box(designspace, &ranges) == range_box(designspace, &set.ranges))
        };
        let set_out: Vec<&Source> = sources.inactive.iter().filter(|s| is_main(s) || same_ranges(s)).chain(&missing).collect();
        let ends = unreached_ends(designspace, &set.sources, &set_out);
        let mut places = added_places(&set.sources, &ends)?;
        // Where a master has a source again, that one would stand in for the set.
        for (place, master) in &again {
            if !set.sources.iter().any(|s| same_place(&s.location, place)) && !places.iter().any(|(p, _)| same_place(p, place)) {
                places.push((place.clone(), master.clone()));
            }
        }
        for (place, master) in places {
            let Some(mut new) = draw(&set.sources, &place)? else { continue };
            new.info.attrs.axis_rules.clone_from(&rules);
            out.add(new, &place, &master);
            changed = true;
        }
        out.lead_straight(&set.sources, &ends, true);
    }
    Ok(changed.then_some(out.glyph))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::{Anchor, HoiAxis, HoiCurve, Instance, NodeInfo, PerAxis};

    use super::*;
    use crate::sources::tests::{font_with, glyph, layer, master, rect};
    use crate::sources::{is_inactive, with_inactive_interpolated};

    fn out(mut l: Layer) -> Layer {
        set_inactive(&mut l, true);
        l
    }

    fn redrawn_glyph(font: &Font) -> Result<Glyph, InterpError> {
        let space = Designspace::new(font).unwrap();
        let options = InterpOptions { hoi: false, ..InterpOptions::default() };
        let drawn = with_inactive_interpolated(font, &space, &options)?.unwrap();
        Ok(Glyph::clone(drawn.glyph("g").unwrap()))
    }

    /// What marks and components read at a master is the interpolated drawing, anchors included. It counts as a source only
    /// where the used ones do not reach.
    #[test]
    fn a_drawing_past_the_used_ones_becomes_a_source_and_one_between_them_does_not() {
        let with_anchor = |id: &str, w: f64, x: f64| {
            let mut l = layer(id, id, vec![rect(w)]);
            l.anchors.push(Anchor::new("top", x, 700.0));
            l
        };
        let masters = || vec![master("thin", "Thin", &[100.0]), master("mid", "Mid", &[300.0]), master("black", "Black", &[900.0])];
        let state = |left_out: &str| {
            let drawn = [("thin", 100.0, 10.0), ("mid", 200.0, 20.0), ("black", 1000.0, 500.0)];
            let layers = drawn.map(|(id, w, x)| if id == left_out { out(with_anchor(id, w, x)) } else { with_anchor(id, w, x) });
            let font = font_with(&[("Weight", "wght")], masters(), Vec::<Instance>::new(), vec![glyph("g", layers.to_vec())]);
            let g = redrawn_glyph(&font).unwrap();
            assert_eq!(g.layers.len(), 3);
            let l = g.layer(left_out).unwrap();
            let Some(Shape::Path(p)) = l.shapes.first() else { panic!("no path") };
            (p.nodes.iter().map(|n| n.x).fold(0.0, f64::max), l.anchors[0].x, is_inactive(l))
        };
        assert_eq!(state("black"), (500.0, 50.0, false));
        assert_eq!(state("mid"), (325.0, 132.5, true));
    }

    /// Mid Wide has no used drawing after it in its row, though Bold stands further on in another one.
    #[test]
    fn a_curve_that_led_nowhere_does_not_lead_to_an_added_drawing() {
        let curved = |id: &str| {
            let mut l = layer(id, id, vec![rect(100.0)]);
            let Some(Shape::Path(p)) = l.shapes.first_mut() else { panic!("no path") };
            let curve = HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 1.0, y: 1.0 } };
            p.nodes[0].info = Rare::new(NodeInfo { hoi: Hoi(vec![curve]), ..NodeInfo::default() });
            l.info.attrs.full_color = true;
            l
        };
        let places =
            [("light", [0.0, 0.0]), ("bold", [600.0, 0.0]), ("black", [1000.0, 0.0]), ("light wide", [0.0, 100.0]), ("mid wide", [300.0, 100.0])];
        let masters = places.iter().map(|(id, at)| master(id, id, at)).collect();
        let layers = places.iter().map(|(id, _)| if *id == "black" { out(curved(id)) } else { curved(id) }).collect();
        let font = font_with(&[("Weight", "wght"), ("Width", "wdth")], masters, Vec::new(), vec![glyph("g", layers)]);
        let g = redrawn_glyph(&font).unwrap();
        let bent = |id: &str| crate::hoi::has_curves(g.layer(id).unwrap());
        assert_eq!(places.map(|(id, _)| bent(id)), [true, false, false, true, false]);
        // The added drawings of a color glyph are sources too: Bold Wide and Black Wide.
        let mut plain = font.clone();
        plain.glyphs = glyphcraft_model::GlyphTable::from_glyphs(vec![std::sync::Arc::new(g)]);
        let sources = GlyphSources::of(&plain, &Designspace::new(&plain).unwrap(), "g").unwrap();
        assert_eq!(sources.main.iter().filter(|s| !s.is_master).count(), 2);
    }

    /// The number of places doubles with each axis a source moves on: it is counted while they are made.
    #[test]
    fn too_many_places_past_the_used_ones_are_refused() {
        let axes: Vec<(String, String)> = (0..12).map(|i| (format!("Axis {i}"), format!("AX{i:02}"))).collect();
        let axes: Vec<(&str, &str)> = axes.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
        let at = |v: f64| vec![v; 12];
        let masters = vec![master("low", "Low", &at(0.0)), master("mid", "Mid", &at(500.0)), master("high", "High", &at(1000.0))];
        let layers = vec![layer("low", "low", vec![rect(1.0)]), layer("mid", "mid", vec![rect(2.0)]), out(layer("high", "high", vec![rect(3.0)]))];
        let mut font = font_with(&axes, masters, Vec::new(), vec![glyph("g", layers)]);
        assert!(matches!(redrawn_glyph(&font), Err(InterpError::LimitExceeded { limit: MAX_ADDED_DRAWINGS, .. })));
        // A drawing that stays between the used ones needs none.
        let mut g = Glyph::clone(font.glyph("g").unwrap());
        set_inactive(&mut g.layers[2], false);
        let mut between = out(layer("mid", "between", vec![rect(9.0)]));
        between.info.attrs.coordinates = PerAxis::as_read(vec![Some(700.0); 12]);
        g.layers.push(between);
        font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(vec![std::sync::Arc::new(g)]);
        let options = InterpOptions::default();
        assert!(with_inactive_interpolated(&font, &Designspace::new(&font).unwrap(), &options).unwrap().is_none());
    }
}
