//! The Indic features (M8.13).
//!
//! Rows: `autoFeature.akhn`, `blwf`, `cjct`, `half`, `nukt`, `rkrf`, `rphf`; the
//! `Keep UI-Font Bounding Box` parameter.
//!
//! The rules come from the glyph names alone, in the naming of the glyph database: a script
//! suffix (`ka-deva`), half forms without the inherent `a` (`k-deva`, also `ka-deva.half` and
//! `kHalf-deva`), conjuncts joining their
//! parts with underscores (`k_ya-deva`), nukta forms ending in `Nukta` (`kaNukta-deva`) and below
//! forms suffixed `.below`. Each rule is one ligature line, written in glyph order:
//!
//! | Feature | Written for | Rule |
//! |---|---|---|
//! | nukt | `XNukta-S` with `X-S` and `nukta-S` | `sub X-S nukta-S by XNukta-S;` |
//! | akhn | `k_ssa-S`, `j_nya-S` | `sub ka-S halant-S ssa-S by k_ssa-S;` |
//! | rphf | `reph-S` with `ra-S` and the halant | `sub ra-S halant-S by reph-S;` |
//! | rkrf | `X_ra-S` or `Xa_rakar-S`, Devanagari, Gujarati and Malayalam | `sub Xa-S halant-S ra-S by X_ra-S;` |
//! | blwf | `X-S.below`; `rakar-S` | `sub halant-S X-S by X-S.below;`, `sub halant-S ra-S by rakar-S;` |
//! | half | `X-S`, `Xa-S.half` or `XHalf-S` where `Xa-S` exists | `sub Xa-S halant-S by X-S;` |
//! | cjct | other conjuncts `X_Ya-S` | `sub X-S Ya-S by X_Ya-S;` (half forms, else consonant and halant); `sub Xa-S B by X_Ya-S;` where blwf turns halant and `Ya-S` into `B` before cjct applies |
//!
//! A shaper applies akhn before rkrf, half and cjct, so where the font has an akhand the longer
//! ligatures that contain it are written from the akhand: `k_ss_ya-S` from `k_ssa-S`, or from its
//! half form `k_ss-S`. A second ligature with the same input gets no rule: the compiler refuses
//! two ligatures of one sequence.
//!
//! The positional features (abvs, blws, pref, pres, psts, vatu) are in `indic_positional`, which
//! shares the name parsing here. A rakar the glyph database files as a spacing mark (Malayalam's
//! pre-base rakar) is formed in pref, not in blwf. The `Keep UI-Font Bounding Box` parameter
//! changes how the reference stacks Oriya conjuncts; the cjct written here never stacks, so the
//! parameter has nothing to change.

use std::collections::HashSet;

use super::ccmp::Code;
use super::{AutoContext, AutoEntry, AutoGlyph, Generator};
use crate::FeatureError;
use crate::source_map::EntryKind;

/// Most parts one conjunct name may join; longer names are not conjuncts.
const MAX_PARTS: usize = 16;

/// A script with Indic shaping, as the glyph names spell it.
pub(super) struct Script {
    /// The name suffix after the hyphen (`deva`).
    pub(super) suffix: &'static str,
    /// The virama's glyph name.
    pub(super) halant: &'static str,
    /// Whether rakar ligatures go into rkrf (the handbook's Devanagari, Gujarati and Malayalam).
    rakar_forms: bool,
}

pub(super) static SCRIPTS: [Script; 9] = [
    Script { suffix: "deva", halant: "halant-deva", rakar_forms: true },
    Script { suffix: "beng", halant: "halant-beng", rakar_forms: false },
    Script { suffix: "gurmukhi", halant: "halant-gurmukhi", rakar_forms: false },
    Script { suffix: "gujarati", halant: "halant-gujarati", rakar_forms: true },
    Script { suffix: "oriya", halant: "halant-oriya", rakar_forms: false },
    Script { suffix: "tamil", halant: "pulli-tamil", rakar_forms: false },
    Script { suffix: "telugu", halant: "halant-telugu", rakar_forms: false },
    Script { suffix: "kannada", halant: "halant-kannada", rakar_forms: false },
    Script { suffix: "malayalam", halant: "halant-malayalam", rakar_forms: true },
];

