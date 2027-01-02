//! Composites a font file places otherwise than automatic alignment would
//! (`open.alignsCompositeMetrics`).
//!
//! Opening a file moves nothing. A composite alignment agrees with follows its bases from then on. Letters in a row that stand
//! at their advances agree with it too, whatever the kerning between them: they stay there until one of them or the kerning of
//! the pair is edited, and get the kerning then.
//! On a layer it would change, the components that follow the usual rules are aligned horizontally
//! only where that keeps the layer as drawn (an accent at a height of its own still follows the
//! width of its letter), and not at all elsewhere; where a forced one beside them would still give
//! the layer another width, none is aligned. A UFO has said nothing of that, so the layer notes what was worked out
//! ([`PLACED`]) and a save leaves it out ([`as_stated`]) where reading the new file would work out
//! the same. The user setting that switches
//! alignment off for imported files is left out too ([`SWITCHED_OFF`]).
//!
//! A copy of a layer keeps its components in place the same way ([`Copies`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_components::align::{align_layer_cached, align_layer_unkerned, aligned_components, derives_width};
use glyphcraft_components::{AnchorCache, ComponentsError};
use glyphcraft_io_ufo::glyphkeys::LAST_CHANGE;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Array, Str, Value};
use glyphcraft_model::{Alignment, Family, Font, Glyph, Layer, Shape, SourceFormat, is_ufo_family};

/// In a layer's UFO records: the shapes whose alignment opening worked out, each an index, with `:` and the number of the
/// file format after it where the alignment in its place was not the usual one.
const PLACED: &str = "placedByFile";

/// In the font's UFO records: its Disable Automatic Alignment option comes from the user setting.
const SWITCHED_OFF: &str = "alignmentOffBySetting";

/// A position or width less than this far from the aligned one agrees with it: files round.
pub const ROUNDING: f64 = 0.5;

/// The same for a transform's scale and skew.
const SAME_SCALE: f64 = 1e-3;

/// `font`, just read from a UFO, a designspace or a compiled font, with alignment limited or
/// turned off on the layers it would change. With `off` (the user setting Disable Automatic
/// Alignment for Imported Files) the font's own option is switched on too, unless GlyphCraft wrote
/// into the file that it is off. The layers are worked out with the option on as well, so that they
/// keep their places when the user switches it off. Other formats state their alignment. Also
/// returns how many glyphs have such a layer.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn keep(off: bool, data: &GlyphData, mut font: Font) -> (Font, usize) {
    let ufo = is_ufo_family(font.source.format);
    if !(ufo || font.source.format == SourceFormat::Binary) {
        return (font, 0);
    }
    let stated = font.info.settings.disables_automatic_alignment;
    set_option(&mut font, None);
    let mut cache = AnchorCache::new(data);
    let mut found: Vec<(usize, Vec<(usize, Limits)>)> = Vec::new();
    for (i, g) in font.glyphs.as_arcs().iter().enumerate() {
        let layers: Vec<(usize, Limits)> =
            g.layers.iter().enumerate().filter_map(|(k, l)| worked_out(&font, g, l, false, &mut cache).map(|a| (k, a))).collect();
        if !layers.is_empty() {
            found.push((i, layers));
        }
    }
    let count = found.len();
    for (i, layers) in found {
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for (k, limits) in layers {
            if let Some(l) = g.layers.get_mut(k) {
                let shapes = limit(l, &limits);
                if ufo {
                    note(l, &shapes);
                }
            }
        }
    }
    let by_setting = off && stated.is_none();
    set_option(&mut font, if by_setting { Some(true) } else { stated });
    if by_setting && ufo {
        Arc::make_mut(&mut font.extra).insert(Family::Ufo, SWITCHED_OFF, Value::Bool(true));
    }
    (font, count)
}

/// Sets the font's Disable Automatic Alignment option.
fn set_option(font: &mut Font, to: Option<bool>) {
    if font.info.settings.disables_automatic_alignment != to {
        Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = to;
    }
}

/// The alignment that components of a layer get, by shape index.
type Limits = Vec<(usize, Alignment)>;

