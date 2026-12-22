//! `font.instance.preview`: the Exports tab's preview of a static instance as a query.
//!
//! Row: `fontInfo.exports.instancePreview`.
//!
//! The glyphs are the instance's `Instance Preview` parameter (glyph names separated by spaces, commas or lines),
//! else the characters of [`DEFAULT_PREVIEW`], else the glyphs the request names. They stand side by side without
//! kerning, each at the sum of the advances before it, drawn in the outlines of the engine's kept instance view
//! ([`SessionInterpExt::instance_view`]).

use glyphcraft_fontinfo::target;
use glyphcraft_fontinfo::value as fv;
use glyphcraft_model::{Font, metric};
use serde_json::{Value, json};

use super::*;
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;

/// The characters shown when an instance has no Instance Preview parameter.
pub const DEFAULT_PREVIEW: &str = "Aang126";
const INSTANCE_PREVIEW: &str = "Instance Preview";
/// Most glyphs shown; the ones past it are left out and named in `problems`.
pub const MAX_GLYPHS: usize = 32;
/// Most path elements the glyphs' outlines have together; the glyphs past it are left out.
pub const MAX_ELEMENTS: usize = 50_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.instance.preview",
        "Instance Preview",
        [],
        None,
        "{instance: id|name|index (a static instance), glyphs?: [name] (instead of the instance's Instance Preview parameter and the default `Aang126`)} the glyphs the Exports tab previews for the instance, side by side without kerning, in the instance's interpolated outlines → {instance: index, name, source: \"parameter\" | \"default\" | \"request\", glyphs: [{name, x, advance, outline: SVG path data in font units}], width, top, bottom, problems: [string]}. problems names every listed glyph the font lacks or that cannot be interpolated, and the glyphs left out by a limit; with every listed glyph missing the default is shown. A variable font setting is refused",
        has_doc,
        preview
    )]
}

/// What the preview lists and where that came from.
struct Listing {
    source: &'static str,
    names: Vec<String>,
    problems: Vec<String>,
}

/// The glyphs to show for the instance at `index`.
fn listing(font: &Font, index: usize, asked: Option<Vec<&str>>) -> Listing {
    let mut problems = Vec::new();
    let known = |names: Vec<&str>, problems: &mut Vec<String>| -> Vec<String> {
        let mut out = Vec::new();
        for name in names {
            if font.glyph(name).is_some() {
                out.push(name.to_string());
            } else {
                problems.push(format!("the font has no glyph `{name}`"));
            }
        }
        out
    };
    let (source, mut names) = if let Some(asked) = asked {
        ("request", known(asked, &mut problems))
    } else {
        match font.instances.get(index).and_then(|i| i.params.get(INSTANCE_PREVIEW)) {
            Some(v) => match fv::lines(v) {
                Some(lines) => {
                    let names = lines.iter().flat_map(|l| l.split([',', ' '])).map(str::trim).filter(|n| !n.is_empty()).collect();
                    ("parameter", known(names, &mut problems))
                }
                None => {
                    problems.push(format!("the {INSTANCE_PREVIEW} parameter is not a text or a list of texts"));
                    ("parameter", Vec::new())
                }
            },
            None => ("default", Vec::new()),
        }
    };
    let mut source = source;
    if names.is_empty() && source != "request" {
        let of = |c: char| font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(c))).map(|g| g.name.clone());
        names = DEFAULT_PREVIEW.chars().filter_map(of).collect();
        source = "default";
    }
    if names.len() > MAX_GLYPHS {
        problems.push(format!("{} glyphs are left out: at most {MAX_GLYPHS} are shown", names.len() - MAX_GLYPHS));
        names.truncate(MAX_GLYPHS);
    }
    Listing { source, names, problems }
}

fn preview(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.preview", v)?;
    let font = s.font()?;
    let reference = p.get("instance").ok_or_else(|| p.bad("`instance` is required"))?;
    let index = target::parse(reference).and_then(|r| target::instance(font, &r)).map_err(|e| p.bad(format!("`instance`: {e}")))?;
    let instance = font.instances.get(index).ok_or_else(|| p.bad("the instance is gone"))?;
    if instance.kind.is_some() {
        return Err(p.bad(format!("instance {index} is a variable font setting, not a static instance")));
    }
    let name = target::instance_name(instance).to_string();
    let asked = p.opt_strings("glyphs")?;
    let Listing { source, names, mut problems } = listing(font, index, asked);
    let upm = f64::from(font.units_per_em);
    let view = s.instance_view(index, &names).map_err(|e| e.refusing(|why| p.bad(why)))?;
    let master = view.masters.first().ok_or_else(|| p.bad("the font has no master"))?;
    let top = view.metric_pos(master, metric::ASCENDER, upm * 0.8);
    let bottom = view.metric_pos(master, metric::DESCENDER, upm * -0.2);
    let mut glyphs = Vec::new();
    let mut x = 0.0;
    let mut elements = 0usize;
    for glyph in &names {
        let Some(layer) = view.glyph(glyph).and_then(|g| g.layer(&master.id)) else {
            problems.push(format!("glyph `{glyph}` cannot be interpolated at the instance"));
            continue;
        };
        let Ok(outline) = view.outline(glyph, &master.id) else {
            problems.push(format!("the outline of glyph `{glyph}` cannot be drawn at the instance"));
            continue;
        };
        elements = elements.saturating_add(outline.elements().len());
        if elements > MAX_ELEMENTS {
            problems.push(format!("glyph `{glyph}` and the ones after it are left out: the outlines pass {MAX_ELEMENTS} path elements"));
            break;
        }
        let advance = if layer.width.is_finite() { layer.width.max(0.0) } else { 0.0 };
        glyphs.push(json!({"name": glyph, "x": x, "advance": advance, "outline": outline.to_svg()}));
        x += advance;
    }
    Ok(json!({
        "instance": index,
        "name": name,
        "source": source,
        "glyphs": glyphs,
        "width": x,
        "top": top,
        "bottom": bottom,
        "problems": problems,
    }))
}
