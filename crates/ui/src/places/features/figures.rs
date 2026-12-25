//! The fractions the app writes are built from a numerator and a denominator of each figure, and the fraction slash. What
//! of these the font lacks, and the step that makes the small figures from the full ones.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::features::auto::FIGURES;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{FeaturesWords, fill};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// What the fractions lack. A glyph with nothing drawn in a master is lacking there too: in a fraction it is a gap.
#[derive(Debug, PartialEq)]
pub struct Lack {
    numerators: Vec<Gap>,
    denominators: Vec<Gap>,
    /// The locked glyphs among the lacking ones, which nothing is drawn into.
    locked: Vec<String>,
    slash: bool,
}

/// Figures whose small form is lacking in the same masters.
#[derive(Debug, PartialEq)]
struct Gap {
    figures: Vec<&'static str>,
    /// Those masters by id, and by name when they are not all of the font's.
    masters: Vec<String>,
    named: Vec<String>,
}

/// What the entry `key` lacks, when it is the fractions the app writes: code by hand may name its glyphs otherwise.
pub fn lack(font: &Font, key: &EntryKey) -> Option<Lack> {
    let written = || font.features.features.get(key.index).is_some_and(|entry| entry.name == key.name && entry.automatic);
    if key.kind != EntryKind::Feature || key.name != "frac" || !written() {
        return None;
    }
    let drawn = |name: &str, master: &str| font.glyph(name).and_then(|glyph| glyph.layer(master)).is_some_and(|layer| !layer.shapes.is_empty());
    let anywhere = |name: &str| font.masters.iter().any(|master| drawn(name, &master.id));
    let mut locked = Vec::new();
    let mut gaps_of = |form: &str| -> Vec<Gap> {
        let mut gaps: Vec<Gap> = Vec::new();
        for figure in FIGURES {
            let small = format!("{figure}.{form}");
            // A master that lacks the figure itself has nothing to make the small one from.
            let without: Vec<_> = font.masters.iter().filter(|m| drawn(figure, &m.id) && !drawn(&small, &m.id)).collect();
            if without.is_empty() {
                continue;
            }
            let masters: Vec<String> = without.iter().map(|m| m.id.clone()).collect();
            if let Some(gap) = gaps.iter_mut().find(|gap| gap.masters == masters) {
                gap.figures.push(figure);
            } else {
                let all = without.len() == font.masters.len();
                let named = if all { Vec::new() } else { without.iter().map(|m| m.name.clone()).collect() };
                gaps.push(Gap { figures: vec![figure], masters, named });
            }
            if font.glyph(&small).is_some_and(|glyph| glyph.info.locked) {
                locked.push(small);
            }
        }
        gaps
    };
    let (numerators, denominators) = (gaps_of("numr"), gaps_of("dnom"));
    let slash = FIGURES.iter().any(|figure| anywhere(figure)) && !anywhere("fraction");
    let lack = Lack { numerators, denominators, locked, slash };
    (lack.slash || !lack.numerators.is_empty() || !lack.denominators.is_empty()).then_some(lack)
}

impl Lack {
    /// What is missing, a line for each kind and set of masters, then what is locked.
    pub fn lines(&self, words: &FeaturesWords) -> Vec<String> {
        let digits = |figures: &[&str]| {
            let digit = |name: &&str| FIGURES.iter().position(|figure| figure == name).map(|i| i.to_string());
            figures.iter().filter_map(digit).collect::<Vec<_>>().join(" ")
        };
        let mut lines = Vec::new();
        for (gaps, said) in [(&self.numerators, &words.no_numerators), (&self.denominators, &words.no_denominators)] {
            for gap in gaps {
                let line = fill(said.as_str(), "figures", &digits(&gap.figures));
                lines.push(if gap.named.is_empty() {
                    line
                } else {
                    fill(&fill(words.in_masters.as_str(), "line", &line), "masters", &gap.named.join(", "))
                });
            }
        }
        if self.slash {
            lines.push(words.no_fraction_slash.as_str().to_string());
        }
        if !self.locked.is_empty() {
            lines.push(fill(words.locked_small_figures.as_str(), "glyphs", &self.locked.join(", ")));
        }
        lines
    }

    /// Makes the small figures that are lacking, in the masters that lack them, and writes the fractions `frac` again, in
    /// one step; `None` when nothing can be made: only the slash is lacking, or locked glyphs.
    pub fn make(&self, frac: &EntryKey) -> Option<CommandRef> {
        let step = |command: &str, params: Value| json!({ "command": command, "params": params });
        let mut steps = Vec::new();
        for (gaps, form) in [(&self.numerators, "numr"), (&self.denominators, "dnom")] {
            for gap in gaps {
                let open = |figure: &&str| !self.locked.contains(&format!("{figure}.{form}"));
                let figures: Vec<&str> = gap.figures.iter().copied().filter(open).collect();
                if figures.is_empty() {
                    continue;
                }
                let mut params = json!({ "glyphs": figures, "suffix": form, "feature": form });
                // Only those masters: making a glyph again in the others would replace what is drawn there.
                if !gap.named.is_empty()
                    && let Some(map) = params.as_object_mut()
                {
                    map.insert("masters".into(), json!(gap.masters));
                }
                steps.push(step("glyph.addSubSuperscripts", params));
            }
        }
        if steps.is_empty() {
            return None;
        }
        steps.push(step("font.features.updateEntry", Value::Object(frac.params())));
        let label = FeaturesWords::english().make_small_figures;
        Some(CommandRef::with_params("command.batch", json!({ "label": label.as_str(), "steps": steps })))
    }
}
