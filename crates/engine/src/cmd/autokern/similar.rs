//! `kerning.similarGlyphs`: the glyphs whose side has the shape of one glyph's, by the measure of
//! `kerning.buildGroups`.

use super::*;

/// Clipping depth of the comparison by default, as a share of the master's x-height. At
/// [`GROUP_DEPTH_SHARE`] a serif covers most of the depth, and stems of other letters count as alike.
const SHARE: f64 = 0.4;

pub(super) fn spec() -> CommandSpec {
    cmd!(
        query "kerning.similarGlyphs",
        "List Glyphs with a Similar Side",
        [],
        None,
        "{glyph: name, side: \"left\" | \"right\", maxDifference: units, glyphs?: [names] (default: every exported letter and figure), masters?: [master ids] (default: every master; the largest difference counts), step?: units between profile samples (default 5), depth?: units each profile is clipped to, depthShare?: the same as a share of each master's x-height (give one of the two, default 0.4), limit?: units (tells at which heights a side differs by more than this)} the glyphs whose side differs from that of `glyph` by at most maxDifference, measured as kerning.buildGroups does. Lowercase is not compared with capitals and figures, and a glyph that cannot be measured in some master is left out → {glyphs: [{glyph, difference: units, group: the kerning group it is in on that side | null, masters?: [{master, edge, beyond: [[bottom, top]]}]}] (the most similar first), masters?: [{master, edge, depth}] (of `glyph`)}. `masters` comes with limit: edge is the x of the outermost point of the side between the measured heights, in the outline of an italic master slanted back; depth is how far inward from there the sides are compared; beyond are the heights where the glyph differs by more than limit",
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
    let most = opt_in(&p, "maxDifference", 0.0..=MAX_COORDINATE)?.ok_or_else(|| p.bad("`maxDifference` is required"))?;
    let step = opt_in(&p, "step", profile::MIN_PROFILE_STEP..=MAX_COORDINATE)?.unwrap_or(DEFAULT_STEP);
    let limit = opt_in(&p, "limit", 0.0..=MAX_COORDINATE)?;
    let (depth, share) = clipping(&p, SHARE)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let glyph = font.glyph(&own).ok_or_else(|| p.bad(format!("there is no glyph `{own}`")))?;
    let band = band_of(glyph, &data);
    let names = match p.opt_glyphs("glyphs", font)? {
        Some(names) => names,
        None => default_glyphs(font, &data),
    };
    let alike = names.into_iter().filter(|name| *name != own && font.glyph(name).is_some_and(|g| band_of(g, &data) == band));
    let needs: Vec<(String, usize)> = std::iter::once(own.clone()).chain(alike).map(|name| (name, band)).collect();
    let mut kits = Vec::new();
    let masters = master_ids(&p, font)?;
    for id in &masters {
        kits.push(Kit::new(font, font.master(id)?, Some(step), depth, share, &needs, false).map_err(|e| p.bad(e))?);
    }
    let depths: Vec<f64> = kits.iter().map(|k| k.depth).collect();
    let measured = |name: &str| kits.iter().all(|k| k.clipped(name, band).is_ok());
    let mut found: Vec<(f64, &str)> = Vec::new();
    if measured(&own) {
        let shape = Candidate::of(&kits, &own, band, side);
        crate::work::plan(needs.len());
        for (name, _) in needs.iter().skip(1) {
            crate::work::check()?;
            crate::work::advance(1, "glyph profiles");
            if measured(name) {
                let far = difference(&shape, &Candidate::of(&kits, name, band, side), &depths);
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
            let one = |(id, kit): (&String, &Kit)| {
                let edge = side_of(kit, name, band, side).and_then(SideProfile::extreme);
                json!({ "master": id, "edge": edge, "beyond": beyond(kit, (own.as_str(), name), (band, side), limit) })
            };
            row.insert("masters".into(), masters.iter().zip(&kits).map(one).collect());
        }
        row
    };
    let mut reply = json!({ "glyphs": found.into_iter().map(row).collect::<Vec<Value>>() });
    if let (Some(_), Some(reply)) = (limit, reply.as_object_mut()) {
        let edges = masters.iter().zip(&kits).filter_map(|(id, kit)| {
            let edge = side_of(kit, &own, band, side)?.extreme()?;
            Some(json!({ "master": id, "edge": edge, "depth": kit.depth }))
        });
        reply.insert("masters".into(), edges.collect());
    }
    Ok(reply)
}

/// The measured `side` of the glyph `name` over `band`.
fn side_of<'k>(kit: &'k Kit, name: &str, band: usize, side: GroupSide) -> Option<&'k SideProfile> {
    let ((left, right), _) = kit.clipped(name, band).ok()?;
    Some(if side == GroupSide::Left { left } else { right })
}

/// The heights, from the lowest up, where the `side` of the second glyph differs from that of the first by more than
/// `limit`.
fn beyond(kit: &Kit, (own, other): (&str, &str), (band, side): (usize, GroupSide), limit: f64) -> Vec<[f64; 2]> {
    let Some(profile) = side_of(kit, own, band, side) else { return Vec::new() };
    let kits = std::slice::from_ref(kit);
    let [a, b] = [own, other].map(|name| Candidate::of(kits, name, band, side).rows.into_iter().next().unwrap_or_default());
    let mut out: Vec<[f64; 2]> = Vec::new();
    for (i, (a, (b, _))) in a.into_iter().zip(b).enumerate() {
        if row_difference(a, b, kit.depth).is_none_or(|far| far <= limit) {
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
