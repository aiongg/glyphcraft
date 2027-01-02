//! Add Form: the submenu of a letter and of a glyph cell, the same in the menu Glyph, and the glyphs it makes.

use std::collections::{HashMap, HashSet};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::list::Node;
use glyphcraft_kit::tongue::{Label, ours, told_as};
use glyphcraft_kit::{Caret, Cx, Front, Place, RowDef, RowState, Tool, Ui, Value, fill, json, plain};

use crate::Asked;
use crate::acting;
use crate::code_place::show_languages;
use crate::offer::ADD_GLYPHS;
use crate::shape_menu::{Act, Line, Right, line, rows_of, tidy};

/// The ending of a form that starts as a copy of the letter, by its row.
const COPIES: [(&str, &str); 15] = [
    ("start-of-a-word", "init"),
    ("middle-of-a-word", "medi"),
    ("end-of-a-word", "fina"),
    ("tabular", "tf"),
    ("old-style", "osf"),
    ("tabular-old-style", "tosf"),
    ("lining", "lf"),
    ("capital-form", "case"),
    ("vertical-form", "vert"),
    ("left", "left"),
    ("right", "right"),
    ("top", "top"),
    ("bottom", "bottom"),
    ("middle", "middle"),
    ("around", "around"),
];

/// The most places a menu lists without submenus.
const MANY: usize = 8;

/// The small figures: their ending, which is also their feature.
const SMALL: [(&str, &str); 4] =
    [("above-the-fraction-bar", "numr"), ("below-the-fraction-bar", "dnom"), ("superscript", "sups"), ("subscript", "subs")];

/// The rows inside Add Form, as the menu of a letter in the line lists them.
fn listed() -> &'static [Node] {
    let form = |node: &'static Node| match node {
        Node::Row(row) if row.id.ends_with(".add-form") => Some(row.rows.as_slice()),
        _ => None,
    };
    rows_of("21.2.11").iter().find_map(form).unwrap_or_default()
}

/// The rows of Add Form for `glyphs`: a form that all of them have is gray.
pub fn rows(font: &Font, glyphs: &[String]) -> Vec<Option<Line>> {
    rows_in(font, glyphs, listed())
}

fn rows_in(font: &Font, glyphs: &[String], rows: &'static [Node]) -> Vec<Option<Line>> {
    tidy(rows.iter().filter_map(|node| {
        let Node::Row(row) = node else { return Some(None) };
        if !row.rows.is_empty() {
            return line(row.label, Some(Act::Rows(rows_in(font, glyphs, &row.rows)))).map(Some);
        }
        let slug = row.id.rsplit('.').next().unwrap_or("");
        let act = match slug {
            "for-a-language" => glyphs.first().map(|glyph| Act::Languages(glyph.clone())),
            "other" => Some(Act::Dialog(ADD_GLYPHS)),
            slug => slug_of(slug).map(Act::Own),
        };
        line(row.label, act.filter(|_| can(font, glyphs, slug))).map(Some)
    }))
}

/// Whether the row `slug` has something to do for `glyphs`.
fn can(font: &Font, glyphs: &[String], slug: &str) -> bool {
    match slug {
        // A form belongs to one letter there.
        "for-a-language" => glyphs.len() == 1,
        "other" => true,
        "small-capital" | "alternate" => !glyphs.is_empty(),
        // A form the font has is not made again.
        slug => {
            let ending = COPIES.iter().chain(&SMALL).find(|(own, _)| *own == slug).map(|(_, ending)| *ending);
            ending.is_some_and(|ending| lacking(font, glyphs, ending).next().is_some())
        }
    }
}

/// Asks for the places a form can be added for, of the component or the letter `right` is about.
pub fn places(asked: &Asked, ui: &Ui, cx: &Cx<'_>, right: &mut Right) {
    let question = match (right.number, right.shape) {
        ("21.2.3", Some(shape)) => json!({ "glyph": right.glyph, "layer": right.layer, "component": shape }),
        ("21.2.11", _) => json!({ "glyph": right.glyph }),
        _ => return,
    };
    let answer = asked.get(ui, cx, "glyph.formPlaces", &question).filter(|answer| *answer.asked == question);
    right.forms = answer.map_or(Value::Null, |answer| json!({ "question": question, "rows": answer["rows"] }));
}

