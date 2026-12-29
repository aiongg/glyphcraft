//! The view models of the component, corner, cap, segment component and brush parts of the Info box and of the Smart
//! Component controls, and the highlight bands that mark attachments on the canvas.
//!
//! | Model | Shows while |
//! |---|---|
//! | [`ComponentBox`] | components of the edited layer are selected |
//! | [`CornerBox`] | corner components are selected, else those on the selected nodes |
//! | [`CapBox`] | cap components are selected, else those on the selected nodes: each sits on two |
//! | [`SegmentBox`] | segment components (or brushes) are selected, else those whose segment ends at a selected node |
//! | [`SmartModel`] | smart components are selected (`palette.smartComponent`, `dialog.smartComponentSettings`) |
//!
//! The data comes from `glyphcraft_components::describe` (also behind the `component.describe`, `corner.describe` and
//! `smart.describe` queries); this module hands it the selection and copies it into tracked view models.

use craft::ui::contract::PlainData;
use glyphcraft_engine::components::describe;
pub use glyphcraft_engine::components::describe::{MAX_SMART_COMPONENTS, MODES, caps_on_nodes, corners_on_nodes, segments_on_nodes};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, Layer, LayerSide};
use glyphcraft_geom::BezPath;
use glyphcraft_tools::Selection;
use glyphcraft_tools::attachment;

use super::component_state::{ComponentState, component_state};

/// The component part of the Info box.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct ComponentBox {
    pub glyph: String,
    pub layer: String,
    /// The selected components' shape indices on the layer, ascending.
    pub components: Vec<usize>,
    pub base: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Scales in percent, slant and rotation in degrees: also `None` for a matrix the box cannot split into its fields.
    pub scale_x: Option<f64>,
    pub scale_y: Option<f64>,
    pub slant: Option<f64>,
    pub rotation: Option<f64>,
    /// X and Y can be edited on at least one of them: not while a component is aligned automatically (only Y while it
    /// is aligned horizontally), and neither while it is locked.
    pub x_free: bool,
    pub y_free: bool,
    /// Scale, slant and rotation can be edited on at least one of them.
    pub editable: bool,
    /// The components whose base glyph is a smart glyph: the Smart badge shows.
    pub smart: Vec<usize>,
    /// The anchors every one of them can attach to; the menu shows when there are two or more.
    pub anchors: Vec<String>,
    /// The anchor they attach to as the menu shows it: the stored choice, else the first plain name offered.
    pub anchor: Option<String>,
    /// What can be done to them, and what one selected alone is drawn from.
    pub state: ComponentState,
}

/// The corner component part of the Info box.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct CornerBox {
    pub glyph: String,
    pub layer: String,
    /// The corners' indices in the layer's hint list.
    pub corners: Vec<usize>,
    /// The corner glyph.
    pub name: Option<String>,
    /// Horizontal and vertical scale in percent.
    pub scale: [Option<f64>; 2],
    /// The mode of [`MODES`] the corners have; `None` also for the stored value that fits a corner unturned.
    pub mode: Option<String>,
    /// Every corner's glyph exists.
    pub exists: bool,
}

/// The cap component part of the Info box.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct CapBox {
    pub glyph: String,
    pub layer: String,
    /// The caps' indices in the layer's hint list.
    pub caps: Vec<usize>,
    /// The cap glyph.
    pub name: Option<String>,
    /// Horizontal and vertical scale in percent; with Fit on every cap the horizontal one is computed and greyed out.
    pub scale: [Option<f64>; 2],
    pub mode: Option<String>,
    /// Sized to the stroke's width.
    pub fit: Option<bool>,
    pub exists: bool,
}

/// The segment component or brush part of the Info box: the glyph's name and the arrow button that edits it.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SegmentBox {
    pub glyph: String,
    pub layer: String,
    /// The attachments' indices in the layer's hint list.
    pub hints: Vec<usize>,
    /// The segment or brush glyph.
    pub name: Option<String>,
    pub exists: bool,
    /// Brushes rather than segment components.
    pub brush: bool,
}

/// One property of the selected smart components, as the Smart Component controls show it.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SmartRow {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// The range is 0 to 1: a checkbox instead of a slider.
    pub toggle: bool,
    /// The components' common value; `None` when they differ.
    pub value: Option<f64>,
    /// The components whose glyph has the property.
    pub components: Vec<usize>,
}

/// The Smart Component controls: the components they act on and one row per property.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SmartModel {
    pub glyph: String,
    pub layer: String,
    /// The components are on the layer's background.
    pub background: bool,
    /// Shape indices on the layer, ascending.
    pub components: Vec<usize>,
    pub rows: Vec<SmartRow>,
    /// The glyph being edited, while no smart component is selected: the panel offers its Smart Glyph Settings.
    pub editing: Option<String>,
}

