//! The fractions the app writes are built from a numerator and a denominator of each figure, and the fraction slash. What
//! of these the font lacks, and the step that makes the small figures from the full ones.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::features::auto::FIGURES;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{FeaturesWords, fill};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// What the fractions lack. A glyph with nothing drawn in it is lacking too: in a fraction it is a gap. One drawn in
/// any layer counts as there: making it again would replace what is drawn in the other masters.
#[derive(Debug, PartialEq)]
pub struct Lack {
    /// The drawn figures without a numerator, and those without a denominator.
    numerators: Vec<&'static str>,
    denominators: Vec<&'static str>,
    slash: bool,
}

/// What the entry `key` lacks, when it is the fractions the app writes: code by hand may name its glyphs otherwise.
pub fn lack(font: &Font, key: &EntryKey) -> Option<Lack> {
    let written = || font.features.features.get(key.index).is_some_and(|entry| entry.name == key.name && entry.automatic);
    if key.kind != EntryKind::Feature || key.name != "frac" || !written() {
        return None;
    }
    let drawn = |name: &str| font.glyph(name).is_some_and(|glyph| glyph.layers.iter().any(|layer| !layer.shapes.is_empty()));
    let figures: Vec<&'static str> = FIGURES.into_iter().filter(|figure| drawn(figure)).collect();
    let without = |form: &str| -> Vec<&'static str> { figures.iter().copied().filter(|figure| !drawn(&format!("{figure}.{form}"))).collect() };
    let lack = Lack { numerators: without("numr"), denominators: without("dnom"), slash: !figures.is_empty() && !drawn("fraction") };
    (lack.slash || !lack.numerators.is_empty() || !lack.denominators.is_empty()).then_some(lack)
}

impl Lack {
    /// What is missing, a line for each kind.
    pub fn lines(&self, words: &FeaturesWords) -> Vec<String> {
        let digits = |figures: &[&str]| {
            let digit = |name: &&str| FIGURES.iter().position(|figure| figure == name).map(|i| i.to_string());
            figures.iter().filter_map(digit).collect::<Vec<_>>().join(" ")
        };
        let mut lines = Vec::new();
        for (figures, said) in [(&self.numerators, &words.no_numerators), (&self.denominators, &words.no_denominators)] {
            if !figures.is_empty() {
                lines.push(fill(said.as_str(), "figures", &digits(figures)));
            }
        }
        if self.slash {
            lines.push(words.no_fraction_slash.as_str().to_string());
        }
        lines
    }

    /// Makes the small figures that are lacking and writes the fractions `frac` again, in one step; `None` when only the
    /// slash is lacking, which nothing makes.
    pub fn make(&self, frac: &EntryKey) -> Option<CommandRef> {
        let step = |command: &str, params: Value| json!({ "command": command, "params": params });
        let mut steps: Vec<Value> = [(&self.numerators, "numr"), (&self.denominators, "dnom")]
            .into_iter()
            .filter(|(figures, _)| !figures.is_empty())
            .map(|(figures, form)| step("glyph.addSubSuperscripts", json!({ "glyphs": figures, "suffix": form, "feature": form })))
            .collect();
        if steps.is_empty() {
            return None;
        }
        steps.push(step("font.features.updateEntry", Value::Object(frac.params())));
        let label = FeaturesWords::english().make_small_figures;
        Some(CommandRef::with_params("command.batch", json!({ "label": label.as_str(), "steps": steps })))
    }
}
