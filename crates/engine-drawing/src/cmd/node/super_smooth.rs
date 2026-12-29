//! `path.toggleSuperSmooth` (`docs/spec/03a` § 8, Super-smooth nodes): marks nodes between two curves,
//! or a line and a curve, so that the outline passes them without a bump
//! (`glyphcraft_model::super_smooth`). No point moves: the place the outline takes is worked out
//! wherever the outline is used.

use glyphcraft_model::super_smooth::NoPlace;

use super::*;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.toggleSuperSmooth",
            "Toggle Super Smooth",
            [],
            Some("Alt+Shift+Return"),
            "{glyph: name, layer?: id, side?, points: [[shape, node]], on?: bool (default: the other state, per node), matchLayers?: bool} marks the on-curve nodes among the points that lie between two curves, or between a straight line and a curve, as super-smooth, or takes the mark away. Between two curves the outline then passes such a node where the curvature on both sides is equal, on the line between its two handles; beside a line the curve begins earlier on the line, by the length of the node's handle, which must continue the line. No point moves, and the font gets ordinary points. `matchLayers` makes the changes of this layer on the layers that match; a node that is in the asked state here stays as it is on them too. Every other node stays as it is and is listed in `refused` with the reason; it is an error when there is nothing else. `ordinary` lists marked nodes that are drawn as ordinary ones, because there is no place for them → {selection, refused?: [{point, why}], ordinary?: [{point, why}]}",
            has_doc,
            toggle
        )
        .targets(&[K::Layer, K::Points])
        .when("editView")
        .context(&["canvas.node"]),
    ]
}

/// What the command does to one path.
#[derive(Default)]
pub(super) struct Marks {
    /// The new state of each node that changes.
    pub(super) new: BTreeMap<usize, bool>,
    pub(super) refused: Vec<(usize, NoPlace)>,
}

pub(super) fn marks(path: &Path, nodes: &BTreeSet<usize>, on: Option<bool>) -> Marks {
    let mut out = Marks::default();
    for &i in nodes {
        let Some(node) = path.nodes.get(i).filter(|n| n.on_curve()) else { continue };
        let now = node.is_super_smooth();
        let wanted = on.unwrap_or(!now);
        if wanted == now {
            continue;
        }
        // Between a line and a curve the outline changes only where the line has room, so nothing is marked without.
        let why = if !wanted || path.joint(i).is_some() {
            None
        } else if !path.line_joint(i) {
            Some(NoPlace::NotBetweenCurves)
        } else {
            path.effective_place(i).err()
        };
        if let Some(why) = why {
            out.refused.push((i, why));
        } else {
            out.new.insert(i, wanted);
        }
    }
    out
}

pub(super) fn set(path: &mut Path, new: &BTreeMap<usize, bool>) {
    for (&i, &on) in new {
        if let Some(node) = path.nodes.get_mut(i) {
            node.set_super_smooth(on);
        }
    }
}

fn listed(list: &[((usize, usize), NoPlace)]) -> Value {
    list.iter().map(|((shape, node), why)| json!({"point": [shape, node], "why": why.message()})).collect()
}

fn toggle(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.toggleSuperSmooth", v)?;
    let t = Targets::parse(&p)?;
    let on = if p.get("on").is_some_and(|v| !v.is_null()) { Some(p.bool_or("on", false)?) } else { None };
    if t.points.is_empty() {
        return Err(p.bad("give `points`: the nodes to switch"));
    }
    // Settled on the edited layer and repeated on the others.
    let mut new: BTreeMap<usize, BTreeMap<usize, bool>> = BTreeMap::new();
    let (mut refused, mut ordinary) = (Vec::new(), Vec::new());
    let mut nodes = false;
    {
        let r = t.resolve(s.font()?)?;
        for (shape, set) in group(&t.points) {
            let Some(path) = r.parts.path(shape) else { continue };
            nodes |= set.iter().any(|&i| path.nodes.get(i).is_some_and(Node::on_curve));
            let marks = marks(path, &set, on);
            refused.extend(marks.refused.into_iter().map(|(i, why)| ((shape, i), why)));
            for &i in &set {
                let marked = path.nodes.get(i).is_some_and(|n| marks.new.get(&i).copied().unwrap_or(n.is_super_smooth()));
                if let (true, Err(why)) = (marked, path.effective_place(i)) {
                    ordinary.push(((shape, i), why));
                }
            }
            if !marks.new.is_empty() {
                new.insert(shape, marks.new);
            }
        }
    }
    if !nodes {
        return Err(p.bad("none of `points` is an on-curve node"));
    }
    if new.is_empty()
        && let Some((_, why)) = refused.first()
    {
        return Err(p.bad(why.message()));
    }
    let plan = Plan::of(s.font()?, &p, &t)?;
    let label = undo_label(&p, "Toggle Super Smooth");
    s.edit(&label, |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            for (&shape, new) in &new {
                if let Some(path) = parts.path_mut(shape) {
                    set(path, new);
                }
            }
            Ok(())
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                for (&shape, new) in &new {
                    set(matching::path_at(parts, shape)?, new);
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    let mut out = json!({ "selection": t.to_json() });
    for (key, list) in [("refused", &refused), ("ordinary", &ordinary)] {
        if !list.is_empty()
            && let Some(out) = out.as_object_mut()
        {
            out.insert(key.into(), listed(list));
        }
    }
    Ok(with_matched(out, plan))
}
