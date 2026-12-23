//! Set Auto Layer Recipe (`dialog.autoLayerRecipe`): makes the layers of the chosen glyphs automatic, built from
//! components and rebuilt when those change, or ordinary again.
//!
//! For one glyph the dialog shows the recipe: the one a layer has, else the components the glyph's name decomposes
//! into. Several glyphs each take their own, so there the dialog only turns the layers automatic or ordinary.

use glyphcraft_engine::Session;
use glyphcraft_engine::components::auto_layer::layer_recipe;
use glyphcraft_engine::components::compose::components_for;
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

/// Most characters the recipe field takes.
const MAX_RECIPE_CHARS: usize = 4096;
/// Lines the recipe field shows.
const RECIPE_LINES: usize = 3;

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new("dialog.autoLayerRecipe", "Set Auto Layer Recipe", "glyph.setAutoLayerRecipe", Fields::TargetedShaped(fields, params))
        .run_on_ok()
        .message("An automatic layer holds the components of its recipe and is rebuilt when they change. What it holds now is replaced.")];

fn fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let listed = targets.get("glyphs").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>());
    let glyphs = listed.or_else(|| targets.get("glyph").and_then(Value::as_str).map(|g| vec![g])).unwrap_or_default();
    if glyphs.is_empty() {
        return Err("Set Auto Layer Recipe: select a glyph first".into());
    }
    let mut out = vec![Field::bool("auto", "Automatic layers", true, "Off makes the layers ordinary again; they keep what they hold")];
    if let [only] = glyphs.as_slice() {
        let data = session.glyph_data().ok();
        let font = session.font().map_err(|e| e.to_string())?;
        let stored = font.glyph(only).and_then(|g| g.layers.iter().find_map(layer_recipe)).map(str::to_string);
        let named = || components_for(font, data.as_deref()?, only).ok().flatten().map(|parts| parts.join("+"));
        let recipe = stored.or_else(named).unwrap_or_default();
        out.push(Field {
            default: json!(recipe),
            ..Field::text_area(
                "recipe",
                "Recipe",
                MAX_RECIPE_CHARS,
                RECIPE_LINES,
                "The glyphs to build it from, joined by +, such as a+acutecomb; empty takes them from the glyph's name",
            )
        });
    }
    Ok(out)
}

/// The recipe goes only with automatic layers, and an empty one is left to the glyph's name.
fn params(values: &Map<String, Value>) -> Map<String, Value> {
    let auto = values.get("auto").and_then(Value::as_bool).unwrap_or(true);
    let mut out = Map::from_iter([("auto".to_string(), json!(auto))]);
    if let Some(recipe) = values.get("recipe").and_then(Value::as_str).filter(|text| auto && !text.trim().is_empty()) {
        out.insert("recipe".into(), json!(recipe));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use glyphcraft_engine::components::auto_layer::layer_recipe;
    use serde_json::{Value, json};

    use crate::app::{APP, GlyphCraftApp};
    use crate::{control, dialogs};

    fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
        control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// The typed recipe makes the glyph's layer automatic; opened again, the dialog shows it and turns it off.
    #[test]
    fn the_recipe_is_set_shown_again_and_taken_away() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let recipe = |app: &GlyphCraftApp| {
            let glyph = app.session.font().unwrap().glyph("C").unwrap().clone();
            glyph.layers.iter().find_map(layer_recipe).map(str::to_string)
        };
        let open = json!({"command": "glyph.setAutoLayerRecipe", "params": {"glyphs": ["C"]}});
        assert_eq!(dialogs::form::open_command(&mut app, &open).unwrap()["dialog"], "dialog.autoLayerRecipe");
        call(&mut app, "ui.dialog.set", json!({"field": "recipe", "value": "A+B"}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        assert_eq!(recipe(&app).as_deref(), Some("A+B"));

        dialogs::form::open_command(&mut app, &open).unwrap();
        let shown = call(&mut app, "ui.dialog.inspect", json!({}));
        assert!(shown.to_string().contains("A+B"), "{shown}");
        call(&mut app, "ui.dialog.set", json!({"field": "auto", "value": false}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        assert_eq!(recipe(&app), None);
    }
}
