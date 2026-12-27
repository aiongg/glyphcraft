//! Part of `feature_state`: what no area uses of it.

pub use glyphcraft_engine_base::feature_state::*;

use std::sync::Arc;

use glyphcraft_model::Font;

/// Compiles `font`, document `doc` at `revision`, for `master` as `font.features.compile` does, on any thread and
/// without the session: the Features tab runs it on a worker and hands the result to
/// [`SessionFeaturesExt::keep_ahead_compile`]. `cx` is `crate::cmd::features_check::check_context`'s, `previous` the
/// document's last compile, `builds` the session's preview builds, which Text Preview reads too. `targets` also checks
/// the code for every target, as the command's `targets: "all"` does. Nothing is changed besides `builds`. `None` when the
/// compile fails, and the command then says why, or when the work it is part of (`crate::work`) was cancelled.
#[allow(clippy::too_many_arguments, reason = "what a compile reads, without the session")]
pub fn compile_ahead(
    font: &Font,
    doc: u64,
    revision: u64,
    master: &str,
    cx: &crate::cmd::features_check::CheckContext,
    previous: Option<Arc<FeatureState>>,
    builds: &PreviewBuilds,
    targets: bool,
) -> Option<AheadCompile> {
    crate::cmd::features_compile::compile_ahead(font, doc, revision, master, cx, previous, builds, targets)
}
