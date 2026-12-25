//! What the faults are called that a person meets most, in few words. The engine's labels name the others.

use std::collections::BTreeSet;

use super::blending;
use super::found::Kind;

craft::ui::words! {
    /// The words of the common faults.
    pub struct PlainWords {
        direction: "glyphcraftFaults.direction" = "Wrong path direction";
        open: "glyphcraftFaults.open" = "Open paths";
        open_between: "glyphcraftFaults.openBetween" = "Masters don’t match: open paths";
        broken: "glyphcraftFaults.broken" = "Broken paths";
        overlap: "glyphcraftFaults.overlap" = "Overlapping paths";
        far: "glyphcraftFaults.far" = "Nodes too far out";
        count: "glyphcraftFaults.count" = "Unusual number of paths";
        spaces: "glyphcraftFaults.spaces" = "Missing space";
        no_break: "glyphcraftFaults.noBreak" = "Missing no-break space";
        no_spaces: "glyphcraftFaults.noSpaces" = "Missing space and no-break space";
        space_widths: "glyphcraftFaults.spaceWidths" = "Different space widths";
        space_ink: "glyphcraftFaults.spaceInk" = "Drawing in a space";
        notdef: "glyphcraftFaults.notdef" = "Missing .notdef";
        lines: "glyphcraftFaults.lines" = "Different line spacing on Mac and Windows";
        cut: "glyphcraftFaults.cut" = "Wrong heights for Windows";
        slant: "glyphcraftFaults.slant" = "Wrong italic angle";
        fixed: "glyphcraftFaults.fixed" = "Monospaced, but not marked";
        thin: "glyphcraftFaults.thin" = "Thin strokes on old Windows";
        below_zero: "glyphcraftFaults.belowZero" = "Negative width";
        no_width: "glyphcraftFaults.noWidth" = "Width 0 in a master";
        licenses: "glyphcraftFaults.licenses" = "Different embedding permissions";
        shapes_differ: "glyphcraftFaults.shapesDiffer" = "Masters don’t match: paths";
        points_differ: "glyphcraftFaults.pointsDiffer" = "Masters don’t match: nodes";
        kinds_differ: "glyphcraftFaults.kindsDiffer" = "Masters don’t match: node types";
        order_differs: "glyphcraftFaults.orderDiffers" = "Masters don’t match: order";
        way_differs: "glyphcraftFaults.wayDiffers" = "Masters don’t match: direction";
        start_differs: "glyphcraftFaults.startDiffers" = "Masters don’t match: start node";
        parts_differ: "glyphcraftFaults.partsDiffer" = "Masters don’t match: components";
        no_part: "glyphcraftFaults.noPart" = "Missing components";
        empty_part: "glyphcraftFaults.emptyPart" = "Empty components";
        circle: "glyphcraftFaults.circle" = "Circular components";
        marks_twice: "glyphcraftFaults.marksTwice" = "Duplicate anchors";
        kern_missing: "glyphcraftFaults.kernMissing" = "Kerning of missing glyphs";
        kern_groups: "glyphcraftFaults.kernGroups" = "Glyphs in two kerning groups";
        code: "glyphcraftFaults.code" = "Missing glyphs in features";
        unattached: "glyphcraftFaults.unattached" = "Not in the features";
        off_grid: "glyphcraftFaults.offGrid" = "Nodes off the grid";
        near_heights: "glyphcraftFaults.nearHeights" = "Nodes near height lines";
        near_zones: "glyphcraftFaults.nearZones" = "Nodes near zones";
        zones: "glyphcraftFaults.zones" = "Overlapping zones";
        twice: "glyphcraftFaults.twice" = "Duplicate nodes";
        starts: "glyphcraftFaults.starts" = "Different start nodes";
        unicode: "glyphcraftFaults.unicode" = "Unicode and name differ";
    }
}

impl PlainWords {
    /// What the faults of `kind` are called; `None` where the engine's label has to do.
    pub fn of(&self, kind: &Kind) -> Option<&str> {
        self.named(&kind.check, &kind.characters)
    }

