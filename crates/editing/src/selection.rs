//! The targets a command gets from a selection, and the upkeep that keeps a selection valid
//! (`docs/spec/03a` § 6; decision 0004: commands take explicit targets).

use std::collections::BTreeSet;

use glyphcraft_engine::params::TargetKind;
use glyphcraft_engine::{CommandSpec, Session};
use glyphcraft_tools::{Scene, Selection};
use serde_json::{Map, Value, json};

use crate::target::{EditTarget, SceneOptions, Target, resolve, scene};

/// Whether `spec`'s params doc names `param` among its parameters (not in its result, after `→`).
pub fn takes_param(spec: &CommandSpec, param: &str) -> bool {
    spec.params.split('→').next().is_some_and(|given| given.contains(param))
}

/// The parameter that says which layer of each glyph a command changes, when it changes the first master's layer
/// without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerParam {
    /// `layer?`: a layer id.
    Layer,
    /// `layers?`: a list of layer ids.
    Layers,
    /// `layer?: master id`: the id of the layer's master.
    LayerMaster,
    /// `master?`: the id of the layer's master.
    Master,
}

impl LayerParam {
    /// The parameter for layer `layer` of master `master`: its key and its value.
    pub fn entry(self, layer: &str, master: &str) -> (&'static str, Value) {
        match self {
            LayerParam::Layer => ("layer", json!(layer)),
            LayerParam::Layers => ("layers", json!([layer])),
            LayerParam::LayerMaster => ("layer", json!(master)),
            LayerParam::Master => ("master", json!(master)),
        }
    }
}

/// Which parameter of `spec` names the shown layer, read from its params doc: `layer?`, else `layers?` or `master?` when
/// its stated default is the first master. A command that acts on every master by default keeps that default, unless it
/// declares [`TargetKind::Layer`]; the All Masters forms take no such parameter.
pub fn layer_param(spec: &CommandSpec) -> Option<LayerParam> {
    let doc = spec.params.split('→').next().unwrap_or_default();
    if let Some(part) = param_doc(doc, "layer?") {
        let every = ["default: every", "default every", "default: all"].iter().any(|d| part.contains(d));
        if every && !spec.targets.contains(&TargetKind::Layer) {
            return None;
        }
        return Some(if part.starts_with("layer?: master id") { LayerParam::LayerMaster } else { LayerParam::Layer });
    }
    let first = |key: &str| param_doc(doc, key).is_some_and(|part| part.contains("default: the first master"));
    if first("layers?") {
        Some(LayerParam::Layers)
    } else if first("master?") {
        Some(LayerParam::Master)
    } else {
        None
    }
}

/// The part of params doc `doc` about the parameter `key` (`layer?`): from its name to the comma after it, commas inside
/// brackets left out.
fn param_doc<'d>(doc: &'d str, key: &str) -> Option<&'d str> {
    let at = doc.match_indices(key).find(|(i, _)| doc.get(..*i).and_then(|d| d.chars().next_back()).is_none_or(|c| !c.is_alphanumeric()))?.0;
    let rest = doc.get(at..)?;
    let mut depth = 0i32;
    for (i, c) in rest.char_indices() {
        match c {
            '(' | '[' | '{' => depth = depth.saturating_add(1),
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth <= 0 => return rest.get(..i),
            _ => {}
        }
    }
    Some(rest)
}

