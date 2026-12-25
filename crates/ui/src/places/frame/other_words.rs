//! What else people call the things Search finds: the usual words of other font editors, drawing programs and script
//! collections, and plain words for the job. Each entry is the id of a command, a tool or panel of Edit, a place or a setting,
//! and phrases in small letters, parted by commas. The name shown stays ours; add a phrase when somebody looked for
//! something and did not find it.
//!
//! Font Info needs no entries for parameters: the engine knows their other spellings (`catalog::ParamSpec::aliases`).

/// Places, by their ids after `place.`.
const PLACES: &[(&str, &str)] = &[
    ("place.start", "welcome, home, new font, recent files"),
    ("place.glyphs", "font view, font window, font overview, glyph grid, character map, letters, sets, add letters"),
    ("place.edit", "edit view, glyph window, glyph editor, canvas, draw, draw letters, outline"),
    ("place.marks", "anchors, mark places, accent places, diacritic places, diacritics, accents, mark positioning, mark to base, vowel signs"),
    ("place.features", "opentype, opentype features, ligatures, substitution, positioning, gsub, gpos, fea, stylistic sets, alternates"),
    ("place.weights", "weights, interpolation, variable font, designspace, axes, instances, multiple master, compatibility"),
    ("place.proof", "specimen, test text, waterfall, print, proofing, text sample"),
    ("place.release", "release, generate fonts, build, otf, ttf, webfont, woff, finish"),
];

/// Tools of Edit, by the ids of their buttons after `tool.`.
const TOOLS: &[(&str, &str)] = &[
    ("tool.select", "arrow, pointer, move points, edit points, direct selection"),
    ("tool.lasso", "free selection, select by hand"),
    ("tool.scale", "resize, make larger, make smaller"),
    ("tool.rotate", "turn"),
    ("tool.pen", "bezier, draw, add points, vector"),
    ("tool.convert", "corner, smooth, curve, anchor point, convert anchor point, change direction"),
    ("tool.thickness", "stroke width, weight of a stroke, bolder"),
    ("tool.pencil", "freehand, sketch, brush, draw"),
    ("tool.shapes", "square, box, shape, shapes"),
    ("tool.oval", "ellipse, circle, round, shape, shapes, hole"),
    ("tool.knife", "cut, slice, scissors, split"),
    ("tool.eraser", "erase, delete points, rubber"),
    ("tool.measure", "ruler, measurement, distance, dimensions, angle"),
    ("tool.note", "annotation, comment, sticky note"),
    ("tool.hint", "truetype instructions, postscript hints, instructor"),
    ("tool.pixel", "bitmap, pixel font"),
    ("tool.text", "type, write, typing, caret"),
    ("tool.space", "spacing, letterspacing, width, sidebearings, side bearings, metrics"),
    ("tool.kern", "kerning, pairs, kern pairs, classes, kerning groups"),
    ("tool.hand", "pan, scroll, grab"),
    ("tool.zoom", "magnifier, enlarge, loupe"),
];

/// Words that mean one thing first, whatever else has them in its name: Search puts it before every equally good answer.
const LEADS: &[(&str, &str)] = &[
    ("tool.space", "space center, spacing window, metrics window, sidebearing, sidebearings, side bearing, side bearings"),
    ("weights.heights", "x-height, cap height, ascender, descender, overshoot, alignment zones, blue zones"),
    ("edit.layers", "keep version, keep a version, saved version, saved versions, backup layer, new backup layer"),
    ("edit.batch", "change"),
    ("weights.letter", "brace layer, brace layers, intermediate layer"),
    ("place.weights", "master, weights"),
    ("place.release", "release"),
    ("glyph.makeAlternate", "alternate, alternates"),
    ("places.makeLigature", "ligature, ligatures"),
    ("file.importOutlines", "svg, illustrator, adobe illustrator, artwork, logo, import svg, svg import"), // brand-ok: typed, never shown
];

/// The words that mean `id` first.
pub fn leading(id: &str) -> Vec<&'static str> {
    LEADS.iter().filter(|(own, _)| *own == id).flat_map(|(_, phrases)| phrases.split(", ")).collect()
}

