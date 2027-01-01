//! Which kind of data clipboard text holds (`edit.classifyClipboard`), and which command a paste of it runs from where
//! the person pasted (`edit.pasteTarget`). Ported from the window's `app/clipboard.rs` (`paste_msg` and the `holds_*`
//! tests), which keeps its copy until the new UI replaces it. Reading the system clipboard, its PDF flavour and the
//! keyboard focus stay with the host.

use serde_json::{Map, Value, json};

use super::node::TOGETHER;
use super::*;
use crate::params::Params;
use glyphcraft_model::Font;

/// Largest clipboard text the routing reads, as the window reads it.
const MAX_PASTE_BYTES: usize = 16 * 1024 * 1024;
/// Most entries a glyph or point list may hold.
const MAX_LIST: usize = glyphcraft_model::MAX_GLYPHS;

/// The `format` of a copied kerning group: `{format, side: "left"|"right"|"top"|"bottom", name}`.
pub const KERNING_GROUP_FORMAT: &str = "glyphcraft-kerning-group";
/// The `format` of another app's PDF: `{format, pdf: base64}`, as a host puts it in the place of a clipboard without text.
pub const PDF_FORMAT: &str = "glyphcraft-pdf";

/// The kinds of clipboard text, in the order they are recognised.
const FLAVOURS: &[&str] = &[
    "glyphs",
    "corners",
    "attachments",
    "notes",
    "picture",
    "attributes",
    "drawing",
    "infoRows",
    "featureEntries",
    "kerningGroup",
    "pdf",
    "kerningPairs",
    "glif",
    "svg",
    "json",
    "glyphsDict",
    "text",
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "edit.classifyClipboard",
            "Classify Clipboard Text",
            [],
            None,
            "{text: string} → {flavour: \"glyphs\" | \"corners\" | \"attachments\" | \"notes\" | \"picture\" | \"attributes\" | \"drawing\" | \"infoRows\" | \"featureEntries\" | \"kerningGroup\" | \"pdf\" | \"kerningPairs\" | \"glif\" | \"svg\" | \"json\" | \"glyphsDict\" | \"text\"}: what clipboard text holds, tested in that order: copied glyphs (Copy in Font View, or in Edit View with nothing selected in the glyph), copied corner components, copied caps, segment components or brushes, copied notes, a copied picture, copied attributes, a copied drawing, Font Info rows (ours or the reference app's property list), feature entries, a kerning group, a PDF a host wrapped, kerning pairs (kerning text), a GLIF document, an SVG document, other JSON, .glyphs text, or plain text",
            always,
            classify_clipboard
        ),
        cmd!(
            query "edit.pasteTarget",
            "Get Paste Target",
            [],
            None,
            "{text?: string (the clipboard text; the reply's params carry it), flavour?: name (what `edit.classifyClipboard` says; default: from text), front: \"fontView\" | \"canvas\" | \"fontInfo\" | \"features\" | \"kerning\" | \"project\" (where the paste goes: Font View, the edited glyph, a Font Info tab with rows, the Features sidebar, the Kerning window, a project's instance list), special?: bool (Paste Special), attributes?: bool (Paste Attributes), glyphs?: [name] (the glyphs selected in Font View), editedGlyph?: name, master?: id (the current master, or the master of the layer the canvas shows), targets?: object (the canvas targets: glyph, layer, side, shapes…, as commands.resolveTargets gives them), points?: [[shape, node]] (the selected nodes), infoTarget?: {scope, targets?} (the shown Font Info tab), direction?: \"ltr\" | \"rtl\" | \"vertical\" (the Kerning window's), project?: id} → {command, params, readsPdf?: bool} | {dialog, params} | {refused: text} | {pick: [name], missing: text, add: text}: the command a paste runs, or in Font View for plain text the glyphs of its letters to select, the characters without a glyph and what glyph.addGlyphs takes to add them. A drawing with glyphs selected in Font View goes into each of them on `master` (command.batch of edit.paste). A copied kerning group puts the selected or edited glyphs into it (kerning.setLeftGroup and the like). A wrapped PDF is pasted as `pdf`. Features: font.features.pasteEntries; Font Info rows: font.info.pasteRows; the Kerning window: the paste-kerning dialog; a project: window.project.paste; Paste Attributes: edit.pasteAttributes on the canvas targets; Paste Special: its dialog with the glyphs to paste over, copied glyphs only, and in the mode selected when one copied glyph goes over one other; Font View: edit.paste of copied glyphs into the font; the canvas: edit.paste into the edited glyph, with the selected nodes for copied corner components and attachments and the drawing of a single copied glyph (`intoGlyph`), and `readsPdf` when the text is not something edit.paste reads, so a host that has the clipboard's PDF pastes that instead",
            always,
            paste_target
        ),
    ]
}

