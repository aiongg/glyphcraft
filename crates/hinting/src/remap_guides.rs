//! Power-guide links kept on their nodes after an edit, in the same undo step.
//!
//! A local guide's links are followed on their own layer side, a global guide's in the named
//! glyph's foreground layer for the guide's master. A node is found again by the steps of
//! [`crate::remap`]; a link whose node is gone, or whose glyph is removed, is dropped and
//! reported. A guide whose links the command itself set is left as it set them.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_model::guide_data::{self, Link};
use glyphcraft_model::{Font, Glyph, Guide, LayerSide, Shape};

use crate::remap::{RemapReport, ShapeNode, changed_from, node_moves};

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

/// Follows the links of the guides of `new` from where their nodes are in `old`.
pub(crate) fn remap_guide_links(old: &Font, new: &mut Font, report: &mut RemapReport) {
    remap_global(old, new, report);
    remap_local(old, new, report);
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

fn remap_local(old: &Font, new: &mut Font, report: &mut RemapReport) {
    let mut edits = Vec::new();
    for (i, g) in new.glyphs.as_arcs().iter().enumerate() {
        let Some(prev) = changed_from(old, i, g) else { continue };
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

fn remap_global(old: &Font, new: &mut Font, report: &mut RemapReport) {
    // (master index, guide index, links).
    let mut edits: Vec<(usize, usize, Vec<Link>)> = Vec::new();
    for (mi, master) in new.masters.iter().enumerate() {
        let Some(before) = old.masters.iter().find(|m| m.id == master.id) else { continue };
        let held: Vec<(usize, Vec<Link>)> = master
            .guides
            .iter()
            .enumerate()
            .map(|(k, guide)| (k, guide, guide_data::links(guide)))
            .filter(|(k, guide, links)| {
                !links.is_empty() && carried(&before.guides, guide, *k, || old.masters.iter().any(|m| m.id != master.id && m.guides.contains(guide)))
            })
            .map(|(k, _, links)| (k, links))
            .collect();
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
            let Some(was) = old.glyph(name) else { continue };
            let Some(now) = new.glyph(name) else {
                changes.insert(name, None);
                continue;
            };
            if std::sync::Arc::ptr_eq(was, now) {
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
        for (k, links) in &held {
            let mut out = links.clone();
            let mut changed = false;
            for (name, change) in &changes {
                let mine = |l: &Link| l.glyph.as_deref() == Some(*name);
                match change {
                    None => {
                        let had = out.len();
                        out.retain(|l| !mine(l));
                        let gone = had - out.len();
                        if gone > 0 {
                            changed = true;
                            report.removed.push(format!(
                                "glyph `{name}`: {} of power guide {k} of master `{}` removed: the glyph is gone",
                                count(gone),
                                master.name
                            ));
                        }
                    }
                    Some(moves) => {
                        let Some((next, gone)) = moved(&out, mine, moves) else { continue };
                        out = next;
                        changed = true;
                        if gone > 0 {
                            report.removed.push(format!(
                                "glyph `{name}`: {} of power guide {k} of master `{}` removed: the node is gone",
                                count(gone),
                                master.name
                            ));
                        }
                    }
                }
            }
            if changed {
                edits.push((mi, *k, out));
            }
        }
    }
    if edits.is_empty() {
        return;
    }
    let masters = std::sync::Arc::make_mut(&mut new.masters);
    for (mi, k, links) in edits {
        if let Some(guide) = masters.get_mut(mi).and_then(|m| m.guides.get_mut(k)) {
            // No longer than the list just read, so storing it cannot fail.
            let _ = guide_data::set_links(guide, &links);
        }
    }
}
