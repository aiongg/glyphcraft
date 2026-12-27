//! Part of `font_record`: what only this area uses of it.

pub use glyphcraft_engine_base::font_record::*;

use glyphcraft_model::UserData;

pub fn held(data: &UserData, name: &str) -> Option<Kind> {
    KINDS.into_iter().find(|kind| shelf(data, *kind).is_some_and(|s| s.get(name).is_some()))
}

/// Takes the value `name` out, and the record with its last value. Says whose it was.
pub fn remove(data: &mut UserData, name: &str) -> Option<Kind> {
    let kind = held(data, name)?;
    let mut left = shelf(data, kind)?.clone();
    left.retain(|key, _| key != name);
    put_shelf(data, kind, (!left.is_empty()).then_some(left));
    Some(kind)
}
