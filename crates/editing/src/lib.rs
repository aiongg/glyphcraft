//! Editing state that needs no window: what the pointer tools edit and what a selection supplies to a command.
//!
//! - [`target`]: the [`EditTarget`] (the glyph, layer, side and path focus asked for), the layer and master it
//!   resolves to, and the [`Scene`](glyphcraft_tools::Scene) the tools work on.
//! - [`selection`]: the targets a command gets from a selection ([`selection_targets`]), and the upkeep that keeps a
//!   selection valid after edits, undo and redo and empties it when the target changes ([`KeptSelection`]).
//!
//! - [`driver`]: a [`ToolSession`] that runs the pointer tools on events against an engine session, with no window.
//!
//! The engine never stores a selection (decision 0004): it lives beside the session, here or in a window.

pub mod driver;
pub mod selection;
pub mod target;

pub use driver::{METHODS, Report, ToolSession};
pub use selection::{KeptSelection, LayerParam, layer_param, selection_targets, takes_param};
pub use target::{EditTarget, SceneOptions, Target};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod driver_tests;
