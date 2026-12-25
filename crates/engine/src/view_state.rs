//! Edit View's on/off switches: what the View menu's `view.show*` and `view.suggest*` commands flip, with Lock Outline,
//! Fill Preview, Keep Layer Selection in Sync, Match When Editing and the two audit switches. One set per session, so
//! every host of a session (a window, the control channel, MCP) sees the same state.
//!
//! The commands are `cmd/view_switches.rs`; a host may also call [`Session::set_view_switch`]. A change goes into the
//! event log as a `session` entry with `area: "view"`. A command that fails puts the switches back, and undo does not
//! touch them. The metrics beam's height belongs to its document ([`BeamHeight`]).
//!
//! The same holds for the state some tools read ([`ToolState`]): the TrueType Instructor's direction, pixel size, point
//! numbers, previews, rendering intent and selected instructions, and the Higher-Order Interpolation axis. Its commands
//! are `cmd/hint_view.rs`; a change is reported under `instructor` or `hoiAxis` in a `view` event. [`ToolState`] also
//! holds the settings of the Info box, Transformations and Fit Curve sections ([`PaletteSettings`], set by
//! `cmd/palette_settings.rs` and `fitCurve.setRange`), reported under `infoBox` and `transformations`.

use std::collections::BTreeSet;

use glyphcraft_hinting::Direction;
use glyphcraft_model::{Font, ShapeId, metric};
use serde_json::{Map, Value, json};

use crate::{DocState, Session};

/// The labels `view.showIndexes` shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indexes {
    pub points: bool,
    pub segments: bool,
    pub contours: bool,
    pub components: bool,
    pub anchors: bool,
}

impl Indexes {
    pub fn any(self) -> bool {
        self.points || self.segments || self.contours || self.components || self.anchors
    }

    pub fn all(on: bool) -> Indexes {
        Indexes { points: on, segments: on, contours: on, components: on, anchors: on }
    }

    pub fn to_json(self) -> Value {
        json!({
            "points": self.points,
            "segments": self.segments,
            "contours": self.contours,
            "components": self.components,
            "anchors": self.anchors,
        })
    }
}

/// The switches of a session. The default is the state in a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewSwitches {
    pub nodes: bool,
    pub nodes_in_background: bool,
    pub extra_nodes: bool,
    /// An arrowhead in the middle of every segment, in the direction of its path.
    pub path_direction: bool,
    pub metrics: bool,
    pub metrics_names: bool,
    /// The bands of the alignment zones in Edit (`view.showAlignmentZones`).
    pub alignment_zones: bool,
    pub info: bool,
    pub background: bool,
    pub guides: bool,
    /// The rulers at the top and the left of the canvas.
    pub rulers: bool,
    pub bounding_box: bool,
    pub annotations: bool,
    pub anchors: bool,
    pub fill_preview: bool,
    /// Placed images show. A side with no paths and no components shows its image regardless.
    pub image: bool,
    /// The edited glyph interpolated at the location the previews show, behind the edited layer.
    pub outline_at_location: bool,
    pub master_compatibility: bool,
    pub keep_layer_selection_in_sync: bool,
    pub match_when_editing: bool,
    pub group_members: bool,
    /// PostScript hints.
    pub hints: bool,
    pub measurement_line: bool,
    pub tunni_lines: bool,
    pub curve_tension: bool,
    pub curve_length: bool,
    /// The curvature comb on every curve.
    pub curvature: bool,
    /// All marks that attach at a selected anchor, instead of one.
    pub mark_cloud: bool,
    pub indexes: Indexes,
    pub details_across_glyphs: bool,
    pub lock_outline: bool,
    pub metrics_beam: bool,
    pub suggest_handles: bool,
    pub suggest_lines: bool,
    pub suggest_distance: bool,
    pub suggest_stems: bool,
    pub stem_widths: bool,
    pub counter_widths: bool,
    pub corner_angles: bool,
    pub quick_measurement: bool,
    pub live_audit: bool,
    pub audit_markers: bool,
}