/// The target parameters of `spec` that `selection` supplies: `glyph`, `layer`, `side` while the background is
/// edited (when the command's params doc names `side`), and each list the command takes that the selection fills.
///
/// A command whose targets include `glyphs` but not `layer` gets the edited glyph as `glyphs`. Either way a command that
/// changes the first master's layer by default gets the shown layer ([`layer_param`]). A command that takes
/// `segments` but not `points` gets the selected segments ([`selected_segments`]); one that takes `shapes` but not
/// `points` also gets the paths whose on-curve nodes are all selected, which is what a selected path is.
pub fn selection_targets(scene: &Scene, selection: &Selection, spec: &CommandSpec) -> Map<String, Value> {
    let all = selection.targets(scene);
    let takes_points = spec.targets.contains(&TargetKind::Points);
    let mut m = Map::new();
    let copy = |m: &mut Map<String, Value>, key: &str| {
        if let Some(v) = all.get(key) {
            m.insert(key.into(), v.clone());
        }
    };
    for kind in spec.targets {
        match kind {
            TargetKind::Layer => {
                copy(&mut m, "glyph");
                copy(&mut m, "layer");
                if takes_param(spec, "side?") {
                    copy(&mut m, "side");
                }
            }
            TargetKind::Points => copy(&mut m, "points"),
            TargetKind::Segments if !takes_points => {
                let segments = selected_segments(scene, selection);
                if !segments.is_empty() {
                    m.insert("segments".into(), Value::Array(segments.iter().map(|&(s, n)| json!([s, n])).collect()));
                }
            }
            TargetKind::Shapes => {
                let mut shapes: BTreeSet<usize> = selection.shapes.clone();
                if !takes_points {
                    shapes.extend(selected_paths(scene, selection));
                }
                // Reversing acts on paths: with only components selected it takes every path, as with nothing selected.
                if spec.id.starts_with("path.reverseContours") {
                    shapes.retain(|&s| scene.path(s).is_some());
                }
                if !shapes.is_empty() {
                    m.insert("shapes".into(), Value::Array(shapes.iter().map(|&s| json!(s)).collect()));
                }
            }
            TargetKind::Anchors => copy(&mut m, "anchors"),
            TargetKind::Guides => copy(&mut m, "guides"),
            TargetKind::Annotations => copy(&mut m, "annotations"),
            _ => {}
        }
    }
    if spec.targets.contains(&TargetKind::Glyphs) && !m.contains_key("glyph") {
        m.insert("glyphs".into(), json!([scene.glyph]));
        if let Some(param) = layer_param(spec) {
            let (key, value) = param.entry(&scene.layer_id, &scene.layer.master);
            m.insert(key.into(), value);
        }
    }
    if spec.id == "cornerComponent.add" {
        let extra = selected_extra_nodes(scene, selection);
        if !extra.is_empty() {
            m.insert("extraNodes".into(), json!(extra));
        }
    }
    corner_targets(scene, selection, spec.id, &mut m);
    m
}

/// Where the selected extra nodes are, as `cornerComponent.add` takes them.
pub fn selected_extra_nodes(scene: &Scene, selection: &Selection) -> Vec<[f64; 2]> {
    let at = |&[s1, n1, s2, n2]: &[usize; 4]| glyphcraft_tools::extra_nodes::extra_node_at(&scene.layer, (s1, n1), (s2, n2));
    selection.intersections.iter().filter_map(at).map(|e| [e.at.x, e.at.y]).collect()
}

/// The selected attachments as the commands that act on them take them: `edit.delete` as `hints`, beside the other
/// lists; Copy and Cut as `corners`, `caps`, `segmentComponents` or `brushes` (one kind, corners first), alone; the two
/// mirrors as `corners`, alone. Copy takes attachments without their nodes, Cut refuses them rather than cutting the
/// whole layer, and the mirrors flip corners in place.
fn corner_targets(scene: &Scene, selection: &Selection, id: &str, m: &mut Map<String, Value>) {
    let hints: Vec<usize> = glyphcraft_tools::attachment::items(scene, selection)
        .into_iter()
        .filter_map(|item| match item {
            glyphcraft_tools::Item::Hint(i) => Some(i),
            _ => None,
        })
        .collect();
    if hints.is_empty() {
        return;
    }
    match id {
        "edit.delete" => {
            m.insert("hints".into(), json!(hints));
        }
        "edit.copy" | "edit.cut" | "transform.mirrorHorizontal" | "transform.mirrorVertical" => {
            let picked = if id.starts_with("edit.") {
                glyphcraft_tools::attachment::copied_kind(scene, selection)
            } else {
                let corners = glyphcraft_tools::attachment::selected_corners(scene, selection);
                (!corners.is_empty()).then_some((glyphcraft_tools::attachment::AttachmentKind::Corner, corners))
            };
            let Some((kind, list)) = picked else { return };
            for key in ["points", "segments", "shapes", "anchors", "guides", "annotations", "side"] {
                m.remove(key);
            }
            m.insert(kind.list_key().into(), json!(list));
        }
        _ => {}
    }
}

