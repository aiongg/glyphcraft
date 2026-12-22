//! The `GDEF` glyph classes of a project compile (row `compile.makeotfMetrics`).
//!
//! Ported from AFDKO 5.0.1 (Apache-2.0, see `NOTICE`): `c/addfeatures/hotconv/FeatCtx.cpp`
//! (`createDefaultGDEFClasses`, `addMark`, `addBaseClass`, the ligature branch of
//! `addSubstitute`) and `GDEF.cpp` (`GlyphClassTable::set`). That compiler makes the glyph
//! classes itself, unless the feature code gives a `GlyphClassDef`, and only when the code has a
//! mark class or a lookup flag other than right-to-left:
//!
//! - mark (3): the glyphs of mark classes, and the base marks of mark-to-mark attachment;
//! - base (1): the bases of mark-to-base attachment;
//! - ligature (2): the ligatures of mark-to-ligature attachment and the results of ligature
//!   substitutions;
//! - component (4): every glyph of a ligature substitution's input.
//!
//! A glyph in several lists keeps the first class in that order. The classes are read back from
//! the compiled `GSUB` and `GPOS`, so a mark class no lookup uses is not seen.

use std::collections::{BTreeMap, BTreeSet};

use read_fonts::tables::gdef::Gdef as ReadGdef;
use read_fonts::tables::gpos::{Gpos, PositionSubtables};
use read_fonts::tables::gsub::{Gsub, SubstitutionSubtables};
use read_fonts::tables::layout::CoverageTable;
use read_fonts::{FontData, FontRead, ReadError};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gdef::Gdef;
use write_fonts::tables::layout::ClassDef;
use write_fonts::types::GlyphId16;

const BASE: u16 = 1;
const LIGATURE: u16 = 2;
const MARK: u16 = 3;
const COMPONENT: u16 = 4;

/// The lookup flag bits of right-to-left; any other bit makes the reference build the classes.
const RIGHT_TO_LEFT: u16 = 0x0001;

#[derive(Default)]
struct Lists {
    mark: BTreeSet<u16>,
    base: BTreeSet<u16>,
    ligature: BTreeSet<u16>,
    component: BTreeSet<u16>,
    /// A lookup flag other than right-to-left, or a mark attachment lookup.
    wanted: bool,
}

fn read_error(what: &'static str) -> impl Fn(ReadError) -> String {
    move |e| format!("the {what} could not be read: {e}")
}

fn add(set: &mut BTreeSet<u16>, coverage: Result<CoverageTable, ReadError>, what: &'static str) -> Result<(), String> {
    for glyph in coverage.map_err(read_error(what))?.iter() {
        set.insert(glyph.to_u16());
    }
    Ok(())
}

fn lists(gsub: Option<&[u8]>, gpos: Option<&[u8]>) -> Result<Lists, String> {
    let mut l = Lists::default();
    if let Some(bytes) = gsub {
        let table = Gsub::read(FontData::new(bytes)).map_err(read_error("GSUB table"))?;
        let list = table.lookup_list().map_err(read_error("GSUB lookup list"))?;
        for lookup in list.lookups().iter() {
            let lookup = lookup.map_err(read_error("GSUB lookup"))?;
            l.wanted |= lookup.lookup_flag().to_bits() & !RIGHT_TO_LEFT != 0;
            let SubstitutionSubtables::Ligature(subtables) = lookup.subtables().map_err(read_error("GSUB lookup"))? else { continue };
            for st in subtables.iter() {
                let st = st.map_err(read_error("GSUB subtable"))?;
                let first: Vec<u16> = st.coverage().map_err(read_error("GSUB coverage"))?.iter().map(|g| g.to_u16()).collect();
                for (head, set) in first.into_iter().zip(st.ligature_sets().iter()) {
                    let set = set.map_err(read_error("GSUB ligature set"))?;
                    for lig in set.ligatures().iter() {
                        let lig = lig.map_err(read_error("GSUB ligature"))?;
                        l.ligature.insert(lig.ligature_glyph().to_u16());
                        l.component.insert(head);
                        l.component.extend(lig.component_glyph_ids().iter().map(|c| c.get().to_u16()));
                    }
                }
            }
        }
    }
    if let Some(bytes) = gpos {
        let table = Gpos::read(FontData::new(bytes)).map_err(read_error("GPOS table"))?;
        let list = table.lookup_list().map_err(read_error("GPOS lookup list"))?;
        for lookup in list.lookups().iter() {
            let lookup = lookup.map_err(read_error("GPOS lookup"))?;
            l.wanted |= lookup.lookup_flag().to_bits() & !RIGHT_TO_LEFT != 0;
            match lookup.subtables().map_err(read_error("GPOS lookup"))? {
                PositionSubtables::MarkToBase(subtables) => {
                    l.wanted = true;
                    for st in subtables.iter() {
                        let st = st.map_err(read_error("GPOS subtable"))?;
                        add(&mut l.mark, st.mark_coverage(), "GPOS coverage")?;
                        add(&mut l.base, st.base_coverage(), "GPOS coverage")?;
                    }
                }
                PositionSubtables::MarkToLig(subtables) => {
                    l.wanted = true;
                    for st in subtables.iter() {
                        let st = st.map_err(read_error("GPOS subtable"))?;
                        add(&mut l.mark, st.mark_coverage(), "GPOS coverage")?;
                        add(&mut l.ligature, st.ligature_coverage(), "GPOS coverage")?;
                    }
                }
                PositionSubtables::MarkToMark(subtables) => {
                    l.wanted = true;
                    for st in subtables.iter() {
                        let st = st.map_err(read_error("GPOS subtable"))?;
                        add(&mut l.mark, st.mark1_coverage(), "GPOS coverage")?;
                        add(&mut l.mark, st.mark2_coverage(), "GPOS coverage")?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(l)
}

/// The glyph classes the reference builds for these compiled tables, by glyph id; `None` when
/// it builds none (the code has no mark class and no lookup flag but right-to-left, or the
/// lists are empty).
pub(crate) fn classes(gsub: Option<&[u8]>, gpos: Option<&[u8]>) -> Result<Option<BTreeMap<u16, u16>>, String> {
    let l = lists(gsub, gpos)?;
    if !l.wanted {
        return Ok(None);
    }
    let mut classes = BTreeMap::new();
    for (class, glyphs) in [(MARK, &l.mark), (BASE, &l.base), (LIGATURE, &l.ligature), (COMPONENT, &l.component)] {
        for glyph in glyphs {
            classes.entry(*glyph).or_insert(class);
        }
    }
    Ok(Some(classes).filter(|c| !c.is_empty()))
}

/// The `GDEF` table with the reference's glyph classes in place of the compiler's, every other
/// part kept; `None` when the reference builds no classes.
pub(crate) fn replace(gdef: Option<&[u8]>, gsub: Option<&[u8]>, gpos: Option<&[u8]>) -> Result<Option<Vec<u8>>, String> {
    let Some(classes) = classes(gsub, gpos)? else { return Ok(None) };
    let mut table: Gdef = match gdef {
        Some(bytes) => ReadGdef::read(FontData::new(bytes)).map_err(read_error("GDEF table"))?.to_owned_table(),
        None => Gdef::default(),
    };
    let class_def: ClassDef = classes.iter().map(|(glyph, class)| (GlyphId16::new(*glyph), *class)).collect();
    table.glyph_class_def.set(class_def);
    write_fonts::dump_table(&table).map(Some).map_err(|e| format!("the GDEF table could not be written: {e}"))
}
