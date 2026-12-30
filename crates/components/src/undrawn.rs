//! A glyph without a layer in one of the masters: the empty one that stands in for it where one draws, and the master whose
//! drawing is nearest. Also the width a new glyph or layer gets: the *Default Layer Width* parameter
//! (`docs/spec/18-custom-parameters.md`), else the built-in widths.

use std::borrow::Cow;
use std::sync::OnceLock;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value as PValue;
use glyphcraft_model::{Font, Glyph, Layer, Master, data_props, glyph_props};

/// The values a width can have.
pub const WIDTH_RANGE: std::ops::RangeInclusive<f64> = 0.0..=65_535.0;

/// The empty layer that stands in for the one `glyph` lacks in `master`: what the first thing drawn there makes of it.
/// `None` where the glyph has that layer, and for an id that is no master's.
pub fn stand_in(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, master: &str) -> Option<Layer> {
    static BUILT_IN: OnceLock<Option<GlyphData>> = OnceLock::new();
    if glyph.layers.iter().any(|layer| layer.id == master) || font.master(master).is_err() {
        return None;
    }
    let data = data.or_else(|| BUILT_IN.get_or_init(|| GlyphData::new().ok()).as_ref());
    Some(Layer::new(master, new_layer_width(font, data, &glyph.name, master)))
}

/// The layer `id` of `glyph`; where a master lacks it, the empty one that stands in ([`stand_in`]).
pub fn layer_or_stand_in<'g>(font: &Font, data: Option<&GlyphData>, glyph: &'g Glyph, id: &str) -> Option<Cow<'g, Layer>> {
    match glyph.layers.iter().find(|layer| layer.id == id) {
        Some(layer) => Some(Cow::Borrowed(layer)),
        None => stand_in(font, data, glyph, id).map(Cow::Owned),
    }
}

/// Of the other masters in which something is drawn in `glyph`, the one nearest to `master` on the axes; of several as near,
/// the first.
pub fn nearest_drawn<'f>(font: &'f Font, glyph: &Glyph, master: &str) -> Option<&'f Master> {
    let own = font.master(master).ok()?;
    let axes = &font.axes;
    // How far the masters reach on each axis: what counts is the part of that.
    let reach = |place: usize| {
        let values = || font.masters.iter().map(|master| master.location.design(axes, place));
        values().fold(f64::NEG_INFINITY, f64::max) - values().fold(f64::INFINITY, f64::min)
    };
    let reach: Vec<f64> = (0..axes.len()).map(reach).collect();
    let away = |other: &Master| -> f64 {
        let part = |(place, reach): (usize, &f64)| (other.location.design(axes, place) - own.location.design(axes, place)) / reach;
        reach.iter().enumerate().filter(|(_, reach)| **reach > 0.0).map(part).map(|part| part * part).sum()
    };
    let drawn = |other: &&Master| other.id != own.id && glyph.layer(&other.id).is_some_and(|layer| !layer.shapes.is_empty());
    font.masters.iter().filter(drawn).min_by(|a, b| away(a).total_cmp(&away(b)))
}

/// The custom parameter that sets the width of new glyphs and layers.
pub const DEFAULT_LAYER_WIDTH: &str = "Default Layer Width";

/// The width of a new layer when no *Default Layer Width* parameter applies. The built-in widths are for
/// [`BUILT_IN_UNITS`] units per em and follow those of the font ([`in_units_of`]). A file that leaves a width out is read
/// by the rule of its own format, not this one.
pub const BUILT_IN_LAYER_WIDTH: f64 = 600.0;
const BUILT_IN_UNITS: f64 = 1000.0;

/// The built-in width of a new layer of a CJK glyph.
const CJK_LAYER_WIDTH: f64 = 1000.0;

/// The scripts whose glyphs get [`CJK_LAYER_WIDTH`].
pub use glyphcraft_model::shown_metrics::CJK_SCRIPTS;

/// Most suffixes of a name that are left out in turn to find the character it stands for.
const MAX_SUFFIXES: usize = 8;

/// Which share of the em a character has by its code point, whatever its script: Unicode's full and half width forms, and
/// the punctuation and signs of Chinese, Japanese and Korean, which many scripts share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmShare {
    Full,
    Half,
}

fn em_share(cp: u32) -> Option<EmShare> {
    match cp {
        0x3000..=0x303E | 0x31C0..=0x31EF | 0x3200..=0x33FF | 0xFE30..=0xFE4F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 => Some(EmShare::Full),
        0xFF61..=0xFFDC | 0xFFE8..=0xFFEE => Some(EmShare::Half),
        _ => None,
    }
}

/// The [`EmShare`] of a glyph: that of its first code point, else of the one `data` gives its name without suffixes, so
/// that `A.full.alt` is as wide as `A.full`.
fn share_of<'n>(data: Option<&GlyphData>, name: &'n str, unicodes: &[u32]) -> Option<EmShare> {
    let of_name = || {
        let data = data?;
        let without_suffix = |name: &&'n str| name.rsplit_once('.').map(|(base, _)| base).filter(|base| !base.is_empty());
        std::iter::successors(Some(name), without_suffix).take(MAX_SUFFIXES).find_map(|name| data.lookup(name, &[]).unicode).map(|u| u.value)
    };
    unicodes.first().copied().or_else(of_name).and_then(em_share)
}

/// The built-in width of a new layer of a corner component, and the prefix that names one.
const CORNER_LAYER_WIDTH: f64 = 200.0;
const CORNER_PREFIX: &str = "_corner.";

