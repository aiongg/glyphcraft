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
//! - **Name records** in a UFO: the records of a master, entries and other languages of a name alike, take the place of all
//!   of the font's ([`states_records`]). In a `.glyphs` file the entries of every level add up (glyphsLib's
//!   `NameRecordParamHandler`), and a name of a master takes the place of the font's in all languages.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_plist::{Array, Number, Str, Value};

use crate::ufo_instance::NAMES;
use crate::{DEFAULT_LANGUAGE, Family, Font, FontInfo, LANGUAGES, Localized, Master, Param, Params, Properties, Property, PropertyValue, param_flag};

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
/// differs from the font's. A UFO or designspace that an older version saved as a native file has none: its masters state only
/// the parts that differ.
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

/// Languages whose value is a name's default rather than a record.
const DEFAULT_LANGUAGES: [&str; 3] = [DEFAULT_LANGUAGE, "default", "ENG"];
/// The family name's other languages have a property of their own.
pub const FAMILY_NAMES: &str = "familyNames";
const FAMILY_NAME_ID: u16 = 1;

fn is_on(p: &Param, name: &str) -> bool {
    !p.disabled && p.name == name
}

/// Whether a text of a name is for all languages.
pub fn is_default(l: &Localized) -> bool {
    DEFAULT_LANGUAGES.contains(&l.language.as_str())
}

/// The values of a name in other languages than its default, which a UFO holds as name records.
pub fn other_languages(p: &Property) -> impl Iterator<Item = &Localized> {
    let values = match &p.value {
        PropertyValue::Localized(values) => values.as_slice(),
        PropertyValue::Single(_) => &[],
    };
    values.iter().filter(|l| !is_default(l))
}

/// Whether the properties and parameters of a level state name records of a UFO: entries, a list as written (one of none
/// too), or another language of a name.
pub fn states_records(properties: &Properties, params: &Params) -> bool {
    params.0.iter().any(|p| is_on(p, NAME_ENTRY) || is_on(p, NAME_RECORDS)) || properties.0.iter().any(|p| other_languages(p).next().is_some())
}

/// The names of a master of a UFO or a designspace: its own over the font's. The other languages of all names are those of its
/// own records where it has some (`own_records`), else the font's.
pub fn merged_names(font: &Properties, own: &Properties, own_records: bool) -> Properties {
    let none: &[Localized] = &[];
    let merged = |p: &Property| {
        let stated = own.get(&p.key);
        if stated.is_none() && !own_records {
            return Some(p.clone());
        }
        let (theirs, ours) = match (&p.value, stated.map(|q| &q.value)) {
            (PropertyValue::Localized(theirs), Some(PropertyValue::Localized(ours))) => (theirs, ours.as_slice()),
            (PropertyValue::Localized(theirs), None) => (theirs, none),
            _ => return Some(stated.unwrap_or(p).clone()),
        };
        let defaults = if ours.iter().any(is_default) { ours } else { theirs.as_slice() };
        let others = if own_records { ours } else { theirs.as_slice() };
        let values: Vec<Localized> = defaults.iter().filter(|l| is_default(l)).chain(others.iter().filter(|l| !is_default(l))).cloned().collect();
        let extra = stated.unwrap_or(p).extra.clone();
        (!values.is_empty()).then(|| Property { key: p.key.clone(), value: PropertyValue::Localized(values), extra })
    };
    let new = own.0.iter().filter(|p| font.get(&p.key).is_none()).cloned();
    Properties(font.0.iter().filter_map(merged).chain(new).collect())
}

/// The ID that the name `key` has in the name table, where another language of it is a record.
pub fn name_id(key: &str) -> Option<u16> {
    if key == FAMILY_NAMES { Some(FAMILY_NAME_ID) } else { NAMES.iter().find(|(_, property, ..)| *property == key).and_then(|n| n.3) }
}

/// The name records of the font as entries of the name table. `skip` says of which names the other languages are left out.
pub fn records_of(info: &FontInfo, skip: impl Fn(&str) -> bool) -> Vec<Param> {
    let mut out = Vec::new();
    for p in info.properties.0.iter().filter(|p| !skip(&p.key)) {
        let id = name_id(&p.key);
        for l in other_languages(p) {
            let language = LANGUAGES.iter().find(|(tag, _)| *tag == l.language).map(|(_, n)| *n);
            if let (Some(id), Some(language)) = (id, language) {
                out.push(Param::new(NAME_ENTRY, Value::String(Str::new(format!("{id} 3 1 {language}; {}", l.value)))));
            }
        }
    }
    out.extend(info.params.0.iter().filter(|p| is_on(p, NAME_ENTRY)).cloned());
    out
}

/// Whether the property states a text for all languages, so that a UFO has it under the name's own key.
pub fn states_default(p: &Property) -> bool {
    match &p.value {
        PropertyValue::Localized(values) => values.iter().any(is_default),
        PropertyValue::Single(_) => true,
    }
}

/// Which of a name's values is the one for all languages, whether or not it says something. Of several in one language it is the
/// last.
pub fn default_at(values: &[Localized]) -> Option<usize> {
    DEFAULT_LANGUAGES.iter().find_map(|language| values.iter().rposition(|l| l.language == *language))
}

