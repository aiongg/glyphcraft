//! The selection and path focus commands of a headless session ([`IDS`]): the window's commands of the same ids, with
//! the same parameters, checks and messages (`docs/spec/03a` §§ 6, 16). The selection and the focus live beside the
//! engine (decision 0004), so [`ToolSession`](crate::ToolSession) answers these itself.

use glyphcraft_engine::shortcuts::{Chord, Custom};
use glyphcraft_geom::Point;
use glyphcraft_tools::geometry::rect_corners;
use glyphcraft_tools::selection::{in_region, invert, select_all, step};
use glyphcraft_tools::{MAX_LASSO_POINTS, Scene, SelectMode, Selection};
use serde_json::{Map, Value, json};

/// The ids `edit.command` runs.
pub const IDS: &[&str] = &[
    "edit.selectAll",
    "edit.deselectAll",
    "edit.invertSelection",
    "selection.selectNext",
    "selection.selectPrevious",
    "selection.set",
    "selection.selectInRegion",
    "edit.recallSelection",
    "annotation.selectAll",
    "path.focusOnSelectedPath",
    "path.clearFocusOnPaths",
];

/// The built-in shortcuts among the edit view's menu keys. The Annotation tool's `Cmd+A` is its own key.
const SHORTCUTS: &[(&str, &str)] = &[
    ("edit.selectAll", "Cmd+A"),
    ("edit.deselectAll", "Cmd+Alt+A"),
    ("edit.invertSelection", "Cmd+Alt+Shift+I"),
    ("selection.selectNext", "Tab"),
    ("selection.selectPrevious", "Shift+Tab"),
];

/// The command whose shortcut (the user's own, else the built-in one) is `chord`, and whether it is the user's own.
pub(crate) fn shortcut(chord: &Chord, custom: &Custom) -> Option<(&'static str, bool)> {
    let pressed = chord.pressed();
    let mut found = None;
    for &id in IDS {
        let builtin = SHORTCUTS.iter().find(|(command, _)| *command == id).map(|&(_, chord)| chord);
        let Some(text) = custom.shortcut(id, builtin) else { continue };
        if Chord::parse(&text).ok().map(|c| c.pressed()) != Some(pressed) {
            continue;
        }
        if custom.get(id).is_some() {
            return Some((id, true));
        }
        found.get_or_insert((id, false));
    }
    found
}

/// What a command does to the session's state.
pub(crate) enum Change {
    Select(Selection),
    /// The focused paths.
    Focus(Vec<usize>),
}

/// What command `id` of [`IDS`] does in `scene` with `current` selected. `path.clearFocusOnPaths`, which needs no
/// scene, and `edit.recallSelection`, which asks the engine ([`recall_query`], [`recalled`]), are not answered here.
pub(crate) fn change(id: &str, params: &Value, scene: &Scene, current: &Selection) -> Result<Change, String> {
    check_target(params, scene)?;
    let applied = |items: Selection| -> Result<Change, String> {
        let mut s = current.clone();
        s.apply(mode(params)?, items.items());
        Ok(Change::Select(s))
    };
    match id {
        "edit.selectAll" => Ok(Change::Select(select_all(scene, current))),
        "edit.deselectAll" => Ok(Change::Select(Selection::new())),
        "edit.invertSelection" => Ok(Change::Select(invert(scene, current))),
        "selection.selectNext" | "selection.selectPrevious" => step(scene, current, id == "selection.selectNext")
            .map(Change::Select)
            .ok_or_else(|| "select exactly one point, component, anchor or guide first".to_string()),
        "selection.set" => {
            let given = Selection::from_value(params)?;
            let mut valid = given.clone();
            valid.retain_valid(scene);
            if valid != given {
                let missing: Vec<String> = given.items().into_iter().filter(|i| !valid.contains(i)).take(10).map(|i| format!("{i:?}")).collect();
                return Err(format!("these addresses are not in the edited layer: {}", missing.join(", ")));
            }
            let mut free = given.clone();
            free.retain_free(scene);
            if free != given {
                let locked: Vec<String> = given.items().into_iter().filter(|i| !free.contains(i)).take(10).map(|i| format!("{i:?}")).collect();
                return Err(format!("locked objects cannot be selected; unlock them first: {}", locked.join(", ")));
            }
            let mut shown = given.clone();
            shown.retain_shown(scene);
            if shown != given {
                let hidden: Vec<String> = given.items().into_iter().filter(|i| !shown.contains(i)).take(10).map(|i| format!("{i:?}")).collect();
                return Err(format!("objects hidden on the canvas cannot be selected; show them first: {}", hidden.join(", ")));
            }
            applied(given)
        }
        "selection.selectInRegion" => {
            let polygon = region(params)?;
            applied(in_region(scene, &polygon, flag(params, "nodesOnly")?, flag(params, "components")?))
        }
        "annotation.selectAll" => {
            let mut s = Selection::new();
            s.annotations.extend(0..scene.shown_annotations().len());
            Ok(Change::Select(s))
        }
        "path.focusOnSelectedPath" => {
            let mut shapes: Vec<usize> = match params.get("shapes").filter(|v| !v.is_null()) {
                Some(list) => {
                    let bad = || "`shapes` must be a list of shape indices".to_string();
                    let list = list.as_array().ok_or_else(bad)?;
                    let mut out = Vec::new();
                    for v in list {
                        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(bad)?;
                        if scene.path(i).is_none() {
                            return Err(format!("shape {i} is not a path of the edited layer"));
                        }
                        out.push(i);
                    }
                    out
                }
                None => current.points.iter().map(|&(s, _)| s).filter(|&s| scene.path(s).is_some()).collect(),
            };
            shapes.sort_unstable();
            shapes.dedup();
            if shapes.is_empty() {
                return Err("select a point of the paths to focus on first".into());
            }
            Ok(Change::Focus(shapes))
        }
        other => Err(format!("no selection command `{other}`")),
    }
}

