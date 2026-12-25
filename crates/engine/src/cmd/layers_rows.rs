//! `layers.rows`: the Layers palette's rows as a query (`docs/spec/04-palette.md` § Layers). One glyph's layers
//! in palette order, or with several glyphs the layers all of them have; the filters, the active row, the commands
//! of a row's menu and the master icons. The window's panel calls the functions here and the query returns the same
//! data; the two filter switches are parameters.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{Affine, PathEl, Shape as _};
use glyphcraft_interp::labels::{brace_label, bracket_label};
use glyphcraft_model::{Font, Layer, Master, PaletteEntry};
use serde::Serialize;
use serde_json::{Value, json};

use super::layers::{kind, palette_order};
use super::*;
use crate::color::layers::{self as color_layers, ColorLayerKind};
use crate::color::palette as color_palette;
use crate::params::Params;

/// Most rows the panel lists.
pub const MAX_ROWS: usize = 500;
/// Most glyphs one query lists the shared layers of.
const MAX_GLYPHS: usize = 4096;
/// Most palette colours a colour layer's chooser lists.
pub const MAX_CHOOSER_ROWS: usize = 256;
/// The `context` of the commands the row menu offers.
pub const ROW_CONTEXT: &str = "layers.row";
/// Most points of a glyph master icon.
const MAX_ICON_POINTS: usize = 2048;
/// Room left around a glyph icon, as a share of the side.
const GLYPH_MARGIN: f64 = 0.1;
/// The master custom parameter naming the glyph a master without an icon shows.
pub const ICON_GLYPH_PARAM: &str = "Master Icon Glyph Name";
/// The icon a master without one shows.
pub const DEFAULT_ICON: &str = "Regular";
/// The built-in icons per row of the grid.
pub const ICON_WIDTHS: usize = 5;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "layers.rows",
        "List Layer Rows",
        [],
        None,
        "{glyphs: [names], master?: id (the current master: the filter's master and the layer a glyph without an entry in `layers` is shown in; default the first master), layers?: {glyph: layer id} (the layer each glyph is shown in), onlyCurrentMaster?: bool, hideBackups?: bool} the Layers palette's rows for the glyphs: the first glyph's layers in palette order that every other glyph has too → {glyphs, rows: [{id, others: [[glyph index, id]] (the row's layer where another glyph has it under another id), name, kind: \"master\" | \"backup\" | \"intermediate\" | \"alternate\" | \"color\" | \"other\", master, visible, bracket: null | \"[…]\" label, brace: null | \"{…}\" label, color: null | {type: \"palette\", label, current, palette} | {type: \"full\", label} | {type: \"icolor\", label, size} | {type: \"svg\", label}}] (filters ignored), shown: [row ids the filters keep], activeLayer: null | id (the row all glyphs are shown in), activeMaster: id, rowMenu: [{id, label, refused: null | reason}] (commands of the row context menu), masters: [{id, name, icon: {builtin: {weight, width}} | {outline: [[[x, y]]]}}]}",
        has_doc,
        rows_query
    )]
}

/// One layer of the first glyph and the layers it stands for in the others.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerRow {
    /// The layer's id in the first glyph.
    pub id: String,
    /// The ids of the layers it stands for in the glyphs where the layer has another id, with the glyph's place in
    /// the glyph list, in that order.
    pub others: Vec<(usize, String)>,
    /// Its name; the master's name for a master layer.
    pub name: String,
    /// `master`, `backup`, or the kind `layers.list` reports.
    pub kind: String,
    pub master: String,
    pub visible: bool,
    /// `[…]`: an alternate layer's ranges.
    pub bracket: Option<String>,
    /// `{…}`: an intermediate layer's coordinates.
    pub brace: Option<String>,
    pub color: Option<ColorEntry>,
}

impl LayerRow {
    pub fn is_master(&self) -> bool {
        self.kind == "master"
    }

    pub fn is_backup(&self) -> bool {
        self.kind == "backup"
    }

    /// The layer's id in the glyph at `index`.
    pub fn layer_in(&self, index: usize) -> &str {
        self.others.binary_search_by_key(&index, |(at, _)| *at).ok().and_then(|at| self.others.get(at)).map_or(&self.id, |(_, id)| id)
    }
}

