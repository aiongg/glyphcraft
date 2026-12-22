//! `GSUB`, `GPOS`, `GDEF` and `BASE` compared lookup by lookup (M8.7).
//!
//! Each font's table is decompiled to feature code by `glyphcraft_tables::fea_write` (glyphs by
//! name, the reference's glyphs under GlyphCraft's names where the two name a glyph differently)
//! and split into its parts: the lines outside lookups and features (language systems, the
//! `table GDEF` or `table BASE` block), each lookup with the `markClass` statements written before
//! it, and the feature blocks, each line with the feature, script and language it stands under.
//! A lookup's name carries its index in the lookup list; names are replaced by `L<index>` on both
//! sides, so lookup *n* is compared with lookup *n*.
//!
//! Two tables are equivalent when every part holds the same lines once `subtable;` breaks are
//! dropped and each part's lines are sorted, and where the lines of a lookup stand in another
//! order, no two rules that can match the same glyphs changed places ([`crate::rule_order`]).
//! Otherwise each part that differs is one difference, keyed by the part (`lookup 3`, `features`,
//! `outside lookups`), with the first line found on one side only, or by `lookup 3 rule order`
//! with the two rules. Pair adjustments split into other subtables or ordered differently are
//! only flagged ([`Compared::pairs_regrouped`]): the caller compares what they give.
//!
//! A comment of the decompiler (a rule it could not write) is a line like any other, except the
//! notes on what is compared elsewhere: the feature variations (the variable run) and the names of
//! feature parameters (`compare`).
//!
//! The glyphs a reference makes of alternate layers (`*.BRACKET.*`) and GlyphCraft's static font does
//! not have (`alternateLayer.staticExport`) leave the reference's classes, and in `GPOS` and `GDEF` its
//! rules about them alone, before the comparison. Where that takes something away, it is one
//! difference of its own, [`ALTERNATE_GLYPHS`], so that the rest of the table is still compared.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_tables::fea_write::{DecompileOptions, decompile};
use glyphcraft_tables::sfnt::read;

use crate::Difference;
use crate::rule_order::{self, Order};

/// The key of the difference that says which alternate-layer glyphs left the comparison.
pub const ALTERNATE_GLYPHS: &str = "alternate glyphs";
/// Most alternate-layer glyphs that difference names.
const MAX_NAMED: usize = 6;

/// What [`compare`] found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Compared {
    pub differences: Vec<Difference>,
    /// A lookup's pair adjustments are the same but stand in other subtables or another order,
    /// which can change what a pair gets.
    pub pairs_regrouped: bool,
}

/// Why a table could not be compared: the message for each font whose table cannot be read.
#[derive(Debug, PartialEq)]
pub(crate) struct Unreadable {
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// The parts of one decompiled table.
#[derive(Debug, Default, PartialEq)]
struct Parts {
    outside: Vec<String>,
    lookups: BTreeMap<usize, Vec<String>>,
    features: Vec<String>,
}

/// The table `tag` of `bytes` as feature code; `rename` gives glyph names to write instead, and
/// `extensions` marks lookups stored through Extension lookups (`useExtension`).
fn text(bytes: &[u8], tag: &str, rename: &BTreeMap<String, String>, extensions: bool) -> Result<String, String> {
    let font = read(bytes, 0).map_err(|e| e.to_string())?;
    let mut t = [b' '; 4];
    for (slot, b) in t.iter_mut().zip(tag.bytes()) {
        *slot = b;
    }
    let options = DecompileOptions { tables: vec![t], rename: rename.clone(), show_extensions: extensions, ..DecompileOptions::default() };
    decompile(&font, &options).map_err(|e| e.to_string())
}

/// Where a line of a feature block stands.
#[derive(Default)]
struct Place {
    feature: String,
    script: String,
    language: String,
}

impl Place {
    /// `kern latn/TRK`, or the feature alone before its first script.
    fn label(&self) -> String {
        if self.script.is_empty() { self.feature.clone() } else { format!("{} {}/{}", self.feature, self.script, self.language) }
    }
}

/// The decompiler's comments that say nothing the comparison lacks: how a line starts and what it
/// holds.
const COMMENTS_LEFT_OUT: &[(&str, &str)] = &[
    ("# Feature code decompiled", ""),
    ("# the compiler rebuilds", ""),
    ("# not written: the ", " feature variations ("),
    ("# not written: the parameters of feature ", ""),
    ("# not written: the size feature's menu name", ""),
];

/// The index a lookup name ends with (`kern_latn_dflt_3`, `GPOS_3`).
fn index_of(name: &str) -> Option<usize> {
    name.rsplit('_').next()?.parse().ok()
}

/// Splits decompiled text into its parts, lookup names replaced by `L<index>`.
fn parts(text: &str) -> Parts {
    // The names first, so every reference to a lookup can be renamed.
    let mut names: Vec<(String, usize)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("lookup ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            if rest.trim_end().ends_with('{')
                && let Some(i) = index_of(name)
            {
                names.push((name.to_string(), i));
            }
        }
    }
    // Longest first, so `GPOS_1` does not rename part of `GPOS_12`.
    names.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    let rename = |line: &str| {
        let mut out = normalise_values(line);
        for (name, i) in &names {
            if out.contains(name.as_str()) {
                out = out.replace(name.as_str(), &format!("L{i}"));
            }
        }
        out
    };

