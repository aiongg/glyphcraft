//! `font.expandTextTokens`: a text with its `{{{token}}}` tokens expanded in a font, master or instance context, through `glyphcraft_fontinfo::tokens`.
//!
//! Package M7.13 (`docs/plans/M7.md` § 4).

use glyphcraft_compile::not_drawn::with_missing_drawn;
use glyphcraft_compile::{DataRef, Options, needs_instance_font};
use glyphcraft_fontinfo::tokens::{self, TokenContext};
use glyphcraft_fontinfo::{MAX_FIELD_BYTES, target};
use glyphcraft_model::{Font, Target};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.expandTextTokens",
        "Expand Text Tokens",
        [],
        None,
        "{font?: path, text: string (at most 65,535 bytes), master?: id, name or index, instance?: id, name or index} `text` with its {{{token}}} tokens replaced as an export would replace them: versionString and buildNumber anywhere; glyph:path (width, LSB, RSB, TSB, BSB, bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height, anchors.<name>.x, anchors.<name>.y) on the master's layer, else the first master's; with `instance` the instance's names and classes, then the font's fields, then number values, and number values and glyph properties are read as its export has them, on the master it lies on or interpolated; with `master` alone its number values; otherwise the font's fields (familyName, versionMajor, versionMinor, unitsPerEm, date, copyright, designer, manufacturer, license, description, vendorID…). Reads the active document, or the font file at `font` without opening it. A token that names nothing is kept as written → {text, unresolved: [token], context: \"font\" | \"master\" | \"instance\"}",
        always,
        expand
    ).own_text(const { &["text"] }).files(const { &[FileParam::read("font")] })]
}

fn expand(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.expandTextTokens", p)?;
    let text = p.str("text")?;
    if text.len() > MAX_FIELD_BYTES {
        return Err(p.bad(format!("`text` is longer than {MAX_FIELD_BYTES} bytes")));
    }
    let from_file;
    let data = if p.get("font").is_some() { None } else { Some(s.glyph_data()?) };
    let font = match p.opt_str("font")? {
        Some(path) => {
            from_file = open_file(path)?;
            &from_file
        }
        None => s.font()?,
    };
    let master = match p.get("master") {
        Some(v) => {
            let i = target::parse(v).and_then(|t| target::master(font, &t)).map_err(|e| p.bad(e.to_string()))?;
            Some(font.masters.get(i).ok_or_else(|| p.bad("no such master"))?)
        }
        None => None,
    };
    let instance = match p.get("instance") {
        Some(v) => {
            let i = target::parse(v).and_then(|t| target::instance(font, &t)).map_err(|e| p.bad(e.to_string()))?;
            Some(font.instances.get(i).ok_or_else(|| p.bad("no such instance"))?)
        }
        None => None,
    };
    // As the export: the instance's interpolated font, or the master it lies on, with the drawings that are missing there.
    let index = instance.and_then(|i| font.instances.iter().position(|other| std::ptr::eq(other, i)));
    let at = instance.filter(|_| master.is_none() && tokens::has_tokens(text)).map(|i| font.master_at(&i.location.in_order(&font.axes)));
    let interpolated = match (at, index) {
        (Some(on), Some(index)) if on.is_none() || needs_instance_font(font, &Target::Instance(index)).is_some() => {
            glyphcraft_interp::instance::options_for(font, index)
                .and_then(|options| {
                    let followed = glyphcraft_compile::followers::of(font, data.as_ref());
                    glyphcraft_interp::instance::instance_font(followed.as_ref().unwrap_or(font), index, &options)
                })
                .ok()
        }
        _ => None,
    };
    let filled = match (at, index) {
        (Some(Some(_)), Some(index)) if interpolated.is_none() => {
            let options = Options { glyph_data: DataRef(data.clone()), ..Options::default() };
            with_missing_drawn(font, &Target::Instance(index), &options, &mut Vec::new()).ok().flatten()
        }
        _ => None,
    };
    let values = interpolated.as_ref().or(filled.as_ref()).unwrap_or(font);
    let master = master.or_else(|| interpolated.as_ref().and_then(|m| m.masters.first())).or_else(|| at.flatten());
    let width = |glyph: &str, master: &str| values.glyph(glyph).and_then(|g| g.layer(master)).map(|l| l.width);
    let ctx = TokenContext { font: values, master, instance, glyph_width: &width };
    let out = tokens::expand(text, &ctx);
    let context = if instance.is_some() {
        "instance"
    } else if master.is_some() {
        "master"
    } else {
        "font"
    };
    Ok(json!({ "text": out.text, "unresolved": out.unresolved, "context": context }))
}

