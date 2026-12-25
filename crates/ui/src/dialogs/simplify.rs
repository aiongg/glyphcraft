//! The one field of Simplify Path (`dialog.simplifyPath`): the slider Smoothing, as the options bar of the Pencil has it.

use craft::ui::patterns::form_dialogs::{CustomContext, DialogFields, FieldValue};
use egui::{Response, Ui};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::fields::{Custom, Field};
use crate::app::tongue::Tongue;
use crate::places::kit::panel::{Number, Slider};

const SMOOTHING: Custom = Custom { name: "smoothing", check, row: Some(row) };
const USUAL: f64 = 25.0;
const MOST: f64 = 100.0;
/// The width of the slider with its field.
const WIDE: f32 = 260.0;

pub fn fields(_: &Session) -> Vec<Field> {
    let doc = "How far the curves may move: 0 hardly, 100 gives the calmest line";
    vec![Field::custom("smoothing", "Smoothing", SMOOTHING, Value::Null, json!(USUAL), doc)]
}

fn check(field: &Field, value: &Value) -> Result<Value, String> {
    let given = value.as_f64().filter(|v| (0.0..=MOST).contains(v));
    given.map(|v| json!(v)).ok_or_else(|| format!("`{}` must be a number from 0 to {MOST}", field.key))
}

fn row(ui: &mut Ui, fields: &mut DialogFields, _: &mut CustomContext, field: &Field) -> Response {
    let now = match fields.get(&field.key) {
        Some(FieldValue::Json(value)) => value.as_f64(),
        _ => None,
    };
    let now = now.unwrap_or(USUAL);
    let label = field.shown_label(&Tongue::of(ui)).into_owned();
    let shown = ui.scope(|ui| {
        // The slider takes all the room there is, and a window that fits what it shows offers the whole screen.
        ui.set_max_width(WIDE.min(ui.available_width()));
        Slider::new(Number::new(&label, Some(now)).unit("%").decimals(0).range(0.0..=MOST)).show(ui)
    });
    let start = shown.response.id.with("start");
    if let Some(to) = shown.inner.and_then(|turn| crate::places::shared::turned::value(ui, start, now, turn)) {
        fields.set(field.key.clone(), FieldValue::Json(json!(to)));
    }
    shown.response
}
