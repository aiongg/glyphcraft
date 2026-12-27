//! Parts of `glyphcraft_engine_base` tested through commands, which that crate does not know.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod detached;
mod doc_ref;
mod feature_state;
mod file_access_command;
mod file_params;
mod format_warnings;
mod held_texts;
mod locks;
mod macros;
mod off_grid;
mod shortcuts;
mod slots;
mod told;
