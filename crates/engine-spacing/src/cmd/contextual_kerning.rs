//! Contextual kerning: a pair's value that counts only beside certain letters, set, given another reach, removed and
//! listed. Behaviour: `docs/spec/08-spacing-kerning.md` § 3.10, feature 6.2.10; the stored form is
//! [`glyphcraft_model::KernPattern`].

use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, KernContext, KernPattern, MAX_CONTEXT_LETTERS, glyph_props};
use glyphcraft_spacing::kerning::{Direction, MAX_CONTEXTS, Position, Side, direction_of, same_context};
use glyphcraft_spacing::metrics_source;
use serde_json::{Map, Value, json};

use super::kerning::{side, typed_value};
use super::shared::{editable_master, master};
use super::*;
use crate::EngineError;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "kerning.setContext",
            "Set Contextual Kerning",
            [],
            None,
            "{first: glyph name or \"@group\", second: glyph name or \"@group\", after: [glyph name] (the letters that follow the pair, in reading order; at most 64), before?: [glyph name] (the letters that stand before it, in reading order; at most 64; default none), value: number|null (null deletes it), master?: master id (default: the first master), direction?: \"ltr\"|\"rtl\" (default \"ltr\"; the letters are in reading order in both), from?: {after: [glyph name], before?: [glyph name]}} the kerning of a pair where these letters stand beside it, in place of its ordinary kerning, which counts everywhere else; rounded to a whole unit, from -32767 to 32767. `before` or `after` names a letter at least, and none of the letters is a mark: kerning skips marks, so a context that names one never counts (null deletes such a one, and `from` may name it). Where several contexts fit, the one with the most letters counts. `from` changes how far a context of the pair reaches: the one stored with the letters in `from` gets those in `before` and `after`, with its values in every master; `value` can then be left out → {context: the context as stored, first, second, before, after, value: number|null, previous: number|null, master}",
            has_doc,
            set_context
        ),
        cmd!(
            query "kerning.contexts",
            "List Contextual Kerning",
            [],
            None,
            "{master?: master id (default: the first master)} the contextual kerning of a master, in stored order → {master, from: the master whose kerning it shows, contexts: [{context: as stored, direction: \"ltr\"|\"rtl\", first, second, before: [glyph name], after: [glyph name], value, mark?: glyph name (a mark it names: kerning skips marks, so it never counts)}], notRead: [{context, value}] (contexts in another form, kept in the file but not applied)}",
            has_doc,
            contexts
        ),
    ]
}

/// A context as the commands spell it.
pub(super) fn context_json(context: &str, p: &KernPattern<'_>) -> Map<String, Value> {
    let side = |stored: &str| json!(Side::from_stored(stored).command());
    let mut out = Map::new();
    out.insert("context".into(), json!(context));
    out.insert("direction".into(), json!(direction_of(p).name()));
    out.insert("first".into(), side(p.first));
    out.insert("second".into(), side(p.second));
    out.insert("before".into(), json!(p.before));
    out.insert("after".into(), json!(p.after));
    out
}

/// The letters `before` and `after` of `p`, a name each of a glyph the font has.
fn letters<'p>(p: &Params<'p>, font: &Font) -> Result<[Vec<&'p str>; 2]> {
    let read = |key: &str| -> Result<Vec<&'p str>> {
        let names = p.opt_strings(key)?.unwrap_or_default();
        if names.len() > MAX_CONTEXT_LETTERS {
            return Err(p.bad(format!("`{key}` may name at most {MAX_CONTEXT_LETTERS} glyphs, got {}", names.len())));
        }
        match names.iter().find(|n| font.glyph(n).is_none()) {
            Some(name) => Err(p.bad(format!("`{key}`: the font has no glyph `{name}`"))),
            None => Ok(names),
        }
    };
    Ok([read("before")?, read("after")?])
}

/// The first glyph of `p` that is a mark. Kerning skips marks, in a text line as in an exported font, so a context that
/// names one is never found.
fn mark_in<'a>(font: &Font, data: &GlyphData, p: &KernPattern<'a>) -> Option<&'a str> {
    let sides = [p.first, p.second].into_iter().filter(|side| !side.starts_with('@'));
    p.before.iter().copied().chain(sides).chain(p.after.iter().copied()).find(|name| {
        font.glyph(name).is_some_and(|glyph| {
            let props = glyph_props(glyph, data, false);
            props.category.as_deref() == Some("Mark") && matches!(props.sub_category.as_deref(), Some("Nonspacing" | "Spacing Combining"))
        })
    })
}

/// The place of the stored context `pattern`.
fn place(contexts: &[KernContext], pattern: &KernPattern<'_>) -> Option<usize> {
    contexts.iter().position(|c| KernPattern::parse(&c.context).is_some_and(|p| same_context(&p, pattern)))
}

