//! Glyph composition and decomposition (M8.13).
//!
//! Rows: `autoFeature.ccmp`, `anchors.ccmpAlongsideMark`.
//!
//! The Latin ccmp in the form the reference stores it (the corpus's automatic ccmp entries):
//!
//! 0. `ccmp_letters_1`, before the others and ours, as the reference writes none: a letter and the marks after it become the
//!    glyph named after them (`sub a verticallineabovecomb by a_verticallineabovecomb;`), the longest first. It comes before
//!    the dotless lookup, so that `i` still is `i`. A name with an ending gets no rule: the feature of the ending leads to it.
//! 1. `ccmp_DFLT_n` with `lookupflag 0;`: ligatures of stacked marks
//!    (`sub brevecomb acutecomb by brevecomb_acutecomb;`), for every glyph whose name joins mark
//!    glyphs of the font with underscores, in glyph order.
//! 2. `ccmp_DFLT_n`: the dotless lookup. `@CombiningTopAccents` holds the font's marks whose code
//!    point is a mark above (canonical combining class 230), sorted by name; it is the lookup's
//!    mark filtering set, and `i` and `j` become `idotless` and `jdotless` before one of them. The
//!    four letters are found by their characters, whatever the font calls them.
//! 3. `ccmp_DFLT_n`: what the reference's form leaves with a dot, in a lookup of ours.
//!    `@MarksAbove` holds the same marks and the mark ligatures of the first lookup with a mark
//!    above in them. Before one of them every other letter Unicode calls soft-dotted loses its
//!    dot: it becomes a dotless form of its own (`istroke.dotless`), or the dotless letter it
//!    shares its drawing with (Cyrillic `і` and `ј`), or the dotless `i` and the mark it is made
//!    of (`į`), where that mark attaches to the dotless `i`. With mark ligatures `i` and `j` are
//!    in it as well.
//! 4. `ccmp_latn_1`: the Latin compatibility ligatures (`fi`, the `lj` and `dž` digraphs) split
//!    into their letters, registered for `latn` after the lookups.
//!
//! A lookup or a class whose name code written by hand in the font uses gets the next free number: the compiler refuses a
//! second lookup of one name, and a second class of one name would change what the code after it means.
//!
//! Scripts other than Latin get no lookups of the reference's form: no source shows it. The letters with marks of the Indic
//! and the joining scripts are left to the features of those scripts.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::Features;
use icu_properties::props::{CanonicalCombiningClass, SoftDotted};
use icu_properties::{CodePointMapData, CodePointSetData};

use super::joining::joining_script;
use super::{AutoContext, AutoEntry, AutoGlyph, Generator, MAX_GENERATED_BYTES, indic};
use crate::FeatureError;
use crate::source_map::EntryKind;

/// Most glyphs one ligature name may join; longer names are not mark ligatures.
const MAX_LIGATURE_PARTS: usize = 64;

const I: u32 = 0x69;
const J: u32 = 0x6A;

/// Soft-dotted letters and the dotless letter drawn as they are without the dot.
const DOTLESS: [(u32, u32); 7] = [
    (I, 0x131),
    (J, 0x237),
    // Greek yot, Cyrillic i and je.
    (0x3F3, 0x237),
    (0x456, 0x131),
    (0x458, 0x237),
    // The mathematical italic i and j.
    (0x1D456, 0x1D6A4),
    (0x1D457, 0x1D6A5),
];

/// Soft-dotted letters made of `i` and a mark, with the mark: ogonek, dot below, tilde below.
const MADE_OF_I: [(u32, u32); 3] = [(0x12F, 0x328), (0x1ECB, 0x323), (0x1E2D, 0x330)];

/// The names a glyph without a character is known by.
const NAMES: [(u32, &str); 8] =
    [(I, "i"), (J, "j"), (0x131, "idotless"), (0x131, "dotlessi"), (0x131, "uni0131"), (0x237, "jdotless"), (0x237, "dotlessj"), (0x237, "uni0237")];

/// The classes of the marks above: without and with the mark ligatures.
const TOP_ACCENTS: &str = "CombiningTopAccents";
const MARKS_ABOVE: &str = "MarksAbove";

/// The ligatures the Latin lookup splits, in the reference's order, with their letters.
const DECOMPOSED: [(&str, &[&str]); 11] = [
    ("fi", &["f", "i"]),
    ("fl", &["f", "l"]),
    ("lj", &["l", "j"]),
    ("Lj", &["L", "j"]),
    ("LJ", &["L", "J"]),
    ("nj", &["n", "j"]),
    ("Nj", &["N", "j"]),
    ("NJ", &["N", "J"]),
    ("dzcaron", &["d", "zcaron"]),
    ("Dzcaron", &["D", "zcaron"]),
    ("DZcaron", &["D", "Zcaron"]),
];

