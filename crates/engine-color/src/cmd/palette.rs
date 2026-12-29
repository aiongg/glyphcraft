//! Colour palette commands: list, add and remove colours and palettes, set a colour. Removing a
//! colour renumbers the palette layers that use later rows in the same undo step and refuses while
//! a layer uses the row.
//!
//! Package M11.2 (`docs/plans/M11.md` § 4 › M11.2) fills [`specs`]; rows: `colorPalette.list`,
//! `colorPalette.addColor`, `colorPalette.removeColor`, `colorPalette.setColor`,
//! `colorPalette.addPalette`, `colorPalette.removePalette`, `colorPalette.movePalette`,
//! `colorPalette.moveColor`.
//!
//! Every command takes an optional `master`: without it the font's `Color Palettes` is read and
//! edited; with it, that master's own, which an edit creates from the font's palettes when the
//! master has none. A row's users are the palette layers and the palette colours of shapes on
//! the layers those palettes apply to: every layer of `master`, or, for the font's palettes, the
//! layers of masters without palettes of their own.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_color::MAX_PALETTES;
use glyphcraft_color::export::{COLOR_PALETTE_FOR_CPAL, COLOR_PALETTE_FOR_SVG, palette_number};
use glyphcraft_color::palette::{self, COLOR_PALETTES_PARAM, Change, FOREGROUND_INDEX, MAX_NAME_CHARS, Palettes, Rgba};
use glyphcraft_model::plist::{Number, Value as Plist};
use glyphcraft_model::{Color, Font, Layer, ModelError, PaletteEntry, Params as FontParams, Shape, ShapeAttrs};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most glyph names a refusal lists before it says how many more there are.
const MAX_NAMED_GLYPHS: usize = 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "colorPalette.list",
            "List Color Palettes",
            [],
            None,
            "{master?: id} the palettes that apply: the font's `Color Palettes`, or with `master` that master's own when it has one, else the font's. Palettes and colors count from 0 → {master: id|null, source: \"font\"|\"master\"|null (null: no palettes), rows: count of colors in every palette, palettes: [[\"#RRGGBBAA\" per color] per palette], info: [{name: string|null, light, dark} per palette], names: [string|null per color]}",
            has_doc,
            list
        ),
        cmd!(
            "colorPalette.addColor",
            "Add Color",
            [],
            None,
            "{color?: \"#RRGGBB\"|\"#RRGGBBAA\" (default: opaque black), colors?: [one color per palette], name?: string (at most 256 characters), master?: id} append a color row to every palette; give `color` for the same color in every palette or `colors` for one each, not both. With no palette yet, the first palette is made. `name` names the color, as in colorPalette.setColor. With `master`, that master's own palettes are edited (made from the font's when it has none) → {index: the new row, rows, palettes: count}",
            has_doc,
            add_color
        ),
        cmd!(
            "colorPalette.removeColor",
            "Remove Color",
            [],
            None,
            "{index: row, master?: id} remove a color row from every palette. Palette layers and shape colors that use a later row move down by one in the same step, so they keep their color. Refused while a layer uses the row, naming the glyphs → {removed: index, rows, renumbered: [glyph names]}",
            has_doc,
            remove_color
        ),
        cmd!(
            "colorPalette.setColor",
            "Set Palette Color",
            [],
            None,
            "{palette?: number (default: 0), index: row, color?: \"#RRGGBB\"|\"#RRGGBBAA\", name?: string (at most 256 characters; empty: no name), master?: id} change one color of one palette, its name, or both in one step. A name belongs to the color in every palette; CPAL version 1 writes it as the color's label, and the Color Palettes value takes the dictionary form that records it → {palette, index, color: \"#RRGGBBAA\", name: string|null}",
            has_doc,
            set_color
        ),
        cmd!(
            "colorPalette.addPalette",
            "Add Palette",
            [],
            None,
            "{copyFrom?: palette (default: 0), master?: id} append a palette holding a copy of palette `copyFrom`'s colors; with no palette yet, an empty palette → {palette: the new palette's number, palettes: count, rows}",
            has_doc,
            add_palette
        ),
        cmd!(
            "colorPalette.removePalette",
            "Remove Palette",
            [],
            None,
            "{palette: number, master?: id} remove one palette; the palettes after it move down by one. The last palette cannot be removed → {removed: palette, palettes: count}",
            has_doc,
            remove_palette
        ),
        cmd!(
            "colorPalette.movePalette",
            "Move Palette",
            [],
            None,
            "{palette: number, to: number, master?: id} move one palette to another place; the ones between move by one. The first palette is the one apps show that offer no choice. Colors, names and backgrounds go with their palette, and instances whose `Color Palette for CPAL` or `for SVG` names a palette keep naming the same one → {palette: its new number, palettes: count}",
            has_doc,
            move_palette
        ),
        cmd!(
            "colorPalette.moveColor",
            "Move Color",
            [],
            None,
            "{index: number, to: number, master?: id} move one color to another place in every palette; the ones between move by one. Layers, fills, strokes and gradients keep their colors → {index: its new number, colors: count, renumbered: [names of glyphs whose color numbers changed]}",
            has_doc,
            move_color
        ),
    ]
}

