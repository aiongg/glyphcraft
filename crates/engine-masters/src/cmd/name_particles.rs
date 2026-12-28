//! Style names from building blocks: `font.nameParticles.*`. A building block names a place on an axis
//! ([`glyphcraft_model::particles`]); the names of the styles are composed of one from each axis.
//!
//! `font.nameParticles.styles` proposes: every combination of the building blocks is a style, there already (with the name
//! it has or a new one) or new. Only `font.nameParticles.apply` changes the export list. Its styles are ordinary entries:
//! they stay as they are when a building block changes later, until it runs again.
//!
//! Static instances alone are looked at, and of those at one place the active ones, if there are any. One on an axis place without a building block has no composed name and is
//! listed apart.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_fontinfo::editor::{NAMED_WEIGHT_CLASSES, NAMED_WIDTH_CLASSES};
use glyphcraft_fontinfo::{MAX_INSTANCES, target};
use glyphcraft_model::axes::{drawn_span, mapping, origin, width_class_value};
use glyphcraft_model::particles::{
    MAX_LANGUAGES, MAX_NAME_BYTES, MAX_PARTICLES, NameParticles, PLAIN, Particle, SAME_PLACE, compose, is_language, usable_name,
};
use glyphcraft_model::{Axis, DEFAULT_LANGUAGE, Extra, Font, Instance, Localized, MAX_COORDINATE, Properties, Property, PropertyValue, StyleClass};
use serde_json::{Map, Value, json};

use super::instance_masters::classes_at;
use super::style_links::StyleLinks;
use super::*;
use crate::params::{Params, kind};

/// Most bytes the composed names of all styles take together, in every language.
const MAX_COMPOSED_BYTES: usize = 32 << 20;
/// How many building blocks an axis gets when no number is given.
const DEFAULT_COUNT: usize = 3;
/// The width class of the normal width.
const NORMAL_WIDTH: u16 = 5;
const STYLE_NAMES: &str = "styleNames";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.nameParticles.list",
            "List Name Building Blocks",
            [],
            None,
            "{} the names of places on each axis that style names are made of, by place → {axes: [{tag, name, particles: [{name, place: internal coordinate, external: number, elidable: bool (it falls away beside another word, as `Regular` does by default), names: {language: text}}]}]}; an axis without any has an empty list",
            has_doc,
            list
        ),
        cmd!(
            "font.nameParticles.set",
            "Set Name Building Blocks",
            [],
            None,
            "{axes: {tag: [{name, place: internal coordinate, elidable?: bool, names?: {language tag (`DEU`): text}}]}} replace the building blocks of the named axes; an empty list takes those of the axis away, and an axis that is not named keeps its own. No style changes until font.nameParticles.apply → {axes: as font.nameParticles.list}",
            has_doc,
            set
        ),
        cmd!(
            query "font.nameParticles.suggest",
            "Suggest Name Building Blocks",
            [],
            None,
            "{counts?: {tag: 1 to 100} (default: 3 on each axis; an axis left out of counts gets none), atMasters?: bool = false (one at each place a master has, in place of counts; where no usual name is known it is an elidable Regular)} building blocks at places spread evenly between the masters, with the usual names of the weights, widths, italics and optical sizes there; where two would get one name, the number stands behind it. Give the answer's axes to font.nameParticles.set → {axes: {tag: [{name, place, elidable?}]}}",
            has_doc,
            suggest
        ),
        cmd!(
            query "font.nameParticles.styles",
            "List Composed Styles",
            [],
            None,
            "{axes?: as in font.nameParticles.set (default: the stored building blocks; an axis not named keeps its own)} the styles the building blocks give, one for each combination in the order of the axes, and what font.nameParticles.apply would do: state new is not in the export list yet, renamed is there under the name in was, same is there as it should be. An axis without building blocks stays at the origin master's place for new styles. unnamed lists the static instances at a place without a building block, on the axes named → {styles: [{name, names: {language: text}, axes: {tag: internal coordinate}, weightClass?, widthClass?, state: \"new\"|\"renamed\"|\"same\", instance?: index, was?}], unnamed: [{instance: index, name, axes: [tag]}], warnings: [string]}",
            has_doc,
            styles
        ),
        cmd!(
            "font.nameParticles.apply",
            "Apply Composed Styles",
            [],
            None,
            "{add?: bool (default true), rename?: bool (default true), styles?: [name] (default all)} put the styles of font.nameParticles.styles into the export list as one undo step: add the new ones as active static instances with the classes of their place, and give the renamed ones their composed names, in every language the building blocks have; the made names and style links follow as in font.instance.set → {added: [{index, name}], renamed: [{index, name, was}], warnings: [string]}",
            has_doc,
            apply
        ),
    ]
}

