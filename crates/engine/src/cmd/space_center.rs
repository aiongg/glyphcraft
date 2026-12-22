//! The Space Center headless: `spaceCenter.layout` reads a Space Center text (`/name`, `/name@layer`, `/?`, `/!`,
//! `/:group`, `\n`) and answers with its glyphs, advances, sidebearings and kerning; `spaceCenter.setValue` enters a
//! matrix value for one glyph. The text syntax and the values are `glyphcraft_textlayout::space_center`; the matrix
//! entry runs the row's spacing setter, so nothing stays linked as a metrics key would. Behaviour notes:
//! `docs/spec/08-spacing-kerning.md`; rows `spaceCenter.inputSyntax`, `spaceCenter.matrixEntry`.

use glyphcraft_model::MAX_NAME_LEN;
use glyphcraft_textlayout::space_center::{
    Context, Input, LINE_SPACE_RANGE, MAX_OVERLAY_LAYERS, MAX_TEXT_CHARS, Resolved, Row, TRACKING_RANGE, WrapGlyph, breaks_after, layer_named,
    normalised_suffix, resolve, track, value, waterfall_sizes, wrap_rows, x_height,
};
use glyphcraft_textlayout::{Direction, Item, LENGTH_RANGE, Layout, Options, Text, layout};
use serde_json::{Value, json};

use super::shared::master;
use super::*;
use crate::params::Params;

/// Most characters of a matrix entry.
const MAX_CELL_CHARS: usize = 64;
/// Most names `selection` lists.
const MAX_SELECTION: usize = 10_000;
/// The window's sizes in points, and the size it starts at.
const SIZE_RANGE: std::ops::RangeInclusive<f64> = 4.0..=1_000.0;
const DEFAULT_SIZE: f64 = 72.0;
/// How near a glyph's edge, in points, a press grabs its margin when `grip` is not given.
const DEFAULT_GRIP: f64 = 6.0;
/// Largest drag `spaceCenter.interpret` reads, in font units.
const MAX_DRAG: f64 = 100_000.0;

