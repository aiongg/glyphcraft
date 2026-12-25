//! Hinted previews: grid-fitted outlines and pixels of a glyph at a pixel size (`glyphcraft_render::hinted`).
//!
//! Rows: `hint.tt.renderPreview`, `hint.ps.renderPreview`. Both build one instance in memory
//! through the export path (`compile::build`), so the preview shows the font File › Export would
//! write, then hint it with skrifa (M10 § 7, question 4). Both are queries: they change nothing.
//! With `variable`, `hint.tt.renderPreview` builds the variable font instead and hints it at a
//! location.

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::{Flavour, HintingOptions, Options};
use glyphcraft_geom::{BezPath, PathEl};
use glyphcraft_interp::Designspace;
use glyphcraft_model::{Font, Target};
use glyphcraft_render::RenderError;
use glyphcraft_render::hinted::{HintedBitmap, HintedOutline, HintedRenderer, Intent, MAX_PPEM, MIN_PPEM};
use serde_json::{Map, Value, json};
use skrifa::{FontRef, MetadataProvider};

use super::compile::{self, Container, Dest, FontSource, Job, Pick, Report, Request, Sink};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most pixel sizes in one request.
pub const MAX_SIZES: usize = 80;
/// Most glyphs (from `glyphs` and `text` together) in one request.
pub const MAX_PREVIEW_GLYPHS: usize = 1_000;
/// Most glyph renderings (glyphs times sizes) in one request.
pub const MAX_RENDERINGS: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "hint.tt.renderPreview",
            "Render Hinted Preview",
            [],
            None,
            "{instance?: name (a static instance by name, `#n` for an unnamed one, or a master id; default: the first master), variable?: bool (default false; true builds the TrueType variable font of the first variable font setting and hints it at `location`, else at the place of `instance`, else at the origin master), location?: {axis tag: design coordinate} (with `variable`, not with `instance`; an axis left out stands where the origin master does), glyphs?: [names], text?: string (the glyphs of its characters, after `glyphs`; one of the two is required), ppem: number or [numbers] (whole pixel sizes 1 to 400, at most 80), intent?: 'grayscale'|'cleartype'|'directwrite' (default the Instructor's, 'grayscale' in a new session), output?: 'outline'|'bitmap' (default 'outline'), autohint?: bool (default false)} builds the instance as TrueType in memory, runs its instructions at each size in the rendering intent and returns the grid-fitted outlines (pixels, y up) or the pixels; a glyph whose program fails is drawn unhinted with a message → {instance (with `variable`, the variable font setting's name, else 'variable'), variable?: true, location?: {tag: design coordinate}, format: 'ttf', intent, sizes: [{ppem, glyphs: [{glyph, gid, instructed, hinted, message?, advance, contours?: [[[x, y, onCurve]]], bitmap?: {width, height, left, top, png (base64; black ink, alpha = coverage)}}]}], warnings}",
            has_doc,
            tt_render_preview
        ),
        cmd!(
            query "hint.ps.renderPreview",
            "Render Hinted Preview",
            [],
            None,
            "{instance?: name (a static instance by name, `#n` for an unnamed one, or a master id; default: the first master), text: string, ppem: number or [numbers] (whole pixel sizes 1 to 400, at most 80), hinted?: bool (default true; false renders the same text unhinted, for comparison), format?: 'png'|'json' (default 'png'), autohint?: bool (default false)} builds the instance as CFF in memory and renders the text on one line at each size with its PostScript hints applied; 'png' returns the line's pixels, 'json' each glyph's outline in pixels → {instance, format: 'otf', hinted, sizes: [{ppem, width, height, left, top, png? (base64; black ink, alpha = coverage), glyphs?: [{glyph, gid, hinted, message?, advance, contours}]}], warnings}",
            has_doc,
            ps_render_preview
        ),
    ]
}

/// One font built in memory for a preview.
pub(super) struct Built {
    pub(super) bytes: Arc<[u8]>,
    pub(super) glyph_order: Vec<String>,
    pub(super) label: String,
    pub(super) warnings: Vec<String>,
}

