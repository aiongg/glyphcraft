//! Transform Each: every selected thing is scaled and turned about its own center, and moved, in one undo step.
//!
//! The things are the objects the align buttons move ([`align_units`]): a path with the paths inside it, a component, a
//! node with its handles, an anchor, a guide, an annotation. Every center is found before anything changes.

use super::*;

const ID: &str = "transform.each";

/// Most things one run transforms, over all layers.
const MAX_THINGS: usize = 10_000;

pub(super) fn spec() -> CommandSpec {
    cmd!(
        "transform.each",
        "Transform Each",
        [],
        None,
        "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], scaleX?: percent (default 100), scaleY?: percent (default scaleX), rotate?: degrees counter-clockwise (default 0), moveX?: number (default 0), moveY?: number (default 0), matchLayers?: bool} scales and turns each selected object about its own center and then moves it. Objects are those of transform.alignLeft, and a path always takes what lies inside it along; the center is that of the object's box, for a node, an anchor, a guide or an annotation the point itself, so that a node turns its handles. Without target lists, every shape of the layer. When one object is all that is drawn, the anchors go along with it. At most 10,000 objects over all layers. Where nothing is selected or the numbers change nothing, the font stays as it is and `message` says so; `freed` and `matchLayers` as for transform.alignLeft, `inexact` as for transform.mirrorHorizontal → {glyph, changed: count, message?, freed?: [{glyph, layer, components: [index]}], inexact?, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
        has_doc,
        each
    )
    .targets(ALIGN_TARGETS)
}

/// What happens to each thing: the map about its center, then the move.
fn asked(p: &Params) -> Result<(Affine, Vec2)> {
    let x = p.opt_f64("scaleX")?.unwrap_or(100.0);
    let y = p.opt_f64("scaleY")?.unwrap_or(x);
    if x.abs() > MAX_PERCENT || y.abs() > MAX_PERCENT {
        return Err(p.bad(format!("scale percentages must be within ±{MAX_PERCENT}")));
    }
    let lin = rotation(p.opt_f64("rotate")?.unwrap_or(0.0)) * Affine::scale_non_uniform(x / 100.0, y / 100.0);
    Ok((lin, Vec2::new(p.opt_f64("moveX")?.unwrap_or(0.0), p.opt_f64("moveY")?.unwrap_or(0.0))))
}

/// The things that `t` names, each with its map.
fn things(font: &Font, t: &Targets, (lin, shift): (Affine, Vec2), step: f64) -> Result<Vec<(Selection, Affine)>> {
    let r = t.resolve(font)?;
    let mut units = align_units(font, r.master, r.parts, &movable(t, r.parts, r.master)?, To::Glyph);
    let mut carried = BTreeSet::new();
    for sel in units.iter_mut().map(|unit| &mut unit.sel).filter(|sel| !sel.shapes.is_empty()) {
        sel.anchors = along(r.parts, sel);
        sel.stored_hints = takes_hints(r.parts, sel);
        carried.extend(sel.anchors.iter().copied());
    }
    // An anchor that goes along with the drawing is no thing of its own beside it.
    units.retain(|unit| !unit.sel.shapes.is_empty() || unit.sel.anchors.is_disjoint(&carried));
    let map = |unit: Unit| {
        let (center, sel) = (unit.bounds.center(), unit.sel);
        let m = Affine::translate(shift) * about(center, lin);
        // Components keep fractions, so they turn about the exact point.
        let rounded = !sel.points.is_empty() || !sel.anchors.is_empty() || sel.shapes.iter().any(|i| r.parts.path(*i).is_some());
        (sel, if rounded { quarter_on_grid(center, m, step) } else { m })
    };
    Ok(units.into_iter().map(map).collect())
}

fn each(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let t = Targets::parse(&p)?;
    let how = asked(&p)?;
    let (lin, shift) = how;
    let font = s.font()?;
    let step = grid(font);
    let changed = things(font, &t, how, step)?.len();
    let idle = |message: &str| json!({"glyph": t.glyph, "changed": 0, "message": message});
    if changed == 0 {
        return Ok(idle("Nothing is selected to transform."));
    }
    if lin == Affine::IDENTITY && shift == Vec2::ZERO {
        return Ok(idle("The numbers change nothing."));
    }
    let (plan, more) = matched(&p, font, &t, |t, r| movable(t, r.parts, r.master).map(|_| ()))?;
    let jobs: Vec<Targets> = std::iter::once(t.clone()).chain(more).collect();
    let mut all = 0usize;
    for t in &jobs {
        all = all.saturating_add(things(font, t, how, step)?.len());
        if all > MAX_THINGS {
            return Err(p.bad(format!("this would transform more than {MAX_THINGS} objects")));
        }
    }
    let data = s.glyph_data()?;
    let (inexact, freed) = s.edit_told("Transform Each", |font, told| {
        let (mut inexact, mut freed) = (Vec::new(), Vec::new());
        let mut relinks = mirror_attached::Relinks::default();
        for t in &jobs {
            let (things, layer, master, width) = {
                let r = t.resolve(font)?;
                crate::check_unlocked(r.glyph)?;
                (things(font, t, how, step)?, r.layer.id.clone(), r.master.id.clone(), r.layer.width)
            };
            let mirrored = t.edit_layer(font, |l| {
                let mut whole = BTreeSet::new();
                for (sel, m) in things.iter().filter(|(sel, _)| sel.global_guides.is_empty()) {
                    crate::work::check()?;
                    apply(&p, l, t.side, sel, *m, step)?;
                    whole.extend(whole_paths(l.parts(t.side), sel));
                }
                if !(mirror_attached::mirrors(lin) && t.side == LayerSide::Foreground) {
                    return Ok(mirror_attached::Mirrored::default());
                }
                mirror_attached::mirror(&p, l, &t.glyph, &whole, lin)
            })?;
            if !mirrored.turns.is_empty() {
                told.done.insert(&t.glyph, &layer, LayerSide::Foreground);
            }
            relink(font, &p, t, mirrored.turns, &mut relinks)?;
            // Together, so that the layer looks as this left it.
            let shapes = things.iter().flat_map(|(sel, _)| sel.shapes.iter().copied()).collect();
            freed.extend(leave_where_put(font, &data, t, &shapes)?);
            if !mirrored.inexact.is_empty() {
                inexact.push(json!({"glyph": t.glyph, "layer": layer, "hints": mirrored.inexact}));
            }
            for (i, m) in things.iter().flat_map(|(sel, m)| sel.global_guides.iter().map(move |i| (*i, *m))) {
                let masters = Arc::make_mut(&mut font.masters);
                let guide = masters.iter_mut().find(|x| x.id == master).and_then(|master| master.guides.get_mut(i));
                map_guide(&p, guide.ok_or_else(|| p.bad(format!("global guide {i} does not resolve")))?, m, Holder::Master, width)?;
            }
        }
        relinks.apply(font).map_err(|m| p.bad(m))?;
        Ok((inexact, freed))
    })?;
    let mut out = json!({"glyph": t.glyph, "changed": changed});
    if let Some(map) = out.as_object_mut().filter(|_| !inexact.is_empty()) {
        map.insert("inexact".into(), json!(inexact));
    }
    report_freed(&mut out, &freed);
    Ok(with_matched(out, plan))
}
