//! Path › Set Stem Width (`dialog.stemWidth`): picks one of the layer's measured stems (`autometer.measure`) and makes
//! it wider or narrower, or gives it the nearest of the master's stem values, previewed with `autometer.setStemWidth`.
//!
//! The list leaves out stems no node of the layer's paths carries (a component's). A stem's row says which way it runs,
//! its width and where it is, all as they were when the dialog opened.

use glyphcraft_engine::Session;
use serde_json::{Map, Value, json};

use super::fields::{Field, MAX_CHOICES, format_number};
use super::spec::{DialogSpec, Fields};

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new("dialog.stemWidth", "Set Stem Width", "autometer.setStemWidth", Fields::TargetedShaped(fields, params))];

/// The largest change the command takes (`glyphcraft_pathops::stem_filters::MAX_FILTER_STEM`).
const MAX_CHANGE: f64 = 2_000.0;

fn fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let glyph = targets.get("glyph").and_then(Value::as_str).ok_or("Set Stem Width: select one glyph first")?.to_string();
    let mut query: Map<String, Value> =
        ["glyph", "layer", "side"].iter().filter_map(|k| targets.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    query.insert("counters".into(), json!(false));
    query.insert("corners".into(), json!(false));
    let measured = session.query("autometer.measure", &Value::Object(query)).map_err(|e| e.to_string())?;
    let stems = measured.get("stems").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let rows: Vec<(String, String)> = stems.iter().filter_map(row).take(MAX_CHOICES).collect();
    let choices: Vec<(&str, &str)> = rows.iter().map(|(index, label)| (index.as_str(), label.as_str())).collect();
    let Some((first, _)) = choices.first() else {
        return Err(format!("Set Stem Width: {glyph} has no stem in this layer whose width can change"));
    };
    Ok(vec![
        Field::choice("stem", &format!("Stem of {glyph}"), &choices, first, "The stem to change, with its width and place before the change"),
        Field::number(
            "by",
            "Change By",
            -MAX_CHANGE,
            MAX_CHANGE,
            0.0,
            "Units added to the width; each edge moves by half, except an edge on a metric line, which stays",
        ),
        Field::bool("snap", "Use the Master's Stem Value", false, "Give the stem the nearest stem value of the master instead"),
    ])
}

/// The choice for one measured stem: its index and its text. `None` for a stem that cannot change.
fn row(stem: &Value) -> Option<(String, String)> {
    if stem.get("editable").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let index = stem.get("index").and_then(Value::as_u64)?;
    let width = stem.get("width").and_then(Value::as_f64)?;
    let direction = stem.get("direction").and_then(Value::as_str)?;
    // The middle of an edge along the axis the stem's width is measured on.
    let axis = usize::from(direction == "horizontal");
    let middle = |edge: &str| {
        let ends = stem.get(edge)?.as_array()?;
        let at = |end: usize| ends.get(end)?.get(axis)?.as_f64();
        Some((at(0)? + at(1)?) / 2.0)
    };
    let (a, b) = (middle("first")?, middle("second")?);
    let [from, to] = [a.min(b), a.max(b)].map(|v| format_number(v.round()));
    let width = format_number(width);
    let label = match direction {
        "vertical" => format!("Vertical, {width} wide, x {from} to {to}"),
        "horizontal" => format!("Horizontal, {width} wide, y {from} to {to}"),
        _ => format!("Diagonal, {width} wide, x {from} to {to}"),
    };
    Some((index.to_string(), label))
}

/// The command's parameters from the field values.
fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let stem = v.get("stem").and_then(Value::as_str).and_then(|text| text.parse::<u64>().ok());
    if let Some(stem) = stem {
        out.insert("stem".into(), json!(stem));
    }
    if v.get("snap").and_then(Value::as_bool) == Some(true) {
        out.insert("snap".into(), json!(true));
    } else {
        out.insert("by".into(), json!(v.get("by").and_then(Value::as_f64).unwrap_or(0.0)));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
    use crate::control;

    fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
        control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// The menu item lists the glyph's stem, and a change of 20 makes it 20 wider.
    #[test]
    fn a_stem_picked_from_the_list_gets_wider() {
        let mut session = Session::with_document();
        session.execute("glyph.newGlyph", &json!({"name": "I"})).ok();
        session.execute("path.addRectangle", &json!({"glyph": "I", "x": 100, "y": 0, "width": 80, "height": 700})).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("I".into())));
        app.drain();

        app.fire(CommandRef::new("autometer.setStemWidth"));
        app.drain();
        let open = call(&mut app, "ui.dialog.inspect", json!({}));
        assert!(open.to_string().contains("Vertical, 80 wide, x 100 to 180"), "{open}");
        call(&mut app, "ui.dialog.set", json!({"field": "by", "value": 20}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        let measured = app.session.query("autometer.measure", &json!({"glyph": "I"})).unwrap();
        assert_eq!(measured["stems"][0]["width"], json!(100.0), "{measured}");
    }
}
