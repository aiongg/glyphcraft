//! What a run of a command is called in the history, told from its parameters. A `command.batch` that repeats one command,
//! as for every master, is named by it.

use std::collections::HashSet;

use serde_json::Value;

/// The name of the undo step of the command `id` with `params`: its label, or, for one that goes two ways by a parameter,
/// the name of the way it goes, as the command itself records it. A command whose parameters do not tell the way has its
/// label: a toggle left to find it, or `hint.tt.setAssembly`, where it takes assembling the text. `None` for a command
/// there is not.
pub fn label(id: &str, params: &Value) -> Option<&'static str> {
    let given = |key: &str| params.get(key).and_then(Value::as_bool);
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let way = |key: &str, on: &'static str, off: &'static str| given(key).map(|is| if is { on } else { off });
    let name = match id {
        "font.features.setAutomatic" => way("automatic", "Turn On Automatic Update", "Turn Off Automatic Update"),
        "font.features.setDisabled" => way("disabled", "Disable Feature Entries", "Enable Feature Entries"),
        "font.instance.setActive" => way("active", "Include Instance in Export", "Leave Instance Out of Export"),
        "glyph.setAutoLayerRecipe" => way("auto", "Set Auto Layer Recipe", "Remove Auto Layer Recipe"),
        "glyph.setExport" => way("export", "Include Glyph in Export", "Leave Glyph Out of Export"),
        "glyph.setSourceActive" => way("active", "Use Between Masters", "Leave Source Out of Interpolation"),
        "glyph.reorder" => params.get("glyphs").and_then(Value::as_array).map(|names| {
            // `.notdef` never moves.
            let moved: HashSet<&str> = names.iter().filter_map(Value::as_str).filter(|name| *name != ".notdef").collect();
            if moved.len() == 1 { "Move Glyph" } else { "Move Glyphs" }
        }),
        "glyph.toggleLocked" => way("locked", "Lock Glyph", "Unlock Glyph"),
        "guide.addMarkers" => way("clear", "Clear Guide Markers", "Add Guide Markers"),
        "guide.toggleMeasurement" => way("on", "Show Guide Measurements", "Hide Guide Measurements"),
        "layers.toggleVisibility" => way("visible", "Show Layer", "Hide Layer"),
        "path.convertNodes" => match text("to") {
            Some("smooth") => Some("Convert to Smooth"),
            Some("corner") => Some("Convert to Corner"),
            _ => None,
        },
        "path.setMask" => match (given("mask"), text("mode")) {
            (Some(false), _) => Some("Unmask"),
            (_, Some("intersect")) => Some("Intersecting Mask"),
            _ => Some("Mask"),
        },
        "path.setNodeWidths" => way("clear", "Clear Node Widths", "Set Node Widths"),
        "path.setStroke" => match text("tip") {
            _ if params.get("width").is_some_and(Value::is_null) => Some("Remove Stroke"),
            Some("even") => Some("Even Stroke"),
            Some("oval") => Some("Oval Nib"),
            Some("flat") => Some("Flat Nib"),
            _ => None,
        },
        "path.setReversePaths" => Some(if given("reverse") == Some(false) { "Stop Reversing Paths" } else { "Reverse Paths" }),
        "preview.toggleInstanceVisibility" => way("on", "Show Instance in Preview", "Hide Instance in Preview"),
        "smartGlyph.setLayerPole" if text("pole") == Some("none") => Some("Remove Layer from Property Value"),
        "transform.distribute" => match text("axis") {
            Some("horizontal") => Some("Distribute Horizontally"),
            Some("vertical") => Some("Distribute Vertically"),
            _ => None,
        },
        _ => None,
    };
    name.or_else(|| crate::find_command(id).map(|spec| spec.label))
}
