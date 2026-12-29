//! Part of `cmd::layers`: what more than one area uses of it.

use glyphcraft_interp::sources::set_inactive;
use glyphcraft_model::backgrounds::KEPT;
use glyphcraft_model::{Font, Glyph, Layer, LayerAttrs};

/// Most layers one glyph may have; adding a backup beyond it is refused.
pub const MAX_LAYERS: usize = 4096;

// ── Helpers ─────────────────────────────────────────────────────────────────────────────────────

/// The name of the next version of `master`: one more than the highest number among those the glyph has.
pub fn version_name(glyph: &Glyph, master: &str) -> String {
    let numbers = glyph.layers.iter().filter(|l| l.master == master && !l.is_master_layer());
    let last = numbers.filter_map(|l| l.info.name.as_deref()?.strip_prefix("Version ")?.parse::<u32>().ok()).max();
    format!("Version {}", last.unwrap_or(0).saturating_add(1))
}

/// The time of the session's clock as a version is dated.
pub fn kept_now(s: &crate::Session) -> Option<String> {
    s.clock.as_ref().and_then(|clock| clock()).and_then(crate::clock::last_change_text)
}

/// Makes `layer`, a copy of a layer of its master, the version `id` called `name`, dated `kept`, and puts it behind the
/// master's other layers in `glyph`.
pub fn keep_version(glyph: &mut Glyph, mut layer: Layer, id: String, name: String, kept: Option<&str>) {
    layer.id = id;
    layer.info.name = Some(name);
    layer.info.attrs = LayerAttrs::default();
    layer.forget_role();
    layer.set_own_text(KEPT, kept);
    set_inactive(&mut layer, false);
    layer.info.visible = false;
    let at = glyph.layers.iter().rposition(|l| l.master == layer.master).map_or(glyph.layers.len(), |i| i + 1);
    glyph.layers.insert(at, layer);
}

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
