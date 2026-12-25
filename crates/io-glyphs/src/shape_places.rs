//! What names a shape of a layer by its place, kept on that shape when the shapes change places.
//!
//! | Names a shape | Where |
//! |---|---|
//! | a corner, cap, segment or brush hint (and version 4's `Head`, which no source describes), in the first (and third) number of its points | the same layer side |
//! | a link of a power guide without a glyph | the same layer side |
//! | a link of a global guide, or of a metric line or zone | the named glyph's layer for the master |
//! | a stored selection | any layer of the glyph; moved as the first master's layer is |
//!
//! Stem hints and TrueType instructions count the paths alone, and no change here alters the order of
//! the paths among themselves. A place that names no shape stays as it is.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::fc_keys::STORED_SELECTIONS;
use glyphcraft_model::guide_data::{self, Link};
use glyphcraft_model::{Family, Font, Glyph, Guide, Hint, Shape};
use glyphcraft_plist::{Number, Str, Value};

/// The kinds of hint whose points count all shapes of the layer.
const SHAPE_HINTS: [&str; 5] = ["Corner", "Cap", "Segment", "Brush", "Head"];

/// By old place, where a shape is now: `None` for one that was left out.
struct Places(Vec<Option<usize>>);

impl Places {
    fn of(order: &[usize], before: usize) -> Self {
        let mut to = vec![None; before];
        for (new, old) in order.iter().enumerate() {
            if let Some(slot) = to.get_mut(*old) {
                *slot = Some(new);
            }
        }
        Places(to)
    }

    fn get(&self, old: usize) -> Option<usize> {
        self.0.get(old).copied().unwrap_or(Some(old))
    }
}

/// What named a shape that was left out, and is left out with it.
#[derive(Default)]
pub(crate) struct Gone {
    pub(crate) shapes: usize,
    hints: usize,
    links: usize,
}

impl Gone {
    /// One line per kind, for the loss report. The shapes are the caller's to name.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.hints > 0 {
            out.push(format!("corners, caps, segments and brushes on shapes that are left out ({})", self.hints));
        }
        if self.links > 0 {
            out.push(format!("guide links and stored selections of shapes that are left out ({})", self.links));
        }
        out
    }
}

/// The order that leaves out the shapes `out` says yes to, `None` when there is none.
pub(crate) fn without(shapes: &[Shape], out: impl Fn(&Shape) -> bool) -> Option<Vec<usize>> {
    shapes.iter().any(&out).then(|| shapes.iter().enumerate().filter(|(_, s)| !out(s)).map(|(i, _)| i).collect())
}

/// `font` with the paths of every layer before its other shapes, the order in which version 2's two
/// lists read back.
pub(crate) fn paths_first(font: &Font) -> Cow<'_, Font> {
    let order = |shapes: &[Shape]| -> Option<Vec<usize>> {
        let mut other = false;
        let sorted = shapes.iter().all(|s| {
            other |= !in_paths(s);
            !other || !in_paths(s)
        });
        let of = |paths: bool| shapes.iter().enumerate().filter(move |(_, s)| in_paths(s) == paths).map(|(i, _)| i);
        (!sorted).then(|| of(true).chain(of(false)).collect())
    };
    let mut out = Cow::Borrowed(font);
    if font.glyphs.iter().any(|g| changes(g, &order)) {
        arrange(out.to_mut(), order);
    }
    out
}

/// Whether version 2 has a shape in its list of paths.
pub(crate) fn in_paths(s: &Shape) -> bool {
    match s {
        Shape::Path(_) => true,
        Shape::Raw(r) => r.value.as_dict().is_some_and(|d| d.get("nodes").is_some()),
        Shape::Component(_) | Shape::Image(_) => false,
    }
}

fn changes(g: &Glyph, order: &impl Fn(&[Shape]) -> Option<Vec<usize>>) -> bool {
    g.layers.iter().any(|l| order(&l.shapes).is_some() || l.info.background.as_ref().is_some_and(|b| order(&b.shapes).is_some()))
}

