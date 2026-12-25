//! Tables a compile adds beside the core ones (M12.42; rows `meta`, `VORG`, `DSIG`,
//! `roundtrip.binaryPassThroughTables` and the legacy table rows of `40-tables.toml`).
//!
//! | Table | When | Source |
//! |---|---|---|
//! | `meta` | the meta Table parameter has entries (design and supported languages, `appl`, `bild`, private tags) | [`meta_table`]; both reference compilers write it from the same parameter |
//! | `VORG` | a CFF font with vertical metrics | [`vorg_table`], as ufo2ft's `setupTable_VORG` builds it (MIT) |
//! | `hdmx`, `LTSH`, `VDMX` | [`crate::Options::device_tables`] and a static TrueType font with instructions | [`crate::device_tables`]: computed by running the font's programs at each size |
//! | `DSIG` | [`crate::Options::stub_dsig`] | the empty table of a project compile ([`crate::makeotf::STUB_DSIG`]) |
//! | stored tables | [`crate::Options::pass_through_tables`] and a source that holds them | [`stored_tables`]: the bytes a compiled font had when it was opened, copied unchanged |
//!
//! **Stored tables.** A compiled font that is opened keeps the tables of [`STORED_TABLES`] in the
//! font's extra data (family [`Family::Binary`]): each under `table.<tag>` as data, and the
//! checksum of the glyph order they belong to under [`GLYPH_SET_KEY`] ([`store_tables`]). These
//! tables index glyphs by id, and none of them can be rebuilt from the model, so a compile copies
//! them only when asked and only when the built glyph order has the same checksum. The tables of
//! [`DRAWN_TABLES`] also hold what the outlines and advances were, so they are copied only into a
//! build of the master they were made for ([`DRAWN_MASTER_KEY`]; a variable font is a build of its
//! origin) and while the font still has those ([`drawing_checksum`], under [`DRAWING_KEY`]). A table the
//! compile built itself is never replaced. The editor's normal export leaves them out: stale tables
//! next to edited glyphs are worse than missing ones.
//!
//! The `VORG` and `meta` rules follow ufo2ft's `outlineCompiler.py` (MIT) and glyphsLib's meta Table
//! conversion (Apache-2.0); see `NOTICE`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glyphcraft_model::plist::{Data, Str, Value};
use glyphcraft_model::{Family, Font, Params};
use read_fonts::FontRef;
use write_fonts::FontBuilder;
use write_fonts::tables::meta::{DataMapRecord, Meta, Metadata, ScriptLangTag};
use write_fonts::types::Tag;

use crate::{CompileError, Compiled, Options};

/// The custom parameter that holds the `meta` languages.
pub const META_PARAM: &str = "meta Table";
/// Longest language tag, in bytes, that the warning about malformed tags tests. BCP 47 tags in
/// use are far shorter.
pub const MAX_META_TAG_LEN: usize = 64;
/// Most entries of the meta Table parameter that are read; the rest are left out with a warning.
pub const MAX_META_ENTRIES: usize = 4_096;
/// Longest data text of one entry, in bytes; a longer entry is left out with a warning.
pub const MAX_META_DATA: usize = 4_096;

/// The tables a compiled font keeps when it is opened, for [`crate::Options::pass_through_tables`]:
/// the legacy hinting tables, justification, embedded bitmaps and the Apple layout tables (rows
/// `LTSH`, `VDMX`, `hdmx`, `JSTF`, `EBDT`, `morx`, `kerx`, `trak`).
pub const STORED_TABLES: [&str; 14] =
    ["LTSH", "VDMX", "hdmx", "JSTF", "EBDT", "EBLC", "EBSC", "morx", "mort", "feat", "ltag", "kerx", "ankr", "trak"];
/// The outline tables a compiled font keeps when it is opened, for [`crate::Options::keep_outline_table`]
/// (makeotf's `-dr`). They are stored like [`STORED_TABLES`] but never copied by
/// `pass_through_tables`.
pub const OUTLINE_TABLES: [&str; 2] = ["CFF ", "CFF2"];
/// The key of the stored tables' glyph-order checksum ([`glyph_set_checksum`]).
pub const GLYPH_SET_KEY: &str = "tableGlyphSet";
/// The stored tables that also depend on the outlines and advances of the glyphs: the outlines
/// themselves, advances and limits at each size, and the heights at each size.
pub const DRAWN_TABLES: [&str; 5] = ["CFF ", "CFF2", "hdmx", "LTSH", "VDMX"];
/// The key of the checksum of the drawing the stored tables were made for ([`drawing_checksum`]).
pub const DRAWING_KEY: &str = "tableDrawing";
/// The key of the id of the master the stored tables were made for: the one at the opened font's default location.
pub const DRAWN_MASTER_KEY: &str = "tableMaster";
/// The key prefix of a stored table; the tag follows.
const TABLE_KEY_PREFIX: &str = "table.";
/// Most bytes of stored tables one compile copies.
pub const MAX_STORED_BYTES: usize = 256 << 20;

