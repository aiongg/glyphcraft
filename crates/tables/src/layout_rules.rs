//! The layout rules of a compiled font listed per glyph, for comparing two fonts glyph by glyph
//! (H.cli.11; row `font.compareGlyphs`, `what` substitutions and positioning).
//!
//! Substitutions come from the `GSUB` lookups each feature uses: single, multiple, alternate and
//! ligature substitutions, written `feat: a -> b`, `feat: a -> b c`, `feat: a -> [b c]` and
//! `feat: f i -> f_i`, under the first glyph of their input. Contextual and reverse chaining
//! lookups name glyphs only through their contexts and the lookups they call; they are counted in
//! [`LayoutRules::skipped`], not listed.
//!
//! Positioning is the layout normaliser's flattening of `GPOS` ([`crate::normalize`]): pair,
//! mark and cursive rules as a shaping engine applies them, each rule under its first glyph with
//! the feature header it was printed under. Rules name glyphs by name, so two fonts with
//! different glyph orders compare alike.

use std::collections::{BTreeMap, BTreeSet};

use read_fonts::tables::gsub::{SingleSubst, SubstitutionSubtables};
use read_fonts::types::Tag as RTag;
use read_fonts::{FontData, TableProvider};

use crate::normalize::{NormalizeOptions, normalize};
use crate::sfnt::{SfntFont, tag_str};
use crate::{Result, TablesError};

/// Most substitution rules one font lists.
pub const MAX_RULES: usize = 2_000_000;
/// Most (feature, lookup) references one font's features may make.
pub const MAX_FEATURE_LOOKUPS: usize = 1_000_000;

/// Rules per glyph name; each rule is one line of text.
pub type Rules = BTreeMap<String, BTreeSet<String>>;

/// The flattened layout of one font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutRules {
    pub substitutions: Rules,
    pub positioning: Rules,
    /// `GSUB` lookups not listed: contextual, chaining and reverse chaining ones.
    pub skipped: usize,
}

struct Provider<'a>(&'a SfntFont);

impl<'a> TableProvider<'a> for Provider<'a> {
    fn data_for_tag(&self, tag: RTag) -> Option<FontData<'a>> {
        self.0.get(tag.into_bytes()).map(FontData::new)
    }
}

/// The substitutions of `font`, per glyph, when `substitutions`, and its positioning rules when
/// `positioning`.
pub fn layout_rules(font: &SfntFont, substitutions: bool, positioning: bool) -> Result<LayoutRules> {
    let mut out = LayoutRules::default();
    if substitutions && font.get(*b"GSUB").is_some() {
        gsub_rules(font, &mut out)?;
    }
    if positioning && font.get(*b"GPOS").is_some() {
        let text = normalize(font, &NormalizeOptions { tables: vec![*b"GPOS"], ..NormalizeOptions::default() })?;
        out.positioning = gpos_rules(&text);
    }
    Ok(out)
}

fn bad(what: &str, e: impl std::fmt::Display) -> TablesError {
    TablesError::invalid(format!("the GSUB {what} cannot be read: {e}"))
}

/// The kind of a listed `GSUB` rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubstKind {
    Single,
    Multiple,
    Alternate,
    Ligature,
}

/// One listed `GSUB` rule: under feature tag `feature`, the glyph sequence `input` becomes
/// `output` (one glyph for single and ligature rules, several for multiple, the choices for
/// alternate rules).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstRule {
    pub feature: String,
    pub kind: SubstKind,
    pub input: Vec<String>,
    pub output: Vec<String>,
}

impl SubstRule {
    fn text(&self) -> String {
        let to = match self.kind {
            SubstKind::Alternate => format!("[{}]", self.output.join(" ")),
            _ => self.output.join(" "),
        };
        format!("{}: {} -> {}", self.feature, self.input.join(" "), to)
    }
}

