//! Automatic feature code (M8.9; `docs/spec/12-feature-code.md` § 8): the prefixes, classes and
//! features Update writes from the glyph names, and the merge rules that decide what Update
//! keeps.
//!
//! Rows: `autoFeature.generalRule`, `autoFeature.languageSystems`, `autoClass.general`,
//! `fontInfo.features.updateDetectsNew`, `.optionalAutomatic`, `.manualNotUpdated`,
//! `glyphName.chainedSuffixes` (ordering), `Update Features`; each generator module serves the
//! `autoFeature.<tag>` rows of its tags.
//!
//! Contract:
//! - A [`Generator`] reads an [`AutoContext`] (the exporting glyphs in order, with their
//!   categories, scripts and code points, and the existing entries) and returns the entries it
//!   would write ([`AutoEntry`]), each with code of at most [`MAX_GENERATED_BYTES`]. It never
//!   reads the font directly, so the same generator serves Update and each export target. The
//!   Languagesystems prefix alone also asks which scripts the font's kerning reaches ([`kerned`]),
//!   and the figure sets whether the figures without a suffix are drawn like another set
//!   ([`likeness`]).
//! - Each generator module has a `generators()` function listing its generators;
//!   [`generators`] joins them. Package agents fill their own module and leave this file alone.
//! - [`update`] applies the merge rules: manual entries kept; automatic entries replaced; new
//!   entries added in the reference's tag order; optional entries written only when present.

mod aalt;
mod ccmp;
mod classes;
mod cpsp;
pub mod endings;
mod figures;
mod fractions;
mod indic;
mod indic_positional;
mod joining;
mod kerned;
mod langsys;
mod ligatures;
mod likeness;
mod locl;
mod script_names;
mod suffix;

pub use suffix::slashed_zero_of;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Glyph, GlyphProps, Shape, Snippet, glyph_props};

use crate::lower::{TopLevel, top_level};
use crate::source_map::{EntryKind, EntryRef};
use crate::{FeatureError, variant_names};

pub use aalt::listed_feature;
pub use ccmp::{LacksForm, SoftDottedLetter, is_soft_dotted, soft_dotted_letters};
pub use fractions::FIGURES;
pub use joining::{POSITIONAL_SUFFIXES, positional_forms};
pub use ligatures::rule_of_name;
pub use locl::{KNOWN_FORMS, KnownForm, feature_languages, locl_languages, split_locl};

/// Most bytes of code one generated entry may hold.
pub const MAX_GENERATED_BYTES: usize = 4 << 20;

/// Most anchors read from one glyph into an [`AutoShape`].
pub const MAX_AUTO_ANCHORS: usize = 256;

/// One glyph as the generators see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoGlyph {
    pub name: String,
    pub codepoints: Vec<u32>,
    /// The effective category and subcategory (`Letter`, `Lowercase`), from the glyph or the
    /// glyph database.
    pub category: Option<String>,
    pub sub_category: Option<String>,
    /// The effective script (`latin`, `devanagari`).
    pub script: Option<String>,
}

impl AutoGlyph {
    /// `glyph` with its effective properties. Without a subcategory it takes one from its case (`upper` gives `Uppercase`), as
    /// the glyph database of the reference's later versions gives letters a case and no subcategory.
    pub fn of(glyph: &Glyph, data: &GlyphData) -> Self {
        Self::with_props(glyph, glyph_props(glyph, data, false))
    }

    fn with_props(glyph: &Glyph, props: GlyphProps) -> Self {
        let sub_category = props.sub_category.value.or_else(|| {
            let sub = match props.case.as_deref()? {
                "upper" => "Uppercase",
                "lower" => "Lowercase",
                "smallCaps" => "Smallcaps",
                _ => return None,
            };
            Some(sub.to_string())
        });
        AutoGlyph {
            name: glyph.name.clone(),
            codepoints: glyph.unicodes.clone(),
            category: props.category.value,
            sub_category,
            script: props.script.value,
        }
    }
}

/// An anchor of an [`AutoShape`]: its name and horizontal position.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoAnchor {
    pub name: String,
    pub x: f64,
}

/// What the positional Indic generators read beyond a glyph's name: its production name and,
/// from the first master, its advance width and anchors. Widths and positions are finite.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoShape {
    /// The production name (`uni0C950CBF`), from the glyph or the glyph database.
    pub production: Option<String>,
    pub width: f64,
    /// At most [`MAX_AUTO_ANCHORS`].
    pub anchors: Vec<AutoAnchor>,
}

impl AutoShape {
    /// The horizontal position of the anchor `name`.
    pub fn anchor(&self, name: &str) -> Option<f64> {
        self.anchors.iter().rfind(|a| a.name == name).map(|a| a.x)
    }

    /// The shape with non-finite numbers replaced by 0 and at most [`MAX_AUTO_ANCHORS`] anchors.
    fn checked(mut self) -> Self {
        if !self.width.is_finite() {
            self.width = 0.0;
        }
        self.anchors.truncate(MAX_AUTO_ANCHORS);
        for a in &mut self.anchors {
            if !a.x.is_finite() {
                a.x = 0.0;
            }
        }
        self
    }
}

