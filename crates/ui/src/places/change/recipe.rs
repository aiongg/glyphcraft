//! What a change is made of: what it makes, its steps, and the ready ones it begins from.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{Category, GlyphData};
use serde::{Deserialize, Serialize};

use super::ChangeWords;
use super::steps::{Kind, MAX_STEPS, Step};
use crate::places::kit::Icon;

/// Most characters of a name ending.
const MAX_ENDING: usize = 32;
/// Most endings one change makes.
const MAX_SMALL: usize = 8;

/// One set of small figures: its name ending, its feature, and how far it is raised, in thousandths of the em.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Small {
    pub ending: String,
    pub feature: String,
    pub up: f64,
    pub on: bool,
}

/// What a change makes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Make {
    /// The letters themselves change.
    #[default]
    Same,
    /// Copies with this name ending change.
    New { ending: String },
    /// Small capitals. Without a height they are as high as the small letters.
    SmallCaps { ending: String, height: Option<f64>, symbols: bool },
    /// Smaller copies, raised or lowered: the size and the stems in hundredths of what they were.
    Small { size: f64, stems: f64, sets: Vec<Small> },
}

/// A change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub make: Make,
    pub steps: Vec<Step>,
    /// Only the drawing of the held weight changes.
    pub one_weight: bool,
    /// New letters that are there already are drawn again.
    pub again: bool,
}

impl Recipe {
    /// The recipe with numbers and names that can be used, whatever was kept.
    pub fn sound(mut self) -> Recipe {
        self.steps.truncate(MAX_STEPS);
        self.steps = self.steps.into_iter().map(Step::sound).collect();
        let fit = |v: f64, low: f64, high: f64, other: f64| if v.is_finite() { v.clamp(low, high) } else { other };
        match &mut self.make {
            Make::Same => {}
            Make::New { ending } => *ending = ending_of(ending).unwrap_or_else(|| ".alt".into()),
            Make::SmallCaps { ending, height, .. } => {
                *ending = ending_of(ending).unwrap_or_else(|| ".sc".into());
                *height = height.filter(|h| h.is_finite() && *h > 0.0).map(|h| h.min(10_000.0));
            }
            Make::Small { size, stems, sets } => {
                *size = fit(*size, 5.0, 100.0, 60.0);
                *stems = fit(*stems, 5.0, 300.0, 75.0);
                sets.truncate(MAX_SMALL);
                sets.retain(|s| ending_of(&s.ending).as_ref() == Some(&s.ending) && s.feature.len() == 4);
                for set in sets {
                    set.up = fit(set.up, -2000.0, 2000.0, 0.0);
                }
            }
        }
        self
    }

    /// Whether it makes letters rather than changing the ones there are.
    pub fn makes_new(&self) -> bool {
        self.make != Make::Same
    }

    /// Whether running it would change nothing.
    pub fn idle(&self) -> bool {
        self.make == Make::Same && self.steps.iter().all(Step::idle)
    }
}

/// `text` as a name ending: a dot, then letters, figures, `_`, `-` and dots. `None` for anything else.
pub fn ending_of(text: &str) -> Option<String> {
    let text = text.trim();
    let own = text.strip_prefix('.').unwrap_or(text);
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let whole = !own.is_empty() && own.len() < MAX_ENDING && own.chars().all(fits) && !own.starts_with('.') && !own.ends_with('.');
    whole.then(|| format!(".{own}"))
}

/// The changes one begins from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ready {
    #[default]
    Own,
    SmallCaps,
    SmallFigures,
    Ending,
    Size,
    Weight,
    Width,
    Slant,
    OneWidth,
    Sides,
    Corners,
}

impl Ready {
    /// Those that make letters, and those that change them.
    pub const NEW: [Ready; 3] = [Ready::SmallCaps, Ready::SmallFigures, Ready::Ending];
    pub const SAME: [Ready; 7] = [Ready::Size, Ready::Weight, Ready::Width, Ready::Slant, Ready::OneWidth, Ready::Sides, Ready::Corners];

    pub fn all() -> impl Iterator<Item = Ready> {
        std::iter::once(Ready::Own).chain(Ready::NEW).chain(Ready::SAME)
    }

