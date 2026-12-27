//! Part of `cmd::attach_cap`: what more than one area uses of it.

use glyphcraft_model::attach::{self, CAP_PREFIX};
use glyphcraft_model::{Font, MAX_NAME_LEN, Shape};

use super::*;
use crate::params::Params;

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// Refuses `name` unless it is a cap glyph of `font` other than `host`.
pub fn check_cap_glyph(p: &Params, font: &Font, name: &str, host: &str) -> Result<()> {
    if !attach::is_cap_name(name) || name.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("`{name}` is not a cap glyph: a cap glyph's name starts with {CAP_PREFIX}")));
    }
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    }
    if name == host {
        return Err(p.bad(format!("a cap of `{name}` cannot be attached to `{name}` itself")));
    }
    Ok(())
}
