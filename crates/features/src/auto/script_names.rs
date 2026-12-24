//! The script a glyph belongs to, looked up in a short table of scripts, and the scripts a shaper
//! positions only under their own tag.
//!
//! Rows: `autoFeature.languageSystems`.

use super::AutoGlyph;
use crate::properties::{COMMON_SCRIPT, INHERITED_SCRIPT, ScriptCode, sc, script_to_ot_tags, unicode_script_extensions};

/// A script: its ISO 15924 code and, where the glyph database has the script, the database's
/// script id and the suffix of its glyph names (`a-mong`).
pub(super) struct NamedScript {
    code: ScriptCode,
    names: Option<(&'static str, &'static str)>,
}

pub(super) const fn named(code: &[u8; 4], id: &'static str, suffix: &'static str) -> NamedScript {
    NamedScript { code: sc(code), names: Some((id, suffix)) }
}

/// A script the glyph database lacks, known by code points alone.
pub(super) const fn unnamed(code: &[u8; 4]) -> NamedScript {
    NamedScript { code: sc(code), names: None }
}

/// The scripts whose shaper names the script tag `GPOS` must have: `gpos_tag` of the `OtShaper`
/// tables of harfrust 0.14 (`src/ot/shaper/`), as in HarfBuzz. For text of such a script, a font
/// without that tag has no `GPOS` at all: no marks attached and no kerning, whatever `DFLT` holds.
/// `check.layout.scriptWithoutLanguageSystem` keeps the same list by code point
/// (`crates/audit/src/checks/layout.rs`).
static OWN_GPOS_TAG: [NamedScript; 1] = [named(b"Hebr", "hebrew", "hb")];

/// The script of the first code point that belongs to one script only: the script a shaper sees
/// in the text. The tatweel and other shared characters say nothing.
pub(super) fn character_script(glyph: &AutoGlyph) -> Option<ScriptCode> {
    glyph.codepoints.iter().find_map(|&cp| {
        let mut scripts = unicode_script_extensions(cp);
        match (scripts.next(), scripts.next()) {
            (Some(only), None) if only != COMMON_SCRIPT && only != INHERITED_SCRIPT => Some(only),
            _ => None,
        }
    })
}

/// The script of `table` that `glyph` belongs to, if any: by its code points, else its effective
/// script, else the script its name spells (`beth-syriac`).
pub(super) fn script_among(glyph: &AutoGlyph, table: &[NamedScript]) -> Option<ScriptCode> {
    let found = if let Some(code) = character_script(glyph) {
        table.iter().find(|s| s.code == code)
    } else if let Some(id) = glyph.script.as_deref() {
        table.iter().find(|s| s.names.is_some_and(|(known, _)| known == id))
    } else {
        let base = glyph.name.split_once('.').map_or(glyph.name.as_str(), |(base, _)| base);
        let (_, suffix) = base.rsplit_once('-')?;
        table.iter().find(|s| s.names.is_some_and(|(_, known)| known == suffix))
    };
    found.map(|s| s.code)
}

/// The first OpenType tag of `script`, as feature code writes it (`nko`).
pub(super) fn script_tag(script: ScriptCode) -> Option<String> {
    script_to_ot_tags(&script).next().map(|tag| tag.to_string().trim_end().to_string())
}

/// The tag `GPOS` must have before a shaper positions text of `glyph`'s script, when `glyph` is
/// a letter of a script with such a shaper (`alef-hb` gives `hebr`). A glyph whose category is
/// unknown counts as a letter.
pub(super) fn own_gpos_tag(glyph: &AutoGlyph) -> Option<String> {
    if glyph.category.as_deref().is_some_and(|category| category != "Letter") {
        return None;
    }
    script_among(glyph, &OWN_GPOS_TAG).and_then(script_tag)
}
