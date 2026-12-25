//! The tool interface and the list of tools.

use glyphcraft_geom::Point;
use glyphcraft_model::Font;
use serde::Serialize;

use crate::event::{KeyEvent, Modifiers, PointerEvent};
use crate::output::{Output, Overlay};
use crate::scene::Scene;
use crate::selection::Selection;
use crate::view::View;
use crate::{
    annotate::AnnotateTool, draw::DrawTool, hand::HandTool, lasso::LassoTool, measure::MeasureTool, pencil::PencilTool, primitives::PrimitiveTool,
    rotate::RotateTool, scale::ScaleTool, select::SelectTool, zoom::ZoomTool,
};

/// Distances and steps the tools use. The shell fills the screen distances from `theme::Tokens`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ToolSettings {
    /// How near the pointer must be to hit an object, in screen points.
    pub hit_tolerance: f64,
    /// How near a dragged point must be to a target to snap, in screen points.
    pub snap_distance: f64,
    /// How far the pointer must move before a press becomes a drag, in screen points.
    pub drag_threshold: f64,
    /// Arrow-key steps in font units: plain, with `Shift`, with `Cmd` (`move.arrowKeyIncrements`).
    pub increments: [f64; 3],
    /// The font's units per em, which new annotations are sized by.
    pub units_per_em: u16,
    /// The selection's bounding box and its knobs are showing (`view.showBoundingBox`).
    pub bounding_box: bool,
    /// What the Rotate and Scale tools turn and scale about (`transform.setOrigin`), which the shell keeps.
    pub origin: crate::bbox::FixedPoint,
    /// The lever's divisor of pointer movement (`editing.leverRatio`); 1 turns the lever off.
    pub lever_ratio: f64,
    /// Power Nudge is on (`path.togglePowerNudge`).
    pub power_nudge: bool,
    /// The keys up and down move along the slant of the master (`path.toggleMoveAlongSlant`).
    pub along_slant: bool,
    /// Sliding is on: an arrow key slides the one selected node along its outline.
    pub slide: bool,
    /// Tunni lines are showing (`view.showTunniLines`), so their lines and points can be dragged.
    pub tunni_lines: bool,
    /// The active master's `curveTension` parameter, in percent: the tension the Rapid tool
    /// previews new segments with.
    pub curve_tension: f64,
    /// The TrueType Instructor's hinting direction (`hint.tt.toggleDirection`).
    pub tt_direction: crate::tt_instructor::TtDirection,
    /// When snapping suggestions start during a drag (`snapping.suggestActivation`).
    pub suggest_activation: crate::suggestions::SuggestActivation,
    /// The time of the pointer event being handled, in milliseconds from any fixed start, when
    /// the caller knows it.
    pub event_time: Option<f64>,
    /// The pointer event being handled is a drag that another drag of the same request follows at
    /// once, so nobody sees its preview. A tool that previews a whole stroke waits for the last.
    pub drag_follows: bool,
    /// Where the canvas has rulers: a guide dragged by its line moves instead of turning, and one dragged back onto
    /// its ruler is taken out.
    pub rulers: Option<Rulers>,
    /// What the options bar sets for the tool.
    pub options: crate::options::ToolOptions,
}

/// The inner edges of the rulers at the left and at the top of the canvas, in screen points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rulers {
    pub left: f64,
    pub top: f64,
}

impl Rulers {
    /// Whether the screen point `at` is on the ruler a guide at `angle` degrees comes out of, or past it: the top one
    /// for a guide that lies, the left one for a guide that stands.
    pub fn take(&self, angle: f64, at: Point) -> bool {
        if crate::guide_drag::lies(angle) { at.y <= self.top } else { at.x <= self.left }
    }
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            hit_tolerance: 6.0,
            snap_distance: 4.0,
            drag_threshold: 3.0,
            increments: [1.0, 10.0, 100.0],
            units_per_em: 1000,
            bounding_box: false,
            origin: Default::default(),
            lever_ratio: crate::drag_aids::DEFAULT_LEVER_RATIO,
            power_nudge: false,
            along_slant: false,
            slide: false,
            tunni_lines: false,
            curve_tension: crate::rapid::DEFAULT_TENSION,
            tt_direction: Default::default(),
            suggest_activation: Default::default(),
            event_time: None,
            drag_follows: false,
            rulers: None,
            options: Default::default(),
        }
    }
}

