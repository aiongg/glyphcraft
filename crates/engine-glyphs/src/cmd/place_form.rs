//! 5.5.3 Form for a place: a drawing of a component of its own for one place in a character, the glyphs that take it, and the
//! form one component shows. The places and their names are those of [`glyphcraft_components::places`].
//!
//! A form begins as the component stands in one character: scaled as there, with its strokes at the thickness of the normal
//! drawing, as paths. In a square of the same width it stands where the component stands, so that the component needs no
//! transform there. Every other component that takes the form keeps the box it had.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::compose::path_to;
use glyphcraft_components::han::{self, Inks};
use glyphcraft_components::places::{self, in_same_box, place_of};
use glyphcraft_geom::{Affine, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::glyph_script;
use glyphcraft_model::{Anchor, Component, Font, Glyph, Layer, Review, Shape, Transform};
use serde_json::{Value, json};

use super::common::grid;
use super::glyph_set::put_copies;
use super::same_change::alike;
use super::*;
use crate::params::Params;

const ADD: &str = "glyph.addPlaceForm";
const LIST: &str = "component.placeFormGlyphs";
const TAKE: &str = "component.takePlaceForm";
const FORMS: &str = "component.placeForms";
const SET: &str = "component.setPlaceForm";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.addPlaceForm",
            "Add Form for a Place",
            [],
            None,
            "{glyphs: [names], place: \"left\" | \"right\" | \"top\" | \"bottom\" | \"middle\" | \"around\" | \"inside\", from?: {glyph: name, component: index, layer?: id} (the component to begin from, for a single glyph; default: one that stands at the place and is of middle size there, else the usual box of the place)} adds the form of each glyph for the place, such as `uni6728.left`: a copy as the component stands there, with its strokes at the thickness of the normal drawing, in every master. A form the font has stays as it is → {forms: [names], added: [names]}",
            has_doc,
            add
        ),
        cmd!(
            query "component.placeFormGlyphs",
            "List Glyphs for a Place Form",
            [],
            None,
            "{forms: [names]} the glyphs that have the component of a form at its place and show its normal drawing or the form for another place → {glyphs: [{glyph, form, components: [indices on the first master that has them], reviewed: bool, locked: bool}]}",
            has_doc,
            list
        ),
        cmd!(
            "component.takePlaceForm",
            "Use Form at Its Place",
            [],
            None,
            "{forms: [names], glyphs?: [names] (default: every glyph component.placeFormGlyphs lists that isn't marked Reviewed)} the components at the place of a form show the form, in every master. Each keeps the box it had. The changed glyphs are marked To Review; one undo step takes all back → {glyphs: [names changed], skipped: [{glyph, problem}]}",
            has_doc,
            take
        ),
        cmd!(
            query "component.placeForms",
            "List Forms of a Component",
            [],
            None,
            "{glyph: name, layer?: id, components: [indices]} the forms of the component for places in a character, when all of the components are of one → {root: name | null, forms: [names, the normal drawing first], now: name | null (they differ), place: where the first one stands | null}",
            has_doc,
            forms
        ),
        cmd!(
            "component.setPlaceForm",
            "Change Form of Component",
            [],
            None,
            "{glyph: name, layer?: id, components: [indices], form: name (one component.placeForms lists)} the components show another form of the same component, in every master. Each keeps the box it had → {glyph, components, form}",
            has_doc,
            set
        ),
    ]
}

fn component_at(layer: &Layer, at: usize) -> Option<&Component> {
    match layer.shapes.get(at)? {
        Shape::Component(component) => Some(component),
        _ => None,
    }
}

fn code_of(glyph: &Glyph) -> Option<u32> {
    let root = places::root(&glyph.name);
    glyph.unicodes.first().copied().or_else(|| glyphcraft_model::glyphdata::parse_code_point_name(root))
}

/// The component a form begins from.
struct Begin<'f> {
    host: &'f Glyph,
    master: String,
    at: usize,
    base: String,
}

impl Begin<'_> {
    /// The component as it stands in `master`, with the layer it is on.
    fn in_master(&self, master: &str) -> Option<(&Component, &Layer)> {
        let layer = self.host.layer(master)?;
        Some((component_at(layer, alike(layer, &self.base, self.at)?)?, layer))
    }
}

