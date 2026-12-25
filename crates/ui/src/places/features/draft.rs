//! A rule that is being made or changed: what it does, and its letters as one types them.
//!
//! Letters are typed into slots. A slot is one place of the rule where any of its letters may stand (`run` off), or a
//! row of letters that follow each other (`run` on: the letters that join, or what a letter becomes). A list too long to
//! type, a class, and a list the rule had before stand in a slot as they are ([`Fixed`]).

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use serde_json::{Value, json};

use super::book::{Does, Part, Rule, Set};
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Order;

/// The maker the rules made here are marked with is the engine's own choice, `Features`.
pub const ADD: &str = "font.features.addRule";
pub const SET: &str = "font.features.setRule";

/// Longest list that is written out as text when one changes a rule.
const TYPED: usize = 24;
/// Most places before and after the letters one can add.
pub const MOST_BESIDE: usize = 4;
/// Most ways to finish a rule that are offered.
const OFFERS: usize = 12;
/// The endings of forms in the middle of a joined word, which stand for the place in the word and not for a style.
const PLACES: [&str; 7] = [".init", ".medi", ".fina", ".isol", ".med2", ".fin2", ".fin3"];

/// What the rule does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    #[default]
    Form,
    Join,
    Split,
    Choice,
    Not,
}

/// Letters that are not typed out.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    /// As the command takes them.
    pub value: Value,
    pub set: Set,
}

/// A place for letters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slot {
    pub text: String,
    pub fixed: Option<Fixed>,
    /// Its letters follow each other.
    pub run: bool,
    /// It takes a single letter, the one that several become: a word is its name.
    pub one: bool,
    /// The forms the letters of the text have beside each other, and the text they were found for.
    pub formed: Option<(String, Vec<Arc<str>>)>,
}

/// One thing typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Letter(Arc<str>),
    /// A list of the font, without its `@`.
    Class(String),
}

/// What a text says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    pub picks: Vec<Pick>,
    /// The first thing in it the font does not have.
    pub lacks: Option<String>,
}

/// The letter called `word`, for a word of more than one character.
fn called(doc: &Doc, word: &str) -> Option<Arc<str>> {
    word.chars().nth(1)?;
    doc.font.glyph(word).map(|g| Arc::from(g.name.as_str()))
}

/// Whether `word` is read as the name of the letter called so, and not as its characters: it joins names or has an ending,
/// as `f_i` and `a.alt` do, or it has a character the font lacks. `fi` is an f and an i.
fn by_name(doc: &Doc, word: &str) -> bool {
    word.contains(['_', '.', '-']) || word.chars().any(|c| doc.letter(c).is_none())
}

/// Whether `word` stands for a letter of the font by its name, without a slash before it.
pub fn is_name(doc: &Doc, word: &str) -> bool {
    called(doc, word).is_some() && by_name(doc, word)
}

/// The letters of `text`: characters, a name, `/name` for one that could be characters too, `@name` for a list of the font.
/// Spaces part them. `one`: a single letter is wanted, so that a word is a name.
fn read(doc: &Doc, text: &str, one: bool) -> Typed {
    let mut out = Typed::default();
    for word in text.split_whitespace() {
        if let Some(name) = word.strip_prefix('@') {
            if doc.font.features.classes.iter().any(|c| c.name == name) {
                out.picks.push(Pick::Class(name.to_string()));
            } else {
                out.lacks.get_or_insert_with(|| word.to_string());
            }
            continue;
        }
        // A slash begins a name, which ends at the next one.
        let (typed, names) = word.split_once('/').map_or((word, None), |(typed, names)| (typed, Some(names)));
        if let Some(name) = called(doc, typed).filter(|_| one || by_name(doc, typed)) {
            out.picks.push(Pick::Letter(name));
        } else if one && typed.chars().nth(1).is_some() {
            out.lacks.get_or_insert_with(|| typed.to_string());
        } else {
            for c in typed.chars() {
                match doc.letter(c) {
                    Some(name) => out.picks.push(Pick::Letter(Arc::clone(name))),
                    None => {
                        out.lacks.get_or_insert_with(|| c.to_string());
                    }
                }
            }
        }
        for name in names.into_iter().flat_map(|n| n.split('/')) {
            match doc.font.glyph(name) {
                Some(glyph) => out.picks.push(Pick::Letter(glyph.name.as_str().into())),
                None => {
                    out.lacks.get_or_insert_with(|| format!("/{name}"));
                }
            }
        }
    }
    out
}

