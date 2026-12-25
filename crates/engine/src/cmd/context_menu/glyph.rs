//! The canvas menu's glyph section's colour swatches and Copy Glyph Names formats, which Font View's glyph menu
//! (`fontView.glyphMenu`) also offers.

use serde_json::{Map, Value, json};

use super::step;
use crate::model::{ColorLabel, Font};

/// The twelve numbered label colours, in index order.
pub const COLOR_NAMES: [&str; 12] =
    ["Red", "Orange", "Brown", "Yellow", "Light Green", "Dark Green", "Cyan", "Blue", "Purple", "Pink", "Light Gray", "Dark Gray"];

/// The formats of Copy Glyph Names: the `glyph.copyGlyphNames` format and the choice's label.
pub const COPY_FORMATS: [(&str, &str); 6] = [
    ("spaceSeparated", "Space Separated"),
    ("onePerLine", "One per Line"),
    ("commaSeparated", "Comma Separated"),
    ("slashed", "Slashed"),
    ("pythonList", "Python List"),
    ("unicodes", "Unicodes"),
];

/// The swatches: the twelve label colours, then No Color (`value` null). `steps` colour `glyphs`; `layerSteps` colour
/// their layer `layer` (all their layers' own label when `layer` is `None`: the command's default).
pub fn colors(font: &Font, glyphs: &[String], layer: Option<&str>) -> Vec<Value> {
    // A label of its own color is none of the swatches, nor No Color: as in Font View's menu.
    let shared: Option<Option<ColorLabel>> = {
        let mut labels = glyphs.iter().filter_map(|n| font.glyph(n)).map(|g| g.info.color);
        labels.next().filter(|first| labels.all(|l| l == *first))
    };
    let swatch = |value: Option<u8>, label: &str| {
        let color = value.map_or(Value::Null, |i| json!(i));
        let mut layer_params = Map::new();
        layer_params.insert("glyphs".into(), json!(glyphs));
        if let Some(layer) = layer {
            layer_params.insert("layer".into(), json!(layer));
        }
        layer_params.insert("color".into(), color.clone());
        json!({
            "value": color,
            "label": label,
            "checked": shared == Some(value.map(ColorLabel::Index)),
            "steps": [step("glyph.setColorLabel", json!({"glyphs": glyphs, "color": color}))],
            "layerSteps": [step("glyph.setLayerColorLabel", Value::Object(layer_params))],
        })
    };
    (0u8..).zip(COLOR_NAMES).map(|(i, name)| swatch(Some(i), name)).chain(std::iter::once(swatch(None, "No Color"))).collect()
}
