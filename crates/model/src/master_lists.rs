//! Lists that a font states in several parameters, and whose of them count for a master.
//!
//! A UFO states the code pages, the selection bits and the name records as one list each. The model holds a list in the
//! parameters of the reference's format: the code pages and the bits that no code page stands for, two flags and the other
//! selection bits, one entry per name record. A list that a master states takes the place of the font's as a whole:
//!
//! - **Code pages**, in every format: `codePageRanges` of a master takes the place of the font's other bits too
//!   (glyphsLib's `OS2CodePageRangesParamHandler`, Apache-2.0, sets the whole list).
//! - **Selection bits** in a UFO: a master states each part that differs, a flag that is off included, which turns the
//!   font's off. In a `.glyphs` file the bits of every level add up (glyphsLib's `OS2SelectionParamHandler`).
//! - **Name records** in a UFO: the entries of a master take the place of all of the font's. In a `.glyphs` file the
//!   entries of every level add up (glyphsLib's `NameRecordParamHandler`).

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_plist::{Number, Value};

use crate::{Family, Font, Param, Property, PropertyValue, param_flag};

pub const NAME_ENTRY: &str = "Name Table Entry";
/// The name records of a UFO that are kept as written; empty, a list of none.
pub const NAME_RECORDS: &str = "openTypeNameRecords";
pub const PREVENT_NAME: &str = "Prevent Name ID";
pub const CODE_PAGES: &str = "codePageRanges";
/// The bits of the code page ranges that no code page stands for.
pub const CODE_PAGE_REST: &str = "codePageRangesUnsupportedBits";
/// The parameters that each stand for one bit of `fsSelection`.
pub const SELECTION_FLAGS: [&str; 2] = ["Use Typo Metrics", "Has WWS Names"];
/// The other bits of `fsSelection`.
pub const SELECTION_REST: &str = "openTypeOS2SelectionUnsupportedBits";
/// Parameters of which every row counts: in a `.glyphs` file those of every level.
pub const ADDED_PARAMS: [&str; 2] = [NAME_ENTRY, PREVENT_NAME];

/// Whether the parameter `name`, in the catalogue's spelling, is one of those that make up the code pages, the selection bits
/// or the name records.
pub fn is_list_part(name: &str) -> bool {
    [CODE_PAGES, CODE_PAGE_REST, SELECTION_REST, NAME_ENTRY].contains(&name) || SELECTION_FLAGS.contains(&name)
}

/// The key (designspace family) in the font's [`crate::Extra`] of a font whose masters state each part of a list that
/// differs from the font's. A font that an older version saved has none: its masters state only the parts that differ.
const STATED_WHOLE: &str = "listsStatedWhole";

/// Whether the masters of `font` state their lists part by part ([`STATED_WHOLE`]).
pub fn are_stated_whole(font: &Font) -> bool {
    font.extra.get(Family::Designspace, STATED_WHOLE).is_some()
}

/// Records that the masters of the font `extra` belongs to state their lists part by part.
pub fn mark_stated_whole(extra: &mut crate::Extra) {
    extra.insert(Family::Designspace, STATED_WHOLE, Value::Number(Number::int(1)));
}

/// The selection bits of a UFO that are kept as written.
pub const SELECTION: &str = "openTypeOS2Selection";

fn is_on(p: &Param, name: &str) -> bool {
    !p.disabled && p.name == name
}

/// Which parameters of the font give way to the lists that a more specific level states, beside those of the same name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stated {
    /// The level is a master of a UFO or a designspace, whose lists stand by themselves.
    whole: bool,
    pages: bool,
    records: bool,
    /// The selection bits as written, and any part of them.
    selection: bool,
    selection_part: bool,
}

impl Stated {
    /// The lists that enabled parameters called `names` (in the catalogue's spelling) state. `whole`: they are those of a
    /// master of a UFO or a designspace.
    pub fn of<'a>(names: impl IntoIterator<Item = &'a str>, whole: bool) -> Self {
        let mut out = Self { whole, ..Self::default() };
        for name in names {
            match name {
                CODE_PAGES => out.pages = true,
                NAME_ENTRY | NAME_RECORDS => out.records = true,
                SELECTION => out.selection = true,
                _ if name == SELECTION_REST || SELECTION_FLAGS.contains(&name) => out.selection_part = true,
                _ => {}
            }
        }
        out
    }

    /// Whether the font's parameter `name` gives way to these lists, whatever parameters have its own name.
    pub fn covers(self, name: &str) -> bool {
        match name {
            CODE_PAGE_REST => self.pages,
            NAME_ENTRY | NAME_RECORDS => self.whole && self.records,
            SELECTION => self.whole && self.selection_part,
            _ => self.whole && self.selection && (name == SELECTION_REST || SELECTION_FLAGS.contains(&name)),
        }
    }

    /// Whether the font's parameter `name` stays beside the level's own of that name.
    pub fn adds(self, name: &str) -> bool {
        !self.whole && ADDED_PARAMS.contains(&name)
    }

    /// Whether a flag that is off leaves the font's on.
    pub fn keeps_flags_on(self) -> bool {
        !self.whole
    }
}

