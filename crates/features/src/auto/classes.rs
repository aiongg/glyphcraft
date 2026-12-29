//! The automatic classes (M8.9).
//!
//! Rows: `autoClass.general`, `fontInfo.features.optionalAutomatic`.
//!
//! The ready-made classes, each one glyph name per line in glyph order, the form of the reference's stored code in the
//! corpus. The names are those of the reference's menu:
//!
//! | Class | Members |
//! |---|---|
//! | `Uppercase` | letters whose subcategory is `Uppercase` |
//! | `Lowercase` | letters whose subcategory is `Lowercase` |
//! | `AllLetters` | every letter |
//! | `All` | every exporting glyph but `.notdef` and `.null` |
//! | `SmallCaps` | letters drawn as small capitals |
//! | `Figures` | the figures in all their forms, without raised ones and fractions |
//! | `Punctuation` | punctuation marks |
//! | `LatinLetters`, `GreekLetters`, `CyrillicLetters`, `HebrewLetters`, … | the letters of one script |
//! | `WordLetters` | what a word is made of: every letter and the figures, without raised ones and fractions |
//! | `InsideWord` | the same with the signs that stand between two letters of a word: the apostrophe and the middle dot |
//! | `ArabicLetters` | the letters of the Arabic script, with their joining forms, other forms and ligatures |
//! | `DevaFullforms` | Devanagari consonants, nukta forms and conjuncts with their inherent vowel |
//! | `DevaHalfforms` | the half forms of them |
//! | `DevaIMatras` | the vowel sign i and its widths (`iMatra-deva.01`) |
//! | `DevaIMatraRephs`, `DevaIMatraAnusvaras`, `DevaIMatraRephAnusvaras`, `DevaIMatraCandraBindus` | the ligatures of the vowel sign i with these signs (`iMatra_reph_anusvara-deva`), and their widths |
//! | `CombiningMarks` | marks set over, under or through a letter: not the spacing accents |
//! | `CombiningTopAccents` | those of them above a letter ([`is_top_accent`]) |
//! | `CombiningNonTopAccents` | the rest of them |
//!
//! `WordLetters` and `InsideWord` are ours: rules for the start and end of a word name them ([`crate::rules::words`]).
//!
//! All are optional: Update refreshes them when the font has them and never adds them. The
//! handbook names only `All` as optional; the corpus has capitals and lowercase letters without
//! the matching classes in sources the reference last updated, so the others are treated alike.

use glyphcraft_model::MAX_NAME_LEN;
use icu_properties::CodePointMapData;
use icu_properties::props::CanonicalCombiningClass;

use super::ccmp::is_top_mark;
use super::indic::{full_form, parse};
use super::indic_positional::is_base;
use super::{AutoContext, AutoEntry, AutoGlyph, Generator, MAX_GENERATED_BYTES};
use crate::FeatureError;
use crate::rules::words::{INSIDE, LETTERS};
use crate::source_map::EntryKind;

struct Class {
    names: &'static [&'static str],
    member: fn(&AutoContext, &AutoGlyph) -> bool,
}

