//! Part of `cmd`: what only this area uses of it.

pub mod axes;
pub mod axis_ends;
pub mod axis_refs;
pub mod compare;
pub mod cross_axis;
pub mod custom_param_editor;
pub mod custom_params;
pub mod custom_params_effective;
pub mod designspace_layout;
pub mod font;
pub mod font_fields;
pub mod font_info_rows;
pub mod info_edit_row;
pub mod instance_masters;
pub mod instance_names;
pub mod instance_preview;
pub mod instances;
pub mod interpolation;
pub mod made_names;
pub mod master_refs;
pub mod master_values;
pub mod masters;
pub mod match_causes;
pub mod math_base;
pub mod merged_layers;
pub mod metric_defs;
pub mod new_document;
pub mod numbers;
pub mod scale_upm;
pub mod special_layers;
pub mod variation_sequences;
pub mod variation_tools;
pub mod vertical_metrics;

pub use glyphcraft_engine_base::cmd::*;

use serde::Serialize;
use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