    let mut out = Parts::default();
    let mut pending: Vec<String> = Vec::new();
    let mut current: Option<(usize, Vec<String>)> = None;
    let mut feature: Option<Place> = None;
    let mut depth = 0usize;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || COMMENTS_LEFT_OUT.iter().any(|(start, part)| line.starts_with(start) && line.contains(part)) {
            continue;
        }
        if let Some((index, body)) = current.as_mut() {
            if line.starts_with('}') && line.ends_with(';') && depth == 0 {
                let body = std::mem::take(body);
                out.lookups.insert(*index, body);
                current = None;
            } else {
                depth = depth.saturating_add(line.matches('{').count()).saturating_sub(line.matches('}').count());
                body.push(rename(line));
            }
            continue;
        }
        if let Some(place) = feature.as_mut() {
            if line.starts_with('}') && line.ends_with(';') {
                feature = None;
                continue;
            }
            if let Some(script) = line.strip_prefix("script ") {
                place.script = script.trim_end_matches(';').to_string();
                place.language = "dflt".into();
            } else if let Some(language) = line.strip_prefix("language ") {
                place.language = language.split([' ', ';']).next().unwrap_or("").to_string();
            }
            out.features.push(format!("{}: {}", place.label(), rename(line)));
            continue;
        }
        if let Some(rest) = line.strip_prefix("lookup ")
            && line.ends_with('{')
        {
            let name = rest.split_whitespace().next().unwrap_or("");
            let index = index_of(name).unwrap_or(usize::MAX);
            let mut body = std::mem::take(&mut pending);
            // The lookup's header is dropped with its name; keep the Extension mark as a line.
            if rest.split_whitespace().any(|w| w == "useExtension") {
                body.push("useExtension".into());
            }
            current = Some((index, body));
            depth = 0;
            continue;
        }
        if let Some(tag) = line.strip_prefix("feature ").and_then(|l| l.strip_suffix('{')) {
            feature = Some(Place { feature: tag.trim().to_string(), ..Place::default() });
            out.features.push(rename(line));
            continue;
        }
        if line.starts_with("markClass ") {
            pending.push(rename(line));
        } else {
            out.outside.push(rename(line));
        }
    }
    out.outside.extend(pending);
    out
}

/// A rule with its value records in one spelling: empty device tables dropped (a variable
/// reference writes them for its variation indices, compared at the default location) and
/// `<0 0 N 0>`, an advance alone, written as `N`.
fn normalise_values(line: &str) -> String {
    let mut out = line.replace(" <device NULL>", "");
    let mut from = 0;
    while let Some(start) = out.get(from..).and_then(|rest| rest.find("<0 0 ")).map(|i| i + from) {
        let body_start = start + "<0 0 ".len();
        let Some(end) = out.get(body_start..).and_then(|rest| rest.find('>')).map(|i| i + body_start) else { break };
        let body = out.get(body_start..end).unwrap_or("");
        match body.strip_suffix(" 0") {
            Some(n) if !n.is_empty() && n.trim_start_matches('-').bytes().all(|b| b.is_ascii_digit()) => {
                let n = n.to_string();
                out.replace_range(start..=end, &n);
                from = start + n.len();
            }
            _ => from = end,
        }
    }
    out
}

