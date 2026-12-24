//! `tool.options`: what the options bar sets for the tools of the canvas ([`ToolOptions`]).

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_tools::ToolOptions;
use serde_json::Value;

use crate::app::GlyphCraftApp;
use crate::shell::commands::{Module, UiCommand};

pub const SET: &str = "tool.options";

pub const MODULE: Module = Module {
    commands: &[UiCommand {
        id: SET,
        label: "Tool Options",
        menu: &[],
        shortcut: None,
        params: "{convert?: smooth|corner, keepShape?: bool, cut?: shape|open|nodes, eraser?: 1 to 1000 font units, eraserSquare?: bool, hint?: horizontal|vertical|ghost} what a click with Convert Node makes and whether it leaves the handles, what the Knife does where it crosses a path, the Eraser's size and shape, and the PostScript hint that the Hint tool sets; what is not given stays",
    }],
    run,
};

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    app.tools.options = changed(app.tools.options, &command.params).map_err(|e| format!("{SET}: {e}"))?;
    Ok(())
}

/// `now` with the values of `params`. A name it does not know is an error.
fn changed(now: ToolOptions, params: &Value) -> Result<ToolOptions, String> {
    let given = match params {
        Value::Null => return Ok(now),
        Value::Object(given) => given,
        _ => return Err("the parameters must be an object".into()),
    };
    let mut all = serde_json::to_value(now).map_err(|e| e.to_string())?;
    let Some(fields) = all.as_object_mut() else { return Ok(now) };
    for (key, value) in given {
        let field = fields.get_mut(key).ok_or_else(|| format!("unknown option `{key}`"))?;
        *field = value.clone();
    }
    serde_json::from_value(all).map(ToolOptions::checked).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_tools::options::Cut;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_choice_changes_alone_and_nonsense_changes_nothing() {
        let now = changed(ToolOptions::default(), &json!({"cut": "nodes"})).unwrap();
        assert_eq!(now, ToolOptions { cut: Cut::Nodes, ..ToolOptions::default() });
        let now = changed(now, &json!({"eraser": 1e9, "eraserSquare": true})).unwrap();
        assert_eq!((now.cut, now.eraser, now.eraser_square), (Cut::Nodes, *ToolOptions::ERASER.end(), true));
        for bad in [json!({"cut": "all"}), json!({"size": 3}), json!([1])] {
            assert!(changed(now, &bad).is_err(), "{bad}");
        }
    }
}
