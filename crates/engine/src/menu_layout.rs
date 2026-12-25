//! The menu bar's order: which row stands where, in which group and in which submenu.
//!
//! [`MENUS`] is the one table both menu bars are drawn from: the window's (`crates/ui/src/app/catalog.rs`, which the
//! Mac's own menu bar is made of as well) and the engine's query `menus.bar`. A command's `menu` path says the same
//! place; a test in `crates/ui/src/app/menu_order_tests.rs` fails when the two differ or a menu command is not in the
//! table once. A command that is not in the table still shows, after the last row of its menu.

use std::collections::HashMap;

/// One entry of a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// The row of the command with this id. The table names the window's commands too; one that the caller has no
    /// row for is passed over, such as a command without a menu path.
    Row(&'static str),
    /// A line between two groups. One with nothing before or after it is left out.
    Line,
    /// A submenu.
    Menu(&'static str, &'static [Entry]),
    /// The rows of the recent files.
    Recent,
    /// The rows of the window's dock panels.
    Panels,
}

use Entry::{Line, Menu, Panels, Recent, Row};

/// The menus of the menu bar in order, each with its rows.
pub const MENUS: &[(&str, &[Entry])] = &[
    ("File", FILE),
    ("Edit", EDIT),
    ("Font", FONT),
    ("Glyph", GLYPH),
    ("Path", PATH),
    ("Filter", FILTER),
    ("View", VIEW),
    ("Script", SCRIPT),
    ("Window", WINDOW),
    ("Help", HELP),
];

const FILE: &[Entry] = &[
    Row("file.new"),
    Row("file.newFromGlyphSets"),
    Row("file.newProject"),
    Line,
    Row("file.open"),
    Menu("Open Recent", &[Recent]),
    Row("file.openFolder"),
    Line,
    Row("file.close"),
    Row("file.save"),
    Row("file.saveAs"),
    Line,
    Row("file.revertToSaved"),
    Row("file.revertGlyph"),
    Row("file.listVersions"),
    Row("file.revertTo"),
    Row("dialog.externalChanges"),
    Line,
    Menu(
        "Import",
        &[
            Row("file.importOutlines"),
            Row("file.importMetrics"),
            Row("file.importFeatures"),
            Line,
            Row("file.importMetricsFile"),
            Row("metrics.importKerning"),
            Row("bitmap.importStrikes"),
            Line,
            Row("document.compareWithFile"),
        ],
    ),
    Line,
    Row("file.export"),
    Row("file.exportAll"),
    Row("file.exportWithProfiles"),
    Row("file.generateInstances"),
    Menu(
        "Export",
        &[
            Row("glyph.exportArtwork"),
            Row("file.exportWindowContents"),
            Row("bitmap.exportStrikes"),
            Line,
            Row("file.exportFeatures"),
            Row("file.exportEncodingFile"),
            Row("font.exportNamelist"),
        ],
    ),
    Line,
    Row("font.info"),
    Line,
    Row("file.print"),
    Line,
    Row("app.quit"),
];

const EDIT: &[Entry] = &[
    Row("edit.undo"),
    Row("edit.redo"),
    Line,
    Row("edit.cut"),
    Row("edit.copy"),
    Row("edit.paste"),
    Row("edit.pasteSpecial"),
    Menu(
        "Copy and Paste",
        &[
            Row("edit.copyAttributes"),
            Row("edit.pasteAttributes"),
            Line,
            Row("edit.pasteAfter"),
            Line,
            Row("edit.copyMetrics"),
            Row("component.copyTransformation"),
            Row("edit.copyLayerToLayer"),
        ],
    ),
    Line,
    Row("edit.selectAll"),
    Row("edit.deselectAll"),
    Row("edit.invertSelection"),
    Menu("Selection", &[Row("edit.storeSelection"), Row("edit.recallSelection")]),
    Row("edit.infoForSelection"),
    Line,
    Menu("Find", &[Row("edit.find"), Row("edit.findAndReplace"), Line, Row("path.findOutlinePattern"), Row("path.replaceOutlinePattern")]),
    Menu(
        "Sample Text",
        &[Row("edit.selectSampleText"), Row("edit.selectNextSampleString"), Row("edit.selectPreviousSampleString"), Line, Row("edit.addPlaceholder")],
    ),
    Menu("Compare", &[Row("font.compareLayers"), Row("edit.compareFonts"), Row("edit.compareFamily")]),
    Line,
    Row("edit.showAllMasters"),
    Row("edit.keepLayerSelectionInSync"),
    Row("edit.toggleMatchWhenEditing"),
    Line,
    Row("app.settings"),
];

