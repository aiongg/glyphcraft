//! `ui.inspect`: the UI state an agent checks after acting.
//!
//! The skeleton reports the tool, the shown glyph, the panels, the canvas view, the status line and the input
//! still waiting. A package whose state agents need adds a function to [`INSPECT`] that sets its own keys.

use glyphcraft_engine::components::placed::At;
use serde_json::{Map, Value, json};

use super::Method;
use crate::app::GlyphCraftApp;
use crate::canvas::camera::Placed;
use crate::shell::dock::PanelId;

pub const METHODS: &[(&str, Method)] = &[("ui.inspect", inspect)];

/// Adds a package's keys to the `ui.inspect` reply.
pub type Inspect = fn(&GlyphCraftApp, &mut Map<String, Value>);

/// Every package's `ui.inspect` keys, one line per package.
pub const INSPECT: &[Inspect] = &[
    crate::places::frame::inspect,
    crate::shell::kerning_window::inspect,
    crate::canvas::text::inspect,
    crate::canvas::hoi::inspect,
    crate::shell::space_center::inspect,
    crate::app::close::inspect,
    crate::app::file_questions::inspect,
    crate::app::open_report::inspect,
    crate::app::export_results::inspect,
    crate::shell::start::inspect,
    crate::app::recovery::inspect,
    crate::shell::settings::inspect,
    crate::shell::table_viewer::inspect,
    crate::shell::compare_fonts::inspect,
    crate::shell::compare_family::inspect,
    crate::shell::compare_in_list::inspect,
    crate::shell::text_preview::inspect,
    crate::dialogs::actions::inspect,
    crate::shell::font_audit::inspect,
    crate::shell::kerning_tools::inspect,
    crate::shell::shape_order::inspect,
    crate::shell::bitmap_editor::inspect,
    crate::shell::tabs::inspect,
    crate::dialogs::axis_mappings::inspect,
    crate::dialogs::cross_axis::inspect,
    crate::dialogs::print::inspect,
    crate::shell::getters::inspect,
    super::window_input::inspect,
];

/// `{}` → `{tool, glyph, panels, canvas: {zoom, center, rect}, placed, status, closing, unsaved, pendingInput}`, plus
/// the keys of [`INSPECT`].
fn inspect(app: &mut GlyphCraftApp, _: &Value) -> Result<Value, String> {
    let status = super::status(app);
    let canvas = &app.view.canvas;
    let rect = canvas.rect;
    let rect = if rect.is_finite() { json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y]) } else { Value::Null };
    let panels: Vec<&str> = PanelId::ALL.iter().filter(|p| shown(app, **p)).map(|p| p.id()).collect();
    let pending = app.control.window.as_ref().is_some_and(|w| !w.injected_idle());
    let mut state = Map::new();
    state.insert("tool".into(), json!(app.view.tool));
    state.insert("glyph".into(), json!(app.models.glyph_metrics.glyph));
    state.insert("panels".into(), json!(panels));
    state.insert("canvas".into(), json!({"zoom": canvas.zoom, "center": [canvas.center.x, canvas.center.y], "rect": rect}));
    state.insert("placed".into(), app.view.stands().map_or(Value::Null, place_of));
    state.insert("status".into(), json!(status));
    state.insert("closing".into(), json!(format!("{:?}", app.closing)));
    state.insert("unsaved".into(), json!(app.has_unsaved_changes()));
    state.insert("pendingInput".into(), json!(pending));
    for add in INSPECT {
        add(app, &mut state);
    }
    Ok(Value::Object(state))
}

/// Where the edited glyph stands in the letter of the line: the copies on the way to it, each by its index among the shapes or
/// the hints of the glyph before.
fn place_of(placed: &Placed) -> Value {
    let path = placed.path.iter().map(|at| match at {
        At::Shape(shape) => json!({ "shape": shape }),
        At::Hint(hint) => json!({ "hint": hint }),
    });
    json!({ "in": placed.root, "path": path.collect::<Vec<_>>(), "glyph": placed.glyph, "by": placed.by.as_coeffs() })
}

/// Whether `panel` shows in the dock.
pub(super) fn shown(app: &GlyphCraftApp, panel: PanelId) -> bool {
    app.view.workspace.layout().panel_state(&panel) != craft::behavior::dock::PanelState::Hidden
}
