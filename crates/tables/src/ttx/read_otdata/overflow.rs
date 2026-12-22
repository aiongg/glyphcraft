//! Layout tables whose offsets overflow their fields: the restructuring fontTools tries before
//! it gives up. Ported from fontTools' `otBase.BaseTTXConverter.compile` and
//! `tryResolveOverflow`, and `otTables.fixLookupOverFlows`, `fixSubTableOverFlows` and its
//! `split…` functions (MIT).
//!
//! fontTools learns from each failed compile which lookup overflowed, promotes that lookup and
//! the ones after it to extension lookups, and compiles again, one fix per pass. Here a GSUB or
//! GPOS table that overflows is compiled once more with every lookup an extension lookup (GSUB
//! type 7, GPOS type 9), whose subtables are laid out after everything else behind 32-bit
//! offsets. When that still overflows, every subtable of a type `splitTable` lists (multiple,
//! alternate and ligature substitution; single positioning of format 2, pair positioning and
//! mark-to-base) whose own tree overflows is halved, and its halves again, until each fits; each
//! half gets an extension subtable of its own. Anything still overflowing is an error naming the
//! table.

use std::collections::{HashMap, HashSet};

use crate::sfnt::SfntFont;
use crate::ttx::Element;
use crate::ttx::read::{ReadContext, int_lit};
use crate::{Result, TablesError};

use super::build::{self, el, val};

/// How many times one subtable may be halved: 2^16 pieces outnumber the glyphs a
/// coverage table can hold.
const MAX_SPLIT_DEPTH: usize = 16;

/// Table element `element` compiled as [`build::compile_layout`] compiles it, restructured when
/// an offset overflows: GSUB and GPOS as fontTools restructures them, other tables not at all.
pub(crate) fn compile(class: &str, element: &Element, ctx: &ReadContext, font: &SfntFont) -> Result<Vec<u8>> {
    match build::compile_layout(class, element, ctx, font) {
        Err(TablesError::Overflow(_)) if matches!(class, "GSUB" | "GPOS") => {}
        done => return done,
    }
    let extension = if class == "GSUB" { ("ExtensionSubst", 7) } else { ("ExtensionPos", 9) };
    let mut promoted = element.clone();
    promote(&mut promoted, extension);
    match build::compile_layout(class, &promoted, ctx, font) {
        Err(TablesError::Overflow(_)) => {}
        done => return done,
    }
    if split_overflowing(&mut promoted, extension.0, ctx, font)? {
        match build::compile_layout(class, &promoted, ctx, font) {
            Err(TablesError::Overflow(_)) => {}
            done => return done,
        }
    }
    Err(TablesError::Overflow(format!(
        "an offset in the '{class}' table does not fit its field, even with every lookup an extension lookup and its subtables split"
    )))
}

/// The lookups of a table element.
fn lookups(table: &mut Element) -> impl Iterator<Item = &mut Element> {
    table.children.iter_mut().filter(|c| c.name == "LookupList").flat_map(|list| list.children.iter_mut().filter(|c| c.name == "Lookup"))
}

/// An extension subtable holding `subtable`, whose lookup type is `inner`.
fn wrap(class: &str, inner: i64, subtable: Element) -> Element {
    el(class, vec![("Format", "1".into())], vec![val("ExtensionLookupType", inner.to_string()), subtable])
}

/// `fixLookupOverFlows` on every lookup: each lookup not yet an extension lookup becomes one, its
/// subtables wrapped in extension subtables.
fn promote(table: &mut Element, (class, ext_type): (&str, i64)) {
    for lookup in lookups(table) {
        let children = std::mem::take(&mut lookup.children);
        lookup.children = children
            .into_iter()
            .map(|child| match build::lookup_type(&child.name) {
                Some(inner) if inner != ext_type => wrap(class, inner, child),
                _ if child.name == "LookupType" => val("LookupType", ext_type.to_string()),
                _ => child,
            })
            .collect();
    }
}