    /// What the faults that `check` finds are called. `characters`: those the font lacks.
    pub fn named(&self, check: &str, characters: &BTreeSet<u32>) -> Option<&str> {
        let lacks = |code: u32| characters.contains(&code);
        let name = match check.strip_prefix("check.").unwrap_or(check) {
            "glyphset.whitespaceGlyphs" if lacks(0xA0) && lacks(0x20) => &self.no_spaces,
            "glyphset.whitespaceGlyphs" if lacks(0xA0) => &self.no_break,
            "glyphset.whitespaceGlyphs" => &self.spaces,
            "outlines.pathDirection" => &self.direction,
            "outlines.openPath" => &self.open,
            "variations.openPathInMaster" => &self.open_between,
            "outlines.invalidSegmentStructure" => &self.broken,
            "outlines.overlap" => &self.overlap,
            "outlines.coordinatesOutOfRange" => &self.far,
            "outlines.contourCount" => &self.count,
            "metrics.whitespaceWidths" => &self.space_widths,
            "glyphset.whitespaceInk" => &self.space_ink,
            "glyphset.notdef" => &self.notdef,
            "metrics.hheaMatchesTypo" => &self.lines,
            "metrics.winAscentDescent" => &self.cut,
            "metrics.italicAngle" => &self.slant,
            "metrics.monospaceFlags" => &self.fixed,
            "hinting.smartDropout" => &self.thin,
            "metrics.negativeAdvance" => &self.below_zero,
            "metrics.zeroAdvance" => &self.no_width,
            "family.embeddingPermissions" => &self.licenses,
            "variations.pathCount" => &self.shapes_differ,
            "variations.nodeCount" => &self.points_differ,
            "variations.nodeTypeMismatch" => &self.kinds_differ,
            blending::ORDER => &self.order_differs,
            blending::DIRECTION => &self.way_differs,
            blending::START => &self.start_differs,
            "variations.componentMismatch" => &self.parts_differ,
            "components.orphaned" => &self.no_part,
            "components.emptyBase" => &self.empty_part,
            "components.circular" => &self.circle,
            "anchors.duplicateName" => &self.marks_twice,
            "kerning.missingGlyphReference" => &self.kern_missing,
            "kerning.glyphInSeveralGroups" => &self.kern_groups,
            "layout.undefinedGlyphInFeatures" => &self.code,
            "places.notInFeatures" => &self.unattached,
            "outlines.nodesOffGrid" => &self.off_grid,
            "outlines.alignmentMiss" => &self.near_heights,
            "outlines.nearAlignmentZone" => &self.near_zones,
            "hinting.zonesOverlapInSource" => &self.zones,
            "outlines.coincidentPoints" => &self.twice,
            "variations.wrongStartPoint" => &self.starts,
            "glyphset.nameCodepointMismatch" => &self.unicode,
            _ => return None,
        };
        Some(name.as_str())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::{HashMap, HashSet};

    use craft::ui::runtime::env::WordSet as _;
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use super::super::found::{Check, Writing, kinds};
    use super::*;

    /// Two rows with one name would tell nobody which is which.
    #[test]
    fn no_two_checks_have_the_same_name() {
        let listed = Session::with_document().execute("audit.list", &json!({})).unwrap();
        let text = |check: &Value, key: &str| check[key].as_str().unwrap().to_string();
        let all = listed["checks"].as_array().unwrap();
        let checks: HashMap<String, Check> =
            all.iter().map(|c| (text(c, "id"), Check { label: text(c, "label"), group: text(c, "group") })).collect();
        let result = |id: &str, cause: Option<&str>| json!({"id": "r", "check": id, "severity": "fail", "location": {"glyph": "n"}, "cause": cause});
        let causes = [blending::ORDER, blending::DIRECTION, blending::START];
        let results = checks.keys().map(|id| result(id, None)).chain(causes.map(|cause| result(blending::UNMATCHED[0], Some(cause))));
        let words = PlainWords::english();
        let mut names: HashMap<String, String> = HashMap::new();
        for one in results {
            // One at a time: what two checks say of a glyph stands once.
            let found = kinds(Some(&json!([one])), &checks, Writing::default(), &HashSet::new(), 90);
            for kind in &found {
                let name = words.of(kind).unwrap_or(&kind.label).to_lowercase();
                let other = names.insert(name.clone(), kind.check.clone());
                assert_eq!(other, None, "{name} is also the name of {}", kind.check);
            }
        }
        assert!(names.len() > checks.len() / 2, "{} of {}", names.len(), checks.len());
    }
}
