//! Fractions (M8.11).
//!
//! Rows: `autoFeature.frac`, `autoFeature.afrc`.
//!
//! - afrc: one ligature rule per nut fraction of the handbook's list (`sub one' slash' two' by
//!   oneovertwo;`), the longest first and else in that list's order.
//! - frac with a fraction glyph and figures that have both `.numr` and `.dnom` forms: three
//!   lookups, a slash between figures to fraction, the figures after fraction to denominators,
//!   and the figures before it to numerators, at most [`MAX_NUMERATOR_FIGURES`] of them. Figures
//!   that touch no fraction bar stay (`2024 1/2` keeps `2024`). Denominators come first, so in
//!   `1/2/3`, where the 2 is on both sides of a bar, it is a denominator.
//! - frac otherwise: ligature rules onto the precomposed fractions, the Unicode vulgar fractions
//!   in code point order and then the nut fractions, the longest first.
//!
//! A run of figures is one number, so no rule takes a part of it. A precomposed fraction is made
//! only where no figure and no bar stands directly before or after its own (`11/4`, `1/25` and
//! `1/2/3` stay), and a run in which a figure lacks its `.numr` or `.dnom` form stays whole.
//! Both bars, slash and fraction, make fractions and end them.

use std::collections::HashSet;

use super::ligatures::Code;
use super::{AutoContext, AutoEntry, AutoGlyph, Generator};
use crate::FeatureError;

/// This module's generators.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    vec![&ALTERNATIVE_FRACTIONS, &FRACTIONS]
}

/// The default figures, zero to nine.
pub(super) const FIGURES: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/// The glyphs that part a numerator from its denominator, those of U+002F and U+2044.
const BARS: [&str; 2] = ["slash", "fraction"];

/// The suffixes of the small figures, which are a number of their own beside full-size ones: the
/// raised figure of a footnote does not lengthen a denominator.
const SMALL: [&str; 5] = ["sups", "subs", "sinf", "numr", "dnom"];

/// The longest numerator frac forms. A figure is recognised as part of a numerator by the figures
/// and the fraction bar after it, which takes one rule per length; in a longer run the figures
/// farther from the bar keep their default form.
const MAX_NUMERATOR_FIGURES: usize = 10;

/// The precomposed fractions of Unicode, in code point order: name, numerator, denominator.
const VULGAR: [(&str, &str, &str); 19] = [
    ("onequarter", "1", "4"),
    ("onehalf", "1", "2"),
    ("threequarters", "3", "4"),
    ("oneseventh", "1", "7"),
    ("oneninth", "1", "9"),
    ("onetenth", "1", "10"),
    ("onethird", "1", "3"),
    ("twothirds", "2", "3"),
    ("onefifth", "1", "5"),
    ("twofifths", "2", "5"),
    ("threefifths", "3", "5"),
    ("fourfifths", "4", "5"),
    ("onesixth", "1", "6"),
    ("fivesixths", "5", "6"),
    ("oneeighth", "1", "8"),
    ("threeeighths", "3", "8"),
    ("fiveeighths", "5", "8"),
    ("seveneighths", "7", "8"),
    ("zerothirds", "0", "3"),
];

/// The nut fractions afrc takes, in the handbook's order: numerator word, `over`, denominator
/// word.
const NUT: [&str; 47] = [
    "oneovertwo",
    "zerooverthree",
    "oneoverthree",
    "twooverthree",
    "oneoverfour",
    "threeoverfour",
    "oneoverfive",
    "twooverfive",
    "threeoverfive",
    "fouroverfive",
    "oneoversix",
    "fiveoversix",
    "oneoverseven",
    "twooverseven",
    "threeoverseven",
    "fouroverseven",
    "fiveoverseven",
    "sixoverseven",
    "oneovereight",
    "threeovereight",
    "fiveovereight",
    "sevenovereight",
    "oneovernine",
    "twoovernine",
    "fourovernine",
    "fiveovernine",
    "sevenovernine",
    "eightovernine",
    "oneoverten",
    "threeoverten",
    "sevenoverten",
    "nineoverten",
    "oneovereleven",
    "twoovereleven",
    "threeovereleven",
    "fourovereleven",
    "fiveovereleven",
    "sixovereleven",
    "sevenovereleven",
    "eightovereleven",
    "nineovereleven",
    "tenovereleven",
    "oneovertwelve",
    "fiveovertwelve",
    "sevenovertwelve",
    "elevenovertwelve",
    "oneoveronehundred",
];

/// The number words of the nut fraction names, as digits.
fn number(word: &str) -> Option<&'static str> {
    Some(match word {
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "ten" => "10",
        "eleven" => "11",
        "twelve" => "12",
        "onehundred" => "100",
        _ => return None,
    })
}

