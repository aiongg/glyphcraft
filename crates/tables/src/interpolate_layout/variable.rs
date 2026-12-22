//! The variable `GPOS` and `GDEF` of merged masters: a port of the `VariationMerger` of
//! fontTools' `varLib.merger` (MIT License, Copyright (c) 2017 Google Inc. and the fontTools
//! authors).
//!
//! Value records and anchors are aligned as for an instance (see the parent module). Each number
//! keeps the default master's value; one that differs between masters gets its deltas in the item
//! variation store of `GDEF`, named by a `VariationIndex`. Ligature carets vary the same way. The
//! glyph classes, attachment points, mark attachment classes, mark glyph sets and each ligature's
//! number of carets must be the same in every master.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use glyphcraft_geom::variation::VariationModel;
use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gdef::{CaretValue, Gdef, LigCaretList, LigGlyph};
use write_fonts::tables::gpos::Gpos;
use write_fonts::tables::layout::{ClassDef, DeviceOrVariationIndex};
use write_fonts::tables::variations::common_builder::RemapVarStore;
use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;

use super::{Ctx, Variable, bad, class_map, coverage, merge_gpos, write_coverage};
use crate::limits::MAX_INTERPOLATED_LAYOUT_ITEMS;
use crate::sfnt::{SfntFont, Tag, tag_str};
use crate::{Result, TablesError};

const GPOS: Tag = *b"GPOS";
const GDEF: Tag = *b"GDEF";

/// One master of a variable merge.
pub(crate) struct Layout<'a> {
    pub font: &'a SfntFont,
    /// Normalized, one value per axis; all zeros for the default master.
    pub location: &'a [f64],
}

/// The tables a variable merge writes; `None` keeps the default master's.
#[derive(Debug, Default)]
pub(crate) struct Merged {
    pub gpos: Option<Vec<u8>>,
    pub gdef: Option<Vec<u8>>,
}

/// Which tables to merge: those that differ between the masters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Which {
    pub gpos: bool,
    pub gdef: bool,
    /// The font is built without `GDEF`, so nothing may vary.
    pub gdef_excluded: bool,
}

