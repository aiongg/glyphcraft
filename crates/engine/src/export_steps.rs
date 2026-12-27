//! Part of `export_steps`: what no area uses of it.

pub use glyphcraft_engine_base::export_steps::*;

use glyphcraft_model::{Font, Master, Shape, Target};

use crate::Result;
use crate::cmd::compile::Job;

/// `font` as the export builds the master `master`: its PreFilter and Filter parameters run, as for
/// a font without instances. For harnesses that compile one master themselves (the oracle CLI).
pub fn filtered_master(font: &Font, master: &str, warnings: &mut Vec<String>) -> Result<Font> {
    // The filter strings of the command-backed filters (Transformations) need the command tables.
    crate::cmd::install()?;
    let data = crate::glyph_data::builtin()?;
    let job = Job { label: master.to_string(), source: "master", target: Target::Master(master.to_string()) };
    Ok(run_steps(font, None, None, &job, &StepContext { data: &data }, warnings)?.map_or_else(|| font.clone(), |stepped| stepped.source))
}
