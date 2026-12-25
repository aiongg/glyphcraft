//! Helpers shared by several command modules: the grid step, the coordinate range check, a
//! master's metrics, code-point lists, and the glyph-or-glyphs scope that whole-layer commands
//! use.

use std::collections::HashSet;

use glyphcraft_model::{Font, Layer, MAX_COORDINATE, MAX_UNICODES, Master, Metrics, Shape, metric};
use serde_json::{Value, json};

use crate::EngineError;
use crate::Result;
use crate::params::{Params, codepoint, kind};

/// Most layer ids one `layers` list may hold.
const MAX_LAYER_IDS: usize = 1024;

/// The font's grid step: spacing ÷ subdivision, spacing 1 when the font sets none, 0 for no
/// rounding (`fontInfo.grid.*`).
pub(crate) fn grid(font: &Font) -> f64 {
    let s = &font.info.settings;
    glyphcraft_geom::grid_step(s.grid_length.unwrap_or(1.0), s.grid_sub_division.unwrap_or(1.0))
}

/// Whether a coordinate is finite and within the model's limit.
pub(crate) fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

/// The master's metrics, with the format's values where the font has none.
pub(crate) fn master_metrics(font: &Font, master: &Master) -> Metrics {
    let d = Metrics::defaults(font.source.format, font.units_per_em);
    Metrics {
        ascender: font.metric_pos(master, metric::ASCENDER, d.ascender),
        descender: font.metric_pos(master, metric::DESCENDER, d.descender),
        x_height: font.metric_pos(master, metric::X_HEIGHT, d.x_height),
        cap_height: font.metric_pos(master, metric::CAP_HEIGHT, d.cap_height),
        italic_angle: font.metric_pos(master, metric::ITALIC_ANGLE, d.italic_angle),
    }
}

/// The glyphs and layers a whole-layer command acts on.
pub(crate) struct Scope {
    pub(crate) glyphs: Vec<String>,
    pub(crate) layers: Vec<String>,
    /// One `glyph` was given: a locked glyph or a missing layer is an error, not a skip.
    pub(crate) single: bool,
}

/// What a whole-layer command did.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) glyphs: Vec<String>,
    pub(crate) skipped: Vec<Value>,
}

impl Outcome {
    pub(crate) fn skip(&mut self, glyph: &str, layer: Option<&str>, reason: impl Into<String>) {
        let mut v = json!({"glyph": glyph, "reason": reason.into()});
        if let (Some(layer), Some(o)) = (layer, v.as_object_mut()) {
            o.insert("layer".into(), json!(layer));
        }
        self.skipped.push(v);
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({"glyphs": self.glyphs, "skipped": self.skipped})
    }
}

/// Why a run over several glyphs left one of them as it was.
pub(crate) const LOCKED: &str = "the glyph is locked";

/// The entry of a locked glyph in a command's `skipped` list.
pub(crate) fn locked_entry(glyph: &str) -> Value {
    json!({"glyph": glyph, "reason": LOCKED})
}

/// Takes the locked glyphs out of `names`, the glyphs a run acts on, and returns their `skipped` entries. A command
/// calls it for a `glyphs` list, one of a single name included, and for the glyphs it picks itself; a glyph named on
/// its own, in `glyph`, is refused instead ([`crate::check_unlocked`]).
pub(crate) fn skip_locked(font: &Font, names: &mut Vec<String>) -> Vec<Value> {
    let mut skipped = Vec::new();
    names.retain(|name| {
        let locked = font.glyph(name).is_some_and(|g| g.info.locked);
        if locked {
            skipped.push(locked_entry(name));
        }
        !locked
    });
    skipped
}

/// Why a decompose left a component as it was.
pub(crate) const COMPONENT_LOCKED: &str = "the component is locked";

/// The entry of a locked component in a command's `skipped` list. `component` is its index on the layer once the
/// command is done, the one `component.unlock` takes.
pub(crate) fn locked_component(glyph: &str, layer: &str, component: usize) -> Value {
    json!({"glyph": glyph, "layer": layer, "component": component, "reason": COMPONENT_LOCKED})
}

/// The components of `layer` by index: the free ones, then the locked ones.
pub(crate) fn components_by_lock(layer: &Layer) -> (Vec<usize>, Vec<usize>) {
    let (mut free, mut held) = (Vec::new(), Vec::new());
    for (i, shape) in layer.shapes.iter().enumerate() {
        if let Shape::Component(c) = shape {
            if c.info.locked { held.push(i) } else { free.push(i) }
        }
    }
    (free, held)
}

