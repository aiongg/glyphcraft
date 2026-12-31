//! Same Change in Other Glyphs (5.2.10): what was done to a component, such as an accent that sat too high, done to the same
//! component in the other glyphs that have it in the same place.
//!
//! The change is the difference between the component now and before: position, size, slant, angle, share of the scale for
//! strokes and axis values. The
//! font keeps no time at which a glyph was opened, so *before* goes back through Undo: to where the component came, or to
//! the last step that changed it in another glyph as well. A glyph that has had a part of the change through an earlier Same
//! Change gets only what was done since. `undoSteps` says it exactly.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_components::describe::{self, ComponentBox};
use glyphcraft_geom::{Affine, BezPath, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::review::Review;
use glyphcraft_model::{Component, Font, Glyph, Layer, LayerSide, Shape, ShapeId, Transform};
use serde_json::{Value, json};

use super::*;
use crate::DocState;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "component.sameChangeGlyphs",
            "List Glyphs for Same Change",
            [],
            None,
            "{glyph: name, component?: index (default the layer's only component), master?: id | name | index (default the first master), undoSteps?: integer (what was done to the component in that many last undo steps; default: since it came into the glyph, or since it was last changed in another glyph as well; a glyph that has had a part of the change through an earlier component.sameChange gets only what was done since)} the other glyphs that have the component of the glyph in the same place, for component.sameChange → {component: base glyph, changed: bool, glyphs: [{glyph, component: index, reviewed: bool, problem: string | null (why it can't be changed)}]}",
            has_doc,
            list
        ),
        cmd!(
            "component.sameChange",
            "Same Change in Other Glyphs",
            [],
            None,
            "{glyph: name, component?, master?, undoSteps?: as for component.sameChangeGlyphs, glyphs?: [names] (default: every glyph that component.sameChangeGlyphs lists and that isn't marked Reviewed), allMasters?: bool (default false), members?: [{glyph, component: index}] (exactly these components, wherever they stand, in place of `glyphs`; needs `undoSteps`)} does to the same component of other glyphs what was done to the component of the glyph: it moves it by the same distance, sizes it by the same factor, and turns, slants and sets its axis values by the same difference. With allMasters, each other master gets the change made there, else that of the given master, which the glyph itself then gets there too. The changed glyphs are marked To Review; one undo step takes all back. Refused when the component was not changed → {component: base glyph, glyphs: [names changed], skipped: [{glyph, master, problem}]}",
            has_doc,
            same_change
        ),
    ]
}

/// How far the middle of a component may be from where it was in the first glyph, as a part of the width and the height of
/// the glyph: an accent over a narrow letter and over a wide one are in the same place, a stroke at the left and one in the
/// middle are not.
const NEAR: f64 = 0.2;

const LABEL: &str = "Same Change in Other Glyphs";
/// Why a glyph is left out that has had all of the change.
const HAS_IT: &str = "has this change already";

/// The component that was changed, and the font before.
#[derive(Clone)]
struct Source {
    glyph: String,
    master: String,
    /// The glyph it shows.
    base: String,
    /// Its place among the shapes, now and in `before`.
    at: usize,
    was_at: usize,
    before: Arc<Font>,
    /// `before` was asked for, and holds for every glyph.
    exact: bool,
}

impl Source {
    /// The change as `glyph` lacks it in `master`: since the last Same Change that reached it there.
    fn since(&self, doc: &DocState, glyph: &str, master: &str) -> Source {
        let now = doc.font.glyph(&self.glyph).and_then(|own| component_at(own.layer(&self.master)?, self.at));
        let mut after = &doc.font;
        for step in doc.history.undo.iter().rev().take_while(|_| !self.exact) {
            if Arc::ptr_eq(after, &self.before) {
                break;
            }
            if &*step.label == LABEL
                && parts_in(&step.font, glyph, master, &self.base)
                    .zip(parts_in(after, glyph, master, &self.base))
                    .is_some_and(|(then, now)| differ(&then, &now))
            {
                let was = now.and_then(|component| earlier(after, &self.glyph, &self.master, component));
                // After the step and not before it: it can have changed the component of this glyph in other masters too.
                return was.map_or_else(|| self.clone(), |(was_at, _)| Source { was_at, before: Arc::clone(after), ..self.clone() });
            }
            after = &step.font;
        }
        self.clone()
    }
}

