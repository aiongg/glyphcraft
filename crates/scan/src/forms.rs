//! Letters of one name that are different drawings: small capitals beside capitals, old-style figures beside lining ones, a
//! large initial. An average over both would be neither.
//!
//! | Name | What |
//! |---|---|
//! | `a.sc` | a small capital A |
//! | `1.osf` | an old-style figure, where the pages have lining figures too |
//! | `T.initial` | a T over several lines, where the pages have a usual one too |
//!
//! Handwriting has none of them: its letters differ in height anyway.

use std::collections::BTreeSet;

use unicode_normalization::UnicodeNormalization as _;

use crate::Kind;
use crate::reading::{Letter, Place, Reading};

pub const SMALL_CAPITAL: &str = ".sc";
pub const OLD_STYLE: &str = ".osf";
pub const INITIAL: &str = ".initial";

/// The height of capitals, in x-heights, where the pages do not show it.
pub(crate) const USUAL_CAPITALS: f64 = 1.45;
/// Up to this share of the way from the x-height to the capitals a capital is a small one.
const SMALL_TO: f64 = 0.5;
/// From so many times the height of the capitals on a capital is an initial.
const INITIAL_FROM: f64 = 1.6;
/// A figure that goes this far below the line, in x-heights, hangs.
const HANGS: f64 = 0.15;
/// Both kinds of figures are there when the rarer one has so many, and this share of all.
const LEAST_FIGURES: usize = 3;
const LEAST_SHARE: f64 = 0.08;

fn only(name: &str) -> Option<char> {
    let mut all = name.chars();
    all.next().filter(|_| all.next().is_none())
}

fn is_capital(letter: &Letter) -> bool {
    only(&letter.name).is_some_and(|c| c.is_uppercase() && c.to_lowercase().count() == 1)
}

fn has_mark(c: char) -> bool {
    c.nfd().count() > 1
}

/// Over the line, in x-heights.
fn height(letter: &Letter, x_height: f64) -> f64 {
    (letter.anchor.y - letter.bounds.y0) / x_height.max(1e-9)
}

