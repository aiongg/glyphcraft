//! Applying chosen changes of a [`Diff`] to a copy of A (`source.merge`).
//!
//! The changes come from comparing the same two fonts, so their indices point into A and B as
//! they are. Parts are applied in an order that keeps the font consistent: axes (moving the
//! master and instance locations with them), masters, instances, Font Info, glyphs, kerning
//! (then what names a renamed glyph gets the name it has in the result, [`follow_renames`]),
//! features; the layers and kerning of removed masters go last, and then the glyphs that would have
//! two sources at one place are settled ([`settle_places`]) and the styles of a family that got another
//! name stay together ([`StyleLinks::follow_merge`]). The caller checks that the result is a
//! consistent font before writing anything.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_hinting::Source;
use glyphcraft_model::{
    Axis, AxisId, Font, Glyph, GlyphTable, Instance, KernWrite, Layer, Master, MetricId, NumberId, PerAxis, Renamed, Shape, StemId, side_group,
    with_renamed_references,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::super::kerning_group_edits::{Along, Version, keep_all_own_values};
use super::compare::{Change, Diff, Dir, List, Place, glyph_at, kern_pairs, map_glyph, mapped_context, to_json};
use crate::cmd::merged_layers::settle_places;
use crate::cmd::metric_defs::{JoinedReferences, ReferenceLists, take_unlisted};
use crate::cmd::style_links::StyleLinks;
use crate::{EngineError, Result};

fn stale(c: &Change) -> EngineError {
    EngineError::Interaction(format!("change {} does not apply to BASE as it is now: compare the sources again", c.id))
}

/// A copy of `a` with the `chosen` changes of `diff` (a comparison of `a` with `b`) applied, and what
/// to tell the user about it. A glyph that comes into another kerning group keeps what its own pairs gave it, as with
/// every other command, unless the value is the one `b` has; `command` is the one that asks. Also `b` as it was taken from: with the
/// numbers of `a`, and with TrueType instructions that name zones and stems of the result. `everything`: the result is to be `b`, so a
/// layer that stores the same instructions in both means by them what it means in `b`.
pub(super) fn apply(
    command: &'static str,
    a: &Font,
    b: &Font,
    diff: &Diff,
    chosen: &[&Change],
    everything: bool,
) -> Result<(Font, Vec<String>, Font)> {
    let mut file = b.with_ids_of(&[a]).into_owned();
    let b = &file.clone();
    let mut font = a.clone();
    let of = |list: List| -> Vec<&Change> {
        chosen
            .iter()
            .copied()
            .filter(|c| match &c.place {
                Place::Record { list: l, .. } | Place::Order(l) => *l == list,
                _ => false,
            })
            .collect()
    };
    let pairs = |list: List| diff.pairs.get(&list).cloned().unwrap_or_default();

    let sel = of(List::Axes);
    if !sel.is_empty() {
        let (mut axes, from) = records(&font.axes, &b.axes, &pairs(List::Axes), &sel, Clone::clone, keep_none)?;
        for (axis, from) in axes.iter_mut().zip(&from) {
            if let Some(was) = from.and_then(|i| font.axes.get(i)) {
                axis.id = was.id;
            }
        }
        let identity = from.len() == font.axes.len() && from.iter().enumerate().all(|(i, f)| *f == Some(i));
        if !identity {
            let whole = |place: &PerAxis<f64>, axis: &Axis| place.on(axis.id).copied().unwrap_or(axis.range.map_or(0.0, |r| r.default));
            let gone: Vec<AxisId> = font.axes.iter().map(|was| was.id).filter(|was| axes.iter().all(|axis| axis.id != *was)).collect();
            *font.axes.edit() = axes;
            gone.into_iter().for_each(|axis| font.forget_axis(axis));
            let Font { axes, masters, instances, .. } = &mut font;
            let relocate = |place: &mut PerAxis<f64>| *place = axes.at(axes.iter().map(|axis| whole(place, axis)).collect::<Vec<f64>>());
            Arc::make_mut(masters).iter_mut().for_each(|m| relocate(&mut m.location));
            Arc::make_mut(instances).iter_mut().for_each(|style| relocate(&mut style.location));
        } else {
            *font.axes.edit() = axes;
        }
    }

    let mut removed_masters = BTreeSet::new();
    let sel = of(List::Masters);
    if !sel.is_empty() {
        for c in &sel {
            if let Place::Record { a: Some(i), b: None, field: None, .. } = c.place {
                removed_masters.insert(a.masters.get(i).ok_or_else(|| stale(c))?.id.clone());
            }
        }
        glyphcraft_io_ufo::designspace::release_masters(&mut font, &removed_masters);
        let added = |m: &Master| {
            let mut m = m.clone();
            m.id = diff.masters.a_id(&m.id);
            m
        };
        let (masters, _) = records(&font.masters, &b.masters, &pairs(List::Masters), &sel, added, |set, item, from, field| {
            keep_values_of_master(b, set, item, from, field)
        })?;
        font.masters = Arc::new(masters);
    }

    // The entry of `a` that each instance was.
    let mut styles = None;
    let sel = of(List::Instances);
    if !sel.is_empty() {
        let (mut instances, from) = records(&font.instances, &b.instances, &pairs(List::Instances), &sel, Clone::clone, keep_place_of_style)?;
        for (style, from) in instances.iter_mut().zip(&from) {
            style.style_id = from.and_then(|i| font.instances.get(i)).map(|was| was.style_id).unwrap_or_default();
        }
        font.instances = Arc::new(instances);
        styles = Some(from);
    }

    for c in chosen {
        if let Place::Info(name) = c.place {
            set_info(&mut font, b, name).map_err(|()| stale(c))?;
        }
    }
    // A master can have come without the definitions of its values, and definitions can have gone without their values.
    for other in [a, b] {
        font.forget_since::<MetricId>(other);
        font.forget_since::<StemId>(other);
        font.forget_since::<NumberId>(other);
    }
    let sel = of(List::Properties);
    if !sel.is_empty() {
        let list = records(&font.info.properties.0, &b.info.properties.0, &pairs(List::Properties), &sel, Clone::clone, keep_none)?.0;
        Arc::make_mut(&mut font.info).properties.0 = list;
    }
    let sel = of(List::Params);
    if !sel.is_empty() {
        let list = records(&font.info.params.0, &b.info.params.0, &pairs(List::Params), &sel, Clone::clone, keep_none)?.0;
        Arc::make_mut(&mut font.info).params.0 = list;
    }

    // The masters, the parameters and the lists are the result's by now, and the glyphs still those of `a`.
    let mut references = JoinedReferences::default();
    let lists = ReferenceLists::of(&font);
    references.point(&mut font, &ReferenceLists::of(a), &lists)?;
    references.point(&mut file, &ReferenceLists::of(b), &lists)?;
    if everything {
        let places: HashMap<usize, usize> = pairs(List::Glyphs).into_iter().filter_map(|(a, b)| Some((a?, b?))).collect();
        take_unlisted(&mut font, a, |i, layer| {
            let j = *places.get(&i)?;
            let same = |other: &Layer| {
                let alike = layer.is_master_layer() == other.is_master_layer() && (layer.is_master_layer() || layer.id == other.id);
                alike && layer.master == diff.masters.a_id(&other.master)
            };
            let stored = b.glyphs.as_arcs().get(j)?;
            let l = stored.layers.iter().position(same)?;
            Some((stored.layers.get(l)?, file.glyphs.as_arcs().get(j)?.layers.get(l)?))
        })?;
    }
    glyphs(&mut font, &file, diff, chosen)?;
    let missing = references.finish(&mut font, &mut file)?;
    kerning(&mut font, b, diff, chosen)?;
    let kept = kept_names(a, b, diff, chosen);
    follow_renames(&mut font, a, b, diff, &renamed(a, b, chosen), true);
    follow_renames(&mut font, a, b, diff, &kept, false);

    let sel = of(List::Prefixes);
    if !sel.is_empty() {
        let items = records(&font.features.prefixes, &b.features.prefixes, &pairs(List::Prefixes), &sel, Clone::clone, keep_none)?.0;
        Arc::make_mut(&mut font.features).prefixes = items;
    }
    let sel = of(List::Classes);
    if !sel.is_empty() {
        let items = records(&font.features.classes, &b.features.classes, &pairs(List::Classes), &sel, Clone::clone, keep_none)?.0;
        Arc::make_mut(&mut font.features).classes = items;
    }
    let sel = of(List::Features);
    if !sel.is_empty() {
        let items = records(&font.features.features, &b.features.features, &pairs(List::Features), &sel, Clone::clone, keep_none)?.0;
        Arc::make_mut(&mut font.features).features = items;
    }
    let sel = of(List::Groups);
    if !sel.is_empty() {
        font.groups = Arc::new(records(&font.groups, &b.groups, &pairs(List::Groups), &sel, Clone::clone, keep_none)?.0);
    }

    if !removed_masters.is_empty() {
        drop_masters(&mut font, &removed_masters);
    }
    let mut warnings = missing;
    warnings.extend(crate::links::join_held(&mut font, [a, b], &renamed(a, b, chosen)));
    warnings.extend(settle_places(a, &mut font));
    let mut links = StyleLinks::of(a);
    if let Some(from) = styles {
        links = links.in_order(&from, &font);
    }
    warnings.extend(links.follow_merge(&mut font, b, chosen.len() == diff.changes.len()));
    let masters = b.masters.iter().map(|m| (diff.masters.a_id(&m.id), m.id.clone())).collect();
    let names = kept.iter().map(|r| (r.to.as_str(), r.from.as_str())).collect();
    let version = Version { font: b, masters, names };
    keep_all_own_values(command, &mut font, a, &Along::Version(&version))?;
    Ok((font, warnings, file))
}

/// `item` with its field `field` taken from `from` (left out when `from` has none, which is the
/// field's default). The way through JSON gives everything that goes by the numbers of definitions the numbers 1, 2, 3 … and takes the
/// ids of guides away: `keep` gives it (first) what the item (second) and `from` (third) have of that.
fn set_field<T: Clone + Serialize + DeserializeOwned>(item: &T, from: &T, field: &str, keep: impl Fn(&mut T, &T, &T, &str)) -> Result<T> {
    let mut v = to_json(item)?;
    let w = to_json(from)?;
    if let (Value::Object(m), Value::Object(n)) = (&mut v, &w) {
        match n.get(field) {
            Some(x) => {
                m.insert(field.to_string(), x.clone());
            }
            None => {
                m.remove(field);
            }
        }
    }
    let mut set: T = serde_json::from_value(v).map_err(|e| EngineError::Interaction(format!("cannot set `{field}`: {e}")))?;
    keep(&mut set, item, from, field);
    Ok(set)
}

/// `keep` of [`set_field`] for a record that has nothing by the numbers of definitions and nothing with an id.
fn keep_none<T>(_: &mut T, _: &T, _: &T, _: &str) {}

fn keep_place_of_style(set: &mut Instance, item: &Instance, from: &Instance, field: &str) {
    set.location = if field == "location" { from } else { item }.location.clone();
}

/// `other` is the font `from` is a master of.
fn keep_values_of_master(other: &Font, set: &mut Master, item: &Master, from: &Master, field: &str) {
    let of = |name: &str| if field == name { from } else { item };
    set.location = of("location").location.clone();
    set.metric_values =
        if field == "metricValues" { item.metric_values.with_those_of(&from.metric_values, &other.metrics) } else { item.metric_values.clone() };
    set.stem_values = if field == "stem_values" { item.stem_values.with_those_of(&from.stem_values, &other.stems) } else { item.stem_values.clone() };
    set.number_values =
        if field == "number_values" { item.number_values.with_those_of(&from.number_values, &other.numbers) } else { item.number_values.clone() };
    // With their ids: those of `from` have none.
    set.guides = of("guides").guides.clone();
}

/// The list `base` with the chosen record changes applied, and for each resulting item its index
/// in `base` (`None` for an item added from `other`). An axis or a style that comes from `other`, whole or with one field,
/// does not have the number of the one in `base`: the caller gives it that.
fn records<T: Clone + Serialize + DeserializeOwned>(
    base: &[T],
    other: &[T],
    pairs: &[(Option<usize>, Option<usize>)],
    chosen: &[&Change],
    added: impl Fn(&T) -> T,
    keep: impl Fn(&mut T, &T, &T, &str),
) -> Result<(Vec<T>, Vec<Option<usize>>)> {
    let mut items: Vec<Option<T>> = base.iter().cloned().map(Some).collect();
    let mut extra: Vec<(T, usize)> = Vec::new();
    let mut reorder = false;
    for c in chosen {
        let other_item = |j: usize| other.get(j).ok_or_else(|| stale(c));
        match &c.place {
            Place::Order(_) => reorder = true,
            Place::Record { a, b, field, .. } => match (*a, *b, field) {
                (Some(i), None, None) => *items.get_mut(i).ok_or_else(|| stale(c))? = None,
                (None, Some(j), None) => extra.push((added(other_item(j)?), j)),
                (Some(i), Some(j), None) => *items.get_mut(i).ok_or_else(|| stale(c))? = Some(other_item(j)?.clone()),
                (Some(i), Some(j), Some(f)) => {
                    let slot = items.get_mut(i).ok_or_else(|| stale(c))?;
                    let current = slot.as_ref().ok_or_else(|| stale(c))?;
                    *slot = Some(set_field(current, other_item(j)?, f, &keep)?);
                }
                _ => return Err(stale(c)),
            },
            _ => {}
        }
    }
    let b_of: HashMap<usize, usize> = pairs.iter().filter_map(|&(a, b)| Some((a?, b?))).collect();
    let mut out: Vec<(T, Option<usize>, Option<usize>)> =
        items.into_iter().enumerate().filter_map(|(i, t)| t.map(|t| (t, Some(i), b_of.get(&i).copied()))).collect();
    out.extend(extra.into_iter().map(|(t, j)| (t, None, Some(j))));
    if reorder {
        // Stable: items B does not have keep their order, after B's.
        out.sort_by_key(|(_, _, b)| b.unwrap_or(usize::MAX));
    }
    Ok(out.into_iter().map(|(t, a, _)| (t, a)).unzip())
}

fn set_info(font: &mut Font, b: &Font, name: &str) -> std::result::Result<(), ()> {
    match name {
        "familyName" => font.family_name = b.family_name.clone(),
        "unitsPerEm" => font.units_per_em = b.units_per_em,
        "versionMajor" => font.version_major = b.version_major,
        "versionMinor" => font.version_minor = b.version_minor,
        "metrics" => font.metrics = b.metrics.clone(),
        "stems" => font.stems = b.stems.clone(),
        "numbers" => font.numbers = b.numbers.clone(),
        "displayStrings" => font.display_strings = b.display_strings.clone(),
        "note" => font.note = b.note.clone(),
        "files" => font.files = b.files.clone(),
        "extra" => font.extra = b.extra.clone(),
        "settings" => Arc::make_mut(&mut font.info).settings = b.info.settings.clone(),
        "date" => Arc::make_mut(&mut font.info).date = b.info.date.clone(),
        "userData" => Arc::make_mut(&mut font.info).user_data = b.info.user_data.clone(),
        _ => return Err(()),
    }
    Ok(())
}

/// `template`'s shapes with its paths (and images, raw shapes) taken from `paths` and its
/// components from `components`, in `template`'s interleaving; extra shapes go at the end. When all of them are those of `theirs`,
/// the layer they are taken from, they stand in its order: what is taken along names them by their place there.
fn recombine(template: &[Shape], paths: Vec<Shape>, components: Vec<Shape>, theirs: &[Shape]) -> Vec<Shape> {
    let (their_paths, their_components) = split(theirs);
    let template = if paths == their_paths && components == their_components { theirs } else { template };
    let mut p = paths.into_iter();
    let mut c = components.into_iter();
    let mut out: Vec<Shape> = template.iter().filter_map(|s| if matches!(s, Shape::Component(_)) { c.next() } else { p.next() }).collect();
    out.extend(p);
    out.extend(c);
    out
}

/// The glyphs of `a` that the `chosen` changes give the name of their counterpart in `b`.
pub(super) fn renamed(a: &Font, b: &Font, chosen: &[&Change]) -> Vec<Renamed> {
    let name = |font: &Font, i: usize| font.glyphs.as_arcs().get(i).map(|g| g.name.clone());
    chosen
        .iter()
        .filter_map(|c| match &c.place {
            Place::GlyphField { a: i, b: j, field } if *field == "name" => Some(Renamed { from: name(a, *i)?, to: name(b, *j)? }),
            _ => None,
        })
        .collect()
}

/// `b` as the file from which the `chosen` changes come into `a`, with what they take whose numbers name nodes.
pub(super) fn source<'f>(a: &Font, b: &'f Font, diff: &Diff, chosen: &[&Change]) -> Source<'f> {
    let renamed: HashMap<String, String> = renamed(a, b, chosen).into_iter().map(|one| (one.from, one.to)).collect();
    let mut source = Source {
        file: b,
        base: None,
        masters: b.masters.iter().map(|m| (diff.masters.a_id(&m.id), m.id.clone())).collect(),
        glyphs: HashSet::new(),
        lines: HashSet::new(),
    };
    for c in chosen {
        match &c.place {
            Place::GlyphField { a: i, field: "info", .. } => {
                let name = a.glyphs.as_arcs().get(*i).map(|glyph| glyph.name.clone());
                source.glyphs.extend(name.map(|name| renamed.get(&name).cloned().unwrap_or(name)));
            }
            Place::Record { list: List::Masters, a: Some(i), b: Some(_), field } if field.as_deref().is_none_or(|field| field == "user_data") => {
                source.lines.extend(a.masters.get(*i).map(|master| master.id.clone()));
            }
            Place::Record { list: List::Masters, a: None, b: Some(j), field: None } => {
                source.lines.extend(b.masters.get(*j).map(|master| diff.masters.a_id(&master.id)));
            }
            _ => {}
        }
    }
    source
}

