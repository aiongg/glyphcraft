//! The lock of a glyph, checked where a document's font is replaced: [`crate::Session::edit_renaming`] for every command,
//! and the review of a file another program changed. A command may refuse or leave out a locked glyph earlier, to say so
//! by name; whatever it forgets is refused here.
//!
//! A locked glyph keeps its drawing (layers and metrics keys) and its lock. It may be renamed, encoded, put in another
//! kerning group and removed; kerning is font data. Its components and metrics keys follow the glyphs an edit says it
//! renames, which is the same drawing; it is another one when they stay behind or when a glyph takes over a name they use.
//! Only an edit made as [`Lock::MayOpen`] takes a lock off: Lock Glyph itself, and going back to a whole earlier font.
//! Undo and redo put fonts back without an edit. What is taken from a file keeps the document's locks ([`keep`]).
//! Its components may move as far as the glyphs they show move the other way ([`held_in_place`]): it looks the same.
//!
//! A locked path stays as it is drawn under every command that changes drawings ([`path_rule`]); whatever a command forgets is
//! refused or skipped here too. Commands for the whole font, such as scaling it, change it like everything else.
//!
//! Alignment, first anchors and hint upkeep run after the check: the first two skip locked glyphs, and hint upkeep changes
//! only layers whose nodes the edit changed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::{Font, Glyph, HELD_KEY, Layer, LayerSide, Node, Path, Renamed, Shape, ShapeId, Transform, with_renamed_references};
use serde_json::{Value, json};

use crate::cmd::node::differs_from;
use crate::glyph_renames::GlyphRenames;

/// Most glyphs a warning names.
const MAX_NAMED: usize = 8;
/// How far apart two places are that are the same one, in units.
const SAME: f64 = 1e-4;
/// Stands for a glyph that is gone and whose name another one took. No glyph can have this name.
const GONE: &str = "\0";

/// Whether an edit may take the lock off a glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Stays,
    MayOpen,
    /// Images may name other files, with their crop and scale in the pixels of those: the drawing is the same one.
    Relinks,
}

/// Why a command leaves a glyph alone: a locked path would change (`path.lockPath`).
pub const LOCKED_PATH: &str = "a locked path would change: unlock it first";

/// What a command does about a locked path that it would change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathRule {
    /// It changes it: the command is not about drawing, such as one for the whole font.
    #[default]
    Changes,
    /// It is refused.
    Refuse,
    /// The glyph stays as it is and is listed in `skipped`.
    Skip,
}

/// The commands that change the drawing begin with one of these.
const DRAWS: [&str; 19] = [
    "path.",
    "transform.",
    "selection.",
    "filter.",
    "fitCurve.",
    "interpolation.",
    "edit.cut",
    "edit.delete",
    "edit.copyLayerToLayer",
    "edit.copyToAllMasters",
    "edit.pasteSpecial",
    "glyph.",
    "guide.sliceContours",
    "layers.reInterpolate",
    "plugin.runFilter",
    "cornerComponent.",
    "capComponent.",
    "segmentComponent.",
    "brush.",
];

/// What the command `id` with `params` does about locked paths. A command that passes over them by itself changes the rest of the
/// glyph; the rule is for whatever else would change one. Converting the kind of curves keeps the shape, so it is free to. So are
/// the commands that set the space beside a glyph: its whole drawing moves with the side it stands off from, locked or not.
pub fn path_rule(id: &str, params: &Value) -> PathRule {
    let free = matches!(id, "path.convertToCubic" | "path.convertToQuadratic" | "glyph.transformMetrics")
        || id.starts_with("glyph.updateMetrics")
        || params.get("ignoreLocks") == Some(&Value::Bool(true));
    if free || !DRAWS.iter().any(|start| id.starts_with(start)) {
        PathRule::Changes
    } else if params.get("glyph").is_some_and(|glyph| !glyph.is_null()) {
        PathRule::Refuse
    } else {
        PathRule::Skip
    }
}

/// The layers of a glyph that one run of a command changes in the same way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// One, or as many as it asks for by itself.
    #[default]
    Own,
    /// These, by their ids.
    Listed(Vec<String>),
    Every,
}

/// The layers that the command `id` with `params` changes alike. The commands that unite areas see to the locks of all of them by
/// themselves.
pub fn reach(id: &str, params: &Value) -> Reach {
    let list = || params.get("layers").and_then(Value::as_array).filter(|list| list.len() > 1);
    if id.starts_with("path.removeOverlap") || id.starts_with("transform.boolean") {
        Reach::Own
    } else if id.ends_with("AllMasters") || params.get("allMasters") == Some(&Value::Bool(true)) {
        Reach::Every
    } else {
        list().map_or(Reach::Own, |list| Reach::Listed(list.iter().filter_map(Value::as_str).map(str::to_string).collect()))
    }
}

