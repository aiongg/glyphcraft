//! Add Accent: the letters that are known to carry a mark (`glyph.markPlaces`), and giving it to them (`glyph.addMark`).
//!
//! Rows: `spec/inventory/09-reusing-shapes.toml` (`glyph.markPlaces`, `glyph.addMark`).
//!
//! A letter is known by its recipe ([`compose::composition_of`]): the font's glyphs, and every character Unicode builds
//! with the mark, whether or not the font has it. The recipe also says which form of the mark the letter takes (the
//! `.case` one on a capital), unless the form itself was named (`acutecomb.001`). A letter whose accent is drawn, or
//! that is built of other parts, is left alone, unless the drawing is to give way ([`super::mark_replace`]). A letter gets
//! the component and, where the mark and the letter have nothing to meet by, the default anchors. Which letters get it is
//! decided by the font that would come of it: the mark stands on its letter, what stood on another form of it goes along,
//! and nothing else that is there changes, in any glyph ([`super::mark_decision`]). A letter with which that is not so is
//! left as it was.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::compose;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, MAX_GLYPHS, Shape};
use serde_json::{Map, Value, json};

use super::add_shape::Replace;
use super::mark_decision::give;
use super::mark_onto::Onto;
use super::mark_replace::{MAX_WORK, Replaced, give_in_place, without_accent};
use super::{CommandSpec, cmd, has_doc};
use crate::params::Params;
use crate::{EngineError, Result, Session, work};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyph.markPlaces",
            "Letters That Take a Mark",
            [],
            None,
            "{mark: name} the letters known to carry the mark: those of the font in its order, then those it lacks. `group` is \"lacks\" (holds its letter without the mark), \"missing\" (not in the font, or nothing drawn), \"otherAccent\" (holds another form of the mark), \"ownDrawing\" (drawn or built otherwise; glyph.addMark can put the mark in place of a drawn accent with `replace`), \"letterMissing\" (the font lacks a glyph it is built of), \"notPossible\" (the mark cannot be given; `reason` says why) or \"has\". `form` is the form of the mark the letter would get, `holds` the other one it has now; `waits` says what drawing the mark would wait for; `onto` names the glyphs of the font that become the letter when the mark is put on them (K for Kacute, Acircumflex for Acircumflexacute, i and idotless for iacute). What is possible is found for all \"lacks\" and \"missing\" letters together, as glyph.addMark gives it by default, and for the \"otherAccent\" ones with them; a locked letter is not tried → {mark, letters: [{glyph, group, form, holds?, locked?, reason?, waits?, onto?: [names]}]}",
            has_doc,
            mark_places
        ),
        cmd!(
            "glyph.addMark",
            "Add Accent",
            [],
            None,
            "{mark: name, glyphs?: [names] (default every letter glyph.markPlaces groups as \"lacks\" or \"missing\", locked ones aside), replace?: bool | [names]} gives the mark to the letters, in one undo step. A letter the font lacks is added, with the kerning groups of its base, but none on a side where the mark reaches past it, above and below past the height its base states or, without one, past what the base draws (a letter that is there keeps its own; one with nothing drawn and no group is treated as an added one); one that holds its letter alone gets the mark component on each of its master and intermediate layers, on its anchor; one that holds another form of the mark, only when named here, has that component pointed at the new form. `mark` names a plain mark, and each letter takes the form its recipe prefers, or a form with a suffix, and each takes exactly that. replace: a letter of `glyphs` whose accent is only drawn gets the mark as a component instead of the drawing (default false; a list names those of `glyphs` for which that goes). On every layer the letter below has to be a component, or drawn as its own glyph is, within 1 unit and by the same closed paths in the same direction, and what else is drawn has to be closed paths on the side where the mark goes, which has to draw something there itself; a mark that goes across the letter replaces none; the drawn letter becomes a component too, a PostScript hint on the paths keeps its place as a number, and TrueType instructions and shapes on them go. Else a letter whose accent is drawn stays as it is, and so does one on which the mark would neither stand on an anchor nor where other letters have it, or would come under a mark that is there, or where another part, a width or another glyph would change; `skipped` says why. A letter and a mark without anchors for each other get the default ones where that changes no other glyph. Automatic alignment is turned off for the parts of a layer that is given the mark where alignment would move another part or change the width. A letter whose base has nothing drawn yet gets the mark, which goes on its anchor with the first outline; `waiting` names those among the added and changed → {mark, added: [names], changed: [names], replaced: [names of those changed whose drawing gave way], waiting: [{glyph, reason}], skipped: [{glyph, reason}]}",
            has_doc,
            add_mark
        ),
    ]
}

