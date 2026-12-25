//! The weights of a font as the row at the bottom shows them.
//!
//! A weight is a place on the font's weight axis (or on its first axis when it has no weight). On the other axes the
//! whole row stands at one place, [`Beside`]: where the font starts from, until the strip leads elsewhere. The row has the
//! font's instances there and the masters that are drawn there. Where there are fewer than two, it also has the weights of
//! the place the font starts from, calculated. While one looks at a place between them, that is a weight too, called by its
//! number ([`Row::passing`]).

use std::collections::BTreeMap;

use glyphcraft_engine::interp::instance::style_weights;
use glyphcraft_engine::interp::{Designspace, InterpOptions, Location};
use glyphcraft_model::{Font, Instance, axes};

use crate::places::kit::panel::Number;
use crate::places::kit::text::number;

pub use super::stand::APART;
use super::stand::Stand;

/// Most weights the row shows.
const MAX_WEIGHTS: usize = 40;
/// An axis shorter than this has places between two whole numbers.
const SHORT: f64 = 40.0;

/// Where the row stands on the axes it does not run along: design values by the tag of the axis. An axis that is not
/// named is where the font starts from. The axis the row runs along is named while a weight between the others is held.
pub type Beside = BTreeMap<String, f64>;

/// A place that a row has in any case ([`of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// A design value for each axis of the font, inside those of its masters. The row stands there on the axes it does not run
    /// along too: a font with two axes of one tag has places that no [`Beside`] can name.
    pub place: Vec<f64>,
    /// The master one stands at. Of several at one spot the row shows this one. In a font without axes it is the place.
    pub master: Option<String>,
}

/// The masters `style`, a style at `location`, blends, with their parts: those of its export. Empty where the masters give
/// none. `location` has a design value for each axis.
pub fn blend_of(space: &Designspace, style: Option<&Instance>, location: &[f64]) -> Vec<(String, f64)> {
    style_weights(space, style, &Location(location.to_vec()), &InterpOptions::default()).unwrap_or_default()
}

/// [`blend_of`] for the style of `font` that stands at `location`, the first of several; without one, what the place itself
/// blends.
pub fn blend_at(font: &Font, space: &Designspace, location: &[f64]) -> Vec<(String, f64)> {
    let here =
        |style: &Instance| (0..font.axes.len()).all(|i| (style.location.design(&font.axes, i) - axes::design_value(location, i)).abs() < APART);
    blend_of(space, font.instances.iter().find(|i| i.kind.is_none() && here(i)), location)
}

/// The place of a row along the axis `along` that goes through `location`.
pub fn beside(font: &Font, along: Option<usize>, location: &[f64]) -> Beside {
    let Some(origin) = axes::origin(font).or(font.masters.first()) else { return Beside::default() };
    let others = font.axes.iter().enumerate().filter(|(i, _)| Some(*i) != along);
    let at = others.map(|(i, axis)| (axis, axes::design_value(location, i), origin.location.design(&font.axes, i)));
    // Where the font starts from is not named, so that the row stays there when that place moves.
    at.filter(|(_, v, home)| v.is_finite() && (v - home).abs() >= APART).map(|(axis, v, _)| (axis.tag.clone(), v)).collect()
}

/// An axis with the places on it one can go to: one beside that of the row, which the drawings of the font go along
/// ([`Row::scales`]), or that of the row itself ([`run`]).
#[derive(Clone)]
pub struct Scale {
    /// Its place among the font's axes.
    pub axis: usize,
    pub tag: String,
    pub name: String,
    /// Where the row stands on it, and where the font starts from, in design units like all values here.
    pub at: f64,
    pub home: f64,
    /// Where something is drawn, lowest first, two places at least; on the axis of the row its weights.
    pub stops: Vec<f64>,
    map: axes::Mapping,
}

impl Scale {
    pub fn ends(&self) -> (f64, f64) {
        (self.stops.first().copied().unwrap_or_default(), self.stops.last().copied().unwrap_or_default())
    }

    /// The number a user of the font sees for the place `v`.
    pub fn shown(&self, v: f64) -> f64 {
        self.map.to_user(v)
    }

    /// The place of the number `shown` that a user sees, inside the ends; where the row stands when there is none.
    pub fn placed(&self, shown: f64) -> f64 {
        let (low, high) = self.ends();
        let v = self.map.to_design(shown);
        if v.is_finite() { v.clamp(low, high) } else { self.at }
    }

