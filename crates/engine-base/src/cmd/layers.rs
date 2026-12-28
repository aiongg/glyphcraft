//! Part of `cmd::layers`: what more than one area uses of it.

use glyphcraft_model::{Font, Glyph, Layer};

/// Most layers one glyph may have; adding a backup beyond it is refused.
pub const MAX_LAYERS: usize = 4096;

// ── Helpers ─────────────────────────────────────────────────────────────────────────────────────

/// The row kind of a layer in the palette.
pub fn kind(l: &Layer) -> &'static str {
    let a = &l.info.attrs;
    if l.is_master_layer() {
        "master"
    } else if !a.coordinates.is_empty() {
        "intermediate"
    } else if !a.axis_rules.is_empty() {
        "alternate"
    } else if a.color_palette.is_some() || a.full_color || a.sbix_size.is_some() || a.svg {
        "color"
    } else if l.is_background_layer() {
        "background"
    } else if a.is_empty() {
        "backup"
    } else {
        "other"
    }
}

/// The glyph's layers in palette order.
pub fn palette_order<'g>(font: &Font, g: &'g Glyph) -> Vec<&'g Layer> {
    let mut out = Vec::with_capacity(g.layers.len());
    for m in font.masters.iter() {
        out.extend(g.layers.iter().filter(|l| l.master == m.id && l.is_master_layer()));
        out.extend(g.layers.iter().filter(|l| l.master == m.id && !l.is_master_layer()));
    }
    out
}

/// A new layer id, in the 8-4-4-4-12 hex form layer ids usually take, that `taken` refuses for
/// none of the glyphs. It depends only on `seed`, so replaying a journal gives the same id.
pub fn new_layer_id(seed: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    fn fnv(basis: u64, text: &str) -> u64 {
        text.bytes().fold(basis, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
    }
    (0u32..10_000).find_map(|n| {
        let text = format!("{seed}#{n}");
        let (a, b) = (fnv(0xCBF2_9CE4_8422_2325, &text), fnv(0x6C62_272E_07BB_0142, &text));
        let id = format!("{:08X}-{:04X}-{:04X}-{:04X}-{:012X}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF);
        (!taken(&id)).then_some(id)
    })
}
