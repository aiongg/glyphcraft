//! Vertical metrics of a compiled font (`vhea`, `vmtx`, `VORG`) read into the source model.
//!
//! - `vhea` gives the master's `vheaVertAscender`, `vheaVertDescender` and `vheaVertLineGap`
//!   parameters. They are always set when the table exists: the export writes `vhea` and `vmtx`
//!   only when the three are stated.
//! - A glyph's vertical advance becomes its layer's `vert_width` unless it equals the export's
//!   default, the typographic ascender minus descender. A glyph a `vrt2` substitution gives always
//!   states it: the export gives such a glyph the horizontal advance of the glyph it replaces.
//! - A glyph's vertical origin comes from `VORG` (its entry, else the table's default) or, without
//!   `VORG`, from `vmtx`: top side bearing plus the glyph's top. The model measures it down from the
//!   typographic ascender, and an origin at the ascender stays unset.
//! - In a variable font each master and intermediate layer gets the advance and origin of its
//!   location ([`vary`]): through `VVAR`, or through `gvar`'s phantom points for what `VVAR` does not
//!   say.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Font, FontInfo, Layer, metric};
use skrifa::MetadataProvider;
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
use skrifa::raw::types::{GlyphId, GlyphId16};
use skrifa::raw::{FontRef, TableProvider};

/// The tables [`Vertical`] reads, which `lib.rs` leaves out of its "tables not read" warning.
pub(crate) const TABLES: [&str; 3] = ["vhea", "vmtx", "VORG"];

/// Most glyphs one coverage table can list: one for each glyph id. Only ranges that overlap list more.
const MAX_COVERED: usize = 65_536;
/// Most subtables and glyphs of `vrt2` lookups looked at; subtables may share one place in the font.
const MAX_VRT2_WORK: usize = 2_000_000;

/// The vertical tables of one font.
pub(crate) struct Vertical<'a> {
    font: &'a FontRef<'a>,
    typo_ascender: f64,
    typo_descender: f64,
    has_vmtx: bool,
    /// `VORG`'s default origin and its glyphs' own.
    origins: Option<(f64, HashMap<u16, i16>)>,
    /// The glyphs a `vrt2` substitution gives.
    rotated: HashSet<u16>,
}

impl<'a> Vertical<'a> {
    /// `None` when the font has no readable `vhea`.
    pub(crate) fn new(font: &'a FontRef<'a>, typo_ascender: f64, typo_descender: f64) -> Option<Self> {
        font.vhea().ok()?;
        let origins = font.vorg().ok().map(|vorg| {
            let own = vorg.vert_origin_y_metrics().iter().rev().map(|m| (m.glyph_index().to_u16(), m.vert_origin_y())).collect();
            (f64::from(vorg.default_vert_origin_y()), own)
        });
        Some(Self { font, typo_ascender, typo_descender, has_vmtx: font.vmtx().is_ok(), origins, rotated: vrt2_targets(font) })
    }

    /// Sets the three `vhea` parameters.
    pub(crate) fn read_params(&self, info: &mut FontInfo) {
        let Ok(vhea) = self.font.vhea() else { return };
        for (name, v) in [
            ("vheaVertAscender", vhea.ascender().to_i16()),
            ("vheaVertDescender", vhea.descender().to_i16()),
            ("vheaVertLineGap", vhea.line_gap().to_i16()),
        ] {
            info.params.set(name, Value::Number(Number::int(i64::from(v))));
        }
    }

    /// Glyph `gid`'s vertical advance and the height of its vertical origin at the default
    /// location; `top` is the glyph's top.
    fn values(&self, gid: u32, top: f64) -> (Option<f64>, Option<f64>) {
        let id = GlyphId::new(gid);
        let Some(vmtx) = self.font.vmtx().ok().filter(|_| self.has_vmtx) else { return (None, None) };
        let origin = match &self.origins {
            Some((default, own)) => Some(u16::try_from(gid).ok().and_then(|g| own.get(&g)).map_or(*default, |y| f64::from(*y))),
            None => vmtx.side_bearing(id).map(|tsb| f64::from(tsb) + top),
        };
        (vmtx.advance(id).map(f64::from), origin)
    }

    /// Sets `layer`'s vertical advance and origin from glyph `gid`, whose top is `top`.
    pub(crate) fn read_glyph(&self, gid: u32, top: f64, layer: &mut Layer) {
        place(layer, self.values(gid, top), self.typo_ascender, self.typo_descender, self.is_rotated(gid));
    }

    fn is_rotated(&self, gid: u32) -> bool {
        u16::try_from(gid).is_ok_and(|g| self.rotated.contains(&g))
    }
}

