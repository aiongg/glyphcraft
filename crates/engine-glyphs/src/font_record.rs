//! Part of `font_record`: what only this area uses of it.

pub use glyphcraft_engine_base::font_record::*;

use glyphcraft_model::{Font, UserData};
use serde_json::Value;

/// The value kept in `font` as `name`, and who put it there.
pub fn get(font: &Font, name: &str) -> Option<(Kind, Value)> {
    KINDS.into_iter().find_map(|kind| Some((kind, read(shelf(&font.info.user_data, kind)?.get(name)?)?)))
}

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
