//! The filters of the menu, Trace and the commands of the menu Path that change whole letters: the fields each one has, and the engine command they make.

use std::collections::BTreeMap;

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::model::shown_metrics::italic_angle;
use glyphcraft_kit::{Value, json};
use glyphcraft_widgets::finder::Choice;
use serde_json::Map;

/// What was typed into the fields of a filter, by their keys. A field that isn't here has its first value.
pub type Values = BTreeMap<&'static str, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    ChangeWeight,
    AdjustStems,
    Condense,
    Slanter,
    OffsetCurve,
    RoundCorners,
    RoundedFont,
    Simplify,
    Extrude,
    Hatch,
    Roughen,
    Trace,
    TidyUp,
    RemoveOverlap,
    AddExtremes,
    AddInflections,
    CorrectDirection,
    RoundCoordinates,
}

/// What a field holds, and its first value.
#[derive(Clone, Copy)]
pub enum What {
    Number {
        least: f64,
        most: f64,
        first: f64,
        unit: &'static str,
    },
    /// A number with a lock beside it: closed, it is the same as the field over it. The lock is kept under the key.
    Locked {
        least: f64,
        most: f64,
        lock: &'static str,
    },
    Check(bool),
    /// The engine's words and those that are shown; the first is chosen at first.
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub what: What,
    /// Whether it can be used with the values of the others.
    pub used: fn(Kind, &Values) -> bool,
}

/// The farthest a filter moves an edge, in units, and the longest shadow and largest radius it makes.
const FAR: f64 = 1_000.0;
/// The field of Change Weight that says what stays as wide as it was.
const KEEP: &str = "keep";
const LONG: f64 = 10_000.0;
/// The narrowest and widest a letter gets, in percent.
const NARROW: f64 = 1.0;
const WIDE: f64 = 1_000.0;
const UPRIGHT: f64 = 60.0;
const ROUND: f64 = 360.0;

const fn number(key: &'static str, label: &'static str, range: (f64, f64), first: f64, unit: &'static str) -> Field {
    Field { key, label, what: What::Number { least: range.0, most: range.1, first, unit }, used: |_, _| true }
}

const fn check(key: &'static str, label: &'static str, first: bool) -> Field {
    Field { key, label, what: What::Check(first), used: |_, _| true }
}

const fn choice(key: &'static str, label: &'static str, words: &'static [(&'static str, &'static str)]) -> Field {
    Field { key, label, what: What::Choice(words), used: |_, _| true }
}

const fn when(field: Field, used: fn(Kind, &Values) -> bool) -> Field {
    Field { used, ..field }
}

const DEGREES: &str = "°";
const PERCENT: &str = "%";
const LOCK: &str = "lock";

const WEIGHT: &[Field] = &[
    number("amount", "Stems Grow By", (-FAR, FAR), 10.0, ""),
    choice(KEEP, "Keep", &[("sidebearings", "Sidebearings"), ("width", "Width"), ("counters", "Counters")]),
];
const STEMS: &[Field] = &[
    choice("direction", "Stems", &[("vertical", "Vertical"), ("horizontal", "Horizontal")]),
    number("from", "From", (0.0, LONG), 60.0, ""),
    number("to", "To", (0.0, LONG), 100.0, ""),
    number("set", "New Width", (0.0, LONG), 80.0, ""),
];
const CONDENSE: &[Field] =
    &[number("counters", "Counters", (NARROW, WIDE), 90.0, PERCENT), number("sidebearings", "Sidebearings", (NARROW, WIDE), 90.0, PERCENT)];
