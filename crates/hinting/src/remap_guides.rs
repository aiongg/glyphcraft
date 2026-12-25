//! Power-guide links kept on their nodes after an edit, in the same undo step.
//!
//! A local guide's links are followed on their own layer side, a global guide's in the named
//! glyph's foreground layer for the guide's master. A node is found again by the steps of
//! [`crate::remap`]; a link whose node is gone, or whose glyph is removed, is dropped and
//! reported. A guide whose links the command itself set is left as it set them, and so are the
//! local guides of a side it put in with its drawing ([`Renumbered::insert_guided`]).
//!
//! The links of a master's metric lines and zones are followed as a global guide's are, and
//! their metric indices follow the font's metric list.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_model::guide_data::{self, Link, MetricLine};
use glyphcraft_model::{Font, Glyph, Guide, LayerSide, Master, Shape};

use crate::remap::{RemapReport, Renumbered, ShapeNode, changed_from, node_moves};

type Moves = BTreeMap<ShapeNode, Option<ShapeNode>>;

/// One side of a layer: its shapes and guides before the edit, then after it.
type Side<'a> = (LayerSide, &'a [Shape], &'a [Shape], &'a [Guide], &'a [Guide]);

/// New link lists of a layer side's guides, by guide index.
struct SideEdit {
    glyph: usize,
    layer: usize,
    side: LayerSide,
    guides: Vec<(usize, Vec<Link>)>,
}

