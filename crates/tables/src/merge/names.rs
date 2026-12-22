//! Names a later font's tables refer to, copied into the result's `name` table, which is the
//! first font's. fontTools' merge leaves the references as they are, so they name whatever the first
//! font has under those IDs; copying is GlyphCraft's own rule (a guess in the `merge` row).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::layout::{Feature, FeatureParams};
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::types::NameId;

use crate::sfnt::SfntFont;
use crate::{Result, TablesError};

const NAME: crate::sfnt::Tag = *b"name";
/// Highest name ID a copied name may take.
const MAX_NAME_ID: u16 = 32_767;
/// Most records a `name` table can hold: its 16-bit storage offset follows a six-byte header and
/// twelve bytes per record.
const MAX_NAME_RECORDS: usize = (u16::MAX as usize - 6) / 12;
/// The first name ID a feature's label may have (`size` requires it, the others expect it).
const FIRST_LABEL_ID: u16 = 256;

/// A name record without its name ID: what two IDs must share to hold the same names.
type NameKey = (u16, u16, u16, String);

fn name_key(r: &NameRecord) -> NameKey {
    (r.platform_id, r.encoding_id, r.language_id, r.string.as_str().to_string())
}

fn read(font: &SfntFont, i: usize) -> Result<Option<Name>> {
    let Some(bytes) = font.get(NAME) else { return Ok(None) };
    let name = read_fonts::tables::name::Name::read(FontData::new(bytes))
        .map_err(|e| TablesError::invalid(format!("the 'name' table of font {} cannot be read: {e}", i + 1)))?;
    Ok(Some(name.to_owned_table()))
}

/// The positions of a name table's records, by name ID.
fn records_by_id(name: &Name) -> HashMap<u16, Vec<usize>> {
    let mut out: HashMap<u16, Vec<usize>> = HashMap::new();
    for (at, r) in name.name_record.iter().enumerate() {
        out.entry(r.name_id.to_u16()).or_default().push(at);
    }
    out
}

/// The result's name IDs by the sorted records each holds (the lowest ID for a set several
/// hold), and its highest name ID. Built once and kept up to date as names are copied.
struct NameIndex {
    by_records: HashMap<Vec<NameKey>, u16>,
    last: u16,
}

impl NameIndex {
    fn new(name: &Name) -> Self {
        let mut by_id: BTreeMap<u16, Vec<NameKey>> = BTreeMap::new();
        for r in &name.name_record {
            by_id.entry(r.name_id.to_u16()).or_default().push(name_key(r));
        }
        let last = by_id.keys().next_back().copied().unwrap_or(0);
        let mut by_records = HashMap::with_capacity(by_id.len());
        for (id, mut records) in by_id {
            records.sort();
            by_records.entry(records).or_insert(id);
        }
        NameIndex { by_records, last }
    }
}

/// Copies names of the later fonts into the result's `name` table. Reads the tables when the
/// first name is asked for.
pub(super) struct NameCopier<'a> {
    fonts: &'a [SfntFont],
    result: Option<(Name, NameIndex)>,
    sources: HashMap<usize, (Name, HashMap<u16, Vec<usize>>)>,
    /// The IDs given to each (font, first ID, count, lowest ID) asked for.
    given: HashMap<(usize, u16, u16, u16), Option<NameId>>,
}

impl<'a> NameCopier<'a> {
    pub fn new(fonts: &'a [SfntFont]) -> Self {
        NameCopier { fonts, result: None, sources: HashMap::new(), given: HashMap::new() }
    }

    /// The name ID in the result, whose tables so far are `out`, that holds the records font
    /// `font` has under `id`: an ID with exactly those records, else a new one above 255 they
    /// are copied to. `None` when the result has no `name` table or the font no such record.
    pub fn copy(&mut self, out: &SfntFont, font: usize, id: NameId) -> Result<Option<NameId>> {
        self.copy_run(out, font, id, 1, 0)
    }

    /// [`Self::copy`] for the `count` consecutive IDs from `first`, which stay consecutive, at
    /// IDs from `lowest` on. Answers the first.
    fn copy_run(&mut self, out: &SfntFont, font: usize, first: NameId, count: u16, lowest: u16) -> Result<Option<NameId>> {
        let request = (font, first.to_u16(), count, lowest);
        if let Some(given) = self.given.get(&request) {
            return Ok(*given);
        }
        let new = self.find_or_add(out, font, first.to_u16(), count, lowest)?;
        self.given.insert(request, new);
        Ok(new)
    }

