//! Part of `cmd::layers_rows`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::layers_rows::*;

use std::collections::HashMap;

use glyphcraft_geom::{Affine, PathEl, Shape as _};
use glyphcraft_model::{Font, Layer, Master};
use serde::Serialize;
use serde_json::{Value, json};

use super::layers::kind;
use super::*;
use crate::params::Params;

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

/// The row all glyphs are shown in: `shown` names the layer of each glyph (by name); a glyph without an entry has no
/// row, so none matches. `None` when no row has every glyph's layer.
pub fn active_row<'r>(glyphs: &[String], all: &'r [LayerRow], shown: &HashMap<String, String>) -> Option<&'r LayerRow> {
    all.iter().find(|row| glyphs.iter().enumerate().all(|(at, glyph)| shown.get(glyph).is_some_and(|id| row.layer_in(at) == id)))
}

/// The rows the filters keep: with `master` set only that master's, with `hide_backups` no backup layers.
pub fn filtered<'r>(all: &'r [LayerRow], current_only: Option<&'r str>, hide_backups: bool) -> impl Iterator<Item = &'r LayerRow> {
    all.iter().filter(move |r| current_only.is_none_or(|m| r.master == m)).filter(move |r| !hide_backups || !r.is_backup())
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