// ---------- meta ----------

/// Whether `tag` is a well-formed ScriptLangTag: subtags of 1 to 8 ASCII letters and digits
/// joined by hyphens (BCP 47's shape; only the script subtag is required, so `Latn` is one).
pub fn is_script_lang_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_META_TAG_LEN
        && tag.split('-').all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The meta Table parameter entry's tag as a table tag: four printable ASCII characters.
fn meta_tag(tag: &str) -> Option<Tag> {
    let bytes = <[u8; 4]>::try_from(tag.as_bytes()).ok()?;
    bytes.iter().all(|b| (0x20..=0x7e).contains(b)).then(|| Tag::new(&bytes))
}

/// The `meta` table of the meta Table parameter in `params`, one record per tag, in tag order as
/// fontTools writes them (`compile.meta`):
/// - `dlng` and `slng`: the data of every entry with that tag joined by commas, in entry order, as
///   both reference compilers write it. The text is written as it is given; a comma-separated
///   piece that is not a well-formed tag ([`is_script_lang_tag`]) gives a warning.
/// - any other tag (`appl`, `bild`, a private one): the entry's text as UTF-8 bytes, or its bytes
///   when the value is plist data. A later entry with the same tag replaces an earlier one, as
///   glyphsLib's tag-to-data dictionary does.
///
/// An entry whose tag is not four printable ASCII characters is left out with a warning. `None`
/// when no entry is left.
pub fn meta_table(params: &Params, warnings: &mut Vec<String>) -> Result<Option<Vec<u8>>, CompileError> {
    let Some(value) = params.get(META_PARAM) else { return Ok(None) };
    let Some(entries) = value.as_array() else {
        warnings.push(format!("the {META_PARAM} parameter is not a list of entries, so no meta table was written"));
        return Ok(None);
    };
    let (dlng, slng) = (Tag::new(b"dlng"), Tag::new(b"slng"));
    let mut lists: BTreeMap<Tag, Vec<String>> = BTreeMap::new();
    let mut other: BTreeMap<Tag, Vec<u8>> = BTreeMap::new();
    let mut bad: Vec<String> = Vec::new();
    for entry in entries.items.iter().take(MAX_META_ENTRIES) {
        let Some(dict) = entry.as_dict() else { continue };
        let (Some(name), Some(data)) = (dict.get("tag").and_then(Value::as_str), dict.get("data")) else { continue };
        let data: &[u8] = match (data.as_str(), data) {
            (Some(text), _) => text.as_bytes(),
            (None, Value::Data(d)) => d.bytes(),
            _ => continue,
        };
        let Some(tag) = meta_tag(name) else {
            warnings.push(format!(
                "the {META_PARAM} entry `{}` was left out: a tag is four printable ASCII characters",
                name.chars().take(8).collect::<String>()
            ));
            continue;
        };
        if data.len() > MAX_META_DATA {
            warnings.push(format!("a {META_PARAM} entry longer than {MAX_META_DATA} bytes was left out"));
            continue;
        }
        if tag != dlng && tag != slng {
            other.insert(tag, data.to_vec());
            continue;
        }
        let Ok(text) = std::str::from_utf8(data) else {
            warnings.push(format!("a {META_PARAM} {tag} entry is not text, so it was left out"));
            continue;
        };
        for piece in text.split(',').map(str::trim) {
            if !is_script_lang_tag(piece) && bad.len() < 10 {
                bad.push(format!("`{}`", piece.chars().take(MAX_META_TAG_LEN).collect::<String>()));
            }
        }
        lists.entry(tag).or_default().push(text.to_string());
    }
    if entries.items.len() > MAX_META_ENTRIES {
        warnings.push(format!("the {META_PARAM} parameter has more than {MAX_META_ENTRIES} entries; the rest were left out"));
    }
    if !bad.is_empty() {
        warnings.push(format!("the {META_PARAM} parameter holds text that is not a language tag, written as it is: {}", bad.join(", ")));
    }
    let mut records: BTreeMap<Tag, Metadata> = other.into_iter().map(|(tag, bytes)| (tag, Metadata::Other(bytes))).collect();
    for (tag, list) in lists {
        // write-fonts joins the items with commas.
        let items = list.into_iter().filter_map(|t| ScriptLangTag::new(t).ok()).collect();
        records.insert(tag, Metadata::ScriptLangTags(items));
    }
    if records.is_empty() {
        return Ok(None);
    }
    let records: Vec<DataMapRecord> = records.into_iter().map(|(tag, data)| DataMapRecord::new(tag, data)).collect();
    write_fonts::dump_table(&Meta::new(records)).map(Some).map_err(|e| CompileError::Table { table: "meta", message: e.to_string() })
}

