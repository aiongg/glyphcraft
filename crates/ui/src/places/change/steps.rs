//! The steps of a recipe: what each does, its numbers, and the commands it becomes.

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_spacing::derives_metrics_with;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::BatchWords;
use super::skipped::{Why, without_paths};

/// Most steps in a row.
pub const MAX_STEPS: usize = 12;
/// The farthest a filter makes a stem thicker or thinner, in units.
const MOST_WEIGHT: f64 = 1000.0;
/// A stem change smaller than this is not made, in units.
const LEAST_WEIGHT: f64 = 0.5;

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Thickness,
    Width,
    Corners,
    Slant,
    Size,
    Sides,
    Extremes,
    Overlap,
    Roughen,
    OneWidth,
    Move,
    Outline,
    Hatch,
    Extrude,
}

impl Kind {
    /// All of them, in the order of the menu. The first ones are what one needs most.
    pub const ALL: [Kind; 14] = [
        Kind::Thickness,
        Kind::Width,
        Kind::Corners,
        Kind::Slant,
        Kind::Size,
        Kind::Sides,
        Kind::Extremes,
        Kind::Overlap,
        Kind::Roughen,
        Kind::OneWidth,
        Kind::Move,
        Kind::Outline,
        Kind::Hatch,
        Kind::Extrude,
    ];
    /// How many of [`Kind::ALL`] stand over the line in the menu.
    pub const USUAL: usize = 9;

    /// Its row in the menu, and its section in what the window keeps folded.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Thickness => "batch.weight",
            Kind::Width => "batch.width",
            Kind::Corners => "batch.corners",
            Kind::Slant => "batch.slant",
            Kind::Size => "batch.scale",
            Kind::Sides => "batch.spacing",
            Kind::Extremes => "batch.extremes",
            Kind::Overlap => "batch.overlap",
            Kind::Roughen => "batch.roughen",
            Kind::OneWidth => "batch.oneWidth",
            Kind::Move => "batch.move",
            Kind::Outline => "batch.offset",
            Kind::Hatch => "batch.hatch",
            Kind::Extrude => "batch.extrude",
        }
    }

    pub fn of(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.id() == id)
    }

    pub fn title(self, words: &BatchWords) -> &str {
        match self {
            Kind::Thickness => words.weight_step.as_str(),
            Kind::Width => words.width_step.as_str(),
            Kind::Corners => words.corners_step.as_str(),
            Kind::Slant => words.slant_step.as_str(),
            Kind::Size => words.scale_step.as_str(),
            Kind::Sides => words.spacing_step.as_str(),
            Kind::Extremes => words.extremes_step.as_str(),
            Kind::Overlap => words.overlap_step.as_str(),
            Kind::Roughen => words.roughen_step.as_str(),
            Kind::OneWidth => words.one_width_step.as_str(),
            Kind::Move => words.move_step.as_str(),
            Kind::Outline => words.offset_step.as_str(),
            Kind::Hatch => words.hatch_step.as_str(),
            Kind::Extrude => words.extrude_step.as_str(),
        }
    }

    /// Whether it has nothing to set.
    pub fn bare(self) -> bool {
        matches!(self, Kind::Extremes | Kind::Overlap)
    }

    /// How far its first number goes.
    fn range(self) -> (f64, f64) {
        match self {
            Kind::Size | Kind::Width => (1.0, 1000.0),
            Kind::Thickness => (-MOST_WEIGHT, MOST_WEIGHT),
            Kind::Slant => (-60.0, 60.0),
            Kind::OneWidth => (0.0, 65_535.0),
            Kind::Corners | Kind::Roughen | Kind::Extrude => (0.0, 10_000.0),
            Kind::Hatch => (1.0, 10_000.0),
            Kind::Sides | Kind::Move | Kind::Outline => (-10_000.0, 10_000.0),
            Kind::Extremes | Kind::Overlap => (0.0, 0.0),
        }
    }

    /// How far its second number goes, and what it is at first; `None` for a step with one number.
    fn second(self) -> Option<((f64, f64), f64)> {
        match self {
            Kind::Sides | Kind::Move => Some(((-10_000.0, 10_000.0), 0.0)),
            // The length of the pieces an outline is cut into.
            Kind::Roughen => Some(((1.0, 10_000.0), 50.0)),
            // Angles.
            Kind::Hatch => Some(((-360.0, 360.0), 45.0)),
            Kind::Extrude => Some(((-360.0, 360.0), -45.0)),
            _ => None,
        }
    }

    /// Where its slider goes from and to in a font with `em` units, and whether the same distance on it is the same factor.
    /// `None` for a step without a slider.
    pub fn track(self, way: Way, em: f64) -> Option<((f64, f64), bool)> {
        let units = |most: f64| (most * em / 1000.0).round();
        match self {
            Kind::Size | Kind::Width => Some(((25.0, 400.0), true)),
            Kind::Thickness if way == Way::Percent => Some(((-100.0, 100.0), false)),
            Kind::Thickness | Kind::Outline => Some(((-units(100.0), units(100.0)), false)),
            Kind::Slant => Some(((-45.0, 45.0), false)),
            Kind::Corners | Kind::Roughen => Some(((0.0, units(100.0)), false)),
            Kind::Extrude => Some(((0.0, units(200.0)), false)),
            Kind::Hatch => Some(((1.0, units(100.0).max(2.0)), false)),
            Kind::Sides | Kind::Extremes | Kind::Overlap | Kind::OneWidth | Kind::Move => None,
        }
    }

    /// The ways it can be done, the first one being the usual one.
    pub fn ways(self) -> &'static [Way] {
        match self {
            Kind::Size => &[Way::Keep, Way::Thinner, Way::Along],
            Kind::Width => &[Way::Keep, Way::Along],
            Kind::Thickness => &[Way::Units, Way::Percent],
            _ => &[],
        }
    }
}

