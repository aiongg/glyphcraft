//! A font as its styles are interpolated: what is built on a drawing that is left out or missing follows what the other
//! drawings give there ([`glyphcraft_spacing::followers`]).
//!
//! Row: `glyph.setSourceActive`.
//!
//! Each static, variable and interpolatable font is interpolated from the font [`of`] or [`in_space`] gives, and so is what the
//! app shows of an instance or of a place between the masters. The left-out drawings themselves stay in it as they are stored,
//! with their mark. This comes before corners, smart components and the like are drawn into paths, since it places components.
//!
//! It reads the whole font: the glyph that something follows need not be among those shown. A font reduced to a few glyphs is
//! taken from the result and compiled with [`crate::Options::followed`].

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use glyphcraft_interp::instance::{InterpOptions, ModelKind, interpolate_layer_in};
use glyphcraft_interp::regions::sub_space_locations;
use glyphcraft_interp::sources::{is_inactive, with_inactive_interpolated, with_these_interpolated};
use glyphcraft_interp::{Designspace, GlyphSources, InterpError, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, Shape};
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
    let mut drawn = Known::drawn(font, data);
    let made = in_spaces(font, &spaces, data, &mut drawn);
    // Work that was asked to stop says nothing about the font.
    if crate::check_stop().is_ok() {
        Known::keep(font, data, made.as_ref(), drawn);
    }
    made
}

/// [`of`] for a compile with `options`; `None` too when `font` is made of a font that has it already.
pub(crate) fn for_compile(font: &Font, options: &crate::Options) -> Option<Font> {
    if options.followed { None } else { of(font, options.glyph_data.0.as_ref()) }
}