/// The numerator and denominator of a nut fraction name.
fn nut_parts(name: &str) -> Option<(&'static str, &'static str)> {
    let (numerator, denominator) = name.split_once("over")?;
    Some((number(numerator)?, number(denominator)?))
}

/// The default figures that write `number`.
fn figures_of(number: &str) -> Option<Vec<&'static str>> {
    number.chars().map(|c| FIGURES.get(usize::try_from(c.to_digit(10)?).ok()?).copied()).collect()
}

/// A precomposed fraction of the font and the figures it stands for.
struct Made<'a> {
    name: &'a str,
    numerator: Vec<&'static str>,
    denominator: Vec<&'static str>,
}

impl<'a> Made<'a> {
    /// The fraction, when the font has every glyph it names.
    fn new(cx: &AutoContext, (name, numerator, denominator): (&'a str, &str, &str)) -> Option<Self> {
        let made = Made { name, numerator: figures_of(numerator)?, denominator: figures_of(denominator)? };
        (cx.has(name) && made.numerator.iter().chain(&made.denominator).all(|f| cx.has(f))).then_some(made)
    }

    /// How many figures the numerator and the denominator have.
    fn lengths(&self) -> (usize, usize) {
        (self.numerator.len(), self.denominator.len())
    }
}

/// Whether `glyph` beside a fraction makes its number longer: a full-size figure in any form, or a
/// bar, by its name or by the character it is typed with.
fn lengthens(glyph: &AutoGlyph) -> bool {
    let (base, suffixes) = glyph.name.split_once('.').unwrap_or((glyph.name.as_str(), ""));
    let named = FIGURES.contains(&base) || BARS.contains(&base);
    let typed = glyph.codepoints.iter().any(|cp| matches!(cp, 0x2F..=0x39 | 0x2044));
    (named || typed) && !suffixes.split('.').any(|s| SMALL.contains(&s))
}

/// One place of a rule: the glyph, or the class of several.
fn place(names: &[&str]) -> String {
    match names {
        [name] => (*name).to_string(),
        several => format!("[{}]", several.join(" ")),
    }
}

/// The place that takes the figure `at` finds in each of `made`.
fn figures_at(made: &[Made], at: impl Fn(&Made) -> Option<&'static str>) -> String {
    let used: HashSet<&str> = made.iter().filter_map(at).collect();
    let used: Vec<&str> = FIGURES.into_iter().filter(|f| used.contains(f)).collect();
    place(&used)
}

/// One ligature rule per fraction of `fractions` the font has, skipping repeated inputs, and the
/// exceptions that keep them out of longer numbers. The rules share one lookup, where the first
/// that matches ends the search. So the exception for what comes before a fraction is the first,
/// and the fractions with more figures come before the shorter ones: the exception that keeps 1/10
/// out of 1/100 would hide a later rule for 1/100.
fn fraction_rules<'a>(cx: &AutoContext, fractions: impl Iterator<Item = (&'a str, &'a str, &'a str)>) -> Result<Code, FeatureError> {
    let mut code = Code::default();
    let bars: Vec<&str> = BARS.into_iter().filter(|b| cx.has(b)).collect();
    let mut seen = HashSet::new();
    let mut made: Vec<Made> =
        fractions.filter_map(|f| Made::new(cx, f)).filter(|m| seen.insert((m.numerator.clone(), m.denominator.clone()))).collect();
    if bars.is_empty() || made.is_empty() {
        return Ok(code);
    }
    // Stable: fractions of the same lengths keep their order.
    made.sort_by_key(|m| {
        let (numerator, denominator) = m.lengths();
        (std::cmp::Reverse(numerator.saturating_add(denominator)), numerator)
    });
    let bar = place(&bars);
    let longer: Vec<&str> = cx.glyphs().iter().filter(|g| lengthens(g)).map(|g| g.name.as_str()).collect();
    let longer = place(&longer);
    code.line(&format!("ignore sub {longer} {}';", figures_at(&made, |m| m.numerator.first().copied())))?;
    for same in made.chunk_by(|a, b| a.lengths() == b.lengths()) {
        let (numerator, denominator) = same.first().map(Made::lengths).unwrap_or_default();
        let mut places: Vec<String> = (0..numerator).map(|i| figures_at(same, |m| m.numerator.get(i).copied())).collect();
        places.push(bar.clone());
        places.extend((0..denominator).map(|i| figures_at(same, |m| m.denominator.get(i).copied())));
        if let Some((first, rest)) = places.split_first() {
            code.line(&format!("ignore sub {first}' {} {longer};", rest.join(" ")))?;
        }
        for m in same {
            code.line(&format!("sub {}' {bar}' {}' by {};", m.numerator.join("' "), m.denominator.join("' "), m.name))?;
        }
    }
    Ok(code)
}