const FONT: &[Entry] = &[
    Row("font.addVariation"),
    Row("font.setMasterLocations"),
    Row("window.crossAxisMappings"),
    Line,
    Row("font.mergeFontsToMasters"),
    Row("font.interpolateFonts"),
    Row("dialog.overlayFonts"),
    Line,
    Menu(
        "Kerning",
        &[
            Row("dialog.autoKern"),
            Row("dialog.kernToDistance"),
            Row("kerning.buildGroups"),
            Line,
            Row("dialog.matchKerning"),
            Row("dialog.verticalKerning"),
            Line,
            Row("dialog.auditKerningExceptions"),
            Row("dialog.removeKerningPairs"),
            Line,
            Row("kerning.loadPairList"),
            Row("kerning.stepPairList"),
            Row("kerning.stepGroupMember"),
        ],
    ),
    Line,
    Row("font.renameGlyphsByNamelist"),
    Row("font.detectComposites"),
    Row("font.setStatusDefinitions"),
    Line,
    Row("font.recalculateMeasurements"),
    Row("font.setBaselines"),
    Row("font.setMathData"),
    Line,
    Row("color.generateDarkPalette"),
    Row("bitmap.setStrikes"),
    Menu("CID", &[Row("cid.convertToCid"), Row("cid.editSubfonts"), Row("cid.flatten")]),
];

const GLYPH: &[Entry] = &[
    Row("glyph.newGlyph"),
    Row("glyph.addGlyphs"),
    Row("glyph.duplicateGlyph"),
    Row("places.makeLigature"),
    Row("glyph.makeAlternate"),
    Row("glyph.removeGlyph"),
    Line,
    Row("glyph.updateGlyphInfo"),
    Row("glyph.setStatus"),
    Row("glyph.listDependencies"),
    Line,
    Row("glyph.addComponent"),
    Row("glyph.addComponentAllMasters"),
    Row("glyph.componentFromSelection"),
    Row("glyph.decomposeGlyph"),
    Row("places.makeShape"),
    Row("places.addToOthers"),
    Row("places.replacePart"),
    Line,
    Row("glyph.createComposite"),
    Row("glyph.createCompositeAllMasters"),
    Menu(
        "Build",
        &[Row("glyph.addSmallCaps"), Row("glyph.addSubSuperscripts"), Row("font.buildFromConstructions"), Line, Row("glyph.setAutoLayerRecipe")],
    ),
    Line,
    Row("glyph.updateMetrics"),
    Row("glyph.transformMetrics"),
    Row("spacing.autoSpace"),
    Row("spacing.centerInWidth"),
    Line,
    Row("glyph.setAnchors"),
    Row("glyph.resetAnchors"),
    Row("anchor.removeExpressions"),
    Line,
    Row("glyph.matchMasters"),
    Row("glyph.relocateStartPoints"),
    Row("glyph.replaceWithInstance"),
    Line,
    Menu(
        "PostScript Hinting",
        &[Row("hint.ps.autohintGlyph"), Row("hint.ps.clearGlyphHints"), Line, Row("autohint.ps.run"), Row("hint.ps.fixZones")],
    ),
    Menu(
        "TrueType Hinting",
        &[
            Row("hint.tt.autohintGlyph"),
            Row("hint.tt.removeHints"),
            Row("hint.tt.setProgramText"),
            Line,
            Row("autohint.tt.run"),
            Row("hint.tt.removeImportedHinting"),
        ],
    ),
    Menu("Images", &[Row("glyph.addImage"), Row("glyph.autotraceImage"), Line, Row("bitmap.regenerateGlyphs"), Row("bitmap.removeGlyphs")]),
];