/// What a colour layer's row shows after its name.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ColorEntry {
    /// A Color Palette layer: its entry (`None` for the text colour) and palette 0 of the palettes that apply to its
    /// master.
    Palette {
        label: String,
        current: Option<u16>,
        palette: Vec<[u8; 4]>,
    },
    Full {
        label: String,
    },
    #[serde(rename = "icolor")]
    IColor {
        label: String,
        size: u16,
    },
    Svg {
        label: String,
    },
}

/// A command of the row menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RowCommand {
    pub id: String,
    pub label: String,
    /// Why the command cannot run now, whatever the row.
    pub refused: Option<String>,
}

/// A master's icon (`font.master.setIcon`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MasterIcon {
    /// A built-in icon: a lowercase n at a weight row and a width column of the 5 by 5 grid.
    Builtin { weight: u8, width: u8 },
    /// A glyph of the font in the master, as polylines on a unit square with y pointing down.
    Outline(Vec<Vec<[f32; 2]>>),
}

/// The rows of `glyphs` as the panel lists them, filters ignored: the first glyph's layers, and with several
/// glyphs only those all of them have ([`shared`]). Empty without glyphs.
pub fn panel_rows(font: &Font, glyphs: &[String]) -> Vec<LayerRow> {
    let Some(first) = glyphs.first() else { return Vec::new() };
    let mut all = rows(font, first);
    let layers: Vec<&[Layer]> = glyphs.iter().take(MAX_GLYPHS).filter_map(|name| font.glyph(name)).map(|g| g.layers.as_slice()).collect();
    if let [first, others @ ..] = layers.as_slice() {
        shared(&mut all, first, others);
    }
    all
}

/// Keeps the rows of the first glyph, which has the layers `first`, that every glyph of `others` has too: the master
/// layer of the same master, else the layer with the same id, else the next one under the same master with the same
/// name and the same special attributes. Names say which is which only where both glyphs have as many layers of that
/// name and those attributes whose ids the other lacks; otherwise the row is not shared, as it could act on an
/// unrelated layer. Records the ids that differ.
fn shared(rows: &mut Vec<LayerRow>, first: &[Layer], others: &[&[Layer]]) {
    let first_ids: HashSet<&str> = first.iter().map(|l| l.id.as_str()).collect();
    for (at, layers) in others.iter().enumerate() {
        let ids: HashSet<&str> = layers.iter().map(|l| l.id.as_str()).collect();
        let mut used: HashSet<&str> = layers.iter().filter(|l| rows.iter().any(|r| r.id == l.id)).map(|l| l.id.as_str()).collect();
        let mut found: Vec<Option<(usize, String)>> = Vec::with_capacity(rows.len());
        let mut kept: Vec<bool> = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            let here = layers.iter().find(|l| l.id == row.id && l.master == row.master);
            if here.is_some() {
                kept.push(true);
                found.push(None);
                continue;
            }
            let like = first.iter().find(|l| l.id == row.id).filter(|_| !row.is_master());
            let twin = like.and_then(|like| {
                let alike =
                    |l: &Layer| l.master == like.master && !l.is_master_layer() && l.info.name == like.info.name && l.info.attrs == like.info.attrs;
                let here = first.iter().filter(|l| alike(l) && !ids.contains(l.id.as_str())).count();
                let there = layers.iter().filter(|l| alike(l) && !first_ids.contains(l.id.as_str())).count();
                if here != there {
                    return None;
                }
                layers.iter().find(|l| alike(l) && !first_ids.contains(l.id.as_str()) && !used.contains(l.id.as_str()))
            });
            kept.push(twin.is_some());
            found.push(twin.map(|l| (at + 1, l.id.clone())));
            used.extend(twin.map(|l| l.id.as_str()));
        }
        for (row, twin) in rows.iter_mut().zip(found) {
            row.others.extend(twin);
        }
        let mut kept = kept.into_iter();
        rows.retain(|_| kept.next().unwrap_or(false));
    }
}

