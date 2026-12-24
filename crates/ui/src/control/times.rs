//! `ui.times`: where the time of the frames goes ([`crate::app::timing`]).

use serde_json::{Value, json};

use super::{Method, object};
use crate::app::{GlyphCraftApp, timing};

pub const METHODS: &[(&str, Method)] = &[("ui.times", times)];

/// `{on?: bool, with?: part}`: `on` starts afresh or stops, without it the reply is what was measured.
fn times(app: &mut GlyphCraftApp, params: &Value) -> Result<Value, String> {
    const M: &str = "ui.times";
    let params = object(M, params)?;
    match params.get("on") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => {
            timing::measure(*on);
            return Ok(json!({ "measuring": on }));
        }
        Some(_) => return Err(format!("{M}: `on` must be true or false")),
    }
    let with = match params.get("with") {
        None | Some(Value::Null) => None,
        Some(Value::String(with)) => Some(with.as_str()),
        Some(_) => return Err(format!("{M}: `with` must be the name of a part")),
    };
    let mut out = timing::report(with);
    if let (Some(out), Some(graphics)) = (out.as_object_mut(), &app.graphics) {
        out.insert("graphics".into(), json!({ "backend": graphics.backend, "adapter": graphics.adapter }));
    }
    Ok(out)
}