fn gsub_rules(font: &SfntFont, out: &mut LayoutRules) -> Result<()> {
    let mut count = 0usize;
    out.skipped += gsub_substitutions(font, |rule| {
        count += 1;
        if count > MAX_RULES {
            return Err(TablesError::TooLarge { what: "the substitution rules of a font", limit: MAX_RULES });
        }
        let first = rule.input.first().cloned().unwrap_or_default();
        out.substitutions.entry(first).or_default().insert(rule.text());
        Ok(())
    })?;
    Ok(())
}

/// Calls `visit` for every single, multiple, alternate and ligature rule of the `GSUB` lookups
/// the font's features use, once per feature tag and lookup. Returns the number of contextual,
/// chaining and reverse chaining lookups, which name glyphs only through contexts and are not
/// visited. `visit` is called at most [`MAX_RULES`] times plus the call that fails.
pub fn gsub_substitutions(font: &SfntFont, mut visit: impl FnMut(SubstRule) -> Result<()>) -> Result<usize> {
    let mut skipped = 0usize;
    if font.get(*b"GSUB").is_none() {
        return Ok(0);
    }
    let names = crate::reorder::names::glyph_names(font)?;
    let name = |g: u32| names.get(g as usize).cloned().unwrap_or_else(|| format!("glyph{g}"));
    let gsub = Provider(font).gsub().map_err(|e| bad("table", e))?;
    let features = gsub.feature_list().map_err(|e| bad("feature list", e))?;
    let lookups = gsub.lookup_list().map_err(|e| bad("lookup list", e))?;
    // A lookup several features (or several language systems of one feature) use is listed once
    // per feature tag.
    let mut seen: BTreeSet<([u8; 4], u16)> = BTreeSet::new();
    let mut steps = 0usize;
    for record in features.feature_records() {
        let tag = record.feature_tag().into_bytes();
        let feature = record.feature(features.offset_data()).map_err(|e| bad("feature", e))?;
        for index in feature.lookup_list_indices() {
            steps += 1;
            if steps > MAX_FEATURE_LOOKUPS {
                return Err(TablesError::TooLarge { what: "the feature lookup references of a font", limit: MAX_FEATURE_LOOKUPS });
            }
            let index = index.get();
            if !seen.insert((tag, index)) {
                continue;
            }
            let lookup = lookups.lookups().get(usize::from(index)).map_err(|e| bad("lookup", e))?;
            let feat = tag_str(tag);
            match lookup.subtables().map_err(|e| bad("lookup", e))? {
                SubstitutionSubtables::Single(subs) => {
                    for st in subs.iter() {
                        let st = st.map_err(|e| bad("subtable", e))?;
                        let pairs: Vec<(u32, u32)> = match &st {
                            SingleSubst::Format1(f) => {
                                let delta = i32::from(f.delta_glyph_id());
                                let coverage = f.coverage().map_err(|e| bad("coverage", e))?;
                                coverage.iter().map(|g| (g.to_u32(), (g.to_u32() as i32).wrapping_add(delta).rem_euclid(65_536) as u32)).collect()
                            }
                            SingleSubst::Format2(f) => {
                                let coverage = f.coverage().map_err(|e| bad("coverage", e))?;
                                coverage.iter().zip(f.substitute_glyph_ids()).map(|(g, s)| (g.to_u32(), s.get().to_u32())).collect()
                            }
                        };
                        for (from, to) in pairs {
                            visit(SubstRule { feature: feat.clone(), kind: SubstKind::Single, input: vec![name(from)], output: vec![name(to)] })?;
                        }
                    }
                }
                SubstitutionSubtables::Multiple(subs) => {
                    for st in subs.iter() {
                        let st = st.map_err(|e| bad("subtable", e))?;
                        let coverage = st.coverage().map_err(|e| bad("coverage", e))?;
                        for (from, seq) in coverage.iter().zip(st.sequences().iter()) {
                            let seq = seq.map_err(|e| bad("sequence", e))?;
                            let to: Vec<String> = seq.substitute_glyph_ids().iter().map(|g| name(g.get().to_u32())).collect();
                            visit(SubstRule { feature: feat.clone(), kind: SubstKind::Multiple, input: vec![name(from.to_u32())], output: to })?;
                        }
                    }
                }
                SubstitutionSubtables::Alternate(subs) => {
                    for st in subs.iter() {
                        let st = st.map_err(|e| bad("subtable", e))?;
                        let coverage = st.coverage().map_err(|e| bad("coverage", e))?;
                        for (from, set) in coverage.iter().zip(st.alternate_sets().iter()) {
                            let set = set.map_err(|e| bad("alternate set", e))?;
                            let to: Vec<String> = set.alternate_glyph_ids().iter().map(|g| name(g.get().to_u32())).collect();
                            visit(SubstRule { feature: feat.clone(), kind: SubstKind::Alternate, input: vec![name(from.to_u32())], output: to })?;
                        }
                    }
                }
                SubstitutionSubtables::Ligature(subs) => {
                    for st in subs.iter() {
                        let st = st.map_err(|e| bad("subtable", e))?;
                        let coverage = st.coverage().map_err(|e| bad("coverage", e))?;
                        for (first, set) in coverage.iter().zip(st.ligature_sets().iter()) {
                            let set = set.map_err(|e| bad("ligature set", e))?;
                            for lig in set.ligatures().iter() {
                                let lig = lig.map_err(|e| bad("ligature", e))?;
                                let mut parts = vec![name(first.to_u32())];
                                parts.extend(lig.component_glyph_ids().iter().map(|g| name(g.get().to_u32())));
                                visit(SubstRule {
                                    feature: feat.clone(),
                                    kind: SubstKind::Ligature,
                                    input: parts,
                                    output: vec![name(lig.ligature_glyph().to_u32())],
                                })?;
                            }
                        }
                    }
                }
                _ => skipped += 1,
            }
        }
    }
    Ok(skipped)
}

