//! Power-guide links kept on their nodes after an edit, in the same undo step.
//!
//! A local guide's links are followed on their own layer side, a global guide's in the named
//! glyph's foreground layer for the guide's master. A guide is compared with itself before the edit, and each of its links for
//! itself: one it had follows its node ([`crate::remap`]), one the edit gave it stands. A link whose node is gone, or whose glyph is
//! removed, is dropped and reported.
//!
//! The links of a master's metric lines and zones are followed as a global guide's are, and
//! their metric indices follow the font's metric list.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_model::guide_data::{self, Link, MetricLine};
use glyphcraft_model::{Font, Guide, Kept, Layer, LayerSide, Master, guides_before, master_guides_before};

use crate::remap::{Compare, RemapReport, Renumbered, SIDES};

/// Why a link goes whose glyph stays.
pub(crate) const NODE_GONE: &str = "the node is gone";

/// Where the node of a link is after an edit.
pub(crate) enum Went {
    /// Where it was, or the edit has nothing to do with it.
    Nowhere,
    To(usize, usize),
    Away,
}

/// Gives `link` the name its glyph has after the edit; `names` holds the renamed glyphs' new names by
/// their old ones ([`Renumbered::names_after`]).
fn rename(link: &mut Link, names: &HashMap<&str, &str>) {
    if let Some(name) = &mut link.glyph
        && let Some(now) = names.get(name.as_str())
    {
        *name = (*now).to_string();
    }
}

/// The global guides `master` had before the edit, their links under the glyphs' names after it.
fn guides_renamed<'a>(master: &'a Master, names: &HashMap<&str, &str>) -> Cow<'a, [Guide]> {
    let refers = |g: &Guide| guide_data::links(g).iter().any(|l| l.glyph.as_deref().is_some_and(|name| names.contains_key(name)));
    if names.is_empty() || !master.guides.iter().any(refers) {
        return Cow::Borrowed(&master.guides);
    }
    let mut guides = master.guides.to_vec();
    for guide in guides.iter_mut().filter(|g| refers(g)) {
        let mut links = guide_data::links(guide);
        links.iter_mut().for_each(|l| rename(l, names));
        // Only a name too long to store fails, and the edited guide has no link to that glyph either.
        let _ = guide_data::set_links(guide, &links);
    }
    Cow::Owned(guides)
}

/// The links the metric lines of `master` had before the edit, under the glyphs' names after it.
fn line_links_renamed(master: &Master, names: &HashMap<&str, &str>) -> Vec<(MetricLine, Link)> {
    let mut links = guide_data::line_links(master);
    links.iter_mut().for_each(|(_, l)| rename(l, names));
    links
}

/// Where the metric at `i` of the old list is in the new one; `None` when it was removed.
pub fn metric_place(old: &Font, new: &Font, i: usize) -> Option<usize> {
    old.metrics.get(i).and_then(|was| new.metrics.place(was.id))
}

/// Keeps each metric line's links with its metric when the font's metric list changes; the links
/// of a removed metric go with it. `done` says which glyphs the edit renamed.
pub(crate) fn renumber_line_links(old: &Font, new: &mut Font, done: &Renumbered) {
    if old.metrics.shares(&new.metrics) {
        return;
    }
    let names = done.names_after();
    let place = |i: usize| metric_place(old, new, i);
    let mut edits = Vec::new();
    for (mi, master) in new.masters.iter().enumerate() {
        let links = guide_data::line_links(master);
        // Links the command itself set are left as it set them.
        if links.is_empty()
            || done.has_lines_put_back(&master.id)
            || !old.masters.iter().any(|m| m.id == master.id && line_links_renamed(m, &names) == links)
        {
            continue;
        }
        let next: Vec<(MetricLine, Link)> =
            links.iter().filter_map(|(line, link)| place(line.metric).map(|metric| (MetricLine { metric, zone: line.zone }, link.clone()))).collect();
        if next != links {
            edits.push((mi, next));
        }
    }
    if edits.is_empty() {
        return;
    }
    let masters = Arc::make_mut(&mut new.masters);
    for (mi, links) in edits {
        if let Some(master) = masters.get_mut(mi) {
            // No longer than the list just read, so storing it cannot fail.
            let _ = guide_data::set_line_links(master, &links);
        }
    }
}

