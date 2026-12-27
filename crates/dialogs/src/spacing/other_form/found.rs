//! What the rule for a letter beside another one makes of the line. It is written into a copy of the font, whose features are
//! compiled and set the letters around the cursor: only a rule that shows the form there is offered.

use std::collections::BTreeSet;

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::prelude::SessionFeaturesExt as _;
use glyphcraft_kit::engine::preview_shapers::shaper_of;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_textlayout::{Direction, Item, Options, Shaping, Text, layout, tag};

pub const FEATURE: &str = "calt";
const ADD: &str = "font.features.addRule";
const SET: &str = "font.features.setRule";
/// What the comment beside the rules in the code calls them.
const MAKER: &str = "Another Form";
/// The most rules of the feature that are looked through, and the most letters read of one of their sets.
const MOST_RULES: usize = 1_000;
const MOST_LETTERS: usize = 5_000;

#[derive(Clone, Debug)]
pub struct Question {
    /// The letters around the cursor as they were typed, and the place of the one after it.
    pub line: Vec<String>,
    pub at: usize,
    /// The letter that changes: 0 for the one before the cursor, 1 for the one after it.
    pub side: usize,
    /// None is chosen yet.
    pub form: Option<String>,
    /// The two letters as the features show them now.
    pub shown: [String; 2],
    /// The letters it changes beside, the one at the cursor among them.
    pub neighbors: Vec<String>,
    /// Every letter that has such a form changes.
    pub every: bool,
    pub master: String,
    pub right_to_left: bool,
    pub features: Vec<String>,
    pub language: Option<(String, String)>,
}

impl Question {
    /// The letter that changes and the one beside it, as they were typed.
    fn pair(&self) -> Option<(&str, &str)> {
        let (before, after) = (self.line.get(self.at.checked_sub(1)?)?, self.line.get(self.at)?);
        Some(if self.side == 0 { (before, after) } else { (after, before) })
    }

    /// The place in the line of the letter that changes.
    fn place(&self) -> usize {
        if self.side == 0 { self.at.saturating_sub(1) } else { self.at }
    }

    /// The letter stays as it was typed, where the features change it now.
    fn keeps(&self) -> bool {
        self.pair().is_some_and(|(letter, _)| self.form.as_deref() == Some(letter))
    }
}

/// A line of letters as the features set it.
#[derive(Clone, Default)]
pub struct Run {
    /// The place in the line of each letter, its glyph and where it begins, in font units.
    pub letters: Vec<(usize, String, f64)>,
    pub from: f64,
    pub to: f64,
}