/// The instance or master `instance` names, or the first master.
fn job(font: &Font, p: &Params) -> Result<Job> {
    let Some(name) = p.opt_str("instance")? else {
        let m = font.default_master()?;
        return Ok(Job { label: m.name.clone(), source: "default", target: Target::Master(m.id.clone()) });
    };
    if let Some(m) = font.masters.iter().find(|m| m.id == name) {
        return Ok(Job { label: m.name.clone(), source: "master", target: Target::Master(m.id.clone()) });
    }
    let jobs = compile::jobs(font, &Pick::Named(vec![name.to_string()]), false, p)?;
    jobs.into_iter().next().ok_or_else(|| p.bad(format!("the font has no instance or master `{name}`")))
}

pub(super) fn build(s: &Session, p: &Params, flavour: Flavour) -> Result<Built> {
    let font = s.font()?;
    let job = job(font, p)?;
    let options = Options {
        hinting: HintingOptions { autohint: p.bool_or("autohint", false)?, ..Default::default() },
        subroutinize: Some(false),
        ..Default::default()
    };
    let req = Request {
        flavours: vec![flavour],
        containers: vec![Container::Plain],
        options,
        dest: Dest::Memory,
        first_only: false,
        autohinter: crate::external_autohint::trusted(s),
        naming: Default::default(),
        // The preview shows the outlines it was asked for.
        instance_outputs: false,
        // One font is built: why it cannot be is the preview's error.
        strict: false,
    };
    let mut sink = Sink::new(&req.dest, true, s.export_outside())?;
    let mut report = Report::default();
    let doc = s.doc()?;
    compile::build(font, FontSource::of(doc), s.glyph_data()?, std::slice::from_ref(&job), &req, &mut sink, &mut report)?;
    if report.fonts.is_empty() {
        return Err(compile::nothing_built(&report));
    }
    let mut warnings = std::mem::take(&mut report.warnings);
    let Some(out) = report.fonts.into_iter().next() else { return Err(EngineError::Internal("the preview font was not built".into())) };
    warnings.extend(out.warnings);
    let bytes =
        out.files.into_iter().next().and_then(|f| f.data).ok_or_else(|| EngineError::Internal("the preview font was not kept in memory".into()))?;
    Ok(Built { bytes: bytes.into(), glyph_order: out.glyph_order, label: job.label, warnings })
}

/// Where a variable preview stands.
struct At {
    /// Design coordinates by axis tag, as the result reports them.
    design: Map<String, Value>,
    /// The same as user values, which the compiled font's axes are in.
    user: Vec<(String, f32)>,
}

/// The design coordinates `location` or `instance` asks for, one per axis of `font`; an axis
/// `location` does not name, and every axis without either, stands where the origin master does.
fn design_location(p: &Params, font: &Font) -> Result<Vec<f64>> {
    let origin = glyphcraft_model::axes::origin(font).or_else(|| font.masters.first()).ok_or_else(|| p.bad("the font has no master"))?;
    let given = match p.get("location") {
        None => None,
        Some(Value::Object(map)) => Some(map),
        Some(_) => return Err(p.bad("`location` must be an object of axis tags and values")),
    };
    let place = if p.opt_str("instance")?.is_some() {
        if given.is_some() {
            return Err(p.bad("give `location` or `instance`, not both"));
        }
        match job(font, p)?.target {
            Target::Instance(i) => &font.instances.get(i).ok_or_else(|| p.bad("the instance is gone"))?.location,
            Target::Master(id) => &font.master(&id)?.location,
        }
    } else {
        &origin.location
    };
    let place = place.in_order(&font.axes);
    if let Some(tag) = given.and_then(|m| m.keys().find(|t| !font.axes.iter().any(|a| a.tag == **t))) {
        return Err(p.bad(format!("`location`: the font has no axis `{}`", tag.chars().take(16).collect::<String>())));
    }
    let at = |(i, axis): (usize, &glyphcraft_model::Axis)| match given.and_then(|m| m.get(&axis.tag)) {
        None => Ok(glyphcraft_model::axes::design_value(&place, i)),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`location`: `{}` must be a number", axis.tag))),
    };
    font.axes.iter().enumerate().map(at).collect()
}