/// How the window shows the text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineMode {
    /// Several lines, wrapped at the width.
    Multi,
    /// One line, line breaks take no room.
    Single,
    /// The one line at a series of sizes.
    Waterfall,
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "spaceCenter.layout",
            "Space Center Layout",
            [],
            None,
            "{text: string, before?: string, after?: string (control glyphs: their glyphs stand before and after every glyph of the text), suffix?: string (preferred suffix: each glyph is replaced by its variant with the suffix where the font has one), master?: id (default: the first master), current?: glyph name (what /? stands for; default: the first glyph), selection?: [glyph names] (what /! stands for), direction?: \"ltr\"|\"rtl\" (default ltr), kerning?: bool (default true), lineMode?: \"multi\"|\"single\"|\"waterfall\" (default multi), size?: points (4 to 1000, default 72), width?: font units (1 to 1000000; the length multi-line text wraps at, default: only at its own line breaks), overlays?: [layer names] (at most 8: layers drawn over each glyph), tracking?: font units (-1000 to 1000, default 0: added between neighbouring glyphs of a line), lineSpace?: multiple of the master's line height (0.5 to 4, default 1), beam?: true | y in font units (true: half the x-height; each glyph's sidebearings measured at that height)} read a Space Center text: a character is the glyph that encodes it, /name a glyph by name, /name@layer that glyph from the layer (or master) named, /? the current glyph, /! the selection, /:group every glyph in the kerning group, \\n or a line break a new line. Unknown names and layers are listed in `problems`; the text is cut at 10,000 glyphs. `multi` lays the text out in lines (its own breaks, and rows cut at `width` after the last glyph `space` that fits, which may hang past it, else before the glyph that overflows; right-to-left rows are cut from the right end, where the text starts); `single` lays it out as one line; `waterfall` as one line at each size from the window's list (9, 10, 12, 14, 18, 24, 36, 48, 72, 96) below `size`, then `size`. An overlay name is read as after `/name@`: a layer of the master by name or id, else any layer of the glyph, else the master of that name → {master, lineMode, size, count, glyphs: [{column, line, glyph, layer, advance, left, right, kern (before this glyph; 0 on a line's first), x (where its advance starts, in font units from the visual left end of its line, tracking included), breaksAfter (a typed space or the space glyph: a line may wrap after it), beam: [left, right]|null (only with `beam`; null where the beam meets no outline), overlays: [{name, layer}] (the overlay layers this glyph has; only with `overlays`)}], lines, lineHeight (font units from one line to the next), ascender, tracking, lineSpace, beam: y|null, rows: [{line, size, columns: [first, after the last], length (font units), points (the row's length at its size)}], overlays?: [names] (only with `overlays`), replaced, problems}; one row for each line (`multi`, `single`) or each size (`waterfall`); left and right are null for an empty layer",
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
        cmd!(
            query "spaceCenter.interpret",
            "Interpret Space Center Gesture",
            [],
            None,
            "{gesture: {kind: \"key\", key: \"left\"|\"right\"|\"up\"|\"down\", mods?: {shift?, alt?, cmd?, ctrl?}} | {kind: \"drag\", grip: \"left\"|\"right\"|\"body\", dx: font units, mods?}, glyph: name, layer?: id (default: the glyph's layer of the master), master?: id (default: the first master)} what an arrow key on the selected glyph or a finished drag in the Space Center preview runs. Left and Right move the right margin's edge that way, with Alt the left margin's, with Ctrl+Cmd the outline inside the width; the step is 1, 10 with Shift, 100 with Shift+Cmd; Up, Down, Ctrl alone and Cmd alone run nothing. A drag from a left grip grows the left margin when dragged left, from a right grip grows the right margin when dragged right, from the body shifts the outline; it is rounded to a whole unit and less than half a unit runs nothing; with Alt it edits every master layer of the glyph in one command.batch, one undo step → {label: string|null, commands: [{command, params}], run: {command, params}|null (the one call to make: the command, or a command.batch of several)}",
            has_doc,
            interpret
        ),
        cmd!(
            query "spaceCenter.hit",
            "Space Center Hit Test",
            [],
            None,
            "{…the parameters of spaceCenter.layout, x: points, y: points, grip?: points (default 6)} the glyph of a matrix column under a point of the preview: rows are stacked from y 0 downwards, each a line height tall at its size (one row per line, or per size in a waterfall), and x runs from the row's visual left end, at the row's size. A point within `grip` of a glyph's left edge grabs the left margin, of its right edge the right margin (the left wins where both are near), elsewhere the body → {glyph: name|null, column, layer, line, row, grip: \"left\"|\"right\"|\"body\"|null, at: font units from the glyph's left edge}",
            has_doc,
            hit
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
    let mode = match p.opt_str("lineMode")? {
        None | Some("multi") => LineMode::Multi,
        Some("single") => LineMode::Single,
        Some("waterfall") => LineMode::Waterfall,
        Some(other) => {
            return Err(p.bad(format!("`lineMode` must be multi, single or waterfall, got `{}`", other.chars().take(32).collect::<String>())));
        }
    };
    let size = p.opt_f64("size")?.unwrap_or(DEFAULT_SIZE);
    if !SIZE_RANGE.contains(&size) {
        return Err(p.bad(format!("`size` lies between {} and {} points", SIZE_RANGE.start(), SIZE_RANGE.end())));
    }
    let width = match p.opt_f64("width")? {
        Some(w) if LENGTH_RANGE.contains(&w) => w,
        Some(_) => return Err(p.bad(format!("`width` lies between {} and {} font units", LENGTH_RANGE.start(), LENGTH_RANGE.end()))),
        None => *LENGTH_RANGE.end(),
    };
    let overlays = overlay_names(&p)?;
    let tracking = p.opt_f64("tracking")?.unwrap_or(0.0);
    if !TRACKING_RANGE.contains(&tracking) {
        return Err(p.bad(format!("`tracking` lies between {} and {} font units", TRACKING_RANGE.start(), TRACKING_RANGE.end())));
    }
    let line_space = p.opt_f64("lineSpace")?.unwrap_or(1.0);
    if !LINE_SPACE_RANGE.contains(&line_space) {
        return Err(p.bad(format!("`lineSpace` lies between {} and {} line heights", LINE_SPACE_RANGE.start(), LINE_SPACE_RANGE.end())));
    }
    let beam = match p.get("beam") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(x_height(font, &master) / 2.0),
        Some(v) => match v.as_f64() {
            Some(y) if y.is_finite() && y.abs() <= glyphcraft_model::MAX_COORDINATE => Some(y),
            _ => return Err(p.bad("`beam` must be true, false or a height in font units")),
        },
    };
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
    // The layout breaks lines only where the text does; multi-line text is then cut into rows at `width`.
    let line_height = if line_space == 1.0 {
        None
    } else {
        font.masters
            .iter()
            .find(|m| m.id == master)
            .map(|m| glyphcraft_textlayout::line_height(font, m) * line_space)
            .filter(|h| h.is_finite())
            .map(|h| h.clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()))
    };
    let mut options = Options {
        direction,
        line_width: *LENGTH_RANGE.end(),
        line_height,
        single_line: mode != LineMode::Multi,
        layers: Some(&r.layers),
        ..Options::default()
    };
    if !kerning {
        options.kerning = glyphcraft_textlayout::KerningMode::None;
    }
    let mut laid = layout(font, &master, &shown, &options).map_err(|e| p.bad(e.to_string()))?;
    track(&mut laid, tracking);
    let rtl = laid.direction == Direction::Rtl;
    let cuts = cut_rows(&laid, &r, mode == LineMode::Multi, width, direction == Direction::Rtl);
    let n = laid.placed.len();
    let mut row_of = vec![0usize; n];
    let mut starts_row = vec![false; n];
    for (index, cut) in cuts.iter().enumerate() {
        for &item in &cut.items {
            if let Some(slot) = row_of.get_mut(item) {
                *slot = index;
            }
        }
        if let Some(slot) = cut.items.iter().min().and_then(|&first| starts_row.get_mut(first)) {
            *slot = true;
        }
    }
    let glyphs: Vec<Value> = r
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let placed = laid.placed.get(c.item);
            let first = starts_row.get(c.item).copied().unwrap_or(false);
            let row = row_of.get(c.item).copied().unwrap_or(0);
            // From the row's visual left end. A right-to-left line runs leftwards from 0; its visual left end is at
            // -length.
            let x = placed.zip(cuts.get(row)).map(|(pl, cut)| {
                let from_line = if rtl { pl.x + laid.lines.get(cut.line).map_or(0.0, |l| l.length) } else { pl.x };
                from_line - cut.start
            });
            let breaks_after = matches!(r.items.get(c.item), Some(Item::Glyph { typed: Some(' '), .. })) || c.glyph == "space";
            let mut entry = json!({
                "column": i,
                "line": row,
                "glyph": c.glyph,
                "layer": c.layer,
                "advance": placed.map(|p| p.advance),
                "left": value(font, &c.glyph, &c.layer, Row::Left),
                "right": value(font, &c.glyph, &c.layer, Row::Right),
                "kern": if first { 0.0 } else { placed.map_or(0.0, |p| p.kern) },
                "x": x,
                "breaksAfter": breaks_after,
            });
            if let (Some(y), Some(m)) = (beam, entry.as_object_mut()) {
                let at = font
                    .glyph(&c.glyph)
                    .and_then(|g| Some((g, g.layers.iter().find(|l| l.id == c.layer)?)))
                    .and_then(|(g, layer)| glyphcraft_spacing::glyph_sidebearings_at_height(font, g, layer, y).ok().flatten());
                m.insert("beam".into(), at.map_or(Value::Null, |(left, right)| json!([left, right])));
            }
            if !overlays.is_empty()
                && let Some(m) = entry.as_object_mut()
            {
                let has: Vec<Value> = overlays
                    .iter()
                    .filter_map(|name| layer_named(font, &c.glyph, &master, name).map(|layer| json!({"name": name, "layer": layer})))
                    .collect();
                m.insert("overlays".into(), Value::Array(has));
            }
            entry
        })
        .collect();
    let upm = f64::from(font.units_per_em.max(1));
    let row = |line: usize, size: f64, columns: [usize; 2], length: f64| json!({"line": line, "size": size, "columns": columns, "length": length, "points": length * size / upm});
    let rows: Vec<Value> = match mode {
        LineMode::Waterfall => {
            cuts.first().map(|c| waterfall_sizes(size).into_iter().map(|at| row(0, at, c.columns, c.length)).collect()).unwrap_or_default()
        }
        LineMode::Single | LineMode::Multi => cuts.iter().enumerate().map(|(i, c)| row(i, size, c.columns, c.length)).collect(),
    };
    let mut reply = json!({
        "master": master,
        "lineMode": match mode { LineMode::Multi => "multi", LineMode::Single => "single", LineMode::Waterfall => "waterfall" },
        "size": size,
        "count": glyphs.len(),
        "glyphs": glyphs,
        "lines": cuts.len(),
        "lineHeight": laid.line_height,
        "ascender": laid.ascender,
        "tracking": tracking,
        "lineSpace": line_space,
        "beam": beam,
        "rows": rows,
        "replaced": r.replaced,
        "problems": r.problems,
    });
    if !overlays.is_empty()
        && let Some(m) = reply.as_object_mut()
    {
        m.insert("overlays".into(), json!(overlays));
    }
    Ok(reply)
}

