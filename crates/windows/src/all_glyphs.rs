//! The sheet All Glyphs of 22.2.6 Proof: a grid with a name under each glyph. Each page takes its size from its own
//! tallest and lowest drawing, so that none reaches into another row.

use glyphcraft_geom::Shape as _;
use glyphcraft_kit::{Cx, Value, json};
use glyphcraft_model::{Font, Glyph};

const MARGIN: f64 = 36.0;
/// The room of the line at the foot of a page.
const FOOT: f64 = 24.0;
/// The least width and height of a cell, in points.
const CELL: [f64; 2] = [66.0, 78.0];
/// The room of the name at the foot of a cell, and of the white around a drawing.
const NAME: f64 = 13.0;
const WHITE: f64 = 6.0;
const NAME_SIZE: f64 = 9.0;
const FOOT_SIZE: f64 = 9.0;
/// The most sheets the engine prints at once.
const SHEETS: usize = 500;

/// Which style the sheet shows.
#[derive(Clone, PartialEq)]
pub enum Style {
    Master(String),
    /// The place in the font's instances.
    Instance(usize),
}

#[derive(Clone, PartialEq)]
pub struct Sheet {
    pub revision: u64,
    pub style: Style,
    pub style_name: String,
    pub page: [f64; 2],
    pub color: bool,
    /// A name under each glyph.
    pub names: bool,
}

/// A glyph with the box of its drawing (left, bottom, right, top; `None` without one) and its advance, in font units.
struct Drawn<'a> {
    glyph: &'a Glyph,
    ink: Option<[f64; 4]>,
    width: f64,
}

/// Whether there is anything to show of `glyph`: a drawing or a width.
fn seen(glyph: &Glyph, masters: &[String]) -> bool {
    masters.iter().any(|master| glyph.layer(master).is_some_and(|layer| layer.width > 0.0 || !layer.shapes.is_empty()))
}

/// The drawing of `glyph`: in the master of the sheet, and for an instance as large as in any master.
fn drawn<'a>(cx: &Cx<'_>, glyph: &'a Glyph, masters: &[String]) -> Drawn<'a> {
    let (mut ink, mut width) = (None::<[f64; 4]>, 0.0_f64);
    for master in masters {
        width = width.max(glyph.layer(master).map_or(0.0, |layer| layer.width).min(1e7));
        let Some(path) = cx.doc().and_then(|doc| cx.letters.outline(doc, &glyph.name, master)) else { continue };
        if path.elements().is_empty() {
            continue;
        }
        let at = path.bounding_box();
        if [at.x0, at.y0, at.x1, at.y1].iter().all(|side| side.is_finite() && side.abs() < 1e7) {
            ink = Some(ink.map_or([at.x0, at.y0, at.x1, at.y1], |[x0, y0, x1, y1]| [x0.min(at.x0), y0.min(at.y0), x1.max(at.x1), y1.max(at.y1)]));
        }
    }
    Drawn { glyph, ink, width }
}

