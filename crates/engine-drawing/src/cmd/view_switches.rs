//! The commands of Edit View's on/off switches (`view.show*`, `view.suggest*`, Lock Outline and the rest of
//! [`crate::view_state::SWITCH_COMMANDS`]) and `view.getDisplayOptions`, which reports them. They change the session's
//! view state alone: no document, no undo step, no modified mark, and they run while a drag is under way.

use glyphcraft_model::{LayerSide, MAX_COORDINATE, Shape};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::view_state::{BeamHeight, Indexes, switch_key};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "view.setShapeHidden",
            "Hide Shape",
            [],
            None,
            "{glyph: name, layer?: id (default the first master's layer), side?: \"foreground\" | \"background\", shapes?: [index] (default all of the layer), hidden?: bool (default true)} hides shapes from sight or shows them again. The font stays as it is: a hidden shape is saved and exported like the others → {hidden: [index] (the hidden shapes of the layer)}",
            has_doc,
            set_shape_hidden
        ),
        cmd!("view.showNodes", "Show Nodes", [], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(s, v, "view.showNodes")),
        cmd!(
            "view.showNodesInForeground",
            "In Foreground",
            ["View", "Nodes"],
            Some("Cmd+Shift+N"),
            "{on?: bool} (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showNodesInForeground")
        ),
        cmd!(
            "view.showNodesInBackground",
            "In Background",
            ["View", "Nodes"],
            None,
            "{on?: bool} (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showNodesInBackground")
        ),
        cmd!("view.showExtraNodes", "Extra Nodes", ["View", "Nodes"], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showExtraNodes"
        )),
        cmd!(
            "view.showPathDirection",
            "Path Direction",
            ["View", "Nodes"],
            None,
            "{on?: bool} draw an arrowhead in the middle of every segment of the edited layer's paths, in the direction of the path (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showPathDirection")
        ),
        cmd!("view.showMetrics", "Show Metrics", ["View"], Some("Cmd+Shift+M"), "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showMetrics"
        )),
        cmd!(
            "view.showMetricsNames",
            "Show Metrics Names",
            ["View", "Show More"],
            None,
            "{on?: bool} (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showMetricsNames")
        ),
        cmd!("view.showAlignmentZones", "Show Alignment Zones", ["View"], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showAlignmentZones"
        )),
        cmd!("view.showInfo", "Show Info", ["View"], Some("Cmd+Shift+I"), "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showInfo"
        )),
        cmd!(
            "view.showBackground",
            "Show Background",
            ["View"],
            Some("Cmd+Shift+B"),
            "{on?: bool} (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showBackground")
        ),
        cmd!("view.showGuides", "Show Guides", ["View"], Some("Cmd+Shift+L"), "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showGuides"
        )),
        cmd!(
            "view.showRulers",
            "Show Rulers",
            ["View"],
            None,
            "{on?: bool} the rulers at the top and the left of the canvas, which guides are dragged out of (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showRulers")
        ),
        cmd!(
            "view.showBoundingBox",
            "Show Bounding Box",
            ["View"],
            Some("Cmd+Alt+Shift+B"),
            "{on?: bool} (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showBoundingBox")
        ),
        cmd!("view.showAnnotations", "Show Annotations", ["View"], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showAnnotations"
        )),
        cmd!("view.showAnchors", "Show Anchors", ["View"], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.showAnchors"
        )),
        cmd!("view.fillPreview", "Fill Preview", ["View"], None, "{on?: bool} (omitted: toggle) → {on: bool}", always, |s, v| flip(
            s,
            v,
            "view.fillPreview"
        )),
        cmd!(
            "view.showImage",
            "Show Image",
            ["View"],
            None,
            "{on?: bool} draw the images placed on glyph layers; a layer side with no paths and no components shows its image regardless (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showImage")
        ),
        cmd!(
            "view.showOutlineAtLocation",
            "Show Outline at Location",
            ["View", "Show More"],
            None,
            "{on?: bool} draw the edited glyph as it interpolates at the location the previews show, behind the edited layer (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showOutlineAtLocation")
        ),
        cmd!(
            "view.showMasterCompatibility",
            "Show Master Compatibility",
            ["View"],
            Some("Cmd+Ctrl+Alt+N"),
            "{on?: bool} draw every master, intermediate and alternate layer of the edited glyph beside it: shapes tinted by their index, lines joining start nodes, component centers, anchors and selected points across the layers, segments green (compatible), yellow (turning more than 20°) or red (incompatible) (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showMasterCompatibility")
        ),
        cmd!(
            "edit.keepLayerSelectionInSync",
            "Keep Layer Selection in Sync",
            ["Edit"],
            None,
            "{on?: bool} while on, editing another master or intermediate layer of a compatible glyph, or another layer of the same alternate set, keeps the selected nodes, shapes and anchors, matched by index (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "edit.keepLayerSelectionInSync")
        ),
        cmd!(
            "edit.toggleMatchWhenEditing",
            "Match When Editing",
            ["Edit"],
            None,
            "{on?: bool} while on, the edits made in the window also go to every compatible layer of the glyph, in the same undo step (the `matchLayers` parameter of the commands that take it, else the same command on each layer); layers that differ are left alone and named in the status line (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "edit.toggleMatchWhenEditing")
        ),
        cmd!(
            "view.showGroupMembers",
            "Show Group Members",
            ["View", "Show More"],
            None,
            "{on?: bool} draw, behind the edited pair, the other members of the edited glyph's facing kerning group and of the preceding glyph's (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showGroupMembers")
        ),
        cmd!(
            "view.showHints",
            "Show Hints",
            ["View"],
            None,
            "{on?: bool} draw the edited layer's PostScript hints (bars, number badges, and the markers the Select tool drags); TrueType hints are not affected (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showHints")
        ),
        cmd!(
            "view.showMeasurementLine",
            "Show Measurement Line",
            ["View", "Measure"],
            None,
            "{on?: bool} show the measurement line in text mode (omitted: toggle): a line at an adjustable height with each glyph's sidebearings measured on it, and thin lines at the edges of every advance. It shows only while the Text tool is active, in horizontal text → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showMeasurementLine")
        ),
        cmd!(
            "view.showTunniLines",
            "Tunni Lines",
            ["View", "Show More"],
            None,
            "{on?: bool} draw, for every curve segment of the edited layer, a dashed line joining the ends of its two handles and a dot where the lines through its handles meet (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showTunniLines")
        ),
        cmd!(
            "view.showCurveTension",
            "Show Curve Tension",
            ["View", "Show More"],
            None,
            "{on?: bool} print beside each handle of every curve segment its tension: the handle's length as a percentage of the distance from its node to the point where the lines through both handles meet (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showCurveTension")
        ),
        cmd!(
            "view.showCurveLength",
            "Show Curve Length",
            ["View", "Show More"],
            None,
            "{on?: bool} print the arc length of every curve segment beside it, in font units (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showCurveLength")
        ),
        cmd!(
            "view.showCurvature",
            "Show Curvature",
            ["View", "Show More"],
            None,
            "{on?: bool} draw a comb on every curve segment of the edited layer: teeth across the curve, each as long as the curvature there, their tips joined, and a dot where the curvature jumps at a smooth node (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showCurvature")
        ),
        cmd!(
            "view.showMarkCloud",
            "Show All Marks",
            ["View", "Show More"],
            None,
            "{on?: bool} in the window with places: show every mark that attaches at a selected anchor, on each letter of the text that has it, instead of the outline of one mark (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showMarkCloud")
        ),
        cmd!(
            "view.showIndexes",
            "Show Indexes",
            ["View", "Nodes"],
            None,
            "{points?: bool, segments?: bool, contours?: bool, components?: bool, anchors?: bool} label nodes and segments with their index in their path, paths and components with their shape index, and anchors with their index in the layer. The kinds given are set and the others kept; with none given, all five turn off when any is on, else all turn on → {points, segments, contours, components, anchors: bool each}",
            always,
            show_indexes
        ),
        cmd!(
            "view.showDetailsAcrossGlyphs",
            "Details Across Glyphs",
            ["View", "Show More"],
            None,
            "{on?: bool} draw nodes, handles and the display aids that are on for every glyph on the edited glyph's line, not only for the edited glyph (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showDetailsAcrossGlyphs")
        ),
        cmd!(
            "view.lockOutline",
            "Lock Outline",
            ["View"],
            None,
            "{on?: bool} refuse pointer and key edits of paths, nodes and components on the canvas while guides, anchors and metrics stay editable, with a badge on the canvas; commands run by name still edit the outline (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.lockOutline")
        ),
        cmd!(
            "view.showMetricsBeam",
            "Metrics Beam",
            ["View", "Show More"],
            None,
            "{on?: bool, y?: number} show a horizontal line at height `y` (font units, kept per document; by default half the x-height) with the sidebearings measured where it meets the edited glyph's outline; giving `y` without `on` also shows it (omitted: toggle) → {on: bool, y: number | null (the height set for the active document; null: none, so half the x-height)}",
            always,
            show_beam
        ),
        cmd!(
            "view.suggestHandles",
            "Suggest Handles",
            ["View", "Suggest"],
            None,
            "{on?: bool} while one handle is dragged, snap it flat, upright, parallel to the segment's other handle or square to it (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.suggestHandles")
        ),
        cmd!(
            "view.suggestLines",
            "Suggest Lines",
            ["View", "Suggest"],
            None,
            "{on?: bool} while nodes are dragged, snap to the continuations of nearby straight segments and handles, perpendiculars of diagonal guides, and centerlines between facing edges (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.suggestLines")
        ),
        cmd!(
            "view.suggestDistance",
            "Suggest Distance",
            ["View", "Suggest"],
            None,
            "{on?: bool} while nodes are dragged, snap to outlines parallel to the other segments at the master's suggestDistance (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.suggestDistance")
        ),
        cmd!(
            "view.suggestStems",
            "Suggest Stems",
            ["View", "Suggest"],
            None,
            "{on?: bool} while a straight edge is dragged, snap it one of the master's declared stems away from a facing edge (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.suggestStems")
        ),
        cmd!(
            "view.showStemWidths",
            "Show Stem Widths",
            ["View", "Measure"],
            None,
            "{on?: bool} label each stem of the edited layer from 20 to 250 units wide with its width, colored by how it compares with the master's stem values: one of them, near one (with a dot beside the label), or neither (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showStemWidths")
        ),
        cmd!(
            "view.showCounterWidths",
            "Show Counter Widths",
            ["View", "Measure"],
            None,
            "{on?: bool} label the white space between neighboring stems of the edited layer with its width or height (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showCounterWidths")
        ),
        cmd!(
            "view.showCornerAngles",
            "Show Corner Angles",
            ["View", "Measure"],
            None,
            "{on?: bool} show the angle at each sharp node of the edited layer's paths once the view is zoomed in far enough for the labels (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showCornerAngles")
        ),
        cmd!(
            "view.showQuickMeasurement",
            "Quick Measurement",
            ["View", "Measure"],
            None,
            "{on?: bool} while on, hovering over the edited layer shows the distance from the nearest segment through the pointer to the segment opposite; Shift measures horizontally or vertically (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "view.showQuickMeasurement")
        ),
        cmd!(
            "audit.toggleLiveAudit",
            "Live Audit",
            ["View", "Audit"],
            None,
            "{on?: bool} re-run the outlines profile on the edited layer after each change to the document while it is on (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "audit.toggleLiveAudit")
        ),
        cmd!(
            "audit.toggleMarkers",
            "Show Audit Markers",
            ["View", "Audit"],
            None,
            "{on?: bool} mark the nodes, segments and paths of the current audit results of the edited layer on the canvas (omitted: toggle) → {on: bool}",
            always,
            |s, v| flip(s, v, "audit.toggleMarkers")
        ),
        cmd!(
            query "view.getDisplayOptions",
            "Get Display Options",
            [],
            None,
            "{} every on/off switch of the edit view by its key (`nodes`, `metrics`, `fillPreview`, …; `indexes` is {points, segments, contours, components, anchors}), metricsBeamY: number | null (the height the active document's metrics beam was set to; null: half the x-height of the master shown), and guideOpacity: {metricLines, zones, localGuides, globalGuides, hintBands} (0 to 100 each)",
            always,
            display_options
        ),
    ]
}

