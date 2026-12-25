//! `glyph.addShape`: hangs one corner shape or cap at the places [`super::shape_places`] finds, in many glyphs and every
//! master, as one undo step.

use std::collections::HashSet;

use glyphcraft_model::{Font, Hint, attach};
use serde_json::{Value, json};

use super::shape_places::{Found, Group, MAX_PLACES_WORK, Planner, State, Wanted};
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "glyph.addShape",
        "Add Shape",
        [],
        None,
        "{shape: name, height: \"baseline\" | \"xHeight\" | \"capHeight\" | \"ascender\" | \"descender\", side?: \"left\" | \"right\" | \"both\" (default both; corner shapes only), glyphs: [names], layer?: master id (default: every master), source?: name, replace?: bool | [names]} hangs the corner glyph (_corner.) or cap glyph (_cap.) `shape` at every free place `glyph.shapePlaces` finds in `glyphs` with the same parameters, in every master, intermediate layers included, as one undo step. Every named glyph gets it, also one of another kind than `source`. A corner shape is mirrored where the corner is a mirrored one, and turns with the level edge. The shape has the size, and a cap also Fit and the side it is aligned to, that `source` gives it in each master where it uses it; else a corner shape is unscaled, and a cap is aligned to both sides with Fit on. A place where the shape hangs already stays as it is. replace: another corner shape or cap at the place gives way (default false; a list names the glyphs of `glyphs` where it does); a cap covers two corners and goes as a whole. A serif that is only drawn is not replaced. `skipped` lists what is left alone: glyphs that are locked or have no place for the shape, single places of a changed glyph (with `nodes` and `side`), and layers built differently from the glyph's first drawn master. A run that would take too much work is refused, and nothing changes → {glyphs: [names of changed glyphs], places: count, replaced: count of places, skipped: [{glyph, nodes?: [[shape, node]], side?, layer?, why, reason, detail?}]}",
        has_doc,
        add_shape
    )]
}

/// Which glyphs give up another shape.
enum Replace {
    All(bool),
    These(HashSet<String>),
}

impl Replace {
    fn parse(p: &Params, glyphs: &[String]) -> Result<Replace> {
        match p.get("replace") {
            None => Ok(Replace::All(false)),
            Some(Value::Bool(all)) => Ok(Replace::All(*all)),
            Some(Value::Array(_)) => {
                let names: HashSet<String> = p.strings("replace")?.into_iter().map(str::to_string).collect();
                match names.iter().find(|name| !glyphs.contains(name)) {
                    Some(name) => Err(p.bad(format!("`replace`: `{name}` is not among `glyphs`"))),
                    None => Ok(Replace::These(names)),
                }
            }
            Some(_) => Err(p.bad("`replace` must be true, false or a list of glyph names")),
        }
    }

    fn takes(&self, glyph: &str) -> bool {
        match self {
            Replace::All(all) => *all,
            Replace::These(names) => names.contains(glyph),
        }
    }
}

/// The new hints of one glyph's layers.
struct Change {
    glyph: String,
    layers: Vec<(String, Vec<Hint>)>,
}

/// How many places of a glyph take the shape, and in how many of them another one gives way.
#[derive(Default)]
struct Count {
    places: usize,
    replaced: usize,
}

/// The layers of `glyph` with the shape at the places of `found`; `Err` says why it cannot be fitted.
fn change(font: &Font, glyph: &str, found: &Found, planner: &Planner<'_>, replace: bool) -> std::result::Result<(Change, Count), String> {
    let mut out = Change { glyph: glyph.to_string(), layers: Vec::new() };
    let taken: Vec<_> = found.places.iter().filter(|p| p.takes(replace)).collect();
    let count = Count { places: taken.len(), replaced: taken.iter().filter(|p| p.state == State::OtherShape).count() };
    for id in &found.layers {
        let Some(layer) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id)) else { continue };
        let (mut fitted, new) = planner.hung(layer, &found.places, replace);
        if new.is_empty() {
            continue;
        }
        let first_new = fitted.info.hints.len().saturating_sub(new.len());
        let fit = attach::fit_layer(font, &fitted).map_err(|e| e.to_string())?;
        if let Some(failed) = fit.and_then(|fit| fit.failed.into_iter().find(|f| f.hint >= first_new)) {
            return Err(failed.message);
        }
        out.layers.push((id.clone(), std::mem::take(&mut fitted.info.hints)));
    }
    Ok((out, count))
}

