//! What a recipe is made of: what it makes and its steps, the glyphs that come of it, and its file.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{Category, GlyphData};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::skipped::{Skipped, Why};
use super::steps::{Kind, MAX_STEPS, Step};

/// Most characters of a name ending.
const MAX_ENDING: usize = 32;
/// Most endings one change makes.
const MAX_SMALL: usize = 8;
/// What the file of a recipe has beside the recipe: the version of its form.
const FILE_KEY: &str = "glyphcraftRecipe";
const FILE_VERSION: u64 = 1;
/// The largest file that is read as a recipe, in bytes.
pub const MAX_FILE: usize = 1024 * 1024;

/// One set of small figures: its name ending, its feature, and how far it is raised, in thousandths of the em.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Small {
    pub ending: String,
    pub feature: String,
    /// `None`: the command's own default for the feature, which for numerators follows the figures.
    pub up: Option<f64>,
    pub on: bool,
}

/// The sets of small figures that are made: an ending is one set's, the first of its sets that is on.
pub fn turned_on(sets: &[Small]) -> impl Iterator<Item = &Small> {
    let mut taken = HashSet::new();
    sets.iter().filter(move |set| set.on && taken.insert(set.ending.as_str()))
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

impl Make {
    /// Copies as they are first offered.
    pub fn copies() -> Make {
        Make::New { ending: ".alt".into() }
    }

    pub fn small_caps() -> Make {
        Make::SmallCaps { ending: ".sc".into(), height: None, symbols: false }
    }

    pub fn scripts() -> Make {
        let set = |feature: &str, up: Option<f64>, on: bool| Small { ending: format!(".{feature}"), feature: feature.into(), up, on };
        let sets = vec![set("sups", Some(350.0), true), set("subs", Some(-150.0), true), set("numr", None, false), set("dnom", Some(0.0), false)];
        Make::Small { size: 60.0, stems: 75.0, sets }
    }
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
        self.one_weight &= !self.takes_every_master();
        if self.keeps_glyphs() {
            self.make = Make::Same;
        }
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
                    set.up = set.up.map(|up| fit(up, -2000.0, 2000.0, 0.0));
                }
            }
        }
        self
    }

    /// Whether it makes letters rather than changing the ones there are.
    pub fn makes_new(&self) -> bool {
        self.make != Make::Same
    }

    /// Whether a step works on every master whatever is chosen, so that there is no choice of masters.
    pub fn takes_every_master(&self) -> bool {
        self.steps.iter().any(|step| step.kind.takes_every_master())
    }

    /// Whether a step works on one master only, so that all of them are no choice.
    pub fn takes_one_master(&self) -> bool {
        self.steps.iter().any(|step| step.kind.takes_one_master())
    }

    /// Whether one master changes and not all of them: as chosen, and always with a step that works on one.
    pub fn for_one_master(&self) -> bool {
        (self.one_weight || self.takes_one_master()) && !self.takes_every_master()
    }

    /// Whether a step gives glyphs their first sidebearings.
    pub fn spaces(&self) -> bool {
        self.steps.iter().any(|step| step.kind == Kind::Space)
    }

    /// Whether a step makes copies impossible: an accent makes the letters themselves.
    pub fn keeps_glyphs(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.kind, Kind::Accent | Kind::Redraw))
    }

    /// Whether its glyphs are those its steps find among the ones it is for. Copies are made first, and every one gets every
    /// step.
    pub fn finds(&self) -> bool {
        !self.makes_new() && self.steps.iter().any(|step| step.kind.finds())
    }

    /// Whether running it would change nothing.
    pub fn idle(&self) -> bool {
        self.make == Make::Same && self.steps.iter().all(Step::idle)
    }

    /// Whether a step names a glyph it cannot use: then nothing is done.
    pub fn misfit(&self) -> bool {
        self.steps.iter().any(Step::misfit)
    }

    /// The recipe as its file has it.
    pub fn written(&self) -> String {
        format!("{:#}\n", json!({ FILE_KEY: FILE_VERSION, "recipe": self }))
    }

    /// The recipe in the bytes of a file. `None` for a file that is something else, and for one with steps this version does
    /// not know.
    pub fn read(bytes: &[u8]) -> Option<Recipe> {
        let mut file: Value = serde_json::from_slice(bytes).ok()?;
        file.get(FILE_KEY)?.as_u64().filter(|version| *version <= FILE_VERSION)?;
        serde_json::from_value::<Recipe>(file.get_mut("recipe")?.take()).ok().map(Recipe::sound)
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
    /// The letters nothing comes of. One that is there already or locked goes by the new name.
    pub skipped: Vec<Skipped>,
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
    let mut made: HashMap<Arc<str>, Arc<str>> = HashMap::new();
    let mut told: HashSet<(Arc<str>, Why)> = HashSet::new();
    let mut skip = |out: &mut Pairs, name: &Arc<str>, why: Why| {
        if told.insert((Arc::clone(name), why.clone())) {
            out.skipped.push(Skipped::new(name, why));
        }
    };
    let mut add = |out: &mut Pairs, from: &Arc<str>, to: String, redraw: bool| -> Option<(Arc<str>, Why)> {
        let to: Arc<str> = to.into();
        if let Some(first) = made.get(&to) {
            // The capital and its small letter ask for the same one; two capitals cannot both have it.
            return (first != from).then(|| (Arc::clone(from), Why::Existing));
        }
        made.insert(Arc::clone(&to), Arc::clone(from));
        match font.glyph(&to) {
            Some(g) if *to == **from || redraw => {
                if g.info.locked {
                    return Some((to, Why::Locked));
                }
            }
            Some(_) => return Some((to, Why::Existing)),
            None => {}
        }
        out.list.push(Pair { from: Arc::clone(from), to });
        None
    };
    let mut there: Vec<&Arc<str>> = Vec::with_capacity(names.len());
    for name in names {
        if font.glyph(name).is_some() {
            there.push(name);
        } else {
            skip(&mut out, name, Why::Missing);
        }
    }
    match &recipe.make {
        Make::Same => {
            for name in there {
                if let Some((name, why)) = add(&mut out, name, name.to_string(), false) {
                    skip(&mut out, &name, why);
                }
            }
        }
        Make::New { ending } => {
            for name in there {
                let left = if name.ends_with(ending.as_str()) {
                    Some((Arc::clone(name), Why::Suffix))
                } else {
                    add(&mut out, name, format!("{name}{ending}"), false)
                };
                if let Some((name, why)) = left {
                    skip(&mut out, &name, why);
                }
            }
        }
        Make::Small { sets, .. } => {
            for set in turned_on(sets) {
                for name in there.iter().copied() {
                    let left = if name.ends_with(set.ending.as_str()) {
                        Some((Arc::clone(name), Why::Suffix))
                    } else {
                        add(&mut out, name, format!("{name}{}", set.ending), recipe.again)
                    };
                    if let Some((name, why)) = left {
                        skip(&mut out, &name, why);
                    }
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
            // The glyph a small capital is made from, and what it is called.
            let made_of = |name: &Arc<str>| -> Result<(Arc<str>, String), Why> {
                let code = font.glyph(name).and_then(|g| g.unicodes.first().copied()).ok_or(Why::NoCapital)?;
                if let Some((upper, lower)) = char::from_u32(code).and_then(cased) {
                    let upper = codes.get(&u32::from(upper)).ok_or(Why::NoCapital)?;
                    let lower = match (codes.get(&u32::from(lower)), data) {
                        (Some(name), _) => (*name).to_string(),
                        (None, Some(data)) => data.nice_name(u32::from(lower)),
                        (None, None) => return Err(Why::NotMade),
                    };
                    return Ok((Arc::from(*upper), format!("{lower}{ending}")));
                }
                let sign = |d: &GlyphData| {
                    matches!(d.general_category(code).glyph_category().0, Category::Number | Category::Punctuation | Category::Symbol)
                };
                if *symbols && data.is_some_and(sign) { Ok((Arc::clone(name), format!("{name}{ending}"))) } else { Err(Why::NoCapital) }
            };
            for name in there {
                let left = match made_of(name) {
                    Ok((from, to)) => add(&mut out, &from, to, recipe.again),
                    Err(why) => Some((Arc::clone(name), why)),
                };
                if let Some((name, why)) = left {
                    skip(&mut out, &name, why);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::{Font, Glyph};

    use super::super::steps::{Height, Side, Way};
    use super::*;

    #[test]
    fn an_ending_is_made_by_one_set() {
        let set = |feature: &str, on| Small { ending: ".sups".into(), feature: feature.into(), up: None, on };
        let sets = [set("sups", false), set("subs", true), set("numr", true)];
        assert_eq!(turned_on(&sets).map(|set| set.feature.as_str()).collect::<Vec<_>>(), ["subs"]);
    }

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

    /// The pairs that are made, and the glyphs left out with the reason of each.
    type Made = (Vec<(String, String)>, Vec<(String, Why)>);

    fn made(font: &Font, recipe: &Recipe, names: &[&str]) -> Made {
        let names: Vec<Arc<str>> = names.iter().map(|n| Arc::from(*n)).collect();
        let out = pairs(font, None, recipe, &names);
        (
            out.list.iter().map(|p| (p.from.to_string(), p.to.to_string())).collect(),
            out.skipped.iter().map(|left| (left.glyph.to_string(), left.why[0].0.clone())).collect(),
        )
    }

    fn pair(from: &str, to: &str) -> (String, String) {
        (from.into(), to.into())
    }

    /// Any script with capitals gives small capitals, a script without them none.
    #[test]
    fn a_capital_and_its_small_letter_make_one_small_capital() {
        let font = font(&[("A", Some('A')), ("a", Some('a')), ("De-cy", Some('Д')), ("de-cy", Some('д')), ("beh-ar", Some('ب')), ("one", Some('1'))]);
        let recipe = Recipe { make: Make::small_caps(), ..Recipe::default() };
        let all = ["A", "a", "de-cy", "beh-ar", "one", "gone"];
        let left: Vec<(String, Why)> =
            ["gone", "beh-ar", "one"].map(String::from).into_iter().zip([Why::Missing, Why::NoCapital, Why::NoCapital]).collect();
        assert_eq!(made(&font, &recipe, &all), (vec![pair("A", "a.sc"), pair("De-cy", "de-cy.sc")], left));
    }

    #[test]
    fn a_letter_that_is_there_already_is_told_unless_one_asks_for_it_again() {
        let font = font(&[("one", Some('1')), ("two", Some('2')), ("one.sups", None)]);
        let mut recipe = Recipe { make: Make::scripts(), ..Recipe::default() };
        let Make::Small { sets, .. } = &mut recipe.make else { return };
        sets.truncate(1);
        let left = vec![("one.sups".to_string(), Why::Existing), ("one.sups".to_string(), Why::Suffix)];
        assert_eq!(made(&font, &recipe, &["one", "two", "one.sups"]), (vec![pair("two", "two.sups")], left));
        recipe.again = true;
        assert_eq!(made(&font, &recipe, &["one", "two"]), (vec![pair("one", "one.sups"), pair("two", "two.sups")], Vec::<(String, Why)>::new()));
    }

    #[test]
    fn an_ending_is_a_name_or_nothing() {
        assert_eq!(ending_of(" sc "), Some(".sc".into()));
        assert_eq!(ending_of(".ss01"), Some(".ss01".into()));
        for bad in ["", ".", "..a", "a b", "é", "a.", "x".repeat(40).as_str()] {
            assert_eq!(ending_of(bad), None, "{bad}");
        }
    }

    /// The steps that find their glyphs come back too, with every master and without copies where they need that; the file of a
    /// recipe without them has none of their keys.
    #[test]
    fn a_step_that_finds_its_glyphs_comes_back_from_its_file() {
        let shape =
            Step { part: "_corner.foot".into(), height: Height::XHeight, side: Side::Left, source: "n".into(), ..Step::new(Kind::Shape, 0.0) };
        let accent = Step { part: "acutecomb".into(), ..Step::new(Kind::Accent, 0.0) };
        let replace = Step { from: "acutecomb".into(), part: "acutecomb.001".into(), ..Step::new(Kind::Replace, 0.0) };
        let back = |recipe: &Recipe| Recipe::read(recipe.written().as_bytes()).unwrap();
        let of = |steps: &[&Step]| Recipe { make: Make::copies(), steps: steps.iter().copied().cloned().collect(), one_weight: true, again: false };

        assert_eq!(back(&of(&[&shape])), of(&[&shape]));
        assert_eq!(back(&of(&[&shape, &replace])), Recipe { one_weight: false, ..of(&[&shape, &replace]) });
        let space = Step { b: 7.0, way: Way::Tight, like: vec!["h".into()], white: Some(40.0), ..Step::new(Kind::Space, 12.0) };
        assert_eq!(back(&of(&[&space])), of(&[&space]));
        assert_eq!(back(&of(&[&accent])), Recipe { one_weight: false, make: Make::Same, ..of(&[&accent]) });

        let plain = of(&[&Step::new(Kind::Slant, 7.0)]);
        assert_eq!(serde_json::to_value(&plain).unwrap()["steps"][0], json!({"kind": "slant", "a": 7.0, "b": 0.0, "way": "keep"}));
        let odd = Step { part: "a".repeat(65), from: "b".into(), side: Side::Left, ..Step::new(Kind::Accent, 0.0) }.sound();
        assert_eq!(odd, Step::new(Kind::Accent, 0.0), "no other glyph is meant by a name that is too long");
    }

    #[test]
    fn a_recipe_comes_back_from_its_file_and_other_files_are_none() {
        let steps: Vec<Step> = Kind::ALL
            .iter()
            .filter(|kind| !kind.finds() && !kind.takes_one_master())
            .map(|kind| Step::new(*kind, 7.0).sound())
            .take(MAX_STEPS)
            .collect();
        for make in [Make::Same, Make::copies(), Make::small_caps(), Make::scripts()] {
            let recipe = Recipe { make, steps: steps.clone(), one_weight: true, again: true };
            assert_eq!(Recipe::read(recipe.written().as_bytes()), Some(recipe));
        }
        // A redraw makes no copies, and is for one master without that being kept.
        let redraw = Recipe { steps: vec![Step::new(Kind::Redraw, 0.0)], ..Recipe::default() }.sound();
        assert!(redraw.for_one_master() && !redraw.one_weight);
        assert_eq!(Recipe::read(redraw.written().as_bytes()), Some(redraw));
        let unknown = r#"{"glyphcraftRecipe": 1, "recipe": {"steps": [{"kind": "melt", "a": 1}]}}"#;
        for other in ["", "[]", "{}", r#"{"steps": []}"#, r#"{"glyphcraftRecipe": 9, "recipe": {}}"#, unknown] {
            assert_eq!(Recipe::read(other.as_bytes()), None, "{other}");
        }
        let odd = Recipe { make: Make::SmallCaps { ending: "a b".into(), height: Some(-4.0), symbols: true }, ..Recipe::default() };
        assert_eq!(odd.sound().make, Make::SmallCaps { ending: ".sc".into(), height: None, symbols: true });
    }
}
