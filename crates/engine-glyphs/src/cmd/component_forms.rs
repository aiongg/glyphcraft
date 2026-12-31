//! 5.5.3 Forms of a letter: a further drawing for certain places, the glyphs that take it, and the drawing one component
//! shows. Which places there are and what they are called says the [`glyphcraft_components::build::Source`] of the script.
//!
//! What takes a form is decided by the step that builds glyphs ([`Builder`]): a component that shows what the step chose
//! before the change shows what it chooses after it, in the box it has. A drawing picked by hand stays, and so does a glyph
//! marked Reviewed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::build::{self, Builder, Form, Inks, Piece, Plan, store_form, stored_form};
use glyphcraft_components::compose::path_to;
use glyphcraft_components::same_box::in_same_box;
use glyphcraft_geom::{Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Anchor, Component, Font, Glyph, Layer, Review, Shape, Transform};
use serde_json::{Value, json};

use super::common::grid;
use super::glyph_set::{fresh_glyph, put_copies};
use super::same_change::alike;
use super::*;
use crate::params::Params;

const PLACES: &str = "glyph.formPlaces";
const ADD: &str = "glyph.addForm";
const SET_PLACES: &str = "glyph.setFormPlaces";
const WAITING: &str = "glyph.formWaiting";
const FORMS: &str = "component.forms";
const SET: &str = "component.setForm";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyph.formPlaces",
            "List Places for Forms",
            [],
            None,
            "{glyph: name, component?: index, layer?: id} the places a letter can have a form for: of the drawing `glyph`, or of the component of `glyph` only those it stands in there → {letter: name | null, isForm: bool, rows: [{place, name, group: what many rows of one kind go under, else empty, count: how many glyphs of the script have the letter there, form: the glyph that serves it | null, on: whether `glyph` is a form for it}]}; no rows where the script has no places",
            has_doc,
            places
        ),
        cmd!(
            "glyph.addForm",
            "Add Form",
            [],
            None,
            "{glyph: name, place: one glyph.formPlaces lists, component?: index, layer?: id} adds a form of the letter for the place. It begins as the component stands in `glyph` (without `component`: as a typical one stands there), its strokes as thick as in the drawing. Components that showed the drawing taken for the place so far show the form, each in the box it had, and are marked To Review; Reviewed glyphs stay, except `glyph`. A form the font has for the place stays → {form, added: bool, glyphs: [changed], waiting: [Reviewed, left as they are], skipped: [{glyph, problem}]}; one undo step",
            has_doc,
            add
        ),
        cmd!(
            "glyph.setFormPlaces",
            "Set Places of Form",
            [],
            None,
            "{glyph: a form, places: [places glyph.formPlaces lists]} the places the form is for. Components follow as with glyph.addForm → {form, glyphs, waiting, skipped}",
            has_doc,
            set_places
        ),
        cmd!(
            query "glyph.formWaiting",
            "List Glyphs Without Their Form",
            [],
            None,
            "{glyph: a form} the Reviewed glyphs that have its letter at one of its places and show another drawing → {glyphs: [{glyph, layer, component}]}",
            has_doc,
            waiting
        ),
        cmd!(
            query "component.forms",
            "List Forms of a Component",
            [],
            None,
            "{glyph: name, layer?: id, components: [indices]} the drawings of the letter the components show, the normal one first → {forms: [names], now: name | null (they differ)}; no forms when they are of several letters",
            has_doc,
            forms
        ),
        cmd!(
            "component.setForm",
            "Change Form of Component",
            [],
            None,
            "{glyph: name, layer?: id, components: [indices], form: name (one component.forms lists)} the components show another drawing of the same letter, in every master, each in the box it had → {glyph, form}",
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

/// For each piece the component of `layer` that shows its drawing, else one of its letter.
fn matched(builder: &Builder<'_>, layer: &Layer, pieces: &[Piece]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = vec![None; pieces.len()];
    let mut taken = HashSet::new();
    for by_letter in [false, true] {
        for (piece, slot) in pieces.iter().zip(&mut out) {
            if slot.is_some() {
                continue;
            }
            let is = |name: &str| if by_letter { builder.letter_of(name) == Some(piece.letter.as_str()) } else { name == piece.glyph };
            let found = (0..layer.shapes.len()).find(|at| !taken.contains(at) && component_at(layer, *at).is_some_and(|c| is(&c.glyph)));
            if let Some(at) = found {
                taken.insert(at);
                *slot = Some(at);
            }
        }
    }
    out
}

/// Shows `form` in the component of `layer` at `at`, in its box.
fn show(font: &Font, layer: &mut Layer, at: usize, form: &str) -> std::result::Result<(), String> {
    let Some(Shape::Component(c)) = layer.shapes.get(at) else { return Ok(()) };
    if c.info.locked {
        return Err(format!("`{}` is locked", c.glyph));
    }
    let new = in_same_box(font, c, form, &layer.master).ok_or_else(|| format!("`{form}` or `{}` draws nothing in a master", c.glyph))?;
    if let Some(slot) = layer.shapes.get_mut(at) {
        *slot = Shape::Component(new);
    }
    Ok(())
}

/// Takes `glyph` from the drawings of `old` to those of `new`, the plans of its pieces before and after. Components that show
/// something else stay. Whether anything changed.
fn exchange(font: &Font, glyph: &mut Glyph, old: &[Piece], new: &[Piece]) -> std::result::Result<bool, String> {
    let mut any = false;
    for layer in glyph.layers.iter_mut().filter(|l| !l.is_backup_layer()) {
        let mut taken = HashSet::new();
        for (was, is) in old.iter().zip(new) {
            let shows = |at: &usize| !taken.contains(at) && component_at(layer, *at).is_some_and(|c| c.glyph == was.glyph);
            let Some(at) = (0..layer.shapes.len()).find(shows) else { continue };
            taken.insert(at);
            if was.glyph != is.glyph && is.glyph != glyph.name && path_to(font, &is.glyph, &glyph.name).is_none() {
                show(font, layer, at, &is.glyph)?;
                any = true;
            }
        }
    }
    Ok(any)
}

/// The glyph of a piece that is a form because a part of it has one: the normal glyph of its letter with that part
/// exchanged, else one built of the parts.
pub(super) fn derived(font: &Font, builder: &Builder<'_>, inks: &mut Inks, data: &GlyphData, piece: &Piece, inner: &Plan) -> Option<Glyph> {
    let of = piece.form.as_ref()?;
    let base = builder.normal_of(&of.letter).and_then(|name| font.glyph(name));
    let copied = base.and_then(|base| {
        let was = builder.plan(base).filter(|was| was.pieces.len() == inner.pieces.len())?;
        let mut glyph = Glyph::clone(base);
        glyph.name = piece.glyph.clone().into();
        glyph.unicodes.clear();
        glyph.file_name = None;
        exchange(font, &mut glyph, &was.pieces, &inner.pieces).ok().filter(|any| *any)?;
        Some(glyph)
    });
    let mut glyph = copied.unwrap_or_else(|| {
        let mut glyph = fresh_glyph(font, data, &piece.glyph, &[]);
        builder.compose(font, inks, &mut glyph, inner);
        glyph
    });
    marked(&mut glyph, of);
    Some(glyph)
}

/// Makes `glyph` a form: it says what for, nobody types it and no feature brings it in.
pub(super) fn marked(glyph: &mut Glyph, of: &Form) {
    store_form(glyph, of);
    glyph.info.set_review(None);
    glyph.export = false;
}

#[derive(Default)]
struct Followed {
    glyphs: Vec<String>,
    waiting: Vec<String>,
    skipped: Vec<Value>,
}

/// Brings the components of `font` to the drawings the builder chooses now, from those it chose in `old`. `include` is
/// taken along though it is Reviewed.
fn follow(font: &mut Font, data: &GlyphData, old: &Font, include: Option<&str>) -> Result<Followed> {
    let was = Builder::new(old, build::sources(data));
    // The glyphs that are forms because of their parts come first.
    let made: Vec<(String, Glyph)> = {
        let now = Builder::new(font, build::sources(data));
        let (mut inks, mut seen, mut made) = (Inks::default(), HashSet::new(), Vec::new());
        for glyph in font.glyphs.as_arcs() {
            crate::work::check()?;
            if stored_form(glyph).is_some() {
                continue;
            }
            let Some(plan) = now.plan(glyph) else { continue };
            for (piece, inner) in now.first(&plan) {
                if piece.form.is_none() || font.glyph(&piece.glyph).is_some() || !seen.insert(piece.glyph.clone()) {
                    continue;
                }
                let base = piece.form.as_ref().and_then(|of| now.normal_of(&of.letter));
                if let Some((base, glyph)) = base.zip(derived(font, &now, &mut inks, data, &piece, &inner)) {
                    made.push((base.to_owned(), glyph));
                }
            }
        }
        made
    };
    for (base, glyph) in made {
        let name = glyph.name.to_string();
        put_copies(font, data, &[(base, name.clone())])?;
        *font.glyph_mut(&name)? = glyph;
    }
    let mut out = Followed::default();
    let changed: Vec<Glyph> = {
        let now = Builder::new(font, build::sources(data));
        let mut changed = Vec::new();
        for glyph in font.glyphs.as_arcs() {
            crate::work::check()?;
            if stored_form(glyph).is_some() {
                continue;
            }
            let Some(before) = old.glyph(&glyph.name) else { continue };
            let Some((a, b)) = was.plan(before).zip(now.plan(glyph)) else { continue };
            if a.pieces.len() != b.pieces.len() || a.pieces.iter().zip(&b.pieces).all(|(a, b)| a.glyph == b.glyph) {
                continue;
            }
            let mut new = Glyph::clone(glyph);
            match exchange(font, &mut new, &a.pieces, &b.pieces) {
                Ok(false) => {}
                Ok(true) if glyph.info.review() == Some(Review::Reviewed) && include != Some(glyph.name.as_str()) => {
                    out.waiting.push(glyph.name.to_string());
                }
                Ok(true) if glyph.info.locked => out.skipped.push(json!({ "glyph": glyph.name.as_str(), "problem": "is locked" })),
                Ok(true) => changed.push(new),
                Err(problem) => out.skipped.push(json!({ "glyph": glyph.name.as_str(), "problem": problem })),
            }
        }
        changed
    };
    for glyph in changed {
        let name = glyph.name.to_string();
        let mut slot = font.glyph_mut(&name)?;
        *slot = glyph;
        slot.info.set_review(Some(Review::ToReview));
        out.glyphs.push(name);
    }
    Ok(out)
}

/// The glyph and layer the parameters name.
fn named<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, Option<&'f Layer>)> {
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layer = match p.opt_str("layer")? {
        Some(id) => Some(glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("`{name}` has no such layer")))?),
        None => font.masters.iter().find_map(|m| glyph.layer(&m.id)),
    };
    Ok((glyph, layer))
}

