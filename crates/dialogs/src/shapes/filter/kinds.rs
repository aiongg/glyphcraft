//! The filters of the menu, Trace and the commands of the menu Path that change whole letters: the fields each one has, and the engine command they make.

use std::collections::BTreeMap;

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::model::shown_metrics::italic_angle;
use glyphcraft_kit::{Value, json};
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::traced_numbers::{
    CORNERS as TRACED_CORNERS, LEVEL, Number, OFFSET as TRACED_OFFSET, SMALLEST_DOT, THRESHOLD, TOLERANCE, UPRIGHT as UPRIGHT_STEMS,
};
use serde_json::Map;

use super::weight;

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

/// The dial beside the field of an angle.
#[derive(Clone, Copy)]
pub enum Dial {
    /// The angle counts from the right, against the clock.
    Turn,
    /// It counts from upright, with the clock: a slant.
    Lean,
}

/// What a field holds, and its first value.
#[derive(Clone, Copy)]
pub enum What {
    Number {
        least: f64,
        most: f64,
        first: f64,
        unit: &'static str,
        /// A change, shown with its `+`.
        signed: bool,
        dial: Option<Dial>,
    },
    /// A number with a lock beside it: closed, it is the same as `over`, the field over it. The lock is kept under the key.
    Locked {
        least: f64,
        most: f64,
        lock: &'static str,
        over: &'static str,
        /// A change, shown with its `+`.
        signed: bool,
    },
    /// Two numbers in one row, the second under its own key. Each has its name for those who can't see it, its first value
    /// and a short word before it; `between` stands between them.
    Pair {
        least: f64,
        most: f64,
        second: &'static str,
        names: [&'static str; 2],
        first: [f64; 2],
        signs: [&'static str; 2],
        between: &'static str,
    },
    Check(bool),
    /// The engine's words, those that are shown and their pictures, or `""` for words; the first is chosen at first.
    Choice(&'static [(&'static str, &'static str, &'static str)]),
    /// Off and on, side by side: the words and their pictures.
    Switch(&'static [(&'static str, &'static str); 2]),
    /// The stem width that is rounded: that of the master, or one typed or measured here.
    Stem,
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub what: What,
    /// Whether it can be used with the values of the others.
    pub used: fn(Kind, &Values) -> bool,
    /// Whether its row is there with them.
    pub shown: fn(Kind, &Values) -> bool,
}

impl Field {
    /// The keys its values are kept under.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> {
        let second = match self.what {
            What::Pair { second, .. } => Some(second),
            _ => None,
        };
        std::iter::once(self.key).chain(second)
    }
}

/// The farthest a filter moves an edge, in units, and the longest shadow and largest radius it makes.
const FAR: f64 = 1_000.0;
/// The numbers of Change Weight: the thickness wanted of the thick and the thin strokes, or the units to add to them. The thin
/// ones follow the thick ones until they get their own.
pub const THICK: &str = "thick";
pub const THIN: &str = "thin";
pub const ADD_THICK: &str = "addThick";
pub const ADD_THIN: &str = "addThin";
/// The field of Change Weight that says what stays as wide as it was.
const KEEP: &str = "keep";
const LONG: f64 = 10_000.0;
/// The narrowest and widest a letter gets, in percent.
const NARROW: f64 = 1.0;
const WIDE: f64 = 1_000.0;
const UPRIGHT: f64 = 60.0;
const ROUND: f64 = 360.0;

const fn field(key: &'static str, label: &'static str, what: What) -> Field {
    Field { key, label, what, used: |_, _| true, shown: |_, _| true }
}

const fn number(key: &'static str, label: &'static str, range: (f64, f64), first: f64, unit: &'static str) -> Field {
    field(key, label, What::Number { least: range.0, most: range.1, first, unit, signed: false, dial: None })
}

const fn angle(key: &'static str, label: &'static str, range: (f64, f64), first: f64, dial: Dial) -> Field {
    field(key, label, What::Number { least: range.0, most: range.1, first, unit: "°", signed: false, dial: Some(dial) })
}

const fn check(key: &'static str, label: &'static str, first: bool) -> Field {
    field(key, label, What::Check(first))
}

