//! Reporter drawings without a window: `plugin.reporterDrawing` runs an installed reporter module
//! on one layer and answers its primitives, and `preview.render` draws them over the picture
//! (its `reporters` option). The drawings come from the session's reporter cache, keyed as the
//! canvas keys them (module, parameters, layer revision, scale bucket), so a reporter runs again
//! only when one of them changes.
//!
//! Rows: `plugin.reporterDrawing`, and `preview.render`'s `reporters`.
//!
//! A text primitive is drawn from the document's own glyphs: each character takes the outline of
//! the glyph that holds its code point, at the primitive's size in pixels, advanced by the glyph's
//! width. A character without a glyph is left out and counted in a warning; there is no
//! kerning or shaping.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, Point};
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_plugins::layer_json::LayerInput;
use glyphcraft_plugins::reporter::{CacheKey, Drawing, PathCommand, Primitive, StrokeStyle, layer_key};
use glyphcraft_plugins::{Kind, Limits};
use glyphcraft_render::Mark;
use serde_json::{Value, json};

use super::preview_line;
use super::*;
use crate::extensions::shown_reporters;
use crate::params::Params;

/// Most characters of text primitives one drawing turns into outlines.
const MAX_TEXT_OUTLINES: usize = 20_000;
/// Most path elements the texts of one picture's drawings take, over all reporters and glyphs. A module chooses the
/// text, so a glyph with many points could otherwise be repeated until memory runs out.
const MAX_TEXT_ELEMENTS: usize = 500_000;
/// The view scale (pixels per font unit) a drawing is made for without `scale`.
const DEFAULT_SCALE: f64 = 1.0;
/// Largest `scale` taken; as the renderer's.
const MAX_VIEW_SCALE: f64 = glyphcraft_render::MAX_SCALE;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "plugin.reporterDrawing",
        "Reporter Drawing",
        [],
        None,
        "{id: reporter module id, glyph: name, layer?: id (default: the glyph's first master layer), scale?: pixels per font unit the view shows (default 1; at most 64), params?: object (the module's parameters; missing ones take their defaults)} run an installed, turned-on reporter module on one layer and answer what it draws: coordinates in font units, stroke widths and text sizes in pixels. A reporter runs again only when its module, parameters, the layer's revision or the scale bucket change → {id, glyph, layer, scale, cached: bool, background: [primitive], foreground: [primitive], count}, a primitive being {type: \"path\", commands, fill?, stroke?} | {type: \"line\", from, to, stroke} | {type: \"circle\", center, radius, fill?, stroke?} | {type: \"text\", at, text, color, size}",
        has_doc,
        reporter_drawing
    )]
}

/// Why a drawing could not be made: the caller's mistake, or the module's own failure.
pub(super) enum Failed {
    Bad(String),
    Module(String),
}

/// One reporter drawing, and whether it came from the cache.
pub(super) struct Drawn {
    pub drawing: Arc<Drawing>,
    pub cached: bool,
}

/// The layer a reporter draws.
pub(super) struct Subject<'a> {
    /// The font the layer belongs to.
    pub font: &'a Font,
    pub glyph: &'a Glyph,
    pub layer: &'a Layer,
    /// Tells layers of the same id apart (a layer of an instance view from the master's).
    pub label: &'a str,
}

/// The drawing reporter `id` makes of `subject` at `scale`.
pub(super) fn drawing(s: &Session, id: &str, subject: &Subject<'_>, scale: f64, given: &Value) -> std::result::Result<Drawn, Failed> {
    let Subject { font, glyph, layer, label } = *subject;
    let ext = s.extensions();
    let plugin = ext.runnable(id, Kind::Reporter).map_err(Failed::Bad)?;
    let params = plugin.manifest().validate_params(given).map_err(|e| Failed::Bad(e.to_string()))?;
    let doc = s.doc().map_err(|e| Failed::Bad(e.to_string()))?;
    let key = CacheKey::new(plugin.serial(), &params, layer_key(doc.id, &glyph.name, label, doc.revision), scale);
    if let Some(drawing) = ext.reporter_cache.get(&key) {
        return Ok(Drawn { drawing, cached: true });
    }
    let drawing = ext
        .reporter_cache
        .get_or_run(key, || {
            let input = LayerInput::of_outline(font, glyph, layer)?.with_view(scale, true).to_json()?;
            let params = serde_json::to_vec(&params).map_err(|e| glyphcraft_plugins::Error::Output(e.to_string()))?;
            let out = plugin.call_limited(&input, &params, &Limits::for_kind(Kind::Reporter))?;
            Drawing::parse(&out)
        })
        .map_err(|e| Failed::Module(format!("module {id:?} on glyph `{}`, layer `{}`: {e}", glyph.name, layer.id)))?;
    Ok(Drawn { drawing, cached: false })
}

