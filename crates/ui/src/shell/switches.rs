//! The window's copy of the session's view switches (`glyphcraft_engine::view_state`): what the canvas, the overlays and
//! the edit view's text read each frame. The engine's `view.show*` and `view.suggest*` commands change the switches;
//! [`mirror`] brings the copy up to date.

use glyphcraft_engine::view_state;

use crate::app::GlyphCraftApp;
use crate::canvas::Display;
use crate::canvas::overlays::{Indexes, Switches};

/// Takes the session's switches and the active document's beam height. Hiding the hints deselects them.
pub fn mirror(app: &mut GlyphCraftApp) {
    let now = *app.session.view_switches();
    let display = Display {
        nodes: now.nodes,
        nodes_in_background: now.nodes_in_background,
        extra_nodes: now.extra_nodes,
        path_direction: now.path_direction,
        metrics: now.metrics,
        metrics_names: now.metrics_names,
        alignment_zones: now.alignment_zones,
        background: now.background,
        anchors: now.anchors,
        bounding_box: now.bounding_box,
        guides: now.guides,
        rulers: now.rulers,
        annotations: now.annotations,
        fill_preview: now.fill_preview,
        info: now.info,
        hints: now.hints,
        master_compatibility: now.master_compatibility,
        outline_at_location: now.outline_at_location,
        image: now.image,
        keep_layer_selection_in_sync: now.keep_layer_selection_in_sync,
        match_when_editing: now.match_when_editing,
        color: true,
        coordinates: true,
        unlike: None,
    };
    if app.view.display != display {
        if app.view.display.hints && !display.hints {
            app.edit_selected(|selected| {
                selected.selection.hints.clear();
            });
        }
        app.view.display = display;
        app.view_changed();
    }
    let overlays = Switches {
        tunni_lines: now.tunni_lines,
        curve_tension: now.curve_tension,
        indexes: Indexes {
            points: now.indexes.points,
            segments: now.indexes.segments,
            contours: now.indexes.contours,
            components: now.indexes.components,
            anchors: now.indexes.anchors,
        },
        curve_length: now.curve_length,
        curvature: now.curvature,
        details_across_glyphs: now.details_across_glyphs,
        lock_outline: now.lock_outline,
        beam: now.metrics_beam,
        beam_height: app.session.own_beam_height(),
        suggest: glyphcraft_tools::suggestions::Switches {
            handles: now.suggest_handles,
            lines: now.suggest_lines,
            distance: now.suggest_distance,
            stems: now.suggest_stems,
        },
        stem_widths: now.stem_widths,
        counter_widths: now.counter_widths,
        corner_angles: now.corner_angles,
        quick_measurement: now.quick_measurement,
        live_audit: now.live_audit,
        audit_markers: now.audit_markers,
    };
    if app.overlays.switches != overlays {
        app.overlays.switches = overlays;
        app.view_changed();
    }
    let text = &mut app.view.text;
    if (text.group_members, text.measurement) != (now.group_members, now.measurement_line) {
        (text.group_members, text.measurement) = (now.group_members, now.measurement_line);
        text.touch();
        app.view_changed();
    }
}

/// Whether the engine runs the shell command `id`: one of its switch commands, or the query that reports them.
pub fn is_engines(id: &str) -> bool {
    view_state::switch_key(id).is_some() || id == "view.getDisplayOptions"
}