/// The switch command `id`: `on` as given, else the other state.
fn flip(s: &mut Session, v: &Value, id: &'static str) -> Result<Value> {
    let p = Params::new(id, v)?;
    let unknown = || EngineError::Internal(format!("`{id}` flips no switch"));
    let key = switch_key(id).ok_or_else(unknown)?;
    let was = s.view_switches().get(key).ok_or_else(unknown)?;
    let on = p.bool_or("on", !was)?;
    s.set_view_switch(key, on);
    Ok(json!({ "on": on }))
}

fn set_shape_hidden(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.setShapeHidden", v)?;
    let hidden = p.bool_or("hidden", true)?;
    let (_, layer) = crate::cmd::metrics_keys::glyph_layer(&p, s.font()?)?;
    let side = match p.opt_str("side")? {
        None | Some("foreground") => LayerSide::Foreground,
        Some("background") => LayerSide::Background,
        Some(other) => return Err(p.bad(format!("`side` is \"foreground\" or \"background\", not \"{other}\""))),
    };
    let ids: Vec<_> = layer.parts(side).shapes.iter().map(Shape::id).collect();
    let chosen: Vec<_> = match p.get("shapes") {
        None => ids.clone(),
        Some(list) => {
            let list = list.as_array().ok_or_else(|| p.bad("`shapes` is a list of shape indexes"))?;
            list.iter()
                .map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok()).and_then(|i| ids.get(i).copied()))
                .collect::<Option<_>>()
                .ok_or_else(|| p.bad("`shapes` holds an index that the layer has no shape for"))?
        }
    };
    for id in chosen.into_iter().filter(|id| !id.is_none()) {
        if hidden {
            s.hidden_shapes.insert(id);
        } else {
            s.hidden_shapes.remove(&id);
        }
    }
    let now: Vec<usize> = ids.iter().enumerate().filter(|(_, id)| s.hidden_shapes.contains(id)).map(|(i, _)| i).collect();
    Ok(json!({ "hidden": now }))
}