/// The rows for the places of a letter, from [`places`]; `None` where it has none.
pub fn place_rows(forms: &Value) -> Option<Vec<Option<Line>>> {
    let rows = forms.get("rows")?.as_array().filter(|rows| !rows.is_empty())?;
    let one = |row: &Value, label: &str| {
        let mut params = forms.get("question")?.clone();
        params.as_object_mut()?.insert("place".to_owned(), row.get("place")?.clone());
        let form = Act::Form(params, row["count"].as_u64().unwrap_or(0), row["form"].is_string());
        line(told_as(label), Some(form))
    };
    // Where there are many, those of a kind go into a submenu of their own.
    let many = rows.len() > MANY;
    let mut out: Vec<Option<Line>> = Vec::new();
    let mut groups: Vec<(&str, Vec<Option<Line>>)> = Vec::new();
    for row in rows {
        let (Some(name), group) = (row["name"].as_str(), row["group"].as_str().unwrap_or("")) else { continue };
        if !many || group.is_empty() {
            out.extend(one(row, name).map(Some));
            continue;
        }
        // Without the words the submenu says.
        let short = name.strip_prefix(group).map_or(name, str::trim_start);
        let Some(entry) = one(row, short) else { continue };
        match groups.iter_mut().find(|(own, _)| *own == group) {
            Some((_, rows)) => rows.push(Some(entry)),
            None => groups.push((group, vec![Some(entry)])),
        }
    }
    out.extend(groups.into_iter().map(|(group, rows)| line(ours(group.to_owned()), Some(Act::Rows(rows)))));
    Some(out)
}

/// The row of a component: a submenu of its places, or the only one as a row of its own.
pub fn place_line(label: &'static str, right: &Right) -> Option<Line> {
    let mut rows = place_rows(&right.forms)?;
    match rows.as_mut_slice() {
        [Some(only)] if matches!(only.act, Some(Act::Form(..))) => {
            only.label = fill!("{label} for {place}", label = Label::from(label), place = only.label);
            rows.pop().flatten()
        }
        _ => line(label, Some(Act::Rows(rows))),
    }
}

/// Adds the form, or finds the one there is, and opens it: in place where the component shows it now, else in a new tab.
pub fn add_form(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, desk, stand| {
        let reply = match session.execute("glyph.addForm", &params) {
            Ok(reply) => reply,
            Err(e) => return Some(plain(&e)),
        };
        let form = reply["form"].as_str()?.to_owned();
        let shape = params["component"].as_u64().and_then(|at| usize::try_from(at).ok()).filter(|at| {
            let glyph = session.font().ok().zip(params["glyph"].as_str()).and_then(|(font, name)| font.glyph(name));
            let layer = glyph.and_then(|glyph| glyph.layers.iter().find(|layer| Some(layer.id.as_str()) == params["layer"].as_str()));
            matches!(layer.and_then(|layer| layer.shapes.get(*at)), Some(Shape::Component(own)) if own.glyph == form)
        });
        match (shape, stand.front) {
            (Some(shape), Front::Tab(id)) => {
                if let Some(tab) = desk.tab_mut(id) {
                    tab.go_inside(shape, form.clone());
                }
            }
            _ => {
                if let Some(id) = desk.open(std::slice::from_ref(&form)) {
                    stand.front = Front::Tab(id);
                }
            }
        }
        let count = reply["glyphs"].as_array().map_or(0, Vec::len);
        (reply["added"].as_bool() == Some(true)).then(|| format!("Added {form}: {count} glyphs use it"))
    });
}

