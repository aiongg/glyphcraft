//! The steps of a change: what each does, its numbers, and the commands it becomes.

use glyphcraft_model::Font;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ChangeWords;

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
    Size,
    Width,
    Thickness,
    Slant,
    Sides,
    OneWidth,
    Move,
    Corners,
    Outline,
}

impl Kind {
    pub const ALL: [Kind; 9] =
        [Kind::Size, Kind::Width, Kind::Thickness, Kind::Slant, Kind::Sides, Kind::OneWidth, Kind::Move, Kind::Corners, Kind::Outline];

    pub fn title(self, words: &ChangeWords) -> &str {
        match self {
            Kind::Size => words.size_step.as_str(),
            Kind::Width => words.width_step.as_str(),
            Kind::Thickness => words.thickness_step.as_str(),
            Kind::Slant => words.slant_step.as_str(),
            Kind::Sides => words.sides_step.as_str(),
            Kind::OneWidth => words.one_width_step.as_str(),
            Kind::Move => words.move_step.as_str(),
            Kind::Corners => words.corners_step.as_str(),
            Kind::Outline => words.outline_step.as_str(),
        }
    }

    /// The names of its numbers. A step with one number has no second name.
    pub fn numbers(self, words: &ChangeWords) -> (&str, Option<&str>) {
        match self {
            Kind::Size | Kind::Width => (words.percent.as_str(), None),
            Kind::Thickness => (words.thicker.as_str(), None),
            Kind::Slant => (words.degrees.as_str(), None),
            Kind::Sides => (words.left.as_str(), Some(words.right.as_str())),
            Kind::OneWidth => (words.width.as_str(), None),
            Kind::Move => (words.across.as_str(), Some(words.up.as_str())),
            Kind::Corners => (words.radius.as_str(), None),
            Kind::Outline => (words.grow.as_str(), None),
        }
    }

    /// Whether it has a second number.
    fn has_second(self) -> bool {
        matches!(self, Kind::Sides | Kind::Move)
    }

    /// How far its numbers go.
    fn range(self) -> (f64, f64) {
        match self {
            Kind::Size | Kind::Width => (1.0, 1000.0),
            Kind::Thickness => (-MOST_WEIGHT, MOST_WEIGHT),
            Kind::Slant => (-60.0, 60.0),
            Kind::OneWidth => (0.0, 65_535.0),
            Kind::Corners => (0.0, 10_000.0),
            Kind::Sides | Kind::Move | Kind::Outline => (-10_000.0, 10_000.0),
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
    pub fn title(self, words: &ChangeWords) -> &str {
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
        Step { kind, a, b: 0.0, way: kind.ways().first().copied().unwrap_or_default() }
    }

    /// The step as it is added: it changes nothing until a number is given.
    pub fn neutral(kind: Kind, width: f64) -> Step {
        Step::new(
            kind,
            match kind {
                Kind::Size | Kind::Width => 100.0,
                Kind::OneWidth => width.round(),
                _ => 0.0,
            },
        )
    }

    /// The step with numbers and a way that fit its kind, whatever a file or a person gave.
    pub fn sound(mut self) -> Step {
        let (low, high) = self.kind.range();
        let fit = |v: f64, other: f64| if v.is_finite() { v.clamp(low, high) } else { other };
        self.a = fit(self.a, Step::neutral(self.kind, 0.0).a);
        self.b = if self.kind.has_second() { fit(self.b, 0.0) } else { 0.0 };
        if !self.kind.ways().contains(&self.way) {
            self.way = self.kind.ways().first().copied().unwrap_or_default();
        }
        self
    }

    /// Whether it changes nothing.
    pub fn idle(&self) -> bool {
        match self.kind {
            Kind::Size | Kind::Width => self.a == 100.0,
            Kind::OneWidth => false,
            _ => self.a == 0.0 && self.b == 0.0,
        }
    }

    /// Whether it works on outlines alone, so that a letter made of parts has to be drawn first.
    pub fn needs_outlines(&self) -> bool {
        !self.idle() && (matches!(self.kind, Kind::Thickness | Kind::Corners | Kind::Outline) || self.keeps_stems())
    }

    fn keeps_stems(&self) -> bool {
        matches!(self.kind, Kind::Size | Kind::Width) && self.way != Way::Along
    }

    /// Whether it leaves widths that are not whole.
    pub fn scales_widths(&self) -> bool {
        !self.idle() && matches!(self.kind, Kind::Size | Kind::Width)
    }
}

/// A command with its parameters.
pub type Command = (&'static str, Value);

/// The drawings a step works on, each with the thickness of its stems as the steps before it left them. `None` where no
/// letter has a stem.
pub type Stems = Vec<(String, Option<f64>)>;

/// The commands of `step` on `glyphs`. `stems` follows what they do.
pub fn commands(step: &Step, font: &Font, glyphs: &[String], stems: &mut Stems) -> Vec<Command> {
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
                    let layer = font.glyph(name).and_then(|g| g.layer(layer));
                    layer.is_some_and(|l| !glyphcraft_engine::components::align::is_aligned(font, l))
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
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn amounts(step: &Step, stem: f64) -> (Vec<f64>, f64) {
        let mut stems = vec![("m".to_string(), Some(stem))];
        let made = commands(step, &Font::new("t"), &["n".to_string()], &mut stems);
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
        for kind in Kind::ALL {
            assert_eq!(Step::neutral(kind, 500.0).idle(), kind != Kind::OneWidth, "{kind:?}");
        }
    }
}