    /// Its name in what is kept and on the control channel.
    pub fn id(self) -> &'static str {
        match self {
            Ready::Own => "own",
            Ready::SmallCaps => "smallCaps",
            Ready::SmallFigures => "smallFigures",
            Ready::Ending => "ending",
            Ready::Size => "size",
            Ready::Weight => "weight",
            Ready::Width => "width",
            Ready::Slant => "slant",
            Ready::OneWidth => "oneWidth",
            Ready::Sides => "sides",
            Ready::Corners => "corners",
        }
    }

    pub fn of(id: &str) -> Option<Ready> {
        Ready::all().find(|r| r.id() == id)
    }

    pub fn title(self, words: &ChangeWords) -> &str {
        match self {
            Ready::Own => words.own.as_str(),
            Ready::SmallCaps => words.small_caps.as_str(),
            Ready::SmallFigures => words.small_figures.as_str(),
            Ready::Ending => words.own_ending.as_str(),
            Ready::Size => words.larger.as_str(),
            Ready::Weight => words.bolder.as_str(),
            Ready::Width => words.narrower.as_str(),
            Ready::Slant => words.slanted.as_str(),
            Ready::OneWidth => words.one_width.as_str(),
            Ready::Sides => words.more_room.as_str(),
            Ready::Corners => words.rounder.as_str(),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Ready::Own => Icon::Shapes,
            Ready::SmallCaps => Icon::SmallCaps,
            Ready::SmallFigures => Icon::SmallFigures,
            Ready::Ending => Icon::Copy,
            Ready::Size => Icon::Size,
            Ready::Weight => Icon::Bolder,
            Ready::Width => Icon::Wider,
            Ready::Slant => Icon::Slant,
            Ready::OneWidth => Icon::OneWidth,
            Ready::Sides => Icon::Sides,
            Ready::Corners => Icon::Corners,
        }
    }

    /// The change as it is first offered; `width` is a width letters of the font have.
    pub fn recipe(self, width: f64) -> Recipe {
        let steps = |steps: Vec<Step>| Recipe { steps, ..Recipe::default() };
        let make = |make: Make, steps: Vec<Step>| Recipe { make, steps, ..Recipe::default() };
        match self {
            Ready::Own => steps(Vec::new()),
            Ready::SmallCaps => make(Make::SmallCaps { ending: ".sc".into(), height: None, symbols: false }, Vec::new()),
            Ready::SmallFigures => {
                let set = |ending: &str, up: f64, on: bool| Small { ending: format!(".{ending}"), feature: ending.into(), up, on };
                let sets = vec![set("sups", 350.0, true), set("subs", -150.0, true), set("numr", 280.0, false), set("dnom", 0.0, false)];
                make(Make::Small { size: 60.0, stems: 75.0, sets }, Vec::new())
            }
            Ready::Ending => make(Make::New { ending: ".alt".into() }, Vec::new()),
            Ready::Size => steps(vec![Step::new(Kind::Size, 90.0)]),
            Ready::Weight => steps(vec![Step { way: super::steps::Way::Percent, ..Step::new(Kind::Thickness, 10.0) }]),
            Ready::Width => steps(vec![Step::new(Kind::Width, 90.0)]),
            Ready::Slant => steps(vec![Step::new(Kind::Slant, 10.0)]),
            Ready::OneWidth => steps(vec![Step::neutral(Kind::OneWidth, width)]),
            Ready::Sides => steps(vec![Step { b: 10.0, ..Step::new(Kind::Sides, 10.0) }]),
            Ready::Corners => steps(vec![Step::new(Kind::Corners, 20.0)]),
        }
    }
}

/// A letter and the one that comes of it: the same one when no letters are made.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pair {
    pub from: Arc<str>,
    pub to: Arc<str>,
}

/// What a change does to a choice of letters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairs {
    pub list: Vec<Pair>,
    /// Letters that are there already under the new name and stay as they are.
    pub there: usize,
    /// Locked letters, which stay as they are.
    pub locked: usize,
}

/// The capital and the small letter of a character that has both.
fn cased(c: char) -> Option<(char, char)> {
    let one = |mut all: Box<dyn Iterator<Item = char>>| all.next().filter(|_| all.next().is_none());
    let (upper, lower) = if c.is_uppercase() {
        (c, one(Box::new(c.to_lowercase()))?)
    } else if c.is_lowercase() {
        (one(Box::new(c.to_uppercase()))?, c)
    } else {
        return None;
    };
    (upper != lower).then_some((upper, lower))
}