fn split(shapes: &[Shape]) -> (Vec<Shape>, Vec<Shape>) {
    let (components, paths): (Vec<Shape>, Vec<Shape>) = shapes.iter().cloned().partition(|s| matches!(s, Shape::Component(_)));
    (paths, components)
}

fn set_glyph_field(g: &mut Glyph, from: &Glyph, field: &str, diff: &Diff) -> std::result::Result<(), ()> {
    match field {
        "name" => g.name = from.name.clone(),
        "unicodes" => g.unicodes = from.unicodes.clone(),
        "export" => g.export = from.export,
        "info" => g.info = from.info.clone(),
        "extra" => g.extra = from.extra.clone(),
        "kernGroups" => g.kern_groups = from.kern_groups.clone(),
        "otherLayers" => {
            g.layers.retain(|l| l.is_master_layer());
            let mapped = map_glyph(from, &diff.masters);
            g.layers.extend(mapped.layers.into_iter().filter(|l| !l.is_master_layer()));
        }
        _ => return Err(()),
    }
    Ok(())
}

fn slot<'a>(list: &'a mut [Option<Arc<Glyph>>], i: usize, c: &Change) -> Result<&'a mut Glyph> {
    list.get_mut(i).and_then(Option::as_mut).map(Arc::make_mut).ok_or_else(|| stale(c))
}