/// Another glyph with the component in the same place.
struct Other {
    glyph: String,
    at: usize,
    reviewed: bool,
    /// The change as this glyph lacks it.
    since: Source,
}

/// The component the parameters name.
fn source(s: &Session, p: &Params) -> Result<Source> {
    let doc = s.doc()?;
    let font = &doc.font;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let master = match p.get("master") {
        Some(given) => master_id(p, font, given)?,
        None => font.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("the font has no masters"))?,
    };
    let layer = glyph.layer(&master).ok_or_else(|| p.bad(format!("`{name}` has no layer in this master")))?;
    let at = component_instance::component_index(p, layer)?;
    let component = component_at(layer, at).ok_or_else(|| p.bad("the component does not exist"))?;
    let steps = p.opt_int("undoSteps", 1, i64::from(u32::MAX))?;
    let (was_at, before) = match steps {
        Some(steps) => {
            let undo = &doc.history.undo;
            let entry = usize::try_from(steps).ok().and_then(|n| undo.len().checked_sub(n)).and_then(|i| undo.get(i));
            let entry = entry.ok_or_else(|| p.bad(format!("`undoSteps`: only {} steps can be undone", undo.len())))?;
            let was = earlier(&entry.font, name, &master, component);
            let (was_at, _) = was.ok_or_else(|| p.bad("the component was not in the glyph then: give fewer `undoSteps`"))?;
            (was_at, Arc::clone(&entry.font))
        }
        None => since_it_came(doc, name, &master, at, component),
    };
    Ok(Source { glyph: name.to_owned(), master, base: component.glyph.clone(), at, was_at, before, exact: steps.is_some() })
}

fn master_id(p: &Params, font: &Font, given: &Value) -> Result<String> {
    let found = match given {
        Value::String(text) => font.masters.iter().find(|m| m.id == *text).or_else(|| font.masters.iter().find(|m| m.name == *text)),
        _ => given.as_u64().and_then(|i| usize::try_from(i).ok()).and_then(|i| font.masters.get(i)),
    };
    found.map(|m| m.id.clone()).ok_or_else(|| p.bad(format!("`master`: the font has no master {given}")))
}

/// The same component in an earlier font: its place among the shapes and how it stood.
fn earlier(font: &Font, glyph: &str, master: &str, component: &Component) -> Option<(usize, Component)> {
    if component.id == ShapeId::default() {
        return None;
    }
    let layer = font.glyph(glyph)?.layer(master)?;
    let at = layer.shapes.iter().position(|shape| matches!(shape, Shape::Component(own) if own.id == component.id))?;
    component_at(layer, at).filter(|own| own.glyph == component.glyph).map(|own| (at, own.clone()))
}

/// Back through Undo to where the component came, or to the last step that changed it in another glyph as well.
fn since_it_came(doc: &DocState, glyph: &str, master: &str, at: usize, component: &Component) -> (usize, Arc<Font>) {
    let mut oldest = (at, component.clone());
    let mut before = &doc.font;
    for step in doc.history.undo.iter().rev() {
        let Some(older) = earlier(&step.font, glyph, master, component) else { break };
        if !stands_alike(&older.1, &oldest.1) && changed_elsewhere(&step.font, before, glyph, &component.glyph) {
            break;
        }
        (oldest, before) = (older, &step.font);
    }
    (oldest.0, Arc::clone(before))
}

fn component_at(layer: &Layer, at: usize) -> Option<&Component> {
    match layer.shapes.get(at) {
        Some(Shape::Component(component)) => Some(component),
        _ => None,
    }
}

/// Whether two components have the same position, size, angle, slant, share for strokes and axis values.
fn stands_alike(one: &Component, other: &Component) -> bool {
    one.transform == other.transform
        && one.info.smart_values == other.info.smart_values
        && one.location() == other.location()
        && one.stated_scale_strokes() == other.stated_scale_strokes()
}

/// The components of a layer that show `base`.
fn of_base<'l>(layer: &'l Layer, base: &str) -> Vec<&'l Component> {
    let components = layer.shapes.iter().filter_map(|shape| if let Shape::Component(component) = shape { Some(component) } else { None });
    components.filter(|component| component.glyph == base).collect()
}

