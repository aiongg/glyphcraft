//! The two letters one compares the held one with: a straight and a round one of its own script and case to begin
//! with, then the person's choice, kept for each script and case.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::scripts::{beside, script_of};

/// Most scripts and cases kept, and the longest name.
const KEPT: usize = 200;
const NAME: usize = 200;

/// The choices, by script and case.
#[derive(Clone, Default)]
pub struct Compare {
    chosen: BTreeMap<String, [String; 2]>,
}

/// The script and case of a glyph, as the choice is kept under.
fn group(doc: &Doc, name: &str) -> String {
    let entry = doc.order.entry(name);
    let code = |name: &str| doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    let c = code(name).or_else(|| entry.and_then(|e| code(&e.base)));
    let script = c.and_then(script_of).unwrap_or("");
    let case = match c {
        _ if entry.is_some_and(|e| e.kind == Kind::Figure) => "figure",
        Some(c) if c.is_uppercase() => "upper",
        _ => "lower",
    };
    format!("{script}.{case}")
}

impl Compare {
    /// The two letters for `name`; the letter itself where the font has none to give.
    pub fn of(&self, doc: &Doc, name: &Arc<str>) -> [Arc<str>; 2] {
        let plain = beside(doc, name);
        let chosen = self.chosen.get(&group(doc, name));
        let one = |i: usize| -> Arc<str> {
            let kept = chosen.and_then(|two| two.get(i)).filter(|n| doc.font.glyph(n).is_some()).map(|n| Arc::from(n.as_str()));
            kept.or_else(|| plain.get(i).cloned().flatten()).unwrap_or_else(|| Arc::clone(name))
        };
        [one(0), one(1)]
    }

    /// Takes the person's letter for one of the two.
    pub fn set(&mut self, doc: &Doc, name: &Arc<str>, at: usize, letter: &str) {
        let now = self.of(doc, name);
        let mut two = now.map(|n| n.to_string());
        if let Some(slot) = two.get_mut(at) {
            *slot = letter.to_string();
        }
        let key = group(doc, name);
        if self.chosen.len() < KEPT || self.chosen.contains_key(&key) {
            self.chosen.insert(key, two);
        }
    }

    pub fn save(&self) -> Value {
        Value::Object(self.chosen.iter().map(|(key, two)| (key.clone(), json!(two))).collect::<Map<_, _>>())
    }

    /// The value is untrusted.
    pub fn restore(&mut self, value: Option<&Value>) {
        let short = |v: &Value| v.as_str().filter(|s| s.len() <= NAME).map(str::to_string);
        for (key, two) in value.and_then(Value::as_object).into_iter().flatten().take(KEPT) {
            let two = two.as_array().and_then(|two| Some([short(two.first()?)?, short(two.get(1)?)?]));
            if let Some(two) = two.filter(|_| key.len() <= NAME) {
                self.chosen.insert(key.clone(), two);
            }
        }
    }
}