/// The row all glyphs are shown in: `shown` names the layer of each glyph (by name); a glyph without an entry has no
/// row, so none matches. `None` when no row has every glyph's layer.
pub fn active_row<'r>(glyphs: &[String], all: &'r [LayerRow], shown: &HashMap<String, String>) -> Option<&'r LayerRow> {
    all.iter().find(|row| glyphs.iter().enumerate().all(|(at, glyph)| shown.get(glyph).is_some_and(|id| row.layer_in(at) == id)))
}

/// The rows the filters keep: with `master` set only that master's, with `hide_backups` no backup layers.
pub fn filtered<'r>(all: &'r [LayerRow], current_only: Option<&'r str>, hide_backups: bool) -> impl Iterator<Item = &'r LayerRow> {
    all.iter().filter(move |r| current_only.is_none_or(|m| r.master == m)).filter(move |r| !hide_backups || !r.is_backup())
}

/// Every layer of `glyph` in palette order (`layers.list`), with its special label and colour entry.
pub fn rows(font: &Font, glyph: &str) -> Vec<LayerRow> {
    let Some(g) = font.glyph(glyph) else { return Vec::new() };
    let mut rows: Vec<LayerRow> = palette_order(font, g)
        .into_iter()
        .take(MAX_ROWS)
        .map(|l| LayerRow {
            id: l.id.clone(),
            name: match font.master(&l.master) {
                Ok(m) if l.is_master_layer() => m.name.clone(),
                _ => l.info.name.clone().unwrap_or_default(),
            },
            kind: kind(l).to_string(),
            master: l.master.clone(),
            visible: l.info.visible,
            ..LayerRow::default()
        })
        .collect();
    let mut palettes: HashMap<&str, Vec<[u8; 4]>> = HashMap::new();
    for row in &mut rows {
        let Some(layer) = g.layers.iter().find(|l| l.id == row.id) else { continue };
        row.bracket = bracket_label(font, layer);
        row.brace = brace_label(font, layer);
        let Some(kind) = color_layers::kind(layer) else { continue };
        let label = color_layers::label(&kind);
        row.color = Some(match kind {
            ColorLayerKind::Palette(entry) => {
                let palette = palettes.entry(layer.master.as_str()).or_insert_with(|| palette_zero(font, &layer.master)).clone();
                let current = match entry {
                    PaletteEntry::Index(i) => Some(i),
                    PaletteEntry::Foreground => None,
                };
                ColorEntry::Palette { label, current, palette }
            }
            ColorLayerKind::FullColor => ColorEntry::Full { label },
            ColorLayerKind::IColor(size) => ColorEntry::IColor { label, size },
            ColorLayerKind::Svg => ColorEntry::Svg { label },
        });
    }
    rows
}

/// Palette 0 of the palettes that apply to `master`: its own, else the font's.
fn palette_zero(font: &Font, master: &str) -> Vec<[u8; 4]> {
    color_palette::read(font, Some(master))
        .ok()
        .and_then(|p| p.palette(0).map(|row| row.iter().take(MAX_CHOOSER_ROWS + 1).map(|c| [c.r, c.g, c.b, c.a]).collect()))
        .unwrap_or_default()
}

/// The commands whose context names the Layers rows, with why each cannot run now.
pub fn row_menu(session: &Session) -> Vec<RowCommand> {
    command_specs()
        .iter()
        .filter(|spec| spec.context.contains(&ROW_CONTEXT))
        .map(|spec| RowCommand { id: spec.id.to_string(), label: spec.label.to_string(), refused: (spec.enabled)(session).err() })
        .collect()
}

/// The icon of `master`: its own icon (a built-in one, else the glyph it names drawn in it), else the glyph its Master
/// Icon Glyph Name names, else the Regular icon. A name that is no glyph of the font, or a glyph with no outline in the
/// master, falls through to the next.
pub fn icon(font: &Font, master: &Master) -> MasterIcon {
    let own = master.icon.as_deref().and_then(|name| builtin(name).or_else(|| glyph_icon(font, master, name)));
    let named = || master.params.get(ICON_GLYPH_PARAM).and_then(|v| v.as_str()).and_then(|name| glyph_icon(font, master, name.trim()));
    own.or_else(named).or_else(|| builtin(DEFAULT_ICON)).unwrap_or(MasterIcon::Builtin { weight: 1, width: 2 })
}

