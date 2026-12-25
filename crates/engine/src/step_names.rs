//! What a run of a command is called in the history, told from its parameters. A `command.batch` that repeats one command,
//! as for every master, is named by it.

use serde_json::Value;

/// The name of the undo step of the command `id` with `params`: its label, or, for one that turns something on or off by a
/// parameter, the name of the way it goes, as the command itself records it. A toggle that is not told the way has its
/// label. `None` for a command there is not.
pub fn label(id: &str, params: &Value) -> Option<&'static str> {
    let given = |key: &str| params.get(key).and_then(Value::as_bool);
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let way = |key: &str, on: &'static str, off: &'static str| given(key).map(|is| if is { on } else { off });
    let name = match id {
        "font.features.setAutomatic" => way("automatic", "Turn On Automatic Update", "Turn Off Automatic Update"),
        "font.features.setDisabled" => way("disabled", "Disable Feature Entries", "Enable Feature Entries"),
        "font.instance.setActive" => way("active", "Include Instance in Export", "Leave Instance Out of Export"),
        "glyph.setExport" => way("export", "Include Glyph in Export", "Leave Glyph Out of Export"),
        "glyph.setSourceActive" => way("active", "Use Source in Interpolation", "Leave Source Out of Interpolation"),
        "glyph.toggleLocked" => way("locked", "Lock Glyph", "Unlock Glyph"),
        "guide.toggleMeasurement" => way("on", "Show Guide Measurements", "Hide Guide Measurements"),
        "layers.toggleVisibility" => way("visible", "Show Layer", "Hide Layer"),
        "path.setMask" => match (given("mask"), text("mode")) {
            (Some(false), _) => Some("Unmask"),
            (_, Some("intersect")) => Some("Intersecting Mask"),
            _ => Some("Mask"),
        },
        "path.setReversePaths" => Some(if given("reverse") == Some(false) { "Stop Reversing Paths" } else { "Reverse Paths" }),
        "preview.toggleInstanceVisibility" => way("on", "Show Instance in Preview", "Hide Instance in Preview"),
        "smartGlyph.setLayerPole" if text("pole") == Some("none") => Some("Remove Layer from Property Value"),
        _ => None,
    };
    name.or_else(|| crate::find_command(id).map(|spec| spec.label))
}
