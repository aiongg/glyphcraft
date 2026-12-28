//! The problems of a font's axes, masters, virtual masters, variable font settings and instances, each with a code,
//! what it names and one sentence. Nothing here refuses: a font whose designspace cannot be built gets
//! [`UNUSABLE`]. Intermediate layers and alternate layer sets are read as [`crate::sources`] reads them, inactive
//! layers left out.
//!
//! Rows: `interpolation.describeDesignspace`, `masters.mustCoverDesignspace`, `masters.minimalSetup`.

use std::collections::HashMap;

use glyphcraft_model::alternates::has_range;
use glyphcraft_model::{Font, Glyph, Layer};

use crate::designspace::{Designspace, Location, variable_settings};
use crate::instance::instances_beyond_masters;
use crate::rules::RangeSet;
use crate::sources::{is_inactive, is_outline_layer, own_location, range_box};
use crate::{InterpError, MAX_INSTANCES, MAX_RANGE_SETS, MAX_SOURCES, params};

/// Most problems one call reports.
pub const MAX_PROBLEMS: usize = 200;

/// The designspace of the font, or of one variable font setting, cannot be built.
pub const UNUSABLE: &str = "designspace-unusable";
/// Two masters at one location.
pub const SHARED_LOCATION: &str = "masters-share-location";
/// A virtual master where a master is.
pub const VIRTUAL_SHARES_LOCATION: &str = "virtual-master-shares-location";
/// A Virtual Master parameter names an axis the font does not have.
pub const VIRTUAL_UNKNOWN_AXIS: &str = "virtual-master-unknown-axis";
/// Every master and virtual master sits at one value of an axis.
pub const AXIS_WITHOUT_RANGE: &str = "axis-without-range";
/// An axis mapping that neither rises nor falls.
pub const MAPPING_IGNORED: &str = "axis-mapping-ignored";
/// An axis mapping whose internal values fall as the external ones rise.
pub const MAPPING_FALLS: &str = "axis-mapping-falls";
/// Masters differ from the origin on an axis, but none on that axis alone ([`Designspace::origin_gap`]).
pub const ORIGIN_NOT_MINIMAL: &str = "origin-not-minimal";
/// An axis goes on past its last master, where the drawing goes back ([`Designspace::past_masters`]).
pub const AXIS_PAST_MASTERS: &str = "axis-past-masters";
/// Every variable font setting disables a master.
pub const MASTER_NOT_EXPORTED: &str = "master-not-exported";
/// Disable Masters names a master the font does not have.
pub const UNKNOWN_DISABLED_MASTER: &str = "unknown-disabled-master";
/// An exported instance beyond the masters.
pub const INSTANCE_EXTRAPOLATED: &str = "instance-extrapolated";

/// An intermediate layer beyond the range of an axis.
pub const INTERMEDIATE_OUTSIDE: &str = "intermediate-outside-axes";
/// An intermediate layer where another source of its glyph is.
pub const INTERMEDIATE_SHARES_LOCATION: &str = "intermediate-shares-location";
/// An alternate layer set without a layer under a master.
pub const ALTERNATE_SET_INCOMPLETE: &str = "alternate-set-incomplete";
/// Two exported instances of one family with the same name and location.
pub const DUPLICATE_INSTANCE: &str = "duplicate-instance";

/// Every code.
pub const CODES: [&str; 16] = [
    UNUSABLE,
    SHARED_LOCATION,
    VIRTUAL_SHARES_LOCATION,
    VIRTUAL_UNKNOWN_AXIS,
    AXIS_WITHOUT_RANGE,
    MAPPING_IGNORED,
    MAPPING_FALLS,
    ORIGIN_NOT_MINIMAL,
    AXIS_PAST_MASTERS,
    MASTER_NOT_EXPORTED,
    UNKNOWN_DISABLED_MASTER,
    INSTANCE_EXTRAPOLATED,
    INTERMEDIATE_OUTSIDE,
    INTERMEDIATE_SHARES_LOCATION,
    ALTERNATE_SET_INCOMPLETE,
    DUPLICATE_INSTANCE,
];

/// How close two coordinates are to count as one, relative to their size.
const SAME: f64 = 1e-9;