fn parts_in<'f>(font: &'f Font, glyph: &str, master: &str, base: &str) -> Option<Vec<&'f Component>> {
    Some(of_base(font.glyph(glyph)?.layer(master)?, base))
}

/// Whether one of the same components stands another way.
fn differ(then: &[&Component], now: &[&Component]) -> bool {
    now.len() == then.len() && now.iter().zip(then).any(|(now, then)| !stands_alike(now, then))
}

/// Whether `base` stands another way after a step in a glyph that is not `own`.
fn changed_elsewhere(before: &Font, after: &Font, own: &str, base: &str) -> bool {
    after.glyphs.iter().filter(|glyph| glyph.name != own).any(|now| {
        let Some(then) = before.glyph(&now.name).filter(|then| !Arc::ptr_eq(then, now)) else { return false };
        now.layers.iter().any(|layer| {
            let Some(old) = then.layers.iter().find(|old| old.id == layer.id) else { return false };
            differ(&of_base(old, base), &of_base(layer, base))
        })
    })
}

/// The other glyphs that have the component where that of `source` was before.
fn others(doc: &DocState, source: &Source) -> Result<Vec<Other>> {
    let font = &doc.font;
    let Some(place) = place_of_source(source) else { return Ok(Vec::new()) };
    let Some(base) = font.glyph(&source.base).and_then(|base| font.outline_of(base, &source.master).ok()) else { return Ok(Vec::new()) };
    let mut found = Vec::new();
    for glyph in font.glyphs.iter().filter(|glyph| glyph.name != source.glyph) {
        crate::work::check()?;
        if glyph.layer(&source.master).is_none_or(|layer| of_base(layer, &source.base).is_empty()) {
            continue;
        }
        let since = source.since(doc, &glyph.name, &source.master);
        let place = if Arc::ptr_eq(&since.before, &source.before) { Some(place) } else { place_of_source(&since) };
        if let Some(at) = place.and_then(|place| in_same_place(font, glyph, &source.master, &source.base, &base, place)) {
            found.push(Other { glyph: glyph.name.to_string(), at, reviewed: glyph.info.review() == Some(Review::Reviewed), since });
        }
    }
    Ok(found)
}

/// The components given by name, with the change as it was made to `source`.
fn members(p: &Params, font: &Font, source: &Source, given: &Value) -> Result<Vec<Other>> {
    if !source.exact {
        return Err(p.bad("`members` needs `undoSteps`"));
    }
    let rows = given.as_array().ok_or_else(|| p.bad("`members` is a list of {glyph, component}"))?;
    let mut found = Vec::new();
    for row in rows.iter().take(font.glyphs.len()) {
        let name = row["glyph"].as_str().ok_or_else(|| p.bad("`members`: a row lacks `glyph`"))?;
        let at = row["component"].as_u64().and_then(|at| usize::try_from(at).ok());
        let glyph = font.glyph(name).filter(|_| name != source.glyph);
        let component = glyph.and_then(|glyph| component_at(glyph.layer(&source.master)?, at?));
        let (Some(glyph), Some(at), Some(component)) = (glyph, at, component) else { continue };
        if component.glyph == source.base {
            found.push(Other { glyph: name.to_owned(), at, reviewed: glyph.info.review() == Some(Review::Reviewed), since: source.clone() });
        }
    }
    Ok(found)
}

/// The glyphs that have the component of `glyph` where it stands now, each with its place among the shapes: those one link
/// changes together.
pub fn linked_to(font: &Font, glyph: &str, master: &str, at: usize) -> Vec<(String, usize)> {
    let part = || {
        let own = font.glyph(glyph)?;
        let layer = own.layer(master)?;
        let component = component_at(layer, at)?;
        let base = font.outline_of(font.glyph(&component.glyph)?, master).ok()?;
        let part = component.affine() * base.clone();
        let place = middle_in(part.bounding_box(), font.layer_outline_of(own, layer).ok()?.bounding_box());
        Some((component.glyph.clone(), base, place))
    };
    let Some((base, outline, place)) = part() else { return Vec::new() };
    let others = font.glyphs.iter().filter(|other| other.name != glyph);
    others.filter_map(|other| Some((other.name.to_string(), in_same_place(font, other, master, &base, &outline, place)?))).collect()
}

/// What was done to the component `at` of `glyph` since `before`, to show on other components before it is made: nothing is
/// written to the font.
pub struct Shown(Change);

