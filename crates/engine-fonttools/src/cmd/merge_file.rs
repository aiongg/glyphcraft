//! `font.merge` (M12.23; `glyphcraft_tables::merge`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web.
//!
//! Each `fonts` item is a path, or `{path, face?, map?, glyphs?, excludeGlyphs?, fd?,
//! excludeFd?}`: a compiled font, a Type 1 font or a bare CFF table. A map file or a glyph
//! selection turns the run into a glyph merge (only the listed glyphs, font-wide values from the
//! first font); without either, whole fonts are merged with their layout. `cidInfo`, numeric map
//! names or a CID-keyed first font make a CFF result CID-keyed. `importTtx` is compiled into the
//! result; `to` (or a font program as the first font) hands the result to the converter.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glyphcraft_tables::convert::{PsSource, read_postscript};
use glyphcraft_tables::merge::{
    Duplicates, LayoutMode, MapHeader, MergeOptions, glyph_font_dicts, merge_with_report, parse_cid_info, parse_glyph_map,
};
use glyphcraft_tables::reorder::glyph_names;
use glyphcraft_tables::sfnt::parse_tag;
use glyphcraft_tables::ttx::{ImportOptions, import_tree};
use glyphcraft_tables::{SfntFont, TableOrder, WriteOptions};
use serde_json::{Value, json};

use super::file_io::{self, OutputRequest};
use super::glyph_selector::{Lists, Roster, Rules};
use super::stamp::Stamp;
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.merge",
        "Merge Fonts",
        [],
        None,
        "{fonts: [{path: path, face?: int|name, map?: path, glyphs?: selector, excludeGlyphs?: selector, fd?: [int], excludeFd?: [int]}], output: path, layout?: \"merge\"|\"base\"|\"drop\", duplicates?: \"first\"|\"last\"|\"error\"|\"rename\", dropTables?: [tag], importTtx?: path, cidInfo?: path, hintDictFrom?: path, psName?: string, languageGroup?: 0|1, to?: \"ttf\"|\"otf\"|\"otf-cff2\"|\"cff\"|\"cff2\", timestamp?: \"keep\"|\"now\"|int, noClobber?: bool} → {output, bytes, glyphCount, glyphs: [{name, font, source}], conflicts, warnings: [string]}",
        always,
        merge_fonts
    )
    .files(const {
        &[
            FileParam::read("fonts"),
            FileParam::write("output"),
            FileParam::read("importTtx"),
            FileParam::read("cidInfo"),
            FileParam::read("hintDictFrom"),
        ]
    })
    .writes_files()]
}

/// The `to` values the result can be converted to.
const TARGETS: [&str; 5] = ["ttf", "otf", "otf-cff2", "cff", "cff2"];
/// Longest PostScript name.
const MAX_PS_NAME: usize = 127;
/// Most Font DICTs a CID-keyed CFF font has (an FDSelect entry is one byte).
const MAX_FONT_DICTS: usize = 256;

