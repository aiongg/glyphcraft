//! What a result of the checks means for the font files that are written: whether something in them is wrong, or the
//! drawing is only not as tidy as it could be. Whoever counts faults asks here, so that all count the same.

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
    /// The grade of a result of `check`, by its id with or without `check.` in front. `overlaps_stay`: the single styles
    /// are written with their overlaps. A check that isn't named here makes a fault when its result is a failure
    /// (`failed`).
    pub fn of(check: &str, failed: bool, overlaps_stay: bool) -> AuditGrade {
        match check.strip_prefix("check.").unwrap_or(check) {
            "variations.pathCount" | "variations.nodeCount" | "variations.nodeTypeMismatch" | "variations.componentMismatch" => AuditGrade::Stop,
            "metrics.negativeAdvance" | "layout.undefinedGlyphInFeatures" | "sources.designspaceLoads" => AuditGrade::Stop,
            // A counter that fills in, and a part that draws nothing.
            "outlines.pathDirection" | "components.emptyBase" => AuditGrade::Fault,
            "outlines.overlap" | "outlines.duplicateContour" | "components.overlap" | "components.duplicate" => {
                if overlaps_stay {
                    AuditGrade::Fault
                } else {
                    AuditGrade::Detail
                }
            }
            // The export takes these apart.
            "components.nested" | "components.transformed" => AuditGrade::Detail,
            _ if failed => AuditGrade::Fault,
            _ => AuditGrade::Detail,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_is_what_makes_the_files_wrong() {
        const FAIL: bool = true;
        const WARN: bool = false;
        let of = |check: &str, failed| AuditGrade::of(check, failed, false);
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
        assert_eq!((of("somebody.elses", FAIL), of("somebody.elses", WARN)), (AuditGrade::Fault, AuditGrade::Detail));
        assert_eq!(AuditGrade::of("check.outlines.overlap", WARN, true), AuditGrade::Fault, "a style written with its overlaps");
    }
}
