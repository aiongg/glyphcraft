//! Add Form: the submenu of a letter in the line and of a glyph cell, and the glyphs it makes.

use std::collections::{HashMap, HashSet};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::list::Node;
use glyphcraft_kit::{json, plain};

use crate::shape_menu::{Act, Line, line, tidy};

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

/// The small figures: their ending, which is also their feature.
const SMALL: [(&str, &str); 4] =
    [("above-the-fraction-bar", "numr"), ("below-the-fraction-bar", "dnom"), ("superscript", "sups"), ("subscript", "subs")];

/// The rows of Add Form for `glyphs`: a form that all of them have is gray.
pub fn rows(font: &Font, glyphs: &[String], rows: &'static [Node]) -> Vec<Option<Line>> {
    let rows = rows.iter().filter_map(|node| {
        let Node::Row(row) = node else { return Some(None) };
        if !row.rows.is_empty() {
            return line(row.label, Some(Act::Rows(self::rows(font, glyphs, &row.rows)))).map(Some);
        }
        let slug = row.id.rsplit('.').next().unwrap_or("");
        let ending = COPIES.iter().chain(&SMALL).find(|(own, _)| *own == slug).map(|(_, ending)| *ending);
        let act = match slug {
            // A form belongs to one letter there.
            "for-a-language" => glyphs.first().filter(|_| glyphs.len() == 1).map(|glyph| Act::Languages(glyph.clone())),
            "other" => Some(Act::Dialog("23.2.1")),
            "small-capital" => Some(Act::Own(slug_of(slug)?)),
            "alternate" => Some(Act::Own(slug_of(slug)?)),
            // A form the font has is not made again.
            _ => ending.filter(|ending| lacking(font, glyphs, ending).next().is_some()).and_then(|_| Some(Act::Own(slug_of(slug)?))),
        };
        line(row.label, act).map(Some)
    });
    tidy(rows)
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