static UPPERCASE: Class = Class { names: &["Uppercase"], member: |_, g| in_uppercase(g) };
static LOWERCASE: Class = Class { names: &["Lowercase"], member: |_, g| is_letter(g) && sub_is(g, "Lowercase") };
static ALL_LETTERS: Class = Class { names: &["AllLetters"], member: |_, g| is_letter(g) };
static WORD_LETTERS: Class = Class { names: &[LETTERS], member: |_, g| in_word(g) };
static INSIDE_WORD: Class = Class { names: &[INSIDE], member: |cx, g| in_word(g) || joins_letters(cx, g) };
static ALL: Class = Class { names: &["All"], member: |_, g| !matches!(g.name.as_str(), ".notdef" | ".null") };
static FIGURES: Class = Class { names: &["Figures"], member: |_, g| is_figure(g) };
static PUNCTUATION: Class = Class { names: &["Punctuation"], member: |_, g| g.category.as_deref() == Some("Punctuation") };
static SMALL_CAPS: Class = Class { names: &["SmallCaps"], member: |_, g| is_small_cap(g) };
static LATIN: Class = Class { names: &["LatinLetters"], member: |_, g| is_letter_of(g, "latin") };
static GREEK: Class = Class { names: &["GreekLetters"], member: |_, g| is_letter_of(g, "greek") };
static CYRILLIC: Class = Class { names: &["CyrillicLetters"], member: |_, g| is_letter_of(g, "cyrillic") };
static ARMENIAN: Class = Class { names: &["ArmenianLetters"], member: |_, g| is_letter_of(g, "armenian") };
static GEORGIAN: Class = Class { names: &["GeorgianLetters"], member: |_, g| is_letter_of(g, "georgian") };
static HEBREW: Class = Class { names: &["HebrewLetters"], member: |_, g| is_letter_of(g, "hebrew") };
static DEVANAGARI_LETTERS: Class = Class { names: &["DevanagariLetters"], member: |_, g| is_letter_of(g, "devanagari") };
static BENGALI: Class = Class { names: &["BengaliLetters"], member: |_, g| is_letter_of(g, "bengali") };
static TAMIL: Class = Class { names: &["TamilLetters"], member: |_, g| is_letter_of(g, "tamil") };
static THAI: Class = Class { names: &["ThaiLetters"], member: |_, g| is_letter_of(g, "thai") };
static ARABIC: Class = Class { names: &["ArabicLetters"], member: |_, g| is_letter(g) && g.script.as_deref() == Some("arabic") };
static DEVA_FULL: Class = Class { names: &["DevaFullforms"], member: |_, g| is_full_form(g) };
static DEVA_HALF: Class = Class { names: &["DevaHalfforms"], member: is_half_form };
static I_MATRAS: Class = Class { names: &["DevaIMatras"], member: |_, g| is_i_matra_with(g, &[]) };
static I_MATRA_REPHS: Class = Class { names: &["DevaIMatraRephs"], member: |_, g| is_i_matra_with(g, &["reph"]) };
static I_MATRA_ANUSVARAS: Class = Class { names: &["DevaIMatraAnusvaras"], member: |_, g| is_i_matra_with(g, &["anusvara"]) };
static I_MATRA_REPH_ANUSVARAS: Class = Class { names: &["DevaIMatraRephAnusvaras"], member: |_, g| is_i_matra_with(g, &["anusvara", "reph"]) };
static I_MATRA_CANDRA_BINDUS: Class = Class { names: &["DevaIMatraCandraBindus"], member: |_, g| is_i_matra_with(g, &["candraBindu"]) };
static MARKS: Class = Class { names: &["CombiningMarks"], member: |_, g| is_combining(g) };
static TOP_ACCENTS: Class = Class { names: &["CombiningTopAccents"], member: |cx, g| is_combining(g) && is_top_accent(cx, g) };
static OTHER_ACCENTS: Class = Class { names: &["CombiningNonTopAccents"], member: |cx, g| is_combining(g) && !is_top_accent(cx, g) };

/// In the order they are offered.
static CLASSES: [&Class; 30] = [
    &ALL,
    &ALL_LETTERS,
    &UPPERCASE,
    &LOWERCASE,
    &SMALL_CAPS,
    &FIGURES,
    &PUNCTUATION,
    &LATIN,
    &GREEK,
    &CYRILLIC,
    &ARMENIAN,
    &GEORGIAN,
    &HEBREW,
    &ARABIC,
    &DEVANAGARI_LETTERS,
    &BENGALI,
    &TAMIL,
    &THAI,
    &DEVA_FULL,
    &DEVA_HALF,
    &I_MATRAS,
    &I_MATRA_REPHS,
    &I_MATRA_ANUSVARAS,
    &I_MATRA_REPH_ANUSVARAS,
    &I_MATRA_CANDRA_BINDUS,
    &MARKS,
    &TOP_ACCENTS,
    &OTHER_ACCENTS,
    &WORD_LETTERS,
    &INSIDE_WORD,
];