/// The mark asked for.
#[derive(Clone)]
struct Mark {
    name: String,
    /// A form was named, which every letter takes.
    exact: bool,
    code: Option<u32>,
}

/// One letter that carries the mark, as its recipe has it.
pub(super) struct Letter {
    pub name: String,
    /// Its code point: the first one of a glyph of the font, which may have none.
    pub code: Option<u32>,
    /// What it is built of, the letter first, with the form of the mark it would get.
    pub parts: Vec<String>,
    /// Which of the parts are the mark.
    pub slots: Vec<usize>,
}

impl Letter {
    /// The form of the mark it gets.
    pub fn form(&self) -> &str {
        self.slots.first().and_then(|&i| self.parts.get(i)).map_or("", String::as_str)
    }

    /// Whether `part` is the mark it gets.
    pub fn is_the_mark(&self, part: &str) -> bool {
        self.slots.iter().any(|&i| self.parts.get(i).is_some_and(|p| p == part))
    }
}

/// What a source layer holds, against the recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Empty,
    Has,
    /// Another form of the mark.
    Other,
    /// Everything but the mark, as components.
    Bare,
    Drawn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Group {
    Lacks,
    Missing,
    Other(String),
    Own(String),
    NoLetter(String),
    Has,
}

pub(super) struct Look<'a> {
    pub font: &'a Font,
    pub data: &'a GlyphData,
    mark: Mark,
}

