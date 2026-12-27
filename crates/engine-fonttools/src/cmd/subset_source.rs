//! `font.subset` on sources (M12.74): `.glyphs`, `.glyphspackage`, `.glyphcraft`, UFO and
//! designspace files, written back in their own format.
//!
//! The glyph set is chosen as on a compiled font ([`super::subset`]): glyph names, glyph
//! indices (positions in the glyph order), code points and text, with the bidi mirrors; then
//! `keep.exportFlags`, `keep.excludeGlyphs`, `goadb` and `keep.random` narrow it, or every glyph
//! when nothing else chose any. `.notdef` (when the source has one) and the closure follow: the
//! components of every layer of a kept glyph, and the corner, cap and brush glyphs its hints
//! name, repeated until nothing is added. The compiled font's layout closure has no counterpart:
//! glyphs that only feature rules reach are removed, with those rules.
//!
//! The removed glyphs leave every master and layer and the bitmap strikes; kerning pairs and contexts
//! that name one of them, or a kerning group no kept glyph is in, go; the other named groups lose
//! them and go when emptied; class entries and feature code are pruned as
//! [`super::subset_source_fea`] describes. Options that only shape the tables of a compiled font have no effect;
//! those that choose glyphs by index range or Font DICT, or set a container, are refused.
//! Native builds only: sources are read and written by path.

#[cfg(test)]
#[path = "subset_source_tests.rs"]
mod tests;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_model::{Font, KernPattern, Shape, SourceFormat, side_group};
use glyphcraft_tables::subset::{RandomShare, SubsetOptions};
use serde_json::{Map, Value, json};

use super::file_io::{self, OutputRequest};
use super::glyph_selector::{Roster, Rules, pick};
use super::subset_source_fea::Pruner;
use crate::params::Params;
use crate::{EngineError, Result};

/// Parameters that choose glyphs of a compiled font only; given (or switched on) for a source
/// they are refused.
const COMPILED_ONLY: [&str; 4] = ["retainGids", "recommendedGlyphs", "container", "zopfli"];

/// What chose the glyphs, read by [`super::subset`] before the input was known to be a source.
pub(super) struct Selection<'a> {
    pub options: &'a SubsetOptions,
    pub keep: Option<&'a Map<String, Value>>,
    pub random: Option<RandomShare>,
    pub goadb: Option<&'a BTreeSet<String>>,
}