const PATH: &[Entry] = &[
    Row("path.tidyUpPaths"),
    Row("path.simplify"),
    Row("path.removeOverlap"),
    Row("path.correctPathDirection"),
    Row("path.reverseContours"),
    Row("path.addExtremes"),
    Row("path.addInflections"),
    Row("path.roundCoordinates"),
    Row("path.roundToCluster"),
    Row("path.eraseOpenCorners"),
    Line,
    Menu(
        "Transform",
        &[
            Row("transform.show"),
            Line,
            Row("transform.rotateClockwise"),
            Row("transform.rotateCounterclockwise"),
            Row("transform.mirrorHorizontal"),
            Row("transform.mirrorVertical"),
            Line,
            Row("transform.again"),
        ],
    ),
    Row("path.alignSelection"),
    Row("autometer.setStemWidth"),
    Menu(
        "Align Points",
        &[Row("path.spacePoints"), Row("path.makeParallel"), Row("path.scaleToSameSize"), Row("path.collapsePoints"), Line, Row("path.alignToMask")],
    ),
    Line,
    Menu(
        "Nodes",
        &[
            Row("path.insertNodeAt"),
            Row("path.findIntersections"),
            Line,
            Row("path.slideNode"),
            Row("path.setServantNode"),
            Line,
            Row("path.replaceWithCorner"),
            Row("path.loopCorner"),
            Row("path.makeInkTrap"),
        ],
    ),
    Menu(
        "Curves",
        &[
            Row("path.setCurveTension"),
            Row("path.harmonizeNodes"),
            Row("path.harmonizeHandles"),
            Row("fitCurve.balanceHandles"),
            Line,
            Row("path.selectTunniLines"),
            Row("path.makeArc"),
        ],
    ),
    Menu("Convert", &[Row("path.convertToCubic"), Row("path.convertToQuadratic"), Line, Row("path.detectComponent")]),
    Menu(
        "Guides",
        &[
            Row("guide.addPowerGuides"),
            Row("guide.makePowerGuide"),
            Row("guide.unlinkPowerGuides"),
            Line,
            Row("guide.setThickness"),
            Row("guide.addMarkers"),
        ],
    ),
    Line,
    Row("path.editBackground"),
    Row("path.selectionToBackground"),
    Row("path.swapWithBackground"),
    Row("path.assignBackground"),
    Row("path.interpolateWithBackground"),
    Line,
    Row("path.nameContour"),
    Row("path.togglePowerNudge"),
    Row("path.toggleMoveAlongSlant"),
];

const FILTER: &[Entry] = &[
    Row("filter.offsetCurve"),
    Row("filter.roundCorners"),
    Row("filter.roundedFont"),
    Line,
    Row("filter.changeWeight"),
    Row("filter.condenseExtend"),
    Row("filter.changeXHeight"),
    Row("filter.adjustStems"),
    Line,
    Row("filter.hatchOutline"),
    Row("filter.roughen"),
    Row("filter.extrude"),
    Row("filter.nonLinearTransform"),
    Row("filter.glyphAsImage"),
    Line,
    Row("filter.shapeOrder"),
];

const VIEW: &[Entry] = &[
    Row("fontView.show"),
    Row("view.newTab"),
    Row("view.closeTab"),
    Row("view.showNextTab"),
    Row("view.showPreviousTab"),
    Line,
    Row("view.zoomIn"),
    Row("view.zoomOut"),
    Row("view.zoomToActiveLayer"),
    Row("view.fitAllLines"),
    Row("view.zoomToActualSize"),
    Line,
    Menu(
        "Nodes",
        &[
            Row("view.showNodesInForeground"),
            Row("view.showNodesInBackground"),
            Row("view.showExtraNodes"),
            Row("view.showPathDirection"),
            Line,
            Row("view.showIndexes"),
        ],
    ),
    Row("view.showMetrics"),
    Row("view.showAlignmentZones"),
    Row("view.showGuides"),
    Row("view.showRulers"),
    Row("view.showAnchors"),
    Row("view.showHints"),
    Row("view.showInfo"),
    Row("view.showBackground"),
    Row("view.showImage"),
    Row("view.showAnnotations"),
    Row("view.fillPreview"),
    Row("view.showBoundingBox"),
    Row("view.showMasterCompatibility"),
    Menu(
        "Show More",
        &[
            Row("view.showMetricsNames"),
            Row("view.showMetricsBeam"),
            Line,
            Row("view.showTunniLines"),
            Row("view.showCurveTension"),
            Row("view.showCurveLength"),
            Row("view.showCurvature"),
            Row("view.showMarkCloud"),
            Line,
            Row("view.showGroupMembers"),
            Row("view.showDetailsAcrossGlyphs"),
            Row("view.showOutlineAtLocation"),
        ],
    ),
    Line,
    Menu(
        "Measure",
        &[
            Row("view.showMeasurementLine"),
            Row("view.showQuickMeasurement"),
            Line,
            Row("view.showStemWidths"),
            Row("view.showCounterWidths"),
            Row("view.showCornerAngles"),
        ],
    ),
    Menu("Suggest", &[Row("view.suggestHandles"), Row("view.suggestLines"), Row("view.suggestDistance"), Row("view.suggestStems")]),
    Menu("Audit", &[Row("audit.toggleLiveAudit"), Row("audit.toggleMarkers"), Row("audit.checkOutlines")]),
    Row("view.lockOutline"),
    Line,
    Menu("Text", &[Row("view.previewWaterfall"), Row("view.animateAxis"), Line, Row("view.setSpacingCutOff"), Row("view.setPreferredSuffix")]),
    Row("view.filterByEncodingFile"),
    Line,
    Row("view.leftPane"),
    Row("view.rightPane"),
    Row("view.splitWindow"),
    Row("view.oneGlyph"),
    Row("view.previousGlyphInLine"),
    Row("view.nextGlyphInLine"),
    Row("view.resetWindow"),
];