/// Whether two of the layers that `reach` names were built alike and are not any more, where other paths are locked in the one than
/// in the other: the command passed over a path in one of them only.
fn came_apart(was: &Glyph, now: &Glyph, reach: &Reach) -> bool {
    let reached = |layer: &&Layer| match reach {
        Reach::Own => false,
        Reach::Listed(ids) => ids.contains(&layer.id),
        Reach::Every => layer.is_source_layer(),
    };
    let locked = |layer: &Layer| -> Vec<usize> {
        let on = |shape: &Shape| matches!(shape, Shape::Path(path) if path.info.locked);
        layer.shapes.iter().enumerate().filter(|(_, shape)| on(shape)).map(|(at, _)| at).collect()
    };
    let layers: Vec<(&Layer, Vec<usize>)> = was.layers.iter().filter(reached).map(|layer| (layer, locked(layer))).collect();
    if layers.iter().all(|(_, places)| places.is_empty()) {
        return false;
    }
    let after = |layer: &Layer| now.layers.iter().find(|now| now.id == layer.id);
    layers.iter().enumerate().any(|(at, (one, places))| {
        let alike = differs_from(one, false);
        let Some(alike_now) = after(one).map(|now| differs_from(now, false)) else { return false };
        let mut others = layers.iter().skip(at + 1).filter(|(_, other)| other != places);
        others.any(|(other, _)| alike(other).is_none() && after(other).is_some_and(|now| alike_now(now).is_some()))
    })
}

/// The glyphs of `next` in which a path that was locked in `before` is gone or drawn differently, on a layer that is still there, or
/// kept the layers of `reach` from changing alike. Only glyphs `next` no longer shares with `before` are looked into; none are under [`PathRule::Changes`].
pub fn changed_paths(next: &Font, before: &Font, rule: PathRule, reach: &Reach) -> Vec<String> {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if rule == PathRule::Changes || std::ptr::eq(new, old) {
        return Vec::new();
    }
    let changed = |now: &Glyph| -> Option<bool> {
        let was = before.glyph(&now.name).filter(|was| !std::ptr::eq(&***was, now))?;
        let redrawn = was.layers.iter().any(|was| {
            let now = now.layers.iter().find(|now| now.id == was.id);
            now.is_some_and(|now| [LayerSide::Foreground, LayerSide::Background].into_iter().any(|side| !keeps_locked(was, now, side)))
        });
        Some(redrawn || came_apart(was, now, reach))
    };
    new.iter().filter(|now| changed(now) == Some(true)).map(|now| now.name.clone()).collect()
}

/// Whether every path locked in `was` is drawn the same in `now`.
fn keeps_locked(was: &Layer, now: &Layer, side: LayerSide) -> bool {
    let paths = |layer| Layer::parts(layer, side).shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    let mut locked = paths(was).filter(|path| path.info.locked).peekable();
    if locked.peek().is_none() {
        return true;
    }
    let mut there: HashMap<ShapeId, Vec<&Path>> = HashMap::new();
    paths(now).for_each(|path| there.entry(path.id).or_default().push(path));
    locked.all(|was| there.get(&was.id).is_some_and(|there| there.iter().any(|now| drawn_alike(was, now))))
}

/// The names of the nodes count too, and the curves they move on between masters.
fn drawn_alike(a: &Path, b: &Path) -> bool {
    let drawn = |n: &Node| (n.x, n.y, n.kind, n.smooth, n.tangent);
    a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| drawn(a) == drawn(b) && a.info == b.info)
}

/// Why a command leaves a glyph alone: a layer that is locked as a whole (`layers.setLocked`) would change.
pub const LOCKED_LAYER: &str = "the master is locked: unlock it first";

/// Whether the command `id` with `params` passes over layer locks: what is done to the whole font or a whole master.
pub fn passes_layer_locks(id: &str, params: &Value) -> bool {
    id.starts_with("font.") || id.starts_with("master.") || id.starts_with("links.") || params.get("ignoreLocks") == Some(&Value::Bool(true))
}

/// The layers, by glyph and id, that are locked as a whole in `before`, stay locked in `next` and have another width, path,
/// component or anchor there.
pub fn changed_held(next: &Font, before: &Font) -> Vec<(String, String)> {
    if std::ptr::eq(next.glyphs.as_arcs(), before.glyphs.as_arcs()) {
        return Vec::new();
    }
    let mut changed = Vec::new();
    for now in next.glyphs.as_arcs() {
        let Some(was) = before.glyph(&now.name).filter(|was| !Arc::ptr_eq(was, now)) else { continue };
        for was in was.layers.iter().filter(|layer| layer.is_held()) {
            let Some(layer) = now.layers.iter().find(|layer| layer.id == was.id) else { continue };
            // Without its mark it was unlocked.
            if layer.info.user_data.get(HELD_KEY).is_some() && !same_drawing(was, layer) {
                changed.push((now.name.clone(), was.id.clone()));
            }
        }
    }
    changed
}