/// Subsets the source at `input` and writes it in its own format.
pub(super) fn run(p: &Params<'_>, input: &Path, request: &OutputRequest, sel: &Selection<'_>) -> Result<Value> {
    use crate::io::SaveFormat;
    crate::cmd::stamp::Stamp::refuse(p, "a source")?;
    for key in COMPILED_ONLY {
        match p.get(key) {
            None | Some(Value::Bool(false)) => {}
            Some(_) => return Err(EngineError::Unsupported(format!("`{key}` applies to compiled fonts, not to a source"))),
        }
    }
    if let Some(keep) = sel.keep {
        for key in ["fd", "excludeFd"] {
            if keep.get(key).is_some_and(|v| !v.is_null()) {
                return Err(EngineError::Unsupported(format!("`keep.{key}` chooses Font DICTs of a compiled CFF font; a source has none")));
            }
        }
    }
    let (mut font, file_format) = crate::io::open_with_format(input, None)?;
    if file_format == SourceFormat::Binary {
        return Err(EngineError::Unsupported(format!("subsetting {}: give a compiled font file or a source", input.display())));
    }
    let output = file_io::output_path(input, request, ".subset", None)?;
    let format = SaveFormat::of_path(&output)
        .or_else(|| SaveFormat::of_source(file_format))
        .ok_or_else(|| EngineError::Io(format!("cannot tell which format to save {} in", output.display())))?;
    if format == SaveFormat::Designspace && !request.in_place {
        file_io::refuse_shared_ufos(input, &output)?;
    }

    let chosen = choose(p, &font, sel)?;
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let all: HashSet<String> = names.iter().cloned().collect();
    let removed: HashSet<String> = names.iter().enumerate().filter(|(i, _)| !chosen.kept.contains(i)).map(|(_, n)| n.clone()).collect();
    let report = prune(&mut font, &all, &removed);

    file_io::check_write(&output)?;
    if request.no_clobber && !request.in_place && glyphcraft_format::output::exists(&output) {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", output.display())));
    }
    let created = file_io::create_output_dir(request)?;
    let saved = crate::io::save(&font, &output, format);
    if saved.is_err() {
        file_io::remove_created(&created);
    }
    let saved = saved?;

    let retained: Vec<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    let mut warnings = report.warnings;
    let unread = font.kerning.context.iter().filter(|c| KernPattern::parse(&c.context).is_none()).count();
    if !removed.is_empty() && unread > 0 {
        warnings.push(format!(
            "{unread} {entries} not read",
            entries = glyphcraft_model::noun(
                unread,
                "contextual kerning entry is kept as it is; its contexts are",
                "contextual kerning entries are kept as they are; their contexts are"
            )
        ));
    }
    let mut out = json!({
        "output": output.display().to_string(),
        "format": format.name(),
        "glyphCount": retained.len(),
        "retained": retained,
        "removed": removed.len(),
        "kerningPairsRemoved": report.pairs_removed,
        "kerningContextsRemoved": report.contexts_removed,
        "groupsRemoved": report.groups_removed,
        "classesRemoved": report.classes_removed,
        "featureRulesRemoved": report.rules_removed,
        "missingGlyphs": chosen.missing_glyphs,
        "missingUnicodes": chosen.missing_unicodes.iter().map(|u| format!("U+{u:04X}")).collect::<Vec<_>>(),
        "warnings": warnings,
    });
    if !saved.losses.is_empty()
        && let Value::Object(map) = &mut out
    {
        map.insert("losses".into(), Value::Array(saved.losses));
    }
    Ok(out)
}

/// The glyphs a subset keeps, by position in the glyph order, and what was asked for but missing.
struct Chosen {
    kept: BTreeSet<usize>,
    missing_glyphs: Vec<String>,
    missing_unicodes: Vec<u32>,
}