struct Ccmp;

static CCMP: Ccmp = Ccmp;

/// This module's generators.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    vec![&CCMP]
}

impl Generator for Ccmp {
    fn names(&self) -> &'static [&'static str] {
        &["ccmp"]
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let code = ccmp_code(cx)?;
        if code.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![AutoEntry { kind: EntryKind::Feature, name: "ccmp".to_owned(), code, optional: false }])
    }
}

/// The names in code written by hand that a lookup or a class written here could have.
struct Taken<'a>(HashSet<&'a str>);

impl<'a> Taken<'a> {
    fn of(features: &'a Features) -> Self {
        let by_hand = || features.prefixes.iter().chain(&features.classes).chain(&features.features).filter(|e| !e.automatic);
        let words = by_hand().flat_map(|e| e.code.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))));
        let classes = features.classes.iter().map(|e| e.name.trim_start_matches('@'));
        Taken(words.chain(classes).filter(|name| ["ccmp_", TOP_ACCENTS, MARKS_ABOVE].iter().any(|n| name.starts_with(n))).collect())
    }

    /// The first of the names `name(from)`, `name(from + 1)`, … that is free, and its number.
    fn free(&self, from: usize, name: impl Fn(usize) -> String) -> (usize, String) {
        let mut n = from;
        // Each name that is taken is met once.
        loop {
            let one = name(n);
            if !self.0.contains(one.as_str()) {
                return (n, one);
            }
            n = n.saturating_add(1);
        }
    }

    fn class(&self, name: &str) -> String {
        self.free(1, |n| if n == 1 { name.to_owned() } else { format!("{name}_{n}") }).1
    }
}

/// Text that refuses to grow past [`MAX_GENERATED_BYTES`].
#[derive(Default)]
pub(super) struct Code(pub(super) String);

impl Code {
    pub(super) fn push(&mut self, text: &str) -> Result<(), FeatureError> {
        if self.0.len().saturating_add(text.len()) > MAX_GENERATED_BYTES {
            return Err(FeatureError::Limit { what: "bytes of code in one generated entry", limit: MAX_GENERATED_BYTES });
        }
        self.0.push_str(text);
        Ok(())
    }

    /// Opens the next free `ccmp_DFLT_n` lookup, a blank line after the one before; returns its name.
    fn start_dflt_lookup(&mut self, count: &mut usize, taken: &Taken) -> Result<String, FeatureError> {
        if !self.0.is_empty() {
            self.push("\n")?;
        }
        let (number, name) = taken.free(count.saturating_add(1), |n| format!("ccmp_DFLT_{n}"));
        *count = number;
        self.push(&format!("lookup {name} {{\n"))?;
        Ok(name)
    }
}

fn is_mark(cx: &AutoContext, name: &str) -> bool {
    cx.glyph(name).is_some_and(|g| g.category.as_deref() == Some("Mark"))
}

/// The mark glyphs `name` joins, when it is a ligature of two or more marks of the font.
fn mark_ligature_parts<'a>(cx: &AutoContext, name: &'a str) -> Option<Vec<&'a str>> {
    if name.contains('.') || !name.contains('_') {
        return None;
    }
    let parts: Vec<&str> = name.split('_').take(MAX_LIGATURE_PARTS + 1).collect();
    if parts.len() < 2 || parts.len() > MAX_LIGATURE_PARTS {
        return None;
    }
    parts.iter().all(|p| !p.is_empty() && is_mark(cx, p)).then_some(parts)
}

/// The letter and the marks `glyph` is named after, when all of them are glyphs of the font.
fn marked_letter_parts(cx: &AutoContext, glyph: &AutoGlyph) -> Option<Vec<String>> {
    let name = glyph.name.as_str();
    if name.contains('.') || !name.contains('_') || is_mark(cx, name) || joining_script(glyph).is_some() || indic::parse(name).is_some() {
        return None;
    }
    let parts = super::ligatures::name_parts(name)?;
    let (letter, marks) = parts.split_first()?;
    let is_letter = cx.has(letter) && !is_mark(cx, letter);
    (is_letter && !marks.is_empty() && marks.iter().all(|m| is_mark(cx, m))).then_some(parts)
}

