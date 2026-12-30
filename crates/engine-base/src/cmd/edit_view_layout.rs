//! Part of `cmd::edit_view_layout`: what more than one area uses of it.

use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_textlayout::edit_view::Rect;
use glyphcraft_textlayout::{LENGTH_RANGE, Layout, MAX_ITEMS, Options, Shaping, Text};
use serde_json::Value;

use super::layer_display::vertical_span;
use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::{PreviewPlace, TextShaper, text_shaper};
use crate::text_session::{SessionTextExt, TextSession};

/// The setting that sets where Edit View text wraps, in thousandths of an em.
pub const TEXT_VIEW_WIDTH: &str = "appearance.textViewWidth";
/// The setting's default, ten em.
pub const DEFAULT_TEXT_VIEW_WIDTH: f64 = 10_000.0;

/// The width at which Edit View text wraps, in font units: `width` when given, else `appearance.textViewWidth` ×
/// `units_per_em` / 1000, kept within the layout's [`LENGTH_RANGE`].
pub fn line_width(s: &Session, p: &Params, units_per_em: u16) -> Result<f64> {
    if let Some(width) = p.opt_f64("width")? {
        if !LENGTH_RANGE.contains(&width) {
            return Err(p.bad(format!("`width` must lie between {} and {} units", LENGTH_RANGE.start(), LENGTH_RANGE.end())));
        }
        return Ok(width);
    }
    let thousandths = s.settings().get(TEXT_VIEW_WIDTH).ok().and_then(|v| v.as_f64()).filter(|w| w.is_finite()).unwrap_or(DEFAULT_TEXT_VIEW_WIDTH);
    Ok((thousandths * f64::from(units_per_em) / 1000.0).clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()))
}