/// `line` without the glyphs `dropped` in its classes; `None` when `rules` (a rule about dropped
/// glyphs alone says nothing about the others) and it names one outside a class or is left with
/// an empty class.
fn without(line: &str, dropped: &BTreeSet<String>, rules: bool) -> Option<String> {
    // The decompiler writes the one glyph of an attachment rule's coverage without brackets, so a
    // set left with one glyph there is written the same way.
    let attachment = ["pos base ", "pos mark ", "pos ligature "].iter().any(|k| line.trim_start().starts_with(k));
    let mut out = String::with_capacity(line.len());
    let mut emptied = false;
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((class, tail)) = after.split_once(']') else { break };
        out.push_str(before);
        let kept: Vec<&str> = class.split_whitespace().filter(|g| !dropped.contains(*g)).collect();
        if kept.is_empty() && !class.trim().is_empty() {
            emptied = true;
        } else if attachment && kept.len() == 1 && class.split_whitespace().count() > 1 {
            out.push_str(&kept.join(" "));
        } else {
            out.push('[');
            out.push_str(&kept.join(" "));
            out.push(']');
        }
        rest = tail;
    }
    out.push_str(rest);
    let definition = line.trim_start().starts_with("GlyphClassDef");
    let named = || out.split(|c: char| c.is_whitespace() || matches!(c, '\'' | ';' | ',')).any(|g| dropped.contains(g));
    if rules && !definition && (emptied || named()) {
        return None;
    }
    Some(out)
}

/// Drops the lookups left without rules once the alternate glyphs are gone (every rule was about
/// them alone), and the features' references to them.
fn drop_emptied(parts: &mut Parts) {
    let emptied: Vec<usize> =
        parts.lookups.iter().filter(|(_, body)| body.iter().all(|l| l.starts_with("lookupflag ") || l == SUBTABLE)).map(|(i, _)| *i).collect();
    for i in emptied {
        parts.lookups.remove(&i);
        let reference = format!(": lookup L{i};");
        parts.features.retain(|l| !l.ends_with(&reference));
    }
}

/// A subtable boundary, which is not a rule.
const SUBTABLE: &str = "subtable;";

fn sorted(lines: &[String]) -> Vec<&str> {
    let mut v: Vec<&str> = lines.iter().map(String::as_str).filter(|l| *l != SUBTABLE).collect();
    v.sort_unstable();
    v
}

/// The first line of `a` that `b` lacks, and the reverse.
fn first_unmatched(a: &[String], b: &[String]) -> (String, String) {
    let sa: BTreeSet<&str> = a.iter().map(String::as_str).collect();
    let sb: BTreeSet<&str> = b.iter().map(String::as_str).collect();
    let only = |x: &[String], other: &BTreeSet<&str>| {
        let first = x.iter().find(|l| *l != SUBTABLE && !other.contains(l.as_str())).cloned();
        first.unwrap_or_else(|| format!("{} lines", x.len()))
    };
    (only(a, &sb), only(b, &sa))
}

fn part(key: String, a: &[String], b: &[String], out: &mut Vec<Difference>) {
    if sorted(a) != sorted(b) {
        let (ours, theirs) = first_unmatched(a, b);
        out.push(Difference { key, ours, theirs });
    }
}

/// Compares the bodies of lookup `index`, which both fonts have.
fn lookup(index: usize, a: &[String], b: &[String], out: &mut Compared) {
    if sorted(a) != sorted(b) {
        part(format!("lookup {index}"), a, b, &mut out.differences);
        return;
    }
    if a == b {
        return;
    }
    out.pairs_regrouped |= a.iter().any(|l| rule_order::is_pair(l));
    let key = format!("lookup {index} rule order");
    let rules = |lines: &[String]| lines.iter().filter(|l| *l != SUBTABLE).cloned().collect::<Vec<String>>();
    match rule_order::compare(&rules(a), &rules(b)) {
        Order::Equivalent => {}
        Order::Conflict(first, second) => {
            out.differences.push(Difference { key, ours: format!("{first} before {second}"), theirs: format!("{second} before {first}") });
        }
        Order::TooMany => {
            let text = "too many rules to compare their order".to_string();
            out.differences.push(Difference { key, ours: text.clone(), theirs: text });
        }
    }
}