/// Of the components of `root` at `place`, the one of middle size.
fn typical<'f>(font: &'f Font, inks: &mut Inks, root: &str, place: &str) -> Result<Option<Begin<'f>>> {
    let mut found: Vec<(f64, Begin<'f>)> = Vec::new();
    for host in font.glyphs.iter() {
        crate::work::check()?;
        let Some((master, layer)) = font.masters.iter().find_map(|m| Some((m, host.layer(&m.id)?))) else { continue };
        for (at, shape) in layer.shapes.iter().enumerate() {
            let Shape::Component(c) = shape else { continue };
            if c.glyph == root && place_of(font, inks, host, layer, at) == Some(place) {
                let (x, y) = places::scale_of(c);
                found.push((x * y, Begin { host, master: master.id.clone(), at, base: c.glyph.to_string() }));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let middle = found.len() / 2;
    Ok(found.into_iter().nth(middle).map(|(_, begin)| begin))
}

fn bounds(shapes: &[Shape]) -> Option<Rect> {
    let paths = shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { p.to_bez().ok() } else { None });
    let ink = paths.filter(|p| !p.elements().is_empty()).map(|p| p.bounding_box()).reduce(|all, one| all.union(one))?;
    ink.is_finite().then_some(ink)
}

fn on_grid(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

fn moved(shapes: &mut [Shape], by: (f64, f64), step: f64) {
    for shape in shapes {
        let Shape::Path(path) = shape else { continue };
        for node in &mut path.nodes {
            (node.x, node.y) = (on_grid(node.x + by.0, step), on_grid(node.y + by.1, step));
        }
    }
}

/// The master layers of the form of `glyph` for `place`, begun from `begin`, else in the usual box of the place.
fn layers(font: &Font, data: &GlyphData, glyph: &Glyph, place: &str, begin: Option<&Begin<'_>>) -> std::result::Result<Vec<Layer>, String> {
    let step = grid(font);
    let base_name = begin.map_or(glyph.name.as_str(), |begin| begin.base.as_str());
    let base = font.glyph(base_name).ok_or_else(|| format!("there is no glyph `{base_name}`"))?;
    let em = f64::from(font.units_per_em);
    let mut out = Vec::new();
    for master in font.masters.iter() {
        let mut blank = Layer::new(master.id.as_str(), base.layer(&master.id).map_or(em, |l| l.width));
        let begun = begin.and_then(|begin| begin.in_master(&master.id).or_else(|| begin.in_master(&begin.master)));
        // The drawing alone first: what is inside it, and the values of a smart glyph, become paths.
        let mut plain = begun.map_or_else(|| Component::new(base_name, 0.0, 0.0), |(c, _)| c.clone());
        plain.transform = Transform::default();
        plain.state_scale_strokes(100.0);
        let paths = super::decompose::decompose_where(font, &blank, &[Shape::Component(plain)], |_| true)?;
        let Some(ink) = bounds(&paths) else {
            out.push(blank);
            continue;
        };
        let own = base.layer(&master.id);
        let square = begun.is_none_or(|(_, layer)| (layer.width - blank.width).abs() < 1.0);
        let mut placed = Component::new(base_name, 0.0, 0.0);
        let target = match begun {
            Some((c, layer)) => {
                let (x, y) = places::scale_of(c);
                placed.transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (x, y), angle: 0.0, slant: (0.0, 0.0) };
                let seen = font.component_outline(c, &layer.master).ok().filter(|o| !o.elements().is_empty()).map(|o| o.bounding_box());
                // A letter that isn't as wide as the component's own square: the form keeps its own left side.
                if !square {
                    blank.width = on_grid(blank.width * x, step);
                }
                seen.filter(|_| square)
            }
            // Only where every glyph fills the same square is there a usual box.
            None if han::thins_little(glyph_script(base, Some(data)).as_deref()) || code_of(base).is_some_and(is_ideograph) => {
                let target = places::usual_box(font, master, blank.width, code_of(base), place);
                placed.transform = places::into_box(ink, target, em);
                None
            }
            None => None,
        };
        // Its strokes stay as thick as in the drawing itself.
        placed.state_scale_strokes(0.0);
        let mut scratch = Font::clone(font);
        if let Ok(mut flat) = scratch.glyph_mut(base_name) {
            flat.info.parts = Default::default();
            for layer in flat.layers.iter_mut().filter(|l| l.id == master.id) {
                layer.shapes.clone_from(&paths);
                layer.info.hints = Default::default();
            }
        }
        let affine = placed.affine();
        let mut shapes = super::decompose::decompose_where(&scratch, &blank, &[Shape::Component(placed)], |_| true)?;
        let by = target.zip(bounds(&shapes)).map_or((0.0, 0.0), |(target, is)| {
            let by = target.center() - is.center();
            (by.x, by.y)
        });
        moved(&mut shapes, by, step);
        blank.shapes = shapes;
        let anchors = own.map(|l| l.anchors.as_slice()).unwrap_or_default();
        blank.anchors = (anchors.iter())
            .map(|a| {
                let at = Affine::translate(by) * affine * glyphcraft_geom::Point::new(a.x, a.y);
                Anchor { x: on_grid(at.x, step), y: on_grid(at.y, step), ..a.clone() }
            })
            .collect();
        out.push(blank);
    }
    Ok(out)
}

fn is_ideograph(code: u32) -> bool {
    glyphcraft_model::glyphdata::han_places::is_kept("", Some(code))
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ADD, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let place = places::known(p.str("place")?).ok_or_else(|| p.bad(format!("`place` is one of {}", places::PLACES.join(", "))))?;
    let glyphs = p.opt_glyphs("glyphs", &font)?.filter(|names| !names.is_empty()).ok_or_else(|| p.bad("`glyphs` is empty"))?;
    let mut inks = Inks::default();
    let from = match p.get("from") {
        None => None,
        Some(_) if glyphs.len() > 1 => return Err(p.bad("`from` is for a single glyph")),
        Some(from) => Some(begin_from(&p, &font, from)?),
    };
    if let (Some(from), [glyph]) = (&from, glyphs.as_slice())
        && places::root(&from.base) != places::root(glyph)
    {
        return Err(p.bad(format!("`from`: the component is `{}`, not `{glyph}`", from.base)));
    }
    let data = s.glyph_data()?;
    let (mut forms, mut made): (Vec<String>, Vec<(String, String, Vec<Layer>)>) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    crate::work::plan(glyphs.len());
    for name in &glyphs {
        crate::work::check()?;
        crate::work::advance(1, "forms");
        let root = places::root(name);
        let form = format!("{root}.{place}");
        if !seen.insert(form.clone()) {
            continue;
        }
        forms.push(form.clone());
        if font.glyph(&form).is_some() {
            continue;
        }
        if form.len() > glyphcraft_model::MAX_NAME_LEN {
            return Err(p.bad(format!("the name `{form}` is longer than {} bytes", glyphcraft_model::MAX_NAME_LEN)));
        }
        // A component known only by a form has no normal drawing.
        let original = if font.glyph(root).is_some() { root } else { name.as_str() };
        let Some(glyph) = font.glyph(original) else { continue };
        let found;
        let begin = match &from {
            Some(from) => Some(from),
            None => {
                found = typical(&font, &mut inks, original, place)?;
                found.as_ref()
            }
        };
        let layers = layers(&font, &data, glyph, place, begin).map_err(|e| p.bad(format!("`{original}`: {e}")))?;
        made.push((original.to_owned(), form, layers));
    }
    // A copy each: with one original in several forms they come in one after the other.
    if !made.is_empty() {
        s.edit("Add Form for a Place", |f| {
            for (original, form, layers) in &made {
                put_copies(f, &data, &[(original.clone(), form.clone())])?;
                let mut glyph = f.glyph_mut(form)?;
                glyph.layers.clone_from(layers);
                glyph.info.parts = Default::default();
                glyph.info.set_review(None);
                // Nobody types it, and no feature brings it in.
                glyph.export = false;
            }
            Ok(())
        })?;
    }
    let added: Vec<String> = made.into_iter().map(|(_, form, _)| form).collect();
    Ok(json!({ "forms": forms, "added": added }))
}

fn begin_from<'f>(p: &Params, font: &'f Font, from: &Value) -> Result<Begin<'f>> {
    let name = from.get("glyph").and_then(Value::as_str).ok_or_else(|| p.bad("`from` needs `glyph`"))?;
    let host = font.glyph(name).ok_or_else(|| p.bad(format!("`from`: there is no glyph `{name}`")))?;
    let at = from.get("component").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
    let at = at.ok_or_else(|| p.bad("`from` needs `component`, an index"))?;
    let layer = match from.get("layer").and_then(Value::as_str) {
        Some(id) => host.layers.iter().find(|l| l.id == id),
        None => font.masters.iter().find_map(|m| host.layer(&m.id)),
    };
    let layer = layer.ok_or_else(|| p.bad(format!("`from`: `{name}` has no such layer")))?;
    let base = component_at(layer, at).ok_or_else(|| p.bad("`from`: the component does not exist"))?.glyph.to_string();
    if font.glyph(&base).is_none() {
        return Err(p.bad(format!("the font has no glyph `{base}`")));
    }
    Ok(Begin { host, master: layer.master.clone(), at, base })
}

