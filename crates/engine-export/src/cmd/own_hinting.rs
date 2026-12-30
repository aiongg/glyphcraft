//! The glyphs whose own hinting the fonts of an export don't keep: the TrueType programs that came with an opened font or
//! were written as assembly, and the PostScript hints that came with an opened font.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_hinting::imported::{ImportedProgram, imported_program};
use glyphcraft_hinting::ps::has_ps_hints;
use glyphcraft_model::{Font, SourceFormat};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct OwnHinting {
    lost: BTreeSet<String>,
    replaced: BTreeSet<String>,
}

impl OwnHinting {
    /// Adds what fonts of TrueType or PostScript outlines, autohinted or not, make of the hinting of `glyphs`.
    pub(super) fn add(&mut self, font: &Font, glyphs: &HashSet<String>, truetype: bool, autohint: bool) {
        let Ok(master) = font.default_master() else { return };
        let opened = font.source.format == SourceFormat::Binary;
        for name in glyphs {
            let Some(layer) = font.glyph(name).and_then(|glyph| glyph.layer(&master.id)) else { continue };
            let program = imported_program(layer);
            let ps = opened && has_ps_hints(layer);
            if program == ImportedProgram::Absent && !ps {
                continue;
            }
            // PostScript fonts keep PostScript hints also when the rest is autohinted.
            let kept = if truetype { matches!(program, ImportedProgram::Current(_)) && !autohint } else { ps };
            if kept {
                continue;
            }
            if autohint { &mut self.replaced } else { &mut self.lost }.insert(name.clone());
        }
    }

    /// `{lost: [glyph], replaced: [glyph]}`, a glyph that one font loses all of under `lost`.
    pub(super) fn json(&self) -> Value {
        json!({ "lost": self.lost, "replaced": self.replaced.difference(&self.lost).collect::<Vec<_>>() })
    }
}