/// A row of Add Form in the menu Glyph.
macro_rules! in_menu {
    ($row:literal, $slug:literal) => {
        in_menu!($row, $slug, "Open a letter or select glyphs without this form first")
    };
    ($row:literal, $slug:literal, $needs:literal) => {
        RowDef::new(concat!("glyph.add-form.", $row), |cx| from_menu(cx, $slug)).when(|cx| state(cx, $slug)).needs($needs)
    };
}

/// Add Form in the menu Glyph: for the open letter, or for the letters or cells that are selected.
pub const ROWS: [RowDef; 23] = [
    in_menu!("small-capital", "small-capital", "Open a letter or select glyphs first"),
    in_menu!("alternate", "alternate", "Open a letter or select glyphs first"),
    in_menu!("start-of-a-word", "start-of-a-word"),
    in_menu!("middle-of-a-word", "middle-of-a-word"),
    in_menu!("end-of-a-word", "end-of-a-word"),
    in_menu!("figures.tabular", "tabular"),
    in_menu!("figures.old-style", "old-style"),
    in_menu!("figures.tabular-old-style", "tabular-old-style"),
    in_menu!("figures.lining", "lining"),
    in_menu!("figures.above-the-fraction-bar", "above-the-fraction-bar"),
    in_menu!("figures.below-the-fraction-bar", "below-the-fraction-bar"),
    in_menu!("figures.superscript", "superscript"),
    in_menu!("figures.subscript", "subscript"),
    in_menu!("capital-form", "capital-form"),
    in_menu!("vertical-form", "vertical-form"),
    in_menu!("for-a-place.left", "left"),
    in_menu!("for-a-place.right", "right"),
    in_menu!("for-a-place.top", "top"),
    in_menu!("for-a-place.bottom", "bottom"),
    in_menu!("for-a-place.middle", "middle"),
    in_menu!("for-a-place.around", "around"),
    in_menu!("for-a-language", "for-a-language", "Open one letter or select one glyph first"),
    in_menu!("other", "other"),
];

fn state(cx: &Cx<'_>, slug: &str) -> RowState {
    match cx.font() {
        Some(font) if can(font, &acting::chosen(cx), slug) => RowState::ON,
        _ => RowState::OFF,
    }
}

fn from_menu(cx: &Cx<'_>, slug: &'static str) {
    let glyphs = acting::targets(cx);
    match (slug, cx.tab()) {
        ("other", _) => cx.open(ADD_GLYPHS),
        ("for-a-language", _) => {
            if let [letter] = glyphs.as_slice() {
                show_languages(cx, letter);
            }
        }
        (_, None) => add_and_pick(cx, glyphs, slug),
        (_, Some(tab)) => {
            // In the order of the line, where the new ones stand behind the last.
            let selected = if cx.tool() == Tool::Text { tab.selected_letters().concat() } else { Vec::new() };
            let in_font = |name: &&str| cx.font().is_some_and(|font| font.glyph(name).is_some());
            let names: Vec<String> = selected.iter().filter_map(|place| tab.letter(*place)).filter(in_font).map(str::to_owned).collect();
            match selected.last().filter(|_| !names.is_empty()) {
                Some(last) => add_to_line(cx, names, Some(*last), slug),
                None => add_to_line(cx, glyphs, tab.open_place(), slug),
            }
        }
    }
}

/// Makes the form of one or more letters. The new ones stand in the line after `place`; a single one is open when a drawing
/// tool is on, several are selected.
pub fn add_to_line(cx: &Cx<'_>, glyphs: Vec<String>, place: Option<Place>, form: &'static str) {
    cx.work(move |session, desk, stand| {
        let (new, said) = match add(session, &glyphs, form) {
            Ok(made) => made,
            Err(words) => return Some(words),
        };
        if let (Some(place), Front::Tab(id)) = (place, stand.front)
            && let Some(tab) = desk.tab_mut(id)
        {
            let (line, first) = (place.line, place.letter.saturating_add(1));
            if tab.lines().get(line).is_some_and(|line| first <= line.letters.len()) {
                let several = new.len() > 1;
                let mut at = first;
                for letter in new {
                    tab.insert_added(Place { line, letter: at }, letter);
                    at = at.saturating_add(1);
                }
                if stand.tool != Tool::Text {
                    tab.open_at(Place { line, letter: first });
                } else if several {
                    tab.select_text(Caret { line, at: first }, Caret { line, at });
                } else {
                    tab.set_caret(Caret { line, at });
                }
                if stand.tool == Tool::Text {
                    tab.leave_text();
                }
            }
        }
        Some(said)
    });
}

