//! The glyph names in what each master keeps of the UFO it was read from.
//!
//! A master read from a UFO keeps that UFO's `groups.plist` and `lib.plist` as read
//! ([`Family::Ufo`] entries of its [`Extra`]). The UFO writer compares the default source's with the
//! model to tell what was edited, and gives every other source its own lists with those edits. That
//! comparison goes by glyph name, so a glyph that is renamed or copied is renamed or copied in the
//! kept lists too: the kerning groups and other groups, `public.glyphOrder`,
//! `public.skipExportGlyphs`, `public.postscriptNames` and `public.openTypeCategories`.
//!
//! The record [`GLYPH_NAMES`] says which glyph a name of the UFO's `contents.plist` is now.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::plist::{Array, Dict, Str, Value};
use crate::ufo_classes::{LIB, OPENTYPE_CATEGORIES};
use crate::{Extra, Family, Font, Master};

/// The key of the renamed and copied glyphs in a master's [`Extra`]: a dictionary from the glyph's
/// name to the name the UFO was read with, or to an empty text for a copy.
pub const GLYPH_NAMES: &str = "glyphNames";
/// The kept `groups.plist`.
const GROUPS: &str = "groups.plist";
/// The kept `kerning.plist`.
const KERNING: &str = "kerning.plist";
/// The kept `contents.plist` of each layer, by folder.
const CONTENTS: &str = "contents";
const GLYPH_ORDER: &str = "public.glyphOrder";
const SKIP_EXPORT: &str = "public.skipExportGlyphs";
/// The lib's maps from glyph names to a value of the glyph.
const NAME_MAPS: [&str; 2] = ["public.postscriptNames", OPENTYPE_CATEGORIES];

/// The entries of [`GLYPH_NAMES`]: a glyph's name now, and the one it was read with.
pub fn renamed(extra: &Extra) -> impl Iterator<Item = (&str, &str)> {
    let record = extra.get(Family::Ufo, GLYPH_NAMES).and_then(Value::as_dict);
    record.into_iter().flat_map(|d| &d.entries).filter_map(|(now, read)| Some((now.as_str(), read.as_str()?)))
}

fn keeps_names(m: &Master) -> bool {
    [LIB, GROUPS, CONTENTS].iter().any(|k| m.extra.get(Family::Ufo, k).is_some())
}

/// Renames glyphs (old name → new name) in what the masters keep. A new name a list already had,
/// without a glyph, goes: the renamed glyph takes its place.
pub(crate) fn rename_glyphs(font: &mut Font, map: &HashMap<&str, &str>) {
    if !font.masters.iter().any(keeps_names) {
        return;
    }
    let taken: HashSet<&str> = map.values().copied().filter(|n| !map.contains_key(n)).collect();
    // The font's own groups keep such a name, so the kept ones do too: the two are compared.
    let plain: HashSet<&str> = font.groups.iter().map(|g| g.name.as_str()).collect();
    let none = HashSet::new();
    for m in Arc::make_mut(&mut font.masters).iter_mut().filter(|m| keeps_names(m)) {
        if let Some(Value::Dict(groups)) = m.extra.get(Family::Ufo, GROUPS) {
            let mut groups = groups.clone();
            for (name, members) in &mut groups.entries {
                if let Value::Array(members) = members {
                    rename_items(members, map, if plain.contains(name.as_str()) { &none } else { &taken });
                }
            }
            m.extra.insert(Family::Ufo, GROUPS, Value::Dict(groups));
        }
        if let Some(Value::Dict(lib)) = m.extra.get(Family::Ufo, LIB) {
            let mut lib = lib.clone();
            for key in [GLYPH_ORDER, SKIP_EXPORT] {
                if let Some(Value::Array(list)) = lib.get_mut(key) {
                    rename_items(list, map, &taken);
                }
            }
            for key in NAME_MAPS {
                let Some(Value::Dict(values)) = lib.get_mut(key) else { continue };
                values.entries.retain(|(k, _)| !taken.contains(k.as_str()));
                for (k, _) in &mut values.entries {
                    if let Some(to) = map.get(k.as_str()) {
                        *k = Str::new(*to);
                    }
                }
            }
            m.extra.insert(Family::Ufo, LIB, Value::Dict(lib));
        }
        rename_record(&mut m.extra, map);
    }
}

fn rename_items(list: &mut Array, map: &HashMap<&str, &str>, taken: &HashSet<&str>) {
    list.items.retain(|v| !v.as_str().is_some_and(|n| taken.contains(n)));
    for item in &mut list.items {
        if let Some(to) = item.as_str().and_then(|n| map.get(n)) {
            *item = Value::String(Str::new(*to));
        }
    }
}

/// Follows renames in [`GLYPH_NAMES`]. A glyph that has the name it was read with has no entry.
fn rename_record(extra: &mut Extra, map: &HashMap<&str, &str>) {
    let mut now: Vec<(String, String)> = Vec::new();
    {
        let Some(contents) = extra.get(Family::Ufo, CONTENTS).and_then(Value::as_dict) else { return };
        let read: HashSet<&str> =
            contents.entries.iter().filter_map(|(_, d)| d.as_dict()).flat_map(|d| &d.entries).map(|(n, _)| n.as_str()).collect();
        let (mut recorded, mut gone) = (HashSet::new(), HashSet::new());
        for (name, was) in renamed(extra) {
            recorded.insert(name);
            gone.insert(was);
            now.push((map.get(name).copied().unwrap_or(name).to_string(), was.to_string()));
        }
        let first = map.iter().filter(|(old, _)| !recorded.contains(*old) && !gone.contains(*old) && read.contains(*old));
        now.extend(first.map(|(old, new)| (new.to_string(), old.to_string())));
    }
    now.retain(|(name, was)| name != was);
    store_record(extra, now);
}

