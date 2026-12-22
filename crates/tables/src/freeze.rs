//! Feature freezing (H10.cli.1; row `font.freezeFeatures`): a compiled font whose `cmap` points
//! each character at the glyph the chosen `GSUB` features give it, so an app without OpenType
//! feature support shows those glyphs.
//!
//! The options and their behaviour follow the feature freezer of
//! fonttools-opentype-feature-freezer (https://github.com/twardoch/fonttools-opentype-feature-freezer,
//! Apache License 2.0, Adam Twardoch and contributors; see NOTICE): feature tags, a script and
//! language, a suffix for the family names, search-and-replace in the names, the frozen features
//! added to the version string, and glyph names removed.
//!
//! What is followed, for the chosen script and language system:
//! - the lookups of the chosen features, applied in lookup-list order, as a shaper applies them;
//! - single substitutions, and the first glyph of an alternate substitution;
//! - within one lookup, the first subtable whose coverage holds the glyph, as a shaper does;
//! - a glyph one lookup gives is the input of the next, so `a → a.sc` then `a.sc → a.sc.ss01`
//!   gives `a.sc.ss01`.
//!
//! Lookups of other types (multiple, ligature, contextual, reverse) are listed in
//! [`FreezeResult::skipped`]. Lookup flags and `FeatureVariations` are not read. Only `cmap` and
//! `name` change (and `post` when glyph names are removed), so TrueType, CFF and variable fonts
//! all work alike.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use read_fonts::tables::cmap::{Cmap, CmapSubtable, PlatformId};
use read_fonts::tables::gsub::{SingleSubst, SubstitutionSubtables};
use read_fonts::types::Tag as RTag;
use read_fonts::{FontData, FontRead, TableProvider};

use crate::limits::MAX_CODE_POINTS;
use crate::patch::names as name_table;
use crate::reorder::{cmap as cmap_table, names};
use crate::sfnt::{SfntFont, Tag, parse_tag, tag_str};
use crate::{Result, TablesError};

/// Most feature tags one call may name.
pub const MAX_FREEZE_FEATURES: usize = 256;
/// Most `search/replace` pairs one call may give.
pub const MAX_REPLACE_PAIRS: usize = 256;
/// Longest suffix or replacement text, in characters.
pub const MAX_NAME_EDIT: usize = 64;
/// Most units of work (coverage glyphs read, glyph steps through the lookups) one call may do.
pub const MAX_FREEZE_WORK: usize = 64_000_000;
/// Most mappings read from the Unicode subtables of `cmap`, over all of them.
const MAX_CMAP_MAPPINGS: usize = MAX_CODE_POINTS * 4;

/// What [`freeze_features`] freezes and how it renames the font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FreezeOptions {
    /// Feature tags, e.g. `smcp`, `onum`. At least one.
    pub features: Vec<String>,
    /// The script tag; `None` takes `latn`, else `DFLT`.
    pub script: Option<String>,
    /// The language system tag under the script; `None` takes the script's default.
    pub lang: Option<String>,
    /// Text added after the family name in the family, full, unique and PostScript names.
    /// [`default_suffix`] makes one from the feature tags.
    pub suffix: Option<String>,
    /// `(search, replace)` pairs applied to the text of every name record, before the suffix.
    pub replace_names: Vec<(String, String)>,
    /// Add the frozen features to the version string (name ID 5) and unique ID (name ID 3).
    pub info: bool,
    /// Remove the glyph names: `post` becomes version 3.
    pub zap_names: bool,
}

/// One character whose glyph changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remapped {
    pub codepoint: u32,
    pub from: String,
    pub to: String,
}

/// The frozen font and what changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreezeResult {
    pub font: SfntFont,
    /// The script and language system read (`None`: the script's default).
    pub script: String,
    pub language: Option<String>,
    /// The single and alternate lookups applied, in the order they were applied.
    pub lookups: Vec<u16>,
    /// The Unicode characters whose glyph changed, by code point.
    pub remapped: Vec<Remapped>,
    /// Lookups not followed and name records left alone, with the reason.
    pub skipped: Vec<String>,
    /// Name records whose text changed.
    pub names_changed: usize,
}

/// The suffix [`FreezeOptions::suffix`] takes when none is given: the feature tags, joined by
/// spaces.
pub fn default_suffix(features: &[String]) -> String {
    features.iter().map(|f| f.trim()).filter(|f| !f.is_empty()).collect::<Vec<_>>().join(" ")
}

struct Provider<'a>(&'a SfntFont);

impl<'a> TableProvider<'a> for Provider<'a> {
    fn data_for_tag(&self, tag: RTag) -> Option<FontData<'a>> {
        self.0.get(tag.into_bytes()).map(FontData::new)
    }
}