/// The component `component` of the named glyph, if one is named.
fn from<'f>(p: &Params, glyph: &Glyph, layer: Option<&'f Layer>) -> Result<Option<(&'f Layer, usize, &'f Component)>> {
    let Some(at) = p.get("component") else { return Ok(None) };
    let found = at.as_u64().and_then(|at| usize::try_from(at).ok()).zip(layer);
    let found = found.and_then(|(at, layer)| Some((layer, at, component_at(layer, at)?)));
    found.map(Some).ok_or_else(|| p.bad(format!("`{}` has no component {at}", glyph.name)))
}

fn places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(PLACES, v)?;
    let data = s.glyph_data()?;
    let font = &s.doc()?.font;
    let (glyph, layer) = named(&p, font)?;
    let part = from(&p, glyph, layer)?;
    let builder = Builder::new(font, build::sources(&data));
    let drawing = part.map_or(glyph.name.as_str(), |(_, _, c)| c.glyph.as_str());
    let Some(letter) = builder.letter_of(drawing) else { return Ok(json!({ "letter": null, "isForm": false, "rows": [] })) };
    // The places the component stands in, where it is one of a glyph whose parts are known.
    let here: Option<Vec<String>> = part.and_then(|(layer, at, _)| {
        let plan = builder.plan(glyph)?;
        let index = matched(&builder, layer, &plan.pieces).iter().position(|own| *own == Some(at))?;
        plan.pieces.get(index).map(|piece| piece.places.clone())
    });
    let own = font.glyph(drawing).and_then(|g| stored_form(g));
    let rows: Vec<Value> = (builder.places_of(letter).into_iter())
        .filter(|row| here.as_ref().is_none_or(|here| here.contains(&row.place)))
        .map(|row| {
            let on = own.as_ref().is_some_and(|own| own.places.contains(&row.place));
            let form = builder.form_at(letter, &row.place);
            json!({ "place": row.place, "name": row.name, "group": row.group, "count": row.count, "form": form, "on": on })
        })
        .collect();
    Ok(json!({ "letter": builder.normal_of(letter).unwrap_or(drawing), "isForm": own.is_some(), "rows": rows }))
}