/// Parts of the panels of Edit that Search leads to by themselves.
const PARTS: &[(&str, &str)] = &[
    (
        "edit.layers.color",
        "color, colour, color font, colour font, fill color, two colors, multicolor, chromatic, emoji, palette, gradient, colr, cpal, sbix, svg",
    ),
    ("weights.axes", "axis, variable font, designspace, weight axis, width axis, italic axis, optical size, axis mapping, avar"),
];

/// Panels of Edit.
const PANELS: &[(&str, &str)] = &[
    ("edit.tools", "toolbar, toolbox"),
    ("edit.letters", "glyph list, sidebar, glyph browser"),
    ("edit.pairs", "pairs panel, kerning list, classes panel, class kerning, group kerning, kerning check, kerning preview, touching pairs"),
    ("edit.properties", "inspector, info, attributes, selection info, coordinates, node position, measurements, grey box, side bearings"),
    ("edit.layers", "background, mask, masters, backup layers, reference layer, elements panel"),
    ("edit.weights", "masters, instances, interpolation strip"),
    ("edit.transform", "transformations, rotate, flip, mirror, scale, skew, slant, align, distribute, pathfinder, boolean, fit curve, curvature"),
    ("edit.text", "sample strings, sample text, phrases, pangrams, words"),
    ("edit.usedIn", "related glyphs, components, parts, composites, references, uses"),
    ("edit.preview", "preview panel, waterfall, text preview, test string"),
    ("edit.palettes", "color palettes, colour palettes, cpal, swatches"),
    ("edit.batch", "change, change many glyphs, actions, recipe, transform many, small caps, bold, slant, italic, scale, spacing, filters"),
    ("edit.compare", "compare fonts, compare versions, differences, diff, merge, versions, what changed"),
    ("edit.checks", "font audit, validation, test, qa, errors, problems, lint"),
    ("edit.marks", "anchors panel, mark places, diacritics, mark cloud"),
    ("edit.history", "undo list, undo history, steps"),
    ("edit.scripts", "macro panel, console, python, scripting, output window, log"),
    ("edit.modules", "plugins, extensions, filters"),
    ("edit.bitmaps", "strikes, pixel font, bitmap font"),
    ("edit.tables", "ttx, inspect font file, opentype tables, binary"),
    ("edit.fontInfo", "masters tab, exports tab, features tab, other settings, axes, as exported"),
    ("edit.hinting", "hinting preview, screen preview, rasterizer, ppem"),
    ("edit.dimensions", "stem list, usual measures, notes on widths"),
];

