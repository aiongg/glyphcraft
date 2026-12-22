//! The sub-fonts a `fontinfo` file gives a font made CID-keyed (`compile.cidKeyedFonts`): one per
//! `FDDict` block, holding the glyphs of the `GlyphSet` block of the same name, and sub-font 0
//! with zones outside every glyph for the glyphs no set names.
//!
//! Ported from AFDKO's `python/afdko/convertfonttocid.py` (Apache-2.0, see `NOTICE`):
//! `parseFontInfoFile` (through the autohinter's reader, `glyphcraft_autohint::fontinfo`),
//! `makeSortedGlyphLists`, `fixFontDict` and the sub-font names of `makeGAFile`. `.notdef` is
//! always in sub-font 0, whatever the sets say. A sub-font without glyphs is not written.

use glyphcraft_autohint::fontinfo::{self, DEFAULT_DICT_NAME};
use glyphcraft_autohint::{BlueValue, FdDict};
use glyphcraft_cff::cid::FontDict;
use glyphcraft_cff::{Number, PrivateDict, Widths};
use glyphcraft_geom::Shape as _;

use super::cid_error;
use crate::outline::Prepared;
use crate::{CompileError, ot_round};

/// The sub-fonts, and the index of each glyph's by glyph id.
pub(super) struct Split {
    pub dicts: Vec<FontDict>,
    pub fds: Vec<usize>,
}

/// The lowest and highest y the outlines reach; zeros when nothing is drawn.
fn extremes(outlines: &[Prepared]) -> (f64, f64) {
    outlines
        .iter()
        .filter_map(|o| match o {
            Prepared::Simple(path) if !path.elements().is_empty() => Some(path.bounding_box()),
            _ => None,
        })
        .map(|b| (b.y0.floor(), b.y1.ceil()))
        .reduce(|(low, high), (l, h)| (low.min(l), high.max(h)))
        .unwrap_or((0.0, 0.0))
}

fn zones(pairs: &[BlueValue]) -> Vec<Number> {
    pairs.iter().flat_map(|p| [p.bottom, p.top]).map(whole).collect()
}

#[allow(clippy::cast_possible_truncation)] // `as` saturates, and the CFF writer refuses what does not fit
fn whole(v: f64) -> Number {
    Number::Int(ot_round(v) as i64)
}

/// The main stem width and the stem snaps of a `DominantH` or `DominantV` list. One width needs
/// no snaps.
fn stems(widths: &[f64]) -> (Option<Number>, Vec<Number>) {
    let mut sorted = widths.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.dedup();
    let snaps = if sorted.len() > 1 { sorted.into_iter().map(whole).collect() } else { Vec::new() };
    (widths.first().map(|w| whole(*w)), snaps)
}