/// The akhand conjuncts, as (half part, last consonant).
const AKHANDS: [(&str, &str); 2] = [("k", "ssa"), ("j", "nya")];

/// A glyph name taken apart: `k_ya-deva.below` is stem `k_ya`, script Devanagari, suffix `.below`.
pub(super) struct Name<'a> {
    pub(super) stem: &'a str,
    pub(super) script: &'static Script,
    pub(super) suffix: &'a str,
}

pub(super) fn parse(name: &str) -> Option<Name<'_>> {
    let (base, suffix) = match name.find('.') {
        Some(dot) => (name.get(..dot)?, name.get(dot..)?),
        None => (name, ""),
    };
    let (stem, tail) = base.rsplit_once('-')?;
    let script = SCRIPTS.iter().find(|s| s.suffix == tail)?;
    (!stem.is_empty()).then_some(Name { stem, script, suffix })
}

/// The glyph `stem-S`, when the font has it.
pub(super) fn named(cx: &AutoContext, stem: &str, script: &Script) -> Option<String> {
    let name = format!("{stem}-{}", script.suffix);
    cx.has(&name).then_some(name)
}

/// The full consonant of a conjunct part: `ka-S` for `k` or `ka`.
fn consonant(cx: &AutoContext, part: &str, script: &Script) -> Option<String> {
    if part.ends_with('a')
        && let Some(name) = named(cx, part, script)
    {
        return Some(name);
    }
    named(cx, &format!("{part}a"), script)
}

/// A consonant or akhand inside a conjunct: its glyph, and its half form when the font has one.
struct Cluster {
    full: Option<String>,
    half: Option<String>,
}

/// The consonants `parts` names, as the glyphs akhn leaves: a pair that spells an akhand the font
/// has is that one glyph.
fn clusters(cx: &AutoContext, parts: &[&str], script: &Script) -> Vec<Cluster> {
    let mut out = Vec::with_capacity(parts.len());
    let mut rest = parts;
    while let Some((&part, after)) = rest.split_first() {
        rest = after;
        // akhn needs the halant.
        if let Some((&next, beyond)) = after.split_first()
            && halant(cx, script).is_some()
            && let Some((h, c)) =
                AKHANDS.iter().find(|(h, c)| part.strip_suffix('a').unwrap_or(part) == *h && (next == *c || Some(next) == c.strip_suffix('a')))
            && let Some(full) = named(cx, &format!("{h}_{c}"), script)
        {
            let half = half_form(cx, &format!("{h}_{c}"), script);
            out.push(Cluster { full: Some(full), half });
            rest = beyond;
            continue;
        }
        let full = consonant(cx, part, script);
        let half = full.as_deref().and_then(parse).and_then(|n| half_form(cx, n.stem, script));
        let half = half.or_else(|| named(cx, part.strip_suffix('a').unwrap_or(part), script));
        out.push(Cluster { full, half });
    }
    out
}

/// The endings before the script that mark a half form, on the consonant with or without its `a`.
const HALF_ENDINGS: [&str; 2] = ["Half", "Halfform"];

/// The half form of the consonant or conjunct `full` (`ka`): the font's first of `k-S`, `ka-S.half`, `kHalf-S`,
/// `kaHalf-S` and the same with `Halfform`.
fn half_form(cx: &AutoContext, full: &str, script: &Script) -> Option<String> {
    let (base, ending) = full.strip_suffix("Nukta").map_or((full, ""), |base| (base, "Nukta"));
    let short = base.strip_suffix('a').filter(|b| !b.ends_with('a')).map(|b| format!("{b}{ending}"));
    if let Some(name) = short.as_deref().and_then(|s| named(cx, s, script)) {
        return Some(name);
    }
    let suffixed = format!("{full}-{}.half", script.suffix);
    if cx.has(&suffixed) {
        return Some(suffixed);
    }
    let stems = [short.as_deref(), Some(full)];
    HALF_ENDINGS.iter().find_map(|ending| stems.iter().flatten().find_map(|stem| named(cx, &format!("{stem}{ending}"), script)))
}