/// How the letter `name` is typed: its character when that stands for it and is no sign of [`read`], else its name.
pub fn typed(doc: &Doc, name: &str) -> String {
    let code = doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    let plain = code.filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '/' | '@'));
    match plain.filter(|c| doc.letter(*c).is_some_and(|n| **n == *name)) {
        Some(c) => c.to_string(),
        None => format!("/{name} "),
    }
}

/// `names` as one would type them.
fn written(doc: &Doc, names: &[Arc<str>]) -> String {
    let text = names.iter().map(|n| typed(doc, n)).collect::<String>().trim_end().to_string();
    // Letters that side by side are a name stand apart.
    let same = read(doc, &text, false).picks.iter().filter_map(letter).eq(names);
    if same { text } else { names.iter().map(|n| typed(doc, n).trim_end().to_string()).collect::<Vec<String>>().join(" ") }
}

impl Slot {
    pub fn run() -> Slot {
        Slot { run: true, ..Slot::default() }
    }

    /// A slot with `names`: typed out when they are few.
    pub fn of(doc: &Doc, names: &[Arc<str>], run: bool) -> Slot {
        if names.len() <= TYPED {
            let formed = run.then(|| (written(doc, names), names.to_vec()));
            return Slot { text: written(doc, names), run, formed, ..Slot::default() };
        }
        let set = Set { text: String::new(), class: None, count: names.len(), glyphs: names.to_vec() };
        Slot { fixed: Some(Fixed { value: json!(names.iter().map(|n| &**n).collect::<Vec<_>>()), set }), run, ..Slot::default() }
    }

    /// A slot with a set of a rule. `None` for one no command could write again.
    fn of_set(doc: &Doc, set: &Set) -> Option<Slot> {
        if let Some(class) = &set.class {
            let known = doc.font.features.classes.iter().any(|c| c.name == *class);
            return Some(match known {
                true => Slot { text: format!("@{class}"), ..Slot::default() },
                false => Slot { fixed: Some(Fixed { value: json!(format!("@{class}")), set: set.clone() }), ..Slot::default() },
            });
        }
        let whole = set.glyphs.len() == set.count && set.count > 0;
        whole.then(|| Slot::of(doc, &set.glyphs, false))
    }

    pub fn is_empty(&self) -> bool {
        self.fixed.is_none() && self.text.trim().is_empty()
    }

    pub fn read(&self, doc: &Doc) -> Typed {
        if self.fixed.is_some() {
            return Typed::default();
        }
        match &self.formed {
            Some((text, names)) if self.run && *text == self.text => Typed { picks: names.iter().cloned().map(Pick::Letter).collect(), lacks: None },
            _ => read(doc, &self.text, self.one),
        }
    }

    /// The first letters it holds and how many there are, to draw it.
    pub fn shown(&self, doc: &Doc) -> Vec<Set> {
        if let Some(fixed) = &self.fixed {
            return vec![fixed.set.clone()];
        }
        let one = |pick: &Pick| match pick {
            Pick::Letter(name) => Set { text: name.to_string(), class: None, glyphs: vec![Arc::clone(name)], count: 1 },
            Pick::Class(name) => Set { text: format!("@{name}"), class: Some(name.clone()), glyphs: Vec::new(), count: 0 },
        };
        let picks = self.read(doc).picks;
        if self.run || picks.iter().any(|p| matches!(p, Pick::Class(_))) {
            return picks.iter().map(one).collect();
        }
        let glyphs: Vec<Arc<str>> = picks.iter().filter_map(letter).cloned().collect();
        if glyphs.is_empty() { Vec::new() } else { vec![Set { text: String::new(), class: None, count: glyphs.len(), glyphs }] }
    }

    /// Its letters as the commands take them: one value for each place of the rule.
    fn values(&self, doc: &Doc) -> Vec<Value> {
        if let Some(fixed) = &self.fixed {
            return vec![fixed.value.clone()];
        }
        let picks: Vec<Value> = self
            .read(doc)
            .picks
            .iter()
            .map(|p| match p {
                Pick::Letter(name) => json!(**name),
                Pick::Class(name) => json!(format!("@{name}")),
            })
            .collect();
        match picks.len() {
            _ if self.run => picks,
            0 => Vec::new(),
            1 => picks,
            _ => vec![Value::Array(picks)],
        }
    }

