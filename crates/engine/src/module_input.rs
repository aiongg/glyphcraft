//! What source, binary and family check modules read, as JSON
//! (`glyphcraft_plugins::check` documents the shapes). Fonts are untrusted: what one call hands
//! over is capped by [`Budget`], and a font past a cap is an error rather than a cut input.

use base64::Engine as _;
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};
use skrifa::MetadataProvider as _;
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider as _};

/// What is left of one call's input, shared by every font of a family.
pub(crate) struct Budget {
    table_bytes: usize,
    name_records: usize,
    name_bytes: usize,
    mappings: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { table_bytes: 32 << 20, name_records: 16_384, name_bytes: 4 << 20, mappings: 0x11_0000 }
    }
}

fn charge(left: &mut usize, n: usize, what: &str) -> Result<(), String> {
    *left = left.checked_sub(n).ok_or_else(|| format!("the input holds too much {what} for one module call"))?;
    Ok(())
}

/// The source scope's input.
pub(crate) fn source(font: &Font) -> Result<Value, String> {
    let info = serde_json::to_value(&*font.info).map_err(|e| e.to_string())?;
    let masters: Vec<Value> = font.masters.iter().map(|m| json!({"id": m.id, "name": m.name})).collect();
    let glyphs: Vec<Value> = font.glyphs.as_arcs().iter().map(|g| json!({"name": g.name, "unicodes": g.unicodes, "export": g.export})).collect();
    let mut out = Map::new();
    out.insert("familyName".into(), json!(font.family_name));
    out.insert("unitsPerEm".into(), json!(font.units_per_em));
    out.insert("versionMajor".into(), json!(font.version_major));
    out.insert("versionMinor".into(), json!(font.version_minor));
    out.insert("info".into(), info);
    out.insert("masters".into(), Value::Array(masters));
    out.insert("glyphs".into(), Value::Array(glyphs));
    Ok(Value::Object(out))
}

/// One compiled font: face `face` of `bytes`, with the bytes of those of `tables` it has.
pub(crate) fn binary(id: &str, bytes: &[u8], face: u32, tables: &[String], budget: &mut Budget) -> Result<Value, String> {
    let font = FontRef::from_index(bytes, face).map_err(|e| e.to_string())?;
    let list: Map<String, Value> = font.table_directory.table_records().iter().map(|r| (r.tag().to_string(), json!(r.length()))).collect();
    let mut data = Map::new();
    for name in tables {
        let Ok(tag) = Tag::new_checked(name.as_bytes()) else { continue };
        let Some(table) = font.table_data(tag) else { continue };
        charge(&mut budget.table_bytes, table.as_bytes().len(), "table data")?;
        data.insert(name.clone(), json!(base64::engine::general_purpose::STANDARD.encode(table.as_bytes())));
    }
    let mut out = Map::new();
    out.insert("font".into(), json!(id));
    out.insert("tables".into(), Value::Object(list));
    out.insert("data".into(), Value::Object(data));
    out.insert("names".into(), Value::Array(names(&font, budget)?));
    out.insert("os2".into(), os2(&font));
    let limit = budget.mappings.saturating_add(1);
    let cmap: Vec<Value> = font.charmap().mappings().take(limit).filter(|(_, g)| g.to_u32() != 0).map(|(cp, g)| json!([cp, g.to_u32()])).collect();
    charge(&mut budget.mappings, cmap.len(), "cmap data")?;
    out.insert("cmap".into(), Value::Array(cmap));
    Ok(Value::Object(out))
}

/// The `name` records in Unicode, Windows Unicode and Macintosh Roman, decoded.
fn names(font: &FontRef<'_>, budget: &mut Budget) -> Result<Vec<Value>, String> {
    let Ok(name) = font.name() else { return Ok(Vec::new()) };
    let data = name.string_data();
    let mut out = Vec::new();
    for r in name.name_record() {
        charge(&mut budget.name_records, 1, "name records")?;
        let (platform, encoding) = (r.platform_id(), r.encoding_id());
        if !matches!((platform, encoding), (0, _) | (1, 0) | (3, 0) | (3, 1) | (3, 10)) {
            continue;
        }
        let Ok(text) = r.string(data) else { continue };
        // Records can all point at one long string, so each is charged.
        charge(&mut budget.name_bytes, usize::from(r.length()), "name text")?;
        out.push(json!({
            "nameId": r.name_id().to_u16(),
            "platformId": platform,
            "encodingId": encoding,
            "languageId": r.language_id(),
            "value": text.chars().collect::<String>(),
        }));
    }
    Ok(out)
}

/// The OS/2 fields, or `null` without a readable table.
fn os2(font: &FontRef<'_>) -> Value {
    let Ok(t) = font.os2() else { return Value::Null };
    json!({
        "version": t.version(),
        "xAvgCharWidth": t.x_avg_char_width(),
        "weightClass": t.us_weight_class(),
        "widthClass": t.us_width_class(),
        "fsType": t.fs_type(),
        "fsSelection": t.fs_selection().bits(),
        "vendorId": t.ach_vend_id().to_string(),
        "typoAscender": t.s_typo_ascender(),
        "typoDescender": t.s_typo_descender(),
        "typoLineGap": t.s_typo_line_gap(),
        "winAscent": t.us_win_ascent(),
        "winDescent": t.us_win_descent(),
        "xHeight": t.sx_height(),
        "capHeight": t.s_cap_height(),
        "unicodeRanges": [t.ul_unicode_range_1(), t.ul_unicode_range_2(), t.ul_unicode_range_3(), t.ul_unicode_range_4()],
        "codePageRanges": [t.ul_code_page_range_1(), t.ul_code_page_range_2()],
    })
}
