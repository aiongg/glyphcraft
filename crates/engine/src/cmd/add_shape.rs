//! `glyph.addShape`: hangs one corner shape or cap at the places [`super::shape_places`] finds, in many glyphs and every
//! master, as one undo step. With `replace` a drawing at such a place gives way first ([`super::replace_drawing`]).

use std::borrow::Cow;
use std::collections::HashSet;

use glyphcraft_hinting::{RemapReport, Renumbered};
use glyphcraft_model::{Glyph, Hint, LayerSide, Shape};
use serde_json::{Value, json};

use super::common::grid;
use super::replace_drawing::{Cleared, clear};
use super::shape_places::{Found, Group, MAX_PLACES_WORK, Place, Planner, State, Wanted};
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "glyph.addShape",
        "Add Shape",
        [],
        None,
        "{shape: name, height: \"baseline\" | \"xHeight\" | \"capHeight\" | \"ascender\" | \"descender\", side?: \"left\" | \"right\" | \"both\" (default both; corner shapes only), glyphs: [names], layer?: master id (default: every master), source?: name, replace?: bool | [names]} hangs the corner glyph (_corner.) or cap glyph (_cap.) `shape` at every free place `glyph.shapePlaces` finds in `glyphs` with the same parameters, in every master, intermediate layers included, as one undo step. Every named glyph gets it, also one of another kind than `source`. A corner shape is mirrored where the corner is a mirrored one, and turns with the level edge. The shape has the size, and a cap also Fit and the side it is aligned to, that `source` gives it in each master where it uses it; else a corner shape is unscaled, and a cap is aligned to both sides with Fit on. A place where the shape hangs already stays as it is. replace: another corner shape or cap at the place gives way, and so does a serif or a stroke end that is only drawn there (default false; a list names the glyphs of `glyphs` where they do); a cap covers two corners and goes as a whole. A drawing leaves the path in every layer, and the side of the stem and the level edge run on to their corner; a PostScript hint on its nodes keeps its place as a number, and TrueType instructions and shapes on them go. A drawing stays where the shape would not fit afterwards, where one of its nodes is locked, where the side of the stem is curved, where it does not begin at the same node in every layer, and where another layer would no longer match, as with `layer`. The nodes in the reply are those after the change. `skipped` lists what is left alone: glyphs that are locked or have no place for the shape, single places of a changed glyph (with `nodes` and `side`), and layers built differently from the glyph's first drawn master. A run that would take too much work is refused, and nothing changes → {glyphs: [names of changed glyphs], places: count, replaced: count of places where a shape or a drawing gave way, skipped: [{glyph, nodes?: [[shape, node]], side?, layer?, why, reason, detail?}]}",
        has_doc,
        add_shape
    )]
}

/// Which glyphs give up what is at the place: the parameter `replace`.
pub(super) enum Replace {
    All(bool),
    These(HashSet<String>),
}

