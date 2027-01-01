//! Helpers shared by several command modules: the grid step, the coordinate range check, a
//! master's metrics, code-point lists, and the glyph-or-glyphs scope that whole-layer commands
//! use.

use std::collections::HashSet;

use glyphcraft_model::{Font, Layer, LayerSide, MAX_COORDINATE, MAX_UNICODES, Master, Metrics, Shape, metric};
use serde_json::{Value, json};

use super::keep_widths::Level;
use crate::EngineError;
use crate::Result;
use crate::params::{Params, codepoint, kind};

/// Most layer ids one `layers` list may hold.
const MAX_LAYER_IDS: usize = 1024;

/// The font's grid step: spacing ÷ subdivision, spacing 1 when the font sets none, 0 for no
/// rounding (`fontInfo.grid.*`). 0 too while a command runs with `snapToGrid: false` ([`super::off_grid`]).
pub fn grid(font: &Font) -> f64 {
    if super::off_grid::off() {
        return 0.0;
    }
    let s = &font.info.settings;
    glyphcraft_geom::grid_step(s.grid_length.unwrap_or(1.0), s.grid_sub_division.unwrap_or(1.0))
}

/// Whether a coordinate is finite and within the model's limit.
pub fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

/// The master's metrics, with the format's values where the font has none.
pub fn master_metrics(font: &Font, master: &Master) -> Metrics {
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
pub struct Scope {
    pub glyphs: Vec<String>,
    pub layers: Vec<String>,
    /// One `glyph` was given: a locked glyph or a missing layer is an error, not a skip.
    pub single: bool,
}

/// What a whole-layer command did.
#[derive(Default)]
pub struct Outcome {
    pub glyphs: Vec<String>,
    pub skipped: Vec<Value>,
}

impl Outcome {
    pub fn skip(&mut self, glyph: &str, layer: Option<&str>, reason: impl Into<String>) {
        let mut v = json!({"glyph": glyph, "reason": reason.into()});
        if let (Some(layer), Some(o)) = (layer, v.as_object_mut()) {
            o.insert("layer".into(), json!(layer));
        }
        self.skipped.push(v);
    }

    pub fn to_json(&self) -> Value {
        json!({"glyphs": self.glyphs, "skipped": self.skipped})
    }
}

/// Why a run over several glyphs left one of them as it was.
pub const LOCKED: &str = "the glyph is locked";

/// The entry of a locked glyph in a command's `skipped` list.
pub fn locked_entry(glyph: &str) -> Value {
    json!({"glyph": glyph, "reason": LOCKED})
}

/// Takes the locked glyphs out of `names`, the glyphs a run acts on, and returns their `skipped` entries. A command
/// calls it for a `glyphs` list, one of a single name included, and for the glyphs it picks itself; a glyph named on
/// its own, in `glyph`, is refused instead ([`crate::check_unlocked`]).
pub fn skip_locked(font: &Font, names: &mut Vec<String>) -> Vec<Value> {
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
pub const COMPONENT_LOCKED: &str = "the component is locked";

/// The entry of a locked component in a command's `skipped` list. `component` is its index on the layer once the
/// command is done, the one `component.unlock` takes.
pub fn locked_component(glyph: &str, layer: &str, component: usize) -> Value {
    json!({"glyph": glyph, "layer": layer, "component": component, "reason": COMPONENT_LOCKED})
}

/// The components of `layer` by index: the free ones, then the locked ones.
pub fn components_by_lock(layer: &Layer) -> (Vec<usize>, Vec<usize>) {
    let (mut free, mut held) = (Vec::new(), Vec::new());
    for (i, shape) in layer.shapes.iter().enumerate() {
        if let Shape::Component(c) = shape {
            if c.info.locked { held.push(i) } else { free.push(i) }
        }
    }
    (free, held)
}

/// Whether a run left out glyphs, every one of them for being locked. Such a run changes nothing and succeeds, where
/// one that found nothing to do for another reason may be refused.
pub fn only_locked(skipped: &[Value]) -> bool {
    !skipped.is_empty() && skipped.iter().all(|v| v.get("reason").and_then(Value::as_str) == Some(LOCKED))
}

/// The glyphs a command's reply lists under `skipped` for being locked.
pub fn locked_glyphs(reply: &Value) -> Vec<&str> {
    let of = |v: &'_ Value| v.get("reason").and_then(Value::as_str) == Some(LOCKED);
    let list = reply.get("skipped").and_then(Value::as_array).into_iter().flatten();
    list.filter(|v| of(v)).filter_map(|v| v.get("glyph").and_then(Value::as_str)).collect()
}

/// Adds the entries of `locked` to the `skipped` list of `reply`, which gets one only when there are entries.
pub fn report_locked(reply: &mut Value, locked: Vec<Value>) {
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
pub fn scope(p: &Params, font: &Font) -> Result<Scope> {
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
pub fn layer_ids(p: &Params, font: &Font) -> Result<Vec<String>> {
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
pub fn each_layer(
    font: &mut Font,
    scope: &Scope,
    command: &'static str,
    mut f: impl FnMut(&str, &mut Layer) -> Result<Option<String>>,
) -> Result<Outcome> {
    let bad = |message: String| EngineError::BadParams { command: command.into(), message };
    let mut out = Outcome::default();
    crate::work::plan(scope.glyphs.len());
    for name in &scope.glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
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
        let level = Level::before(&g, LayerSide::Foreground, |l| scope.layers.contains(&l.id));
        let mut changed: HashSet<String> = HashSet::new();
        for layer in g.layers.iter_mut().filter(|l| scope.layers.contains(&l.id)) {
            match f(name, layer)? {
                Some(reason) => out.skip(name, Some(layer.id.as_str()), reason),
                None => {
                    changed.insert(layer.id.clone());
                }
            }
        }
        if !changed.is_empty() {
            level.after(&mut g, LayerSide::Foreground, |l| changed.contains(&l.id));
            out.glyphs.push(name.clone());
        }
    }
    Ok(out)
}

/// A list of code points (hex text or numbers), repeats dropped, at most [`MAX_UNICODES`];
/// `None` when `key` is absent.
pub fn code_points(p: &Params, key: &str) -> Result<Option<Vec<u32>>> {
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
