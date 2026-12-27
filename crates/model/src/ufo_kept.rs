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
//!
//! The font has one value of each of these per glyph, read from one source: the default source, or
//! the first other one with the glyph. Whether a value was edited is asked of that source's lists,
//! whatever became of the source since. So the font records which it was ([`READ_FROM`]), and keeps
//! the lists of a source that is removed ([`keep_removed`]).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::plist::{Array, Dict, Str, Value};
use crate::ufo_classes::{LIB, OPENTYPE_CATEGORIES};
use crate::{Extra, Family, Font, Glyph, Master};

/// The key of the renamed and copied glyphs in a master's [`Extra`]: a dictionary from the glyph's
/// name to the name the UFO was read with, or to an empty text for a copy.
pub const GLYPH_NAMES: &str = "glyphNames";
/// The key (designspace family) of the source that values were read from, by id: in the font's
/// [`Extra`] the default source of the document, which every glyph without the key was read from; in
/// a glyph's the source it was read from in its place, the default one not having the glyph. A font
/// that an older version saved has none.
pub const READ_FROM: &str = "readFrom";
/// The key of the font's [`Extra`] (designspace family) with the removed sources that values were read
/// from: a dictionary from a source's id to its entries of the UFO family.
const REMOVED: &str = "removedSources";
/// Most removed sources a font keeps: they are looked up one after the other, for each source the glyphs
/// name. A list with more is no record.
const MAX_REMOVED: usize = 1024;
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

/// Whether the UFO `master` was read from had a file for the glyph that is named `glyph` now, in any layer.
pub fn had_file(master: &Master, glyph: &str) -> bool {
    let read = renamed(&master.extra).find(|(now, _)| *now == glyph).map_or(glyph, |(_, read)| read);
    let contents = master.extra.get(Family::Ufo, CONTENTS).and_then(Value::as_dict);
    contents.is_some_and(|c| c.entries.iter().filter_map(|(_, d)| d.as_dict()).any(|d| d.get(read).is_some()))
}

fn keeps_names(extra: &Extra) -> bool {
    [LIB, GROUPS, CONTENTS].iter().any(|k| extra.get(Family::Ufo, k).is_some())
}

/// The source that the font's own values, and those of the glyphs it had, were read from: the default
/// one of the document as it was read. `None` where the font has no such record.
pub fn default_source(font: &Font) -> Option<Cow<'_, Master>> {
    source(font, font.extra.get(Family::Designspace, READ_FROM)?.as_str()?)
}

/// The id of the source the values of `g` were read from, `default` being the default source's.
pub fn glyph_source<'a>(g: &'a Glyph, default: &'a str) -> &'a str {
    g.extra.get(Family::Designspace, READ_FROM).and_then(Value::as_str).unwrap_or(default)
}

fn removed(font: &Font) -> Option<&Dict> {
    font.extra.get(Family::Designspace, REMOVED).and_then(Value::as_dict).filter(|d| d.len() <= MAX_REMOVED)
}

/// The source `id` that values were read from: as it was when it was removed, with what [`keep_removed`]
/// was given alone, else the master. A new master may have the id of a removed one.
pub fn source<'a>(font: &'a Font, id: &str) -> Option<Cow<'a, Master>> {
    match removed(font).and_then(|d| d.get(id)).and_then(Value::as_dict) {
        Some(kept) => Some(Cow::Owned(removed_source(id, kept))),
        None => font.masters.iter().find(|m| m.id == id).map(Cow::Borrowed),
    }
}

fn removed_source(id: &str, kept: &Dict) -> Master {
    let mut m = Master { id: id.to_string(), ..Master::default() };
    for (key, value) in &kept.entries {
        m.extra.push(Family::Ufo, key.clone(), value.clone());
    }
    m
}

/// The removed sources that values were read from.
pub fn removed_sources(font: &Font) -> Vec<Master> {
    removed(font).into_iter().flat_map(|d| &d.entries).filter_map(|(id, v)| Some(removed_source(id.as_str(), v.as_dict()?))).collect()
}

/// Whether values were read from the source `m` and `m` is still that source.
pub fn is_read_source(font: &Font, m: &Master) -> bool {
    let Some(default) = font.extra.get(Family::Designspace, READ_FROM).and_then(Value::as_str) else { return false };
    let is_removed = removed(font).is_some_and(|d| d.get(&m.id).is_some());
    !is_removed && (default == m.id || font.glyphs.iter().any(|g| glyph_source(g, default) == m.id))
}

/// Keeps the entries of the UFO family of `sources`, which are removed from the font, each in place of
/// what was kept of a source with its id.
pub fn keep_removed(font: &mut Font, sources: &[Master]) {
    if sources.is_empty() {
        return;
    }
    let mut all = removed(font).cloned().unwrap_or_default();
    for m in sources {
        let mut kept = Dict::new();
        kept.entries.extend(m.extra.of(Family::Ufo).map(|e| (e.key.clone(), e.value.clone())));
        all.insert(m.id.as_str(), Value::Dict(kept));
    }
    Arc::make_mut(&mut font.extra).insert(Family::Designspace, REMOVED, Value::Dict(all));
}