// ---------- VORG ----------

/// The `VORG` table of a CFF font whose glyphs, in glyph order, have the vertical origins
/// `origins` (y of the origin, in font units): the most frequent origin as the default (the first
/// in glyph order among equally frequent ones, as Python's `Counter.most_common` picks it), and a
/// record for every glyph whose origin differs, by glyph id. `None` for a font without glyphs.
pub fn vorg_table(origins: &[i16]) -> Option<Vec<u8>> {
    let mut counts: HashMap<i16, (usize, usize)> = HashMap::new();
    for (i, o) in origins.iter().enumerate() {
        counts.entry(*o).or_insert((0, i)).0 += 1;
    }
    let (&default, _) = counts.iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then(b.1.1.cmp(&a.1.1)))?;
    let records: Vec<(u16, i16)> =
        origins.iter().enumerate().filter(|(_, o)| **o != default).filter_map(|(i, o)| Some((u16::try_from(i).ok()?, *o))).collect();
    let count = u16::try_from(records.len()).ok()?;
    let mut out = Vec::with_capacity(8 + 4 * records.len());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&default.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    for (gid, y) in records {
        out.extend_from_slice(&gid.to_be_bytes());
        out.extend_from_slice(&y.to_be_bytes());
    }
    Some(out)
}

// ---------- stored tables ----------

/// A checksum of a glyph order (FNV-1a, 64 bits, over each name followed by a line feed), as
/// sixteen hexadecimal digits.
pub fn glyph_set_checksum<S: AsRef<str>>(order: &[S]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for name in order {
        for b in name.as_ref().bytes().chain(std::iter::once(b'\n')) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// A checksum of what the glyphs of `font` draw in every master, in whole units, and their
/// advances. Hints take no part.
pub fn drawing_checksum(font: &Font) -> String {
    let mut lines = Vec::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        for m in font.masters.iter() {
            lines.push(match g.layer(&m.id) {
                Some(l) => format!("{} {}", glyphcraft_hinting::imported::outline_fingerprint(l), crate::ot_round(l.width)),
                None => String::new(),
            });
        }
    }
    glyph_set_checksum(&lines)
}

/// Why a build of the master `master` of `font` has other outlines or advances than the ones its stored tables were made
/// for; `None` when it has the same.
fn other_drawing(font: &Font, master: &str) -> Option<&'static str> {
    let stored = |key: &str| font.extra.get(Family::Binary, key).and_then(Value::as_str);
    let (Some(checksum), Some(made_for)) = (stored(DRAWING_KEY), stored(DRAWN_MASTER_KEY)) else {
        return Some("the source does not record which outlines and advances the kept tables were made for");
    };
    if made_for != master {
        return Some("the kept tables were made for another master");
    }
    (checksum != drawing_checksum(font)).then_some("the build's outlines or advances are not those the kept tables were made for")
}

