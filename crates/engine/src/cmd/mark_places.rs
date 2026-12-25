//! Add Accent: the letters that are known to carry a mark (`glyph.markPlaces`), and giving it to them (`glyph.addMark`).
//!
//! Rows: `spec/inventory/09-reusing-shapes.toml` (`glyph.markPlaces`, `glyph.addMark`).
//!
//! A letter is known by its recipe ([`compose::composition_of`]): the font's glyphs, and every character Unicode builds
//! with the mark, whether or not the font has it. The recipe also says which form of the mark the letter takes (the
//! `.case` one on a capital), unless the form itself was named (`acutecomb.001`). A letter whose accent is drawn, or
//! that is built of other parts, is left alone. Nothing that is there moves: a letter gets the component and, where the
//! mark and the letter have nothing to meet by, the default anchors. A mark that cannot get its anchor, because that would
//! move it in another glyph, and that no other letter places, is not given: it would stand beside every such letter.

use std::collections::HashSet;

use glyphcraft_components::align;
use glyphcraft_components::{ComponentIndex, compose, first_places};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, MAX_GLYPHS, Shape, Transform, insert_by_sort_key};
use serde_json::{Map, Value, json};

use super::glyph_set::fresh_glyph;
use super::{CommandSpec, cmd, has_doc};
use crate::params::Params;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyph.markPlaces",
            "Letters That Take a Mark",
            [],
            None,
            "{mark: name} the letters known to carry the mark: those of the font in its order, then those it lacks. `group` is \"lacks\" (holds its letter without the mark), \"missing\" (not in the font, or nothing drawn), \"otherAccent\" (holds another form of the mark), \"ownDrawing\" (drawn or built otherwise), \"letterMissing\" (the font lacks a glyph it is built of), \"notPossible\" (the mark cannot be given; `reason` says why) or \"has\". `form` is the form of the mark the letter would get, `holds` the other one it has now → {mark, letters: [{glyph, group, form, holds?, locked?, reason?}]}",
            has_doc,
            mark_places
        ),
        cmd!(
            "glyph.addMark",
            "Add Accent",
            [],
            None,
            "{mark: name, glyphs?: [names] (default every letter glyph.markPlaces groups as \"lacks\" or \"missing\", locked ones aside)} gives the mark to the letters, in one undo step. A letter the font lacks is added; one that holds its letter alone gets the mark component on every master, on its anchor; one that holds another form of the mark, only when named here, has that component pointed at the new form. `mark` names a plain mark, and each letter takes the form its recipe prefers, or a form with a suffix, and each takes exactly that. A letter whose accent is drawn stays as it is → {mark, added: [names], changed: [names], skipped: [{glyph, reason}]}",
            has_doc,
            add_mark
        ),
    ]
}

/// The mark asked for.
struct Mark {
    name: String,
    /// A form was named, which every letter takes.
    exact: bool,
    code: Option<u32>,
}

/// One letter that carries the mark, as its recipe has it.
struct Letter {
    name: String,
    /// Its code point, for a letter that is not in the font.
    code: Option<u32>,
    /// What it is built of, the letter first, with the form of the mark it would get.
    parts: Vec<String>,
    /// Which of the parts are the mark.
    slots: Vec<usize>,
}

/// What a source layer holds, against the recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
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