impl Default for ViewSwitches {
    fn default() -> Self {
        ViewSwitches {
            nodes: true,
            nodes_in_background: false,
            extra_nodes: false,
            path_direction: false,
            metrics: true,
            metrics_names: false,
            alignment_zones: true,
            info: false,
            background: true,
            guides: true,
            rulers: false,
            bounding_box: false,
            annotations: true,
            anchors: true,
            fill_preview: true,
            image: true,
            outline_at_location: false,
            master_compatibility: false,
            keep_layer_selection_in_sync: false,
            match_when_editing: false,
            group_members: false,
            hints: false,
            measurement_line: false,
            tunni_lines: false,
            curve_tension: false,
            curve_length: false,
            curvature: false,
            mark_cloud: false,
            indexes: Indexes::default(),
            details_across_glyphs: false,
            lock_outline: false,
            metrics_beam: false,
            suggest_handles: false,
            suggest_lines: false,
            suggest_distance: false,
            suggest_stems: false,
            stem_widths: false,
            counter_widths: false,
            corner_angles: false,
            quick_measurement: false,
            live_audit: false,
            audit_markers: true,
        }
    }
}

/// Each switch command and the key of the switch it flips: its name in `view.getDisplayOptions`, in `commands.list`'s
/// `switch` and in events. Show Nodes and In Foreground flip one switch.
pub const SWITCH_COMMANDS: &[(&str, &str)] = &[
    ("view.showNodes", "nodes"),
    ("view.showNodesInForeground", "nodes"),
    ("view.showNodesInBackground", "nodesInBackground"),
    ("view.showExtraNodes", "extraNodes"),
    ("view.showPathDirection", "pathDirection"),
    ("view.showMetrics", "metrics"),
    ("view.showMetricsNames", "metricsNames"),
    ("view.showAlignmentZones", "alignmentZones"),
    ("view.showInfo", "info"),
    ("view.showBackground", "background"),
    ("view.showGuides", "guides"),
    ("view.showRulers", "rulers"),
    ("view.showBoundingBox", "boundingBox"),
    ("view.showAnnotations", "annotations"),
    ("view.showAnchors", "anchors"),
    ("view.fillPreview", "fillPreview"),
    ("view.showImage", "showImage"),
    ("view.showOutlineAtLocation", "outlineAtLocation"),
    ("view.showMasterCompatibility", "masterCompatibility"),
    ("edit.keepLayerSelectionInSync", "keepLayerSelectionInSync"),
    ("edit.toggleMatchWhenEditing", "matchWhenEditing"),
    ("view.showGroupMembers", "groupMembers"),
    ("view.showHints", "hints"),
    ("view.showMeasurementLine", "measurementLine"),
    ("view.showTunniLines", "tunniLines"),
    ("view.showCurveTension", "curveTension"),
    ("view.showCurveLength", "curveLength"),
    ("view.showCurvature", "curvature"),
    ("view.showMarkCloud", "markCloud"),
    ("view.showIndexes", "indexes"),
    ("view.showDetailsAcrossGlyphs", "detailsAcrossGlyphs"),
    ("view.lockOutline", "lockOutline"),
    ("view.showMetricsBeam", "metricsBeam"),
    ("view.suggestHandles", "suggestHandles"),
    ("view.suggestLines", "suggestLines"),
    ("view.suggestDistance", "suggestDistance"),
    ("view.suggestStems", "suggestStems"),
    ("view.showStemWidths", "stemWidths"),
    ("view.showCounterWidths", "counterWidths"),
    ("view.showCornerAngles", "cornerAngles"),
    ("view.showQuickMeasurement", "quickMeasurement"),
    ("audit.toggleLiveAudit", "liveAudit"),
    ("audit.toggleMarkers", "auditMarkers"),
];

/// The key of the switch the command `id` flips; `None` for any other command.
pub fn switch_key(id: &str) -> Option<&'static str> {
    SWITCH_COMMANDS.iter().find(|(command, _)| *command == id).map(|(_, key)| *key)
}

