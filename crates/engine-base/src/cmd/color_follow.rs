//! The colors of a color drawing go on to the other masters ([`glyphcraft_color::follow`]).
//! Runs inside every edit, so they change in the same step of Undo.

use std::sync::Arc;

use glyphcraft_color::follow;
use glyphcraft_model::Font;

/// For every glyph `next` changed against `before`: what was colored in one master is colored
/// in the others too, where their part had the same colors before. Glyphs the edit did not
/// touch are not looked into.
pub fn color_parts_follow(next: &mut Font, before: &Font) {
    let (new, old) = (next.glyphs.as_arcs(), before.glyphs.as_arcs());
    if next.masters.len() < 2 || std::ptr::eq(new, old) {
        return;
    }
    let changes: Vec<_> = (new.iter().enumerate())
        .filter_map(|(i, g)| {
            let was = match old.get(i) {
                Some(b) if Arc::ptr_eq(b, g) => return None,
                Some(b) if b.name == g.name => b.as_ref(),
                _ => before.glyph(&g.name)?,
            };
            let changes = follow::follow_edit(next, g, was);
            (!changes.is_empty()).then_some((i, changes))
        })
        .collect();
    for (i, changes) in changes {
        if let Some(mut glyph) = next.glyphs.get_mut_at(i) {
            follow::apply(&mut glyph, &changes);
        }
    }
}