/// This module's generators.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    CLASSES.iter().map(|class| *class as &dyn Generator).collect()
}

/// Whether the `Uppercase` class has members, so that Update keeps an automatic one.
pub(super) fn has_uppercase(cx: &AutoContext) -> bool {
    cx.glyphs().iter().any(in_uppercase)
}

/// Whether the automatic `Uppercase` class holds `g`.
pub(super) fn in_uppercase(g: &AutoGlyph) -> bool {
    is_letter(g) && sub_is(g, "Uppercase")
}

fn is_letter(g: &AutoGlyph) -> bool {
    g.category.as_deref() == Some("Letter")
}

/// Whether `g` is a letter or a figure of a word.
fn in_word(g: &AutoGlyph) -> bool {
    is_letter(g) || is_figure(g)
}

/// A figure in any of its forms. The raised figures and fractions have another subcategory.
fn is_figure(g: &AutoGlyph) -> bool {
    g.category.as_deref() == Some("Number") && sub_is(g, "Decimal Digit") && !g.codepoints.iter().any(is_raised)
}

fn is_small_cap(g: &AutoGlyph) -> bool {
    is_letter(g) && (sub_is(g, "Smallcaps") || g.name.split('.').skip(1).any(|ending| matches!(ending, "sc" | "smcp" | "c2sc" | "small")))
}

fn is_letter_of(g: &AutoGlyph, script: &str) -> bool {
    is_letter(g) && g.script.as_deref() == Some(script)
}

/// A superscript or subscript: the glyph database counts those it has no entry for as plain figures.
fn is_raised(cp: &u32) -> bool {
    matches!(cp, 0xB2 | 0xB3 | 0xB9 | 0x2070..=0x209F)
}

/// Whether `g` is an apostrophe or a middle dot, or another form of one (`quoteright.case`).
fn joins_letters(cx: &AutoContext, g: &AutoGlyph) -> bool {
    let is = |g: &AutoGlyph| g.codepoints.iter().any(|c| matches!(c, 0x27 | 0xB7 | 0x2019));
    let stem = g.name.split('.').next().unwrap_or_default();
    is(g) || g.codepoints.is_empty() && !stem.is_empty() && cx.glyph(stem).is_some_and(is)
}

fn sub_is(g: &AutoGlyph, sub: &str) -> bool {
    g.sub_category.as_deref() == Some(sub)
}

const DEVANAGARI: &str = "deva";

/// By its name, or by its character where the font names its glyphs in another way.
fn is_full_form(g: &AutoGlyph) -> bool {
    let consonant = |cp: &u32| matches!(cp, 0x915..=0x939 | 0x958..=0x95F | 0x978..=0x97F);
    g.codepoints.iter().any(consonant) || is_letter(g) && parse(&g.name).is_some_and(|n| n.script.suffix == DEVANAGARI && is_base(g, &n))
}

fn is_half_form(cx: &AutoContext, g: &AutoGlyph) -> bool {
    let by_name = || parse(&g.name).is_some_and(|n| n.script.suffix == DEVANAGARI && full_form(cx, &n).is_some());
    is_letter(g) && (sub_is(g, "Halfform") && g.script.as_deref() == Some("devanagari") || by_name())
}

/// Whether `g` is the vowel sign i joined with just the signs `with`, given in alphabetical order.
fn is_i_matra_with(g: &AutoGlyph, with: &[&str]) -> bool {
    let Some(n) = parse(&g.name).filter(|n| n.script.suffix == DEVANAGARI) else { return false };
    let mut parts = n.stem.split('_');
    if parts.next() != Some("iMatra") {
        return false;
    }
    let mut signs: Vec<&str> = parts.collect();
    signs.sort_unstable();
    signs == with
}