const fn choice(key: &'static str, label: &'static str, words: &'static [(&'static str, &'static str, &'static str)]) -> Field {
    field(key, label, What::Choice(words))
}

const fn when(field: Field, used: fn(Kind, &Values) -> bool) -> Field {
    Field { used, ..field }
}

const fn only(field: Field, shown: fn(Kind, &Values) -> bool) -> Field {
    Field { shown, ..field }
}

fn stroke(kind: Kind, values: &Values) -> bool {
    kind.flag(values, "makeStroke")
}

const PERCENT: &str = "%";
const LOCK: &str = "lock";
/// *Keep compatible* of an offset, and that of a stroke, whose nodes come out better without it.
const IN_PLACE: &str = "keepCompatible";
const STROKE_ALIKE: &str = "keepStrokeCompatible";

/// The numbers have rows of their own (`weight.rs`); these say what is kept with the steps.
const WEIGHT: &[Field] = &[
    only(number(THICK, "Thick Strokes", (1.0, weight::MOST), 0.0, ""), |_, values| values.contains_key(THICK)),
    only(number(THIN, "Thin Strokes", (1.0, weight::MOST), 0.0, ""), |_, values| values.contains_key(THIN)),
    only(number(ADD_THICK, "Thick Strokes", (-weight::MOST, weight::MOST), 0.0, ""), |_, values| values.contains_key(ADD_THICK)),
    only(number(ADD_THIN, "Thin Strokes", (-weight::MOST, weight::MOST), 0.0, ""), |_, values| values.contains_key(ADD_THIN)),
    choice(KEEP, "Keep", &[("sidebearings", "Sides", ""), ("width", "Width", ""), ("counters", "Counters", "")]),
];
const STEMS: &[Field] = &[
    choice("direction", "Stems", &[("vertical", "Vertical", "stem-vertical"), ("horizontal", "Horizontal", "stem-horizontal")]),
    field(
        "from",
        "Range",
        What::Pair { least: 0.0, most: LONG, second: "to", names: ["From", "To"], first: [60.0, 100.0], signs: ["", ""], between: "–" },
    ),
    number("set", "Width", (0.0, LONG), 80.0, ""),
];
const CONDENSE: &[Field] =
    &[number("counters", "Counters", (NARROW, WIDE), 90.0, PERCENT), number("sidebearings", "Sidebearings", (NARROW, WIDE), 90.0, PERCENT)];