/// Merges the tables `which` names over `masters`, the default first. A master without a table
/// takes no part in it. An error comes with the table it is about.
pub(crate) fn merge(masters: &[Layout<'_>], axis_count: u16, which: Which) -> std::result::Result<Merged, (Tag, TablesError)> {
    let at = Cell::new(if which.gpos { GPOS } else { GDEF });
    merge_tables(masters, axis_count, which, &at).map_err(|e| (at.get(), e))
}

/// [`merge`], with `at` set to the table being merged.
fn merge_tables(masters: &[Layout<'_>], axis_count: u16, which: Which, at: &Cell<Tag>) -> Result<Merged> {
    let first = at.get();
    let store = Rc::new(RefCell::new(VariationStoreBuilder::new(axis_count)));
    let default = masters.first().ok_or_else(|| bad("there is no default master"))?.font;
    let names = crate::ttx::glyph_order(default)?;

    let mut gpos = None;
    if which.gpos {
        let (ctx, tables) = read_all(masters, GPOS, &names, axis_count, &store, |data| {
            crate::layout_budget::check_gpos(data)?;
            let read = read_fonts::tables::gpos::Gpos::read(FontData::new(data)).map_err(|e| bad(format!("the GPOS table cannot be read: {e}")))?;
            let mut table: Gpos = read.to_owned_table();
            crate::layout_budget::restore_empty_pair_records(&mut table)?;
            Ok::<Gpos, TablesError>(table)
        })?;
        gpos = Some(merge_gpos(&ctx, 0, &tables)?);
    }

    let read_gdef = |data: &[u8]| -> Result<Gdef> {
        crate::layout_budget::check_gdef(data)?;
        let read = read_fonts::tables::gdef::Gdef::read(FontData::new(data)).map_err(|e| bad(format!("the GDEF table cannot be read: {e}")))?;
        Ok(read.to_owned_table())
    };
    let mut gdef = None;
    if which.gdef {
        at.set(GDEF);
        let (ctx, tables) = read_all(masters, GDEF, &names, axis_count, &store, read_gdef)?;
        gdef = Some(merge_gdef(&ctx, &tables)?);
        at.set(first);
    }

    let builder = std::mem::replace(&mut *store.borrow_mut(), VariationStoreBuilder::new(axis_count));
    let varies = !builder.is_empty();
    if varies {
        if which.gdef_excluded {
            return Err(bad("the values that vary are stored in 'GDEF', which is left out; leave out 'GPOS' too"));
        }
        let mut table = match (gdef.take(), default.get(GDEF)) {
            (Some(t), _) => t,
            (None, Some(data)) => read_gdef(data)?,
            (None, None) => Gdef::default(),
        };
        if table.item_var_store.is_some() {
            return Err(bad("the default master's GDEF has variation data already"));
        }
        let (item_store, remap) = builder.build();
        table.item_var_store = Some(item_store).into();
        table.remap_variation_indices(&remap);
        if let Some(t) = gpos.as_mut() {
            t.remap_variation_indices(&remap);
        }
        gdef = Some(table);
    }

    let dump = |tag: Tag, result: std::result::Result<Vec<u8>, write_fonts::error::Error>| {
        result.map_err(|e| bad(format!("the variable '{}' table cannot be written: {e}", tag_str(tag))))
    };
    Ok(Merged {
        gpos: gpos.map(|t| dump(GPOS, write_fonts::dump_table(&t))).transpose()?,
        gdef: gdef.map(|t| dump(GDEF, write_fonts::dump_table(&t))).transpose()?,
    })
}

/// The table `tag` of every master that has one, and what merging them needs.
fn read_all<T>(
    masters: &[Layout<'_>],
    tag: Tag,
    names: &[String],
    axis_count: u16,
    store: &Rc<RefCell<VariationStoreBuilder>>,
    read: impl Fn(&[u8]) -> Result<T>,
) -> Result<(Ctx, Vec<T>)> {
    let having: Vec<(&Layout<'_>, &[u8])> = masters.iter().filter_map(|m| Some((m, m.font.get(tag)?))).collect();
    if tag == GPOS {
        // Every master's table is held in owned form at once, so their sizes are charged together.
        crate::layout_budget::check_gpos_together(having.iter().map(|(_, data)| *data), MAX_INTERPOLATED_LAYOUT_ITEMS)?;
    }
    let index: HashMap<&str, u16> = names.iter().enumerate().filter_map(|(i, n)| Some((n.as_str(), u16::try_from(i).ok()?))).collect();
    let mut tables = Vec::with_capacity(having.len());
    let mut remap = Vec::with_capacity(having.len());
    let mut locations = Vec::with_capacity(having.len());
    for (master, data) in having {
        tables.push(read(data)?);
        let own = crate::ttx::glyph_order(master.font)?;
        remap.push(if own == names { None } else { Some(own.iter().map(|n| index.get(n.as_str()).copied()).collect::<Vec<_>>()) });
        locations.push(master.location.to_vec());
    }
    let model = VariationModel::new(&locations, false).map_err(|e| bad(e.to_string()))?;
    let variable = Variable { model, axis_count, store: Rc::clone(store) };
    let ctx = Ctx { scalars: vec![0.0; tables.len()], remap, names: names.to_vec(), base: 0, variable: Some(variable) };
    Ok((ctx, tables))
}

// ---------- GDEF ----------

type Classes = BTreeMap<u16, u16>;

/// What must be the same in every master's `GDEF`, by the default master's glyph ids.
#[derive(Debug, PartialEq)]
struct Fixed {
    glyph_classes: Classes,
    mark_classes: Classes,
    mark_sets: Vec<BTreeSet<u16>>,
    attach_points: BTreeMap<u16, Vec<u16>>,
}

fn classes(ctx: &Ctx, m: usize, c: Option<&ClassDef>) -> Result<Classes> {
    let Some(c) = c else { return Ok(Classes::new()) };
    Ok(class_map(ctx, m, c)?.into_iter().filter(|(_, class)| *class != 0).collect())
}

fn fixed(ctx: &Ctx, m: usize, t: &Gdef) -> Result<Fixed> {
    let mut mark_sets = Vec::new();
    if let Some(sets) = t.mark_glyph_sets_def.as_ref() {
        for set in &sets.coverages {
            mark_sets.push(coverage(ctx, m, set)?.into_iter().collect());
        }
    }
    let mut attach_points = BTreeMap::new();
    if let Some(list) = t.attach_list.as_ref() {
        for (glyph, points) in coverage(ctx, m, &list.coverage)?.into_iter().zip(&list.attach_points) {
            attach_points.insert(glyph, points.point_indices.clone());
        }
    }
    Ok(Fixed {
        glyph_classes: classes(ctx, m, t.glyph_class_def.as_ref())?,
        mark_classes: classes(ctx, m, t.mark_attach_class_def.as_ref())?,
        mark_sets,
        attach_points,
    })
}

/// The carets of each ligature of master `m`.
fn carets<'t>(ctx: &Ctx, m: usize, t: &'t Gdef) -> Result<BTreeMap<u16, Vec<&'t CaretValue>>> {
    let mut out = BTreeMap::new();
    if let Some(list) = t.lig_caret_list.as_ref() {
        for (glyph, lig) in coverage(ctx, m, &list.coverage)?.into_iter().zip(&list.lig_glyphs) {
            out.insert(glyph, lig.caret_values.iter().map(|c| &**c).collect());
        }
    }
    Ok(out)
}

/// The default master's `GDEF` (`tables[0]`) with its ligature carets varying.
fn merge_gdef(ctx: &Ctx, tables: &[Gdef]) -> Result<Gdef> {
    let (own, others) = tables.split_first().ok_or_else(|| bad("there is no default master"))?;
    let same = fixed(ctx, 0, own)?;
    let mut lists = vec![carets(ctx, 0, own)?];
    for (m, t) in others.iter().enumerate() {
        let m = m.saturating_add(1);
        if fixed(ctx, m, t)? != same {
            return Err(bad(format!("master {m} has other glyph classes, attachment points or mark sets")));
        }
        lists.push(carets(ctx, m, t)?);
    }
    let mut out = own.clone();
    let Some((first, rest)) = lists.split_first() else { return Ok(out) };
    if rest.iter().any(|l| !l.keys().eq(first.keys())) {
        return Err(bad("the masters give carets to different ligatures"));
    }
    if first.is_empty() {
        return Ok(out);
    }
    let mut ligatures = Vec::with_capacity(first.len());
    for (glyph, own_carets) in first {
        let differ = || bad(format!("the masters' carets of `{}` differ in number or kind", ctx.name(*glyph)));
        if rest.iter().any(|l| l.get(glyph).is_none_or(|c| c.len() != own_carets.len())) {
            return Err(differ());
        }
        let mut merged = Vec::with_capacity(own_carets.len());
        for (i, caret) in own_carets.iter().enumerate() {
            let of_each = lists.iter().map(|l| l.get(glyph).and_then(|c| c.get(i)).copied());
            merged.push(match caret {
                CaretValue::Format1(_) => {
                    let values: Vec<i32> = of_each
                        .map(|c| match c {
                            Some(CaretValue::Format1(t)) => Ok(i32::from(t.coordinate)),
                            _ => Err(differ()),
                        })
                        .collect::<Result<_>>()?;
                    let n = ctx.number(values)?;
                    match n.var {
                        Some(var) => CaretValue::format_3(n.value, DeviceOrVariationIndex::pending_variation_index(var)),
                        None => CaretValue::format_1(n.value),
                    }
                }
                // A contour point follows the outline by itself.
                CaretValue::Format2(_) => {
                    if of_each.into_iter().any(|c| c != Some(*caret)) {
                        return Err(differ());
                    }
                    (*caret).clone()
                }
                CaretValue::Format3(_) => return Err(bad("carets with device tables cannot be merged")),
            });
        }
        ligatures.push(LigGlyph::new(merged));
    }
    let glyphs: Vec<u16> = first.keys().copied().collect();
    out.lig_caret_list = Some(LigCaretList::new(write_coverage(&glyphs), ligatures)).into();
    Ok(out)
}
