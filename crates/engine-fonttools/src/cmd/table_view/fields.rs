//! The views of metrics, names, header values, outlines, characters and widths.

use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;

use super::*;

fn text(value: impl ToString) -> Entry {
    Entry { text: value.to_string(), ..Entry::default() }
}

/// A row of a table of fields, or a value under a chart.
fn field(view: &mut View, label: &str, value: impl ToString) {
    view.push(label, label, "", text(value));
}

fn sample(face: &Face<'_>) -> Pic {
    let gids: Vec<u32> = "HxgÅp".chars().filter_map(|letter| face.glyph_of(letter)).collect();
    let mut pic = face.row(&gids);
    if pic.glyphs.is_empty() {
        // A font without these letters shows its first glyphs that draw something.
        let gids: Vec<u32> = (1..face.glyphs.min(200)).filter(|gid| !face.drawn(*gid).0.is_empty()).take(5).collect();
        pic = face.row(&gids);
    }
    pic
}

fn weight(value: u16) -> String {
    let name = match value {
        100 => " Thin",
        200 => " Extra Light",
        300 => " Light",
        400 => " Regular",
        500 => " Medium",
        600 => " Semi Bold",
        700 => " Bold",
        800 => " Extra Bold",
        900 => " Black",
        _ => "",
    };
    format!("{value}{name}")
}

fn width_class(value: u16) -> String {
    let name = [
        "Ultra Condensed",
        "Extra Condensed",
        "Condensed",
        "Semi Condensed",
        "Medium",
        "Semi Expanded",
        "Expanded",
        "Extra Expanded",
        "Ultra Expanded",
    ];
    match usize::from(value).checked_sub(1).and_then(|at| name.get(at)) {
        Some(name) => format!("{value} {name}"),
        None => value.to_string(),
    }
}

pub(super) fn metrics(face: &Face<'_>) -> std::result::Result<View, String> {
    let os2 = face.font.os2().map_err(read_error)?;
    let mut lines = vec![("Win Ascent".to_owned(), f64::from(os2.us_win_ascent())), ("Typo Ascender".to_owned(), f64::from(os2.s_typo_ascender()))];
    // A height of 0 is one the font does not give.
    if let Some(value) = os2.s_cap_height().filter(|value| *value != 0) {
        lines.push(("Cap Height".to_owned(), f64::from(value)));
    }
    if let Some(value) = os2.sx_height().filter(|value| *value != 0) {
        lines.push(("x-Height".to_owned(), f64::from(value)));
    }
    lines.push(("Baseline".to_owned(), 0.0));
    lines.push(("Typo Descender".to_owned(), f64::from(os2.s_typo_descender())));
    let mut view = View::new("chart");
    view.push("", "", "", Entry { pics: vec![sample(face)], lines, ..Entry::default() });
    field(&mut view, "Weight", weight(os2.us_weight_class()));
    field(&mut view, "Width", width_class(os2.us_width_class()));
    field(&mut view, "Strikeout", format!("{} / {}", os2.y_strikeout_position(), os2.y_strikeout_size()));
    let vendor = os2.ach_vend_id().to_string();
    field(&mut view, "Vendor", vendor.trim());
    field(&mut view, "Average width", os2.x_avg_char_width());
    field(&mut view, "Line gap", os2.s_typo_line_gap());
    field(&mut view, "Family class", os2.s_family_class());
    field(&mut view, "Win Descent", os2.us_win_descent());
    Ok(view)
}

pub(super) fn line_spacing(face: &Face<'_>) -> std::result::Result<View, String> {
    let hhea = face.font.hhea().map_err(read_error)?;
    let lines = vec![
        ("Ascender".to_owned(), f64::from(hhea.ascender().to_i16())),
        ("Baseline".to_owned(), 0.0),
        ("Descender".to_owned(), f64::from(hhea.descender().to_i16())),
    ];
    let mut view = View::new("chart");
    view.push("", "", "", Entry { pics: vec![sample(face)], lines, ..Entry::default() });
    field(&mut view, "Line gap", hhea.line_gap().to_i16());
    field(&mut view, "Widest advance", hhea.advance_width_max().to_u16());
    field(&mut view, "Least left side", hhea.min_left_side_bearing().to_i16());
    field(&mut view, "Least right side", hhea.min_right_side_bearing().to_i16());
    field(&mut view, "Widest drawing", hhea.x_max_extent().to_i16());
    field(&mut view, "Cursor slope", format!("{} / {}", hhea.caret_slope_rise(), hhea.caret_slope_run()));
    field(&mut view, "Cursor offset", hhea.caret_offset());
    field(&mut view, "Widths stored", hhea.number_of_h_metrics());
    Ok(view)
}