impl ToolSettings {
    /// Largest arrow-key step a font may set.
    pub const MAX_INCREMENT: f64 = 10_000.0;

    /// These settings with the font's units per em, and with the arrow-key steps the font sets, where it sets usable
    /// ones (`fontInfo.keyboardIncrements`).
    pub fn with_font(mut self, font: &Font) -> Self {
        self.units_per_em = font.units_per_em;
        let s = &font.info.settings;
        for (slot, value) in self.increments.iter_mut().zip([s.keyboard_increment, s.keyboard_increment_big, s.keyboard_increment_huge]) {
            if let Some(v) = value
                && v.is_finite()
                && v > 0.0
                && v <= Self::MAX_INCREMENT
            {
                *slot = v;
            }
        }
        self
    }
}

/// What a tool reads for one event. The tool never changes any of it: it returns actions.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    pub scene: &'a Scene<'a>,
    pub view: View,
    pub selection: &'a Selection,
    pub settings: ToolSettings,
}

/// A pointer tool: a state machine from events to actions.
pub trait Tool: Send {
    /// The tool's id, as `tool.select` names it.
    fn id(&self) -> &'static str;

    fn pointer(&mut self, cx: &Context<'_>, ev: &PointerEvent) -> Output;

    /// A key the tool may use (only `Escape` for the tools here). Unused keys return an output
    /// that is not `handled`.
    fn key(&mut self, _cx: &Context<'_>, _ev: &KeyEvent) -> Output {
        Output::default()
    }

    /// The layer may have changed since the last event (an undo, a script): a tool that keeps something of it to name
    /// what it adds reads that again.
    fn follow(&mut self, _scene: &Scene<'_>) {}

    /// The modifier keys changed without the pointer moving.
    fn modifiers(&mut self, _cx: &Context<'_>, _mods: Modifiers) -> Output {
        Output::default()
    }

    /// Abandons the gesture in progress (Escape, a tool switch, the edited glyph changing).
    fn cancel(&mut self) -> Output;

    /// A gesture is in progress.
    fn busy(&self) -> bool;

    /// Between gestures something of the tool stands on the canvas that Escape ends, and the tool stays on: a path that
    /// was begun, a measured line, what is picked.
    fn open(&self) -> bool {
        false
    }

    /// What the canvas draws for the tool now.
    fn overlays(&self) -> Vec<Overlay> {
        Vec::new()
    }

    /// The line that was just drawn by hand (the Pencil), once.
    fn take_drawn(&mut self) -> Option<crate::drawn::Drawn> {
        None
    }

    /// The picked interpolation knobs (the Higher-Order Interpolation tool).
    fn hoi_picks(&self) -> &[crate::hoi::Knob] {
        &[]
    }
}

/// A tool as `tool.list` describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ToolInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
    /// Tools sharing a toolbar button share a group and a shortcut letter.
    pub group: &'static str,
}

/// The tools of this crate, in toolbar order.
pub const TOOLS: &[ToolInfo] = &[
    ToolInfo { id: "select", label: "Select", shortcut: "V", group: "select" },
    ToolInfo { id: "lasso", label: "Lasso Select", shortcut: "V", group: "select" },
    ToolInfo { id: crate::all_layers::ID, label: "Select All Layers", shortcut: "V", group: "select" },
    ToolInfo { id: "convert", label: "Convert Node", shortcut: "", group: "" },
    ToolInfo { id: "draw", label: "Draw", shortcut: "P", group: "" },
    ToolInfo { id: "pencil", label: "Pencil", shortcut: "B", group: "pencil" },
    ToolInfo { id: "pixel", label: "Pixel", shortcut: "X", group: "pencil" },
    ToolInfo { id: "rectangle", label: "Primitives (Rectangle)", shortcut: "F", group: "primitives" },
    ToolInfo { id: "ellipse", label: "Primitives (Ellipse)", shortcut: "F", group: "primitives" },
    ToolInfo { id: "text", label: "Text", shortcut: "T", group: "" },
    ToolInfo { id: "hand", label: "Hand", shortcut: "H", group: "" },
    ToolInfo { id: "zoom", label: "Zoom", shortcut: "Z", group: "" },
    ToolInfo { id: "erase", label: "Erase", shortcut: "E", group: "erase" },
    ToolInfo { id: "knife", label: "Knife", shortcut: "E", group: "erase" },
    ToolInfo { id: "rotate", label: "Rotate", shortcut: "R", group: "" },
    ToolInfo { id: "scale", label: "Scale", shortcut: "S", group: "" },
    ToolInfo { id: "measurement", label: "Measurement", shortcut: "L", group: "" },
    ToolInfo { id: "thickness", label: "Thickness", shortcut: "", group: "" },
    ToolInfo { id: "magnet", label: "Magnet", shortcut: "", group: "" },
    ToolInfo { id: "rapid", label: "Rapid", shortcut: "", group: "" },
    ToolInfo { id: "spiro", label: "Spiro", shortcut: "", group: "" },
    ToolInfo { id: crate::hint::ID, label: "Hint", shortcut: "", group: "" },
    ToolInfo { id: "trueTypeInstructor", label: "TrueType Instructor", shortcut: "I", group: "" },
    ToolInfo { id: crate::hoi::ID, label: "Higher-Order Interpolation", shortcut: "I", group: "" },
    ToolInfo { id: "annotationSelect", label: "Annotation Selection", shortcut: "A", group: "annotation" },
    ToolInfo { id: "annotationText", label: "Text Annotation", shortcut: "A", group: "annotation" },
    ToolInfo { id: "annotationArrow", label: "Arrow Annotation", shortcut: "A", group: "annotation" },
    ToolInfo { id: "annotationCircle", label: "Circle Annotation", shortcut: "A", group: "annotation" },
    ToolInfo { id: "annotationPlus", label: "Plus Annotation", shortcut: "A", group: "annotation" },
    ToolInfo { id: "annotationMinus", label: "Minus Annotation", shortcut: "A", group: "annotation" },
];

/// A new tool by id, or `None` for an unknown id.
pub fn make_tool(id: &str) -> Option<Box<dyn Tool>> {
    let tool: Box<dyn Tool> = match id {
        "select" => Box::new(SelectTool::default()),
        "lasso" => Box::new(LassoTool::default()),
        crate::all_layers::ID => Box::new(SelectTool::all_layers()),
        "text" => Box::new(crate::text::TextTool),
        "hand" => Box::new(HandTool::default()),
        "zoom" => Box::new(ZoomTool::default()),
        "convert" => Box::new(crate::convert::ConvertTool::default()),
        "draw" => Box::new(DrawTool::default()),
        "pencil" => Box::new(PencilTool::default()),
        "pixel" => Box::new(crate::pixel::PixelTool::default()),
        "rectangle" => Box::new(PrimitiveTool::rectangle()),
        "ellipse" => Box::new(PrimitiveTool::ellipse()),
        "erase" => Box::new(crate::erase::EraseTool::default()),
        "knife" => Box::new(crate::knife::KnifeTool::default()),
        "rotate" => Box::new(RotateTool::default()),
        "scale" => Box::new(ScaleTool::default()),
        "measurement" => Box::new(MeasureTool::default()),
        "thickness" => Box::new(crate::thickness::ThicknessTool::default()),
        "magnet" => Box::new(crate::magnet::MagnetTool::default()),
        "rapid" => Box::new(crate::rapid::RapidTool::default()),
        "spiro" => Box::new(crate::spiro::SpiroTool::default()),
        crate::hint::ID => Box::new(crate::hint::HintTool::default()),
        "trueTypeInstructor" => Box::new(crate::tt_instructor::TtInstructorTool::default()),
        crate::hoi::ID => Box::new(crate::hoi::HoiTool::default()),
        _ if id.starts_with("annotation") => Box::new(AnnotateTool::new(id)?),
        _ => return None,
    };
    Some(tool)
}