fn merge_fonts(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.merge", v)?;
    p.str("output")?;
    let request = OutputRequest::from_params(&p)?;
    let layout = p.opt_str("layout")?.map(LayoutMode::parse).transpose().map_err(|e| p.bad(e.to_string()))?;
    let duplicates = p.opt_str("duplicates")?.map(Duplicates::parse).transpose().map_err(|e| p.bad(e.to_string()))?;
    let drop_tables = match p.opt_strings("dropTables")? {
        None => Vec::new(),
        Some(tags) => tags.iter().map(|t| parse_tag(t)).collect::<std::result::Result<_, _>>().map_err(|e| p.bad(e.to_string()))?,
    };
    let ps_name = p.opt_str("psName")?.map(str::to_string);
    if ps_name.as_ref().is_some_and(|n| n.is_empty() || n.len() > MAX_PS_NAME || !n.bytes().all(|b| b.is_ascii_graphic())) {
        return Err(p.bad(format!("`psName` must be printable ASCII without spaces, at most {MAX_PS_NAME} bytes")));
    }
    let language_group = p.opt_int("languageGroup", 0, 1)?.and_then(|g| u8::try_from(g).ok());
    let to = p.opt_str("to")?;
    if let Some(t) = to
        && !TARGETS.contains(&t)
    {
        return Err(p.bad(format!("`to` must be one of {}, not `{t}`", TARGETS.join(", "))));
    }
    let cid_info = match p.opt_str("cidInfo")? {
        None => None,
        Some(path) => {
            let text = String::from_utf8(file_io::read_input(Path::new(path))?.bytes)
                .map_err(|_| p.bad(format!("the cidfontinfo file {path} is not UTF-8 text")))?;
            Some(parse_cid_info(&text).map_err(|e| p.bad(format!("{path}: {e}")))?)
        }
    };
    let mut notes: Vec<String> = Vec::new();
    let hint_dict_from = match p.opt_str("hintDictFrom")? {
        None => None,
        Some(path) => Some(read_font(Path::new(path), None, "the hint font", &mut notes)?.0),
    };
    let items = p.array("fonts")?;
    if items.len() > glyphcraft_tables::limits::MAX_MERGE_FONTS {
        return Err(p.bad(format!("`fonts` lists more than {} fonts", glyphcraft_tables::limits::MAX_MERGE_FONTS)));
    }

    let mut fonts: Vec<SfntFont> = Vec::with_capacity(items.len());
    let mut glyph_maps: Vec<Vec<(String, String)>> = Vec::with_capacity(items.len());
    let mut headers: Vec<MapHeader> = Vec::with_capacity(items.len());
    let mut first_program: Option<PsSource> = None;
    for (i, item) in items.iter().enumerate() {
        let read = read_item(&p, i, item, &mut notes)?;
        if i == 0 {
            first_program = read.program;
        }
        fonts.push(read.font);
        glyph_maps.push(read.map);
        headers.push(read.header);
    }
    if glyph_maps.iter().all(Vec::is_empty) {
        glyph_maps.clear();
    }
    let options = MergeOptions {
        glyph_maps,
        drop_tables,
        layout,
        duplicates,
        timestamp: Stamp::from_params(&p)?.time(),
        headers,
        cid_info,
        ps_name,
        language_group,
        hint_dict_from,
    };
    let result = merge_with_report(&fonts, &options)?;
    let mut font = result.font;
    if let Some(path) = p.opt_str("importTtx")? {
        let root = super::tables_import::read_dump(Path::new(path))?;
        font = import_tree(font, &root, &ImportOptions::default())?;
    }
    // A font program in, a font program out: Type 1 is read, not written, so it becomes CFF.
    let target = to.or(first_program.map(|_| "cff"));
    if to.is_none() && first_program == Some(PsSource::Type1) {
        notes.push("the first font is a Type 1 font, which is read, not written: the result is a bare CFF font program".into());
    }
    let first_input = item_path(&p, items.first().unwrap_or(&Value::Null))?;
    let (mut bytes, left_behind) = match target {
        Some(t) => super::convert_file::convert_to(&font, t)?,
        None => (glyphcraft_tables::write(&font, &WriteOptions { order: TableOrder::Recommended })?, Vec::new()),
    };
    let mut extension = target.map(|t| match t {
        "ttf" => "ttf",
        "cff" => "cff",
        "cff2" => "cff2",
        _ => "otf",
    });
    if target.is_none() {
        let first = file_io::read_input(&first_input)?;
        file_io::check_in_place(&first, &request)?;
        extension = file_io::plain_extension(first.kind, font.is_cff());
        bytes = file_io::in_container(&first, &request, bytes)?;
    }
    let path = file_io::output_path(&first_input, &request, ".merged", extension)?;
    let target = file_io::resolved(&path);
    for item in items.iter().skip(1) {
        if file_io::resolved(&item_path(&p, item)?) == target {
            return Err(EngineError::Io(format!("the output {} would replace one of the merged fonts: give another output", path.display())));
        }
    }
    for item in items {
        if item.get("map").and_then(Value::as_str).is_some_and(|map| file_io::resolved(Path::new(map)) == target) {
            return Err(p.bad(format!("the output {} is the `map` file of one of the fonts", path.display())));
        }
    }
    for key in ["importTtx", "cidInfo", "hintDictFrom"] {
        if p.opt_str(key)?.is_some_and(|input| file_io::resolved(Path::new(input)) == target) {
            return Err(p.bad(format!("the output {} is the `{key}` file", path.display())));
        }
    }
    file_io::write_output(&path, &bytes, &request)?;
    let mut warnings = notes;
    warnings.extend(result.warnings);
    warnings.extend(left_behind);
    Ok(json!({
        "output": path.display().to_string(),
        "bytes": bytes.len(),
        "glyphCount": result.glyphs.len(),
        "glyphs": result.glyphs.iter().map(|g| json!({"name": g.name, "font": g.font, "source": g.source})).collect::<Vec<_>>(),
        "conflicts": result.conflicts,
        "warnings": warnings,
    }))
}