fn bad(what: &str, e: impl std::fmt::Display) -> TablesError {
    TablesError::invalid(format!("the GSUB {what} cannot be read: {e}"))
}

/// A tag for messages, without its padding.
fn shown(tag: Tag) -> String {
    tag_str(tag).trim_end().to_string()
}

fn ot_tag(text: &str, what: &str) -> Result<Tag> {
    parse_tag(text).map_err(|_| TablesError::BadOptions(format!("`{text}` is not {what} tag: give one to four printable ASCII characters")))
}

fn list(tags: impl IntoIterator<Item = Tag>) -> String {
    let all: Vec<String> = tags.into_iter().map(shown).collect();
    if all.is_empty() { "none".into() } else { all.join(", ") }
}

/// Counts work against [`MAX_FREEZE_WORK`].
struct Budget(usize);

impl Budget {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.0 = self.0.checked_sub(n).ok_or(TablesError::TooLarge { what: "the work of freezing features", limit: MAX_FREEZE_WORK })?;
        Ok(())
    }
}

/// Freezes the chosen features into `cmap` and renames the font as the options ask.
pub fn freeze_features(font: &SfntFont, options: &FreezeOptions) -> Result<FreezeResult> {
    let wanted = wanted_features(&options.features)?;
    check_name_edits(options)?;
    if font.get(*b"GSUB").is_none() {
        return Err(TablesError::MissingTable("GSUB".into()));
    }
    let n = names::num_glyphs(font)?;
    let gsub = Provider(font).gsub().map_err(|e| bad("table", e))?;
    let scripts = gsub.script_list().map_err(|e| bad("script list", e))?;
    let features = gsub.feature_list().map_err(|e| bad("feature list", e))?;
    let lookup_list = gsub.lookup_list().map_err(|e| bad("lookup list", e))?;
    let mut budget = Budget(MAX_FREEZE_WORK);

    // The script and language system.
    let script_tags: Vec<Tag> = scripts.script_records().iter().map(|r| r.script_tag().into_bytes()).collect();
    let script_tag = match &options.script {
        Some(text) => {
            let tag = ot_tag(text, "a script")?;
            if !script_tags.contains(&tag) {
                return Err(TablesError::BadOptions(format!("the GSUB table has no script `{}`; it has {}", shown(tag), list(script_tags))));
            }
            tag
        }
        None => [*b"latn", *b"DFLT"].into_iter().find(|t| script_tags.contains(t)).ok_or_else(|| {
            TablesError::BadOptions(format!("the GSUB table has neither `latn` nor `DFLT`: name a script ({})", list(script_tags.clone())))
        })?,
    };
    let record = scripts
        .script_records()
        .iter()
        .find(|r| r.script_tag().into_bytes() == script_tag)
        .ok_or_else(|| bad("script list", "a script record vanished"))?;
    let script = record.script(scripts.offset_data()).map_err(|e| bad("script", e))?;
    let lang_tags: Vec<Tag> = script.lang_sys_records().iter().map(|r| r.lang_sys_tag().into_bytes()).collect();
    let (language, lang_sys) = match &options.lang {
        Some(text) => {
            let tag = ot_tag(text, "a language")?;
            let Some(rec) = script.lang_sys_records().iter().find(|r| r.lang_sys_tag().into_bytes() == tag) else {
                return Err(TablesError::BadOptions(format!(
                    "script `{}` has no language system `{}`; it has {}",
                    shown(script_tag),
                    shown(tag),
                    list(lang_tags)
                )));
            };
            (Some(shown(tag)), rec.lang_sys(script.offset_data()).map_err(|e| bad("language system", e))?)
        }
        None => match script.default_lang_sys() {
            Some(sys) => (None, sys.map_err(|e| bad("language system", e))?),
            None => {
                return Err(TablesError::BadOptions(format!(
                    "script `{}` has no default language system: name a language ({})",
                    shown(script_tag),
                    list(lang_tags)
                )));
            }
        },
    };

    // The features of that language system, and the lookups of the chosen ones.
    let mut indices: Vec<u16> = lang_sys.feature_indices().iter().map(|i| i.get()).collect();
    let required = lang_sys.required_feature_index();
    if required != 0xFFFF {
        indices.push(required);
    }
    let mut present: BTreeSet<Tag> = BTreeSet::new();
    let mut found: BTreeSet<Tag> = BTreeSet::new();
    let mut lookup_indices: BTreeSet<u16> = BTreeSet::new();
    for index in indices {
        budget.charge(1)?;
        let Some(rec) = features.feature_records().get(usize::from(index)) else {
            return Err(TablesError::invalid(format!("a GSUB language system names feature {index}, past the end of the feature list")));
        };
        let tag = rec.feature_tag().into_bytes();
        present.insert(tag);
        if !wanted.contains(&tag) {
            continue;
        }
        found.insert(tag);
        let feature = rec.feature(features.offset_data()).map_err(|e| bad("feature", e))?;
        budget.charge(feature.lookup_list_indices().len())?;
        lookup_indices.extend(feature.lookup_list_indices().iter().map(|i| i.get()));
    }
    let missing: Vec<Tag> = wanted.iter().filter(|t| !found.contains(*t)).copied().collect();
    if !missing.is_empty() {
        let place = match &language {
            Some(l) => format!("{}/{l}", shown(script_tag)),
            None => shown(script_tag),
        };
        return Err(TablesError::BadOptions(format!("{place} has no feature {}; it has {}", list(missing), list(present))));
    }

    // One glyph map per single or alternate lookup.
    let mut skipped = Vec::new();
    let mut maps: Vec<(u16, HashMap<u16, u16>)> = Vec::new();
    for index in lookup_indices {
        let lookup = lookup_list.lookups().get(usize::from(index)).map_err(|e| bad("lookup", e))?;
        let mut map: HashMap<u16, u16> = HashMap::new();
        match lookup.subtables().map_err(|e| bad("lookup", e))? {
            SubstitutionSubtables::Single(subs) => {
                for st in subs.iter() {
                    budget.charge(1)?;
                    let st = st.map_err(|e| bad("subtable", e))?;
                    match &st {
                        SingleSubst::Format1(f) => {
                            let delta = i32::from(f.delta_glyph_id());
                            let coverage = f.coverage().map_err(|e| bad("coverage", e))?;
                            for g in coverage.iter() {
                                budget.charge(1)?;
                                let to = (i32::from(g.to_u16()) + delta).rem_euclid(65_536) as u16;
                                map.entry(g.to_u16()).or_insert(to);
                            }
                        }
                        SingleSubst::Format2(f) => {
                            let coverage = f.coverage().map_err(|e| bad("coverage", e))?;
                            for (g, to) in coverage.iter().zip(f.substitute_glyph_ids()) {
                                budget.charge(1)?;
                                map.entry(g.to_u16()).or_insert(to.get().to_u16());
                            }
                        }
                    }
                }
            }
            SubstitutionSubtables::Alternate(subs) => {
                for st in subs.iter() {
                    budget.charge(1)?;
                    let st = st.map_err(|e| bad("subtable", e))?;
                    let coverage = st.coverage().map_err(|e| bad("coverage", e))?;
                    for (g, set) in coverage.iter().zip(st.alternate_sets().iter()) {
                        budget.charge(1)?;
                        let set = set.map_err(|e| bad("alternate set", e))?;
                        if let Some(first) = set.alternate_glyph_ids().first() {
                            map.entry(g.to_u16()).or_insert(first.get().to_u16());
                        }
                    }
                }
            }
            SubstitutionSubtables::EmptyExtension => continue,
            other => {
                let kind = match other {
                    SubstitutionSubtables::Multiple(_) => "multiple",
                    SubstitutionSubtables::Ligature(_) => "ligature",
                    SubstitutionSubtables::Contextual(_) => "contextual",
                    SubstitutionSubtables::ChainContextual(_) => "chaining contextual",
                    _ => "reverse chaining",
                };
                skipped.push(format!("lookup {index} is a {kind} substitution: only single and alternate substitutions are frozen"));
                continue;
            }
        }
        if let Some(to) = map.values().find(|to| usize::from(**to) >= n) {
            return Err(TablesError::invalid(format!("GSUB lookup {index} substitutes glyph {to}, past the glyph count {n}")));
        }
        maps.push((index, map));
    }

    // Every glyph through the lookups, in order.
    budget.charge(n.saturating_mul(maps.len()))?;
    let mut frozen: Vec<u16> = (0..n).map(|g| g as u16).collect();
    for (_, map) in &maps {
        for g in frozen.iter_mut() {
            if let Some(to) = map.get(&*g) {
                *g = *to;
            }
        }
    }

    let glyph_names = names::glyph_names(font)?;
    let name = |g: u16| glyph_names.get(usize::from(g)).cloned().unwrap_or_else(|| format!("glyph{g:05}"));
    let mut remapped = Vec::new();
    let (mappings, has_format0) = unicode_mappings(font)?;
    let mut kept_in_format0 = false;
    for (codepoint, (g, format0)) in mappings {
        let to = frozen.get(usize::from(g)).copied().unwrap_or(g);
        if to == g {
            continue;
        }
        // A format 0 subtable holds byte glyph ids: the remap keeps the old glyph there.
        if format0 && to > 255 {
            kept_in_format0 = true;
            continue;
        }
        kept_in_format0 |= has_format0 && to > 255;
        remapped.push(Remapped { codepoint, from: name(g), to: name(to) });
    }
    if kept_in_format0 {
        skipped.push("format 0 cmap subtables keep their glyph where the substitute's glyph id is past 255".into());
    }

    let mut out = font.clone();
    if !remapped.is_empty() {
        let cmap = font.get(*b"cmap").ok_or_else(|| TablesError::MissingTable("cmap".into()))?;
        let map = |g: u16| {
            frozen.get(usize::from(g)).copied().ok_or_else(|| TablesError::invalid(format!("the cmap maps to glyph {g}, past the glyph count")))
        };
        out.insert(*b"cmap", cmap_table::remap(cmap, &map, true)?);
    }
    let script_name = shown(script_tag);
    let mut names_changed = 0;
    if options.suffix.is_some() || !options.replace_names.is_empty() || options.info {
        let frozen_tags: Vec<String> = wanted.iter().map(|t| shown(*t)).collect();
        let info = format!("; frozen features: {} ({})", frozen_tags.join(","), script_name);
        let data = font.get(*b"name").ok_or_else(|| TablesError::MissingTable("name".into()))?;
        let (bytes, changed) = rename(data, options, &info, &mut skipped)?;
        if changed > 0 {
            out.insert(*b"name", bytes);
        }
        names_changed = changed;
    }
    if options.zap_names {
        let post = font.get(*b"post").ok_or_else(|| TablesError::MissingTable("post".into()))?;
        out.insert(*b"post", zap_post(post)?);
    }
    Ok(FreezeResult { font: out, script: script_name, language, lookups: maps.iter().map(|(i, _)| *i).collect(), remapped, skipped, names_changed })
}