/// One problem.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Problem {
    /// One of [`CODES`].
    pub code: &'static str,
    /// One sentence.
    pub message: String,
    /// The masters concerned, as indices into `Font::masters`.
    pub masters: Vec<usize>,
    /// The instances or variable font settings concerned, as indices into `Font::instances`.
    pub instances: Vec<usize>,
    /// The axis concerned, as an index into `Font::axes`.
    pub axis: Option<usize>,
    /// The glyph concerned.
    pub glyph: Option<String>,
    /// Ids of that glyph's layers concerned.
    pub layers: Vec<String>,
}

impl Problem {
    fn new(code: &'static str, message: String) -> Self {
        Problem { code, message, ..Problem::default() }
    }

    fn masters(self, masters: Vec<usize>) -> Self {
        Problem { masters, ..self }
    }

    fn instances(self, instances: Vec<usize>) -> Self {
        Problem { instances, ..self }
    }

    fn axis(self, axis: usize) -> Self {
        Problem { axis: Some(axis), ..self }
    }

    fn layers(self, glyph: &str, layers: Vec<String>) -> Self {
        Problem { glyph: Some(glyph.to_string()), layers, ..self }
    }
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME * (1.0 + a.abs().max(b.abs()))
}

fn same_place(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(*a, *b))
}

/// The problems of `font`, at most [`MAX_PROBLEMS`]: masters and axes first, then the variable font settings, then the
/// instances, then the glyphs' layers.
pub fn problems(font: &Font) -> Vec<Problem> {
    let mut out = shared_locations(font);
    let mut built = None;
    match Designspace::new(font) {
        Ok(ds) => {
            axes_without_range(&ds, &mut out);
            let mut falling: Vec<(usize, String)> = ds.axes().iter().filter_map(|a| Some((a.font_axis, a.falling_map_warning()?))).collect();
            // Axes of one name can warn in the same words: each warning takes one axis, in the order of both.
            out.extend(ds.warnings().iter().map(|w| match falling.iter().position(|(_, warning)| warning == w) {
                Some(at) => Problem::new(MAPPING_FALLS, sentence(w)).axis(falling.remove(at).0),
                None => Problem::new(MAPPING_IGNORED, sentence(w)),
            }));
            virtual_masters(font, &ds, &mut out);
            origins(font, &mut out);
            settings(font, &mut out);
            built = Some(ds);
        }
        Err(e) => out.push(Problem::new(UNUSABLE, format!("The axes and masters cannot interpolate: {}.", reason(&e)))),
    }
    extrapolated(font, &mut out);
    duplicate_instances(font, &mut out);
    if let Some(ds) = &built {
        glyph_layers(font, ds, &mut out);
    }
    out.truncate(MAX_PROBLEMS);
    out
}

/// Whether each sub-space of the discrete axes can be built as a variable font, and what its origin cannot show.
fn origins(font: &Font, out: &mut Vec<Problem>) {
    for at in crate::regions::sub_space_locations(font).unwrap_or_default() {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        match Designspace::for_discrete(font, &at) {
            Err(e) => out.push(Problem::new(UNUSABLE, format!("A variable font cannot be built: {}.", reason(&e)))),
            Ok(ds) => {
                if let Some(gap) = ds.origin_gap() {
                    let origin = ds.origin().map(|m| m.index).into_iter().collect();
                    out.push(Problem::new(ORIGIN_NOT_MINIMAL, format!("In a variable font {gap}.")).masters(origin));
                }
                out.extend(ds.past_masters(font).iter().map(|(axis, w)| Problem::new(AXIS_PAST_MASTERS, sentence(w)).axis(*axis)));
            }
        }
    }
}

/// An error as the part of a sentence after a colon.
fn reason(e: &InterpError) -> String {
    match e {
        InterpError::BadMasterSetup(why) => why.clone(),
        other => other.to_string(),
    }
}

/// A warning as a sentence.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| format!("{}{}.", c.to_uppercase(), chars.as_str()))
}