/// What clipboard text holds; one of [`FLAVOURS`].
pub fn flavour_of(text: &str) -> &'static str {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    let object = t.starts_with('{');
    if super::glyph_set::looks_like_glyphs(t) {
        "glyphs"
    } else if object && t.contains(super::corner::CORNERS_FORMAT) {
        "corners"
    } else if object && t.contains(super::attach_clipboard::ATTACHMENTS_FORMAT) {
        "attachments"
    } else if let Some(thing) = super::thing_clipboard::holds(t) {
        thing
    } else if object && t.contains(KERNING_GROUP_FORMAT) {
        "kerningGroup"
    } else if object && t.contains(PDF_FORMAT) {
        "pdf"
    } else if object && t.contains(super::attributes_clipboard::ATTRIBUTES_FORMAT) {
        "attributes"
    } else if glyphcraft_io_svg::clipboard::looks_like_fragment(t) {
        "drawing"
    } else if holds_info_rows(t) {
        "infoRows"
    } else if t.starts_with(super::features_entries::MARKER) {
        "featureEntries"
    } else if holds_kerning_pairs(t) {
        "kerningPairs"
    } else if super::clipboard::looks_like_glif(t) {
        "glif"
    } else if glyphcraft_io_svg::looks_like_svg(t) {
        "svg"
    } else if object && serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object()) {
        "json"
    } else if super::clipboard::looks_like_glyphs_text(t) {
        "glyphsDict"
    } else {
        "text"
    }
}

/// Font Info rows: ours, or the property list the reference app copies.
fn holds_info_rows(t: &str) -> bool {
    let ours = t.starts_with("{\"") && t.contains("glyphcraftRows");
    (ours || t.starts_with('(')) && glyphcraft_fontinfo::rows::from_text(t).is_ok_and(|rows| !rows.is_empty())
}

/// Kerning text: its header line, or tab-separated lines that read as at least one pair.
fn holds_kerning_pairs(t: &str) -> bool {
    use glyphcraft_spacing::kerning_text;
    t.starts_with("kerning-text\t") || (t.contains('\t') && kerning_text::read(t).is_ok_and(|doc| !doc.pairs.is_empty()))
}

/// Whether a paste into a glyph takes the text rather than the clipboard's PDF: everything but plain text and the
/// kinds only lists read.
fn pasteable(flavour: &str) -> bool {
    !matches!(flavour, "text" | "featureEntries" | "kerningPairs" | "infoRows" | "kerningGroup")
}

fn classify_clipboard(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.classifyClipboard", v)?;
    let text = p.str("text")?;
    if text.len() > MAX_PASTE_BYTES {
        return Err(p.bad(format!("`text` is {} bytes; at most {} MiB are read", text.len(), MAX_PASTE_BYTES >> 20)));
    }
    Ok(json!({ "flavour": flavour_of(text) }))
}

/// A list parameter copied as it is, capped.
fn list(p: &Params, key: &str) -> Result<Option<Vec<Value>>> {
    match p.opt_array(key)? {
        Some(a) if a.len() > MAX_LIST => Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_LIST} are allowed", a.len()))),
        Some(a) => Ok(Some(a.clone())),
        None => Ok(None),
    }
}

fn run(command: &str, params: Map<String, Value>) -> Value {
    json!({ "command": command, "params": params })
}

fn refused(text: impl Into<String>) -> Value {
    json!({ "refused": text.into() })
}

/// The command that puts the chosen glyphs into the copied group.
fn paste_group(text: &str, glyphs: Vec<Value>) -> Value {
    let copied: Value = serde_json::from_str(text).unwrap_or_default();
    let command = match copied["side"].as_str() {
        Some("left") => "kerning.setLeftGroup",
        Some("right") => "kerning.setRightGroup",
        Some("top") => "kerning.setTopGroup",
        Some("bottom") => "kerning.setBottomGroup",
        _ => return refused("Paste: the clipboard's kerning group cannot be read"),
    };
    let Some(group) = copied["name"].as_str() else { return refused("Paste: the clipboard's kerning group cannot be read") };
    if glyphs.is_empty() {
        return refused("Paste: select a glyph first");
    }
    let mut m = Map::new();
    m.insert("glyphs".into(), Value::Array(glyphs));
    m.insert("group".into(), json!(group));
    run(command, m)
}

/// Whether the copied glyphs in `text` are a single one and it goes over a single other glyph: Paste Special then begins with
/// Selected Glyphs, since the one of the same name is not meant.
pub fn over_another(text: &str, targets: &[String]) -> bool {
    let [target] = targets else { return false };
    matches!(super::glyph_set::copied_names(text).as_slice(), [copied] if copied != target)
}

/// Most bytes of clipboard text times the glyphs one paste hands it to.
const MAX_SPREAD_BYTES: usize = 256 * 1024 * 1024;

