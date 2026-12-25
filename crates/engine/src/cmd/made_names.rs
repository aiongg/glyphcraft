//! The stated names an export would build itself follow a new style name or family name
//! ([`glyphcraft_fontinfo::made_names`]). What an export builds is asked of the compiler's own code.

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::drawing::resolve;
use glyphcraft_compile::info::derive;
use glyphcraft_compile::plan::postscript_name_from;
use glyphcraft_fontinfo::made_names::{self, Basis, Names, Of, leave_out};
use glyphcraft_model::{Font, GlyphTable, Instance, Target};

/// [`made_names::follow`] with the names an export builds.
#[must_use]
pub(super) fn follow(before: &Font, font: &mut Font) -> Vec<String> {
    made_names::follow(before, font, &built)
}

/// `font` for reading names: none depends on the drawings.
fn names_only(font: &Font) -> Font {
    Font { glyphs: GlyphTable::default(), kerning: Arc::default(), ..font.clone() }
}

/// `font` for reading the names of `entry`, its only export entry: none depends on the others. An entry between masters is
/// read at the first one.
fn with_entry(font: &Font, entry: &Instance) -> Option<Font> {
    let mut entry = entry.clone();
    if font.master_at(&entry.location.in_order(&font.axes)).is_none() {
        entry.location.clone_from(&font.masters.first()?.location);
    }
    Some(Font { instances: Arc::new(vec![entry]), ..names_only(font) })
}

/// Whether exports of the static export entries `a` and `b` of `font` have the same PostScript name or the same `fileName`,
/// their own or one from the master or the font.
pub(super) fn share_a_name(font: &Font, a: &Instance, b: &Instance) -> bool {
    let names = |entry: &Instance| -> Option<[Option<String>; 2]> {
        let read = with_entry(font, entry)?;
        let resolved = resolve(&read, &Target::Instance(0)).ok()?;
        let file = resolved.params.get("fileName").and_then(|v| v.as_str()).filter(|file| !file.trim().is_empty());
        Some([postscript_name_from(Some(&read), &resolved, &Options::default()), file.map(str::to_string)])
    };
    let (Some(a), Some(b)) = (names(a), names(b)) else { return false };
    a.iter().zip(&b).any(|(a, b)| a.is_some() && a == b)
}

/// The names an export of a master or a static export entry of `font` builds on `basis`; `None` for a variable font's entry.
fn built(font: &Font, of: Of<'_>, basis: Basis) -> Option<Names> {
    let mut resolved = match of {
        Of::Master(id) => resolve(&names_only(font), &Target::Master(id.to_string())).ok()?,
        Of::Entry(i) => resolve(&with_entry(font, font.instances.get(i)?)?, &Target::Instance(0)).ok()?,
    };
    leave_out(&mut resolved.properties, &mut resolved.params, of, basis);
    let info = derive(&resolved, "", &mut Vec::new());
    let name = |id: u16| info.name(id);
    let (linked_family, linked_style) = (name(1).unwrap_or_default(), name(2).unwrap_or_default());
    // The typographic names are left out of an export where they repeat the style-linked ones.
    let family = name(16).unwrap_or_else(|| linked_family.clone());
    let style = name(17).unwrap_or_else(|| linked_style.clone());
    Some(Names { family, style, linked_family, linked_style, full: name(4).unwrap_or_default(), postscript: name(6).unwrap_or_default() })
}
