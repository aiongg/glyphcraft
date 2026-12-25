//! Add pixel glyph (row `dialog.addPixelGlyph`): the offer the Pixel tool makes when the font lacks the glyph it
//! paints with, `pixel` or `pixel.round`. Asked after `pixel.setPixels` returns `pixelGlyphMissing` (a click or drag of the tool); Add runs
//! `pixel.addPixelGlyph`, whose pixel is as large as the grid spacing, and Cancel leaves the font as it
//! was. The next click paints.

use serde_json::{Map, Value};

use super::spec::{After, DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[DialogSpec::new("dialog.addPixelGlyph", "Add pixel glyph", "pixel.addPixelGlyph", Fields::Fixed(|_| Vec::new()))
    .run_on_ok()
    .buttons("Add", "")
    .message("This font does not have the glyph that the Pixel tool paints with. Add it?")
    .after(After { command: "pixel.setPixels", params: follow_up })];

/// The parameters to open the offer with after `pixel.setPixels` returned `result`: which of the two glyphs it is, and
/// no size, so it gets the default one. `None` when the font has the glyph.
fn follow_up(_request: &Value, result: &Value) -> Option<Map<String, Value>> {
    if result.get("pixelGlyphMissing").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(result.get("round").map(|round| ("round".to_string(), round.clone())).into_iter().collect())
}
