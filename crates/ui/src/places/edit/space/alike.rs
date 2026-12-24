//! Letters whose side looks like another's: those kerned with it, or the ones with the same shape there.

use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl};

use super::links::{Edge, Links};
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};

/// Heights a side is compared at, and the most letters compared and given.
const HEIGHTS: usize = 12;
const COMPARED: usize = 600;
const GIVEN: usize = 14;
/// How far two sides may differ on average, in parts of the em.
const LIKE: f64 = 0.012;

/// The side of `letter` as distances from its outermost point, at [`HEIGHTS`] heights between `low` and `high`; `None`
/// where the letter has nothing.
fn profile(letter: &Drawn, side: Side, (low, high): (f64, f64)) -> [Option<f64>; HEIGHTS] {
    let mut out = [None; HEIGHTS];
    let Some(bounds) = letter.bounds else { return out };
    let edge = if side == Side::Left { bounds.x0 } else { bounds.x1 };
    let step = (high - low) / HEIGHTS as f64;
    let mut at = |x0: f64, y0: f64, x1: f64, y1: f64| {
        for (i, slot) in out.iter_mut().enumerate() {
            let y = low + (i as f64 + 0.5) * step;
            if (y0 <= y) == (y1 <= y) {
                continue;
            }
            let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
            let far = if side == Side::Left { x - edge } else { edge - x };
            *slot = Some(slot.map_or(far, |old: f64| old.min(far)));
        }
    };
    lines(&letter.outline, |a, b| at(a.0, a.1, b.0, b.1));
    out
}

fn lines(path: &BezPath, mut each: impl FnMut((f64, f64), (f64, f64))) {
    let (mut start, mut last) = ((0.0, 0.0), (0.0, 0.0));
    craft::behavior::kurbo::flatten(path, 4.0, |el| match el {
        PathEl::MoveTo(p) => {
            start = (p.x, p.y);
            last = start;
        }
        PathEl::LineTo(p) => {
            each(last, (p.x, p.y));
            last = (p.x, p.y);
        }
        PathEl::ClosePath => {
            each(last, start);
            last = start;
        }
        _ => {}
    });
}

/// How much two sides differ on average; a height only one of them has counts as a tenth of the em.
fn unlike(a: &[Option<f64>; HEIGHTS], b: &[Option<f64>; HEIGHTS], em: f64) -> f64 {
    let far = em * 0.1;
    let one = |(a, b): (&Option<f64>, &Option<f64>)| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs().min(far),
        (None, None) => 0.0,
        _ => far,
    };
    a.iter().zip(b).map(one).sum::<f64>() / HEIGHTS as f64
}

/// The letters whose `side` looks like that of `name` and is not linked yet: its kerning group, else the ones of its
/// kind with the same shape there, most alike first.
pub fn alike(view: &View, links: &Links, name: &str, side: Side) -> Vec<Arc<str>> {
    let doc = &view.doc;
    let kin: Vec<Edge> = links.kin(name, side);
    let free = |n: &Arc<str>| **n != *name && links.of(n, side).is_none() && !kin.iter().any(|(k, s)| k == n && *s == side);
    let plain = |n: &str| doc.order.entry(n).is_some_and(|e| e.base == e.name);
    let group = |n: &str| {
        let glyph = doc.font.glyph(n)?;
        if side == Side::Left { glyph.kern_groups.left.clone() } else { glyph.kern_groups.right.clone() }
    };
    if let Some(own) = group(name) {
        let list = doc.order.entries.iter().filter(|e| e.base == e.name && group(&e.name).as_ref() == Some(&own));
        let list: Vec<Arc<str>> = list.map(|e| Arc::clone(&e.name)).filter(free).take(GIVEN).collect();
        if !list.is_empty() {
            return list;
        }
    }
    let Some(entry) = doc.order.entry(name) else { return Vec::new() };
    let Some(bounds) = view.get(name).bounds else { return Vec::new() };
    let span = (bounds.y0, bounds.y1);
    let own = profile(&view.get(name), side, span);
    let Some((_, range)) = doc.order.sections.iter().find(|(k, _)| *k == entry.kind.plain()) else { return Vec::new() };
    let mut found: Vec<(f64, Arc<str>)> = doc
        .order
        .entries
        .get(range.clone())
        .unwrap_or_default()
        .iter()
        .take(COMPARED)
        .filter(|e| plain(&e.name) && free(&e.name))
        .map(|e| (unlike(&own, &profile(&view.get(&e.name), side, span), view.em()), Arc::clone(&e.name)))
        .filter(|(d, _)| *d < LIKE * view.em())
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().take(GIVEN).map(|(_, n)| n).collect()
}
