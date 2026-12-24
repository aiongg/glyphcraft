//! What the faults are called that a person meets most: what one sees in a text, and what to do. The engine's own words,
//! which name the tables of the file, stand behind them in the tooltip.

use super::found::Kind;

craft::ui::words! {
    /// The words of the common faults: a name and, with `_do`, what one sees and what to do.
    pub struct PlainWords {
        direction: "glyphcraftFaults.direction" = "Filled holes, turned shapes";
        direction_do: "glyphcraftFaults.directionDo" = "A path runs the wrong way round, so a hole fills in or a shape cuts into another. Fix turns it.";
        open: "glyphcraftFaults.open" = "Open lines";
        open_do: "glyphcraftFaults.openDo" = "The line does not meet its beginning, so the files leave it out. Close it, or give it a thickness.";
        broken: "glyphcraftFaults.broken" = "Broken lines";
        broken_do: "glyphcraftFaults.brokenDo" = "The points do not make a line that can be drawn. Delete them and draw that part again.";
        far: "glyphcraftFaults.far" = "Points too far out";
        far_do: "glyphcraftFaults.farDo" = "A point lies so far from the letter that the files can't hold it. Move it back or delete it.";
        count: "glyphcraftFaults.count" = "Unusual number of shapes";
        count_do: "glyphcraftFaults.countDo" = "This letter usually has more or fewer shapes. Look whether a hole, a dot or an accent is missing.";
        spaces: "glyphcraftFaults.spaces" = "No space";
        spaces_do: "glyphcraftFaults.spacesDo" = "The space is missing: a box shows between the words. Fix adds it.";
        no_break: "glyphcraftFaults.noBreak" = "No no-break space";
        no_break_do: "glyphcraftFaults.noBreakDo" = "The space that keeps two words on one line is missing: a box shows in its place. The ordinary space is there. Fix adds it.";
        no_spaces: "glyphcraftFaults.noSpaces" = "No space and no no-break space";
        no_spaces_do: "glyphcraftFaults.noSpacesDo" = "The space, and the one that keeps two words on one line, are missing: a box shows in their place. Fix adds both.";
        space_widths: "glyphcraftFaults.spaceWidths" = "Spaces of different widths";
        space_widths_do: "glyphcraftFaults.spaceWidthsDo" = "The space that keeps two words on one line is not as wide as the ordinary one, so gaps in a text differ.";
        space_ink: "glyphcraftFaults.spaceInk" = "A drawing in a space";
        space_ink_do: "glyphcraftFaults.spaceInkDo" = "A space shows something. Delete its drawing.";
        notdef: "glyphcraftFaults.notdef" = "No sign for missing letters";
        notdef_do: "glyphcraftFaults.notdefDo" = "Where the font lacks a letter, the glyph .notdef shows. Draw a box or a question mark in it.";
        lines: "glyphcraftFaults.lines" = "Line spacing differs between Mac and Windows";
        lines_do: "glyphcraftFaults.linesDo" = "The same text gets longer on one of them. Press to set one line spacing for both.";
        cut: "glyphcraftFaults.cut" = "Heights for Windows don't fit";
        cut_do: "glyphcraftFaults.cutDo" = "Windows cuts letters off above or below, or keeps far too much room for them. Press to set the heights.";
        slant: "glyphcraftFaults.slant" = "The slant does not fit the letters";
        slant_do: "glyphcraftFaults.slantDo" = "The angle in Font Info is not the one the letters lean at, and programs go by that angle. Press to change it.";
        fixed: "glyphcraftFaults.fixed" = "Equal widths not marked";
        fixed_do: "glyphcraftFaults.fixedDo" = "The font does not say correctly whether all its letters are equally wide. Programs that look for such fonts go by that mark.";
        thin: "glyphcraftFaults.thin" = "Thin strokes on old Windows screens";
        thin_do: "glyphcraftFaults.thinDo" = "At small sizes thin strokes can break up there. Newer screens are not affected.";
        below_zero: "glyphcraftFaults.belowZero" = "Width below zero";
        below_zero_do: "glyphcraftFaults.belowZeroDo" = "The letter is narrower than nothing, so no file can be written. Give it a width.";
        shapes_differ: "glyphcraftFaults.shapesDiffer" = "Not the same shapes in every weight";
        shapes_differ_do: "glyphcraftFaults.shapesDifferDo" = "A weight has more or fewer shapes than another, so the weights between them can't be made. Draw the missing one.";
        points_differ: "glyphcraftFaults.pointsDiffer" = "Not the same points in every weight";
        points_differ_do: "glyphcraftFaults.pointsDifferDo" = "The points of a shape differ from weight to weight, so the weights between them can't be made. Where only their order differs, Fix puts it right. Else add or remove points until they match.";
        parts_differ: "glyphcraftFaults.partsDiffer" = "Not the same components in every weight";
        parts_differ_do: "glyphcraftFaults.partsDifferDo" = "The letter is put together from other components in another weight, so the weights between them can't be made. Where only their order differs, Fix puts it right. Else use the same components in all weights.";
        no_part: "glyphcraftFaults.noPart" = "Missing components";
        no_part_do: "glyphcraftFaults.noPartDo" = "The base glyph of a component is not in the font. Add that glyph, or take the component out.";
        empty_part: "glyphcraftFaults.emptyPart" = "Components without a drawing";
        empty_part_do: "glyphcraftFaults.emptyPartDo" = "The base glyph of a component is still empty, so something is missing in the letter. Draw the base glyph.";
        circle: "glyphcraftFaults.circle" = "Components that contain each other";
        circle_do: "glyphcraftFaults.circleDo" = "Through a component the letter contains itself, so it can't be drawn. Take that component out.";
        marks_twice: "glyphcraftFaults.marksTwice" = "Two anchors with one name";
        marks_twice_do: "glyphcraftFaults.marksTwiceDo" = "Only one of them is used, so an accent may stand in the wrong place. Delete the other.";
        kern_missing: "glyphcraftFaults.kernMissing" = "Kerning with a missing letter";
        kern_missing_do: "glyphcraftFaults.kernMissingDo" = "A pair names a letter or group the font does not have. It does nothing and can go.";
        kern_groups: "glyphcraftFaults.kernGroups" = "Letters in two kerning groups";
        kern_groups_do: "glyphcraftFaults.kernGroupsDo" = "Only one of the groups counts for the letter. Take it out of the other.";
        code: "glyphcraftFaults.code" = "Feature code names a missing letter";
        code_do: "glyphcraftFaults.codeDo" = "The features can't be made, so no file can be written. Add the letter, or take its name out of the code. Press to see the place.";
    }
}