/// Keeps the tables of `tables` that [`STORED_TABLES`] names in `font`'s extra data, with the
/// checksums of `order`, the glyph order they index, and of the font's drawing; returns how many
/// were kept. Tables stored before are replaced. For the reader of compiled fonts.
pub fn store_tables(font: &mut Font, tables: &[(Tag, &[u8])], order: &[String]) -> usize {
    let drawing = drawing_checksum(font);
    let master = glyphcraft_model::axes::origin(font).map(|m| m.id.clone()).unwrap_or_default();
    let extra = Arc::make_mut(&mut font.extra);
    for tag in STORED_TABLES.iter().chain(OUTLINE_TABLES.iter()) {
        extra.remove(Family::Binary, &format!("{TABLE_KEY_PREFIX}{tag}"));
    }
    let mut kept = 0usize;
    let mut bytes = 0usize;
    for (tag, data) in tables {
        let name = tag.to_string();
        if !STORED_TABLES.contains(&name.as_str()) && !OUTLINE_TABLES.contains(&name.as_str()) {
            continue;
        }
        bytes = bytes.saturating_add(data.len());
        if bytes > MAX_STORED_BYTES {
            break;
        }
        extra.insert(Family::Binary, format!("{TABLE_KEY_PREFIX}{name}"), Value::Data(Data::new(data.to_vec())));
        kept += 1;
    }
    if kept > 0 {
        extra.insert(Family::Binary, GLYPH_SET_KEY, Value::String(Str::new(glyph_set_checksum(order))));
        extra.insert(Family::Binary, DRAWING_KEY, Value::String(Str::new(drawing)));
        extra.insert(Family::Binary, DRAWN_MASTER_KEY, Value::String(Str::new(master)));
    } else {
        extra.remove(Family::Binary, DRAWN_MASTER_KEY);
        extra.remove(Family::Binary, DRAWING_KEY);
        extra.remove(Family::Binary, GLYPH_SET_KEY);
    }
    kept
}

/// The tables `font` keeps from the compiled font it was opened from, in [`STORED_TABLES`]
/// order, and the checksum of their glyph order.
pub fn stored_tables(font: &Font) -> (Vec<(Tag, &[u8])>, Option<&str>) {
    let tables = STORED_TABLES
        .iter()
        .filter_map(|tag| match font.extra.get(Family::Binary, &format!("{TABLE_KEY_PREFIX}{tag}")) {
            Some(Value::Data(d)) => Some((Tag::new_checked(tag.as_bytes()).ok()?, d.bytes())),
            _ => None,
        })
        .collect();
    let checksum = font.extra.get(Family::Binary, GLYPH_SET_KEY).and_then(Value::as_str);
    (tables, checksum)
}

/// The outline table `tag` (`CFF ` or `CFF2`) `font` kept from the compiled font it was opened
/// from, for a build of the master `master` with the glyph order `order`, or why it does not fit.
fn stored_outline_table<'a>(font: &'a Font, master: &str, tag: &str, order: &[String]) -> Result<&'a [u8], &'static str> {
    let Some(Value::Data(kept)) = font.extra.get(Family::Binary, &format!("{TABLE_KEY_PREFIX}{tag}")) else {
        return Err("the source holds none from an opened font");
    };
    if font.extra.get(Family::Binary, GLYPH_SET_KEY).and_then(Value::as_str) != Some(glyph_set_checksum(order).as_str()) {
        return Err("the font's glyph order is no longer the one it was made for");
    }
    other_drawing(font, master).map_or(Ok(kept.bytes()), Err)
}

/// `compiled` with its outline table replaced by the one `font` kept from the opened font
/// ([`crate::Options::keep_outline_table`]). The compile's own table stays, with a warning, when
/// the font kept none, the glyph order, an outline or an advance changed, the build is of another
/// master, or it has no table of that tag.
fn keep_outline_table(font: &Font, master: &str, compiled: &mut Compiled) -> Result<(), CompileError> {
    let table_error = |e: String| CompileError::Table { table: "the font directory", message: e };
    let built = FontRef::new(&compiled.bytes).map_err(|e| table_error(e.to_string()))?;
    let Some(tag) = OUTLINE_TABLES.iter().find(|t| Tag::new_checked(t.as_bytes()).ok().is_some_and(|t| built.table_data(t).is_some())) else {
        compiled.warnings.push("the outline table was not kept: the build has no CFF or CFF2 table".into());
        return Ok(());
    };
    let kept = match stored_outline_table(font, master, tag, &compiled.glyph_order) {
        Ok(kept) => kept,
        Err(reason) => {
            compiled.warnings.push(format!("the opened font's `{}` table was not kept: {reason}", tag.trim_end()));
            return Ok(());
        }
    };
    let mut builder = FontBuilder::new();
    for record in built.table_directory().table_records() {
        let record_tag = record.tag();
        if let Some(data) = built.table_data(record_tag) {
            let bytes = if record_tag.to_be_bytes().as_slice() == tag.as_bytes() { kept.to_vec() } else { data.as_bytes().to_vec() };
            builder.add_raw(record_tag, bytes);
        }
    }
    compiled.bytes = builder.build();
    Ok(())
}