/// One row of the laid-out text: the laid-out line it is cut from, where it starts from that line's visual left end,
/// the items it shows, its length in font units and its columns (first, after the last).
struct Cut {
    line: usize,
    start: f64,
    items: Vec<usize>,
    length: f64,
    columns: [usize; 2],
}

/// The rows of `laid`: one for each line, or, with `wrap`, each line cut at `width` as the window cuts it
/// ([`wrap_rows`]).
fn cut_rows(laid: &Layout, r: &Resolved, wrap: bool, width: f64, rtl: bool) -> Vec<Cut> {
    // How many columns stand before each item.
    let n = laid.placed.len();
    let mut has_column = vec![false; n];
    for c in &r.columns {
        if let Some(slot) = has_column.get_mut(c.item) {
            *slot = true;
        }
    }
    let mut before = Vec::with_capacity(n.saturating_add(1));
    let mut count = 0usize;
    for &has in &has_column {
        before.push(count);
        if has {
            count += 1;
        }
    }
    let columns_before = |item: usize| before.get(item).copied().unwrap_or(count);
    let mut out = Vec::new();
    for (index, line) in laid.lines.iter().enumerate() {
        let whole = || Cut {
            line: index,
            start: 0.0,
            items: line.items.clone().collect(),
            length: line.length,
            columns: [columns_before(line.items.start), columns_before(line.items.end)],
        };
        if !wrap {
            out.push(whole());
            continue;
        }
        // The line's glyphs in visual order; a line break and other items without an advance take no place.
        let mut shown: Vec<(usize, WrapGlyph)> = line
            .items
            .clone()
            .filter_map(|i| {
                let p = laid.placed.get(i)?;
                if p.glyph.is_none() && p.advance <= 0.0 {
                    return None;
                }
                // A right-to-left line runs leftwards from 0; its visual left edge is at -length.
                let offset = if rtl { p.x + line.length } else { p.x };
                Some((i, WrapGlyph { offset, advance: p.advance, breaks_after: breaks_after(r.items.get(i), p.glyph.as_deref()) }))
            })
            .collect();
        shown.sort_by(|a, b| a.1.offset.total_cmp(&b.1.offset));
        let glyphs: Vec<WrapGlyph> = shown.iter().map(|(_, g)| *g).collect();
        for range in wrap_rows(&glyphs, width, rtl) {
            let part = shown.get(range).unwrap_or_default();
            let (Some((_, a)), Some((_, b))) = (part.first(), part.last()) else {
                out.push(whole());
                continue;
            };
            let items: Vec<usize> = part.iter().map(|(i, _)| *i).collect();
            let first = items.iter().copied().min().unwrap_or(line.items.start);
            let last = items.iter().copied().max().unwrap_or(first);
            out.push(Cut {
                line: index,
                start: a.offset,
                length: b.offset + b.advance - a.offset,
                columns: [columns_before(first), columns_before(last.saturating_add(1))],
                items,
            });
        }
    }
    out
}