fn show_indexes(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.showIndexes", v)?;
    let shown = s.view_switches().indexes;
    let next = if ["points", "segments", "contours", "components", "anchors"].iter().any(|key| p.get(key).is_some()) {
        Indexes {
            points: p.bool_or("points", shown.points)?,
            segments: p.bool_or("segments", shown.segments)?,
            contours: p.bool_or("contours", shown.contours)?,
            components: p.bool_or("components", shown.components)?,
            anchors: p.bool_or("anchors", shown.anchors)?,
        }
    } else {
        Indexes::all(!shown.any())
    };
    s.view_switches.indexes = next;
    Ok(next.to_json())
}

fn show_beam(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.showMetricsBeam", v)?;
    let y = p.opt_f64("y")?;
    if y.is_some_and(|y| !y.is_finite() || y.abs() > MAX_COORDINATE) {
        return Err(p.bad(format!("`y` must lie within ±{MAX_COORDINATE}")));
    }
    let on = p.bool_or("on", y.is_some() || !s.view_switches().metrics_beam)?;
    if let Some(y) = y {
        s.doc_mut()?.set_ext(BeamHeight(y));
    }
    s.set_view_switch("metricsBeam", on);
    Ok(json!({ "on": on, "y": s.own_beam_height() }))
}

fn display_options(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("view.getDisplayOptions", v)?;
    let mut out = s.view_switches().to_json();
    out.insert("metricsBeamY".into(), json!(s.own_beam_height()));
    let tools = s.tool_state();
    out.insert("instructor".into(), tools.instructor.to_json(s.active().map(|d| d.id)));
    out.insert("hoiAxis".into(), json!(tools.hoi_axis));
    out.insert("infoBox".into(), tools.palette.info_box_json());
    out.insert("fitCurveRange".into(), json!(super::fit_curve::session_range(s)));
    out.insert("guideOpacity".into(), Value::Object(s.settings().guide_opacities()));
    Ok(Value::Object(out))
}