    /// `v` inside the ends, at a whole number of those a user sees.
    pub fn round(&self, v: f64) -> f64 {
        let (low, high) = self.ends();
        let whole = self.map.to_design(self.map.to_user(v).round());
        (if whole.is_finite() { whole } else { v }).clamp(low, high)
    }

    /// The field for its number, which a drag of `along` points leads from one end to the other.
    pub fn field<'a>(&self, name: &'a str, along: f64) -> Number<'a> {
        let (low, high) = self.ends();
        let (low, high) = (self.shown(low), self.shown(high));
        let far = (high - low).abs();
        // Whole numbers where the axis has many.
        let decimals = usize::from(far < SHORT);
        let unit = match self.tag.as_str() {
            "opsz" => "pt",
            "slnt" => "\u{b0}",
            _ => "",
        };
        let step = (far / along).clamp(0.05, 10.0);
        Number::new(name, Some(self.shown(self.at))).unit(unit).range(low.min(high)..=low.max(high)).step(step).decimals(decimals)
    }

    /// Whether the row stands away from where the font starts from.
    pub fn away(&self) -> bool {
        (self.at - self.home).abs() >= APART
    }

    /// The next stop up or down from where the row stands.
    pub fn stop(&self, up: bool) -> Option<f64> {
        if up { self.stops.iter().find(|v| **v > self.at + APART).copied() } else { self.stops.iter().rfind(|v| **v < self.at - APART).copied() }
    }
}

/// The row of a font.
#[derive(Default)]
pub struct Row {
    /// Lightest first.
    pub weights: Vec<Weight>,
    /// What the row calls each of them: `Bold` for `Narrow Bold` while the row stands at the narrow ones.
    pub names: Vec<String>,
    /// The place in `weights` of the one the font starts from, or of the one as heavy.
    pub start: usize,
    /// The axis the row runs along.
    pub along: Option<usize>,
    /// The place in `weights` of one that is there only while it is held: no style and no drawing is there.
    pub passing: Option<usize>,
    /// The other axes, as far as there are drawings along them.
    pub scales: Vec<Scale>,
}

/// One weight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weight {
    pub name: String,
    /// Design coordinates, one per axis of the font.
    pub location: Vec<f64>,
    /// The master drawn at this weight; `None` for a weight that is made from its neighbours.
    pub drawn: Option<String>,
    /// Where it lies along the axis, 0 to 1.
    pub along: f32,
    /// The masters it blends out of, with their parts. A drawn weight is its master alone.
    pub blend: Vec<(String, f64)>,
}

impl Weight {
    /// Its place on the axes.
    pub fn stand(&self) -> Stand {
        Stand::new(self.location.clone(), self.drawn.clone())
    }

    /// The masters an edit at this weight goes to: those with a part in it.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.blend.iter().filter(|(_, part)| part.abs() > 1e-4).map(|(id, _)| id.as_str())
    }

    /// A number at this weight: what `of` gives for each master, by its part.
    pub fn blended(&self, of: impl Fn(&str) -> f64) -> f64 {
        self.blend.iter().map(|(master, part)| of(master) * part).sum()
    }

    /// The names of the drawings a change at this weight goes to, where it is none of them itself; none at a drawn weight.
    pub fn between<'f>(&self, font: &'f Font) -> Vec<&'f str> {
        if self.drawn.is_some() {
            return Vec::new();
        }
        self.sources().filter_map(|id| font.master(id).ok().map(|m| m.name.as_str())).collect()
    }

    /// Where this weight stands in another state of the row: by its drawing, else its place on the axes, else its name.
    pub fn again(&self, row: &[Weight]) -> Option<usize> {
        let drawn = || self.drawn.as_ref().and_then(|id| row.iter().position(|w| w.drawn.as_ref() == Some(id)));
        let there = |w: &Weight| {
            let pairs = || w.location.iter().zip(&self.location);
            !w.location.is_empty() && w.location.len() == self.location.len() && pairs().all(|(a, b)| (a - b).abs() < APART)
        };
        drawn().or_else(|| row.iter().position(there)).or_else(|| row.iter().position(|w| w.name == self.name))
    }

    /// The weight of a row at another place that is as heavy as this one, or nearest to it.
    pub fn across(&self, row: &[Weight], along: Option<usize>) -> Option<usize> {
        nearest_along(row, *self.location.get(along?)?, along?)
    }

    /// The master drawn here, or the one with the largest part in this weight.
    pub fn nearest(&self) -> Option<&str> {
        let most = self.blend.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        self.drawn.as_deref().or(most.map(|(id, _)| id.as_str()))
    }
}