impl Replace {
    /// `glyphs` are the glyphs the command names.
    pub fn parse(p: &Params, glyphs: &[String]) -> Result<Replace> {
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

    pub fn takes(&self, glyph: &str) -> bool {
        match self {
            Replace::All(all) => *all,
            Replace::These(names) => names.contains(glyph),
        }
    }
}

/// The new hints of a layer, and its shapes where a drawing gave way.
struct NewLayer {
    id: String,
    shapes: Option<Vec<Shape>>,
    hints: Vec<Hint>,
}

struct Change {
    glyph: String,
    layers: Vec<NewLayer>,
    /// What became of the hints of the layers with new shapes.
    report: RemapReport,
}

/// How many places of a glyph take the shape, and in how many of them another one or a drawing gives way.
#[derive(Default)]
struct Count {
    places: usize,
    replaced: usize,
}

/// The layers of `glyph` with the shape at the places of `found`; `Err` says why it cannot be fitted. `gave_way`: the places
/// that had a drawing, when `glyph` is without them already.
fn change(
    glyph: &Glyph,
    found: &Found,
    planner: &Planner<'_>,
    replace: bool,
    gave_way: Option<&HashSet<usize>>,
) -> std::result::Result<(Change, Count), String> {
    let mut out = Change { glyph: glyph.name.clone(), layers: Vec::new(), report: RemapReport::default() };
    let taken: Vec<_> = found.places.iter().enumerate().filter(|(_, p)| p.takes(replace)).collect();
    let gives_way = |(i, p): &&(usize, &Place)| p.state == State::OtherShape || gave_way.is_some_and(|places| places.contains(i));
    let count = Count { places: taken.len(), replaced: taken.iter().filter(gives_way).count() };
    for id in &found.layers {
        let Some(layer) = glyph.layers.iter().find(|l| l.id == *id) else { continue };
        let (mut fitted, new) = planner.hung(layer, &found.places, replace);
        if new.is_empty() && gave_way.is_none() {
            continue;
        }
        let first_new = fitted.info.hints.len().saturating_sub(new.len());
        if let Some((_, message)) = planner.unfitted(layer, &fitted, first_new).into_iter().next() {
            return Err(message);
        }
        let shapes = gave_way.is_some().then(|| std::mem::take(&mut fitted.shapes));
        out.layers.push(NewLayer { id: id.clone(), shapes, hints: std::mem::take(&mut fitted.info.hints) });
    }
    Ok((out, count))
}

/// The entry of a glyph that stays as it is: what its first place without the shape says, or where none is possible the first
/// one with the reason of the glyph.
fn kept(glyph: &str, found: &Found, replace: bool) -> Value {
    let speaks = |p: &&Place| match (found.group, &p.state) {
        (Group::NotPossible(why), State::No(of_place, _)) => *of_place == why,
        _ => true,
    };
    match (found.places.iter().filter(speaks).find_map(|p| p.left(glyph, replace)), found.group) {
        (Some(mut entry), _) => {
            if let Some(o) = entry.as_object_mut() {
                o.remove("nodes");
                o.remove("side");
            }
            entry
        }
        (None, Group::NotPossible(why)) => json!({"glyph": glyph, "why": why.word(), "reason": why.reason()}),
        (None, _) => json!({"glyph": glyph, "why": "has", "reason": "It has the shape already"}),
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
        let Some(mut found) = planner.look(glyph, true) else { continue };
        let mut glyph: Cow<'_, Glyph> = Cow::Borrowed(glyph);
        let mut gave_way = None;
        let mut report = RemapReport::default();
        if replace.takes(name)
            && planner.work > 0
            && let Some(cleared) = clear(&mut planner, grid(font), &glyph, &mut found)
        {
            let Cleared { glyph: plain, found: after, gave_way: places, report: hints } = cleared;
            (glyph, found, gave_way, report) = (Cow::Owned(plain), after, Some(places), hints);
        }
        if planner.work == 0 {
            return Err(p.bad(format!("the work limit was reached at glyph `{name}`: name fewer glyphs")));
        }
        let skip = |why: &str, reason: &str| json!({"glyph": name, "why": why, "reason": reason});
        match change(&glyph, &found, &planner, replace.takes(name), gave_way.as_ref()) {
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
                changes.push(Change { report, ..change });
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
        let renumbered = s.edit("Add Shape", |font| {
            let mut out = Renumbered::default();
            for change in changes {
                let mut glyph = font.glyph_mut(&change.glyph)?;
                for new in change.layers {
                    let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == new.id) else { continue };
                    if let Some(shapes) = new.shapes {
                        out.insert(&change.glyph, &new.id, LayerSide::Foreground);
                        layer.shapes = shapes;
                    }
                    layer.info.hints = new.hints;
                }
                out.report.removed.extend(change.report.removed);
                out.report.unlinked += change.report.unlinked;
                out.report.moved += change.report.moved;
            }
            Ok(out)
        })?;
        s.hints_renumbered(renumbered);
    }
    Ok(json!({"glyphs": changed, "places": total.places, "replaced": total.replaced, "skipped": skipped}))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::{Font, Path};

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
