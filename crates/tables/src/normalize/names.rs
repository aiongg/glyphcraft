//! Glyph names for the normalised text, chosen as the oracle chooses them: the `post` name, else
//! the AGLFN name of the glyph's lowest Unicode code point, else `uniXXXX` or `uXXXXX`, else
//! `glyph.NNNNN`. Glyph 0 is always `.notdef`.
//!
//! Ported from fontc's `otl-normalizer` (MIT OR Apache-2.0). Only the Unicode-platform `cmap`
//! subtables (platform 0, formats 4 and 12) are read, as the oracle reads them.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use glyphcraft_model::glyphdata::GlyphData;
use read_fonts::TableProvider;
use read_fonts::tables::cmap::{CmapSubtable, PlatformId};
use read_fonts::tables::post::Post;
use read_fonts::types::{GlyphId16, Version16Dot16};

use crate::limits::{MAX_CODE_POINTS, MAX_TTX_CMAP_ENTRIES};
use crate::sfnt::SfntFont;
use crate::{Result, TablesError};

/// The names of the standard Macintosh glyph set that `post` version 2 indices below this refer
/// to.
const STANDARD_NAMES: usize = 258;

/// A name for every glyph of the font.
pub(super) struct NameMap {
    names: Vec<String>,
    /// Glyph sets print sorted by name; otherwise by glyph id, as the oracle prints them.
    pub(super) by_name: bool,
}

impl NameMap {
    /// Names that do not depend on the glyph order where the font stores any: the charset of a
    /// `CFF ` table, which the oracle does not read, else as [`NameMap::from_font`].
    pub(super) fn for_comparison(font: &SfntFont) -> Result<Self> {
        if font.get(*b"CFF ").is_some() {
            return Ok(NameMap { names: crate::reorder::names::glyph_names(font)?, by_name: true });
        }
        Ok(NameMap { by_name: true, ..Self::from_font(&super::Provider { font })? })
    }

    pub(super) fn from_font<'a>(font: &impl TableProvider<'a>) -> Result<Self> {
        let num_glyphs = font.maxp().map_err(|_| TablesError::MissingTable("maxp".into()))?.num_glyphs();
        let reverse = reverse_cmap(font)?;
        let post = font.post().ok().map(PostNames::new);
        let glyph_data = GlyphData::new().ok();
        let mut names = Vec::with_capacity(usize::from(num_glyphs).max(1));
        names.push(".notdef".to_string());
        for gid in 1..num_glyphs {
            let gid = GlyphId16::new(gid);
            if let Some(name) = post.as_ref().and_then(|p| p.name(gid)) {
                names.push(name.to_string());
                continue;
            }
            let name = match reverse.get(&gid).and_then(|cp| char::from_u32(*cp)) {
                Some(c) => aglfn_name(glyph_data.as_ref(), c).unwrap_or_else(|| {
                    let raw = u32::from(c);
                    if raw <= 0xFFFF { format!("uni{raw:04X}") } else { format!("u{raw:X}") }
                }),
                None => numbered(gid),
            };
            names.push(name);
        }
        Ok(NameMap { names, by_name: false })
    }

    /// The name of `gid`; a glyph past the end of the font gets its number, where the oracle
    /// would stop.
    pub(super) fn get(&self, gid: GlyphId16) -> Cow<'_, str> {
        match self.names.get(usize::from(gid.to_u16())) {
            Some(name) => Cow::Borrowed(name.as_str()),
            None => Cow::Owned(numbered(gid)),
        }
    }
}

fn numbered(gid: GlyphId16) -> String {
    format!("glyph.{:05}", gid.to_u16())
}

/// The AGLFN name of `c`, when it has one.
fn aglfn_name(data: Option<&GlyphData>, c: char) -> Option<String> {
    data?.aglfn_name(u32::from(c)).map(str::to_string)
}

/// Glyph id to the lowest code point mapped to it by the Unicode-platform subtables. A subtable
/// that several records share is read once, and all of them within [`MAX_TTX_CMAP_ENTRIES`].
fn reverse_cmap<'a>(font: &impl TableProvider<'a>) -> Result<HashMap<GlyphId16, u32>> {
    let mut reverse: HashMap<GlyphId16, u32> = HashMap::new();
    let Ok(cmap) = font.cmap() else { return Ok(reverse) };
    let mut read = HashSet::new();
    let mut entries = 0usize;
    let data = cmap.offset_data();
    let mut add = |cp: u32, gid: GlyphId16| {
        let slot = reverse.entry(gid).or_insert(cp);
        *slot = cp.min(*slot);
    };
    for record in cmap.encoding_records().iter().filter(|r| r.platform_id() == PlatformId::Unicode) {
        if !read.insert(record.subtable_offset().to_u32()) {
            continue;
        }
        let Ok(subtable) = record.subtable(data) else { continue };
        match subtable {
            CmapSubtable::Format4(sub) => {
                for (cp, gid) in sub.iter().take_while(crate::limits::in_unicode).take(MAX_CODE_POINTS) {
                    entries = entries.saturating_add(1);
                    if let Ok(gid) = GlyphId16::try_from(gid) {
                        add(cp, gid);
                    }
                }
            }
            CmapSubtable::Format12(sub) => {
                for (cp, gid) in sub.iter().take_while(crate::limits::in_unicode).take(MAX_CODE_POINTS) {
                    entries = entries.saturating_add(1);
                    if let Ok(gid) = GlyphId16::try_from(gid) {
                        add(cp, gid);
                    }
                }
            }
            _ => {}
        }
        if entries > MAX_TTX_CMAP_ENTRIES {
            return Err(TablesError::TooLarge { what: "the number of cmap mappings", limit: MAX_TTX_CMAP_ENTRIES });
        }
    }
    Ok(reverse)
}

/// The names of a `post` table, with the version 2 strings read once: read-fonts finds each string
/// by walking those before it, which takes seconds on a font of 65,535 named glyphs.
pub(crate) struct PostNames<'a> {
    post: Post<'a>,
    strings: Vec<Option<&'a str>>,
}

impl<'a> PostNames<'a> {
    pub(crate) fn new(post: Post<'a>) -> Self {
        let mut strings = Vec::new();
        if post.version() == Version16Dot16::VERSION_2_0 {
            let bytes = post.offset_data().as_bytes().get(post.string_data_byte_range()).unwrap_or_default();
            // Indices are 16-bit, so no name past this one can be referred to.
            let most = usize::from(u16::MAX).saturating_sub(STANDARD_NAMES).saturating_add(1);
            let mut pos = 0usize;
            while strings.len() < most {
                let Some(&len) = bytes.get(pos) else { break };
                let start = pos.saturating_add(1);
                let end = start.saturating_add(usize::from(len));
                let Some(raw) = bytes.get(start..end) else { break };
                strings.push(if raw.is_ascii() { std::str::from_utf8(raw).ok() } else { None });
                pos = end;
            }
        }
        PostNames { post, strings }
    }

    pub(crate) fn name(&self, gid: GlyphId16) -> Option<&'a str> {
        let version = self.post.version();
        if version == Version16Dot16::VERSION_1_0 {
            return self.post.glyph_name(gid);
        }
        if version != Version16Dot16::VERSION_2_0 {
            return None;
        }
        let index = usize::from(self.post.glyph_name_index()?.get(usize::from(gid.to_u16()))?.get());
        if index < STANDARD_NAMES {
            return self.post.glyph_name(gid);
        }
        self.strings.get(index - STANDARD_NAMES).copied().flatten()
    }
}