pub(super) fn is_top_mark(glyph: &AutoGlyph) -> bool {
    let ccc = CodePointMapData::<CanonicalCombiningClass>::new();
    glyph.codepoints.first().is_some_and(|&cp| ccc.get32(cp) == CanonicalCombiningClass::Above)
}

/// The font's marks above, sorted by name.
fn top_marks(cx: &AutoContext) -> Vec<&str> {
    let mut marks: Vec<&str> = cx.glyphs().iter().filter(|g| is_top_mark(g)).map(|g| g.name.as_str()).collect();
    marks.sort_unstable();
    marks.dedup();
    marks
}

/// The font's glyphs by character, the first of each.
struct Letters<'a> {
    cx: &'a AutoContext,
    by_character: HashMap<u32, &'a str>,
}

impl<'a> Letters<'a> {
    fn new(cx: &'a AutoContext) -> Self {
        let mut by_character = HashMap::new();
        for glyph in cx.glyphs() {
            for cp in &glyph.codepoints {
                by_character.entry(*cp).or_insert(glyph.name.as_str());
            }
        }
        Letters { cx, by_character }
    }

    /// The glyph of `cp`, else a glyph without a character that has a name of it.
    fn get(&self, cp: u32) -> Option<&'a str> {
        let named = || {
            let names = NAMES.iter().filter(|(c, _)| *c == cp);
            names.filter_map(|(_, name)| self.cx.glyph(name)).find(|g| g.codepoints.is_empty()).map(|g| g.name.as_str())
        };
        self.by_character.get(&cp).copied().or_else(named)
    }

    /// Whether `mark` attaches to `base` by an anchor of the two.
    fn attaches(&self, mark: &str, base: &str) -> bool {
        let (Some(mark), Some(base)) = (self.cx.shape(mark), self.cx.shape(base)) else { return false };
        mark.anchors.iter().filter_map(|a| a.name.strip_prefix('_')).any(|name| base.anchor(name).is_some())
    }

    /// The soft-dotted letters of the font but `i` and `j`, in the order of their characters, with
    /// the glyphs each becomes before a mark above.
    fn others(&self) -> Vec<(&'a str, Vec<&'a str>)> {
        let letters: BTreeMap<u32, &str> =
            self.by_character.iter().filter(|(cp, _)| ![I, J].contains(cp) && is_soft_dotted(**cp)).map(|(cp, name)| (*cp, *name)).collect();
        let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
        for (cp, name) in letters {
            // A glyph may stand for several characters, `i` or `j` among them.
            if [I, J].iter().any(|c| self.get(*c) == Some(name)) || out.iter().any(|(done, _)| *done == name) {
                continue;
            }
            if let Some(dotless) = self.without_dot(cp, name).filter(|d| !d.contains(&name)) {
                out.push((name, dotless));
            }
        }
        out
    }

    fn without_dot(&self, cp: u32, name: &str) -> Option<Vec<&'a str>> {
        if let Some(own) = [format!("{name}.dotless"), format!("{name}dotless")].iter().find_map(|n| self.cx.glyph(n)) {
            return Some(vec![own.name.as_str()]);
        }
        if let Some((_, dotless)) = DOTLESS.iter().find(|(dotted, _)| *dotted == cp) {
            return self.get(*dotless).map(|d| vec![d]);
        }
        let (_, mark) = MADE_OF_I.iter().find(|(made, _)| *made == cp)?;
        let (i, mark) = (self.get(0x131)?, self.get(*mark)?);
        self.attaches(mark, i).then(|| vec![i, mark])
    }

    /// `i` or `j` with the dotless letter it becomes.
    fn pair(&self, dotted: u32) -> Option<(&'a str, Vec<&'a str>)> {
        let (_, dotless) = DOTLESS.iter().find(|(d, _)| *d == dotted)?;
        let (dotted, dotless) = (self.get(dotted)?, self.get(*dotless)?);
        (dotted != dotless).then(|| (dotted, vec![dotless]))
    }

    /// What the font lacks for the letter `name`, which has no form without its dot.
    fn lacks(&self, cp: u32, name: &str) -> LacksForm {
        let made_of = MADE_OF_I.iter().find(|(made, _)| *made == cp).map(|(_, mark)| [0x131, *mark]);
        let wanted = DOTLESS.iter().find(|(dotted, _)| *dotted == cp).map(|(_, dotless)| *dotless);
        // The parts may be there and not meet, and one glyph may stand for the letter with and without its dot.
        wanted
            .or_else(|| made_of?.into_iter().find(|c| self.get(*c).is_none()))
            .map_or_else(|| LacksForm::Glyph(format!("{name}.dotless")), LacksForm::Character)
    }
}

