//! `hints.remove` on a source: the editor's hint commands, run on a document of its own, then
//! saved where the request says.

use std::path::Path;

use glyphcraft_hinting::settings::hint_masters;
use serde_json::{Map, Value, json};

use crate::cmd::file_io::{self, OutputRequest};
use crate::cmd::glyph_selector::{Lists, Roster, Rules, unknown_warnings};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Inserted between the input's name and its extension when no output is named.
const OUTPUT_SUFFIX: &str = ".dehinted";

pub(super) fn dehint(p: &Params<'_>, input: &Path, request: &OutputRequest, font_wide: bool) -> Result<Value> {
    crate::cmd::stamp::Stamp::refuse(p, "a source")?;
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
    if !request.in_place && output.extension().is_some_and(|e| e.eq_ignore_ascii_case("designspace")) {
        file_io::refuse_shared_ufos(input, &output)?;
    }
    if request.no_clobber && !request.in_place && output.exists() {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", output.display())));
    }

    let lists = Lists::read(p)?;
    let (order, locked, roster): (Vec<String>, Vec<String>, Roster) = {
        let font = session.font()?;
        (
            font.glyphs.iter().map(|g| g.name.clone()).collect(),
            font.glyphs.iter().filter(|g| g.info.locked).map(|g| g.name.clone()).collect(),
            Roster::of_source(font, &lists.all()).map_err(|e| p.bad(e))?,
        )
    };
    let chosen: Option<Vec<String>> = lists.choose(p, &roster, Rules::WARN.with_name_ranges(), |_| false)?.map(|picked| {
        warnings.extend(unknown_warnings(&picked.unknown));
        let mut names = roster.names_of(&picked.glyphs);
        // As without a selection, a locked glyph nobody named is left as it is.
        if lists.include.is_none() {
            names.retain(|n| !locked.contains(n));
        }
        names
    });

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
    // The hint masters of the other values of a discrete axis, each with the glyphs that have a
    // layer there: the command refuses a glyph without the layer it names.
    let others: Vec<(String, Vec<&String>)> = {
        let font = session.font()?;
        let mut others = Vec::new();
        for master in hint_masters(font).into_iter().skip(1) {
            let glyphs = tt_glyphs.iter().copied().filter(|n| font.glyph(n).is_some_and(|g| g.layer(&master).is_some())).collect();
            others.push((master, glyphs));
        }
        others
    };
    let mut tt = Vec::new();
    if !tt_glyphs.is_empty() {
        tt.push(session.execute("hint.tt.removeHints", &json!({"glyphs": tt_glyphs}))?);
    }
    for (master, glyphs) in others.into_iter().filter(|(_, glyphs)| !glyphs.is_empty()) {
        tt.push(session.execute("hint.tt.removeHints", &json!({"glyphs": glyphs, "layer": master}))?);
    }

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
        .chain(tt.iter().filter_map(|r| r.get("glyphs").and_then(Value::as_array)).flatten())
        .filter_map(|e| e.get("glyph").and_then(Value::as_str).or_else(|| e.as_str()))
        .collect();
    changed.sort_unstable();
    changed.dedup();
    // Locked glyphs are only left out when `glyphs` names none.
    let locked = if lists.include.is_some() { Vec::new() } else { locked };
    Ok(json!({
        "output": output.to_string_lossy(),
        "glyphsChanged": changed.len(),
        "layersCleared": ps.get("cleared").and_then(Value::as_array).map_or(0, Vec::len),
        "instructionsRemoved": tt.iter().filter_map(|r| r.get("removed").and_then(Value::as_u64)).fold(0, u64::saturating_add),
        "tablesRemoved": [],
        "locked": locked,
        "warnings": warnings,
    }))
}