/// The feature tags asked for, each once.
fn wanted_features(features: &[String]) -> Result<BTreeSet<Tag>> {
    if features.is_empty() {
        return Err(TablesError::BadOptions("name at least one feature to freeze".into()));
    }
    if features.len() > MAX_FREEZE_FEATURES {
        return Err(TablesError::TooLarge { what: "the features to freeze", limit: MAX_FREEZE_FEATURES });
    }
    features.iter().map(|f| ot_tag(f.trim(), "a feature")).collect()
}

fn check_name_edits(options: &FreezeOptions) -> Result<()> {
    if options.replace_names.len() > MAX_REPLACE_PAIRS {
        return Err(TablesError::TooLarge { what: "the name replacements", limit: MAX_REPLACE_PAIRS });
    }
    for (search, replace) in &options.replace_names {
        if search.is_empty() {
            return Err(TablesError::BadOptions("a name replacement needs text to search for".into()));
        }
        if search.chars().count() > MAX_NAME_EDIT || replace.chars().count() > MAX_NAME_EDIT {
            return Err(TablesError::BadOptions(format!("a name replacement is longer than {MAX_NAME_EDIT} characters")));
        }
    }
    if let Some(suffix) = &options.suffix {
        if suffix.trim().is_empty() {
            return Err(TablesError::BadOptions("the family name suffix is empty".into()));
        }
        if suffix.chars().count() > MAX_NAME_EDIT {
            return Err(TablesError::BadOptions(format!("the family name suffix is longer than {MAX_NAME_EDIT} characters")));
        }
    }
    Ok(())
}