/// The variable font built in memory and the place to draw it at.
fn build_variable(s: &Session, p: &Params) -> Result<(Built, At)> {
    let font = s.font()?;
    if font.axes.is_empty() {
        return Err(p.bad("the font has no axes, so there is no variable font to preview"));
    }
    let place = design_location(p, font)?;
    let own = glyphcraft_compile::var::with_subspace_settings(font)?;
    let built = own.as_ref().unwrap_or(font);
    let (setting, compiled, mut warnings) = compile::variable_preview(s, built, p.bool_or("autohint", false)?)?;
    let space = match setting {
        Some(i) => Designspace::for_setting(built, i),
        None => Designspace::new(built),
    }
    .map_err(|e| p.bad(format!("the font's axes and masters cannot interpolate: {e}")))?;
    let mut at = At { design: Map::new(), user: Vec::new() };
    for (axis, value) in font.axes.iter().zip(place) {
        let Some(built) = space.axes().iter().find(|a| a.tag == axis.tag) else {
            warnings.push(format!("the variable font has no axis `{}`, so its value does not apply", axis.tag));
            continue;
        };
        let user = built.map.to_user(value);
        if user < built.external.minimum - 1e-6 || user > built.external.maximum + 1e-6 {
            warnings.push(format!("{value} is outside the range of axis `{}`; the preview stands at the nearest end", axis.tag));
        }
        at.design.insert(axis.tag.clone(), json!(value));
        at.user.push((axis.tag.clone(), user as f32));
    }
    let label = setting.and_then(|i| built.instances.get(i)).map_or_else(|| "variable".to_string(), |i| i.name.clone());
    Ok((Built { bytes: compiled.bytes.into(), glyph_order: compiled.glyph_order, label, warnings }, at))
}

/// `ppem`: one whole number or a list of them, each in range, repeats dropped.
fn sizes(p: &Params) -> Result<Vec<u16>> {
    let values: Vec<&Value> = match p.get("ppem") {
        None => return Err(p.bad("`ppem` is required")),
        Some(Value::Array(a)) => a.iter().collect(),
        Some(v) => vec![v],
    };
    if values.is_empty() {
        return Err(p.bad("`ppem` names no size"));
    }
    if values.len() > MAX_SIZES {
        return Err(p.bad(format!("`ppem` holds {} sizes; at most {MAX_SIZES} are allowed", values.len())));
    }
    let mut out = Vec::with_capacity(values.len());
    for v in values {
        let n = v.as_f64().filter(|n| n.is_finite() && n.fract() == 0.0);
        let Some(size) = n.filter(|n| (f64::from(MIN_PPEM)..=f64::from(MAX_PPEM)).contains(n)).map(|n| n as u16) else {
            return Err(p.bad(format!("`ppem`: {v} is not a whole pixel size from {MIN_PPEM} to {MAX_PPEM}")));
        };
        if !out.contains(&size) {
            out.push(size);
        }
    }
    Ok(out)
}

/// The glyph ids to render: `glyphs` by name, then the characters of `text` through the
/// compiled font's character map.
fn glyph_ids(p: &Params, source: &Font, built: &Built, text_key_required: bool) -> Result<Vec<(String, u32)>> {
    let mut out = Vec::new();
    if !text_key_required {
        for name in p.opt_glyphs("glyphs", source)?.unwrap_or_default() {
            let gid = built.glyph_order.iter().position(|g| *g == name).ok_or_else(|| p.bad(format!("`glyphs`: glyph `{name}` is not exported")))?;
            out.push((name, gid as u32));
        }
    }
    let text = if text_key_required { Some(p.str("text")?) } else { p.opt_str("text")? };
    if let Some(text) = text {
        let font = FontRef::new(&built.bytes).map_err(|e| EngineError::Internal(format!("the preview font cannot be read: {e}")))?;
        let cmap = font.charmap();
        for ch in text.chars().filter(|c| !c.is_control()) {
            if out.len() >= MAX_PREVIEW_GLYPHS {
                return Err(p.bad(format!("at most {MAX_PREVIEW_GLYPHS} glyphs can be previewed at once")));
            }
            let gid = cmap.map(ch).ok_or_else(|| p.bad(format!("`text`: no exported glyph has the character U+{:04X}", u32::from(ch))))?;
            let gid = gid.to_u32();
            let name = built.glyph_order.get(gid as usize).cloned().unwrap_or_default();
            out.push((name, gid));
        }
    }
    if out.is_empty() {
        let what = if text_key_required { "`text` holds no character to render" } else { "give `glyphs` or `text`" };
        return Err(p.bad(what));
    }
    if out.len() > MAX_PREVIEW_GLYPHS {
        return Err(p.bad(format!("at most {MAX_PREVIEW_GLYPHS} glyphs can be previewed at once")));
    }
    Ok(out)
}