/// What letters of a line stand for in Glyphs: the glyphs of the font, and the characters it has none for. `/name` is a glyph
/// by its name.
fn letters_in(font: &Font, text: &str) -> (Vec<String>, Vec<char>) {
    let by_code: std::collections::HashMap<u32, &str> =
        font.glyphs.iter().flat_map(|glyph| glyph.unicodes.iter().map(|code| (*code, glyph.name.as_str()))).collect();
    let (mut names, mut missing) = (Vec::new(), Vec::new());
    let mut seen = std::collections::HashSet::new();
    for (at, part) in text.split('/').enumerate() {
        let mut rest = part;
        if at > 0 {
            let end = part.find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(part.len());
            let (name, after) = part.split_at_checked(end).unwrap_or((part, ""));
            if let Some(glyph) = font.glyph(name) {
                if seen.insert(glyph.name.to_string()) {
                    names.push(glyph.name.to_string());
                }
                rest = after.strip_prefix(' ').unwrap_or(after);
            }
        }
        for character in rest.chars().filter(|c| !(c.is_whitespace() || c.is_control())) {
            match by_code.get(&u32::from(character)) {
                Some(name) if seen.insert((*name).to_owned()) => names.push((*name).to_owned()),
                Some(_) => {}
                None if !missing.contains(&character) && missing.len() < MAX_MISSING => missing.push(character),
                None => {}
            }
        }
    }
    (names, missing)
}

/// Most characters without a glyph that one paste of letters offers to add.
const MAX_MISSING: usize = 100;