// ── Reading ─────────────────────────────────────────────────────────────────────────────────────

/// The `master` parameter: a master the font has, or `None` for the font's palettes.
pub(super) fn owner(p: &Params, font: &Font) -> Result<Option<String>> {
    match p.opt_str("master")? {
        None => Ok(None),
        Some(id) if font.masters.iter().any(|m| m.id == id) => Ok(Some(id.to_string())),
        Some(id) => Err(p.bad(format!("there is no master `{id}`"))),
    }
}

/// The stored value that applies and the palettes it holds.
pub(super) fn current<'f>(p: &Params, font: &'f Font, master: Option<&str>) -> Result<(Option<&'f Plist>, Palettes)> {
    let stored = palette::stored(font, master).map_err(|e| p.bad(e.to_string()))?;
    let palettes = stored.map_or_else(|| Ok(Palettes::default()), palette::parse).map_err(|e| p.bad(e.to_string()))?;
    Ok((stored, palettes))
}

fn has_own(font: &Font, master: &str) -> bool {
    font.masters.iter().any(|m| m.id == master && m.params.get(COLOR_PALETTES_PARAM).is_some())
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.list", p)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (stored, palettes) = current(&p, font, master.as_deref())?;
    let source = match (&master, stored) {
        (_, None) => None,
        (Some(id), Some(_)) if has_own(font, id) => Some("master"),
        (_, Some(_)) => Some("font"),
    };
    let colours: Vec<Vec<String>> = palettes.palettes().iter().map(|pal| pal.iter().map(Rgba::hex).collect()).collect();
    let told = stored.map(palette::palette_info).unwrap_or_default();
    let info: Vec<Value> = (0..colours.len())
        .map(|at| {
            let one = told.get(at).cloned().unwrap_or_default();
            json!({"name": one.name, "light": one.light, "dark": one.dark})
        })
        .collect();
    let names = stored.map_or_else(|| vec![None; palettes.rows()], |v| palette::color_names(v, palettes.rows()));
    Ok(json!({"master": master, "source": source, "rows": palettes.rows(), "palettes": colours, "info": info, "names": names}))
}

// ── Editing ─────────────────────────────────────────────────────────────────────────────────────

/// A colour parameter written `#RRGGBB` or `#RRGGBBAA`.
fn colour(p: &Params, key: &str, text: &str) -> Result<Rgba> {
    Rgba::parse_hex(text).ok_or_else(|| p.bad(format!("`{key}` must be a color written #RRGGBB or #RRGGBBAA, got \"{text}\"")))
}