const SLANTER: &[Field] = &[angle("slant", "Angle", (-UPRIGHT, UPRIGHT), 10.0, Dial::Lean), check("cursivy", "Keep stems", true)];
const OFFSET: &[Field] = &[
    field("makeStroke", "Type", What::Switch(&[("Offset", ""), ("Stroke", "")])),
    number("horizontal", "Horizontal", (-LONG, LONG), 10.0, ""),
    field("vertical", "Vertical", What::Locked { least: -LONG, most: LONG, lock: LOCK, over: "horizontal", signed: false }),
    only(when(number("position", "Position", (0.0, 100.0), 50.0, PERCENT), |kind, values| !kind.flag(values, "autoStroke")), stroke),
    only(
        choice(
            "capStyle",
            "Ends",
            &[
                ("flat", "Flat", "cap-butt"),
                ("square", "Square", "cap-square"),
                ("round", "Round", "cap-round"),
                ("roundInset", "Round Inside", "cap-inset"),
                ("aligned", "Level and Upright", "cap-aligned"),
            ],
        ),
        stroke,
    ),
    only(check("autoStroke", "Keep height", false), stroke),
    only(check(IN_PLACE, "Keep compatible", true), |kind, values| !stroke(kind, values)),
    only(check(STROKE_ALIKE, "Keep compatible", false), stroke),
];
const CORNERS: &[Field] = &[
    number("radius", "Radius", (0.0, LONG), 20.0, ""),
    check("visualCorrections", "Visual corrections", false),
    check(COMPATIBLE, "Keep compatible", false),
];
const ROUNDED: &[Field] = &[field(STEM, "Stem", What::Stem)];
const SIMPLIFY: &[Field] = &[
    number("tolerance", "Tolerance", (0.1, 100.0), 1.0, ""),
    when(angle("cornerAngle", "Corners", (1.0, 60.0), 30.0, Dial::Turn), |kind, values| kind.flag(values, LINES)),
    check(LINES, "Lines to curves", false),
];
const EXTRUDE: &[Field] = &[
    number("offset", "Length", (0.0, LONG), 50.0, ""),
    angle("angle", "Angle", (-ROUND, ROUND), -45.0, Dial::Turn),
    field("dontSubtract", "Letter", What::Switch(&[("Cut Out", "shadow-cut"), ("Filled", "shadow-filled")])),
];
const HATCH: &[Field] = &[
    number("stepWidth", "Spacing", (1.0, LONG), 20.0, ""),
    when(number("strokeWidth", "Thickness", (1.0, LONG), 5.0, ""), |kind, values| !kind.flag(values, OPEN)),
    angle("angle", "Angle", (-ROUND, ROUND), 45.0, Dial::Turn),
    field(
        "originX",
        "Start",
        What::Pair { least: -LONG, most: LONG, second: "originY", names: ["Start X", "Start Y"], first: [0.0, 0.0], signs: ["X", "Y"], between: "" },
    ),
    check(OPEN, "Open lines", false),
];
const ROUGHEN: &[Field] = &[
    number("segmentLength", "Length", (1.0, LONG), 50.0, ""),
    number("horizontal", "Horizontal", (0.0, LONG), 10.0, ""),
    number("vertical", "Vertical", (0.0, LONG), 10.0, ""),
];
/// Trace Image has rows of its own (`trace.rs`); these say what is kept with the steps. What nobody typed is as in Trace Pages.
const TRACE: &[Field] = &[
    traced(&THRESHOLD, 50.0),
    traced(&SMALLEST_DOT, 3.0),
    traced(&TOLERANCE, 0.0),
    traced(&TRACED_CORNERS, 38.0),
    traced(&TRACED_OFFSET, 0.0),
    traced(&UPRIGHT_STEMS, 0.0),
    traced(&LEVEL, 0.0),
    choice(FROM, "From", &[("average", "Average", ""), (IMAGE, "This Image", "")]),
    choice(EXISTING, "Existing paths", &EXISTING_PATHS),
];
pub const FROM: &str = "from";
pub const IMAGE: &str = "image";
pub const EXISTING: &str = "existing";
pub const EXISTING_PATHS: [(&str, &str, &str); 3] = [("replace", "Replace", ""), ("add", "Add", ""), ("background", "Background", "")];
/// What of Trace Image is there again the next time; the other numbers belong to the letter.
pub const TRACE_KEPT: [&str; 3] = [THRESHOLD.key, SMALLEST_DOT.key, EXISTING];

const fn traced(own: &Number, first: f64) -> Field {
    number(own.key, own.label, (own.least, own.most), first, own.unit)
}

