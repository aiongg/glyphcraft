//! The stated names an export would build itself follow a new style name or family name
//! ([`glyphcraft_fontinfo::made_names`]). What an export builds is asked of the compiler's own code.

use std::sync::Arc;

use glyphcraft_compile::drawing::resolve;
use glyphcraft_compile::info::derive;
use glyphcraft_fontinfo::made_names::{self, Basis, Names, Of, leave_out};
use glyphcraft_model::{Font, GlyphTable, Target};

/// [`made_names::follow`] with the names an export builds.
#[must_use]
pub(super) fn follow(before: &Font, font: &mut Font) -> Vec<String> {
    made_names::follow(before, font, &built)
}

/// The names an export of a master or a static export entry of `font` builds on `basis`; `None` for a variable font's entry.
fn built(font: &Font, of: Of<'_>, basis: Basis) -> Option<Names> {
    // No name depends on the drawings or on the other entries. An entry between masters is read at the first one.
    let mut read = Font { glyphs: GlyphTable::default(), kerning: Arc::default(), ..font.clone() };
    let target = match of {
        Of::Master(id) => Target::Master(id.to_string()),
        Of::Entry(i) => {
            let mut entry = font.instances.get(i)?.clone();
            if font.master_at(&entry.location.in_order(&font.axes)).is_none() {
                entry.location.clone_from(&font.masters.first()?.location);
            }
            read.instances = Arc::new(vec![entry]);
            Target::Instance(0)
        }
    };
    let mut resolved = resolve(&read, &target).ok()?;
    leave_out(&mut resolved.properties, &mut resolved.params, of, basis);
    let info = derive(&resolved, "", &mut Vec::new());
    let name = |id: u16| info.name(id);
    let (linked_family, linked_style) = (name(1).unwrap_or_default(), name(2).unwrap_or_default());
    // The typographic names are left out of an export where they repeat the style-linked ones.
    let family = name(16).unwrap_or_else(|| linked_family.clone());
    let style = name(17).unwrap_or_else(|| linked_style.clone());
    Some(Names { family, style, linked_family, linked_style, full: name(4).unwrap_or_default(), postscript: name(6).unwrap_or_default() })
}