/// The `edit.getStoredSelections` params that `edit.recallSelection` with `params` asks for.
pub(crate) fn recall_query(params: &Value, scene: &Scene) -> Result<Value, String> {
    let name = string(params, "name")?.ok_or("`name` is required")?;
    check_target(params, scene)?;
    Ok(json!({"glyph": scene.glyph, "layer": scene.layer_id, "side": scene.side.as_str(), "name": name}))
}

/// The selection of that query's reply `found`.
pub(crate) fn recalled(params: &Value, found: &Value) -> Result<Selection, String> {
    let name = string(params, "name")?.ok_or("`name` is required")?;
    let entry =
        found.get("selections").and_then(Value::as_array).and_then(|list| list.first()).ok_or_else(|| format!("no stored selection `{name}`"))?;
    let mut lists = Map::new();
    for key in ["points", "shapes", "anchors"] {
        if let Some(v) = entry.get(key).filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
            lists.insert(key.into(), v.clone());
        }
    }
    if lists.is_empty() {
        return Err(format!("nothing of `{name}` resolves on the edited layer"));
    }
    Selection::from_value(&Value::Object(lists))
}

fn string<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_str().map(Some).ok_or_else(|| format!("`{key}` must be a string")),
    }
}

fn flag(params: &Value, key: &str) -> Result<bool, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| format!("`{key}` must be true or false")),
    }
}

/// `glyph` and `layer`, when given, must name what is edited.
fn check_target(params: &Value, scene: &Scene) -> Result<(), String> {
    if let Some(glyph) = string(params, "glyph")?
        && glyph != scene.glyph
    {
        return Err(format!("`{glyph}` is not the glyph being edited (`{}`); open it first", scene.glyph));
    }
    if let Some(layer) = string(params, "layer")?
        && layer != scene.layer_id
    {
        return Err(format!("layer `{layer}` is not the layer being edited (`{}`)", scene.layer_id));
    }
    Ok(())
}

fn mode(params: &Value) -> Result<SelectMode, String> {
    match params.get("mode") {
        None | Some(Value::Null) => Ok(SelectMode::Replace),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| "`mode` must be \"replace\", \"add\", \"remove\" or \"toggle\"".to_string()),
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// The marquee rectangle or lasso polygon of `selection.selectInRegion`, in font units.
fn region(params: &Value) -> Result<Vec<Point>, String> {
    let rect = params.get("rect").filter(|v| !v.is_null());
    let polygon = params.get("polygon").filter(|v| !v.is_null());
    match (rect, polygon) {
        (Some(rect), None) => {
            let bad = || "`rect` must be [x, y, width, height]".to_string();
            let [x, y, w, h] = match rect.as_array().map(Vec::as_slice) {
                Some([x, y, w, h]) => [number(x), number(y), number(w), number(h)],
                _ => return Err(bad()),
            };
            let (Some(x), Some(y), Some(w), Some(h)) = (x, y, w, h) else { return Err(bad()) };
            let angle = match params.get("angle") {
                None | Some(Value::Null) => 0.0,
                Some(v) => number(v).ok_or("`angle` must be a number")?,
            };
            Ok(rect_corners(Point::new(x, y), angle.to_radians(), w, h).to_vec())
        }
        (None, Some(list)) => {
            let bad = || "`polygon` must be a list of [x, y] points".to_string();
            let list = list.as_array().ok_or_else(bad)?;
            if list.len() > MAX_LASSO_POINTS {
                return Err(format!("`polygon` holds at most {MAX_LASSO_POINTS} points"));
            }
            let points = list
                .iter()
                .map(|p| match p.as_array().map(Vec::as_slice) {
                    Some([x, y]) => match (number(x), number(y)) {
                        (Some(x), Some(y)) => Ok(Point::new(x, y)),
                        _ => Err(bad()),
                    },
                    _ => Err(bad()),
                })
                .collect::<Result<Vec<_>, _>>()?;
            if points.len() < 3 {
                return Err("`polygon` needs 3 or more points".into());
            }
            Ok(points)
        }
        (Some(_), Some(_)) => Err("give `rect` or `polygon`, not both".into()),
        (None, None) => Err("`rect` ([x, y, width, height]) or `polygon` ([[x, y]…]) is required".into()),
    }
}