/// The place in `row` of the weight nearest to `v` on the axis `along`.
pub fn nearest_along(row: &[Weight], v: f64, along: usize) -> Option<usize> {
    let far = |w: &Weight| w.location.get(along).map_or(f64::INFINITY, |at| (at - v).abs());
    row.iter().enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|(i, _)| i)
}

/// The axis `along` that `row` runs along, with its weights as stops but for the one in passing. It stands at the weight
/// `held`. A font without axes counts its weights: their places in the row are the numbers. `None` for an empty row.
pub fn run(font: &Font, row: &[Weight], (along, passing): (Option<usize>, Option<usize>), held: usize, start: usize) -> Option<Scale> {
    let Some(axis) = along else {
        let last = row.len().checked_sub(1)?;
        let stops = (0..row.len()).map(|i| i as f64).collect();
        let (at, home) = (held.min(last) as f64, start.min(last) as f64);
        return Some(Scale { axis: 0, tag: String::new(), name: String::new(), at, home, stops, map: axes::mapping(font, usize::MAX) });
    };
    let named = font.axes.get(axis)?;
    let of = |w: &Weight| axes::design_value(&w.location, axis);
    let stops: Vec<f64> = row.iter().enumerate().filter(|(i, _)| Some(*i) != passing).map(|(_, w)| of(w)).collect();
    let (low, high) = (stops.first().copied()?, stops.last().copied()?);
    let origin = axes::origin(font).or(font.masters.first())?;
    let home = origin.location.design(&font.axes, axis).max(low).min(high);
    let at = row.get(held).map_or(home, of);
    Some(Scale { axis, tag: named.tag.clone(), name: named.name.clone(), at, home, stops, map: axes::mapping(font, axis) })
}

/// Whether `v` on the axis `along` lies between the weights of `row` and is none of them.
pub fn between(row: &[Weight], v: f64, along: usize) -> bool {
    let at = || row.iter().filter_map(|w| w.location.get(along).copied());
    at().any(|a| a < v) && at().any(|a| a > v) && at().all(|a| (a - v).abs() >= APART)
}

/// `held` moved to `v` on `axis`: the master that is drawn there, or a weight to calculate.
pub fn moved(font: &Font, held: &Weight, axis: usize, v: f64) -> Weight {
    let mut location = held.location.clone();
    if let Some(slot) = location.get_mut(axis) {
        *slot = v;
    }
    let here = |m: &&glyphcraft_model::Master| location.iter().enumerate().all(|(i, at)| (m.location.design(&font.axes, i) - at).abs() < APART);
    let drawn = font.masters.iter().find(here).map(|m| m.id.clone());
    Weight { name: held.name.clone(), location, drawn, along: held.along, blend: held.blend.clone() }
}

/// The further axes of `font`, with the row at `beside`.
fn scales(font: &Font, along: usize, home: &[f64], beside: &Beside, held: Option<&Held>) -> Vec<Scale> {
    let mut out = Vec::new();
    for (i, axis) in font.axes.iter().enumerate().filter(|(i, _)| *i != along) {
        let mut stops: Vec<f64> = font.masters.iter().map(|m| m.location.design(&font.axes, i)).collect();
        stops.sort_by(f64::total_cmp);
        stops.dedup_by(|a, b| (*a - *b).abs() < APART);
        let (Some(low), Some(high), Some(home)) = (stops.first().copied(), stops.last().copied(), home.get(i).copied()) else { continue };
        if stops.len() > 1 {
            let at = held
                .and_then(|held| held.place.get(i))
                .or_else(|| beside.get(&axis.tag))
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(home)
                .clamp(low, high);
            out.push(Scale { axis: i, tag: axis.tag.clone(), name: axis.name.clone(), at, home, stops, map: axes::mapping(font, i) });
        }
    }
    out
}

