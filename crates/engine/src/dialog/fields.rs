//! Part of `dialog::fields`: what no area uses of it.

pub use glyphcraft_engine_base::dialog::fields::*;

use serde_json::Value;

/// A value as its field shows it.
pub fn format_value(value: &Value) -> String {
    match value {
        Value::Number(n) => n.as_f64().map(format_number).unwrap_or_default(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