// ---------- the building blocks ----------

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("font.nameParticles.list", v)?;
    Ok(json!({ "axes": listed(s.font()?) }))
}

fn listed(font: &Font) -> Vec<Value> {
    let all = NameParticles::of(font);
    let mut out = Vec::with_capacity(font.axes.len());
    for (i, axis) in font.axes.iter().enumerate() {
        let map = mapping(font, i);
        let one = |p: &Particle| {
            let names: Map<String, Value> = p.names.iter().map(|(language, name)| (language.clone(), json!(name))).collect();
            json!({ "name": p.name, "place": p.place, "external": map.to_user(p.place), "elidable": p.falls_away(), "names": names })
        };
        out.push(json!({ "tag": axis.tag, "name": axis.name, "particles": all.on(&axis.tag).iter().map(one).collect::<Vec<_>>() }));
    }
    out
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.nameParticles.set", v)?;
    let font = s.font()?;
    let all = given(&p, font)?.ok_or_else(|| p.bad("`axes` names the axes and their building blocks"))?;
    s.edit("Set Name Building Blocks", |font| {
        all.store(font);
        Ok(())
    })?;
    Ok(json!({ "axes": listed(s.font()?) }))
}

/// The building blocks of `font` with those of the parameter `axes` in place of the ones their axes have; `None` without it.
fn given(p: &Params, font: &Font) -> Result<Option<NameParticles>> {
    let Some(given) = p.opt_object("axes")?.filter(|axes| !axes.is_empty()) else { return Ok(None) };
    let mut all = NameParticles::of(font);
    for (tag, list) in given {
        axis_at(p, font, tag)?;
        let list = list.as_array().ok_or_else(|| p.bad(format!("`axes.{tag}` must be a list, got {}", kind(list))))?;
        if list.len() > MAX_PARTICLES {
            return Err(p.bad(format!("`axes.{tag}` holds {} building blocks; an axis has at most {MAX_PARTICLES}", list.len())));
        }
        let mut read: Vec<Particle> = Vec::with_capacity(list.len());
        for (i, item) in list.iter().enumerate() {
            let particle = particle(p, item, tag, i)?;
            if let Some(other) = read.iter().find(|other| (other.place - particle.place).abs() <= SAME_PLACE) {
                return Err(p.bad(format!("`{}` and `{}` are both at {} on the axis `{tag}`", other.name, particle.name, particle.place)));
            }
            read.push(particle);
        }
        all.set(tag, read);
    }
    Ok(Some(all))
}

fn axis_at(p: &Params, font: &Font, tag: &str) -> Result<usize> {
    font.axes.iter().position(|a| a.tag == tag).ok_or_else(|| p.bad(format!("the font has no axis `{tag}`")))
}