/// A palette number or row index parameter (whole number from 0).
pub(super) fn index(p: &Params, key: &str) -> Result<Option<usize>> {
    Ok(p.opt_int(key, 0, i64::from(u16::MAX))?.and_then(|i| usize::try_from(i).ok()))
}

/// The `name` parameter of a colour: `None` when it isn't given, `Some(None)` for no name.
fn color_name(p: &Params) -> Result<Option<Option<String>>> {
    let Some(name) = p.opt_str("name")?.map(str::trim) else { return Ok(None) };
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(p.bad(format!("`name` holds at most {MAX_NAME_CHARS} characters")));
    }
    Ok(Some((!name.is_empty()).then(|| name.to_string())))
}

fn required(p: &Params, key: &str) -> Result<usize> {
    index(p, key)?.ok_or_else(|| p.bad(format!("`{key}` is required")))
}

/// Stores `next` as the palettes of `master` (the font's when `None`), in the form the value
/// had before, as one undoable step that also runs `then` on the font.
fn save<T>(
    s: &mut Session,
    label: &str,
    master: Option<&str>,
    next: &Palettes,
    change: Change,
    then: impl FnOnce(&mut Font) -> Result<T>,
) -> Result<T> {
    let font = s.font()?;
    let value = palette::store(palette::stored(font, master).ok().flatten(), next, change, palette::form_for(font));
    put(s, label, master, value, then)
}

/// As [`save`], with colour `row` called `name` in the same step when `name` is given.
fn save_named(s: &mut Session, label: &str, master: Option<&str>, next: &Palettes, row: usize, name: Option<Option<String>>) -> Result<()> {
    let font = s.font()?;
    let mut value = palette::store(palette::stored(font, master).ok().flatten(), next, Change::Colors, palette::form_for(font));
    if let Some(name) = name {
        value = palette::store_color_name(value, next, row, name.as_deref());
    }
    put(s, label, master, value, |_| Ok(()))
}

fn put<T>(s: &mut Session, label: &str, master: Option<&str>, value: Plist, then: impl FnOnce(&mut Font) -> Result<T>) -> Result<T> {
    s.edit(label, |font| {
        match master {
            None => Arc::make_mut(&mut font.info).params.set(COLOR_PALETTES_PARAM, value),
            Some(id) => {
                let m = Arc::make_mut(&mut font.masters)
                    .iter_mut()
                    .find(|m| m.id == id)
                    .ok_or_else(|| EngineError::Model(ModelError::NoSuchMaster(id.to_string())))?;
                m.params.set(COLOR_PALETTES_PARAM, value);
            }
        }
        then(font)
    })
}

fn add_color(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.addColor", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let wanted = palettes.palettes().len().max(1);
    let colours = match (p.opt_str("color")?, p.get("colors")) {
        (Some(_), Some(_)) => return Err(p.bad("give `color` or `colors`, not both")),
        (Some(text), None) => vec![colour(&p, "color", text)?; wanted],
        (None, None) => vec![Rgba::BLACK; wanted],
        (None, Some(_)) => {
            if p.opt_array("colors")?.is_some_and(|a| a.len() > MAX_PALETTES) {
                return Err(p.bad(format!("`colors` may hold at most {MAX_PALETTES} colors")));
            }
            let texts = p.strings("colors")?;
            if texts.len() != wanted {
                return Err(p.bad(format!("`colors` needs one color for each palette: it has {} for {wanted}", texts.len())));
            }
            texts.iter().map(|t| colour(&p, "colors", t)).collect::<Result<Vec<_>>>()?
        }
    };
    let next = palettes.add_row_with(&colours).map_err(|e| p.bad(e.to_string()))?;
    let row = next.rows().saturating_sub(1);
    save_named(s, "Add Color", master.as_deref(), &next, row, color_name(&p)?)?;
    Ok(json!({"index": row, "rows": next.rows(), "palettes": next.palettes().len()}))
}

