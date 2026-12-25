//! The text of the page Kerning: the pairs most fonts kern and those this font kerns most, each between straight letters.

use std::collections::HashSet;

use glyphcraft_spacing::kerning::{Direction, Position, Side, facing};

use crate::places::properties::p28_groups::rank;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::script_of;
use crate::places::shared::words::Drawn;

const USUAL: [&str; 42] = [
    "AV", "VA", "AT", "TA", "AY", "YA", "AW", "WA", "LT", "LV", "LY", "PA", "To", "Ta", "Te", "Tr", "Ty", "Va", "Ve", "Vo", "Wa", "We", "Wo", "Ya",
    "Ye", "Yo", "av", "ay", "vo", "yo", "wo", "ke", "ra", "rv", "fo", "r.", "y,", "T.", "V,", "P.", "11", "74",
];
/// The letters a pair stands between, on a line each.
const BETWEEN: [char; 2] = ['n', 'H'];
/// Most pairs of the page.
const MOST: usize = 160;

/// The text for what is `drawn` of the font, with the kerning of `master`. A font without one of the pairs has its words.
pub fn text(doc: &Doc, drawn: &Drawn, master: &str) -> String {
    let usual = USUAL.iter().filter_map(|pair| {
        let mut chars = pair.chars();
        Some((chars.next()?, chars.next()?))
    });
    let mut seen = HashSet::new();
    let mut lines: Vec<String> = Vec::new();
    let there = |c: &char| drawn.letters.contains(c) && !c.is_whitespace() && !c.is_control();
    let pairs = usual.chain(own(doc, master)).filter(|(a, b)| there(a) && there(b));
    for pair in pairs.filter(|pair| seen.insert(*pair)).take(MOST) {
        lines.extend(standing(pair, drawn));
    }
    if lines.is_empty() {
        lines = drawn.words.iter().take(MOST).cloned().collect();
    }
    lines.join("\n")
}

/// The pairs the font stores for `master`, the ones that move most first. A group has the letter it goes by, else its first
/// one with a character.
fn own(doc: &Doc, master: &str) -> Vec<(char, char)> {
    let Some(index) = &doc.kerning else { return Vec::new() };
    let code = |name: &str| doc.order.entry(name).and_then(|entry| entry.code).and_then(char::from_u32);
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let Ok(table) = index.table(direction, master) else { continue };
        let mut all: Vec<(&str, &str, f64)> = table.pairs().collect();
        all.sort_by(|a, b| b.2.abs().total_cmp(&a.2.abs()).then_with(|| (a.0, a.1).cmp(&(b.0, b.1))));
        let letter = |stored: &str, position: Position| match Side::from_stored(stored) {
            Side::Glyph(name) => code(&name),
            Side::Group(name) => {
                let members = index.members(facing(direction, position), &name);
                members.filter_map(|member| Some((rank(doc, &name, member), code(member)?))).min().map(|(_, c)| c)
            }
        };
        let pairs = all.into_iter().filter_map(|(a, b, _)| Some((letter(a, Position::First)?, letter(b, Position::Second)?)));
        out.extend(pairs.take(MOST));
    }
    out
}

/// The lines of a pair: Latin letters, figures and signs between straight letters, those of another script alone.
fn standing((a, b): (char, char), drawn: &Drawn) -> Vec<String> {
    let latin = [a, b].into_iter().all(|c| !c.is_alphabetic() || script_of(c) == Some("Latin"));
    let straight = BETWEEN.into_iter().filter(|c| latin && drawn.letters.contains(c));
    let lines: Vec<String> = straight.map(|c| format!("{c}{c}{a}{b}{c}{c}")).collect();
    if lines.is_empty() { vec![format!("{a}{b}")] } else { lines }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::places::shared::words::Words;
    use crate::places::testing::font_of;

    #[test]
    fn the_pairs_of_the_font_follow_the_usual_ones_it_has() {
        let mut session = font_of(&"AVno".chars().map(u32::from).collect::<Vec<_>>(), &[]);
        let pair = json!({"left": "uni006F", "right": "uni0041", "value": -40});
        session.execute("kerning.setPair", &pair).unwrap();
        let doc = Doc::read(&mut session, None).unwrap();
        let drawn = Words::default().to_look_at(session.settings(), &doc, None);
        let text = text(&doc, &drawn, &doc.font.masters.first().unwrap().id);
        assert_eq!(text.lines().collect::<Vec<_>>(), ["nnAVnn", "nnVAnn", "nnVonn", "nnoAnn"]);
    }
}