/// Takes out the record of what the values were read from, for a font whose values are not those any
/// more.
pub fn forget_sources(font: &mut Font) {
    let recorded = |k: &str| font.extra.get(Family::Designspace, k).is_some();
    if recorded(READ_FROM) || recorded(REMOVED) {
        let extra = Arc::make_mut(&mut font.extra);
        extra.remove(Family::Designspace, READ_FROM);
        extra.remove(Family::Designspace, REMOVED);
    }
}

/// Edits what every master, and every removed source that values were read from, keeps of its UFO.
fn edit_kept(font: &mut Font, edit: impl Fn(&mut Extra)) {
    if font.masters.iter().any(|m| keeps_names(&m.extra)) {
        Arc::make_mut(&mut font.masters).iter_mut().filter(|m| keeps_names(&m.extra)).for_each(|m| edit(&mut m.extra));
    }
    let mut removed = removed_sources(font);
    removed.iter_mut().for_each(|m| edit(&mut m.extra));
    keep_removed(font, &removed);
}

/// Renames glyphs (old name → new name) in what the masters keep. A new name a list already had,
/// without a glyph, goes: the renamed glyph takes its place.
pub(crate) fn rename_glyphs(font: &mut Font, map: &HashMap<&str, &str>) {
    let taken: HashSet<&str> = map.values().copied().filter(|n| !map.contains_key(n)).collect();
    // The font's own groups keep such a name, so the kept ones do too: the two are compared.
    let groups = Arc::clone(&font.groups);
    let plain: HashSet<&str> = groups.iter().map(|g| g.name.as_str()).collect();
    let none = HashSet::new();
    edit_kept(font, |extra| {
        if let Some(Value::Dict(groups)) = extra.get(Family::Ufo, GROUPS) {
            let mut groups = groups.clone();
            for (name, members) in &mut groups.entries {
                if let Value::Array(members) = members {
                    rename_items(members, map, if plain.contains(name.as_str()) { &none } else { &taken });
                }
            }
            extra.insert(Family::Ufo, GROUPS, Value::Dict(groups));
        }
        if let Some(Value::Dict(lib)) = extra.get(Family::Ufo, LIB) {
            let mut lib = lib.clone();
            rename_in_lib(&mut lib, map, &taken);
            extra.insert(Family::Ufo, LIB, Value::Dict(lib));
        }
        rename_record(extra, map);
    });
}

/// The glyph names in the lists and maps of `lib`, the lib of a UFO or a designspace, each with the key it stands under.
pub(crate) fn names_in_lib(lib: &Dict) -> Vec<(&'static str, &str)> {
    let mut out = Vec::new();
    for key in [GLYPH_ORDER, SKIP_EXPORT] {
        let list = lib.get(key).and_then(Value::as_array);
        out.extend(list.into_iter().flat_map(|a| &a.items).filter_map(Value::as_str).map(|name| (key, name)));
    }
    for key in NAME_MAPS {
        let values = lib.get(key).and_then(Value::as_dict);
        out.extend(values.into_iter().flat_map(|d| &d.entries).map(|(name, _)| (key, name.as_str())));
    }
    out
}

/// Renames glyphs (old name → new name) in the lists and maps of [`names_in_lib`]. The names `taken`, new ones that no glyph
/// had, go.
pub(crate) fn rename_in_lib(lib: &mut Dict, map: &HashMap<&str, &str>, taken: &HashSet<&str>) {
    for key in [GLYPH_ORDER, SKIP_EXPORT] {
        if let Some(Value::Array(list)) = lib.get_mut(key) {
            rename_items(list, map, taken);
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
    if copies.is_empty() {
        return;
    }
    // A copy takes the place of a name a list had without a glyph.
    let made: HashSet<&str> = copies.iter().map(|(_, copy)| copy.as_str()).collect();
    let map: HashMap<&str, &str> = copies.iter().map(|(glyph, copy)| (glyph.as_str(), copy.as_str())).collect();
    edit_kept(font, |extra| {
        if let Some(Value::Dict(groups)) = extra.get(Family::Ufo, GROUPS) {
            let mut groups = groups.clone();
            let in_kerning = kerning_names(extra);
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
            extra.insert(Family::Ufo, GROUPS, Value::Dict(groups));
        }
        if let Some(Value::Dict(lib)) = extra.get(Family::Ufo, LIB) {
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
            extra.insert(Family::Ufo, LIB, Value::Dict(lib));
        }
        if extra.get(Family::Ufo, CONTENTS).is_some() {
            let mut names: Vec<(String, String)> = renamed(extra).map(|(now, was)| (now.to_string(), was.to_string())).collect();
            names.extend(copies.iter().map(|(_, copy)| (copy.clone(), String::new())));
            store_record(extra, names);
        }
    });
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

    #[test]
    fn a_list_of_more_removed_sources_than_a_font_keeps_is_no_record() {
        for (count, kept) in [(MAX_REMOVED, MAX_REMOVED), (MAX_REMOVED + 1, 0)] {
            let list = (0..count).map(|i| (Str::new(format!("m{i}")), Value::Dict(Dict::new()))).collect();
            let mut f = Font::new("Test");
            Arc::make_mut(&mut f.extra).insert(Family::Designspace, REMOVED, Value::Dict(list));
            assert_eq!((removed_sources(&f).len(), source(&f, "m0").is_some()), (kept, kept > 0));
        }
    }
}