/// Most reporters one `preview.render` draws.
const MAX_REPORTERS: usize = 8;

/// The reporters a render draws: the `reporters` of `p`, else the ones switched on that may run now.
pub(super) fn requested(s: &Session, p: &Params, warnings: &mut Vec<String>) -> Result<Vec<String>> {
    if let Some(mut ids) = p.opt_strings("reporters")? {
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        if ids.len() > MAX_REPORTERS {
            return Err(p.bad(format!("`reporters` names at most {MAX_REPORTERS} modules")));
        }
        for id in &ids {
            s.extensions().runnable(id, Kind::Reporter).map_err(|e| p.bad(e))?;
        }
        return Ok(ids.into_iter().map(str::to_string).collect());
    }
    let mut ids = shown_reporters(s.settings());
    ids.retain(|id| s.extensions().runnable(id, Kind::Reporter).is_ok());
    if ids.len() > MAX_REPORTERS {
        warnings.push(format!("only the first {MAX_REPORTERS} shown reporters are drawn"));
        ids.truncate(MAX_REPORTERS);
    }
    Ok(ids)
}

/// The marks behind the outlines and in front of them that the reporters `ids` draw for the glyphs of `line` at
/// `scale` pixels per font unit. A reporter that fails on a glyph is left out with a warning.
pub(super) fn line_marks(
    s: &mut Session,
    p: &Params,
    ids: &[String],
    line: &preview_line::Line,
    scale: f64,
    warnings: &mut Vec<String>,
) -> Result<(Vec<Mark>, Vec<Mark>)> {
    let scale = scale.clamp(1e-6, MAX_VIEW_SCALE);
    let (mut back, mut front) = (Vec::new(), Vec::new());
    let mut elements = MAX_TEXT_ELEMENTS;
    for id in ids.iter().map(String::as_str) {
        // What this reporter drew before a glyph it fails on goes too.
        let kept = (back.len(), front.len());
        for placed in &line.placed {
            match drawing(s, id, &Subject { font: &line.view, glyph: &placed.glyph, layer: &placed.layer, label: &placed.label }, scale, &Value::Null)
            {
                Ok(made) => {
                    back.extend(marks(&made.drawing.background, placed.at, &line.view, scale, &mut elements, warnings));
                    front.extend(marks(&made.drawing.foreground, placed.at, &line.view, scale, &mut elements, warnings));
                }
                Err(Failed::Bad(message)) => return Err(p.bad(message)),
                Err(Failed::Module(message)) => {
                    s.extensions_mut().note_module_error(id, &message);
                    warnings.push(format!("reporter {message}; it is left out of the picture"));
                    back.truncate(kept.0);
                    front.truncate(kept.1);
                    break;
                }
            }
        }
    }
    Ok((back, front))
}

/// The view scale `scale` asks for.
pub(super) fn view_scale(p: &Params) -> Result<f64> {
    match p.opt_f64("scale")? {
        None => Ok(DEFAULT_SCALE),
        Some(v) if v.is_finite() && v > 0.0 && v <= MAX_VIEW_SCALE => Ok(v),
        Some(_) => Err(p.bad(format!("`scale` must be more than 0 and at most {MAX_VIEW_SCALE} pixels per font unit"))),
    }
}