fn set_color(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.setColor", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (stored, palettes) = current(&p, font, master.as_deref())?;
    let which = index(&p, "palette")?.unwrap_or(0);
    let row = required(&p, "index")?;
    let (wanted, name) = (p.opt_str("color")?.map(|text| colour(&p, "color", text)).transpose()?, color_name(&p)?);
    if wanted.is_none() && name.is_none() {
        return Err(p.bad("give `color`, `name` or both"));
    }
    let color = wanted.or_else(|| palettes.get(which, row)).unwrap_or(Rgba::BLACK);
    let next = palettes.set(which, row, color).map_err(|e| p.bad(e.to_string()))?;
    let before = stored.and_then(|v| palette::color_names(v, palettes.rows()).into_iter().nth(row).flatten());
    let now = name.clone().unwrap_or_else(|| before.clone());
    if wanted.is_some() || now != before {
        save_named(s, "Set Palette Color", master.as_deref(), &next, row, name)?;
    }
    Ok(json!({"palette": which, "index": row, "color": color.hex(), "name": now}))
}

fn add_palette(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.addPalette", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let next = match index(&p, "copyFrom")? {
        Some(source) => palettes.add_palette_from(source),
        None => palettes.add_palette(),
    }
    .map_err(|e| p.bad(e.to_string()))?;
    save(s, "Add Palette", master.as_deref(), &next, Change::Colors, |_| Ok(()))?;
    Ok(json!({"palette": next.palettes().len().saturating_sub(1), "palettes": next.palettes().len(), "rows": next.rows()}))
}

fn remove_palette(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.removePalette", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let which = required(&p, "palette")?;
    let next = palettes.remove_palette(which).map_err(|e| p.bad(e.to_string()))?;
    save(s, "Remove Palette", master.as_deref(), &next, Change::RemovedPalette(which), |_| Ok(()))?;
    Ok(json!({"removed": which, "palettes": next.palettes().len()}))
}

fn move_palette(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.movePalette", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let (from, to) = (required(&p, "palette")?, required(&p, "to")?);
    let next = palettes.move_palette(from, to).map_err(|e| p.bad(e.to_string()))?;
    if from != to {
        // Instances name palettes of the font; a master's own have no say there.
        let follows = master.is_none();
        save(s, "Move Palette", master.as_deref(), &next, Change::MovedPalette { from, to }, |font| {
            if follows {
                follow(font, from, to);
            }
            Ok(())
        })?;
    }
    Ok(json!({"palette": to, "palettes": next.palettes().len()}))
}

/// Gives the parameters that name a palette by its number the number it has now.
fn follow(font: &mut Font, from: usize, to: usize) {
    let now = |at: usize| palette::moved_to(at, from, to);
    let renumbered = |params: &FontParams| -> Vec<(&'static str, usize)> {
        [COLOR_PALETTE_FOR_CPAL, COLOR_PALETTE_FOR_SVG]
            .into_iter()
            .filter_map(|key| {
                let at = params.get(key).and_then(palette_number)?;
                (now(at) != at).then(|| (key, now(at)))
            })
            .collect()
    };
    let set = |params: &mut FontParams, changes: Vec<(&'static str, usize)>| {
        for (key, at) in changes {
            params.set(key, Plist::Number(Number::int(i64::try_from(at).unwrap_or(0))));
        }
    };
    let changes = renumbered(&font.info.params);
    if !changes.is_empty() {
        set(&mut Arc::make_mut(&mut font.info).params, changes);
    }
    if font.masters.iter().any(|m| !renumbered(&m.params).is_empty()) {
        for m in Arc::make_mut(&mut font.masters) {
            let changes = renumbered(&m.params);
            set(&mut m.params, changes);
        }
    }
    if font.instances.iter().any(|i| !renumbered(&i.params).is_empty()) {
        for i in Arc::make_mut(&mut font.instances) {
            let changes = renumbered(&i.params);
            set(&mut i.params, changes);
        }
    }
}