fn nut_fractions() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    NUT.iter().filter_map(|name| nut_parts(name).map(|(n, d)| (*name, n, d)))
}

/// afrc.
struct AlternativeFractions;

static ALTERNATIVE_FRACTIONS: AlternativeFractions = AlternativeFractions;

impl Generator for AlternativeFractions {
    fn names(&self) -> &'static [&'static str] {
        &["afrc"]
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let code = fraction_rules(cx, nut_fractions())?;
        Ok(if code.is_empty() { Vec::new() } else { vec![code.feature("afrc")] })
    }
}

/// frac.
struct Fractions;

static FRACTIONS: Fractions = Fractions;

impl Generator for Fractions {
    fn names(&self) -> &'static [&'static str] {
        &["frac"]
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let paired: Vec<(&str, String, String)> =
            FIGURES.iter().map(|f| (*f, format!("{f}.numr"), format!("{f}.dnom"))).filter(|(f, n, d)| cx.has(f) && cx.has(n) && cx.has(d)).collect();
        let code = if cx.has("fraction") && !paired.is_empty() {
            let figures: Vec<&str> = paired.iter().map(|(f, _, _)| *f).collect();
            let numerators: Vec<&str> = paired.iter().map(|(_, n, _)| n.as_str()).collect();
            let denominators: Vec<&str> = paired.iter().map(|(_, _, d)| d.as_str()).collect();
            // The figures without both forms: a run that holds one stays whole.
            let bare: Vec<&str> = FIGURES.into_iter().filter(|f| cx.has(f) && !figures.contains(f)).collect();
            let (figures, numerators, denominators) = (figures.join(" "), numerators.join(" "), denominators.join(" "));
            let run = |length: usize| format!("[{figures}] ").repeat(length);
            let mut code = Code::default();
            if cx.has("slash") {
                code.line("lookup frac_bar {")?;
                if !bare.is_empty() {
                    let bare = place(&bare);
                    for between in 1..=MAX_NUMERATOR_FIGURES {
                        code.line(&format!("\tignore sub {bare} {}slash';", run(between)))?;
                        code.line(&format!("\tignore sub slash' {}{bare};", run(between)))?;
                    }
                }
                code.line(&format!("\tsub [{figures}] slash' [{figures}] by fraction;"))?;
                code.line("} frac_bar;")?;
                code.line("")?;
            }
            code.line("lookup frac_dnom {")?;
            if !bare.is_empty() {
                let bare = place(&bare);
                for between in 0..MAX_NUMERATOR_FIGURES {
                    code.line(&format!("\tignore sub [{figures}]' {}{bare};", run(between)))?;
                }
            }
            code.line(&format!("\tsub [fraction {denominators}] [{figures}]' by [{denominators}];"))?;
            code.line("} frac_dnom;")?;
            code.line("")?;
            code.line("lookup frac_numr {")?;
            if !bare.is_empty() {
                // The figures of a run change from left to right, so one after a figure that kept its
                // default form belongs to a run that stays.
                code.line(&format!("\tignore sub [{} {figures}] [{figures}]';", bare.join(" ")))?;
            }
            for following in 0..MAX_NUMERATOR_FIGURES {
                code.line(&format!("\tsub [{figures}]' {}fraction by [{numerators}];", run(following)))?;
            }
            code.line("} frac_numr;")?;
            code
        } else {
            fraction_rules(cx, VULGAR.iter().copied().chain(nut_fractions()))?
        };
        Ok(if code.is_empty() { Vec::new() } else { vec![code.feature("frac")] })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::Features;

    use super::super::AutoGlyph;
    use super::*;

    fn names(names: &[&str]) -> AutoContext {
        let glyphs = names.iter().map(|n| AutoGlyph { name: n.to_string(), ..AutoGlyph::default() }).collect();
        AutoContext::new(glyphs, Arc::new(Features::default())).unwrap()
    }

    fn with_figures(extra: &[&str]) -> AutoContext {
        let mut list: Vec<&str> = FIGURES.to_vec();
        list.extend_from_slice(extra);
        names(&list)
    }

    fn code(entries: &[AutoEntry]) -> Option<&str> {
        entries.first().map(|e| e.code.as_str())
    }

    #[test]
    fn every_nut_fraction_name_parses() {
        assert!(NUT.iter().all(|n| nut_parts(n).is_some()));
        assert_eq!(nut_parts("oneoveronehundred"), Some(("1", "100")));
    }

    const RUN: &str = "zero one two three four five six seven eight nine";

    /// Oswald: a fraction glyph but no numerators, so the precomposed fractions, in code point
    /// order although the font lists onehalf first.
    #[test]
    fn frac_falls_back_to_precomposed_fractions_outside_longer_numbers() {
        let cx = with_figures(&["slash", "fraction", "onehalf", "onequarter", "threequarters"]);
        let entries = FRACTIONS.generate(&cx).unwrap();
        let expected = format!(
            "ignore sub [{RUN} slash fraction] [one three]';\n\
             ignore sub [one three]' [slash fraction] [two four] [{RUN} slash fraction];\n\
             sub one' [slash fraction]' four' by onequarter;\n\
             sub one' [slash fraction]' two' by onehalf;\n\
             sub three' [slash fraction]' four' by threequarters;\n"
        );
        assert_eq!(code(&entries), Some(expected.as_str()));
        assert!(FRACTIONS.generate(&with_figures(&["slash", "fraction"])).unwrap().is_empty());
        assert!(FRACTIONS.generate(&with_figures(&["onehalf"])).unwrap().is_empty(), "no bar");
        assert!(FRACTIONS.generate(&names(&["one", "slash", "onehalf"])).unwrap().is_empty(), "no two");
    }

    /// Every full-size form of a figure or a bar lengthens a number; the small forms do not.
    #[test]
    fn the_other_forms_of_the_figures_end_a_fraction_too() {
        let mut glyphs: Vec<AutoGlyph> =
            ["one", "two", "slash", "one.tf", "two.osf.ss01", "slash.case", "one.sups", "two.dnom", "onehalf", "one-ar", "a"]
                .map(|n| AutoGlyph { name: n.to_string(), ..AutoGlyph::default() })
                .into();
        glyphs.push(AutoGlyph { name: "uni0033".into(), codepoints: vec![0x33], ..AutoGlyph::default() });
        let cx = AutoContext::new(glyphs, Arc::new(Features::default())).unwrap();
        assert_eq!(
            code(&FRACTIONS.generate(&cx).unwrap()),
            Some(
                "ignore sub [one two slash one.tf two.osf.ss01 slash.case uni0033] one';\n\
                 ignore sub one' slash two [one two slash one.tf two.osf.ss01 slash.case uni0033];\n\
                 sub one' slash' two' by onehalf;\n"
            )
        );
    }

    #[test]
    fn frac_with_numerators_and_denominators_uses_three_lookups() {
        let cx = names(&["one", "two", "one.numr", "two.numr", "one.dnom", "two.dnom", "slash", "fraction", "onehalf"]);
        let entries = FRACTIONS.generate(&cx).unwrap();
        let code = code(&entries).unwrap();
        let start = "lookup frac_bar {\n\tsub [one two] slash' [one two] by fraction;\n} frac_bar;\n\n\
                     lookup frac_dnom {\n\tsub [fraction one.dnom two.dnom] [one two]' by [one.dnom two.dnom];\n} frac_dnom;\n\n\
                     lookup frac_numr {\n\tsub [one two]' fraction by [one.numr two.numr];\n\
                     \tsub [one two]' [one two] fraction by [one.numr two.numr];\n";
        assert!(code.starts_with(start), "{code}");
        assert!(code.ends_with(" fraction by [one.numr two.numr];\n} frac_numr;\n"), "{code}");
        assert_eq!(code.matches(" fraction by [one.numr").count(), MAX_NUMERATOR_FIGURES, "one rule per length");
    }

    /// The longest first: the exception that keeps 1/10 out of 1/100 stands after the rule for 1/100.
    #[test]
    fn afrc_writes_one_rule_per_nut_fraction() {
        let cx = with_figures(&["slash", "oneoverten", "oneovertwo", "oneovereleven", "oneoveronehundred", "twooverthirteen"]);
        let entries = ALTERNATIVE_FRACTIONS.generate(&cx).unwrap();
        let expected = format!(
            "ignore sub [{RUN} slash] one';\n\
             ignore sub one' slash one zero zero [{RUN} slash];\n\
             sub one' slash' one' zero' zero' by oneoveronehundred;\n\
             ignore sub one' slash one [zero one] [{RUN} slash];\n\
             sub one' slash' one' zero' by oneoverten;\n\
             sub one' slash' one' one' by oneovereleven;\n\
             ignore sub one' slash two [{RUN} slash];\n\
             sub one' slash' two' by oneovertwo;\n"
        );
        assert_eq!(code(&entries), Some(expected.as_str()));
        assert!(ALTERNATIVE_FRACTIONS.generate(&with_figures(&["oneovertwo"])).unwrap().is_empty());
    }
}
