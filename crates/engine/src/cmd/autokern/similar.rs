//! `kerning.similarGlyphs`: the glyphs whose side has the shape of one glyph's, by the measure of
//! `kerning.buildGroups`.

use super::shapes::row_difference;
use super::*;

pub(super) fn spec() -> CommandSpec {
    cmd!(
        query "kerning.similarGlyphs",
        "List Glyphs with a Similar Side",
        [],
        None,
        "{glyph: name, side: \"left\" | \"right\", maxDifference?: units (default 1.5% of the em), glyphs?: [names] (default: every exported letter and figure), masters?: [master ids] (default: every master; the largest difference counts), step?: units between profile samples (default 5), depth?: units each profile is clipped to, depthShare?: the same as a share of each master's x-height (give one of the two, default 0.4), limit?: units (tells at which heights a side differs by more than this)} the glyphs whose side differs from that of `glyph` by at most maxDifference, measured as kerning.buildGroups does. Lowercase is not compared with capitals and figures, nor one script without such heights with another, nor a side where an Arabic form joins the next letter with a free one, and a glyph that cannot be measured in some master is left out. None is similar where the depth is too small to tell sides apart → {glyphs: [{glyph, difference: units, group: the kerning group it is in on that side | null, masters?: [{master, edge, beyond: [[bottom, top]]}]}] (the most similar first), masters?: [{master, edge, depth}] (of `glyph`)}. `masters` comes with limit: edge is the x of the outermost point of the side between the measured heights, in the outline of an italic master slanted back; depth is how far inward from there the sides are compared; beyond are the heights where the glyph differs by more than limit",
        has_doc,
        similar_glyphs
    )
    .targets(&[TargetKind::Glyphs])
}

fn similar_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.similarGlyphs", v)?;
    let own = p.str("glyph")?.to_string();
    let side = match p.str("side")? {
        "left" => GroupSide::Left,
        "right" => GroupSide::Right,
        other => return Err(p.bad(format!("`side` must be \"left\" or \"right\", got `{other}`"))),
    };
    let step = opt_in(&p, "step", profile::MIN_PROFILE_STEP..=MAX_COORDINATE)?.unwrap_or(DEFAULT_STEP);
    let limit = opt_in(&p, "limit", 0.0..=MAX_COORDINATE)?;
    let (depth, share) = clipping(&p, GROUP_DEPTH_SHARE)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let most = allowed(&p, font)?;
    let glyph = font.glyph(&own).ok_or_else(|| p.bad(format!("there is no glyph `{own}`")))?;
    let kind = Kind::of(glyph, &data);
    let names = match p.opt_glyphs("glyphs", font)? {
        Some(names) => names,
        None => default_glyphs(font, &data),
    };
    let goes = |name: &str| font.glyph(name).is_some_and(|g| Kind::of(g, &data).goes_with(&kind, side));
    let alike = names.into_iter().filter(|name| *name != own && goes(name));
    let needs: Vec<(String, Kind)> = std::iter::once(own.clone()).chain(alike).map(|name| (name, kind.clone())).collect();
    let mut shapes = Vec::new();
    let masters = master_ids(&p, font)?;
    for id in &masters {
        shapes.push(Shapes::new(font, font.master(id)?, step, (depth, share), &needs).map_err(|e| p.bad(e))?);
    }
    let depths: Vec<f64> = shapes.iter().map(|one| one.depth).collect();
    // A large maxDifference asks for the differences of all glyphs. It says nothing of how deep one has to look for them.
    let finest = most.min(GROUP_DIFFERENCE * f64::from(font.units_per_em));
    let deep = depths.iter().all(|depth| tells_apart(*depth, finest));
    let measured = |name: &str| deep && shapes.iter().all(|one| one.unmeasured(name).is_none());
    let mut found: Vec<(f64, &str)> = Vec::new();
    if measured(&own) {
        let shape = Candidate::of(&shapes, &own, &kind, side);
        crate::work::plan(needs.len());
        for (name, _) in needs.iter().skip(1) {
            crate::work::check()?;
            crate::work::advance(1, "glyph profiles");
            if measured(name) {
                let far = difference(&shape, &Candidate::of(&shapes, name, &kind, side), &depths);
                if far <= most {
                    found.push((far, name.as_str()));
                }
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let row = |(far, name): (f64, &str)| {
        let group = font.glyph(name).and_then(|g| side.of(&g.kern_groups));
        let mut row = json!({ "glyph": name, "difference": (far * 100.0).round() / 100.0, "group": group });
        if let (Some(limit), Some(row)) = (limit, row.as_object_mut()) {
            let one = |(id, shapes): (&String, &Shapes)| {
                let edge = shapes.side(name, side).and_then(SideProfile::extreme);
                json!({ "master": id, "edge": edge, "beyond": beyond(shapes, (own.as_str(), name), (&kind, side), limit) })
            };
            row.insert("masters".into(), masters.iter().zip(&shapes).map(one).collect());
        }
        row
    };
    let mut reply = json!({ "glyphs": found.into_iter().map(row).collect::<Vec<Value>>() });
    if let (Some(_), Some(reply)) = (limit, reply.as_object_mut()) {
        let edges = masters.iter().zip(&shapes).filter_map(|(id, shapes)| {
            let edge = shapes.side(&own, side)?.extreme()?;
            Some(json!({ "master": id, "edge": edge, "depth": shapes.depth }))
        });
        reply.insert("masters".into(), edges.collect());
    }
    Ok(reply)
}

/// The heights, from the lowest up, where the `side` of the second glyph differs from that of the first by more than
/// `limit`. Both are of `kind`.
fn beyond(shapes: &Shapes, (own, other): (&str, &str), (kind, side): (&Kind, GroupSide), limit: f64) -> Vec<[f64; 2]> {
    let Some(profile) = shapes.side(own, side) else { return Vec::new() };
    let [a, b] = [own, other].map(|name| shapes.compared(name, kind, side));
    let mut out: Vec<[f64; 2]> = Vec::new();
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        if row_difference(a, b, shapes.depth).is_none_or(|far| far <= limit) {
            continue;
        }
        let (bottom, top) = (profile.height(i) - profile.step / 2.0, profile.height(i) + profile.step / 2.0);
        match out.last_mut() {
            Some([_, end]) if bottom - *end < profile.step / 2.0 => *end = top,
            _ => out.push([bottom, top]),
        }
    }
    out
}