/// The row of `font` at `beside`. A font without axes has one weight per master. `held` is in the row whatever else there is,
/// also past the most weights a row shows and where the masters do not blend: then it is made of none.
pub fn of(font: &Font, designspace: Option<&Designspace>, beside: &Beside, held: Option<&Held>) -> Row {
    let Some(origin) = axes::origin(font).or(font.masters.first()) else { return Row::default() };
    let axis = font.axes.iter().position(|a| a.tag == "wght").or((!font.axes.is_empty()).then_some(0));
    let Some(axis) = axis else {
        let one = |m: &glyphcraft_model::Master| Weight {
            name: font.master_name(m).to_string(),
            location: Vec::new(),
            drawn: Some(m.id.clone()),
            along: 0.0,
            blend: vec![(m.id.clone(), 1.0)],
        };
        let mut list: Vec<Weight> = font.masters.iter().take(MAX_WEIGHTS).map(one).collect();
        let more = held.and_then(|held| font.masters.iter().skip(MAX_WEIGHTS).find(|m| Some(&m.id) == held.master.as_ref()));
        list.extend(more.map(one));
        let start = font.masters.iter().position(|m| m.id == origin.id).unwrap_or(0).min(list.len().saturating_sub(1));
        let names = list.iter().map(|w| w.name.clone()).collect();
        return Row { weights: spread(list), names, start, along: None, passing: None, scales: Vec::new() };
    };
    let origin_at: Vec<f64> = (0..font.axes.len()).map(|i| origin.location.design(&font.axes, i)).collect();
    let scales = scales(font, axis, &origin_at, beside, held);
    // Where the row stands.
    let mut home = origin_at.clone();
    for scale in &scales {
        if let Some(v) = home.get_mut(scale.axis) {
            *v = scale.at;
        }
    }
    let near =
        |place: &[f64], location: &[f64]| place.iter().enumerate().all(|(i, h)| i == axis || (axes::design_value(location, i) - h).abs() < APART);
    let here = |location: &[f64]| near(&home, location);
    let mut list: Vec<Weight> = Vec::new();
    let mut add = |name: &str, at: f64, drawn: Option<String>| {
        if !at.is_finite() {
            return;
        }
        if let Some(there) = list.iter_mut().find(|w| w.location.get(axis).is_some_and(|v| (v - at).abs() < APART)) {
            there.drawn = there.drawn.take().or(drawn);
            return;
        }
        if list.len() < MAX_WEIGHTS {
            let mut location = home.clone();
            if let Some(v) = location.get_mut(axis) {
                *v = at;
            }
            list.push(Weight { name: name.to_string(), location, drawn, along: 0.0, blend: Vec::new() });
        }
    };
    for instance in font.instances.iter().filter(|i| i.kind.is_none() && here(&i.location.in_order(&font.axes))) {
        add(&instance.name, instance.location.design(&font.axes, axis), None);
    }
    for master in font.masters.iter().filter(|m| here(&m.location.in_order(&font.axes))) {
        add(font.master_name(master), master.location.design(&font.axes, axis), Some(master.id.clone()));
    }
    // What the weights are called where the font starts from. Along the scales a weight whose own name says as much is
    // called that, for short.
    let mut usual: Vec<(f64, &str)> = Vec::new();
    if scales.iter().any(Scale::away) {
        let instances = font.instances.iter().filter(|i| i.kind.is_none()).map(|i| (i.location.in_order(&font.axes), i.name.as_str()));
        let masters = font.masters.iter().map(|m| (m.location.in_order(&font.axes), font.master_name(m)));
        for (location, name) in instances.chain(masters).filter(|(location, _)| near(&origin_at, location)) {
            let v = axes::design_value(&location, axis);
            if usual.len() < MAX_WEIGHTS && v.is_finite() && usual.iter().all(|(at, _)| (at - v).abs() >= APART) {
                usual.push((v, name));
            }
        }
    }
    if !usual.is_empty() && list.len() < 2 {
        let away = scales.iter().filter(|s| s.away()).map(|s| format!("{} {}", s.name, number(s.shown(s.at).round())));
        let away = away.collect::<Vec<_>>().join(", ");
        for (v, name) in &usual {
            if list.len() < MAX_WEIGHTS && list.iter().all(|w| w.location.get(axis).is_none_or(|at| (at - v).abs() >= APART)) {
                let mut location = home.clone();
                if let Some(slot) = location.get_mut(axis) {
                    *slot = *v;
                }
                list.push(Weight { name: format!("{name} \u{b7} {away}"), location, drawn: None, along: 0.0, blend: Vec::new() });
            }
        }
    }
    let stands = font.axes.get(axis).filter(|_| held.is_none()).and_then(|a| beside.get(&a.tag)).copied().filter(|v| between(&list, *v, axis));
    if let Some(v) = stands {
        let mut location = home.clone();
        if let Some(slot) = location.get_mut(axis) {
            *slot = v;
        }
        let name = number(axes::mapping(font, axis).to_user(v));
        list.push(Weight { name, location, drawn: None, along: 0.0, blend: Vec::new() });
    }
    let stands = stands.or(held.and_then(|held| hold(font, &mut list, (axis, &home), held)));
    let held = held.and_then(|held| held.place.get(axis)).copied();
    let is_held = |w: &Weight| held.zip(w.location.get(axis)).is_some_and(|(held, v)| (v - held).abs() < APART);
    let at = |w: &Weight| w.location.get(axis).copied().unwrap_or_default();
    list.sort_by(|a, b| at(a).total_cmp(&at(b)));
    let (low, high) = (list.first().map_or(0.0, at), list.last().map_or(0.0, at));
    for w in &mut list {
        w.along = if high - low > APART { ((at(w) - low) / (high - low)) as f32 } else { 0.0 };
        w.blend = match (&w.drawn, designspace) {
            (Some(id), _) => vec![(id.clone(), 1.0)],
            (None, Some(space)) => blend_at(font, space, &w.location),
            (None, None) => Vec::new(),
        };
    }
    // A weight that cannot be made from the masters is not offered.
    list.retain(|w| !w.blend.is_empty() || is_held(w));
    let passing = stands.and_then(|v| list.iter().position(|w| (at(w) - v).abs() < APART));
    let start = list.iter().position(|w| w.drawn.as_deref() == Some(origin.id.as_str()));
    let far = |w: &Weight| origin_at.get(axis).map_or(0.0, |v| (at(w) - v).abs());
    let nearest = || list.iter().enumerate().filter(|(i, _)| Some(*i) != passing).min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
    let start = start.or_else(|| nearest().map(|(i, _)| i)).unwrap_or(0);
    let called = |w: &Weight| {
        let usual = usual.iter().find(|(v, name)| (at(w) - v).abs() < APART && says(&w.name, name));
        usual.map_or_else(|| w.name.clone(), |(_, name)| (*name).to_string())
    };
    let names = list.iter().map(called).collect();
    Row { weights: list, names, start, along: Some(axis), passing, scales }
}

