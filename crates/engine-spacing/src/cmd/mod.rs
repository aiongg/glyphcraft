//! Part of `cmd`: what only this area uses of it.

pub mod autokern;
pub mod autospace;
pub mod edit_view_layout;
pub mod file_versions;
pub mod kerning;
pub mod kerning_audit;
pub mod kerning_batch_plan;
pub mod kerning_context;
pub mod kerning_group_edits;
pub mod kerning_groups;
pub mod kerning_maintain;
pub mod kerning_views;
pub mod kerning_window;
pub mod metrics_files;
pub mod metrics_io;
pub mod metrics_keys;
pub mod pair_list;
pub mod space_center;
pub mod spacing;
pub mod spacing_shared;
pub mod take_from;
pub mod transform_metrics;

pub use glyphcraft_engine_base::cmd::*;

pub use self::autokern::{GROUP_DEPTH_SHARE, GROUP_DIFFERENCE, copy_of, default_round as autokern_default_round};
pub use self::metrics_io::groups_from;

use serde_json::Value;

use crate::params::TargetKind;
use crate::{Result, Session};