/// Of the components that show what the builder takes for `letter` at `place`, the one of middle size.
fn typical<'f>(font: &'f Font, builder: &Builder<'_>, letter: &str, place: &str) -> Result<Option<(&'f Component, &'f Layer)>> {
    let mut found: Vec<(f64, &Component, &Layer)> = Vec::new();
    for host in font.glyphs.as_arcs() {
        crate::work::check()?;
        let Some(layer) = font.masters.iter().find_map(|m| host.layer(&m.id)) else { continue };
        if !layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if builder.letter_of(&c.glyph) == Some(letter))) {
            continue;
        }
        let Some(plan) = builder.plan(host) else { continue };
        for (piece, at) in plan.pieces.iter().zip(matched(builder, layer, &plan.pieces)) {
            let Some(c) = at.and_then(|at| component_at(layer, at)) else { continue };
            if piece.letter == letter && c.glyph == piece.glyph && piece.places.iter().any(|own| own == place) {
                let [a, b, c_, d, ..] = c.affine().as_coeffs();
                found.push((a.hypot(b) * c_.hypot(d), c, layer));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let middle = found.len() / 2;
    Ok(found.into_iter().nth(middle).map(|(_, c, layer)| (c, layer)))
}

fn bounds(shapes: &[Shape]) -> Option<Rect> {
    let paths = shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { p.to_bez().ok() } else { None });
    let ink = paths.filter(|p| !p.elements().is_empty()).map(|p| p.bounding_box()).reduce(|all, one| all.union(one))?;
    ink.is_finite().then_some(ink)
}