const NAME_IDS: [&str; 26] = [
    "Copyright",
    "Family",
    "Style",
    "Unique name",
    "Full name",
    "Version",
    "PostScript name",
    "Trademark",
    "Manufacturer",
    "Designer",
    "Description",
    "Vendor address",
    "Designer address",
    "License",
    "License address",
    "Reserved",
    "Typographic family",
    "Typographic style",
    "Mac full name",
    "Sample text",
    "PostScript CID name",
    "WWS family",
    "WWS style",
    "Light background palette",
    "Dark background palette",
    "Variations name prefix",
];

/// The most names listed, and the longest one in characters.
const MOST_NAMES: usize = 5_000;
const LONGEST_NAME: usize = 2_000;

pub(super) fn names(face: &Face<'_>) -> std::result::Result<View, String> {
    let name = face.font.name().map_err(read_error)?;
    let data = name.string_data();
    // Windows records stand for the file; a font without any shows the others.
    let windows = name.name_record().iter().any(|record| record.platform_id() == 3);
    let mut found: Vec<(u16, u16, String)> = Vec::new();
    let mut seen = HashSet::new();
    for record in name.name_record().iter().take(MOST_NAMES) {
        if windows && record.platform_id() != 3 {
            continue;
        }
        let (id, language) = (record.name_id().to_u16(), record.language_id());
        if !seen.insert((id, language)) {
            continue;
        }
        let Ok(string) = record.string(data) else { continue };
        if !face.spend(string.chars().take(LONGEST_NAME).count()) {
            break;
        }
        found.push((id, language, string.chars().take(LONGEST_NAME).collect()));
    }
    found.sort_by_key(|one| (one.0, one.1));
    let several = found.iter().map(|one| one.1).collect::<HashSet<_>>().len() > 1;
    let mut view = View::new("fields");
    for (id, language, string) in found {
        let label = NAME_IDS.get(usize::from(id)).map_or_else(|| format!("Name {id}"), |name| (*name).to_owned());
        let spoken = if several { language_name(language) } else { String::new() };
        view.push(format!("{id}.{language}"), label, spoken, text(string));
    }
    Ok(view)
}

fn language_name(id: u16) -> String {
    let name = match id {
        0x0409 => "English",
        0x0407 => "German",
        0x040c => "French",
        0x040a | 0x0c0a => "Spanish",
        0x0410 => "Italian",
        0x0413 => "Dutch",
        0x0416 => "Portuguese",
        0x0411 => "Japanese",
        0x0412 => "Korean",
        0x0804 => "Chinese, simplified",
        0x0404 => "Chinese, traditional",
        0x0419 => "Russian",
        0x0415 => "Polish",
        0x041d => "Swedish",
        0 => "English (Mac)",
        _ => return format!("{id:04X}"),
    };
    name.to_owned()
}

/// Plain names of the fields of the tables that are one record.
fn plain_name(field: &str) -> Option<&'static str> {
    Some(match field {
        "version" => "Version",
        "fontRevision" => "Font version",
        "checksumAdjustment" => "Checksum",
        "magicNumber" => "Magic number",
        "flags" => "Flags",
        "unitsPerEm" => "Units per em",
        "created" => "Created",
        "modified" => "Changed",
        "xMin" => "Left edge",
        "yMin" => "Bottom edge",
        "xMax" => "Right edge",
        "yMax" => "Top edge",
        "macStyle" => "Style bits",
        "lowestRecPPEM" | "lowestRecPpem" => "Smallest size in pixels",
        "glyphNames" => "Glyph names",
        "fontDirectionHint" => "Writing direction",
        "indexToLocFormat" => "Outline index format",
        "glyphDataFormat" => "Outline format",
        "numGlyphs" => "Glyphs",
        "maxPoints" => "Points in a glyph",
        "maxContours" => "Contours in a glyph",
        "maxCompositePoints" => "Points in a composite",
        "maxCompositeContours" => "Contours in a composite",
        "maxZones" => "Zones",
        "maxTwilightPoints" => "Twilight points",
        "maxStorage" => "Storage places",
        "maxFunctionDefs" => "Functions",
        "maxInstructionDefs" => "Instruction definitions",
        "maxStackElements" => "Stack depth",
        "maxSizeOfInstructions" => "Longest instructions",
        "maxComponentElements" => "Components in a glyph",
        "maxComponentDepth" => "Component depth",
        "italicAngle" => "Italic angle",
        "underlinePosition" => "Underline position",
        "underlineThickness" => "Underline thickness",
        "isFixedPitch" => "Monospaced",
        "minMemType42" => "Least memory, Type 42",
        "maxMemType42" => "Most memory, Type 42",
        "minMemType1" => "Least memory, Type 1",
        "maxMemType1" => "Most memory, Type 1",
        _ => return None,
    })
}