/// The words the feature syntax reads as keywords where a glyph name may stand.
const RESERVED_WORDS: [&str; 53] = [
    "Character",
    "FeatUILabelNameID",
    "FeatUITooltipTextNameID",
    "IgnoreBaseGlyphs",
    "IgnoreLigatures",
    "IgnoreMarks",
    "MarkAttachmentType",
    "NULL",
    "ParamUILabelNameID",
    "RightToLeft",
    "SampleTextNameID",
    "UseMarkFilteringSet",
    "anchor",
    "anchorDef",
    "anon",
    "anonymous",
    "by",
    "conditionset",
    "contourpoint",
    "cursive",
    "cvParameters",
    "device",
    "enum",
    "enumerate",
    "excludeDFLT",
    "exclude_dflt",
    "feature",
    "from",
    "ignore",
    "include",
    "includeDFLT",
    "include_dflt",
    "language",
    "languagesystem",
    "lookup",
    "lookupflag",
    "mark",
    "markClass",
    "nameid",
    "parameters",
    "pos",
    "position",
    "required",
    "reversesub",
    "rsub",
    "script",
    "sub",
    "substitute",
    "subtable",
    "table",
    "useExtension",
    "valueRecordDef",
    "variation",
];

/// Whether generated code can name the glyph `name`: a letter or `_`, then letters, digits and
/// the punctuation the compiler takes inside a name, and no keyword. A model name may hold
/// anything but control characters (`A copy`, `あ.vert`), and one such name in a rule or class
/// stops the whole feature file from compiling.
pub(crate) fn is_writable(name: &str) -> bool {
    if matches!(name, ".notdef" | ".null") {
        return true;
    }
    let starts = name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
    starts
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'^' | b'|' | b'~'))
        && !RESERVED_WORDS.contains(&name)
}

/// What the generators read: the target's exporting glyphs in the font's order and the entries
/// the font has. Glyphs whose names the feature syntax cannot write are left out.
#[derive(Clone, Debug, Default)]
pub struct AutoContext {
    glyphs: Vec<AutoGlyph>,
    index: HashMap<String, usize>,
    existing: Arc<Features>,
    shapes: HashMap<String, AutoShape>,
    /// The first glyph left out for its name, and how many there are.
    unwritable: Option<(String, usize)>,
    /// The script tags `GPOS` needs for the letters left out for their names, each once: kerning
    /// and marks are generated for them all the same, and a language system names no glyph.
    unwritable_gpos_tags: Vec<String>,
    /// The font, when it has kerning: the kerning decides language systems.
    source: Option<Arc<kerned::Source>>,
    /// The font the glyphs are of, for what only their drawings say ([`likeness`]).
    font: Option<Font>,
    /// The style the figures without a suffix are drawn in, once it was asked for ([`figures`]).
    plain_figures: OnceLock<Option<figures::Style>>,
    /// The files the code by hand includes, by name, with their text ([`AutoContext::with_included`]).
    included: Vec<(String, Arc<str>)>,
}

/// What the generators measure ([`AutoContext::measured`]), by glyph name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    /// The whole drawing and the width, in every master.
    pub drawings: HashSet<String>,
    /// The width and where the anchors stand, in the first master.
    pub places: HashSet<String>,
}

impl Measured {
    pub fn is_empty(&self) -> bool {
        self.drawings.is_empty() && self.places.is_empty()
    }
}

/// The exporting glyphs of `font`, or those of `glyphs` it has, each once.
fn chosen_glyphs<'a>(font: &'a Font, glyphs: Option<&[String]>) -> Vec<&'a Glyph> {
    match glyphs {
        Some(names) => {
            let mut seen = HashSet::new();
            names.iter().filter(|n| seen.insert(n.as_str())).filter_map(|n| font.glyphs.get(n)).map(|g| &**g).collect()
        }
        None => font.glyphs.iter().filter(|g| g.export).map(|g| &**g).collect(),
    }
}

impl AutoContext {
    /// Update adds nothing beside what these included files, given by name and text, write at their top level.
    pub fn with_included(self, included: Vec<(String, Arc<str>)>) -> Self {
        AutoContext { included, ..self }
    }

    /// Refused: more than `glyphcraft_model::MAX_GLYPHS` glyphs.
    pub fn new(mut glyphs: Vec<AutoGlyph>, existing: Arc<Features>) -> Result<Self, FeatureError> {
        if glyphs.len() > glyphcraft_model::MAX_GLYPHS {
            return Err(FeatureError::Limit { what: "glyphs", limit: glyphcraft_model::MAX_GLYPHS });
        }
        let given = glyphs.len();
        let first = glyphs.iter().find(|g| !is_writable(&g.name)).map(|g| g.name.clone());
        let mut unwritable_gpos_tags: Vec<String> = Vec::new();
        for tag in glyphs.iter().filter(|g| !is_writable(&g.name)).filter_map(script_names::own_gpos_tag) {
            if !unwritable_gpos_tags.contains(&tag) {
                unwritable_gpos_tags.push(tag);
            }
        }
        glyphs.retain(|g| is_writable(&g.name));
        let unwritable = first.map(|name| (name, given.saturating_sub(glyphs.len())));
        let index = glyphs.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
        Ok(Self {
            glyphs,
            index,
            existing,
            shapes: HashMap::new(),
            unwritable,
            unwritable_gpos_tags,
            source: None,
            font: None,
            plain_figures: OnceLock::new(),
            included: Vec::new(),
        })
    }

    /// The context with these production names, widths and anchors; shapes of glyphs it lacks
    /// are dropped.
    pub fn with_shapes(mut self, shapes: impl IntoIterator<Item = (String, AutoShape)>) -> Self {
        for (name, shape) in shapes {
            if self.index.contains_key(&name) {
                self.shapes.insert(name, shape.checked());
            }
        }
        self
    }