const OPEN: &str = "open";
/// The box of Simplify over the angle.
const LINES: &str = "lines";
/// The stem of Rounded Font. It belongs to the font and the master, so it isn't remembered for the next one.
pub const STEM: &str = "stem";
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
            Kind::RoundedFont => ROUNDED,
            Kind::TidyUp | Kind::RemoveOverlap | Kind::AddExtremes | Kind::AddInflections | Kind::CorrectDirection | Kind::RoundCoordinates => &[],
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
        values.get(key).and_then(Value::as_f64).unwrap_or_else(|| {
            let found = self.fields().iter().find(|field| field.keys().any(|one| one == key));
            match found.map(|field| field.what) {
                Some(What::Number { first, .. }) => first,
                Some(What::Locked { over, .. }) => self.number(values, over),
                Some(What::Pair { second, first: [one, other], .. }) => {
                    if key == second {
                        other
                    } else {
                        one
                    }
                }
                _ => 0.0,
            }
        })
    }

    /// The range of a number of a field as far as the other values and the master's stem of the field narrow it: a stroke has
    /// no width below 0, and stems stop thinning at about half their width.
    pub fn limits(self, key: &str, values: &Values, stem: Option<f64>, (least, most): (f64, f64)) -> (f64, f64) {
        match (self, key) {
            (Kind::OffsetCurve, "horizontal" | "vertical") if self.flag(values, "makeStroke") => (0.0, most),
            _ => (least, most),
        }
    }

    pub fn flag(self, values: &Values, key: &str) -> bool {
        values.get(key).and_then(Value::as_bool).unwrap_or_else(|| matches!(self.field(key).map(|field| field.what), Some(What::Check(true))))
    }

    /// The word chosen in a field with choices.
    pub fn word(self, values: &Values, key: &str) -> &'static str {
        let Some(What::Choice(words)) = self.field(key).map(|field| field.what) else { return "" };
        let chosen = values.get(key).and_then(Value::as_str);
        words.iter().find(|(word, ..)| Some(*word) == chosen).or(words.first()).map_or("", |(word, ..)| word)
    }

    fn field(self, key: &str) -> Option<&'static Field> {
        self.fields().iter().find(|field| field.key == key)
    }

    /// The verb on the button that keeps its change.
    pub fn verb(self) -> &'static str {
        match self {
            Kind::ChangeWeight | Kind::Condense => "Change",
            Kind::AdjustStems => "Adjust",
            Kind::Slanter => "Slant",
            Kind::OffsetCurve => "Offset",
            Kind::RoundCorners | Kind::RoundedFont | Kind::RoundCoordinates => "Round",
            Kind::Simplify => "Simplify",
            Kind::Extrude => "Extrude",
            Kind::Hatch => "Hatch",
            Kind::Roughen => "Roughen",
            Kind::Trace => "Trace",
            Kind::TidyUp => "Tidy Up",
            Kind::RemoveOverlap => "Remove",
            Kind::AddExtremes | Kind::AddInflections => "Add",
            Kind::CorrectDirection => "Correct",
        }
    }

    /// The number that tells a step from another one of its kind, for the list of steps.
    pub fn summary(self, values: &Values) -> String {
        if self == Kind::ChangeWeight {
            let number = |key| values.get(key).and_then(Value::as_f64);
            let added = number(ADD_THICK).map(|more| format!("{}{}", if more > 0.0 { "+" } else { "" }, trimmed(more, 2)));
            return number(THICK).map(|thick| trimmed(thick, 2)).or(added).unwrap_or_default();
        }
        let first = self.fields().iter().find_map(|field| match field.what {
            What::Number { unit, .. } => Some(format!("{}{unit}", trimmed(self.number(values, field.key), 2))),
            What::Stem => values.get(field.key).and_then(Value::as_f64).map(|stem| trimmed(stem, 2)),
            _ => None,
        });
        first.unwrap_or_default()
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
                let typed = [THICK, THIN, ADD_THICK, ADD_THIN].into_iter().filter_map(|key| Some((key.to_owned(), values.get(key)?.clone())));
                let typed: Map<String, Value> = typed.collect();
                // With nothing typed, nothing changes.
                let mut params = if typed.is_empty() { json!({"amount": 0}) } else { Value::Object(typed) };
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
                let stroked = |key| json!(self.number(values, key).max(self.limits(key, values, None, (-LONG, LONG)).0));
                let mut params = json!({
                    "horizontal": stroked("horizontal"), "vertical": stroked("vertical"), "makeStroke": stroke,
                    "keepCompatible": flag(if stroke { STROKE_ALIKE } else { IN_PLACE }),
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
            // Without a width the engine goes by the stems of each master.
            Kind::RoundedFont => ("filter.roundedFont", values.get(STEM).map_or_else(|| json!({}), |stem| json!({"stem": stem}))),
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
            Kind::Trace => {
                let mut params = json!({
                    "threshold": self.number(values, THRESHOLD.key) / 100.0, "speck": number(SMALLEST_DOT.key), "keptNumbers": true,
                    EXISTING: word(EXISTING),
                });
                if let Some(params) = params.as_object_mut() {
                    let typed = [TOLERANCE.key, TRACED_CORNERS.key, TRACED_OFFSET.key, UPRIGHT_STEMS.key, LEVEL.key, FROM];
                    params.extend(typed.into_iter().filter_map(|key| Some((key.to_owned(), values.get(key)?.clone()))));
                }
                ("glyph.autotraceImage", params)
            }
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
