//! The print preset of `font.proof` and the styles it can show (`font.proofStyles`).
//!
//! The Print dialog's choices (paper, orientation, one of four page layouts, which glyphs, a point
//! size, a master or an instance) become the `font.proof` request that draws those pages from the
//! active document. [`translate`] makes that request; `font.proof` runs it and passes on what
//! the pages leave out.

use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;
use crate::settings::Reserved;

/// The longest name of a sheet that is kept.
const MAX_SHEET_NAME: usize = 64;
/// The names of the paper sizes.
const PAPER_NAMES: [&str; 3] = ["letter", "a4", "a3"];

/// Longest text the preset takes, in bytes.
const MAX_TEXT: usize = 16 << 10;
/// Most glyphs a warning names.
const MAX_NAMED: usize = 5;
/// Most glyphs one job names.
const MAX_GLYPHS: usize = glyphcraft_model::MAX_GLYPHS;
/// The point sizes of the sample text.
const POINT_SIZES: std::ops::RangeInclusive<f64> = 4.0..=720.0;
/// The sizes of the waterfall, in points, largest first.
const LADDER: [f64; 15] = [72.0, 60.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 9.0, 8.0, 7.0, 6.0, 4.0];
/// The keys the preset reads; anything else is refused, since it would have no effect.
const KEYS: &[&str] = &[
    "preset",
    "layout",
    "glyphs",
    "selected",
    "text",
    "pointSize",
    "master",
    "instance",
    "paper",
    "landscape",
    "header",
    "color",
    "format",
    "output",
    "outputDir",
    "noClobber",
    "document",
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.proofStyles",
            "List Masters and Instances for Proofs",
            [],
            None,
            "{} the masters and static instances of the active document that `font.proof` with `document` can show → {styles: [{kind: \"master\"|\"instance\", id?: master id (masters), index?: position in the font's instances (instances), label: name (`#n` for an unnamed instance, which is also what `instance` takes), default: bool (the default master)}]}",
            has_doc,
            styles
        ),
        cmd!(
            query "font.proofChoices",
            "Read Proof Choices",
            [],
            None,
            "{} the sheet and the paper the window Proof used last → {sheet?: string, paper?: \"letter\"|\"a4\"|\"a3\"}, without a key that was never set",
            always,
            choices
        ),
        cmd!(
            "font.setProofChoices",
            "Keep Proof Choices",
            [],
            None,
            "{sheet?: string (at most 64 bytes), paper?: \"letter\"|\"a4\"|\"a3\"} keeps them for the next time the window Proof opens; a key left out stays → {sheet?, paper?}",
            always,
            set_choices
        ),
    ]
}

fn kept(s: &Session) -> Map<String, Value> {
    s.settings().reserved::<Map<String, Value>>(Reserved::ProofChoices).ok().flatten().unwrap_or_default()
}

fn choices(s: &mut Session, raw: &Value) -> Result<Value> {
    Params::new("font.proofChoices", raw)?;
    Ok(Value::Object(kept(s)))
}

fn set_choices(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.setProofChoices", raw)?;
    let mut all = kept(s);
    if let Some(sheet) = p.opt_str("sheet")? {
        if sheet.len() > MAX_SHEET_NAME {
            return Err(p.bad(format!("`sheet` is at most {MAX_SHEET_NAME} bytes")));
        }
        all.insert("sheet".into(), json!(sheet));
    }
    if let Some(paper) = p.opt_str("paper")? {
        if !PAPER_NAMES.contains(&paper) {
            return Err(p.bad("`paper` is letter, a4 or a3"));
        }
        all.insert("paper".into(), json!(paper));
    }
    s.settings_mut().set_reserved(Reserved::ProofChoices, &all).map_err(|e| p.bad(e.to_string()))?;
    Ok(Value::Object(all))
}

fn styles(s: &mut Session, raw: &Value) -> Result<Value> {
    Params::new("font.proofStyles", raw)?;
    let font = s.font()?;
    let default = font.default_master().ok().map(|m| m.id.clone());
    let mut list: Vec<Value> = font
        .masters
        .iter()
        .map(|m| json!({"kind": "master", "id": m.id, "label": m.name, "default": default.as_deref() == Some(m.id.as_str())}))
        .collect();
    for (i, inst) in font.instances.iter().enumerate().filter(|(_, inst)| inst.kind.is_none()) {
        let label = if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() };
        list.push(json!({"kind": "instance", "index": i, "label": label, "default": false}));
    }
    Ok(json!({"styles": list}))
}

/// A paper size.
fn paper_points(name: &str) -> Option<[f64; 2]> {
    match name {
        "letter" => Some([612.0, 792.0]),
        "a4" => Some([595.276, 841.89]),
        "a3" => Some([841.89, 1190.551]),
        _ => None,
    }
}