impl Shown {
    pub fn of(before: &Arc<Font>, now: &Font, data: &GlyphData, glyph: &str, master: &str, at: usize) -> Option<Shown> {
        let component = component_at(now.glyph(glyph)?.layer(master)?, at)?;
        let (was_at, _) = earlier(before, glyph, master, component)?;
        let source = Source {
            glyph: glyph.to_owned(),
            master: master.to_owned(),
            base: component.glyph.clone(),
            at,
            was_at,
            before: Arc::clone(before),
            exact: true,
        };
        Change::in_master(&source, now, data, master).map(Shown)
    }

    /// `component` with the change. Slant and angle are close; the size, the place and the values of axes are exact.
    pub fn on(&self, component: &Component) -> Component {
        let change = &self.0;
        let mut out = component.clone();
        let [a, b, c, d, x, y] = out.affine().as_coeffs();
        let (wide, high) = (change.scale_x.unwrap_or(1.0), change.scale_y.unwrap_or(1.0));
        let turned = Affine::rotate(change.rotation.to_radians())
            * Affine::new([a, b, c, d, 0.0, 0.0])
            * Affine::new([1.0, 0.0, change.slant.to_radians().tan(), 1.0, 0.0, 0.0])
            * Affine::scale_non_uniform(wide, high);
        let [a, b, c, d, ..] = turned.as_coeffs();
        out.transform = Transform::Matrix([a, b, c, d, x + change.x, y + change.y]);
        for (name, by) in &change.properties {
            if let Some(value) = out.info.smart_values.iter_mut().find(|value| value.property == *name) {
                value.value += by;
            }
        }
        if let Some(percent) = change.scale_strokes {
            out.state_scale_strokes(percent);
        }
        if !change.axes.is_empty() {
            let mut location = out.location().unwrap_or_default();
            for (axis, was, is) in &change.axes {
                match is {
                    Some(is) => {
                        let to = was.and_then(|was| location.get(axis).map(|own| own + is - was)).unwrap_or(*is);
                        location.insert(axis.clone(), to);
                    }
                    None => {
                        location.remove(axis);
                    }
                }
            }
            out.set_location(&location);
        }
        out
    }
}

fn in_same_place(font: &Font, glyph: &Glyph, master: &str, base_name: &str, base: &BezPath, place: (f64, f64)) -> Option<usize> {
    let layer = glyph.layer(master)?;
    let mut parts = layer
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(at, shape)| match shape {
            Shape::Component(component) if component.glyph == base_name => Some((at, component.affine() * base.clone())),
            _ => None,
        })
        .peekable();
    parts.peek()?;
    let whole = font.layer_outline_of(glyph, layer).ok()?.bounding_box();
    let far = |path: &BezPath| {
        let (x, y) = middle_in(path.bounding_box(), whole);
        (x - place.0).abs().max((y - place.1).abs())
    };
    let nearest = parts.map(|(at, path)| (far(&path), at)).min_by(|one, other| one.0.total_cmp(&other.0));
    nearest.filter(|(far, _)| *far <= NEAR).map(|(_, at)| at)
}

/// Where the component was in its glyph before the change.
fn place_of_source(source: &Source) -> Option<(f64, f64)> {
    let font = &source.before;
    let glyph = font.glyph(&source.glyph)?;
    let layer = glyph.layer(&source.master)?;
    let base = font.outline_of(font.glyph(&source.base)?, &source.master).ok()?;
    let part = component_at(layer, source.was_at)?.affine() * base;
    Some(middle_in(part.bounding_box(), font.layer_outline_of(glyph, layer).ok()?.bounding_box()))
}

/// The middle of `part` from the left and from the bottom of `whole`, as parts of its width and height.
fn middle_in(part: Rect, whole: Rect) -> (f64, f64) {
    let share = |middle: f64, from: f64, size: f64| if size > 0.0 { (middle - from) / size } else { 0.5 };
    (share(part.center().x, whole.x0, whole.width()), share(part.center().y, whole.y0, whole.height()))
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.sameChangeGlyphs", v)?;
    let source = source(s, &p)?;
    let data = s.glyph_data()?;
    let doc = s.doc()?;
    let font = &doc.font;
    let change = Change::in_master(&source, font, &data, &source.master);
    let mut glyphs = Vec::new();
    for other in others(doc, &source)? {
        let problem = match Change::in_master(&other.since, font, &data, &source.master) {
            Some(change) => change.commands_for(font, &data, &other.glyph, &source.master, other.at).err(),
            None => change.is_some().then(|| HAS_IT.to_owned()),
        };
        glyphs.push(json!({ "glyph": other.glyph, "component": other.at, "reviewed": other.reviewed, "problem": problem }));
    }
    Ok(json!({ "component": source.base, "changed": change.is_some(), "glyphs": glyphs }))
}