const SCRIPT: &[Entry] = &[
    Row("script.rerunLast"),
    Row("script.repeatLastAction"),
    Line,
    Row("script.recordMacro"),
    Line,
    Row("dialog.actions"),
    Row("script.runActionSet"),
    Row("script.saveActionSet"),
    Line,
    Row("script.openScriptsFolder"),
    Row("script.reloadScripts"),
];

const WINDOW: &[Entry] = &[
    Row("document.showNext"),
    Row("document.showPrevious"),
    Line,
    Row("window.palette"),
    Row("window.previewPanel"),
    Row("window.textPreview"),
    Row("window.glyphInfo"),
    Line,
    Row("window.kerning"),
    Row("window.kerningPairsPreview"),
    Row("dialog.kerningGroupsEditor"),
    Row("window.spaceCenter"),
    Line,
    Row("audit.showPanel"),
    Row("window.shapeOrder"),
    Row("font.compareInTable"),
    Row("window.bitmapEditor"),
    Row("tableViewer.show"),
    Row("file.exportResults"),
    Row("window.ttDebugger"),
    Line,
    Menu("Panels", &[Panels]),
    Row("window.resetLayout"),
    Line,
    Row("window.macroPanel"),
    Row("window.pluginManager"),
    Row("window.startWindow"),
];

const HELP: &[Entry] =
    &[Row("app.commandPalette"), Row("settings.editShortcuts"), Line, Row("app.info"), Row("app.loadExtensions"), Line, Row("app.about")];

/// What stands at one place of the arranged menu bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placed<R> {
    /// A row the caller gave.
    Row(R),
    /// A line in the menu at this path.
    Line(Vec<&'static str>),
}