/// The `font.proof` request the print preset `raw` stands for, for `font`'s document, and a
/// warning for each reason why named glyphs are not on its pages.
pub(super) fn translate(font: &Font, raw: &Value) -> Result<(Value, Vec<String>)> {
    let p = Params::new("font.proof", raw)?;
    if p.str("preset")? != "print" {
        return Err(p.bad("`preset` must be \"print\""));
    }
    if let Some(m) = raw.as_object()
        && let Some(key) = m.keys().find(|k| !KEYS.contains(&k.as_str()))
    {
        return Err(
            p.bad(format!("`{key}` does not apply to the print preset: it takes {}", KEYS.iter().skip(1).copied().collect::<Vec<_>>().join(", ")))
        );
    }
    if p.get("document").is_some_and(|v| v != &Value::Bool(true)) {
        return Err(p.bad("the print preset proofs the active document: leave `document` out or true"));
    }
    if p.opt_str("format")?.is_some_and(|f| f != "pdf") {
        return Err(p.bad("the print preset makes PDF pages"));
    }
    let layout = p.opt_str("layout")?.unwrap_or("fontChart");
    let (proof_layout, has_text, prefers_selection) = match layout {
        "fontChart" => ("palette", false, false),
        "glyphPerPage" => ("outline", false, true),
        "glyphWaterfall" => ("waterfall", true, true),
        "sampleText" => ("text", true, false),
        other => {
            return Err(p.bad(format!("`layout` must be \"fontChart\", \"glyphPerPage\", \"glyphWaterfall\" or \"sampleText\", got \"{other}\"")));
        }
    };
    let selected: Vec<String> = p.opt_strings("selected")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    // The glyphs shown; empty is every glyph.
    let glyphs: Vec<String> = match p.get("glyphs") {
        None if prefers_selection => selected.clone(),
        None => Vec::new(),
        Some(Value::String(word)) => match word.as_str() {
            "all" => Vec::new(),
            "selected" if selected.is_empty() => return Err(p.bad("`glyphs` is \"selected\" but `selected` names no glyph")),
            "selected" => selected.clone(),
            _ => return Err(p.bad("`glyphs` must be a list of names, \"selected\" or \"all\"")),
        },
        Some(Value::Array(_)) => p.strings("glyphs")?.into_iter().map(str::to_string).collect(),
        Some(_) => return Err(p.bad("`glyphs` must be a list of names, \"selected\" or \"all\"")),
    };
    if glyphs.len() > MAX_GLYPHS {
        return Err(p.bad(format!("`glyphs` names at most {MAX_GLYPHS} glyphs")));
    }
    let text = p.opt_str("text")?.unwrap_or("");
    if text.len() > MAX_TEXT {
        return Err(p.bad(format!("`text` holds at most {MAX_TEXT} bytes")));
    }
    let point_size = match p.get("pointSize") {
        None => 24.0,
        Some(v) => v.as_f64().filter(|s| POINT_SIZES.contains(s)).ok_or_else(|| p.bad("`pointSize` must be from 4 to 720"))?,
    };
    if p.get("master").is_some() && p.get("instance").is_some() {
        return Err(p.bad("give `master` or `instance`, not both"));
    }
    let [short, long] = paper_points(p.opt_str("paper")?.unwrap_or("letter")).ok_or_else(|| p.bad("`paper` must be \"letter\", \"a4\" or \"a3\""))?;
    let page = if p.bool_or("landscape", false)? { [long, short] } else { [short, long] };

    let mut out = Map::new();
    out.insert("document".into(), json!(true));
    out.insert("layout".into(), json!(proof_layout));
    out.insert("format".into(), json!("pdf"));
    out.insert("pageSize".into(), json!(page));
    out.insert("header".into(), json!(p.bool_or("header", true)?));
    for key in ["master", "instance", "color", "output", "outputDir", "noClobber"] {
        if let Some(v) = p.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    if !glyphs.is_empty() && layout != "glyphWaterfall" {
        out.insert("glyphs".into(), json!(glyphs));
    }
    let mut warnings = Vec::new();
    if has_text {
        let shown = if text.trim().is_empty() && layout == "glyphWaterfall" {
            let (shown, left_out) = characters(font, &glyphs);
            warnings = left_out;
            shown
        } else {
            text.to_string()
        };
        // Without a text the waterfall would show every character of the font.
        if layout == "glyphWaterfall" && !glyphs.is_empty() && shown.trim().is_empty() {
            return Err(p.bad("none of the named glyphs has a character to show in the waterfall: give `text`"));
        }
        if !shown.trim().is_empty() {
            out.insert("text".into(), json!(shown));
        }
    }
    match layout {
        "glyphWaterfall" => _ = out.insert("sizes".into(), json!(LADDER)),
        "sampleText" => _ = out.insert("size".into(), json!(point_size)),
        _ => {}
    }
    Ok((Value::Object(out), warnings))
}

/// The characters of the named glyphs, as many as the text takes, and a warning for each reason
/// why some of the glyphs are not among them.
fn characters(font: &Font, glyphs: &[String]) -> (String, Vec<String>) {
    let mut text = String::new();
    let (mut without, mut past) = (Vec::new(), Vec::new());
    for name in glyphs {
        let encoded = font.glyph(name).and_then(|g| g.unicodes.first().copied()).and_then(char::from_u32).filter(|c| !c.is_control());
        match encoded {
            None => without.push(name.as_str()),
            // The text ends at the first character that does not fit, so it holds the first glyphs.
            Some(c) if !past.is_empty() || text.len().saturating_add(c.len_utf8()) > MAX_TEXT => past.push(name.as_str()),
            Some(c) => text.push(c),
        }
    }
    let mut warnings = Vec::new();
    for (left_out, why) in [(without, "no character to show it by".to_string()), (past, format!("no room in the text of at most {MAX_TEXT} bytes"))] {
        if !left_out.is_empty() {
            let named = left_out.iter().take(MAX_NAMED).copied().collect::<Vec<_>>().join(", ");
            let more = if left_out.len() > MAX_NAMED { ", …" } else { "" };
            warnings.push(format!("glyphs left out of the waterfall: {} ({named}{more}), {why}", left_out.len()));
        }
    }
    (text, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        let mut font = Font::new("Print");
        for (name, cp) in [("A", 65), ("B", 66)] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, vec![cp], 600.0).unwrap();
            }
        }
        font
    }

    fn request(p: Value) -> Result<Value> {
        translate(&font(), &p).map(|(request, _)| request)
    }

    #[test]
    fn a_waterfall_says_which_glyphs_it_leaves_out() {
        let mut font = font();
        font.add_glyph("a.alt", Vec::new(), 600.0).unwrap();
        // Three bytes each: the text takes 5,461 of them, with one byte left.
        let wide: Vec<String> = (0..6_000).map(|i| format!("wide{i}")).collect();
        for (i, name) in wide.iter().enumerate() {
            font.add_glyph(name, vec![0x4E00 + i as u32], 600.0).unwrap();
        }
        let ask = |glyphs: Vec<&str>| translate(&font, &json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": glyphs})).unwrap();
        assert_eq!(ask(vec!["A", "B"]).1, Vec::<String>::new());

        let (request, warnings) = ask(vec!["A", "a.alt", "B"]);
        assert_eq!(request["text"], "AB");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("1 (a.alt)") && warnings[0].contains("no character"), "{warnings:?}");

        // `B` would fit after the last wide character, but the glyphs before it do not.
        let all: Vec<&str> = wide.iter().map(String::as_str).chain(["B"]).collect();
        let (request, warnings) = ask(all);
        assert_eq!(request["text"].as_str().map(|t| t.chars().count()), Some(5_461));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("540 (wide5461, wide5462, ") && warnings[0].contains("16384 bytes"), "{warnings:?}");
    }

    #[test]
    fn a4_landscape_swaps_the_page_sides() {
        let r = request(json!({"preset": "print", "paper": "a4", "landscape": true})).unwrap();
        assert_eq!(r["pageSize"], json!([841.89, 595.276]));
        assert_eq!(r["layout"], "palette");
        assert_eq!(r["document"], true);
        assert_eq!(r["format"], "pdf");
        assert_eq!(r["header"], true);
        let r = request(json!({"preset": "print"})).unwrap();
        assert_eq!(r["pageSize"], json!([612.0, 792.0]));
    }

    #[test]
    fn layouts_choose_their_scope_text_and_sizes() {
        // The waterfall shows the selection, as the characters of those glyphs, on the ladder of sizes.
        let r = request(json!({"preset": "print", "layout": "glyphWaterfall", "selected": ["A", "B"]})).unwrap();
        assert_eq!(r["layout"], "waterfall");
        assert_eq!(r["text"], "AB");
        assert!(r.get("glyphs").is_none());
        assert_eq!(r["sizes"].as_array().unwrap().len(), 15);
        // One glyph per page shows the selection too; the chart shows every glyph unless told.
        let r = request(json!({"preset": "print", "layout": "glyphPerPage", "selected": ["B"]})).unwrap();
        assert_eq!((r["layout"].as_str(), &r["glyphs"]), (Some("outline"), &json!(["B"])));
        let r = request(json!({"preset": "print", "selected": ["B"]})).unwrap();
        assert!(r.get("glyphs").is_none());
        let r = request(json!({"preset": "print", "glyphs": "selected", "selected": ["B"]})).unwrap();
        assert_eq!(r["glyphs"], json!(["B"]));
        // Sample text keeps its own text and size.
        let r = request(json!({"preset": "print", "layout": "sampleText", "text": "Hi", "pointSize": 36})).unwrap();
        assert_eq!((r["layout"].as_str(), r["text"].as_str(), r["size"].as_f64()), (Some("text"), Some("Hi"), Some(36.0)));
    }
}
