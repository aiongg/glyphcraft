//! Which features change the held letter: those with a rule that has the letter in what it changes.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Features as Code;
use serde_json::{Value, json};

use crate::places::PlaceCx;
use crate::places::features::book::{self, Does, Rule, Set};
use crate::places::proof::effects::Sample;
use crate::places::shared::order::Order;

/// Rules looked at, glyphs of a set that come with them, and sets longer than that which are read whole.
const RULES: usize = 200;
const GLYPHS: usize = 24;
const WHOLE: usize = 12;
/// Letters of an example, on each side.
const SHOWN: usize = 4;

struct Of {
    code: Arc<Code>,
    order: Rc<Order>,
    glyph: Arc<str>,
}

/// The features that change one letter, each with what the first such rule does to it.
#[derive(Default)]
pub struct Changes {
    of: Option<Of>,
    pub list: Vec<(String, Option<Sample>)>,
}

impl Changes {
    /// Follows the held letter and the feature code.
    pub fn sync(&mut self, glyph: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let (code, order) = (Arc::clone(&cx.view.doc.font.features), Rc::clone(&cx.view.doc.order));
        if self.of.as_ref().is_some_and(|of| Arc::ptr_eq(&of.code, &code) && Rc::ptr_eq(&of.order, &order) && of.glyph == *glyph) {
            return;
        }
        self.of = Some(Of { code, order, glyph: Arc::clone(glyph) });
        self.list.clear();
        if glyph.is_empty() {
            return;
        }
        let ask = json!({ "glyph": &**glyph, "limit": RULES, "glyphs": GLYPHS });
        let reply = cx.query("font.features.rules", &ask).unwrap_or_default();
        let mut whole = 0;
        for value in reply.get("rules").and_then(Value::as_array).into_iter().flatten() {
            if value.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let tags: Vec<String> = tags(value).into_iter().filter(|tag| self.list.iter().all(|(t, _)| t != tag)).collect();
            let Some(mut rule) = Rule::read(value).filter(|rule| !tags.is_empty() && acts(rule)) else { continue };
            let cut = |set: &Set| set.count > set.glyphs.len();
            if place(&rule, glyph).is_none() && rule.input.iter().any(cut) && whole < WHOLE {
                whole += 1;
                if let Some(all) = book::whole(cx, &rule.id) {
                    rule = all;
                }
            }
            if let Some(at) = place(&rule, glyph) {
                let sample = sample(&rule, at);
                self.list.extend(tags.into_iter().map(|tag| (tag, sample.clone())));
            }
        }
    }
}

/// The features whose code runs the rule.
fn tags(value: &Value) -> Vec<String> {
    let own = value.get("feature").and_then(Value::as_str);
    let users = value.get("usedIn").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut out: Vec<String> = Vec::new();
    for tag in own.into_iter().chain(users) {
        if !out.iter().any(|t| t == tag) {
            out.push(tag.to_string());
        }
    }
    out
}

fn acts(rule: &Rule) -> bool {
    !matches!(rule.does, Does::Not | Does::Runs | Does::Code)
}

/// Where the letter stands in what the rule changes: the set, and the place in it.
fn place(rule: &Rule, glyph: &str) -> Option<(usize, usize)> {
    rule.input.iter().enumerate().find_map(|(at, set)| Some((at, set.glyphs.iter().position(|g| **g == *glyph)?)))
}

/// What the rule makes of the letter; `None` where the rule does not say.
fn sample(rule: &Rule, (at, nth): (usize, usize)) -> Option<Sample> {
    if !matches!(rule.does, Does::Form | Does::Join | Does::Split | Does::Choice) {
        return None;
    }
    let from = rule.input.get(at)?;
    let letter = |(i, set): (usize, &Set)| set.glyphs.get(if i == at { nth } else { 0 }).cloned();
    let before: Vec<Arc<str>> = rule.input.iter().enumerate().filter_map(letter).take(SHOWN).collect();
    // A set of letters becomes a set of forms in the same order, or all of them one form.
    let form = |set: &Set| set.glyphs.get(if set.count == from.count { nth } else { 0 }).cloned();
    let after: Vec<Arc<str>> = match rule.does {
        Does::Choice => rule.results.iter().flat_map(|set| set.glyphs.iter().cloned()).take(SHOWN).collect(),
        _ => rule.results.iter().filter_map(form).take(SHOWN).collect(),
    };
    (!before.is_empty() && !after.is_empty()).then_some(Sample { before, after, here: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_of_a_set_becomes_the_form_at_its_place() {
        let set = |names: &[&str]| json!({"text": "", "glyphs": names, "count": names.len()});
        let value = json!({
            "id": "x", "entry": {"kind": "feature", "name": "smcp", "index": 0}, "kind": "single", "feature": "smcp",
            "usedIn": ["c2sc", "smcp"], "input": [set(&["a", "b"])], "results": [set(&["a.sc", "b.sc"])], "range": [0, 1],
        });
        let rule = Rule::read(&value).unwrap();
        let made = sample(&rule, place(&rule, "b").unwrap()).unwrap();
        assert_eq!((made.before, made.after), (vec![Arc::from("b")], vec![Arc::from("b.sc")]));
        assert_eq!(tags(&value), ["smcp", "c2sc"]);
        assert_eq!(place(&rule, "a.sc"), None, "the rule makes this letter, it does not change it");
    }
}