/// The masters that sit where an earlier one does, each with the first there.
fn shared_locations(font: &Font) -> Vec<Problem> {
    let axes = font.axes.len().max(1);
    let mut firsts: Vec<(usize, Vec<f64>)> = Vec::new();
    let mut out = Vec::new();
    for (i, m) in font.masters.iter().enumerate().take(MAX_SOURCES) {
        let place: Vec<f64> = (0..axes).map(|k| m.location.design(&font.axes, k)).collect();
        match firsts.iter().find(|(_, p)| same_place(p, &place)) {
            Some(&(first, _)) => {
                let name = font.masters.get(first).map_or("", |m| font.master_label(m));
                let message = format!("The masters {name} and {} sit at the same location.", font.master_label(m));
                out.push(Problem::new(SHARED_LOCATION, message).masters(vec![first, i]));
                if out.len() >= MAX_PROBLEMS {
                    break;
                }
            }
            None => firsts.push((i, place)),
        }
    }
    out
}

fn axes_without_range(ds: &Designspace, out: &mut Vec<Problem>) {
    for (k, a) in ds.axes().iter().enumerate() {
        let sources = ds.masters().iter().map(|m| &m.location).chain(ds.virtual_masters().iter().map(|v| &v.location));
        if sources.filter_map(|l| l.0.get(k)).any(|v| !same(*v, a.internal.default)) {
            continue;
        }
        let what = if same(a.internal.minimum, a.internal.maximum) { "has no range" } else { "moves no master" };
        let message = format!("The {} axis {what}: every master sits at {}.", a.name, number(a.internal.default));
        out.push(Problem::new(AXIS_WITHOUT_RANGE, message).axis(a.font_axis));
    }
}

/// A number in its shortest form, rounded to three decimals.
pub(crate) fn number(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    format!("{}", if r == 0.0 { 0.0 } else { r })
}

fn virtual_masters(font: &Font, ds: &Designspace, out: &mut Vec<Problem>) {
    for v in ds.virtual_masters() {
        let there = |l: &Location| same_place(&l.0, &v.location.0);
        if let Some(m) = ds.masters().iter().find(|m| there(&m.location)) {
            let message = format!("{} sits where the master {} does.", v.name, m.label);
            out.push(Problem::new(VIRTUAL_SHARES_LOCATION, message).masters(vec![m.index]));
        }
    }
    for (n, entry) in params::usable_virtual_masters(font).unwrap_or_default().0.iter().enumerate() {
        for (axis, _) in entry.coordinates.iter().filter(|(name, _)| !font.axes.iter().any(|a| a.name == *name)) {
            let message = format!("Virtual Master {} names the axis {axis}, which the font does not have.", n.saturating_add(1));
            out.push(Problem::new(VIRTUAL_UNKNOWN_AXIS, message));
        }
    }
}

/// What the variable font settings leave out, and whether each can still be built.
fn settings(font: &Font, out: &mut Vec<Problem>) {
    let all = variable_settings(font);
    let disabled: Vec<(usize, Vec<String>)> =
        all.iter().filter_map(|&i| Some((i, params::disabled_masters(font.instances.get(i)?)))).take(MAX_INSTANCES).collect();
    let maps_its_axes = |i: usize| font.instances.get(i).is_some_and(|s| s.params.get(params::AXIS_MAPPINGS).is_some());
    for (i, names) in disabled.iter().filter(|(i, names)| !names.is_empty() || maps_its_axes(*i)) {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        let setting = font.instances.get(*i).map_or("", |s| s.name.as_str());
        for name in names.iter().filter(|n| !font.masters.iter().any(|m| params::names_master(n, m))) {
            let message = format!("{setting}: Disable Masters names {name}, which is not a master.");
            out.push(Problem::new(UNKNOWN_DISABLED_MASTER, message).instances(vec![*i]));
        }
        // What a setting that keeps every master cannot show or build is said of the whole font.
        let keeps_all = names.is_empty();
        match Designspace::for_setting(font, *i) {
            Err(_) if keeps_all => {}
            Err(e) => out.push(Problem::new(UNUSABLE, format!("{setting} cannot be built: {}.", reason(&e))).instances(vec![*i])),
            Ok(ds) => {
                if let Some(gap) = ds.origin_gap().filter(|_| !keeps_all) {
                    let message = format!("{setting}: {gap}.");
                    out.push(Problem::new(ORIGIN_NOT_MINIMAL, message).instances(vec![*i]));
                }
                for (axis, w) in ds.past_masters(font) {
                    let said = sentence(&w);
                    if !out.iter().any(|p| p.code == AXIS_PAST_MASTERS && p.message == said) {
                        out.push(Problem::new(AXIS_PAST_MASTERS, format!("{setting}: {w}.")).axis(axis).instances(vec![*i]));
                    }
                }
            }
        }
    }
    if disabled.is_empty() {
        return;
    }
    for (k, m) in font.masters.iter().enumerate().take(MAX_SOURCES) {
        if disabled.iter().all(|(_, names)| names.iter().any(|n| params::names_master(n, m))) {
            let message = format!("Every variable font setting leaves the master {} out (Disable Masters).", font.master_label(m));
            out.push(Problem::new(MASTER_NOT_EXPORTED, message).masters(vec![k]).instances(disabled.iter().map(|(i, _)| *i).collect()));
        }
    }
}

