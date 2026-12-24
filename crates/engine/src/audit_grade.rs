//! What a result of the checks means for the font files that are written: whether something in them is wrong, or the
//! drawing is only not as tidy as it could be. Whoever counts faults asks here, so that all count the same.

use glyphcraft_compile::var::stat::states_no_labels;
use glyphcraft_model::Font;
use serde_json::Value;

/// How many letters are drawn before their widths say that a font means to have equal ones. A new font gives every
/// letter the same width, and figures and small caps of a few letters often share one.
const WIDTHS_FROM: usize = 27;

/// How the files are written, as far as a grade depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Writing {
    /// The single styles are written with their overlaps.
    pub overlaps_stay: bool,
    /// The source is a designspace without labels, so `STAT` names none of the instances ([`states_no_labels`]).
    pub no_labels: bool,
}

impl Writing {
    pub fn of(font: &Font, overlaps_stay: bool) -> Writing {
        Writing { overlaps_stay, no_labels: states_no_labels(font) }
    }
}

/// What a result means for the files that are written, by the check that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditGrade {
    /// The files are right all the same: overlaps the export removes, points off the grid, near misses, hints, taste,
    /// and what may be wrong but only a look can tell, such as a start point that would match better elsewhere.
    Detail,
    /// Something in a file is wrong.
    Fault,
    /// Some file can't be written.
    Stop,
}

impl AuditGrade {
    /// The grade of a result of `check`, by its id with or without `check.` in front. A check that isn't named here
    /// makes a fault when its result is a failure (`failed`).
    pub fn of(check: &str, failed: bool, writing: Writing) -> AuditGrade {
        match check.strip_prefix("check.").unwrap_or(check) {
            "variations.pathCount" | "variations.nodeCount" | "variations.nodeTypeMismatch" | "variations.componentMismatch" => AuditGrade::Stop,
            // A path that runs the other way round; one that only begins elsewhere is no failure.
            "variations.wrongStartPoint" if failed => AuditGrade::Stop,
            "metrics.negativeAdvance" | "layout.undefinedGlyphInFeatures" | "sources.designspaceLoads" => AuditGrade::Stop,
            // A counter that fills in, and a part that draws nothing.
            "outlines.pathDirection" | "components.emptyBase" => AuditGrade::Fault,
            "outlines.overlap" | "outlines.duplicateContour" | "components.overlap" | "components.duplicate" => {
                if writing.overlaps_stay {
                    AuditGrade::Fault
                } else {
                    AuditGrade::Detail
                }
            }
            // The export takes these apart.
            "components.nested" | "components.transformed" => AuditGrade::Detail,
            // Thin strokes that may break up at small sizes on screens of long ago, in every font without instructions.
            "hinting.smartDropout" => AuditGrade::Detail,
            // The file says what its source states.
            "variations.statCoversInstances" if writing.no_labels => AuditGrade::Detail,
            _ if failed => AuditGrade::Fault,
            _ => AuditGrade::Detail,
        }
    }

