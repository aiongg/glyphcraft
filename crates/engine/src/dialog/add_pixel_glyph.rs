//! Add pixel glyph (row `dialog.addPixelGlyph`): the offer the Pixel tool makes when the font has no glyph named
//! `pixel`. Asked after `pixel.setPixels` returns `pixelGlyphMissing` (a click or drag of the tool); Add runs
//! `pixel.addPixelGlyph` with its defaults, a square as large as the grid spacing, and Cancel leaves the font as it
//! was. The next click paints.

use serde_json::{Map, Value};

use super::spec::{After, DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[DialogSpec::new("dialog.addPixelGlyph", "Add pixel glyph", "pixel.addPixelGlyph", Fields::Fixed(|_| Vec::new()))
    .run_on_ok()
    .buttons("Add", "")
    .message("The Pixel tool paints with the glyph named pixel, which this font does not have. Add it?")
    .after(After { command: "pixel.setPixels", params: follow_up })];

/// The parameters to open the offer with after `pixel.setPixels` returned `result`: none, so the glyph gets its
/// default size. `None` when the font has the glyph.
fn follow_up(_request: &Value, result: &Value) -> Option<Map<String, Value>> {
    (result.get("pixelGlyphMissing").and_then(Value::as_bool) == Some(true)).then(Map::new)
}