    /// How many letters may stand here; `None` when a class is among them.
    fn count(&self, doc: &Doc) -> Option<usize> {
        if let Some(fixed) = &self.fixed {
            return fixed.set.class.is_none().then_some(fixed.set.count);
        }
        let picks = self.read(doc).picks;
        picks.iter().all(|p| letter(p).is_some()).then_some(picks.len())
    }

    /// Its letters, when no class is among them.
    pub fn letters(&self, doc: &Doc) -> Vec<Arc<str>> {
        match &self.fixed {
            Some(fixed) if fixed.set.class.is_none() => fixed.set.glyphs.clone(),
            Some(_) => Vec::new(),
            None => self.read(doc).picks.iter().filter_map(letter).cloned().collect(),
        }
    }

    /// Adds the letter `name` at its end.
    pub fn add(&mut self, doc: &Doc, name: &str) {
        self.fixed = None;
        let count = |text: &str| read(doc, text, self.one).picks.len();
        let added = typed(doc, name);
        let next = format!("{}{added}", self.text);
        // Beside what stands there it can be read as a part of a name: then it stands apart.
        let whole = count(&next) == count(&self.text) + 1;
        self.text = if whole { next } else { format!("{} {added}", self.text.trim_end()) };
    }

    /// The other way to read its last word, when that is the name of a letter and a row of letters too.
    pub fn other_reading(&self, doc: &Doc) -> Option<Reading> {
        if self.fixed.is_some() || self.one {
            return None;
        }
        let word = self.text.split_whitespace().next_back().filter(|word| !word.contains(['/', '@']))?;
        let name = called(doc, word)?;
        let letters: Vec<Arc<str>> = word.chars().map(|c| doc.letter(c).cloned()).collect::<Option<_>>()?;
        let (says, letters) = if by_name(doc, word) {
            (word.chars().map(String::from).collect::<Vec<String>>().join(" "), letters)
        } else {
            (format!("/{name}"), vec![name])
        };
        let text = format!("{}{says} ", self.text.trim_end().strip_suffix(word)?);
        // A single letter is none of the letters that join, nor what a letter falls into.
        let enough = !self.run || read(doc, &text, false).picks.len() > 1;
        enough.then_some(Reading { text, says, letters })
    }
}

/// A way to read what is typed in a slot.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The text that can be read in this way only, and what the word is in it.
    pub text: String,
    pub says: String,
    /// The letters of the word.
    pub letters: Vec<Arc<str>>,
}

fn letter(pick: &Pick) -> Option<&Arc<str>> {
    match pick {
        Pick::Letter(name) => Some(name),
        Pick::Class(_) => None,
    }
}

/// What is missing before the rule can be tried.
#[derive(Clone, Debug, PartialEq)]
pub enum Lack {
    Letters,
    /// Fewer than two letters to join.
    Two,
    Result,
    /// Fewer than two letters to become.
    Parts,
    /// More than one letter where several become one.
    One,
    /// Neither a letter before nor one after.
    Beside,
    /// So many letters and so many forms.
    Count(usize, usize),
    /// The font does not have this.
    Unknown(String),
    /// Nothing differs from the rule as it is.
    Same,
    /// The rule that is changed is not in the font in front as it was read.
    Gone,
}

/// The rule that is changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub id: String,
    /// Its parts as the commands take them, for telling which ones differ.
    was: BTreeMap<&'static str, Value>,
    /// The draft as it was read from the rule, for telling what the person typed over.
    from: Box<Draft>,
    /// The document the rule was read from.
    pub doc: u64,
    /// The font has no rule at this id any more: it was changed or taken out.
    pub gone: bool,
}

/// A way to finish the rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// What its letters have in common: an ending, or a name.
    pub label: String,
    pub results: Vec<Arc<str>>,
}

/// The rule as it stands in the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub what: What,
    /// It holds only beside certain letters.
    pub beside: bool,
    pub before: Vec<Slot>,
    pub input: Vec<Slot>,
    pub after: Vec<Slot>,
    pub results: Vec<Slot>,
    /// Script and language; an empty language is every language of the script. `None`: everywhere.
    pub language: Option<(String, String)>,
    pub change: Option<Changed>,
    /// The code is written by the app: keeping the rule makes it one's own.
    pub takes_over: bool,
    /// Its letters are read from right to left.
    pub to_left: bool,
}

impl Draft {
    pub fn new(what: What, beside: bool, to_left: bool) -> Draft {
        let mut draft = Draft { to_left, ..Draft::default() };
        draft.turn(what, beside);
        draft
    }