#[cfg(not(target_arch = "wasm32"))]
fn open_file(path: &str) -> Result<Font> {
    crate::io::open(std::path::Path::new(path), None).map(|(font, _)| font)
}

#[cfg(target_arch = "wasm32")]
fn open_file(_: &str) -> Result<Font> {
    Err(crate::EngineError::Unsupported("reading a file by path in the browser".into()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{Instance, NumberDef, Path, Shape};

    use super::*;
    use glyphcraft_engine::Session;

    fn session() -> Session {
        let mut f = Font::new("Token Sans");
        let info = Arc::make_mut(&mut f.info);
        info.properties.set("designers", "Ada", true);
        info.properties.set("descriptions", "{{{familyName}}} by {{{designer}}}", true);
        f.numbers.edit().push(NumberDef { name: "gap".into(), ..Default::default() });
        if let Some(m) = Arc::make_mut(&mut f.masters).first_mut() {
            m.number_values = glyphcraft_model::Keyed::as_read(vec![40.0]);
        }
        if let Ok(mut g) = f.glyph_mut("H")
            && let Some(l) = g.layer_mut("m01")
        {
            l.shapes.push(Shape::Path(Path::rect(60.0, 0.0, 540.0, 700.0)));
        }
        Arc::make_mut(&mut f.instances).push(Instance { name: "Bold".into(), id: Some("i1".into()), ..Default::default() });
        let mut s = Session::new();
        s.push_document(f, None);
        s
    }

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("font.expandTextTokens", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
    }

    #[test]
    fn expand_text_tokens_in_each_context() {
        let mut s = session();
        let before = s.font().cloned().ok();
        let out = run(&mut s, json!({"text": "{{{familyName}}} {{{H:LSB}}} {{{H:width}}} {{{gap}}} {{{nonsense}}}"}));
        assert_eq!(out["text"], "Token Sans 60 600 {{{gap}}} {{{nonsense}}}");
        assert_eq!(out["unresolved"], json!(["gap", "nonsense"]));
        assert_eq!(out["context"], "font");

        let out = run(&mut s, json!({"text": "{{{gap}}} {{{H:RSB}}}", "master": "m01"}));
        assert_eq!((out["text"].as_str(), out["context"].as_str()), (Some("40 60"), Some("master")));

        let out = run(&mut s, json!({"text": "{{{fullName}}}, {{{designer}}}, {{{versionString}}}", "instance": "i1"}));
        assert_eq!(out["text"], format!("Token Sans Bold, Ada, {}", tokens::APP_VERSION));
        assert_eq!(out["context"], "instance");
        // The instance lies on the only master, so it reads that master's numbers and layers.
        let out = run(&mut s, json!({"text": "{{{gap}}} {{{H:LSB}}}", "instance": "i1"}));
        assert_eq!(out["text"], "40 60");

        // A field's own tokens are expanded once, not again inside a value.
        let out = run(&mut s, json!({"text": "{{{description}}}"}));
        assert_eq!(out["text"], "{{{familyName}}} by {{{designer}}}");

        // A query: the font is the same object as before.
        assert_eq!(s.font().cloned().ok(), before);
    }

    #[test]
    fn expand_text_tokens_refuses_oversize_text() {
        let mut s = session();
        assert!(s.execute("font.expandTextTokens", &json!({"text": "x".repeat(MAX_FIELD_BYTES + 1)})).is_err());
    }
}
