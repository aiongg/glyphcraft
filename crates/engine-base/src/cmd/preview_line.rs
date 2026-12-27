//! Part of `cmd::preview_line`: what more than one area uses of it.

use base64::Engine as _;
use glyphcraft_model::{Master, Shape};

use super::*;
use crate::prelude::*;

/// What the line is drawn in: a master, the static instance at an index, or a location (internal coordinates, one per
/// axis).
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Master(String),
    Instance(usize),
    Location(Vec<f64>),
}
