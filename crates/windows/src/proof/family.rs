//! All Instances of the window Proof: one text set in every instance that is exported, one after the other, each under
//! its name. The engine sets the line in each instance, with its advances and kerning; here it is broken into the lines
//! of the pages, which the layout `placed` draws.

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Value, json, plain};

use super::{FOOT_ROOM, MARGIN};

/// The size of the text and of the names over it, in points.
const SIZE: f64 = 24.0;
const NAME_SIZE: f64 = 9.0;
/// From one baseline to the next, and the room before the next instance.
const STEP: f64 = 1.3 * SIZE;
const BETWEEN: f64 = 14.0;
/// The most letters `preview.line` takes.
const MOST: usize = 1000;

/// An instance: its place among the font's, its name and where it stands on the axes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Instance {
    pub index: usize,
    pub name: String,
    pub location: Vec<f64>,
}

struct Glyph {
    name: String,
    x: f64,
    y: f64,
    advance: f64,
}

/// The `placed` of the request. `master` draws a font without axes.
pub(super) fn placed(session: &mut Session, text: &str, instances: &[Instance], master: &str, page: [f64; 2]) -> Result<Value, String> {
    let font = session.font().map_err(|e| plain(&e))?;
    let scale = SIZE / f64::from(font.units_per_em.max(1));
    let [width, height] = page;
    let room = ((width - 2.0 * MARGIN) / scale).max(1.0);
    let low = height - MARGIN - FOOT_ROOM;
    let text: String = text.chars().take(MOST).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let (mut styles, mut sheets) = (Vec::new(), Vec::new());
    let (mut lines, mut labels, mut y) = (Vec::new(), Vec::new(), MARGIN);
    for (style, instance) in instances.iter().enumerate() {
        styles.push(match instance.location.is_empty() {
            true => json!({ "master": master }),
            false => json!({ "location": instance.location }),
        });
        let set = session.query("preview.line", &json!({ "instance": instance.index, "text": text })).map_err(|e| plain(&e))?;
        let rtl = set.get("direction").and_then(Value::as_str) == Some("rtl");
        let glyph = |item: &Value| {
            let of = |key: &str| item.get(key).and_then(Value::as_f64).filter(|number| number.is_finite());
            let name = item.get("glyph").and_then(Value::as_str)?.to_owned();
            Some(Glyph { name, x: of("x")?, y: of("y").unwrap_or(0.0), advance: of("advance")? })
        };
        let mut glyphs: Vec<Glyph> = set.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(glyph).collect();
        // In the order they are read.
        glyphs.sort_by(|a, b| if rtl { b.x.total_cmp(&a.x) } else { a.x.total_cmp(&b.x) });
        // The name stays with the first line under it.
        if !lines.is_empty() && y + NAME_SIZE + STEP > low {
            sheets.push(json!({ "lines": std::mem::take(&mut lines), "labels": std::mem::take(&mut labels) }));
            y = MARGIN;
        }
        y += NAME_SIZE;
        labels.push(json!({ "text": instance.name, "size": NAME_SIZE, "at": [MARGIN, y] }));
        for line in broken(&glyphs, room, rtl) {
            if !lines.is_empty() && y + STEP > low {
                sheets.push(json!({ "lines": std::mem::take(&mut lines), "labels": std::mem::take(&mut labels) }));
                y = MARGIN;
            }
            y += STEP;
            let left = line.iter().map(|one| one.x).fold(f64::INFINITY, f64::min);
            let right = line.iter().map(|one| one.x + one.advance).fold(f64::NEG_INFINITY, f64::max);
            let x = if rtl { width - MARGIN - (right - left) * scale } else { MARGIN };
            lines.push(json!({
                "style": style,
                "size": SIZE,
                "at": [x, y],
                "glyphs": line.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(),
                "offsets": line.iter().map(|one| one.x - left).collect::<Vec<_>>(),
                "raised": line.iter().map(|one| one.y).collect::<Vec<_>>(),
            }));
        }
        y += BETWEEN;
    }
    if !lines.is_empty() || !labels.is_empty() || sheets.is_empty() {
        sheets.push(json!({ "lines": lines, "labels": labels }));
    }
    Ok(json!({ "styles": styles, "sheets": sheets }))
}

/// The glyphs, in reading order, in lines of at most `room` font units, parted after a space where there is one.
fn broken(glyphs: &[Glyph], room: f64, rtl: bool) -> Vec<&[Glyph]> {
    let mut lines = Vec::new();
    let mut rest = glyphs;
    while let Some(first) = rest.first() {
        let start = if rtl { first.x + first.advance } else { first.x };
        let over = |one: &Glyph| if rtl { start - one.x > room } else { one.x + one.advance - start > room };
        let fits = rest.iter().position(over).map_or(rest.len(), |at| at.max(1));
        let after_space = rest.get(..fits).and_then(|line| line.iter().rposition(|one| one.name == "space")).map(|at| at + 1);
        let take = if fits == rest.len() { fits } else { after_space.unwrap_or(fits) };
        let (line, left) = rest.split_at(take.min(rest.len()));
        lines.push(line);
        rest = left;
    }
    lines
}