/// What holds a list of links that name their glyphs.
#[derive(Clone, Copy)]
pub(crate) enum Holder {
    /// The master's global guide of this index.
    Guide(usize),
    /// One of the master's metric lines or zones.
    Line(MetricLine),
}

impl Holder {
    fn describe(self, font: &Font) -> String {
        match self {
            Holder::Guide(k) => format!("power guide {k}"),
            Holder::Line(line) => {
                let kind = font.metrics.get(line.metric).map_or("metric", |d| d.name.as_deref().unwrap_or(&d.kind));
                format!("the {kind} {}", if line.zone { "zone" } else { "line" })
            }
        }
    }
}

/// The links of each metric line and zone.
fn by_line(links: Vec<(MetricLine, Link)>) -> BTreeMap<MetricLine, Vec<Link>> {
    let mut out: BTreeMap<MetricLine, Vec<Link>> = BTreeMap::new();
    for (line, link) in links {
        out.entry(line).or_default().push(link);
    }
    out
}

/// The links of a guide or line after an edit, `had` those before it: each that was there goes where `went` says its node is. What
/// is there twice then is there once. With them the links whose nodes went away; `None` when all stay as they are.
pub(crate) fn follow(links: &[Link], had: &[Link], went: impl Fn(&Link) -> Went) -> Option<(Vec<Link>, Vec<Link>)> {
    let all: BTreeSet<&Link> = had.iter().collect();
    // In a list as long as it was, another link at a place is one the edit wrote there.
    let was_there = |k: usize, link: &Link| if links.len() == had.len() { had.get(k) == Some(link) } else { all.contains(link) };
    let (mut out, mut gone, mut changed) = (Vec::with_capacity(links.len()), Vec::new(), false);
    let mut seen = BTreeSet::new();
    for (k, link) in links.iter().enumerate() {
        let after = if was_there(k, link) { went(link) } else { Went::Nowhere };
        let mut link = link.clone();
        match after {
            Went::Nowhere => {}
            Went::To(shape, node) => {
                changed |= (link.shape, link.node) != (shape, node);
                (link.shape, link.node) = (shape, node);
            }
            Went::Away => {
                gone.push(link);
                continue;
            }
        }
        if seen.insert(link.clone()) {
            out.push(link);
        }
    }
    (changed || !gone.is_empty()).then_some((out, gone))
}

/// Where the node that `link` names on `from` is on `to`.
pub(crate) fn went(kept: &Kept<'_>, link: &Link, from: LayerSide, to: LayerSide) -> Went {
    match kept.node(from, link.shape, link.node) {
        Some((side, shape, node)) if side == to => Went::To(shape, node),
        // A link that named no node before the edit stands.
        _ if kept.was_there(from, link.shape, link.node) => Went::Away,
        _ => Went::Nowhere,
    }
}

fn count(n: usize) -> String {
    if n == 1 { "1 link".to_string() } else { format!("{n} links") }
}

/// The message for links of the guide `guide` of a layer side that lost their nodes.
pub(crate) fn layer_links_gone(glyph: &str, layer: &Layer, side: LayerSide, guide: usize, gone: usize) -> String {
    let place = if !side.is_outline() { "background of layer" } else { "layer" };
    format!("glyph `{glyph}`, {place} `{}`: {} of power guide {guide} removed: {NODE_GONE}", layer.id, count(gone))
}

