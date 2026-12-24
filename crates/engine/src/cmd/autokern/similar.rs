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
        "{glyph: name, side: \"left\" | \"right\", maxDifference: units, glyphs?: [names] (default: every exported letter and figure), masters?: [master ids] (default: every master; the largest difference counts), step?: units between profile samples (default 5), depth?: units each profile is clipped to, depthShare?: the same as a share of each master's x-height (give one of the two, default 0.4)} the glyphs whose side differs from that of `glyph` by at most maxDifference, measured as kerning.buildGroups does. Lowercase is not compared with capitals and figures, and a glyph that cannot be measured in some master is left out → {glyphs: [{glyph, difference: units, group: the kerning group it is in on that side | null}] (the most similar first)}",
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
    for id in &master_ids(&p, font)? {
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
        json!({ "glyph": name, "difference": (far * 100.0).round() / 100.0, "group": group })
    };
    Ok(json!({ "glyphs": found.into_iter().map(row).collect::<Vec<Value>>() }))
}
