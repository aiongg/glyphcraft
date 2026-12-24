//! What the options bar sets for a tool. The shell keeps it and hands it over with every event ([`crate::ToolSettings`]).

use serde::{Deserialize, Serialize};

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
}

impl ToolOptions {
    /// The sizes the Eraser can have.
    pub const ERASER: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

    /// These options with every number in its range.
    pub fn checked(mut self) -> Self {
        self.eraser = if self.eraser.is_finite() { self.eraser.clamp(*Self::ERASER.start(), *Self::ERASER.end()) } else { 40.0 };
        self
    }
}

impl Default for ToolOptions {
    fn default() -> Self {
        Self { convert: Convert::Smooth, keep_shape: false, cut: Cut::Shape, eraser: 40.0, eraser_square: false, hint: Hint::Horizontal }
    }
}