/// The most rows of a table of fields.
const MOST_FIELDS: usize = 2_000;

/// The fields of a table, those of its records below their names.
pub(super) fn plain(face: &Face<'_>, tag: &str) -> std::result::Result<View, String> {
    let root = face.shown(tag, 3)?;
    let mut view = View::new("fields");
    let mut stack: Vec<(String, &ShowNode)> = root.children.iter().rev().map(|node| (String::new(), node)).collect();
    while let Some((above, node)) = stack.pop() {
        if view.items.len() >= MOST_FIELDS {
            view.capped = true;
            break;
        }
        let label = plain_name(&node.name).map_or_else(|| node.name.clone(), str::to_owned);
        let path = format!("{above}.{}", node.name);
        match &node.value {
            Some(value) => view.push(path.clone(), label, "", text(value)),
            None => {
                stack.extend(node.children.iter().rev().map(|child| (path.clone(), child)));
                view.push(path.clone(), label, "", Entry::default());
            }
        }
    }
    Ok(view)
}

fn glyph_entry(face: &Face<'_>, gid: u32, sub: String) -> Entry {
    Entry { sub, pics: vec![face.seen(&[gid])], ..Entry::default() }
}

/// Each glyph with the bytes its outline takes.
pub(super) fn outlines(face: &Face<'_>, tag: &str) -> std::result::Result<View, String> {
    let sizes: Vec<usize> = if tag == "glyf" {
        let loca = face.font.loca(None).map_err(read_error)?;
        (0..face.glyphs)
            .map(|gid| match (loca.get_raw(gid as usize), loca.get_raw(gid as usize + 1)) {
                (Some(start), Some(end)) => end.saturating_sub(start) as usize,
                _ => 0,
            })
            .collect()
    } else {
        let root = face.shown(tag, 2)?;
        let strings = root.children.iter().find(|node| node.name == "charStrings");
        strings
            .map(|node| node.children.iter().map(|one| one.value.as_deref().and_then(|v| v.split(' ').next()?.parse().ok()).unwrap_or(0)).collect())
            .unwrap_or_default()
    };
    let mut view = View::new("tiles");
    for gid in 0..face.glyphs {
        let name = face.name(gid);
        let size = sizes.get(gid as usize).map_or_else(String::new, |size| format!("{size} B"));
        let mut entry = glyph_entry(face, gid, size);
        for pic in &mut entry.pics {
            pic.width_unheld = true;
        }
        view.push(name.clone(), name, "", entry);
    }
    Ok(view)
}

pub(super) fn characters(face: &Face<'_>) -> std::result::Result<View, String> {
    face.font.cmap().map_err(read_error)?;
    let mut view = View::new("tiles");
    for (code, gid) in face.font.charmap().mappings() {
        if view.items.len() >= MOST_ITEMS || !face.spend(1) {
            view.capped = true;
            break;
        }
        let name = face.name(gid.to_u32());
        view.push(format!("{code:04X}"), name, "", glyph_entry(face, gid.to_u32(), format!("U+{code:04X}")));
    }
    Ok(view)
}

pub(super) fn widths(face: &Face<'_>, tag: &str) -> std::result::Result<View, String> {
    let vertical = tag == "vmtx";
    let tall = if vertical { Some(face.font.vmtx().map_err(read_error)?) } else { None };
    if !vertical {
        face.font.data_for_tag(Tag::new(b"hmtx")).ok_or("This table is damaged.")?;
    }
    let mut view = View::new("tiles");
    view.sides = !vertical;
    for gid in 0..face.glyphs {
        let advance = match &tall {
            Some(vmtx) => f64::from(vmtx.advance(GlyphId::new(gid).try_into().unwrap_or_default()).unwrap_or(0)),
            None => face.advance(gid),
        };
        let name = face.name(gid);
        view.push(name.clone(), name, "", glyph_entry(face, gid, format!("{advance}")));
    }
    Ok(view)
}