/// Code point → (glyph, whether a format 0 subtable gave it).
type UnicodeMap = BTreeMap<u32, (u16, bool)>;

/// The mappings of the Unicode subtables (the
/// first subtable that maps a code point wins; variation sequences are left out), and whether
/// any subtable, Unicode or not, is format 0.
fn unicode_mappings(font: &SfntFont) -> Result<(UnicodeMap, bool)> {
    let mut out = BTreeMap::new();
    let Some(bytes) = font.get(*b"cmap") else { return Ok((out, false)) };
    let cmap = Cmap::read(FontData::new(bytes)).map_err(|e| TablesError::invalid(format!("the 'cmap' table cannot be read: {e}")))?;
    let mut budget = MAX_CMAP_MAPPINGS;
    let mut has_format0 = false;
    for record in cmap.encoding_records() {
        let sub = record.subtable(cmap.offset_data()).map_err(|e| TablesError::invalid(format!("a 'cmap' subtable cannot be read: {e}")))?;
        let format0 = matches!(sub, CmapSubtable::Format0(_));
        has_format0 |= format0;
        let platform = record.platform_id();
        if !(platform == PlatformId::Unicode || (platform == PlatformId::Windows && matches!(record.encoding_id(), 1 | 10))) {
            continue;
        }
        if matches!(sub, CmapSubtable::Format14(_)) {
            continue;
        }
        for (cp, gid) in sub.iter().take_while(crate::limits::in_unicode) {
            budget = budget.checked_sub(1).ok_or(TablesError::TooLarge { what: "the cmap mappings", limit: MAX_CMAP_MAPPINGS })?;
            let Ok(g) = u16::try_from(gid.to_u32()) else { continue };
            if g != 0 {
                out.entry(cp).or_insert((g, format0));
            }
        }
    }
    Ok((out, has_format0))
}