fn same_change(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.sameChange", v)?;
    let all_masters = p.bool_or("allMasters", false)?;
    let source = source(s, &p)?;
    let data = s.glyph_data()?;
    let font = Arc::clone(&s.doc()?.font);
    let wanted = p.opt_glyphs("glyphs", &font)?;
    if Change::in_master(&source, &font, &data, &source.master).is_none() {
        return Err(p.bad(format!("`{}` was not changed in `{}`", source.base, source.glyph)));
    }
    let doc = s.doc()?;
    let found = match p.get("members") {
        Some(given) => members(&p, &font, &source, given)?,
        None => others(doc, &source)?,
    };
    let mut skipped = Vec::new();
    let mut skip = |glyph: &str, master: &str, problem: String| skipped.push(json!({ "glyph": glyph, "master": master, "problem": problem }));
    let chosen: Vec<&Other> = match &wanted {
        Some(names) => {
            for name in names.iter().filter(|name| !found.iter().any(|other| other.glyph == **name)) {
                skip(name, &source.master, format!("has no {} in the same place", source.base));
            }
            found.iter().filter(|other| names.contains(&other.glyph)).collect()
        }
        None => found.iter().filter(|other| !other.reviewed || p.get("members").is_some()).collect(),
    };
    let mut jobs: Vec<(String, String, usize, Change)> = Vec::new();
    for other in &chosen {
        match Change::in_master(&other.since, &font, &data, &source.master) {
            Some(change) => jobs.push((other.glyph.clone(), source.master.clone(), other.at, change)),
            None => skip(&other.glyph, &source.master, HAS_IT.to_owned()),
        }
    }
    if all_masters && !chosen.is_empty() {
        for master in font.masters.iter().filter(|master| master.id != source.master) {
            let first = (source.glyph.as_str(), source.at);
            for (glyph, at) in chosen.iter().map(|other| (other.glyph.as_str(), other.at)).chain([first]) {
                let since = source.since(doc, glyph, &master.id);
                let own = Change::in_master(&since, &font, &data, &master.id);
                if own.is_some() && glyph == source.glyph {
                    continue;
                }
                let Some(change) = own.or_else(|| Change::in_master(&since, &font, &data, &source.master)) else {
                    skip(glyph, &master.id, HAS_IT.to_owned());
                    continue;
                };
                match font.glyph(glyph).and_then(|glyph| alike(glyph.layer(&master.id)?, &source.base, at)) {
                    Some(at) => jobs.push((glyph.to_owned(), master.id.clone(), at, change)),
                    None => skip(glyph, &master.id, format!("has no {} there", source.base)),
                }
            }
        }
    }
    let mut commands = Vec::new();
    let mut changed = BTreeSet::new();
    for (glyph, master, at, change) in jobs {
        match change.commands_for(&font, &data, &glyph, &master, at) {
            Ok(own) => {
                if glyph != source.glyph {
                    changed.insert(glyph.clone());
                }
                commands.push((glyph, own));
            }
            Err(problem) => skip(&glyph, &master, problem),
        }
    }
    if !changed.is_empty() {
        s.one_step(LABEL, |s| {
            for (glyph, own) in &commands {
                for (command, params) in own {
                    s.execute(command, params).map_err(|e| p.bad(format!("`{glyph}`: {e}")))?;
                }
            }
            s.execute("glyph.setReview", &json!({ "glyphs": changed, "review": "toReview" }))
        })?;
    }
    Ok(json!({ "component": source.base, "glyphs": changed, "skipped": skipped }))
}

/// Less than this is no change: a number that was only calculated anew.
const LEAST: f64 = 1e-6;