/// Whether Unicode calls the letter soft-dotted: a mark above takes its dot away.
pub fn is_soft_dotted(cp: u32) -> bool {
    CodePointSetData::new::<SoftDotted>().contains32(cp)
}

/// What a soft-dotted letter lacks to lose its dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LacksForm {
    /// A character the font has no glyph for: the dotless letter, or the mark that goes on it.
    Character(u32),
    /// A form of the letter, by the name the generated code looks for.
    Glyph(String),
}

/// A soft-dotted letter of the font, and the glyphs that the generated `ccmp` puts for it before a mark above.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftDottedLetter {
    pub glyph: String,
    pub without_dot: Result<Vec<String>, LacksForm>,
}

/// The soft-dotted letters of the font, each glyph once, in the order of their characters.
pub fn soft_dotted_letters(cx: &AutoContext) -> Vec<SoftDottedLetter> {
    let letters = Letters::new(cx);
    let mut found: BTreeMap<u32, &str> = letters.by_character.iter().filter(|(cp, _)| is_soft_dotted(**cp)).map(|(cp, name)| (*cp, *name)).collect();
    found.extend([I, J].into_iter().filter_map(|cp| Some((cp, letters.get(cp)?))));
    let forms: HashMap<&str, Vec<&str>> = letters.others().into_iter().chain([I, J].into_iter().filter_map(|cp| letters.pair(cp))).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (cp, name) in found {
        if !seen.insert(name) {
            continue;
        }
        let form = forms.get(name).map(|form| form.iter().map(|n| (*n).to_owned()).collect());
        out.push(SoftDottedLetter { glyph: name.to_owned(), without_dot: form.ok_or_else(|| letters.lacks(cp, name)) });
    }
    out
}

/// A lookup that replaces each letter of `rules` before one of `marks`, the class `class`.
fn dotless_lookup(
    code: &mut Code,
    count: &mut usize,
    taken: &Taken,
    class: &str,
    marks: &[&str],
    rules: &[(&str, Vec<&str>)],
) -> Result<(), FeatureError> {
    if marks.is_empty() || rules.is_empty() {
        return Ok(());
    }
    let name = code.start_dflt_lookup(count, taken)?;
    let class = taken.class(class);
    code.push(&format!("\t@{class} = [{}];\n", marks.join(" ")))?;
    code.push(&format!("\tlookupflag UseMarkFilteringSet @{class};\n"))?;
    for (dotted, dotless) in rules {
        code.push(&format!("\tsub {dotted}' @{class} by {};\n", dotless.join(" ")))?;
    }
    code.push(&format!("}} {name};\n"))
}