/// The exported instances beyond the masters. Under Ignore out of bounds instances the export
/// leaves every such instance out ([`crate::instance::out_of_bounds`]), so none is extrapolated.
fn extrapolated(font: &Font, out: &mut Vec<Problem>) {
    if font.masters.len() < 2 || crate::params::ignores_out_of_bounds(font) {
        return;
    }
    let exported: Vec<usize> = font
        .instances
        .iter()
        .enumerate()
        .take(MAX_INSTANCES)
        .filter(|(_, i)| i.exports && (i.kind.is_some() || i.makes_static_font()))
        .map(|(i, _)| i)
        .collect();
    for (&i, beyond) in exported.iter().zip(instances_beyond_masters(font, &exported)) {
        let Some(&first) = beyond.first() else { continue };
        let names: Vec<&str> = beyond.iter().filter_map(|&k| font.axes.get(k)).map(|a| a.name.as_str()).collect();
        let name = font.instances.get(i).map_or("", |inst| inst.name.as_str());
        let message = format!("The instance {name} lies beyond the masters on {}; it is extrapolated.", names.join(", "));
        out.push(Problem::new(INSTANCE_EXTRAPOLATED, message).instances(vec![i]).axis(first));
        if out.len() >= MAX_PROBLEMS {
            return;
        }
    }
}

/// The exported instances that repeat an earlier one's family, name and location. One for the static fonts and one for
/// the variable fonts repeat nothing: no font has both.
fn duplicate_instances(font: &Font, out: &mut Vec<Problem>) {
    let axes = font.axes.len();
    let mut firsts: HashMap<(&str, &str, Vec<i64>, bool), usize> = HashMap::new();
    for (i, inst) in font.instances.iter().enumerate().take(MAX_INSTANCES) {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        let made = [(false, inst.makes_static_font()), (true, inst.is_named_in_variable_fonts())];
        if !made.iter().any(|(_, is)| *is) {
            continue;
        }
        let name = if inst.name.is_empty() { inst.properties.value("styleNames").unwrap_or("") } else { &inst.name };
        let family = inst.properties.value("familyNames").or_else(|| inst.params.get("familyName").and_then(|v| v.as_str()));
        // Millionths of a unit; a cast of a float saturates.
        let place: Vec<i64> = (0..axes).map(|k| (inst.location.design(&font.axes, k) * 1e6).round() as i64).collect();
        let family = family.unwrap_or(&font.family_name);
        let mut repeated = None;
        for (variable, _) in made.into_iter().filter(|(_, is)| *is) {
            let first = *firsts.entry((family, name, place.clone(), variable)).or_insert(i);
            repeated = repeated.or((first != i).then_some(first));
        }
        if let Some(first) = repeated {
            let message = format!("The instance {name} is exported twice at the same location.");
            out.push(Problem::new(DUPLICATE_INSTANCE, message).instances(vec![first, i]));
        }
    }
}

/// What the glyphs' intermediate and alternate layers get wrong.
fn glyph_layers(font: &Font, ds: &Designspace, out: &mut Vec<Problem>) {
    for g in font.glyphs.iter() {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        if g.layers.iter().all(|l| l.info.attrs.axis_rules.is_empty() && (l.is_master_layer() || l.info.attrs.coordinates.is_empty())) {
            continue;
        }
        intermediate_layers(font, ds, g, out);
        alternate_sets(font, ds, g, out);
    }
}

/// The range set of an alternate layer as the box it covers.
fn set_of(font: &Font, ds: &Designspace, layer: &Layer) -> Option<Vec<(u64, u64)>> {
    let ranges = RangeSet::from_rules(ds, &layer.info.attrs.axis_rules.in_order(&font.axes)).ok()?;
    Some(range_box(ds, &ranges))
}