/// The difference between a component before and now. Another one is moved by the same distance and made larger by the same
/// factor; it doesn't become a copy of the first.
#[derive(Clone, Debug, Default)]
struct Change {
    x: f64,
    y: f64,
    /// Factors; `None` when the size stayed.
    scale_x: Option<f64>,
    scale_y: Option<f64>,
    slant: f64,
    rotation: f64,
    /// The share of its scale the strokes take now; `None` when it stayed. Others get the same share, not a difference.
    scale_strokes: Option<f64>,
    /// The properties of a smart glyph: by how much each changed.
    properties: Vec<(String, f64)>,
    /// The axes of the font the component is drawn at: the value before and now.
    axes: Vec<(String, Option<f64>, Option<f64>)>,
}

/// What the change is about: the numbers of one component.
struct Numbers {
    fields: ComponentBox,
    properties: Vec<describe::SmartRow>,
    axes: BTreeMap<String, f64>,
    /// The share for strokes that is stored, and the one that counts.
    stated: Option<f64>,
    share: f64,
}

impl Numbers {
    fn of(font: &Font, data: &GlyphData, glyph: &str, layer: &Layer, at: usize) -> Option<Numbers> {
        let component = component_at(layer, at)?;
        Some(Numbers {
            fields: describe::component_box(font, Some(data), glyph, layer, &[at])?,
            properties: describe::smart_model(font, glyph, layer, LayerSide::Foreground, &[at]).map(|model| model.rows).unwrap_or_default(),
            axes: component.location().unwrap_or_default(),
            stated: component.stated_scale_strokes(),
            share: super::component::shown_share(font, component),
        })
    }
}

impl Change {
    /// What was done to the component in `master`; `None` when nothing was.
    fn in_master(source: &Source, now: &Font, data: &GlyphData, master: &str) -> Option<Change> {
        let numbers = |font: &Font, at: usize| {
            let layer = font.glyph(&source.glyph)?.layer(master)?;
            Numbers::of(font, data, &source.glyph, layer, alike(layer, &source.base, at)?)
        };
        let (was, is) = (numbers(&source.before, source.was_at)?, numbers(now, source.at)?);
        let moved = |free: bool, was: Option<f64>, is: Option<f64>| {
            // The engine moves an aligned component by itself.
            was.zip(is).map(|(was, is)| is - was).filter(|by| free && by.abs() > LEAST).unwrap_or(0.0)
        };
        let factor = |was: Option<f64>, is: Option<f64>| {
            let (was, is) = was.zip(is)?;
            ((is - was).abs() > LEAST && was.abs() > LEAST).then(|| is / was)
        };
        let axes: BTreeSet<&String> = was.axes.keys().chain(is.axes.keys()).collect();
        let axes = axes.into_iter().map(|axis| (axis.clone(), was.axes.get(axis).copied(), is.axes.get(axis).copied()));
        let property = |row: &describe::SmartRow| {
            let old = was.properties.iter().find(|old| old.name == row.name)?.value?;
            let by = row.value? - old;
            (by.abs() > LEAST).then(|| (row.name.clone(), by))
        };
        let (old, new) = (&was.fields, &is.fields);
        let change = Change {
            x: moved(new.x_free, old.x, new.x),
            y: moved(new.y_free, old.y, new.y),
            scale_x: factor(old.scale_x, new.scale_x),
            scale_y: factor(old.scale_y, new.scale_y),
            slant: moved(true, old.slant, new.slant),
            rotation: moved(true, old.rotation, new.rotation),
            scale_strokes: (was.stated != is.stated).then_some(is.share),
            properties: is.properties.iter().filter_map(property).collect(),
            axes: axes.filter(|(_, was, is)| was != is).collect(),
        };
        (!change.is_nothing()).then_some(change)
    }

    fn is_nothing(&self) -> bool {
        let numbers = [self.x, self.y, self.slant, self.rotation];
        numbers.iter().all(|number| *number == 0.0)
            && self.scale_x.or(self.scale_y).or(self.scale_strokes).is_none()
            && self.properties.is_empty()
            && self.axes.is_empty()
    }

