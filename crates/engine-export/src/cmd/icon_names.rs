//! `iconNames` of the export: typing an icon's name gives the icon. The exported font gets a blank glyph for each
//! character of the names that it has no glyph for, and ligatures from those characters to the icons.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Snippet};

use super::*;

/// The feature that holds the ligatures, on in every app that applies standard ligatures.
const FEATURE: &str = "liga";

/// The glyph name of a character a name may hold: `None` for any other, whose icon is then reached by its code only.
fn glyph_of(c: char) -> Option<String> {
    const DIGITS: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    Some(match c {
        'a'..='z' | 'A'..='Z' => c.to_string(),
        '0'..='9' => (*DIGITS.get(c.to_digit(10)? as usize)?).to_owned(),
        '-' => "hyphen".to_owned(),
        '_' => "underscore".to_owned(),
        '.' => "period".to_owned(),
        _ => return None,
    })
}

/// The exported icons that can be typed: glyphs with codes of the private area only, and a name of two characters or more.
fn icons(font: &Font) -> Vec<String> {
    let private = |code: &u32| (0xE000..=0xF8FF).contains(code);
    let glyphs = font.glyphs.iter().filter(|g| g.export && !g.unicodes.is_empty() && g.unicodes.iter().all(private));
    let typed = |name: &str| name.len() > 1 && name.chars().all(|c| glyph_of(c).is_some());
    glyphs.filter(|g| typed(&g.name)).map(|g| g.name.to_string()).collect()
}

/// Adds the characters and the ligatures of the names to `font`; a font without icons stays as it is.
pub(super) fn add(font: &mut Font) -> Result<()> {
    let names = icons(font);
    if names.is_empty() {
        return Ok(());
    }
    let mut typed: BTreeMap<char, String> = BTreeMap::new();
    for glyph in font.glyphs.iter().filter(|g| g.export) {
        for c in glyph.unicodes.iter().filter_map(|code| char::from_u32(*code)) {
            typed.entry(c).or_insert_with(|| glyph.name.to_string());
        }
    }
    let needed: BTreeSet<char> = names.iter().flat_map(|name| name.chars()).collect();
    for c in needed {
        if typed.contains_key(&c) {
            continue;
        }
        let Some(plain) = glyph_of(c) else { continue };
        // An icon may have the name of a character.
        let mut name = plain.clone();
        let mut at = 1usize;
        while font.glyph(&name).is_some() {
            at = at.saturating_add(1);
            name = format!("{plain}.type{at}");
        }
        font.add_glyph(&name, vec![u32::from(c)], 0.0)?;
        typed.insert(c, name);
    }
    // A backslash lets a glyph have the name of a word of the feature language.
    let mut code = String::new();
    for icon in &names {
        let letters: Vec<String> = icon.chars().filter_map(|c| typed.get(&c)).map(|glyph| format!("\\{glyph}")).collect();
        code.push_str(&format!("sub {} by \\{icon};\n", letters.join(" ")));
    }
    Arc::make_mut(&mut font.features).features.push(Snippet { name: FEATURE.to_owned(), code, ..Snippet::default() });
    Ok(())
}