fn middle(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

fn has_small(letters: &[Letter]) -> bool {
    letters.iter().any(|l| l.name.chars().any(char::is_lowercase))
}

/// How large the capitals of the pages are.
pub(crate) struct Sizes {
    /// Capitals in x-heights.
    capitals: f64,
}

impl Sizes {
    pub(crate) fn of(reading: &Reading) -> Sizes {
        let mut all = Vec::new();
        if reading.kind() == Kind::Print {
            for (_, _, letters, x) in reading.rows().filter(|r| has_small(r.2)) {
                let plain = letters.iter().filter(|l| is_capital(l) && !l.name.chars().any(has_mark));
                all.extend(plain.map(|l| height(l, x)).filter(|h| (1.2..2.0).contains(h)));
            }
        }
        Sizes { capitals: middle(all).unwrap_or(USUAL_CAPITALS) }
    }

    /// How many times too large the x-height of a line is: one of capitals alone was measured by them.
    pub(crate) fn stretch(&self, letters: &[Letter]) -> f64 {
        // The x-height is not needed: a line without small letters whose capitals end where its x-height does.
        let capitals = letters.iter().filter(|l| is_capital(l)).count();
        if has_small(letters) || capitals < 2 || 2 * capitals < letters.len() { 1.0 } else { self.capitals }
    }
}

/// Whether a figure is old-style or lining; `None` for a 6 and an 8, which are alike in both.
fn old_style(c: char, height: f64, depth: f64, sizes: &Sizes) -> Option<bool> {
    let low = height < 1.0 + SMALL_TO * (sizes.capitals - 1.0);
    match c {
        '0' | '1' | '2' => Some(low),
        '3' | '4' | '5' | '7' | '9' => Some(low || depth > HANGS),
        _ => None,
    }
}

/// Every letter that has a name, with the name it goes by among the examples; not those that touch and could not be cut apart.
pub(crate) fn names(reading: &Reading) -> Vec<(Place, String)> {
    let mut out: Vec<(Place, String)> = Vec::new();
    let print = reading.kind() == Kind::Print;
    let sizes = Sizes::of(reading);
    let (mut old, mut lining, mut initials) = (Vec::new(), 0usize, Vec::new());
    for (scan, line, letters, x) in reading.rows() {
        let x = x / sizes.stretch(letters);
        let start = out.len();
        // By the letter's number in the line: not every letter is an example.
        let mut index = vec![None; letters.len()];
        for (k, l) in letters.iter().enumerate().filter(|(_, l)| !l.is_open()) {
            if let Some(i) = index.get_mut(k) {
                *i = Some(out.len());
            }
            out.push(((scan, line, k), l.name.clone()));
        }
        if !print || out.len() == start {
            continue;
        }
        let low = |l: &Letter| {
            let mark = if l.name.chars().any(has_mark) { 0.35 } else { 0.0 };
            is_capital(l) && height(l, x) < 1.0 + SMALL_TO * (sizes.capitals - 1.0) + mark
        };
        for (k, l) in letters.iter().enumerate() {
            let Some(at) = index.get(k).copied().flatten() else { continue };
            if low(l) {
                // One alone is rather a letter with a wrong name.
                let before = !l.space && k.checked_sub(1).and_then(|i| letters.get(i)).is_some_and(low);
                let after = letters.get(k + 1).is_some_and(|n| !n.space && low(n));
                if let Some((_, name)) = out.get_mut(at).filter(|_| before || after) {
                    *name = format!("{}{SMALL_CAPITAL}", l.name.to_lowercase());
                }
            } else if is_capital(l) && height(l, x) > INITIAL_FROM * sizes.capitals {
                initials.push(at);
            }
        }
        // Figures side by side are of one kind.
        let figure = |l: &Letter| only(&l.name).filter(char::is_ascii_digit);
        let mut k = 0;
        while k < letters.len() {
            let run = letters.iter().skip(k).enumerate().take_while(|(i, l)| figure(l).is_some() && (*i == 0 || !l.space)).count();
            let own = letters.iter().skip(k).take(run);
            let votes: Vec<bool> =
                own.filter_map(|l| old_style(figure(l)?, height(l, x), (l.bounds.y1 - l.anchor.y) / x.max(1e-9), &sizes)).collect();
            let places = index.iter().skip(k).take(run).filter_map(|i| *i);
            if 2 * votes.iter().filter(|v| **v).count() > votes.len() {
                old.extend(places);
            } else {
                lining += run;
            }
            k += run.max(1);
        }
    }
    let rarer = old.len().min(lining);
    if rarer >= LEAST_FIGURES && rarer as f64 >= LEAST_SHARE * (old.len() + lining) as f64 {
        for at in old {
            if let Some((_, name)) = out.get_mut(at) {
                name.push_str(OLD_STYLE);
            }
        }
    }
    let large: BTreeSet<usize> = initials.into_iter().collect();
    let usual: BTreeSet<String> = out.iter().enumerate().filter(|(i, _)| !large.contains(i)).map(|(_, (_, name))| name.clone()).collect();
    for at in large {
        if let Some((_, name)) = out.get_mut(at).filter(|(_, name)| usual.contains(name)) {
            name.push_str(INITIAL);
        }
    }
    out
}

/// A name of [`Reading::examples`] as its text and the form it is, one of the constants of this module or empty. The text of
/// a small capital is its small letter.
pub fn parted(name: &str) -> (&str, &str) {
    [SMALL_CAPITAL, OLD_STYLE, INITIAL]
        .into_iter()
        .find_map(|form| Some((name.strip_suffix(form).filter(|text| !text.is_empty())?, form)))
        .unwrap_or((name, ""))
}
