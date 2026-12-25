//! What the options bar sets for a tool. The shell keeps it and hands it over with every event ([`crate::ToolSettings`]).

use serde::{Deserialize, Serialize};

use crate::rapid::RapidMode;
use crate::spiro::Spiro;

/// What a click with Convert Node makes of a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Convert {
    /// Corner and smooth change places.
    #[default]
    Smooth,
    /// Always a corner.
    Corner,
}

/// What the Knife does where it crosses a path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cut {
    /// Cuts a shape in two; a closed path that is crossed once opens there.
    #[default]
    Shape,
    /// Opens the path at every crossing.
    Open,
    /// Adds a node at every crossing.
    Nodes,
}

/// The PostScript hint the Hint tool sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hint {
    /// A stem that lies, between two heights.
    #[default]
    Horizontal,
    /// A stem that stands.
    Vertical,
    /// One edge, at a node.
    Ghost,
}

/// The edges of a stroke that Stroke Thickness changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edges {
    /// Both alike.
    #[default]
    Both,
    /// The one at the left of the path's direction.
    Left,
    Right,
}

/// What Measure does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Measures {
    /// Along the line one drags.
    #[default]
    Line,
    /// The strokes of the glyph.
    Stems,
    /// Over the whole width at a height, the sidebearings with it.
    Sides,
}

/// The choices of the tools that have some.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolOptions {
    pub convert: Convert,
    /// A click with Convert Node changes the type of the node and leaves its handles where they are.
    pub keep_shape: bool,
    pub cut: Cut,
    /// The side or the diameter of the Eraser, in font units.
    pub eraser: f64,
    pub eraser_square: bool,
    pub hint: Hint,
    /// The curves that are drawn: quadratic, cubic, or as the glyph's own while nothing was chosen.
    pub quadratic: Option<bool>,
    /// The node a click with Rapid Pen adds, and the one with Spiro Pen, while no key is held.
    pub rapid: RapidMode,
    pub spiro: Spiro,
    /// The pens draw a stroke of the thickness `stroke`.
    pub as_stroke: bool,
    pub stroke: f64,
    /// The thickness of what the Pencil draws; 0 for a line without one.
    pub pencil_stroke: f64,
    /// How far the Pencil's path may leave the hand, from 0 to 100.
    pub smoothing: f64,
    /// Stroke Thickness changes the whole stroke instead of the node one drags at.
    pub whole_stroke: bool,
    pub edges: Edges,
    pub measure: Measures,
    /// The height that [`Measures::Sides`] measures at.
    pub measure_height: f64,
    /// The rectangle or ellipse that a click makes.
    pub shape_width: f64,
    pub shape_height: f64,
    /// The radius of the corners of a rectangle that is drawn; 0 for sharp ones.
    pub shape_radius: f64,
    /// The Pixel tool puts round pixels instead of square ones.
    pub pixel_round: bool,
    /// Points that are drawn or dragged snap to other points and to lines.
    pub snap: bool,
    /// What a hand edits is rounded to the grid of the font. Off, points stay where they are put; the grid itself, a
    /// setting of the font, does not change.
    pub snap_grid: bool,
    /// Rotate and Scale transform a duplicate and leave the original.
    pub transform_copy: bool,
}

impl ToolOptions {
    /// The sizes the Eraser can have.
    pub const ERASER: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

    /// The thickness a stroke can have.
    pub const STROKE: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
    /// The sizes of a shape a click makes.
    pub const SHAPE: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
    /// The radius of the corners of a rectangle.
    pub const RADIUS: std::ops::RangeInclusive<f64> = 0.0..=10_000.0;
    /// The heights one can measure at.
    pub const HEIGHT: std::ops::RangeInclusive<f64> = -10_000.0..=10_000.0;

    /// These options with every number in its range.
    pub fn checked(mut self) -> Self {
        let usual = Self::default();
        for (value, range, usual) in [
            (&mut self.eraser, Self::ERASER, usual.eraser),
            (&mut self.stroke, Self::STROKE, usual.stroke),
            (&mut self.pencil_stroke, 0.0..=*Self::STROKE.end(), usual.pencil_stroke),
            (&mut self.smoothing, 0.0..=100.0, usual.smoothing),
            (&mut self.measure_height, Self::HEIGHT, usual.measure_height),
            (&mut self.shape_width, Self::SHAPE, usual.shape_width),
            (&mut self.shape_height, Self::SHAPE, usual.shape_height),
            (&mut self.shape_radius, Self::RADIUS, usual.shape_radius),
        ] {
            *value = if value.is_finite() { value.clamp(*range.start(), *range.end()) } else { usual };
        }
        self
    }
}

impl Default for ToolOptions {
    fn default() -> Self {
        Self {
            convert: Convert::Smooth,
            keep_shape: false,
            cut: Cut::Shape,
            eraser: 40.0,
            eraser_square: false,
            hint: Hint::Horizontal,
            quadratic: None,
            rapid: RapidMode::Curve,
            spiro: Spiro::Smooth,
            as_stroke: false,
            stroke: 80.0,
            pencil_stroke: 0.0,
            smoothing: 25.0,
            whole_stroke: false,
            edges: Edges::Both,
            measure: Measures::Line,
            measure_height: 250.0,
            shape_width: 100.0,
            shape_height: 100.0,
            shape_radius: 0.0,
            pixel_round: false,
            snap: true,
            snap_grid: true,
            transform_copy: false,
        }
    }
}