/// The master `master` names, else the one the Edit View tab `tab` draws in, else the first.
pub fn chosen_master<'f>(s: &Session, p: &Params, font: &'f Font, tab: &str) -> Result<&'f Master> {
    match p.opt_str("master")? {
        Some(id) => font.masters.iter().find(|m| m.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`"))),
        None => {
            let current = s.edit_tab(tab).and_then(|t| t.current_master(font));
            current.or_else(|| font.masters.first()).ok_or_else(|| p.bad("the font has no master"))
        }
    }
}

/// Gives the items of `text` whose glyph the Edit View tab `tab` shows in a picked layer that layer; an item with a
/// layer of its own keeps it.
pub fn tab_layers(s: &Session, tab: &str, font: &Font, text: &mut Text) {
    let Some(picked) = s.edit_tab(tab).map(|t| t.picked_layers(font)).filter(|l| !l.is_empty()) else { return };
    for at in 0..text.len() {
        if text.layer(at).is_none()
            && let Some(layer) = text.item_glyph(at).and_then(|name| picked.get(name)).copied()
        {
            text.set_layer(at, Some(layer));
        }
    }
}

/// Gives the items `layers` lists their own layer in `text` (`null`: none). The item must show a glyph that has the
/// layer.
pub fn apply_layers(p: &Params, font: &Font, text: &mut Text) -> Result<()> {
    let Some(list) = p.opt_array("layers")? else { return Ok(()) };
    if list.len() > MAX_ITEMS {
        return Err(p.bad(format!("`layers` holds at most {MAX_ITEMS} entries")));
    }
    for entry in list {
        let bad = || p.bad("`layers` must be a list of {item: index, layer: id | null}");
        let o = entry.as_object().ok_or_else(bad)?;
        let item = o.get("item").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
        let layer = match o.get("layer") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) => Some(id.as_str()),
            Some(_) => return Err(bad()),
        };
        let name = text.item_glyph(item).ok_or_else(|| p.bad(format!("item {item} of the text shows no glyph")))?;
        if let Some(id) = layer
            && !font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.id == id))
        {
            return Err(p.bad(format!("glyph `{name}` has no layer `{id}`")));
        }
        text.set_layer(item, layer);
    }
    Ok(())
}

/// A tab's text laid out for Edit View, with what the replies read beside the layout.
pub struct TabLayout {
    pub font: Arc<Font>,
    pub master: String,
    /// The tab's text with the call's `layers` and `selection` applied.
    pub text: Text,
    pub session: TextSession,
    pub layout: Layout,
    /// The master's descender and ascender above the baseline.
    pub span: (f64, f64),
    /// The point the reply's coordinates are measured from, in text coordinates.
    pub shift: (f64, f64),
    pub edited: Option<usize>,
    /// Coordinates are measured from the edited item's origin (`origin: "edited"`).
    pub from_edited: bool,
}

impl TabLayout {
    /// The span a box covers: the descender (at most the ascender) to the ascender.
    pub fn heights(&self) -> (f64, f64) {
        (self.span.0.min(self.layout.ascender), self.layout.ascender)
    }

    pub fn point(&self, x: f64, y: f64) -> [f64; 2] {
        [x - self.shift.0, y - self.shift.1]
    }

    pub fn rect(&self, [x0, y0, x1, y1]: Rect) -> [f64; 4] {
        [x0 - self.shift.0, y0 - self.shift.1, x1 - self.shift.0, y1 - self.shift.1]
    }
}

/// Lays out tab `tab`'s text session (an empty text when the document has none) with the parameters
/// `master`, `width`, `layers`, `selection` and `origin`, as `editView.layout` reads them.
pub fn lay_out_tab(s: &mut Session, p: &Params, tab: &str) -> Result<TabLayout> {
    let session = s.text_session(tab).cloned().unwrap_or_default();
    let index = if session.kerning.shows_kerning() { Some(s.kern_index()?) } else { None };
    let font = Arc::clone(&s.doc()?.font);
    let master = chosen_master(s, p, &font, tab)?;
    let line_width = line_width(s, p, font.units_per_em)?;
    let mut text = session.text.clone();
    tab_layers(s, tab, &font, &mut text);
    apply_layers(p, &font, &mut text)?;
    if let Some(o) = p.opt_object("selection")? {
        let len = text.len();
        let at = |key: &str| {
            o.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n <= len)
                .ok_or_else(|| p.bad(format!("`selection.{key}` must be a whole number from 0 to the text's length ({len})")))
        };
        let (start, end) = (at("start")?, at("end")?);
        if start > end {
            return Err(p.bad("`selection` must run from a start to an end at or after it"));
        }
        text.select(start, end);
    }
    // Edit View shapes only while a feature is on; the shaper is the master's whole preview font, so features that move letters show too.
    let (active, localized) = (session.features.active_tags(), session.features.localized_tags());
    let made = if session.features.any() { Some(text_shaper(s, &PreviewPlace::Master(master.id.clone()))?) } else { None };
    let shaping = match &made {
        Some(Ok(made)) => Some(Shaping { shaper: made.shaper.as_ref(), active: &active, localized }),
        _ => None,
    };
    let options = Options {
        direction: session.direction.layout(),
        kerning: session.kerning,
        line_width,
        index: index.as_deref(),
        cursive: true,
        bidi: session.bidi,
        shaping,
        ..Default::default()
    };
    let mut layout = glyphcraft_textlayout::layout(&font, &master.id, &text, &options).map_err(|e| p.bad(e.to_string()))?;
    if let Some(Err(why) | Ok(TextShaper { wrong: Some(why), .. })) = &made {
        layout.shaping_error.get_or_insert_with(|| why.clone());
    }
    let span = vertical_span(&font, master);
    let edited = text.edited_index();
    let from_edited = match p.opt_str("origin")? {
        None | Some("text") => false,
        Some("edited") => true,
        Some(other) => return Err(p.bad(format!("`origin` must be \"text\" or \"edited\", got \"{other}\""))),
    };
    let shift = if from_edited { edited.and_then(|i| layout.placed.get(i)).map_or((0.0, 0.0), |g| (g.x, g.y)) } else { (0.0, 0.0) };
    let master = master.id.clone();
    Ok(TabLayout { font, master, text, session, layout, span, shift, edited, from_edited })
}

/// The layer an item draws `glyph` in: `own`, the item's own, while the glyph has it, else the glyph's layer of
/// `master`.
pub fn item_layer<'f>(glyph: &'f Glyph, own: Option<&str>, master: &str) -> Option<&'f Layer> {
    own.and_then(|id| glyph.layers.iter().find(|l| l.id == id)).or_else(|| glyph.layer(master))
}