/// Why a command leaves a kept version alone: it can be looked at and copied from.
pub const KEPT_VERSION: &str = "a kept version can't be changed";

/// Whether the kept version `id` of a glyph is another in `next` than in `before`.
pub fn changes_version(next: &Font, before: &Font, id: &str) -> bool {
    next.glyphs.as_arcs().iter().any(|now| {
        let Some(was) = before.glyph(&now.name).filter(|was| !Arc::ptr_eq(was, now)) else { return false };
        let kept = |glyph: &Glyph| glyph.layers.iter().find(|layer| layer.id == id && layer.is_version()).cloned();
        kept(was).is_some_and(|was| kept(now).is_some_and(|now| now != was))
    })
}

fn same_drawing(a: &Layer, b: &Layer) -> bool {
    a.width == b.width
        && a.anchors.len() == b.anchors.len()
        && a.anchors.iter().zip(&b.anchors).all(|(a, b)| a.name == b.name && a.x == b.x && a.y == b.y)
        && a.shapes.len() == b.shapes.len()
        && a.shapes.iter().zip(&b.shapes).all(|pair| match pair {
            (Shape::Path(a), Shape::Path(b)) => drawn_alike(a, b),
            (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph && a.transform == b.transform,
            (a, b) => a == b,
        })
}

/// The `reply` of a command over several glyphs that left the glyphs `held` alone for a locked path: they are taken out of
/// `glyphs` and listed in `skipped`.
pub fn list_held(mut reply: Value, held: &[String], reason: &str) -> Value {
    let Some(map) = reply.as_object_mut().filter(|_| !held.is_empty()) else { return reply };
    if let Some(glyphs) = map.get_mut("glyphs").and_then(Value::as_array_mut) {
        glyphs.retain(|name| !name.as_str().is_some_and(|name| held.iter().any(|held| held == name)));
    }
    if let Some(skipped) = map.entry("skipped").or_insert_with(|| json!([])).as_array_mut() {
        skipped.extend(held.iter().map(|name| json!({"glyph": name, "reason": reason})));
    }
    reply
}

/// Finds what the glyphs of an edited font were before the edit.
pub struct Before<'a> {
    font: &'a Font,
    renames: Arc<[Renamed]>,
    /// The old name of each renamed glyph, by its new one.
    old_names: HashMap<String, String>,
    /// The names the renamed glyphs had.
    given_up: HashSet<String>,
}

impl<'a> Before<'a> {
    pub fn new(font: &'a Font, renames: &[Renamed]) -> Before<'a> {
        let pairs = GlyphRenames::of(renames).pairs();
        Before {
            font,
            old_names: pairs.iter().map(|r| (r.to.clone(), r.from.clone())).collect(),
            given_up: pairs.iter().map(|r| r.from.clone()).collect(),
            renames: pairs,
        }
    }

    /// The new name of each renamed glyph, by its old one.
    fn new_names(&self) -> HashMap<&str, &str> {
        self.renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect()
    }

    /// The glyph that is `name` now; `None` for a new one, also when it has the old name of a renamed one.
    pub fn glyph(&self, name: &str) -> Option<&'a Arc<Glyph>> {
        match self.old_names.get(name) {
            Some(old) => self.font.glyph(old),
            None if self.given_up.contains(name) => None,
            None => self.font.glyph(name),
        }
    }
}

/// The first glyph that is locked in `before` and that `next` may not have as it does, by its name in `before`.
/// `renames` are the renames between the two. Only glyphs `next` no longer shares with `before` are looked into.
pub fn broken(next: &Font, before: &Font, renames: &[Renamed], lock: Lock) -> Option<String> {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if std::ptr::eq(new, old) {
        return None;
    }
    let was = Before::new(before, renames);
    let mut names = was.new_names();
    names.extend(was.renames.iter().filter(|r| before.glyph(&r.to).is_some() && !was.given_up.contains(&r.to)).map(|r| (r.to.as_str(), GONE)));
    new.iter().enumerate().find_map(|(i, g)| {
        // The same glyph as before draws something else when what it uses has another name now.
        if old.get(i).is_some_and(|b| Arc::ptr_eq(b, g)) && (names.is_empty() || !g.info.locked) {
            return None;
        }
        let was = was.glyph(&g.name).filter(|was| was.info.locked)?;
        let followed = with_renamed_references(was, &names);
        let drawn = followed.as_ref().unwrap_or(was);
        let same = || {
            drawn.layers == g.layers
                || (lock == Lock::Relinks && without_links(&drawn.layers) == without_links(&g.layers))
                || held_in_place((before, was), &drawn.layers, (next, g))
        };
        let redrawn = drawn.info.metrics_keys != g.info.metrics_keys || !same();
        (redrawn || (lock != Lock::MayOpen && !g.info.locked)).then(|| was.name.clone())
    })
}