/// Whether `g` is set on a letter. The spacing accents and the vowel signs that stand beside a letter are marks too.
fn is_combining(g: &AutoGlyph) -> bool {
    g.category.as_deref() == Some("Mark") && (sub_is(g, "Nonspacing") || sub_is(g, "Enclosing") || is_top_mark(g))
}

/// Whether the mark `g` stands above a letter. Its character says so, or that of the mark it is a form of
/// (`acutecomb.case`) or of one of the marks it joins (`brevecomb_acutecomb`). Unicode gives the marks of some scripts a
/// number of their own instead of a place (Arabic, Hebrew, the Indic scripts): for those, and for a mark without a character,
/// the anchor `_top` decides.
fn is_top_accent(cx: &AutoContext, g: &AutoGlyph) -> bool {
    if let Some(top) = place_of_character(g) {
        return top;
    }
    let stem = g.name.split('.').next().unwrap_or_default();
    if g.codepoints.is_empty() && !stem.is_empty() && stem.len() <= MAX_NAME_LEN {
        let of: Vec<bool> = stem.split('_').filter_map(|part| cx.glyph(part)).filter_map(place_of_character).collect();
        if !of.is_empty() {
            return of.contains(&true);
        }
    }
    cx.shape(&g.name).is_some_and(|shape| shape.anchors.iter().any(|anchor| anchor.name == "_top"))
}

/// Whether the character of the mark `g` is one above (`true`) or below, through or beside a letter (`false`); `None` where it says
/// neither.
fn place_of_character(g: &AutoGlyph) -> Option<bool> {
    use CanonicalCombiningClass as Ccc;
    let ccc = CodePointMapData::<Ccc>::new().get32(*g.codepoints.first()?);
    if ccc == Ccc::Above || ccc == Ccc::DoubleAbove {
        return Some(true);
    }
    let elsewhere = [
        Ccc::Overlay,
        Ccc::AttachedBelow,
        Ccc::AttachedAboveRight,
        Ccc::BelowLeft,
        Ccc::Below,
        Ccc::BelowRight,
        Ccc::AboveRight,
        Ccc::DoubleBelow,
        Ccc::IotaSubscript,
    ];
    elsewhere.contains(&ccc).then_some(false)
}

impl Generator for Class {
    fn kind(&self) -> EntryKind {
        EntryKind::Class
    }

