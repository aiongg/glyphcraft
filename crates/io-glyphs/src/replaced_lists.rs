//! Blue value and stem lists a UFO's reader kept as written ([`Param::is_as_written`]) that zones or
//! stems set since replace ([`replaces_as_written`]). A list the user gave a value is not one of them.
//!
//! A `.glyphs` file has no such mark: the list would be an ordinary custom parameter there, which
//! comes before the zones and stems. So the file does not get it.

use std::borrow::Cow;
use std::sync::Arc;

use glyphcraft_model::{Font, Master, Param, replaces_as_written};

/// Whether the zones and stems a file of format `version` holds of `m` replace the list `p`.
fn is_replaced(font: &Font, m: &Master, p: &Param, version: u32) -> bool {
    if p.disabled {
        return false;
    }
    let mut zones = font.alignment_zones(m);
    // Versions 3 and 4 hold the overshoots only, which come first.
    if version != 2 {
        zones.truncate(zones.len().saturating_sub(m.zones.len()));
    }
    replaces_as_written(p, &zones, &font.stem_widths(m, true), &font.stem_widths(m, false))
}

/// The document without them, as `version` writes it.
pub(crate) fn without(font: &Font, version: u32) -> Cow<'_, Font> {
    let mut out = Cow::Borrowed(font);
    for (i, m) in font.masters.iter().enumerate() {
        if !m.params.0.iter().any(|p| is_replaced(font, m, p, version)) {
            continue;
        }
        if let Some(to) = Arc::make_mut(&mut out.to_mut().masters).get_mut(i) {
            to.params.0.retain(|p| !is_replaced(font, m, p, version));
        }
    }
    out
}

/// What [`without`] leaves out, one line each.
pub(crate) fn losses(font: &Font, version: u32) -> Vec<String> {
    let mut out = Vec::new();
    for m in font.masters.iter() {
        let name = if m.name.is_empty() { &m.id } else { &m.name };
        for p in m.params.0.iter().filter(|p| is_replaced(font, m, p, version)) {
            out.push(format!("master `{name}`: the list `{}` kept from a UFO, which the master's zones or stems replace", p.name));
        }
    }
    out
}
