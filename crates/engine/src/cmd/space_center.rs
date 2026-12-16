//! The Space Center headless: `spaceCenter.layout` reads a Space Center text (`/name`, `/name@layer`, `/?`, `/!`,
//! `/:group`, `\n`) and answers with its glyphs, advances, sidebearings and kerning; `spaceCenter.setValue` enters a
//! matrix value for one glyph. The text syntax and the values are `glyphcraft_textlayout::space_center`; the matrix
//! entry runs the row's spacing setter, so nothing stays linked as a metrics key would. Behaviour notes:
//! `docs/spec/08-spacing-kerning.md`; rows `spaceCenter.inputSyntax`, `spaceCenter.matrixEntry`.

use glyphcraft_textlayout::space_center::{Context, Input, MAX_TEXT_CHARS, Row, normalised_suffix, resolve, value};
use glyphcraft_textlayout::{Direction, LENGTH_RANGE, Options, Text, layout};
use serde_json::{Value, json};

use super::shared::master;
use super::*;
use crate::params::Params;

/// Most characters of a matrix entry.
const MAX_CELL_CHARS: usize = 64;
/// Most names `selection` lists.
const MAX_SELECTION: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "spaceCenter.layout",
            "Space Center Layout",
            [],
            None,
            "{text: string, before?: string, after?: string (control glyphs: their glyphs stand before and after every glyph of the text), suffix?: string (preferred suffix: each glyph is replaced by its variant with the suffix where the font has one), master?: id (default: the first master), current?: glyph name (what /? stands for; default: the first glyph), selection?: [glyph names] (what /! stands for), direction?: \"ltr\"|\"rtl\" (default ltr), kerning?: bool (default true)} read a Space Center text: a character is the glyph that encodes it, /name a glyph by name, /name@layer that glyph from the layer (or master) named, /? the current glyph, /! the selection, /:group every glyph in the kerning group, \\n or a line break a new line. Unknown names and layers are listed in `problems`; the text is cut at 10,000 glyphs → {master, count, glyphs: [{column, glyph, layer, advance, left, right, kern (before this glyph; 0 on a line's first)}], lines, replaced, problems}; left and right are null for an empty layer",
            has_doc,
            layout_query
        ),
        cmd!(
            "spaceCenter.setValue",
            "Set Space Center Value",
            [],
            None,
            "{glyph: name, row: \"width\"|\"left\"|\"right\", text: string (at most 64 characters), master?: id (default: the first master), layer?: id (default: the glyph's layer of the master)} enter a matrix value: a number, or = and an expression whose names are glyphs standing for their value in the same row and master (=n, =e+10, =(n+o)/2). It rounds halves up and runs spacing.setWidth, spacing.setLeftSidebearing or spacing.setRightSidebearing on the layer with that number; a refused entry changes nothing → {glyph, layer, row, value}",
            has_doc,
            set_value
        ),
    ]
}

fn limited(p: &Params, key: &str) -> Result<String> {
    let t = p.opt_str(key)?.unwrap_or_default();
    if t.chars().nth(MAX_TEXT_CHARS).is_some() {
        return Err(p.bad(format!("`{key}` holds at most {MAX_TEXT_CHARS} characters")));
    }
    Ok(t.to_string())
}

fn layout_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spaceCenter.layout", v)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let text = limited(&p, "text")?;
    let before = limited(&p, "before")?;
    let after = limited(&p, "after")?;
    let suffix = match p.opt_str("suffix")? {
        None => None,
        Some(t) => normalised_suffix(t).map_err(|e| p.bad(e))?,
    };
    let direction = match p.opt_str("direction")? {
        None | Some("ltr") => Direction::Ltr,
        Some("rtl") => Direction::Rtl,
        Some(other) => return Err(p.bad(format!("`direction` must be ltr or rtl, got `{}`", other.chars().take(32).collect::<String>()))),
    };
    let kerning = p.bool_or("kerning", true)?;
    let selection: Vec<String> = match p.opt_array("selection")? {
        Some(list) if list.len() > MAX_SELECTION => return Err(p.bad(format!("`selection` lists at most {MAX_SELECTION} glyphs"))),
        _ => p.opt_strings("selection")?.unwrap_or_default().into_iter().map(str::to_string).collect(),
    };
    let current = match p.opt_str("current")? {
        Some(name) if font.glyph(name).is_some() => Some(name.to_string()),
        Some(name) => return Err(p.bad(format!("the font has no glyph `{}`", name.chars().take(64).collect::<String>()))),
        None => font.glyphs.first().map(|g| g.name.clone()),
    };
    let cx = Context { current: current.as_deref(), selection: &selection };
    let input = Input { text: &text, before: &before, after: &after, suffix: suffix.as_deref() };
    let r = resolve(font, &master, &input, &cx);

    let mut shown = Text::new();
    shown.replace(0..0, r.items.clone()).map_err(|e| p.bad(e.to_string()))?;
    let mut options = Options { direction, line_width: *LENGTH_RANGE.end(), layers: Some(&r.layers), ..Options::default() };
    if !kerning {
        options.kerning = glyphcraft_textlayout::KerningMode::None;
    }
    let laid = layout(font, &master, &shown, &options).map_err(|e| p.bad(e.to_string()))?;
    let glyphs: Vec<Value> = r
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let placed = laid.placed.get(c.item);
            json!({
                "column": i,
                "glyph": c.glyph,
                "layer": c.layer,
                "advance": placed.map(|p| p.advance),
                "left": value(font, &c.glyph, &c.layer, Row::Left),
                "right": value(font, &c.glyph, &c.layer, Row::Right),
                "kern": placed.map_or(0.0, |p| p.kern),
            })
        })
        .collect();
    Ok(json!({
        "master": master,
        "count": glyphs.len(),
        "glyphs": glyphs,
        "lines": laid.lines.len(),
        "replaced": r.replaced,
        "problems": r.problems,
    }))
}

fn set_value(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spaceCenter.setValue", v)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", name.chars().take(64).collect::<String>())))?;
    let row_id = p.str("row")?;
    let row = Row::of_id(row_id)
        .ok_or_else(|| p.bad(format!("`row` must be width, left or right, got `{}`", row_id.chars().take(32).collect::<String>())))?;
    let typed = p.str("text")?;
    if typed.chars().nth(MAX_CELL_CHARS).is_some() {
        return Err(p.bad(format!("`text` holds at most {MAX_CELL_CHARS} characters")));
    }
    let layer = match p.opt_str("layer")? {
        Some(id) if glyph.layers.iter().any(|l| l.id == id) => id.to_string(),
        Some(id) => return Err(p.bad(format!("`{}` has no layer `{}`", glyph.name, id.chars().take(64).collect::<String>()))),
        None => glyph.layer(&master).map(|l| l.id.clone()).ok_or_else(|| p.bad(format!("`{}` has no layer in master `{master}`", glyph.name)))?,
    };
    let number = glyphcraft_textlayout::space_center::entered_value(font, &master, row, typed).map_err(|e| p.bad(e))?;
    let glyph = glyph.name.clone();
    s.execute(row.setter(), &json!({"glyphs": [glyph], "layer": layer, "value": number}))?;
    Ok(json!({"glyph": glyph, "layer": layer, "row": row.id(), "value": number}))
}
