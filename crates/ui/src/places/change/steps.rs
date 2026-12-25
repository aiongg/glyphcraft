//! The steps of a recipe: what each does, its numbers, and the commands it becomes.

use glyphcraft_model::attach::{is_brush_name, is_cap_name, is_segment_name};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_spacing::derives_metrics_with;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::BatchWords;
use super::plan::uses;
use super::skipped::{Why, without_paths};

/// Most steps in a row.
pub const MAX_STEPS: usize = 12;
/// The farthest a filter makes a stem thicker or thinner, in units.
const MOST_WEIGHT: f64 = 1000.0;
/// A stem change smaller than this is not made, in units.
const LEAST_WEIGHT: f64 = 0.5;

/// Most characters of a glyph name in a step.
const MAX_NAME: usize = 64;
/// What the name of a corner shape begins with.
const CORNER: &str = "_corner.";

/// What a glyph is as a part: one takes only the place of another of its sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Corner,
    Cap,
    Segment,
    Brush,
    Glyph,
}

impl Sort {
    pub fn of(name: &str) -> Sort {
        if is_corner_name(name) {
            Sort::Corner
        } else if is_cap_name(name) {
            Sort::Cap
        } else if is_segment_name(name) {
            Sort::Segment
        } else if is_brush_name(name) {
            Sort::Brush
        } else {
            Sort::Glyph
        }
    }
}

/// Whether `name` is the name of a corner shape: the prefix and at least one more character.
pub fn is_corner_name(name: &str) -> bool {
    name.len() > CORNER.len() && name.starts_with(CORNER)
}

/// Whether `name` is the name of a shape that hangs at the end of a stem.
pub fn is_shape(name: &str) -> bool {
    matches!(Sort::of(name), Sort::Corner | Sort::Cap)
}

/// Whether `name` can take the place of the part `from`.
pub fn replaces(name: &str, from: &str) -> bool {
    name != from && Sort::of(name) == Sort::of(from)
}

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Hangs a corner shape or a cap at the ends of stems.
    Shape,
    /// Gives letters an accent.
    Accent,
    /// Puts one part in the place of another.
    Replace,
    /// Begins drawings again from those of the other masters.
    Redraw,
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
    pub const ALL: [Kind; 18] = [
        Kind::Shape,
        Kind::Accent,
        Kind::Replace,
        Kind::Redraw,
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
    pub const USUAL: usize = 13;

    /// Its row in the menu, and its section in what the window keeps folded.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Shape => "batch.shape",
            Kind::Accent => "batch.accent",
            Kind::Replace => "batch.replace",
            Kind::Redraw => "batch.redraw",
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
            Kind::Shape => words.shape_step.as_str(),
            Kind::Accent => words.accent_step.as_str(),
            Kind::Replace => words.replace_step.as_str(),
            Kind::Redraw => words.redraw_step.as_str(),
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
        matches!(self, Kind::Extremes | Kind::Overlap | Kind::Redraw)
    }

    /// Whether it finds its glyphs itself, among those the recipe is for ([`super::plan`]).
    pub fn finds(self) -> bool {
        matches!(self, Kind::Shape | Kind::Accent | Kind::Replace)
    }

    /// Whether it works on every master, also when the recipe is for one.
    pub fn takes_every_master(self) -> bool {
        matches!(self, Kind::Accent | Kind::Replace)
    }

    /// Whether it works on one master at a time, so that "All masters" is no choice.
    pub fn takes_one_master(self) -> bool {
        self == Kind::Redraw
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
            Kind::Extremes | Kind::Overlap | Kind::Shape | Kind::Accent | Kind::Replace | Kind::Redraw => (0.0, 0.0),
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
            Kind::Shape | Kind::Accent | Kind::Replace | Kind::Redraw => None,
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

/// The height a shape hangs at, as `glyph.shapePlaces` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Height {
    #[default]
    Baseline,
    XHeight,
    CapHeight,
    Ascender,
    Descender,
}

/// The side of a stem a corner shape hangs on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
    #[default]
    Both,
}

fn is_usual<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// One step with its numbers. The names of glyphs and what goes with them are empty in a step that has no use for them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub kind: Kind,
    pub a: f64,
    #[serde(default)]
    pub b: f64,
    #[serde(default)]
    pub way: Way,
    /// The glyph that is given: the shape, the accent, or the new part.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part: String,
    /// The part that `part` takes the place of.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "is_usual")]
    pub height: Height,
    #[serde(default, skip_serializing_if = "is_usual")]
    pub side: Side,
    /// The glyph whose shape is the pattern: glyphs of its kind come first, and the shape is as large as in it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

