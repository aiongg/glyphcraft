//! Part of `cmd::make_shape`: what more than one area uses of it.

use glyphcraft_model::Shape;

use super::*;

/// How far the outline may lie from the drawing afterwards, in font units: the fitting rounds the nodes it puts in.
pub const CLOSE: f64 = 1.0;