/// The consonant or conjunct the name `n` is a half form of, when the font has it.
pub(super) fn full_form(cx: &AutoContext, n: &Name<'_>) -> Option<String> {
    let has = |stem: &str| named(cx, stem, n.script).is_some();
    if n.suffix == ".half" {
        return has(n.stem).then(|| n.stem.to_owned());
    }
    if !n.suffix.is_empty() || n.stem.ends_with('a') && !n.stem.ends_with("Nukta") {
        return None;
    }
    let marked = HALF_ENDINGS.iter().find_map(|ending| n.stem.strip_suffix(ending));
    let stem = marked.unwrap_or(n.stem);
    let whole = marked.filter(|s| has(s)).map(str::to_owned);
    whole
        .or_else(|| Some(format!("{stem}a")).filter(|s| has(s)))
        .or_else(|| stem.strip_suffix("Nukta").filter(|b| !b.ends_with('a')).map(|b| format!("{b}aNukta")).filter(|s| has(s)))
}

/// Whether `glyph` belongs to a script with half forms, by its name or its script: its `.half` is no half width.
pub(super) fn has_half_forms(glyph: &AutoGlyph) -> bool {
    let of_script = |script: &str| match script {
        "devanagari" | "bengali" => true,
        other => SCRIPTS.iter().any(|s| s.suffix == other),
    };
    parse(&glyph.name).is_some() || glyph.script.as_deref().is_some_and(of_script)
}

pub(super) fn halant(cx: &AutoContext, script: &Script) -> Option<&'static str> {
    cx.has(script.halant).then_some(script.halant)
}

/// The parts of a conjunct name, two or more.
pub(super) fn parts(stem: &str) -> Option<Vec<&str>> {
    if !stem.contains('_') {
        return None;
    }
    let parts: Vec<&str> = stem.split('_').take(MAX_PARTS + 1).collect();
    (parts.len() <= MAX_PARTS && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

fn is_akhand(stem: &str) -> bool {
    AKHANDS.iter().any(|(h, c)| stem.strip_prefix(h).and_then(|r| r.strip_prefix('_')) == Some(*c))
}

/// The consonants before the last part of a rakar ligature (`k` of `k_ra`, `ka` of `ka_rakar`).
fn rakar_lead<'a>(stem: &'a str, script: &Script) -> Option<Vec<&'a str>> {
    if !script.rakar_forms {
        return None;
    }
    let mut parts = parts(stem)?;
    let last = parts.pop()?;
    (last == "ra" || last == "rakar").then_some(parts)
}

/// One generator: a rule asked of every glyph in order, each answer one line of code.
struct Indic {
    names: &'static [&'static str],
    rule: fn(&AutoContext, &AutoGlyph, &Name<'_>) -> Option<String>,
}

static NUKT: Indic = Indic { names: &["nukt"], rule: nukt };
static AKHN: Indic = Indic { names: &["akhn"], rule: akhn };
static RPHF: Indic = Indic { names: &["rphf"], rule: rphf };
static RKRF: Indic = Indic { names: &["rkrf"], rule: rkrf };
static BLWF: Indic = Indic { names: &["blwf"], rule: blwf };
static HALF: Indic = Indic { names: &["half"], rule: half };
static CJCT: Indic = Indic { names: &["cjct"], rule: cjct };

/// This module's generators, in the order an Indic shaper applies their features.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    vec![&NUKT, &AKHN, &RPHF, &RKRF, &BLWF, &HALF, &CJCT]
}