/// Why a command that redraws paths left one as it was.
pub(crate) const PATH_LOCKED: &str = "the path is locked";
/// How a command ends that changes nothing because one path, or several, are locked.
const UNLOCK_IT: &str = "unlock it to change it";
const UNLOCK_THEM: &str = "unlock them to change them";

pub(crate) fn is_locked_path(shape: &Shape) -> bool {
    matches!(shape, Shape::Path(path) if path.info.locked)
}

fn is_locked_shape(shape: &Shape) -> bool {
    is_locked_path(shape) || matches!(shape, Shape::Component(component) if component.info.locked)
}

/// Why a command does nothing whose work would only change `held`, the indices of locked shapes among `shapes`.
pub(crate) fn only_locked_shapes(shapes: &[Shape], held: &[usize]) -> String {
    said_of_locked(shapes, held, ["is locked", "are locked"])
}

/// Why a command cannot leave the locked shapes `held` out: they lie over what it would change.
pub(crate) fn locked_in_the_way(shapes: &[Shape], held: &[usize]) -> String {
    said_of_locked(shapes, held, ["is locked and overlaps the others", "are locked and overlap the others"])
}

fn said_of_locked(shapes: &[Shape], held: &[usize], [one, many]: [&str; 2]) -> String {
    match held {
        [at] => format!("{} {at} {one}: {UNLOCK_IT}", if shapes.get(*at).is_none_or(is_path) { "path" } else { "component" }),
        _ => {
            let what = if held.iter().all(|at| shapes.get(*at).is_none_or(is_path)) { "paths" } else { "shapes" };
            format!("{} {what} {many}: {UNLOCK_THEM}", held.len())
        }
    }
}

fn is_path(shape: &Shape) -> bool {
    matches!(shape, Shape::Path(_))
}

/// The entries of the locked shapes `held` of `shapes` in a command's `skipped` list, by their index on the layer once the
/// command is done, the one `path.unlockPath` and `component.unlock` take.
pub(crate) fn locked_shapes(glyph: &str, layer: &str, shapes: &[Shape], held: &[usize]) -> Vec<Value> {
    let entry = |at: &usize| match shapes.get(*at) {
        Some(Shape::Component(_)) => locked_component(glyph, layer, *at),
        _ => json!({"glyph": glyph, "layer": layer, "path": at, "reason": PATH_LOCKED}),
    };
    held.iter().map(entry).collect()
}

/// Whether `reason`, of an entry of a `skipped` list or of an error, says that a locked path was not changed. Locked glyphs,
/// anchors and guides are refused with sentences that end the same way.
pub fn tells_of_locked_path(reason: &str) -> bool {
    let said = [UNLOCK_IT, UNLOCK_THEM].iter().find_map(|end| reason.strip_suffix(*end)?.strip_suffix(": "));
    let what = said.and_then(|said| said.rsplit(": ").next()).unwrap_or_default();
    reason == PATH_LOCKED || what.starts_with("path ") || what.contains(" paths are locked") || what.contains(" shapes are locked")
}

/// Puts the locked shapes among `shapes` that differ from those of `was`, the same shapes in the same order, back as they were.
/// Returns their indices, and whether another shape differs. Fewer or more shapes count as a difference.
pub(crate) fn put_locked_back(shapes: &mut [Shape], was: &[Shape]) -> (Vec<usize>, bool) {
    let mut held = Vec::new();
    let mut changed = shapes.len() != was.len();
    for (at, (now, was)) in shapes.iter_mut().zip(was).enumerate() {
        if *now == *was {
            continue;
        }
        if is_locked_shape(was) {
            *now = was.clone();
            held.push(at);
        } else {
            changed = true;
        }
    }
    (held, changed)
}

/// Whether a run left out glyphs, every one of them for being locked. Such a run changes nothing and succeeds, where
/// one that found nothing to do for another reason may be refused.
pub(crate) fn only_locked(skipped: &[Value]) -> bool {
    !skipped.is_empty() && skipped.iter().all(|v| v.get("reason").and_then(Value::as_str) == Some(LOCKED))
}

/// The glyphs a command's reply lists under `skipped` for being locked.
pub(crate) fn locked_glyphs(reply: &Value) -> Vec<&str> {
    let of = |v: &'_ Value| v.get("reason").and_then(Value::as_str) == Some(LOCKED);
    let list = reply.get("skipped").and_then(Value::as_array).into_iter().flatten();
    list.filter(|v| of(v)).filter_map(|v| v.get("glyph").and_then(Value::as_str)).collect()
}

