//! A large two-axis family built in code, for `cargo xtask perf`.
//!
//! Four masters (weight 400 and 700 by width 75 and 100), one glyph per code point: the first 95 are
//! Basic Latin, the rest sit in the CJK Unified Ideographs block. Every glyph is an oval and a bar
//! beside it, so all masters of a glyph have the same node structure and interpolate. Nothing here
//! comes from an existing font.

use glyphcraft_engine::model::Font;

use crate::testfonts::draw::{self, Draw, Style, m, oval, rect};

/// The glyph named for a code point.
pub fn glyph_name(cp: u32) -> String {
    format!("uni{cp:04X}")
}

/// The glyph the suite edits.
pub const EDITED: &str = "uni0041";

/// `glyphs` glyphs (`.notdef` included) on two axes.
pub fn build(glyphs: usize) -> Font {
    let masters = [
        m("m01", "Regular", &[400.0, 100.0], 400.0),
        m("m02", "Bold", &[700.0, 100.0], 700.0),
        m("m03", "Condensed", &[400.0, 75.0], 400.0),
        m("m04", "Condensed Bold", &[700.0, 75.0], 700.0),
    ];
    let (mut f, mut styles) = draw::font("Perf Family", &[("Weight", "wght"), ("Width", "wdth")], &masters);
    for (s, ms) in styles.iter_mut().zip(&masters) {
        s.wide = if ms.location.get(1).is_some_and(|w| *w < 100.0) { 0.8 } else { 1.0 };
    }
    draw::add(&mut f, &styles, ".notdef", &[], |s| body(0, s));
    for i in 0..glyphs.saturating_sub(1) {
        let cp = if i < 95 { 0x20 + i as u32 } else { 0x4E00 + (i - 95) as u32 };
        draw::add(&mut f, &styles, &glyph_name(cp), &[cp], |s| body(i, s));
    }
    f.instances = std::sync::Arc::new(vec![draw::instance("Regular", &[400.0, 100.0])]);
    f
}

fn body(i: usize, s: &Style) -> Draw {
    let w = (360.0 + (i % 7) as f64 * 12.0) * s.wide;
    Draw::new((w + s.stem + 150.0).round()).path(oval(w / 2.0 + 50.0, s.cap / 2.0, w / 2.0, s.cap / 2.0)).path(rect(
        w + 80.0,
        0.0,
        w + 80.0 + s.stem,
        s.xh,
    ))
}