/// The width a new layer of `glyph` gets on `master`. The glyph's script is the one it stores,
/// else the one `data` gives its name and code points; a glyph not in the font yet is looked up
/// by name alone.
pub fn new_layer_width(font: &Font, data: Option<&GlyphData>, glyph: &str, master: &str) -> f64 {
    let unicodes = font.glyph(glyph).map(|g| g.unicodes.as_slice()).unwrap_or_default();
    width_for(font, script_of(font, data, glyph).as_deref(), share_of(data, glyph, unicodes), glyph, master)
}

/// The script of `glyph` in lower case: the one it stores, else the one `data` gives its name
/// and code points; a glyph not in the font yet is looked up by name alone.
fn script_of(font: &Font, data: Option<&GlyphData>, glyph: &str) -> Option<String> {
    let script = match (font.glyph(glyph), data) {
        (Some(g), _) if g.info.script.is_some() => g.info.script.clone(),
        (Some(g), Some(data)) => glyph_props(g, data, false).script.value,
        (None, Some(data)) => data_props(glyph, &[], data, false).script.value,
        (_, None) => None,
    };
    script.map(|s| s.to_lowercase())
}

/// Whether `glyph` belongs to one of the [`CJK_SCRIPTS`], by [`script_of`].
pub fn is_cjk(font: &Font, data: Option<&GlyphData>, glyph: &str) -> bool {
    script_of(font, data, glyph).is_some_and(|s| CJK_SCRIPTS.contains(&s.as_str()))
}

/// [`new_layer_width`] of `glyph` in `font`, whose `script` is known already; `None` for one of the [`CJK_SCRIPTS`] and for
/// one that has a share of the em ([`share_of`]).
pub fn new_width_unless_cjk(font: &Font, data: &GlyphData, script: Option<&str>, glyph: &Glyph, master: &str) -> Option<f64> {
    let script = script.map(str::to_lowercase);
    let cjk = script.as_deref().is_some_and(|s| CJK_SCRIPTS.contains(&s)) || share_of(Some(data), &glyph.name, &glyph.unicodes).is_some();
    (!cjk).then(|| width_for(font, script.as_deref(), None, &glyph.name, master))
}

/// An empty layer for every master of `font`, for a new glyph `name` with `unicodes`, each as
/// wide as [`new_layer_width`] says for that master.
pub fn new_glyph_layers(font: &Font, data: Option<&GlyphData>, name: &str, unicodes: &[u32]) -> Vec<Layer> {
    let script = data.and_then(|data| data_props(name, unicodes, data, false).script.value).map(|s| s.to_lowercase());
    let share = share_of(data, name, unicodes);
    font.masters.iter().map(|m| Layer::new(m.id.as_str(), width_for(font, script.as_deref(), share, name, &m.id))).collect()
}

/// A built-in width in the units per em of `font`, in whole units.
fn in_units_of(font: &Font, width: f64) -> f64 {
    (width * f64::from(font.units_per_em) / BUILT_IN_UNITS).round().clamp(*WIDTH_RANGE.start(), *WIDTH_RANGE.end())
}

/// The *Default Layer Width* entry for `script`, as it stands, else the entry without a script, else the
/// built-in width for the font's units per em. A glyph that has a share of the em goes by the entry for `han` where its
/// script is none of the [`CJK_SCRIPTS`], and a half width form is half as wide as that entry or the em. Entries come from the master's parameters, then the font's; an entry that is
/// not a width is ignored.
fn width_for(font: &Font, script: Option<&str>, share: Option<EmShare>, glyph: &str, master: &str) -> f64 {
    let is_cjk = |s: &&str| CJK_SCRIPTS.contains(s);
    let script = if share.is_some() { script.filter(is_cjk).or(Some("han")) } else { script };
    let part = |width: f64| if share == Some(EmShare::Half) { (width / 2.0).round() } else { width };
    let master_params = font.masters.iter().find(|m| m.id == master).map(|m| &m.params);
    let entries: Vec<(Option<String>, f64)> = master_params
        .into_iter()
        .flat_map(|params| params.all(DEFAULT_LAYER_WIDTH))
        .chain(font.info.params.all(DEFAULT_LAYER_WIDTH))
        .filter_map(width_entry)
        .collect();
    if let Some((_, width)) = script.and_then(|sc| entries.iter().find(|(s, _)| s.as_deref() == Some(sc))) {
        return part(*width);
    }
    match entries.iter().find(|(s, _)| s.is_none()) {
        Some((_, width)) => *width,
        None if glyph.starts_with(CORNER_PREFIX) => in_units_of(font, CORNER_LAYER_WIDTH),
        None if script.is_some_and(|s| CJK_SCRIPTS.contains(&s)) => part(in_units_of(font, CJK_LAYER_WIDTH)),
        None => in_units_of(font, BUILT_IN_LAYER_WIDTH),
    }
}

/// One *Default Layer Width* value: a number, or text holding a number with an optional
/// `script:` prefix.
fn width_entry(v: &PValue) -> Option<(Option<String>, f64)> {
    let (script, number) = match v {
        PValue::Number(n) => (None, n.value().as_f64()),
        PValue::String(s) => match s.as_str().split_once(':') {
            Some((script, rest)) => (Some(script.trim().to_lowercase()), rest.trim().parse::<f64>().ok()?),
            None => (None, s.as_str().trim().parse::<f64>().ok()?),
        },
        _ => return None,
    };
    (number.is_finite() && WIDTH_RANGE.contains(&number)).then_some((script, number))
}