    /// The context of `font`'s exporting glyphs (or of `glyphs`, an export target's glyph set,
    /// when given), with properties from `data` ([`AutoGlyph::of`]).
    pub fn from_font(font: &Font, data: &GlyphData, glyphs: Option<&[String]>) -> Result<Self, FeatureError> {
        if glyphs.is_some_and(|names| names.len() > glyphcraft_model::MAX_GLYPHS) {
            return Err(FeatureError::Limit { what: "glyphs", limit: glyphcraft_model::MAX_GLYPHS });
        }
        let chosen = chosen_glyphs(font, glyphs);
        let master = font.masters.first().map(|m| m.id.as_str());
        let mut out = Vec::with_capacity(chosen.len());
        let mut shapes = Vec::with_capacity(chosen.len());
        for glyph in chosen {
            let props = glyph_props(glyph, data, false);
            let layer = master.and_then(|m| glyph.layer(m));
            shapes.push((
                glyph.name.clone(),
                AutoShape {
                    production: props.production_name.value.clone(),
                    width: layer.map_or(0.0, |l| l.width),
                    anchors: layer
                        .map(|l| l.anchors.iter().take(MAX_AUTO_ANCHORS).map(|a| AutoAnchor { name: a.name.clone(), x: a.x }).collect())
                        .unwrap_or_default(),
                },
            ));
            out.push(AutoGlyph::with_props(glyph, props));
        }
        let mut cx = Self::new(out, font.features.clone())?.with_shapes(shapes);
        // The parts of a font are shared, so a clone is a handful of pointers.
        cx.font = Some(font.clone());
        if !font.kerning.ltr.is_empty() || !font.kerning.rtl.is_empty() || !font.kerning.context.is_empty() {
            cx.source = Some(Arc::new(kerned::Source { font: font.clone(), data: data.clone(), glyphs: glyphs.map(<[String]>::to_vec) }));
        }
        Ok(cx)
    }

    pub fn glyphs(&self) -> &[AutoGlyph] {
        &self.glyphs
    }

    pub fn glyph(&self, name: &str) -> Option<&AutoGlyph> {
        self.index.get(name).and_then(|&i| self.glyphs.get(i))
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub fn existing(&self) -> &Features {
        &self.existing
    }

    /// The glyphs whose drawings, widths or anchor places the generators go by. Everything else they read is what the
    /// glyphs, their anchors and their components are called, and which glyphs kern. A generator that begins to
    /// measure a glyph names it here.
    pub fn measured(&self) -> Measured {
        let mut out = Measured { drawings: figures::measured(self).into_iter().map(str::to_string).collect(), places: HashSet::new() };
        // A drawing holds those of its components.
        let mut todo: Vec<String> = out.drawings.iter().cloned().collect();
        while let Some(name) = todo.pop() {
            let Some(glyph) = self.font.as_ref().and_then(|font| font.glyphs.get(&name)) else { continue };
            for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape
                    && out.drawings.insert(c.glyph.clone())
                {
                    todo.push(c.glyph.clone());
                }
            }
        }
        if self.existing.features.iter().any(|e| e.automatic && e.name == "pres") {
            out.places = indic_positional::measured(self).into_iter().map(str::to_string).collect();
        }
        out
    }

    /// The production name, width and anchors of `name`, when known. A generator that goes by the width or where an
    /// anchor stands names the glyph in [`AutoContext::measured`].
    pub fn shape(&self, name: &str) -> Option<&AutoShape> {
        self.shapes.get(name)
    }
}

/// An entry a generator writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoEntry {
    pub kind: EntryKind,
    /// The feature tag, or the class or prefix name.
    pub name: String,
    pub code: String,
    /// Written by Update only when the font already has the entry (`fontInfo.features.optionalAutomatic`).
    pub optional: bool,
}

/// One generator of automatic code.
pub trait Generator: Sync {
    /// The entry names (feature tags, class or prefix names) it may write, in the reference's
    /// order.
    fn names(&self) -> &'static [&'static str];

    /// The kind of entry it writes under those names.
    fn kind(&self) -> EntryKind {
        EntryKind::Feature
    }

    /// The entries it writes for `cx`; none when the glyphs do not call for them.
    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError>;
}

/// Every generator, in the order Update runs them.
pub fn generators() -> Vec<&'static dyn Generator> {
    let mut all = Vec::new();
    all.extend(langsys::generators());
    all.extend(classes::generators());
    all.extend(aalt::generators());
    all.extend(ccmp::generators());
    all.extend(locl::generators());
    all.extend(suffix::generators());
    all.extend(figures::generators());
    all.extend(fractions::generators());
    all.extend(ligatures::generators());
    all.extend(indic::generators());
    all.extend(indic_positional::generators());
    all.extend(cpsp::generators());
    all
}

/// What [`update`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateReport {
    /// The entries after the update.
    pub features: Features,
    /// Entries added, as (kind, name).
    pub added: Vec<(EntryKind, String)>,
    /// Automatic entries whose code changed.
    pub updated: Vec<(EntryKind, String)>,
    /// Automatic entries removed because their generator no longer writes them (the glyphs that
    /// called for them are gone).
    pub removed: Vec<(EntryKind, String)>,
    /// Entries Update recognised but does not generate, and a glyph no rule could name, with the
    /// reason.
    pub not_generated: Vec<(String, String)>,
    /// Features that belong before another one and stand after it.
    pub misplaced: Vec<Misplaced>,
}

/// A feature that comes too late to change what an earlier one has replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misplaced {
    pub name: String,
    /// The first feature it belongs before.
    pub before: String,
    pub message: String,
}

