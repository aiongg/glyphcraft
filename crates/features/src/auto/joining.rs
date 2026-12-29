//! The scripts whose letters join, for the positional features and the ligatures of their
//! forms.
//!
//! Rows: `autoFeature.languageSystems`, `isol`, `init`, `medi`, `med2`, `fina`, `fin2`, `fin3`.
//!
//! These are the scripts a shaper gives an initial, medial or final form by the neighbours of
//! each letter (HarfBuzz's list of scripts with joining data). For all but Arabic it does so only
//! when the font registers features under the script's own tag; with `DFLT` alone it treats the
//! text as a script without joining and applies none of the positional features.

use icu_properties::CodePointMapData;
use icu_properties::props::JoiningType;

use super::script_names::{NamedScript, named, script_among, script_tag, unnamed};
use super::suffix::base_of;
use super::{AutoContext, AutoGlyph};
use crate::properties::{ScriptCode, sc};

/// The name suffixes of the positional forms Update writes a feature for.
pub const POSITIONAL_SUFFIXES: [&str; 7] = ["isol", "init", "medi", "med2", "fina", "fin2", "fin3"];

/// The Syriac alaph, whose form depends on the letter before it.
const ALAPH: u32 = 0x0710;

const ARABIC: ScriptCode = sc(b"Arab");

static JOINING: [NamedScript; 13] = [
    named(b"Arab", "arabic", "ar"),
    named(b"Syrc", "syriac", "syriac"),
    named(b"Nkoo", "nko", "nko"),
    named(b"Mong", "mongolian", "mong"),
    named(b"Mand", "mandaic", "mandaic"),
    named(b"Adlm", "adlam", "adlam"),
    named(b"Chrs", "chorasmian", "chor"),
    unnamed(b"Mani"),
    unnamed(b"Ougr"),
    unnamed(b"Phag"),
    unnamed(b"Phlp"),
    unnamed(b"Rohg"),
    unnamed(b"Sogd"),
];

/// The suffixes of the forms the letter `code` takes in a word besides the one that stands alone, by its joining type in
/// Unicode; none for a letter that does not join, and for a mark.
pub fn positional_forms(code: u32) -> &'static [&'static str] {
    if code == ALAPH {
        return &["med2", "fina", "fin2", "fin3"];
    }
    let joining = CodePointMapData::<JoiningType>::new().get32(code);
    if joining == JoiningType::DualJoining {
        &["init", "medi", "fina"]
    } else if joining == JoiningType::RightJoining {
        &["fina"]
    } else if joining == JoiningType::LeftJoining {
        &["init"]
    } else {
        &[]
    }
}

/// The joining script `glyph` belongs to, if any ([`script_among`]).
pub(super) fn joining_script(glyph: &AutoGlyph) -> Option<ScriptCode> {
    script_among(glyph, &JOINING)
}

/// The OpenType script tag a shaper needs before it applies the feature Update writes for the
/// positional form `glyph` (`beth-syriac.init` gives `syrc`). `None` for a glyph that is no such
/// form of a glyph of the font, for scripts that do not join, and for Arabic, which shapes under
/// `DFLT` too.
pub(super) fn positional_script_tag(cx: &AutoContext, glyph: &AutoGlyph) -> Option<String> {
    let base = POSITIONAL_SUFFIXES.iter().find_map(|suffix| base_of(&glyph.name, suffix))?;
    let base = cx.glyph(base)?;
    // An alternate (`ba.ss01` of `ba.ss01.init`) has no code point; its root may have one.
    let root = || base.name.split_once('.').and_then(|(root, _)| cx.glyph(root));
    let script = joining_script(base).or_else(|| root().and_then(joining_script))?;
    if script == ARABIC {
        return None;
    }
    script_tag(script)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::Features;

    use super::*;

    fn glyph(name: &str, codepoints: &[u32], script: Option<&str>) -> AutoGlyph {
        AutoGlyph { name: name.into(), codepoints: codepoints.to_vec(), script: script.map(Into::into), ..AutoGlyph::default() }
    }

    #[test]
    fn the_code_point_decides_the_script_then_the_effective_script_then_the_name() {
        let script = |g: AutoGlyph| joining_script(&g).map(|s| s.as_str().to_string());
        assert_eq!(script(glyph("ba-nko", &[0x07D3], Some("syriac"))).as_deref(), Some("Nkoo"));
        assert_eq!(script(glyph("ba-nko", &[0x41], Some("nko"))), None, "a Latin code point");
        // The tatweel is shared by several scripts, so the stored script decides.
        assert_eq!(script(glyph("kashida-ar", &[0x0640], Some("mandaic"))).as_deref(), Some("Mand"));
        assert_eq!(script(glyph("a-mong.alt", &[], None)).as_deref(), Some("Mong"));
        assert_eq!(script(glyph("a-mong", &[], Some("latin"))), None, "a stored script beats the name");
        assert_eq!(script(glyph("ba", &[], None)), None);
    }

    #[test]
    fn every_joining_script_but_arabic_gives_the_tag_of_its_forms() {
        for (cp, tag) in [
            (0x0628, None),
            (0x0712, Some("syrc")),
            (0x07D3, Some("nko")),
            (0x1820, Some("mong")),
            (0x0841, Some("mand")),
            (0x1E926, Some("adlm")),
            (0x10FB2, Some("chrs")),
            (0x10AC0, Some("mani")),
            (0x10F71, Some("ougr")),
            (0xA841, Some("phag")),
            (0x10B81, Some("phlp")),
            (0x10D01, Some("rohg")),
            (0x10F31, Some("sogd")),
            (0x0061, None),
        ] {
            let forms = [glyph("x", &[cp], None), glyph("x.fina", &[], None), glyph("x.ss01", &[], None), glyph("x.ss01.init", &[], None)];
            let cx = AutoContext::new(forms.to_vec(), Arc::new(Features::default())).unwrap();
            let tags: Vec<Option<String>> = cx.glyphs().iter().map(|g| positional_script_tag(&cx, g)).collect();
            let tag = tag.map(str::to_string);
            assert_eq!(tags, [None, tag.clone(), None, tag], "U+{cp:04X}");
        }
        // No rule is written for a form whose base the font lacks, so it calls for no tag.
        let cx = AutoContext::new(vec![glyph("beth-syriac.init", &[], Some("syriac"))], Arc::new(Features::default())).unwrap();
        assert_eq!(cx.glyphs().first().and_then(|g| positional_script_tag(&cx, g)), None);
    }
}