/// The overlay layer names `overlays` gives: trimmed, each once, at most [`MAX_OVERLAY_LAYERS`].
fn overlay_names(p: &Params) -> Result<Vec<String>> {
    let Some(names) = p.opt_strings("overlays")? else { return Ok(Vec::new()) };
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if name.is_empty() || name.len() > MAX_NAME_LEN {
            return Err(p.bad(format!("a layer name in `overlays` has 1 to {MAX_NAME_LEN} bytes")));
        }
        if !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
        if out.len() > MAX_OVERLAY_LAYERS {
            return Err(p.bad(format!("`overlays` names at most {MAX_OVERLAY_LAYERS} layers")));
        }
    }
    Ok(out)
}

fn set_value(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spaceCenter.setValue", v)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", name.chars().take(64).collect::<String>())))?;
    // A glyph named on its own is refused, where `spacing.*` would skip it in silence.
    crate::check_unlocked(glyph)?;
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

// ---------- gestures ----------

/// The modifier keys of a gesture.
#[derive(Clone, Copy, Default)]
struct Mods {
    shift: bool,
    alt: bool,
    cmd: bool,
    ctrl: bool,
}

fn mods_of(p: &Params, gesture: &serde_json::Map<String, Value>) -> Result<Mods> {
    let Some(given) = gesture.get("mods").filter(|m| !m.is_null()) else { return Ok(Mods::default()) };
    let given = given.as_object().ok_or_else(|| p.bad("`gesture.mods` must be an object of shift, alt, cmd and ctrl"))?;
    let flag = |key: &str| -> Result<bool> {
        match given.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(p.bad(format!("`gesture.mods.{key}` must be true or false"))),
        }
    };
    Ok(Mods { shift: flag("shift")?, alt: flag("alt")?, cmd: flag("cmd")?, ctrl: flag("ctrl")? })
}

