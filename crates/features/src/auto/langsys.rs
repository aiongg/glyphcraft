//! The automatic Languagesystems prefix (M8.9, M8.32).
//!
//! Rows: `autoFeature.languageSystems`.
//!
//! The code is `languagesystem DFLT dflt;`, then, for each script the `locl` features name, a
//! blank line, `languagesystem <script> dflt;` and one line per language of that script, in the
//! order `locl` names them ([`super::locl_languages`]). That is the form of the reference's stored
//! code in the corpus: a Latin font without `locl` gets the `DFLT` line alone.
//!
//! A font with glyphs of one of the nine Indic scripts the Indic generators serve also gets that
//! script's group, in glyph order after the `locl` scripts: the newer tag (`dev2`) with its `locl`
//! languages, then the older tag (`deva`) with `dflt` alone. A shaper runs its Indic engine only
//! when the font registers features under one of the script's tags; under `DFLT` alone it applies
//! none of them. Both tags and their order follow fontTools' `ot_tags_from_script`, which the
//! kern and mark writers of ufo2ft and fontc use for the same scripts.
//!
//! A joining script other than Arabic gets its group for the same reason, `languagesystem syrc
//! dflt;` with the script's `locl` languages, when the font has a positional form Update writes a
//! rule for ([`super::joining`]).
//!
//! A font with letters of a script whose shaper positions text only under the script's own tag gets
//! that script's group too ([`super::script_names::own_gpos_tag`]): `languagesystem hebr dflt;`.
//! Under `DFLT` alone a shaper skips the whole of `GPOS` for Hebrew text. These groups, the
//! joining and the Indic ones share one order: that of the first glyph that calls for each. A
//! letter whose name feature code cannot hold counts too, after the others.
//!
//! Every other script the generated kerning brings a `GPOS` record for ([`super::kerned`]) gets its
//! group in the same order when the font also attaches marks or cursive letters, generated or by
//! hand: `languagesystem latn dflt;` for a Latin font with kerning and combining marks. Without the
//! line the record holds the kerning alone, and a shaper, which reads one record, attaches nothing in
//! that script. A script no encoded glyph calls for by itself comes after the others, in tag order.
//! Without kerning or without attachment there is no such group, as in the reference's stored code.
//!
//! The prefix depends on the `locl` code Update writes, so [`super::update`] computes it from its
//! merged list with [`code_for`]; the generator projects that list from the entries before Update.
//! It also depends on the substitutions of all the code, which tell the scripts of the kerned glyphs.

use glyphcraft_model::{Features, Snippet};

use super::indic::parse;
use super::joining::positional_script_tag;
use super::kerned::KernedScript;
use super::script_names::{character_script, own_gpos_tag, script_tag};
use super::{AutoContext, AutoEntry, AutoGlyph, Generator, locl_languages};
use crate::FeatureError;
use crate::lower::top_level;
use crate::source_map::EntryKind;

/// The prefix's name.
pub(super) const NAME: &str = "Languagesystems";

struct Languagesystems;

static LANGUAGESYSTEMS: Languagesystems = Languagesystems;

/// This module's generators.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    vec![&LANGUAGESYSTEMS]
}