impl Generator for Indic {
    fn names(&self) -> &'static [&'static str] {
        self.names
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let Some(&tag) = self.names.first() else {
            return Ok(Vec::new());
        };
        let mut code = Code::default();
        let mut inputs: HashSet<String> = HashSet::new();
        for glyph in cx.glyphs() {
            let Some(name) = parse(&glyph.name) else {
                continue;
            };
            let rules = (self.rule)(cx, glyph, &name).unwrap_or_default();
            for line in rules.split_inclusive('\n') {
                let input = line.split_once(" by ").map_or(line, |(input, _)| input);
                if inputs.insert(input.to_owned()) {
                    code.push(line)?;
                }
            }
        }
        if code.0.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![AutoEntry { kind: EntryKind::Feature, name: tag.to_owned(), code: code.0, optional: false }])
    }
}

fn nukt(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    let base = n.stem.strip_suffix("Nukta").filter(|b| !b.is_empty() && n.suffix.is_empty())?;
    let plain = named(cx, base, n.script)?;
    let nukta = named(cx, "nukta", n.script)?;
    Some(format!("sub {plain} {nukta} by {};\n", glyph.name))
}

fn akhn(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    if !n.suffix.is_empty() || !is_akhand(n.stem) {
        return None;
    }
    let [first, last] = parts(n.stem)?.try_into().ok()?;
    let first = consonant(cx, first, n.script)?;
    let last = named(cx, last, n.script)?;
    let halant = halant(cx, n.script)?;
    Some(format!("sub {first} {halant} {last} by {};\n", glyph.name))
}

fn rphf(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    if n.stem != "reph" || !n.suffix.is_empty() {
        return None;
    }
    let ra = named(cx, "ra", n.script)?;
    let halant = halant(cx, n.script)?;
    Some(format!("sub {ra} {halant} by {};\n", glyph.name))
}

fn rkrf(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    if !n.suffix.is_empty() {
        return None;
    }
    let lead = rakar_lead(n.stem, n.script)?;
    let halant = halant(cx, n.script)?;
    let ra = named(cx, "ra", n.script)?;
    let mut input = Vec::with_capacity(lead.len().saturating_mul(2).saturating_add(1));
    for cluster in clusters(cx, &lead, n.script) {
        input.push(cluster.full?);
        input.push(halant.to_owned());
    }
    input.push(ra);
    Some(format!("sub {} by {};\n", input.join(" "), glyph.name))
}

fn blwf(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    let halant = halant(cx, n.script)?;
    if n.suffix == ".below" {
        let plain = named(cx, n.stem, n.script)?;
        return Some(format!("sub {halant} {plain} by {};\n", glyph.name));
    }
    if n.stem == "rakar" && n.suffix.is_empty() {
        if is_pre_base(glyph) {
            return None;
        }
        let ra = named(cx, "ra", n.script)?;
        // A `ra-S.below` already takes halant and ra.
        if cx.has(&format!("{ra}.below")) {
            return None;
        }
        return Some(format!("sub {halant} {ra} by {};\n", glyph.name));
    }
    None
}

/// A rakar the glyph database files as a spacing mark stands before the base (Malayalam); pref
/// forms it.
pub(super) fn is_pre_base(glyph: &AutoGlyph) -> bool {
    glyph.sub_category.as_deref() == Some("Spacing Combining")
}

fn half(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    if glyph.category.as_deref() == Some("Mark") {
        return None;
    }
    let stem = full_form(cx, n)?;
    // Of several half forms of one consonant the first kind is used, the one the conjuncts name.
    if half_form(cx, &stem, n.script).as_ref() != Some(&glyph.name) {
        return None;
    }
    let full = named(cx, &stem, n.script)?;
    let halant = halant(cx, n.script)?;
    Some(format!("sub {full} {halant} by {};\n", glyph.name))
}