const SLANTER: &[Field] = &[number("slant", "Angle", (-UPRIGHT, UPRIGHT), 10.0, DEGREES), check("cursivy", "Correct Curves and Stems", true)];
const OFFSET: &[Field] = &[
    number("horizontal", "Horizontal", (-LONG, LONG), 10.0, ""),
    Field { key: "vertical", label: "Vertical", what: What::Locked { least: -LONG, most: LONG, lock: LOCK }, used: |_, _| true },
    check("makeStroke", "Make Stroke", false),
    when(number("position", "Position", (0.0, 100.0), 50.0, PERCENT), |kind, values| {
        kind.flag(values, "makeStroke") && !kind.flag(values, "autoStroke")
    }),
    when(check("autoStroke", "Auto Stroke", false), |kind, values| kind.flag(values, "makeStroke")),
    when(
        choice(
            "capStyle",
            "Ends",
            &[("flat", "Flat"), ("square", "Square"), ("round", "Round"), ("roundInset", "Round Inside"), ("aligned", "Level and Upright")],
        ),
        |kind, values| kind.flag(values, "makeStroke"),
    ),
    check("keepCompatible", "Keep Compatible", false),
];
const CORNERS: &[Field] = &[
    number("radius", "Radius", (0.0, LONG), 20.0, ""),
    check("visualCorrections", "Visual Corrections", false),
    check(COMPATIBLE, "Compatible Outlines", false),
];
const SIMPLIFY: &[Field] = &[
    number("tolerance", "How Close", (0.1, 100.0), 1.0, ""),
    check(LINES, "Short Lines to Curves", false),
    when(number("cornerAngle", "Corner Angle", (1.0, 60.0), 30.0, DEGREES), |kind, values| kind.flag(values, LINES)),
];
const EXTRUDE: &[Field] = &[
    number("offset", "Length", (0.0, LONG), 50.0, ""),
    number("angle", "Angle", (-ROUND, ROUND), -45.0, DEGREES),
    check("dontSubtract", "Don’t Subtract", false),
];
const HATCH: &[Field] = &[
    number("stepWidth", "Spacing", (1.0, LONG), 20.0, ""),
    number("angle", "Angle", (-ROUND, ROUND), 45.0, DEGREES),
    when(number("strokeWidth", "Thickness", (1.0, LONG), 5.0, ""), |kind, values| !kind.flag(values, OPEN)),
    number("originX", "Starting Point X", (-LONG, LONG), 0.0, ""),
    number("originY", "Starting Point Y", (-LONG, LONG), 0.0, ""),
    check(OPEN, "Open Lines", false),
];
const ROUGHEN: &[Field] = &[
    number("segmentLength", "Length of Pieces", (1.0, LONG), 50.0, ""),
    number("horizontal", "Sideways", (0.0, LONG), 10.0, ""),
    number("vertical", "Up and Down", (0.0, LONG), 10.0, ""),
];
const TRACE: &[Field] = &[
    number("threshold", "Ink Is Darker Than", (1.0, 99.0), 50.0, PERCENT),
    number("speck", "Smallest Speck", (0.0, 1_000_000.0), 3.0, " pixels"),
    number("closeness", "How Close", (0.0, 100.0), 75.0, PERCENT),
];
const OPEN: &str = "open";
/// The box of Simplify over the angle.
const LINES: &str = "lines";
/// The check box of Round Corners that keeps the masters alike. It follows the font each time the window opens.
pub const COMPATIBLE: &str = "compatible";

impl Kind {
    pub const ALL: [Kind; 18] = [
        Kind::ChangeWeight,
        Kind::AdjustStems,
        Kind::Condense,
        Kind::Slanter,
        Kind::OffsetCurve,
        Kind::RoundCorners,
        Kind::RoundedFont,
        Kind::Simplify,
        Kind::Extrude,
        Kind::Hatch,
        Kind::Roughen,
        Kind::Trace,
        Kind::TidyUp,
        Kind::RemoveOverlap,
        Kind::AddExtremes,
        Kind::AddInflections,
        Kind::CorrectDirection,
        Kind::RoundCoordinates,
    ];

    /// The row that opens the window for it, and its name. Commands of the menu Path are only added as steps.
    fn row(self) -> (&'static str, &'static str) {
        match self {
            Kind::ChangeWeight => ("filter.change-weight", "Change Weight"),
            Kind::AdjustStems => ("filter.adjust-stems", "Adjust Stems"),
            Kind::Condense => ("filter.condense-extend", "Condense / Extend"),
            Kind::Slanter => ("filter.slanter", "Slanter"),
            Kind::OffsetCurve => ("filter.offset-curve", "Offset Curve"),
            Kind::RoundCorners => ("filter.round-corners", "Round Corners"),
            Kind::RoundedFont => ("filter.rounded-font", "Rounded Font"),
            Kind::Simplify => ("filter.simplify", "Simplify"),
            Kind::Extrude => ("filter.extrude", "Extrude"),
            Kind::Hatch => ("filter.hatch", "Hatch"),
            Kind::Roughen => ("filter.roughen", "Roughen"),
            Kind::Trace => ("filter.trace", "Trace Image"),
            Kind::TidyUp => ("path.tidy-up", "Tidy Up Paths"),
            Kind::RemoveOverlap => ("path.remove-overlap", "Remove Overlap"),
            Kind::AddExtremes => ("path.add-extremes", "Add Extremes"),
            Kind::AddInflections => ("path.add-inflections", "Add Inflections"),
            Kind::CorrectDirection => ("path.correct-direction", "Correct Path Direction"),
            Kind::RoundCoordinates => ("path.round-coordinates", "Round Coordinates"),
        }
    }