/// Adds the entries of `locked` to the `skipped` list of `reply`, which gets one only when there are entries.
pub(crate) fn report_locked(reply: &mut Value, locked: Vec<Value>) {
    if locked.is_empty() {
        return;
    }
    let Some(o) = reply.as_object_mut() else { return };
    match o.get_mut("skipped") {
        Some(Value::Array(list)) => list.extend(locked),
        _ => {
            o.insert("skipped".into(), Value::Array(locked));
        }
    }
}

/// Reads `glyph` or `glyphs`, and `layer` or `layers`.
pub(crate) fn scope(p: &Params, font: &Font) -> Result<Scope> {
    let (glyphs, single) = match (p.get("glyph"), p.get("glyphs")) {
        (Some(_), Some(_)) => return Err(p.bad("give `glyph` or `glyphs`, not both")),
        (Some(_), None) => {
            let name = p.str("glyph")?;
            if font.glyph(name).is_none() {
                return Err(p.bad(format!("there is no glyph `{name}`")));
            }
            (vec![name.to_string()], true)
        }
        (None, _) => {
            let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyph` or `glyphs` is required"))?;
            if glyphs.is_empty() {
                return Err(p.bad("`glyphs` is empty"));
            }
            (glyphs, false)
        }
    };
    Ok(Scope { glyphs, layers: layer_ids(p, font)?, single })
}

/// `layers` or `layer`; the first master's layer when neither is given.
pub(crate) fn layer_ids(p: &Params, font: &Font) -> Result<Vec<String>> {
    match (p.get("layer"), p.get("layers")) {
        (Some(_), Some(_)) => Err(p.bad("give `layer` or `layers`, not both")),
        (Some(_), None) => Ok(vec![p.str("layer")?.to_string()]),
        (None, Some(Value::Array(a))) if a.len() > MAX_LAYER_IDS => {
            Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYER_IDS} are allowed", a.len())))
        }
        (None, Some(_)) => {
            let mut seen = HashSet::new();
            let ids: Vec<String> = p.strings("layers")?.into_iter().filter(|id| seen.insert(*id)).map(str::to_string).collect();
            if ids.is_empty() {
                return Err(p.bad("`layers` is empty"));
            }
            Ok(ids)
        }
        (None, None) => Ok(vec![font.default_master()?.id.clone()]),
    }
}

/// Runs `f` on every addressed layer of every glyph in `scope`. `f` returns `Some(reason)` when
/// it leaves a layer as it is. Call inside [`Session::edit`].
pub(crate) fn each_layer(
    font: &mut Font,
    scope: &Scope,
    command: &'static str,
    mut f: impl FnMut(&str, &mut Layer) -> Result<Option<String>>,
) -> Result<Outcome> {
    let bad = |message: String| EngineError::BadParams { command: command.into(), message };
    let mut out = Outcome::default();
    for name in &scope.glyphs {
        crate::work::check()?;
        let Some(glyph) = font.glyph(name) else {
            return Err(bad(format!("there is no glyph `{name}`")));
        };
        if glyph.info.locked {
            if scope.single {
                return Err(EngineError::Locked(name.clone()));
            }
            out.skip(name, None, LOCKED);
            continue;
        }
        let missing: Vec<&String> = scope.layers.iter().filter(|id| !glyph.layers.iter().any(|l| l.id == **id)).collect();
        if let Some(id) = missing.first()
            && scope.single
        {
            return Err(bad(format!("glyph `{name}` has no layer `{id}`")));
        }
        for id in missing {
            out.skip(name, Some(id.as_str()), "the glyph has no such layer");
        }
        let mut g = font.glyph_mut(name)?;
        let mut changed = false;
        for layer in g.layers.iter_mut().filter(|l| scope.layers.contains(&l.id)) {
            match f(name, layer)? {
                Some(reason) => out.skip(name, Some(layer.id.as_str()), reason),
                None => changed = true,
            }
        }
        if changed {
            out.glyphs.push(name.clone());
        }
    }
    Ok(out)
}

/// A list of code points (hex text or numbers), repeats dropped, at most [`MAX_UNICODES`];
/// `None` when `key` is absent.
pub(crate) fn code_points(p: &Params, key: &str) -> Result<Option<Vec<u32>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_UNICODES {
        return Err(p.bad(format!("`{key}` holds {} values; at most {MAX_UNICODES} are allowed", list.len())));
    }
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let cp = codepoint(v).ok_or_else(|| p.bad(format!("`{key}` must hold code points as hex text or numbers, found {} ({v})", kind(v))))?;
        if !out.contains(&cp) {
            out.push(cp);
        }
    }
    Ok(Some(out))
}