pub(super) fn intent(p: &Params) -> Result<Intent> {
    match p.opt_str("intent")? {
        None | Some("grayscale") => Ok(Intent::Grayscale),
        Some("cleartype") => Ok(Intent::GdiClearType),
        Some("directwrite") => Ok(Intent::DirectWrite),
        Some(other) => Err(p.bad(format!("`intent` must be 'grayscale', 'cleartype' or 'directwrite', got '{other}'"))),
    }
}

/// The Instructor's rendering intent, which a TrueType preview takes when it is given none.
fn instructor_intent(s: &Session) -> Intent {
    match s.tool_state().instructor.intent {
        "cleartype" => Intent::GdiClearType,
        "directwrite" => Intent::DirectWrite,
        _ => Intent::Grayscale,
    }
}

pub(super) fn intent_name(intent: Intent) -> &'static str {
    match intent {
        Intent::Grayscale => "grayscale",
        Intent::GdiClearType => "cleartype",
        Intent::DirectWrite => "directwrite",
    }
}

fn render_err(p: &Params, e: RenderError) -> EngineError {
    p.bad(e.to_string())
}

/// The contours of `path` as lists of `[x, y, onCurve]`.
fn contours(path: &BezPath) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    let mut flush = |current: &mut Vec<Value>| {
        if !current.is_empty() {
            out.push(Value::Array(std::mem::take(current)));
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(q) => {
                flush(&mut current);
                current.push(json!([q.x, q.y, true]));
            }
            PathEl::LineTo(q) => current.push(json!([q.x, q.y, true])),
            PathEl::QuadTo(a, q) => current.extend([json!([a.x, a.y, false]), json!([q.x, q.y, true])]),
            PathEl::CurveTo(a, b, q) => current.extend([json!([a.x, a.y, false]), json!([b.x, b.y, false]), json!([q.x, q.y, true])]),
            PathEl::ClosePath => flush(&mut current),
        }
    }
    flush(&mut current);
    Value::Array(out)
}

pub(super) fn png(p: &Params, bitmap: &HintedBitmap) -> Result<String> {
    let bytes = bitmap.image.png().map_err(|e| render_err(p, e))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn outline_json(name: &str, gid: u32, o: &HintedOutline) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("glyph".into(), json!(name));
    m.insert("gid".into(), json!(gid));
    m.insert("hinted".into(), json!(o.hinted));
    if let Some(message) = &o.message {
        m.insert("message".into(), json!(message));
    }
    m.insert("advance".into(), json!(o.advance));
    m
}

fn check_renderings(p: &Params, glyphs: usize, sizes: usize) -> Result<()> {
    if glyphs.saturating_mul(sizes) > MAX_RENDERINGS {
        return Err(p.bad(format!("{glyphs} glyphs at {sizes} sizes is more than {MAX_RENDERINGS} renderings; ask for fewer")));
    }
    Ok(())
}