fn glyphs(font: &mut Font, b: &Font, diff: &Diff, chosen: &[&Change]) -> Result<()> {
    let mut list: Vec<Option<Arc<Glyph>>> = font.glyphs.as_arcs().iter().cloned().map(Some).collect();
    let mut added: Vec<(Arc<Glyph>, usize)> = Vec::new();
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let mut reorder = false;
    let mut touched = false;
    for c in chosen {
        let b_glyph = |j: usize| glyph_at(b, j).ok_or_else(|| stale(c));
        match &c.place {
            Place::Order(List::Glyphs) => reorder = true,
            Place::Record { list: List::Glyphs, a: Some(i), b: None, field: None } => {
                if let Some(g) = list.get_mut(*i).ok_or_else(|| stale(c))?.take() {
                    gone.insert(g.name.clone());
                }
            }
            Place::Record { list: List::Glyphs, a: None, b: Some(j), field: None } => {
                added.push((Arc::new(map_glyph(b_glyph(*j)?, &diff.masters)), *j));
            }
            Place::GlyphField { a: i, b: j, field } => {
                let from = b_glyph(*j)?;
                set_glyph_field(slot(&mut list, *i, c)?, from, field, diff).map_err(|()| stale(c))?;
            }
            Place::Layer { a: i, b: j, master_a, master_b, field } => {
                let from = b_glyph(*j)?;
                let lb = master_b.as_deref().and_then(|id| from.layer(id));
                let g = slot(&mut list, *i, c)?;
                match (field, lb) {
                    (None, Some(lb)) => {
                        if g.layer(master_a).is_some() {
                            return Err(stale(c));
                        }
                        let mut l = lb.clone();
                        l.id = master_a.clone();
                        l.master = master_a.clone();
                        g.layers.push(l);
                    }
                    (None, None) => g.layers.retain(|l| !(l.id == *master_a && l.master == *master_a)),
                    (Some(f), Some(lb)) => {
                        let la = g.layer_mut(master_a).ok_or_else(|| stale(c))?;
                        match *f {
                            "width" => la.width = lb.width,
                            "outlines" => {
                                let (_, components) = split(&la.shapes);
                                la.shapes = recombine(&la.shapes, split(&lb.shapes).0, components, &lb.shapes);
                            }
                            "components" => {
                                let (paths, _) = split(&la.shapes);
                                la.shapes = recombine(&la.shapes, paths, split(&lb.shapes).1, &lb.shapes);
                            }
                            "anchors" => la.anchors = lb.anchors.clone(),
                            "info" => la.info = lb.info.clone(),
                            "extra" => la.extra = lb.extra.clone(),
                            _ => return Err(stale(c)),
                        }
                    }
                    (Some(_), None) => return Err(stale(c)),
                }
            }
            _ => continue,
        }
        touched = true;
    }
    if !touched {
        return Ok(());
    }
    let b_of: HashMap<usize, usize> =
        diff.pairs.get(&List::Glyphs).map(|p| p.iter().filter_map(|&(a, b)| Some((a?, b?))).collect()).unwrap_or_default();
    let mut out: Vec<(Arc<Glyph>, Option<usize>)> = list.into_iter().enumerate().filter_map(|(i, g)| g.map(|g| (g, b_of.get(&i).copied()))).collect();
    out.extend(added.into_iter().map(|(g, j)| (g, Some(j))));
    if reorder {
        out.sort_by_key(|(_, b)| b.unwrap_or(usize::MAX));
    }
    let mut names = BTreeSet::new();
    for (g, _) in &out {
        if !names.insert(g.name.as_str()) {
            return Err(EngineError::Interaction(format!(
                "the chosen changes leave two glyphs called `{}`: take the change that renames or removes the other one too",
                g.name
            )));
        }
    }
    font.glyphs = GlyphTable::from_glyphs(out.into_iter().map(|(g, _)| g).collect());
    gone.retain(|name| font.glyph(name).is_none());
    font.forget_glyphs(|name| gone.contains(name));
    Ok(())
}