fn set_context(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.setContext", v)?;
    let font = s.font()?;
    let master = editable_master(&p, font)?;
    let direction = match p.opt_str("direction")? {
        None | Some("ltr") => Direction::Ltr,
        Some("rtl") => Direction::Rtl,
        Some(_) => return Err(p.bad("`direction` must be \"ltr\" or \"rtl\"")),
    };
    let first = side(&p, font, "first", direction, Position::First)?.stored(direction, Position::First);
    let second = side(&p, font, "second", direction, Position::Second)?.stored(direction, Position::Second);
    let pattern = |[before, after]: [Vec<&str>; 2], what: &str| -> Result<String> {
        if before.is_empty() && after.is_empty() {
            return Err(p.bad(format!("{what} must name a letter beside the pair")));
        }
        let pattern = KernPattern { right_to_left: direction == Direction::Rtl, before, first: &first, second: &second, after };
        let text = pattern.to_string();
        // A glyph name with a space or a bar would read as something else.
        if KernPattern::parse(&text).as_ref() != Some(&pattern) {
            return Err(p.bad("a glyph whose name holds a space or `|`, or starts with `@`, cannot be part of a context"));
        }
        Ok(text)
    };
    let text = pattern(letters(&p, font)?, "`before` or `after`")?;
    let from = match p.get("from") {
        None => None,
        Some(from) => Some(pattern(letters(&Params::new("kerning.setContext", from)?, font)?, "`from`")?),
    };
    let value = typed_value(&p, "value")?;
    let deletes = v.get("value").is_some_and(Value::is_null);
    match (value, &from) {
        (None, None) if !deletes => return Err(p.bad("`value` is required: a number, or null to delete the contextual kerning")),
        (None, Some(_)) if deletes => return Err(p.bad("`value` cannot be null with `from`")),
        _ => {}
    }

    let unreadable = || EngineError::Internal("a kerning context cannot be read".into());
    let wanted = KernPattern::parse(&text).ok_or_else(unreadable)?;
    if !deletes && let Some(mark) = mark_in(font, &*s.glyph_data()?, &wanted) {
        return Err(p.bad(format!("`{mark}` is a mark, and kerning skips marks: name the letters beside the pair only")));
    }
    let stored = &font.kerning.context;
    let target = place(stored, &wanted);
    let moved = match &from {
        None => None,
        Some(from) => {
            let old = place(stored, &KernPattern::parse(from).ok_or_else(unreadable)?);
            let old = old.ok_or_else(|| p.bad(format!("the font has no contextual kerning `{from}`")))?;
            if target.is_some_and(|t| t != old) {
                return Err(p.bad(format!("the font already has the contextual kerning `{text}`; delete one of the two first")));
            }
            Some(old)
        }
    };
    let at = moved.or(target);
    let previous = at.and_then(|i| stored.get(i)).and_then(|c| c.value(&master));
    if deletes && previous.is_none() {
        return Err(p.bad(format!("master `{master}` has no contextual kerning `{text}`")));
    }
    if at.is_none() && font.kerning.applied_contexts().count() >= MAX_CONTEXTS {
        return Err(p.bad(format!("a font may have at most {MAX_CONTEXTS} kerning contexts")));
    }
    let title = if deletes { "Delete Contextual Kerning" } else { "Set Contextual Kerning" };
    s.edit(title, |font| {
        let contexts = &mut Arc::make_mut(&mut font.kerning).context;
        let at = at.unwrap_or_else(|| {
            contexts.push(KernContext { context: text.clone(), values: Vec::new() });
            contexts.len().saturating_sub(1)
        });
        let Some(c) = contexts.get_mut(at) else { return Err(EngineError::Internal("the kerning context was not found".into())) };
        if moved.is_some() {
            c.context.clone_from(&text);
        }
        match (value, c.values.iter_mut().find(|(m, _)| *m == master)) {
            (Some(value), Some((_, slot))) => *slot = value,
            (Some(value), None) => c.values.push((master.clone(), value)),
            (None, _) if deletes => c.values.retain(|(m, _)| *m != master),
            (None, _) => {}
        }
        if c.values.is_empty() {
            contexts.remove(at);
        }
        Ok(())
    })?;
    let now = if deletes { None } else { value.or(previous) };
    let mut out = context_json(&text, &wanted);
    out.insert("value".into(), json!(now));
    out.insert("previous".into(), json!(previous));
    out.insert("master".into(), json!(master));
    Ok(Value::Object(out))
}

fn contexts(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.contexts", v)?;
    let font = s.font()?;
    let master = master(&p, font)?;
    let source = metrics_source(font, &master).map_or(master.as_str(), |m| m.id.as_str());
    let data = s.glyph_data()?;
    let (mut read, mut other) = (Vec::new(), Vec::new());
    for c in &font.kerning.context {
        let Some(value) = c.value(source) else { continue };
        match KernPattern::parse(&c.context) {
            Some(pattern) => {
                let mut entry = context_json(&c.context, &pattern);
                entry.insert("value".into(), json!(value));
                if let Some(mark) = mark_in(font, &data, &pattern) {
                    entry.insert("mark".into(), json!(mark));
                }
                read.push(Value::Object(entry));
            }
            None => other.push(json!({"context": c.context, "value": value})),
        }
    }
    Ok(json!({"master": master, "from": source, "contexts": read, "notRead": other}))
}