fn item_path(p: &Params<'_>, item: &Value) -> Result<PathBuf> {
    match item {
        Value::String(s) => Ok(PathBuf::from(s)),
        Value::Object(o) => o.get("path").and_then(Value::as_str).map(PathBuf::from).ok_or_else(|| p.bad("each `fonts` item needs a `path`")),
        _ => Err(p.bad("each `fonts` item is a path or {path, …}")),
    }
}

/// A compiled font (face `face` of a collection), or a Type 1 font or bare CFF table wrapped in
/// an sfnt, with the kind of font program it was.
fn read_font(path: &Path, face: Option<&Params<'_>>, what: &str, notes: &mut Vec<String>) -> Result<(SfntFont, Option<PsSource>)> {
    let file = file_io::read_input(path)?;
    if file.kind.is_font() {
        let index = match face {
            Some(p) => super::dehint::face_index(p, &file.bytes)?,
            None => 0,
        };
        return Ok((crate::cmd::file_io::input_font(&file.bytes, index)?, None));
    }
    let Some(program) = PsSource::sniff(&file.bytes) else {
        return Err(EngineError::Input(format!("cannot merge {}: give compiled fonts, Type 1 fonts or bare CFF tables", path.display())));
    };
    if face.is_some_and(|p| p.get("face").is_some()) {
        return Err(EngineError::Unsupported(format!("`face` ({what}): {} holds one font", path.display())));
    }
    let input = read_postscript(&file.bytes).map_err(file_io::input_error)?;
    notes.extend(input.notes.iter().map(|n| format!("{what}: {n}")));
    Ok((input.font, Some(program)))
}

/// One `fonts` item read.
struct Item {
    font: SfntFont,
    /// Empty: every glyph under its own name.
    map: Vec<(String, String)>,
    header: MapHeader,
    /// The kind of font program, for a Type 1 font or bare CFF table.
    program: Option<PsSource>,
}

/// One input font with its glyph map and map header.
fn read_item(p: &Params<'_>, index: usize, item: &Value, notes: &mut Vec<String>) -> Result<Item> {
    let path = item_path(p, item)?;
    let empty = Value::Null;
    let item_params = Params::new("font.merge", if item.is_object() { item } else { &empty })?;
    let (font, program) = read_font(&path, Some(&item_params), &format!("font {}", index + 1), notes)?;
    let names = glyph_names(&font)?;
    let font_dicts = glyph_font_dicts(&font)?;
    // A CID-keyed font's glyphs are also found by their CIDs.
    let mut places: HashMap<&str, usize> = HashMap::with_capacity(names.len());
    for (at, name) in names.iter().enumerate() {
        places.entry(name.as_str()).or_insert(at);
    }
    let find = |name: &str| -> Option<usize> {
        places.get(name).copied().or_else(|| {
            let cid = name.parse::<u16>().ok().filter(|_| font_dicts.is_some())?;
            let canonical = if cid == 0 { ".notdef".to_string() } else { format!("cid{cid:05}") };
            places.get(canonical.as_str()).copied()
        })
    };

    let mut map: Vec<(String, String)> = Vec::new();
    let mut header = MapHeader::default();
    if let Some(map_path) = item_params.opt_str("map")? {
        let text = file_io::read_input(&PathBuf::from(map_path))?;
        let text = String::from_utf8(text.bytes).map_err(|_| p.bad(format!("the glyph map {map_path} is not UTF-8 text")))?;
        let parsed = parse_glyph_map(&text).map_err(|e| p.bad(format!("{map_path}: {e}")))?;
        header = MapHeader { ps_name: parsed.ps_name, language_group: parsed.language_group };
        map = parsed.entries;
    }
    let lists = Lists::read(&item_params)?;
    let fd = font_dict_list(&item_params, "fd")?;
    let exclude_fd = font_dict_list(&item_params, "excludeFd")?;
    if lists.is_none() && fd.is_none() && exclude_fd.is_none() {
        return Ok(Item { font, map, header, program });
    }
    let roster = Roster::of_sfnt(names.clone(), &font, &lists.all())?;
    let mut chosen = match lists.choose(&item_params, &roster, Rules::REFUSE, |_| false).map_err(|e| of_font(p, index, e))? {
        Some(picked) => (0..names.len()).map(|g| picked.glyphs.contains(&g)).collect(),
        None => vec![true; names.len()],
    };
    if fd.is_some() || exclude_fd.is_some() {
        let Some(dicts) = &font_dicts else {
            return Err(p.bad(format!("font {}: `fd` and `excludeFd` select Font DICTs of a CID-keyed font; this font is name-keyed", index + 1)));
        };
        for (c, d) in chosen.iter_mut().zip(dicts) {
            let d = u64::from(*d);
            *c &= fd.as_ref().is_none_or(|list| list.contains(&d)) && !exclude_fd.as_ref().is_some_and(|list| list.contains(&d));
        }
    }
    let is_chosen = |name: &str| find(name).and_then(|g| chosen.get(g).copied()).unwrap_or(false);
    if map.is_empty() {
        map = names.iter().filter(|n| is_chosen(n)).map(|n| (n.clone(), n.clone())).collect();
    } else {
        map.retain(|(_, source)| is_chosen(source));
    }
    if map.is_empty() {
        return Err(p.bad(format!("font {}: the selection takes no glyph", index + 1)));
    }
    Ok(Item { font, map, header, program })
}