    /// The commands that do the same to the component `at` in `layer`, or why it can't be done.
    fn commands(
        &self,
        font: &Font,
        data: &GlyphData,
        glyph: &Glyph,
        layer: &Layer,
        at: usize,
    ) -> std::result::Result<Vec<(&'static str, Value)>, String> {
        let locked = glyph.info.locked || component_at(layer, at).is_none_or(|component| component.info.locked);
        let numbers = Numbers::of(font, data, &glyph.name, layer, at).filter(|_| !locked).ok_or("locked")?;
        let now = &numbers.fields;
        let mut commands = Vec::new();
        if self.x != 0.0 && !now.x_free || self.y != 0.0 && !now.y_free {
            // The first one was taken out of its alignment to be moved.
            commands.push(("component.disableAutomaticAlignment", json!({ "glyph": glyph.name, "layer": layer.id, "components": [at] })));
        }
        let mut set = Vec::new();
        let mut put = |key: &'static str, now: Option<f64>, to: &dyn Fn(f64) -> f64| -> std::result::Result<(), String> {
            let now = now.ok_or("can’t be resized or turned")?;
            set.push((key, json!(rounded(to(now)))));
            Ok(())
        };
        if self.x != 0.0 {
            put("x", now.x, &|x| x + self.x)?;
        }
        if self.y != 0.0 {
            put("y", now.y, &|y| y + self.y)?;
        }
        if let Some(factor) = self.scale_x {
            put("scaleX", now.scale_x, &|scale| scale * factor)?;
        }
        if let Some(factor) = self.scale_y {
            put("scaleY", now.scale_y, &|scale| scale * factor)?;
        }
        if self.slant != 0.0 {
            put("slant", now.slant, &|slant| slant + self.slant)?;
        }
        if self.rotation != 0.0 {
            put("rotation", now.rotation, &|angle| (angle + self.rotation) % 360.0)?;
        }
        if let Some(percent) = self.scale_strokes {
            set.push(("scaleStrokes", json!(percent)));
        }
        let at_component = |values: Vec<(&str, Value)>| {
            let mut params = json!({ "glyph": glyph.name, "layer": layer.id, "component": at });
            if let Some(params) = params.as_object_mut() {
                params.extend(values.into_iter().map(|(key, value)| (key.to_owned(), value)));
            }
            params
        };
        if !set.is_empty() {
            commands.push(("component.setTransform", at_component(set)));
        }
        for (name, by) in &self.properties {
            let Some((row, value)) = numbers.properties.iter().find(|row| row.name == *name).and_then(|row| Some((row, row.value?))) else {
                continue;
            };
            let (low, high) = (row.min.min(row.max), row.min.max(row.max));
            // One that goes beyond its range by hand stays there.
            let to = rounded((value + by).clamp(low.min(value), high.max(value)));
            commands.push(("smartComponent.setValue", at_component(vec![("property", json!(name)), ("value", json!(to))])));
        }
        if !self.axes.is_empty() {
            let mut location = numbers.axes;
            for (axis, was, is) in &self.axes {
                match is {
                    Some(is) => {
                        let by = was.map_or(0.0, |was| is - was);
                        let to = was.and_then(|_| location.get(axis)).map_or(*is, |own| own + by);
                        location.insert(axis.clone(), rounded(to));
                    }
                    None => {
                        location.remove(axis);
                    }
                }
            }
            commands.push(("component.setInstanceLocation", at_component(vec![("location", json!(location))])));
        }
        Ok(commands)
    }

    /// [`Change::commands`] for a glyph by name.
    fn commands_for(
        &self,
        font: &Font,
        data: &GlyphData,
        glyph: &str,
        master: &str,
        at: usize,
    ) -> std::result::Result<Vec<(&'static str, Value)>, String> {
        let own = font.glyph(glyph).ok_or("not in the font")?;
        let layer = own.layer(master).ok_or("not in this master")?;
        self.commands(font, data, own, layer, at)
    }
}

/// Without the last digits of a calculation.
fn rounded(number: f64) -> f64 {
    (number * 1e4).round() / 1e4
}

/// The place in another master's layer of the component that is at `at` in one: the same place, or that of the only component
/// with this base.
pub(super) fn alike(layer: &Layer, base: &str, at: usize) -> Option<usize> {
    let is = |at: &usize| component_at(layer, *at).is_some_and(|component| component.glyph == base);
    if is(&at) {
        return Some(at);
    }
    let of_base = |(at, shape): (usize, &Shape)| matches!(shape, Shape::Component(own) if own.glyph == base).then_some(at);
    let mut all = layer.shapes.iter().enumerate().filter_map(of_base);
    all.next().filter(|_| all.next().is_none())
}