/// The request for `font.proof` that prints `sheet`.
pub fn request(cx: &Cx<'_>, font: &Font, sheet: &Sheet) -> Result<Value, &'static str> {
    let [width, height] = sheet.page;
    let columns = (((width - 2.0 * MARGIN) / CELL[0]) as usize).max(1);
    let rows = (((height - 2.0 * MARGIN - FOOT) / CELL[1]) as usize).max(1);
    let cell = [(width - 2.0 * MARGIN) / columns as f64, (height - 2.0 * MARGIN - FOOT) / rows as f64];
    let room = [cell[0] - 2.0 * WHITE, cell[1] - NAME - 2.0 * WHITE];
    let upm = f64::from(font.units_per_em).max(1.0);
    let (masters, style): (Vec<String>, Value) = match &sheet.style {
        Style::Master(id) => (vec![id.clone()], json!({ "master": id })),
        Style::Instance(at) => {
            let instance = font.instances.get(*at).ok_or("The style is gone.")?;
            let location: Vec<f64> = font.axes.iter().map(|axis| instance.location.on(axis.id).copied().unwrap_or(0.0)).collect();
            let masters = font.masters.iter().map(|master| master.id.clone()).collect();
            let style = match (location.is_empty(), font.masters.first()) {
                (true, Some(master)) => json!({ "master": master.id }),
                _ => json!({ "location": location }),
            };
            (masters, style)
        }
    };
    let glyphs: Vec<&Glyph> = font
        .glyphs
        .iter()
        .filter(|glyph| glyph.export && seen(glyph, &masters))
        .map(|glyph| &**glyph)
        .take(SHEETS.saturating_mul(columns * rows))
        .collect();
    if glyphs.is_empty() {
        return Err("The font has no glyph that is exported.");
    }
    let pages = glyphs.len().div_ceil(columns * rows);
    let title = format!("{} {}{}", font.family_name, sheet.style_name, today());
    let sheets: Vec<Value> = glyphs
        .chunks(columns * rows)
        .enumerate()
        .map(|(page, glyphs)| {
            let drawn: Vec<Drawn<'_>> = glyphs.iter().map(|glyph| drawn(cx, glyph, &masters)).collect();
            // .notdef is often taller than the letters: it shrinks on its own.
            let tall = |side: usize| drawn.iter().filter(|one| one.glyph.name != ".notdef").filter_map(move |one| one.ink.map(|ink| ink[side]));
            let top = tall(3).fold(0.5 * upm, f64::max);
            let bottom = tall(1).fold(0.0, f64::min);
            let scale = room[1] / (top - bottom).max(1.0);
            let mut lines = Vec::new();
            let mut names = Vec::new();
            for (at, one) in drawn.iter().enumerate() {
                let left = MARGIN + (at % columns) as f64 * cell[0];
                let upper = MARGIN + (at / columns) as f64 * cell[1];
                let middle = left + cell[0] / 2.0;
                let base = upper + WHITE + top * scale;
                let [x0, y0, x1, y1] = one.ink.unwrap_or([0.0, 0.0, one.width, 0.0]);
                let mut own = scale.min(room[0] / (x1 - x0).max(1.0));
                own = own.min(room[1] / (y1.max(top) - y0.min(bottom)).max(1.0));
                let x = if one.ink.is_some() { middle - (x0 + x1) / 2.0 * own } else { middle };
                lines.push(json!({
                    "size": (own * upm).clamp(1.0, 2000.0),
                    "at": [x, base],
                    "middle": one.ink.is_none(),
                    "glyphs": [one.glyph.name],
                    "offsets": [0],
                }));
                // Helvetica is about half its size wide.
                let most = (cell[0] / (NAME_SIZE * 0.55)) as usize;
                let name: String = match one.glyph.name.chars().count() > most {
                    true => one.glyph.name.chars().take(most.saturating_sub(1)).chain(['…']).collect(),
                    false => one.glyph.name.clone(),
                };
                if sheet.names {
                    names.push(json!({ "text": name, "size": NAME_SIZE, "at": [middle, upper + cell[1] - 4.0], "middle": true }));
                }
            }
            let foot = format!("{title}    {} / {pages}", page + 1);
            names.push(json!({ "text": foot, "size": FOOT_SIZE, "at": [MARGIN, height - MARGIN] }));
            json!({ "lines": lines, "labels": names })
        })
        .collect();
    Ok(json!({
        "document": true,
        "layout": "placed",
        "format": "pdf",
        "pageSize": sheet.page,
        "color": sheet.color,
        "placed": { "styles": [style], "sheets": sheets },
    }))
}

/// The date of today, with the spaces before it; nothing where no clock is.
fn today() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let now = glyphcraft_engine_core::clock::system_clock()();
        if let Some(text) = now.and_then(glyphcraft_engine_core::clock::last_change_text) {
            return format!("    {}", text.chars().take(10).collect::<String>());
        }
    }
    String::new()
}