/// The building block `v`, number `i` of the axis `tag`. A refusal names the axis and the place.
fn particle(p: &Params, v: &Value, tag: &str, i: usize) -> Result<Particle> {
    let at = match v.get("place").and_then(Value::as_f64) {
        Some(place) => format!("axes.{tag}[{i}]` at {place} on the axis `{tag}"),
        None => format!("axes.{tag}[{i}]"),
    };
    let text = |v: Option<&Value>, key: &str| -> Result<String> {
        let text = v.and_then(Value::as_str).ok_or_else(|| p.bad(format!("`{at}`: `{key}` must be a text")))?;
        let name = usable_name(text).ok_or_else(|| p.bad(format!("`{at}`: `{key}` must have 1 to {MAX_NAME_BYTES} bytes")))?;
        Ok(name.to_string())
    };
    let name = text(v.get("name"), "name")?;
    let place = v.get("place").and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
    let place = place.ok_or_else(|| p.bad(format!("`{at}`: `place` must be a number within ±{MAX_COORDINATE}")))?;
    let elidable = match v.get("elidable") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(other) => return Err(p.bad(format!("`{at}`: `elidable` must be true or false, got {}", kind(other)))),
    };
    let mut names = Vec::new();
    match v.get("names") {
        None | Some(Value::Null) => {}
        Some(Value::Object(given)) if given.len() <= MAX_LANGUAGES => {
            for (language, name) in given {
                if !is_language(language) {
                    return Err(p.bad(format!("`{at}`: `names`: `{language}` is no language tag such as `DEU`")));
                }
                names.push((language.clone(), text(Some(name), &format!("names.{language}"))?));
            }
        }
        Some(_) => return Err(p.bad(format!("`{at}`: `names` must be an object of at most {MAX_LANGUAGES} language tags and texts"))),
    }
    Ok(Particle { name, place, elidable, names })
}

// ---------- a suggestion ----------

fn suggest(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.nameParticles.suggest", v)?;
    let font = s.font()?;
    let at_masters = p.bool_or("atMasters", false)?;
    let mut counts: Vec<(usize, usize)> = Vec::new();
    match p.opt_object("counts")? {
        None => counts.extend((0..font.axes.len()).map(|i| (i, DEFAULT_COUNT))),
        Some(given) => {
            for (tag, count) in given {
                let at = axis_at(&p, font, tag)?;
                let count = count.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=MAX_PARTICLES).contains(n));
                counts.push((at, count.ok_or_else(|| p.bad(format!("`counts.{tag}` must be a whole number from 1 to {MAX_PARTICLES}")))?));
            }
        }
    }
    let mut out = Map::new();
    for (i, count) in counts {
        let Some(axis) = font.axes.get(i) else { continue };
        let list: Vec<Value> = suggested(font, i, axis, at_masters.then(|| master_places(font, i)), count)
            .into_iter()
            .map(|p| match p.elidable {
                Some(on) => json!({ "name": p.name, "place": p.place, "elidable": on }),
                None => json!({ "name": p.name, "place": p.place }),
            })
            .collect();
        out.insert(axis.tag.clone(), Value::Array(list));
    }
    Ok(json!({ "axes": out }))
}

/// The places the masters have on axis `i`, each once, from the low end.
fn master_places(font: &Font, i: usize) -> Vec<f64> {
    let mut places: Vec<f64> = font.masters.iter().map(|m| m.location.design(&font.axes, i)).filter(|place| place.is_finite()).collect();
    places.sort_by(f64::total_cmp);
    places.dedup_by(|a, b| (*a - *b).abs() <= SAME_PLACE);
    places.truncate(MAX_PARTICLES);
    places
}