const COMMANDS: &[(&str, &str)] = &[
    ("file.newFromGlyphSets", "character set, encoding, language support, template"),
    ("file.importOutlines", "place svg, import artwork, vector file, import pdf, eps"),
    ("file.importMetrics", "afm, copy spacing from font, copy kerning from font"),
    ("file.importFeatures", "fea file, load features"),
    ("file.importMetricsFile", "afm, metrics file"),
    ("metrics.importKerning", "copy kerning, load kerning, afm"),
    ("document.compareWithFile", "diff, merge, differences"),
    ("file.listVersions", "backup, restore, time machine, older version"),
    ("file.revertToSaved", "discard changes, reload"),
    ("file.export", "generate font, export font, build font, compile, otf, ttf, woff, woff2, webfont, make font, font file"),
    ("file.exportWithProfiles", "export presets, export settings, batch export"),
    ("file.exportAll", "generate all, batch export"),
    ("file.generateInstances", "generate instances, make static fonts, ufo per style"),
    ("glyph.exportArtwork", "export svg, export glyph, save as svg, png, pdf"),
    ("file.exportResults", "export errors, export warnings, export report, export log, skipped fonts"),
    ("file.exportFeatures", "fea file, save features"),
    ("file.print", "proof, pdf, specimen"),
    ("font.info", "family name, font properties, metadata, copyright, version, units per em, upm, custom parameters, name table, font settings"),
    ("edit.pasteSpecial", "paste components, paste layers"),
    ("edit.copyMetrics", "copy sidebearings, copy width"),
    ("view.oneGlyph", "single glyph, glyph alone, solo, isolate, focus, only this glyph, hide neighbors, lines of text"),
    ("view.previousGlyphInLine", "glyph before, letter before, back in the line, left"),
    ("view.nextGlyphInLine", "glyph after, letter after, forward in the line, right"),
    ("view.splitWindow", "second screen, second place, second view, two screens, side by side, beside, split view, split screen"),
    ("edit.storeSelection", "save selection, selection set, selection groups"),
    ("edit.find", "search glyphs, filter, select by"),
    ("edit.findAndReplace", "rename, find replace, batch rename, suffix"),
    ("path.findOutlinePattern", "find shape, search outline"),
    ("path.replaceOutlinePattern", "replace shape, swap serif"),
    ("edit.showAllMasters", "all weights, multi master view, masters side by side"),
    ("edit.keepLayerSelectionInSync", "select across masters, sync selection"),
    ("font.addVariation", "new master, add weight, add axis, variable font, bold, light"),
    ("font.setMasterLocations", "designspace, move masters"),
    ("window.crossAxisMappings", "avar2, axis dependency"),
    ("font.mergeFontsToMasters", "combine fonts, import master, make variable font, blend fonts"),
    ("font.interpolateFonts", "blend fonts, between two fonts"),
    ("dialog.overlayFonts", "superimpose, compare outlines"),
    ("dialog.autoKern", "automatic kerning, kern on, auto kerning, bubble kern"),
    ("dialog.kernToDistance", "kern to distance, optical kerning"),
    ("kerning.buildGroups", "kerning classes, make classes, class kerning, metrics groups"),
    ("dialog.matchKerning", "copy kerning to masters, compatible kerning"),
    ("dialog.auditKerningExceptions", "kerning cleanup, exceptions"),
    ("dialog.removeKerningPairs", "remove kerning, delete small pairs, kerning cleanup, clean up kerning"),
    ("font.renameGlyphsByNamelist", "nice names, production names, rename glyphs, friendly names, aglfn"),
    ("font.detectComposites", "find components, decompose recipe, auto components"),
    ("font.setStatusDefinitions", "colour labels, color labels, mark colors, glyph flags"),
    ("font.setBaselines", "base table, baseline table"),
    ("font.setMathData", "math table, equations"),
    ("color.generateDarkPalette", "dark mode, cpal"),
    ("glyph.newGlyph", "add glyph, new character, add letter"),
    ("glyph.addGlyphs", "add glyph, generate glyphs, new letters, character set"),
    ("glyph.duplicateGlyph", "copy glyph, clone"),
    ("places.makeLigature", "join letters, combine letters, liga, dlig, fi, ligature glyph"),
    ("glyph.makeAlternate", "alternate letter, stylistic set, variant, second form, ss01, swash"),
    ("glyph.removeGlyph", "delete glyph, clear"),
    ("glyph.updateGlyphInfo", "rename to standard, auto name, unicode, generate unicode, glyph data"),
    ("glyph.setStatus", "mark color, color label, flag, todo"),
    ("glyph.listDependencies", "used in, where used, references"),
    ("glyph.addComponent", "insert reference, add part, add a part, link glyph, element reference"),
    ("glyph.componentFromSelection", "make reference, make part, symbol"),
    ("glyph.decomposeGlyph", "unlink reference, expand component, flatten component, break link"),
    (
        "places.makeShape",
        "make corner shape, make stroke end, make component, make serif, shared serif, corner component, cap component, component from selection, make reference, make part, symbol",
    ),
    ("places.addToOthers", "many glyphs, serifs everywhere, add serifs, add a serif to all, copy to other glyphs, add accents, propagate, batch"),
    (
        "places.replacePart",
        "replace component, replace base glyph, change component glyph, swap accent, swap serif, replace everywhere, replace corner, replace cap, batch",
    ),
    ("glyph.createComposite", "make accents, build accented, build diacritics, generate composites, auto layer"),
    ("glyph.addSmallCaps", "small capitals, smcp, c2sc"),
    ("glyph.addSubSuperscripts", "superior, inferior, ordinals, fractions, numr, dnom, sups"),
    ("font.buildFromConstructions", "accent recipes, glyph construction, generate glyphs"),
    ("glyph.updateMetrics", "metrics keys, linked metrics, sync metrics, update sidebearings"),
    ("glyph.transformMetrics", "tracking, letterspacing, change width, tighten, loosen, scale width"),
    ("spacing.autoSpace", "autospace, automatic spacing, first spacing, side bearings, letterspacer, ht letterspacer, optical spacing"),
    ("spacing.centerInWidth", "center glyph, centre, equal sidebearings, tabular"),
    ("glyph.setAnchors", "add anchors, attachment points, mark positions, accent places, diacritic places, usual places"),
    ("glyph.matchMasters", "fix compatibility, make compatible, point order, match points"),
    ("glyph.relocateStartPoints", "starting point, first node, set start point"),
    ("glyph.replaceWithInstance", "re-interpolate, reinterpolate, instance as master"),
    ("autohint.ps.run", "autohint, postscript hinting, ps hints"),
    ("hint.ps.autohintGlyph", "stem hints, add hints"),
    ("autohint.tt.run", "ttfautohint, truetype hinting"),
    ("glyph.addImage", "place image, scan, picture, background image, tracing template"),
    ("glyph.autotraceImage", "trace, vectorize, scan, image trace"),
    ("path.tidyUpPaths", "clean up, remove redundant points, delete extra nodes"),
    ("path.simplify", "smooth, fewer nodes, reduce points, delete extra nodes"),
    ("path.removeOverlap", "merge overlaps, merge contours, union, unite, weld, pathfinder add, combine shapes, boolean"),
    ("path.correctPathDirection", "contour direction, winding, fill rule, counter filled"),
    ("path.reverseContours", "reverse direction, flip direction, cut out, hole"),
    ("path.addExtremes", "nodes at extremes, points at extremes, extrema, extreme points"),
    ("path.addInflections", "inflection points"),
    ("path.roundCoordinates", "snap to grid, whole numbers, integer coordinates"),
    ("transform.show", "transformations, rotate, scale, mirror, flip, slant, skew, move, free transform"),
    ("transform.each", "scale each, rotate each, individual centers"),
    ("path.alignSelection", "align nodes, align left, distribute, line up"),
    ("autometer.setStemWidth", "change stem, set thickness, stem thickness"),
    ("path.spacePoints", "distribute, even spacing"),
    ("path.replaceWithCorner", "corner component, round corner, serif"),
    ("path.loopCorner", "open corner, overlap corner"),
    ("path.makeInkTrap", "inktrap, light trap"),
    ("path.setCurveTension", "tension, fit curve, curvature, superness"),
    ("path.harmonizeNodes", "g2, smooth curvature, green harmony, smooth nodes"),
    ("path.toggleSuperSmooth", "supersmooth, super-smooth node, star node, curvature continuity"),
    ("path.alignNodesToExtremes", "extrema, extreme points, straighten handles, level handles"),
    ("path.harmonizeHandles", "balance handles, equalize handles, tunni"),
    ("path.convertToCubic", "postscript curves, bezier, to cubic"),
    ("path.convertToQuadratic", "truetype curves, to quadratic"),
    ("path.editBackground", "mask layer, sketch layer"),
    ("path.selectionToBackground", "copy to mask, copy to background"),
    ("path.swapWithBackground", "swap mask, exchange background"),
    ("path.togglePowerNudge", "nudge, interpolated nudge, move neighbours"),
    ("path.toggleMoveAlongSlant", "italic nudge, slanted arrow keys, italic angle"),
    ("filter.offsetCurve", "expand path, stroke, contour, inset, outset, embolden, parallel path, outline stroke"),
    ("filter.roundCorners", "rounded corners, corner radius"),
    ("filter.roundedFont", "round stems, rounded ends, soft"),
    ("filter.changeWeight", "embolden, bolder, lighter, fake bold, make bold"),
    ("filter.condenseExtend", "narrow, wide, condensed, extended, compress, stretch"),
    ("filter.changeXHeight", "taller lowercase, small letters height"),
    ("filter.hatchOutline", "stripes, inline, lines"),
    ("filter.roughen", "distress, grunge, rough edges"),
    ("filter.extrude", "3d, shadow, drop shadow, block shadow"),
    ("filter.nonLinearTransform", "warp, distort, perspective, envelope"),
    ("view.showAnchors", "mark places, accent places, diacritic places"),
    ("view.showNodesInForeground", "show points, show nodes"),
    ("view.showIndexes", "point numbers, node numbers"),
    ("view.showMetrics", "metric lines, height lines, vertical metrics, zones"),
    ("view.showAlignmentZones", "overshoot, blue values, blue zones"),
    ("view.showGuides", "guidelines, helper lines, rulers"),
    ("view.showBackground", "show mask, show sketch"),
    ("view.fillPreview", "filled outline, black preview, fill glyph"),
    ("view.showMasterCompatibility", "interpolation check, point matching, contour order"),
    ("view.showCurveTension", "curvature, tension"),
    ("view.showMeasurementLine", "ruler, stem measure, distance"),
    ("view.showStemWidths", "stem thickness, ruler"),
    ("audit.toggleLiveAudit", "live errors, spelling for outlines, show problems, red arrow"),
    ("audit.checkOutlines", "validate, errors, outline problems"),
    ("view.previewWaterfall", "sizes, small sizes"),
    ("view.animateAxis", "play variable font, animation"),
    ("script.recordMacro", "record actions, macro"),
    ("dialog.actions", "batch, action set, script many glyphs"),
    ("window.macroPanel", "console, python, scripting, macro window"),
    ("window.pluginManager", "plugins, extensions, add-ons, mechanic"),
    ("window.kerning", "kerning panel, pairs list"),
    ("window.spaceCenter", "metrics window, spacing window"),
    ("window.glyphInfo", "glyph data, character table, unicode names"),
    ("tableViewer.show", "ttx, inspect font file, opentype tables"),
    ("app.settings", "preferences, options, configuration"),
    ("document.showNext", "next font, switch font"),
    ("view.zoomToActiveLayer", "fit in window, fit glyph"),
    ("view.fitAllLines", "whole line, whole word, show all, fit text"),
    ("view.zoomToActualSize", "100%, actual pixels"),
];

