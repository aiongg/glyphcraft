//! What the faults are called that a person meets most, in few words. The engine's labels name the others.

use super::found::Kind;

craft::ui::words! {
    /// The words of the common faults.
    pub struct PlainWords {
        direction: "glyphcraftFaults.direction" = "Wrong path direction";
        open: "glyphcraftFaults.open" = "Open paths";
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
        fixed: "glyphcraftFaults.fixed" = "Equal widths not marked";
        thin: "glyphcraftFaults.thin" = "Thin strokes on old Windows";
        below_zero: "glyphcraftFaults.belowZero" = "Negative width";
        shapes_differ: "glyphcraftFaults.shapesDiffer" = "Incompatible masters: paths";
        points_differ: "glyphcraftFaults.pointsDiffer" = "Incompatible masters: nodes";
        parts_differ: "glyphcraftFaults.partsDiffer" = "Incompatible masters: components";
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
        let lacks = |code: u32| kind.characters.contains(&code);
        let name = match kind.check.strip_prefix("check.").unwrap_or(&kind.check) {
            "glyphset.whitespaceGlyphs" if lacks(0xA0) && lacks(0x20) => &self.no_spaces,
            "glyphset.whitespaceGlyphs" if lacks(0xA0) => &self.no_break,
            "glyphset.whitespaceGlyphs" => &self.spaces,
            "outlines.pathDirection" => &self.direction,
            "outlines.openPath" | "variations.openPathInMaster" => &self.open,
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
            "variations.pathCount" => &self.shapes_differ,
            "variations.nodeCount" | "variations.nodeTypeMismatch" => &self.points_differ,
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