/// The step of an arrow key: 100 with Shift and Cmd, 10 with Shift, else 1.
fn step(m: Mods) -> f64 {
    if m.shift && m.cmd && !m.ctrl {
        100.0
    } else if m.shift {
        10.0
    } else {
        1.0
    }
}

/// The command and amount an arrow key runs: `sign` is its direction on screen (-1 Left, 1
/// Right). Left and Right move the right margin's edge, Alt the left margin's, Ctrl+Cmd the
/// outline. `None` for Ctrl alone and Cmd without Shift.
fn key_command(sign: f64, m: Mods) -> Option<(&'static str, f64)> {
    let s = step(m);
    if m.ctrl && m.cmd {
        return Some(("spacing.shiftOutlineRight", sign * s));
    }
    if m.alt {
        return Some(("spacing.increaseLeftSidebearing", -sign * s));
    }
    if m.ctrl || (m.cmd && !m.shift) {
        return None;
    }
    Some(("spacing.increaseRightSidebearing", sign * s))
}

fn label_of(command: &str) -> &'static str {
    match command {
        "spacing.increaseLeftSidebearing" => "Increase Left Sidebearing",
        "spacing.increaseRightSidebearing" => "Increase Right Sidebearing",
        _ => "Shift Outline Right",
    }
}