impl ViewSwitches {
    /// The plain switch `key`; `None` for `indexes`, which is five, and for a key of no switch.
    fn flag(&mut self, key: &str) -> Option<&mut bool> {
        Some(match key {
            "nodes" => &mut self.nodes,
            "nodesInBackground" => &mut self.nodes_in_background,
            "extraNodes" => &mut self.extra_nodes,
            "pathDirection" => &mut self.path_direction,
            "metrics" => &mut self.metrics,
            "metricsNames" => &mut self.metrics_names,
            "alignmentZones" => &mut self.alignment_zones,
            "info" => &mut self.info,
            "background" => &mut self.background,
            "guides" => &mut self.guides,
            "rulers" => &mut self.rulers,
            "boundingBox" => &mut self.bounding_box,
            "annotations" => &mut self.annotations,
            "anchors" => &mut self.anchors,
            "fillPreview" => &mut self.fill_preview,
            "showImage" => &mut self.image,
            "outlineAtLocation" => &mut self.outline_at_location,
            "masterCompatibility" => &mut self.master_compatibility,
            "keepLayerSelectionInSync" => &mut self.keep_layer_selection_in_sync,
            "matchWhenEditing" => &mut self.match_when_editing,
            "groupMembers" => &mut self.group_members,
            "hints" => &mut self.hints,
            "measurementLine" => &mut self.measurement_line,
            "tunniLines" => &mut self.tunni_lines,
            "curveTension" => &mut self.curve_tension,
            "curveLength" => &mut self.curve_length,
            "curvature" => &mut self.curvature,
            "markCloud" => &mut self.mark_cloud,
            "detailsAcrossGlyphs" => &mut self.details_across_glyphs,
            "lockOutline" => &mut self.lock_outline,
            "metricsBeam" => &mut self.metrics_beam,
            "suggestHandles" => &mut self.suggest_handles,
            "suggestLines" => &mut self.suggest_lines,
            "suggestDistance" => &mut self.suggest_distance,
            "suggestStems" => &mut self.suggest_stems,
            "stemWidths" => &mut self.stem_widths,
            "counterWidths" => &mut self.counter_widths,
            "cornerAngles" => &mut self.corner_angles,
            "quickMeasurement" => &mut self.quick_measurement,
            "liveAudit" => &mut self.live_audit,
            "auditMarkers" => &mut self.audit_markers,
            _ => return None,
        })
    }

    /// Whether the switch `key` is on (`indexes`: any of its five kinds); `None` for a key of no switch.
    pub fn get(mut self, key: &str) -> Option<bool> {
        if key == "indexes" { Some(self.indexes.any()) } else { self.flag(key).map(|on| *on) }
    }

    /// Turns the switch `key` on or off (`indexes`: all five kinds). Returns false, changing nothing, for a key of no
    /// switch.
    pub fn set(&mut self, key: &str, on: bool) -> bool {
        if key == "indexes" {
            self.indexes = Indexes::all(on);
            return true;
        }
        match self.flag(key) {
            Some(flag) => {
                *flag = on;
                true
            }
            None => false,
        }
    }

    /// Every switch by its key; `indexes` is an object of its five kinds.
    pub fn to_json(self) -> Map<String, Value> {
        SWITCH_COMMANDS.iter().map(|(_, key)| ((*key).to_string(), self.value(key))).collect()
    }

    /// The switches whose state differs from `before`, by their keys, with their state now.
    pub(crate) fn changed_since(self, before: ViewSwitches) -> Map<String, Value> {
        let mut now = self.to_json();
        now.retain(|key, value| *value != before.value(key));
        now
    }

    fn value(self, key: &str) -> Value {
        if key == "indexes" { self.indexes.to_json() } else { json!(self.get(key).unwrap_or(false)) }
    }
}

/// The pixel size the TrueType Instructor starts with.
pub const DEFAULT_INSTRUCTOR_PPM: u16 = 12;

/// The commands of `cmd/hint_view.rs`. Like the switches, they change view state alone: they run during a drag and
/// cannot be previewed.
pub const TOOL_STATE_COMMANDS: &[&str] = &[
    "hint.tt.toggleDirection",
    "hint.tt.increasePixelSize",
    "hint.tt.decreasePixelSize",
    "hint.tt.showPointIndexes",
    "hint.tt.selectInstructions",
    "hint.tt.showPixelPreview",
    "hint.tt.setPixelSize",
    "hint.tt.setRenderingIntent",
    "hoi.selectAxis",
    "infoBox.setReferencePoint",
    "infoBox.setSizeLock",
    "transform.setOrigin",
    "transform.setScaleLock",
    "transform.setSettings",
];

/// Whether the command `id` changes view state alone: a switch or the state of a tool.
pub(crate) fn is_view_command(id: &str) -> bool {
    switch_key(id).is_some() || TOOL_STATE_COMMANDS.contains(&id)
}

/// Instructions selected in one layer of one glyph, by their position in its instruction list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedInstructions {
    /// The document's id ([`DocState::id`]).
    pub doc: u64,
    pub glyph: String,
    pub layer: String,
    /// In the font as it was after the last command.
    pub instructions: BTreeSet<usize>,
    /// Which ones those are, also of one that is gone: Undo brings it back.
    ids: BTreeSet<ShapeId>,
}