/// What blwf has made of the halant and the consonant `part` when cjct applies.
fn formed_below(cx: &AutoContext, part: &str, script: &Script) -> Option<String> {
    let below = format!("{part}-{}.below", script.suffix);
    if cx.has(&below) {
        return Some(below);
    }
    let rakar = named(cx, "rakar", script).filter(|_| part == "ra")?;
    cx.glyph(&rakar).is_some_and(|g| !is_pre_base(g)).then_some(rakar)
}

fn cjct(cx: &AutoContext, glyph: &AutoGlyph, n: &Name<'_>) -> Option<String> {
    if !n.suffix.is_empty() || is_akhand(n.stem) || rakar_lead(n.stem, n.script).is_some() {
        return None;
    }
    let parts = parts(n.stem)?;
    // `ka_iMatra-S` joins a consonant and a vowel sign: abvs or blws forms it.
    let last_part = *parts.last().filter(|p| p.ends_with('a') && !p.ends_with("Matra"))?;
    let mut lead = clusters(cx, &parts, n.script);
    let last = lead.pop()?.full?;
    // `ka_ssa-S` beside the akhand `k_ssa-S`, which akhn forms.
    let before_last = lead.last()?.full.clone();
    // akhn has taken the halant before the last consonant of an akhand, so blwf does not see it.
    let below = formed_below(cx, last_part, n.script).filter(|_| named(cx, last_part, n.script).as_ref() == Some(&last));
    let mut before = 0;
    let mut input = Vec::with_capacity(lead.len().saturating_mul(2).saturating_add(1));
    for cluster in lead {
        before = input.len();
        if let Some(half) = cluster.half {
            input.push(half);
        } else {
            input.push(cluster.full?);
            input.push(halant(cx, n.script)?.to_owned());
        }
    }
    input.push(last);
    let mut code = format!("sub {} by {};\n", input.join(" "), glyph.name);
    if let (Some(consonant), Some(below)) = (before_last, below) {
        input.truncate(before);
        input.extend([consonant, below]);
        code.push_str(&format!("sub {} by {};\n", input.join(" "), glyph.name));
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn glyph(name: &str, category: &str) -> AutoGlyph {
        AutoGlyph {
            name: name.to_owned(),
            codepoints: Vec::new(),
            category: Some(category.to_owned()),
            sub_category: None,
            script: Some("devanagari".to_owned()),
        }
    }

    /// A Devanagari font built in code, in the glyph database's naming.
    fn devanagari() -> AutoContext {
        let glyphs = [
            ("ka-deva", "Letter"),
            ("ja-deva", "Letter"),
            ("nya-deva", "Letter"),
            ("ssa-deva", "Letter"),
            ("ya-deva", "Letter"),
            ("ra-deva", "Letter"),
            ("halant-deva", "Mark"),
            ("nukta-deva", "Mark"),
            ("k-deva", "Letter"),
            ("kaNukta-deva", "Letter"),
            ("k_ssa-deva", "Letter"),
            ("j_nya-deva", "Letter"),
            ("k_ya-deva", "Letter"),
            ("j_ya-deva", "Letter"),
            ("k_ra-deva", "Letter"),
            ("reph-deva", "Mark"),
            ("rakar-deva", "Mark"),
            ("ya-deva.below", "Letter"),
        ];
        AutoContext::new(glyphs.iter().map(|(n, c)| glyph(n, c)).collect(), Arc::default()).unwrap()
    }

    fn code(generator: &Indic, cx: &AutoContext) -> Option<String> {
        let mut entries = generator.generate(cx).unwrap();
        assert!(entries.len() <= 1);
        entries.pop().map(|e| {
            assert_eq!(e.kind, EntryKind::Feature);
            assert_eq!(Some(&e.name.as_str()), generator.names().first());
            e.code
        })
    }

    #[test]
    fn indic_features_from_devanagari_glyph_names() {
        let cx = devanagari();
        let expected = [
            (&NUKT, "sub ka-deva nukta-deva by kaNukta-deva;\n"),
            (&AKHN, "sub ka-deva halant-deva ssa-deva by k_ssa-deva;\nsub ja-deva halant-deva nya-deva by j_nya-deva;\n"),
            (&RPHF, "sub ra-deva halant-deva by reph-deva;\n"),
            (&RKRF, "sub ka-deva halant-deva ra-deva by k_ra-deva;\n"),
            (&BLWF, "sub halant-deva ra-deva by rakar-deva;\nsub halant-deva ya-deva by ya-deva.below;\n"),
            (&HALF, "sub ka-deva halant-deva by k-deva;\n"),
            (
                &CJCT,
                "sub k-deva ya-deva by k_ya-deva;\nsub ka-deva ya-deva.below by k_ya-deva;\nsub ja-deva halant-deva ya-deva by j_ya-deva;\nsub ja-deva ya-deva.below by j_ya-deva;\n",
            ),
        ];
        for (generator, code_expected) in expected {
            assert_eq!(code(generator, &cx).as_deref(), Some(code_expected), "{:?}", generator.names());
        }
    }

    /// Half forms named `.half` or `Half` are half forms, in the conjuncts too, and no half widths.
    #[test]
    fn half_forms_by_every_name() {
        for (half, halfs, conjunct) in [
            ("ka-deva.half", vec!["ka-deva.half"], "ka-deva.half"),
            ("kHalf-deva", vec!["kHalf-deva"], "kHalf-deva"),
            ("kaHalfform-deva", vec!["kaHalfform-deva"], "kaHalfform-deva"),
            ("k-deva", vec!["ka-deva.half", "k-deva"], "k-deva"),
        ] {
            let mut names = vec!["ka-deva", "ya-deva", "halant-deva", "k_ya-deva"];
            names.extend(halfs);
            let cx = AutoContext::new(names.iter().map(|n| glyph(n, "Letter")).collect(), Arc::default()).unwrap();
            assert_eq!(code(&HALF, &cx), Some(format!("sub ka-deva halant-deva by {half};\n")));
            assert_eq!(code(&CJCT, &cx), Some(format!("sub {conjunct} ya-deva by k_ya-deva;\n")));
            let update = super::super::update(&glyphcraft_model::Features::default(), &cx).unwrap();
            assert!(!update.features.features.iter().any(|f| f.name == "hwid"));
        }
    }

    /// Without the halant only nukt is written, and a Devanagari rakar ligature is no conjunct;
    /// rakar ligatures outside Devanagari, Gujarati and Malayalam are conjuncts.
    #[test]
    fn indic_features_need_their_trigger_glyphs() {
        let no_halant = AutoContext::new(
            ["ka-deva", "ra-deva", "nukta-deva", "kaNukta-deva", "k-deva", "reph-deva", "k_ra-deva"].iter().map(|n| glyph(n, "Letter")).collect(),
            Arc::default(),
        )
        .unwrap();
        for generator in [&AKHN, &RPHF, &RKRF, &HALF] {
            assert_eq!(code(generator, &no_halant), None, "{:?}", generator.names());
        }
        assert!(code(&NUKT, &no_halant).is_some());
        assert_eq!(code(&CJCT, &no_halant), None);

        let bengali =
            AutoContext::new(["ka-beng", "ra-beng", "halant-beng", "k_ra-beng"].iter().map(|n| glyph(n, "Letter")).collect(), Arc::default())
                .unwrap();
        assert_eq!(code(&RKRF, &bengali), None);
        assert_eq!(code(&CJCT, &bengali).as_deref(), Some("sub ka-beng halant-beng ra-beng by k_ra-beng;\n"));

        // Where blwf forms the rakar first, the conjunct is reached through it.
        let names = ["sa-gurmukhi", "ka-gurmukhi", "ra-gurmukhi", "halant-gurmukhi", "rakar-gurmukhi", "s_k_ra-gurmukhi"];
        let gurmukhi = AutoContext::new(names.iter().map(|n| glyph(n, "Letter")).collect(), Arc::default()).unwrap();
        assert_eq!(
            code(&CJCT, &gurmukhi).as_deref(),
            Some(
                "sub sa-gurmukhi halant-gurmukhi ka-gurmukhi halant-gurmukhi ra-gurmukhi by s_k_ra-gurmukhi;\nsub sa-gurmukhi halant-gurmukhi ka-gurmukhi rakar-gurmukhi by s_k_ra-gurmukhi;\n"
            )
        );
    }

    /// akhn forms k_ssa before rkrf, half and cjct run, so longer ligatures start from it.
    #[test]
    fn indic_ligatures_that_contain_an_akhand_are_written_from_it() {
        let font = |extra: &[&str]| {
            let mut names = vec!["ka-deva", "ssa-deva", "ya-deva", "ra-deva", "ma-deva", "halant-deva", "k_ssa-deva"];
            names.extend_from_slice(extra);
            AutoContext::new(names.iter().map(|n| glyph(n, "Letter")).collect(), Arc::default()).unwrap()
        };
        let cx = font(&["k_ss_ya-deva", "k_ss_ra-deva", "m_k_ssa-deva"]);
        assert_eq!(code(&RKRF, &cx).as_deref(), Some("sub k_ssa-deva halant-deva ra-deva by k_ss_ra-deva;\n"));
        assert_eq!(
            code(&CJCT, &cx).as_deref(),
            Some("sub k_ssa-deva halant-deva ya-deva by k_ss_ya-deva;\nsub ma-deva halant-deva k_ssa-deva by m_k_ssa-deva;\n")
        );
        let cx = font(&["k_ss-deva", "k_ss_ya-deva"]);
        assert_eq!(code(&HALF, &cx).as_deref(), Some("sub k_ssa-deva halant-deva by k_ss-deva;\n"));
        assert_eq!(code(&CJCT, &cx).as_deref(), Some("sub k_ss-deva ya-deva by k_ss_ya-deva;\n"));
        // blwf forms the ya after the akhand, but has no halant left inside the akhand.
        let cx = font(&["k_ss_ya-deva", "m_k_ssa-deva", "ya-deva.below", "ssa-deva.below"]);
        assert_eq!(
            code(&CJCT, &cx).as_deref(),
            Some(
                "sub k_ssa-deva halant-deva ya-deva by k_ss_ya-deva;\nsub k_ssa-deva ya-deva.below by k_ss_ya-deva;\nsub ma-deva halant-deva k_ssa-deva by m_k_ssa-deva;\n"
            )
        );
    }

    /// Two names for one ligature: the compiler refuses a second rule with the same input.
    #[test]
    fn indic_ligatures_with_one_input_get_one_rule() {
        let names = ["ka-deva", "ya-deva", "ra-deva", "halant-deva", "k_ra-deva", "ka_rakar-deva", "k_ya-deva", "ka_ya-deva"];
        let cx = AutoContext::new(names.iter().map(|n| glyph(n, "Letter")).collect(), Arc::default()).unwrap();
        assert_eq!(code(&RKRF, &cx).as_deref(), Some("sub ka-deva halant-deva ra-deva by k_ra-deva;\n"));
        assert_eq!(code(&CJCT, &cx).as_deref(), Some("sub ka-deva halant-deva ya-deva by k_ya-deva;\n"));
        // Also when each name gives two rules.
        let cx = AutoContext::new(names.iter().chain(&["ya-deva.below"]).map(|n| glyph(n, "Letter")).collect(), Arc::default()).unwrap();
        assert_eq!(code(&CJCT, &cx).as_deref(), Some("sub ka-deva halant-deva ya-deva by k_ya-deva;\nsub ka-deva ya-deva.below by k_ya-deva;\n"));
    }

    #[test]
    fn indic_features_are_not_written_for_latin_fonts() {
        let latin = AutoContext::new(vec![glyph("a", "Letter"), glyph("k-dot", "Letter")], Arc::default()).unwrap();
        for generator in generators() {
            assert!(generator.generate(&latin).unwrap().is_empty());
        }
    }
}