/// Halves every splittable subtable of an extension lookup whose own tree overflows, until each
/// piece fits or cannot be halved. Returns whether any subtable was split.
fn split_overflowing(table: &mut Element, extension: &str, ctx: &ReadContext, font: &SfntFont) -> Result<bool> {
    let mut changed = false;
    for lookup in lookups(table) {
        let children = std::mem::take(&mut lookup.children);
        let mut out = Vec::with_capacity(children.len());
        for child in children {
            let inner = if child.name == extension { child.children.iter().rev().find(|c| splitter(&c.name).is_some()).cloned() } else { None };
            let Some(inner) = inner else {
                out.push(child);
                continue;
            };
            let (Some(split), Some(lookup_type)) = (splitter(&inner.name), build::lookup_type(&inner.name)) else {
                out.push(child);
                continue;
            };
            let mut pieces = Vec::new();
            halve(inner, split, ctx, font, 0, &mut pieces)?;
            if pieces.len() < 2 {
                out.push(child);
                continue;
            }
            changed = true;
            out.extend(pieces.into_iter().map(|piece| wrap(extension, lookup_type, piece)));
        }
        lookup.children = out;
    }
    Ok(changed)
}

/// Gives the two halves of a subtable, or `None` when it cannot be halved.
type Split = fn(&Element) -> Result<Option<(Element, Element)>>;

/// How a subtable of element name `name` is halved (`splitTable`).
fn splitter(name: &str) -> Option<Split> {
    match name {
        "MultipleSubst" => Some(split_entries),
        "AlternateSubst" => Some(split_entries),
        "LigatureSubst" => Some(split_entries),
        "SinglePos" => Some(split_single_pos),
        "PairPos" => Some(split_pair_pos),
        "MarkBasePos" => Some(split_mark_base),
        _ => None,
    }
}

/// Pushes `subtable`, or the pieces it halves into while it overflows, onto `pieces`.
fn halve(subtable: Element, split: Split, ctx: &ReadContext, font: &SfntFont, depth: usize, pieces: &mut Vec<Element>) -> Result<()> {
    if depth < MAX_SPLIT_DEPTH
        && build::subtable_overflows(&subtable.name, &subtable, ctx, font)?
        && let Some((first, second)) = split(&subtable)?
    {
        halve(first, split, ctx, font, depth + 1, pieces)?;
        return halve(second, split, ctx, font, depth + 1, pieces);
    }
    pieces.push(subtable);
    Ok(())
}

/// `e` with other children.
fn with_children(e: &Element, children: Vec<Element>) -> Element {
    Element { name: e.name.clone(), attributes: e.attributes.clone(), children, text: String::new() }
}

/// `splitMultipleSubst`, `splitAlternateSubst` and `splitLigatureSubst`: each child is one
/// covered glyph's entry, the last entry of a glyph the one that counts. The old form with a
/// coverage and sequences is not split.
fn split_entries(subtable: &Element) -> Result<Option<(Element, Element)>> {
    if subtable.children.iter().any(|c| c.name == "Coverage" || c.name == "Sequence") {
        return Ok(None);
    }
    let mut seen = HashSet::new();
    let mut entries: Vec<Element> = subtable
        .children
        .iter()
        .rev()
        .filter(|c| c.attribute("in").or_else(|| c.attribute("glyph")).is_none_or(|g| seen.insert(g)))
        .cloned()
        .collect();
    entries.reverse();
    if entries.len() < 2 {
        return Ok(None);
    }
    let second = entries.split_off(entries.len() / 2);
    Ok(Some((with_children(subtable, entries), with_children(subtable, second))))
}