impl<'a> Look<'a> {
    fn new(p: &Params, font: &'a Font, data: &'a GlyphData) -> Result<Self> {
        let name = p.str("mark")?;
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("`mark`: there is no glyph `{name}`: add it first")));
        }
        if !compose::is_mark(font, data, name) {
            return Err(p.bad(format!("`mark`: `{name}` is not a mark")));
        }
        let mark = Mark { name: name.to_string(), exact: data.split_suffix(name).1.is_some(), code: code_of(font, data, name) };
        Ok(Look { font, data, mark })
    }

    /// The same mark in `font`, a copy of the font with other drawings.
    pub fn on<'b>(&self, font: &'b Font) -> Look<'b>
    where
        'a: 'b,
    {
        Look { font, data: self.data, mark: self.mark.clone() }
    }

    /// Whether `part` is the mark, in any of its forms: by name, by character, or as the spacing accent of that name.
    pub fn is_form(&self, part: &str) -> bool {
        let stem = |name: &'_ str| self.data.split_suffix(name).0.trim_end_matches("comb").to_string();
        part == self.mark.name
            || (self.mark.code.is_some() && code_of(self.font, self.data, part) == self.mark.code)
            || stem(part) == stem(&self.mark.name)
    }

    /// `name` as a letter that carries the mark; `None` when it does not.
    fn letter(&self, name: &str, code: Option<u32>) -> Option<Letter> {
        if name.starts_with('_') || compose::is_mark(self.font, self.data, name) {
            return None;
        }
        let recipe = |name: &str| compose::composition_of(self.font, self.data, name).ok().flatten();
        // A font may have its own name for the character.
        let mut parts = recipe(name).or_else(|| recipe(&self.data.nice_name(code?)))?;
        let mut slots = Vec::new();
        for (i, part) in parts.iter_mut().enumerate().skip(1) {
            if !self.is_form(part) {
                continue;
            }
            if self.mark.exact || self.font.glyph(part).is_none() {
                part.clone_from(&self.mark.name);
            }
            slots.push(i);
        }
        (!slots.is_empty()).then(|| Letter { name: name.to_string(), code, parts, slots })
    }

    /// Every letter that carries the mark: the font's in its order, then those it lacks by code point.
    fn letters(&self) -> Result<Vec<Letter>> {
        let mut out: Vec<Letter> = Vec::new();
        let mut covered: HashSet<u32> = HashSet::new();
        for glyph in self.font.glyphs.iter() {
            work::check()?;
            let code = glyph.unicodes.first().copied();
            if let Some(letter) = self.letter(&glyph.name, code) {
                out.push(letter);
            }
            covered.extend(glyph.unicodes.iter().copied());
        }
        let Some(mark) = self.mark.code else { return Ok(out) };
        for code in self.data.decomposable() {
            work::check()?;
            if covered.contains(&code) || !self.data.full_canonical_decomposition(code).is_some_and(|parts| parts.contains(&mark)) {
                continue;
            }
            let name = self.data.nice_name(code);
            // A glyph of that name without the code point is among the font's already.
            if self.font.glyph(&name).is_none() {
                out.extend(self.letter(&name, Some(code)));
            }
        }
        Ok(out)
    }

    /// The ids of the masters for which each part of `letter` has a layer. Without a layer of its own there, the letter lacks
    /// the mark as on an empty one; for the other masters it needs none.
    pub fn masters_of(&self, letter: &Letter) -> impl Iterator<Item = &'a str> + use<'a> {
        let font: &'a Font = self.font;
        let parts: Vec<Option<&'a Arc<Glyph>>> = letter.parts.iter().map(|part| font.glyph(part)).collect();
        font.masters.iter().map(|m| m.id.as_str()).filter(move |id| parts.iter().all(|part| part.is_some_and(|g| g.layer(id).is_some())))
    }

    pub fn state(&self, letter: &Letter, layer: &Layer) -> State {
        if layer.shapes.is_empty() {
            return State::Empty;
        }
        let form = letter.slots.first().and_then(|&i| letter.parts.get(i));
        let mut held = layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
        let mut forms = held.clone().filter(|name| self.is_form(name)).peekable();
        if forms.peek().is_some() {
            return if forms.any(|name| Some(name) == form.map(String::as_str)) { State::Has } else { State::Other };
        }
        let mut rest: Vec<&str> = letter.parts.iter().enumerate().filter(|(i, _)| !letter.slots.contains(i)).map(|(_, p)| p.as_str()).collect();
        let bare = layer.shapes.len() == rest.len()
            && held.all(|name| rest.iter().position(|r| *r == name).map(|at| rest.swap_remove(at)).is_some())
            && rest.is_empty();
        if bare { State::Bare } else { State::Drawn }
    }

    fn group(&self, letter: &Letter) -> Group {
        let glyph = self.font.glyph(&letter.name);
        let states: Vec<(State, &Layer)> =
            glyph.map(|g| g.layers.iter().filter(|l| l.is_source_layer()).map(|l| (self.state(letter, l), l)).collect()).unwrap_or_default();
        let all = |state: State| states.iter().all(|(s, _)| *s == state);
        let everywhere = self.masters_of(letter).all(|master| glyph.is_some_and(|g| g.layer(master).is_some()));
        if everywhere && !states.is_empty() && all(State::Has) {
            return Group::Has;
        }
        let lacking: Vec<&str> = letter
            .parts
            .iter()
            .enumerate()
            .filter(|(i, p)| !letter.slots.contains(i) && self.font.glyph(p).is_none())
            .map(|(_, p)| p.as_str())
            .collect();
        if !lacking.is_empty() {
            return Group::NoLetter(format!("the font has no `{}`", lacking.join("`, `")));
        }
        if let Some((_, layer)) = states.iter().find(|(s, _)| *s == State::Drawn) {
            let paths = layer.shapes.iter().any(|s| !matches!(s, Shape::Component(_)));
            return Group::Own(if paths { "it has a drawing of its own".to_string() } else { "it is built of other parts".to_string() });
        }
        if let Some((_, layer)) = states.iter().find(|(s, _)| *s == State::Other) {
            let held = layer.shapes.iter().find_map(|s| match s {
                Shape::Component(c) if self.is_form(&c.glyph) => Some(c.glyph.clone()),
                _ => None,
            });
            return Group::Other(held.unwrap_or_default());
        }
        if all(State::Empty) { Group::Missing } else { Group::Lacks }
    }
}