    /// Makes it a rule of another kind and keeps the letters.
    pub fn turn(&mut self, what: What, beside: bool) {
        let text = |slots: &[Slot]| slots.first().cloned().unwrap_or_default();
        self.input = vec![Slot { run: what == What::Join, ..text(&self.input) }];
        let result = Slot { run: what == What::Split, one: what == What::Join, ..text(&self.results) };
        self.results = if what == What::Not { Vec::new() } else { vec![result] };
        self.what = what;
        self.beside = beside || what == What::Not;
        if self.beside {
            for side in [&mut self.before, &mut self.after] {
                if side.is_empty() {
                    side.push(Slot::default());
                }
            }
        }
    }

    /// The first place without letters, those the rule is for before those beside them and what they become.
    pub fn free(&self) -> Option<(Part, usize)> {
        let shown = self.parts();
        let mut order = [Part::Input, Part::Before, Part::After, Part::Results].into_iter().filter(|part| shown.contains(part));
        order.find_map(|part| Some((part, self.slots(part).iter().position(Slot::is_empty)?)))
    }

    /// Makes `names` what the letters become.
    pub fn take(&mut self, doc: &Doc, names: &[Arc<str>]) {
        self.results = vec![Slot { one: self.what == What::Join, ..Slot::of(doc, names, self.what == What::Split) }];
    }

    /// `rule`, whose sets are whole, to be changed. `None` for one that can't be written again.
    pub fn of(doc: &Doc, rule: &Rule) -> Option<Draft> {
        let what = match rule.does {
            Does::Form | Does::Gone => What::Form,
            Does::Join => What::Join,
            Does::Split => What::Split,
            Does::Choice => What::Choice,
            Does::Not => What::Not,
            Does::Named | Does::Moves | Does::Runs | Does::Code => return None,
        };
        let slots = |sets: &[Set], run: bool| -> Option<Vec<Slot>> {
            let single = |s: &Set| s.class.is_none() && s.count == 1 && s.glyphs.len() == 1;
            if run && !sets.is_empty() && sets.iter().all(single) {
                let names: Vec<Arc<str>> = sets.iter().filter_map(|s| s.glyphs.first()).cloned().collect();
                return Some(vec![Slot::of(doc, &names, true)]);
            }
            sets.iter().map(|s| Slot::of_set(doc, s)).collect()
        };
        let mut draft = Draft {
            what,
            beside: !rule.before.is_empty() || !rule.after.is_empty(),
            before: slots(&rule.before, false)?,
            input: slots(&rule.input, what == What::Join)?,
            after: slots(&rule.after, false)?,
            results: slots(&rule.results, what == What::Split)?,
            language: rule.holds.script.clone().map(|script| (script, rule.holds.languages.first().cloned().unwrap_or_default())),
            change: None,
            takes_over: rule.generated,
            to_left: rule.to_left(&doc.order),
        };
        if draft.results.is_empty() && what != What::Not {
            draft.results.push(Slot::default());
        }
        for slot in &mut draft.results {
            slot.one = what == What::Join;
        }
        let was = Part::ALL.into_iter().map(|p| (p.key(), Value::Array(draft.values(doc, p)))).collect();
        let from = Box::new(draft.clone());
        draft.change = Some(Changed { id: rule.id.clone(), was, from, doc: doc.id, gone: false });
        Some(draft)
    }

    /// Follows the rule being changed, `now` as [`Draft::of`] reads it: what the person has not typed over becomes what
    /// the rule has now, so that what is shown is what keeping it leaves.
    pub fn follow(&mut self, mut now: Draft) {
        let Some(from) = self.change.as_ref().map(|change| &change.from) else { return };
        for part in Part::ALL {
            if self.slots(part) != from.slots(part) {
                *now.slots_mut(part) = self.slots(part).to_vec();
            }
        }
        if self.what != from.what {
            now.what = self.what;
        }
        if self.beside != from.beside {
            now.beside = self.beside;
        }
        *self = now;
    }

    pub fn slots(&self, part: Part) -> &[Slot] {
        match part {
            Part::Before => &self.before,
            Part::Input => &self.input,
            Part::After => &self.after,
            Part::Results => &self.results,
        }
    }

    pub fn slots_mut(&mut self, part: Part) -> &mut Vec<Slot> {
        match part {
            Part::Before => &mut self.before,
            Part::Input => &mut self.input,
            Part::After => &mut self.after,
            Part::Results => &mut self.results,
        }
    }

