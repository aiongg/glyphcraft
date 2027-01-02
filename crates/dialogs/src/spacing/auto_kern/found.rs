//! What Auto Kern proposes for the pairs that are asked about.

use std::collections::{HashMap, HashSet};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Font, glyph_props};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_textlayout::Item;
use glyphcraft_textlayout::text::parse;
use glyphcraft_widgets::blocks::{Kern, PairRow};

use super::super::pairs::{both, letter};
use super::super::preview::{Said, sentence};

/// The most pairs at once in all masters together, as the command takes them.
const MOST_PAIRS: usize = 1_000_000;
/// The most letters of a text.
pub const MOST_LETTERS: usize = 10_000;
/// The most characters named that the font lacks.
const NAMED: usize = 8;

/// Which pairs are measured.
#[derive(Clone, Debug)]
pub enum Pairs {
    /// Stored ones, their sides as the commands spell them, and their direction. Their values are made anew.
    Stored(Vec<(String, String)>, &'static str),
    /// Each of these glyphs with each.
    Letters(Vec<String>),
    /// The letters that stand beside each other in a text.
    Text(String),
}

/// What is asked.
#[derive(Clone, Debug)]
pub struct Question {
    pub pairs: Pairs,
    pub masters: Vec<String>,
    /// The same smallest gap for all pairs, in place of the white between the letters.
    pub smallest_gap: bool,
    pub round: f64,
    /// Values smaller than this are left out.
    pub least: f64,
}

/// One pair in one master.
pub struct Row {
    /// The sides as the commands spell them: a glyph's name or `@group`.
    pub left: String,
    pub right: String,
    /// The two letters it is shown with, in the order they are read.
    pub letters: [Option<String>; 2],
    pub master: String,
    /// `None` where the pair has no value.
    pub was: Option<f64>,
    pub then: Option<f64>,
}

impl Question {
    /// The most pairs in each master.
    pub fn most_pairs(&self) -> usize {
        MOST_PAIRS / self.masters.len().max(1)
    }
}

impl Row {
    fn size(&self) -> f64 {
        (self.then.unwrap_or(0.0) - self.was.unwrap_or(0.0)).abs()
    }

    pub fn named(&self) -> Value {
        json!({ "left": self.left, "right": self.right, "master": self.master })
    }
}

pub struct Found {
    /// The pairs that change, the largest change first.
    pub rows: Vec<Row>,
    /// Pairs that would change, but by less than was asked for.
    pub small: Vec<Row>,
    /// The same pairs as `rows`, as the list shows them.
    pub shown: Vec<PairRow>,
    /// How many pairs keep the value they have, and how many need none.
    kept: usize,
    needless: usize,
    /// What is said about a whole master or the text, and why pairs can't be measured.
    pub notes: Vec<Said>,
    /// The parameters of `kerning.autoKern` that gave this, without `apply`.
    pub params: Value,
}

impl Found {
    fn none(notes: Vec<Said>, params: Value) -> Found {
        Found { rows: Vec::new(), small: Vec::new(), shown: Vec::new(), kept: 0, needless: 0, notes, params }
    }

    /// Why there are no rows.
    pub fn why_none(&self) -> &'static str {
        match (self.kept, self.needless) {
            (0, 0) => "No pairs",
            (kept, needless) if kept >= needless => "Already kerned",
            _ => "No kerning needed",
        }
    }
}

/// The pairs of a text. Letters with a space between them are none.
fn beside(font: &Font, data: &GlyphData, text: &str, notes: &mut Vec<Said>) -> Result<Vec<(String, String)>, String> {
    let items = parse(font, text, MOST_LETTERS).map_err(|e| e.to_string())?;
    let (mut pairs, mut last) = (Vec::new(), None::<String>);
    let mut missing: Vec<String> = Vec::new();
    let mut lacked = |named: String| {
        if !missing.contains(&named) && missing.len() < NAMED {
            missing.push(named);
        }
    };
    for item in items {
        last = match item {
            Item::Glyph { typed: Some(typed), .. } if typed.is_whitespace() => None,
            // A name the font has no glyph for, as the tab holds a letter it lacks.
            Item::Glyph { name, .. } if font.glyph(&name).is_none() => {
                let character = data.record(&name).and_then(|record| record.unicode).and_then(char::from_u32);
                lacked(character.map_or_else(|| name.to_string(), String::from));
                None
            }
            Item::Glyph { name, .. } => {
                pairs.extend(last.map(|last| (last, name.to_string())));
                Some(name.to_string())
            }
            Item::Missing(character) => {
                if !character.is_whitespace() {
                    lacked(character.to_string());
                }
                None
            }
            _ => None,
        };
    }
    if !missing.is_empty() {
        notes.push(Said::Message(format!("The font has no {}", missing.join(", "))));
    }
    let mut seen = HashSet::new();
    pairs.retain(|pair| seen.insert(pair.clone()));
    Ok(pairs)
}