/// PostScript names allow printable ASCII except these and the space.
fn postscript_safe(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_graphic() && !"[](){}<>/%".contains(*c)).collect()
}

/// The `name` table with the replacements, the suffix and the version info applied. Answers the
/// table and how many records changed.
fn rename(data: &[u8], options: &FreezeOptions, info: &str, skipped: &mut Vec<String>) -> Result<(Vec<u8>, usize)> {
    let (format, mut records, tags) = name_table::parse(data)?;
    let mut texts: Vec<Option<String>> = records.iter().map(|r| r.text.clone()).collect();
    for text in texts.iter_mut().flatten() {
        for (search, replace) in &options.replace_names {
            if text.contains(search.as_str()) {
                *text = text.replace(search.as_str(), replace);
            }
        }
    }
    if let Some(suffix) = options.suffix.as_deref().map(str::trim) {
        // The family each record's text is built on: name ID 16 of the same platform, encoding
        // and language, else name ID 1.
        let mut families: HashMap<(u16, u16, u16), (u16, String)> = HashMap::new();
        for (r, text) in records.iter().zip(&texts) {
            let Some(text) = text else { continue };
            if r.id == 1 || r.id == 16 {
                let key = (r.platform, r.encoding, r.language);
                let better = families.get(&key).is_none_or(|(id, _)| *id == 1 && r.id == 16);
                if better {
                    families.insert(key, (r.id, text.clone()));
                }
            }
        }
        let ps_suffix = postscript_safe(suffix);
        for (r, text) in records.iter().zip(texts.iter_mut()) {
            let Some(text) = text else { continue };
            let family = families.get(&(r.platform, r.encoding, r.language)).map(|(_, f)| f.as_str()).filter(|f| !f.is_empty());
            match r.id {
                1 | 16 | 21 => *text = format!("{text} {suffix}"),
                4 | 18 => match family {
                    Some(f) if text.contains(f) => *text = text.replacen(f, &format!("{f} {suffix}"), 1),
                    _ => *text = format!("{text} {suffix}"),
                },
                3 | 6 => {
                    let ps_family = family.map(postscript_safe).filter(|f| !f.is_empty());
                    match ps_family {
                        Some(f) if text.contains(f.as_str()) => *text = text.replacen(f.as_str(), &format!("{f}{ps_suffix}"), 1),
                        _ if r.id == 6 => match text.find('-') {
                            Some(at) => text.insert_str(at, &ps_suffix),
                            None => text.push_str(&ps_suffix),
                        },
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    if options.info {
        for (r, text) in records.iter().zip(texts.iter_mut()) {
            if let Some(text) = text
                && (r.id == 3 || r.id == 5)
            {
                text.push_str(info);
            }
        }
    }
    let mut changed = 0;
    for (r, text) in records.iter_mut().zip(texts) {
        let Some(text) = text else { continue };
        if r.text.as_deref() == Some(text.as_str()) {
            continue;
        }
        if text.len() > 65_535 {
            return Err(TablesError::TooLarge { what: "a renamed name record", limit: 65_535 });
        }
        match r.encode(&text) {
            Some(raw) => {
                r.raw = raw;
                r.text = Some(text);
                changed += 1;
            }
            None => skipped.push(format!(
                "name record {} (platform {}, encoding {}) keeps its text: the new text has characters its encoding cannot hold",
                r.id, r.platform, r.encoding
            )),
        }
    }
    Ok((name_table::write(format, &records, &tags)?, changed))
}

/// `post` version 3: the header alone, no glyph names.
fn zap_post(post: &[u8]) -> Result<Vec<u8>> {
    let mut out = post.get(..32).ok_or_else(|| TablesError::invalid("the post table is shorter than its header"))?.to_vec();
    if let Some(version) = out.get_mut(..4) {
        version.copy_from_slice(&0x0003_0000u32.to_be_bytes());
    }
    Ok(out)
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