/// Building blocks on axis `i`, `axis`: at `places`, or `count` of them between the outermost masters, one where the
/// masters are at one place.
fn suggested(font: &Font, i: usize, axis: &Axis, places: Option<Vec<f64>>, count: usize) -> Vec<Particle> {
    let (low, high) = drawn_span(font, i).unwrap_or((0.0, 0.0));
    let map = mapping(font, i);
    let home = origin(font).map(|m| m.location.design(&font.axes, i));
    let steps = match &places {
        Some(places) => places.len(),
        None if high - low > SAME_PLACE => count,
        None => 1,
    };
    let mut out: Vec<Particle> = Vec::with_capacity(steps);
    let mut used: HashMap<String, usize> = HashMap::new();
    for k in 0..steps {
        let part = if steps > 1 { k as f64 / (steps - 1) as f64 } else { 0.0 };
        // Whole units, but for an axis too short for them.
        let exact = low + (high - low) * part;
        let spread = if high - low >= steps as f64 { exact.round().clamp(low, high) } else { (exact * 1000.0).round() / 1000.0 };
        let place = places.as_ref().and_then(|places| places.get(k)).copied().unwrap_or(spread);
        let user = map.to_user(place);
        let at_home = home.is_some_and(|home| (home - place).abs() <= SAME_PLACE);
        let (mut name, mut elidable) = usual_name(axis, user, at_home);
        if places.is_some() && !matches!(axis.tag.as_str(), "wght" | "wdth" | "ital" | "slnt" | "opsz") {
            (name, elidable) = (PLAIN.to_string(), Some(true));
        }
        *used.entry(name.clone()).or_default() += 1;
        out.push(Particle { name, place, elidable, names: Vec::new() });
    }
    for particle in &mut out {
        if used.get(&particle.name).is_some_and(|n| *n > 1) {
            particle.name = format!("{} {}", particle.name, shown(map.to_user(particle.place)));
            particle.elidable = None;
        }
    }
    out
}

/// What a style at the external coordinate `user` of `axis` is usually called, and whether that falls away beside
/// another word where its name alone doesn't say so.
fn usual_name(axis: &Axis, user: f64, at_home: bool) -> (String, Option<bool>) {
    let nearest = |classes: &[(u16, &str)], value: &dyn Fn(u16) -> f64| {
        let away = |class: u16| (value(class) - user).abs();
        classes.iter().min_by(|a, b| away(a.0).total_cmp(&away(b.0))).map(|(class, name)| (*class, name.to_string()))
    };
    let own = || (format!("{} {}", axis.name, shown(user)), at_home.then_some(true));
    match axis.tag.as_str() {
        "wght" => nearest(&NAMED_WEIGHT_CLASSES, &|class| f64::from(class)).map_or_else(own, |(_, name)| (name, None)),
        "wdth" => match nearest(&NAMED_WIDTH_CLASSES, &|class| width_class_value(f64::from(class)).unwrap_or(f64::INFINITY)) {
            Some((NORMAL_WIDTH, _)) => ("Normal".to_string(), Some(true)),
            Some((_, name)) => (name, None),
            None => own(),
        },
        "ital" if user < 0.5 => (PLAIN.to_string(), None),
        "ital" => ("Italic".to_string(), None),
        "slnt" if user.abs() < 0.5 => (PLAIN.to_string(), None),
        "slnt" => ("Slanted".to_string(), None),
        "opsz" => (format!("{}pt", shown(user)), at_home.then_some(true)),
        _ => own(),
    }
}

/// A coordinate in a name: at most two decimals, and none for a whole number.
fn shown(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    // Adding 0.0 makes −0 and 0 one value.
    format!("{}", rounded + 0.0)
}

// ---------- the styles ----------

/// A style the building blocks give.
struct Style {
    name: String,
    names: Vec<(String, String)>,
    location: Vec<f64>,
    /// The entry that is there, and the name it has.
    instance: Option<(usize, String)>,
    /// The entry has the composed name, in every language.
    same: bool,
}

/// What the building blocks of a font give.
struct Proposal {
    styles: Vec<Style>,
    /// The static instances at a place without a building block, with the axes it lacks one on.
    unnamed: Vec<(usize, Vec<usize>)>,
    warnings: Vec<String>,
}

