//! Which number of a character list each glyph takes. The list is a public one of the app ([`glyphcraft_cid_lists`]) or one
//! of the font's own, read from a CMap file and kept in its user data.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use glyphcraft_cid_lists::{List, list, read, write};
use glyphcraft_model::cid::{MAX_CID, Ros};
use glyphcraft_model::plist::{Data, Dict, Str, Value};
use glyphcraft_model::{Font, UserData};

use super::{CodeKind, cid_in_name, parse_cmap};

/// In the font's user data: lists read from CMap files, by `Registry-Ordering`.
pub const OWN_LISTS_KEY: &str = "com.glyphcraft.characterLists";
/// The value of the `ROS` parameter that says: no character list, whatever the font has.
pub const NONE: &str = glyphcraft_model::cid::NO_ROS;
/// What the name of a vertical form ends in.
const VERTICAL: &str = ".vert";

fn key(ros: &Ros) -> String {
    format!("{}-{}", ros.registry, ros.ordering)
}

/// The list of a collection: the font's own, else the app's. `None` when neither has it, or the font's is damaged.
pub fn of(font: &Font, ros: &Ros) -> Option<Cow<'static, List>> {
    match font.info.user_data.get(OWN_LISTS_KEY).and_then(Value::as_dict).and_then(|lists| lists.get(&key(ros))) {
        Some(Value::Data(own)) => read(own.bytes())?.into_iter().next().map(Cow::Owned),
        Some(_) => None,
        None => list(&ros.registry, &ros.ordering).map(Cow::Borrowed),
    }
}

/// Whether the app has the list of `ros`.
pub fn built_in_has(ros: &Ros) -> bool {
    list(&ros.registry, &ros.ordering).is_some()
}

/// Whether `font` has a list of its own for `ros`, from a CMap file.
pub fn has_own(font: &Font, ros: &Ros) -> bool {
    font.info.user_data.get(OWN_LISTS_KEY).and_then(Value::as_dict).is_some_and(|lists| lists.get(&key(ros)).is_some())
}

/// Whether the list of `ros` in `font` is there and cannot be read.
pub fn damaged(font: &Font, ros: &Ros) -> bool {
    has_own(font, ros) && of(font, ros).is_none()
}

/// The collection and the list a CMap file gives.
pub fn from_cmap(bytes: &[u8]) -> Result<(Ros, List), String> {
    let cmap = parse_cmap(bytes, CodeKind::Unicode).map_err(|e| e.to_string())?;
    if let Some(other) = &cmap.uses {
        return Err(format!("it uses the CMap `{other}`; choose that one"));
    }
    let supplement = cmap.supplement.unwrap_or(0);
    let text = format!("{}-{}-{supplement}", cmap.registry.as_deref().unwrap_or_default(), cmap.ordering.as_deref().unwrap_or_default());
    let ros = Ros::parse(&text).ok_or("it doesn't name its character list")?;
    let codes: Vec<(u32, u32)> = cmap.cids.iter().filter(|(code, cid)| **code <= 0x10_FFFF && **cid <= MAX_CID).map(|(a, b)| (*a, *b)).collect();
    if codes.is_empty() {
        return Err("it has no characters".into());
    }
    let list = List { ordering: ros.ordering.clone(), codes, ..List::default() };
    Ok((ros, list))
}

/// Keeps `own` in the font as the list of `ros`; `None` takes it away, so that the app's applies.
pub fn keep(data: &mut UserData, ros: &Ros, own: Option<&List>) {
    let mut lists: Dict = data.get(OWN_LISTS_KEY).and_then(Value::as_dict).cloned().unwrap_or_default();
    match own {
        Some(own) => lists.insert(Str::new(key(ros)), Value::Data(Data::new(write(std::slice::from_ref(own))))),
        None => {
            if let Some(at) = lists.entries.iter().position(|(k, _)| k.as_str() == key(ros)) {
                lists.remove_at(at);
            }
        }
    }
    if lists.is_empty() {
        if let Some(at) = data.0.entries.iter().position(|(k, _)| k.as_str() == OWN_LISTS_KEY) {
            data.0.remove_at(at);
        }
    } else {
        data.0.insert(OWN_LISTS_KEY, Value::Dict(lists));
    }
}

/// The last number of `list` in `supplement`.
pub fn last(list: &List, supplement: u32) -> u32 {
    let stated = usize::try_from(supplement).ok().and_then(|at| list.last.get(at)).or(list.last.last()).copied();
    stated.unwrap_or_else(|| list.codes.iter().chain(&list.vertical).map(|(_, cid)| *cid).max().unwrap_or(0))
}

/// A radical, or an ideograph that is in Unicode a second time for the sake of an older encoding. It shares its number with the
/// usual character, whose glyph comes first.
fn second_form(code: u32) -> bool {
    matches!(code, 0x2E80..=0x2FDF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

/// The number of each of `glyphs` (name and code points) that is on `list`, each number once: the one in its name
/// (`cid01234`), else that of its character, else, for `….vert`, that of the vertical form of the character it stands for.
pub fn numbers<'g>(list: &List, supplement: u32, glyphs: impl Iterator<Item = (&'g str, &'g [u32])>) -> HashMap<&'g str, u32> {
    let glyphs: Vec<(&str, &[u32])> = glyphs.filter(|(name, _)| *name != crate::order::NOTDEF).collect();
    let mut codes_of: HashMap<&str, &[u32]> = HashMap::with_capacity(glyphs.len());
    for (name, codes) in &glyphs {
        codes_of.entry(name).or_insert(codes);
    }
    // (order of precedence, glyph, number)
    let mut wanted: Vec<(u8, usize, u32)> = Vec::with_capacity(glyphs.len());
    for (at, (name, codes)) in glyphs.iter().enumerate() {
        if let Some(cid) = cid_in_name(name) {
            wanted.push((0, at, cid));
            continue;
        }
        for code in *codes {
            if let Some(cid) = list.cid(*code, supplement) {
                wanted.push((if second_form(*code) { 3 } else { 1 }, at, cid));
            }
        }
        for code in name.strip_suffix(VERTICAL).and_then(|base| codes_of.get(base)).copied().unwrap_or_default() {
            if let Some(cid) = list.vertical(*code, supplement) {
                wanted.push((2, at, cid));
            }
        }
    }
    wanted.sort_by_key(|(rank, at, _)| (*rank, *at));
    let mut out = HashMap::with_capacity(glyphs.len());
    let mut taken = HashSet::new();
    for (rank, at, cid) in wanted {
        let Some((name, _)) = glyphs.get(at) else { continue };
        // Number 0 is `.notdef`'s, unless a glyph is named so.
        if (cid > 0 || rank == 0) && !out.contains_key(name) && taken.insert(cid) {
            out.insert(*name, cid);
        }
    }
    out
}
