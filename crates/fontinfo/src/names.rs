//! What the values of custom parameters name in the font: the glyphs of a glyph list, and the names the font lacks
//! (`fontInfo.rows.valueEditors`, M7.33). Nothing here refuses a value: a list may name glyphs the font does not have
//! yet, so the editors only point them out.

use glyphcraft_model::Font;
use glyphcraft_model::plist::Value;

use crate::catalog::{self, Names};
use crate::value::lines;

/// Most names of one value looked up.
const MAX_NAMES: usize = 10_000;
/// Most unknown names listed; the rest are counted.
pub const MAX_LISTED: usize = 8;

/// What the value of the parameter `name` names.
pub fn names_of(name: &str) -> Names {
    catalog::lookup(name).map(|spec| spec.names).unwrap_or_default()
}

/// The parameters whose text is read as names separated by commas and spaces as well as lines. The items of a list are
/// names as they stand, but for Instance Preview.
const SEPARATED: [&str; 3] = ["Decompose Glyphs", "Disable autohinting for glyphs", INSTANCE_PREVIEW];
const INSTANCE_PREVIEW: &str = "Instance Preview";

/// The items of the list a text of the list parameter `param` is stored as: its lines, or each name of a text of
/// separated names, which the export would read as separate names while it is a text. Instance Preview keeps its lines,
/// as its readers split the items too.
pub(crate) fn list_items<'a>(param: &str, text: &'a str) -> Vec<&'a str> {
    let split = param != INSTANCE_PREVIEW && SEPARATED.contains(&param);
    let items = text.lines().flat_map(|line| line.split(move |c: char| split && separates(param, c)));
    items.map(str::trim).filter(|item| !item.is_empty()).collect()
}

/// Whether `c` stands between two names of one line of the parameter `param`.
fn separates(param: &str, c: char) -> bool {
    match param {
        "Rename Glyphs" | "Local Interpolation" => c == ',',
        _ => SEPARATED.contains(&param) && (c == ',' || c.is_whitespace()),
    }
}

/// The glyph names one line of a glyph parameter's text mentions, as the export reads it: the old name of a Rename
/// Glyphs pair, the glyph of a Reencode Glyphs entry, the glyphs after `include:` of Local Interpolation, each name of a
/// text of separated names, else the line itself. A line with a wildcard, a `key=value` query or a class names no glyph.
pub fn glyph_names<'a>(param: &str, line: &'a str) -> Vec<&'a str> {
    let names: Vec<&str> = match param {
        "Rename Glyphs" => line.split(',').filter_map(|pair| pair.split_once('=')).map(|(old, _)| old).collect(),
        "Reencode Glyphs" => line.split_once('=').map(|(glyph, _)| glyph).into_iter().collect(),
        "Local Interpolation" => line.split_once("include:").map(|(_, list)| list.split(',').collect()).unwrap_or_default(),
        _ if line.contains(['*', '=', '@']) => Vec::new(),
        _ => line.split(|c| separates(param, c)).collect(),
    };
    names.into_iter().map(str::trim).filter(|n| !n.is_empty()).collect()
}

/// The lines of a value that holds text: a list's items, a text's lines.
fn text_lines(value: &Value) -> Vec<&str> {
    lines(value).unwrap_or_default()
}

/// The names in `value`, of the parameter `param`, that `font` lacks, each once: at most [`MAX_LISTED`], and how many
/// there are.
pub fn unknown(font: &Font, param: &str, value: &Value) -> (Vec<String>, usize) {
    let known = |name: &str| match names_of(param) {
        Names::Nothing => true,
        Names::Axis => font.axes.iter().any(|a| a.tag == name),
        Names::Master => font.masters.iter().any(|m| m.name == name || m.id == name),
        Names::Glyph => font.glyph(name).is_some(),
    };
    let list = text_lines(value);
    let mentioned: Vec<&str> = match names_of(param) {
        Names::Nothing => return (Vec::new(), 0),
        Names::Glyph if matches!(value, Value::Array(_)) && param != INSTANCE_PREVIEW && SEPARATED.contains(&param) => {
            list.into_iter().take(MAX_NAMES).collect()
        }
        Names::Glyph => list.iter().flat_map(|line| glyph_names(param, line)).take(MAX_NAMES).collect(),
        // A text of several masters separates them with commas.
        Names::Master if matches!(value, Value::String(_)) && catalog::lookup(param).is_some_and(|s| s.kind == catalog::ParamKind::List) => {
            list.iter().flat_map(|line| line.split(',')).map(str::trim).filter(|n| !n.is_empty()).take(MAX_NAMES).collect()
        }
        _ => list.iter().map(|line| line.trim()).filter(|n| !n.is_empty()).take(MAX_NAMES).collect(),
    };
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let missing: Vec<&str> = mentioned.into_iter().filter(|name| !known(name) && seen.insert(*name)).collect();
    (missing.iter().take(MAX_LISTED).map(|s| (*s).to_string()).collect(), missing.len())
}

/// Whether `text`, the value of the glyph parameter `param`, mentions `glyph`.
pub fn mentions(param: &str, text: &str, glyph: &str) -> bool {
    text.lines().any(|line| glyph_names(param, line).contains(&glyph))
}