/// Has `list`, a row along `axis` whose further axes are at `home`, stand at `held`. Returns where on the axis that is when it is
/// a place in passing: one between two others with no style and no drawing.
fn hold(font: &Font, list: &mut Vec<Weight>, (axis, home): (usize, &[f64]), held: &Held) -> Option<f64> {
    let value = held.place.get(axis).copied()?;
    let mut location = home.to_vec();
    *location.get_mut(axis)? = value;
    let there = |at: &[f64]| (0..location.len()).all(|i| (axes::design_value(at, i) - location.get(i).copied().unwrap_or_default()).abs() < APART);
    let mut masters = font.masters.iter().filter(|m| there(&m.location.in_order(&font.axes)));
    let asked = masters.clone().find(|m| Some(&m.id) == held.master.as_ref());
    if let Some(weight) = list.iter_mut().find(|w| w.location.get(axis).is_some_and(|v| (v - value).abs() < APART)) {
        if let Some(master) = asked.filter(|m| weight.drawn.as_ref() != Some(&m.id)) {
            (weight.name, weight.drawn) = (font.master_name(master).to_string(), Some(master.id.clone()));
        }
        return None;
    }
    let master = asked.or_else(|| masters.next());
    let style = || font.instances.iter().find(|i| i.kind.is_none() && there(&i.location.in_order(&font.axes))).map(|i| i.name.clone());
    let name = style().or_else(|| master.map(|m| font.master_name(m).to_string()));
    let passes = name.is_none() && between(list, value, axis);
    let name = name.unwrap_or_else(|| number(axes::mapping(font, axis).to_user(value)));
    list.push(Weight { name, location, drawn: master.map(|m| m.id.clone()), along: 0.0, blend: Vec::new() });
    passes.then_some(value)
}

/// Whether `name` has the words of `short` in it, one after the other: `Narrow Bold` says `Bold`, `Condensed` does not say
/// `Regular`.
fn says(name: &str, short: &str) -> bool {
    let (name, short): (Vec<&str>, Vec<&str>) = (name.split_whitespace().collect(), short.split_whitespace().collect());
    !short.is_empty() && name.windows(short.len()).any(|words| words == short.as_slice())
}

/// Spreads weights without an axis evenly.
fn spread(mut list: Vec<Weight>) -> Vec<Weight> {
    let last = list.len().saturating_sub(1).max(1) as f32;
    for (i, w) in list.iter_mut().enumerate() {
        w.along = i as f32 / last;
    }
    list
}