fn move_color(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.moveColor", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let (from, to) = (required(&p, "index")?, required(&p, "to")?);
    let next = palettes.move_row(from, to).map_err(|e| p.bad(e.to_string()))?;
    // Rows stop below 65,535, so a row that exists fits a palette index.
    let now = move |i: u16| u16::try_from(palette::moved_to(usize::from(i), from, to)).unwrap_or(i);
    let scope = Scope::new(font, master.as_deref());
    let changed: Vec<String> =
        font.glyphs.iter().filter(|g| g.layers.iter().any(|l| scope.covers(l) && indices(l).any(|i| now(i) != i))).map(|g| g.name.clone()).collect();
    if from != to {
        save(s, "Move Color", master.as_deref(), &next, Change::MovedRow { from, to }, |font| {
            for name in &changed {
                let mut g = font.glyph_mut(name)?;
                for layer in g.layers.iter_mut().filter(|l| scope.covers(l)) {
                    renumber(layer, &now);
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"index": to, "colors": next.rows(), "renumbered": changed}))
}

fn remove_color(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("colorPalette.removeColor", raw)?;
    let font = s.font()?;
    let master = owner(&p, font)?;
    let (_, palettes) = current(&p, font, master.as_deref())?;
    let row = required(&p, "index")?;
    let next = palettes.remove_row(row).map_err(|e| p.bad(e.to_string()))?;
    // Rows stop below 65,535, so a row that exists fits a palette index.
    let row16 = u16::try_from(row).map_err(|_| p.bad(format!("there is no color {row} in the palettes")))?;
    let scope = Scope::new(font, master.as_deref());
    let users: Vec<&str> =
        font.glyphs.iter().filter(|g| g.layers.iter().any(|l| scope.covers(l) && indices(l).any(|i| i == row16))).map(|g| g.name.as_str()).collect();
    if !users.is_empty() {
        let named = users.iter().take(MAX_NAMED_GLYPHS).copied().collect::<Vec<_>>().join(", ");
        let more = users.len().saturating_sub(MAX_NAMED_GLYPHS);
        let more = if more > 0 {
            format!(" and {more} {glyphs}", glyphs = glyphcraft_model::noun(more, "more glyph", "more glyphs"))
        } else {
            String::new()
        };
        // The swatches have no numbers: the color is said by its code.
        let code = palettes.get(0, row).map_or_else(|| row.to_string(), |color| color.hex());
        let code = code.strip_suffix("FF").filter(|short| short.len() == 7).unwrap_or(&code);
        return Err(p.bad(format!("color {code} is used by {named}{more}: give those layers another color first")));
    }
    let later: Vec<String> =
        font.glyphs.iter().filter(|g| g.layers.iter().any(|l| scope.covers(l) && indices(l).any(|i| i > row16))).map(|g| g.name.clone()).collect();
    save(s, "Remove Color", master.as_deref(), &next, Change::RemovedRow(row), |font| {
        for name in &later {
            let mut g = font.glyph_mut(name)?;
            for layer in g.layers.iter_mut().filter(|l| scope.covers(l)) {
                renumber(layer, &|i| if i > row16 { i - 1 } else { i });
            }
        }
        Ok(())
    })?;
    Ok(json!({"removed": row, "rows": next.rows(), "renumbered": later}))
}

// ── Users of a row ──────────────────────────────────────────────────────────────────────────────

/// The layers the edited palettes apply to.
struct Scope {
    master: Option<String>,
    /// Masters with palettes of their own; the font's palettes do not apply to their layers.
    own: HashSet<String>,
}

impl Scope {
    fn new(font: &Font, master: Option<&str>) -> Self {
        let own = font.masters.iter().filter(|m| m.params.get(COLOR_PALETTES_PARAM).is_some()).map(|m| m.id.clone()).collect();
        Scope { master: master.map(str::to_string), own }
    }

    fn covers(&self, layer: &Layer) -> bool {
        match &self.master {
            Some(id) => layer.master == *id,
            None => !self.own.contains(&layer.master),
        }
    }
}

fn shape_attrs(shape: &Shape) -> Option<&ShapeAttrs> {
    match shape {
        Shape::Path(p) => Some(&p.info.attrs),
        Shape::Component(c) => Some(&c.info.attrs),
        _ => None,
    }
}

fn shape_attrs_mut(shape: &mut Shape) -> Option<&mut ShapeAttrs> {
    match shape {
        Shape::Path(p) => Some(&mut p.info.attrs),
        Shape::Component(c) => Some(&mut c.info.attrs),
        _ => None,
    }
}

fn colours(a: &ShapeAttrs) -> impl Iterator<Item = &Color> {
    a.fill_color
        .iter()
        .chain(a.stroke_color.iter())
        .chain(a.gradient.iter().flat_map(|g| g.stops.iter().map(|s| &s.color)))
        .chain(a.shadow.iter().map(|s| &s.color))
        .chain(a.shadow_in.iter().map(|s| &s.color))
}

fn colours_mut(a: &mut ShapeAttrs) -> impl Iterator<Item = &mut Color> {
    a.fill_color
        .iter_mut()
        .chain(a.stroke_color.iter_mut())
        .chain(a.gradient.iter_mut().flat_map(|g| g.stops.iter_mut().map(|s| &mut s.color)))
        .chain(a.shadow.iter_mut().map(|s| &mut s.color))
        .chain(a.shadow_in.iter_mut().map(|s| &mut s.color))
}

fn palette_row(c: &Color) -> Option<u16> {
    match c {
        Color::Palette { index, .. } if *index != FOREGROUND_INDEX => Some(*index),
        _ => None,
    }
}

/// Every palette row `layer` uses: its palette entry and the palette colours of its shapes and
/// of its background's shapes. The text colour is not a row.
fn indices(layer: &Layer) -> impl Iterator<Item = u16> + '_ {
    let entry = match layer.info.attrs.color_palette {
        Some(PaletteEntry::Index(i)) if i != FOREGROUND_INDEX => Some(i),
        _ => None,
    };
    let background = layer.info.background.iter().flat_map(|b| b.shapes.iter());
    entry.into_iter().chain(layer.shapes.iter().chain(background).filter_map(shape_attrs).flat_map(colours).filter_map(palette_row))
}

/// Gives every palette row that `layer` uses the number `now` names for it.
fn renumber(layer: &mut Layer, now: &dyn Fn(u16) -> u16) {
    if let Some(PaletteEntry::Index(i)) = layer.info.attrs.color_palette
        && i != FOREGROUND_INDEX
        && now(i) != i
    {
        layer.info.attrs.color_palette = Some(PaletteEntry::Index(now(i)));
    }
    renumber_shapes(&mut layer.shapes, now);
    // The layer's info is only written to when its background changes.
    if layer.info.background.as_ref().is_some_and(|b| b.shapes.iter().any(|s| changes(s, now)))
        && let Some(b) = layer.info.background.as_mut()
    {
        renumber_shapes(&mut b.shapes, now);
    }
}

/// Whether `shape` uses a row that gets another number.
fn changes(shape: &Shape, now: &dyn Fn(u16) -> u16) -> bool {
    shape_attrs(shape).is_some_and(|a| colours(a).filter_map(palette_row).any(|i| now(i) != i))
}

fn renumber_shapes(shapes: &mut [Shape], now: &dyn Fn(u16) -> u16) {
    for shape in shapes {
        // Only shapes that change are touched, so the others keep their shared storage.
        if !changes(shape, now) {
            continue;
        }
        let Some(attrs) = shape_attrs_mut(shape) else { continue };
        for c in colours_mut(attrs) {
            if let Color::Palette { index, .. } = c
                && *index != FOREGROUND_INDEX
            {
                *index = now(*index);
            }
        }
    }
}
