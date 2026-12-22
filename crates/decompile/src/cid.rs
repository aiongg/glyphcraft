//! The character collection, CIDs and font dicts of a CID-keyed CFF font, kept as the model keeps
//! them for CID-keyed sources ([`glyphcraft_model::cid`]), so an export writes a CID-keyed table.
//!
//! | In the font | In the document |
//! |---|---|
//! | ROS | the character collection |
//! | the Name INDEX's name | the CID font name |
//! | the charset | each glyph's CID |
//! | a font dict: its FontName, and its Private dict's zones, stem snaps, BlueScale, BlueShift, BlueFuzz, ForceBold and LanguageGroup | a sub-font with those hinting values |
//! | FDSelect | the glyphs of each sub-font |
//!
//! A sub-font's StdHW or StdVW stands in for stem snaps the font dict does not have: the stored
//! values have no name for them. A sub-font's widths are chosen again on export.

use glyphcraft_model::Font;
use glyphcraft_model::cid::{CidFont, MAX_CID, MAX_SUBFONTS, MAX_SUPPLEMENT, Ros, SubFont, font_name_from, part_ok};
use glyphcraft_model::plist::{Array, Dict, Value};

use crate::cff_hints::number;
use crate::type1::{PrivateDict, PsFont, PsKind};

/// What a CID-keyed CFF font states about its CIDs and font dicts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PsCid {
    pub registry: String,
    pub ordering: String,
    pub supplement: f64,
    /// Each font dict's name and Private dict.
    pub dicts: Vec<(Option<String>, PrivateDict)>,
    /// The font dict of each glyph; one the font does not have means the first, as for drawing.
    pub select: Vec<usize>,
}

/// Stores the CID-keyed state of `ps` in `font`, whose glyphs are in the order of `ps`. A font
/// whose state the model cannot hold opens keyed by glyph name, with a warning.
pub(crate) fn import(ps: &PsFont, font: &mut Font, warnings: &mut Vec<String>) {
    if ps.kind != PsKind::CffCid {
        return;
    }
    match state(ps, font) {
        Ok(state) => state.store(font),
        Err(why) => warnings.push(format!(
            "the font is CID-keyed, but {why}: it opens keyed by glyph name, without its character collection, and with the zones and stems of its first font dict only"
        )),
    }
}

fn state(ps: &PsFont, font: &Font) -> Result<CidFont, String> {
    let cid = ps.cid.as_ref().ok_or("its character collection cannot be read")?;
    if !part_ok(&cid.registry) || !part_ok(&cid.ordering) {
        return Err(format!("its character collection `{}-{}` is not made of letters, digits and underscores", cid.registry, cid.ordering));
    }
    let supplement = (cid.supplement >= 0.0 && cid.supplement <= f64::from(MAX_SUPPLEMENT)).then_some(cid.supplement as u32);
    let supplement = supplement.ok_or_else(|| format!("its supplement {} is not a number from 0 to {MAX_SUPPLEMENT}", cid.supplement))?;
    if ps.glyphs.len() != font.glyphs.len() {
        return Err("its CFF table and the font disagree on the number of glyphs".into());
    }
    let mut subfonts: Vec<SubFont> = Vec::new();
    for (i, (name, private)) in cid.dicts.iter().take(MAX_SUBFONTS).enumerate() {
        let mut sub = SubFont::new(name.as_deref().and_then(font_name_from).unwrap_or_else(|| format!("FD{i}")));
        // Present even when empty: a sub-font without it takes the font's values on export.
        sub.dict.insert("PrivateDict", Value::Dict(private_values(private)));
        subfonts.push(sub);
    }
    let mut cids = Vec::with_capacity(ps.glyphs.len());
    for (gid, (g, glyph)) in ps.glyphs.iter().zip(font.glyphs.iter()).enumerate() {
        // Glyph 0 is CID 0; the reader names the others after their CIDs.
        let number = if gid == 0 { Some(0) } else { g.name.strip_prefix("cid").and_then(|n| n.parse::<u32>().ok()) };
        if let Some(c) = number.filter(|c| *c <= MAX_CID) {
            cids.push((glyph.name.clone(), c));
        }
        let fd = cid.select.get(gid).copied().filter(|fd| *fd < subfonts.len()).unwrap_or(0);
        if let Some(sub) = subfonts.get_mut(fd) {
            sub.glyphs.push(glyph.name.clone());
        }
    }
    let ros = Ros { registry: cid.registry.clone(), ordering: cid.ordering.clone(), supplement };
    Ok(CidFont { ros, font_name: font_name_from(&ps.font_name), cids, subfonts })
}