/// The character of a glyph: its code point in the font, else the one the database gives its name without the suffix.
pub(super) fn code_of(font: &Font, data: &GlyphData, name: &str) -> Option<u32> {
    let own = font.glyph(name).and_then(|g| g.unicodes.first().copied());
    own.or_else(|| data.lookup(data.split_suffix(name).0, &[]).unicode.map(|u| u.value))
}

fn mark_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.markPlaces", v)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let look = Look::new(&p, font, &data)?;
    let letters = look.letters()?;
    let locked = |letter: &Letter| font.glyph(&letter.name).is_some_and(|g| g.info.locked);
    let groups: Vec<Group> = letters.iter().map(|letter| look.group(letter)).collect();
    let verdicts = verdicts(&look, letters.iter().zip(&groups).filter(|(letter, _)| !locked(letter)))?;
    let bases = Onto::new(font, &data, look.mark.code)?;
    let entry = |(letter, group): (&Letter, &Group)| {
        let mut out = Map::new();
        out.insert("glyph".into(), json!(letter.name));
        out.insert("form".into(), json!(letter.form()));
        let (mut group, holds, mut reason) = match group {
            Group::Lacks => ("lacks", None, None),
            Group::Missing => ("missing", None, None),
            Group::Other(held) => ("otherAccent", Some(held), None),
            Group::Own(why) => ("ownDrawing", None, Some(why)),
            Group::NoLetter(why) => ("letterMissing", None, Some(why)),
            Group::Has => ("has", None, None),
        };
        let mut waits = None;
        match verdicts.get(letter.name.as_str()) {
            Some(Told::Waits(what)) => waits = Some(what),
            Some(Told::NotPossible(why)) => (group, reason) = ("notPossible", Some(why)),
            None => {}
        }
        out.insert("group".into(), json!(group));
        for (key, told) in [("holds", holds), ("reason", reason), ("waits", waits)] {
            if let Some(told) = told {
                out.insert(key.into(), json!(told));
            }
        }
        if locked(letter) {
            out.insert("locked".into(), json!(true));
        }
        let onto = bases.of(letter);
        if !onto.is_empty() {
            out.insert("onto".into(), json!(onto));
        }
        Value::Object(out)
    };
    let list: Vec<Value> = letters.iter().zip(&groups).map(entry).collect();
    Ok(json!({"mark": look.mark.name, "letters": list}))
}

/// What there is to say of a letter that would be given the mark.
enum Told {
    Waits(String),
    NotPossible(String),
}

/// What comes of giving the mark to `letters`: to those that lack it, and once more with those that have another form, for
/// these. By name, without those there is nothing to say of.
fn verdicts<'l>(look: &Look, letters: impl Iterator<Item = (&'l Letter, &'l Group)>) -> Result<HashMap<String, Told>> {
    let (mut lacking, mut others): (Vec<&Letter>, Vec<&Letter>) = (Vec::new(), Vec::new());
    for (letter, group) in letters {
        match group {
            Group::Lacks | Group::Missing => lacking.push(letter),
            Group::Other(_) => others.push(letter),
            _ => {}
        }
    }
    let mut out = HashMap::new();
    let mut tell = |letters: &[&Letter], of: &[&Letter]| -> Result<()> {
        if of.is_empty() {
            return Ok(());
        }
        let names: HashSet<&str> = of.iter().map(|l| l.name.as_str()).collect();
        let told: Vec<(String, Told)> = match give(look, letters) {
            Ok(given) => {
                let skipped = given.skipped.into_iter().map(|(name, why)| (name, Told::NotPossible(why)));
                skipped.chain(given.waiting.into_iter().map(|(name, what)| (name, Told::Waits(what)))).collect()
            }
            // The command would fail as a whole.
            Err(EngineError::Disabled(_, why)) => names.iter().map(|name| (name.to_string(), Told::NotPossible(why.clone()))).collect(),
            Err(e) => return Err(e),
        };
        out.extend(told.into_iter().filter(|(name, _)| names.contains(name.as_str())));
        Ok(())
    };
    tell(&lacking, &lacking)?;
    let all: Vec<&Letter> = lacking.iter().chain(&others).copied().collect();
    tell(&all, &others)?;
    Ok(out)
}

