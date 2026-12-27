//! Part of `cmd::made_names`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::made_names::*;

use glyphcraft_compile::Options;
use glyphcraft_compile::drawing::resolve;
use glyphcraft_compile::plan::postscript_name_from;
use glyphcraft_interp::instance::values_master;
use glyphcraft_model::{Font, Instance, Target, axes};

/// Whether exports of the static export entries `a` and `b` of `font` have the same PostScript name or the same `fileName`,
/// their own or one from the font or the master an export takes its names from.
pub(super) fn share_a_name(font: &Font, a: &Instance, b: &Instance) -> bool {
    let names = |entry: &Instance| -> Option<[Option<String>; 2]> {
        let read = with_entry(font, entry, values_master(font, axes::origin(font)?, &entry.location.in_order(&font.axes)));
        let resolved = resolve(&read, &Target::Instance(0)).ok()?;
        let file = resolved.params.get("fileName").and_then(|v| v.as_str()).filter(|file| !file.trim().is_empty());
        Some([postscript_name_from(Some(&read), &resolved, &Options::default()), file.map(str::to_string)])
    };
    let (Some(a), Some(b)) = (names(a), names(b)) else { return false };
    a.iter().zip(&b).any(|(a, b)| a.is_some() && a == b)
}
