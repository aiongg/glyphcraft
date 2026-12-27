//! `glyph.nameAdvice`: what is wrong with the endings of glyph names, for the place where a person types one
//! (`glyphcraft_features::auto::endings`). `font.features.update` answers with the same for the names of the font.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_audit::data::tags;
use glyphcraft_features::auto::endings::{self, Advice, MAX_CHECKED};
use glyphcraft_features::auto::{AutoContext, AutoGlyph};
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Value, json};

use super::features::{auto_context, feature_error};
use super::*;
use crate::params::Params;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "glyph.nameAdvice",
        "Look at Glyph Names",
        [],
        None,
        "{names?: [names] (at most 65,535; names the font need not have; default: every glyph that is exported)} what is wrong with the endings of glyph names, so that no feature reaches the glyph: `unused` is an ending no feature uses (`a.smcp2`), `order` two endings in the wrong order (`h.ss02.sc`), `language` a code after `.locl` that no language has, `base` a form of a glyph the font lacks. `message` says so in a sentence, and `likely` is the name that is probably meant. Such a name is allowed. A glyph that your own feature code names, or that is a component, is not listed as unused → {names: [{glyph, kind: \"unused\" | \"order\" | \"language\" | \"base\", message, likely: name | null}]}",
        has_doc,
        name_advice
    )]
}

/// Whether OpenType has a language with the code `code` (`ROM`).
fn is_language(code: &str) -> bool {
    let mut tag = *b"    ";
    for (to, from) in tag.iter_mut().zip(code.as_bytes()) {
        *to = *from;
    }
    code.len() <= tag.len() && tags::is_registered_language(tag)
}

fn advice_json(found: &[Advice]) -> Vec<Value> {
    found.iter().map(|a| json!({"glyph": a.glyph, "kind": a.fault.name(), "message": a.message, "likely": a.likely})).collect()
}

/// The names of the font that say a language there is none of, or endings in the wrong order.
pub(super) fn misnamed(cx: &AutoContext) -> Vec<Value> {
    let names: Vec<&str> = cx.glyphs().iter().map(|g| g.name.as_str()).filter(|n| n.contains('.')).collect();
    advice_json(&endings::misnamed(cx, &names, is_language))
}

/// The glyphs that are components.
fn components(font: &Font) -> HashSet<&str> {
    let layers = font.glyphs.iter().flat_map(|g| &g.layers);
    let shapes = layers.flat_map(|l| &l.shapes);
    shapes.filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None }).collect()
}

fn name_advice(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("glyph.nameAdvice", raw)?;
    let asked = p.opt_strings("names")?;
    if asked.as_ref().is_some_and(|names| names.len() > MAX_CHECKED) {
        return Err(p.bad(format!("`names` holds at most {MAX_CHECKED} names")));
    }
    let mut cx = auto_context(s, &p)?;
    let font = s.font()?;
    let names: Vec<String> = match asked {
        Some(names) => names.into_iter().map(str::to_string).collect(),
        None => cx.glyphs().iter().map(|g| g.name.clone()).collect(),
    };
    // A name that is only being typed is looked at as if the font had the glyph.
    let mut seen = HashSet::new();
    let new: Vec<&String> = names.iter().filter(|n| font.glyph(n).is_none() && seen.insert(n.as_str())).collect();
    if !new.is_empty() {
        let data = s.glyph_data()?;
        let mut glyphs = cx.glyphs().to_vec();
        glyphs.extend(new.into_iter().map(|name| AutoGlyph::of(&Glyph::new(name), &data)));
        cx = AutoContext::new(glyphs, Arc::clone(&font.features)).map_err(|e| feature_error(&p, e))?;
    }
    let names: Vec<&str> = names.iter().map(String::as_str).filter(|n| n.contains('.')).collect();
    let drawn_with = components(font);
    let found = endings::advice(&cx, &names, is_language, |name| drawn_with.contains(name)).map_err(|e| feature_error(&p, e))?;
    Ok(json!({ "names": advice_json(&found) }))
}
