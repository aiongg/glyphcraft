//! Part of `cmd::attach_segment`: what more than one area uses of it.

use glyphcraft_model::attach::{self, Attachment, BRUSH_PREFIX, SEGMENT_PREFIX, SegmentHint};
use glyphcraft_model::{Font, Hint, MAX_NAME_LEN, Shape};

use super::attachment_match::Attached;
use super::*;
use crate::params::Params;

// ── The two kinds ───────────────────────────────────────────────────────────────────────────────

/// What differs between segment components and brushes.
#[derive(Clone, Copy)]
pub struct Kind {
    pub brush: bool,
}

pub const SEGMENT: Kind = Kind { brush: false };
pub const BRUSH: Kind = Kind { brush: true };

impl Kind {
    /// The parameter and result key listing hint indices.
    pub fn list_key(self) -> &'static str {
        if self.brush { "brushes" } else { "segmentComponents" }
    }

    /// The parameter naming the glyph.
    pub fn glyph_key(self) -> &'static str {
        if self.brush { "brush" } else { "segmentGlyph" }
    }

    pub fn noun(self) -> &'static str {
        if self.brush { "brush" } else { "segment component" }
    }

    pub fn attached(self) -> Attached {
        if self.brush { Attached::Brush } else { Attached::Segment }
    }

    fn glyph_noun(self) -> &'static str {
        if self.brush { "brush glyph" } else { "segment glyph" }
    }

    fn prefix(self) -> &'static str {
        if self.brush { BRUSH_PREFIX } else { SEGMENT_PREFIX }
    }

    pub fn is(self, hint: &Hint) -> bool {
        if self.brush { attach::is_brush(hint) } else { attach::is_segment(hint) }
    }

    fn is_name(self, name: &str) -> bool {
        if self.brush { attach::is_brush_name(name) } else { attach::is_segment_name(name) }
    }

    pub fn hint(self, s: SegmentHint) -> Hint {
        if self.brush { Attachment::Brush(s).to_hint() } else { Attachment::Segment(s).to_hint() }
    }

    /// The segment (path, file-order end node) of each hint of this kind; `None` for others.
    pub fn targets(self, hints: &[Hint]) -> Vec<Option<(usize, usize)>> {
        hints.iter().map(|h| if self.is(h) { attach::segment_hint(h).ok().flatten().map(|s| (s.shape, s.node)) } else { None }).collect()
    }
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// Refuses `name` unless it is a glyph of `kind` in `font` other than `host`.
pub fn check_glyph(p: &Params, font: &Font, kind: Kind, name: &str, host: &str) -> Result<()> {
    if !kind.is_name(name) || name.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("`{name}` is not a {}: its name starts with {}", kind.glyph_noun(), kind.prefix())));
    }
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    }
    if name == host {
        return Err(p.bad(format!("`{name}` cannot be attached to `{name}` itself")));
    }
    Ok(())
}