/// Asks `session`, which is a copy, for the values.
pub fn found(session: &mut Session, question: &Question) -> Result<Found, String> {
    let data = session.glyph_data().map_err(|e| plain(&e))?;
    let font = session.font().map_err(|e| plain(&e))?.clone();
    let mut notes = Vec::new();
    // Glyphs without a direction, such as points and figures, go with the letters.
    let reads_left = |names: &mut dyn Iterator<Item = &String>| {
        let directions = names.filter_map(|name| font.glyph(name)).filter_map(|glyph| glyph_props(glyph, &data, false).direction.value);
        directions.map(|direction| direction.to_string()).find(|direction| direction == "LTR" || direction == "RTL").is_some_and(|one| one == "RTL")
    };
    let mut params = json!({
        "masters": question.masters, "touching": question.smallest_gap, "whole": question.smallest_gap,
        "round": question.round, "minKern": question.least,
        "keepExisting": !matches!(question.pairs, Pairs::Stored(..)),
    });
    let mut put = |name: &str, value: Value| {
        if let Some(params) = params.as_object_mut() {
            params.insert(name.to_owned(), value);
        }
    };
    let direction = match &question.pairs {
        Pairs::Stored(pairs, direction) => {
            put("pairs", json!(pairs));
            *direction
        }
        Pairs::Letters(names) => {
            put("glyphsLeft", json!(names));
            put("glyphsRight", json!(names));
            if reads_left(&mut names.iter()) { "rtl" } else { "ltr" }
        }
        Pairs::Text(text) => {
            let pairs = beside(&font, &data, text, &mut notes)?;
            if pairs.is_empty() {
                return Ok(Found::none(notes, params));
            }
            let direction = if reads_left(&mut pairs.iter().map(|(first, _)| first)) { "rtl" } else { "ltr" };
            put("pairs", json!(pairs));
            direction
        }
    };
    put("direction", json!(direction));
    let mut asked = params.clone();
    if let Some(asked) = asked.as_object_mut() {
        asked.insert("apply".to_owned(), json!(false));
    }
    let answer = session.execute("kerning.autoKern", &asked).map_err(|e| plain(&e))?;
    let mut found = Found::none(notes, params);
    read(&answer, &font, question, direction == "rtl", &mut found);
    Ok(found)
}

fn read(answer: &Value, font: &Font, question: &Question, right_to_left: bool, found: &mut Found) {
    let index = KernIndex::new(font);
    let direction = if right_to_left { Direction::Rtl } else { Direction::Ltr };
    let mut skips: HashMap<String, usize> = HashMap::new();
    for pair in answer.get("pairs").and_then(Value::as_array).into_iter().flatten() {
        let word = |key: &str| pair.get(key).and_then(Value::as_str);
        let (Some(left), Some(right), Some(master), Some(result)) = (word("left"), word("right"), word("master"), word("result")) else { continue };
        let was = pair.get("previous").and_then(Value::as_f64);
        let then = match result {
            "set" => pair.get("value").and_then(Value::as_f64),
            "removed" => None,
            "kept" => {
                found.kept += 1;
                continue;
            }
            _ => {
                found.needless += 1;
                continue;
            }
        };
        if was == then {
            found.kept += 1;
            continue;
        }
        // One that stands for a group is shown with the letters that were asked for.
        let asked = pair.get("for").and_then(|all| all.get(0));
        let shown = |at: usize, side: &str, position: Position| {
            let own = asked.and_then(|sides| sides.get(at)).and_then(Value::as_str).filter(|own| !own.starts_with('@'));
            own.map(str::to_owned).or_else(|| letter(&index, direction, position, side))
        };
        let row = Row {
            letters: [shown(0, left, Position::First), shown(1, right, Position::Second)],
            left: left.to_owned(),
            right: right.to_owned(),
            master: master.to_owned(),
            was,
            then,
        };
        // A pair with a value doesn't lose it because the new one is small.
        if question.least > 0.0 && was.is_some() && then.unwrap_or(0.0) == 0.0 {
            found.needless += 1;
            found.small.push(row);
        } else {
            found.rows.push(row);
        }
    }
    for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
        let Some(reason) = skipped.get("reason").and_then(Value::as_str) else { continue };
        if skipped.get("left").is_some() {
            *skips.entry(reason.to_owned()).or_default() += 1;
        } else {
            found.notes.push(Said::Reason(reason.to_owned()));
        }
    }
    found.rows.sort_by(|one, other| other.size().total_cmp(&one.size()));
    let several = question.masters.len() > 1;
    let shown = found.rows.iter().map(|row| PairRow {
        letters: row.letters.clone(),
        master: row.master.clone(),
        right_to_left,
        sides: both(&row.left, &row.right),
        kern: row.was.map_or(Kern::At(row.then.unwrap_or(0.0)), |was| Kern::To(was, row.then.unwrap_or(0.0))),
        same_as: String::new(),
        note: font.masters.iter().find(|master| several && master.id == row.master).map_or_else(String::new, |master| master.name.clone()),
    });
    found.shown = shown.collect();
    let mut skips: Vec<(String, usize)> = skips.into_iter().collect();
    skips.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| sentence(&one.0).cmp(&sentence(&other.0))));
    found.notes.extend(skips.into_iter().map(|(why, count)| Said::Pairs(count, why)));
}