/// The features for small capitals in `features` that stand after a ligature of letters they replace: the ligature has
/// taken the letters, and stays as it is in small capitals. The order of a font's features is the person's, so Update
/// says it and moves nothing.
fn misplaced(features: &[Snippet]) -> Vec<Misplaced> {
    // The inputs of the rules that stand on a line of their own, as generated code has them.
    let inputs = |code: &'_ str| -> Vec<Vec<String>> {
        let rules = code.lines().filter_map(|l| l.trim().strip_prefix("sub ")?.split_once(" by "));
        rules.map(|(input, _)| input.split_whitespace().map(str::to_string).collect()).collect()
    };
    let on = || features.iter().filter(|e| !e.disabled);
    let mut out = Vec::new();
    for (at, late) in on().enumerate().filter(|(_, e)| matches!(e.name.as_str(), "smcp" | "c2sc" | "pcap" | "c2pc")) {
        let letters: HashSet<String> = inputs(&late.code).into_iter().filter(|i| i.len() == 1).flatten().collect();
        let joined = on().take(at).filter(|e| matches!(e.name.as_str(), "liga" | "dlig" | "hlig" | "rlig" | "clig")).find_map(|early| {
            let rule = inputs(&early.code).into_iter().find(|i| i.len() > 1 && i.iter().all(|g| letters.contains(g)))?;
            Some((early.name.clone(), rule.join(" and ")))
        });
        if let Some((before, joined)) = joined {
            let name = late.name.clone();
            let message =
                format!("{name} comes after {before}, so {joined} join first and do not become small capitals. Put {name} before {before}.");
            out.push(Misplaced { name, before, message });
        }
    }
    out
}

/// The entries computed from Update's merged list rather than from the glyphs alone.
const DERIVED: [&str; 2] = ["aalt", langsys::NAME];

/// The order in which Update places the features it adds. `ssXX` and `cvXX` stand for the
/// numbered sets, in number order. The small capitals come before the ligatures: `f i` becomes `f.sc i.sc`, then
/// `f_i.sc` where the font has it; the other way round `f_i` would hide its letters from them.
const FEATURE_ORDER: &[&str] = &[
    "aalt", "ccmp", "locl", "nukt", "akhn", "rphf", "rkrf", "pref", "blwf", "half", "vatu", "cjct", "pres", "abvs", "blws", "psts", "subs", "sinf",
    "sups", "numr", "dnom", "frac", "afrc", "ordn", "lnum", "pnum", "tnum", "onum", "zero", "c2sc", "smcp", "c2pc", "pcap", "case", "isol", "init",
    "medi", "med2", "fina", "fin2", "fin3", "dlig", "liga", "hlig", "rlig", "hist", "titl", "swsh", "ornm", "salt", "ssXX", "cvXX", "ital", "fwid",
    "hwid", "pwid", "qwid", "twid", "hkna", "vkna", "pkna", "hojo", "ruby", "vert", "vrt2", "cpsp",
];

/// Where `name` sorts among the entries Update adds; names outside the order sort last, in the
/// order generated.
fn rank(kind: EntryKind, name: &str) -> usize {
    if kind != EntryKind::Feature {
        return 0;
    }
    let numbered = |prefix: &str| {
        let n: usize = name.strip_prefix(prefix).filter(|d| d.len() == 2 && d.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
        let base = FEATURE_ORDER.iter().position(|t| t.get(..2) == Some(prefix) && t.ends_with("XX"))?;
        Some(base * 100 + n)
    };
    numbered("ss").or_else(|| numbered("cv")).or_else(|| FEATURE_ORDER.iter().position(|t| *t == name).map(|i| i * 100)).unwrap_or(usize::MAX)
}

fn list_mut(features: &mut Features, kind: EntryKind) -> &mut Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &mut features.prefixes,
        EntryKind::Class => &mut features.classes,
        EntryKind::Feature => &mut features.features,
    }
}

fn list(features: &Features, kind: EntryKind) -> &[Snippet] {
    match kind {
        EntryKind::Prefix => &features.prefixes,
        EntryKind::Class => &features.classes,
        EntryKind::Feature => &features.features,
    }
}

/// Whether some generator may write an entry of this kind and name: a class named `case` is not
/// the feature of that name.
pub fn is_generated(kind: EntryKind, name: &str) -> bool {
    generators().iter().any(|g| g.kind() == kind && g.names().contains(&name))
}

/// Where Update puts a new entry `name` among `snippets`, those of its kind: before the first entry that sorts after it,
/// or last; aalt and the Languagesystems prefix go first.
pub fn place_of(snippets: &[Snippet], kind: EntryKind, name: &str) -> usize {
    let r = rank(kind, name);
    let at = if kind == EntryKind::Feature && name != "aalt" {
        snippets.iter().position(|s| rank(kind, &s.name) != usize::MAX && rank(kind, &s.name) > r).unwrap_or(snippets.len())
    } else if name == "aalt" || (kind == EntryKind::Prefix && name == langsys::NAME) {
        0
    } else {
        snippets.len()
    };
    // vatu calls lookups the rkrf entry defines, and a lookup is defined before it is called.
    if kind == EntryKind::Feature && name == "vatu" {
        at.max(snippets.iter().rposition(|s| s.name == "rkrf").map_or(0, |i| i.saturating_add(1)))
    } else {
        at
    }
}