impl From<describe::ComponentBox> for ComponentBox {
    fn from(b: describe::ComponentBox) -> Self {
        let describe::ComponentBox {
            glyph,
            layer,
            components,
            base,
            x,
            y,
            scale_x,
            scale_y,
            slant,
            rotation,
            x_free,
            y_free,
            editable,
            smart,
            anchors,
            anchor,
        } = b;
        Self {
            glyph,
            layer,
            components,
            base,
            x,
            y,
            scale_x,
            scale_y,
            slant,
            rotation,
            x_free,
            y_free,
            editable,
            smart,
            anchors,
            anchor,
            state: ComponentState::default(),
        }
    }
}

impl From<describe::CornerBox> for CornerBox {
    fn from(b: describe::CornerBox) -> Self {
        let describe::CornerBox { glyph, layer, corners, name, scale, mode, exists } = b;
        Self { glyph, layer, corners, name, scale, mode, exists }
    }
}

impl From<describe::CapBox> for CapBox {
    fn from(b: describe::CapBox) -> Self {
        let describe::CapBox { glyph, layer, caps, name, scale, mode, fit, exists } = b;
        Self { glyph, layer, caps, name, scale, mode, fit, exists }
    }
}

impl From<describe::SegmentBox> for SegmentBox {
    fn from(b: describe::SegmentBox) -> Self {
        let describe::SegmentBox { glyph, layer, hints, name, exists, brush } = b;
        Self { glyph, layer, hints, name, exists, brush }
    }
}

impl From<describe::SmartModel> for SmartModel {
    fn from(m: describe::SmartModel) -> Self {
        let describe::SmartModel { glyph, layer, background, components, rows } = m;
        let rows = rows
            .into_iter()
            .map(|r| {
                let describe::SmartRow { name, min, max, toggle, value, components, .. } = r;
                SmartRow { name, min, max, toggle, value, components }
            })
            .collect();
        Self { glyph, layer, background, components, rows, editing: None }
    }
}

/// The selected components of `layer`, by shape index.
pub fn selected_components(layer: &Layer, selection: &Selection) -> Vec<usize> {
    describe::components_among(layer, selection.shapes.iter().copied())
}

fn selected_points(selection: &Selection) -> Vec<(usize, usize)> {
    selection.points.iter().copied().collect()
}

fn selected_hints(selection: &Selection) -> Vec<usize> {
    selection.hints.iter().copied().collect()
}

/// The component part for the selected components of `layer`; `None` when no component is selected.
pub fn component_box(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &Layer, selection: &Selection) -> Option<ComponentBox> {
    let shapes: Vec<usize> = selection.shapes.iter().copied().collect();
    let mut b: ComponentBox = describe::component_box(font, data, glyph, layer, &shapes)?.into();
    b.state = component_state(font, data, glyph, layer, &b.components);
    Some(b)
}

/// The corner part for the selected corners of `layer`, else for the corners on the selected nodes.
pub fn corner_box(font: &Font, glyph: &str, layer: &Layer, selection: &Selection) -> Option<CornerBox> {
    describe::corner_box(font, glyph, layer, &selected_hints(selection), &selected_points(selection)).map(Into::into)
}

/// The cap part for the selected caps of `layer`, else for the caps on the selected nodes.
pub fn cap_box(font: &Font, glyph: &str, layer: &Layer, selection: &Selection) -> Option<CapBox> {
    describe::cap_box(font, glyph, layer, &selected_hints(selection), &selected_points(selection)).map(Into::into)
}

/// The segment component part (`brush` false) or the brush part for the selected ones of `layer`, else for those
/// whose host segment ends at a selected node.
pub fn segment_box(font: &Font, glyph: &str, layer: &Layer, selection: &Selection, brush: bool) -> Option<SegmentBox> {
    describe::segment_box(font, glyph, layer, &selected_hints(selection), &selected_points(selection), brush).map(Into::into)
}

/// The smart components among `components` of `layer`'s `side` and one row per property. `None` when none of them is
/// a smart component.
pub fn smart_model(font: &Font, glyph: &str, layer: &Layer, side: LayerSide, components: &[usize]) -> Option<SmartModel> {
    describe::smart_model(font, glyph, layer, side, components).map(Into::into)
}

/// One attachment's highlight band: the part of its host path that fitting it put in, in font units.
#[derive(PlainData, Clone, Debug, PartialEq)]
pub struct AttachmentBand {
    /// The attachment's position in the layer's hint list: its selection address.
    pub hint: usize,
    #[plain_data(assume = "a kurbo path: owned points")]
    pub band: BezPath,
}

/// The highlight bands of `layer`'s attachments (corner, cap and segment components and brushes), at most [`attachment::MAX_ATTACHMENTS`]. An attachment that does
/// not fit has no band.
pub fn attachment_bands(font: &Font, layer: &Layer) -> Vec<AttachmentBand> {
    attachment::marks(font, layer, |_| true).into_iter().map(|m| AttachmentBand { hint: m.hint, band: m.band }).collect()
}
