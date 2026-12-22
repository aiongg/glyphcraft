//! The per-glyph stages on several threads (`compile.pipelineStages`): results, warnings and the
//! first error are those of glyph order, whatever the number of threads ([`Options::threads`]).
//!
//! [`Options::threads`]: crate::Options::threads

pub use glyphcraft_geom::parallel::{MAX_THREADS, set_default, threads, with};

use glyphcraft_geom::parallel::{Failure, map};

use crate::CompileError;

/// `job` of every item of `items`, one per glyph, each thread with a `state` of its own (a cache).
/// What the jobs warn of is added to `warnings` in item order; a panic is an error naming the
/// glyph `name` gives.
pub(crate) fn per_glyph<I: Sync, S, R: Send>(
    items: &[I],
    name: impl Fn(&I) -> &str,
    state: impl Fn() -> S + Sync,
    job: impl Fn(&mut S, &I, &mut Vec<String>) -> Result<R, CompileError> + Sync,
    warnings: &mut Vec<String>,
) -> Result<Vec<R>, CompileError> {
    let done = map(items, state, |state, _, item| {
        let mut notes = Vec::new();
        job(state, item, &mut notes).map(|done| (done, notes))
    });
    let done = done.map_err(|failure| match failure {
        Failure::Cancelled => CompileError::Cancelled,
        Failure::Failed(e) => e,
        Failure::Panicked { index, message } => CompileError::Glyph {
            glyph: items.get(index).map(&name).unwrap_or_default().to_string(),
            message: format!("the compiler failed on it: {message}"),
        },
    })?;
    Ok(done
        .into_iter()
        .map(|(done, mut notes)| {
            warnings.append(&mut notes);
            done
        })
        .collect())
}