/// The code `entry` gets when Update writes `code`: the names of a character variant stay in front of its rules, as
/// nothing else holds them.
fn written_over(kind: EntryKind, entry: &Snippet, code: &str) -> String {
    if kind == EntryKind::Feature && variant_names::is_variant(&entry.name) { variant_names::kept(&entry.code, code) } else { code.to_string() }
}

/// Puts `entry` into `entries` by Update's rules for one entry: an automatic entry of that name
/// takes its code (all of them, when the name is repeated); a new entry goes where [`place_of`]
/// says.
fn merge_one(entries: &mut Features, entry: AutoEntry, report: &mut UpdateReport) {
    let kind = entry.kind;
    let snippets = list_mut(entries, kind);
    if snippets.iter().any(|s| s.name == entry.name) {
        for s in snippets.iter_mut().filter(|s| s.name == entry.name && s.automatic) {
            let code = written_over(kind, s, &entry.code);
            if s.code != code {
                s.code = code;
                if !report.updated.iter().any(|(k, n)| *k == kind && *n == entry.name) {
                    report.updated.push((kind, entry.name.clone()));
                }
            }
        }
        return;
    }
    if entry.optional {
        return;
    }
    let at = place_of(snippets, kind, &entry.name);
    report.added.push((kind, entry.name.clone()));
    snippets.insert(at, Snippet { name: entry.name, code: entry.code, automatic: true, ..Snippet::default() });
}

/// [`merge_one`], unless the font lacks the entry and one of the prefixes and included files `written` says it by hand.
fn merge_unwritten(entries: &mut Features, entry: AutoEntry, written: &[(String, TopLevel)], report: &mut UpdateReport) {
    let by_hand = |code: &TopLevel| match entry.kind {
        EntryKind::Feature => code.features.contains(&entry.name),
        EntryKind::Prefix => entry.name == langsys::NAME && code.languagesystem,
        EntryKind::Class => false,
    };
    if !entry.optional
        && !list(entries, entry.kind).iter().any(|s| s.name == entry.name)
        && let Some((place, _)) = written.iter().find(|(_, code)| by_hand(code))
    {
        report.not_generated.push((entry.name.clone(), format!("{place} writes it by hand")));
        return;
    }
    merge_one(entries, entry, report);
}

/// Update: every generator run on `cx`, merged into `entries`:
/// - manual entries are kept as they are, and so are automatic entries no generator knows;
/// - an automatic entry takes the code its generator writes now, and is removed when the
///   generator writes nothing (the glyphs that called for it are gone);
/// - an entry the font lacks is added in [`FEATURE_ORDER`], unless it is optional (the classes,
///   cpsp), which Update only refreshes;
/// - a feature that a prefix writes as a `feature tag { … }` block (a UFO's feature file is one
///   prefix) is not added beside it, nor is the Languagesystems prefix beside `languagesystem`
///   statements in another one or in an included file, since the compiler refuses a second `languagesystem DFLT dflt;`:
///   they are listed in [`UpdateReport::not_generated`];
/// - aalt and the Languagesystems prefix are computed last, from the merged features.
pub fn update(entries: &Features, cx: &AutoContext) -> Result<UpdateReport, FeatureError> {
    regenerate(entries, cx, Entries::Added)
}

/// [`update`] of the entries the font has, adding none, as an export refreshes them: aalt and the
/// Languagesystems prefix are computed from what is there, so they name no feature the font lacks.
pub fn refresh(entries: &Features, cx: &AutoContext) -> Result<UpdateReport, FeatureError> {
    regenerate(entries, cx, Entries::Kept)
}

/// [`refresh`] once glyphs are gone from the font for good: an automatic class without a glyph left goes with them, also
/// where code still names it. The caller says where.
pub fn refresh_after_removal(entries: &Features, cx: &AutoContext) -> Result<UpdateReport, FeatureError> {
    regenerate(entries, cx, Entries::Cut)
}

/// What [`regenerate`] does with entries beyond writing those anew that there is something for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entries {
    /// Those the font lacks are added.
    Added,
    /// None is added, and a class that the staying code names stays without a glyph.
    Kept,
    /// None is added, and every class without a glyph goes.
    Cut,
}

/// The automatic classes of `entries` that the staying code names: what is written by hand, and what is `generated` now.
fn classes_named(entries: &Features, generated: &[AutoEntry]) -> Vec<String> {
    let kinds = [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature];
    let by_hand = kinds.into_iter().flat_map(|kind| list(entries, kind).iter().map(move |s| (kind, s)));
    let by_hand = by_hand.filter(|(kind, s)| !s.disabled && (!s.automatic || !is_generated(*kind, &s.name))).map(|(_, s)| s.code.as_str());
    let staying: Vec<&str> = by_hand.chain(generated.iter().map(|entry| entry.code.as_str())).collect();
    let of_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
    let names = |code: &str, name: &str| code.split('@').skip(1).any(|rest| rest.strip_prefix(name).is_some_and(|after| !after.starts_with(of_name)));
    let classes = entries.classes.iter().filter(|class| class.automatic && !class.disabled);
    classes.filter(|class| staying.iter().any(|code| names(code, &class.name))).map(|class| class.name.clone()).collect()
}

