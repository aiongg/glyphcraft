//! Primitive Measurements (row `dialog.primitiveMeasurements`): the size of the rectangle or ellipse a click with the
//! Primitives tool places. The tool's click names `dialog.primitiveMeasurements` with the click as `x`, `y` and the
//! mode as `shape`; [`for_click`] picks the dialog of that shape's command.
//!
//! One spec row, two dialogs: the rectangle's (the one `dialog.open {dialog}` finds) and the ellipse's
//! (`dialog.open {command: "path.addEllipse"}`). The click is the shape's bottom-left corner, as in `path.addRectangle`
//! and `path.addEllipse` without `fromCenter`.

use glyphcraft_model::MAX_COORDINATE;
use serde_json::{Map, Value};

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

/// What the Primitives tool's click asks for.
pub const CLICK: &str = "dialog.primitiveMeasurements";

/// The size the fields open with, in font units.
const DEFAULT_SIZE: f64 = 100.0;

pub const RECTANGLE: DialogSpec = DialogSpec::new(CLICK, "Add Rectangle", "path.addRectangle", Fields::Fixed(fields));

pub const ELLIPSE: DialogSpec = DialogSpec::new(CLICK, "Add Ellipse", "path.addEllipse", Fields::Fixed(fields));

pub const SPECS: &[DialogSpec] = &[RECTANGLE, ELLIPSE];

fn fields(_: &glyphcraft_engine_base::Session) -> Vec<Field> {
    let max = 2.0 * MAX_COORDINATE;
    vec![
        Field::number("width", "Width", 1.0, max, DEFAULT_SIZE, "The shape's width in font units, to the right of the click"),
        Field::number("height", "Height", 1.0, max, DEFAULT_SIZE, "The shape's height in font units, above the click"),
    ]
}

/// The dialog a click with the Primitives tool opens, with the parameters to open it with: the click's
/// `{glyph, layer?, side?, x, y, shape: "rectangle" | "ellipse"}` without `shape`.
pub fn for_click(params: &Value) -> Option<(DialogSpec, Map<String, Value>)> {
    let mut m = params.as_object()?.clone();
    let dialog = match m.remove("shape").as_ref().and_then(Value::as_str) {
        Some("ellipse") => ELLIPSE,
        _ => RECTANGLE,
    };
    Some((dialog, m))
}
