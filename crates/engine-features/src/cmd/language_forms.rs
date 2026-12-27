//! `font.features.languageForms`: the forms that languages have of a letter (7.1.8), which languages share one, and which
//! lack one.

use std::collections::BTreeMap;

use glyphcraft_features::auto::{KNOWN_FORMS, split_locl};
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Letters whose name ends in this are the Urdu forms.
const URDU: &str = ".urdu";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.features.languageForms",
        "List Forms by Language",
        [],
        None,
        "{language?: OpenType language tag (`TRK`; default: all), missing?: bool (default false; true: only what is still missing)} the letters that languages write in another form, with the glyph that is the form. A form is a glyph named after its letter with `.locl` and the language (`be-cy.loclSRB`), or one of those with a name of their own: idotaccent for the i of Turkish, Azerbaijani, Crimean Tatar, Kazakh and Tatar, and the letters with a comma below for Romanian. Languages with the same glyph stand together. `state` is `own` (a drawing of its own), `same` (made of the glyph `sameAs` and nothing else, in every master), `empty` (the glyph is there, and in at least one master nothing is drawn in it) or `missing` (the font has the letter and lacks the glyph). A language that is not listed at a letter uses the letter itself → {languages: [tags], letters: [{letter: name, character: string | null, forms: [{languages: [tags], glyph: name, state, sameAs?: name, exported?: false (the glyph is left out of exports, so no feature shows it)}]}]}",
        has_doc,
        language_forms
    )]
}

/// How a form is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State<'f> {
    Own,
    Same(&'f str),
    Empty,
    Missing,
}

#[derive(Debug)]
struct Form<'f> {
    languages: Vec<&'f str>,
    glyph: &'f str,
    state: State<'f>,
    exported: bool,
}

fn state<'f>(font: &'f Font, glyph: &'f Glyph) -> State<'f> {
    let drawn: Vec<&[Shape]> = font.masters.iter().map(|m| glyph.layer(&m.id).map(|l| l.shapes.as_slice()).unwrap_or_default()).collect();
    if drawn.iter().any(|shapes| shapes.is_empty()) {
        return State::Empty;
    }
    let mut parts = drawn.iter().map(|shapes| match shapes {
        [Shape::Component(part)] if part.transform.is_identity() => Some(part.glyph.as_str()),
        _ => None,
    });
    match parts.next().flatten() {
        Some(first) if parts.all(|other| other == Some(first)) => State::Same(first),
        _ => State::Own,
    }
}

/// The forms by the name of their letter. Each language has one form of a letter.
fn forms(font: &Font) -> BTreeMap<String, Vec<Form<'_>>> {
    let form = |languages: Vec<&'static str>, glyph: &'static str| match font.glyph(glyph) {
        Some(found) => Form { languages, glyph, state: state(font, found), exported: found.export },
        None => Form { languages, glyph, state: State::Missing, exported: true },
    };
    let mut letters: BTreeMap<String, Vec<Form>> = BTreeMap::new();
    for (letter, languages, names) in KNOWN_FORMS {
        let there = names.iter().find(|name| font.glyph(name).is_some()).or(names.first());
        if let Some(name) = there.filter(|_| font.glyph(letter).is_some()) {
            letters.insert((*letter).to_string(), vec![form(languages.to_vec(), name)]);
        }
    }
    for glyph in font.glyphs.iter() {
        let split = split_locl(&glyph.name).or_else(|| Some((glyph.name.strip_suffix(URDU)?.to_string(), "URD")));
        let Some((letter, language)) = split.filter(|(letter, _)| font.glyph(letter).is_some()) else { continue };
        let own = letters.entry(letter).or_default();
        if !own.iter().any(|form| form.languages.contains(&language)) {
            own.push(Form { languages: vec![language], glyph: &glyph.name, state: state(font, glyph), exported: glyph.export });
        }
    }
    letters
}

fn form_json(form: &Form) -> Value {
    let name = match form.state {
        State::Own => "own",
        State::Same(_) => "same",
        State::Empty => "empty",
        State::Missing => "missing",
    };
    let mut out = json!({"languages": form.languages, "glyph": form.glyph, "state": name});
    if let Some(out) = out.as_object_mut() {
        if let State::Same(of) = form.state {
            out.insert("sameAs".into(), json!(of));
        }
        if !form.exported {
            out.insert("exported".into(), json!(false));
        }
    }
    out
}

fn language_forms(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.languageForms", raw)?;
    let language = p.opt_str("language")?.map(str::trim);
    let lacking = p.bool_or("missing", false)?;
    let font = s.font()?;
    let is_asked =
        |form: &Form| language.is_none_or(|tag| form.languages.contains(&tag)) && (!lacking || matches!(form.state, State::Missing | State::Empty));
    let mut languages: Vec<&str> = Vec::new();
    let mut letters = Vec::new();
    let all = forms(font);
    for (letter, forms) in &all {
        let forms: Vec<&Form> = forms.iter().filter(|form| is_asked(form)).collect();
        if forms.is_empty() {
            continue;
        }
        languages.extend(forms.iter().flat_map(|form| &form.languages));
        let code = font.glyph(letter).and_then(|g| g.unicodes.first()).copied().and_then(char::from_u32);
        letters.push(json!({"letter": letter, "character": code.map(String::from), "forms": forms.iter().map(|f| form_json(f)).collect::<Vec<_>>()}));
    }
    languages.sort_unstable();
    languages.dedup();
    Ok(json!({"languages": languages, "letters": letters}))
}
