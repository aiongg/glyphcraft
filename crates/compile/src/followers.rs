//! A font as its styles are interpolated: what is built on a drawing that is left out or missing follows what the other
//! drawings give there ([`glyphcraft_spacing::followers`]).
//!
//! Row: `glyph.setSourceActive`.
//!
//! Each static, variable and interpolatable font is interpolated from the font [`of`] or [`in_space`] gives, and so is every
//! view of a finished font. The left-out drawings themselves stay in it as they are stored, with their mark. This comes before
//! corners, smart components and the like are drawn into paths, since it places components.

use std::cell::OnceCell;
use std::sync::{Arc, Mutex};

use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer_in};
use glyphcraft_interp::regions::sub_space_locations;
use glyphcraft_interp::sources::{is_inactive, with_inactive_interpolated, with_these_interpolated};
use glyphcraft_interp::{Designspace, GlyphSources, InterpError, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_spacing::LayerAt;
use glyphcraft_spacing::followers::{Readers, followed};

/// Most rounds of drawing the left-out layers and moving what follows them. A further round is needed only where a glyph that
/// follows has a layer left out itself and another glyph follows that one.
const MAX_ROUNDS: usize = 8;

/// Interpolates a referenced glyph at an intermediate layer's location, as an instance would. The
/// designspace is built from the first font asked about, on the first call: keep one only while
/// the font's axes, masters and info stay.
#[derive(Default)]
pub struct KeyInterp {
    designspace: OnceCell<std::result::Result<Designspace, String>>,
}

impl LayerAt for KeyInterp {
    fn layer_at(&self, font: &Font, glyph: &Glyph, location: &[f64]) -> std::result::Result<Layer, String> {
        // A discrete axis gives each location its own sub-space.
        let own = glyphcraft_interp::regions::has_discrete_axes(font)
            .then(|| Designspace::for_static(font, location).map(|(ds, _)| ds).map_err(|e| e.to_string()))
            .transpose()?;
        let ds = match &own {
            Some(ds) => ds,
            None => self
                .designspace
                .get_or_init(|| Designspace::for_static(font, &[]).map(|(ds, _)| ds).map_err(|e| e.to_string()))
                .as_ref()
                .map_err(Clone::clone)?,
        };
        // As an instance: a glyph the master the model starts from lacks starts from the declared origin.
        let declared;
        let ds = if ds.origin().is_some_and(|m| glyph.layer(&m.id).is_none()) {
            declared = Designspace::for_discrete(font, location).map_err(|e| e.to_string())?;
            &declared
        } else {
            ds
        };
        let at: Option<Vec<f64>> = ds.axes().iter().map(|a| location.get(a.font_axis).copied()).collect();
        let at = Location(at.ok_or("the location has no value on an axis that interpolates")?);
        let sources = GlyphSources::of(font, ds, &glyph.name).map_err(|e| e.to_string())?;
        let model = if font.info.settings.font_type.as_deref() == Some("variable") { ModelKind::Variable } else { ModelKind::Default };
        interpolate_layer_in(font, ds, &sources, &at, &InterpOptions { model, ..InterpOptions::default() }).map_err(|e| e.to_string())
    }
}

/// `font` with what is built on its left-out and missing drawings as a style at those masters has it; `None` when nothing follows
/// one. `data` is the document's glyph data, the built-in data when absent.
pub fn of(font: &Font, data: Option<&Arc<GlyphData>>) -> Option<Font> {
    if !is_incomplete(font) {
        return None;
    }
    if let Some(known) = Known::get(font, data) {
        return known;
    }
    let places = sub_space_locations(font).ok()?;
    let spaces: Vec<Designspace> = places.iter().filter_map(|place| Designspace::for_discrete(font, place).ok()).collect();
    let made = in_spaces(font, &spaces, data);
    Known::keep(font, data, made.as_ref());
    made
}

/// [`of`] for the variable font of `space`, whose settings can leave out masters.
pub fn in_space(font: &Font, space: &Designspace, data: Option<&Arc<GlyphData>>) -> Option<Font> {
    if is_incomplete(font) { in_spaces(font, std::slice::from_ref(space), data) } else { None }
}

/// `font` as a variable font of `space` is made of it: with what follows a left-out or missing drawing ([`in_space`]), and
/// those drawings made from the others of their glyph ([`with_inactive_interpolated`]). `None` when that changes nothing.
pub(crate) fn drawn_in(font: &Font, space: &Designspace, data: Option<&Arc<GlyphData>>) -> Result<Option<Font>, InterpError> {
    let followed = in_space(font, space, data);
    let drawn = with_inactive_interpolated(followed.as_ref().unwrap_or(font), space, &linear())?;
    Ok(drawn.or(followed))
}

fn linear() -> InterpOptions {
    InterpOptions { hoi: false, ..InterpOptions::default() }
}

/// Whether a glyph of `font` has a drawing left out, or none for a master. Without axes nothing stands between the masters.
fn is_incomplete(font: &Font) -> bool {
    !font.axes.is_empty() && font.glyphs.iter().any(|g| lacks_a_drawing(font, g))
}

fn lacks_a_drawing(font: &Font, glyph: &Glyph) -> bool {
    glyph.layers.iter().any(is_inactive) || font.masters.iter().any(|m| glyph.layer(&m.id).is_none())
}

fn in_spaces(font: &Font, spaces: &[Designspace], data: Option<&Arc<GlyphData>>) -> Option<Font> {
    let readers = Readers::of(font);
    if !font.glyphs.iter().any(|g| readers.has(&g.name) && lacks_a_drawing(font, g)) {
        return None;
    }
    let data = data.cloned().or_else(|| GlyphData::new().ok().map(Arc::new))?;
    let interp = KeyInterp::default();
    let mut out: Option<Font> = None;
    for _ in 0..MAX_ROUNDS {
        let from = out.as_ref().unwrap_or(font);
        let Some(filled) = filled(from, spaces, &readers) else { break };
        let Some(next) = followed(font, from, filled, &readers, &data, Some(&interp)) else { break };
        let again = next
            .glyphs
            .iter()
            .zip(from.glyphs.iter())
            .any(|(now, was)| !Arc::ptr_eq(now, was) && readers.has(&now.name) && lacks_a_drawing(font, now) && now != was);
        out = Some(next);
        if !again {
            break;
        }
    }
    out
}

/// `font` with the drawings that are left out or missing in the glyphs that others read; `None` when none can be made.
fn filled(font: &Font, spaces: &[Designspace], readers: &Readers) -> Option<Font> {
    let mut out: Option<Font> = None;
    for space in spaces {
        if let Ok(Some(drawn)) = with_these_interpolated(out.as_ref().unwrap_or(font), space, &linear(), |name| readers.has(name)) {
            out = Some(drawn);
        }
    }
    out
}

/// What [`of`] gave last. An export asks for the same font several times, and a view for each line it shows.
struct Known {
    font: Font,
    data: Option<Arc<GlyphData>>,
    made: Option<Font>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

impl Known {
    fn get(font: &Font, data: Option<&Arc<GlyphData>>) -> Option<Option<Font>> {
        let known = KNOWN.try_lock().ok()?;
        let known = known.as_ref().filter(|known| known.is_of(font, data))?;
        Some(known.made.as_ref().map(|made| Font { glyphs: made.glyphs.clone(), ..font.clone() }))
    }

    fn keep(font: &Font, data: Option<&Arc<GlyphData>>, made: Option<&Font>) {
        if let Ok(mut known) = KNOWN.try_lock() {
            *known = Some(Known { font: font.clone(), data: data.cloned(), made: made.cloned() });
        }
    }

    /// Whether all that decides what follows is in `font` as it was. The kept font holds its tables, so one at the same address is
    /// the same.
    fn is_of(&self, font: &Font, data: Option<&Arc<GlyphData>>) -> bool {
        let was = &self.font;
        std::ptr::eq(was.glyphs.as_arcs(), font.glyphs.as_arcs())
            && was.axes.shares(&font.axes)
            && was.metrics.shares(&font.metrics)
            && was.numbers.shares(&font.numbers)
            && was.units_per_em == font.units_per_em
            && Arc::ptr_eq(&was.masters, &font.masters)
            && Arc::ptr_eq(&was.instances, &font.instances)
            && Arc::ptr_eq(&was.info, &font.info)
            && Arc::ptr_eq(&was.kerning, &font.kerning)
            && Arc::ptr_eq(&was.extra, &font.extra)
            && was.source == font.source
            && self.data.as_ref().map(Arc::as_ptr) == data.map(Arc::as_ptr)
    }
}