fn proposal(p: &Params, font: &Font, all: &NameParticles) -> Result<Proposal> {
    let named: Vec<(usize, &[Particle])> =
        font.axes.iter().enumerate().map(|(i, axis)| (i, all.on(&axis.tag))).filter(|(_, list)| !list.is_empty()).collect();
    let mut out = Proposal { styles: Vec::new(), unnamed: Vec::new(), warnings: Vec::new() };
    if named.is_empty() {
        return Ok(out);
    }
    let count = named.iter().fold(1usize, |n, (_, list)| n.saturating_mul(list.len()));
    if count > MAX_INSTANCES {
        return Err(p.bad(format!("the building blocks give {count} styles; a font holds at most {MAX_INSTANCES} entries in its export list")));
    }
    let mut combinations: Vec<Vec<&Particle>> = vec![Vec::new()];
    for (_, list) in &named {
        let mut longer = Vec::with_capacity(combinations.len().saturating_mul(list.len()));
        for some in &combinations {
            for one in list.iter() {
                let mut next = some.clone();
                next.push(one);
                longer.push(next);
            }
        }
        combinations = longer;
    }
    let entries: Vec<(usize, &Instance, Vec<f64>)> = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| inst.kind.is_none())
        .map(|(i, inst)| (i, inst, (0..font.axes.len()).map(|a| inst.location.design(&font.axes, a)).collect()))
        .collect();
    let near = |a: f64, b: f64| (a - b).abs() <= SAME_PLACE;
    // The entries by the places they have on the named axes, as the numbers of the building blocks there.
    let mut standing: HashMap<Vec<usize>, Vec<usize>> = HashMap::new();
    for (at, (i, _, location)) in entries.iter().enumerate() {
        let on = |axis: usize, list: &[Particle]| location.get(axis).and_then(|v| list.iter().position(|one| near(one.place, *v)));
        let places: Vec<Option<usize>> = named.iter().map(|(axis, list)| on(*axis, list)).collect();
        let lacking: Vec<usize> = named.iter().zip(&places).filter(|(_, place)| place.is_none()).map(|((axis, _), _)| *axis).collect();
        if lacking.is_empty() {
            standing.entry(places.into_iter().flatten().collect()).or_default().push(at);
        } else {
            out.unnamed.push((*i, lacking));
        }
    }
    let home = origin(font).or(font.masters.first());
    let start: Vec<f64> = (0..font.axes.len()).map(|a| home.map_or(0.0, |m| m.location.design(&font.axes, a))).collect();
    let mut bytes = 0usize;
    for combination in &combinations {
        let (name, names) = compose(combination);
        let own_bytes = names.iter().fold(name.len(), |n, (language, name)| n.saturating_add(language.len()).saturating_add(name.len()));
        let mut location = start.clone();
        let mut key = Vec::with_capacity(named.len());
        for ((axis, list), one) in named.iter().zip(combination) {
            if let Some(v) = location.get_mut(*axis) {
                *v = one.place;
            }
            key.extend(list.iter().position(|other| near(other.place, one.place)));
        }
        let mut present = false;
        let there: Vec<&(usize, &Instance, Vec<f64>)> = standing.get(&key).into_iter().flatten().filter_map(|at| entries.get(*at)).collect();
        // Each entry at the place gets the names, and one more may be new.
        bytes = bytes.saturating_add(own_bytes.saturating_mul(there.len().saturating_add(1)));
        if bytes > MAX_COMPOSED_BYTES {
            return Err(p.bad(format!("the names the building blocks give are longer than {MAX_COMPOSED_BYTES} bytes together: shorten them")));
        }
        for (i, inst, own) in &there {
            // One that is switched off where another one is on is no style of its own.
            let beside = |other: &&&(usize, &Instance, Vec<f64>)| other.1.exports && other.2.iter().zip(own).all(|(a, b)| near(*a, *b));
            if !inst.exports && there.iter().any(|other| beside(&other)) {
                continue;
            }
            present |= own.iter().zip(&location).all(|(a, b)| near(*a, *b));
            let was = target::instance_name(inst).to_string();
            let same = was == name && names.iter().all(|(language, name)| style_name_in(inst, language) == Some(name.as_str()));
            out.styles.push(Style { name: name.clone(), names: names.clone(), location: own.clone(), instance: Some((*i, was)), same });
        }
        // An entry that differs on an axis without building blocks is another style.
        if !present {
            out.styles.push(Style { name, names, location, instance: None, same: false });
        }
    }
    let mut called: HashMap<&str, usize> = HashMap::new();
    let names = out.styles.iter().map(|style| style.name.as_str());
    let others = out.unnamed.iter().filter_map(|(i, _)| font.instances.get(*i)).map(target::instance_name);
    let mut twice: Vec<&str> = Vec::new();
    for name in names.chain(others) {
        let n = called.entry(name).or_default();
        *n = n.saturating_add(1);
        if *n == 2 {
            twice.push(name);
        }
    }
    out.warnings = twice.iter().map(|name| format!("more than one style would be called `{name}`")).collect();
    Ok(out)
}

