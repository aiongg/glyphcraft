//! Editing state that needs no window: what the pointer tools edit and what a selection supplies to a command.
//!
//! - [`target`]: the [`EditTarget`] (the glyph, layer, side and path focus asked for), the layer and master it
//!   resolves to, and the [`Scene`](glyphcraft_tools::Scene) the tools work on.
//! - [`selection`]: the targets a command gets from a selection ([`selection_targets`]), and the upkeep that keeps a
//!   selection valid after edits, undo and redo and empties it when the target changes ([`KeptSelection`]).
//!
//! - [`all_layers`]: the layers the Select All Layers tool edits, and the ones it leaves alone.
//! - [`commands`]: the selection and path focus commands a session answers itself.
//! - [`smart`]: the smart handles and sizes of the selected components.
//! - [`options`] and [`lock`]: the view switches the tools read (Lock Outline, Tunni lines, bounding box, reference
//!   point, Instructor direction) and what Lock Outline drops.
//! - [`marks`]: the PostScript hint marks and the interpolation tool's marks of a scene.
//! - [`tabs`]: the Edit View tab model: positions, closing, reopening and a tab set per document.
//! - [`driver`]: a [`ToolSession`] that runs the pointer tools on events against an engine session, with no window.
//!
//! The engine never stores a selection (decision 0004): it lives beside the session, here or in a window.

pub mod all_layers;
pub mod commands;
pub mod driver;
pub mod lock;
pub mod marks;
pub mod options;
pub mod selection;
pub mod smart;
pub mod suggest;
pub mod tabs;
pub mod target;

pub use driver::{METHODS, Report, ToolSession};
pub use options::Options;
pub use selection::{KeptSelection, LayerParam, layer_param, selection_targets, takes_param};
pub use smart::SmartCache;
pub use tabs::{TabError, TabSet};
pub use target::{EditTarget, SceneOptions, Target};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod commands_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod driver_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod smart_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tabs_tests;
