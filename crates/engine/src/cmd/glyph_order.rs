//! `glyph.reorder`: moves glyphs of the open font beside another one, in the order Glyphs shows as "Font order" and an
//! export has ([`glyphcraft_model::glyph_order`]): first the glyphs the `glyphOrder` parameter names, then the others as
//! the font stores them.
//!
//! The moved glyphs join the part of the order they are put into. Beside a glyph the parameter names, they are written into
//! it there; beside any other, they leave it and move in the stored list. So they land where they were put, and the
//! parameter names no glyph that nobody placed. Its section titles and the names the font lacks stay where they stand.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Str, Value as PValue};
use glyphcraft_model::{Font, GLYPH_ORDER_PARAM, Glyph, GlyphTable, ModelError, glyph_order, glyph_order_names, is_section_header};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind};

/// The first glyph of every export, wherever the font has it.
const NOTDEF: &str = ".notdef";

const GLYPHS: &[TargetKind] = &[TargetKind::Glyphs];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.reorder",
            "Move Glyphs",
            [],
            None,
            "{glyphs: [names], before?: name, after?: name} give `before` or `after`: moves the glyphs beside that one in the glyph order of the font and its exports, in the order they have. A glyphOrder parameter keeps its section titles; the glyphs are written into it beside a glyph it names, and taken out of it beside one it does not name. Nothing goes before `.notdef`, which stays where it is → {glyphs: [names]}, those moved, in their order",
            has_doc,
            reorder
        )
        .targets(GLYPHS),
    ]
}

fn reorder(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.reorder", v)?;
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    let (key, beside, before) = match (p.opt_str("before")?, p.opt_str("after")?) {
        (Some(name), None) => ("before", name, true),
        (None, Some(name)) => ("after", name, false),
        _ => return Err(p.bad("give either `before` or `after`")),
    };
    if font.glyph(beside).is_none() {
        return Err(p.bad(format!("`{key}`: there is no glyph `{beside}`")));
    }
    if names.iter().any(|name| name == beside) {
        return Err(p.bad(format!("`{key}`: `{beside}` is one of the glyphs to move")));
    }
    let moving: HashSet<&str> = names.iter().map(String::as_str).filter(|name| *name != NOTDEF).collect();
    if moving.is_empty() {
        return Err(p.bad("`glyphs` names no glyph that can move: `.notdef` is always the first"));
    }
    let glyphs = font.glyphs.as_arcs();
    let mut moved: Vec<String> = Vec::with_capacity(moving.len());
    let mut first = None;
    for name in glyph_order(font).into_iter().filter_map(|i| glyphs.get(i)).map(|g| g.name.as_str()) {
        if moving.contains(name) {
            moved.push(name.to_string());
        } else if first.is_none() && name != NOTDEF {
            first = Some(name);
        }
    }
    // An export begins with `.notdef`, so beside it is before all others.
    let (beside, before) = if beside == NOTDEF {
        let Some(first) = first else { return Ok(json!({ "glyphs": moved })) };
        (first.to_string(), true)
    } else {
        (beside.to_string(), before)
    };
    s.edit(if moved.len() == 1 { "Move Glyph" } else { "Move Glyphs" }, |font| move_beside(font, &moved, &beside, before))?;
    Ok(json!({ "glyphs": moved }))
}

/// Puts the glyphs `moved` right before or after the glyph `beside`, which is none of them, in the order they are given.
fn move_beside(font: &mut Font, moved: &[String], beside: &str, before: bool) -> Result<()> {
    let ranks: HashMap<&str, usize> = moved.iter().enumerate().map(|(i, name)| (name.as_str(), i)).collect();
    let listed = glyph_order_names(font);
    let named = listed.contains(&beside);
    if named || listed.iter().any(|name| ranks.contains_key(name)) {
        let landing = named.then_some((beside, before));
        let params = &mut Arc::make_mut(&mut font.info).params.0;
        if let Some(param) = params.iter_mut().find(|p| p.name == GLYPH_ORDER_PARAM && !p.disabled) {
            let value = relisted(&param.value, moved, &ranks, landing);
            param.set_value(value);
        }
    }
    if named {
        return Ok(());
    }
    let (mut going, mut order): (Vec<Arc<Glyph>>, Vec<Arc<Glyph>>) = font.glyphs.iter().cloned().partition(|g| ranks.contains_key(g.name.as_str()));
    going.sort_by_key(|g| ranks.get(g.name.as_str()).copied());
    let at = order.iter().position(|g| g.name == beside).ok_or_else(|| ModelError::NoSuchGlyph(beside.to_string()))?;
    let rest = order.split_off(if before { at } else { at + 1 });
    order.extend(going);
    order.extend(rest);
    font.glyphs = GlyphTable::from_glyphs(order);
    Ok(())
}

/// The value of a `glyphOrder` parameter, a list or a text with a name in each line, with the glyphs `moved` at `landing`,
/// or without them.
fn relisted(value: &PValue, moved: &[String], ranks: &HashMap<&str, usize>, landing: Option<(&str, bool)>) -> PValue {
    match value {
        PValue::Array(list) => {
            let mut list = list.clone();
            let items = std::mem::take(&mut list.items);
            list.items = moved_lines(items, PValue::as_str, |name| PValue::String(Str::new(name)), moved, ranks, landing);
            PValue::Array(list)
        }
        PValue::String(text) => {
            let text = text.as_str();
            let lines: Vec<&str> = text.lines().collect();
            let new = moved_lines(lines.clone(), |line| Some(*line), |name| name, moved, ranks, landing);
            if new == lines {
                return value.clone();
            }
            let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
            let mut joined = new.join(end);
            if text.ends_with('\n') {
                joined.push_str(end);
            }
            PValue::String(Str::new(joined))
        }
        other => other.clone(),
    }
}

/// `lines` without those that name one of `moved`, whose `ranks` have the same names, and with `moved` before (`true`) or
/// after the first line that names the glyph of `landing`. Every other line stays, whatever it holds.
fn moved_lines<'m, T>(
    lines: Vec<T>,
    text: impl Fn(&T) -> Option<&str>,
    line_of: impl Fn(&'m str) -> T,
    moved: &'m [String],
    ranks: &HashMap<&str, usize>,
    mut landing: Option<(&str, bool)>,
) -> Vec<T> {
    let mut out = Vec::with_capacity(lines.len().saturating_add(moved.len()));
    for line in lines {
        let name = text(&line).map(str::trim).filter(|name| !is_section_header(name));
        if name.is_some_and(|name| ranks.contains_key(name)) {
            continue;
        }
        let lands = landing.take_if(|(beside, _)| name == Some(*beside)).map(|(_, before)| before);
        let new = moved.iter().map(|name| line_of(name.as_str()));
        match lands {
            Some(true) => {
                out.extend(new);
                out.push(line);
            }
            Some(false) => {
                out.push(line);
                out.extend(new);
            }
            None => out.push(line),
        }
    }
    out
}
