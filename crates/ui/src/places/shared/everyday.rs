//! Everyday English words, for a place that has no [`super::words::Words`] yet. The lists are our own.

use super::doc::Doc;
use super::order::Kind;

const WORDS: &str = "winter orange kitchen window garden number planet engine button lantern candle frozen hand anvil bench \
    apple able about river quiet queen square jacket major enjoy object zebra puzzle lazy dozen exit extra next box \
    young yellow system happy value voice every seven five half coffee gift often leaf king walk book market street \
    simple people paper spring mother morning summer music museum minimum little yellow hello wall long glass night \
    light high eight ground group green great grass room moon wood good door floor road boat cloud south north west \
    east white black brown blue silver copper iron stone water bread butter sugar salt pepper lemon onion carrot \
    potato tomato cherry island forest desert valley mountain ocean harbor bridge tunnel station railway airport \
    ticket journey holiday village city tower castle palace temple library school pencil letter page chapter story \
    poem song dance theater picture camera mirror carpet curtain pillow blanket basket bottle table chair sofa lamp \
    clock watch ring crown cloth cotton linen velvet leather feather rabbit turtle tiger lizard sparrow pigeon \
    swift equal quick quarter request unique vivid wave view oval over brave waxy fixed mixed sixty relax jungle jazz \
    fjord judge project joy zero size prize frost craft drift shift effort office affair wolf swamp dwarf";

/// Most words given.
const GIVEN: usize = 24;

/// Words that hold the character `held`, as the letter is written: words with capitals for a capital, numbers for a
/// figure. A letter no word holds stands between two others. The words the font cannot set are left out.
pub fn with(doc: &Doc, held: char, kind: Option<Kind>) -> Vec<String> {
    let lower: String = held.to_lowercase().collect();
    let sets = |w: &String| w.chars().all(|c| doc.letter(c).is_some());
    let mut words: Vec<String> = match kind.map(Kind::plain) {
        Some(Kind::Figure) => {
            let other = |d: char| if d == '0' { '8' } else { '0' };
            vec![
                format!("{held}{}{held}", other(held)),
                format!("19{held}4"),
                format!("2{held}75"),
                format!("{held}{held}"),
                format!("3{held}6"),
                format!("1{held}1"),
            ]
        }
        Some(Kind::Upper) => {
            let first = WORDS.split_whitespace().filter(|w| w.starts_with(&lower)).map(|w| {
                let mut chars = w.chars();
                chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
            });
            let all = WORDS.split_whitespace().filter(|w| w.contains(&lower)).map(str::to_uppercase);
            first.take(4).chain(all).collect()
        }
        Some(Kind::Lower) => WORDS.split_whitespace().filter(|w| w.contains(&lower)).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    words.retain(sets);
    words.dedup();
    if words.is_empty() {
        let about = if kind.map(Kind::plain) == Some(Kind::Upper) { ["H", "O", "HOH"] } else { ["n", "o", "non"] };
        words = about.iter().map(|a| format!("{a}{held}{a}")).filter(sets).collect();
    }
    words.truncate(GIVEN);
    words
}

/// Words to fill lines with.
pub fn plain(doc: &Doc) -> Vec<&'static str> {
    WORDS.split_whitespace().filter(|w| w.chars().all(|c| doc.letter(c).is_some())).collect()
}