/// Makes the form of glyphs of the Glyphs view and selects the new ones.
pub fn add_and_pick(cx: &Cx<'_>, glyphs: Vec<String>, form: &'static str) {
    cx.work(move |session, _, stand| match add(session, &glyphs, form) {
        Ok((new, said)) => {
            stand.picked = new.into_iter().collect();
            Some(said)
        }
        Err(words) => Some(words),
    });
}

fn slug_of(slug: &str) -> Option<&'static str> {
    let own = ["small-capital", "alternate"];
    COPIES.iter().chain(&SMALL).map(|(own, _)| *own).chain(own).find(|own| *own == slug)
}

/// The letters whose form with this ending the font doesn't have yet.
fn lacking<'a>(font: &'a Font, glyphs: &'a [String], ending: &'a str) -> impl Iterator<Item = &'a String> {
    // A space among several letters needs no form.
    let several = glyphs.len() > 1;
    glyphs.iter().filter(move |glyph| !(several && *glyph == "space") && font.glyph(&format!("{glyph}.{ending}")).is_none())
}

/// Makes the form of the glyphs: the new ones in the order of those they were made from, and what to say about them.
pub fn add(session: &mut Session, glyphs: &[String], form: &str) -> Result<(Vec<String>, String), String> {
    let mut seen = HashSet::new();
    let own: Vec<String> = glyphs.iter().filter(|glyph| seen.insert(glyph.as_str())).cloned().collect();
    let without = |session: &Session, ending: &str| -> Vec<String> {
        session.font().map(|font| lacking(font, &own, ending).cloned().collect()).unwrap_or_default()
    };
    let names = |session: &Session| -> Vec<String> {
        session.font().map(|font| font.glyphs.iter().map(|glyph| glyph.name.to_string()).collect()).unwrap_or_default()
    };
    let before: HashSet<String> = names(session).into_iter().collect();
    let (command, params) = if let Some((_, ending)) = SMALL.iter().find(|(own, _)| *own == form) {
        ("glyph.addSubSuperscripts", json!({ "glyphs": without(session, ending), "suffix": ending, "feature": ending }))
    } else if let Some((_, ending)) = COPIES.iter().find(|(own, _)| *own == form) {
        ("glyph.duplicateGlyph", json!({ "glyphs": without(session, ending), "suffix": ending }))
    } else if form == "alternate" {
        ("glyph.makeAlternate", json!({ "glyphs": own }))
    } else {
        ("glyph.addSmallCaps", json!({ "glyphs": own }))
    };
    if let Err(e) = session.execute(command, &params) {
        return Err(plain(&e));
    }
    let mut new: Vec<String> = names(session).into_iter().filter(|name| !before.contains(name)).collect();
    // In the order of the letters they were made from: a form has the name of its letter, a point and its ending.
    let places: HashMap<&str, usize> = own.iter().enumerate().map(|(at, glyph)| (glyph.as_str(), at)).collect();
    new.sort_by_cached_key(|new| {
        let letters = new.rmatch_indices('.').filter_map(|(point, _)| new.get(..point));
        letters.filter_map(|letter| places.get(letter)).next().copied().unwrap_or(usize::MAX)
    });
    let said = match new.as_slice() {
        [] => return Err(if own.len() > 1 { "The font already has these forms" } else { "The font already has this form" }.to_owned()),
        [one] => format!("Added {one}"),
        many => format!("Added {} glyphs", many.len()),
    };
    Ok((new, said))
}