/// Puts the shapes of each layer and background in the order `order` gives: their places now, in the
/// new order. A place it leaves out goes, and `None` changes nothing. Whatever names a shape by its
/// place follows it.
pub(crate) fn arrange(font: &mut Font, order: impl Fn(&[Shape]) -> Option<Vec<usize>>) -> Gone {
    let mut gone = Gone::default();
    let first = font.masters.first().map(|m| m.id.clone());
    // The foregrounds of the masters' layers, which the masters' own links are of.
    let mut moved: HashMap<(String, String), Places> = HashMap::new();
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| changes(g, &order)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let name = g.name.clone();
        let mut selections = None;
        for l in g.layers.iter_mut() {
            if let Some(places) = permute(&mut l.shapes, &order, &mut gone) {
                follow_hints(&mut l.info.hints, &places, &mut gone);
                follow_guides(&mut l.info.guides, &places, &mut gone);
                if Some(&l.id) == first.as_ref() {
                    selections = Some(Places(places.0.clone()));
                }
                if l.is_master_layer() {
                    moved.insert((name.clone(), l.id.clone()), places);
                }
            }
            if l.info.background.as_ref().is_some_and(|b| order(&b.shapes).is_some())
                && let Some(b) = l.info.background.as_mut()
                && let Some(places) = permute(&mut b.shapes, &order, &mut gone)
            {
                follow_hints(&mut b.hints, &places, &mut gone);
                follow_guides(&mut b.guides, &places, &mut gone);
            }
        }
        if let Some(places) = selections
            && g.info.user_data.get(STORED_SELECTIONS).is_some()
            && let Some(Value::Array(list)) = g.info.user_data.0.get_mut(STORED_SELECTIONS)
        {
            list.items.iter_mut().for_each(|entry| follow_selection(entry, &places, &mut gone));
        }
    }
    if moved.is_empty() {
        return gone;
    }
    let of = |glyph: Option<&str>, master: &str| moved.get(&(glyph?.to_string(), master.to_string()));
    let named = |link: &Link, master: &str| of(link.glyph.as_deref(), master).is_some();
    let changed = |m: &glyphcraft_model::Master| {
        let guides = m.guides.iter().any(|g| guide_data::links(g).iter().any(|l| named(l, &m.id)));
        guides || guide_data::line_links(m).iter().any(|(_, l)| named(l, &m.id))
    };
    if !font.masters.iter().any(changed) {
        return gone;
    }
    for m in Arc::make_mut(&mut font.masters) {
        let id = m.id.clone();
        for g in &mut m.guides {
            follow_links(g, |link| of(link.glyph.as_deref(), &id), &mut gone);
        }
        let links = guide_data::line_links(m);
        let mut next = Vec::with_capacity(links.len());
        for (line, link) in &links {
            match followed(link, of(link.glyph.as_deref(), &id)) {
                Some(link) => next.push((*line, link)),
                None => gone.links = gone.links.saturating_add(1),
            }
        }
        if next != links {
            // No longer than the list just read, so storing it cannot fail.
            let _ = guide_data::set_line_links(m, &next);
        }
    }
    gone
}

/// Reorders one list of shapes; where each went, `None` when nothing changed.
fn permute(shapes: &mut Vec<Shape>, order: impl Fn(&[Shape]) -> Option<Vec<usize>>, gone: &mut Gone) -> Option<Places> {
    let order = order(shapes)?;
    let before = shapes.len();
    let mut slots: Vec<Option<Shape>> = std::mem::take(shapes).into_iter().map(Some).collect();
    shapes.extend(order.iter().filter_map(|i| slots.get_mut(*i)?.take()));
    gone.shapes = gone.shapes.saturating_add(before.saturating_sub(shapes.len()));
    Some(Places::of(&order, before))
}

fn follow_hints(hints: &mut Vec<Hint>, places: &Places, gone: &mut Gone) {
    let before = hints.len();
    hints.retain_mut(|h| {
        if !matches!(h.family, Family::Glyphs | Family::Ufo) || !h.kind().is_some_and(|k| SHAPE_HINTS.contains(&k)) {
            return true;
        }
        let Value::Dict(d) = &mut h.value else { return true };
        let points = d.entries.iter_mut().filter(|(k, _)| matches!(k.as_str(), "origin" | "target" | "other1" | "other2"));
        points.map(|(_, v)| v).all(|v| follow_point(v, places))
    });
    gone.hints = gone.hints.saturating_add(before.saturating_sub(hints.len()));
}