/// How a step is done: what the stems do, or what its number counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    /// Stems stay as thick as they are.
    #[default]
    Keep,
    /// Half way between staying and going along.
    Thinner,
    /// Stems change as the letter does.
    Along,
    Units,
    /// Hundredths of the stem.
    Percent,
}

impl Way {
    pub fn title(self, words: &BatchWords) -> &str {
        match self {
            Way::Keep => words.stems_keep.as_str(),
            Way::Thinner => words.stems_thinner.as_str(),
            Way::Along => words.stems_along.as_str(),
            Way::Units => words.units.as_str(),
            Way::Percent => words.of_stem.as_str(),
        }
    }
}

/// One step with its numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub kind: Kind,
    pub a: f64,
    #[serde(default)]
    pub b: f64,
    #[serde(default)]
    pub way: Way,
}

impl Step {
    pub fn new(kind: Kind, a: f64) -> Step {
        Step { kind, a, b: kind.second().map_or(0.0, |(_, usual)| usual), way: kind.ways().first().copied().unwrap_or_default() }
    }

    /// The step as it is added: one that only has an amount changes nothing until it is given.
    pub fn neutral(kind: Kind, width: f64) -> Step {
        Step::new(
            kind,
            match kind {
                Kind::Size | Kind::Width => 100.0,
                Kind::OneWidth => width.round(),
                Kind::Hatch => 20.0,
                _ => 0.0,
            },
        )
    }

    /// The step with numbers and a way that fit its kind, whatever a file or a person gave.
    pub fn sound(mut self) -> Step {
        let fit = |v: f64, (low, high): (f64, f64), other: f64| if v.is_finite() { v.max(low).min(high) } else { other };
        self.a = fit(self.a, self.kind.range(), Step::neutral(self.kind, 0.0).a);
        self.b = self.kind.second().map_or(0.0, |(range, usual)| fit(self.b, range, usual));
        if !self.kind.ways().contains(&self.way) {
            self.way = self.kind.ways().first().copied().unwrap_or_default();
        }
        self
    }

    /// Whether it changes nothing.
    pub fn idle(&self) -> bool {
        match self.kind {
            Kind::Size | Kind::Width => self.a == 100.0,
            Kind::OneWidth | Kind::Extremes | Kind::Overlap | Kind::Hatch => false,
            Kind::Sides | Kind::Move => self.a == 0.0 && self.b == 0.0,
            Kind::Thickness | Kind::Corners | Kind::Slant | Kind::Roughen | Kind::Outline | Kind::Extrude => self.a == 0.0,
        }
    }

    /// Whether it works on outlines alone, so that a letter made of parts has to be drawn first.
    pub fn needs_outlines(&self) -> bool {
        let filter = matches!(self.kind, Kind::Thickness | Kind::Corners | Kind::Outline | Kind::Roughen | Kind::Hatch | Kind::Extrude);
        !self.idle() && (filter || self.keeps_stems())
    }

    fn keeps_stems(&self) -> bool {
        matches!(self.kind, Kind::Size | Kind::Width) && self.way != Way::Along
    }

    /// Whether it leaves widths that are not whole.
    pub fn scales_widths(&self) -> bool {
        !self.idle() && matches!(self.kind, Kind::Size | Kind::Width)
    }