/// A Private dict's hinting values under the names a sub-font stores them by.
fn private_values(p: &PrivateDict) -> Dict {
    let mut out = Dict::new();
    let snaps = |snaps: &[f64], std: Option<f64>| if snaps.is_empty() { std.into_iter().collect() } else { snaps.to_vec() };
    for (key, values) in [
        ("postscriptBlueValues", p.blue_values.clone()),
        ("postscriptOtherBlues", p.other_blues.clone()),
        ("postscriptFamilyBlues", p.family_blues.clone()),
        ("postscriptFamilyOtherBlues", p.family_other_blues.clone()),
        ("postscriptStemSnapH", snaps(&p.stem_snap_h, p.std_hw)),
        ("postscriptStemSnapV", snaps(&p.stem_snap_v, p.std_vw)),
    ] {
        if !values.is_empty() {
            out.insert(key, Value::Array(Array { items: values.into_iter().map(number).collect(), ..Default::default() }));
        }
    }
    for (key, value) in [
        ("postscriptBlueScale", p.blue_scale),
        ("postscriptBlueShift", p.blue_shift),
        ("postscriptBlueFuzz", p.blue_fuzz),
        ("postscriptForceBold", p.force_bold.map(|b| if b { 1.0 } else { 0.0 })),
        ("LanguageGroup", p.language_group.filter(|g| matches!(g, 0 | 1)).map(|g| g as f64)),
    ] {
        if let Some(v) = value {
            out.insert(key, number(v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_model::{Path, Shape, Target};

    use super::*;

    fn list(values: &[f64]) -> Value {
        Value::Array(Array { items: values.iter().map(|v| number(*v)).collect(), ..Default::default() })
    }

    fn source() -> Font {
        let mut f = Font::new("Cid Back");
        for (name, x) in [("A", 100.0), ("a", 60.0)] {
            f.glyph_mut(name).unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(x, 0.0, x + 80.0, 700.0))];
        }
        let sub = |name: &str, glyphs: &[&str], blues: &[f64]| {
            let mut s = SubFont::new(name);
            s.set_private("postscriptBlueValues", Some(list(blues)));
            s.set_private("postscriptStemSnapV", Some(list(&[80.0, 90.0])));
            s.glyphs = glyphs.iter().map(|g| g.to_string()).collect();
            s
        };
        CidFont {
            ros: Ros { registry: "Test".into(), ordering: "Latin".into(), supplement: 3 },
            font_name: Some("CidBack-Regular".into()),
            cids: [(".notdef", 0), ("space", 1), ("a", 20), ("A", 34)].map(|(n, c)| (n.to_string(), c)).to_vec(),
            subfonts: vec![
                sub("CidBack-Capitals", &[".notdef", "space", "A"], &[-10.0, 0.0, 700.0, 710.0]),
                sub("CidBack-Lower", &["a"], &[-12.0, 0.0, 500.0, 512.0]),
            ],
        }
        .store(&mut f);
        f
    }

    #[test]
    fn a_cid_keyed_font_keeps_its_collection_cids_and_font_dicts() {
        let export = |f: &Font| compile(f, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap().bytes;
        let cff = |bytes: &[u8]| {
            let font = skrifa::raw::FontRef::new(bytes).unwrap();
            let data = font.table_data(skrifa::raw::types::Tag::new(b"CFF ")).unwrap();
            crate::bare_cff::read_cff(data.as_bytes(), &mut Vec::new()).unwrap()
        };
        let first = export(&source());
        let d = crate::decompile(&first, None).unwrap();
        assert!(!d.warnings.iter().any(|w| w.contains("CID-keyed")), "{:?}", d.warnings);
        let back = CidFont::read(&d.font).unwrap().unwrap();
        assert_eq!((back.ros.text(), back.font_name.as_deref()), ("Test-Latin-3".to_string(), Some("CidBack-Regular")));
        let names: Vec<&str> = back.subfonts.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["CidBack-Capitals", "CidBack-Lower"]);
        assert_eq!(back.subfonts[1].private().unwrap().get("postscriptBlueValues"), Some(&list(&[-12.0, 0.0, 500.0, 512.0])));
        let lower = d.font.glyphs.iter().find(|g| g.unicodes == [0x61]).unwrap().name.clone();
        assert_eq!((back.cid_of(&lower), back.subfont_of(&lower)), (Some(20), Some(1)));

        // Exported again, the table states the same.
        let (one, two) = (cff(&first), cff(&export(&d.font)));
        assert_eq!(two.kind, PsKind::CffCid);
        assert_eq!((&two.font_name, &two.cid), (&one.font_name, &one.cid));
        assert!(two.glyphs.iter().map(|g| &g.name).eq(one.glyphs.iter().map(|g| &g.name)), "the same CIDs");
    }

    #[test]
    fn a_collection_the_model_cannot_hold_is_reported() {
        let mut font = Font::new("Odd");
        let mut warnings = Vec::new();
        let cid = PsCid { registry: "Test Foundry".into(), ordering: "Latin".into(), ..PsCid::default() };
        import(&PsFont { kind: PsKind::CffCid, cid: Some(cid), ..PsFont::default() }, &mut font, &mut warnings);
        assert!(warnings.len() == 1 && warnings[0].contains("Test Foundry-Latin"), "{warnings:?}");
        assert_eq!(CidFont::read(&font), Ok(None));
    }
}
