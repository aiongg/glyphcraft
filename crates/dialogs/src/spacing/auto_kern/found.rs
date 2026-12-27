//! What Auto Kern proposes for the pairs that are asked about.

use std::collections::{HashMap, HashSet};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, glyph_props};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, facing};
use glyphcraft_textlayout::Item;
use glyphcraft_textlayout::text::parse;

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
    pub right_to_left: bool,
    /// How many pairs stay as they are, and why.
    pub stay: Vec<(String, usize)>,
    /// What is said about a whole master or the text.
    pub notes: Vec<String>,
    /// The parameters of `kerning.autoKern` that gave this, without `apply`.
    pub params: Value,
}

/// The pairs of a text. Letters with a space between them are none.
fn beside(font: &Font, text: &str, notes: &mut Vec<String>) -> Result<Vec<(String, String)>, String> {
    let items = parse(font, text, MOST_LETTERS).map_err(|e| e.to_string())?;
    let (mut pairs, mut last) = (Vec::new(), None::<String>);
    let mut missing = String::new();
    for item in items {
        last = match item {
            Item::Glyph { typed: Some(typed), .. } if typed.is_whitespace() => None,
            Item::Glyph { name, .. } => {
                pairs.extend(last.map(|last| (last, name.to_string())));
                Some(name.to_string())
            }
            Item::Missing(character) => {
                if !character.is_whitespace() && !missing.contains(character) && missing.chars().count() < NAMED {
                    missing.push(character);
                }
                None
            }
            _ => None,
        };
    }
    if !missing.is_empty() {
        let named: Vec<String> = missing.chars().map(String::from).collect();
        notes.push(format!("The font has no {}", named.join(", ")));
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
            let pairs = beside(&font, text, &mut notes)?;
            if pairs.is_empty() {
                notes.push("No two letters stand beside each other in this text".to_owned());
                return Ok(Found { rows: Vec::new(), small: Vec::new(), right_to_left: false, stay: Vec::new(), notes, params });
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
    let mut found = Found { rows: Vec::new(), small: Vec::new(), right_to_left: direction == "rtl", stay: Vec::new(), notes, params };
    read(&answer, &font, question.least, &mut found);
    Ok(found)
}

fn read(answer: &Value, font: &Font, least: f64, found: &mut Found) {
    let index = KernIndex::new(font);
    let direction = if found.right_to_left { Direction::Rtl } else { Direction::Ltr };
    let letter = |side: &str, position: Position| match side.strip_prefix('@') {
        None => Some(side.to_owned()),
        Some(group) => {
            let facing = facing(direction, position);
            index.members(facing, group).find(|name| *name == group).or_else(|| index.members(facing, group).next()).map(str::to_owned)
        }
    };
    let little = if least > 0.0 { format!("need none, or less than {least}") } else { "need none".to_owned() };
    let mut stay: HashMap<String, usize> = HashMap::new();
    for pair in answer.get("pairs").and_then(Value::as_array).into_iter().flatten() {
        let word = |key: &str| pair.get(key).and_then(Value::as_str);
        let (Some(left), Some(right), Some(master), Some(result)) = (word("left"), word("right"), word("master"), word("result")) else { continue };
        let was = pair.get("previous").and_then(Value::as_f64);
        let then = match result {
            "set" => pair.get("value").and_then(Value::as_f64),
            "removed" => None,
            "kept" => {
                *stay.entry("have a value already".to_owned()).or_default() += 1;
                continue;
            }
            _ => {
                *stay.entry(little.clone()).or_default() += 1;
                continue;
            }
        };
        if was == then {
            *stay.entry("have this value already".to_owned()).or_default() += 1;
            continue;
        }
        // One that stands for a group is shown with the letters that were asked for.
        let asked = pair.get("for").and_then(|all| all.get(0));
        let shown = |at: usize, side: &str, position: Position| {
            let own = asked.and_then(|sides| sides.get(at)).and_then(Value::as_str).filter(|own| !own.starts_with('@'));
            own.map(str::to_owned).or_else(|| letter(side, position))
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
        if least > 0.0 && was.is_some() && then.unwrap_or(0.0) == 0.0 {
            *stay.entry(little.clone()).or_default() += 1;
            found.small.push(row);
        } else {
            found.rows.push(row);
        }
    }
    for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
        let Some(reason) = skipped.get("reason").and_then(Value::as_str) else { continue };
        if skipped.get("left").is_some() {
            *stay.entry(reason.replace('`', "")).or_default() += 1;
        } else {
            found.notes.push(super::super::preview::sentence(reason));
        }
    }
    found.rows.sort_by(|one, other| other.size().total_cmp(&one.size()));
    found.stay = stay.into_iter().collect();
    found.stay.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(&other.0)));
}