    /// The parts it shows, in the order they are read.
    pub fn parts(&self) -> Vec<Part> {
        let mut out = vec![Part::Input];
        if self.beside {
            out.insert(0, Part::Before);
            out.push(Part::After);
        }
        if self.what != What::Not {
            out.push(Part::Results);
        }
        out
    }

    fn values(&self, doc: &Doc, part: Part) -> Vec<Value> {
        if matches!(part, Part::Before | Part::After) && !self.beside {
            return Vec::new();
        }
        let values: Vec<Value> = self.slots(part).iter().flat_map(|s| s.values(doc)).collect();
        // A choice is one list, of one form too.
        let lone = matches!(values.first(), Some(Value::String(_)));
        if lone && part == Part::Results && self.what == What::Choice { vec![Value::Array(values)] } else { values }
    }

    /// The command that keeps it in the feature `tag`, or what it lacks.
    pub fn command(&self, doc: &Doc, tag: &str) -> Result<(&'static str, Value), Lack> {
        // What is typed stays, but nothing acts on it while its rule is not there or another font is in front.
        if self.change.as_ref().is_some_and(|change| change.gone || change.doc != doc.id) {
            return Err(Lack::Gone);
        }
        for part in self.parts() {
            if let Some(lacks) = self.slots(part).iter().find_map(|s| s.read(doc).lacks) {
                return Err(Lack::Unknown(lacks));
            }
        }
        let [before, input, after, results] = Part::ALL.map(|p| self.values(doc, p));
        if input.is_empty() {
            return Err(Lack::Letters);
        }
        if self.beside && before.is_empty() && after.is_empty() {
            return Err(Lack::Beside);
        }
        // A rule that takes letters away stays one while nothing is typed there.
        let gone = self.change.as_ref().and_then(|c| c.was.get(Part::Results.key())?.as_array()).is_some_and(Vec::is_empty);
        match self.what {
            What::Not => {}
            What::Form if results.is_empty() && gone => {}
            What::Join if input.len() < 2 => return Err(Lack::Two),
            What::Split if results.len() < 2 => return Err(if results.is_empty() { Lack::Result } else { Lack::Parts }),
            _ if results.is_empty() => return Err(Lack::Result),
            What::Join if self.results.iter().filter_map(|s| s.count(doc)).sum::<usize>() > 1 => return Err(Lack::One),
            What::Form => {
                let count = |slots: &[Slot]| slots.first().and_then(|s| s.count(doc));
                if let (Some(from), Some(to)) = (count(&self.input), count(&self.results))
                    && to != from
                    && to != 1
                {
                    return Err(Lack::Count(from, to));
                }
            }
            _ => {}
        }
        let parts = Part::ALL.map(Part::key).into_iter().zip([before, input, after, results].map(Value::Array));
        let mut params = serde_json::Map::new();
        if let Some(change) = &self.change {
            params.extend(parts.filter(|(key, now)| change.was.get(key) != Some(now)).map(|(key, now)| (key.to_string(), now)));
            if params.is_empty() {
                return Err(Lack::Same);
            }
            params.insert("id".into(), json!(change.id));
        } else {
            let not = self.what == What::Not;
            let left_out = |key: &str, now: &Value| match key {
                "results" => not,
                "input" => false,
                _ => now.as_array().is_some_and(Vec::is_empty),
            };
            params.extend(parts.filter(|(key, now)| !left_out(key, now)).map(|(key, now)| (key.to_string(), now)));
            params.insert("feature".into(), json!(tag));
            if self.what == What::Choice {
                params.insert("choice".into(), json!(true));
            }
            if not {
                params.insert("exception".into(), json!(true));
            }
            if let Some((script, language)) = &self.language {
                params.insert("script".into(), json!(script));
                if !language.is_empty() {
                    params.insert("language".into(), json!(language));
                }
            }
        }
        if self.takes_over {
            params.insert("takeOver".into(), json!(true));
        }
        Ok((if self.change.is_some() { SET } else { ADD }, Value::Object(params)))
    }