struct Look<'a> {
    font: &'a Font,
    data: &'a GlyphData,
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

    /// Whether `part` is the mark, in any of its forms: by name, by character, or as the spacing accent of that name.
    fn is_form(&self, part: &str) -> bool {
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
    fn letters(&self) -> Vec<Letter> {
        let mut out: Vec<Letter> = Vec::new();
        let mut covered: HashSet<u32> = HashSet::new();
        for glyph in self.font.glyphs.iter() {
            let code = glyph.unicodes.first().copied();
            if let Some(letter) = self.letter(&glyph.name, code) {
                out.push(letter);
            }
            covered.extend(glyph.unicodes.iter().copied());
        }
        let Some(mark) = self.mark.code else { return out };
        for code in self.data.decomposable() {
            if covered.contains(&code) || !self.data.full_canonical_decomposition(code).is_some_and(|parts| parts.contains(&mark)) {
                continue;
            }
            let name = self.data.nice_name(code);
            // A glyph of that name without the code point is among the font's already.
            if self.font.glyph(&name).is_none() {
                out.extend(self.letter(&name, Some(code)));
            }
        }
        out
    }

    fn state(&self, letter: &Letter, layer: &Layer) -> State {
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
        if !states.is_empty() && all(State::Has) {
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

    /// Refuses a letter on which the mark would stand beside: it has no anchor of its own, another glyph uses it, so it
    /// got none ([`first_places::ready_parts`]), and no letter says where it goes.
    fn held_somewhere(&self, font: &Font, letter: &Letter) -> std::result::Result<(), String> {
        let Some(glyph) = font.glyph(&letter.name) else { return Ok(()) };
        // What is placed by hand stays where it is, whatever form it is pointed at.
        let changes = |layer: &Layer| match self.state(letter, layer) {
            State::Empty | State::Bare => true,
            State::Other => {
                layer.shapes.iter().any(|s| matches!(s, Shape::Component(c) if self.is_form(&c.glyph) && c.info.alignment != Alignment::Disabled))
            }
            State::Has | State::Drawn => false,
        };
        for layer in glyph.layers.iter().filter(|l| l.is_master_layer() && changes(l)) {
            let Some(mark) = first_places::unplaced_mark(font, self.data, &letter.name, &letter.parts, &layer.master) else { continue };
            let users = ComponentIndex::new(font);
            if let Some(user) = users.direct_users(mark).iter().find(|user| **user != letter.name) {
                return Err(format!("`{mark}` has no anchor of its own, and `{user}` uses it: give it its anchor first"));
            }
        }
        Ok(())
    }

    /// Gives `letter` the mark in `font`: whether the glyph is new to it.
    fn give(&self, font: &mut Font, letter: &Letter) -> std::result::Result<bool, String> {
        let new = font.glyph(&letter.name).is_none();
        if new {
            let taken = |code: &u32| font.glyphs.iter().any(|g| g.unicodes.contains(code));
            let codes: Vec<u32> = letter.code.filter(|c| !taken(c)).into_iter().collect();
            let glyph = fresh_glyph(font, self.data, &letter.name, &codes);
            insert_by_sort_key(font, self.data, vec![glyph]).map_err(|e| e.to_string())?;
        }
        first_places::ready_parts(font, self.data, &letter.name, &letter.parts).map_err(|e| e.to_string())?;
        self.held_somewhere(font, letter)?;
        let built = compose::composite_glyph(font, self.data, &letter.name, &letter.parts).map_err(|e| e.to_string())?;
        let Some(old) = font.glyph(&letter.name) else { return Err(format!("there is no glyph `{}`", letter.name)) };
        let mut glyph = Glyph::clone(old);
        let mut appended = Vec::new();
        for layer in glyph.layers.iter_mut().filter(|l| l.is_source_layer()) {
            let Some(composite) = built.layer(&layer.master) else { continue };
            match self.state(letter, layer) {
                State::Empty => {
                    layer.shapes.clone_from(&composite.shapes);
                    if layer.is_master_layer() {
                        layer.width = composite.width;
                    }
                }
                State::Bare => {
                    for &slot in &letter.slots {
                        let Some(part) = letter.parts.get(slot) else { continue };
                        let mut component = Component::new(part.as_str(), 0.0, 0.0);
                        // As in a letter built anew: where it stands for a mark that meets no anchor, and by hand
                        // where other letters have it elsewhere than alignment would.
                        if let Some(Shape::Component(built)) = composite.shapes.get(slot) {
                            component.transform = built.transform;
                            component.info.alignment = built.info.alignment;
                        }
                        let aligned = component.info.alignment != Alignment::Disabled;
                        layer.shapes.push(Shape::Component(component));
                        if aligned {
                            appended.push((layer.id.clone(), layer.shapes.len().saturating_sub(1)));
                        }
                    }
                }
                State::Other => {
                    let form = letter.slots.first().and_then(|&i| letter.parts.get(i));
                    for shape in layer.shapes.iter_mut() {
                        if let Shape::Component(c) = shape
                            && let Some(form) = form
                            && self.is_form(&c.glyph)
                        {
                            c.glyph.clone_from(form);
                        }
                    }
                }
                State::Has | State::Drawn => {}
            }
        }
        {
            let mut slot = font.glyph_mut(&letter.name).map_err(|e| e.to_string())?;
            *slot = glyph;
        }
        for (layer, shape) in appended {
            let Ok(Some(at)) = align::anchored_place(font, &letter.name, &layer, shape) else { continue };
            let mut g = font.glyph_mut(&letter.name).map_err(|e| e.to_string())?;
            if let Some(l) = g.layers.iter_mut().find(|l| l.id == layer)
                && let Some(Shape::Component(c)) = l.shapes.get_mut(shape)
            {
                c.transform = Transform::translate(at.x, at.y);
            }
        }
        Ok(new)
    }
}

/// The character of a glyph: its code point in the font, else the one the database gives its name without the suffix.
fn code_of(font: &Font, data: &GlyphData, name: &str) -> Option<u32> {
    let own = font.glyph(name).and_then(|g| g.unicodes.first().copied());
    own.or_else(|| data.lookup(data.split_suffix(name).0, &[]).unicode.map(|u| u.value))
}

fn mark_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.markPlaces", v)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let look = Look::new(&p, font, &data)?;
    let letters: Vec<Value> = look
        .letters()
        .iter()
        .map(|letter| {
            let mut out = Map::new();
            out.insert("glyph".into(), json!(letter.name));
            out.insert("form".into(), json!(letter.slots.first().and_then(|&i| letter.parts.get(i))));
            let (mut group, holds, mut reason) = match look.group(letter) {
                Group::Lacks => ("lacks", None, None),
                Group::Missing => ("missing", None, None),
                Group::Other(held) => ("otherAccent", Some(held), None),
                Group::Own(why) => ("ownDrawing", None, Some(why)),
                Group::NoLetter(why) => ("letterMissing", None, Some(why)),
                Group::Has => ("has", None, None),
            };
            // Whether it can be given is found by giving it, to a copy of the font.
            if matches!(group, "lacks" | "missing" | "otherAccent")
                && let Err(why) = look.give(&mut Font::clone(font), letter)
            {
                (group, reason) = ("notPossible", Some(why));
            }
            out.insert("group".into(), json!(group));
            if let Some(held) = holds {
                out.insert("holds".into(), json!(held));
            }
            if let Some(why) = reason {
                out.insert("reason".into(), json!(why));
            }
            if font.glyph(&letter.name).is_some_and(|g| g.info.locked) {
                out.insert("locked".into(), json!(true));
            }
            Value::Object(out)
        })
        .collect();
    Ok(json!({"mark": look.mark.name, "letters": letters}))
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
    let letters = look.letters();
    let mut skipped = Vec::new();
    let mut skip = |name: &str, reason: String| skipped.push(json!({"glyph": name, "reason": reason}));
    let locked = |name: &str| font.glyph(name).is_some_and(|g| g.info.locked);
    let wanted: Vec<&Letter> = match named {
        Some(names) => {
            let mut seen = HashSet::new();
            let by_name: std::collections::HashMap<&str, &Letter> = letters.iter().map(|l| (l.name.as_str(), l)).collect();
            let mut out = Vec::new();
            for name in names.into_iter().filter(|n| seen.insert(*n)) {
                match by_name.get(name) {
                    Some(letter) => out.push(*letter),
                    None => skip(name, format!("it is not known to carry `{}`", look.mark.name)),
                }
            }
            out
        }
        None => letters.iter().filter(|l| !locked(&l.name) && matches!(look.group(l), Group::Lacks | Group::Missing)).collect(),
    };
    let mut next = Font::clone(&font);
    let (mut added, mut changed) = (Vec::new(), Vec::new());
    for letter in wanted {
        match look.group(letter) {
            _ if locked(&letter.name) => skip(&letter.name, "it is locked".to_string()),
            Group::Has => skip(&letter.name, "it has the mark already".to_string()),
            Group::Own(why) | Group::NoLetter(why) => skip(&letter.name, why),
            Group::Lacks | Group::Missing | Group::Other(_) => {
                // One that fails leaves no trace, not even an anchor on a part.
                let mut trial = next.clone();
                match look.give(&mut trial, letter) {
                    Ok(new) => {
                        next = trial;
                        if new { added.push(letter.name.clone()) } else { changed.push(letter.name.clone()) }
                    }
                    Err(reason) => skip(&letter.name, reason),
                }
            }
        }
    }
    super::bitmap_region::reference_composites(&mut next, &added);
    s.edit("Add Accent", |f| {
        *f = next;
        Ok(())
    })?;
    Ok(json!({"mark": look.mark.name, "added": added, "changed": changed, "skipped": skipped}))
}
