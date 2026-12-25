//! What the drawing tools add to a new path: the kind of its curves and a stroke, as the options bar says
//! ([`crate::ToolOptions`]).

use serde_json::{Map, Value, json};

use crate::output::{Action, Invocation, Output};
use crate::selection::{Item, Selection};
use crate::tool::ToolSettings;

/// `add`, a `path.addPath` for the shape `shape` or a `command.batch` that adds it, with a stroke of `width` units; as it is
/// for no width.
pub fn stroked(add: Invocation, target: &Map<String, Value>, shape: usize, width: Option<f64>) -> Invocation {
    let Some(width) = width.filter(|w| *w > 0.0) else { return add };
    let mut params = target.clone();
    params.insert("shapes".into(), json!([shape]));
    params.insert("width".into(), json!(width));
    let stroke = json!({"command": "path.setStroke", "params": params});
    if add.id == "command.batch" {
        let mut all = add.params;
        if let Some(steps) = all.get_mut("steps").and_then(Value::as_array_mut) {
            steps.push(stroke);
        }
        return Invocation::new("command.batch", all);
    }
    let steps = [json!({"command": add.id, "params": add.params}), stroke];
    Invocation::new("command.batch", json!({"label": "Draw Stroke", "steps": steps}))
}

/// Runs [`stroked`] and selects the new path. A single command says itself what it added; a batch doesn't.
pub fn drawn(add: Invocation, target: &Map<String, Value>, shape: usize, width: Option<f64>) -> Output {
    let invocation = stroked(add, target, shape, width);
    let several = invocation.id == "command.batch";
    let mut out = Output::with(Action::Run { invocation });
    if several {
        out.push(Action::Select { selection: Selection::from_items([Item::Shape(shape)]) });
    }
    out
}

/// The thickness the pens draw with.
pub fn pen(settings: &ToolSettings) -> Option<f64> {
    settings.options.as_stroke.then_some(settings.options.stroke)
}

/// `add` with the curves that were chosen: the path whose nodes are cubic becomes quadratic, or stays cubic in a glyph
/// that has quadratic curves.
pub fn curved(mut add: Invocation, settings: &ToolSettings) -> Invocation {
    let Some(quadratic) = settings.options.quadratic else { return add };
    let params = match add.id.as_str() {
        "path.addPath" => Some(&mut add.params),
        // The step that adds the path comes first.
        "command.batch" => add
            .params
            .pointer_mut("/steps/0")
            .filter(|step| step.get("command").is_some_and(|c| c == "path.addPath"))
            .and_then(|step| step.get_mut("params")),
        _ => None,
    };
    if let Some(params) = params.and_then(Value::as_object_mut) {
        params.insert("curve".into(), json!(if quadratic { "quadratic" } else { "cubic" }));
    }
    add
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::options::ToolOptions;

    #[test]
    fn a_new_path_gets_its_stroke_in_the_same_step() {
        let add = Invocation::new("path.addPath", json!({"glyph": "A", "closed": false}));
        assert_eq!(stroked(add.clone(), &Map::new(), 2, None), add);
        let both = stroked(add.clone(), &Map::new(), 2, Some(80.0));
        assert_eq!(both.params["steps"][0]["params"], add.params);
        assert_eq!(both.params["steps"][1], json!({"command": "path.setStroke", "params": {"shapes": [2], "width": 80.0}}));
        assert_eq!(stroked(both, &Map::new(), 2, Some(10.0)).params["steps"].as_array().map(Vec::len), Some(3), "a batch grows");
        let settings = ToolSettings { options: ToolOptions { quadratic: Some(true), ..ToolOptions::default() }, ..ToolSettings::default() };
        assert_eq!(curved(add, &settings).params["curve"], "quadratic");
    }
}