fn choose(p: &Params<'_>, font: &Font, sel: &Selection<'_>) -> Result<Chosen> {
    let o = sel.options;
    if o.text.len() > glyphcraft_tables::limits::MAX_SUBSET_TEXT {
        return Err(p.bad(format!("`keep.text` is longer than {} bytes", glyphcraft_tables::limits::MAX_SUBSET_TEXT)));
    }
    let n = font.glyphs.len();
    let mut by_name: HashMap<&str, usize> = HashMap::with_capacity(n);
    let mut cmap: HashMap<u32, usize> = HashMap::new();
    for (i, g) in font.glyphs.iter().enumerate() {
        by_name.entry(g.name.as_str()).or_insert(i);
        for u in &g.unicodes {
            cmap.entry(*u).or_insert(i);
        }
    }

    let mut kept: BTreeSet<usize> = BTreeSet::new();
    let mut missing_glyphs = Vec::new();
    if o.all_glyphs {
        kept.extend(0..n);
    }
    for name in &o.glyphs {
        match by_name.get(name.as_str()) {
            Some(i) => {
                kept.insert(*i);
            }
            None => missing_glyphs.push(name.clone()),
        }
    }
    for g in &o.gids {
        match usize::try_from(*g).ok().filter(|g| *g < n) {
            Some(i) => {
                kept.insert(i);
            }
            None => missing_glyphs.push(g.to_string()),
        }
    }
    if !missing_glyphs.is_empty() && !o.ignore_missing_glyphs {
        return Err(p.bad(format!("the font has no glyph {}", missing_glyphs.join(", "))));
    }

    let mut unicodes: BTreeSet<u32> = o.text.chars().map(u32::from).collect();
    unicodes.extend(o.unicodes.iter().copied());
    if o.all_unicodes {
        unicodes.extend(cmap.keys().copied());
    }
    if o.bidi_closure {
        let mirrors: Vec<u32> = unicodes.iter().filter_map(|u| glyphcraft_tables::subset::mirror::mirrored(*u)).collect();
        unicodes.extend(mirrors);
    }
    kept.extend(unicodes.iter().filter_map(|u| cmap.get(u).copied()));
    for (s, _) in glyphcraft_model::effective_variation_sequences(font) {
        if unicodes.contains(&s.base) && (o.retain_all_variation_sequences || o.all_unicodes || unicodes.contains(&s.selector)) {
            kept.extend(by_name.get(s.glyph.as_str()).copied());
        }
    }
    let missing_unicodes: Vec<u32> = unicodes.iter().copied().filter(|u| !cmap.contains_key(u)).collect();
    if !missing_unicodes.is_empty() && !o.ignore_missing_unicodes {
        let list: Vec<String> = missing_unicodes.iter().map(|u| format!("U+{u:04X}")).collect();
        return Err(p.bad(format!("the font maps no glyph to {}", list.join(", "))));
    }

    let export_flags = match sel.keep.and_then(|k| k.get("exportFlags")) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(p.bad("`keep.exportFlags` must be true or false")),
    };
    let exclude = match sel.keep {
        Some(keep) => excluded(p, keep, font, &by_name)?,
        None => BTreeSet::new(),
    };
    if export_flags || !exclude.is_empty() || sel.goadb.is_some() || sel.random.is_some() {
        let everything = o.glyphs.is_empty() && o.gids.is_empty() && !o.all_glyphs && o.text.is_empty() && o.unicodes.is_empty() && !o.all_unicodes;
        if everything {
            kept.extend(0..n);
        }
        if export_flags {
            kept.retain(|i| font.glyphs.as_arcs().get(*i).is_some_and(|g| g.export));
        }
        kept.retain(|i| !exclude.contains(i));
        if let Some(listed) = sel.goadb {
            kept.retain(|i| font.glyphs.as_arcs().get(*i).is_some_and(|g| listed.contains(&g.name)));
        }
        if let Some(share) = sel.random {
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            let candidates: BTreeSet<u32> = kept.iter().filter_map(|i| u32::try_from(*i).ok()).collect();
            kept = glyphcraft_tables::subset::select::random_share(&candidates, share, &names).into_iter().map(|g| g as usize).collect();
        }
    }
    if o.notdef_glyph
        && let Some(i) = by_name.get(".notdef")
    {
        kept.insert(*i);
    }
    close_over_components(font, &by_name, &mut kept);
    Ok(Chosen { kept, missing_glyphs, missing_unicodes })
}

/// The glyphs `keep.excludeGlyphs` names; `.notdef` stays, as on a compiled font.
fn excluded(p: &Params<'_>, keep: &Map<String, Value>, font: &Font, by_name: &HashMap<&str, usize>) -> Result<BTreeSet<usize>> {
    let keep = Value::Object(keep.clone());
    let Some(list) = Params::new("font.subset", &keep)?.opt_strings("excludeGlyphs")? else { return Ok(BTreeSet::new()) };
    let roster = Roster::of_source(font, &list).map_err(|e| p.bad(e))?;
    let mut out = pick(p, "keep.excludeGlyphs", &roster, &list, Rules::REFUSE)?.glyphs;
    if let Some(i) = by_name.get(".notdef") {
        out.remove(i);
    }
    Ok(out)
}

