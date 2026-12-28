//! The examples over the code of a feature: what its substitutions do to the letters. The rules are read on a copy of the font,
//! after a pause in typing.

use std::ops::Range;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Value, json};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::{Example, Piece};

use crate::code::Fault;
use crate::features::Key;

/// The most rules read for one feature.
const MAX_RULES: usize = 100;
/// The most examples, and the most letters of one side of one.
const MAX_EXAMPLES: usize = 60;
const MAX_LETTERS: usize = 8;

/// A glyph of an example; `None` for one the font doesn't have. With whether it only stands beside the rule.
type Letter = (Option<String>, bool);

/// One example as the rules say it.
pub struct Said {
    /// The entry its rule stands in, and where in its code.
    pub key: Key,
    pub bytes: Range<usize>,
    from: Vec<Letter>,
    to: Vec<Letter>,
}

#[derive(Default)]
pub struct Examples {
    read: Beside<(Key, Vec<Said>)>,
}

impl Examples {
    /// The examples of the feature `key`. While `typing`, those of before.
    pub fn get(&self, ui: &egui::Ui, cx: &Cx<'_>, key: &Key, typing: bool) -> Option<std::rc::Rc<Result<(Key, Vec<Said>), String>>> {
        let of = key.clone();
        let about = format!("{}:{}", key.name, key.index);
        let fresh = if typing { None } else { self.read.get(ui, cx, &about, move |session| read(session, of)) };
        fresh.or_else(|| self.read.last(cx)).filter(|read| read.as_ref().as_ref().is_ok_and(|(of, _)| of == key))
    }
}

/// What is drawn for `said`, with the letters of the current master; a rule where an error stands is one with a mistake.
pub fn drawn(cx: &Cx<'_>, said: &[Said], faults: &[Fault]) -> Vec<Example> {
    let Some((doc, font)) = cx.doc().zip(cx.font()) else { return Vec::new() };
    let Some(master) = cx.master() else { return Vec::new() };
    let piece = |(name, pale): &Letter| {
        let path = name.as_deref().and_then(|name| cx.letters.outline(doc, name, master));
        let advance = name.as_deref().and_then(|name| font.glyph(name)?.layer(master)).map_or(0.0, |layer| layer.width);
        Piece { path, advance, pale: *pale }
    };
    let names = |letters: &[Letter]| letters.iter().map(|(name, _)| name.as_deref().unwrap_or("?")).collect::<Vec<_>>().join(" ");
    said.iter()
        .map(|said| {
            let wrong = faults.iter().any(|fault| {
                fault.error && fault.entry.as_ref() == Some(&said.key) && fault.range.start < said.bytes.end && said.bytes.start < fault.range.end
            });
            let missing = said.from.iter().chain(&said.to).any(|(name, _)| name.is_none());
            let mut to: Vec<Piece> = said.to.iter().map(piece).collect();
            if wrong && !missing {
                to = vec![Piece::default()];
            }
            let told = format!("{} → {}", names(&said.from), if wrong && !missing { "?".to_owned() } else { names(&said.to) });
            Example { from: said.from.iter().map(piece).collect(), to, bad: wrong || missing, told }
        })
        .collect()
}

fn read(session: &mut Session, key: Key) -> Result<(Key, Vec<Said>), String> {
    // With the rules of the lookups the feature runs.
    let params = json!({"feature": key.name, "limit": MAX_RULES, "glyphs": MAX_EXAMPLES});
    let answer = session.query("font.features.rules", &params).map_err(|e| glyphcraft_kit::plain(&e))?;
    let mut said = Vec::new();
    for rule in answer.get("rules").and_then(Value::as_array).into_iter().flatten() {
        if said.len() >= MAX_EXAMPLES {
            break;
        }
        examples_of(rule, &mut said);
    }
    said.truncate(MAX_EXAMPLES);
    Ok((key, said))
}

/// The examples of one rule: none for one that moves or spaces letters, or can't be shown.
fn examples_of(rule: &Value, out: &mut Vec<Said>) {
    let text = |name: &str| rule.get(name).and_then(Value::as_str).unwrap_or_default();
    let kind = if text("kind") == "contextual" { text("change") } else { text("kind") };
    if !matches!(kind, "single" | "ligature" | "multiple" | "alternates") {
        return;
    }
    let items = |name: &str| rule.get(name).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let glyphs = |item: &Value| -> Vec<String> {
        let names = item.get("glyphs").and_then(Value::as_array).into_iter().flatten();
        names.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let first = |item: &Value, pale: bool| (glyphs(item).into_iter().next(), pale);
    let (input, results) = (items("input"), items("results"));
    if input.is_empty() || results.is_empty() {
        return;
    }
    let Some(key) = rule.get("entry").and_then(Key::read) else { return };
    let place = |at: usize| rule.get("range")?.get(at)?.as_u64().and_then(|at| usize::try_from(at).ok());
    let bytes = place(0).unwrap_or(0)..place(1).unwrap_or(0);
    let beside = |name: &str| items(name).iter().take(MAX_LETTERS).map(|item| first(item, true)).collect::<Vec<_>>();
    let (before, after) = (beside("before"), beside("after"));
    let mut add = |from: Vec<Letter>, to: Vec<Letter>| {
        let around = |middle: Vec<Letter>| before.iter().cloned().chain(middle).chain(after.iter().cloned()).collect();
        out.push(Said { key: key.clone(), bytes: bytes.clone(), from: around(from), to: around(to) });
    };
    // A class for a class: each letter has its own.
    if kind == "single"
        && let ([one], [other]) = (input, results)
    {
        let (from, to) = (glyphs(one), glyphs(other));
        if from.len() > 1 && from.len() == to.len() {
            for (from, to) in from.into_iter().zip(to) {
                add(vec![(Some(from), false)], vec![(Some(to), false)]);
            }
            return;
        }
    }
    let from = input.iter().take(MAX_LETTERS).map(|item| first(item, false)).collect();
    let to = results.iter().take(MAX_LETTERS).map(|item| first(item, false)).collect();
    add(from, to);
}