    /// The grade of a result as `audit.run` gives it; `None` when its numbers, or that the font has only so many letters
    /// `drawn`, say that nothing is wrong: what an export works out by itself for a new font does no harm.
    pub fn of_result(result: &Value, drawn: usize, writing: Writing) -> Option<AuditGrade> {
        let text = |key: &str| result.get(key).and_then(Value::as_str).unwrap_or_default();
        let number = |key: &str| result.get("data")?.get(key)?.as_f64();
        let check = text("check");
        let harmless = match (check.strip_prefix("check.").unwrap_or(check), text("code")) {
            // The lines of a text are as far apart by both.
            ("metrics.hheaMatchesTypo", _) => number("apart") == Some(0.0),
            // Nothing is cut off, and the line keeps that room for the letters anyway.
            ("metrics.winAscentDescent", _) => {
                number("actual").zip(number("expected")).is_some_and(|(is, drawn)| is >= drawn) && number("actual") <= number("line")
            }
            ("metrics.monospaceFlags", "mono-bad-panose" | "mono-bad-is-fixed-pitch") => drawn < WIDTHS_FROM,
            _ => false,
        };
        (!harmless).then(|| AuditGrade::of(check, text("severity") == "fail", writing))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::plist::{self, Number};
    use glyphcraft_model::{Axis, AxisLabel, LocationLabel, Param, SourceFormat};
    use serde_json::json;

    use super::*;

    #[test]
    fn what_an_export_works_out_by_itself_is_a_fault_only_when_it_does_harm() {
        const FAULT: Option<AuditGrade> = Some(AuditGrade::Fault);
        let of = |check: &str, code: &str, data: serde_json::Value, drawn: usize| {
            let id = format!("check.{check}");
            assert!(glyphcraft_audit::CHECKS.iter().any(|c| c.id == id), "{id}");
            AuditGrade::of_result(&json!({"check": id, "code": code, "severity": "fail", "data": data}), drawn, Writing::default())
        };
        let (lines, win, widths) = ("metrics.hheaMatchesTypo", "metrics.winAscentDescent", "metrics.monospaceFlags");
        let cases = [
            // 1000 -200 0 and 800 -200 200.
            (lines, "ascender", json!({"actual": 1000.0, "expected": 800.0, "apart": 0.0}), 90, None),
            (lines, "line-gap", json!({"actual": 0.0, "expected": 200.0, "apart": 0.0}), 90, None),
            (lines, "ascender", json!({"actual": 1000.0, "expected": 800.0, "apart": 200.0}), 1, FAULT),
            (lines, "ascender", json!({"actual": 700.0, "expected": 800.0, "apart": -100.0}), 1, FAULT),
            (lines, "ascender", json!({"actual": 1000.0, "expected": 800.0}), 1, FAULT),
            // Only an o is drawn, then a y, then a letter below the line's room.
            (win, "descent", json!({"actual": 200.0, "expected": 12.0, "line": 200.0}), 1, None),
            (win, "descent", json!({"actual": 200.0, "expected": 0.0, "line": 200.0}), 90, None),
            (win, "descent", json!({"actual": 200.0, "expected": 260.0, "line": 200.0}), 1, FAULT),
            (win, "ascent", json!({"actual": 1000.0, "expected": 1100.0, "line": 1200.0}), 1, FAULT),
            (win, "ascent", json!({"actual": 3000.0, "expected": 700.0, "line": 1000.0}), 90, FAULT),
            (win, "descent", json!({"actual": 200.0, "expected": 12.0}), 1, FAULT),
            (widths, "mono-bad-panose", json!({}), 1, None),
            (widths, "mono-bad-is-fixed-pitch", json!({}), 26, None),
            (widths, "mono-bad-panose", json!({}), 27, FAULT),
            // Somebody set these.
            (widths, "bad-is-fixed-pitch", json!({}), 1, FAULT),
            (widths, "bad-panose", json!({}), 1, FAULT),
            ("hinting.smartDropout", "lacks-smart-dropout", json!({}), 90, Some(AuditGrade::Detail)),
            ("glyphset.whitespaceGlyphs", "missing-whitespace-glyph", json!({"codepoint": 160.0}), 1, FAULT),
        ];
        for (check, code, data, drawn, grade) in cases {
            assert_eq!(of(check, code, data.clone(), drawn), grade, "{check} {code} {data} with {drawn} letters");
        }
    }

    #[test]
    fn a_fault_is_what_makes_the_files_wrong() {
        const FAIL: bool = true;
        const WARN: bool = false;
        let of = |check: &str, failed| AuditGrade::of(check, failed, Writing::default());
        let details = ["outlines.overlap", "outlines.coincidentPoints", "outlines.nodesOffGrid", "anchors.missing", "variations.wrongStartPoint"];
        for check in details {
            assert_eq!(of(&format!("check.{check}"), WARN), AuditGrade::Detail, "{check}");
            // A name that is gone would fall to the last rule unseen.
            assert!(glyphcraft_audit::CHECKS.iter().any(|c| c.id == format!("check.{check}")), "{check}");
        }
        assert_eq!(of("check.components.transformed", FAIL), AuditGrade::Detail, "the export takes it apart");
        assert_eq!(of("check.outlines.pathDirection", WARN), AuditGrade::Fault);
        assert_eq!(of("check.outlines.openPath", FAIL), AuditGrade::Fault);
        assert_eq!(of("check.variations.nodeCount", FAIL), AuditGrade::Stop);
        assert_eq!(of("variations.nodeCount", FAIL), AuditGrade::Stop);
        assert_eq!(of("check.variations.wrongStartPoint", FAIL), AuditGrade::Stop, "it runs the other way round");
        assert_eq!((of("somebody.elses", FAIL), of("somebody.elses", WARN)), (AuditGrade::Fault, AuditGrade::Detail));
        let overlapping = Writing { overlaps_stay: true, ..Writing::default() };
        assert_eq!(AuditGrade::of("check.outlines.overlap", WARN, overlapping), AuditGrade::Fault, "a style written with its overlaps");
    }

    /// Our own export of a designspace without labels names no instance in `STAT`, as the designspace has it.
    #[test]
    fn styles_without_a_name_in_stat_are_a_detail_only_of_a_designspace_without_labels() {
        const CHECK: &str = "check.variations.statCoversInstances";
        assert!(glyphcraft_audit::CHECKS.iter().any(|c| c.id == CHECK));
        let axis = Axis { tag: "wght".into(), ..Axis::default() };
        let mut bare = Font::new("Slice");
        bare.source.format = SourceFormat::Designspace;
        bare.axes = Arc::new(vec![axis]);
        let change = |edit: fn(&mut Font)| {
            let mut font = bare.clone();
            edit(&mut font);
            font
        };
        let cases = [
            ("no labels", bare.clone(), AuditGrade::Detail),
            ("a label of an axis", change(|f| Arc::make_mut(&mut f.axes)[0].labels.push(AxisLabel::default())), AuditGrade::Fault),
            ("a label of a location", change(|f| Arc::make_mut(&mut f.info).location_labels.push(LocationLabel::default())), AuditGrade::Fault),
            (
                "no table",
                change(|f| Arc::make_mut(&mut f.info).params.0.push(Param::new("Export STAT Table", plist::Value::Number(Number::int(0))))),
                AuditGrade::Fault,
            ),
            ("a font of our own", change(|f| f.source.format = SourceFormat::Native), AuditGrade::Fault),
        ];
        for (name, font, grade) in cases {
            assert_eq!(AuditGrade::of(CHECK, true, Writing::of(&font, false)), grade, "{name}");
        }
    }
}
