//! Part of `dialog::form`: what no area uses of it.

pub use glyphcraft_engine_base::dialog::form::*;

use serde_json::Value;

use super::fields::{self};
use super::spec::{DialogSpec, Fields};

/// The spec `id` names and its tabs; a dialog with tabs gives the tab `tab` (its id, its dialog's id or its position;
/// the first when `None`).
pub fn resolve(spec: DialogSpec, tab: Option<&Value>) -> Result<(DialogSpec, Option<ShownTab>), String> {
    let Fields::Tabs(list) = spec.fields else {
        return Ok((spec, super::tab_of(spec.id)));
    };
    let at = match tab {
        None | Some(Value::Null) => 0,
        Some(tab) => tab_at(list, spec.title, tab)?,
    };
    let tab = list.get(at).ok_or_else(|| format!("`{}` has no tabs", spec.title))?;
    Ok((tab.dialog, Some((list, at))))
}
