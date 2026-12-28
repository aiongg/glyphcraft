//! `layers.rows`: the Layers palette's rows as a query (`docs/spec/04-palette.md` § Layers). One glyph's layers
//! in palette order, or with several glyphs the layers all of them have; the filters, the active row, the commands
//! of a row's menu and the master icons. The window's panel calls the functions here and the query returns the same
//! data; the two filter switches are parameters.

use std::collections::{HashMap, HashSet};

use glyphcraft_interp::labels::{brace_label, bracket_label};
use glyphcraft_model::{Font, Layer, PaletteEntry};
use serde::Serialize;

use super::layers::{kind, palette_order};
use crate::color::layers::{self as color_layers, ColorLayerKind};
use crate::color::palette as color_palette;

/// Most rows the panel lists.
pub const MAX_ROWS: usize = 500;
/// Most glyphs one query lists the shared layers of.
pub const MAX_GLYPHS: usize = 4096;
/// Most palette colours a colour layer's chooser lists.
pub const MAX_CHOOSER_ROWS: usize = 256;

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
    /// `master`, `backup`, `background`, or the kind `layers.list` reports.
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
                // A version and a background can have the same name.
                let role = |l: &Layer| (l.is_background_layer(), l.is_for_all_masters());
                let alike = |l: &Layer| {
                    let same = l.master == like.master && l.info.name == like.info.name && l.info.attrs == like.info.attrs;
                    same && !l.is_master_layer() && role(l) == role(like)
                };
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