/// `text` with `glyph` added or removed, as the picker of the glyph parameter `param` writes it. A pair starts as
/// `glyph=`; a line that only mentions the glyph among others (a Rename Glyphs line of several pairs) loses that part.
pub fn with_glyph(param: &str, text: &str, glyph: &str, on: bool) -> String {
    if mentions(param, text, glyph) == on {
        return text.to_string();
    }
    let single = catalog::lookup(param).is_some_and(|s| s.kind == catalog::ParamKind::String) && param != "Local Interpolation";
    if param == "Local Interpolation" {
        let (head, list) = text.split_once("include:").unwrap_or((text.trim_end().trim_end_matches(';'), ""));
        let mut names: Vec<&str> = list.split(',').map(str::trim).filter(|n| !n.is_empty() && *n != glyph).collect();
        if on {
            names.push(glyph);
        }
        let head = head.trim().trim_end_matches(';').trim_end();
        return format!("{head}; include: {}", names.join(", "));
    }
    if single {
        return if on { glyph.to_string() } else { String::new() };
    }
    if on {
        let entry = if matches!(param, "Rename Glyphs" | "Reencode Glyphs") { format!("{glyph}=") } else { glyph.to_string() };
        let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines.push(&entry);
        return lines.join("\n");
    }
    let keep = |line: &str| -> Option<String> {
        if !glyph_names(param, line).contains(&glyph) {
            return Some(line.to_string());
        }
        if param == "Reencode Glyphs" {
            return None;
        }
        let parts: Vec<&str> = line
            .split(|c| separates(param, c))
            .filter(|part| match param {
                "Rename Glyphs" => part.split_once('=').is_none_or(|(old, _)| old.trim() != glyph),
                _ => part.trim() != glyph,
            })
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    };
    text.lines().filter_map(keep).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::plist::Str;

    use super::*;

    #[test]
    fn unknown_names_are_found_in_each_form() {
        let mut font = Font::new("Names");
        for g in ["e", "g", "g.alt"] {
            if font.glyph(g).is_none() {
                font.add_glyph(g, Vec::new(), 500.0).unwrap();
            }
        }
        let text = |s: &str| Value::String(Str::new(s));
        let of = |param: &str, s: &str| unknown(&font, param, &text(s)).0;
        assert_eq!(of("Remove Glyphs", "e\nq.sc\n*.sc\ncategory=Mark"), ["q.sc"]);
        assert_eq!(of("Remove Glyphs", "e,g"), ["e,g"], "one name, as the export reads it");
        assert_eq!(of("Decompose Glyphs", "e,g q"), ["q"]);
        assert_eq!(of("Rename Glyphs", "g.alt=g, zz=e\nyy=new"), ["zz", "yy"], "the new name may be new");
        assert_eq!(of("Reencode Glyphs", "space.x=0020,00A0\ne="), ["space.x"]);
        assert_eq!(of("Local Interpolation", "95; include: e, o.x, g"), ["o.x"]);
        assert_eq!(of("Style Name as STAT entry", "wgth"), ["wgth"]);
        assert_eq!(of("Disable Masters", "Regular, Nowhere"), ["Nowhere"]);
        assert_eq!(of("Variation Font Origin", "Nowhere"), ["Nowhere"], "the older spelling names a master too");
        assert!(of("Filter", "Nothing;1").is_empty());
        let long: String = (0..20).map(|i| format!("x{i}\n")).collect();
        let (listed, count) = unknown(&font, "Keep Glyphs", &text(&long));
        assert_eq!((listed.len(), count), (MAX_LISTED, 20));
    }

    #[test]
    fn the_picker_adds_and_removes_a_glyph_in_each_form() {
        for (param, before, on, after) in [
            ("Keep Glyphs", "a\n*.sc", true, "a\n*.sc\ne"),
            ("Keep Glyphs", "a\ne\n*.sc", false, "a\n*.sc"),
            // A line of the export lists is one name, also with a comma: the list below names no glyph `e`.
            ("Remove Glyphs", "a,e", false, "a,e"),
            ("Remove Glyphs", "a,e", true, "a,e\ne"),
            ("Remove Glyphs", "a,e\ne", false, "a,e"),
            ("Decompose Glyphs", "a, e o", false, "a, o"),
            ("Disable autohinting for glyphs", "a e", false, "a"),
            ("Rename Glyphs", "a=b", true, "a=b\ne="),
            ("Rename Glyphs", "a=b, e=f", false, "a=b"),
            ("Reencode Glyphs", "e=0020,00A0\na=0041", false, "a=0041"),
            ("Local Interpolation", "95; include: o", true, "95; include: o, e"),
            ("Local Interpolation", "95", true, "95; include: e"),
            ("Local Interpolation", "95; include: e, o", false, "95; include: o"),
            ("Master Icon Glyph Name", "a", true, "e"),
        ] {
            assert_eq!(with_glyph(param, before, "e", on), after, "{param} {before}");
            assert_eq!(mentions(param, after, "e"), on, "{param} {after}");
        }
    }

    /// What the picker shows as ticked is what the list it stores holds: the export takes each item as one name.
    #[test]
    fn the_text_of_the_picker_is_stored_as_the_names_it_shows() {
        for (param, typed, stored) in [
            ("Decompose Glyphs", "a, e o\nu,,", &["a", "e", "o", "u"][..]),
            ("Disable autohinting for glyphs", "a e", &["a", "e"]),
            ("Remove Glyphs", "a,e\n o ", &["a,e", "o"]),
            ("Instance Preview", "a e\no", &["a e", "o"]),
        ] {
            let spec = catalog::lookup(param).unwrap();
            let value = crate::value::check(spec, &Value::String(Str::new(typed))).unwrap();
            assert_eq!(lines(&value).unwrap(), stored, "{param}");
            // Stored again as it stands, nothing changes.
            assert_eq!(crate::value::check(spec, &value).unwrap(), value, "{param}");
        }
        // A list from a file is names as they stand.
        let spec = catalog::lookup("Decompose Glyphs").unwrap();
        let list = Value::Array(glyphcraft_model::plist::Array { items: vec![Value::String(Str::new("a, e"))], ..Default::default() });
        assert_eq!(crate::value::check(spec, &list).unwrap(), list);
    }
}