/// The tags of the stored tables a build of the master `master` of `font` with glyph order `order`
/// copies ([`crate::Options::pass_through_tables`]), for the compile plan.
pub fn passed_through(font: &Font, master: &str, order: &[String]) -> Vec<String> {
    let (tables, checksum) = stored_tables(font);
    if checksum != Some(glyph_set_checksum(order).as_str()) {
        return Vec::new();
    }
    let (fit, _) = split_by_drawing(font, master, tables);
    fit.iter().map(|(tag, _)| tag.to_string()).collect()
}

type Tables<'a> = Vec<(Tag, &'a [u8])>;

/// `tables`, stored in `font`, that fit what a build of its master `master` draws, and those that do not, with the reason.
fn split_by_drawing<'a>(font: &Font, master: &str, tables: Tables<'a>) -> (Tables<'a>, Option<(Tables<'a>, &'static str)>) {
    let drawn = |tag: &Tag| DRAWN_TABLES.iter().any(|t| t.as_bytes() == tag.to_be_bytes().as_slice());
    if !tables.iter().any(|(tag, _)| drawn(tag)) {
        return (tables, None);
    }
    let Some(reason) = other_drawing(font, master) else { return (tables, None) };
    let (stale, fit) = tables.into_iter().partition(|(tag, _)| drawn(tag));
    (fit, Some((stale, reason)))
}

/// `compiled` with the stored tables of `font` added when their glyph order is the build's, those
/// of [`DRAWN_TABLES`] only into a build of `master` that has the drawing they were made for. A
/// warning names what was left out.
fn pass_through(font: &Font, master: &str, compiled: &mut Compiled) -> Result<(), CompileError> {
    let (tables, checksum) = stored_tables(font);
    if tables.is_empty() {
        compiled.warnings.push("no tables were passed through: the source keeps none from a compiled font".into());
        return Ok(());
    }
    let names = || tables.iter().map(|(t, _)| t.to_string()).collect::<Vec<_>>().join(", ");
    if checksum != Some(glyph_set_checksum(&compiled.glyph_order).as_str()) {
        compiled.warnings.push(format!(
            "the tables {} kept from the opened font were left out: the font's glyph order is no longer the one they were made for",
            names()
        ));
        return Ok(());
    }
    let (tables, stale) = split_by_drawing(font, master, tables);
    if let Some((stale, reason)) = stale {
        compiled.warnings.push(format!(
            "the tables {} kept from the opened font were left out: {reason}",
            stale.iter().map(|(t, _)| t.to_string()).collect::<Vec<_>>().join(", ")
        ));
    }
    let table_error = |e: String| CompileError::Table { table: "the font directory", message: e };
    let built = FontRef::new(&compiled.bytes).map_err(|e| table_error(e.to_string()))?;
    let mut builder = FontBuilder::new();
    let mut have = Vec::new();
    for record in built.table_directory().table_records() {
        let tag = record.tag();
        if let Some(data) = built.table_data(tag) {
            builder.add_raw(tag, data.as_bytes().to_vec());
            have.push(tag);
        }
    }
    let mut bytes = 0usize;
    for (tag, data) in &tables {
        if have.contains(tag) {
            compiled.warnings.push(format!("the kept `{tag}` table was left out: the compile wrote its own"));
            continue;
        }
        bytes = bytes.saturating_add(data.len());
        if bytes > MAX_STORED_BYTES {
            return Err(CompileError::Table {
                table: "the font directory",
                message: format!("the kept tables hold more than {MAX_STORED_BYTES} bytes"),
            });
        }
        builder.add_raw(*tag, data.to_vec());
    }
    compiled.bytes = builder.build();
    Ok(())
}

/// What the options add to a built font after assembly: the stored tables, the kept outline
/// table, the device tables ([`crate::device_tables`]), then a stub `DSIG`.
/// `font` is the source (`None` for a resolved font compiled on its own, which keeps no tables),
/// `master` the id of its master the build draws.
pub(crate) fn finish(font: Option<&Font>, master: &str, compiled: &mut Compiled, options: &Options) -> Result<(), CompileError> {
    if options.pass_through_tables {
        match font {
            Some(font) => pass_through(font, master, compiled)?,
            None => compiled.warnings.push("no tables were passed through: the compile was given no source".into()),
        }
    }
    if options.keep_outline_table {
        match font {
            Some(font) => keep_outline_table(font, master, compiled)?,
            None => compiled.warnings.push("the outline table was not kept: the compile was given no source".into()),
        }
    }
    if let Some(device) = &options.device_tables {
        crate::device_tables::add(compiled, device)?;
    }
    if options.stub_dsig {
        crate::makeotf::finish(compiled, &crate::makeotf::Finish { stub_dsig: true, ..Default::default() })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