/// The pairs `recipe` makes of `names`, in their order. A letter that has the ending already gets no second one.
pub fn pairs(font: &Font, data: Option<&GlyphData>, recipe: &Recipe, names: &[Arc<str>]) -> Pairs {
    let mut out = Pairs::default();
    let mut seen: HashSet<Arc<str>> = HashSet::new();
    let mut add = |out: &mut Pairs, from: &Arc<str>, to: String, redraw: bool| {
        let to: Arc<str> = to.into();
        if !seen.insert(Arc::clone(&to)) {
            return;
        }
        match font.glyph(&to) {
            Some(g) if *to == **from || redraw => {
                if g.info.locked {
                    out.locked += 1;
                } else {
                    out.list.push(Pair { from: Arc::clone(from), to });
                }
            }
            Some(_) => out.there += 1,
            None => out.list.push(Pair { from: Arc::clone(from), to }),
        }
    };
    match &recipe.make {
        Make::Same => {
            for name in names.iter().filter(|n| font.glyph(n).is_some()) {
                add(&mut out, name, name.to_string(), false);
            }
        }
        Make::New { ending } => {
            for name in names.iter().filter(|n| font.glyph(n).is_some() && !n.ends_with(ending.as_str())) {
                add(&mut out, name, format!("{name}{ending}"), false);
            }
        }
        Make::Small { sets, .. } => {
            for set in sets.iter().filter(|s| s.on) {
                for name in names.iter().filter(|n| font.glyph(n).is_some() && !n.ends_with(set.ending.as_str())) {
                    add(&mut out, name, format!("{name}{}", set.ending), recipe.again);
                }
            }
        }
        Make::SmallCaps { ending, symbols, .. } => {
            let mut codes: HashMap<u32, &str> = HashMap::new();
            for glyph in font.glyphs.iter() {
                for code in &glyph.unicodes {
                    codes.entry(*code).or_insert(glyph.name.as_str());
                }
            }
            for name in names {
                let Some(code) = font.glyph(name).and_then(|g| g.unicodes.first().copied()) else { continue };
                if let Some((upper, lower)) = char::from_u32(code).and_then(cased) {
                    let Some(upper) = codes.get(&u32::from(upper)) else { continue };
                    let lower = match (codes.get(&u32::from(lower)), data) {
                        (Some(name), _) => (*name).to_string(),
                        (None, Some(data)) => data.nice_name(u32::from(lower)),
                        (None, None) => continue,
                    };
                    add(&mut out, &Arc::from(*upper), format!("{lower}{ending}"), recipe.again);
                } else if *symbols
                    && data.is_some_and(|d| {
                        matches!(d.general_category(code).glyph_category().0, Category::Number | Category::Punctuation | Category::Symbol)
                    })
                {
                    add(&mut out, name, format!("{name}{ending}"), recipe.again);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_model::{Font, Glyph};

    use super::*;

    fn font(letters: &[(&str, Option<char>)]) -> Font {
        let mut font = Font::new("t");
        let made = letters.iter().map(|(name, code)| {
            let mut glyph = Glyph::new(*name);
            glyph.unicodes.extend(code.map(u32::from));
            Arc::new(glyph)
        });
        font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(made.collect());
        font
    }

    fn made(font: &Font, recipe: &Recipe, names: &[&str]) -> (Vec<(String, String)>, usize) {
        let names: Vec<Arc<str>> = names.iter().map(|n| Arc::from(*n)).collect();
        let out = pairs(font, None, recipe, &names);
        (out.list.iter().map(|p| (p.from.to_string(), p.to.to_string())).collect(), out.there)
    }

    fn pair(from: &str, to: &str) -> (String, String) {
        (from.into(), to.into())
    }

    /// Any script with capitals gives small capitals, a script without them none.
    #[test]
    fn a_capital_and_its_small_letter_make_one_small_capital() {
        let font = font(&[("A", Some('A')), ("a", Some('a')), ("De-cy", Some('Д')), ("de-cy", Some('д')), ("beh-ar", Some('ب')), ("one", Some('1'))]);
        let recipe = Ready::SmallCaps.recipe(500.0);
        let all = ["A", "a", "de-cy", "beh-ar", "one", "gone"];
        assert_eq!(made(&font, &recipe, &all).0, [pair("A", "a.sc"), pair("De-cy", "de-cy.sc")]);
    }

    #[test]
    fn a_letter_that_is_there_already_stays_unless_one_asks() {
        let font = font(&[("one", Some('1')), ("two", Some('2')), ("one.sups", None)]);
        let mut recipe = Ready::SmallFigures.recipe(500.0);
        let Make::Small { sets, .. } = &mut recipe.make else { return };
        sets.truncate(1);
        assert_eq!(made(&font, &recipe, &["one", "two", "one.sups"]), (vec![pair("two", "two.sups")], 1));
        recipe.again = true;
        assert_eq!(made(&font, &recipe, &["one", "two"]), (vec![pair("one", "one.sups"), pair("two", "two.sups")], 0));
    }

    #[test]
    fn an_ending_is_a_name_or_nothing() {
        assert_eq!(ending_of(" sc "), Some(".sc".into()));
        assert_eq!(ending_of(".ss01"), Some(".ss01".into()));
        for bad in ["", ".", "..a", "a b", "é", "a.", "x".repeat(40).as_str()] {
            assert_eq!(ending_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_kept_change_comes_back_as_it_was_and_a_broken_one_is_put_right() {
        for ready in Ready::all() {
            let recipe = ready.recipe(500.0);
            let kept = serde_json::to_value(&recipe).unwrap();
            assert_eq!(serde_json::from_value::<Recipe>(kept).unwrap().sound(), recipe, "{ready:?}");
        }
        let odd = Recipe { make: Make::SmallCaps { ending: "a b".into(), height: Some(-4.0), symbols: true }, ..Recipe::default() };
        assert_eq!(odd.sound().make, Make::SmallCaps { ending: ".sc".into(), height: None, symbols: true });
    }
}
