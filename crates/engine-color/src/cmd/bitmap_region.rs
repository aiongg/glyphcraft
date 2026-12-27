//! Rectangles of pixels in a strike bitmap: `bitmap.editRegion` moves, copies, clears and flips
//! one, `bitmap.copyRegion` and `bitmap.pasteRegion` carry one as rows of text, and
//! `bitmap.toolList` names the Bitmap Glyph Editor's tools. Also the bitmaps of references a
//! newly built composite gets ([`reference_composites`]).
//!
//! A rectangle is `{x, y, width, height}` in pixels, its bottom-left corner counted from the glyph
//! origin. These commands work on the glyph's own pixels: bitmaps drawn by reference stay.
//! A pixel drawn over another takes the darker level, as references do.

pub use glyphcraft_engine_base::cmd::bitmap_region::*;

use glyphcraft_model::strike::{self, BitmapStrike, StrikeGlyph};
use glyphcraft_model::{Font, Shape};
use glyphcraft_tools::bitmap_driver::DriverTool;
use serde_json::{Value, json};

use super::bitmap_edit::{fits, one_strike, pair, parse_levels, put_bitmaps, quote, rebox, scaled_advance, strike_param, union, whole};
use super::{CommandSpec, always, cmd, has_doc};
use crate::params::Params;
use crate::{Result, Session};

/// A lit pixel `(x, y, level)`, x and y from the glyph origin, y upwards.
type Lit = (i64, i64, u8);

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "bitmap.editRegion",
            "Edit Pixel Region",
            [],
            None,
            "{glyph, strike: {ppem: number, depth?: number (needed when the font has the size at several depths)}, rect: {x, y, width, height} (pixels; x and y are the bottom-left corner from the glyph origin; width and height 1 to 1024), op: \"move\" | \"copy\" | \"clear\" | \"flipH\" | \"flipV\", dx?: number, dy?: number (pixels right and up; move and copy take at least one)} changes a rectangle of the glyph's own pixels as one undo step. move takes the lit pixels away and draws them dx, dy further on; copy leaves them and draws them there too; a pixel drawn over another takes the darker level and blank pixels draw nothing. flipH and flipV mirror the rectangle in place. The bitmap grows to take the pixels drawn and does not shrink. References and the advance stay. An edit that changes no pixel makes no undo step. Refused, changing nothing: a glyph or strike the font lacks, a glyph without a bitmap in the strike, an unknown op, dx or dy with another op, a bitmap wider or taller than 1,024 pixels or starting beyond ±32767 → {glyph, strike, changed, width, height, left, bottom}",
            has_doc,
            edit_region
        ),
        cmd!(
            query "bitmap.copyRegion",
            "Copy Pixel Region",
            [],
            None,
            "{glyph, strike: {ppem: number, depth?: number}, rect: {x, y, width, height}} the rectangle of the glyph's own pixels as rows in the form `bitmap.setPixels` takes, top row first. Its `depth`, `at` and `rows` are what `bitmap.pasteRegion` takes. Refused: a glyph or strike the font lacks, a glyph without a bitmap in the strike → {glyph, strike, depth, at: [x, y], width, height, rows}",
            has_doc,
            copy_region
        ),
        cmd!(
            "bitmap.pasteRegion",
            "Paste Pixel Region",
            [],
            None,
            "{glyph, strike: {ppem: number, depth?: number}, rows: [string] (top row first, as `bitmap.setPixels` takes them), at: [x, y] (the rows' bottom-left corner in pixels from the glyph origin), depth?: 1 | 2 | 4 | 8 (the depth the rows were written at, default the strike's: it says how many characters a pixel takes and what `#` means)} draws the rows' lit pixels over the glyph's bitmap as one undo step, making the bitmap when the strike has none; a pixel drawn over another takes the darker level and blank pixels draw nothing. A level above the strike's darkest draws the darkest, with a warning. Rows without a lit pixel change nothing. Refused, changing nothing: a glyph or strike the font lacks, rows of different lengths or over 1,024 pixels, a character that is not a level, a bitmap wider or taller than 1,024 pixels or starting beyond ±32767 → {glyph, strike, changed, width, height, left, bottom, warnings?: [string]}",
            has_doc,
            paste_region
        ),
        cmd!(
            query "bitmap.toolList",
            "Bitmap Tools",
            [],
            None,
            "{} the Bitmap Glyph Editor's tools; `tool` is the word for one, `id` its id in the tool list → {tools: [{tool, id, label}]}",
            always,
            tool_list
        ),
    ]
}

