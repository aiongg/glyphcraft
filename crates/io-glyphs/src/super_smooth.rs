//! Super-smooth nodes ([`glyphcraft_model::super_smooth`]), which no version of the format has a
//! public key for: the file has an ordinary smooth node at the effective place, and in that node's
//! user data what gives the node back ([`glyphcraft_model::super_smooth_entry`]).
//!
//! Hints, corner components and links of guides name a node by its number, which stays the same, and
//! the points of its interpolation curves (`hoi`) move with it.
//!
//! Reading takes every entry out of the user data. One that the file no longer agrees with, since
//! another program changed the drawing, leaves the ordinary node the file has, and one warning
//! names the glyphs. A value that is not an entry stays user data, with a warning.

use std::borrow::Cow;

use glyphcraft_model::super_smooth_entry::{Entry, KEY};
use glyphcraft_model::{Font, Glyph, Layer, Node, Path, Shape};
use glyphcraft_plist::Value;

use crate::path_attributes::put;

/// Most glyphs a warning names.
const MAX_NAMED: usize = 20;

/// The paths of the layer's drawing and of its background.
fn paths(l: &Layer) -> impl Iterator<Item = &Path> {
    let behind = l.info.background.iter().flat_map(|b| b.shapes.iter());
    l.shapes.iter().chain(behind).filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })
}

/// Calls `f` with the paths `wanted` picks among those [`paths`] gives.
fn change_paths(l: &mut Layer, wanted: fn(&Path) -> bool, f: &mut dyn FnMut(&mut Path)) {
    let mut change = |shapes: &mut [Shape]| {
        for s in shapes {
            if let Shape::Path(p) = s
                && wanted(p)
            {
                f(p);
            }
        }
    };
    change(&mut l.shapes);
    // Writing through an empty box would allocate one.
    if l.info.background.is_some()
        && let Some(b) = l.info.background.as_mut()
    {
        change(&mut b.shapes);
    }
}

fn any_path(g: &Glyph, wanted: fn(&Path) -> bool) -> bool {
    g.layers.iter().any(|l| paths(l).any(wanted))
}

/// The document as written: the super-smooth nodes are at their effective places, with their entries.
pub(crate) fn with_entries(mut font: Cow<'_, Font>) -> Cow<'_, Font> {
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| any_path(g, Path::has_super_smooth)) {
            continue;
        }
        let Some(mut g) = font.to_mut().glyphs.get_mut_at(i) else { continue };
        for l in &mut g.layers {
            change_paths(l, Path::has_super_smooth, &mut |p| {
                let entries: Vec<(usize, Value)> = (0..p.nodes.len()).filter_map(|at| Some((at, Entry::of(p, at)?.to_value()?))).collect();
                *p = p.resolved().into_owned();
                for (at, entry) in entries {
                    if let Some(n) = p.nodes.get_mut(at) {
                        put(&mut n.info.user_data, KEY, entry);
                    }
                }
            });
        }
    }
    font
}

fn entry_value(n: &Node) -> Option<&Value> {
    n.info.stored().and_then(|i| i.user_data.get(KEY))
}

fn has_entry(p: &Path) -> bool {
    p.nodes.iter().any(|n| entry_value(n).is_some())
}

/// How many entries of a glyph did not give a node back.
#[derive(Default)]
struct Left {
    moved: usize,
    unread: usize,
}

fn take_from(p: &mut Path, left: &mut Left) {
    for at in 0..p.nodes.len() {
        let Some(value) = p.nodes.get(at).and_then(entry_value) else { continue };
        let Some(entry) = Entry::from_value(value) else {
            left.unread += 1;
            continue;
        };
        if let Some(n) = p.nodes.get_mut(at) {
            n.info.user_data.0.entries.retain(|(k, _)| k.as_str() != KEY);
            n.info.tidy();
        }
        if !entry.restore(p, at) {
            left.moved += 1;
        }
    }
}

/// Takes the entries out of the nodes' user data and makes their nodes super-smooth again.
pub(crate) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    let (mut moved, mut unread) = (Vec::new(), Vec::new());
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| any_path(g, has_entry)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let mut left = Left::default();
        for l in &mut g.layers {
            change_paths(l, has_entry, &mut |p| take_from(p, &mut left));
        }
        for (n, names) in [(left.moved, &mut moved), (left.unread, &mut unread)] {
            if n > 0 {
                names.push(format!("`{}` ({n})", g.name));
            }
        }
    }
    if let Some(list) = listed(&moved) {
        warnings.push(format!("super-smooth nodes whose curves another program changed were read as the ordinary nodes the file has: {list}"));
    }
    if let Some(list) = listed(&unread) {
        warnings.push(format!("`{KEY}` of a node does not hold a super-smooth node and stays user data: {list}"));
    }
}

/// The first [`MAX_NAMED`] of `names` and how many more there are; `None` for none.
fn listed(names: &[String]) -> Option<String> {
    let shown = names.get(..names.len().min(MAX_NAMED)).filter(|s| !s.is_empty())?;
    let more = names.len() - shown.len();
    Some(if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") })
}

#[cfg(test)]
mod tests;