/// A layer as a message names it.
fn layer_name(font: &Font, layer: &Layer) -> String {
    layer.info.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| crate::labels::layer_title(font, layer))
}

/// An intermediate layer with the box of its alternate set, when it is in one, and its location.
type Placed<'a> = (Option<Vec<(u64, u64)>>, Location, &'a Layer);

/// Intermediate layers outside an axis, or where a master layer of the glyph or an earlier
/// intermediate layer of the same set is. A layer whose location cannot be read is left out.
fn intermediate_layers(font: &Font, ds: &Designspace, g: &Glyph, out: &mut Vec<Problem>) {
    let masters: Vec<_> = ds.masters().iter().filter(|m| g.layer(&m.id).is_some()).collect();
    let mut placed: Vec<Placed<'_>> = Vec::new();
    for layer in g.layers.iter().filter(|l| !l.is_master_layer() && !l.info.attrs.coordinates.is_empty()).take(MAX_SOURCES) {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        let alternate = !layer.info.attrs.axis_rules.is_empty();
        if !is_outline_layer(layer) || is_inactive(layer) || (alternate && !has_range(layer)) {
            continue;
        }
        let Some(master) = ds.master(&layer.master) else { continue };
        let Ok(location) = own_location(font, ds, master, layer) else { continue };
        let beyond = ds.axes().iter().zip(&location.0).find(|(a, v)| {
            let v = **v;
            (v < a.internal.minimum && !same(v, a.internal.minimum)) || (v > a.internal.maximum && !same(v, a.internal.maximum))
        });
        if let Some((axis, v)) = beyond {
            let message = format!("The layer {} of {} sits at {} on {}, outside the axis.", layer_name(font, layer), g.name, number(*v), axis.name);
            out.push(Problem::new(INTERMEDIATE_OUTSIDE, message).axis(axis.font_axis).layers(&g.name, vec![layer.id.clone()]));
        }
        let set = if alternate { set_of(font, ds, layer) } else { None };
        if alternate && set.is_none() {
            continue;
        }
        let master_there = masters.iter().find(|m| same_place(&m.location.0, &location.0));
        let earlier = placed.iter().find(|(s, l, _)| *s == set && same_place(&l.0, &location.0));
        let other = master_there.map(|m| (m.label.clone(), m.id.as_str())).or_else(|| earlier.map(|(_, _, l)| (layer_name(font, l), l.id.as_str())));
        if let Some((name, id)) = other {
            let message = format!("The layer {} of {} sits where {name} does.", layer_name(font, layer), g.name);
            out.push(Problem::new(INTERMEDIATE_SHARES_LOCATION, message).layers(&g.name, vec![id.to_string(), layer.id.clone()]));
        }
        placed.push((set, location, layer));
    }
}

/// One alternate set of a glyph: its box, the masters with a layer of it at their location, and
/// its layers.
struct Set<'a> {
    covers: Vec<(u64, u64)>,
    masters: Vec<&'a str>,
    layers: Vec<String>,
}