/// The normaliser's `GPOS` text as rules per first glyph: each rule is its line and the indented
/// lines under it, prefixed with the feature header it sits under.
fn gpos_rules(text: &str) -> Rules {
    let mut rules = Rules::new();
    let mut feature = "";
    let mut current: Option<(String, String)> = None;
    let flush = |current: &mut Option<(String, String)>, rules: &mut Rules| {
        if let Some((glyph, rule)) = current.take() {
            rules.entry(glyph).or_default().insert(rule);
        }
    };
    for line in text.lines() {
        if line.starts_with("  ") {
            if let Some((_, rule)) = &mut current {
                rule.push_str(" |");
                rule.push_str(line.trim_end());
            }
            continue;
        }
        flush(&mut current, &mut rules);
        if let Some(header) = line.strip_prefix("# ") {
            // `# kern: DFLT/dflt, latn/dflt` starts a feature group; the other comments count
            // rules or show lookup flags.
            if let Some((tag, _)) = header.split_once(": ")
                && tag.len() == 4
            {
                feature = tag;
            }
            continue;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let glyph = line.split_whitespace().next().unwrap_or_default().to_string();
        current = Some((glyph, format!("{feature}: {}", line.trim_end())));
    }
    flush(&mut current, &mut rules);
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpos_text_becomes_rules_per_first_glyph() {
        let text = "# GPOS #\n\n# kern: DFLT/dflt\n# 2 PairPos rules\n# lookupflag LookupFlag(0)\nA -80 V\nT -50 o\n\n\
# mark: DFLT/dflt\n# 1 MarkToBase rules\n# lookupflag LookupFlag(0)\nA @(x: 300, y: 700)\n  @(x: 100, y: 500) acutecomb\n";
        let rules = gpos_rules(text);
        let a: Vec<&str> = rules["A"].iter().map(String::as_str).collect();
        assert_eq!(a, ["kern: A -80 V", "mark: A @(x: 300, y: 700) |  @(x: 100, y: 500) acutecomb"]);
        assert_eq!(rules["T"].len(), 1);
        assert!(!rules.contains_key("#"));
    }
}