fn regenerate(entries: &Features, cx: &AutoContext, mode: Entries) -> Result<UpdateReport, FeatureError> {
    let add = mode == Entries::Added;
    let mut generated = Vec::new();
    for generator in generators() {
        if generator.names().iter().any(|n| DERIVED.contains(n)) {
            continue;
        }
        generated.extend(generator.generate(cx)?);
    }
    let mut report = UpdateReport::default();
    if let Some((name, count)) = &cx.unwritable {
        let others = count.saturating_sub(1);
        let more = if others == 0 { String::new() } else { format!(" (the same for other glyphs: {others})") };
        report.not_generated.push((name.clone(), format!("its name cannot be written in feature code, so no generated rule uses the glyph{more}")));
    }
    // A class that code names stays in an export that has none of its glyphs: the rules that need them are then left out with
    // them, while code that names a class the font lacks does not compile.
    let named: Vec<String> = if mode == Entries::Kept { classes_named(entries, &generated) } else { Vec::new() };
    let mut merged = entries.clone();
    for kind in [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature] {
        list_mut(&mut merged, kind).retain(|s| {
            let stays = !s.automatic
                || !is_generated(kind, &s.name)
                || DERIVED.contains(&s.name.as_str())
                || (kind == EntryKind::Class && named.contains(&s.name))
                || generated.iter().any(|e| e.kind == kind && e.name == s.name);
            if !stays && !report.removed.iter().any(|(k, n)| *k == kind && *n == s.name) {
                report.removed.push((kind, s.name.clone()));
            }
            stays
        });
    }
    let wanted = |merged: &Features, entry: &AutoEntry| add || list(merged, entry.kind).iter().any(|s| s.name == entry.name);
    let prefixes = merged.prefixes.iter().filter(|p| !p.disabled && p.name != langsys::NAME);
    let mut written: Vec<(String, TopLevel)> = prefixes.map(|p| (format!("the prefix `{}`", p.name), top_level(&p.code))).collect();
    written.extend(cx.included.iter().map(|(name, code)| (format!("the included file `{name}`"), top_level(code))));
    for entry in generated {
        if wanted(&merged, &entry) {
            merge_unwritten(&mut merged, entry, &written, &mut report);
        }
    }

    let features = merged.features.iter().map(|s| (s.name.as_str(), s.code.as_str(), s.disabled));
    let aalt = aalt::code_for(features)?;
    let aalt_manual = merged.features.iter().any(|s| s.name == "aalt" && !s.automatic);
    match aalt {
        Some(code) => {
            let entry = AutoEntry { kind: EntryKind::Feature, name: "aalt".into(), code, optional: false };
            if wanted(&merged, &entry) {
                merge_unwritten(&mut merged, entry, &written, &mut report);
            }
        }
        None if !aalt_manual && merged.features.iter().any(|s| s.name == "aalt") => {
            merged.features.retain(|s| s.name != "aalt");
            report.removed.push((EntryKind::Feature, "aalt".into()));
        }
        None => {}
    }
    let mut entry = AutoEntry { kind: EntryKind::Prefix, name: langsys::NAME.into(), code: String::new(), optional: false };
    if wanted(&merged, &entry) {
        entry.code = langsys::code_for(&merged, cx);
        merge_unwritten(&mut merged, entry, &written, &mut report);
    }

    report.misplaced = misplaced(&merged.features);
    report.features = merged;
    Ok(report)
}

/// Update Entry: one automatic entry regenerated, the rest left as they are. aalt and the
/// Languagesystems prefix describe the entries as they are, not those Update would add. An entry
/// whose generator no longer writes it keeps its place with empty code. Refused: a manual entry,
/// or one no generator writes.
pub fn update_entry(entries: &Features, entry: EntryRef, cx: &AutoContext) -> Result<Features, FeatureError> {
    let snippet = list(entries, entry.kind).get(entry.index).ok_or_else(|| FeatureError::Unsupported("there is no such entry".to_string()))?;
    if !snippet.automatic {
        return Err(FeatureError::Unsupported(format!("`{}` is written by hand; Update leaves it alone", snippet.name)));
    }
    if !is_generated(entry.kind, &snippet.name) {
        return Err(FeatureError::Unsupported(format!("no automatic code is written for `{}`", snippet.name)));
    }
    let code = match (entry.kind, snippet.name.as_str()) {
        (EntryKind::Feature, "aalt") => {
            aalt::code_for(entries.features.iter().map(|s| (s.name.as_str(), s.code.as_str(), s.disabled)))?.unwrap_or_default()
        }
        (EntryKind::Prefix, langsys::NAME) => langsys::code_for(entries, cx),
        _ => {
            let report = update(entries, cx)?;
            // A manual entry of the same name may stand before this one.
            let written = list(&report.features, entry.kind).iter().find(|s| s.automatic && s.name == snippet.name);
            // Its names are those of the first entry of the name, which may be another one.
            written.map(|s| variant_names::without_block(&s.code)).unwrap_or_default()
        }
    };
    let code = written_over(entry.kind, snippet, &code);
    let mut out = entries.clone();
    if let Some(s) = list_mut(&mut out, entry.kind).get_mut(entry.index) {
        s.code = code;
    }
    Ok(out)
}

/// The code the generators write for one entry; `None` when they write none.
pub fn generated_code(cx: &AutoContext, kind: EntryKind, name: &str) -> Result<Option<String>, FeatureError> {
    if DERIVED.contains(&name) {
        return Ok(None);
    }
    for generator in generators().iter().filter(|g| g.kind() == kind && g.names().contains(&name)) {
        if let Some(entry) = generator.generate(cx)?.into_iter().find(|e| e.name == name) {
            return Ok(Some(entry.code));
        }
    }
    Ok(None)
}