/// A glyph with the component of a form at its place.
struct User {
    glyph: String,
    form: String,
    /// The components, by the master the places were read in.
    at: Vec<usize>,
    bases: Vec<String>,
    reviewed: bool,
    locked: bool,
}

fn users(p: &Params, font: &Font) -> Result<Vec<User>> {
    let wanted = p.opt_glyphs("forms", font)?.filter(|names| !names.is_empty()).ok_or_else(|| p.bad("`forms` is empty"))?;
    let mut by_root: BTreeMap<&str, Vec<(&str, &'static str)>> = BTreeMap::new();
    for form in &wanted {
        let place = places::made_for(form).ok_or_else(|| p.bad(format!("`{form}` is no form for a place")))?;
        by_root.entry(places::root(form)).or_default().push((form, place));
    }
    let mut inks = Inks::default();
    let mut out: Vec<User> = Vec::new();
    for glyph in font.glyphs.iter() {
        crate::work::check()?;
        let Some(layer) = font.masters.iter().find_map(|m| glyph.layer(&m.id)) else { continue };
        for (at, shape) in layer.shapes.iter().enumerate() {
            let Shape::Component(c) = shape else { continue };
            let Some(forms) = by_root.get(places::root(&c.glyph)) else { continue };
            let Some(place) = place_of(font, &mut inks, glyph, layer, at) else { continue };
            // One chosen by hand among several for the place stays.
            if places::made_for(&c.glyph) == Some(place) {
                continue;
            }
            let Some((form, _)) = forms.iter().find(|(_, own)| *own == place) else { continue };
            if glyph.name == **form || path_to(font, form, &glyph.name).is_some() {
                continue;
            }
            match out.last_mut().filter(|user| user.glyph == glyph.name && user.form == **form) {
                Some(user) => {
                    user.at.push(at);
                    user.bases.push(c.glyph.to_string());
                }
                None => out.push(User {
                    glyph: glyph.name.to_string(),
                    form: (*form).to_owned(),
                    at: vec![at],
                    bases: vec![c.glyph.to_string()],
                    reviewed: glyph.info.review() == Some(Review::Reviewed),
                    locked: glyph.info.locked,
                }),
            }
        }
    }
    Ok(out)
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(LIST, v)?;
    let users = users(&p, &s.doc()?.font)?;
    let rows = users
        .iter()
        .map(|user| json!({ "glyph": user.glyph, "form": user.form, "components": user.at, "reviewed": user.reviewed, "locked": user.locked }));
    Ok(json!({ "glyphs": rows.collect::<Vec<_>>() }))
}

/// Points the components of `glyph` that show `base` at `at` to `form`, in every drawing but the backups, each in its box. All
/// or nothing, so that the masters stay alike.
fn exchange(font: &Font, glyph: &mut Glyph, at: usize, base: &str, form: &str) -> std::result::Result<(), String> {
    let mut any = false;
    for layer in glyph.layers.iter_mut().filter(|l| !l.is_backup_layer()) {
        let Some(at) = alike(layer, base, at) else { continue };
        let Some(Shape::Component(c)) = layer.shapes.get(at) else { continue };
        if c.info.locked {
            return Err(format!("`{base}` is locked"));
        }
        let new = in_same_box(font, c, form, &layer.master).ok_or_else(|| format!("`{form}` or `{base}` draws nothing in a master"))?;
        if let Some(slot) = layer.shapes.get_mut(at) {
            *slot = Shape::Component(new);
            any = true;
        }
    }
    if any { Ok(()) } else { Err(format!("has no `{base}` there")) }
}

fn take(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(TAKE, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let wanted: Option<HashSet<String>> = p.opt_glyphs("glyphs", &font)?.map(|names| names.into_iter().collect());
    let users = users(&p, &font)?;
    let mut new: BTreeMap<String, Glyph> = BTreeMap::new();
    let mut skipped = Vec::new();
    crate::work::plan(users.len());
    for user in &users {
        crate::work::check()?;
        crate::work::advance(1, "characters");
        let chosen = wanted.as_ref().map_or(!user.reviewed, |wanted| wanted.contains(&user.glyph));
        if !chosen {
            continue;
        }
        let Some(glyph) = new.get(&user.glyph).cloned().or_else(|| font.glyph(&user.glyph).map(|g| Glyph::clone(g))) else { continue };
        let done = if user.locked {
            Err("is locked".to_owned())
        } else {
            let mut glyph = glyph;
            let mut each = user.at.iter().zip(&user.bases);
            each.try_for_each(|(at, base)| exchange(&font, &mut glyph, *at, base, &user.form)).map(|()| glyph)
        };
        match done {
            Ok(glyph) => {
                new.insert(user.glyph.clone(), glyph);
            }
            Err(problem) => skipped.push(json!({ "glyph": user.glyph, "problem": problem })),
        }
    }
    let names: Vec<String> = new.keys().cloned().collect();
    if !new.is_empty() {
        s.edit("Use Form at Its Place", |f| {
            for (name, glyph) in new {
                let mut slot = f.glyph_mut(&name)?;
                *slot = glyph;
                slot.info.set_review(Some(Review::ToReview));
            }
            Ok(())
        })?;
    }
    Ok(json!({ "glyphs": names, "skipped": skipped }))
}

/// The components the parameters name, on one layer of a glyph.
fn chosen<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, &'f Layer, Vec<usize>)> {
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layer = match p.opt_str("layer")? {
        Some(id) => glyph.layers.iter().find(|l| l.id == id),
        None => font.masters.iter().find_map(|m| glyph.layer(&m.id)),
    };
    let layer = layer.ok_or_else(|| p.bad(format!("`{name}` has no such layer")))?;
    let list = p.opt_array("components")?.map(Vec::as_slice).unwrap_or_default();
    let at = |v: &Value| v.as_u64().and_then(|at| usize::try_from(at).ok()).filter(|at| component_at(layer, *at).is_some());
    let mut all: Vec<usize> = list
        .iter()
        .take(layer.shapes.len())
        .map(|v| at(v).ok_or_else(|| p.bad(format!("`components`: there is no component {v}"))))
        .collect::<Result<_>>()?;
    all.sort_unstable();
    all.dedup();
    if all.is_empty() {
        return Err(p.bad("`components` is empty"));
    }
    Ok((glyph, layer, all))
}

fn forms(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(FORMS, v)?;
    let font = &s.doc()?.font;
    let (glyph, layer, at) = chosen(&p, font)?;
    let shown: Vec<&str> = at.iter().filter_map(|at| component_at(layer, *at)).map(|c| c.glyph.as_str()).collect();
    let Some(first) = shown.first().copied() else { return Ok(Value::Null) };
    let root = places::root(first);
    if shown.iter().any(|name| places::root(name) != root) {
        return Ok(json!({ "root": null, "forms": [], "now": null, "place": null }));
    }
    let now = shown.iter().all(|name| *name == first).then_some(first);
    let place = at.first().and_then(|at| place_of(font, &mut Inks::default(), glyph, layer, *at));
    Ok(json!({ "root": root, "forms": places::forms(font, root), "now": now, "place": place }))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(SET, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let (glyph, layer, at) = chosen(&p, &font)?;
    let form = p.str("form")?;
    crate::check_unlocked(glyph)?;
    if font.glyph(form).is_none() {
        return Err(p.bad(format!("`form`: there is no glyph `{form}`")));
    }
    if form == glyph.name || path_to(&font, form, &glyph.name).is_some() {
        return Err(p.bad(format!("a component of `{form}` in `{}` would make the glyph contain itself", glyph.name)));
    }
    let mut new = Glyph::clone(glyph);
    for i in &at {
        let Some(c) = component_at(layer, *i) else { continue };
        if places::root(&c.glyph) != places::root(form) {
            return Err(p.bad(format!("`{form}` is no form of `{}`", c.glyph)));
        }
        if c.glyph != form {
            exchange(&font, &mut new, *i, &c.glyph, form).map_err(|e| p.bad(e))?;
        }
    }
    let name = glyph.name.to_string();
    if new != *glyph {
        s.edit("Change Form of Component", |f| {
            *f.glyph_mut(&name)? = new;
            Ok(())
        })?;
    }
    Ok(json!({ "glyph": name, "components": at, "form": form }))
}