/// The style name `inst` states in `language`.
fn style_name_in<'a>(inst: &'a Instance, language: &str) -> Option<&'a str> {
    match &inst.properties.get(STYLE_NAMES)?.value {
        PropertyValue::Single(_) => None,
        PropertyValue::Localized(list) => list.iter().find(|l| l.language == language).map(|l| l.value.as_str()),
    }
}

/// Writes the style names of the other languages into `properties`.
fn set_style_names(properties: &mut Properties, names: &[(String, String)]) {
    if names.is_empty() {
        return;
    }
    if properties.get(STYLE_NAMES).is_none() {
        properties.0.push(Property { key: STYLE_NAMES.into(), value: PropertyValue::Localized(Vec::new()), extra: Extra::new() });
    }
    let Some(property) = properties.0.iter_mut().find(|p| p.key == STYLE_NAMES) else { return };
    if let PropertyValue::Single(text) = &property.value {
        let own = Localized { language: DEFAULT_LANGUAGE.into(), value: text.clone(), extra: Extra::new() };
        property.value = PropertyValue::Localized(vec![own]);
    }
    let PropertyValue::Localized(list) = &mut property.value else { return };
    for (language, name) in names {
        match list.iter_mut().find(|l| l.language == *language) {
            Some(known) => known.value.clone_from(name),
            None => list.push(Localized { language: language.clone(), value: name.clone(), extra: Extra::new() }),
        }
    }
}

fn styles(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.nameParticles.styles", v)?;
    let font = s.font()?;
    let all = given(&p, font)?.unwrap_or_else(|| NameParticles::of(font));
    let Proposal { styles, unnamed, warnings } = proposal(&p, font, &all)?;
    let class = |class: Option<StyleClass>| match class {
        Some(StyleClass::Number(n)) => json!(n),
        _ => Value::Null,
    };
    let styles: Vec<Value> = styles
        .iter()
        .map(|style| {
            let names: Map<String, Value> = style.names.iter().map(|(language, name)| (language.clone(), json!(name))).collect();
            let axes: Map<String, Value> = font.axes.iter().zip(&style.location).map(|(axis, v)| (axis.tag.clone(), json!(v))).collect();
            let state = match (&style.instance, style.same) {
                (None, _) => "new",
                (Some(_), true) => "same",
                (Some(_), false) => "renamed",
            };
            let mut out = json!({ "name": style.name, "names": names, "axes": axes, "state": state });
            if let Some(out) = out.as_object_mut() {
                match &style.instance {
                    Some((i, was)) => {
                        out.insert("instance".into(), json!(i));
                        out.insert("was".into(), json!(was));
                    }
                    None => {
                        let (weight, width) = classes_at(font, &style.location);
                        out.insert("weightClass".into(), class(weight));
                        out.insert("widthClass".into(), class(width));
                    }
                }
            }
            out
        })
        .collect();
    let tag = |axis: &usize| font.axes.get(*axis).map(|axis| axis.tag.clone());
    let unnamed: Vec<Value> = unnamed
        .iter()
        .filter_map(|(i, axes)| {
            let name = target::instance_name(font.instances.get(*i)?);
            Some(json!({ "instance": i, "name": name, "axes": axes.iter().filter_map(tag).collect::<Vec<_>>() }))
        })
        .collect();
    Ok(json!({ "styles": styles, "unnamed": unnamed, "warnings": warnings }))
}