/// A list of Font DICT indices.
fn font_dict_list(p: &Params<'_>, key: &str) -> Result<Option<Vec<u64>>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) => {
            if a.len() > MAX_FONT_DICTS {
                return Err(p.bad(format!("`{key}` lists more than {MAX_FONT_DICTS} Font DICTs")));
            }
            a.iter().map(|v| v.as_u64().ok_or_else(|| p.bad(format!("`{key}` items must be Font DICT numbers")))).collect::<Result<_>>().map(Some)
        }
        Some(_) => Err(p.bad(format!("`{key}` must be a list of Font DICT numbers"))),
    }
}

/// A refused glyph list, saying which font it belongs to.
fn of_font(p: &Params<'_>, index: usize, e: EngineError) -> EngineError {
    match e {
        EngineError::BadParams { message, .. } => p.bad(format!("font {}: {message}", index + 1)),
        other => other,
    }
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;
    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_engine::Session;
    use glyphcraft_model::{Font, Path, Shape};

    fn font_bytes(family: &str, glyphs: &[(&str, u32, f64)]) -> Vec<u8> {
        flavoured_bytes(family, glyphs, Flavour::TrueType)
    }

    fn flavoured_bytes(family: &str, glyphs: &[(&str, u32, f64)], flavour: Flavour) -> Vec<u8> {
        let mut f = Font::new(family);
        for (name, cp, width) in glyphs {
            if f.glyph(name).is_none() {
                f.add_glyph(name, vec![*cp], *width).unwrap();
            }
            let mut g = f.glyph_mut(name).unwrap();
            g.layers[0].width = *width;
            g.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 200.0, 700.0)));
        }
        compile(&f, &f.default_target().unwrap(), flavour, &Options::default()).unwrap().bytes
    }

    #[test]
    fn font_merge_writes_one_font_and_leaves_the_inputs() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("A.ttf"), dir.join("B.ttf"));
        let (bytes_a, bytes_b) = (font_bytes("Merge A", &[("A", 0x41, 600.0)]), font_bytes("Merge B", &[("B", 0x42, 500.0)]));
        std::fs::write(&a, &bytes_a).unwrap();
        std::fs::write(&b, &bytes_b).unwrap();
        let out = dir.join("AB.ttf");

        let mut session = Session::new();
        let result = session
            .execute("font.merge", &json!({"fonts": [a.display().to_string(), b.display().to_string()], "output": out.display().to_string()}))
            .unwrap();
        assert_eq!(result["output"], json!(out.display().to_string()));
        let names: Vec<&str> = result["glyphs"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"A") && names.contains(&"B") && names.contains(&".notdef.1"), "{names:?}");
        let merged = glyphcraft_tables::read(&std::fs::read(&out).unwrap(), 0).unwrap();
        assert_eq!(glyph_names(&merged).unwrap().len(), names.len());
        assert_eq!(std::fs::read(&a).unwrap(), bytes_a, "the inputs are never changed");
        // Any of the merged fonts is an input, not only the first.
        let over = json!({"fonts": [a.display().to_string(), b.display().to_string()], "output": b.display().to_string()});
        assert!(session.execute("font.merge", &over).is_err());
        assert_eq!(std::fs::read(&b).unwrap(), bytes_b);

        // A map file selects and renames; .notdef comes from the first font, which has no map.
        let map = dir.join("b.map");
        std::fs::write(&map, "mergefonts\nB.alt B\n").unwrap();
        let out2 = dir.join("AB2.ttf");
        let result = session
            .execute(
                "font.merge",
                &json!({"fonts": [a.display().to_string(), {"path": b.display().to_string(), "map": map.display().to_string()}], "output": out2.display().to_string()}),
            )
            .unwrap();
        assert_eq!(result["glyphs"].as_array().unwrap().last().unwrap()["name"], json!("B.alt"));

        let e = session
            .execute(
                "font.merge",
                &json!({"fonts": [a.display().to_string(), b.display().to_string()], "output": out.display().to_string(), "psName": "X-Regular"}),
            )
            .unwrap_err();
        assert!(e.to_string().contains("CFF"), "{e}");
        let e = session
            .execute(
                "font.merge",
                &json!({"fonts": [a.display().to_string(), b.display().to_string()], "output": out.display().to_string(), "layout": "all"}),
            )
            .unwrap_err();
        assert!(e.to_string().contains("layout"), "{e}");
        let e = session
            .execute("font.merge", &json!({"fonts": [{"path": b.display().to_string(), "glyphs": "nosuch"}], "output": out.display().to_string()}))
            .unwrap_err();
        assert!(e.to_string().contains("nosuch"), "{e}");
        // The output may not replace a font that is merged, whichever place it has in the list.
        let e = session
            .execute("font.merge", &json!({"fonts": [a.display().to_string(), b.display().to_string()], "output": b.display().to_string()}))
            .unwrap_err();
        assert!(e.to_string().contains("one of the merged fonts"), "{e}");
        assert_eq!(std::fs::read(&b).unwrap(), bytes_b, "the inputs are never changed");
        // Nor a map file, of the first font or a later one, however the output spells its place.
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let mut outputs = vec![map.clone(), dir.join("sub/../b.map")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&dir, dir.join("sub/link")).unwrap();
            outputs.push(dir.join("sub/link/b.map"));
        }
        for over in outputs {
            let first = json!([{"path": b, "map": map}, a]);
            for (at, fonts) in [first, json!([a, {"path": b, "map": map}])].into_iter().enumerate() {
                std::fs::write(&map, if at == 0 { "mergefonts\n.notdef .notdef\nB.alt B\n" } else { "mergefonts\nB.alt B\n" }).unwrap();
                let held = std::fs::read(&map).unwrap();
                let e = session.execute("font.merge", &json!({"fonts": fonts, "output": over})).unwrap_err().to_string();
                assert!(e.contains("`map` file"), "{at} {}: {e}", over.display());
                assert_eq!(std::fs::read(&map).unwrap(), held);
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cff_fonts_merge_into_a_cid_keyed_font_program() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-merge-cid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("A.otf"), dir.join("B.otf"));
        std::fs::write(&a, flavoured_bytes("Cid A", &[("A", 0x41, 600.0)], Flavour::Cff)).unwrap();
        std::fs::write(&b, flavoured_bytes("Cid B", &[("B", 0x42, 500.0)], Flavour::Cff)).unwrap();
        let (map_a, map_b, info) = (dir.join("a.map"), dir.join("b.map"), dir.join("cidfontinfo"));
        std::fs::write(&map_a, "mergefonts\n0 .notdef\n1 A\n").unwrap();
        std::fs::write(&map_b, "mergefonts PartB 1\n2 B\n").unwrap();
        std::fs::write(
            &info,
            "FontName (Merged-CID)\nFullName (Merged CID)\nFamilyName (Merged)\nWeight (Regular)\nversion (1.000)\n\
             Registry (Adobe)\nOrdering (Identity)\nSupplement 0\nAdobeCopyright (Nobody)\n",
        )
        .unwrap();
        let out = dir.join("merged.cff");
        let mut session = Session::new();
        let result = session
            .execute(
                "font.merge",
                &json!({
                    "fonts": [{"path": a.display().to_string(), "map": map_a.display().to_string()}, {"path": b.display().to_string(), "map": map_b.display().to_string()}],
                    "output": out.display().to_string(),
                    "cidInfo": info.display().to_string(),
                    "to": "cff",
                }),
            )
            .unwrap();
        assert_eq!(result["glyphCount"], json!(3));
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(bytes.first(), Some(&1), "a bare CFF table (major version 1)");
        assert!(bytes.windows(b"PartB".len()).any(|w| w == b"PartB"), "the second map's header names its Font DICT");

        // fd selects Font DICTs of a CID-keyed font only.
        let e = session
            .execute(
                "font.merge",
                &json!({"fonts": [{"path": a.display().to_string(), "fd": [0]}], "output": dir.join("x.otf").display().to_string()}),
            )
            .unwrap_err();
        assert!(e.to_string().contains("name-keyed"), "{e}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