fn on_grid(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// The master layers of a new form: the drawing `base` as paths, scaled and placed as `begin` shows it, with its strokes at
/// their own thickness.
fn begun(font: &Font, base: &Glyph, begin: Option<(&Component, &Layer)>) -> std::result::Result<Vec<Layer>, String> {
    let step = grid(font);
    let em = f64::from(font.units_per_em);
    let mut out = Vec::new();
    for master in font.masters.iter() {
        let mut blank = Layer::new(master.id.as_str(), base.layer(&master.id).map_or(em, |l| l.width));
        // The component as it stands in this master, else as it was clicked.
        let there = begin.and_then(|(c, layer)| {
            let host = font.glyphs.as_arcs().iter().find(|g| g.layers.iter().any(|l| std::ptr::eq(l, layer)))?;
            let own = host.layer(&master.id);
            let found = own.and_then(|own| Some((component_at(own, alike(own, &c.glyph, 0)?)?, own)));
            Some(if layer.id == master.id { (c, layer) } else { found.unwrap_or((c, layer)) })
        });
        // The drawing alone first: what is inside it, and the values of a smart glyph, become paths.
        let mut plain = there.map_or_else(|| Component::new(base.name.as_str(), 0.0, 0.0), |(c, _)| c.clone());
        plain.transform = Transform::default();
        plain.state_scale_strokes(100.0);
        let drawing = plain.glyph.to_string();
        let paths = super::decompose::decompose_where(font, &blank, &[Shape::Component(plain)], |_| true)?;
        let mut placed = Component::new(drawing.as_str(), 0.0, 0.0);
        let square = there.is_none_or(|(_, layer)| (layer.width - blank.width).abs() < 1.0);
        let mut target = None;
        if let Some((c, layer)) = there {
            let [a, b, c_, d, ..] = c.affine().as_coeffs();
            let (x, y) = (a.hypot(b), c_.hypot(d));
            placed.transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (x, y), angle: 0.0, slant: (0.0, 0.0) };
            let seen = font.component_outline(c, &layer.master).ok().filter(|o| !o.elements().is_empty()).map(|o| o.bounding_box());
            // A glyph that isn't as wide as the component's own square: the form keeps its own left side.
            if !square {
                blank.width = on_grid(blank.width * x, step);
            }
            target = seen.filter(|_| square);
        }
        // Its strokes stay as thick as in the drawing itself.
        placed.state_scale_strokes(0.0);
        let mut scratch = Font::clone(font);
        if let Ok(mut flat) = scratch.glyph_mut(&drawing) {
            flat.info.parts = Default::default();
            for layer in flat.layers.iter_mut().filter(|l| l.id == master.id) {
                layer.shapes.clone_from(&paths);
                layer.info.hints = Default::default();
            }
        }
        let affine = placed.affine();
        let mut shapes = super::decompose::decompose_where(&scratch, &blank, &[Shape::Component(placed)], |_| true)?;
        let by = target.zip(bounds(&shapes)).map_or_else(Default::default, |(target, is)| target.center() - is.center());
        for shape in &mut shapes {
            let Shape::Path(path) = shape else { continue };
            for node in &mut path.nodes {
                (node.x, node.y) = (on_grid(node.x + by.x, step), on_grid(node.y + by.y, step));
            }
        }
        blank.shapes = shapes.iter().map(|shape| shape.clone().anew()).collect();
        let anchors = font.glyph(&drawing).and_then(|g| g.layer(&master.id)).map(|l| l.anchors.as_slice()).unwrap_or_default();
        blank.anchors = (anchors.iter())
            .map(|a| {
                let at = affine * glyphcraft_geom::Point::new(a.x, a.y) + by;
                Anchor { x: on_grid(at.x, step), y: on_grid(at.y, step), ..a.clone() }
            })
            .collect();
        out.push(blank);
    }
    Ok(out)
}