fn interpret(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spaceCenter.interpret", v)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("the font has no glyph `{}`", name.chars().take(64).collect::<String>())))?;
    let layer = match p.opt_str("layer")? {
        Some(id) if glyph.layers.iter().any(|l| l.id == id) => id.to_string(),
        Some(id) => return Err(p.bad(format!("`{}` has no layer `{}`", glyph.name, id.chars().take(64).collect::<String>()))),
        None => glyph.layer(&master).map(|l| l.id.clone()).ok_or_else(|| p.bad(format!("`{}` has no layer in master `{master}`", glyph.name)))?,
    };
    let gesture = p.opt_object("gesture")?.ok_or_else(|| p.bad("`gesture` is required: {kind: key, key, mods} or {kind: drag, grip, dx, mods}"))?;
    let mods = mods_of(&p, gesture)?;
    let text = |key: &str| gesture.get(key).and_then(Value::as_str).unwrap_or_default();
    // The command, the amount and the layers it runs on.
    let planned: Option<(&'static str, f64, Vec<String>)> = match text("kind") {
        "key" => {
            let sign = match text("key") {
                "left" => Some(-1.0),
                "right" => Some(1.0),
                "up" | "down" => None,
                other => {
                    return Err(p.bad(format!("`gesture.key` must be left, right, up or down, got `{}`", other.chars().take(32).collect::<String>())));
                }
            };
            sign.and_then(|sign| key_command(sign, mods)).map(|(command, amount)| (command, amount, vec![layer.clone()]))
        }
        "drag" => {
            let dx = gesture.get("dx").and_then(Value::as_f64).filter(|d| d.is_finite() && d.abs() <= MAX_DRAG);
            let dx = dx.ok_or_else(|| p.bad(format!("`gesture.dx` must be a number of font units from -{MAX_DRAG} to {MAX_DRAG}")))?.round();
            let (command, amount) = match text("grip") {
                "left" => ("spacing.increaseLeftSidebearing", -dx),
                "right" => ("spacing.increaseRightSidebearing", dx),
                "body" => ("spacing.shiftOutlineRight", dx),
                other => {
                    return Err(p.bad(format!("`gesture.grip` must be left, right or body, got `{}`", other.chars().take(32).collect::<String>())));
                }
            };
            let layers: Vec<String> =
                if mods.alt { font.masters.iter().filter_map(|m| glyph.layer(&m.id).map(|l| l.id.clone())).collect() } else { Vec::new() };
            let layers = if layers.is_empty() { vec![layer.clone()] } else { layers };
            (dx != 0.0).then_some((command, amount, layers))
        }
        other => return Err(p.bad(format!("`gesture.kind` must be key or drag, got `{}`", other.chars().take(32).collect::<String>()))),
    };
    let Some((command, amount, layers)) = planned else {
        return Ok(json!({"label": null, "commands": [], "run": null}));
    };
    let label = label_of(command);
    let glyph = glyph.name.clone();
    let commands: Vec<Value> =
        layers.iter().map(|l| json!({"command": command, "params": {"glyphs": [glyph], "layer": l, "amount": amount}})).collect();
    let run = match commands.as_slice() {
        [one] => one.clone(),
        _ => json!({"command": "command.batch", "params": {"label": label, "steps": commands}}),
    };
    Ok(json!({"label": label, "commands": commands, "run": run}))
}

// ---------- hit test ----------

fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn hit(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spaceCenter.hit", v)?;
    let (x, y) = (p.f64("x")?, p.f64("y")?);
    if !x.is_finite() || !y.is_finite() {
        return Err(p.bad("`x` and `y` must be finite numbers of points"));
    }
    let grip = p.opt_f64("grip")?.unwrap_or(DEFAULT_GRIP);
    if !(0.0..=1_000.0).contains(&grip) {
        return Err(p.bad("`grip` lies between 0 and 1000 points"));
    }
    let upm = f64::from(s.font()?.units_per_em.max(1));
    let laid = layout_query(s, v)?;
    let none = json!({"glyph": null, "column": null, "layer": null, "line": null, "row": null, "grip": null, "at": null});
    let line_height = number(&laid, "lineHeight").filter(|h| *h > 0.0).unwrap_or(upm);
    let rows = laid.get("rows").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    // The row under y: rows are stacked from 0 downwards, each a line height at its size.
    let mut top = 0.0_f64;
    let mut found = None;
    for (i, row) in rows.iter().enumerate() {
        let size = number(row, "size").unwrap_or(DEFAULT_SIZE);
        let height = line_height * size / upm;
        if y >= top && y < top + height {
            found = Some((i, row, size));
            break;
        }
        top += height;
    }
    let Some((row_index, row, size)) = found else { return Ok(none) };
    let line = row.get("line").and_then(Value::as_u64).unwrap_or(0);
    let scale = size / upm;
    let units = x / scale;
    let glyphs = laid.get("glyphs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let under = glyphs.iter().find(|g| {
        let (Some(left), Some(advance)) = (number(g, "x"), number(g, "advance")) else { return false };
        g.get("line").and_then(Value::as_u64) == Some(line) && units >= left && units <= left + advance.max(0.0)
    });
    let Some(g) = under else { return Ok(none) };
    let left = number(g, "x").unwrap_or(0.0);
    let right = left + number(g, "advance").unwrap_or(0.0).max(0.0);
    let near = |edge: f64| (units - edge).abs() * scale <= grip;
    let part = if near(left) {
        "left"
    } else if near(right) {
        "right"
    } else {
        "body"
    };
    Ok(json!({
        "glyph": g.get("glyph"),
        "column": g.get("column"),
        "layer": g.get("layer"),
        "line": line,
        "row": row_index,
        "grip": part,
        "at": units - left,
    }))
}