/// The paths of `scene` whose on-curve nodes are all in `selection`.
pub fn selected_paths(scene: &Scene, selection: &Selection) -> Vec<usize> {
    let touched: BTreeSet<usize> = selection.points.iter().map(|&(s, _)| s).collect();
    touched
        .into_iter()
        .filter(|&shape| {
            scene.path(shape).is_some_and(|path| {
                let mut on_curve = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).peekable();
                on_curve.peek().is_some() && on_curve.all(|(i, _)| selection.points.contains(&(shape, i)))
            })
        })
        .collect()
}

/// The selected segments of `scene`, by the node that ends them: those whose two end nodes or one of whose handles
/// are in `selection`.
pub fn selected_segments(scene: &Scene, selection: &Selection) -> Vec<(usize, usize)> {
    let touched: BTreeSet<usize> = selection.points.iter().map(|&(s, _)| s).collect();
    let mut out = Vec::new();
    for shape in touched {
        let Some(path) = scene.path(shape) else { continue };
        let has = |node: usize| selection.points.contains(&(shape, node));
        for seg in glyphcraft_tools::segment::segments(shape, path) {
            if (has(seg.start) && has(seg.end)) || seg.handles.iter().any(|&h| has(h)) {
                out.push((shape, seg.end));
            }
        }
    }
    out
}

/// Drops from `selection` and `focus` the addresses `scene` no longer has: after an edit, undo or redo.
pub fn retain_valid(scene: &Scene, selection: &mut Selection, focus: &mut Option<Vec<usize>>) {
    selection.retain_valid(scene);
    if let Some(focus) = focus.as_mut() {
        focus.retain(|&shape| scene.path(shape).is_some());
    }
}

/// The active document and its revision: what a selection is checked against.
pub fn revision(session: &Session) -> Option<(u64, u64)> {
    session.active().map(|d| (d.id, d.revision))
}

/// A selection with what it belongs to, kept valid as the document and the edit target change.
#[derive(Clone, Debug, Default)]
pub struct KeptSelection {
    pub selection: Selection,
    /// The glyph, layer and side the selection belongs to.
    target: Option<Target>,
    /// The document revision the selection was last checked against.
    checked: Option<(u64, u64)>,
}

/// What a selection held when its target changed ([`KeptSelection::sync`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    /// The target the selection belonged to.
    pub target: Option<Target>,
    pub selection: Selection,
}

impl KeptSelection {
    /// The glyph, layer and side the selection belongs to; `None` before the first [`KeptSelection::sync`].
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Brings the selection in line with `session` and `edit`. When `edit` resolves to another glyph, layer or side,
    /// the selection and `edit`'s focus are emptied and what the selection held is returned.
    /// When the active document's revision changed since the last call (an edit, undo or redo), the addresses that no
    /// longer resolve are dropped from the selection and the focus.
    pub fn sync(&mut self, session: &Session, edit: &mut EditTarget, options: SceneOptions) -> Option<Left> {
        let now = session.font().ok().and_then(|font| resolve(font, edit));
        let mut left = None;
        if now != self.target {
            let target = std::mem::replace(&mut self.target, now);
            left = Some(Left { target, selection: std::mem::take(&mut self.selection) });
            edit.focus = None;
        }
        let revision = revision(session);
        if revision != self.checked {
            self.checked = revision;
            // The focus limits what the scene shows, not what exists: check against the unfocused scene.
            let mut focus = edit.focus.take();
            if let Ok(font) = session.font()
                && let Some(scene) = scene(font, session.glyph_data().ok().as_deref(), edit, options)
            {
                retain_valid(&scene, &mut self.selection, &mut focus);
            }
            edit.focus = focus;
        }
        left
    }
}