/// The text of a name that an export takes for all languages, where it states one.
pub fn default_text(p: &Property) -> Option<&str> {
    let text = match &p.value {
        PropertyValue::Localized(values) => default_at(values).and_then(|at| values.get(at)).map(|l| l.value.as_str()),
        PropertyValue::Single(text) => Some(text.as_str()),
    };
    text.filter(|text| !text.is_empty())
}

/// Leaves a name its other languages alone; none for one that is the same in all.
pub fn remove_default(p: &mut Property) {
    if let PropertyValue::Localized(values) = &mut p.value {
        values.retain(|l| !is_default(l));
    } else {
        p.value = PropertyValue::Localized(Vec::new());
    }
}

/// Makes a master, whose entries so far add up with those of the font and whose names take the place of the font's in all
/// languages, state its records as a master of a UFO does: all of them, or none where they are the font's. Whether anything
/// changed.
pub fn state_records(info: &FontInfo, properties: &mut Properties, params: &mut Params) -> bool {
    if params.0.iter().any(|p| is_on(p, NAME_RECORDS)) {
        return false;
    }
    let of_font = |key: &str| info.properties.get(key).map(|p| other_languages(p).collect::<Vec<_>>()).unwrap_or_default();
    let has_rows = params.0.iter().any(|p| is_on(p, NAME_ENTRY));
    if !has_rows && properties.0.iter().all(|p| other_languages(p).eq(of_font(&p.key))) {
        let mut changed = false;
        for p in &mut properties.0 {
            if let PropertyValue::Localized(values) = &mut p.value {
                let before = values.len();
                values.retain(is_default);
                changed |= values.len() != before;
            }
        }
        properties.0.retain(|p| !matches!(&p.value, PropertyValue::Localized(values) if values.is_empty()));
        return changed;
    }
    let ids = |p: &Param| p.value.as_str().and_then(|text| text.split_once(';')).map(|(ids, _)| ids.trim().to_string());
    let own: Vec<Option<String>> = params.0.iter().filter(|p| is_on(p, NAME_ENTRY)).map(ids).collect();
    let mut rows = records_of(info, |key| properties.get(key).is_some());
    rows.retain(|p| !own.contains(&ids(p)));
    let mut changed = !rows.is_empty();
    let at = params.0.iter().position(|p| is_on(p, NAME_ENTRY)).unwrap_or(params.0.len());
    params.0.splice(at..at, rows);
    if !states_records(properties, params) {
        params.0.push(Param::new(NAME_RECORDS, Value::Array(Array::default())));
        changed = true;
    }
    changed
}

/// Makes a master state the `Prevent Name ID` rows of the font before its own, which so far add up with them. Whether
/// anything changed.
pub fn state_prevented(info: &FontInfo, params: &mut Params) -> bool {
    let Some(at) = params.0.iter().position(|p| is_on(p, PREVENT_NAME)) else { return false };
    let rows: Vec<Param> = info.params.0.iter().filter(|p| is_on(p, PREVENT_NAME)).cloned().collect();
    let changed = !rows.is_empty();
    params.0.splice(at..at, rows);
    changed
}

/// A master of a UFO or a designspace over which the names, rows and flags of an entry are laid. An entry's rows add up with
/// what the master has and its names take the place of the master's in all languages, while the records of such a master stand
/// by themselves. So [`Laying::begin`] first gives each name of the master all the languages it has, and [`Laying::end`] makes
/// the master state all its records again.
#[derive(Clone, Copy, Debug)]
pub struct Laying {
    /// The master had records of its own, so the font's do not count.
    own_records: bool,
    own_prevented: bool,
}

impl Laying {
    pub fn begin(info: &FontInfo, properties: &mut Properties, params: &Params) -> Self {
        let out = Self { own_records: states_records(properties, params), own_prevented: params.0.iter().any(|p| is_on(p, PREVENT_NAME)) };
        if !out.own_records {
            let all = merged_names(&info.properties, properties, false);
            for p in &mut properties.0 {
                if let Some(q) = all.get(&p.key) {
                    *p = q.clone();
                }
            }
        }
        out
    }

    /// The font's property `key` with the languages that count for the master.
    pub fn from_font(self, info: &FontInfo, key: &str) -> Option<Property> {
        let p = info.properties.get(key)?;
        if !self.own_records {
            return Some(p.clone());
        }
        merged_names(&Properties(vec![p.clone()]), &Properties::default(), true).0.pop()
    }

    pub fn end(self, info: &FontInfo, properties: &mut Properties, params: &mut Params) {
        if !self.own_records {
            state_records(info, properties, params);
        } else if !states_records(properties, params) {
            params.0.push(Param::new(NAME_RECORDS, Value::Array(Array::default())));
        }
        if !self.own_prevented {
            state_prevented(info, params);
        }
    }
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