impl PlainWords {
    /// What the faults of `kind` are called, and what one sees and does. `None`: the engine's words have to do.
    pub fn of(&self, kind: &Kind) -> Option<[&str; 2]> {
        let lacks = |code: u32| kind.characters.contains(&code);
        let [name, what] = match kind.check.strip_prefix("check.").unwrap_or(&kind.check) {
            "glyphset.whitespaceGlyphs" if lacks(0xA0) && lacks(0x20) => [&self.no_spaces, &self.no_spaces_do],
            "glyphset.whitespaceGlyphs" if lacks(0xA0) => [&self.no_break, &self.no_break_do],
            "outlines.pathDirection" => [&self.direction, &self.direction_do],
            "outlines.openPath" | "variations.openPathInMaster" => [&self.open, &self.open_do],
            "outlines.invalidSegmentStructure" => [&self.broken, &self.broken_do],
            "outlines.coordinatesOutOfRange" => [&self.far, &self.far_do],
            "outlines.contourCount" => [&self.count, &self.count_do],
            "glyphset.whitespaceGlyphs" => [&self.spaces, &self.spaces_do],
            "metrics.whitespaceWidths" => [&self.space_widths, &self.space_widths_do],
            "glyphset.whitespaceInk" => [&self.space_ink, &self.space_ink_do],
            "glyphset.notdef" => [&self.notdef, &self.notdef_do],
            "metrics.hheaMatchesTypo" => [&self.lines, &self.lines_do],
            "metrics.winAscentDescent" => [&self.cut, &self.cut_do],
            "metrics.italicAngle" => [&self.slant, &self.slant_do],
            "metrics.monospaceFlags" => [&self.fixed, &self.fixed_do],
            "hinting.smartDropout" => [&self.thin, &self.thin_do],
            "metrics.negativeAdvance" => [&self.below_zero, &self.below_zero_do],
            "variations.pathCount" => [&self.shapes_differ, &self.shapes_differ_do],
            "variations.nodeCount" | "variations.nodeTypeMismatch" => [&self.points_differ, &self.points_differ_do],
            "variations.componentMismatch" => [&self.parts_differ, &self.parts_differ_do],
            "components.orphaned" => [&self.no_part, &self.no_part_do],
            "components.emptyBase" => [&self.empty_part, &self.empty_part_do],
            "components.circular" => [&self.circle, &self.circle_do],
            "anchors.duplicateName" => [&self.marks_twice, &self.marks_twice_do],
            "kerning.missingGlyphReference" => [&self.kern_missing, &self.kern_missing_do],
            "kerning.glyphInSeveralGroups" => [&self.kern_groups, &self.kern_groups_do],
            "layout.undefinedGlyphInFeatures" => [&self.code, &self.code_do],
            _ => return None,
        };
        Some([name.as_str(), what.as_str()])
    }
}