impl Step {
    pub fn new(kind: Kind, a: f64) -> Step {
        Step {
            kind,
            a,
            b: kind.second().map_or(0.0, |(_, usual)| usual),
            way: kind.ways().first().copied().unwrap_or_default(),
            part: String::new(),
            from: String::new(),
            height: Height::default(),
            side: Side::default(),
            source: String::new(),
        }
    }

    /// The step a command hands in, for `font`: one that finds its glyphs, with glyphs the font has. It needs no number, and the
    /// new part of a [`Kind::Replace`] may still be open.
    pub fn handed(value: &Value, font: &Font) -> Result<Step, String> {
        let mut own = value.as_object().ok_or("`step` must be an object")?.clone();
        own.entry("a").or_insert_with(|| json!(0.0));
        let step = serde_json::from_value::<Step>(Value::Object(own)).map_err(|e| format!("`step` cannot be read: {e}"))?;
        // Before the names are cut to what a recipe may hold.
        if let Some(name) = [&step.part, &step.from].into_iter().find(|name| !name.is_empty() && font.glyph(name).is_none()) {
            return Err(format!("the font has no glyph `{}`", name.chars().take(64).collect::<String>()));
        }
        if step.kind == Kind::Redraw {
            return Ok(step.sound());
        }
        if !step.kind.finds() {
            return Err("`step` must be a step that adds a shape or an accent, replaces a part or redraws".into());
        }
        let step = step.sound();
        let there = |key: &str, name: &str| match name {
            "" => Err(format!("`step` needs the name of a glyph in `{key}`")),
            name if font.glyph(name).is_none() => Err(format!("the font has no glyph `{name}`")),
            _ => Ok(()),
        };
        if step.kind == Kind::Replace {
            there("from", &step.from)?;
            if step.part == step.from {
                return Err("`from` and `part` are the same glyph".into());
            }
        }
        if step.kind != Kind::Replace || !step.part.is_empty() {
            there("part", &step.part)?;
        }
        if step.misfit() {
            let Step { part, from, .. } = &step;
            return Err(match step.kind {
                Kind::Shape => format!("`{part}` is not a corner shape or a cap"),
                _ => format!("`{part}` cannot take the place of `{from}`"),
            });
        }
        Ok(step)
    }

