//! `bitmap.glyphView`: what the Bitmap Glyph Editor shows for one glyph in one strike, as a query. The glyph's own
//! pixels, the strike's line band, the glyph's default-master outline scaled to the strike as a guide, and the
//! bitmaps it places by reference (listed, not drawn in). Pixels come as rows in the form `bitmap.setPixels` takes.
//!
//! Row `bitmap.glyphView`.

use serde_json::{Value, json};

use super::bitmap_edit::has_outlines;
use super::bitmap_strikes::strike_spec;
use super::{CommandSpec, cmd, has_doc};
use crate::params::Params;
use crate::{Result, Session};
use glyphcraft_geom::{PathEl, Point, flatten};
use glyphcraft_model::Font;
use glyphcraft_model::strike::{StrikeGlyph, max_level};

/// Most outline points the guide lists; a glyph with more lists no guide.
const MAX_GUIDE_POINTS: usize = 65_536;
/// Flattening tolerance, in strike pixels.
const GUIDE_TOLERANCE: f64 = 0.05;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "bitmap.glyphView",
        "Bitmap Glyph View",
        [],
        None,
        "{glyph, strike?: {ppem: number, depth?: number} (default: the font's first strike; needed with `depth` when the font has the size at several depths)} what the Bitmap Glyph Editor shows: the glyph's own bitmap in the strike, the strike's line band, and the glyph's outline in the first master scaled to the strike. Pixels are rows, top row first, one character a pixel as `bitmap.setPixels` takes them (`.` off, `#` the darkest level, a hex digit for the others, two digits a pixel at 8 bits). Bitmaps the glyph places by reference are listed, not drawn into the rows. `advance` is the bitmap's, or the glyph's width scaled to the strike and rounded when it has no bitmap. `guide` lists closed polygons in strike pixels from the glyph origin (up to 65,536 points; empty beyond that or without an outline). A font without strikes answers with `strike` null. Refused: a glyph the font lacks, a strike the font lacks → {glyph, strike: {ppem, depth, label, ascent, descent, baseline, maxLevel} | null, hasStrikes, hasOutlines, advance, bitmap: {width, height, left, bottom, advance, rows} | null, references: [{glyph, x, y, hasBitmap}], guide: [[[x, y]]]}",
        has_doc,
        glyph_view
    )]
}

fn glyph_view(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("bitmap.glyphView", v)?;
    let font = s.font()?;
    let name = p.str("glyph")?;
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{}`", name.chars().take(64).collect::<String>())));
    }
    let has_strikes = !font.bitmap_strikes.is_empty();
    let strike = match p.get("strike") {
        Some(item) if item.is_object() => {
            let spec = strike_spec(&p, "strike", item)?;
            let Some(found) = font.bitmap_strikes.iter().find(|s| spec.matches(s)) else {
                return Err(p.bad(format!("the font has no strike {}", spec.label())));
            };
            Some(found)
        }
        Some(_) => return Err(p.bad("`strike` is an object {ppem, depth?}")),
        None => font.bitmap_strikes.first(),
    };
    let base = json!({"glyph": name, "hasStrikes": has_strikes, "hasOutlines": has_outlines(font)});
    let Some(strike) = strike else {
        return Ok(merge(base, json!({"strike": null, "advance": 0, "bitmap": null, "references": [], "guide": []})));
    };
    let scale = f64::from(strike.ppem) / f64::from(font.units_per_em.max(1));
    let own = strike.glyph(name);
    let advance = own.map_or_else(|| scaled_width(font, name, scale), |b| b.advance);
    let references: Vec<Value> = own
        .map(|b| b.references.iter().map(|r| json!({"glyph": r.glyph, "x": r.x, "y": r.y, "hasBitmap": strike.glyph(&r.glyph).is_some()})).collect())
        .unwrap_or_default();
    let bitmap = own.filter(|b| b.width > 0 && b.height > 0).map(
        |b| json!({"width": b.width, "height": b.height, "left": b.left, "bottom": b.bottom, "advance": b.advance, "rows": rows(b, strike.depth)}),
    );
    Ok(merge(
        base,
        json!({
            "strike": {
                "ppem": strike.ppem, "depth": strike.depth, "label": strike.label(), "ascent": strike.ascent,
                "descent": strike.descent, "baseline": 0, "maxLevel": max_level(strike.depth),
            },
            "advance": advance,
            "bitmap": bitmap,
            "references": references,
            "guide": guide(font, name, scale),
        }),
    ))
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
    a
}

/// The glyph's default-master width in strike pixels, rounded.
fn scaled_width(font: &Font, glyph: &str, scale: f64) -> i32 {
    let width = font.default_master().ok().and_then(|m| font.glyph(glyph).and_then(|g| g.layer(&m.id))).map_or(0.0, |l| l.width);
    let v = (width * scale).round();
    if v.is_finite() { v.clamp(-f64::from(i32::MAX), f64::from(i32::MAX)) as i32 } else { 0 }
}

/// The bitmap's rows, top row first, in the form `bitmap.setPixels` takes.
pub(super) fn rows(b: &StrikeGlyph, depth: u8) -> Vec<String> {
    (0..b.height)
        .map(|y| {
            let mut row = String::new();
            for x in 0..b.width {
                let level = b.pixel(depth, x, y);
                let top = level == max_level(depth);
                if depth == 8 {
                    row.push_str(&if level == 0 {
                        "..".to_string()
                    } else if top {
                        "##".to_string()
                    } else {
                        format!("{level:02x}")
                    });
                } else if level == 0 {
                    row.push('.');
                } else if top {
                    row.push('#');
                } else {
                    row.push(char::from_digit(u32::from(level), 16).unwrap_or('#'));
                }
            }
            row
        })
        .collect()
}

/// The glyph's default-master outline as closed polygons in strike pixels; empty without an outline, or with too many
/// points.
fn guide(font: &Font, glyph: &str, scale: f64) -> Vec<Vec<[f64; 2]>> {
    let Some(path) = font.default_master().ok().and_then(|m| font.outline(glyph, &m.id).ok()) else { return Vec::new() };
    if !scale.is_finite() {
        return Vec::new();
    }
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut current: Vec<[f64; 2]> = Vec::new();
    let mut total = 0usize;
    let point = |q: Point| [q.x * scale, q.y * scale];
    let mut too_many = false;
    flatten(path.elements().iter().copied(), GUIDE_TOLERANCE / scale.max(1e-6), |el| {
        if too_many {
            return;
        }
        match el {
            PathEl::MoveTo(q) => {
                if current.len() > 2 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                current.push(point(q));
            }
            PathEl::LineTo(q) => current.push(point(q)),
            PathEl::ClosePath => {
                if current.len() > 2 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
            }
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
        }
        total += 1;
        too_many = total > MAX_GUIDE_POINTS;
    });
    if current.len() > 2 {
        out.push(current);
    }
    if too_many {
        return Vec::new();
    }
    out.retain(|c| c.iter().all(|[x, y]| x.is_finite() && y.is_finite()));
    out
}