/// The alternate sets that lack a layer under a master the glyph draws. Masters at other values of
/// a discrete axis than every layer of the set have no part in it.
fn alternate_sets(font: &Font, ds: &Designspace, g: &Glyph, out: &mut Vec<Problem>) {
    let mut sets: Vec<Set<'_>> = Vec::new();
    for layer in g.layers.iter().filter(|l| has_range(l) && (l.is_master_layer() || is_outline_layer(l))) {
        if is_inactive(layer) || ds.master(&layer.master).is_none() {
            continue;
        }
        let Some(covers) = set_of(font, ds, layer) else { continue };
        let at = match sets.iter().position(|s| s.covers == covers) {
            Some(at) => at,
            None if sets.len() < MAX_RANGE_SETS => {
                sets.push(Set { covers, masters: Vec::new(), layers: Vec::new() });
                sets.len().saturating_sub(1)
            }
            None => continue,
        };
        if let Some(set) = sets.get_mut(at) {
            set.layers.push(layer.id.clone());
            if layer.info.attrs.coordinates.is_empty() {
                set.masters.push(&layer.master);
            }
        }
    }
    for set in sets {
        if out.len() >= MAX_PROBLEMS {
            return;
        }
        let drawn: Vec<&Location> = ds.masters().iter().filter(|m| set.masters.contains(&m.id.as_str())).map(|m| &m.location).collect();
        let takes_part = |at: &Location| drawn.is_empty() || drawn.iter().any(|d| crate::regions::same_sub_space(font, &d.0, &at.0));
        let missing: Vec<_> =
            ds.masters().iter().filter(|m| g.layer(&m.id).is_some() && !set.masters.contains(&m.id.as_str()) && takes_part(&m.location)).collect();
        if missing.is_empty() {
            continue;
        }
        let names: Vec<&str> = missing.iter().map(|m| m.label.as_str()).collect();
        let message = format!("An alternate layer set of {} has no layer under {}, which draws its normal shape there.", g.name, names.join(", "));
        let indices = missing.iter().map(|m| m.index).collect();
        out.push(Problem::new(ALTERNATE_SET_INCOMPLETE, message).masters(indices).layers(&g.name, set.layers));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{AxisRule, GlyphTable, Instance, PerAxis};

    use super::*;
    use crate::designspace::tests::font;

    fn codes(font: &Font) -> Vec<&'static str> {
        problems(font).iter().map(|p| p.code).collect()
    }

    /// A duplicated master is named with its original until it moves; the axis nothing moves on, the master away from
    /// the origin on both axes, the master every setting leaves out and the instance beyond the masters are named too.
    #[test]
    fn each_problem_is_named_and_goes_when_it_is_mended() {
        let mut f = font(&[("Weight", "wght"), ("Width", "wdth")], &[("Thin", &[100.0, 100.0]), ("Black", &[900.0, 100.0])]);
        f.instances = Arc::new(Vec::new());
        assert_eq!(codes(&f), [AXIS_WITHOUT_RANGE], "{:?}", problems(&f));
        assert_eq!(problems(&f)[0].axis, Some(1));

        let masters = Arc::make_mut(&mut f.masters);
        let mut copy = masters[1].clone();
        copy.name = "Black Copy".into();
        copy.id = "copy".into();
        masters.push(copy);
        let found = problems(&f);
        assert_eq!(found[0].code, SHARED_LOCATION);
        assert!(found[0].message.contains("Black and Black Copy") && found[0].masters == [1, 2], "{found:?}");

        Arc::make_mut(&mut f.masters)[2].location = PerAxis::as_read(vec![900.0, 60.0]);
        assert_eq!(codes(&f), [ORIGIN_NOT_MINIMAL], "no master differs from the origin on Width alone");
        Arc::make_mut(&mut f.masters)[2].location = PerAxis::as_read(vec![100.0, 60.0]);
        assert_eq!(codes(&f), [] as [&str; 0]);

        f.instances = Arc::new(vec![
            Instance { name: "Ultra".into(), location: PerAxis::as_read(vec![1000.0, 100.0]), exports: true, ..Instance::default() },
            Instance { name: "VF".into(), kind: Some("variable".into()), exports: true, ..Instance::default() },
        ]);
        let setting = &mut Arc::make_mut(&mut f.instances)[1];
        setting.params = params::set_disabled_masters(&setting.params, &["Black Copy".into(), "Gone".into()]);
        let found = problems(&f);
        assert_eq!(codes(&f), [UNKNOWN_DISABLED_MASTER, MASTER_NOT_EXPORTED, INSTANCE_EXTRAPOLATED], "{found:?}");
        assert_eq!((found[1].masters.as_slice(), found[2].instances.as_slice()), ([2].as_slice(), [0].as_slice()));
        assert!(found.iter().all(|p| CODES.contains(&p.code) && p.message.ends_with('.')), "{found:?}");

        // The master's id stands for its name.
        let setting = &mut Arc::make_mut(&mut f.instances)[1];
        setting.params = params::set_disabled_masters(&setting.params, &["copy".into(), "Gone".into()]);
        let found = problems(&f);
        assert_eq!(codes(&f), [UNKNOWN_DISABLED_MASTER, MASTER_NOT_EXPORTED, INSTANCE_EXTRAPOLATED], "{found:?}");
        assert!(found[0].message.contains("Gone") && !found[0].message.contains("copy"), "{found:?}");

        Arc::make_mut(&mut f.info).params.set(params::IGNORE_OUT_OF_BOUNDS, glyphcraft_model::plist::Value::Bool(true));
        assert_eq!(codes(&f), [UNKNOWN_DISABLED_MASTER, MASTER_NOT_EXPORTED], "the export leaves Ultra out, so nothing is extrapolated");
    }

    /// A mapping that falls is told apart from one that is ignored, and names its axis.
    #[test]
    fn a_falling_mapping_is_a_problem_of_its_axis() {
        let mut f = font(&[("Width", "wdth"), ("Weight", "wght")], &[("Light", &[80.0, 100.0]), ("Bold", &[80.0, 50.0]), ("Wide", &[120.0, 100.0])]);
        f.instances = Arc::new(Vec::new());
        let map = |f: &mut Font, points: &[(f64, f64)]| {
            let set = params::set_axis_mappings(&f.info.params, "wght", points).unwrap();
            Arc::make_mut(&mut f.info).params = set;
        };
        map(&mut f, &[(300.0, 100.0), (700.0, 50.0)]);
        let found = problems(&f);
        assert_eq!(found.iter().map(|p| (p.code, p.axis)).collect::<Vec<_>>(), [(MAPPING_FALLS, Some(1))], "{found:?}");
        assert!(CODES.contains(&MAPPING_FALLS) && found[0].message.starts_with("The mapping of axis Weight falls"), "{found:?}");
        map(&mut f, &[(300.0, 50.0), (700.0, 100.0)]);
        assert_eq!(codes(&f), [] as [&str; 0]);
    }

    #[test]
    fn falling_mappings_in_the_same_words_are_each_a_problem_of_their_own_axis() {
        let mut f =
            font(&[("Weight", "wdth"), ("Weight", "wght")], &[("Light", &[100.0, 100.0]), ("Bold", &[100.0, 50.0]), ("Wide", &[50.0, 100.0])]);
        f.instances = Arc::new(Vec::new());
        for tag in ["wdth", "wght"] {
            let set = params::set_axis_mappings(&f.info.params, tag, &[(300.0, 100.0), (700.0, 50.0)]).unwrap();
            Arc::make_mut(&mut f.info).params = set;
        }
        let found = problems(&f);
        assert_eq!(found.iter().map(|p| (p.code, p.axis)).collect::<Vec<_>>(), [(MAPPING_FALLS, Some(0)), (MAPPING_FALLS, Some(1))], "{found:?}");
    }

    /// An axis that goes on past its last master is named once for the font, and for a setting whose own mapping does it.
    #[test]
    fn an_axis_past_its_masters_is_a_problem_of_its_axis() {
        let mut f = font(&[("Width", "wdth"), ("Weight", "wght")], &[("Regular", &[80.0, 50.0]), ("Bold", &[80.0, 100.0]), ("Wide", &[120.0, 50.0])]);
        let map = |params: &glyphcraft_model::Params, points: &[(f64, f64)]| params::set_axis_mappings(params, "wght", points).unwrap();
        let past = [(400.0, 50.0), (700.0, 100.0), (900.0, 120.0)];
        f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), exports: true, ..Instance::default() }]);
        Arc::make_mut(&mut f.info).params = map(&f.info.params, &past);
        let found = problems(&f);
        assert_eq!(found.iter().map(|p| (p.code, p.axis)).collect::<Vec<_>>(), [(AXIS_PAST_MASTERS, Some(1))], "{found:?}");
        assert!(CODES.contains(&AXIS_PAST_MASTERS) && found[0].message.starts_with("The last master on the Weight axis stands at 700"), "{found:?}");

        Arc::make_mut(&mut f.info).params = map(&f.info.params, &past[..2]);
        assert_eq!(codes(&f), [] as [&str; 0]);
        let setting = &mut Arc::make_mut(&mut f.instances)[0];
        setting.params = map(&setting.params, &past);
        let found = problems(&f);
        assert_eq!(found.iter().map(|p| (p.code, p.axis)).collect::<Vec<_>>(), [(AXIS_PAST_MASTERS, Some(1))], "{found:?}");
        assert!(found[0].message.starts_with("VF: the last master") && found[0].instances == [0], "{found:?}");
    }

    /// Each layer and instance problem appears with what it names and goes when it is mended.
    #[test]
    fn layer_and_instance_problems_appear_and_go() {
        let mut f = font(&[("Weight", "wght")], &[("Thin", &[100.0]), ("Black", &[900.0])]);
        let instance =
            |name: &str, at: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![at]), exports: true, ..Instance::default() };
        f.instances = Arc::new(vec![instance("Regular", 400.0), instance("Regular", 500.0), instance("Bold", 400.0)]);
        let brace = |id: &str, at: f64| {
            let mut l = Layer::new("m0", 500.0);
            l.id = id.into();
            l.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]);
            l
        };
        let alternate = |master: &str, id: &str| {
            let mut l = Layer::new(master, 500.0);
            l.id = id.into();
            l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
            l
        };
        let mut g = Glyph::new("a");
        g.layers = vec![Layer::new("m0", 500.0), Layer::new("m1", 500.0), brace("mid", 500.0), alternate("m0", "alt0"), alternate("m1", "alt1")];
        g.layers[0].id = "m0".into();
        g.layers[1].id = "m1".into();
        let set = |f: &mut Font, g: &Glyph| f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(g.clone())]);
        set(&mut f, &g);
        assert_eq!(codes(&f), [] as [&str; 0], "{:?}", problems(&f));

        g.layers[2] = brace("mid", 950.0);
        set(&mut f, &g);
        let found = problems(&f);
        assert_eq!(codes(&f), [INTERMEDIATE_OUTSIDE]);
        assert_eq!((found[0].glyph.as_deref(), found[0].layers.as_slice(), found[0].axis), (Some("a"), ["mid".to_string()].as_slice(), Some(0)));

        g.layers[2] = brace("mid", 900.0);
        set(&mut f, &g);
        assert_eq!(codes(&f), [INTERMEDIATE_SHARES_LOCATION]);
        assert_eq!(problems(&f)[0].layers, ["m1", "mid"]);
        g.layers[2] = brace("mid", 500.0);
        g.layers.push(brace("twin", 500.0));
        set(&mut f, &g);
        assert_eq!(problems(&f)[0].layers, ["mid", "twin"]);
        g.layers.pop();

        g.layers.remove(4);
        set(&mut f, &g);
        let found = problems(&f);
        assert_eq!(codes(&f), [ALTERNATE_SET_INCOMPLETE]);
        assert_eq!((found[0].masters.as_slice(), found[0].layers.as_slice()), ([1].as_slice(), ["alt0".to_string()].as_slice()));
        g.layers.push(alternate("m1", "alt1"));
        set(&mut f, &g);

        // The masters at another value of a discrete axis have no part in the set.
        let mut split = f.clone();
        split.axes.edit().push(glyphcraft_model::Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() });
        let ital = split.axes.last().unwrap().id;
        for m in Arc::make_mut(&mut split.masters) {
            m.location.set(ital, 0.0);
        }
        let mut italic = split.masters[0].clone();
        (italic.id, italic.name, italic.location) = ("it".into(), "Italic".into(), PerAxis::as_read(vec![100.0, 1.0]));
        Arc::make_mut(&mut split.masters).push(italic);
        let mut with_italic = g.clone();
        with_italic.layers.push(Layer::new("it", 500.0));
        with_italic.layers[5].id = "it".into();
        set(&mut split, &with_italic);
        assert!(!codes(&split).contains(&ALTERNATE_SET_INCOMPLETE), "{:?}", problems(&split));

        Arc::make_mut(&mut f.instances)[1].location = PerAxis::as_read(vec![400.0]);
        let found = problems(&f);
        assert_eq!(codes(&f), [DUPLICATE_INSTANCE]);
        assert_eq!(found[0].instances, [0, 1]);
        Arc::make_mut(&mut f.instances)[1].exports = false;
        assert_eq!(codes(&f), [] as [&str; 0]);
    }

    /// A designspace that cannot be built is one problem, beside what can still be told.
    #[test]
    fn an_unusable_designspace_is_a_problem() {
        let f = font(&[("Weight", "wght"), ("Other", "wght")], &[("Thin", &[100.0, 0.0]), ("Thin Copy", &[100.0, 0.0])]);
        assert!(codes(&f).starts_with(&[SHARED_LOCATION, UNUSABLE]), "{:?}", problems(&f));
    }
}