impl SelectedInstructions {
    /// The instructions `instructions` of the layer `layer` of `glyph` in the document `doc`.
    pub(crate) fn of(doc: &DocState, glyph: String, layer: String, instructions: BTreeSet<usize>) -> SelectedInstructions {
        let all = instruction_ids(&doc.font, &glyph, &layer);
        let ids = instructions.iter().filter_map(|at| all.get(*at)).copied().filter(|id| !id.is_none()).collect();
        SelectedInstructions { doc: doc.id, glyph, layer, instructions, ids }
    }

    /// Finds the instructions in `font`, the font of their document as it is now.
    pub(crate) fn follow(&mut self, font: &Font) {
        let all = instruction_ids(font, &self.glyph, &self.layer);
        self.instructions = all.iter().enumerate().filter(|(_, id)| self.ids.contains(id)).map(|(at, _)| at).collect();
    }
}

fn instruction_ids(font: &Font, glyph: &str, layer: &str) -> Vec<ShapeId> {
    let layer = font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|one| one.id == layer));
    layer.map(glyphcraft_hinting::tt_instruction_ids).unwrap_or_default()
}

/// The TrueType Instructor's view state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instructor {
    /// The direction new instructions take.
    pub direction: Direction,
    /// The preview pixel size, in pixels per em.
    pub ppm: u16,
    /// Point numbers beside the on-curve nodes.
    pub point_indexes: bool,
    /// The outlines that compare a glyph before and after its instructions.
    pub pixel_preview: bool,
    /// `grayscale`, `cleartype` or `directwrite`.
    pub intent: &'static str,
    /// The previewed instance of a document, as it was named; none previews the edited master.
    pub instance: Option<(u64, String)>,
    pub selected: Option<SelectedInstructions>,
}

impl Default for Instructor {
    fn default() -> Self {
        Instructor {
            direction: Direction::Vertical,
            ppm: DEFAULT_INSTRUCTOR_PPM,
            point_indexes: false,
            pixel_preview: true,
            intent: "grayscale",
            instance: None,
            selected: None,
        }
    }
}

/// Which fixed point the Transformations buttons and the Rotate and Scale tools use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OriginMode {
    /// One of the nine points of the selection's box.
    #[default]
    Box,
    /// The point placed with the Rotate or Scale tool.
    Reference,
    /// A metric height of the master, at half the advance width.
    Metrics,
    /// The centre of the layer.
    Layer,
}

impl OriginMode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            OriginMode::Box => "box",
            OriginMode::Reference => "reference",
            OriginMode::Metrics => "metrics",
            OriginMode::Layer => "layer",
        }
    }
}

/// The Transformations section's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformSettings {
    pub mode: OriginMode,
    /// The box point of the box mode, by its parameter name.
    pub box_point: String,
    /// The metric of the metrics mode, by its parameter name.
    pub metric: String,
    /// The reference point, in font units; none until one is placed.
    pub point: Option<[f64; 2]>,
    /// The horizontal and vertical scale fields, in percent.
    pub scale: [f64; 2],
    /// Locked: the horizontal field drives both axes.
    pub scale_locked: bool,
    pub rotate_angle: f64,
    pub slant_angle: f64,
}

impl Default for TransformSettings {
    fn default() -> Self {
        TransformSettings {
            mode: OriginMode::Box,
            box_point: "center".into(),
            metric: "baseline".into(),
            point: None,
            scale: [110.0, 110.0],
            scale_locked: true,
            rotate_angle: 90.0,
            slant_angle: 10.0,
        }
    }
}

impl TransformSettings {
    /// The `origin` parameter of the transform commands, which is what the Rotate and Scale tools go about as well. The
    /// reference mode without a placed point is the center of the box.
    pub fn origin_param(&self) -> Value {
        match (self.mode, self.point) {
            (OriginMode::Box, _) => json!({"mode": "box", "boxPoint": self.box_point}),
            (OriginMode::Reference, None) => json!({"mode": "box", "boxPoint": "center"}),
            (OriginMode::Reference, Some(p)) => json!({"mode": "reference", "point": p}),
            (OriginMode::Metrics, _) => json!({"mode": "metrics", "metric": self.metric}),
            (OriginMode::Layer, _) => json!({"mode": "layer"}),
        }
    }