/// A script or language tag: one to four letters, digits or spaces, starting with a letter or
/// digit. Anything else in the `locl` code is left out rather than copied into the prefix.
fn is_tag(tag: &str) -> bool {
    (1..=4).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The Indic scripts: glyph-database script name, glyph-name suffix, newer and older script tag.
static INDIC_TAGS: [(&str, &str, &str, &str); 9] = [
    ("devanagari", "deva", "dev2", "deva"),
    ("bengali", "beng", "bng2", "beng"),
    ("gurmukhi", "gurmukhi", "gur2", "guru"),
    ("gujarati", "gujarati", "gjr2", "gujr"),
    ("oriya", "oriya", "ory2", "orya"),
    ("tamil", "tamil", "tml2", "taml"),
    ("telugu", "telugu", "tel2", "telu"),
    ("kannada", "kannada", "knd2", "knda"),
    ("malayalam", "malayalam", "mlm2", "mlym"),
];

/// The (newer, older) tags of the Indic script of `glyph`: its effective script, else the script
/// its name spells (`ka-deva`), as the Indic generators read it.
fn indic_tags(glyph: &AutoGlyph) -> Option<(&'static str, &'static str)> {
    let found = match glyph.script.as_deref() {
        Some(script) => INDIC_TAGS.iter().find(|row| row.0 == script),
        None => parse(&glyph.name).and_then(|name| INDIC_TAGS.iter().find(|row| row.1 == name.script.suffix)),
    };
    found.map(|row| (row.2, row.3))
}

/// Whether an enabled prefix other than this one lists language systems: a font's own prefix, or
/// the one prefix a UFO's feature file is read as.
pub(super) fn declared_by_hand(features: &Features) -> bool {
    features.prefixes.iter().filter(|p| p.name != NAME && !p.disabled).any(|p| top_level(&p.code).languagesystem)
}

/// The prefix's code for the `locl` entries of `features`, the scripts of `cx`'s glyphs that a
/// shaper serves only under their own tag, and the kerned scripts of a font that attaches glyphs.
pub(super) fn code_for(features: &Features, cx: &AutoContext) -> String {
    let code = code_with(features, cx, &[]);
    let kerned = cx.source.as_ref().map(|source| source.kerned_scripts(features, &code)).unwrap_or_default();
    if kerned.is_empty() { code } else { code_with(features, cx, &kerned) }
}

fn code_with(features: &Features, cx: &AutoContext, kerned: &[KernedScript]) -> String {
    let pairs: Vec<(String, String)> = locl_languages(features).into_iter().filter(|(s, l)| is_tag(s) && is_tag(l)).collect();
    let mut code = String::from("languagesystem DFLT dflt;\n");
    for (_, language) in pairs.iter().filter(|(s, _)| s == "DFLT") {
        code.push_str(&format!("languagesystem DFLT {language};\n"));
    }
    let mut scripts: Vec<&str> = Vec::new();
    for (script, _) in &pairs {
        if script != "DFLT" && !scripts.contains(&script.as_str()) {
            scripts.push(script);
        }
    }
    // Each script a shaper serves under its own tag, and each kerned one, once, in the order of the
    // first glyph that calls for it: its tag and, for a script with two, the older one.
    let mut shaped: Vec<(String, Option<String>)> = Vec::new();
    let mut call = |tag: String, older: Option<String>| {
        if !shaped.iter().any(|(known, _)| *known == tag) {
            shaped.push((tag, older));
        }
    };
    for glyph in cx.glyphs() {
        if let Some((newer, older)) = indic_tags(glyph) {
            call(newer.to_string(), Some(older.to_string()));
        } else if let Some(tag) = positional_script_tag(cx, glyph).or_else(|| own_gpos_tag(glyph)) {
            call(tag, None);
        } else if !kerned.is_empty()
            && let Some(tag) = character_script(glyph).and_then(script_tag)
            && let Some(script) = kerned.iter().find(|script| script.tag == tag)
        {
            call(tag, script.older.clone());
        }
    }
    for tag in &cx.unwritable_gpos_tags {
        call(tag.clone(), None);
    }
    for script in kerned {
        call(script.tag.clone(), script.older.clone());
    }
    for (tag, _) in &shaped {
        if !scripts.contains(&tag.as_str()) {
            scripts.push(tag);
        }
    }
    for &script in &scripts {
        code.push_str(&format!("\nlanguagesystem {script} dflt;\n"));
        for (_, language) in pairs.iter().filter(|(s, _)| s == script) {
            code.push_str(&format!("languagesystem {script} {language};\n"));
        }
        // The older tag follows its newer one, unless locl gave it a group of its own.
        if let Some(older) = shaped.iter().find(|(tag, _)| tag == script).and_then(|(_, older)| older.as_deref())
            && !scripts.contains(&older)
        {
            code.push_str(&format!("languagesystem {older} dflt;\n"));
        }
    }
    code
}

impl Generator for Languagesystems {
    fn kind(&self) -> EntryKind {
        EntryKind::Prefix
    }

    fn names(&self) -> &'static [&'static str] {
        &[NAME]
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        // The locl entries as Update leaves them: automatic ones regenerated, a new one added.
        let mut locl = Vec::new();
        for generator in super::generators().into_iter().filter(|g| g.names().contains(&"locl")) {
            locl.extend(generator.generate(cx)?.into_iter().filter(|e| e.kind == EntryKind::Feature && e.name == "locl"));
        }
        let mut projected = Features::default();
        for s in cx.existing().features.iter().filter(|s| s.name == "locl") {
            let code = if s.automatic { locl.first().map_or("", |e| e.code.as_str()) } else { s.code.as_str() };
            projected.features.push(Snippet { code: code.to_string(), disabled: s.disabled, ..Snippet::default() });
        }
        if projected.features.is_empty()
            && let Some(e) = locl.first()
        {
            projected.features.push(Snippet { code: e.code.clone(), ..Snippet::default() });
        }
        for s in &mut projected.features {
            s.name = "locl".to_string();
        }
        let optional = declared_by_hand(cx.existing());
        Ok(vec![AutoEntry { kind: EntryKind::Prefix, name: NAME.to_string(), code: code_for(&projected, cx), optional }])
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// The prefix for a font of `glyphs`.
    fn code(features: &Features, glyphs: &[AutoGlyph]) -> String {
        code_for(features, &AutoContext::new(glyphs.to_vec(), Arc::new(Features::default())).unwrap())
    }

    fn locl(code: &str) -> Features {
        Features { features: vec![Snippet { name: "locl".into(), code: code.into(), ..Snippet::default() }], ..Features::default() }
    }

    #[test]
    fn languagesystems_list_the_locl_languages_by_script() {
        assert_eq!(code(&Features::default(), &[]), "languagesystem DFLT dflt;\n");
        let features = locl(
            "script latn;\nlanguage AZE CRT KAZ TAT TRK;\nlookup a { sub i by idotaccent; } a;\nlanguage ROM MOL;\n\
             script cyrl;\nlanguage BGR;\nsub be-cy by be-cy.loclBGR;\nscript latn;\nlanguage CAT;\nlanguage bad*;",
        );
        assert_eq!(
            code(&features, &[]),
            "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\nlanguagesystem latn AZE;\nlanguagesystem latn CRT;\n\
             languagesystem latn KAZ;\nlanguagesystem latn TAT;\nlanguagesystem latn TRK;\nlanguagesystem latn ROM;\n\
             languagesystem latn MOL;\nlanguagesystem latn CAT;\n\nlanguagesystem cyrl dflt;\nlanguagesystem cyrl BGR;\n"
        );
    }

    fn glyph(name: &str, script: Option<&str>) -> AutoGlyph {
        AutoGlyph { name: name.into(), script: script.map(Into::into), ..AutoGlyph::default() }
    }

    #[test]
    fn indic_glyphs_add_the_newer_then_the_older_script_tag() {
        let glyphs = [
            glyph("A", Some("latin")),
            glyph("ka-gujarati", Some("gujarati")),
            glyph("ka-deva", Some("devanagari")),
            glyph("kha-deva", None),
            glyph("xa-tamil", None),
            glyph("ka-beng", Some("latin")),
        ];
        // Latin glyphs add nothing; a name's script counts only when the glyph has none stored.
        assert_eq!(
            code(&Features::default(), &glyphs),
            "languagesystem DFLT dflt;\n\nlanguagesystem gjr2 dflt;\nlanguagesystem gujr dflt;\n\n\
             languagesystem dev2 dflt;\nlanguagesystem deva dflt;\n\nlanguagesystem tml2 dflt;\nlanguagesystem taml dflt;\n"
        );
        // locl's scripts come first; a newer tag locl names keeps its languages, and an older
        // tag locl names keeps its own group.
        let features = locl("script latn;\nlanguage TRK;\nscript dev2;\nlanguage MAR;\nscript tml2;\nlanguage TAM;\nscript taml;\nlanguage TAM;");
        let glyphs = [glyph("ka-tamil", Some("tamil")), glyph("ka-deva", Some("devanagari")), glyph("ka-telugu", Some("telugu"))];
        assert_eq!(
            code(&features, &glyphs),
            "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\nlanguagesystem latn TRK;\n\n\
             languagesystem dev2 dflt;\nlanguagesystem dev2 MAR;\nlanguagesystem deva dflt;\n\n\
             languagesystem tml2 dflt;\nlanguagesystem tml2 TAM;\n\nlanguagesystem taml dflt;\nlanguagesystem taml TAM;\n\n\
             languagesystem tel2 dflt;\nlanguagesystem telu dflt;\n"
        );
    }

    #[test]
    fn positional_forms_add_the_tag_of_their_joining_script() {
        let glyphs = [
            // Latin and Arabic forms add nothing, nor do Mongolian letters without forms.
            glyph("a", Some("latin")),
            glyph("a.fina", Some("latin")),
            glyph("beh-ar", Some("arabic")),
            glyph("beh-ar.init", Some("arabic")),
            glyph("a-mong", Some("mongolian")),
            glyph("ba-nko", Some("nko")),
            glyph("beth-syriac", Some("syriac")),
            glyph("beth-syriac.medi", Some("syriac")),
            glyph("ka-deva", Some("devanagari")),
            glyph("ba-nko.init", Some("nko")),
            glyph("ba-nko.fina", Some("nko")),
        ];
        assert_eq!(
            code(&Features::default(), &glyphs),
            "languagesystem DFLT dflt;\n\nlanguagesystem syrc dflt;\n\nlanguagesystem dev2 dflt;\nlanguagesystem deva dflt;\n\n\
             languagesystem nko dflt;\n"
        );
        // A script locl names keeps its place and its languages, and is not repeated.
        let features = locl("script syrc;\nlanguage SYR;\nscript latn;\nlanguage TRK;");
        assert_eq!(
            code(&features, &glyphs),
            "languagesystem DFLT dflt;\n\nlanguagesystem syrc dflt;\nlanguagesystem syrc SYR;\n\nlanguagesystem latn dflt;\n\
             languagesystem latn TRK;\n\nlanguagesystem dev2 dflt;\nlanguagesystem deva dflt;\n\nlanguagesystem nko dflt;\n"
        );
    }

    #[test]
    fn hebrew_letters_add_the_tag_their_shaper_asks_of_gpos() {
        let sorted = |name: &str, category: &str, script: Option<&str>| AutoGlyph { category: Some(category.into()), ..glyph(name, script) };
        let cp = |name: &str, cp: u32| AutoGlyph { codepoints: vec![cp], ..glyph(name, None) };
        let hebrew = "languagesystem DFLT dflt;\n\nlanguagesystem hebr dflt;\n";
        // By code point, by effective script, by name, and under a name no rule can hold.
        for letter in [cp("uni05D0", 0x05D0), sorted("alef", "Letter", Some("hebrew")), glyph("alef-hb.ss01", None), cp("uni05D0#0", 0x05D0)] {
            assert_eq!(code(&Features::default(), &[glyph("A", Some("latin")), letter.clone()]), hebrew, "{letter:?}");
        }
        // Points and punctuation alone are no text of the script; Arabic is positioned under DFLT.
        let none = [
            glyph("A", Some("latin")),
            sorted("patah-hb", "Mark", Some("hebrew")),
            sorted("maqaf-hb", "Punctuation", Some("hebrew")),
            cp("beh-ar", 0x0628),
        ];
        assert_eq!(code(&Features::default(), &none), "languagesystem DFLT dflt;\n");
        // The groups stand in the order of the first glyph that calls for each; locl's come first.
        let glyphs = [glyph("ka-deva", None), glyph("alef-hb", None), glyph("ka-tamil", None)];
        assert_eq!(
            code(&locl("script latn;\nlanguage TRK;"), &glyphs),
            "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\nlanguagesystem latn TRK;\n\n\
             languagesystem dev2 dflt;\nlanguagesystem deva dflt;\n\nlanguagesystem hebr dflt;\n\n\
             languagesystem tml2 dflt;\nlanguagesystem taml dflt;\n"
        );
        // A group locl gives the script keeps its languages and is not repeated.
        assert_eq!(
            code(&locl("script hebr;\nlanguage JII;"), &glyphs[1..2]),
            "languagesystem DFLT dflt;\n\nlanguagesystem hebr dflt;\nlanguagesystem hebr JII;\n"
        );
    }

    /// A second `languagesystem DFLT dflt;` behind that of an included file would stop every export.
    #[test]
    fn languages_of_an_included_file_are_not_added_again() {
        use crate::auto::update;
        let prefix = Snippet { code: "include(languages.fea);".into(), ..Snippet::default() };
        let features = Features { prefixes: vec![prefix], ..Features::default() };
        let cx = AutoContext::new(Vec::new(), Arc::new(features.clone())).unwrap();
        assert_eq!(update(&features, &cx).unwrap().features.prefixes.len(), 2);
        let cx = cx.with_included(vec![("languages.fea".into(), "languagesystem DFLT dflt;".into())]);
        assert_eq!(update(&features, &cx).unwrap().features.prefixes, features.prefixes);
    }
}