    /// Ways to finish it with letters the font has.
    pub fn offers(&self, doc: &Doc, endings: &Endings) -> Vec<Offer> {
        let input: Vec<Arc<str>> = self.input.iter().flat_map(|s| s.letters(doc)).collect();
        let Some(first) = input.first() else { return Vec::new() };
        let mut out: Vec<Offer> = Vec::new();
        match self.what {
            What::Form => {
                for form in endings.forms(first) {
                    let Some(ending) = form.strip_prefix(&**first) else { continue };
                    let named = |name: &Arc<str>| doc.font.glyph(&format!("{name}{ending}")).map(|g| Arc::<str>::from(g.name.as_str()));
                    if let Some(results) = input.iter().map(named).collect::<Option<Vec<Arc<str>>>>() {
                        out.push(Offer { label: ending.to_string(), results });
                    }
                }
            }
            What::Choice => {
                let results = endings.forms(first).to_vec();
                if !results.is_empty() {
                    out.push(Offer { label: String::new(), results });
                }
            }
            What::Join if input.len() > 1 => {
                for name in joined(&input) {
                    let own = doc.font.glyph(&name).map(|g| Arc::<str>::from(g.name.as_str()));
                    for name in own.into_iter().chain(endings.forms(&name).iter().cloned()) {
                        out.push(Offer { label: name.to_string(), results: vec![name] });
                    }
                }
            }
            What::Split => {
                let parts = parted(first);
                let found: Option<Vec<Arc<str>>> = parts.iter().map(|n| doc.font.glyph(n).map(|g| Arc::<str>::from(g.name.as_str()))).collect();
                if let Some(results) = found.filter(|f| f.len() > 1) {
                    out.push(Offer { label: String::new(), results });
                }
            }
            What::Join | What::Not => {}
        }
        out.truncate(OFFERS);
        out
    }

    /// The forms in a joined word of the letters of the held slot that it does not hold yet: `beh-ar.init` for `beh-ar`.
    pub fn joined_forms(&self, doc: &Doc, part: Part, at: usize) -> Vec<Arc<str>> {
        let Some(slot) = self.slots(part).get(at).filter(|s| !s.run && s.fixed.is_none()) else { return Vec::new() };
        let have = slot.letters(doc);
        let forms = have.iter().filter(|n| !n.contains('.')).flat_map(|n| PLACES.iter().map(move |p| format!("{n}{p}")));
        let known = forms.filter_map(|n| doc.font.glyph(&n).map(|g| Arc::<str>::from(g.name.as_str())));
        known.filter(|n| !have.contains(n)).take(TYPED).collect()
    }

    /// A few letters to try it on, as characters in the order they are read.
    pub fn sample(&self, doc: &Doc) -> String {
        let side = |slots: &[Slot]| -> Vec<Arc<str>> { slots.iter().filter_map(|s| s.letters(doc).first().cloned()).collect() };
        let (before, after) = if self.beside { (side(&self.before), side(&self.after)) } else { Default::default() };
        let run = self.input.len() > 1 || self.input.first().is_some_and(|s| s.run);
        let input: Vec<Vec<Arc<str>>> = if run {
            vec![self.input.iter().flat_map(|s| if s.run { s.letters(doc) } else { s.letters(doc).into_iter().take(1).collect() }).collect()]
        } else {
            self.input.iter().flat_map(|s| s.letters(doc)).take(TRIED).map(|n| vec![n]).collect()
        };
        sample(doc, &before, &input, &after)
    }
}

/// Letters of a set the line tries.
const TRIED: usize = 6;

/// Each of `inputs` between `before` and `after`, as characters.
fn sample(doc: &Doc, before: &[Arc<str>], inputs: &[Vec<Arc<str>>], after: &[Arc<str>]) -> String {
    let words = inputs.iter().map(|input| before.iter().chain(input).chain(after).filter_map(|n| character(doc, n)).collect::<String>());
    words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A few letters `rule` acts on, as characters.
pub fn sample_of(doc: &Doc, rule: &Rule) -> String {
    let first = |sets: &[Set]| -> Vec<Arc<str>> { sets.iter().filter_map(|s| s.glyphs.first().cloned()).collect() };
    let inputs: Vec<Vec<Arc<str>>> = match rule.input.as_slice() {
        [one] => one.glyphs.iter().take(TRIED).map(|n| vec![Arc::clone(n)]).collect(),
        several => vec![first(several)],
    };
    sample(doc, &first(&rule.before), &inputs, &first(&rule.after))
}

/// The character of a letter, or of the letter it is a form of.
fn character(doc: &Doc, name: &str) -> Option<char> {
    let of = |name: &str| doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32).filter(|c| !c.is_control());
    of(name).or_else(|| of(name.split_once('.')?.0))
}