    /// The settings as `transform.getSettings` gives them.
    pub fn to_json(&self) -> Value {
        let [x, y] = self.scale;
        json!({
            "origin": {"mode": self.mode.name(), "boxPoint": self.box_point, "metric": self.metric, "point": self.point},
            "scale": {"x": x, "y": y, "locked": self.scale_locked},
            "rotateAngle": self.rotate_angle,
            "slantAngle": self.slant_angle,
        })
    }
}

/// The settings of the Info box and of the Transformations and Fit Curve sections.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteSettings {
    /// The point of the selection's box the Info box reports and edits.
    pub reference_point: String,
    /// Editing the Info box width or height scales both.
    pub size_locked: bool,
    /// Editing the width or height of a placed image sets both.
    pub image_size_locked: bool,
    pub transform: TransformSettings,
    /// The Fit Curve range set in a document whose font has no parameter for it.
    pub fit_curve_range: Option<(u64, [f64; 2])>,
}

impl Default for PaletteSettings {
    fn default() -> Self {
        PaletteSettings {
            reference_point: "bottomLeft".into(),
            size_locked: false,
            image_size_locked: true,
            transform: TransformSettings::default(),
            fit_curve_range: None,
        }
    }
}

impl PaletteSettings {
    pub(crate) fn info_box_json(&self) -> Value {
        json!({"referencePoint": self.reference_point, "sizeLocked": self.size_locked, "imageSizeLocked": self.image_size_locked})
    }
}

/// The state of a session that tools and palette sections read, beside the switches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolState {
    pub instructor: Instructor,
    /// The axis tag the Higher-Order Interpolation tool works along; none, or a tag the font has no axis of: the first.
    pub hoi_axis: Option<String>,
    pub palette: PaletteSettings,
}

/// The name commands use for a hinting direction.
pub(crate) fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Vertical => "vertical",
        Direction::Horizontal => "horizontal",
    }
}

impl Instructor {
    /// The state as `view.getDisplayOptions` and events give it, seen from the document `doc`: an instance or a
    /// selection of another document reads as none.
    pub fn to_json(&self, doc: Option<u64>) -> Value {
        let instance = self.instance.as_ref().filter(|(of, _)| Some(*of) == doc).map(|(_, name)| name);
        let selected = self
            .selected
            .as_ref()
            .filter(|s| Some(s.doc) == doc)
            .map(|s| json!({"glyph": s.glyph, "layer": s.layer, "instructions": s.instructions}));
        json!({
            "direction": direction_name(self.direction),
            "ppm": self.ppm,
            "pointIndexes": self.point_indexes,
            "pixelPreview": self.pixel_preview,
            "intent": self.intent,
            "instance": instance,
            "selected": selected,
        })
    }
}

/// The height the metrics beam was set to in a document, in font units (`view.showMetricsBeam`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BeamHeight(pub(crate) f64);

/// The height of the metrics beam in `doc`: as set, else half the x-height of the master `master`.
pub fn beam_height(doc: &DocState, master: &str) -> f64 {
    doc.ext::<BeamHeight>().map(|h| h.0).filter(|y| y.is_finite()).unwrap_or_else(|| half_x_height(&doc.font, master))
}

/// Half the x-height of the master `master`: where the metrics beam and the measurement line start.
pub(crate) fn half_x_height(font: &Font, master: &str) -> f64 {
    let half_em = f64::from(font.units_per_em) * 0.5;
    let x_height = font.masters.iter().find(|m| m.id == master).map_or(half_em, |m| font.metric_pos(m, metric::X_HEIGHT, half_em));
    if x_height.is_finite() { x_height / 2.0 } else { 0.0 }
}

impl Session {
    /// Edit View's on/off switches.
    pub fn view_switches(&self) -> &ViewSwitches {
        &self.view_switches
    }

    /// Turns the switch `key` ([`SWITCH_COMMANDS`]) on or off without running its command, for a host whose own command
    /// needs it on. Returns false, changing nothing, for a key of no switch.
    pub fn set_view_switch(&mut self, key: &str, on: bool) -> bool {
        self.view_switches.set(key, on)
    }

    /// The state tools read beside the switches.
    pub fn tool_state(&self) -> &ToolState {
        &self.tool_state
    }

    /// The height the active document's metrics beam was set to; `None` while it was never set.
    pub fn own_beam_height(&self) -> Option<f64> {
        self.active()?.ext::<BeamHeight>().map(|h| h.0)
    }
}
