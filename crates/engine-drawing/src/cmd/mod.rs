//! Part of `cmd`: what only this area uses of it.

pub mod add_shape;
pub mod add_traced;
pub mod anchor;
pub mod anchor_context;
pub mod arrange;
pub mod attach_cap;
pub mod attach_segment;
pub mod attachment_match;
pub mod attributes;
pub mod attributes_clipboard;
pub mod autotrace;
pub mod capital_marks;
pub mod corner;
pub mod corner_helpers;
pub mod corner_made;
pub mod corner_sizes;
pub mod detect;
pub mod drag_aids;
pub mod drawn_shape;
pub mod filter;
pub mod find_outline;
pub mod fit_curve;
pub mod freehand;
pub mod geometry_helpers;
pub mod make_shape;
pub mod mirror_attached;
pub mod node;
pub mod nonlinear;
pub mod path;
pub mod pathops;
pub mod replace_drawing;
pub mod segment_reshape;
pub mod shape_order_view;
pub mod shape_places;
pub mod stem_filters;
pub mod stroke;
pub mod tension;
pub mod thickness;
pub mod trace_pages;
pub mod traced_letter;
pub mod transform;
pub mod transform_layers;
pub mod view_switches;
pub mod weight_kinks;
pub mod weight_numbers;
pub mod weight_stems;
pub mod width_points;

pub use glyphcraft_engine_base::cmd::*;

pub use self::autotrace::{TRACE_SMOOTHNESS, TRACE_THRESHOLD};

use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