fn paste_target(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.pasteTarget", v)?;
    let text = p.opt_str("text")?;
    if let Some(text) = text {
        if text.len() > MAX_PASTE_BYTES {
            return Ok(refused(format!("Paste: the clipboard's text is larger than {} MiB", MAX_PASTE_BYTES >> 20)));
        }
        if text.trim().is_empty() {
            return Ok(refused("Paste: the clipboard holds no text"));
        }
    }
    let flavour = match (p.opt_str("flavour")?, text) {
        (Some(f), _) => FLAVOURS.iter().copied().find(|x| *x == f).ok_or_else(|| p.bad(format!("there is no clipboard flavour `{f}`")))?,
        (None, Some(text)) => flavour_of(text),
        (None, None) => return Err(p.bad("give the clipboard `text` or its `flavour`")),
    };
    let front = p.str("front")?;
    if !["fontView", "canvas", "fontInfo", "features", "kerning", "project"].contains(&front) {
        return Err(p.bad(format!("`front` is fontView, canvas, fontInfo, features, kerning or project, not `{front}`")));
    }
    let special = p.bool_or("special", false)?;
    let attributes = p.bool_or("attributes", false)?;
    let glyphs = list(&p, "glyphs")?.unwrap_or_default();
    let points = list(&p, "points")?.unwrap_or_default();
    let edited = p.opt_str("editedGlyph")?;
    let master = p.opt_str("master")?;
    let targets = p.opt_object("targets")?;
    let with_text = |mut m: Map<String, Value>| {
        if let Some(text) = text {
            m.insert("text".into(), json!(text));
        }
        m
    };

    match front {
        "features" => return Ok(run("font.features.pasteEntries", with_text(Map::new()))),
        "project" => {
            let mut m = Map::new();
            if let Some(project) = p.get("project") {
                m.insert("project".into(), project.clone());
            }
            return Ok(run("window.project.paste", with_text(m)));
        }
        "kerning" => {
            let mut m = Map::new();
            m.insert("direction".into(), json!(p.opt_str("direction")?.unwrap_or("ltr")));
            if let Some(master) = master {
                m.insert("master".into(), json!(master));
            }
            return Ok(json!({"dialog": "dialog.pasteKerningConflict", "params": with_text(m)}));
        }
        _ => {}
    }
    // Font Info rows go into the shown tab's rows, from the tab itself or from a plain Paste while it shows.
    if let Some(info) = p.opt_object("infoTarget")?
        && (front == "fontInfo" || (!special && !attributes && flavour == "infoRows"))
    {
        return Ok(run("font.info.pasteRows", with_text(info.clone())));
    }
    if front == "fontInfo" {
        return Ok(refused("Paste: the shown Font Info tab has no rows"));
    }
    let font_view = front == "fontView";
    let chosen = if font_view { !glyphs.is_empty() } else { edited.is_some() };
    if attributes {
        if font_view || !chosen {
            return Ok(refused("Paste Attributes: select a glyph first"));
        }
        let mut m = targets.cloned().unwrap_or_default();
        if let Some(glyph) = edited {
            m.entry("glyph").or_insert_with(|| json!(glyph));
        }
        return Ok(run("edit.pasteAttributes", with_text(m)));
    }
    // A color drawing with glyphs chosen in Font View goes into each of them; Paste Special asks what of it.
    if font_view
        && chosen
        && flavour == "drawing"
        && let Some(text) = text
        && super::clipboard_color::holds(text)
    {
        let mut m = Map::new();
        m.insert("glyphs".into(), Value::Array(glyphs));
        if special {
            m.insert("text".into(), json!(text));
            return Ok(json!({"dialog": "dialog.pasteSpecial", "params": m}));
        }
        m.insert("json".into(), json!(text));
        return Ok(run("edit.pasteColorDrawing", m));
    }
    if special {
        if flavour != "glyphs" {
            return Ok(refused("Paste Special: the clipboard holds no copied glyphs"));
        }
        // With no glyph chosen the copied glyphs go over the glyphs of their names.
        let over: Vec<Value> = match (font_view, edited) {
            (true, _) => glyphs,
            (false, Some(glyph)) => vec![json!(glyph)],
            (false, None) => Vec::new(),
        };
        let mut m = Map::new();
        let names: Vec<String> = over.iter().filter_map(Value::as_str).map(str::to_string).collect();
        if text.is_some_and(|text| over_another(text, &names)) {
            m.insert("mode".into(), json!("selected"));
        }
        if !over.is_empty() {
            m.insert("targets".into(), Value::Array(over));
        }
        if let Some(master) = master {
            m.insert("master".into(), json!(master));
        }
        return Ok(json!({"dialog": "dialog.pasteSpecial", "params": with_text(m)}));
    }
    if font_view && flavour == "glyphs" {
        return Ok(run("edit.paste", with_text(Map::new())));
    }
    if flavour == "kerningGroup"
        && let Some(text) = text
    {
        let chosen = if font_view { glyphs } else { edited.map(|glyph| vec![json!(glyph)]).unwrap_or_default() };
        return Ok(paste_group(text, chosen));
    }
    // A drawing app's PDF goes where its shapes would.
    let pdf = (flavour == "pdf")
        .then(|| text.and_then(|text| serde_json::from_str::<Value>(text).ok()).and_then(|copied| copied["pdf"].as_str().map(str::to_owned)))
        .flatten();
    let with_text = |mut m: Map<String, Value>| match &pdf {
        Some(pdf) => {
            m.insert("pdf".into(), json!(pdf));
            m
        }
        None => with_text(m),
    };
    // Letters copied in a line select their glyphs.
    if font_view
        && flavour == "text"
        && let Some(text) = text
    {
        let (names, missing) = letters_in(s.font()?, text);
        let codes: Vec<String> =
            missing.iter().map(|c| u32::from(*c)).map(|c| if c <= 0xFFFF { format!("uni{c:04X}") } else { format!("u{c:X}") }).collect();
        let missing: Vec<String> = missing.iter().map(char::to_string).collect();
        return Ok(json!({"pick": names, "missing": missing.join(" "), "add": codes.join(" ")}));
    }
    // A drawing goes into every chosen glyph, on the master in view.
    if font_view && chosen && matches!(flavour, "drawing" | "svg" | "pdf" | "glif" | "glyphsDict") {
        let spread = text.map_or(0, str::len).saturating_mul(glyphs.len());
        if spread > MAX_SPREAD_BYTES {
            return Ok(refused("Paste: the drawing is too large for so many glyphs at once"));
        }
        let font = s.font()?;
        let steps: Vec<Value> = glyphs
            .iter()
            .map(|glyph| {
                let mut m = Map::new();
                m.insert("glyph".into(), glyph.clone());
                if let Some(master) = master.filter(|id| font.master(id).is_ok()) {
                    m.insert("layer".into(), json!(master));
                }
                run("edit.paste", with_text(m))
            })
            .collect();
        let mut m = Map::new();
        m.insert("label".into(), json!("Paste"));
        m.insert("steps".into(), Value::Array(steps));
        return Ok(run("command.batch", m));
    }
    if font_view && chosen {
        return Ok(refused("Paste: these can't go into the selected glyphs"));
    }
    let Some(glyph) = edited.filter(|_| !font_view) else { return Ok(refused("Paste: select a glyph first")) };
    let mut m = targets.cloned().unwrap_or_default();
    m.entry("glyph").or_insert_with(|| json!(glyph));
    if matches!(flavour, "corners" | "attachments") && !points.is_empty() {
        m.insert("points".into(), Value::Array(points));
        // What hangs on nodes hangs on them in every master.
        m.insert("matchLayers".into(), json!(TOGETHER));
    }
    if flavour == "glyphs" {
        m.insert("intoGlyph".into(), json!(true));
    }
    let mut reply = run("edit.paste", with_text(m));
    if !pasteable(flavour)
        && let Some(r) = reply.as_object_mut()
    {
        r.insert("readsPdf".into(), json!(true));
    }
    Ok(reply)
}