    /// The same where the level also has name records in the other languages of its names ([`states_records`]).
    #[must_use]
    pub fn with_records(mut self, records: bool) -> Self {
        self.records |= records;
        self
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
pub fn taken_over(font: &Font, m: &Master) -> Vec<String> {
    if are_stated_whole(font) {
        return Vec::new();
    }
    let has = |params: &Params, name: &str| params.0.iter().any(|p| !p.disabled && crate::param_names::catalogue_name(&p.name) == name);
    let label = font.master_label(m);
    let mut out = Vec::new();
    if has(&m.params, CODE_PAGES) && !has(&m.params, CODE_PAGE_REST) && has(&font.info.params, CODE_PAGE_REST) {
        out.push(format!("the code pages of master `{label}` take the place of the font's, so the font's `{CODE_PAGE_REST}` is not used"));
    }
    if states_records(&m.properties, &m.params) && states_records(&font.info.properties, &font.info.params) {
        out.push(format!("the name records of master `{label}` take the place of the font's, which are not used"));
    }
    out
}

/// Before a font of another format becomes a UFO or a designspace, where a master's list stands by itself: each master
/// states the rows that added up for it, and no flag that is off where the font's is on. Whether anything changed.
pub fn into_ufo(font: &mut Font) -> bool {
    let info = Arc::clone(&font.info);
    let mut changed = false;
    for i in 0..font.masters.len() {
        // A copy of the masters is made only for one that changes.
        let Some(m) = font.masters.get(i) else { continue };
        let (mut properties, mut params) = (m.properties.clone(), m.params.clone());
        let mut differs = state_records(&info, &mut properties, &mut params);
        differs |= state_prevented(&info, &mut params);
        for name in SELECTION_FLAGS {
            if info.params.get(name).and_then(param_flag) == Some(true) {
                let before = params.0.len();
                params.0.retain(|p| !is_on(p, name) || param_flag(&p.value) == Some(true));
                differs |= params.0.len() != before;
            }
        }
        if differs && let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i) {
            (m.properties, m.params) = (properties, params);
            changed = true;
        }
    }
    changed
}

/// Before a UFO or a designspace becomes a `.glyphs` file, where the rows and flags of the font and a master add up and a name
/// of a master stands for all languages: a list that some master states otherwise goes from the font to the masters that state
/// none, and each master states a name that differs from the font's in some language. Whether anything changed.
pub fn into_glyphs(font: &mut Font) -> bool {
    let mut changed = false;
    // What each master has, before anything moves.
    let names: Vec<Properties> =
        font.masters.iter().map(|m| merged_names(&font.info.properties, &m.properties, states_records(&m.properties, &m.params))).collect();
    let mut hand_down = |font: &mut Font, name: &str, states: &dyn Fn(&Master) -> bool| {
        let rows: Vec<Param> = font.info.params.0.iter().filter(|p| is_on(p, name)).cloned().collect();
        if rows.is_empty() || !font.masters.iter().any(states) {
            return;
        }
        Arc::make_mut(&mut font.info).params.0.retain(|p| !is_on(p, name));
        for m in Arc::make_mut(&mut font.masters) {
            if !states(m) {
                m.params.0.extend(rows.iter().cloned());
            }
        }
        changed = true;
    };
    let has = |m: &Master, name: &str| m.params.0.iter().any(|p| is_on(p, name));
    hand_down(font, NAME_ENTRY, &|m| states_records(&m.properties, &m.params));
    hand_down(font, PREVENT_NAME, &|m| has(m, PREVENT_NAME));
    hand_down(font, SELECTION_REST, &|m| has(m, SELECTION_REST));
    for name in SELECTION_FLAGS {
        // A master that turns the flag on as well needs nothing.
        if font.masters.iter().any(|m| m.params.0.iter().any(|p| is_on(p, name) && param_flag(&p.value) != Some(true))) {
            hand_down(font, name, &|m| has(m, name));
        }
    }
    // A name that some master has in no language goes from the font to the masters that have it.
    let absent = |key: &str| names.iter().any(|own| own.get(key).is_none());
    let gone: BTreeSet<String> = font.info.properties.0.iter().filter(|p| absent(&p.key)).map(|p| p.key.clone()).collect();
    let info = Arc::clone(&font.info);
    for (i, names) in names.iter().enumerate() {
        let own = font.masters.get(i).map(|m| m.properties.clone()).unwrap_or_default();
        let states = |p: &&Property| own.get(&p.key).is_some() || gone.contains(&p.key) || info.properties.get(&p.key) != Some(*p);
        let stated = Properties(names.0.iter().filter(states).cloned().collect());
        if stated != own
            && let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i)
        {
            m.properties = stated;
            changed = true;
        }
    }
    if !gone.is_empty() {
        Arc::make_mut(&mut font.info).properties.0.retain(|p| !gone.contains(&p.key));
        changed = true;
    }
    // A list of none says so only to a UFO.
    let none = |p: &Param| p.name == NAME_RECORDS && p.value.as_array().is_some_and(|a| a.items.is_empty());
    if font.masters.iter().any(|m| m.params.0.iter().any(none)) {
        Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| m.params.0.retain(|p| !none(p)));
        changed = true;
    }
    changed
}