fn ccmp_code(cx: &AutoContext) -> Result<String, FeatureError> {
    let mut code = Code::default();
    let mut dflt = 0usize;
    let taken = Taken::of(cx.existing());

    let mut letters: Vec<(&str, Vec<String>)> =
        cx.glyphs().iter().filter_map(|g| marked_letter_parts(cx, g).map(|parts| (g.name.as_str(), parts))).collect();
    if !letters.is_empty() {
        // Stable: equal lengths keep the glyph order.
        letters.sort_by_key(|(_, parts)| std::cmp::Reverse(parts.len()));
        let (_, name) = taken.free(1, |n| format!("ccmp_letters_{n}"));
        code.push(&format!("lookup {name} {{\n\tlookupflag 0;\n"))?;
        for (glyph, parts) in &letters {
            code.push(&format!("\tsub {} by {glyph};\n", parts.join(" ")))?;
        }
        code.push(&format!("}} {name};\n"))?;
    }

    let ligatures: Vec<(&str, Vec<&str>)> =
        cx.glyphs().iter().filter_map(|g| mark_ligature_parts(cx, &g.name).map(|parts| (g.name.as_str(), parts))).collect();
    if !ligatures.is_empty() {
        let name = code.start_dflt_lookup(&mut dflt, &taken)?;
        code.push("\tlookupflag 0;\n")?;
        for (ligature, parts) in &ligatures {
            code.push(&format!("\tsub {} by {ligature};\n", parts.join(" ")))?;
        }
        code.push(&format!("}} {name};\n"))?;
    }

    let letters = Letters::new(cx);
    let marks = top_marks(cx);
    let i_and_j: Vec<(&str, Vec<&str>)> = [I, J].into_iter().filter_map(|cp| letters.pair(cp)).collect();
    dotless_lookup(&mut code, &mut dflt, &taken, TOP_ACCENTS, &marks, &i_and_j)?;

    let above = |parts: &[&str]| parts.iter().any(|p| cx.glyph(p).is_some_and(is_top_mark));
    let stacked: Vec<&str> = ligatures.iter().filter(|(_, parts)| above(parts)).map(|(name, _)| *name).collect();
    let mut rules = if stacked.is_empty() { Vec::new() } else { i_and_j };
    rules.extend(letters.others());
    let mut all: Vec<&str> = marks.into_iter().chain(stacked).collect();
    all.sort_unstable();
    all.dedup();
    dotless_lookup(&mut code, &mut dflt, &taken, MARKS_ABOVE, &all, &rules)?;

    let splits: Vec<(&str, &[&str])> = DECOMPOSED.iter().copied().filter(|(lig, parts)| cx.has(lig) && parts.iter().all(|p| cx.has(p))).collect();
    if !splits.is_empty() {
        if !code.0.is_empty() {
            code.push("\n")?;
        }
        let (_, name) = taken.free(1, |n| format!("ccmp_latn_{n}"));
        code.push(&format!("lookup {name} {{\n"))?;
        for (ligature, parts) in splits {
            code.push(&format!("\tsub {ligature} by {};\n", parts.join(" ")))?;
        }
        code.push(&format!("}} {name};\n\nscript latn;\nlookup {name};\n"))?;
    }
    Ok(code.0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::auto::{AutoAnchor, AutoShape};

    fn glyph(name: &str, cp: Option<u32>, category: &str) -> AutoGlyph {
        AutoGlyph {
            name: name.to_owned(),
            codepoints: cp.into_iter().collect(),
            category: Some(category.to_owned()),
            sub_category: None,
            script: Some("latin".to_owned()),
        }
    }

    fn cx(glyphs: Vec<AutoGlyph>) -> AutoContext {
        AutoContext::new(glyphs, Arc::default()).unwrap()
    }

    fn ccmp(cx: &AutoContext) -> Option<String> {
        let mut entries = CCMP.generate(cx).unwrap();
        assert!(entries.len() <= 1);
        entries.pop().map(|e| {
            assert_eq!((e.kind, e.name.as_str(), e.optional), (EntryKind::Feature, "ccmp", false));
            e.code
        })
    }

    /// The marks of the corpus's Glyphs 4 source (Markow), in its glyph order: the top marks by
    /// code point, sorted by name; below and overlay marks and unencoded variants left out.
    #[test]
    fn ccmp_dotless_lookup_matches_the_corpus_form() {
        let mut glyphs = vec![
            glyph("i", Some(0x69), "Letter"),
            glyph("idotless", Some(0x131), "Letter"),
            glyph("iogonek", Some(0x12F), "Letter"),
            glyph("j", Some(0x6A), "Letter"),
            glyph("jdotless", Some(0x237), "Letter"),
            glyph("n", Some(0x6E), "Letter"),
            glyph("n_dieresiscomb", None, "Letter"),
        ];
        for (name, cp) in [
            ("dieresiscomb", Some(0x308)),
            ("dotaccentcomb", Some(0x307)),
            ("gravecomb", Some(0x300)),
            ("acutecomb", Some(0x301)),
            ("hungarumlautcomb", Some(0x30B)),
            ("caroncomb.alt", None),
            ("circumflexcomb", Some(0x302)),
            ("caroncomb", Some(0x30C)),
            ("brevecomb", Some(0x306)),
            ("ringcomb", Some(0x30A)),
            ("tildecomb", Some(0x303)),
            ("macroncomb", Some(0x304)),
            ("commaturnedabovecomb", Some(0x312)),
            ("commaaccentcomb", Some(0x326)),
            ("cedillacomb", Some(0x327)),
            ("ogonekcomb", Some(0x328)),
            ("strokeshortcomb", Some(0x335)),
        ] {
            glyphs.push(glyph(name, cp, "Mark"));
        }
        let expected = "lookup ccmp_DFLT_1 {\n\
            \t@CombiningTopAccents = [acutecomb brevecomb caroncomb circumflexcomb commaturnedabovecomb dieresiscomb dotaccentcomb gravecomb hungarumlautcomb macroncomb ringcomb tildecomb];\n\
            \tlookupflag UseMarkFilteringSet @CombiningTopAccents;\n\
            \tsub i' @CombiningTopAccents by idotless;\n\
            \tsub j' @CombiningTopAccents by jdotless;\n\
            } ccmp_DFLT_1;\n";
        // Ours stands before it.
        let letters = "lookup ccmp_letters_1 {\n\tlookupflag 0;\n\tsub n dieresiscomb by n_dieresiscomb;\n} ccmp_letters_1;\n\n";
        assert_eq!(ccmp(&cx(glyphs)), Some(format!("{letters}{expected}")));
    }

    /// A glyph named after a letter and its marks is reached: the longest first, and before `i` loses its dot. One with an
    /// ending, one of an Indic script and one that lacks a part get no rule.
    #[test]
    fn ccmp_leads_to_letters_named_after_their_marks() {
        let mut glyphs: Vec<AutoGlyph> = ["a", "i", "f", "b"].into_iter().map(|n| glyph(n, n.chars().next().map(u32::from), "Letter")).collect();
        glyphs.push(glyph("idotless", Some(0x131), "Letter"));
        glyphs.push(glyph("ka-deva", Some(0x915), "Letter"));
        for name in [
            "a_verticallineabovecomb",
            "a_dotbelowcomb_verticallineabovecomb",
            "i_verticallineabovecomb",
            "a_verticallineabovecomb.ss01",
            "f_b",
            "e_verticallineabovecomb",
            "ka_nukta-deva",
        ] {
            glyphs.push(glyph(name, None, "Letter"));
        }
        for (name, cp) in [("verticallineabovecomb", 0x30D), ("dotbelowcomb", 0x323), ("nukta-deva", 0x93C)] {
            glyphs.push(glyph(name, Some(cp), "Mark"));
        }
        let code = ccmp(&cx(glyphs)).unwrap();
        let expected = "lookup ccmp_letters_1 {\n\
            \tlookupflag 0;\n\
            \tsub a dotbelowcomb verticallineabovecomb by a_dotbelowcomb_verticallineabovecomb;\n\
            \tsub a verticallineabovecomb by a_verticallineabovecomb;\n\
            \tsub i verticallineabovecomb by i_verticallineabovecomb;\n\
            } ccmp_letters_1;\n\nlookup ccmp_DFLT_1 {\n";
        assert!(code.starts_with(expected), "{code}");
    }

    /// The corpus's mark-ligature form, and the order of the three lookups when all apply.
    #[test]
    fn ccmp_mark_ligatures_dotless_and_latin_splits_in_order() {
        let only_marks =
            cx(vec![glyph("acutecomb", Some(0x301), "Mark"), glyph("brevecomb", Some(0x306), "Mark"), glyph("brevecomb_acutecomb", None, "Mark")]);
        assert_eq!(
            ccmp(&only_marks).as_deref(),
            Some("lookup ccmp_DFLT_1 {\n\tlookupflag 0;\n\tsub brevecomb acutecomb by brevecomb_acutecomb;\n} ccmp_DFLT_1;\n")
        );

        let all = cx(vec![
            glyph("D", Some(0x44), "Letter"),
            glyph("d", Some(0x64), "Letter"),
            glyph("f", Some(0x66), "Letter"),
            glyph("i", Some(0x69), "Letter"),
            glyph("l", Some(0x6C), "Letter"),
            glyph("zcaron", Some(0x17E), "Letter"),
            glyph("Dzcaron", Some(0x1C5), "Letter"),
            glyph("fi", Some(0xFB01), "Letter"),
            glyph("fl", Some(0xFB02), "Letter"),
            glyph("idotless", Some(0x131), "Letter"),
            glyph("acutecomb", Some(0x301), "Mark"),
            glyph("brevecomb", Some(0x306), "Mark"),
            glyph("brevecomb_acutecomb", None, "Mark"),
        ]);
        let expected = "lookup ccmp_DFLT_1 {\n\
            \tlookupflag 0;\n\
            \tsub brevecomb acutecomb by brevecomb_acutecomb;\n\
            } ccmp_DFLT_1;\n\
            \n\
            lookup ccmp_DFLT_2 {\n\
            \t@CombiningTopAccents = [acutecomb brevecomb];\n\
            \tlookupflag UseMarkFilteringSet @CombiningTopAccents;\n\
            \tsub i' @CombiningTopAccents by idotless;\n\
            } ccmp_DFLT_2;\n\
            \n\
            lookup ccmp_DFLT_3 {\n\
            \t@MarksAbove = [acutecomb brevecomb brevecomb_acutecomb];\n\
            \tlookupflag UseMarkFilteringSet @MarksAbove;\n\
            \tsub i' @MarksAbove by idotless;\n\
            } ccmp_DFLT_3;\n\
            \n\
            lookup ccmp_latn_1 {\n\
            \tsub fi by f i;\n\
            \tsub fl by f l;\n\
            \tsub Dzcaron by D zcaron;\n\
            } ccmp_latn_1;\n\
            \n\
            script latn;\n\
            lookup ccmp_latn_1;\n";
        assert_eq!(ccmp(&all).as_deref(), Some(expected));
    }

    /// Every soft-dotted letter that has a form without its dot loses it before every mark above,
    /// whatever the font calls its glyphs.
    #[test]
    fn every_soft_dotted_letter_loses_its_dot() {
        let shape = |anchor: &str| AutoShape { anchors: vec![AutoAnchor { name: anchor.into(), x: 0.0 }], ..AutoShape::default() };
        struct Case {
            glyphs: &'static [(&'static str, &'static [u32])],
            /// Glyphs with an anchor.
            anchors: &'static [(&'static str, &'static str)],
            rules: &'static [&'static str],
        }
        let case = |glyphs, anchors, rules| Case { glyphs, anchors, rules };
        let table = [
            case(&[("i", &[0x69]), ("dotlessi", &[0x131]), ("j", &[0x6A]), ("uni0237", &[0x237])], &[], &["i > dotlessi", "j > uni0237"]),
            case(&[("uni0069", &[0x69]), ("ii", &[0x131])], &[], &["uni0069 > ii"]),
            case(&[("i", &[]), ("idotless", &[])], &[], &["i > idotless"]),
            case(&[("i", &[0x69]), ("i-cy", &[0x456]), ("je-cy", &[0x458])], &[], &[]),
            case(&[("i", &[0x69, 0x131]), ("iogonek", &[0x12F])], &[], &[]),
            case(&[("i", &[0x69, 0x456]), ("idotless", &[0x131])], &[], &["i > idotless"]),
            case(
                &[("i", &[0x69]), ("idotless", &[0x131]), ("i-cy", &[0x456]), ("je-cy", &[0x458]), ("jdotless", &[0x237])],
                &[],
                &["i > idotless", "i-cy > idotless", "je-cy > jdotless"],
            ),
            case(&[("istroke", &[0x268]), ("istroke.dotless", &[]), ("jstroke", &[0x249])], &[], &["istroke > istroke.dotless"]),
            case(
                &[("iogonek", &[0x12F]), ("uni1ECB", &[0x1ECB]), ("idotless", &[0x131]), ("uni0328", &[0x328]), ("uni0323", &[0x323])],
                &[("idotless", "ogonek"), ("uni0328", "_ogonek"), ("uni0323", "_bottom")],
                &["iogonek > idotless uni0328"],
            ),
            case(&[("iogonek", &[0x12F]), ("idotless", &[0x131])], &[], &[]),
            case(&[("a", &[0x61]), ("idotless", &[0x131])], &[], &[]),
        ];
        for Case { glyphs, anchors, rules: expected } in table {
            let letter = |(name, cps): &(&str, &[u32])| AutoGlyph { codepoints: cps.to_vec(), ..glyph(name, None, "Letter") };
            let mut list: Vec<AutoGlyph> = glyphs.iter().map(letter).collect();
            list.push(glyph("uni030D", Some(0x30D), "Mark"));
            let cx = cx(list).with_shapes(anchors.iter().map(|(name, anchor)| (name.to_string(), shape(anchor))));
            let code = ccmp(&cx).unwrap_or_default();
            let rules: Vec<String> = code
                .lines()
                .filter_map(|l| l.trim().strip_prefix("sub ")?.strip_suffix(';')?.split_once("' @"))
                .filter_map(|(dotted, rest)| Some(format!("{dotted} > {}", rest.split_once(" by ")?.1)))
                .collect();
            assert_eq!(rules, expected, "{glyphs:?}\n{code}");
            assert_eq!(code.matches(" = [uni030D];").count(), code.matches("UseMarkFilteringSet").count(), "{code}");
        }
    }

    /// `anchors.ccmpAlongsideMark`: dotless forms and a top mark call for ccmp; without the
    /// dotless forms, or with a letter in the ligature, nothing is written.
    #[test]
    fn ccmp_written_only_when_the_glyphs_call_for_it() {
        let with_dotless =
            cx(vec![glyph("i", Some(0x69), "Letter"), glyph("idotless", Some(0x131), "Letter"), glyph("gravecomb", Some(0x300), "Mark")]);
        assert!(ccmp(&with_dotless).is_some_and(|c| c.contains("sub i' @CombiningTopAccents by idotless;")));

        let without = cx(vec![
            glyph("i", Some(0x69), "Letter"),
            glyph("n", Some(0x6E), "Letter"),
            glyph("gravecomb", Some(0x300), "Mark"),
            glyph("n_gravecomb", None, "Letter"),
            glyph("fi", Some(0xFB01), "Letter"),
        ]);
        assert_eq!(ccmp(&without), None);
    }

    /// Names that code written by hand uses are left to it, whichever entry it stands in; generated code takes none.
    #[test]
    fn names_in_code_written_by_hand_stay_free() {
        let own = "lookup ccmp_DFLT_1 {\n\t@CombiningTopAccents = [acutecomb];\n\tsub i' @CombiningTopAccents by idotless;\n} ccmp_DFLT_1;\n\
                   lookup ccmp_latn_1 { sub fi by f i; } ccmp_latn_1;";
        let glyphs = || {
            let letter = |name: &str, cp| glyph(name, Some(cp), "Letter");
            let mut list = vec![letter("f", 0x66), letter("i", 0x69), letter("idotless", 0x131), letter("fi", 0xFB01), letter("i-cy", 0x456)];
            list.extend([glyph("acutecomb", Some(0x301), "Mark"), glyph("uni030D", Some(0x30D), "Mark")]);
            list
        };
        let entry = |code: &str, automatic| glyphcraft_model::Snippet { name: "x".into(), code: code.into(), automatic, ..Default::default() };
        let class = glyphcraft_model::Snippet { name: "MarksAbove".into(), code: "acutecomb".into(), ..Default::default() };
        let in_prefix = Features { prefixes: vec![entry(own, false)], ..Features::default() };
        let in_feature = Features { features: vec![entry(own, false)], classes: vec![class], ..Features::default() };
        let generated = Features { features: vec![entry(own, true)], ..Features::default() };
        let plain = ["ccmp_DFLT_1", "@CombiningTopAccents = ", "ccmp_DFLT_2", "@MarksAbove = ", "ccmp_latn_1"];
        let numbered = ["ccmp_DFLT_2", "@CombiningTopAccents_2 = ", "ccmp_DFLT_3", "@MarksAbove = ", "ccmp_latn_2"];
        let all = ["ccmp_DFLT_2", "@CombiningTopAccents_2 = ", "ccmp_DFLT_3", "@MarksAbove_2 = ", "ccmp_latn_2"];
        for (existing, names) in [(Features::default(), plain), (generated, plain), (in_prefix, numbered), (in_feature, all)] {
            let code = ccmp(&AutoContext::new(glyphs(), Arc::new(existing)).unwrap()).unwrap();
            for name in names {
                assert!(code.contains(name), "{name} in\n{code}");
            }
            assert_eq!(code.contains("lookup ccmp_DFLT_1 "), names == plain, "{code}");
            assert_eq!(code.contains("lookup ccmp_latn_1 "), names == plain, "{code}");
        }
    }

    /// Each soft-dotted letter comes with what the generated code puts for it, or with what the font lacks.
    #[test]
    fn a_soft_dotted_letter_has_a_form_or_lacks_one() {
        type Row = (&'static [(&'static str, &'static [u32])], &'static [&'static str]);
        let table: [Row; 5] = [
            (&[("i", &[0x69]), ("j", &[0x6A]), ("idotless", &[0x131])], &["i > idotless", "j lacks U+0237"]),
            (&[("i", &[0x69, 0x456]), ("n", &[0x6E])], &["i lacks U+0131"]),
            (&[("i", &[0x69, 0x131])], &["i lacks U+0131"]),
            (&[("iogonek", &[0x12F])], &["iogonek lacks U+0131"]),
            (
                &[("idotless", &[0x131]), ("uni0328", &[0x328]), ("iogonek", &[0x12F]), ("istroke", &[0x268])],
                &["iogonek lacks iogonek.dotless", "istroke lacks istroke.dotless"],
            ),
        ];
        for (glyphs, expected) in table {
            let letter = |(name, cps): &(&str, &[u32])| AutoGlyph { codepoints: cps.to_vec(), ..glyph(name, None, "Letter") };
            let said: Vec<String> = soft_dotted_letters(&cx(glyphs.iter().map(letter).collect()))
                .into_iter()
                .map(|l| match l.without_dot {
                    Ok(form) => format!("{} > {}", l.glyph, form.join(" ")),
                    Err(LacksForm::Character(c)) => format!("{} lacks U+{c:04X}", l.glyph),
                    Err(LacksForm::Glyph(name)) => format!("{} lacks {name}", l.glyph),
                })
                .collect();
            assert_eq!(said, expected, "{glyphs:?}");
        }
    }
}
