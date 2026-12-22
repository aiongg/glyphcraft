//! `hints.remove` on a source: the editor's hint commands, run on a document of its own, then
//! saved where the request says.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::{Map, Value, json};

use super::selector_items;
use crate::cmd::file_io::{self, OutputRequest};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Inserted between the input's name and its extension when no output is named.
const OUTPUT_SUFFIX: &str = ".dehinted";
/// Most selector entries that name nothing are reported one by one.
const MAX_SELECTOR_WARNINGS: usize = 20;

pub(super) fn dehint(p: &Params<'_>, input: &Path, request: &OutputRequest, font_wide: bool) -> Result<Value> {
    let mut session = Session::new();
    // The saved font keeps the glyph names the input gives.
    let mut open = Map::new();
    open.insert("path".into(), json!(input));
    open.insert("keepGlyphNames".into(), json!(true));
    if let Some(face) = p.get("face") {
        if !face.is_u64() {
            return Err(p.bad("`face` of a source is a number"));
        }
        open.insert("face".into(), face.clone());
    }
    let opened = session.execute("file.open", &Value::Object(open))?;
    if opened.get("viewOnly").and_then(Value::as_bool) == Some(true) {
        return Err(EngineError::Unsupported(format!("removing hints from {}: it is neither a font nor a source", input.display())));
    }
    let mut warnings = Vec::new();
    if font_wide {
        warnings.push("keepFontHints, hintingTables, keepFlex and gasp apply to compiled fonts; a source keeps its font-wide data".to_string());
    }
    let output = if request.in_place { input.to_path_buf() } else { file_io::output_path(input, request, OUTPUT_SUFFIX, None)? };
    // A designspace writes a UFO per master beside itself, under names that can be the input's.
    let designspace = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("designspace"));
    if !request.in_place && designspace(input) && designspace(&output) && output.parent() == input.parent() {
        return Err(p.bad("a designspace saved beside its input writes over the input's UFOs: give outputDir with another folder, or inPlace"));
    }
    if request.no_clobber && !request.in_place && output.exists() {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", output.display())));
    }

    let (order, unicodes, locked): (Vec<String>, Vec<Vec<u32>>, Vec<String>) = {
        let font = session.font()?;
        (
            font.glyphs.iter().map(|g| g.name.clone()).collect(),
            font.glyphs.iter().map(|g| g.unicodes.clone()).collect(),
            font.glyphs.iter().filter(|g| g.info.locked).map(|g| g.name.clone()).collect(),
        )
    };
    let include = selector_items(p, "glyphs")?;
    let exclude = selector_items(p, "excludeGlyphs")?;
    let chosen: Option<Vec<String>> = if include.is_none() && exclude.is_none() {
        None
    } else {
        let mut unknown = Vec::new();
        let mut set = match &include {
            Some(items) => resolve(items, &order, &unicodes, &mut unknown),
            None => (0..order.len()).collect(),
        };
        if let Some(items) = &exclude {
            for g in resolve(items, &order, &unicodes, &mut unknown) {
                set.remove(&g);
            }
        }
        let more = unknown.len().saturating_sub(MAX_SELECTOR_WARNINGS);
        warnings.extend(unknown.into_iter().take(MAX_SELECTOR_WARNINGS).map(|item| format!("`{item}` names no glyph of the font")));
        if more > 0 {
            warnings.push(format!("{more} more glyph selector entries name no glyph"));
        }
        Some(set.iter().filter_map(|i| order.get(*i).cloned()).collect())
    };

    // Without a selection, the PostScript command skips locked glyphs itself; a named locked
    // glyph is refused, as in the editor.
    let ps = match &chosen {
        Some(names) => session.execute("hint.ps.clearGlyphHints", &json!({"glyphs": names}))?,
        None => session.execute("hint.ps.clearGlyphHints", &json!({}))?,
    };
    let tt_glyphs: Vec<&String> = match &chosen {
        Some(names) => names.iter().collect(),
        None => order.iter().filter(|n| !locked.contains(n)).collect(),
    };
    let tt = if tt_glyphs.is_empty() { json!({}) } else { session.execute("hint.tt.removeHints", &json!({"glyphs": tt_glyphs}))? };

    if request.in_place {
        session.execute("file.save", &json!({}))?;
    } else {
        if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
            crate::format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
        }
        session.execute("file.saveAs", &json!({"path": output}))?;
    }

    let mut changed: Vec<&str> = ps
        .get("cleared")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(tt.get("glyphs").and_then(Value::as_array).into_iter().flatten())
        .filter_map(|e| e.get("glyph").and_then(Value::as_str).or_else(|| e.as_str()))
        .collect();
    changed.sort_unstable();
    changed.dedup();
    // Locked glyphs are only left out when no glyph was named.
    let locked = if chosen.is_some() { Vec::new() } else { locked };
    Ok(json!({
        "output": output.to_string_lossy(),
        "glyphsChanged": changed.len(),
        "layersCleared": ps.get("cleared").and_then(Value::as_array).map_or(0, Vec::len),
        "instructionsRemoved": tt.get("removed").and_then(Value::as_u64).unwrap_or(0),
        "tablesRemoved": [],
        "locked": locked,
        "warnings": warnings,
    }))
}

/// The positions in `order` the selector items name, as `autohint` reads them: a name, `*`, a
/// glyph index (`12`, `gid12`), `U+XXXX`, `/CID`, or a range of names or indexes (`a-b`,
/// `a..b`). Items that name nothing go to `unknown`.
fn resolve(items: &[String], order: &[String], unicodes: &[Vec<u32>], unknown: &mut Vec<String>) -> BTreeSet<usize> {
    let index: HashMap<&str, usize> = order.iter().enumerate().rev().map(|(i, n)| (n.as_str(), i)).collect();
    let one = |text: &str| -> Option<usize> {
        if let Some(&i) = index.get(text) {
            return Some(i);
        }
        if let Some(cid) = text.strip_prefix('/') {
            let n: u32 = cid.parse().ok()?;
            let name = if n == 0 { ".notdef".to_string() } else { format!("cid{n:05}") };
            return index.get(name.as_str()).copied();
        }
        text.strip_prefix("gid").unwrap_or(text).parse::<usize>().ok().filter(|&g| g < order.len())
    };
    let mut set = BTreeSet::new();
    for item in items {
        if item == "*" {
            set.extend(0..order.len());
        } else if let Some(hex) = item.strip_prefix("U+").or_else(|| item.strip_prefix("u+")) {
            let found = u32::from_str_radix(hex, 16).ok().and_then(|cp| unicodes.iter().position(|u| u.contains(&cp)));
            match found {
                Some(i) => {
                    set.insert(i);
                }
                None => unknown.push(item.clone()),
            }
        } else if let Some(i) = one(item) {
            set.insert(i);
        } else {
            match item.split_once("..").or_else(|| item.split_once('-')).and_then(|(a, b)| Some((one(a)?, one(b)?))) {
                Some((a, b)) if a <= b => set.extend(a..=b),
                _ => unknown.push(item.clone()),
            }
        }
    }
    set
}