/// The entries of [`MENUS`] but the submenus themselves, in order, each with the path of the menu it is in.
pub fn places() -> Vec<(Vec<&'static str>, Entry)> {
    fn level(path: &[&'static str], entries: &'static [Entry], out: &mut Vec<(Vec<&'static str>, Entry)>) {
        for entry in entries {
            match entry {
                Menu(title, inner) => {
                    let mut path = path.to_vec();
                    path.push(*title);
                    level(&path, inner, out);
                }
                other => out.push((path.to_vec(), *other)),
            }
        }
    }
    let mut out = Vec::new();
    for (title, entries) in MENUS {
        level(&[*title], entries, &mut out);
    }
    out
}

/// `rows` in the order of [`MENUS`], with the lines between groups. A row is `(command, its menu path, the row)`; rows
/// of one command stand together at its place, in the order given;
/// `recent` and `panels` take the places the table keeps for them. The rows of a submenu stand together, where the
/// submenu does. A row whose command is not in the table comes after the last row of its menu.
pub fn arrange<R>(rows: Vec<(&'static str, &'static [&'static str], R)>, recent: Vec<R>, panels: Vec<R>) -> Vec<Placed<R>> {
    let (mut recent, mut panels) = (Some(recent), Some(panels));
    let mut order: Vec<&'static str> = Vec::with_capacity(rows.len());
    let mut by_id: HashMap<&'static str, Vec<(&'static [&'static str], R)>> = HashMap::with_capacity(rows.len());
    for (id, path, row) in rows {
        order.push(id);
        by_id.entry(id).or_default().push((path, row));
    }
    let mut out: Vec<(Vec<&'static str>, Placed<R>)> = Vec::with_capacity(order.len());
    for (path, entry) in places() {
        match entry {
            Row(id) => out.extend(by_id.remove(id).into_iter().flatten().map(|(_, row)| (path.clone(), Placed::Row(row)))),
            Line => out.push((path.clone(), Placed::Line(path))),
            Recent => out.extend(recent.take().into_iter().flatten().map(|row| (path.clone(), Placed::Row(row)))),
            Panels => out.extend(panels.take().into_iter().flatten().map(|row| (path.clone(), Placed::Row(row)))),
            Menu(..) => {}
        }
    }
    for (path, row) in order.into_iter().filter_map(|id| by_id.remove(id)).flatten() {
        // The last row of its own menu, else of the nearest menu around it that has rows.
        let is_in = |at: &[&str], depth: usize| at.get(..depth) == path.get(..depth);
        let last_in = |depth: usize| out.iter().rposition(|(at, entry)| matches!(entry, Placed::Row(_)) && is_in(at, depth));
        let after = (1..=path.len()).rev().find_map(last_in);
        out.insert(after.map_or(out.len(), |i| i.saturating_add(1)), (path.to_vec(), Placed::Row(row)));
    }
    without_idle_lines(out)
}

/// Leaves out a line with no row before it in its menu since the last line, or none after it. A row of a submenu counts
/// for the menus around it as well.
fn without_idle_lines<R>(placed: Vec<(Vec<&'static str>, Placed<R>)>) -> Vec<Placed<R>> {
    let mut kept: Vec<(Vec<&'static str>, Placed<R>)> = Vec::with_capacity(placed.len());
    for (path, entry) in placed {
        if matches!(entry, Placed::Line(_)) {
            let before = kept.iter().rev().find(|(at, _)| at.starts_with(&path));
            if before.is_none_or(|(at, last)| *at == path && matches!(last, Placed::Line(_))) {
                continue;
            }
        }
        kept.push((path, entry));
    }
    let mut out: Vec<Placed<R>> = Vec::with_capacity(kept.len());
    let mut rest = kept.into_iter();
    while let Some((path, entry)) = rest.next() {
        if matches!(entry, Placed::Row(_)) || rest.as_slice().iter().any(|(at, _)| at.starts_with(&path)) {
            out.push(entry);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    const VIEW_MENU: &[&str] = &["View"];
    const NODES_MENU: &[&str] = &["View", "Nodes"];

    fn shown(rows: Vec<(&'static str, &'static [&'static str])>) -> Vec<String> {
        let rows = rows.into_iter().map(|(id, path)| (id, path, id.to_string())).collect();
        let line = |path: Vec<&str>| format!("--- {}", path.join(" › "));
        arrange(rows, vec!["recent".to_string()], Vec::new())
            .into_iter()
            .map(|p| match p {
                Placed::Row(id) => id,
                Placed::Line(path) => line(path),
            })
            .collect()
    }

    /// Rows come in the table's order whatever order they are given in; a line stands only between two rows of its
    /// menu, and a group with no row leaves no second line.
    #[test]
    fn rows_follow_the_table_with_one_line_between_groups() {
        let rows = shown(vec![
            ("view.lockOutline", VIEW_MENU),
            ("view.showIndexes", NODES_MENU),
            ("view.showNodesInForeground", NODES_MENU),
            ("view.newTab", VIEW_MENU),
            ("view.closeTab", VIEW_MENU),
        ]);
        let expected = [
            "recent",
            "view.newTab",
            "view.closeTab",
            "--- View",
            "view.showNodesInForeground",
            "--- View › Nodes",
            "view.showIndexes",
            "--- View",
            "view.lockOutline",
        ];
        assert_eq!(rows, expected);
    }

    /// A command the table does not name shows after the last row of its menu; a submenu the table does not name comes
    /// at the end of the menu around it.
    #[test]
    fn a_row_the_table_does_not_name_ends_its_menu() {
        let rows = shown(vec![
            ("view.new", NODES_MENU),
            ("view.other", &["View", "Elsewhere"]),
            ("view.showNodesInForeground", NODES_MENU),
            ("view.lockOutline", VIEW_MENU),
        ]);
        assert_eq!(rows, ["recent", "view.showNodesInForeground", "view.new", "--- View", "view.lockOutline", "view.other"]);
    }

    #[test]
    fn the_table_has_the_menus_of_the_menu_bar() {
        let titles: Vec<&str> = MENUS.iter().map(|(title, _)| *title).collect();
        assert_eq!(titles, crate::menu_tables::MENU_ORDER);
    }
}