/// [`of`] for the variable font of `space`, whose settings can leave out masters.
pub fn in_space(font: &Font, space: &Designspace, data: Option<&Arc<GlyphData>>) -> Option<Font> {
    if is_incomplete(font) { in_spaces(font, std::slice::from_ref(space), data, &mut None) } else { None }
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

/// `kept` holds drawings made before in the same `spaces`, and then those that `font` itself has.
fn in_spaces(font: &Font, spaces: &[Designspace], data: Option<&Arc<GlyphData>>, kept: &mut Option<Drawn>) -> Option<Font> {
    let readers = Readers::of(font);
    if !font.glyphs.iter().any(|g| readers.has(&g.name) && lacks_a_drawing(font, g)) {
        *kept = None;
        return None;
    }
    let data = data.cloned().or_else(|| GlyphData::new().ok().map(Arc::new))?;
    let interp = KeyInterp::default();
    let mut out: Option<Font> = None;
    let mut last = kept.take();
    for round in 0..MAX_ROUNDS {
        let from = out.as_ref().unwrap_or(font);
        let (filled, all) = filled(from, spaces, &readers, last.as_ref());
        last = all.then(|| {
            let tried = from.glyphs.iter().filter(|g| readers.has(&g.name) && lacks_a_drawing(font, g)).map(|g| g.name.clone()).collect();
            Drawn { from: from.clone(), font: filled.clone().unwrap_or_else(|| from.clone()), tried }
        });
        if round == 0 {
            kept.clone_from(&last);
        }
        let Some(filled) = filled else { break };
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

/// `font` with the drawings that are left out or missing in the glyphs that others read, `None` when none can be made; and
/// whether each was tried, which one that fails can prevent. A glyph that `before` had as `font` has it is taken from there.
fn filled(font: &Font, spaces: &[Designspace], readers: &Readers, before: Option<&Drawn>) -> (Option<Font>, bool) {
    let mut kept: HashMap<&str, &Arc<Glyph>> = HashMap::new();
    if let Some(before) = before {
        let changed = before.changed(font);
        for g in font.glyphs.iter().filter(|g| readers.has(&g.name) && lacks_a_drawing(font, g)) {
            let known = before.tried.contains(&g.name) && !changed.contains(g.name.as_str());
            if let Some(drawn) = before.font.glyph(&g.name).filter(|_| known) {
                kept.insert(&g.name, drawn);
            }
        }
    }
    let mut out: Option<Font> = None;
    let mut all = true;
    for space in spaces {
        let to_draw = |name: &str| readers.has(name) && !kept.contains_key(name);
        match with_these_interpolated(out.as_ref().unwrap_or(font), space, &linear(), to_draw) {
            Ok(Some(drawn)) => out = Some(drawn),
            Ok(None) => {}
            Err(_) => all = false,
        }
    }
    if kept.is_empty() {
        return (out, all);
    }
    if !all {
        // What comes out does not depend on what was asked for before.
        return filled(font, spaces, readers, None);
    }
    let from = out.as_ref().unwrap_or(font);
    let glyphs: Vec<Arc<Glyph>> = from.glyphs.iter().map(|g| Arc::clone(kept.get(g.name.as_str()).copied().unwrap_or(g))).collect();
    if glyphs.iter().zip(font.glyphs.iter()).all(|(now, was)| Arc::ptr_eq(now, was)) {
        return (None, all);
    }
    (Some(Font { glyphs: GlyphTable::from_glyphs(glyphs), ..font.clone() }), all)
}

/// What [`filled`] made of a font.
#[derive(Clone)]
struct Drawn {
    from: Font,
    font: Font,
    /// The glyphs that were to be drawn. Another one can get its first reader later.
    tried: HashSet<String>,
}

impl Drawn {
    /// The glyphs that differ between `font` and the one this was made from, and all that have one of them as a component at any
    /// depth: a smart component takes the values it leaves open from its glyph. The kept font holds its glyphs, so one at the
    /// same address is the same.
    fn changed<'a>(&'a self, font: &'a Font) -> HashSet<&'a str> {
        let same = |g: &Arc<Glyph>| self.from.glyph(&g.name).is_some_and(|was| Arc::ptr_eq(g, was));
        let gone = self.from.glyphs.iter().filter(|g| font.glyph(&g.name).is_none());
        let mut open: Vec<&str> = font.glyphs.iter().filter(|g| !same(g)).chain(gone).map(|g| g.name.as_str()).collect();
        let mut changed: HashSet<&str> = open.iter().copied().collect();
        if open.is_empty() {
            return changed;
        }
        let mut users: HashMap<&str, HashSet<&str>> = HashMap::new();
        for g in font.glyphs.iter() {
            for shape in g.layers.iter().flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape {
                    users.entry(&c.glyph).or_default().insert(&g.name);
                }
            }
        }
        while let Some(name) = open.pop() {
            open.extend(users.remove(name).into_iter().flatten().filter(|user| changed.insert(user)));
        }
        changed
    }
}

/// What [`of`] gave last. An export asks for the same font several times, and a view for each line it shows.
struct Known {
    font: Font,
    data: Option<Arc<GlyphData>>,
    made: Option<Font>,
    /// The left-out and missing drawings of `font`, which the next font takes where nothing they are made of has changed.
    drawn: Option<Drawn>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

impl Known {
    fn get(font: &Font, data: Option<&Arc<GlyphData>>) -> Option<Option<Font>> {
        let known = KNOWN.try_lock().ok()?;
        let known = known.as_ref().filter(|known| known.is_of(font, data))?;
        Some(known.made.as_ref().map(|made| Font { glyphs: made.glyphs.clone(), ..font.clone() }))
    }

    /// The drawings of the last font, when all that decides them beside the glyphs is in `font` as it was.
    fn drawn(font: &Font, data: Option<&Arc<GlyphData>>) -> Option<Drawn> {
        let known = KNOWN.try_lock().ok()?;
        known.as_ref().filter(|known| known.goes_for(font, data))?.drawn.clone()
    }

    fn keep(font: &Font, data: Option<&Arc<GlyphData>>, made: Option<&Font>, drawn: Option<Drawn>) {
        if let Ok(mut known) = KNOWN.try_lock() {
            *known = Some(Known { font: font.clone(), data: data.cloned(), made: made.cloned(), drawn });
        }
    }

    /// Whether all that decides what follows is in `font` as it was. The kept font holds its tables, so one at the same address is
    /// the same.
    fn is_of(&self, font: &Font, data: Option<&Arc<GlyphData>>) -> bool {
        std::ptr::eq(self.font.glyphs.as_arcs(), font.glyphs.as_arcs()) && Arc::ptr_eq(&self.font.kerning, &font.kerning) && self.goes_for(font, data)
    }

    /// [`Known::is_of`] but for the glyphs and the kerning.
    fn goes_for(&self, font: &Font, data: Option<&Arc<GlyphData>>) -> bool {
        let was = &self.font;
        was.axes.shares(&font.axes)
            && was.metrics.shares(&font.metrics)
            && was.numbers.shares(&font.numbers)
            && was.units_per_em == font.units_per_em
            && Arc::ptr_eq(&was.masters, &font.masters)
            && Arc::ptr_eq(&was.instances, &font.instances)
            && Arc::ptr_eq(&was.info, &font.info)
            && Arc::ptr_eq(&was.extra, &font.extra)
            && was.source == font.source
            && self.data.as_ref().map(Arc::as_ptr) == data.map(Arc::as_ptr)
    }
}