fn reply(form: &str, added: bool, out: Followed) -> Value {
    json!({ "form": form, "added": added, "glyphs": out.glyphs, "waiting": out.waiting, "skipped": out.skipped })
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ADD, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let data = s.glyph_data()?;
    let (glyph, layer) = named(&p, &font)?;
    let part = from(&p, glyph, layer)?;
    let builder = Builder::new(&font, build::sources(&data));
    let drawing = part.map_or(glyph.name.as_str(), |(_, _, c)| c.glyph.as_str());
    let letter = builder.letter_of(drawing).ok_or_else(|| p.bad(format!("`{drawing}` is no letter that glyphs are built of")))?;
    let place = p.str("place")?;
    let row = builder.places_of(letter).into_iter().find(|row| row.place == place);
    let row = row.ok_or_else(|| p.bad(format!("`{drawing}` has no place `{place}`: glyph.formPlaces lists them")))?;
    if let Some(form) = builder.form_at(letter, place) {
        return Ok(reply(form, false, Followed::default()));
    }
    let base = builder.normal_of(letter).unwrap_or(drawing);
    let base_glyph = font.glyph(base).ok_or_else(|| p.bad(format!("there is no glyph `{base}`")))?;
    let free = std::iter::once(String::new()).chain((2..100).map(|n| format!("_{n}")));
    let name = free.map(|n| format!("{base}.{}{n}", row.ending)).find(|name| font.glyph(name).is_none());
    let name = name.filter(|name| name.len() <= glyphcraft_model::MAX_NAME_LEN).ok_or_else(|| p.bad("no name is free for the form"))?;
    let begin = match part {
        Some((layer, _, c)) => Some((c, layer)),
        None => typical(&font, &builder, letter, place)?,
    };
    let layers = begun(&font, base_glyph, begin).map_err(|e| p.bad(format!("`{base}`: {e}")))?;
    let of = Form { letter: letter.to_owned(), places: vec![place.to_owned()], from: None };
    let include = part.map(|_| glyph.name.to_string());
    let out = s.edit("Add Form", |f| {
        put_copies(f, &data, &[(base.to_owned(), name.clone())])?;
        {
            let mut new = f.glyph_mut(&name)?;
            new.layers.clone_from(&layers);
            new.info.parts = Default::default();
            marked(&mut new, &of);
        }
        follow(f, &data, &font, include.as_deref())
    })?;
    Ok(reply(&name, true, out))
}

fn set_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(SET_PLACES, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let data = s.glyph_data()?;
    let (glyph, _) = named(&p, &font)?;
    crate::check_unlocked(glyph)?;
    let mut of = stored_form(glyph).filter(|of| of.from.is_none()).ok_or_else(|| p.bad(format!("`{}` is no form", glyph.name)))?;
    let known: HashSet<String> = {
        let builder = Builder::new(&font, build::sources(&data));
        builder.places_of(&of.letter).into_iter().map(|row| row.place).collect()
    };
    let list = p.opt_array("places")?.ok_or_else(|| p.bad("`places` is missing"))?;
    let mut new = Vec::new();
    for place in list {
        let place = place.as_str().filter(|place| known.contains(*place) || of.places.iter().any(|own| own == place));
        new.push(place.ok_or_else(|| p.bad("`places` holds a place glyph.formPlaces doesn't list"))?.to_owned());
        if new.len() > known.len().saturating_add(of.places.len()) {
            return Err(p.bad("`places` names a place twice"));
        }
    }
    let name = glyph.name.to_string();
    if new == of.places {
        return Ok(reply(&name, false, Followed::default()));
    }
    of.places = new;
    // The glyphs built with the form serve its new places too.
    let holders: HashMap<String, Form> = font
        .glyphs
        .as_arcs()
        .iter()
        .filter_map(|g| Some((g.name.to_string(), stored_form(g).filter(|own| own.from.as_deref() == Some(&name))?)))
        .collect();
    let out = s.edit("Set Places of Form", |f| {
        store_form(&mut *f.glyph_mut(&name)?, &of);
        for (holder, own) in &holders {
            let places = of.places.iter().filter(|place| place.starts_with("vowel/both/")).cloned().collect();
            store_form(&mut *f.glyph_mut(holder)?, &Form { places, ..own.clone() });
        }
        follow(f, &data, &font, None)
    })?;
    Ok(reply(&name, false, out))
}

