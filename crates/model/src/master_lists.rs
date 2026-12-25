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

use std::sync::Arc;

use glyphcraft_plist::{Number, Value};

use crate::{Family, Font, Param, param_flag};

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

fn is_on(p: &Param, name: &str) -> bool {
    !p.disabled && p.name == name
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
/// that some master states otherwise goes from the font to the masters that state none. Whether anything changed.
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
    changed
}