/// The names a letter joined of `parts` may have: `f_i`, `fi`; with the script behind it, `lam_alef-ar`.
fn joined(parts: &[Arc<str>]) -> Vec<String> {
    let plain = parts.iter().map(|n| n.split_once('.').map_or(&**n, |(plain, _)| plain));
    let split: Vec<(&str, &str)> = plain.map(|n| n.rsplit_once('-').unwrap_or((n, ""))).collect();
    let script = split.first().map(|(_, s)| *s).filter(|s| !s.is_empty() && split.iter().all(|(_, other)| other == s));
    let names: Vec<&str> = match script {
        Some(_) => split.iter().map(|(name, _)| *name).collect(),
        None => parts.iter().map(|n| n.split_once('.').map_or(&**n, |(plain, _)| plain)).collect(),
    };
    let end = script.map(|s| format!("-{s}")).unwrap_or_default();
    let mut out = vec![format!("{}{end}", names.join("_")), format!("{}{end}", names.concat())];
    out.dedup();
    out
}

/// The names of the parts of a joined letter, by its name.
fn parted(name: &str) -> Vec<String> {
    let plain = name.split_once('.').map_or(name, |(plain, _)| plain);
    let (names, end) = match plain.rsplit_once('-') {
        Some((names, script)) => (names, format!("-{script}")),
        None => (plain, String::new()),
    };
    names.split('_').map(|n| format!("{n}{end}")).collect()
}

/// The endings in the names of the font's letters: which letters have forms, and how they end.
#[derive(Default)]
pub struct Endings {
    order: Option<Rc<Order>>,
    of: HashMap<Arc<str>, Vec<Arc<str>>>,
    /// Each ending with its number of letters, the most first.
    pub list: Vec<(String, usize)>,
}

impl Endings {
    /// Reads them again when the letters of the font changed.
    pub fn sync(&mut self, doc: &Doc) {
        if self.order.as_ref().is_some_and(|o| Rc::ptr_eq(o, &doc.order)) {
            return;
        }
        self.order = Some(Rc::clone(&doc.order));
        self.of.clear();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for glyph in doc.font.glyphs.iter() {
            let name = glyph.name.as_str();
            // `a.sc.alt` is a form of `a` and of `a.sc`.
            for (at, _) in name.match_indices('.') {
                let (Some(base), Some(ending)) = (name.get(..at), name.get(at..)) else { continue };
                if let Some(base) = doc.font.glyph(base) {
                    self.of.entry(base.name.as_str().into()).or_default().push(name.into());
                    *counts.entry(ending).or_default() += 1;
                }
            }
        }
        self.list = counts.into_iter().map(|(ending, count)| (ending.to_string(), count)).collect();
        self.list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }

    /// The forms of the letter `name`.
    fn forms(&self, name: &str) -> &[Arc<str>] {
        self.of.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    /// Every letter that has a form ending in `ending`, and those forms, in the order of the font's list.
    pub fn all(&self, doc: &Doc, ending: &str) -> (Vec<Arc<str>>, Vec<Arc<str>>) {
        let form = |e: &crate::places::shared::order::Entry| {
            let form = doc.font.glyph(&format!("{}{ending}", e.name))?;
            Some((Arc::clone(&e.name), Arc::<str>::from(form.name.as_str())))
        };
        doc.order.entries.iter().filter_map(form).unzip()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// f, _, i, j and fi as letters, and f_i by its name alone.
    fn doc() -> Rc<Doc> {
        let mut session = crate::places::testing::font();
        let letters = [("f", "0066"), ("i", "0069"), ("j", "006A"), ("underscore", "005F"), ("fi", "FB01"), ("f_i", "")];
        for (name, code) in letters {
            let codes: Vec<&str> = Some(code).filter(|code| !code.is_empty()).into_iter().collect();
            if session.font().unwrap().glyph(name).is_none() {
                session.execute("glyph.newGlyph", &json!({ "name": name, "unicodes": codes })).unwrap();
            }
        }
        Doc::read(&mut session, None).unwrap()
    }

    /// What `text` holds, side by side, and what it lacks.
    fn holds(doc: &Doc, text: &str, one: bool) -> String {
        let read = read(doc, text, one);
        let names: Vec<&str> = read.picks.iter().filter_map(letter).map(|n| &**n).collect();
        format!("{}{}", names.join(" "), read.lacks.map(|l| format!(" -{l}")).unwrap_or_default())
    }

    #[test]
    fn a_word_is_a_name_or_letters() {
        let doc = doc();
        for (text, several, one) in [
            ("fi", "f i", "fi"),
            ("f_i", "f_i", "f_i"),
            ("f_i j", "f_i j", "f_i j"),
            ("f _ i", "f underscore i", "f underscore i"),
            ("/fi", "fi", "fi"),
            ("j/f_i", "j f_i", "j f_i"),
            ("f_j", "f underscore j", " -f_j"),
            ("fß", "f -ß", " -fß"),
        ] {
            assert_eq!((holds(&doc, text, false).as_str(), holds(&doc, text, true).as_str()), (several, one), "{text}");
        }
    }

    #[test]
    fn letters_written_side_by_side_stay_those_letters() {
        let doc = doc();
        let names = |l: &[&str]| l.iter().map(|n| Arc::from(*n)).collect::<Vec<Arc<str>>>();
        for (letters, text) in [(["f", "i", "j"], "fij"), (["f", "underscore", "i"], "f _ i"), (["f_i", "fi", "j"], "/f_i ﬁj")] {
            assert_eq!(Slot::of(&doc, &names(&letters), false).text, text);
            let mut pressed = Slot::default();
            for letter in letters {
                pressed.add(&doc, letter);
            }
            assert_eq!(pressed.letters(&doc), names(&letters), "{}", pressed.text);
        }
    }

    #[test]
    fn a_word_that_can_be_both_offers_the_other_reading() {
        let doc = doc();
        let other = |text: &str, run: bool| Slot { text: text.into(), run, ..Slot::default() }.other_reading(&doc).map(|r| r.text);
        assert_eq!(other("j fi", false).as_deref(), Some("j /fi "));
        assert_eq!(other("f_i", false).as_deref(), Some("f _ i "));
        // One letter alone joins with nothing.
        assert_eq!((other("fi", true), other("/fi", false), other("f", false)), (None, None, None));
    }

    #[test]
    fn joined_letters_are_known_by_their_names() {
        let names = |l: &[&str]| l.iter().map(|n| Arc::from(*n)).collect::<Vec<Arc<str>>>();
        assert_eq!(joined(&names(&["f", "f", "i"])), ["f_f_i", "ffi"]);
        assert_eq!(joined(&names(&["lam-ar.init", "alef-ar.fina"])), ["lam_alef-ar", "lamalef-ar"]);
        assert_eq!(joined(&names(&["a-ar", "b"])), ["a-ar_b", "a-arb"]);
        assert_eq!(parted("lam_alef-ar.fina"), ["lam-ar", "alef-ar"]);
    }

    /// A ligature of `input` as the engine lists it.
    fn ligature(doc: &Doc, id: &str, input: &[&str], result: &str, text: &str) -> Draft {
        let set = |name: &str| json!({"text": name, "class": null, "glyphs": [name], "count": 1, "complete": true, "lookups": []});
        let rule = json!({
            "id": id, "entry": {"kind": "feature", "name": "liga", "index": 0}, "kind": "ligature", "change": null,
            "position": null, "before": [], "input": input.iter().map(|n| set(n)).collect::<Vec<_>>(), "after": [],
            "results": [set(result)], "also": [], "amounts": [], "runs": null, "origin": "hand", "range": [0, 1], "text": text,
            "languages": [], "flags": "",
        });
        Draft::of(doc, &Rule::read(&rule).unwrap()).unwrap()
    }

    #[test]
    fn an_open_change_follows_the_rule_in_what_was_not_typed() {
        let doc = doc();
        let mut draft = ligature(&doc, "feature:liga:0", &["f", "i"], "f_i", "sub f i by f_i;");
        draft.input.push(Slot { text: "j".into(), ..Slot::default() });
        // The results are undone behind the window.
        let now = ligature(&doc, "feature:liga:0", &["f", "i"], "fi", "sub f i by fi;");
        draft.follow(now);
        let (_, params) = draft.command(&doc, "liga").unwrap();
        assert!(params.get("results").is_none() && params.get("input").is_some(), "{params}");
        assert_eq!(draft.results.first().map(|s| s.letters(&doc)), Some(vec![Arc::from("fi")]));
        // The rule is gone, or another font is in front: what was typed stays and is not to be kept.
        let typed = draft.input.clone();
        for (gone, other) in [(true, doc.id), (false, doc.id + 1)] {
            draft.change.iter_mut().for_each(|change| (change.gone, change.doc) = (gone, other));
            assert_eq!(draft.command(&doc, "liga"), Err(Lack::Gone));
        }
        assert_eq!(draft.input, typed);
    }
}