const SETTINGS: &[(&str, &str)] = &[
    ("settings.theme", "dark mode, light mode, colors, colours, color scheme, contrast"),
    ("settings.appearance", "text size, interface size, animation"),
    ("settings.canvas", "colors, colours, colors of nodes, guide opacity"),
    ("settings.shortcuts", "keyboard shortcuts, hotkeys, key bindings, keys"),
    ("settings.addons", "plugins, extension index"),
    ("settings.sharing", "phone preview, external preview, web preview, tablet"),
    ("settings.agents", "assistant, mcp, automation, remote control"),
    ("settings.wordLists", "dictionary, test words"),
    ("settings.languages", "alphabet, language support"),
];

/// The phrases `id` is also looked for by.
pub fn of(id: &str) -> Vec<&'static str> {
    let tables = [PLACES, TOOLS, PARTS, PANELS, COMMANDS, SETTINGS].into_iter().flatten();
    tables.filter(|(own, _)| *own == id).flat_map(|(_, phrases)| phrases.split(", ")).collect()
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, PANELS, PARTS, PLACES, SETTINGS, TOOLS};

    #[test]
    fn every_entry_is_of_something_that_exists() {
        for (id, _) in PLACES {
            assert!(id.strip_prefix("place.").is_some_and(|id| crate::places::def(id).is_some()), "{id}");
        }
        for (id, _) in TOOLS {
            assert!(id.strip_prefix("tool.").is_some_and(|id| crate::places::edit::tool::button(id).is_some()), "{id}");
        }
        for (id, _) in PANELS {
            assert!(crate::places::edit::frame::panels::def(id).is_some(), "{id}");
        }
        for (id, _) in COMMANDS {
            assert!(glyphcraft_engine::find_command(id).is_some() || crate::shell::commands::find(id).is_some(), "{id}");
        }
        for (id, _) in SETTINGS {
            let section = id.strip_prefix("settings.").unwrap_or_default();
            assert!(crate::dialogs::prefs::table::Page::of_id(section).is_some(), "{id}");
        }
    }

    #[test]
    fn phrases_are_in_small_letters_and_none_is_empty() {
        for (id, phrases) in [PLACES, TOOLS, PARTS, PANELS, COMMANDS, SETTINGS].into_iter().flatten() {
            assert!(phrases.split(", ").all(|p| !p.trim().is_empty() && p.to_lowercase() == p), "{id}: {phrases}");
        }
    }
}