/// What to tell about master `m` of `font`, a UFO or a designspace that an older version saved: such a file states only
/// the parts of a list that differ, and where a part of the font's list gives way now it once counted too.
pub fn taken_over(font: &Font, m: &crate::Master) -> Vec<String> {
    if are_stated_whole(font) {
        return Vec::new();
    }
    let has = |params: &crate::Params, wanted: &[&str]| {
        params.0.iter().any(|p| !p.disabled && wanted.contains(&crate::param_names::catalogue_name(&p.name).as_ref()))
    };
    let label = font.master_label(m);
    let mut out = Vec::new();
    if has(&m.params, &[CODE_PAGES]) && !has(&m.params, &[CODE_PAGE_REST]) && has(&font.info.params, &[CODE_PAGE_REST]) {
        out.push(format!("the code pages of master `{label}` take the place of the font's, so the font's `{CODE_PAGE_REST}` is not used"));
    }
    if has(&m.params, &[NAME_ENTRY]) && has(&font.info.params, &[NAME_ENTRY]) {
        out.push(format!("the `{NAME_ENTRY}` parameters of master `{label}` take the place of the font's, which are not used"));
    }
    out
}

/// Before a font of another format becomes a UFO or a designspace, where a master's list stands by itself: each master
/// states the rows that added up for it, and no flag that is off where the font's is on. Whether anything changed.
pub fn into_ufo(font: &mut Font) -> bool {
    let info = Arc::clone(&font.info);
    let mut changed = false;
    for name in ADDED_PARAMS {
        let rows: Vec<Param> = info.params.0.iter().filter(|p| is_on(p, name)).cloned().collect();
        if rows.is_empty() || !font.masters.iter().any(|m| m.params.0.iter().any(|p| is_on(p, name))) {
            continue;
        }
        for m in Arc::make_mut(&mut font.masters) {
            // Of two entries with the same numbers the later one counts.
            if let Some(at) = m.params.0.iter().position(|p| is_on(p, name)) {
                m.params.0.splice(at..at, rows.iter().cloned());
            }
        }
        changed = true;
    }
    for name in SELECTION_FLAGS {
        let on = info.params.get(name).and_then(param_flag) == Some(true);
        let off = |p: &Param| is_on(p, name) && param_flag(&p.value) != Some(true);
        if !on || !font.masters.iter().any(|m| m.params.0.iter().any(off)) {
            continue;
        }
        for m in Arc::make_mut(&mut font.masters) {
            m.params.0.retain(|p| !off(p));
        }
        changed = true;
    }
    changed
}

/// Before a UFO or a designspace becomes a `.glyphs` file, where the rows and flags of the font and a master add up: a list
/// that some master states otherwise goes from the font to the masters that state none, and so do the other languages of a
/// name. Whether anything changed.
pub fn into_glyphs(font: &mut Font) -> bool {
    let mut changed = false;
    let mut hand_down = |font: &mut Font, name: &str, states: &dyn Fn(&Param) -> bool| {
        let rows: Vec<Param> = font.info.params.0.iter().filter(|p| is_on(p, name)).cloned().collect();
        if rows.is_empty() || !font.masters.iter().any(|m| m.params.0.iter().any(states)) {
            return;
        }
        Arc::make_mut(&mut font.info).params.0.retain(|p| !is_on(p, name));
        for m in Arc::make_mut(&mut font.masters) {
            if !m.params.0.iter().any(states) {
                m.params.0.extend(rows.iter().cloned());
            }
        }
        changed = true;
    };
    hand_down(font, NAME_ENTRY, &|p| is_on(p, NAME_ENTRY) || is_on(p, NAME_RECORDS));
    hand_down(font, PREVENT_NAME, &|p| is_on(p, PREVENT_NAME));
    hand_down(font, SELECTION_REST, &|p| is_on(p, SELECTION_REST));
    for name in SELECTION_FLAGS {
        // A master that turns the flag on as well needs nothing.
        if font.masters.iter().any(|m| m.params.0.iter().any(|p| is_on(p, name) && param_flag(&p.value) != Some(true))) {
            hand_down(font, name, &|p| is_on(p, name));
        }
    }
    // A list of none says so only to a UFO.
    let none = |p: &Param| p.name == NAME_RECORDS && p.value.as_array().is_some_and(|a| a.items.is_empty());
    if font.masters.iter().any(|m| m.params.0.iter().any(none)) {
        Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| m.params.0.retain(|p| !none(p)));
        changed = true;
    }
    // Nor does a name without a value: the font's other languages go to the masters that have them.
    let no_value = |p: &Property| matches!(&p.value, PropertyValue::Localized(v) if v.is_empty());
    let keys: BTreeSet<String> = font.masters.iter().flat_map(|m| m.properties.0.iter()).filter(|p| no_value(p)).map(|p| p.key.clone()).collect();
    for key in keys {
        let whole = font.info.properties.get(&key).cloned();
        if let Some(p) = Arc::make_mut(&mut font.info).properties.0.iter_mut().find(|p| p.key == key)
            && let PropertyValue::Localized(values) = &mut p.value
        {
            values.retain(|l| ["dflt", "default", "ENG"].contains(&l.language.as_str()));
        }
        Arc::make_mut(&mut font.info).properties.0.retain(|p| p.key != key || !no_value(p));
        for m in Arc::make_mut(&mut font.masters) {
            match m.properties.0.iter().position(|p| p.key == key) {
                Some(at) if m.properties.0.get(at).is_some_and(no_value) => {
                    m.properties.0.remove(at);
                }
                Some(_) => {}
                None => m.properties.0.extend(whole.iter().cloned()),
            }
        }
        changed = true;
    }
    changed
}