/// `splitSinglePos`: format 2 alone, one value record a covered glyph.
fn split_single_pos(subtable: &Element) -> Result<Option<(Element, Element)>> {
    if subtable.attribute("Format").map(int_lit).transpose()? != Some(2) {
        return Ok(None);
    }
    let Some(coverage) = subtable.children.iter().rev().find(|c| c.name == "Coverage") else { return Ok(None) };
    let values: Vec<&Element> = subtable.children.iter().filter(|c| c.name == "Value").collect();
    let count = coverage.children.len();
    if count < 2 || values.len() != count {
        return Ok(None);
    }
    let half = |range: std::ops::Range<usize>| {
        let glyphs = coverage.children.get(range.clone()).unwrap_or_default().to_vec();
        let mut children = vec![with_children(coverage, glyphs)];
        children.extend(subtable.children.iter().filter(|c| c.name != "Coverage" && c.name != "Value").cloned());
        children.extend(values.get(range).unwrap_or_default().iter().map(|v| (*v).clone()));
        with_children(subtable, children)
    };
    Ok(Some((half(0..count / 2), half(count / 2..count))))
}

/// The `value` of the child `name` of `e`, as a number.
fn number(e: &Element, name: &str) -> Result<i64> {
    let value = e.children.iter().find(|c| c.name == name).and_then(|c| c.attribute("value"));
    int_lit(value.ok_or_else(|| TablesError::invalid(format!("a '{}' element without its '{name}'", e.name)))?)
}

/// `e` with its attribute `name` set to `value`, when it has one.
fn renumbered(mut e: Element, name: &str, value: i64) -> Element {
    for (attribute, old) in &mut e.attributes {
        if attribute.as_str() == name {
            *old = value.to_string();
        }
    }
    e
}

/// `splitMarkBasePos`: the first half of the mark classes and their marks stay, the others move
/// and are numbered from 0; both halves cover every base.
fn split_mark_base(subtable: &Element) -> Result<Option<(Element, Element)>> {
    let part = |name: &str| subtable.children.iter().rev().find(|c| c.name == name);
    let (Some(coverage), Some(marks), Some(bases)) = (part("MarkCoverage"), part("MarkArray"), part("BaseArray")) else {
        return Ok(None);
    };
    let records: Vec<&Element> = marks.children.iter().filter(|c| c.name == "MarkRecord").collect();
    if coverage.children.len() != records.len() {
        return Ok(None);
    }
    let classes = records.iter().map(|r| number(r, "Class")).collect::<Result<Vec<_>>>()?;
    let count = classes.iter().max().map_or(0, |c| c.saturating_add(1));
    if count < 2 {
        return Ok(None);
    }
    let keep = count / 2;
    let half = |second: bool| {
        let shift = if second { keep } else { 0 };
        let mut glyphs = Vec::new();
        let mut kept = Vec::new();
        for ((glyph, record), class) in coverage.children.iter().zip(&records).zip(&classes) {
            if (*class >= keep) != second {
                continue;
            }
            let mut record = (*record).clone();
            for c in &mut record.children {
                if c.name == "Class" {
                    *c = renumbered(c.clone(), "value", class - shift);
                }
            }
            glyphs.push(glyph.clone());
            kept.push(record);
        }
        let base_records: Vec<Element> = bases
            .children
            .iter()
            .map(|base| {
                let anchors = base.children.iter().filter(|a| a.name == "BaseAnchor").enumerate().filter_map(|(order, a)| {
                    let index = a.attribute("index").and_then(|i| int_lit(i).ok()).unwrap_or(i64::try_from(order).unwrap_or(i64::MAX));
                    ((index >= keep) == second).then(|| renumbered(a.clone(), "index", index - shift))
                });
                with_children(base, anchors.collect())
            })
            .collect();
        let children = subtable
            .children
            .iter()
            .map(|c| match c.name.as_str() {
                "MarkCoverage" => with_children(c, glyphs.clone()),
                "MarkArray" => with_children(c, kept.clone()),
                "BaseArray" => with_children(c, base_records.clone()),
                _ => c.clone(),
            })
            .collect();
        with_children(subtable, children)
    };
    Ok(Some((half(false), half(true))))
}