/// Reports the links `away` that `holder` of `master` lost, by glyph; `why` says for each glyph what became of it.
pub(crate) fn master_links_gone(
    font: &Font,
    master: &Master,
    holder: Holder,
    away: &[Link],
    why: impl Fn(&str) -> &'static str,
    report: &mut RemapReport,
) {
    let mut gone: BTreeMap<&str, usize> = BTreeMap::new();
    for link in away {
        *gone.entry(link.glyph.as_deref().unwrap_or_default()).or_default() += 1;
    }
    for (name, gone) in gone {
        report.removed.push(format!(
            "glyph `{name}`: {} of {} of master `{}` removed: {}",
            count(gone),
            holder.describe(font),
            font.master_label(master),
            why(name)
        ));
    }
}

fn guides(layer: &Layer, side: LayerSide) -> &[Guide] {
    layer.parts(side).guides
}

/// Whether a guide of the layer or of its background is linked to a node.
pub(crate) fn has_links(layer: &Layer) -> bool {
    SIDES.into_iter().flat_map(|side| guides(layer, side)).any(guide_data::is_power_guide)
}

/// `now` with the links of its own guides on the nodes they were on in `was`, the layer of glyph `glyph` before the edit; `None`
/// when all are.
pub(crate) fn follow_in_layer(was: &Layer, now: &Layer, kept: &Kept<'_>, glyph: &str, report: &mut RemapReport) -> Option<Layer> {
    let mut out: Option<Layer> = None;
    for (to, before) in SIDES.into_iter().zip(guides_before(was, now)) {
        for (k, (guide, there)) in guides(now, to).iter().zip(before).enumerate() {
            let Some((from, at)) = there else { continue };
            let links = guide_data::links(guide);
            if links.is_empty() {
                continue;
            }
            let had = guides(was, from).get(at).map(guide_data::links).unwrap_or_default();
            let local = |link: &Link| if link.glyph.is_none() { went(kept, link, from, to) } else { Went::Nowhere };
            let Some((links, gone)) = follow(&links, &had, local) else { continue };
            if !gone.is_empty() {
                report.removed.push(layer_links_gone(glyph, now, to, k, gone.len()));
            }
            let layer = out.get_or_insert_with(|| now.clone());
            let list = match to {
                LayerSide::Foreground => Some(&mut layer.info.guides),
                LayerSide::Background => layer.info.background.as_mut().map(|b| &mut b.guides),
                LayerSide::Mask | LayerSide::BackgroundMask => None,
            };
            if let Some(guide) = list.and_then(|list| list.get_mut(k)) {
                // No longer than the list just read, so storing it cannot fail.
                let _ = guide_data::set_links(guide, &links);
            }
        }
    }
    out
}

/// What an edit did to a glyph that global guides and metric lines are linked to.
enum Change<'a> {
    Removed,
    Drawn(Box<Kept<'a>>),
}

/// What the guides and lines of one master (by index) are linked to.
type MasterLinks = (usize, Vec<(Holder, Vec<Link>)>);