/// The differences between the two fonts' table `tag`, lookup by lookup. `rename` maps the
/// reference's glyph names to GlyphCraft's; `alternates` are the reference's alternate-layer glyphs
/// that GlyphCraft's font does not have. No difference means equivalent, but for the pairs
/// [`Compared::pairs_regrouped`] flags.
pub(crate) fn compare(
    tag: &str,
    ours: &[u8],
    theirs: &[u8],
    rename: &BTreeMap<String, String>,
    alternates: &BTreeSet<String>,
    extensions: bool,
) -> Result<Compared, Unreadable> {
    let (a, b) = match (text(ours, tag, &BTreeMap::new(), extensions), text(theirs, tag, rename, extensions)) {
        (Ok(a), Ok(b)) => (parts(&a), b),
        (a, b) => return Err(Unreadable { ours: a.err(), theirs: b.err() }),
    };
    let mut out = Compared::default();
    let b = if alternates.is_empty() {
        b
    } else {
        let kept: Vec<String> = b.lines().filter_map(|l| without(l, alternates, tag != "GSUB")).collect();
        if !kept.iter().map(String::as_str).eq(b.lines()) {
            let mut names: Vec<&str> = alternates.iter().take(MAX_NAMED).map(String::as_str).collect();
            if alternates.len() > MAX_NAMED {
                names.push("…");
            }
            out.differences.push(Difference { key: ALTERNATE_GLYPHS.into(), ours: "absent".into(), theirs: names.join(", ") });
        }
        kept.join("\n")
    };
    let mut b = parts(&b);
    if !alternates.is_empty() {
        drop_emptied(&mut b);
    }
    part("outside lookups".into(), &a.outside, &b.outside, &mut out.differences);
    let indices: BTreeSet<usize> = a.lookups.keys().chain(b.lookups.keys()).copied().collect();
    for i in indices {
        match (a.lookups.get(&i), b.lookups.get(&i)) {
            (Some(x), Some(y)) => lookup(i, x, y, &mut out),
            (Some(_), None) => out.differences.push(Difference { key: format!("lookup {i}"), ours: "present".into(), theirs: "absent".into() }),
            (None, Some(_)) => out.differences.push(Difference { key: format!("lookup {i}"), ours: "absent".into(), theirs: "present".into() }),
            (None, None) => {}
        }
    }
    part("features".into(), &a.features, &b.features, &mut out.differences);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternate_layer_glyphs_leave_the_classes_and_the_rules_about_them_alone() {
        let dropped: BTreeSet<String> = ["A.BRACKET.varAlt01".to_string()].into();
        let w = |line: &str| without(line, &dropped, true);
        assert_eq!(w("    GlyphClassDef [A A.BRACKET.varAlt01], , [acute], ;").as_deref(), Some("    GlyphClassDef [A], , [acute], ;"));
        assert_eq!(w("    GlyphClassDef [A.BRACKET.varAlt01], , , ;").as_deref(), Some("    GlyphClassDef , , , ;"));
        assert_eq!(w("    pos [A A.BRACKET.varAlt01] V -10;").as_deref(), Some("    pos [A] V -10;"));
        assert_eq!(w("    pos A.BRACKET.varAlt01 V -10;"), None);
        assert_eq!(w("    pos [A.BRACKET.varAlt01] V -10;"), None);
        assert_eq!(w("    pos base A <anchor 0 0> mark @top;").as_deref(), Some("    pos base A <anchor 0 0> mark @top;"));
        assert_eq!(w("    pos base [A A.BRACKET.varAlt01] <anchor 0 0> mark @top;").as_deref(), Some("    pos base A <anchor 0 0> mark @top;"));
        assert_eq!(w("    pos base [A] <anchor 0 0> mark @top;").as_deref(), Some("    pos base [A] <anchor 0 0> mark @top;"));
        assert!(without("    sub A by A.BRACKET.varAlt01;", &dropped, false).is_some(), "a substitution stays a difference");
    }

    #[test]
    fn a_lookup_about_alternate_glyphs_alone_leaves_with_them() {
        let dropped: BTreeSet<String> = ["x.BRACKET.varAlt01".to_string()].into();
        let theirs = "lookup GPOS_0 {\n    pos a x -100;\n    pos a x.BRACKET.varAlt01 -100;\n} GPOS_0;\n\nlookup GPOS_1 {\n    lookupflag IgnoreMarks;\n    pos x.BRACKET.varAlt01 x.BRACKET.varAlt01 -50;\n} GPOS_1;\n\nfeature kern {\n    script DFLT;\n    lookup GPOS_1;\n    lookup GPOS_0;\n} kern;\n";
        let kept: Vec<String> = theirs.lines().filter_map(|l| without(l, &dropped, true)).collect();
        let mut b = parts(&kept.join("\n"));
        drop_emptied(&mut b);
        let a = parts("lookup kern_0 {\n    pos a x -100;\n} kern_0;\n\nfeature kern {\n    script DFLT;\n    lookup kern_0;\n} kern;\n");
        assert_eq!(b.lookups.keys().collect::<Vec<_>>(), vec![&0]);
        assert_eq!(a.lookups, b.lookups);
        assert_eq!(a.features, b.features);
    }

    #[test]
    fn lookups_are_keyed_by_index_and_compared_without_subtable_breaks() {
        let a = "languagesystem DFLT dflt;\n\nlookup kern_DFLT_dflt_0 {\n    pos A V -80;\n    subtable;\n    pos T o -20;\n} kern_DFLT_dflt_0;\n\nfeature kern {\n    script DFLT;\n    lookup kern_DFLT_dflt_0;\n} kern;\n";
        let b = "languagesystem DFLT dflt;\n\nlookup GPOS_0 {\n    pos T o -20;\n    pos A V -80;\n} GPOS_0;\n\nfeature kern {\n    script DFLT;\n    lookup GPOS_0;\n} kern;\n";
        let (pa, pb) = (parts(a), parts(b));
        assert_eq!(pa.lookups.get(&0).map(|l| sorted(l)), pb.lookups.get(&0).map(|l| sorted(l)));
        assert_eq!(pa.features, pb.features);
        assert_eq!(pa.features.get(2).map(String::as_str), Some("kern DFLT/dflt: lookup L0;"));
        assert_eq!(normalise_values("pos A V <0 0 -41 0 <device NULL> <device NULL> <device NULL> <device NULL>>;"), "pos A V -41;");
        assert_eq!(normalise_values("pos A V <0 0 -41 5>;"), "pos A V <0 0 -41 5>;");
    }

    #[test]
    fn an_extension_lookup_differs_only_when_extensions_are_compared() {
        let plain = "lookup GPOS_0 {\n    pos A V -80;\n} GPOS_0;\n";
        let wrapped = "lookup GPOS_0 useExtension {\n    pos A V -80;\n} GPOS_0;\n";
        assert_ne!(parts(plain).lookups, parts(wrapped).lookups);
        assert_eq!(parts(wrapped).lookups.get(&0).map(|l| l.first().cloned()), Some(Some("useExtension".to_string())));
    }

    #[test]
    fn a_lookup_moved_to_another_feature_or_language_differs() {
        let text = |first: &str, second: &str| {
            format!(
                "feature smcp {{\n    script DFLT;\n    lookup GSUB_{first};\n}} smcp;\n\nfeature c2sc {{\n    script DFLT;\n    lookup GSUB_{second};\n}} c2sc;\n\nlookup GSUB_0 {{\n    sub a by b;\n}} GSUB_0;\n\nlookup GSUB_1 {{\n    sub b by a;\n}} GSUB_1;\n"
            )
        };
        let features = |a: &str, b: &str| {
            let mut out = Vec::new();
            part("features".into(), &parts(a).features, &parts(b).features, &mut out);
            out
        };
        assert!(features(&text("0", "1"), &text("0", "1")).is_empty());
        assert_eq!(features(&text("0", "1"), &text("1", "0")).len(), 1);
        let languages = |dflt: &str, turkish: &str| {
            format!(
                "feature liga {{\n    script latn;\n    lookup GSUB_{dflt};\n    language TRK exclude_dflt;\n    lookup GSUB_{turkish};\n}} liga;\n\nlookup GSUB_0 {{\n    sub a by b;\n}} GSUB_0;\n\nlookup GSUB_1 {{\n    sub b by a;\n}} GSUB_1;\n"
            )
        };
        let d = features(&languages("0", "1"), &languages("1", "0"));
        assert_eq!(d.first().map(|d| d.ours.as_str()), Some("liga latn/dflt: lookup L0;"));
    }

    #[test]
    fn the_order_of_a_lookups_rules_counts_where_they_overlap() {
        let compared = |a: &[&str], b: &[&str]| {
            let own = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<String>>();
            let mut out = Compared::default();
            lookup(3, &own(a), &own(b), &mut out);
            out
        };
        let c = compared(&["sub f f i by f_f_i;", "sub f f by f_f;"], &["sub f f by f_f;", "sub f f i by f_f_i;"]);
        assert_eq!(c.differences.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), vec!["lookup 3 rule order"]);
        assert_eq!(compared(&["sub a by b;", "sub c by d;"], &["sub c by d;", "subtable;", "sub a by b;"]), Compared::default());
        // Kerning pairs are left to what they give.
        let c = compared(&["pos A V -10;", "subtable;", "pos [A B] [V] -20;"], &["pos [A B] [V] -20;", "subtable;", "pos A V -10;"]);
        assert!(c.differences.is_empty() && c.pairs_regrouped, "{c:?}");
    }

    #[test]
    fn a_rule_the_decompiler_could_not_write_is_compared() {
        let a = parts(
            "lookup GSUB_0 {\n    # not written: a rule of lookup GSUB_0 calls lookup 9 at position 0, which does not exist\n    sub a by b;\n} GSUB_0;\n",
        );
        let b = parts(
            "# not written: the GSUB feature variations (alternate lookups chosen by axis location)\nlookup GSUB_0 {\n    sub a by b;\n} GSUB_0;\n",
        );
        assert_ne!(a.lookups, b.lookups);
        assert!(b.outside.is_empty(), "{b:?}");
    }
}
