//! Layout tables whose offsets overflow their fields: the restructuring fontTools tries before
//! it gives up. Ported from fontTools' `otBase.BaseTTXConverter.compile` and
//! `tryResolveOverflow`, and `otTables.fixLookupOverFlows`, `fixSubTableOverFlows` and
//! `splitPairPos` (MIT).
//!
//! fontTools learns from each failed compile which lookup overflowed, promotes that lookup and
//! the ones after it to extension lookups, and compiles again, one fix per pass. Here a GSUB or
//! GPOS table that overflows is compiled once more with every lookup an extension lookup (GSUB
//! type 7, GPOS type 9), whose subtables are laid out after everything else behind 32-bit
//! offsets. When that still overflows, every pair-positioning subtable whose own tree overflows
//! is halved, and its halves again, until each fits, as `splitPairPos` halves a subtable on each
//! pass; each half gets an extension subtable of its own. Anything still overflowing is an error
//! naming the table.

use std::collections::{HashMap, HashSet};

use crate::sfnt::SfntFont;
use crate::ttx::Element;
use crate::ttx::read::{ReadContext, int_lit};
use crate::{Result, TablesError};

use super::build::{self, el, val};

/// How many times one pair-positioning subtable may be halved: 2^16 pieces outnumber the glyphs a
/// coverage table can hold.
const MAX_SPLIT_DEPTH: usize = 16;

/// Table element `element` compiled as [`build::compile_layout`] compiles it, restructured when
/// an offset overflows: GSUB and GPOS as fontTools restructures them, other tables not at all.
pub(crate) fn compile(class: &str, element: &Element, ctx: &ReadContext, font: &SfntFont) -> Result<Vec<u8>> {
    match build::compile_layout(class, element, ctx, font) {
        Err(TablesError::Overflow(_)) => {}
        done => return done,
    }
    let extension = match class {
        "GSUB" => ("ExtensionSubst", 7),
        "GPOS" => ("ExtensionPos", 9),
        _ => return Err(TablesError::Overflow(format!("an offset in the '{class}' table does not fit its field"))),
    };
    let mut promoted = element.clone();
    promote(&mut promoted, extension);
    match build::compile_layout(class, &promoted, ctx, font) {
        Err(TablesError::Overflow(_)) => {}
        done => return done,
    }
    if class == "GPOS" && split_pair_pos(&mut promoted, ctx, font)? {
        match build::compile_layout(class, &promoted, ctx, font) {
            Err(TablesError::Overflow(_)) => {}
            done => return done,
        }
    }
    Err(TablesError::Overflow(format!(
        "an offset in the '{class}' table does not fit its field, even with every lookup an extension lookup{}",
        if class == "GPOS" { " and its pair-positioning subtables split" } else { "" }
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

/// Halves every pair-positioning subtable of an extension lookup whose own tree overflows, until
/// each piece fits or cannot be halved. Returns whether any subtable was split.
fn split_pair_pos(table: &mut Element, ctx: &ReadContext, font: &SfntFont) -> Result<bool> {
    let mut changed = false;
    for lookup in lookups(table) {
        let children = std::mem::take(&mut lookup.children);
        let mut out = Vec::with_capacity(children.len());
        for child in children {
            let pair = if child.name == "ExtensionPos" { child.children.iter().rev().find(|c| c.name == "PairPos").cloned() } else { None };
            let Some(pair) = pair else {
                out.push(child);
                continue;
            };
            let mut pieces = Vec::new();
            halve(pair, ctx, font, 0, &mut pieces)?;
            if pieces.len() < 2 {
                out.push(child);
                continue;
            }
            changed = true;
            out.extend(pieces.into_iter().map(|piece| wrap("ExtensionPos", 2, piece)));
        }
        lookup.children = out;
    }
    Ok(changed)
}

/// Pushes `pair`, or the pieces it halves into while it overflows, onto `pieces`.
fn halve(pair: Element, ctx: &ReadContext, font: &SfntFont, depth: usize, pieces: &mut Vec<Element>) -> Result<()> {
    if depth < MAX_SPLIT_DEPTH
        && build::subtable_overflows("PairPos", &pair, ctx, font)?
        && let Some((first, second)) = split_subtable(&pair)?
    {
        halve(first, ctx, font, depth + 1, pieces)?;
        return halve(second, ctx, font, depth + 1, pieces);
    }
    pieces.push(pair);
    Ok(())
}

/// `splitPairPos`: the first half of a pair-positioning subtable's records and the second, each
/// with the coverage of its own first glyphs; `None` for a subtable of one record.
fn split_subtable(pair: &Element) -> Result<Option<(Element, Element)>> {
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
        let glyphs = coverage.children.iter().enumerate().filter(|(i, g)| pick(*i, *g)).map(|(_, g)| g.clone()).collect();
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
