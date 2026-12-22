//! The font's Unicode variation sequences, written to the `cmap` format 14 subtable.
//!
//! Commands: `font.variationSequences.list`, `add`, `remove`.

use std::sync::Arc;

use glyphcraft_model::{Font, MAX_VARIATION_SEQUENCES, VariationSequence, effective_variation_sequences, is_variation_selector};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.variationSequences.list",
            "List Variation Sequences",
            [],
            None,
            "{} the Unicode variation sequences the font stands for, by selector and base character: the listed ones and, in a font not from UFO sources, those of exported `name.uvNNN` glyphs (001 to 016: U+FE00 to U+FE0F; 017 to 256: U+E0100 to U+E01EF) whose glyph `name` has a code point → {sequences: [{base: \"4E00\", selector: \"FE00\", glyph, fromName: bool}]}",
            has_doc,
            list
        ),
        cmd!(
            "font.variationSequences.add",
            "Add Variation Sequence",
            [],
            None,
            "{base: string (hexadecimal code point, with or without U+), selector: string (a variation selector, written the same way), glyph: name} list the glyph the character and selector select; a sequence already listed gets the new glyph → {base, selector, glyph}",
            has_doc,
            add
        ),
        cmd!(
            "font.variationSequences.remove",
            "Remove Variation Sequence",
            [],
            None,
            "{base: string, selector: string} take a sequence off the font's list; one that only a `.uvNNN` glyph name gives is refused → {base, selector}",
            has_doc,
            remove
        ),
    ]
}

/// The code point `key` writes in hexadecimal.
fn code_point(p: &Params, key: &str) -> Result<u32> {
    let text = p.str(key)?.trim();
    let digits = text.strip_prefix("U+").or_else(|| text.strip_prefix("u+")).unwrap_or(text);
    Some(digits)
        .filter(|d| !d.is_empty() && d.len() <= 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|d| u32::from_str_radix(d, 16).ok())
        .filter(|&c| char::from_u32(c).is_some())
        .ok_or_else(|| p.bad(format!("`{key}` must be a code point in hexadecimal, such as 4E00 or U+4E00")))
}

/// The (selector, base) pair of the parameters.
fn pair(p: &Params) -> Result<(u32, u32)> {
    let base = code_point(p, "base")?;
    let selector = code_point(p, "selector")?;
    if !is_variation_selector(selector) {
        return Err(p.bad(format!("U+{selector:04X} is not a variation selector")));
    }
    Ok((selector, base))
}

/// Where the list holds `key`, or would.
fn place(font: &Font, key: (u32, u32)) -> std::result::Result<usize, usize> {
    font.info.variation_sequences.binary_search_by_key(&key, |s| (s.selector, s.base))
}

fn list(s: &mut Session, raw: &Value) -> Result<Value> {
    Params::new("font.variationSequences.list", raw)?;
    let sequences: Vec<Value> = effective_variation_sequences(s.font()?)
        .into_iter()
        .map(|(v, named)| json!({"base": format!("{:04X}", v.base), "selector": format!("{:04X}", v.selector), "glyph": v.glyph, "fromName": named}))
        .collect();
    Ok(json!({ "sequences": sequences }))
}

fn add(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.variationSequences.add", raw)?;
    let (selector, base) = pair(&p)?;
    let glyph = p.str("glyph")?.to_string();
    let font = s.font()?;
    if font.glyph(&glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    let at = place(font, (selector, base));
    if at.is_err() && font.info.variation_sequences.len() >= MAX_VARIATION_SEQUENCES {
        return Err(p.bad(format!("the font already lists {MAX_VARIATION_SEQUENCES} variation sequences")));
    }
    let entry = VariationSequence { base, selector, glyph: glyph.clone() };
    if at.ok().and_then(|i| font.info.variation_sequences.get(i)) != Some(&entry) {
        s.edit("Add Variation Sequence", |font| {
            let at = place(font, (selector, base));
            let list = &mut Arc::make_mut(&mut font.info).variation_sequences;
            match at {
                Ok(i) => {
                    if let Some(slot) = list.get_mut(i) {
                        *slot = entry;
                    }
                }
                Err(i) => list.insert(i, entry),
            }
            Ok(())
        })?;
    }
    Ok(json!({"base": format!("{base:04X}"), "selector": format!("{selector:04X}"), "glyph": glyph}))
}

fn remove(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.variationSequences.remove", raw)?;
    let (selector, base) = pair(&p)?;
    let font = s.font()?;
    let Ok(at) = place(font, (selector, base)) else {
        let named = effective_variation_sequences(font).into_iter().find(|(v, named)| *named && v.selector == selector && v.base == base);
        return Err(p.bad(match named {
            Some((v, _)) => format!("the name of the glyph `{}` gives this sequence: rename the glyph to drop it", v.glyph),
            None => format!("the font lists no sequence U+{base:04X} U+{selector:04X}"),
        }));
    };
    s.edit("Remove Variation Sequence", |font| {
        let list = &mut Arc::make_mut(&mut font.info).variation_sequences;
        if at < list.len() {
            list.remove(at);
        }
        Ok(())
    })?;
    Ok(json!({"base": format!("{base:04X}"), "selector": format!("{selector:04X}")}))
}