/// The sub-fonts `text` gives a font called `font_name` with the Private DICT `base`, whose
/// glyphs have the written `names` and `outlines` in glyph order. `None` when the text holds no
/// `FDDict` block: the font keeps one sub-font.
pub(super) fn split(text: &str, font_name: &str, base: &PrivateDict, outlines: &[Prepared], names: &[String]) -> Result<Option<Split>, CompileError> {
    if !text.contains("FDDict") {
        // Other keywords of a project's fontinfo file are not the sub-fonts' to check.
        return Ok(None);
    }
    let blue_fuzz = match base.blue_fuzz {
        Number::Int(v) => v as f64,
        Number::Real(v) => v,
    };
    let own = FdDict { blue_fuzz, ..FdDict::default() };
    let (low, high) = extremes(outlines);
    let parsed = fontinfo::parse(text, &own, names, high, low).map_err(|e| cid_error(format!("the fontinfo file: {e}")))?;
    if parsed.dicts.len() < 2 {
        return Ok(None);
    }
    let set_of = |(gid, name): (usize, &String)| if gid == 0 { 0 } else { parsed.glyph_dict.get(name).copied().unwrap_or(0) };
    let sets: Vec<usize> = names.iter().enumerate().map(set_of).collect();
    let mut dicts = Vec::new();
    // The sub-font index of each set, `None` for a set without glyphs.
    let mut index: Vec<Option<usize>> = Vec::with_capacity(parsed.dicts.len());
    for (set, dict) in parsed.dicts.iter().enumerate() {
        if !sets.contains(&set) {
            index.push(None);
            continue;
        }
        index.push(Some(dicts.len()));
        let mut private = PrivateDict { blue_values: zones(&dict.blue_pairs), other_blues: zones(&dict.other_blue_pairs), ..base.clone() };
        private.stem_snap_h = Vec::new();
        private.stem_snap_v = Vec::new();
        private.language_group = Number::Int(i64::from(dict.language_group));
        if set != 0 {
            (private.std_hw, private.stem_snap_h) = stems(&dict.dominant_h);
            (private.std_vw, private.stem_snap_v) = stems(&dict.dominant_v);
        }
        // The reference's alias file ends a name at its first space, which leaves `No` of its
        // name for the glyphs without zones.
        let label = if set == 0 { DEFAULT_DICT_NAME } else { dict.dict_name.as_str() };
        let label = label.split_whitespace().next().unwrap_or("Set");
        dicts.push(FontDict { name: format!("{font_name}_{label}"), private, widths: Widths::Optimise });
    }
    if dicts.len() > glyphcraft_model::cid::MAX_SUBFONTS {
        return Err(cid_error(format!(
            "the fontinfo file gives {} sub-fonts; a CID-keyed font holds at most {}",
            dicts.len(),
            glyphcraft_model::cid::MAX_SUBFONTS
        )));
    }
    let fds = sets.iter().map(|set| index.get(*set).copied().flatten().unwrap_or(0)).collect();
    Ok(Some(Split { dicts, fds }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    const SETS: &str = "IsBoldStyle false\n\
        begin FDDict CAPS\nBaselineYCoord 0\nBaselineOvershoot -12\nCapHeight 700\nCapOvershoot 10\n\
        DominantV [90 80]\nDominantH [60]\nLanguageGroup 1\nend FDDict CAPS\n\
        begin FDDict UNUSED\nBaselineYCoord 0\nBaselineOvershoot -12\nDominantV [1]\nDominantH [1]\nend FDDict UNUSED\n\
        begin GlyphSet CAPS\n^(A|.notdef)$\nend GlyphSet CAPS\n";

    fn ints(v: &[i64]) -> Vec<Number> {
        v.iter().map(|n| Number::Int(*n)).collect()
    }

    #[test]
    fn each_set_with_glyphs_becomes_a_sub_font_and_notdef_stays_in_the_first() {
        let names: Vec<String> = [".notdef", "A", "b"].map(String::from).to_vec();
        let outlines = vec![Prepared::Empty, Prepared::Simple(glyphcraft_geom::Rect::new(0.0, -20.5, 300.0, 700.0).to_path(0.1)), Prepared::Empty];
        let base =
            PrivateDict { blue_values: ints(&[-9, 0]), other_blues: ints(&[-200, -190]), std_hw: Some(Number::Int(50)), ..PrivateDict::default() };
        let split = split(SETS, "Some-Font", &base, &outlines, &names).unwrap().unwrap();
        assert_eq!(split.fds, [0, 1, 0]);
        let of = |i: usize| (&split.dicts[i], &split.dicts[i].private);
        let (first, p) = of(0);
        assert_eq!((split.dicts.len(), first.name.as_str()), (2, "Some-Font_No"));
        assert_eq!((&p.blue_values, &p.other_blues, p.std_hw), (&ints(&[-121, -121, 800, 800]), &Vec::new(), Some(Number::Int(50))));
        let (caps, p) = of(1);
        assert_eq!(caps.name, "Some-Font_CAPS");
        assert_eq!((&p.blue_values, p.language_group), (&ints(&[-12, 0, 700, 710]), Number::Int(1)));
        assert_eq!((p.std_hw, &p.stem_snap_h), (Some(Number::Int(60)), &Vec::new()));
        assert_eq!((p.std_vw, &p.stem_snap_v), (Some(Number::Int(90)), &ints(&[80, 90])));
    }

    #[test]
    fn a_file_without_sets_splits_nothing_and_a_broken_one_is_refused() {
        let names = vec![".notdef".to_string()];
        let split = |text: &str| split(text, "F", &PrivateDict::default(), &[Prepared::Empty], &names);
        assert!(split("IsBoldStyle true\nLanguage (Japanese)").unwrap().is_none());
        assert!(split("begin FDDict CAPS\nCapHeight").is_err());
    }
}