/// The alignment that keeps `layer` as drawn, for its components that follow the usual rules, and where that is not enough
/// for all of them; `None` when alignment changes nothing. With `stated`, components whose own alignment is set are kept in
/// place too on a layer that has no others, and so are letters that stand in a row without the kerning between them: a copy
/// looks like its layer, while a file means what it states.
fn worked_out(font: &Font, glyph: &Glyph, layer: &Layer, stated: bool, cache: &mut AnchorCache) -> Option<Limits> {
    let having = |wanted: fn(Alignment) -> bool| -> Vec<usize> {
        let is = |s: &Shape| matches!(s, Shape::Component(c) if wanted(c.info.alignment));
        layer.shapes.iter().enumerate().filter(|(_, s)| is(s)).map(|(i, _)| i).collect()
    };
    let usual = having(|a| a == Alignment::Default);
    let changes = |layer: &Layer, cache: &mut AnchorCache| {
        would_change(font, glyph, layer, true, cache) && (stated || would_change(font, glyph, layer, false, cache))
    };
    if (usual.is_empty() && !stated) || !changes(layer, cache) {
        return None;
    }
    // A letter that a component placed by hand keeps out of the row would come into it, and give the layer its width.
    let aligned: BTreeMap<usize, _> = aligned_components(font, cache.data(), glyph, layer).into_iter().collect();
    let level: Limits = usual.iter().filter(|i| aligned.contains_key(i)).map(|&i| (i, Alignment::Horizontal)).collect();
    let free: Limits = usual.iter().map(|&i| (i, Alignment::Disabled)).collect();
    let mut keeps = |limits: &[(usize, Alignment)]| {
        let mut limited = layer.clone();
        limit(&mut limited, limits);
        !changes(&limited, cache)
    };
    if keeps(&level) {
        return Some(level);
    }
    if keeps(&free) {
        return Some(free);
    }
    Some(having(|a| a != Alignment::Disabled).into_iter().map(|i| (i, Alignment::Disabled)).collect())
}

/// Whether alignment, with the kerning between the letters of a row or without (`kerned`), moves a component of `layer` or
/// changes its width. A layer it cannot lay out
/// for what the font lacks (a base glyph, a layer of one) is left alone, as edits leave it.
fn would_change(font: &Font, glyph: &Glyph, layer: &Layer, kerned: bool, cache: &mut AnchorCache) -> bool {
    let align = if kerned { align_layer_cached } else { align_layer_unkerned };
    match align(font, glyph, layer, cache) {
        Ok(None) => false,
        Ok(Some(aligned)) => {
            let near = |a: f64, b: f64, by: f64| (a - b).abs() < by;
            !near(aligned.width, layer.width, ROUNDING)
                || aligned.shapes.iter().zip(&layer.shapes).any(|(a, b)| match (a, b) {
                    (Shape::Component(a), Shape::Component(b)) => {
                        let ([a, b, c, d, x, y], [e, f, g, h, z, w]) = (a.affine().as_coeffs(), b.affine().as_coeffs());
                        let scales = [(a, e), (b, f), (c, g), (d, h)];
                        !(scales.iter().all(|(p, q)| near(*p, *q, SAME_SCALE)) && near(x, z, ROUNDING) && near(y, w, ROUNDING))
                    }
                    _ => false,
                })
        }
        Err(
            ComponentsError::Cycle(_)
            | ComponentsError::TooDeep { .. }
            | ComponentsError::MissingGlyph(_)
            | ComponentsError::MissingLayer { .. }
            | ComponentsError::LimitExceeded { .. },
        ) => false,
        // An edit that reaches the layer would fail on it.
        Err(_) => true,
    }
}

/// Gives the components of `layer` the alignment `limits` say; returns the one each had.
fn limit(layer: &mut Layer, limits: &[(usize, Alignment)]) -> BTreeMap<usize, Alignment> {
    let mut out = BTreeMap::new();
    for &(i, alignment) in limits {
        if let Some(Shape::Component(c)) = layer.shapes.get_mut(i) {
            out.insert(i, c.info.alignment);
            c.info.alignment = alignment;
        }
    }
    out
}

/// Makes copies of the layers of one font look as those layers do. The copy is a new layer, which alignment reaches with
/// the edit that adds it: a component that stands elsewhere than alignment would put it gets the alignment opening gives
/// it ([`keep`]), one that alignment agrees with goes on following its base.
pub struct Copies {
    /// The font the layers are of, with the alignment option of the font the copies are for.
    font: Font,
    /// The copies are for a UFO, which notes what was worked out.
    noted: bool,
    cache: AnchorCache,
}

impl Copies {
    pub fn new(from: &Font, into: &Font, data: &GlyphData) -> Self {
        let mut font = from.clone();
        set_option(&mut font, into.info.settings.disables_automatic_alignment);
        Self { font, noted: is_ufo_family(into.source.format), cache: AnchorCache::new(data) }
    }

