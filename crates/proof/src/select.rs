//! Which glyphs a proof shows, and in what order (`--sort`). The caller reads the glyph list.

use std::collections::HashMap;

use crate::{MAX_SHEET_GLYPHS, ProofError};

/// The order glyphs are shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlyphSort {
    /// Glyph order.
    #[default]
    Gid,
    /// Alphabetical by name.
    Name,
    /// By code point; glyphs without one follow in glyph order.
    Unicode,
}

/// The glyphs a proof shows, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Glyphs to show; empty shows them all.
    pub glyphs: Vec<String>,
    pub sort: GlyphSort,
}

/// The names of the glyphs `selection` picks from face `face` of `bytes`, in its order, for
/// [`crate::ProofOptions::glyphs`].
pub fn select_glyphs(bytes: &[u8], face: u32, selection: &Selection) -> Result<Vec<String>, ProofError> {
    let loaded = crate::font::load(bytes, face)?;
    let font = crate::font::font_ref(&loaded.sfnt)?;
    let location = skrifa::instance::Location::default();
    let face = crate::font::Face::new(font, &location)?;
    let gids = select(&face.names, &face.unicodes, selection)?;
    Ok(gids.into_iter().map(|g| face.name(g).to_string()).collect())
}

/// The names of `items` the font has, in the order given, and those it lacks.
pub fn known_glyphs(bytes: &[u8], face: u32, items: &[String]) -> Result<(Vec<String>, Vec<String>), ProofError> {
    let loaded = crate::font::load(bytes, face)?;
    let font = crate::font::font_ref(&loaded.sfnt)?;
    let location = skrifa::instance::Location::default();
    let face = crate::font::Face::new(font, &location)?;
    let index = name_index(&face.names);
    let (known, unknown) = items.iter().cloned().partition(|n| index.contains_key(n.as_str()));
    Ok((known, unknown))
}

/// The first glyph of each name.
pub(crate) fn name_index(names: &[String]) -> HashMap<&str, u32> {
    let mut index = HashMap::with_capacity(names.len());
    for (gid, name) in names.iter().enumerate() {
        index.entry(name.as_str()).or_insert(gid as u32);
    }
    index
}

/// The glyph ids `selection` picks, sorted.
pub(crate) fn select(names: &[String], unicodes: &[Option<u32>], selection: &Selection) -> Result<Vec<u32>, ProofError> {
    let index = name_index(names);
    let mut chosen = vec![selection.glyphs.is_empty(); names.len()];
    for name in &selection.glyphs {
        let gid = index.get(name.as_str()).ok_or_else(|| ProofError::BadOptions(format!("the font has no glyph `{name}`")))?;
        if let Some(slot) = chosen.get_mut(*gid as usize) {
            *slot = true;
        }
    }
    let mut gids: Vec<u32> = chosen.iter().enumerate().filter(|(_, c)| **c).map(|(g, _)| g as u32).collect();
    if gids.len() > MAX_SHEET_GLYPHS {
        return Err(ProofError::BadOptions(format!("a proof shows at most {MAX_SHEET_GLYPHS} glyphs; select fewer")));
    }
    match selection.sort {
        GlyphSort::Gid => {}
        GlyphSort::Name => gids.sort_by(|a, b| names.get(*a as usize).cmp(&names.get(*b as usize)).then(a.cmp(b))),
        GlyphSort::Unicode => gids.sort_by_key(|g| (unicodes.get(*g as usize).copied().flatten().unwrap_or(u32::MAX), *g)),
    }
    Ok(gids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        ["notdef", "zero", "one", "two", "three", "a-b", "A", "B"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn names_and_sorting() {
        let names = names();
        let unicodes = vec![None, Some(0x30), Some(0x31), Some(0x32), Some(0x33), None, Some(0x41), Some(0x42)];
        let pick = |glyphs: &[&str], sort| select(&names, &unicodes, &Selection { glyphs: glyphs.iter().map(|s| s.to_string()).collect(), sort });
        assert_eq!(pick(&["two", "zero", "two"], GlyphSort::Gid).unwrap(), vec![1, 3]);
        assert_eq!(pick(&["B", "A", "zero"], GlyphSort::Name).unwrap(), vec![6, 7, 1]);
        assert_eq!(pick(&[], GlyphSort::Unicode).unwrap(), vec![1, 2, 3, 4, 6, 7, 0, 5]);
        assert!(pick(&["nope"], GlyphSort::Gid).unwrap_err().to_string().contains("no glyph `nope`"));
    }
}