fn add_mark(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.addMark", v)?;
    let data = s.glyph_data()?;
    let font = s.doc()?.font.clone();
    let look = Look::new(&p, &font, &data)?;
    let named = p.opt_strings("glyphs")?;
    if named.as_ref().is_some_and(|names| names.len() > MAX_GLYPHS) {
        return Err(p.bad(format!("`glyphs` holds more than {MAX_GLYPHS} names")));
    }
    let of: Vec<String> = named.iter().flatten().map(|name| (*name).to_string()).collect();
    let replace = Replace::parse(&p, &of)?;
    if named.is_none() && matches!(replace, Replace::All(true)) {
        return Err(p.bad("`replace` needs `glyphs`: name the letters whose drawing is to give way"));
    }
    let letters = look.letters()?;
    let (mut plain, mut budget) = (Vec::new(), MAX_WORK);
    let mut skipped: Vec<(String, String)> = Vec::new();
    let locked = |name: &str| font.glyph(name).is_some_and(|g| g.info.locked);
    let mut wanted: Vec<&Letter> = Vec::new();
    match named {
        Some(names) => {
            let mut seen = HashSet::new();
            let by_name: HashMap<&str, &Letter> = letters.iter().map(|l| (l.name.as_str(), l)).collect();
            for name in names.into_iter().filter(|n| seen.insert(*n)) {
                let why = match by_name.get(name) {
                    None => format!("it is not known to carry `{}`", look.mark.name),
                    Some(_) if locked(name) => "it is locked".to_string(),
                    Some(letter) => match look.group(letter) {
                        Group::Has => "it has the mark already".to_string(),
                        Group::Own(_) if replace.takes(name) => {
                            work::check()?;
                            match without_accent(&look, letter, &mut budget) {
                                Ok(without) => {
                                    plain.push(without);
                                    wanted.push(letter);
                                    continue;
                                }
                                Err(why) => why,
                            }
                        }
                        Group::Own(why) | Group::NoLetter(why) => why,
                        Group::Lacks | Group::Missing | Group::Other(_) => {
                            wanted.push(letter);
                            continue;
                        }
                    },
                };
                skipped.push((name.to_string(), why));
            }
        }
        None => wanted.extend(letters.iter().filter(|l| !locked(&l.name) && matches!(look.group(l), Group::Lacks | Group::Missing))),
    }
    let Replaced { given, names: replaced, kept, hints } = give_in_place(&look, &wanted, plain, &mut budget)?;
    skipped.extend(kept);
    skipped.extend(given.skipped);
    if !(given.added.is_empty() && given.changed.is_empty()) {
        s.edit_told("Add Accent", |f, told| {
            *f = given.font;
            hints.into_iter().for_each(|(glyph, layer, report)| told.hints_kept(&glyph, &layer, report));
            Ok(())
        })?;
    }
    let told =
        |list: Vec<(String, String)>| -> Vec<Value> { list.into_iter().map(|(glyph, reason)| json!({"glyph": glyph, "reason": reason})).collect() };
    let (waiting, skipped) = (told(given.waiting), told(skipped));
    Ok(json!({"mark": look.mark.name, "added": given.added, "changed": given.changed, "replaced": replaced, "waiting": waiting, "skipped": skipped}))
}
