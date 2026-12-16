//! Vertical metrics of a compiled font (`vhea`, `vmtx`, `VORG`) read into the source model.
//!
//! - `vhea` gives the master's `vheaVertAscender`, `vheaVertDescender` and `vheaVertLineGap`
//!   parameters. They are always set when the table exists: the export writes `vhea` and `vmtx`
//!   only when the three are stated.
//! - A glyph's vertical advance becomes its layer's `vert_width` unless it equals the export's
//!   default, the typographic ascender minus descender.
//! - A glyph's vertical origin comes from `VORG` (its entry, else the table's default) or, without
//!   `VORG`, from `vmtx`: top side bearing plus the glyph's top. The model measures it down from the
//!   typographic ascender, and an origin at the ascender stays unset.
//!

use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{FontInfo, Layer};
use skrifa::raw::types::GlyphId;
use skrifa::raw::{FontRef, TableProvider};

/// The tables [`Vertical`] reads, which `lib.rs` leaves out of its "tables not read" warning.
pub(crate) const TABLES: [&str; 3] = ["vhea", "vmtx", "VORG"];

/// The vertical tables of one font.
pub(crate) struct Vertical<'a> {
    font: &'a FontRef<'a>,
    typo_ascender: f64,
    typo_descender: f64,
    has_vmtx: bool,
}

impl<'a> Vertical<'a> {
    /// `None` when the font has no readable `vhea`.
    pub(crate) fn new(font: &'a FontRef<'a>, typo_ascender: f64, typo_descender: f64) -> Option<Self> {
        font.vhea().ok()?;
        Some(Self { font, typo_ascender, typo_descender, has_vmtx: font.vmtx().is_ok() })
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

    /// Sets `layer`'s vertical advance and origin from glyph `gid`, whose top is `top`.
    pub(crate) fn read_glyph(&self, gid: u32, top: f64, layer: &mut Layer) {
        if !self.has_vmtx {
            return;
        }
        let id = GlyphId::new(gid);
        let Ok(vmtx) = self.font.vmtx() else { return };
        if let Some(advance) = vmtx.advance(id) {
            let advance = f64::from(advance);
            if advance != self.typo_ascender - self.typo_descender {
                layer.info.vert_width = Some(advance);
            }
        }
        let origin = match self.font.vorg() {
            Ok(vorg) => {
                let own = vorg.vert_origin_y_metrics().iter().find(|m| m.glyph_index() == id).map(|m| m.vert_origin_y());
                Some(f64::from(own.unwrap_or(vorg.default_vert_origin_y())))
            }
            Err(_) => vmtx.side_bearing(id).map(|tsb| f64::from(tsb) + top),
        };
        if let Some(origin) = origin {
            let down = self.typo_ascender - origin;
            if down != 0.0 {
                layer.info.vert_origin = Some(down);
            }
        }
    }
}