    /// `copy`, with the shapes of a layer of glyph `name`, or blended from those of several (`of`), keeps each component in
    /// place that alignment would move in one of them.
    pub fn place<'l>(&mut self, name: &str, of: impl IntoIterator<Item = &'l Layer>, copy: &mut Layer) {
        if !copy.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
            return;
        }
        let Some(glyph) = self.font.glyph(name).cloned() else { return };
        let mut placed = BTreeMap::new();
        for layer in of {
            let mut own = layer.clone();
            if let Some(limits) = worked_out(&self.font, &glyph, layer, true, &mut self.cache) {
                limit(&mut own, &limits);
            }
            for (i, pair) in copy.shapes.iter_mut().zip(&own.shapes).enumerate() {
                if let (Shape::Component(c), Shape::Component(from)) = pair
                    && c.glyph == from.glyph
                    && held(from.info.alignment) > held(c.info.alignment)
                {
                    placed.entry(i).or_insert(c.info.alignment);
                    c.info.alignment = from.info.alignment;
                }
            }
        }
        self.note(copy, placed);
    }

    /// Whether alignment would move something on the layer `layer` of glyph `name`, so that a copy keeps it in place.
    pub fn holds(&mut self, name: &str, layer: &Layer) -> bool {
        let Some(glyph) = self.font.glyph(name).cloned() else { return false };
        worked_out(&self.font, &glyph, layer, true, &mut self.cache).is_some()
    }

    /// Keeps the components of `mine` in place as a copy of the layer `layer` of glyph `name` has them ([`Copies::place`]).
    /// The two layers have the same components in the same order, though the glyphs may have other names.
    pub fn hold(&mut self, name: &str, layer: &Layer, mine: &mut Layer) {
        let mut copy = layer.clone();
        self.place(name, [layer], &mut copy);
        let mut placed = BTreeMap::new();
        for (i, pair) in mine.shapes.iter_mut().zip(&copy.shapes).enumerate() {
            if let (Shape::Component(c), Shape::Component(from)) = pair
                && held(from.info.alignment) > held(c.info.alignment)
            {
                placed.insert(i, c.info.alignment);
                c.info.alignment = from.info.alignment;
            }
        }
        self.note(mine, placed);
    }

    /// Notes on `layer`, for a UFO, that the alignment of the shapes `placed` was worked out.
    fn note(&self, layer: &mut Layer, mut placed: BTreeMap<usize, Alignment>) {
        if self.noted && !placed.is_empty() {
            placed.extend(noted(layer).into_iter().flatten());
            note(layer, &placed);
        }
    }
}

/// How much of a component's place `alignment` leaves alone.
fn held(alignment: Alignment) -> u8 {
    match alignment {
        Alignment::Disabled => 2,
        Alignment::Horizontal => 1,
        _ => 0,
    }
}