/// The code Update gives the Languagesystems prefix beside `entries`.
pub fn language_systems(entries: &Features, cx: &AutoContext) -> String {
    langsys::code_for(entries, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(name: &str, sub: Option<&str>) -> AutoGlyph {
        let category = sub.map(|_| "Letter".to_string());
        AutoGlyph { name: name.into(), category, sub_category: sub.map(Into::into), ..AutoGlyph::default() }
    }

    fn entry(name: &str, code: &str, automatic: bool) -> Snippet {
        Snippet { name: name.into(), code: code.into(), automatic, ..Snippet::default() }
    }

    fn names(list: &[Snippet]) -> Vec<&str> {
        list.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn update_keeps_manual_entries_refreshes_automatic_ones_and_adds_new_ones_in_order() {
        let glyphs = ["A", "a", "b", "f", "a.sc", "b.sc", "f_f"]
            .iter()
            .map(|n| glyph(n, n.chars().next().filter(|c| c.is_ascii_uppercase()).map(|_| "Uppercase").or(Some("Lowercase"))))
            .collect();
        let entries = Features {
            prefixes: Vec::new(),
            classes: vec![entry("Uppercase", "B\n", true)],
            features: vec![
                entry("calt", "sub a' b by b;", false),
                entry("smcp", "sub a by a.sc;", true),
                entry("ss05", "sub a by a.ss05;", true),
                entry("case", "# by hand", false),
            ],
        };
        let cx = AutoContext::new(glyphs, Arc::new(entries.clone())).unwrap();
        let report = update(&entries, &cx).unwrap();
        let f = &report.features;
        assert_eq!(names(&f.features), ["aalt", "calt", "c2sc", "smcp", "case", "liga"]);
        assert_eq!(f.features.get(3).map(|s| s.code.as_str()), Some("sub a by a.sc;\nsub b by b.sc;\n"));
        assert_eq!(f.features.get(4).map(|s| s.code.as_str()), Some("# by hand"), "manual code is left alone");
        assert_eq!(f.features.first().map(|s| s.code.as_str()), Some("feature calt;\nfeature c2sc;\nfeature smcp;\n"));
        assert_eq!(names(&f.classes), ["Uppercase"], "optional classes are refreshed, never added");
        assert_eq!(f.classes.first().map(|s| s.code.as_str()), Some("A\n"));
        assert_eq!(names(&f.prefixes), ["Languagesystems"]);
        assert_eq!(f.prefixes.first().map(|s| s.code.as_str()), Some("languagesystem DFLT dflt;\n"));
        assert_eq!(report.removed, [(EntryKind::Feature, "ss05".to_string())]);
        assert!(report.added.contains(&(EntryKind::Feature, "liga".to_string())), "{:?}", report.added);
        assert!(report.updated.contains(&(EntryKind::Feature, "smcp".to_string())));
        assert!(report.not_generated.is_empty());

        // A refresh adds nothing, and aalt lists only the features that are there.
        let mut stored = entries.clone();
        stored.features.insert(0, entry("aalt", "", true));
        let refreshed = refresh(&stored, &cx).unwrap().features;
        assert_eq!(names(&refreshed.features), ["aalt", "calt", "smcp", "case"]);
        assert_eq!(refreshed.features.first().map(|s| s.code.as_str()), Some("feature calt;\nfeature smcp;\n"));
        assert_eq!(refreshed.features.get(2).map(|s| s.code.as_str()), Some("sub a by a.sc;\nsub b by b.sc;\n"));
        assert!(refreshed.prefixes.is_empty());

        // Update Entry: one entry, nothing else.
        let one = update_entry(&entries, EntryRef { kind: EntryKind::Feature, index: 1 }, &cx).unwrap();
        assert_eq!(names(&one.features), names(&entries.features));
        assert_eq!(one.features.get(1).map(|s| s.code.as_str()), Some("sub a by a.sc;\nsub b by b.sc;\n"));
        assert!(update_entry(&entries, EntryRef { kind: EntryKind::Feature, index: 0 }, &cx).is_err(), "manual");
        assert!(update_entry(&entries, EntryRef { kind: EntryKind::Feature, index: 9 }, &cx).is_err(), "no such entry");
        // Again: nothing changes.
        let again = update(&report.features, &cx).unwrap();
        assert_eq!(again.features, report.features);
        assert!(again.added.is_empty() && again.updated.is_empty() && again.removed.is_empty());
    }

    #[test]
    fn update_does_not_add_what_a_prefix_writes_by_hand() {
        let glyphs = || ["f", "b", "f_f", "b.sc"].iter().map(|n| glyph(n, Some("Lowercase"))).collect::<Vec<_>>();
        let run = |entries: &Features| update(entries, &AutoContext::new(glyphs(), Arc::new(entries.clone())).unwrap()).unwrap();
        // A UFO's feature file, read as one prefix.
        let code = "languagesystem DFLT dflt;\nfeature liga useExtension {\n sub f f by f_f;\n} liga;\n# feature smcp { } smcp;\n";
        let mut entries = Features { prefixes: vec![entry("features", code, false)], ..Features::default() };
        let report = run(&entries);
        assert_eq!(names(&report.features.prefixes), ["features"]);
        assert_eq!(names(&report.features.features), ["aalt", "smcp"], "a comment writes no feature");
        let listed: Vec<&str> = report.not_generated.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(listed, ["liga", langsys::NAME]);
        // A prefix that is switched off writes nothing.
        entries.prefixes[0].disabled = true;
        let report = run(&entries);
        assert!(names(&report.features.features).contains(&"liga") && report.not_generated.is_empty());
        // An automatic entry the font has is refreshed whatever the prefix says.
        entries.prefixes[0].disabled = false;
        entries.features.push(entry("liga", "", true));
        let liga = run(&entries).features.features.into_iter().find(|s| s.name == "liga").unwrap();
        assert!(liga.code.contains("sub f f by f_f;"), "{}", liga.code);
    }

    fn prefix(name: &str, code: &str) -> Snippet {
        entry(name, code, false)
    }

    /// `A copy` and `あ.vert` are names a font may hold and feature code may not; so are the
    /// syntax's own words. They stay out of rules and classes, and Update says so.
    #[test]
    fn glyphs_whose_names_cannot_be_written_stay_out_of_the_code() {
        let names_given = ["a", "a.ss01", "A copy", "A copy.ss01", "あ", "あ.ss01", "mark", "mark.ss01", "ka-deva", "ka-deva.ss01", "_x", "2.ss01"];
        let glyphs = names_given.iter().map(|n| glyph(n, None)).collect();
        let entries = Features { classes: vec![entry("All", "", true)], ..Features::default() };
        let cx = AutoContext::new(glyphs, Arc::new(entries.clone())).unwrap();
        let report = update(&entries, &cx).unwrap();
        let code = |list: &[Snippet], name: &str| list.iter().find(|s| s.name == name).map(|s| s.code.clone()).unwrap_or_default();
        assert_eq!(code(&report.features.features, "ss01"), "sub a by a.ss01;\nsub ka-deva by ka-deva.ss01;\n");
        assert_eq!(code(&report.features.classes, "All"), "a\na.ss01\nmark.ss01\nka-deva\nka-deva.ss01\n_x\n");
        assert_eq!(report.not_generated.len(), 1);
        assert!(report.not_generated.iter().any(|(n, why)| n == "A copy" && why.contains("other glyphs: 5")), "{:?}", report.not_generated);
    }

    /// The compiler refuses a second `languagesystem DFLT dflt;`, so a font whose own prefix has
    /// one keeps it alone.
    #[test]
    fn update_leaves_language_systems_written_in_another_prefix_alone() {
        let own = prefix("Prefix", "# all of it\nlanguagesystem DFLT dflt;\nlanguagesystem latn dflt;\n");
        let cx = AutoContext::new(vec![glyph("a", None)], Arc::default()).unwrap();
        let entries = Features { prefixes: vec![own.clone()], ..Features::default() };
        let report = update(&entries, &cx).unwrap();
        assert_eq!(report.features.prefixes, std::slice::from_ref(&own));
        // A disabled prefix, or one that only mentions the word, declares nothing.
        for other in [Snippet { disabled: true, ..own }, prefix("Prefix", "# languagesystem DFLT dflt;\n@x = [a];")] {
            let entries = Features { prefixes: vec![other], ..Features::default() };
            assert_eq!(names(&update(&entries, &cx).unwrap().features.prefixes), ["Languagesystems", "Prefix"]);
        }
    }

    /// An automatic class or prefix that shares a feature's name is not that feature.
    #[test]
    fn update_keeps_an_automatic_class_named_like_a_feature() {
        let entries = Features { classes: vec![entry("case", "a b", true)], ..Features::default() };
        let cx = AutoContext::new(vec![glyph("a", None), glyph("b", None)], Arc::new(entries.clone())).unwrap();
        let report = update(&entries, &cx).unwrap();
        assert_eq!(report.features.classes, entries.classes);
        assert!(report.removed.is_empty(), "{:?}", report.removed);
        assert!(update_entry(&entries, EntryRef { kind: EntryKind::Class, index: 0 }, &cx).is_err());
    }

    /// vatu calls the lookups of rkrf, so it is added after an rkrf that stands late in the list.
    #[test]
    fn update_adds_vatu_after_the_rkrf_whose_lookups_it_calls() {
        let rkrf = "lookup rakar {\n\tsub ka-deva halant-deva ra-deva by k_ra-deva;\n} rakar;\n";
        let entries =
            Features { features: vec![entry("calt", "", false), entry("dlig", "# none", false), entry("rkrf", rkrf, false)], ..Features::default() };
        let cx = AutoContext::new(vec![glyph("ka-deva", None)], Arc::new(entries.clone())).unwrap();
        let report = update(&entries, &cx).unwrap();
        let order = names(&report.features.features);
        let at = |tag: &str| order.iter().position(|t| *t == tag);
        assert_eq!(at("vatu"), at("rkrf").map(|i| i + 1), "{order:?}");
    }

    /// Update Entry touches one entry, so what it writes describes the others as they are.
    #[test]
    fn update_entry_reads_the_entries_the_font_has() {
        let glyphs = ["a", "a.sc", "b", "b.ss01"].iter().map(|n| glyph(n, Some("Lowercase"))).collect();
        let entries = Features {
            features: vec![entry("aalt", "", true), entry("ss01", "sub b by b.ss01;", false), entry("ss01", "", true)],
            ..Features::default()
        };
        let cx = AutoContext::new(glyphs, Arc::new(entries.clone())).unwrap();
        let code = |index: usize| {
            let updated = update_entry(&entries, EntryRef { kind: EntryKind::Feature, index }, &cx).unwrap();
            updated.features.get(index).map(|s| s.code.clone()).unwrap_or_default()
        };
        // smcp is not in the font: aalt does not name it.
        assert_eq!(code(0), "feature ss01;\n");
        // The automatic ss01 takes generated code, not that of the manual one before it.
        assert_eq!(code(2), "sub b by b.ss01;\n");
    }
}