    /// What its section and the undo step are called: a corner shape or a cap that is replaced is a shape.
    pub fn title<'w>(&self, words: &'w BatchWords) -> &'w str {
        let shape = self.kind == Kind::Replace && is_shape(&self.from);
        if shape { words.replace_shape_step.as_str() } else { self.kind.title(words) }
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
        let shape = self.kind == Kind::Shape;
        for (name, used) in [(&mut self.part, self.kind.finds()), (&mut self.from, self.kind == Kind::Replace), (&mut self.source, shape)] {
            // Cut short it could be the name of another glyph.
            if !used || name.chars().nth(MAX_NAME).is_some() {
                name.clear();
            }
        }
        if !shape {
            self.height = Height::default();
        }
        if !shape || is_cap_name(&self.part) {
            self.side = Side::default();
        }
        self
    }

    /// Whether it changes nothing.
    pub fn idle(&self) -> bool {
        match self.kind {
            Kind::Shape | Kind::Accent => self.part.is_empty(),
            Kind::Replace => self.from.is_empty() || self.part.is_empty() || self.from == self.part,
            Kind::Size | Kind::Width => self.a == 100.0,
            Kind::OneWidth | Kind::Extremes | Kind::Overlap | Kind::Hatch | Kind::Redraw => false,
            Kind::Sides | Kind::Move => self.a == 0.0 && self.b == 0.0,
            Kind::Thickness | Kind::Corners | Kind::Slant | Kind::Roughen | Kind::Outline | Kind::Extrude => self.a == 0.0,
        }
    }

    /// Whether its glyph is of a sort it cannot use: no shape to add, or nothing that can take the place of the other part.
    pub fn misfit(&self) -> bool {
        match self.kind {
            _ if self.part.is_empty() => false,
            Kind::Shape => !is_shape(&self.part),
            Kind::Replace => !self.from.is_empty() && !replaces(&self.part, &self.from),
            _ => false,
        }
    }

    /// The first glyph it names that `font` lacks.
    pub fn lacks(&self, font: &Font) -> Option<&str> {
        [&self.from, &self.part].into_iter().map(String::as_str).find(|name| !name.is_empty() && font.glyph(name).is_none())
    }

    /// What `glyph.shapePlaces` and `glyph.addShape` need of it beside the glyphs. `layer`: the one master that takes part.
    pub fn of_shape(&self, font: &Font, layer: Option<&str>) -> Map<String, Value> {
        let mut params = Map::new();
        let mut put = |key: &str, value: Value| params.insert(key.to_string(), value);
        put("shape", json!(self.part));
        put("height", json!(self.height));
        if !is_cap_name(&self.part) {
            put("side", json!(self.side));
        }
        // It only says more about the shape: without it the step goes on.
        if font.glyph(&self.source).is_some() {
            put("source", json!(self.source));
        }
        if let Some(layer) = layer {
            put("layer", json!(layer));
        }
        params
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

/// The command of a `step` that finds its glyphs, for `glyphs`; in those of `other` another shape gives way. `None` when it has
/// nothing to do in `font`: the commands refuse an empty list, and a part that no glyph uses.
pub fn giving(step: &Step, font: &Font, glyphs: &[&str], other: &[&str], layer: Option<&str>) -> Option<Command> {
    if step.idle() {
        return None;
    }
    let there = |fits: &dyn Fn(&glyphcraft_model::Glyph) -> bool| -> Vec<&str> {
        glyphs.iter().copied().filter(|name| font.glyph(name).is_some_and(|glyph| fits(glyph))).collect()
    };
    match step.kind {
        Kind::Shape => {
            let glyphs = there(&|_| true);
            let other: Vec<&&str> = other.iter().filter(|name| glyphs.contains(name)).collect();
            let mut params = step.of_shape(font, layer);
            if !other.is_empty() {
                params.insert("replace".into(), json!(other));
            }
            params.insert("glyphs".into(), json!(glyphs));
            (!glyphs.is_empty()).then(|| ("glyph.addShape", Value::Object(params)))
        }
        // The letters the font lacks are made.
        Kind::Accent => (!glyphs.is_empty()).then(|| ("glyph.addMark", json!({ "mark": step.part, "glyphs": glyphs }))),
        Kind::Replace => {
            let glyphs = there(&|glyph| uses(glyph, &step.from));
            let params = json!({ "from": step.from, "to": step.part, "glyphs": glyphs });
            (!glyphs.is_empty()).then_some(("component.replaceInGlyphs", params))
        }
        _ => None,
    }
}

/// The commands of `step` on `glyphs`; those of a step that finds its glyphs are made by [`giving`]. `stems` follows what they
/// do.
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
                let master = font.masters.iter().find(|m| m.id == *id);
                master.is_some_and(|m| font.first_stem(m, false).is_some() && font.first_stem(m, true).is_some())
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
        // Each glyph has commands of its own, made while the run goes (`super::run`).
        Kind::Shape | Kind::Accent | Kind::Replace | Kind::Redraw => {}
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

    /// A shape is added, and a part takes only the place of another one of its sort.
    #[test]
    fn a_glyph_of_another_sort_does_not_fit() {
        let (corner, other, cap) = ("_corner.foot", "_corner.slab", "_cap.flat");
        for (kind, from, part, fits) in [
            (Kind::Shape, "", corner, true),
            (Kind::Shape, "", cap, true),
            (Kind::Shape, "", "", true),
            (Kind::Shape, "", "acutecomb", false),
            (Kind::Shape, "", "_corner.", false),
            (Kind::Shape, "", "_segment.wave", false),
            (Kind::Replace, "o", "acutecomb", true),
            (Kind::Replace, corner, other, true),
            (Kind::Replace, corner, "", true),
            (Kind::Replace, "", corner, true),
            (Kind::Replace, corner, corner, false),
            (Kind::Replace, corner, cap, false),
            (Kind::Replace, "o", corner, false),
            (Kind::Replace, "_segment.wave", "_brush.wave", false),
            (Kind::Accent, "", "acutecomb", true),
        ] {
            let step = Step { from: from.into(), part: part.into(), ..Step::new(kind, 0.0) };
            assert_eq!(step.misfit(), !fits, "{kind:?} {from} {part}");
        }
    }

    #[test]
    fn numbers_from_outside_are_brought_into_range() {
        let odd = Step { a: f64::NAN, b: f64::INFINITY, way: Way::Units, ..Step::new(Kind::Size, 0.0) }.sound();
        assert_eq!((odd.a, odd.b, odd.way), (100.0, 0.0, Way::Keep));
        assert_eq!(Step::new(Kind::Size, 0.0).sound().a, 1.0);
        let acts = [Kind::OneWidth, Kind::Extremes, Kind::Overlap, Kind::Hatch, Kind::Redraw];
        for kind in Kind::ALL {
            let step = Step::neutral(kind, 500.0);
            assert_eq!(step.idle(), !acts.contains(&kind), "{kind:?}");
            assert_eq!((step.clone().sound(), Kind::of(kind.id())), (step, Some(kind)));
        }
    }
}