fn store_record(extra: &mut Extra, mut names: Vec<(String, String)>) {
    names.sort();
    names.dedup_by(|a, b| a.0 == b.0);
    if names.is_empty() {
        extra.remove(Family::Ufo, GLYPH_NAMES);
        return;
    }
    let mut record = Dict::new();
    record.entries.extend(names.into_iter().map(|(name, was)| (Str::new(name), Value::String(Str::new(was)))));
    extra.insert(Family::Ufo, GLYPH_NAMES, Value::Dict(record));
}

/// Gives copies of glyphs (`(glyph, copy)`) the kept data of the glyph they copy: each source's own
/// kerning groups, export list and name maps hold the copy after the glyph.
pub fn copy_glyphs(font: &mut Font, copies: &[(String, String)]) {
    if copies.is_empty() || !font.masters.iter().any(keeps_names) {
        return;
    }
    // A copy takes the place of a name a list had without a glyph.
    let made: HashSet<&str> = copies.iter().map(|(_, copy)| copy.as_str()).collect();
    let map: HashMap<&str, &str> = copies.iter().map(|(glyph, copy)| (glyph.as_str(), copy.as_str())).collect();
    for m in Arc::make_mut(&mut font.masters).iter_mut().filter(|m| keeps_names(m)) {
        if let Some(Value::Dict(groups)) = m.extra.get(Family::Ufo, GROUPS) {
            let mut groups = groups.clone();
            let in_kerning = kerning_names(&m.extra);
            for (name, members) in &mut groups.entries {
                let name = name.as_str();
                let is_kern =
                    ["public.kern1.", "public.kern2.", "@MMK_L_", "@MMK_R_"].iter().any(|p| name.starts_with(p)) || in_kerning.contains(name);
                if let Value::Array(members) = members
                    && is_kern
                {
                    copy_items(members, &map, &made);
                }
            }
            m.extra.insert(Family::Ufo, GROUPS, Value::Dict(groups));
        }
        if let Some(Value::Dict(lib)) = m.extra.get(Family::Ufo, LIB) {
            let mut lib = lib.clone();
            if let Some(Value::Array(list)) = lib.get_mut(SKIP_EXPORT) {
                copy_items(list, &map, &made);
            }
            for key in NAME_MAPS {
                let Some(Value::Dict(values)) = lib.get_mut(key) else { continue };
                let entries = std::mem::take(&mut values.entries);
                for (k, v) in entries {
                    if made.contains(k.as_str()) {
                        continue;
                    }
                    let copy = map.get(k.as_str()).map(|copy| (Str::new(*copy), v.clone()));
                    values.entries.push((k, v));
                    values.entries.extend(copy);
                }
            }
            m.extra.insert(Family::Ufo, LIB, Value::Dict(lib));
        }
        if m.extra.get(Family::Ufo, CONTENTS).is_some() {
            let mut names: Vec<(String, String)> = renamed(&m.extra).map(|(now, was)| (now.to_string(), was.to_string())).collect();
            names.extend(copies.iter().map(|(_, copy)| (copy.clone(), String::new())));
            store_record(&mut m.extra, names);
        }
    }
}

fn copy_items(list: &mut Array, map: &HashMap<&str, &str>, made: &HashSet<&str>) {
    if !list.items.iter().any(|v| v.as_str().is_some_and(|n| map.contains_key(n))) {
        return;
    }
    for item in std::mem::take(&mut list.items) {
        if item.as_str().is_some_and(|n| made.contains(n)) {
            continue;
        }
        let copy = item.as_str().and_then(|n| map.get(n)).map(|copy| Value::String(Str::new(*copy)));
        list.items.push(item);
        list.items.extend(copy);
    }
}

/// Every side of the kept `kerning.plist`: a UFO 2 kerning group can be told from other groups only
/// by a pair that names it. A side that is a glyph's name names no group of the file.
fn kerning_names(extra: &Extra) -> HashSet<String> {
    let kerning = extra.get(Family::Ufo, KERNING).and_then(Value::as_dict);
    let mut out = HashSet::new();
    for (first, seconds) in kerning.into_iter().flat_map(|d| &d.entries) {
        out.insert(first.as_str().to_string());
        out.extend(seconds.as_dict().into_iter().flat_map(|d| &d.entries).map(|(s, _)| s.as_str().to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn record(font: &Font) -> Vec<(String, String)> {
        renamed(&font.masters[0].extra).map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_record_follows_chains_and_ends_when_the_glyph_has_its_name_again() {
        let mut f = Font::new("Kept");
        let mut names = Dict::new();
        for n in ["A", "B", "C"] {
            names.insert(n, Value::String(Str::new(format!("{n}.glif"))));
        }
        let mut contents = Dict::new();
        contents.insert("glyphs", Value::Dict(names));
        Arc::make_mut(&mut f.masters)[0].extra.push(Family::Ufo, CONTENTS, Value::Dict(contents));
        let before = f.masters.clone();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        crate::rename_glyphs(&mut f, &[pair("A", "B"), pair("B", "A")]).unwrap();
        assert_eq!(record(&f), [pair("A", "B"), pair("B", "A")], "a swap");
        crate::rename_glyphs(&mut f, &[pair("A", "A.x")]).unwrap();
        assert_eq!(record(&f), [pair("A.x", "B"), pair("B", "A")]);
        crate::rename_glyphs(&mut f, &[pair("B", "A"), pair("A.x", "B")]).unwrap();
        assert_eq!(f.masters, before);
    }
}
