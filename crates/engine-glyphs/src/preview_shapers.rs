//! Part of `preview_shapers`: what only this area uses of it.

pub use glyphcraft_engine_base::preview_shapers::*;

use std::sync::Arc;

use glyphcraft_textlayout::PreviewShaper;

use crate::feature_state::SessionFeaturesExt as _;
use crate::{Result, Session};

/// The shaper of the active document's full preview font (`GSUB` and `GPOS`) at `place`, as Text Preview shapes.
pub fn full_shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    kept_or_built(s, place, true)
}