/// Keeps the links of the global guides and of the metric lines of `new` on the nodes they were on in `old`. `done` says which glyphs
/// the edit renamed.
pub(crate) fn follow_in_masters(old: &Font, new: &mut Font, done: &Renumbered, compare: Compare, report: &mut RemapReport) {
    // What the edited links are compared with, under the names and metric places the edit gave them: a link that
    // only followed a rename still has the node indices from before the edit.
    let names = done.names_after();
    // Per master: the new links of its guides and lines.
    let mut edits: Vec<MasterLinks> = Vec::new();
    for (mi, master) in new.masters.iter().enumerate() {
        let Some(before) = old.masters.iter().find(|m| m.id == master.id) else { continue };
        // Each with its links and those it had.
        let mut held: Vec<(Holder, Vec<Link>, Vec<Link>)> = Vec::new();
        if !done.is_put_back("", &master.id) && master.guides.iter().any(guide_data::is_power_guide) {
            let had = guides_renamed(before, &names);
            for (k, (guide, at)) in master.guides.iter().zip(master_guides_before(&before.guides, &master.guides)).enumerate() {
                let Some(was) = at.and_then(|at| had.get(at)) else { continue };
                held.push((Holder::Guide(k), guide_data::links(guide), guide_data::links(was)));
            }
        }
        let lines = if done.has_lines_put_back(&master.id) { BTreeMap::new() } else { by_line(guide_data::line_links(master)) };
        if !lines.is_empty() {
            let placed = |(line, link): (MetricLine, Link)| {
                let metric = if old.metrics.shares(&new.metrics) { line.metric } else { metric_place(old, new, line.metric)? };
                Some((MetricLine { metric, zone: line.zone }, link))
            };
            let mut had = by_line(line_links_renamed(before, &names).into_iter().filter_map(placed).collect());
            held.extend(lines.into_iter().filter_map(|(line, links)| Some((Holder::Line(line), links, had.remove(&line)?))));
        }
        let wanted: BTreeSet<&str> = held.iter().flat_map(|(_, links, _)| links).filter_map(|link| link.glyph.as_deref()).collect();
        let mut changes: HashMap<&str, Change<'_>> = HashMap::new();
        for name in wanted {
            let Some(was) = done.glyph_before(old, name) else { continue };
            let Some(now) = new.glyph(name) else {
                changes.insert(name, Change::Removed);
                continue;
            };
            if Arc::ptr_eq(was, now) {
                continue;
            }
            let there = was.layers.iter().find(|layer| layer.id == master.id).zip(now.layers.iter().find(|layer| layer.id == master.id));
            if let Some((was, now)) = there.filter(|(was, now)| !Kept::is_all(was, now)) {
                changes.insert(name, Change::Drawn(Box::new(compare(was, now))));
            }
        }
        if changes.is_empty() {
            continue;
        }
        let change = |link: &Link| link.glyph.as_deref().and_then(|name| changes.get(name));
        // Where the file has the node of a link that lost its own ([`crate::InFile`]).
        let in_file = |holder: Holder, link: &Link| match holder {
            Holder::Line(line) if !done.in_file.lines.is_empty() => done.in_file.lines.get(&(master.id.clone(), line, link.clone())).copied(),
            _ => None,
        };
        let mut lists = Vec::new();
        for (holder, links, had) in &held {
            let found = follow(links, had, |link| match change(link) {
                None => Went::Nowhere,
                Some(Change::Removed) => Went::Away,
                Some(Change::Drawn(kept)) => match went(kept, link, LayerSide::Foreground, LayerSide::Foreground) {
                    Went::Away => in_file(*holder, link).map_or(Went::Away, |(shape, node)| Went::To(shape, node)),
                    went => went,
                },
            });
            let Some((links, away)) = found else { continue };
            let why = |name: &str| if matches!(changes.get(name), Some(Change::Removed)) { "the glyph is gone" } else { NODE_GONE };
            master_links_gone(new, master, *holder, &away, why, report);
            lists.push((*holder, links));
        }
        if !lists.is_empty() {
            edits.push((mi, lists));
        }
    }
    if edits.is_empty() {
        return;
    }
    let masters = Arc::make_mut(&mut new.masters);
    for (mi, lists) in edits {
        let Some(master) = masters.get_mut(mi) else { continue };
        let mut lines = by_line(guide_data::line_links(master));
        let mut lines_changed = false;
        for (holder, links) in lists {
            match holder {
                Holder::Guide(k) => {
                    if let Some(guide) = master.guides.get_mut(k) {
                        // No longer than the list just read, so storing it cannot fail.
                        let _ = guide_data::set_links(guide, &links);
                    }
                }
                Holder::Line(line) => {
                    lines.insert(line, links);
                    lines_changed = true;
                }
            }
        }
        if lines_changed {
            let all: Vec<(MetricLine, Link)> = lines.into_iter().flat_map(|(line, links)| links.into_iter().map(move |l| (line, l))).collect();
            let _ = guide_data::set_line_links(master, &all);
        }
    }
}