fn apply(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.nameParticles.apply", v)?;
    let (add, rename) = (p.bool_or("add", true)?, p.bool_or("rename", true)?);
    let only = p.opt_strings("styles")?;
    let font = s.font()?;
    let Proposal { styles, warnings, .. } = proposal(&p, font, &NameParticles::of(font))?;
    if styles.is_empty() {
        return Err(p.bad("the font has no name building blocks: set them first"));
    }
    if let Some(unknown) = only.iter().flatten().find(|name| !styles.iter().any(|style| style.name == **name)) {
        return Err(p.bad(format!("the building blocks give no style `{unknown}`")));
    }
    let wanted = |style: &&Style| only.as_ref().is_none_or(|only| only.contains(&style.name.as_str()));
    let new: Vec<&Style> = styles.iter().filter(wanted).filter(|style| add && style.instance.is_none()).collect();
    let renamed: Vec<(&Style, usize, &str)> = styles
        .iter()
        .filter(wanted)
        .filter(|style| rename && !style.same)
        .filter_map(|style| style.instance.as_ref().map(|(i, was)| (style, *i, was.as_str())))
        .collect();
    if new.is_empty() && renamed.is_empty() {
        return Ok(json!({ "added": [], "renamed": [], "warnings": warnings }));
    }
    if font.instances.len().saturating_add(new.len()) > MAX_INSTANCES {
        return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
    }
    let added: Vec<Instance> = new
        .iter()
        .map(|style| {
            let (weight_class, width_class) = classes_at(font, &style.location);
            let location = font.axes.at(style.location.iter().copied());
            let mut inst = Instance { name: style.name.clone(), location, weight_class, width_class, ..Instance::default() };
            set_style_names(&mut inst.properties, &style.names);
            inst
        })
        .collect();
    let (places, moved, followed) = s.edit("Apply Composed Styles", |font| {
        let mut followed = Vec::new();
        if !renamed.is_empty() {
            let links = StyleLinks::of(font);
            let instances = Arc::make_mut(&mut font.instances);
            for (style, i, was) in &renamed {
                let Some(inst) = instances.get_mut(*i) else { continue };
                if *was != style.name {
                    inst.name.clone_from(&style.name);
                }
                set_style_names(&mut inst.properties, &style.names);
            }
            followed = links.follow(font, &[]);
        }
        let mut places: Vec<usize> = Vec::with_capacity(added.len());
        let mut moved: Vec<usize> = renamed.iter().map(|(_, i, _)| *i).collect();
        for inst in added {
            let at = super::instances::insert_in_order(font, inst);
            // One that goes before others moves them on.
            places.iter_mut().chain(&mut moved).filter(|place| **place >= at).for_each(|place| *place = place.saturating_add(1));
            places.push(at);
        }
        Ok((places, moved, followed))
    })?;
    let added: Vec<Value> = new.iter().zip(places).map(|(style, at)| json!({ "index": at, "name": style.name })).collect();
    let renamed: Vec<Value> = renamed.iter().zip(moved).map(|((style, _, was), at)| json!({ "index": at, "name": style.name, "was": was })).collect();
    let warnings: Vec<String> = warnings.into_iter().chain(followed).collect();
    Ok(json!({ "added": added, "renamed": renamed, "warnings": warnings }))
}