    pub fn of_row(row: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.row().0 == row)
    }

    pub fn name(self) -> &'static str {
        self.row().1
    }

    /// What it is called in the settings.
    pub fn id(self) -> &'static str {
        self.row().0
    }

    pub fn of_id(id: &str) -> Option<Kind> {
        Kind::of_row(id)
    }

    fn what(self) -> &'static str {
        match self {
            Kind::ChangeWeight => "Makes all stems thicker or thinner by the same amount.",
            Kind::AdjustStems => "Gives all stems between two widths a new width.",
            Kind::Condense => "Makes letters narrower or wider: the insides and the sidebearings.",
            Kind::Slanter => "Slants letters and corrects their curves and stems.",
            Kind::OffsetCurve => "Moves the outline outwards or inwards, or makes a stroke of it.",
            Kind::RoundCorners => "Makes corners round.",
            Kind::RoundedFont => "Makes the ends of all stems round. It goes by the stem widths of the master.",
            Kind::Simplify => "Draws the same outline with fewer nodes.",
            Kind::Extrude => "Adds a shadow in one direction.",
            Kind::Hatch => "Fills letters with parallel lines.",
            Kind::Roughen => "Makes the outline rough.",
            Kind::Trace => "Turns the picture behind a letter into an outline. The picture stays.",
            Kind::TidyUp => "Takes away nodes and handles the outline doesn’t need.",
            Kind::RemoveOverlap => "Makes one outline of paths that overlap.",
            Kind::AddExtremes => "Adds a node at the highest, lowest, leftmost and rightmost place of each curve.",
            Kind::AddInflections => "Adds a node where a curve bends the other way.",
            Kind::CorrectDirection => "Outer paths go counter-clockwise, inner ones clockwise.",
            Kind::RoundCoordinates => "Moves all nodes and handles to the grid.",
        }
    }

    /// What it does, for a step without fields.
    pub fn instead_of_fields(self) -> Option<&'static str> {
        self.fields().is_empty().then(|| self.what())
    }

    /// Its line in the search for another step.
    pub fn choice(self) -> Choice {
        let also = if self.id().starts_with("path.") { "path" } else { "filter" };
        Choice { key: self.id().to_owned(), name: self.name().to_owned(), also: also.to_owned(), what: self.what().to_owned() }
    }

    /// Whether the engine can run it while it exports.
    pub fn at_export(self) -> bool {
        !matches!(self, Kind::Trace | Kind::TidyUp | Kind::AddInflections | Kind::CorrectDirection | Kind::RoundCoordinates)
    }

    pub fn fields(self) -> &'static [Field] {
        match self {
            Kind::ChangeWeight => WEIGHT,
            Kind::AdjustStems => STEMS,
            Kind::Condense => CONDENSE,
            Kind::Slanter => SLANTER,
            Kind::OffsetCurve => OFFSET,
            Kind::RoundCorners => CORNERS,
            Kind::RoundedFont
            | Kind::TidyUp
            | Kind::RemoveOverlap
            | Kind::AddExtremes
            | Kind::AddInflections
            | Kind::CorrectDirection
            | Kind::RoundCoordinates => &[],
            Kind::Simplify => SIMPLIFY,
            Kind::Extrude => EXTRUDE,
            Kind::Hatch => HATCH,
            Kind::Roughen => ROUGHEN,
            Kind::Trace => TRACE,
        }
    }

    /// Values that come from the font and the master: the angle of an italic, the stem to change, whether there are masters to match.
    pub fn from_master(self, font: &Font, master: &str) -> Values {
        let mut values = Values::new();
        let Ok(master) = font.master(master) else { return values };
        match self {
            Kind::RoundCorners => {
                values.insert(COMPATIBLE, json!(font.masters.len() > 1));
            }
            Kind::Slanter => {
                if let Some(angle) = italic_angle(font, master, None).filter(|angle| *angle != 0.0) {
                    values.insert("slant", json!(angle));
                }
            }
            Kind::AdjustStems => {
                if let Some(stem) = font.first_stem(master, false) {
                    values.extend([("from", json!((stem - 10.0).max(0.0))), ("to", json!(stem + 10.0)), ("set", json!(stem))]);
                }
            }
            _ => {}
        }
        values
    }

    pub fn number(self, values: &Values, key: &str) -> f64 {
        values.get(key).and_then(Value::as_f64).unwrap_or_else(|| match self.field(key).map(|field| field.what) {
            Some(What::Number { first, .. }) => first,
            Some(What::Locked { .. }) => self.fields().first().map_or(0.0, |over| self.number(values, over.key)),
            _ => 0.0,
        })
    }

    pub fn flag(self, values: &Values, key: &str) -> bool {
        values.get(key).and_then(Value::as_bool).unwrap_or_else(|| matches!(self.field(key).map(|field| field.what), Some(What::Check(true))))
    }

    /// The word chosen in a field with choices.
    pub fn word(self, values: &Values, key: &str) -> &'static str {
        let Some(What::Choice(words)) = self.field(key).map(|field| field.what) else { return "" };
        let chosen = values.get(key).and_then(Value::as_str);
        words.iter().find(|(word, _)| Some(*word) == chosen).or(words.first()).map_or("", |(word, _)| word)
    }

    fn field(self, key: &str) -> Option<&'static Field> {
        self.fields().iter().find(|field| field.key == key)
    }

    /// What it takes of the selection in the open letter.
    pub fn takes(self) -> Takes {
        match self {
            Kind::RoundCorners => Takes::Nodes,
            Kind::OffsetCurve | Kind::Simplify | Kind::RemoveOverlap | Kind::AddExtremes | Kind::AddInflections | Kind::TidyUp => Takes::Paths,
            _ => Takes::Whole,
        }
    }

    /// The engine command and its parameters, without those that say where it runs.
    pub fn command(self, values: &Values) -> (&'static str, Map<String, Value>) {
        let number = |key| json!(self.number(values, key));
        let flag = |key| json!(self.flag(values, key));
        let word = |key| json!(self.word(values, key));
        let (command, params) = match self {
            Kind::ChangeWeight => {
                let mut params = json!({"amount": number("amount")});
                // Without a choice the engine keeps the sidebearings, and in Chinese, Japanese and Korean letters the width.
                if let (Some(kept), Some(params)) = (values.get(KEEP), params.as_object_mut()) {
                    params.insert(KEEP.to_owned(), kept.clone());
                }
                ("filter.changeWeight", params)
            }
            Kind::AdjustStems => {
                let (from, to) = (self.number(values, "from"), self.number(values, "to"));
                let rule = json!([{"from": from.min(to), "to": from.max(to), "set": number("set")}]);
                let direction = self.word(values, "direction");
                return ("filter.adjustStems", Map::from_iter([(direction.to_owned(), rule)]));
            }
            Kind::Condense => {
                ("filter.condenseExtend", json!({"counters": {"scale": number("counters")}, "sidebearings": {"scale": number("sidebearings")}}))
            }
            Kind::Slanter => ("path.transformations", json!({"slant": number("slant"), "cursivy": flag("cursivy"), "origin": "halfXHeight"})),
            Kind::OffsetCurve => {
                let stroke = self.flag(values, "makeStroke");
                let mut params = json!({
                    "horizontal": number("horizontal"), "vertical": number("vertical"), "makeStroke": stroke,
                    "keepCompatible": flag("keepCompatible"),
                });
                if let Some(params) = params.as_object_mut().filter(|_| stroke) {
                    params.insert("autoStroke".to_owned(), flag("autoStroke"));
                    params.insert("position".to_owned(), number("position"));
                    params.insert("capStyle".to_owned(), word("capStyle"));
                }
                ("filter.offsetCurve", params)
            }
            Kind::RoundCorners => (
                "filter.roundCorners",
                json!({"radius": number("radius"), "visualCorrections": flag("visualCorrections"), "compatible": flag(COMPATIBLE)}),
            ),
            Kind::RoundedFont => ("filter.roundedFont", json!({})),
            Kind::Simplify => {
                let mut params = json!({"tolerance": number("tolerance")});
                // Without an angle the engine leaves every straight piece as it is.
                if let Some(params) = params.as_object_mut().filter(|_| self.flag(values, LINES)) {
                    params.insert("cornerAngle".to_owned(), number("cornerAngle"));
                }
                ("path.simplify", params)
            }
            Kind::Extrude => ("filter.extrude", json!({"offset": number("offset"), "angle": number("angle"), "dontSubtract": flag("dontSubtract")})),
            Kind::Hatch => (
                "filter.hatchOutline",
                json!({
                    "stepWidth": number("stepWidth"), "angle": number("angle"), "strokeWidth": number("strokeWidth"),
                    "originX": number("originX"), "originY": number("originY"), "offsetPath": !self.flag(values, OPEN),
                }),
            ),
            Kind::Roughen => (
                "filter.roughen",
                json!({"segmentLength": number("segmentLength"), "horizontal": number("horizontal"), "vertical": number("vertical")}),
            ),
            Kind::Trace => (
                "glyph.autotraceImage",
                json!({
                    "threshold": self.number(values, "threshold") / 100.0, "smoothness": 1.0 - self.number(values, "closeness") / 100.0,
                    "speck": number("speck"),
                }),
            ),
            Kind::TidyUp => ("path.tidyUpPaths", json!({})),
            Kind::RemoveOverlap => ("path.removeOverlap", json!({})),
            Kind::AddExtremes => ("path.addExtremes", json!({})),
            Kind::AddInflections => ("path.addInflections", json!({})),
            Kind::CorrectDirection => ("path.correctPathDirection", json!({})),
            Kind::RoundCoordinates => ("path.roundCoordinates", json!({})),
        };
        let Value::Object(params) = params else { return (command, Map::new()) };
        (command, params)
    }
}

/// What of the open letter a filter can be limited to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// It always changes the whole letter.
    Whole,
    /// The selected nodes.
    Nodes,
    /// The paths with something selected.
    Paths,
}