/// The entry of a glyph that stays as it is: why its first place without the shape has none.
fn kept(glyph: &str, found: &Found, replace: bool) -> Value {
    if let Group::NotPossible(why) = found.group {
        let detail = found.places.iter().find_map(|p| p.detail.as_deref());
        let mut out = json!({"glyph": glyph, "why": why.word(), "reason": why.reason()});
        if let (Some(detail), Some(o)) = (detail, out.as_object_mut()) {
            o.insert("detail".into(), json!(detail));
        }
        return out;
    }
    match found.places.iter().find_map(|p| p.left(glyph, replace)) {
        Some(mut entry) => {
            if let Some(o) = entry.as_object_mut() {
                o.remove("nodes");
                o.remove("side");
            }
            entry
        }
        None => json!({"glyph": glyph, "why": "has", "reason": "It has the shape already"}),
    }
}

fn add_shape(s: &mut Session, v: &Value) -> Result<Value> {
    add_within(s, v, MAX_PLACES_WORK)
}

fn add_within(s: &mut Session, v: &Value, limit: usize) -> Result<Value> {
    let p = Params::new("glyph.addShape", v)?;
    let font = s.font()?;
    let wanted = Wanted::parse(&p, font)?;
    let glyphs = p.opt_glyphs("glyphs", font)?.filter(|list| !list.is_empty()).ok_or_else(|| p.bad("name the glyphs in `glyphs`"))?;
    let replace = Replace::parse(&p, &glyphs)?;
    let mut planner = Planner::new(font, s.glyph_data()?, wanted);
    planner.work = limit;
    crate::work::plan(glyphs.len());
    let mut changes: Vec<Change> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut total = Count::default();
    for name in &glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
        let Some(glyph) = font.glyph(name) else { continue };
        let Some(found) = planner.look(glyph, true) else { continue };
        if planner.work == 0 {
            return Err(p.bad(format!("the work limit was reached at glyph `{name}`: name fewer glyphs")));
        }
        let skip = |why: &str, reason: &str| json!({"glyph": name, "why": why, "reason": reason});
        match change(font, name, &found, &planner, replace.takes(name)) {
            Err(why) => {
                skipped.push(skip("unfitted", &why));
                continue;
            }
            Ok((change, _)) if change.layers.is_empty() => {
                skipped.push(kept(name, &found, replace.takes(name)));
                continue;
            }
            Ok((change, count)) => {
                skipped.extend(found.places.iter().filter_map(|p| p.left(name, replace.takes(name))));
                changes.push(change);
                total.places += count.places;
                total.replaced += count.replaced;
            }
        }
        for mut entry in found.skipped {
            if let Some(o) = entry.as_object_mut() {
                o.insert("glyph".into(), json!(name));
            }
            skipped.push(entry);
        }
    }
    let changed: Vec<String> = changes.iter().map(|c| c.glyph.clone()).collect();
    if !changes.is_empty() {
        s.edit("Add Shape", |font| {
            for change in changes {
                let mut glyph = font.glyph_mut(&change.glyph)?;
                for (id, hints) in change.layers {
                    if let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == id) {
                        layer.info.hints = hints;
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"glyphs": changed, "places": total.places, "replaced": total.replaced, "skipped": skipped}))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::{Path, Shape};

    use super::*;

    /// A run that comes to the work limit in its second glyph leaves the first one alone too, and says where it was.
    #[test]
    fn a_run_past_the_work_limit_changes_nothing() {
        let mut font = Font::new("Work");
        font.add_glyph("_corner.one", Vec::new(), 0.0).unwrap();
        let line = |x: f64, y: f64| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line);
        let serif = Path::new(false, vec![line(0.0, 30.0), line(-30.0, 0.0), line(15.0, 0.0)]);
        font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(serif));
        for name in ["I", "H"] {
            font.glyph_mut(name).unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 80.0, 700.0)));
        }
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let v = json!({"shape": "_corner.one", "height": "baseline", "glyphs": ["I", "H"]});
        // The least that does for one glyph, and so not for two.
        let one = json!({"shape": "_corner.one", "height": "baseline", "glyphs": ["I"]});
        let least = (1..40).map(|k| 1usize << k).find(|&limit| add_within(&mut s, &one, limit).is_ok_and(|r| r["places"] == 2)).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        let before = s.doc().unwrap().font.clone();
        let short = (least / 2..=least).find(|&limit| add_within(&mut s, &one, limit).is_ok()).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        let e = add_within(&mut s, &v, short + 1).unwrap_err().to_string();
        assert!(e.contains("glyph `H`"), "{e}");
        assert_eq!(s.doc().unwrap().font.glyph("I").unwrap(), before.glyph("I").unwrap());
        assert_eq!(add_within(&mut s, &v, usize::MAX).unwrap()["places"], 4);
    }
}