/// Follows the links of the guides of `new` from where their nodes are in `old`. `done` says which
/// glyphs the edit renamed and which sides got their guides with their drawing.
pub(crate) fn remap_guide_links(old: &Font, new: &mut Font, done: &Renumbered, report: &mut RemapReport) {
    remap_global(old, new, done, report);
    remap_local(old, new, done, report);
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

/// Where the metric at `i` of the old list is in the new one; `None` when it was removed. A definition
/// edited where it stands keeps its place.
fn metric_place(old: &Font, new: &Font, i: usize) -> Option<usize> {
    let was = old.metrics.get(i)?;
    if new.metrics.get(i) == Some(was) {
        return Some(i);
    }
    new.metrics.iter().position(|d| d == was).or_else(|| (old.metrics.len() == new.metrics.len()).then_some(i))
}

/// Keeps each metric line's links with its metric when the font's metric list changes; the links
/// of a removed metric go with it. A definition edited where it stands keeps its links. `done` says
/// which glyphs the edit renamed.
pub(crate) fn renumber_line_links(old: &Font, new: &mut Font, done: &Renumbered) {
    if Arc::ptr_eq(&old.metrics, &new.metrics) {
        return;
    }
    let names = done.names_after();
    let place = |i: usize| metric_place(old, new, i);
    let mut edits = Vec::new();
    for (mi, master) in new.masters.iter().enumerate() {
        let links = guide_data::line_links(master);
        // Links the command itself set are left as it set them.
        if links.is_empty() || !old.masters.iter().any(|m| m.id == master.id && line_links_renamed(m, &names) == links) {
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
enum Holder {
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

/// Whether the links of `guide`, at index `k` of its list, are the ones it had before the edit
/// (`old` is that list then). A guide found whole is carried; one that is wholly equal to a
/// guide of another list (`elsewhere`) came from there, as when layers trade places.
fn carried(old: &[Guide], guide: &Guide, k: usize, elsewhere: impl FnOnce() -> bool) -> bool {
    old.get(k) == Some(guide) || old.contains(guide) || (!elsewhere() && old.get(k).is_some_and(|o| guide_data::links(o) == guide_data::links(guide)))
}

/// `links` moved by `moves` (keyed by the nodes `mine` picks), repeats dropped; how many went.
/// `None` when none moves.
fn moved(links: &[Link], mine: impl Fn(&Link) -> bool, moves: &Moves) -> Option<(Vec<Link>, usize)> {
    if !links.iter().any(|l| mine(l) && moves.contains_key(&(l.shape, l.node))) {
        return None;
    }
    let mut gone = 0;
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(links.len());
    for link in links {
        let mut link = link.clone();
        if mine(&link)
            && let Some(after) = moves.get(&(link.shape, link.node))
        {
            let Some((shape, node)) = *after else {
                gone += 1;
                continue;
            };
            (link.shape, link.node) = (shape, node);
        }
        if seen.insert(link.clone()) {
            out.push(link);
        }
    }
    Some((out, gone))
}

fn count(n: usize) -> String {
    if n == 1 { "1 link".to_string() } else { format!("{n} links") }
}

fn side_guides(glyph: &Glyph) -> impl Iterator<Item = &[Guide]> {
    glyph.layers.iter().flat_map(|l| std::iter::once(l.info.guides.as_slice()).chain(l.info.background.as_ref().map(|b| b.guides.as_slice())))
}

fn remap_local(old: &Font, new: &mut Font, done: &Renumbered, report: &mut RemapReport) {
    let mut edits = Vec::new();
    for (i, g) in new.glyphs.as_arcs().iter().enumerate() {
        let Some(prev) = changed_from(old, i, g, done) else { continue };
        for (li, layer) in g.layers.iter().enumerate() {
            let Some(was) = prev.layers.iter().find(|l| l.id == layer.id) else { continue };
            let back = layer.info.background.as_ref().zip(was.info.background.as_ref());
            let sides: [Option<Side<'_>>; 2] = [
                Some((
                    LayerSide::Foreground,
                    was.shapes.as_slice(),
                    layer.shapes.as_slice(),
                    was.info.guides.as_slice(),
                    layer.info.guides.as_slice(),
                )),
                back.map(|(now, was)| {
                    (LayerSide::Background, was.shapes.as_slice(), now.shapes.as_slice(), was.guides.as_slice(), now.guides.as_slice())
                }),
            ];
            for (side, old_shapes, new_shapes, old_guides, new_guides) in sides.into_iter().flatten() {
                if done.has_own_guides(&g.name, &layer.id, side) {
                    continue;
                }
                let held: Vec<(usize, Vec<Link>)> = new_guides
                    .iter()
                    .enumerate()
                    .map(|(k, guide)| (k, guide, guide_data::links(guide)))
                    .filter(|(k, guide, links)| {
                        !links.is_empty() && carried(old_guides, guide, *k, || side_guides(prev).any(|list| list.contains(guide)))
                    })
                    .map(|(k, _, links)| (k, links))
                    .collect();
                let wanted: BTreeSet<ShapeNode> =
                    held.iter().flat_map(|(_, links)| links).filter(|l| l.glyph.is_none()).map(|l| (l.shape, l.node)).collect();
                if wanted.is_empty() {
                    continue;
                }
                let moves = node_moves(old_shapes, new_shapes, &wanted);
                let mut guides = Vec::new();
                for (k, links) in held {
                    let Some((links, gone)) = moved(&links, |l| l.glyph.is_none(), &moves) else { continue };
                    if gone > 0 {
                        let place = if side == LayerSide::Background { "background of layer" } else { "layer" };
                        report.removed.push(format!(
                            "glyph `{}`, {place} `{}`: {} of power guide {k} removed: the node is gone",
                            g.name,
                            layer.id,
                            count(gone)
                        ));
                    }
                    guides.push((k, links));
                }
                if !guides.is_empty() {
                    edits.push(SideEdit { glyph: i, layer: li, side, guides });
                }
            }
        }
    }
    for edit in edits {
        let Some(mut glyph) = new.glyphs.get_mut_at(edit.glyph) else { continue };
        let Some(layer) = glyph.layers.get_mut(edit.layer) else { continue };
        let list = match edit.side {
            LayerSide::Foreground => &mut layer.info.guides,
            LayerSide::Background => match layer.info.background.as_mut() {
                Some(b) => &mut b.guides,
                None => continue,
            },
        };
        for (k, links) in edit.guides {
            if let Some(guide) = list.get_mut(k) {
                // No longer than the list just read, so storing it cannot fail.
                let _ = guide_data::set_links(guide, &links);
            }
        }
    }
}

/// What the guides and lines of one master (by index) are linked to.
type MasterLinks = (usize, Vec<(Holder, Vec<Link>)>);

fn remap_global(old: &Font, new: &mut Font, done: &Renumbered, report: &mut RemapReport) {
    // What the edited links are compared with, under the names and metric places the edit gave them: a link that
    // only followed a rename still has the node indices from before the edit.
    let names = done.names_after();
    let had_guides: Vec<Cow<'_, [Guide]>> = old.masters.iter().map(|m| guides_renamed(m, &names)).collect();
    // Per master: the new links of its guides and lines.
    let mut edits: Vec<MasterLinks> = Vec::new();
    for (mi, master) in new.masters.iter().enumerate() {
        let Some((at, before)) = old.masters.iter().enumerate().find(|(_, m)| m.id == master.id) else { continue };
        let Some(before_guides) = had_guides.get(at) else { continue };
        let mut held: Vec<(Holder, Vec<Link>)> = master
            .guides
            .iter()
            .enumerate()
            .map(|(k, guide)| (k, guide, guide_data::links(guide)))
            .filter(|(k, guide, links)| {
                !links.is_empty()
                    && carried(before_guides, guide, *k, || had_guides.iter().enumerate().any(|(i, list)| i != at && list.contains(guide)))
            })
            .map(|(k, _, links)| (Holder::Guide(k), links))
            .collect();
        let lines = by_line(guide_data::line_links(master));
        if !lines.is_empty() {
            let placed = |(line, link): (MetricLine, Link)| {
                let metric = if Arc::ptr_eq(&old.metrics, &new.metrics) { line.metric } else { metric_place(old, new, line.metric)? };
                Some((MetricLine { metric, zone: line.zone }, link))
            };
            let had = by_line(line_links_renamed(before, &names).into_iter().filter_map(placed).collect());
            held.extend(lines.into_iter().filter(|(line, links)| had.get(line) == Some(links)).map(|(line, links)| (Holder::Line(line), links)));
        }
        // The linked nodes of each named glyph.
        let mut wanted: BTreeMap<&str, BTreeSet<ShapeNode>> = BTreeMap::new();
        for link in held.iter().flat_map(|(_, links)| links) {
            if let Some(name) = &link.glyph {
                wanted.entry(name.as_str()).or_default().insert((link.shape, link.node));
            }
        }
        // Per glyph that changed: where its linked nodes went; `None` for a removed glyph.
        let mut changes: BTreeMap<&str, Option<Moves>> = BTreeMap::new();
        for (&name, nodes) in &wanted {
            let Some(now) = new.glyph(name) else {
                if done.glyph_before(old, name).is_some() {
                    changes.insert(name, None);
                }
                continue;
            };
            let Some(was) = done.glyph_before(old, name) else { continue };
            if Arc::ptr_eq(was, now) {
                continue;
            }
            let layer = |g: &Glyph| g.layers.iter().position(|l| l.id == master.id);
            let Some(a) = layer(was).and_then(|i| was.layers.get(i)) else { continue };
            let Some(b) = layer(now).and_then(|i| now.layers.get(i)) else { continue };
            let moves = node_moves(&a.shapes, &b.shapes, nodes);
            if !moves.is_empty() {
                changes.insert(name, Some(moves));
            }
        }
        if changes.is_empty() {
            continue;
        }
        let mut lists = Vec::new();
        for (holder, links) in &held {
            let mut out = Vec::with_capacity(links.len());
            let mut seen = BTreeSet::new();
            let mut gone: BTreeMap<&str, usize> = BTreeMap::new();
            let mut changed = false;
            // One pass over the links, however many glyphs changed.
            for link in links {
                let mut link = link.clone();
                let change = link.glyph.as_deref().and_then(|name| changes.get_key_value(name));
                let after = match change {
                    None => None,
                    Some((_, None)) => Some(None),
                    Some((_, Some(moves))) => moves.get(&(link.shape, link.node)).copied(),
                };
                match (after, change) {
                    (Some(None), Some((name, _))) => {
                        *gone.entry(*name).or_default() += 1;
                        continue;
                    }
                    (Some(Some((shape, node))), _) => {
                        (link.shape, link.node) = (shape, node);
                        changed = true;
                    }
                    _ => {}
                }
                if seen.insert(link.clone()) {
                    out.push(link);
                }
            }
            for (name, gone) in &gone {
                let why = if changes.get(name).is_some_and(Option::is_some) { "the node is gone" } else { "the glyph is gone" };
                report.removed.push(format!(
                    "glyph `{name}`: {} of {} of master `{}` removed: {why}",
                    count(*gone),
                    holder.describe(new),
                    new.master_label(master)
                ));
            }
            if changed || !gone.is_empty() {
                lists.push((*holder, out));
            }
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
