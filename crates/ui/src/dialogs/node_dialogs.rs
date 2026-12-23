//! Dialogs of Path menu items that act on one thing of the edited glyph and need a number or a name for it. What they act
//! on comes from the selection (`app::item_targets`), and every change previews on the canvas.
//!
//! | Dialog | Menu item | Asks for |
//! |---|---|---|
//! | `dialog.slideNode` | Nodes › Slide Node Along Curve | the distance |
//! | `dialog.insertNodeAt` | Insert Node at Coordinate… | an x or y coordinate; opens on the middle of the segment |
//! | `dialog.nameContour` | Name Contour… | the name; opens on the present one |
//! | `dialog.guideThickness` | Guides › Set Guide Thickness | the thickness; opens on the present one |
//! | `dialog.guideMarkers` | Guides › Add Guide Markers | markers where the outlines cross, one at a distance, or none |

use glyphcraft_engine::Session;
use glyphcraft_engine::model::fc_keys::CONTOUR_NAME;
use glyphcraft_engine::model::guide_data::{self, MAX_GUIDE_THICKNESS};
use glyphcraft_engine::model::{Family, Font, LayerSide, MAX_COORDINATE, MAX_NAME_LEN};
use glyphcraft_tools::{GuideRef, Scene, guide_drag, segment};
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.slideNode", "Slide Node Along Curve", "path.slideNode", Fields::Fixed(slide_fields))
        .message("Moves the selected node along its outline; the curve keeps its shape."),
    DialogSpec::new("dialog.insertNodeAt", "Insert Node at Coordinate", "path.insertNodeAt", Fields::TargetedShaped(insert_fields, insert_params))
        .message("Adds a node wherever the selected segment crosses the coordinate."),
    DialogSpec::new("dialog.nameContour", "Name Contour", "path.nameContour", Fields::Targeted(name_fields)),
    DialogSpec::new("dialog.guideThickness", "Set Guide Thickness", "guide.setThickness", Fields::Targeted(thickness_fields)),
    DialogSpec::new("dialog.guideMarkers", "Add Guide Markers", "guide.addMarkers", Fields::TargetedShaped(marker_fields, marker_params)),
];

/// How far the slide field goes either way, in font units.
const MAX_SLIDE: f64 = 10_000.0;
const DEFAULT_SLIDE: f64 = 10.0;
/// The thickness offered for a guide that has none.
const DEFAULT_THICKNESS: f64 = 20.0;

/// The layer the targets name, as the canvas tools see it.
fn scene<'f>(font: &'f Font, targets: &Map<String, Value>) -> Option<Scene<'f>> {
    let text = |key: &str| targets.get(key).and_then(Value::as_str);
    let side = text("side").and_then(LayerSide::parse).unwrap_or(LayerSide::Foreground);
    Scene::from_font_side(font, None, text("glyph")?, text("layer"), side)
}

fn index(value: Option<&Value>) -> Option<usize> {
    value.and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok())
}

fn slide_fields(_: &Session) -> Vec<Field> {
    vec![Field::number(
        "distance",
        "Distance",
        -MAX_SLIDE,
        MAX_SLIDE,
        DEFAULT_SLIDE,
        "Font units along the outline: above 0 toward the next node, below 0 toward the previous one",
    )]
}

fn insert_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let (axis, at) = scene(font, targets).and_then(|scene| segment_middle(&scene, targets)).unwrap_or(("x", 0.0));
    Ok(vec![
        Field::choice(
            "axis",
            "Coordinate",
            &[("x", "X"), ("y", "Y")],
            axis,
            "X: where the segment crosses a vertical line; Y: where it crosses a horizontal line",
        ),
        Field::number("at", "Position", -MAX_COORDINATE, MAX_COORDINATE, at, "The coordinate in font units"),
    ])
}

/// The direction in which the ends of the target segment lie further apart, and the coordinate halfway between them,
/// which the segment always crosses.
fn segment_middle(scene: &Scene, targets: &Map<String, Value>) -> Option<(&'static str, f64)> {
    let pair = targets.get("segments")?.as_array()?.first()?.as_array()?;
    let (shape, end) = (index(pair.first())?, index(pair.get(1))?);
    let seg = segment::segments(shape, scene.path(shape)?).into_iter().find(|seg| seg.end == end)?;
    let (a, b) = (scene.node(shape, seg.start)?, scene.node(shape, seg.end)?);
    let (axis, low, high) = if (a.x - b.x).abs() >= (a.y - b.y).abs() { ("x", a.x, b.x) } else { ("y", a.y, b.y) };
    let middle = (low + high) / 2.0;
    // A whole number, unless the segment is too short to hold one.
    let whole = middle.round();
    let inside = whole > low.min(high) && whole < low.max(high);
    Some((axis, if inside { whole } else { middle }))
}

fn insert_params(values: &Map<String, Value>) -> Map<String, Value> {
    let axis = if values.get("axis").and_then(Value::as_str) == Some("y") { "y" } else { "x" };
    let mut m = Map::new();
    m.insert(axis.into(), values.get("at").cloned().unwrap_or(json!(0.0)));
    m
}

fn name_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let name = scene(font, targets)
        .and_then(|scene| {
            let path = scene.path(index(targets.get("path"))?)?;
            path.extra.get(Family::Native, CONTOUR_NAME).and_then(|v| v.as_str()).map(str::to_string)
        })
        .unwrap_or_default();
    Ok(vec![Field {
        default: json!(name),
        ..Field::text("name", "Name", MAX_NAME_LEN, "Kept with the contour when contours are reordered; empty for none")
    }])
}

fn thickness_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let now = scene(font, targets)
        .and_then(|scene| {
            let at: GuideRef = serde_json::from_value(targets.get("guide")?.clone()).ok()?;
            guide_drag::guide(&scene, at).and_then(guide_data::thickness)
        })
        .unwrap_or(DEFAULT_THICKNESS);
    Ok(vec![Field::number(
        "thickness",
        "Thickness",
        -MAX_GUIDE_THICKNESS,
        MAX_GUIDE_THICKNESS,
        now,
        "Font units between the guide and its second edge: above 0 on the left of its direction, below 0 on the right, 0 for no second edge",
    )])
}

fn marker_fields(_: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    Ok(vec![
        Field::choice(
            "place",
            "Markers",
            &[("crossings", "Where It Crosses the Outlines"), ("distance", "At a Distance"), ("clear", "Remove All Markers")],
            "crossings",
            "Markers the guide has already stay, unless all are removed",
        ),
        Field::number(
            "distance",
            "Distance",
            -MAX_COORDINATE,
            MAX_COORDINATE,
            0.0,
            "For At a Distance: font units from the guide's knob, in the guide's direction",
        ),
    ])
}

fn marker_params(values: &Map<String, Value>) -> Map<String, Value> {
    let (key, value) = match values.get("place").and_then(Value::as_str) {
        Some("distance") => ("positions", json!([values.get("distance").and_then(Value::as_f64).unwrap_or(0.0)])),
        Some("clear") => ("clear", json!(true)),
        _ => ("auto", json!(true)),
    };
    let mut m = Map::new();
    m.insert(key.into(), value);
    m
}