fn tt_render_preview(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("hint.tt.renderPreview", p)?;
    let sizes = sizes(&p)?;
    let intent = match p.get("intent") {
        None | Some(Value::Null) => instructor_intent(s),
        Some(_) => intent(&p)?,
    };
    let bitmaps = match p.opt_str("output")? {
        None | Some("outline") => false,
        Some("bitmap") => true,
        Some(other) => return Err(p.bad(format!("`output` must be 'outline' or 'bitmap', got '{other}'"))),
    };
    let variable = p.bool_or("variable", false)?;
    let (built, at) = if variable {
        let (built, at) = build_variable(s, &p)?;
        (built, Some(at))
    } else {
        if p.get("location").is_some() {
            return Err(p.bad("`location` needs `variable`"));
        }
        (build(s, &p, Flavour::TrueType)?, None)
    };
    let glyphs = glyph_ids(&p, s.font()?, &built, false)?;
    check_renderings(&p, glyphs.len(), sizes.len())?;
    let renderer =
        HintedRenderer::new(built.bytes.clone(), intent).map_err(|e| EngineError::Internal(format!("the preview font cannot be read: {e}")))?;
    let renderer = match &at {
        Some(at) => renderer.at(&at.user).map_err(|e| render_err(&p, e))?,
        None => renderer,
    };
    let mut out = Vec::with_capacity(sizes.len());
    for &ppem in &sizes {
        let mut rows = Vec::with_capacity(glyphs.len());
        for (name, gid) in &glyphs {
            let outline = renderer.outline(*gid, ppem).map_err(|e| render_err(&p, e))?;
            let mut m = outline_json(name, *gid, &outline);
            m.insert("instructed".into(), json!(renderer.has_instructions(*gid)));
            if bitmaps {
                let b = renderer.pixels(*gid, ppem).map_err(|e| render_err(&p, e))?;
                m.insert(
                    "bitmap".into(),
                    json!({"width": b.image.width, "height": b.image.height, "left": b.left, "top": b.top, "png": png(&p, &b)?}),
                );
            } else {
                m.insert("contours".into(), contours(&outline.path));
            }
            rows.push(Value::Object(m));
        }
        out.push(json!({"ppem": ppem, "glyphs": rows}));
    }
    let mut result = json!({"instance": built.label, "format": "ttf", "intent": intent_name(intent), "sizes": out, "warnings": built.warnings});
    if let (Some(at), Some(o)) = (at, result.as_object_mut()) {
        o.insert("variable".into(), json!(true));
        o.insert("location".into(), Value::Object(at.design));
    }
    Ok(result)
}

fn ps_render_preview(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("hint.ps.renderPreview", p)?;
    let sizes = sizes(&p)?;
    let hinted = p.bool_or("hinted", true)?;
    let as_json = match p.opt_str("format")? {
        None | Some("png") => false,
        Some("json") => true,
        Some(other) => return Err(p.bad(format!("`format` must be 'png' or 'json', got '{other}'"))),
    };
    let built = build(s, &p, Flavour::Cff)?;
    let glyphs = glyph_ids(&p, s.font()?, &built, true)?;
    check_renderings(&p, glyphs.len(), sizes.len())?;
    let renderer = HintedRenderer::new(built.bytes.clone(), Intent::Grayscale)
        .map_err(|e| EngineError::Internal(format!("the preview font cannot be read: {e}")))?;
    let renderer = if hinted { renderer } else { renderer.without_hinting() };
    let ids: Vec<u32> = glyphs.iter().map(|(_, gid)| *gid).collect();
    let mut out = Vec::with_capacity(sizes.len());
    for &ppem in &sizes {
        let line = renderer.line(&ids, ppem).map_err(|e| render_err(&p, e))?;
        let b = &line.bitmap;
        let mut m = Map::new();
        m.insert("ppem".into(), json!(ppem));
        m.insert("width".into(), json!(b.image.width));
        m.insert("height".into(), json!(b.image.height));
        m.insert("left".into(), json!(b.left));
        m.insert("top".into(), json!(b.top));
        if as_json {
            let rows: Vec<Value> = glyphs
                .iter()
                .zip(&line.glyphs)
                .map(|((name, gid), o)| {
                    let mut g = outline_json(name, *gid, o);
                    g.insert("contours".into(), contours(&o.path));
                    Value::Object(g)
                })
                .collect();
            m.insert("glyphs".into(), Value::Array(rows));
        } else {
            m.insert("png".into(), json!(png(&p, b)?));
        }
        out.push(Value::Object(m));
    }
    Ok(json!({"instance": built.label, "format": "otf", "hinted": hinted, "sizes": out, "warnings": built.warnings}))
}