/// Moves a point's shape numbers: `(shape, node)`, or `(shape, node, shape, node)` for the crossing of
/// two segments, as a list or as version 2's `"{shape, node}"`. `false` when a shape was left out.
fn follow_point(v: &mut Value, places: &Places) -> bool {
    match v {
        Value::Array(a) => {
            let Some(numbers) = a.items.iter().map(index).collect::<Option<Vec<_>>>() else { return true };
            let Some(next) = follow_numbers(&numbers, places) else { return false };
            for (item, (old, new)) in a.items.iter_mut().zip(numbers.iter().zip(&next)) {
                if old != new {
                    *item = index_value(*new);
                }
            }
            true
        }
        Value::String(s) => {
            let inner = s.as_str().trim().trim_start_matches('{').trim_end_matches('}');
            let Some(numbers) = inner.split(',').map(text_index).collect::<Option<Vec<_>>>() else { return true };
            let Some(next) = follow_numbers(&numbers, places) else { return false };
            if next != numbers {
                let next: Vec<f64> = next.iter().map(|n| *n as f64).collect();
                *v = Value::String(Str::new(crate::v2::braced(&next)));
            }
            true
        }
        _ => true,
    }
}

/// `None` when a shape among them was left out.
fn follow_numbers(numbers: &[usize], places: &Places) -> Option<Vec<usize>> {
    if !matches!(numbers.len(), 2 | 4) {
        return Some(numbers.to_vec());
    }
    numbers.iter().enumerate().map(|(i, n)| if i % 2 == 0 { places.get(*n) } else { Some(*n) }).collect()
}

/// A place, as a number or as text: what reads hints and stored selections takes both.
fn index(v: &Value) -> Option<usize> {
    match v {
        Value::String(s) => text_index(s.as_str()),
        _ => v.as_num().map(|n| n.as_f64()).and_then(whole),
    }
}

fn text_index(s: &str) -> Option<usize> {
    s.trim().parse().ok().and_then(whole)
}

/// A number that can be a place.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(f: f64) -> Option<usize> {
    (f >= 0.0 && f.fract() == 0.0 && f <= f64::from(u32::MAX)).then_some(f as usize)
}

fn index_value(i: usize) -> Value {
    Value::Number(Number::int(i64::try_from(i).unwrap_or(i64::MAX)))
}

fn follow_guides(guides: &mut [Guide], places: &Places, gone: &mut Gone) {
    for g in guides {
        follow_links(g, |link| link.glyph.is_none().then_some(places), gone);
    }
}

fn follow_links<'p>(g: &mut Guide, places: impl Fn(&Link) -> Option<&'p Places>, gone: &mut Gone) {
    let links = guide_data::links(g);
    let next: Vec<Link> = links.iter().filter_map(|l| followed(l, places(l))).collect();
    if next != links {
        gone.links = gone.links.saturating_add(links.len().saturating_sub(next.len()));
        // No longer than the list just read, so storing it cannot fail.
        let _ = guide_data::set_links(g, &next);
    }
}

fn followed(link: &Link, places: Option<&Places>) -> Option<Link> {
    let shape = places.map_or(Some(link.shape), |p| p.get(link.shape))?;
    Some(Link { shape, ..link.clone() })
}

/// Moves the shapes of a stored selection, `{nodes: [[shape, node]…], components: [shape…], …}`.
fn follow_selection(entry: &mut Value, places: &Places, gone: &mut Gone) {
    let Value::Dict(d) = entry else { return };
    for (key, list) in &mut d.entries {
        let of_nodes = key.as_str() == "nodes";
        let Value::Array(list) = list else { continue };
        if !of_nodes && key.as_str() != "components" {
            continue;
        }
        let before = list.items.len();
        list.items.retain_mut(|item| {
            if of_nodes {
                return follow_point(item, places);
            }
            let Some(old) = index(item) else { return true };
            match places.get(old) {
                Some(new) => {
                    if new != old {
                        *item = index_value(new);
                    }
                    true
                }
                None => false,
            }
        });
        gone.links = gone.links.saturating_add(before.saturating_sub(list.items.len()));
    }
}