    fn names(&self) -> &'static [&'static str] {
        self.names
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let Some(name) = self.names.first() else { return Ok(Vec::new()) };
        let mut code = String::new();
        for g in cx.glyphs().iter().filter(|g| (self.member)(cx, g)) {
            if code.len() + g.name.len() + 1 > MAX_GENERATED_BYTES {
                return Err(FeatureError::Limit { what: "bytes in one generated entry", limit: MAX_GENERATED_BYTES });
            }
            code.push_str(&g.name);
            code.push('\n');
        }
        if code.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![AutoEntry { kind: EntryKind::Class, name: (*name).to_string(), code, optional: true }])
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::Features;

    use super::*;

    fn letter(name: &str, sub: &str) -> AutoGlyph {
        AutoGlyph { name: name.into(), category: Some("Letter".into()), sub_category: Some(sub.into()), ..AutoGlyph::default() }
    }

    #[test]
    fn classes_list_their_members_one_per_line_in_glyph_order() {
        let glyphs = vec![
            letter("B", "Uppercase"),
            letter("a", "Lowercase"),
            AutoGlyph { name: "zero".into(), category: Some("Number".into()), ..AutoGlyph::default() },
            letter("A", "Uppercase"),
            AutoGlyph { name: ".notdef".into(), ..AutoGlyph::default() },
        ];
        let cx = AutoContext::new(glyphs, Arc::new(Features::default())).unwrap();
        let code = |c: &Class| c.generate(&cx).unwrap().first().map(|e| (e.code.clone(), e.optional));
        assert_eq!(code(&UPPERCASE), Some(("B\nA\n".into(), true)));
        assert_eq!(code(&LOWERCASE), Some(("a\n".into(), true)));
        assert_eq!(code(&ALL_LETTERS), Some(("B\na\nA\n".into(), true)));
        assert_eq!(code(&ALL), Some(("B\na\nzero\nA\n".into(), true)));
        let empty = AutoContext::new(vec![letter("a", "Lowercase")], Arc::new(Features::default())).unwrap();
        assert!(UPPERCASE.generate(&empty).unwrap().is_empty());
    }

    #[test]
    fn classes_by_script_and_kind_of_mark() {
        let glyph = |name: &str, category: &str, sub: &str, script: &str, cp: Option<u32>| AutoGlyph {
            name: name.into(),
            codepoints: cp.into_iter().collect(),
            category: Some(category.into()),
            sub_category: (!sub.is_empty()).then(|| sub.to_string()),
            script: (!script.is_empty()).then(|| script.to_string()),
        };
        let deva = |name: &str, sub: &str, cp: Option<u32>| glyph(name, "Letter", sub, "devanagari", cp);
        let mark = |name: &str, cp: Option<u32>| glyph(name, "Mark", "Nonspacing", "", cp);
        let glyphs = vec![
            glyph("beh-ar", "Letter", "", "arabic", Some(0x628)),
            glyph("beh-ar.init", "Letter", "", "arabic", None),
            glyph("one-ar", "Number", "", "arabic", Some(0x661)),
            deva("a-deva", "Matra", Some(0x905)),
            deva("ka-deva", "", Some(0x915)),
            deva("k_ssa-deva", "Ligature", None),
            deva("k-deva", "Halfform", None),
            deva("k_ss-deva", "Ligature", None),
            deva("iMatra-deva", "Matra", Some(0x93F)),
            deva("iMatra-deva.01", "Matra", None),
            deva("iMatra_reph-deva", "Matra", None),
            deva("iMatra_reph_anusvara-deva.01", "Matra", None),
            glyph("acute", "Mark", "Spacing", "", Some(0xB4)),
            mark("acutecomb", Some(0x301)),
            mark("acutecomb.case", None),
            mark("brevecomb_acutecomb", None),
            mark("dotbelowcomb", Some(0x323)),
            mark("dotbelowcomb.case", None),
            mark("fatha-ar", Some(0x64E)),
            mark("kasra-ar", Some(0x650)),
        ];
        let anchor = |glyph: &str, name: &str| {
            let anchors = vec![super::super::AutoAnchor { name: name.into(), x: 0.0 }];
            (glyph.to_string(), super::super::AutoShape { anchors, ..Default::default() })
        };
        let cx = AutoContext::new(glyphs, Arc::new(Features::default())).unwrap();
        let cx = cx.with_shapes([anchor("fatha-ar", "_top"), anchor("kasra-ar", "_bottom")]);
        let code = |c: &Class| c.generate(&cx).unwrap().first().map(|e| e.code.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        assert_eq!(code(&ARABIC), "beh-ar beh-ar.init");
        assert_eq!(code(&DEVA_FULL), "ka-deva k_ssa-deva");
        assert_eq!(code(&DEVA_HALF), "k-deva k_ss-deva");
        assert_eq!(code(&I_MATRAS), "iMatra-deva iMatra-deva.01");
        assert_eq!(code(&I_MATRA_REPHS), "iMatra_reph-deva");
        assert_eq!(code(&I_MATRA_REPH_ANUSVARAS), "iMatra_reph_anusvara-deva.01");
        assert_eq!(code(&TOP_ACCENTS), "acutecomb acutecomb.case brevecomb_acutecomb fatha-ar");
        assert_eq!(code(&OTHER_ACCENTS), "dotbelowcomb dotbelowcomb.case kasra-ar");
        assert_eq!(code(&MARKS), format!("{} fatha-ar kasra-ar", "acutecomb acutecomb.case brevecomb_acutecomb dotbelowcomb dotbelowcomb.case"));
    }
}