/// The glyphs the single substitutions of the font's `vrt2` features give; a lookup or subtable
/// that cannot be read gives none, nor does anything past [`MAX_VRT2_WORK`].
fn vrt2_targets(font: &FontRef) -> HashSet<u16> {
    let mut out = HashSet::new();
    let Ok(gsub) = font.gsub() else { return out };
    let (Ok(features), Ok(lookups)) = (gsub.feature_list(), gsub.lookup_list()) else { return out };
    let vrt2 = features.feature_records().iter().filter(|r| r.feature_tag().into_bytes() == *b"vrt2");
    let wanted: HashSet<u16> = vrt2
        .filter_map(|r| r.feature(features.offset_data()).ok())
        .flat_map(|f| f.lookup_list_indices().iter().map(|i| i.get()).collect::<Vec<_>>())
        .collect();
    let mut left = MAX_VRT2_WORK;
    for index in wanted {
        let Ok(lookup) = lookups.lookups().get(usize::from(index)) else { continue };
        let Ok(SubstitutionSubtables::Single(subtables)) = lookup.subtables() else { continue };
        for subtable in subtables.iter() {
            let glyphs: Vec<u16> = match subtable {
                Ok(SingleSubst::Format1(f)) => {
                    let delta = i32::from(f.delta_glyph_id());
                    let shifted = |g: GlyphId16| u16::try_from((i32::from(g.to_u16()) + delta).rem_euclid(65_536)).ok();
                    f.coverage().map(|c| c.iter().take(MAX_COVERED).filter_map(shifted).collect()).unwrap_or_default()
                }
                Ok(SingleSubst::Format2(f)) => f.substitute_glyph_ids().iter().map(|g| g.get().to_u16()).collect(),
                Err(_) => Vec::new(),
            };
            let Some(rest) = left.checked_sub(glyphs.len() + 1) else { return out };
            left = rest;
            out.extend(glyphs);
        }
    }
    out
}

/// Sets `layer`'s vertical advance and origin, unless they are the ones the export gives a layer
/// of a master with this typographic ascender and descender. `rotated`: a `vrt2` substitution
/// gives the glyph, so its advance is always set.
fn place(layer: &mut Layer, (advance, origin): (Option<f64>, Option<f64>), ascender: f64, descender: f64, rotated: bool) {
    if let Some(advance) = advance.filter(|a| rotated || *a != ascender - descender) {
        layer.info.vert_width = Some(advance);
    }
    if let Some(down) = origin.map(|o| ascender - o).filter(|down| *down != 0.0) {
        layer.info.vert_origin = Some(down);
    }
}

/// Gives every master and intermediate layer after the default master's the vertical advance and
/// origin of its location: the font's values plus their deltas there, measured against the
/// ascender and descender of the layer's master. Run once the masters' metrics are set.
pub(crate) fn vary(sfnt: &FontRef, font: &mut Font) {
    let Some(vertical) = Vertical::new(sfnt, 0.0, 0.0).filter(|v| v.has_vmtx) else { return };
    let vvar = sfnt.vvar().ok();
    let outlines = sfnt.gvar().ok().zip(sfnt.glyf().ok()).zip(sfnt.loca(None).ok());
    let bounds = sfnt.glyph_metrics(Size::unscaled(), LocationRef::default());
    let (axes, masters) = (font.axes.clone(), Arc::clone(&font.masters));
    let lines: HashMap<&str, (f64, f64)> =
        masters.iter().map(|m| (m.id.as_str(), (font.metric_pos(m, metric::ASCENDER, 0.0), font.metric_pos(m, metric::DESCENDER, 0.0)))).collect();
    let whole = |v: f64| (v + 0.5).floor();
    for index in 0..font.glyphs.len() {
        let Ok(gid) = u32::try_from(index) else { break };
        let id = GlyphId::new(gid);
        let top = bounds.bounds(id).map_or(0.0, |b| f64::from(b.y_max).ceil());
        let (advance, origin) = vertical.values(gid, top);
        let Some(mut glyph) = font.glyphs.get_mut_at(index) else { continue };
        for layer in glyph.layers.iter_mut().skip(1) {
            let Some((ascender, descender)) = lines.get(layer.master.as_str()).copied() else { continue };
            let coords = crate::anchors::normalized(&axes, &masters, layer).unwrap_or_default();
            // The heights of the vertical origin and of the bottom, the last two phantom points.
            let phantoms = outlines
                .as_ref()
                .and_then(|((gvar, glyf), loca)| gvar.phantom_point_deltas(glyf, loca, &coords, id))
                .map_or((0.0, 0.0), |[_, _, top, bottom]| (top.y.to_f64(), bottom.y.to_f64()));
            let taller = vvar.as_ref().and_then(|t| t.advance_delta(id, &coords)).map_or(phantoms.0 - phantoms.1, |d| d.to_f64());
            let higher = match vertical.origins {
                Some(_) => vvar.as_ref().and_then(|t| t.v_origin_y_delta(id, &coords)).map_or(0.0, |d| d.to_f64()),
                None => phantoms.0,
            };
            place(layer, (advance.map(|a| whole(a + taller)), origin.map(|o| whole(o + higher))), ascender, descender, vertical.is_rotated(gid));
        }
    }
}