/// Glyph `name` of the font drawn in `master`, as an icon.
fn glyph_icon(font: &Font, master: &Master, name: &str) -> Option<MasterIcon> {
    font.glyph(name).and_then(|_| glyph_outline(font, name, &master.id))
}

/// The built-in icon `name` (`MASTER_ICONS`, row by row).
pub fn builtin(name: &str) -> Option<MasterIcon> {
    let at = super::masters::MASTER_ICONS.iter().position(|n| *n == name)?;
    let (weight, width) = (u8::try_from(at / ICON_WIDTHS).ok()?, u8::try_from(at % ICON_WIDTHS).ok()?);
    Some(MasterIcon::Builtin { weight, width })
}

/// Glyph `glyph` in master `master` fitted into the unit square, y down; `None` when it has no outline to draw.
fn glyph_outline(font: &Font, glyph: &str, master: &str) -> Option<MasterIcon> {
    let path = font.outline(glyph, master).ok()?;
    let bounds = path.bounding_box();
    let (w, h) = (bounds.width(), bounds.height());
    if !(w.is_finite() && h.is_finite()) || (w <= 0.0 && h <= 0.0) {
        return None;
    }
    let scale = (1.0 - 2.0 * GLYPH_MARGIN) / w.max(h);
    let to_unit =
        Affine::translate((0.5, 0.5)) * Affine::scale_non_uniform(scale, -scale) * Affine::translate((-bounds.center().x, -bounds.center().y));
    let mut contours: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut count = 0usize;
    let point = |p: glyphcraft_geom::Point| [p.x as f32, p.y as f32];
    glyphcraft_geom::flatten(&(to_unit * path), 0.002, |el| {
        count += 1;
        if count > MAX_ICON_POINTS {
            return;
        }
        match el {
            PathEl::MoveTo(p) => contours.push(vec![point(p)]),
            PathEl::LineTo(p) => {
                if let Some(c) = contours.last_mut() {
                    c.push(point(p));
                }
            }
            PathEl::ClosePath => {
                if let Some(c) = contours.last_mut()
                    && let Some(first) = c.first().copied()
                {
                    c.push(first);
                }
            }
            _ => {}
        }
    });
    (!contours.is_empty()).then_some(MasterIcon::Outline(contours))
}

fn rows_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.rows", v)?;
    let font = s.font()?;
    let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if glyphs.len() > MAX_GLYPHS {
        return Err(p.bad(format!("`glyphs` lists {} glyphs; at most {MAX_GLYPHS} are allowed", glyphs.len())));
    }
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let mut shown_in: HashMap<String, String> = HashMap::new();
    for name in &glyphs {
        if let Some(layer) = font.glyph(name).and_then(|g| g.layer(&master)) {
            shown_in.insert(name.clone(), layer.id.clone());
        }
    }
    match p.get("layers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (glyph, id) in map {
                let id = id.as_str().ok_or_else(|| p.bad(format!("`layers.{glyph}` must be a layer id")))?;
                shown_in.insert(glyph.clone(), id.to_string());
            }
        }
        Some(_) => return Err(p.bad("`layers` must be an object of layer ids by glyph name")),
    }
    let all = panel_rows(font, &glyphs);
    let active = active_row(&glyphs, &all, &shown_in);
    let active_master = active.map_or_else(|| master.clone(), |r| r.master.clone());
    let current_only = p.bool_or("onlyCurrentMaster", false)?.then_some(active_master.as_str());
    let shown: Vec<&str> = filtered(&all, current_only, p.bool_or("hideBackups", false)?).map(|r| r.id.as_str()).collect();
    let masters: Vec<Value> = font.masters.iter().map(|m| json!({"id": m.id, "name": m.name, "icon": icon(font, m)})).collect();
    let (active_layer, rows_json) = (active.map(|r| r.id.clone()), serde_json::to_value(&all).unwrap_or(Value::Null));
    Ok(json!({
        "glyphs": glyphs, "rows": rows_json, "shown": shown, "activeLayer": active_layer, "activeMaster": active_master,
        "rowMenu": row_menu(s), "masters": masters,
    }))
}
