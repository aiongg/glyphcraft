//! Whether a change to one glyph leaves a component of it, or of another glyph, without the anchor it stood on.
//!
//! A component stands on an anchor of what is before it on its layer, and that may offer an anchor of a glyph several
//! composites down. So a change is judged by its result: [`lost_hold`] lays a glyph out in the font before and after.
//!
//! The same anchor means the same name offered by the same part. When a circumflex loses its `top`, the acute over it finds
//! the `top` of the letter and drops onto the circumflex: it stands on an anchor of that name, and has lost its hold. What
//! the change put in place of another part, or added, counts as the same: standing on that is what was asked for.

use std::collections::HashMap;

use glyphcraft_components::align::{self, Hold, Step};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Layer, Shape};

use super::mark_giving::{ROUNDING, apart};

/// What a command changes in a glyph.
pub(super) enum Change<'a> {
    /// Parts have the glyph `to` for another one, at the same place in the list of shapes.
    Part { to: &'a str },
    /// The glyphs named here each got the mark given with them, or have it for another form of it.
    Marks(&'a HashMap<String, String>),
}

impl Change<'_> {
    /// Whether `now`, on `host`, is what the anchor of `was` came from: all the way down, or as far as the changed part.
    pub fn same_hold(&self, host: &str, was: &Hold, now: &Hold) -> bool {
        if was.anchor != now.anchor {
            return false;
        }
        if let Change::Marks(_) = self
            && !now.by.is_empty()
            && now.by.len() < was.by.len()
            && was.by.starts_with(&now.by)
        {
            // A glyph on the way got an anchor of its own for the one it had from its parts: the same one, at the same place.
            return !apart(was.at, now.at, ROUNDING);
        }
        let mut host = host;
        for at in 0..was.by.len().max(now.by.len()) {
            let (Some(old), Some(new)) = (was.by.get(at), now.by.get(at)) else { return false };
            let form = if let Change::Marks(forms) = self { forms.get(host) } else { None };
            match (self, form) {
                (Change::Part { to }, _) if new.glyph == *to => return true,
                (_, Some(form)) => {
                    if new.glyph == *form {
                        return true;
                    }
                    // The new mark may stand before it on the layer.
                    if old.glyph != new.glyph {
                        return false;
                    }
                }
                _ if old != new => return false,
                _ => {}
            }
            host = &new.glyph;
        }
        true
    }
}

/// An aligned component that stood on an anchor and no longer does.
pub(super) struct Lost {
    /// The change gave it another glyph.
    pub swapped: bool,
    /// Its glyph after the change.
    pub part: String,
    pub anchor: String,
    /// The glyph whose anchor of the same name it would stand on instead.
    instead: Option<String>,
    /// What messages call the layer.
    pub layer: String,
}

impl Lost {
    /// Whether it stands on nothing after the change.
    pub fn is_free(&self) -> bool {
        self.instead.is_none()
    }

    /// What happens to it, after its name.
    pub fn told(&self) -> String {
        let (anchor, layer) = (&self.anchor, &self.layer);
        match &self.instead {
            Some(other) => format!("would stand on `{anchor}` of `{other}` instead ({layer})"),
            None => format!("would no longer stand on `{anchor}` ({layer})"),
        }
    }

    /// `None` when the hold `was` of a component of `host` is among `holds`, those after `change`.
    pub fn of(change: &Change, host: &str, was: &Hold, holds: &[Hold], font: &Font, old: &Layer, new: &Layer) -> Option<Self> {
        let now = holds.iter().find(|h| h.shape == was.shape);
        if now.is_some_and(|now| change.same_hold(host, was, now)) {
            return None;
        }
        let part = |layer: &Layer| match layer.shapes.get(was.shape) {
            Some(Shape::Component(c)) => c.glyph.clone(),
            _ => "a component".to_string(),
        };
        let instead = now.filter(|now| now.anchor == was.anchor).and_then(|now| now.by.last()).map(|step: &Step| step.glyph.clone());
        let now = part(new);
        Some(Lost { swapped: part(old) != now, part: now, anchor: was.anchor.clone(), instead, layer: layer_name(font, new) })
    }
}

/// The first aligned component of `glyph`, on a layer that counts in the font, that stood on an anchor in `before` and
/// does not in `after`, which is `before` with `change`. The layers hold the same shapes in the same order in both.
pub(super) fn lost_hold(change: &Change, before: &Font, after: &Font, data: &GlyphData, glyph: &str) -> std::result::Result<Option<Lost>, String> {
    let (Some(was), Some(now)) = (before.glyph(glyph), after.glyph(glyph)) else { return Ok(None) };
    for old in was.layers.iter().filter(|l| !l.is_backup_layer()) {
        let Some(new) = now.layers.iter().find(|l| l.id == old.id) else { continue };
        // A layer that could not be laid out had nothing to lose.
        let held = align::held_by(before, data, was, old).unwrap_or_default();
        if held.is_empty() {
            continue;
        }
        let holds = align::held_by(after, data, now, new).map_err(|e| e.to_string())?;
        if let Some(lost) = held.iter().find_map(|hold| Lost::of(change, glyph, hold, &holds, after, old, new)) {
            return Ok(Some(lost));
        }
    }
    Ok(None)
}

/// What messages call `layer`: its master.
pub(super) fn layer_name(font: &Font, layer: &Layer) -> String {
    let master = font.masters.iter().find(|m| m.id == layer.master).map_or(layer.master.as_str(), |m| font.master_label(m));
    if layer.is_master_layer() { master.to_string() } else { format!("a layer of {master}") }
}