/// The glyph and strike a region command names.
fn target<'a>(p: &Params<'_>, font: &'a Font, v: &'a Value) -> Result<(&'a str, usize, &'a BitmapStrike)> {
    let Some(name) = v.get("glyph").and_then(Value::as_str) else { return Err(p.bad("`glyph` is required: a glyph name")) };
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{}`", quote(name))));
    }
    let index = one_strike(p, font, strike_param(p, "strike")?)?;
    let Some(strike) = font.bitmap_strikes.get(index) else { return Err(p.bad("the strike is gone")) };
    Ok((name, index, strike))
}

/// `rect` as a box `(left, bottom, right, top)`.
fn rect_param(p: &Params<'_>) -> Result<(i64, i64, i64, i64)> {
    let c = i64::from(strike::MAX_STRIKE_COORDINATE);
    let side = i64::from(strike::MAX_STRIKE_BITMAP_SIDE);
    let bad = || p.bad(format!("`rect` must be {{x, y, width, height}}: x and y within ±{c}, width and height from 1 to {side}"));
    let Some(r) = p.get("rect").filter(|r| r.is_object()) else { return Err(bad()) };
    let field = |key: &str, min: i64, max: i64| r.get(key).and_then(|v| whole(v, min, max)).ok_or_else(bad);
    let (x, y) = (field("x", -c, c)?, field("y", -c, c)?);
    let (w, h) = (field("width", 1, side)?, field("height", 1, side)?);
    Ok((x, y, x + w, y + h))
}

/// The lit pixels of `g` inside the box.
fn lit_in(g: &StrikeGlyph, depth: u8, (left, bottom, right, top): (i64, i64, i64, i64)) -> Vec<Lit> {
    let top_row = i64::from(g.bottom) + i64::from(g.height) - 1;
    let mut out = Vec::new();
    for row in 0..g.height {
        let y = top_row - i64::from(row);
        if y < bottom || y >= top {
            continue;
        }
        for col in 0..g.width {
            let x = i64::from(g.left) + i64::from(col);
            let level = g.pixel(depth, col, row);
            if level > 0 && x >= left && x < right {
                out.push((x, y, level));
            }
        }
    }
    out
}

/// The column and row (from the top) of `(x, y)` in `g`.
fn cell(g: &StrikeGlyph, x: i64, y: i64) -> Option<(u16, u16)> {
    let col = u16::try_from(x - i64::from(g.left)).ok()?;
    let row = u16::try_from(i64::from(g.bottom) + i64::from(g.height) - 1 - y).ok()?;
    Some((col, row))
}

/// `old` with the pixels of `clear` blanked and then those of `draw` drawn over, its box grown to
/// take what is drawn.
fn redrawn(p: &Params<'_>, old: &StrikeGlyph, depth: u8, clear: &[Lit], draw: &[Lit]) -> Result<StrikeGlyph> {
    let grown = draw.iter().fold(old.pixel_box(), |b, &(x, y, _)| Some(union(b, (x, y, x + 1, y + 1))));
    let mut out = match grown {
        Some(b) if grown != old.pixel_box() => {
            fits(p, &format!("the bitmap of `{}`", quote(&old.glyph)), b)?;
            let c = i64::from(strike::MAX_STRIKE_COORDINATE);
            if b.0.abs() > c || b.1.abs() > c {
                return Err(p.bad(format!("the bitmap of `{}` would start beyond ±{c} pixels", quote(&old.glyph))));
            }
            rebox(old, depth, b)
        }
        _ => old.clone(),
    };
    for &(x, y, _) in clear {
        if let Some((col, row)) = cell(&out, x, y) {
            out.set_pixel(depth, col, row, 0);
        }
    }
    for &(x, y, level) in draw {
        if let Some((col, row)) = cell(&out, x, y) {
            let level = level.max(out.pixel(depth, col, row));
            out.set_pixel(depth, col, row, level);
        }
    }
    Ok(out)
}

fn edit_region(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("bitmap.editRegion", v)?;
    let font = s.font()?;
    let (name, index, strike) = target(&p, font, v)?;
    let rect = rect_param(&p)?;
    let op = p.str("op")?;
    let c = i64::from(strike::MAX_STRIKE_COORDINATE);
    let (dx, dy) = (p.opt_int("dx", -c, c)?, p.opt_int("dy", -c, c)?);
    let label = match op {
        "move" => "Move Pixels",
        "copy" => "Copy Pixels",
        "clear" => "Clear Pixels",
        "flipH" | "flipV" => "Flip Pixels",
        other => return Err(p.bad(format!("`op` must be move, copy, clear, flipH or flipV, got `{}`", quote(other)))),
    };
    let moving = matches!(op, "move" | "copy");
    if moving && dx.is_none() && dy.is_none() {
        return Err(p.bad(format!("op {op} needs `dx` or `dy`")));
    }
    if !moving && (dx.is_some() || dy.is_some()) {
        return Err(p.bad("`dx` and `dy` go with op move or copy"));
    }
    let Some(old) = strike.glyph(name) else {
        return Err(p.bad(format!("strike {} has no bitmap for `{}`", strike.label(), quote(name))));
    };
    let lit = lit_in(old, strike.depth, rect);
    let (dx, dy) = (dx.unwrap_or(0), dy.unwrap_or(0));
    let (left, bottom, right, top) = rect;
    let draw: Vec<Lit> = lit
        .iter()
        .filter_map(|&(x, y, l)| match op {
            "move" | "copy" => Some((x + dx, y + dy, l)),
            "flipH" => Some((left + right - 1 - x, y, l)),
            "flipV" => Some((x, bottom + top - 1 - y, l)),
            _ => None,
        })
        .collect();
    let clear: &[Lit] = if op == "copy" { &[] } else { &lit };
    let new = redrawn(&p, old, strike.depth, clear, &draw)?;
    let changed = new != *old;
    let out = region_result(name, strike, &new, changed);
    if changed {
        s.edit(label, |font| {
            put_bitmaps(font, vec![(index, vec![new])]);
            Ok(())
        })?;
    }
    Ok(out)
}

fn region_result(name: &str, strike: &BitmapStrike, g: &StrikeGlyph, changed: bool) -> Value {
    json!({
        "glyph": name, "strike": strike.label(), "changed": changed,
        "width": g.width, "height": g.height, "left": g.left, "bottom": g.bottom,
    })
}

fn copy_region(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("bitmap.copyRegion", v)?;
    let font = s.font()?;
    let (name, _, strike) = target(&p, font, v)?;
    let rect = rect_param(&p)?;
    let Some(old) = strike.glyph(name) else {
        return Err(p.bad(format!("strike {} has no bitmap for `{}`", strike.label(), quote(name))));
    };
    let region = rebox(old, strike.depth, rect);
    Ok(json!({
        "glyph": name, "strike": strike.label(), "depth": strike.depth, "at": [rect.0, rect.1],
        "width": region.width, "height": region.height, "rows": super::bitmap_view::rows(&region, strike.depth),
    }))
}

fn paste_region(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("bitmap.pasteRegion", v)?;
    let font = s.font()?;
    let (name, index, strike) = target(&p, font, v)?;
    let Some(rows) = p.opt_array("rows")? else { return Err(p.bad("`rows` is required")) };
    let c = i64::from(strike::MAX_STRIKE_COORDINATE);
    let Some((at_x, at_y)) = pair(&p, "at", -c, c)? else { return Err(p.bad("`at` is required: [x, y]")) };
    let written = match p.opt_int("depth", 1, 8)? {
        None => strike.depth,
        Some(d @ (1 | 2 | 4 | 8)) => u8::try_from(d).unwrap_or(strike.depth),
        Some(d) => return Err(p.bad(format!("`depth` must be 1, 2, 4 or 8, got {d}"))),
    };
    // Any digit is read, so that a darker level than the strike holds can be clamped.
    let (width, height, levels) = parse_levels(&p, rows, written, if written == 8 { u8::MAX } else { 15 })?;
    let top = strike::max_level(strike.depth);
    let mut clamped = 0usize;
    let mut draw = Vec::new();
    for (i, &level) in levels.iter().enumerate() {
        if level == 0 {
            continue;
        }
        let (Some(row), Some(col)) = (i.checked_div(width), i.checked_rem(width)) else { break };
        clamped += usize::from(level > top);
        let y = at_y + height.saturating_sub(1 + row) as i64;
        draw.push((at_x + col as i64, y, level.min(top)));
    }
    let existing = strike.glyph(name);
    let old = match existing {
        Some(g) => g.clone(),
        None => StrikeGlyph::empty(name, scaled_advance(font, name, strike.ppem)?),
    };
    let new = redrawn(&p, &old, strike.depth, &[], &draw)?;
    // A paste of nothing makes no bitmap.
    let changed = new != old;
    let mut out = region_result(name, strike, &new, changed);
    if clamped > 0
        && let Some(o) = out.as_object_mut()
    {
        o.insert(
            "warnings".into(),
            json!([format!("{clamped} {pixel} darker than level {top} drew at {top}", pixel = glyphcraft_model::noun(clamped, "pixel", "pixels"))]),
        );
    }
    if changed {
        s.edit("Paste Pixels", |font| {
            put_bitmaps(font, vec![(index, vec![new])]);
            Ok(())
        })?;
    }
    Ok(out)
}

fn tool_list(_: &mut Session, _: &Value) -> Result<Value> {
    let tools: Vec<Value> = DriverTool::all().map(|t| json!({"tool": t.word(), "id": t.id(), "label": t.label()})).collect();
    Ok(json!({ "tools": tools }))
}