/// `layers` with nothing in their images that depends on the file behind them.
fn without_links(layers: &[Layer]) -> Vec<Layer> {
    let mut layers = layers.to_vec();
    for image in layers.iter_mut().flat_map(crate::assets::images_mut) {
        *image = glyphcraft_model::Image { id: image.id, alpha: image.alpha, locked: image.locked, ..Default::default() };
    }
    layers
}

/// Whether `now`, a glyph of `next`, differs from `was`, the same one in `before`, only in where its components stand, and
/// every layer still has the outline it had: `keepComposites` moves a component back by as much as the glyph it shows moved.
/// So one that shows nothing yet has to stay where it is. `followed` are the layers of `was` with the names that the glyphs
/// they show have now.
fn held_in_place((before, was): (&Font, &Glyph), followed: &[Layer], (next, now): (&Font, &Glyph)) -> bool {
    let at_origin = |layer: &Layer| {
        let mut layer = layer.clone();
        for shape in &mut layer.shapes {
            if let Shape::Component(part) = shape {
                match &mut part.transform {
                    Transform::Matrix([.., x, y]) => (*x, *y) = (0.0, 0.0),
                    Transform::Decomposed { pos, .. } => *pos = (0.0, 0.0),
                }
            }
        }
        layer
    };
    // What is drawn in a base later appears where its component stands.
    let moved_are_drawn = |old: &Layer, new: &Layer| {
        old.shapes.iter().zip(&new.shapes).filter(|(old, new)| old != new).all(|(_, shape)| {
            let alone = Layer { shapes: vec![shape.clone()], ..new.clone() };
            next.layer_outline_of(now, &alone).is_ok_and(|outline| !outline.elements().is_empty())
        })
    };
    was.layers.len() == now.layers.len()
        && was.layers.iter().zip(followed).zip(&now.layers).all(|((old, followed), new)| {
            followed == new
                || (at_origin(followed) == at_origin(new)
                    && moved_are_drawn(followed, new)
                    && before.layer_outline_of(was, old).ok().zip(next.layer_outline_of(now, new).ok()).is_some_and(|(a, b)| same_outline(&a, &b)))
        })
}

/// Whether two outlines have the same segments, but for what rounding does to a sum.
fn same_outline(a: &BezPath, b: &BezPath) -> bool {
    let near = |p: Point, q: Point| (p.x - q.x).abs() <= SAME && (p.y - q.y).abs() <= SAME;
    a.elements().len() == b.elements().len()
        && a.elements().iter().zip(b.elements()).all(|pair| match pair {
            (PathEl::MoveTo(p), PathEl::MoveTo(q)) | (PathEl::LineTo(p), PathEl::LineTo(q)) => near(*p, *q),
            (PathEl::QuadTo(p, r), PathEl::QuadTo(q, s)) => near(*p, *q) && near(*r, *s),
            (PathEl::CurveTo(p, r, t), PathEl::CurveTo(q, s, u)) => near(*p, *q) && near(*r, *s) && near(*t, *u),
            (PathEl::ClosePath, PathEl::ClosePath) => true,
            _ => false,
        })
}

/// Locks the glyphs of `next` again that are locked in `before` and whose lock a file took off, and returns the warning
/// that names them. A locked glyph that was left as it is follows the `renames`.
pub fn keep(next: &mut Font, before: &Font, renames: &[Renamed]) -> Option<String> {
    let was = Before::new(before, renames);
    let names = was.new_names();
    let mut opened: Vec<String> = Vec::new();
    let mut following = Vec::new();
    for g in next.glyphs.iter() {
        let Some(was) = was.glyph(&g.name).filter(|was| was.info.locked) else { continue };
        if !g.info.locked {
            opened.push(g.name.clone());
        }
        if let Some(followed) = with_renamed_references(was, &names)
            && was.layers == g.layers
            && was.info.metrics_keys == g.info.metrics_keys
        {
            following.push((g.name.clone(), followed));
        }
    }
    for (name, followed) in following {
        if let Ok(mut g) = next.glyph_mut(&name) {
            g.layers = followed.layers;
            g.info.metrics_keys = followed.info.metrics_keys.clone();
        }
    }
    for name in &opened {
        if let Ok(mut g) = next.glyph_mut(name) {
            g.info.locked = true;
        }
    }
    let named = opened.iter().take(MAX_NAMED).map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    match opened.len() {
        0 => None,
        1 => Some(format!("glyph {named} stays locked, though the file has it unlocked")),
        n if n > MAX_NAMED => Some(format!("{n} glyphs stay locked, though the file has them unlocked: {named} and others")),
        _ => Some(format!("glyphs {named} stay locked, though the file has them unlocked")),
    }
}