/// Whether a copy of `layer` keeps components in place that alignment would move ([`Copies`]), and so has a width that no
/// base changes. A mark may still follow its anchor there.
pub fn stays(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> bool {
    worked_out(font, glyph, layer, true, &mut AnchorCache::new(data)).is_some_and(|limits| {
        let mut copy = layer.clone();
        limit(&mut copy, &limits);
        !derives_width(font, data, glyph, &copy)
    })
}

/// The shapes [`note`] noted on `layer`, each with the alignment it had before; `None` without a note.
fn noted(layer: &Layer) -> Option<BTreeMap<usize, Alignment>> {
    let note = layer.extra.get(Family::Ufo, PLACED).and_then(Value::as_array)?;
    let read = |item: &str| {
        let (shape, before) = match item.split_once(':') {
            Some((shape, "1")) => (shape, Alignment::Forced),
            Some((shape, "3")) => (shape, Alignment::Horizontal),
            Some(_) => return None,
            None => (item, Alignment::Default),
        };
        Some((shape.parse::<usize>().ok()?, before))
    };
    Some(note.items.iter().filter_map(|t| read(t.as_str()?)).collect())
}

fn note(layer: &mut Layer, shapes: &BTreeMap<usize, Alignment>) {
    let written = |(i, before): (&usize, &Alignment)| match before {
        Alignment::Forced => format!("{i}:1"),
        Alignment::Horizontal => format!("{i}:3"),
        Alignment::Default | Alignment::Disabled => i.to_string(),
    };
    let items = shapes.iter().map(|shape| Value::String(Str::new(written(shape)))).collect();
    layer.extra.insert(Family::Ufo, PLACED, Value::Array(Array { items, ..Array::default() }));
}

/// `layer` with the alignment the shapes had before opening worked out another, when reading
/// that from a file works out the alignment they have. `font` has its alignment option off.
fn stated(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Option<Layer> {
    let shapes = noted(layer)?;
    let mut out = layer.clone();
    for (i, before) in shapes {
        if let Some(Shape::Component(c)) = out.shapes.get_mut(i)
            && c.info.alignment != before
        {
            c.info.alignment = before;
            c.info.tidy();
        }
    }
    let mut again = out.clone();
    if let Some(limits) = worked_out(font, glyph, &out, false, cache) {
        limit(&mut again, &limits);
    }
    (again.shapes == layer.shapes).then_some(out)
}

/// `font` as its UFO states it: without the alignment that opening worked out. `None` when there
/// is nothing of the kind.
pub fn as_stated(font: &Font, data: &GlyphData) -> Option<Font> {
    let switched = font.info.settings.disables_automatic_alignment == Some(true) && font.extra.get(Family::Ufo, SWITCHED_OFF).is_some();
    let option = if switched { None } else { font.info.settings.disables_automatic_alignment };
    let mut out = font.clone();
    set_option(&mut out, None);
    let mut cache = AnchorCache::new(data);
    let mut found: Vec<(usize, usize, Layer)> = Vec::new();
    for (i, g) in out.glyphs.as_arcs().iter().enumerate() {
        found.extend(g.layers.iter().enumerate().filter_map(|(k, l)| stated(&out, g, l, &mut cache).map(|l| (i, k, l))));
    }
    if !switched && found.is_empty() {
        return None;
    }
    set_option(&mut out, option);
    for (i, k, layer) in found {
        if let Some(mut g) = out.glyphs.get_mut_at(i)
            && let Some(slot) = g.layers.get_mut(k)
        {
            *slot = layer;
        }
    }
    Some(out)
}

/// The font's Disable Automatic Alignment option is now the user's own choice, which a save writes.
pub fn option_chosen(font: &mut Font) {
    if font.extra.get(Family::Ufo, SWITCHED_OFF).is_some() {
        Arc::make_mut(&mut font.extra).remove(Family::Ufo, SWITCHED_OFF);
    }
}

/// The alignment of `layer`'s components is now the user's own choice, which a save writes.
pub fn alignment_chosen(layer: &mut Layer) {
    layer.extra.remove(Family::Ufo, PLACED);
}

/// `font` as it compares with another reading of its file: as its UFO states it ([`as_stated`]),
/// without the notes.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn comparable(font: &Font, data: &GlyphData) -> Font {
    without_notes(as_stated(font, data).unwrap_or_else(|| font.clone()))
}

/// `font` without the dates of the last change in what its glyphs keep of their files' libs: an open font has those it was opened with, or
/// none, and a later reading of its file has newer ones. A glyph has its date itself too.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn without_kept_dates(mut font: Font) -> Font {
    const LIB: &str = "lib";
    let dated = |layer: &Layer| layer.extra.get(Family::Ufo, LIB).and_then(Value::as_dict).is_some_and(|lib| lib.get(LAST_CHANGE).is_some());
    let glyphs: Vec<usize> = font.glyphs.as_arcs().iter().enumerate().filter(|(_, g)| g.layers.iter().any(dated)).map(|(i, _)| i).collect();
    for i in glyphs {
        let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
        for layer in glyph.layers.iter_mut().filter(|layer| dated(layer)) {
            let Some(mut lib) = layer.extra.get(Family::Ufo, LIB).and_then(Value::as_dict).cloned() else { continue };
            lib.entries.retain(|(key, _)| key.as_str() != LAST_CHANGE);
            if lib.is_empty() {
                layer.extra.remove(Family::Ufo, LIB);
            } else {
                layer.extra.insert(Family::Ufo, LIB, Value::Dict(lib));
            }
        }
    }
    font
}

/// `font` without the notes, for a format that states every component's alignment.
pub(crate) fn without_notes(font: Font) -> Font {
    let mut out = font;
    option_chosen(&mut out);
    let noted = |g: &Glyph| g.layers.iter().any(|l| l.extra.get(Family::Ufo, PLACED).is_some());
    let glyphs: Vec<usize> = out.glyphs.as_arcs().iter().enumerate().filter(|(_, g)| noted(g)).map(|(i, _)| i).collect();
    for i in glyphs {
        if let Some(mut g) = out.glyphs.get_mut_at(i) {
            g.layers.iter_mut().for_each(alignment_chosen);
        }
    }
    out
}