/// `splitPairPos`: the first half of a pair-positioning subtable's records and the second, each
/// with the coverage of its own first glyphs; `None` for a subtable of one record.
fn split_pair_pos(pair: &Element) -> Result<Option<(Element, Element)>> {
    let format = match pair.attribute("Format") {
        Some(f) => int_lit(f)?,
        None => return Ok(None),
    };
    let records = if format == 1 { "PairSet" } else { "Class1Record" };
    let items: Vec<&Element> = pair.children.iter().filter(|c| c.name == records).collect();
    if items.len() < 2 || !(format == 1 || format == 2) {
        return Ok(None);
    }
    let keep = items.len() / 2;
    let shell = |extra: Vec<Element>| {
        let mut half = Element { name: pair.name.clone(), attributes: pair.attributes.clone(), children: Vec::new(), text: String::new() };
        half.children = pair.children.iter().filter(|c| c.name != records && c.name != "Coverage" && c.name != "ClassDef1").cloned().collect();
        half.children.extend(extra);
        half
    };
    let coverage = pair.children.iter().rev().find(|c| c.name == "Coverage");
    let covering = |pick: &dyn Fn(usize, &Element) -> bool| -> Vec<Element> {
        let Some(coverage) = coverage else { return Vec::new() };
        let glyphs = coverage.children.iter().enumerate().filter(|(i, g)| pick(*i, g)).map(|(_, g)| g.clone()).collect();
        vec![Element { name: coverage.name.clone(), attributes: coverage.attributes.clone(), children: glyphs, text: String::new() }]
    };
    let Some((first_items, second_items)) = items.split_at_checked(keep) else { return Ok(None) };
    let cloned = |items: &[&Element]| items.iter().map(|e| (*e).clone()).collect::<Vec<_>>();
    if format == 1 {
        // The pair sets follow the coverage's glyphs, so both are cut at the same place.
        let mut first = covering(&|i, _| i < keep);
        first.extend(cloned(first_items));
        let mut second = covering(&|i, _| i >= keep);
        second.extend(cloned(second_items));
        return Ok(Some((shell(first), shell(second))));
    }
    // Format 2: classes below `keep` stay, the others move and are numbered from 0. A glyph of
    // class `keep` is left out of the second class definition, where class 0 is its record.
    let class_def = pair.children.iter().rev().find(|c| c.name == "ClassDef1");
    let mut classes: HashMap<&str, i64> = HashMap::new();
    for def in class_def.map(|d| d.children.as_slice()).unwrap_or_default() {
        let glyph = def.attribute("glyph").ok_or_else(|| TablesError::invalid("a class definition without a glyph"))?;
        let class = int_lit(def.attribute("class").ok_or_else(|| TablesError::invalid("a class definition without a class"))?)?;
        classes.insert(glyph, class);
    }
    let keep_class = i64::try_from(keep).unwrap_or(i64::MAX);
    let moved: HashSet<&str> = classes.iter().filter(|(_, c)| **c >= keep_class).map(|(g, _)| *g).collect();
    let moves = |g: &Element| g.attribute("value").is_some_and(|name| moved.contains(name));
    let definitions = |second: bool| -> Vec<Element> {
        let Some(class_def) = class_def else { return Vec::new() };
        let mut defs = Vec::new();
        for def in &class_def.children {
            let Some(&class) = def.attribute("glyph").and_then(|g| classes.get(g)) else { continue };
            match second {
                false if class < keep_class => defs.push(def.clone()),
                true if class > keep_class => {
                    let mut def = def.clone();
                    for (name, value) in &mut def.attributes {
                        if name.as_str() == "class" {
                            *value = (class - keep_class).to_string();
                        }
                    }
                    defs.push(def);
                }
                _ => {}
            }
        }
        vec![Element { name: class_def.name.clone(), attributes: class_def.attributes.clone(), children: defs, text: String::new() }]
    };
    let mut first = covering(&|_, g| !moves(g));
    first.extend(definitions(false));
    first.extend(cloned(first_items));
    let mut second = covering(&|_, g| moves(g));
    second.extend(definitions(true));
    second.extend(cloned(second_items));
    Ok(Some((shell(first), shell(second))))
}
