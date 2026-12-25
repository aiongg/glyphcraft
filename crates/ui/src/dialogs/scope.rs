//! The Selected Glyphs box of the dialogs that work on the whole font or on some of its glyphs: off, the command gets
//! every glyph; on, the glyphs selected in Font View, or in Edit View the glyph shown.

use serde_json::{Map, Value, json};

use super::fields::Field;
use crate::app::GlyphCraftApp;

/// The field's key.
const SELECTED: &str = "selectedGlyphs";

/// The box, off at first.
pub fn field() -> Field {
    Field::bool(SELECTED, "Selected Glyphs", false, "Only the glyphs selected in Font View, or the glyph shown in Edit View; off: every glyph")
}

/// The glyphs the box stands for, as the dialog's `glyphs` target ([`super::spec::DialogSpec::from_window`]).
pub fn from_window(app: &GlyphCraftApp) -> Map<String, Value> {
    let glyphs: Vec<String> =
        if app.font_view_shows() { app.view.tabs().selected().to_vec() } else { app.view.tab().glyph.iter().cloned().collect() };
    if glyphs.is_empty() { Map::new() } else { Map::from_iter([("glyphs".to_string(), json!(glyphs))]) }
}

/// Every glyph unless the box is on: a null `glyphs` in the parameters `out` stands in for the dialog's target.
pub fn apply(values: &Map<String, Value>, out: &mut Map<String, Value>) {
    if values.get(SELECTED) != Some(&Value::Bool(true)) {
        out.insert("glyphs".into(), Value::Null);
    }
}

/// Whether the box is on while no glyph is selected: the command would read the missing `glyphs` in `params` as every
/// glyph.
pub fn lacks_glyphs(values: &Map<String, Value>, params: &Value) -> bool {
    values.get(SELECTED) == Some(&Value::Bool(true)) && params.get("glyphs").and_then(Value::as_array).is_none_or(Vec::is_empty)
}
