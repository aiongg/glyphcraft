//! Part of `help`: what only this area uses of it.

pub use glyphcraft_engine_base::help::*;

/// Every id that has a help text, sorted.
pub fn ids() -> impl Iterator<Item = &'static str> {
    table().keys().map(String::as_str)
}