/// Adds what kept glyphs draw with: components on every layer, and the glyphs that corner, cap
/// and brush hints name. Each glyph is visited once.
fn close_over_components(font: &Font, by_name: &HashMap<&str, usize>, kept: &mut BTreeSet<usize>) {
    let mut work: Vec<usize> = kept.iter().copied().collect();
    while let Some(i) = work.pop() {
        let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
        for layer in &glyph.layers {
            let components = layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
            let hinted = layer.info.hints.iter().filter_map(|h| h.value.as_dict()?.get("name")?.as_str());
            for name in components.chain(hinted) {
                if let Some(&j) = by_name.get(name)
                    && kept.insert(j)
                {
                    work.push(j);
                }
            }
        }
    }
}

/// What pruning removed besides the glyphs.
#[derive(Default)]
struct Report {
    pairs_removed: usize,
    contexts_removed: usize,
    groups_removed: Vec<String>,
    classes_removed: Vec<String>,
    rules_removed: usize,
    warnings: Vec<String>,
}

/// Removes the glyphs named in `removed` and everything that names them.
fn prune(font: &mut Font, all: &HashSet<String>, removed: &HashSet<String>) -> Report {
    let mut report = Report::default();
    if removed.is_empty() {
        return report;
    }
    font.glyphs.retain(|g| !removed.contains(&g.name));
    super::axis_refs::drop_ignored_of_glyphs(font, |name| removed.contains(name));
    font.forget_glyphs(|name| removed.contains(name));

    // A kerning group lives on as long as a kept glyph is in it, on any side.
    let groups: HashSet<&str> = font
        .glyphs
        .iter()
        .flat_map(|g| [&g.kern_groups.left, &g.kern_groups.right, &g.kern_groups.top, &g.kern_groups.bottom])
        .filter_map(|v| v.as_deref())
        .collect();
    let alive = |side: &str| match side_group(side) {
        Some(group) => groups.contains(group),
        None => !removed.contains(side),
    };
    let mut kerning = (*font.kerning).clone();
    for table in [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical] {
        for master in table.0.iter_mut() {
            for first in master.firsts.iter_mut() {
                let before = first.seconds.len();
                if alive(first.first.as_str()) {
                    first.seconds.retain(|(second, _)| alive(second.as_str()));
                } else {
                    first.seconds.clear();
                }
                report.pairs_removed += before - first.seconds.len();
            }
            master.firsts.retain(|f| !f.seconds.is_empty());
        }
        table.0.retain(|m| !m.firsts.is_empty());
    }
    // A context with a glyph or a group that is gone never applies.
    let contexts = kerning.context.len();
    kerning.context.retain(|c| KernPattern::parse(&c.context).is_none_or(|p| p.glyphs().all(&alive) && alive(p.first) && alive(p.second)));
    report.contexts_removed = contexts.saturating_sub(kerning.context.len());
    if kerning != *font.kerning {
        font.kerning = Arc::new(kerning);
    }

    if font.groups.iter().any(|g| g.members.iter().any(|m| removed.contains(m))) {
        let groups = Arc::make_mut(&mut font.groups);
        for group in groups.iter_mut() {
            let before = group.members.len();
            group.members.retain(|m| !removed.contains(m));
            if before > 0 && group.members.is_empty() {
                report.groups_removed.push(group.name.clone());
            }
        }
        groups.retain(|g| !(g.members.is_empty() && report.groups_removed.contains(&g.name)));
    }

    let mut pruner = Pruner::new(all, removed);
    let mut features = (*font.features).clone();
    features.classes.retain_mut(|c| match pruner.class_entry(&c.name, &c.code) {
        Some(code) => {
            c.code = code;
            true
        }
        None => false,
    });
    for snippet in features.prefixes.iter_mut().chain(features.features.iter_mut()) {
        snippet.code = pruner.code(&snippet.code);
    }
    if features != *font.features {
        font.features = Arc::new(features);
    }
    report.rules_removed = pruner.rules_removed;
    report.classes_removed = pruner.classes_removed;
    report.warnings = pruner.warnings;
    report
}