fn kerning(font: &mut Font, b: &Font, diff: &Diff, chosen: &[&Change]) -> Result<()> {
    let mut writes: Vec<(Dir, KernWrite<'_>)> = Vec::new();
    for c in chosen {
        match &c.place {
            Place::KernPair { dir, master, first, second } => {
                let value = match &c.b {
                    Some(v) => Some(v.as_f64().ok_or_else(|| stale(c))?),
                    None => None,
                };
                writes.push((*dir, KernWrite { master, first, second, value }));
            }
            Place::KernContext => Arc::make_mut(&mut font.kerning).context = mapped_context(&b.kerning, &diff.masters),
            _ => {}
        }
    }
    if !writes.is_empty() {
        let kerning = Arc::make_mut(&mut font.kerning);
        for dir in Dir::ALL {
            dir.table_mut(kerning).apply(writes.iter().filter(|(d, _)| *d == dir).map(|(_, w)| *w));
        }
    }
    Ok(())
}

/// The glyphs whose rename is not among the `chosen` changes: from the name in `b` to the one they keep.
fn kept_names(a: &Font, b: &Font, diff: &Diff, chosen: &[&Change]) -> Vec<Renamed> {
    let taken: BTreeSet<usize> = chosen
        .iter()
        .filter_map(|c| match &c.place {
            Place::GlyphField { a: i, field: "name", .. } => Some(*i),
            _ => None,
        })
        .collect();
    let pairs = diff.pairs.get(&List::Glyphs).into_iter().flatten().filter_map(|&(i, j)| Some((i?, j?)));
    pairs
        .filter(|(i, _)| !taken.contains(i))
        .filter_map(|(i, j)| Some((glyph_at(a, i)?, glyph_at(b, j)?)))
        .filter(|(mine, theirs)| mine.name != theirs.name)
        .map(|(mine, theirs)| Renamed { from: theirs.name.clone(), to: mine.name.clone() })
        .collect()
}

/// Gives what has the first name of a glyph in `renames` the second: the kerning pairs, and what other glyphs use of it. A
/// change of the name and the changes of what uses it are changes of their own, and only some may have been compared or
/// chosen. The renames are from `a` to `b` when they are `taken`, else from `b` back to `a`; what the font of the second
/// name has alike under the first is left. A pair that a change gave the second name wins over one that `a` had under the
/// first.
fn follow_renames(font: &mut Font, a: &Font, b: &Font, diff: &Diff, renames: &[Renamed], taken: bool) {
    if renames.is_empty() {
        return;
    }
    let names: HashMap<&str, &str> = renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect();
    let stays = if taken { b } else { a };
    let used_there = |name: &str| stays.glyph(name).is_some_and(|g| with_renamed_references(g, &names).is_some());
    let followed: Vec<Glyph> = font.glyphs.iter().filter_map(|g| with_renamed_references(g, &names)).filter(|g| !used_there(&g.name)).collect();
    for glyph in followed {
        let name = glyph.name.clone();
        if let Ok(mut g) = font.glyph_mut(&name) {
            *g = glyph;
        }
    }
    let new_side = |side: &str| if side_group(side).is_some() { None } else { names.get(side).copied() };
    for dir in Dir::ALL {
        let here = kern_pairs(dir.table(&font.kerning), None);
        let before = kern_pairs(dir.table(&a.kerning), None);
        let file = kern_pairs(dir.table(&b.kerning), Some(&diff.masters));
        let there = if taken { &file } else { &before };
        let given = |pair: &(String, String, String)| here.get(pair).is_some_and(|value| before.get(pair) != Some(value));
        let mut writes: Vec<KernWrite<'_>> = Vec::new();
        for (pair, value) in &here {
            let (master, first, second) = pair;
            let (to_first, to_second) = (new_side(first), new_side(second));
            if to_first.is_none() && to_second.is_none() {
                continue;
            }
            let (new_first, new_second) = (to_first.unwrap_or(first), to_second.unwrap_or(second));
            let target = (master.clone(), new_first.to_string(), new_second.to_string());
            let moved = KernWrite { master, first: new_first, second: new_second, value: Some(*value) };
            if there.get(pair) == Some(value) {
                // The pair is as the file has it, so no change was listed for it, only the loss of the one under the glyph's own name.
                if !taken && file.get(pair) == Some(value) && before.contains_key(&target) && !here.contains_key(&target) {
                    writes.push(moved);
                }
                continue;
            }
            writes.push(KernWrite { master, first, second, value: None });
            if given(pair) || !given(&target) {
                writes.push(moved);
            }
        }
        if !writes.is_empty() {
            dir.table_mut(Arc::make_mut(&mut font.kerning)).apply(writes);
        }
    }
}

/// Drops the layers and kerning of masters that were removed.
fn drop_masters(font: &mut Font, removed: &BTreeSet<String>) {
    let heir = font.masters.iter().find(|m| !removed.contains(&m.id)).map(|m| m.id.clone());
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(|l| removed.contains(&l.master))) {
            continue;
        }
        if let Some(mut g) = font.glyphs.get_mut_at(i) {
            g.remove_masters(|master| removed.contains(master), heir.as_deref());
        }
    }
    let k = Arc::make_mut(&mut font.kerning);
    for t in [&mut k.ltr, &mut k.rtl, &mut k.vertical] {
        t.0.retain(|m| !removed.contains(&m.master));
    }
    for c in &mut k.context {
        c.values.retain(|(m, _)| !removed.contains(m));
    }
}
