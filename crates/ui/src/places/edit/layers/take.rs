//! Taking a version back: the whole letter in every weight, or only the chosen points in the drawing one works on.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Layer, Path, Shape};
use serde_json::json;

use super::own::{SAVED, shown};
use super::special::{next_name, together};
use super::{PaneWords, batch, step};
use crate::places::PlaceCx;

/// Points of the drawing that a version has too.
pub struct Points {
    /// How many the person chose.
    count: usize,
    /// Those, and the handles that belong to them.
    all: BTreeSet<(usize, usize)>,
}

impl Points {
    /// What the button that takes them says.
    pub fn words(&self, words: &PaneWords) -> String {
        if self.count == 1 { words.use_point.as_str().to_string() } else { words.use_points.as_str().replace("{count}", &self.count.to_string()) }
    }
}

/// The font as the file has it, while a drawing of `glyph` differs there.
pub fn saved(cx: &mut PlaceCx<'_>, glyph: &Glyph) -> Option<Arc<Font>> {
    let saved = cx.saved_font()?;
    (!changed(&saved, glyph).is_empty()).then_some(saved)
}

/// What the font as the file has it is called.
pub fn saved_name<'a>(cx: &PlaceCx<'_>, words: &'a PaneWords) -> &'a str {
    if cx.is_as_opened() { words.as_opened.as_str() } else { words.saved.as_str() }
}

/// The drawings of `glyph` that are others in `saved`. Versions one kept since are none of them.
fn changed(saved: &Font, glyph: &Glyph) -> Vec<String> {
    let Some(was) = saved.glyph(&glyph.name) else { return Vec::new() };
    let other = |l: &&Layer| l.is_master_layer() && was.layer(&l.id).is_some_and(|w| w != *l);
    glyph.layers.iter().filter(other).map(|l| l.id.clone()).collect()
}

/// The points one chose, as far as the version `from` of the drawing `own` has the same ones: the letter is made of as many
/// shapes there, and those of the points have the same points. `None` when it has not, or nothing is chosen.
pub fn points(cx: &mut PlaceCx<'_>, glyph: &Glyph, own: &Layer, saved: Option<&Font>, from: &str) -> Option<Points> {
    if cx.old_window().view.edit_background {
        return None;
    }
    let font = Arc::clone(&cx.view.doc.font);
    // The points are those of the drawing on the canvas.
    if shown(&font, cx, glyph).is_none_or(|id| id != own.id && id != from) {
        return None;
    }
    let version = if from == SAVED { saved?.glyph(&glyph.name)?.layer(&own.id)? } else { glyph.layers.iter().find(|l| l.id == from)? };
    let selection = &cx.old_window().tools.selection;
    let path = |layer: &Layer, shape: usize| match layer.shapes.get(shape) {
        Some(Shape::Path(path)) => Some(path.clone()),
        _ => None,
    };
    let mut chosen: BTreeSet<(usize, usize)> = selection.points.iter().copied().collect();
    for shape in &selection.shapes {
        let nodes = path(own, *shape).map_or(0, |p| p.nodes.len());
        chosen.extend((0..nodes).map(|node| (*shape, node)));
    }
    if chosen.is_empty() || own.shapes.len() != version.shapes.len() {
        return None;
    }
    let mut all = chosen.clone();
    let shapes: BTreeSet<usize> = chosen.iter().map(|(shape, _)| *shape).collect();
    for shape in shapes {
        let (now, was) = (path(own, shape)?, path(version, shape)?);
        let same = now.closed == was.closed && now.nodes.len() == was.nodes.len() && now.nodes.iter().zip(&was.nodes).all(|(a, b)| a.kind == b.kind);
        if !same {
            return None;
        }
        for (_, node) in chosen.iter().filter(|(s, _)| *s == shape) {
            all.extend(handles(&now, *node).map(|handle| (shape, handle)));
        }
    }
    Some(Points { count: chosen.len(), all })
}

/// The handles beside a point on the curve; none for a handle.
fn handles(path: &Path, node: usize) -> impl Iterator<Item = usize> {
    let count = path.nodes.len();
    let on = path.nodes.get(node).is_some_and(|n| n.on_curve());
    let last = count.checked_sub(1);
    let before = node.checked_sub(1).or(last.filter(|_| path.closed));
    let after = node.checked_add(1).filter(|next| *next < count).or((path.closed && count > 0).then_some(0));
    let beside = [before, after].into_iter().flatten().filter(|_| on);
    beside.filter(|i| path.nodes.get(*i).is_some_and(|n| !n.on_curve())).collect::<Vec<_>>().into_iter()
}

/// Takes `points` of the version `from` into the drawing of `master`, and shows that.
pub fn some(cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, from: &str, points: &Points) {
    if from == SAVED {
        cx.run("file.revertGlyph", json!({ "glyphs": [glyph.name], "layers": [master], "points": points.all }));
        return;
    }
    cx.run("edit.copyLayerToLayer", json!({ "glyphs": [glyph.name], "from": from, "to": master, "points": points.all }));
    cx.run("layers.select", json!({ "glyphs": [glyph.name], "layer": master }));
}

/// Takes the version `from` as the letter, in every weight that has it. What the letter was becomes a version, except when it
/// goes back to the file.
pub fn all(cx: &mut PlaceCx<'_>, glyph: &Glyph, from: &str, words: &PaneWords) {
    if from == SAVED {
        if let Some(saved) = saved(cx, glyph) {
            cx.run("file.revertGlyph", json!({ "glyphs": [glyph.name], "layers": changed(&saved, glyph) }));
        }
        return;
    }
    let was = next_name(glyph, words);
    let one = |id: &String| step("layers.useAsMaster", json!({ "glyphs": [glyph.name], "layer": id, "name": was }));
    // The version goes to the end of its master's layers first: what the glyph was then comes right under the top.
    let last = |id: &String| {
        let master = &glyph.layers.iter().find(|l| l.id == *id)?.master;
        let under = glyph.layers.iter().filter(|l| l.master == *master && !l.is_master_layer()).count();
        Some(step("layers.reorder", json!({ "glyph": glyph.name, "layer": id, "toIndex": under.checked_sub(1)? })))
    };
    let ids = together(glyph, from);
    let steps = ids.iter().filter_map(last).chain(ids.iter().map(one)).collect();
    batch(cx, words.use_letter.as_str(), steps);
}

#[cfg(test)]
mod tests;