    fn find_or_add(&mut self, out: &SfntFont, font: usize, first: u16, count: u16, lowest: u16) -> Result<Option<NameId>> {
        if self.result.is_none() {
            let Some(name) = read(out, 0)? else { return Ok(None) };
            let index = NameIndex::new(&name);
            self.result = Some((name, index));
        }
        if let Entry::Vacant(slot) = self.sources.entry(font) {
            let Some(source) = self.fonts.get(font) else { return Ok(None) };
            let Some(name) = read(source, font)? else { return Ok(None) };
            let ids = records_by_id(&name);
            slot.insert((name, ids));
        }
        let (Some((result, index)), Some((from, ids))) = (self.result.as_mut(), self.sources.get(&font)) else { return Ok(None) };
        let mut run: Vec<Vec<&NameRecord>> = (0..count)
            .map_while(|i| first.checked_add(i))
            .map(|id| ids.get(&id).into_iter().flatten().filter_map(|at| from.name_record.get(*at)).collect())
            .collect();
        while run.last().is_some_and(Vec::is_empty) {
            run.pop();
        }
        let keys: Vec<Vec<NameKey>> = run
            .iter()
            .map(|records| {
                let mut keys: Vec<NameKey> = records.iter().map(|r| name_key(r)).collect();
                keys.sort();
                keys
            })
            .collect();
        let Some(head) = keys.first() else { return Ok(None) };
        if let Some(start) = index.by_records.get(head).copied().filter(|id| *id >= lowest)
            && (0u16..).zip(&keys).all(|(i, k)| index.by_records.get(k).copied() == start.checked_add(i))
        {
            return Ok(Some(NameId::new(start)));
        }
        let start = u32::from(index.last.max(255)) + 1;
        let mut next = start;
        for (records, key) in run.into_iter().zip(keys) {
            let id = u16::try_from(next)
                .ok()
                .filter(|n| *n <= MAX_NAME_ID)
                .ok_or(TablesError::TooLarge { what: "the name ID of a copied name", limit: usize::from(MAX_NAME_ID) })?;
            for r in records {
                let mut copy = r.clone();
                copy.name_id = NameId::new(id);
                result.name_record.push(copy);
            }
            if !key.is_empty() {
                index.by_records.insert(key, id);
            }
            index.last = id;
            next += 1;
        }
        Ok(u16::try_from(start).ok().map(NameId::new))
    }

    /// Points the names of `feature`'s parameters (`ssXX`, `cvXX`, `size`), a feature of font
    /// `font`, at copies in the result. A name the font does not have is taken out.
    pub fn move_labels(&mut self, out: &SfntFont, font: usize, feature: &mut Feature) -> Result<()> {
        let mut unlabelled = false;
        match feature.feature_params.as_deref_mut() {
            None => {}
            Some(FeatureParams::StylisticSet(p)) => match self.copy_run(out, font, p.ui_name_id, 1, FIRST_LABEL_ID)? {
                Some(id) => p.ui_name_id = id,
                None => unlabelled = true,
            },
            Some(FeatureParams::Size(p)) => {
                // Without an identifier the fields after it mean nothing.
                if p.identifier != 0 {
                    p.name_entry = self.copy_run(out, font, NameId::new(p.name_entry), 1, FIRST_LABEL_ID)?.map_or(0, |id| id.to_u16());
                }
            }
            Some(FeatureParams::CharacterVariant(p)) => {
                let none = NameId::new(0);
                for id in [&mut p.feat_ui_label_name_id, &mut p.feat_ui_tooltip_text_name_id, &mut p.sample_text_name_id] {
                    if *id != none {
                        *id = self.copy_run(out, font, *id, 1, FIRST_LABEL_ID)?.unwrap_or(none);
                    }
                }
                if p.num_named_parameters != 0 && p.first_param_ui_label_name_id != none {
                    match self.copy_run(out, font, p.first_param_ui_label_name_id, p.num_named_parameters, FIRST_LABEL_ID)? {
                        Some(first) => p.first_param_ui_label_name_id = first,
                        None => (p.first_param_ui_label_name_id, p.num_named_parameters) = (none, 0),
                    }
                }
            }
        }
        if unlabelled {
            feature.feature_params = Default::default();
        }
        Ok(())
    }

    /// Writes the result's `name` table, when it was read, into `out`.
    pub fn write(self, out: &mut SfntFont) -> Result<()> {
        let Some((mut name, _)) = self.result else { return Ok(()) };
        let lang_tags = name.lang_tag_record.as_ref().map_or(0, Vec::len);
        let header = name.name_record.len().saturating_mul(12).saturating_add(lang_tags.saturating_mul(4)).saturating_add(6);
        if header > usize::from(u16::MAX) {
            return Err(TablesError::TooLarge { what: "the records of the merged 'name' table", limit: MAX_NAME_RECORDS });
        }
        name.name_record.sort();
        let bytes = write_fonts::dump_table(&name).map_err(|e| TablesError::invalid(format!("the merged 'name' table cannot be written: {e}")))?;
        out.insert(NAME, bytes);
        Ok(())
    }
}