    /// Why its commands leave `glyph`'s layer `layer`, or a part of what they do in it, without a word. `stem` is the thickness of the stems
    /// of its master.
    pub fn leaves(&self, font: &Font, data: Option<&GlyphData>, glyph: &Glyph, layer: &Layer, stem: Option<f64>) -> Option<Why> {
        if self.idle() {
            return None;
        }
        match (self.kind, self.way) {
            (Kind::Thickness, Way::Percent) if stem.is_none() => without_paths(layer).or(Some(Why::NoStem)),
            (Kind::Size, Way::Keep | Way::Thinner) if stem.is_none() && without_paths(layer).is_none() => Some(Why::NoStem),
            (Kind::OneWidth, _) if derives_metrics_with(font, data, glyph, layer) => Some(Why::Aligned),
            (kind, _) => {
                let outlines = matches!(
                    kind,
                    Kind::Thickness | Kind::Corners | Kind::Outline | Kind::Roughen | Kind::Hatch | Kind::Extrude | Kind::Extremes | Kind::Overlap
                );
                if outlines { without_paths(layer) } else { None }
            }
        }
    }
}

/// A command with its parameters.
pub type Command = (&'static str, Value);

/// The drawings a step works on, each with the thickness of its stems as the steps before it left them. `None` where no
/// letter has a stem.
pub type Stems = Vec<(String, Option<f64>)>;

/// The commands of `step` on `glyphs`. `stems` follows what they do.
pub fn commands(step: &Step, font: &Font, data: Option<&GlyphData>, glyphs: &[String], stems: &mut Stems) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::new();
    if step.idle() || glyphs.is_empty() {
        return out;
    }
    let layers: Vec<String> = stems.iter().map(|(id, _)| id.clone()).collect();
    let part = step.a / 100.0;
    // The advance scales with the outline in the form an export takes, and stays in the other one.
    let scaled = |x: f64, y: f64| -> Command {
        let string = format!("Transformations;ScaleX:{x};ScaleY:{y};Origin:4;");
        ("path.transformations", json!({ "glyphs": glyphs, "layers": layers, "string": string }))
    };
    let weight = |layer: &str, amount: f64| -> Option<Command> {
        let amount = amount.clamp(-MOST_WEIGHT, MOST_WEIGHT);
        (amount.is_finite() && amount.abs() >= LEAST_WEIGHT)
            .then(|| ("filter.changeWeight", json!({ "glyphs": glyphs, "layer": layer, "amount": (amount * 10.0).round() / 10.0 })))
    };
    match step.kind {
        Kind::Size => {
            for (layer, stem) in stems.iter_mut() {
                let Some(stem) = stem else { continue };
                let after = match step.way {
                    Way::Keep => *stem,
                    Way::Thinner => *stem * (1.0 + part) / 2.0,
                    _ => *stem * part,
                };
                // Before the scaling the heights of the drawing are the ones the filter knows.
                out.extend(weight(layer, after / part - *stem));
                *stem = after;
            }
            out.push(scaled(step.a, step.a));
        }
        Kind::Width if step.way == Way::Along => {
            for (_, stem) in stems.iter_mut() {
                *stem = stem.map(|s| s * part);
            }
            out.push(scaled(step.a, 100.0));
        }
        Kind::Width => {
            let scale = json!({ "scale": step.a });
            out.push(("filter.condenseExtend", json!({ "glyphs": glyphs, "layers": layers, "counters": scale, "sidebearings": scale })));
        }
        Kind::Thickness => {
            for (layer, stem) in stems.iter_mut() {
                let amount = match (step.way, *stem) {
                    (Way::Percent, Some(now)) => now * part,
                    (Way::Percent, None) => continue,
                    _ => step.a,
                };
                out.extend(weight(layer, amount));
                *stem = stem.map(|s| (s + amount).max(0.0));
            }
        }
        Kind::Slant => {
            // Round strokes keep their thickness where every drawing says how thick its stems are.
            let known = |id: &String| {
                font.masters.iter().find(|m| m.id == *id).is_some_and(|m| {
                    let any = |across| font.stem_widths(m, across).into_iter().any(|v| v.is_finite() && v > 0.0);
                    any(false) && any(true)
                })
            };
            let curves = layers.iter().all(known);
            out.push((
                "path.transformations",
                json!({ "glyphs": glyphs, "layers": layers, "slant": step.a, "cursivy": curves, "origin": "halfXHeight" }),
            ));
        }
        Kind::Sides => {
            for layer in &layers {
                for (id, amount) in [("spacing.increaseLeftSidebearing", step.a), ("spacing.increaseRightSidebearing", step.b)] {
                    if amount != 0.0 {
                        out.push((id, json!({ "glyphs": glyphs, "layer": layer, "amount": amount, "keepComposites": true })));
                    }
                }
            }
        }
        Kind::OneWidth => {
            for layer in &layers {
                // Automatic alignment gives a letter made of parts its width.
                let free = |name: &&String| {
                    let Some(glyph) = font.glyph(name) else { return false };
                    glyph.layer(layer).is_some_and(|l| !derives_metrics_with(font, data, glyph, l))
                };
                let own: Vec<&String> = glyphs.iter().filter(free).collect();
                if !own.is_empty() {
                    out.push(("spacing.setWidth", json!({ "glyphs": own, "layer": layer, "value": step.a })));
                }
            }
            out.push(("spacing.centerInWidth", json!({ "glyphs": glyphs, "layers": layers })));
        }
        Kind::Move => {
            out.push(("path.transformations", json!({ "glyphs": glyphs, "layers": layers, "translate": { "x": step.a, "y": step.b } })));
        }
        Kind::Corners => {
            out.push(("filter.roundCorners", json!({ "glyphs": glyphs, "layers": layers, "radius": step.a })));
        }
        Kind::Outline => {
            for (_, stem) in stems.iter_mut() {
                *stem = stem.map(|s| (s + 2.0 * step.a).max(0.0));
            }
            out.push(("filter.offsetCurve", json!({ "glyphs": glyphs, "layers": layers, "horizontal": step.a, "keepCompatible": true })));
        }
        Kind::Extremes => out.push(("path.addExtremes", json!({ "glyphs": glyphs, "layers": layers }))),
        Kind::Overlap => out.push(("path.removeOverlap", json!({ "glyphs": glyphs, "layers": layers }))),
        Kind::Roughen => out.push((
            "filter.roughen",
            json!({ "glyphs": glyphs, "layers": layers, "segmentLength": step.b, "horizontal": step.a, "vertical": step.a }),
        )),
        Kind::Hatch => {
            // The command's own shape: a line is a quarter as wide as the way to the next one.
            let line = (step.a / 4.0).max(1.0);
            out.push((
                "filter.hatchOutline",
                json!({ "glyphs": glyphs, "layers": layers, "stepWidth": step.a, "angle": step.b, "strokeWidth": line }),
            ));
        }
        Kind::Extrude => out.push(("filter.extrude", json!({ "glyphs": glyphs, "layers": layers, "offset": step.a, "angle": step.b }))),
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn amounts(step: &Step, stem: f64) -> (Vec<f64>, f64) {
        let mut stems = vec![("m".to_string(), Some(stem))];
        let made = commands(step, &Font::new("t"), None, &["n".to_string()], &mut stems);
        (made.iter().filter_map(|(_, p)| p["amount"].as_f64()).collect(), stems[0].1.unwrap())
    }

    #[test]
    fn stems_that_stay_are_thickened_before_the_letter_shrinks() {
        let step = |way| Step { way, ..Step::new(Kind::Size, 50.0) };
        // 80 + 80 at half the size is 80 again; half way between 40 and 80 is 60, which is 120 before.
        assert_eq!(amounts(&step(Way::Keep), 80.0), (vec![80.0], 80.0));
        assert_eq!(amounts(&step(Way::Thinner), 80.0), (vec![40.0], 60.0));
        assert_eq!(amounts(&step(Way::Along), 80.0), (vec![], 40.0));
        assert_eq!(amounts(&Step { way: Way::Percent, ..Step::new(Kind::Thickness, 10.0) }, 80.0), (vec![8.0], 88.0));
    }

    #[test]
    fn numbers_from_outside_are_brought_into_range() {
        let odd = Step { kind: Kind::Size, a: f64::NAN, b: f64::INFINITY, way: Way::Units }.sound();
        assert_eq!((odd.a, odd.b, odd.way), (100.0, 0.0, Way::Keep));
        assert_eq!(Step::new(Kind::Size, 0.0).sound().a, 1.0);
        let acts = [Kind::OneWidth, Kind::Extremes, Kind::Overlap, Kind::Hatch];
        for kind in Kind::ALL {
            let step = Step::neutral(kind, 500.0);
            assert_eq!(step.idle(), !acts.contains(&kind), "{kind:?}");
            assert_eq!((step.clone().sound(), Kind::of(kind.id())), (step, Some(kind)));
        }
    }
}