#[derive(Default)]
pub struct Found {
    pub now: Run,
    /// With the rule; `None` until a form is chosen, or when no rule shows it.
    pub then: Option<Run>,
    /// The place in the line of the letter that changes.
    pub place: usize,
    /// The letters that change and what they become.
    pub changes: Vec<(String, String)>,
    /// The command that does it.
    pub make: Option<(&'static str, Value)>,
    /// The rule in the code.
    pub rule: String,
    /// The feature was code of the app until now.
    pub took_over: bool,
    pub problem: Option<String>,
}

/// A name in the part every form of a letter has, and its ending with the point: `one` and `.osf`.
fn parted(name: &str) -> (&str, &str) {
    let end = name.char_indices().skip(1).find(|(_, c)| *c == '.').map_or(name.len(), |(at, _)| at);
    name.split_at_checked(end).unwrap_or((name, ""))
}

/// The other forms of a letter that the font has, in its order. The letter that was typed is one where another is shown.
pub fn forms(font: &Font, typed: &str, shown: &str) -> Vec<String> {
    let (stem, _) = parted(typed);
    let same = |name: &str| parted(name).0 == stem && name != shown;
    font.glyphs.iter().filter(|glyph| glyph.export && same(&glyph.name)).map(|glyph| glyph.name.to_string()).collect()
}

/// The letters that change with `from`, which becomes `to`: those with the same ending that have the same form.
fn changes(font: &Font, from: &str, to: &str, every: bool) -> Vec<(String, String)> {
    let own = vec![(from.to_owned(), to.to_owned())];
    let (stem, ending) = parted(from);
    let Some(new) = to.strip_prefix(stem).filter(|_| every) else { return own };
    let has = |name: &str| font.glyph(name).is_some_and(|glyph| glyph.export);
    let pair = |name: &str| {
        let (stem, own) = parted(name);
        let form = format!("{stem}{new}");
        (own == ending && form != name && has(name) && has(&form)).then(|| (name.to_owned(), form))
    };
    let all: Vec<_> = font.glyphs.iter().filter_map(|glyph| pair(&glyph.name)).collect();
    if all.is_empty() { own } else { all }
}

/// The line as the features of the session's font set it.
fn shaped(session: &mut Session, question: &Question) -> Result<Run, String> {
    session.execute("font.features.compile", &json!({})).map_err(|e| plain(&e))?;
    let state = session.feature_state();
    let shaper = match state.as_ref().and_then(|state| state.preview.as_ref()) {
        Some(preview) => Some(shaper_of(preview)?),
        None => {
            let wrong = state.as_ref().and_then(|state| state.diagnostics.iter().find(|found| found.diagnostic.is_error()));
            if let Some(wrong) = wrong {
                return Err(format!("The feature code has an error: {}", wrong.diagnostic.message));
            }
            None
        }
    };
    let mut active: Vec<_> = question.features.iter().filter_map(|on| tag(on)).collect();
    active.extend(tag(FEATURE).filter(|own| !active.contains(own)));
    let localized = question.language.as_ref().and_then(|(script, language)| Some((tag(script)?, tag(language)?)));
    let mut text = Text::new();
    text.insert(0, question.line.iter().map(|name| Item::glyph(name)).collect()).map_err(|e| e.to_string())?;
    let options = Options {
        direction: if question.right_to_left { Direction::Rtl } else { Direction::Ltr },
        cursive: true,
        single_line: true,
        shaping: shaper.as_ref().map(|shaper| Shaping { shaper: shaper.as_ref(), active: &active, localized }),
        ..Options::default()
    };
    let font = session.font().map_err(|e| plain(&e))?;
    let laid = layout(font, &question.master, &text, &options).map_err(|e| e.to_string())?;
    let mut run = Run { letters: Vec::new(), from: f64::INFINITY, to: f64::NEG_INFINITY };
    for (at, placed) in laid.placed.iter().enumerate() {
        run.from = run.from.min(placed.x);
        run.to = run.to.max(placed.x + placed.advance);
        run.letters.extend(placed.glyph.iter().map(|glyph| (at, glyph.to_string(), placed.x)));
        run.letters.extend(placed.extra.iter().map(|(glyph, x, _)| (at, glyph.to_string(), *x)));
    }
    if run.from > run.to {
        (run.from, run.to) = (0.0, 0.0);
    }
    Ok(run)
}

/// One letter by its name, several as a list.
fn letters(names: &[String]) -> Value {
    match names {
        [one] => json!(one),
        several => json!(several),
    }
}

fn glyphs(item: &Value) -> Vec<&str> {
    item["glyphs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// The glyphs of each letter of a part of a rule.
fn names(items: &Value) -> Vec<Vec<&str>> {
    items.as_array().into_iter().flatten().map(glyphs).collect()
}

/// Ways to write the rule, the plainest first. Which of them shows the form depends on the rules that are there: the first
/// that fits a letter counts, and a feature before may have changed one of the two already.
fn ways(session: &mut Session, question: &Question, changes: &[(String, String)]) -> Result<Vec<(&'static str, Value)>, EngineError> {
    let Some((letter, neighbor)) = question.pair() else { return Ok(Vec::new()) };
    let keeps = question.keeps();
    let (from, to): (Vec<String>, Vec<String>) = changes.iter().cloned().unzip();
    let beside = if question.side == 0 { "after" } else { "before" };
    let rule = |from: &[String], neighbors: &[String]| {
        let mut rule = json!({ "input": [letters(from)], beside: [letters(neighbors)], "maker": MAKER, "takeOver": true });
        if keeps {
            rule["exception"] = json!(true);
        } else {
            rule["results"] = json!([letters(&to)]);
        }
        rule
    };
    let at = |mut rule: Value, key: &str, place: &str| {
        rule[key] = json!(place);
        (ADD, rule)
    };
    let plain = rule(&from, &question.neighbors);
    let mut ways = Vec::new();
    let there = json!({ "feature": FEATURE, "glyph": letter, "limit": MOST_RULES, "glyphs": MOST_LETTERS });
    let there = session.query("font.features.rules", &there)?;
    let there: Vec<&Value> = there["rules"].as_array().into_iter().flatten().filter(|rule| rule["editable"] == json!(true)).collect();
    let wanted: BTreeSet<&str> = question.neighbors.iter().map(String::as_str).collect();
    let other = if question.side == 0 { "before" } else { "after" };
    // The same rule with another form gets this one.
    let same = there.iter().find(|rule| {
        rule["change"] == json!("single")
            && names(&rule["input"]) == [from.iter().map(String::as_str).collect::<Vec<_>>()]
            && names(&rule[other]).is_empty()
            && rule["also"].as_array().is_none_or(Vec::is_empty)
            && matches!(names(&rule[beside]).as_slice(), [one] if one.iter().copied().collect::<BTreeSet<_>>() == wanted)
    });
    if let Some(id) = same.and_then(|rule| rule["id"].as_str()).filter(|_| !keeps) {
        ways.push((SET, json!({ "id": id, "results": [letters(&to)], "takeOver": true })));
    }
    ways.push(at(plain.clone(), "feature", FEATURE));
    let first = there.iter().find(|rule| names(&rule["input"]).iter().flatten().any(|name| *name == letter));
    if let Some(id) = first.and_then(|rule| rule["id"].as_str()) {
        ways.push(at(plain, "above", id));
    }
    let [before, after] = &question.shown;
    let (now, beside_now) = if question.side == 0 { (before, after) } else { (after, before) };
    let mut neighbors = question.neighbors.clone();
    if beside_now != neighbor && !neighbors.contains(beside_now) {
        neighbors.push(beside_now.clone());
        ways.push(at(rule(&from, &neighbors), "feature", FEATURE));
    }
    // A ligature it went into is no form of it.
    if now != letter && parted(now).0 == parted(letter).0 && !keeps && !question.every {
        ways.push(at(rule(std::slice::from_ref(now), &neighbors), "feature", FEATURE));
    }
    Ok(ways)
}

/// Asks `session`, which is a copy.
pub fn found(session: &mut Session, question: &Question) -> Result<Found, String> {
    let mut found = Found { now: shaped(session, question)?, place: question.place(), ..Found::default() };
    let Some((form, (letter, _))) = question.form.as_deref().zip(question.pair()) else { return Ok(found) };
    found.changes = changes(session.font().map_err(|e| plain(&e))?, letter, form, question.every);
    for (command, params) in ways(session, question, &found.changes).map_err(|e| plain(&e))? {
        let mut copy = Session::from(session.detached().map_err(|e| plain(&e))?.session());
        let reply = match copy.execute(command, &params) {
            Ok(reply) => reply,
            Err(e) => {
                found.problem.get_or_insert(plain(&e));
                continue;
            }
        };
        if reply["disabled"] == json!(true) {
            found.problem = Some(format!("The feature {FEATURE} is turned off. Turn it on in Font Info › Features"));
            return Ok(found);
        }
        let then = shaped(&mut copy, question)?;
        if then.letters.iter().any(|(at, glyph, _)| *at == found.place && glyph == form) {
            found.then = Some(then);
            found.make = Some((command, params));
            found.rule = reply["text"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            found.took_over = reply["tookOver"] == json!(true);
            found.problem = None;
            return Ok(found);
        }
    }
    found.problem.get_or_insert_with(|| "Another rule already decides about these letters. Change it in Font Info › Features".to_owned());
    Ok(found)
}