fn waiting(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(WAITING, v)?;
    let data = s.glyph_data()?;
    let font = &s.doc()?.font;
    let (form, _) = named(&p, font)?;
    let mut out = Vec::new();
    if stored_form(form).is_some() {
        let builder = Builder::new(font, build::sources(&data));
        for glyph in font.glyphs.as_arcs().iter().filter(|g| g.info.review() == Some(Review::Reviewed)) {
            crate::work::check()?;
            let Some(layer) = font.masters.iter().find_map(|m| glyph.layer(&m.id)) else { continue };
            let Some(plan) = builder.plan(glyph) else { continue };
            for (piece, at) in plan.pieces.iter().zip(matched(&builder, layer, &plan.pieces)) {
                let Some(at) = at else { continue };
                if piece.glyph == form.name && component_at(layer, at).is_some_and(|c| c.glyph != form.name) {
                    out.push(json!({ "glyph": glyph.name.as_str(), "layer": layer.id, "component": at }));
                }
            }
        }
    }
    Ok(json!({ "glyphs": out }))
}

/// The components the parameters name.
fn chosen<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, &'f Layer, Vec<usize>)> {
    let (glyph, layer) = named(p, font)?;
    let layer = layer.ok_or_else(|| p.bad(format!("`{}` has no layer", glyph.name)))?;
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
    let data = s.glyph_data()?;
    let font = &s.doc()?.font;
    let (_, layer, at) = chosen(&p, font)?;
    let builder = Builder::new(font, build::sources(&data));
    let shown: Vec<&str> = at.iter().filter_map(|at| component_at(layer, *at)).map(|c| c.glyph.as_str()).collect();
    let none = json!({ "forms": [], "now": null });
    let Some((first, letter)) = shown.first().and_then(|first| Some((*first, builder.letter_of(first)?))) else { return Ok(none) };
    if shown.iter().any(|name| builder.letter_of(name) != Some(letter)) {
        return Ok(none);
    }
    let normal = builder.normal_of(letter);
    let others = (font.glyphs.as_arcs().iter())
        .filter(|g| stored_form(g).is_some_and(|of| of.letter == letter) && Some(g.name.as_str()) != normal)
        .map(|g| g.name.as_str());
    let forms: Vec<&str> = normal.into_iter().chain(others).collect();
    let now = shown.iter().all(|name| *name == first).then_some(first);
    Ok(json!({ "forms": forms, "now": now }))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(SET, v)?;
    let font = Arc::clone(&s.doc()?.font);
    let data = s.glyph_data()?;
    let (glyph, layer, at) = chosen(&p, &font)?;
    let form = p.str("form")?;
    crate::check_unlocked(glyph)?;
    if font.glyph(form).is_none() {
        return Err(p.bad(format!("`form`: there is no glyph `{form}`")));
    }
    if form == glyph.name || path_to(&font, form, &glyph.name).is_some() {
        return Err(p.bad(format!("a component of `{form}` in `{}` would make the glyph contain itself", glyph.name)));
    }
    let builder = Builder::new(&font, build::sources(&data));
    let mut new = Glyph::clone(glyph);
    for i in &at {
        let Some(base) = component_at(layer, *i).map(|c| c.glyph.to_string()) else { continue };
        if builder.letter_of(&base).is_none() || builder.letter_of(&base) != builder.letter_of(form) {
            return Err(p.bad(format!("`{form}` is no form of `{base}`")));
        }
        if base == form {
            continue;
        }
        for own in new.layers.iter_mut().filter(|l| !l.is_backup_layer()) {
            if let Some(at) = alike(own, &base, *i) {
                show(&font, own, at, form).map_err(|e| p.bad(e))?;
            }
        }
    }
    let name = glyph.name.to_string();
    if new != *glyph {
        s.edit("Change Form of Component", |f| {
            *f.glyph_mut(&name)? = new;
            Ok(())
        })?;
    }
    Ok(json!({ "glyph": name, "form": form }))
}