fn reporter_drawing(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("plugin.reporterDrawing", v)?;
    let id = p.str("id")?;
    let name = p.str("glyph")?;
    let scale = view_scale(&p)?;
    let given = p.get("params").cloned().unwrap_or(Value::Null);
    let font = s.font()?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layer = match p.opt_str("layer")? {
        Some(l) => glyph.layers.iter().find(|x| x.id == l).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{l}`")))?,
        None => glyph.layers.iter().find(|l| l.is_master_layer()).ok_or_else(|| p.bad(format!("glyph `{name}` has no master layer")))?,
    };
    let made = drawing(s, id, &Subject { font, glyph, layer, label: &layer.id }, scale, &given);
    let layer_id = layer.id.clone();
    let made = match made {
        Ok(m) => m,
        Err(Failed::Bad(message)) => return Err(p.bad(message)),
        Err(Failed::Module(message)) => {
            s.extensions_mut().note_module_error(id, &message);
            return Err(p.bad(message));
        }
    };
    let d = &made.drawing;
    let count = d.background.len() + d.foreground.len();
    Ok(json!({
        "id": id,
        "glyph": name,
        "layer": layer_id,
        "scale": scale,
        "cached": made.cached,
        "background": d.background,
        "foreground": d.foreground,
        "count": count,
    }))
}

fn stroke(s: &Option<StrokeStyle>) -> Option<([u8; 4], f64)> {
    s.as_ref().map(|s| (s.color, s.width))
}

fn path_of(commands: &[PathCommand]) -> BezPath {
    let pt = |p: &[f64; 2]| Point::new(p[0], p[1]);
    let mut out = BezPath::new();
    for c in commands {
        match c {
            PathCommand::MoveTo { to } => out.move_to(pt(to)),
            PathCommand::LineTo { to } => out.line_to(pt(to)),
            PathCommand::QuadTo { c, to } => out.quad_to(pt(c), pt(to)),
            PathCommand::CurveTo { c1, c2, to } => out.curve_to(pt(c1), pt(c2), pt(to)),
            PathCommand::Close => out.close_path(),
        }
    }
    out
}

/// A circle as four cubic arcs.
fn circle(center: [f64; 2], radius: f64) -> BezPath {
    const K: f64 = 0.552_284_749_830_793_4;
    let [cx, cy] = center;
    let (r, k) = (radius, radius * K);
    let mut out = BezPath::new();
    out.move_to((cx + r, cy));
    out.curve_to((cx + r, cy + k), (cx + k, cy + r), (cx, cy + r));
    out.curve_to((cx - k, cy + r), (cx - r, cy + k), (cx - r, cy));
    out.curve_to((cx - r, cy - k), (cx - k, cy - r), (cx, cy - r));
    out.curve_to((cx + k, cy - r), (cx + r, cy - k), (cx + r, cy));
    out.close_path();
    out
}

/// The marks of `primitives`, moved by `at` (where the glyph stands in the picture). `font` supplies the
/// outlines of text; `scale` is the picture's pixels per font unit, which turns a text size in pixels into font
/// units. `elements` is what is left of [`MAX_TEXT_ELEMENTS`]. `warnings` collects what could not be drawn.
fn marks(primitives: &[Primitive], at: (f64, f64), font: &Font, scale: f64, elements: &mut usize, warnings: &mut Vec<String>) -> Vec<Mark> {
    let place = Affine::translate(at);
    let mut out = Vec::new();
    let mut text = Text { font, scale, outlines: HashMap::new(), by_code: None, budget: MAX_TEXT_OUTLINES, elements, missing: 0, capped: false };
    for primitive in primitives {
        match primitive {
            Primitive::Path { commands, fill, stroke: st } => {
                let mut path = path_of(commands);
                path.apply_affine(place);
                out.push(Mark { path, fill: *fill, stroke: stroke(st) });
            }
            Primitive::Line { from, to, stroke: st } => {
                let mut path = BezPath::new();
                path.move_to((from[0], from[1]));
                path.line_to((to[0], to[1]));
                path.apply_affine(place);
                out.push(Mark { path, fill: None, stroke: stroke(&Some(*st)) });
            }
            Primitive::Circle { center, radius, fill, stroke: st } => {
                let mut path = circle(*center, *radius);
                path.apply_affine(place);
                out.push(Mark { path, fill: *fill, stroke: stroke(st) });
            }
            Primitive::Text { at: pos, text: label, color, size } => {
                let path = text.outline(label, (pos[0] + at.0, pos[1] + at.1), *size);
                if !path.elements().is_empty() {
                    out.push(Mark { path, fill: Some(*color), stroke: None });
                }
            }
        }
    }
    if text.missing > 0 {
        warnings.push(format!(
            "{} {text} left out",
            text.missing,
            text = glyphcraft_model::noun(
                text.missing,
                "text character of a reporter has no glyph in the font and is",
                "text characters of a reporter have no glyph in the font and are"
            )
        ));
    }
    if text.capped {
        warnings.push(format!(
            "a reporter's text is drawn in part: at most {MAX_TEXT_OUTLINES} characters in one drawing and {MAX_TEXT_ELEMENTS} path elements in one picture"
        ));
    }
    out
}

struct Text<'a> {
    font: &'a Font,
    scale: f64,
    /// A character's outline and advance, in font units.
    outlines: HashMap<char, Option<(BezPath, f64)>>,
    /// The first glyph of each code point, by its place in the font; made for the first character.
    by_code: Option<HashMap<u32, usize>>,
    budget: usize,
    /// Path elements left for the picture.
    elements: &'a mut usize,
    missing: usize,
    capped: bool,
}

impl Text<'_> {
    fn glyph_of(&mut self, c: char) -> Option<&(BezPath, f64)> {
        let font = self.font;
        let by_code = self.by_code.get_or_insert_with(|| {
            let mut map = HashMap::new();
            for (i, g) in font.glyphs.iter().enumerate() {
                for code in &g.unicodes {
                    map.entry(*code).or_insert(i);
                }
            }
            map
        });
        self.outlines
            .entry(c)
            .or_insert_with(|| {
                let glyph = by_code.get(&u32::from(c)).and_then(|i| font.glyphs.as_arcs().get(*i))?;
                let layer = glyph.layers.iter().find(|l| l.is_master_layer())?;
                let outline = glyphcraft_render::layer_outline(font, layer).ok()?;
                Some((outline, layer.width))
            })
            .as_ref()
    }

    /// The outlines of `text` along the baseline from `at`, `size` pixels to the em.
    fn outline(&mut self, text: &str, at: (f64, f64), size: f64) -> BezPath {
        let k = size / self.scale / f64::from(self.font.units_per_em).max(1.0);
        let mut out = BezPath::new();
        let mut x = 0.0;
        for c in text.chars() {
            if self.budget == 0 {
                self.capped = true;
                break;
            }
            self.budget -= 1;
            let Some((outline, advance)) = self.glyph_of(c).cloned() else {
                if !c.is_whitespace() {
                    self.missing += 1;
                }
                x += f64::from(self.font.units_per_em) * 0.5;
                continue;
            };
            let Some(left) = self.elements.checked_sub(outline.elements().len()) else {
                self.capped = true;
                break;
            };
            *self.elements = left;
            let mut moved = outline;
            moved.apply_affine(Affine::translate((at.0 + x * k, at.1)) * Affine::scale(k));
            out.extend(moved.elements().iter().copied());
            x += advance;
        }
        out
    }
}

/// The marks as SVG elements, in pixels.
pub(super) fn marks_svg(marks: &[Mark], to_pixels: Affine) -> String {
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let opacity = |name: &str, c: [u8; 4]| if c[3] == 255 { String::new() } else { format!(" {name}=\"{:.3}\"", f64::from(c[3]) / 255.0) };
    let mut out = String::new();
    for m in marks {
        let mut path = m.path.clone();
        path.apply_affine(to_pixels);
        let fill = m.fill.map_or("fill=\"none\"".to_string(), |c| format!("fill=\"{}\"{}", hex(c), opacity("fill-opacity", c)));
        let stroke = m.stroke.map_or(String::new(), |(c, w)| format!(" stroke=\"{}\" stroke-width=\"{w}\"{}", hex(c), opacity("stroke-opacity", c)));
        out.push_str(&format!("<path d=\"{}\" {fill}{stroke}/>", path.to_svg()));
    }
    out
}
