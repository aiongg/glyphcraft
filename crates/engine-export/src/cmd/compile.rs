//! Building static fonts: `font.compile` and `font.compilePlan`, and the machinery the export
//! commands in `file.rs` share with them.
//!
//! A request names what to build (instances, masters, variable fonts), in which formats and
//! containers, and where the files go (`compile_select`). An instance away from the masters is
//! built from the font interpolated at it. Files are named by the instance's `fileName`
//! parameter, else by the PostScript name the font gets.
//!
//! Nothing reaches the destination until every font is built: each file is first written under a
//! temporary name beside its final path, and all of them are renamed into place at the end. A
//! command that fails removes what it staged, so it leaves the destination as it was.

pub use glyphcraft_engine_base::cmd::compile::*;

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_compile::{AssetsRef, DataRef, Flavour, Options, woff_metadata};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Target};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;
use crate::{EngineError, work};

/// Most bytes of fonts of one format held in memory to be packed into a collection: room for a
/// large CJK family.
#[cfg(target_pointer_width = "64")]
pub const MAX_COLLECTION_BYTES: usize = 2 << 30;
#[cfg(not(target_pointer_width = "64"))]
pub const MAX_COLLECTION_BYTES: usize = 512 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.compile",
            "Compile Fonts",
            [],
            None,
            "{formats?: [\"ttf\"|\"otf\"|\"variable\"|\"variable-cff2\"|\"otf-cff2\"|\"ttf-interpolatable\"|\"otf-interpolatable\"], containers?: [\"plain\"|\"woff\"|\"woff2\"], instances?: bool|[string]|regex, mastersAsInstances?: bool, strict?: bool, variableFonts?: regex|[string], familyName?: string, split?: {files?: [{name?: string, blocks?: [names]}]}, optimizeDeltas?: bool, destination?: string, outputLayout?: \"flat\"|\"by-format\", nameBy?: \"filename\"|\"postscript-name\", outlines?: {keepDirection?: bool, conversionError?: number, removeOverlaps?: bool, flattenComponents?: bool, decomposeComponents?: bool, decomposeTransformedComponents?: bool, curves?: \"cu2qu\"|\"mixed\"|\"keep-quad\"|\"keep-cubic\", dropImpliedOnCurves?: bool, preferSimpleGlyphs?: bool, eraseOpenCorners?: bool, propagateAnchors?: bool, autoUseMyMetrics?: bool, filters?: [string]}, skipFeatures?: bool, features?: {file?: path, includeDir?: path, mtiSource?: path, writers?: \"none\"|[string], generateGdef?: bool, variable?: bool, expandToInstances?: bool, debugFile?: path, stubGsub?: bool, namesOverride?: bool}, cff?: {roundTolerance?: number, optimize?: 0|1|2, maxSubrs?: number, optimizeWidths?: bool, cidKeyed?: bool|string, warnUnhinted?: bool}, cidKeys?: bool, glyphs?: [name], notdef?: \"auto\"|\"replace\"|\"allow-missing\", glyphData?: [path], productionNames?: bool, postFormat?: 2|3, bumpVersion?: true|number|string, colrLayerReuse?: bool, excludeTables?: [tag], checkCompatibility?: bool|\"fix\", autohint?: bool|string, tables?: [tag], warnings?: \"default\"|\"all\"|\"none\", subroutinize?: bool, cbdt?: bool, subset?: bool, stubDsig?: bool, debugLookups?: bool, passThroughTables?: bool, keepOutlineTable?: bool, deviceTables?: bool|{tables?: [\"hdmx\"|\"LTSH\"|\"VDMX\"], hdmxSizes?: [int]}, collection?: bool, interpolateBinaryLayout?: bool|path, timestamp?: number|\"now\", versionStamp?: bool, projectFile?: path, projectOptions?: [string], fontinfo?: path, menuNames?: path, goadb?: path, projectDefaults?: bool, featureFile?: path, licenseCode?: string, os2BitsOn?: [number], os2BitsOff?: [number], os2Version?: number, cidCmap?: path, cidCmapV?: path, cidMacCmap?: path, cidMacScript?: number, cidMacLanguage?: number, uvsFile?: path} build fonts from the active document. Static fonts (formats ttf: TrueType outlines, otf: CFF): every exportable instance (instances: true, the default; a font without instances builds its first master), the named instances (a list), those whose name or family and style name (`Noto Sans Bold`) a regular expression matches in full (a string, as the reference compiler's -i), or none (false); mastersAsInstances adds one font per master; an instance away from the masters is built from the font interpolated at it, except that while the font's Ignore out of bounds instances parameter is on, an instance beyond the masters that the request does not name is listed as skipped. strict (default true): an instance to build whose glyphs have incompatible layers stops the build, naming the glyph, and nothing is written; false skips and lists it. A designspace without axes builds its masters, and its instances only when it has one source; one that states a location anyway is refused. Variable fonts (formats variable: glyf and gvar, variable-cff2: CFF2) are built as file.exportVariable builds them, one per variable font setting or one for the whole designspace, into the same destination: variableFonts picks those whose setting name or file name a regular expression matches in full (a pattern matching none is a warning), or the settings a list names; optimizeDeltas as in file.exportVariable; a variable or interpolatable format does not go with interpolateBinaryLayout or a project compile, collection packs either static or variable fonts, and without a static format the static options (instances, mastersAsInstances, cbdt) are refused. otf-cff2 is otf with the outlines in a CFF2 table and the glyph names in post; it does not go with otf, a collection or a project compile. Interpolatable masters (formats ttf-interpolatable, otf-interpolatable) are one font per master with the same points in every glyph: overlaps kept, curves converted in all masters at once, components and the on-curve points that could be implied kept (TrueType) or plain charstring operators without subroutines (CFF), no hints, the master's own kerning and marks; each location of intermediate layers adds a sparse font of the glyphs drawn there, named after its master with the location. A font whose masters do not match is refused. Without formats a font with several masters and an axis builds a variable TTF, unless static options, a project compile or a .otf destination file ask for static fonts; any other font a static TTF. familyName: the family name the masters and variable fonts are built with; only instances of that family (their own family name, else the font's) are built, the others listed as skipped. A font with more glyphs than one file holds is split as file.exportStatic splits it, and split says how. Each font is written once per container (default plain). destination: a folder (files named by the instance's fileName parameter, else, for a master of a designspace, by its UFO, else by the PostScript name, with `Unnamed font` standing in for a missing family name in a .glyphs source and the document's file name in any other; nameBy: postscript-name ignores the fileName parameter and the UFO's name; variable fonts are named as file.exportVariable names them, with nameBy: postscript-name by their PostScript name when they have one of their own or are the only font of the folder and no other font of the run has a file of that name; outputLayout: flat (default) writes into the folder itself, with both TrueType and CFF outlines each in a ttf or otf subfolder; by-format writes into the reference compiler's folders: master_ttf or master_otf for a font without instances built from its first master, instance_ttf or instance_otf for instances and masters built as instances, variable_ttf or variable_otf for variable fonts, master_ttf_interpolatable or master_otf_interpolatable for interpolatable masters, which the flat layout puts into a folder named by their format when other formats are built too; an Export Folder parameter puts a font's files in that sub-folder, `..` climbing out of the destination; outside the desktop app a font whose files would land outside the destination is skipped), or a file path when exactly one file results; without it the fonts are built in memory and only described. conversionError: in em, default 0.001. curves: how TrueType curves are made: cu2qu (default) converts every cubic curve to quadratic ones; mixed converts only the curves that one quadratic curve replaces and writes the others into glyf as cubic; keep-cubic converts nothing; keep-quad converts nothing, and a glyph with a cubic curve stops the build. A font with cubic curves in glyf has glyphDataFormat 1, which few programs read (a warning says so), and its cubic glyphs get no TrueType instructions. dropImpliedOnCurves: leave out of TrueType glyphs every on-curve point halfway between two off-curve points (default true); false leaves out only the points the conversion and quadratic splines imply and keeps every on-curve node. removeOverlaps: merge overlapping contours in every glyph, and turn a composite whose components overlap into one outline unless the parameter Keep Overlapping Components is on (default true; a glyph whose overlaps cannot be removed keeps them, with a warning; a TrueType composite that keeps overlapping components is marked as overlapping). decomposeComponents: write every composite as contours (default false: only the composites the source's parameters and filter list name). decomposeTransformedComponents: write as contours every composite with a scaled, mirrored, slanted or rotated component (default: as the source's filter list says). flattenComponents: replace a component that points at a composite by the glyphs it reaches, so no composite is nested (default: as the source's filter list says). The feature code is compiled with the generated kerning and mark attachment, its automatic code regenerated for each font's glyphs unless Update Features is off; an error in it stops the build, and nothing is written. skipFeatures: leave out GSUB, GPOS and GDEF, for a fast build (default false). features: file names feature code that replaces the source's (its includes read from its folder); mtiSource names a property list of FontDame layout sources (a dictionary from master name to a dictionary from GDEF, GSUB or GPOS to a file beside the list; the default master's entry, or the only one), converted to feature code that replaces the source's, with no feature writer; neither goes with a project compile. includeDir: the folder include statements read from (default the feature file's, else the source's). writers: the feature writers that run, replacing the source's feature-writer setting: \"none\", or a list of kern, mark (mark, mkmk, abvm and blwm), curs and gdef, each optionally with (mode=append) or (mode=skip), and \"...\" once for the source's writers (all four without a setting). generateGdef: false leaves the GDEF writer out, so GDEF holds only what the feature code states (default true). debugFile: write the feature code the first font compiled to this file once the fonts are written (not with collection). stubGsub: write an empty GSUB when the font gets none (default false). variable: false (layout per master, merged) and expandToInstances: true are refused; namesOverride: true is what every build does (the feature code's name records replace the generated ones), false is refused. preferSimpleGlyphs: true (default) writes a glyph with contours and components as contours; false keeps its components in a TrueType font and moves its contours into a new glyph without a code point, named <glyph>.0, which becomes its last component (a glyph that is decomposed for another reason still becomes contours). eraseOpenCorners: erase the small loops of open corners before anything else is done to the outlines, so they do not show (default: as the source asks, every glyph of a .glyphs or .glyphcraft source without a filter list and the glyphs the filter list names otherwise; a glyph whose masters differ in them keeps them in a variable font). propagateAnchors: false passes no anchor on from components, true passes them on whatever the Propagate Anchors parameter says (a UFO still needs the filter in its list; default: as the source asks). filters: filter strings (`RoundCorner;10`), run after the source's own Filter parameters on the glyphs of each static font, and after those of the setting on every master of a variable font, which is refused when they leave its outlines incompatible (a glyph OffsetCurve leaves so is offset with Keep Compatible instead, with a warning). autoUseMyMetrics: false sets USE_MY_METRICS on no TrueType component (default true). cff: roundTolerance rounds a charstring coordinate to an integer only when that moves it by at most this much, 0 to 0.5 (default 0.5: every coordinate; a project compile keeps two decimals); optimize: 2 (default) writes specialized operators and subroutines as subroutinize says, 1 specialized operators without subroutines, 0 only rlineto and rrcurveto without subroutines (not with subroutinize: true); maxSubrs: most subroutines in one index, 0 for the format's limit of 65535 (default 65533); optimizeWidths: choose defaultWidthX and nominalWidthX so the widths take the fewest bytes (default false: the source's values); warnUnhinted: add one warning to each CFF or CFF2 font listing, in glyph order, the glyphs that draw an outline but have no stem hints in the written charstrings (the first 100 names and the count of the rest; .notdef is left out; default false); cidKeyed: make each static CFF font whose source has no character collection CID-keyed, glyph n as CID n, with one font dictionary holding the font's hinting values (in a project compile, one per FDDict set of the fontinfo file) and no glyph names (true: the Identity ordering, supplement 0; or a REGISTRY-ORDERING-SUPPLEMENT string; default false); a CID-keyed source keeps its own collection, with a warning when cidKeyed names another one that is not an Identity ordering. glyphs: build only these glyphs, with .notdef and every glyph their components use in any layer; the others stop exporting, so the feature code is compiled against the reduced set. notdef: auto (default) and allow-missing keep the source's .notdef and draw one when it has none; replace draws a new one whatever the source holds. glyphData: glyph data files (GlyphData XML) read on top of the user's and the source's, for production names, categories and scripts; a file that cannot be read stops the build. productionNames: false writes the source names (as the Don't use Production Names parameter), true production names whatever the source says. bumpVersion: raise the version (head fontRevision and name ID 5) by 0.005 (true), by a number of thousandths, or set it to a version written X.YYY; in a project compile the FontRevision of the feature code changes. Not with a collection or an interpolatable format: postFormat 3 writes post without glyph names (2, the default, changes nothing; a CFF font keeps its names in the CFF table and has format 3 already); excludeTables leaves these tables out of each font (head, maxp, hhea, hmtx, glyf, loca, CFF and CFF2 are refused, and fvar and gvar with a variable format); tables writes these tables of each font as raw files named after the font file with the tag as extension (<stem>.GPOS; OS/2 as <stem>.OS_2) into the destination folder, listed in the result's tables. colrLayerReuse changes nothing (no variable COLR is built). checkCompatibility: false is refused with a variable or interpolatable format, which always checks; \"fix\" makes a line a curve with its handles on the line where the other masters have a curve there, before anything is built, and reports each repaired shape as a warning; the document is not changed. autohint: the export's Autohint option (default false; an instance's Autohint parameter overrides it); a string turns it on and holds the TrueType autohinter's options, which replace every TTFAutohint options parameter of the source and do nothing to CFF fonts. warnings: none leaves every warning out of the result; all is the default. The parameters of options with no counterpart are refused with the reason: masterFinder, sparseGlyphs, emitDesignspace, ufoStructure, buildDir, emitDebug, roundInstances, keepMvar, designspace. validateSources changes nothing: every source is checked as it is read. debugLookups: add a Debg table: for each GSUB and GPOS lookup the file (features.fea for the source's entries), line and column of its first rule in the assembled feature code, its name and a script, language and feature that use it, as JSON in the reference compiler's form; the generated kerning and mark lookups have no place (default false; not with skipFeatures). subroutinize: move repeated CFF charstring fragments into subroutines (default true unless the Disable Subroutines parameter is set; a table beyond the subroutinizer's limits is written without them, with a warning). cbdt: also write CBDT and CBLC bitmap tables from the iColor layers (default false). subset: apply the Keep Glyphs and Remove Glyphs parameters (default true; false builds every glyph whose export flag is set). stubDsig: add an empty DSIG table (default false). passThroughTables: copy the legacy, bitmap and Apple tables a compiled font kept when it was opened (LTSH, VDMX, hdmx, JSTF, EBDT, EBLC, EBSC, morx, mort, feat, ltag, kerx, ankr, trak) when the glyph order is still theirs, and LTSH, VDMX and hdmx only while the outlines and advances are still those they were made for; otherwise they are left out with a warning (default false). deviceTables: compute the device tables of each static TrueType font by running its TrueType programs at every pixel size up to 255 as a monochrome rasterizer does (default false; true writes all three): hdmx, the hinted advance widths at the sizes hdmxSizes lists (default: every size at which some glyph does not scale linearly), LTSH, the size from which each glyph scales linearly (its hinted width equals its scaled advance rounded, or from 50 pixels per em is within 2% of it), and VDMX, the highest and lowest hinted pixel of the font at each size from 8; head flag bit 4 is set when some glyph does not scale linearly, and the tables replace any passThroughTables copied; a font without TrueType instructions gets none, with a warning, and CFF fonts none. collection: pack the fonts of each format into one collection file that stores identical tables once, plain container only: <document name>.ttc for TrueType and .otc for CFF (variable fonts when `formats` names only those) in a destination folder, or the destination file when it ends in .ttc or .otc (which also asks for a collection); the fonts' own files are not written and their results list no files. interpolateBinaryLayout: true, or a folder relative to the source's folder (default master_ttf, or master_otf for otf), holding the compiled masters, named as the source's master UFOs are with the font extension: each compiled instance then gets the GPOS interpolated from those masters at its location, and the GDEF and GSUB of the default master when it has them; masters built with mastersAsInstances keep their own layout; the source must be a designspace or a .glyphs file or package with a file; not with collection or a project compile; a master that cannot be found or read stops the build before anything is written. timestamp: seconds since the Unix epoch for the head table (default SOURCE_DATE_EPOCH, else now). versionStamp: append `;GlyphCraft <version>` to the version string (name ID 5) unless the font states its own (default true). A project compile, as the reference compiler's project workflow builds a font, runs when any of these is given: projectFile (a `current.fpr` project file, read first; the paths it names are relative to it: FontMenuDBPath, GlyphAliasDBPath, FeaturePath, the CMap and variation sequence files, and OutputFontPath, where the fonts are written when no destination is given; its InputFontPath is not read, the open document is built), projectOptions (option words applied left to right after it, a later one overriding an earlier: release, no-release, subroutinize, no-subroutinize, apply-goadb, no-apply-goadb, subset-to-goadb, no-subset-to-goadb, stub-dsig, no-stub-dsig, bold, no-bold, italic, no-italic, mac-names, no-mac-names, stub-cmap4, legacy-double-mapping, kern-class0-optimization, no-kern-class0-optimization; release turns on subroutinizing, renaming and ordering by the GlyphOrderAndAliasDB and a stub DSIG, and writes TrueType outlines with post 3.0 unless postFormat or Post Table Type says 2), fontinfo (a keyword file read last, filling only what is still unset), menuNames (a FontMenuNameDB), goadb (a GlyphOrderAndAliasDB: its code points always apply; renaming, ordering and subsetting only when asked), projectDefaults (true: look for fontinfo and a feature file called features or features.fea beside the source and for FontMenuNameDB and GlyphOrderAndAliasDB beside it or up to 4 folders above), featureFile (feature code that replaces the source's), licenseCode (appended to the unique font identifier, name ID 3, after a semicolon), os2BitsOn and os2BitsOff (OS/2 fsSelection bits 0 to 15 to turn on, then off; bits 7, 8 and 9 must all be given a value when one is turned on; bit 0 cannot be turned off; bit 15 does not take effect and drops the bits turned on before it, as in the reference), os2Version (the OS/2 version where the table needs no higher one; default 3, or 4 when a bit from 7 up is set). The source's own code points are replaced by those the GlyphOrderAndAliasDB and the glyph names give, a glyph named uniXXXX taking its code point from a glyph with a listed name for it; without renaming, glyphs named by CFF standard strings come first in that list's order; menu names follow the FontMenuNameDB entry of the font's PostScript name, else the source's family and style names, with bold and italic setting the style link; CFF charstrings are subroutinized only when asked; overlaps are kept unless outlines.removeOverlaps is given; charstring coordinates keep two decimals; the version is 1.000 unless the feature code's head table sets a FontRevision; the weight and width classes come from the full name, the style bits from bold and italic, and the typographic, Windows and hhea metrics and the cap and x-heights from the glyphs d, O, o and the font box, and the Unicode range and code page bits from the mapped characters, as the reference computes them, with the feature code's OS/2 and hhea blocks overriding them; the source's kerning, anchors and name records other than the family, style, full and PostScript names are not used. A CID-keyed source (one with a Registry-Ordering-Supplement and a glyph-to-CID map) builds a CID-keyed CFF: glyphs in CID order, one font dictionary per sub-font with its own hinting values; cidCmap names a Unicode (UTF-32) CMap file of its character collection, which then gives every code point of the cmap table (without it the source's own code points are used); cidMacCmap names a one-byte Macintosh CMap file, written as a Macintosh cmap subtable with the script cidMacScript (default: from the ordering, Roman for an unknown one) and the language cidMacLanguage (default 0); a project compile gives both ids to the Macintosh subtable of a name-keyed font too; a CMap file that cannot be read stops the build. uvsFile names a Unicode Variation Sequences file (lines of base character, variation selector and glyph name, or collection and CID+number for a CID-keyed font), written as a cmap format 14 subtable for any font but an interpolatable master; a sequence whose glyph the cmap already maps from the base character is a default sequence. Glyphs are written under their production names unless the Don't use Production Names parameter or Use Custom Naming is on; a name the font cannot hold is made valid, with a warning → {fonts: [{instance, source (instance, master, default, variable, or intermediate for a sparse master), format, outlines, fileName? (variable fonts), glyphs, warnings, files: [{name, container, bytes, path?}]}], collections?: [{name, format, fonts, bytes, path?}], tables?: [{font, table, name, bytes, path?}], skipped: [{instance, source, reason, error? (true for a font that is not written although it was asked for: an axis of a variable font turns back, two glyphs have one code point, or the feature code of an instance has errors; the others are written), axes?: [tag], codepoints?: [{codepoint, glyphs: [name, name]}], files?: [{name, container}]}], warnings}",
            has_doc,
            compile
        ).files(const { &[FileParam::write("destination"), FileParam::read("projectFile"), FileParam::read("menuNames"), FileParam::read("goadb"), FileParam::read("fontinfo"), FileParam::read("cidCmap"), FileParam::read("cidCmapV"), FileParam::read("cidMacCmap"), FileParam::read("uvsFile"), FileParam::read("featureFile")] }).writes_files(),
        cmd!(
            "file.exportVariable",
            "Export Variable Fonts",
            [],
            None,
            "{testInstall?: bool, settings?: [string], keepGlyphs?: [names], removeGlyphs?: [names], outlines?: \"truetype\"|\"cff2\", containers?: [\"plain\"|\"woff\"|\"woff2\"], destination?: string, autohint?: bool, color?: bool, colorFormat?: \"auto\"|\"colr\"|\"svg\"|\"both\", iconNames?: bool, eachPalette?: bool, split?: {files?: [{name?: string, blocks?: [names]}]}, optimizeDeltas?: bool, timestamp?: number|\"now\", versionStamp?: bool, useDestination?: bool} compile the active document's variable fonts: one per variable font setting (or the settings named), or one for the whole designspace when the font has none. keepGlyphs, removeGlyphs and split as in file.exportStatic. Each is written once per container (default plain). A setting's filters and its Scale to UPM (else the font's) change every master, and its Autohint hints the font; Filter and PreFilter parameters of the font and its masters are not run, with a warning. destination: a folder, created when missing, where each file goes into the setting's Export Folder (else the font's), if any, and is named by the setting's Variable Font File Name or fileName parameter, else the family name, the setting's name unless it is Regular, and VF; or one file path ending in .ttf (.otf for CFF2), .woff or .woff2 when one font results; without it the fonts are returned as dataBase64. The export stops while an exported glyph's layers are incompatible, naming the glyphs. A font whose axis turns back (it goes on past its last master, or its mapping neither rises nor falls throughout) is not written, and an older file of its name stays: it is in skipped with error true, the axes and the names of its files, the other fonts are written, and the command fails only when no font is left. A font with one code point on two of its glyphs is left out the same way. outlines: truetype (default: glyf and gvar) or cff2 (cubic outlines with blends in a CFF2 table, hmtx with HVAR, glyph names in post; manual hints are left out, with a warning). autohint: hint the font, as file.exportStatic does, unless the setting states its own Autohint (default false). color, eachPalette: as in file.exportStatic. optimizeDeltas: leave out the deltas of points that interpolation between their neighbors gives within half a unit (default: the Optimize Variable Deltas parameter, else true). timestamp: seconds since the Unix epoch for the head table (default SOURCE_DATE_EPOCH, else now). versionStamp: append `;GlyphCraft <version>` to the version string unless the font states its own (default true). Existing files are replaced; a failing export writes nothing. A successful export to a destination keeps its outlines, containers, autohint and destination folder for the document as the Export dialog's Variable Fonts settings (file.exportSettings); useDestination: whether the dialog's Export Destination box was ticked, kept with them (default true) → {fonts: [{setting, fileName, glyphs, warnings, files: [{name, container, bytes, path? | dataBase64?}]}], skipped: [{instance, source, reason, error?, axes?: [tag], codepoints?: [{codepoint, glyphs: [name, name]}], files?: [{name, container}]}], warnings}",
            has_doc,
            export_variable
        ).files(const { &[FileParam::write("destination")] }).writes_files(),
        cmd!(
            query "font.compilePlan",
            "Describe Compile Plan",
            [],
            None,
            "{formats?, containers?, instances?, mastersAsInstances?, strict?, variableFonts?, familyName?, destination?, outputLayout?, nameBy?, outlines?, skipFeatures?, features?, cff?, glyphs?, notdef?, glyphData?, productionNames?, postFormat?, bumpVersion?, excludeTables?, tables?, cbdt?, subset?, stubDsig?, passThroughTables?, keepOutlineTable?, deviceTables?, projectFile?, projectOptions?, fontinfo?, menuNames?, goadb?, projectDefaults?, cidCmap?, cidCmapV?, cidMacCmap?, cidMacScript?, cidMacLanguage?, featureFile?, licenseCode?, os2BitsOn?, os2BitsOff?, os2Version?, uvsFile?, sections?: [\"outputs\"|\"glyphOrder\"|\"productionNames\"|\"tables\"|\"features\"|\"instances\"]} what font.compile would build with the same parameters, without building or writing (a project compile's glyph names, order and code points and a CID-keyed font's CID order included): per output the instance, format, PostScript name, glyph count, whether overlaps are removed, the files (paths with a destination, names without) and the tables; a variable font's output (source variable) has its setting, format, PostScript name, style and files, without glyph count or tables; the final glyph order of the first output, by source name; the name each glyph of it is written under where that differs from its source name (its production name, made valid); each instance's master and location; per static output the feature code it would compile (features, null without code; the text features.debugFile receives for the first font). glyphs, notdef, glyphData, productionNames and bumpVersion change the plan as they change the build; the tables listed are those built before excludeTables, and no raw table file is written. sections: the parts to return (default all) → {outputs?: [{instance, source, format, postscriptName, style, glyphs, removeOverlap, files, tables?, features?}], glyphOrder?, productionNames?: {source name: written name}, instances?: [{instance, source, master, location}], skipped: [{instance, source, reason, files? (of an instance that cannot be interpolated, with the names they would have)}], warnings}",
            has_doc,
            compile_plan
        ).files(const { &[FileParam::read("projectFile"), FileParam::read("menuNames"), FileParam::read("goadb"), FileParam::read("fontinfo"), FileParam::read("cidCmap"), FileParam::read("cidCmapV"), FileParam::read("cidMacCmap"), FileParam::read("uvsFile"), FileParam::read("featureFile")] }),
    ]
}

/// The containers asked for under `key` (default: the one a file destination's extension names,
/// else plain), without repeats.
pub(super) fn containers(p: &Params, key: &str, dest: &Dest) -> Result<Vec<Container>> {
    let implied = match dest.extension() {
        Some("woff") => Container::Woff,
        Some("woff2") => Container::Woff2,
        _ => Container::Plain,
    };
    let Some(names) = p.opt_strings(key)? else { return Ok(vec![implied]) };
    let mut out = Vec::new();
    for name in names {
        let c = Container::parse(name).ok_or_else(|| p.bad(format!("`{key}` holds \"plain\", \"woff\" or \"woff2\", got \"{name}\"")))?;
        if !out.contains(&c) {
            out.push(c);
        }
    }
    if out.is_empty() {
        return Err(p.bad(format!("`{key}` names no container")));
    }
    Ok(out)
}

/// A one-file destination must agree with what is written to it.
pub(super) fn check_file_destination(p: &Params, dest: &Dest, flavours: &[Flavour], containers: &[Container]) -> Result<()> {
    let Some(ext) = dest.extension() else { return Ok(()) };
    let (&[flavour], &[container]) = (flavours, containers) else {
        return Err(p.bad("`destination` is one file, but this export writes several: give a folder"));
    };
    let wanted = container.extension(flavour);
    if ext != wanted {
        return Err(p.bad(format!(
            "`destination` ends in .{ext}, but this export writes a .{wanted} file ({} outlines, {} container)",
            outlines_name(flavour),
            container.name()
        )));
    }
    Ok(())
}

/// The head-table time: `timestamp` (seconds since the Unix epoch, or "now"), else
/// `SOURCE_DATE_EPOCH`, else the clock.
pub(super) fn timestamp(p: &Params) -> Result<i64> {
    if p.get("timestamp").and_then(Value::as_str) == Some("now") {
        return Ok(super::shared::clock());
    }
    // Years 1904 to 9999, which is what the head table's date can sensibly hold.
    Ok(p.opt_int("timestamp", -2_082_844_800, 253_402_300_799)?.unwrap_or_else(super::shared::default_timestamp))
}

/// [`skip`] of the variable font called `label`.
pub(super) fn skip_variable(label: &str, reason: &str) -> Value {
    json!({ "instance": label, "source": "variable", "reason": reason })
}

/// The entry of `skipped` of a variable font that is not written: its axes turn back
/// ([`glyphcraft_compile::var::turned_axes`]), so it would show wrong drawings, or two of its glyphs share a code point. An
/// error ([`as_error`]) with the `files` it would have. `None` for every other font, also for one without a usable
/// designspace, which its build refuses.
pub(super) fn skip_refused(
    font: &Font,
    setting: Option<usize>,
    options: &Options,
    label: &str,
    files: impl Iterator<Item = (String, Container)>,
) -> Option<Value> {
    let faults = glyphcraft_compile::var::turned_axes(font, setting).ok()?;
    if !faults.is_empty() {
        let axes: Vec<&str> = faults.iter().filter_map(|f| font.axes.get(f.axis)).map(|a| a.tag.as_str()).collect();
        let entry = skip_variable(label, &glyphcraft_interp::designspace::faults_text(&faults));
        return Some(as_error(entry, "axes", json!(axes), files));
    }
    let shared = glyphcraft_compile::var::shared_codes(font, setting, options).ok().filter(|shared| !shared.is_empty())?;
    Some(skip_shared(label, "variable", &shared, files))
}

/// Whether an entry of `skipped` is one of [`skip_shared`].
pub(super) fn shares_a_code(skipped: &Value) -> bool {
    skipped.get("codepoints").is_some()
}

/// The Export Folder of the variable font of `setting`, whose files are `names`; a one-file
/// destination is written where it says. The error says why the font is skipped: a folder that
/// cannot be used, or one outside the destination where `sink` refuses that.
pub(super) fn variable_folder(
    font: &Font,
    setting: Option<usize>,
    dest: &Dest,
    sink: &Sink,
    names: impl Iterator<Item = String>,
) -> std::result::Result<Option<std::path::PathBuf>, String> {
    if matches!(dest, Dest::File(_)) {
        return Ok(None);
    }
    let Some(folder) = crate::export_steps::setting_folder(font, setting).map_err(|e| e.to_string())? else { return Ok(None) };
    match sink.refusal(names.map(|name| crate::export_steps::in_folder(&folder, &name))) {
        Some(reason) => Err(reason),
        None => Ok(Some(folder)),
    }
}

/// Moves the staged files of every sink into place as one step: when one file cannot be moved,
/// the files of every sink are taken back out and the files they replaced are put back.
pub(super) fn commit_all(sinks: Vec<Sink>) -> Result<()> {
    work::check()?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut stages: Vec<Stage> = sinks
            .into_iter()
            .filter_map(|sink| match sink {
                Sink::Disk(stage) => Some(stage),
                Sink::Memory { .. } => None,
            })
            .collect();
        let result = stages.iter().try_for_each(Stage::check).and_then(|()| swap(&mut stages));
        if result.is_ok() {
            for stage in &mut stages {
                stage.made.clear();
            }
        }
        // A later stage can only have created folders inside the folders of earlier ones, so the
        // stages are dropped last first to leave no empty folder behind.
        while let Some(stage) = stages.pop() {
            drop(stage);
        }
        result
    }
    #[cfg(target_arch = "wasm32")]
    {
        drop(sinks);
        Ok(())
    }
}

/// What [`build`] would do, without drawing or writing anything: the fonts it would skip go to
/// `report`, with the count of the files it would write, and what it would refuse to `found`. One
/// job refused does not keep the others from being checked.
#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    font: &Font,
    source: FontSource<'_>,
    data: &Arc<GlyphData>,
    jobs: &[Job],
    req: &Request,
    mut sink: Sink,
    report: &mut Report,
    found: &mut super::export_check::Problems,
) -> Result<()> {
    for job in jobs {
        let one = std::slice::from_ref(job);
        match build_with(font, source, data.clone(), one, req, &mut sink, report, None, Some(&mut *found)) {
            Ok(()) => {}
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => super::export_check::add_error(found, font, Some(job), &e),
        }
    }
    Ok(())
}

/// Refuses a request that would build more than [`MAX_FONTS`] fonts.
pub(super) fn check_size(req: &Request, jobs: usize) -> Result<()> {
    let n = req.fonts(jobs);
    if n > MAX_FONTS {
        return Err(EngineError::Unsupported(format!("building {n} fonts in one command (at most {MAX_FONTS}); choose fewer instances or formats")));
    }
    Ok(())
}

// ---------- font.compile and font.compilePlan ----------

/// The `outlines` group of `font.compile`, into `options`.
fn outline_options(p: &Params, options: &mut Options) -> Result<()> {
    let Some(group) = p.opt_object("outlines")? else { return Ok(()) };
    let flag = |key: &str| -> Result<Option<bool>> {
        match group.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(p.bad(format!("`outlines.{key}` must be true or false"))),
        }
    };
    options.keep_direction = flag("keepDirection")?.unwrap_or(false);
    if let Some(v) = group.get("conversionError").filter(|v| !v.is_null()) {
        let e = v.as_f64().filter(|e| e.is_finite() && *e > 0.0 && *e <= 1.0);
        options.conversion_error = Some(e.ok_or_else(|| p.bad("`outlines.conversionError` must be a number above 0 and at most 1 (em)"))?);
    }
    if let Some(key) = group.keys().find(|k| {
        !matches!(
            k.as_str(),
            "keepDirection"
                | "conversionError"
                | "removeOverlaps"
                | "flattenComponents"
                | "decomposeComponents"
                | "decomposeTransformedComponents"
                | "curves"
                | "dropImpliedOnCurves"
        ) && !super::compile_outlines::OUTLINE_KEYS.contains(&k.as_str())
    }) {
        return Err(EngineError::Unsupported(format!("`outlines.{key}`")));
    }
    if let Some(v) = group.get("curves").filter(|v| !v.is_null()) {
        const MODES: &str = "`outlines.curves` is \"cu2qu\", \"mixed\", \"keep-quad\" or \"keep-cubic\"";
        let name = v.as_str().ok_or_else(|| p.bad(MODES))?;
        options.curves = glyphcraft_compile::outline::CurveMode::parse(name).ok_or_else(|| p.bad(format!("{MODES}, got \"{name}\"")))?;
    }
    options.drop_implied_on_curves = flag("dropImpliedOnCurves")?.unwrap_or(true);
    options.remove_overlap = flag("removeOverlaps")?.unwrap_or(true);
    options.components.decompose_all = flag("decomposeComponents")?.unwrap_or(false);
    options.components.decompose_transformed = flag("decomposeTransformedComponents")?;
    options.components.flatten = flag("flattenComponents")?;
    Ok(())
}

/// What a request selects besides its static jobs and their [`Request`].
pub(super) struct Selection {
    pub formats: super::compile_select::Formats,
    /// `familyName`: the family the masters and variable fonts are built with.
    pub family: Option<String>,
    /// The instances `familyName` leaves out, as skipped fonts.
    pub skipped: Vec<Value>,
    /// The `features` group.
    pub features: super::compile_features::FeatureRequest,
    /// The outline, CFF, glyph-set and output options.
    pub output: super::compile_outlines::OutputRequest,
}

/// The parts of a `font.compile` request shared with `font.compilePlan`.
fn compile_request(s: &Session, p: &Params) -> Result<(Vec<Job>, Request, Selection)> {
    use super::compile_select as select;
    let font = s.font()?;
    let dest = match (Dest::read(p)?, super::compile_project::output_path(p)?) {
        // Without a destination a project compile writes where its project file says.
        (Dest::Memory, Some(path)) => Dest::at(path),
        (dest, _) => dest,
    };
    let formats = select::formats(p, font, super::compile_project::requested(p), &dest)?;
    let flavours = formats.statics.clone();
    let containers = containers(p, "containers", &dest)?;
    let mut options = Options { glyph_data: DataRef(Some(s.glyph_data()?)), assets: AssetsRef(Some(s.assets())), ..Options::default() };
    outline_options(p, &mut options)?;
    options.skip_features = p.bool_or("skipFeatures", false)?;
    options.cbdt = p.bool_or("cbdt", false)?;
    options.version_stamp = p.bool_or("versionStamp", true)?;
    options.subset = p.bool_or("subset", true)?;
    options.stub_dsig = p.bool_or("stubDsig", false)?;
    options.pass_through_tables = p.bool_or("passThroughTables", false)?;
    options.keep_outline_table = p.bool_or("keepOutlineTable", false)?;
    options.device_tables = super::compile_device::read(p)?;
    let cff = formats.statics.contains(&Flavour::Cff) || formats.variable.contains(&glyphcraft_compile::var::VarFlavour::Cff2);
    let output = super::compile_outlines::OutputRequest::read(p, s, &mut options, cff)?;
    let doc = s.doc()?;
    source_includes(&mut options, doc.path.as_deref(), doc.changed_includes());
    let features = super::compile_features::FeatureRequest::read(p, font, super::compile_project::requested(p))?;
    features.set_options(&mut options);
    let mut picked = Vec::new();
    let mut skipped = Vec::new();
    if !flavours.is_empty() {
        picked = jobs_noting(font, &select::pick(p)?, p.bool_or("mastersAsInstances", false)?, p, &mut skipped)?;
        if picked.is_empty() && skipped.is_empty() {
            return Err(p.bad(match p.get("instances") {
                None | Some(Value::Bool(true)) => "nothing to build: no instance of the font exports, and `mastersAsInstances` is not true",
                _ => "nothing to build: `instances` picks no instance, and `mastersAsInstances` is not true",
            }));
        }
    }
    let family = select::family(p, font, &mut picked, &mut skipped)?;
    // A collection checks its file destination itself (`compile_collection`).
    if dest.extension().is_some() && !p.bool_or("collection", false)? {
        check_file_destination(p, &dest, &formats.file_flavours(), &containers)?;
    }
    let naming = select::naming(p, &formats)?;
    let req = Request {
        flavours,
        containers,
        options,
        dest,
        first_only: false,
        autohinter: crate::external_autohint::trusted(s),
        naming,
        instance_outputs: true,
        strict: p.bool_or("strict", true)?,
    };
    check_size(&req, picked.len())?;
    Ok((picked, req, Selection { formats, family, skipped, features, output }))
}

/// `optimizeDeltas` of a variable build; `None` follows the font's Optimize Variable Deltas
/// parameter.
fn optimize_deltas(p: &Params) -> Result<Option<bool>> {
    if p.get("optimizeDeltas").is_some() { Ok(Some(p.bool_or("optimizeDeltas", true)?)) } else { Ok(None) }
}

/// Refuses a request whose static and variable fonts together pass [`MAX_FONTS`].
fn check_total(req: &Request, jobs: usize, variable: usize) -> Result<()> {
    let n = req.fonts(jobs).saturating_add(variable);
    if n > MAX_FONTS {
        return Err(EngineError::Unsupported(format!(
            "building {n} fonts in one command (at most {MAX_FONTS}); choose fewer instances, variable fonts or formats"
        )));
    }
    Ok(())
}

fn compile(s: &mut Session, p: &Value) -> Result<Value> {
    compile_into(s, p, None)
}

/// `font.compile` on the active document. With `staged`, the files go into that sink and are not moved into place:
/// the caller commits it with others (`file.exportWithProfiles`); a collection is refused then.
pub(super) fn compile_into(s: &mut Session, p: &Value, staged: Option<&mut Sink>) -> Result<Value> {
    use super::compile_select as select;
    let p = Params::new("font.compile", p)?;
    let (jobs, mut req, sel) = compile_request(s, &p)?;
    req.options.timestamp = timestamp(&p)?;
    super::compile_cid::read(&p, &mut req.options)?;
    // `cff.optimize` 0 and 1 have turned subroutines off already (`compile_outlines`).
    if p.get("subroutinize").is_some_and(|v| !v.is_null()) {
        req.options.subroutinize = Some(p.bool_or("subroutinize", true)?);
    }
    let data = match &req.options.glyph_data.0 {
        Some(data) => data.clone(),
        None => s.glyph_data()?,
    };
    let doc = s.doc()?;
    let mut report = Report { skipped: sel.skipped.clone(), ..Report::default() };
    let prepared = match super::compile_project::read(&p, doc.path.as_deref())? {
        Some((mut project, notes)) => {
            project.truetype = sel.formats.statics == [Flavour::TrueType] && sel.formats.variable.is_empty();
            report.warnings.extend(notes);
            let mut prepared = super::compile_project::prepare(&p, &project, &doc.font, &mut req.options)?;
            report.warnings.append(&mut prepared.warnings);
            Some(prepared.font)
        }
        None => None,
    };
    let font = prepared.as_ref().unwrap_or(&doc.font);
    let renamed = select::renamed(font, sel.family.as_deref());
    let font = renamed.as_ref().unwrap_or(font);
    let featured = sel.features.font(font, &mut report.warnings);
    let font = featured.as_ref().unwrap_or(font);
    let shaped = sel.output.font(&p, font, &mut report.warnings)?;
    let font = shaped.as_ref().unwrap_or(font);
    let collection_file = p.opt_str("destination")?.map(std::path::PathBuf::from).filter(|d| collection_extension(d).is_some());
    let collection = collection_file.is_some() || p.bool_or("collection", false)?;
    sel.output.check(!sel.formats.variable.is_empty(), !sel.formats.masters.is_empty(), collection)?;
    if sel.output.wants_tables() && matches!(req.dest, Dest::File(_)) {
        return Err(p.bad("`tables` writes raw table files beside the fonts: give a folder as `destination`"));
    }
    let packs_variable = !sel.formats.variable.is_empty() && sel.formats.statics.is_empty();
    if collection && (!sel.formats.masters.is_empty() || !(sel.formats.variable.is_empty() || packs_variable)) {
        return Err(p.bad("a collection packs static fonts or variable fonts: leave the other formats out of `formats`"));
    }
    if collection && sel.features.has_debug_file() {
        return Err(p.bad("`features.debugFile` is written by a build of separate font files: leave out `collection` or the debug file"));
    }
    if super::compile_layout::requested(&p)?.is_some() {
        if prepared.is_some() {
            return Err(p.bad("`interpolateBinaryLayout` takes the layout of instances from compiled masters, and a project compile builds one font: leave out one of them"));
        }
        if collection {
            return Err(p.bad("`interpolateBinaryLayout` writes each instance as its own font file: leave out `collection`"));
        }
    }
    let mut layout_flavours = req.flavours.clone();
    if !layout_flavours.contains(&Flavour::TrueType) && jobs.iter().any(|j| crate::export_steps::saves_as_truetype(font, j)) {
        layout_flavours.push(Flavour::TrueType);
    }
    let layouts = super::compile_layout::Layouts::read(&p, doc.path.as_deref(), &doc.font, &jobs, &layout_flavours)?;
    if layouts.as_ref().is_some_and(|l| l.unused) {
        report.warnings.push("`interpolateBinaryLayout` changes nothing: no instance is built, and masters keep their own layout".into());
    }
    let makes_static = super::export_split::Makes::Static(&jobs);
    let parts = if !jobs.is_empty() || !sel.formats.variable.is_empty() {
        let own = glyphcraft_compile::var::with_subspace_settings(font)?;
        let settings = glyphcraft_compile::var::variable_targets(own.as_ref().unwrap_or(font));
        let mut makes = vec![makes_static];
        if !sel.formats.variable.is_empty() {
            makes.push(super::export_split::Makes::Variable(&settings));
        }
        super::export_split::parts(&p, font, &data, &doc.title, &makes)?
    } else {
        None
    };
    if let Some(parts) = &parts {
        if matches!(req.dest, Dest::File(_)) && !collection {
            let count = parts.len();
            return Err(
                p.bad(format!("`destination` is one file, but the font has too many glyphs for one and is split into {count}: give a folder"))
            );
        }
        if sel.output.wants_tables() || layouts.is_some() || !sel.formats.masters.is_empty() {
            return Err(
                p.bad("the font has too many glyphs for one file and is split: leave out `tables`, `interpolateBinaryLayout` and the masters")
            );
        }
        parts.check(&p)?;
    }
    if collection && staged.is_some() {
        return Err(p.bad("a collection is written on its own: leave out `collection`"));
    }
    if collection {
        let mut result = if packs_variable {
            if parts.is_some() {
                return Err(p.bad("the variable font has too many glyphs for one file and is split: leave out `collection`, and pack its files with collection.pack"));
            }
            compile_variable_collection(s, &p, font, &sel, req, collection_file, report)?
        } else {
            compile_collection(s, &p, font, parts.as_ref(), &jobs, req, collection_file, report)?
        };
        if sel.output.quiet() {
            without_warnings(&mut result);
        }
        return Ok(result);
    }
    let mut picks = if sel.formats.variable.is_empty() {
        Vec::new()
    } else {
        let picks = select::variable_picks(&p, font, &mut report.warnings)?;
        check_total(&req, jobs.len(), picks.len().saturating_mul(sel.formats.variable.len()))?;
        picks
    };
    let mut own = None;
    let sink: &mut Sink = match staged {
        Some(staged) => staged,
        None => own.insert(Sink::new(&req.dest, false, s.export_outside())?),
    };
    // The raw tables of each static font and what the byte rewrite reported, kept for after the
    // build: the rewrite step only sees the bytes.
    let raw = std::cell::RefCell::new((Vec::<super::compile_outlines::RawTables>::new(), Vec::<String>::new()));
    let relayout = |job: &Job, flavour: Flavour, bytes: Vec<u8>| -> Result<Vec<u8>> {
        let bytes = match &layouts {
            Some(layouts) => layouts.replace(&p, job, flavour, bytes)?,
            None => bytes,
        };
        let mut notes = Vec::new();
        let bytes =
            if sel.formats.cff2 && flavour == Flavour::Cff { super::compile_masters::to_cff2(&bytes, &req.options, &mut notes)? } else { bytes };
        let (bytes, tables) = sel.output.rewrite(bytes, &mut notes)?;
        let mut kept = raw.borrow_mut();
        // A font compiled for plain and for web containers comes here twice.
        notes.retain(|n| !kept.1.contains(n));
        kept.1.append(&mut notes);
        // Two jobs can share a label (an instance and a master, or instances of two families).
        if !tables.is_empty() && !kept.0.iter().any(|(of, f, _)| of == job && *f == flavour) {
            kept.0.push((job.clone(), flavour, tables));
        }
        Ok(bytes)
    };
    let rewrite: Option<Rewrite<'_>> = if layouts.is_some() || sel.formats.cff2 || sel.output.rewrites() { Some(&relayout) } else { None };
    let glyph_data = data.clone();
    let count = parts.as_ref().map_or(1, super::export_split::Parts::len);
    check_total(&req, jobs.len().saturating_mul(count), picks.len().saturating_mul(sel.formats.variable.len()).saturating_mul(count))?;
    // The family name of each static font of a split font.
    let mut families: Vec<String> = Vec::new();
    if !jobs.is_empty() {
        for at in 0..count {
            let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
            let font = part.as_ref().unwrap_or(font);
            build_with(font, FontSource::of(doc), data.clone(), &jobs, &req, sink, &mut report, rewrite, None)?;
            if let Some(parts) = &parts {
                families.resize(report.fonts.len(), parts.name(at).to_owned());
            }
        }
    }
    let (raw_tables, mut rewrite_notes) = raw.take();
    report.warnings.append(&mut rewrite_notes);
    let mut table_files = Vec::new();
    for (job, flavour, tables) in raw_tables {
        let Some(font_out) = report.fonts.iter().find(|f| f.job == job && f.flavour == flavour) else { continue };
        let Some(first) = font_out.files.first() else { continue };
        let name = first.name.clone();
        for (tag, bytes) in tables {
            let file = sink.put(super::compile_outlines::raw_name(&name, &tag), Container::Plain, bytes, &mut report.warnings)?;
            let mut v = json!({ "font": name, "table": super::compile_outlines::tag_text(&tag), "name": file.name, "bytes": file.bytes });
            if let (Some(path), Value::Object(m)) = (&file.path, &mut v) {
                m.insert("path".into(), json!(path.to_string_lossy()));
            }
            table_files.push(v);
        }
    }
    let mut fonts = report.fonts_json(false);
    for (font, family) in fonts.iter_mut().zip(families) {
        if let Some(font) = font.as_object_mut() {
            font.insert("family".into(), json!(family));
        }
    }
    if sel.formats.cff2 {
        super::compile_masters::name_cff2(&mut fonts);
    }
    if let Some(parts) = parts.as_ref().filter(|_| !sel.formats.variable.is_empty()) {
        let build = select::VariableBuild { optimize_deltas: optimize_deltas(&p)?, output: &sel.output, data: &glyph_data };
        for at in 0..count {
            let font = parts.font(at)?;
            let mut picks = select::variable_picks(&p, &font, &mut Vec::new())?;
            select::name_by_postscript(&font, req.naming, &mut picks, &fonts)?;
            font.check()?;
            let linked = crate::export_steps::linked(&font, doc.path.as_deref(), &glyph_data, &mut report.warnings)?;
            let before = fonts.len();
            select::build_variable(&linked, &picks, &sel.formats.variable, &req, &build, sink, &mut report, &mut fonts, &mut table_files)?;
            for font in fonts.iter_mut().skip(before).filter_map(Value::as_object_mut) {
                font.insert("family".into(), json!(parts.name(at)));
            }
        }
        picks.clear();
    }
    select::name_by_postscript(font, req.naming, &mut picks, &fonts)?;
    if !picks.is_empty() || !sel.formats.masters.is_empty() {
        font.check()?;
        let linked = crate::export_steps::linked(font, doc.path.as_deref(), &glyph_data, &mut report.warnings)?;
        if !picks.is_empty() {
            let build = select::VariableBuild { optimize_deltas: optimize_deltas(&p)?, output: &sel.output, data: &glyph_data };
            select::build_variable(&linked, &picks, &sel.formats.variable, &req, &build, sink, &mut report, &mut fonts, &mut table_files)?;
        }
        super::compile_masters::build(&linked, &doc.title, &sel.formats.masters, &req, sink, &mut report, &mut fonts)?;
    }
    if let Some(parts) = &parts {
        report.warnings.retain(|warning| !super::export_split::of_one_file(warning));
        report.warnings.extend(parts.warnings(&glyph_data));
        let (mut warned, mut left) = (std::collections::HashSet::new(), Vec::new());
        report.warnings.retain(|warning| warned.insert(warning.clone()));
        for warnings in fonts.iter_mut().filter_map(|font| font.get_mut("warnings")?.as_array_mut()) {
            warnings.retain(|warning| !warning.as_str().is_some_and(super::export_split::of_one_file));
        }
        // Each file skips the same fonts.
        for entry in report.skipped.drain(..) {
            if !left.contains(&entry) {
                left.push(entry);
            }
        }
        report.skipped = left;
    }
    let files: usize = fonts.iter().filter_map(|f| f.get("files").and_then(Value::as_array)).map(Vec::len).sum();
    if matches!(req.dest, Dest::File(_)) && files > 1 {
        return Err(p.bad(format!("`destination` is one file, but {} fonts were built: give a folder", fonts.len())));
    }
    // The other profiles of an export still write their files; one that writes none at all fails as a whole.
    let left_to_caller = own.is_none() && report.skipped.iter().any(|entry| entry.get("error").and_then(Value::as_bool) == Some(true));
    if fonts.is_empty() && !left_to_caller {
        return Err(nothing_built(&report));
    }
    if let Some(own) = own {
        own.commit()?;
    }
    let mut warnings = report.warnings;
    // The fonts are in place; a debug file that cannot be written is reported, not undone.
    if let Err(e) = sel.features.write_debug(report.feature_code.as_deref()) {
        warnings.push(format!("the debug feature file was not written: {e}"));
    }
    let mut result = json!({ "fonts": fonts, "skipped": report.skipped, "warnings": warnings });
    if sel.output.quiet() {
        without_warnings(&mut result);
    }
    if sel.output.wants_tables()
        && let Value::Object(m) = &mut result
    {
        m.insert("tables".into(), Value::Array(table_files));
    }
    Ok(result)
}

/// Empties the warnings of a compile's result, the run's and each font's (`warnings: "none"`).
fn without_warnings(result: &mut Value) {
    fn clear(of: &mut Value) {
        if let Some(Value::Array(list)) = of.get_mut("warnings") {
            list.clear();
        }
    }
    clear(result);
    if let Some(Value::Array(fonts)) = result.get_mut("fonts") {
        fonts.iter_mut().for_each(clear);
    }
}

// ---------- collections ----------

/// The collection extension of `path` (`ttc`, `otc`), lower case.
fn collection_extension(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    ["ttc", "otc"].into_iter().find(|e| *e == ext)
}

/// The extension of a collection of `flavour` fonts.
fn collection_ext(flavour: Flavour) -> &'static str {
    match flavour {
        Flavour::TrueType => "ttc",
        Flavour::Cff => "otc",
    }
}

/// `title` as a file name stem: characters a file name cannot hold dropped, `fonts` when nothing
/// is left.
fn collection_stem(title: &str) -> String {
    let stem: String =
        title.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).take(MAX_STEM).collect();
    let stem = stem.trim().trim_start_matches('.').to_string();
    if stem.is_empty() { "fonts".into() } else { stem }
}

/// `font.compile` with `collection` (or a `.ttc`/`.otc` destination): one format at a time, its
/// fonts are built in memory (at most [`MAX_COLLECTION_BYTES`]) and packed into one collection
/// that stores identical tables once (`ttc.export`, `compile.collectionSharing`), written like
/// any built file. The head tables share one timestamp, so they differ only where the fonts do.
#[allow(clippy::too_many_arguments)]
fn compile_collection(
    s: &Session,
    p: &Params,
    font: &Font,
    parts: Option<&super::export_split::Parts<'_>>,
    jobs: &[Job],
    req: Request,
    file: Option<std::path::PathBuf>,
    mut report: Report,
) -> Result<Value> {
    if req.containers != [Container::Plain] {
        return Err(p.bad("a collection is written as a plain font file: leave out `containers` or give [\"plain\"]"));
    }
    // A collection to a file destination with a font extension (`collection: true`) is checked
    // as a .ttc or .otc destination is.
    let file = file.or_else(|| match &req.dest {
        Dest::File(path) => Some(path.clone()),
        _ => None,
    });
    if let Some(path) = &file {
        if collection_extension(path).is_none() {
            return Err(p.bad("a collection is written to a .ttc (TrueType) or .otc (CFF) file: give such a file or a folder as `destination`"));
        }
        if req.flavours.len() > 1 {
            return Err(p.bad("`destination` is one collection file, but this export builds two formats: give a folder"));
        }
        if collection_extension(path) == Some("otc") && req.flavours.contains(&Flavour::TrueType) {
            return Err(p.bad("`destination` ends in .otc, which holds CFF fonts; TrueType fonts go into a .ttc file"));
        }
    }
    let doc = s.doc()?;
    let dest = match &file {
        Some(path) => Dest::File(path.clone()),
        None => req.dest.clone(),
    };
    let mut sink = Sink::new(&dest, false, s.export_outside())?;
    let mut collections = Vec::new();
    for (pass, &flavour) in req.flavours.iter().enumerate() {
        let built = Request {
            flavours: vec![flavour],
            containers: vec![Container::Plain],
            options: req.options.clone(),
            dest: Dest::Memory,
            first_only: false,
            autohinter: req.autohinter.clone(),
            naming: req.naming,
            instance_outputs: false,
            strict: req.strict,
        };
        let mut memory = Sink::Memory { bytes: 0, keep: true, limit: MAX_COLLECTION_BYTES };
        let mut part = Report::default();
        // `glyphData` has merged its files into the request's glyph data.
        let data = match &req.options.glyph_data.0 {
            Some(data) => data.clone(),
            None => s.glyph_data()?,
        };
        for at in 0..parts.map_or(1, super::export_split::Parts::len) {
            let own = parts.map(|parts| parts.font(at)).transpose()?;
            build(own.as_ref().unwrap_or(font), FontSource::of(doc), data.clone(), jobs, &built, &mut memory, &mut part)?;
        }
        if parts.is_some() {
            part.warnings.retain(|warning| !super::export_split::of_one_file(warning));
        }
        // The collection is one file, and it would hold the font that is left out.
        if let Some(entry) = part.skipped.iter().find(|entry| shares_a_code(entry)) {
            return Err(super::export_check::nothing_built(std::slice::from_ref(entry)));
        }
        // Each pass prepares the same instances: what they report is kept once.
        for skipped in part.skipped {
            if !report.skipped.contains(&skipped) {
                report.skipped.push(skipped);
            }
        }
        for warning in part.warnings {
            if pass == 0 || !report.warnings.contains(&warning) {
                report.warnings.push(warning);
            }
        }
        let (packed, count) = {
            let members = part
                .fonts
                .iter()
                .filter_map(|f| f.files.first().and_then(|file| file.data.as_deref()))
                .map(|bytes| glyphcraft_tables::read(bytes, 0))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if members.is_empty() {
                continue;
            }
            (glyphcraft_tables::collection::pack(&members, &glyphcraft_tables::collection::PackOptions::default())?, members.len())
        };
        for f in &mut part.fonts {
            f.files.clear();
        }
        report.fonts.append(&mut part.fonts);
        let name = match &dest {
            Dest::File(path) => path.file_name().map_or_else(|| "collection".into(), |n| n.to_string_lossy().into_owned()),
            _ => format!("{}.{}", collection_stem(&doc.title), collection_ext(flavour)),
        };
        let out = sink.put(name, Container::Plain, packed, &mut report.warnings)?;
        let mut entry = json!({ "name": out.name, "format": format_name(flavour), "fonts": count, "bytes": out.bytes });
        if let (Some(path), Value::Object(m)) = (&out.path, &mut entry) {
            m.insert("path".into(), json!(path.to_string_lossy()));
        }
        collections.push(entry);
    }
    if report.fonts.is_empty() {
        return Err(nothing_built(&report));
    }
    sink.commit()?;
    Ok(json!({ "fonts": report.fonts_json(false), "collections": collections, "skipped": report.skipped, "warnings": report.warnings }))
}

/// The variable fonts of `font`, packed into one collection per variable format.
fn compile_variable_collection(
    s: &Session,
    p: &Params,
    font: &Font,
    sel: &Selection,
    req: Request,
    file: Option<std::path::PathBuf>,
    mut report: Report,
) -> Result<Value> {
    use super::compile_select as select;
    if req.containers != [Container::Plain] {
        return Err(p.bad("a collection is written as a plain font file: leave out `containers` or give [\"plain\"]"));
    }
    // A file destination with a font extension (`collection: true`) is checked as a .ttc or .otc one is.
    let file = file.or_else(|| match &req.dest {
        Dest::File(path) => Some(path.clone()),
        _ => None,
    });
    if let Some(path) = &file {
        if collection_extension(path).is_none() {
            return Err(p.bad("a collection is written to a .ttc (TrueType) or .otc (CFF) file: give such a file or a folder as `destination`"));
        }
        if sel.formats.variable.len() > 1 {
            return Err(p.bad("`destination` is one collection file, but this export builds two formats: give a folder"));
        }
        if collection_extension(path) == Some("otc") && sel.formats.variable.contains(&glyphcraft_compile::var::VarFlavour::TrueType) {
            return Err(p.bad("`destination` ends in .otc, which holds CFF fonts; TrueType fonts go into a .ttc file"));
        }
    }
    let doc = s.doc()?;
    let data = match &req.options.glyph_data.0 {
        Some(data) => data.clone(),
        None => s.glyph_data()?,
    };
    let mut picks = select::variable_picks(p, font, &mut report.warnings)?;
    select::name_by_postscript(font, req.naming, &mut picks, &[])?;
    check_total(&req, 0, picks.len().saturating_mul(sel.formats.variable.len()))?;
    font.check()?;
    let linked = crate::export_steps::linked(font, doc.path.as_deref(), &data, &mut report.warnings)?;
    let build = select::VariableBuild { optimize_deltas: optimize_deltas(p)?, output: &sel.output, data: &data };
    let mut fonts = Vec::new();
    let packed = select::pack_variable(&linked, &picks, &sel.formats.variable, &req, &build, &mut report, &mut fonts)?;
    if packed.is_empty() {
        return Err(nothing_built(&report));
    }
    let dest = match &file {
        Some(path) => Dest::File(path.clone()),
        None => req.dest.clone(),
    };
    let mut sink = Sink::new(&dest, false, s.export_outside())?;
    let mut collections = Vec::with_capacity(packed.len());
    for (flavour, bytes, count) in packed {
        let name = match &dest {
            Dest::File(path) => path.file_name().map_or_else(|| "collection".into(), |n| n.to_string_lossy().into_owned()),
            _ => format!("{}.{}", collection_stem(&doc.title), collection_ext(select::Formats::file_flavour(flavour))),
        };
        let out = sink.put(name, Container::Plain, bytes, &mut report.warnings)?;
        let mut entry = json!({ "name": out.name, "format": select::Formats::variable_name(flavour), "fonts": count, "bytes": out.bytes });
        if let (Some(path), Value::Object(m)) = (&out.path, &mut entry) {
            m.insert("path".into(), json!(path.to_string_lossy()));
        }
        collections.push(entry);
    }
    sink.commit()?;
    Ok(json!({ "fonts": fonts, "collections": collections, "skipped": report.skipped, "warnings": report.warnings }))
}

/// The variable fonts an export of `font` builds: `settings`, each once, or all of them.
pub(super) fn picked_settings(p: &Params, font: &Font) -> Result<Vec<Option<usize>>> {
    let own = glyphcraft_compile::var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let targets = glyphcraft_compile::var::variable_targets(font);
    let picked: Vec<Option<usize>> = match p.opt_strings("settings")? {
        None => targets,
        Some(names) => {
            let mut out = Vec::with_capacity(names.len());
            for name in names {
                let found = targets.iter().copied().find(|t| t.and_then(|i| font.instances.get(i)).is_some_and(|i| i.name == name));
                let found =
                    found.ok_or_else(|| p.bad(format!("`settings` names \"{name}\", which is not a variable font setting the font exports")))?;
                if !out.contains(&found) {
                    out.push(found);
                }
            }
            out
        }
    };
    if picked.is_empty() {
        return Err(p.bad(match p.get("settings") {
            Some(names) if !names.is_null() => "`settings` names no variable font setting",
            _ => "every variable font setting of the font is switched off: switch on Export This Font in Font Info › Exports",
        }));
    }
    Ok(picked)
}

fn export_variable(s: &mut Session, p: &Value) -> Result<Value> {
    variable_fonts(s, p, None)
}

/// `file.exportVariable`; `together` as in [`super::compile_export::static_fonts`].
pub(super) fn variable_fonts(s: &mut Session, p: &Value, mut together: Option<&mut super::export_fonts::Together>) -> Result<Value> {
    use glyphcraft_compile::var::{self, VarFlavour, VariableOptions};
    let p = Params::new("file.exportVariable", p)?;
    let dest = Dest::read(&p)?;
    let containers = containers(&p, "containers", &dest)?;
    let flavour = match p.opt_str("outlines")? {
        None | Some("truetype") => VarFlavour::TrueType,
        Some("cff2") => VarFlavour::Cff2,
        Some(other) => return Err(p.bad(format!("`outlines` is \"truetype\" or \"cff2\", got \"{other}\""))),
    };
    let file_flavour = if flavour == VarFlavour::Cff2 { Flavour::Cff } else { Flavour::TrueType };
    match (flavour, dest.extension()) {
        (VarFlavour::TrueType, Some("otf")) => {
            return Err(p.bad("TrueType variable fonts are .ttf files: give a .ttf, .woff or .woff2 file, a folder, or `outlines: \"cff2\"`"));
        }
        (VarFlavour::Cff2, Some("ttf")) => return Err(p.bad("CFF2 variable fonts are .otf files: give a .otf, .woff or .woff2 file, or a folder")),
        _ => {}
    }
    check_file_destination(&p, &dest, &[file_flavour], &containers)?;
    let optimize_deltas = if p.get("optimizeDeltas").is_some_and(|v| !v.is_null()) { Some(p.bool_or("optimizeDeltas", true)?) } else { None };
    let mut options = Options {
        glyph_data: DataRef(Some(s.glyph_data()?)),
        assets: AssetsRef(Some(s.assets())),
        timestamp: timestamp(&p)?,
        version_stamp: p.bool_or("versionStamp", true)?,
        hinting: glyphcraft_compile::HintingOptions { autohint: p.bool_or("autohint", false)?, strip: false },
        ..Options::default()
    };
    let outside = s.export_outside();
    let doc = s.doc()?;
    source_includes(&mut options, doc.path.as_deref(), doc.changed_includes());
    let chosen = super::compile_export::subset(&p, &doc.font)?;
    let font = chosen.as_ref().unwrap_or(&doc.font);
    let own = var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let picked = picked_settings(&p, font)?;
    let glyph_data = match &options.glyph_data.0 {
        Some(data) => data.clone(),
        None => s.glyph_data()?,
    };
    let file_flavours = [file_flavour];
    let parts = super::export_split::parts(&p, font, &glyph_data, &doc.title, &[super::export_split::Makes::Variable(&picked)])?;
    let count = parts.as_ref().map_or(1, super::export_split::Parts::len);
    let mut subject = super::export_check::subject(
        s,
        doc,
        super::export_check::Build::Variable { settings: &picked, dest: &dest, flavours: &file_flavours, containers: &containers },
    )?;
    if let Some(chosen) = &chosen {
        subject.font = chosen;
    }
    let subjects = [subject];
    super::export_check::refuse_names(&subjects)?;
    if matches!(dest, Dest::File(_)) && picked.len() > 1 {
        return Err(
            p.bad(format!("`destination` is one file, but the font has {} variable font settings: give a folder or name one setting", picked.len()))
        );
    }
    let mut warnings = Vec::new();
    if let Some(parts) = &parts {
        if matches!(dest, Dest::File(_)) {
            return Err(
                p.bad(format!("`destination` is one file, but the font has too many glyphs for one and is split into {count}: give a folder"))
            );
        }
        parts.check(&p)?;
    }
    let var_options = VariableOptions { flavour, optimize_deltas };
    let outlines = if flavour == VarFlavour::Cff2 { "cff2" } else { "truetype" };
    let kept = super::export_settings::ran_with(
        &p,
        super::export_settings::Tab::Variable,
        outlines,
        &containers,
        &[("autohint", options.hinting.autohint)],
        &dest,
    )?;
    let install = super::test_install::request(s, &p, &containers)?;
    let installs = install.is_some() || together.as_ref().is_some_and(|together| together.installs);
    let mut to_install = Vec::new();
    let mut own_sink = None;
    let sink = match together.as_mut() {
        Some(together) => &mut together.sink,
        None => own_sink.insert(Sink::new(&dest, true, outside)?),
    };
    let mut fonts = Vec::with_capacity(picked.len());
    let mut skipped = Vec::new();
    let mut folds = crate::astray::Folds::default();
    for at in 0..count {
        let part = parts.as_ref().map(|parts| parts.font(at)).transpose()?;
        let family = parts.as_ref().map(|parts| parts.name(at));
        let font = part.as_ref().unwrap_or(font);
        let linked = crate::export_steps::linked(font, doc.path.as_deref(), &glyph_data, &mut warnings)?;
        let variants = super::export_palettes::asked(&p, &linked, &doc.title, &mut warnings)?;
        if !variants.is_empty() && matches!(dest, Dest::File(_)) {
            return Err(p.bad("`destination` is one file, but `eachPalette` writes several: give a folder"));
        }
        work::plan(picked.len().saturating_mul(variants.len().saturating_add(1)).saturating_mul(containers.len()));
        let every: &Font = &linked;
        let palette_fonts = variants.iter().map(|one| (Some(one.palette.as_str()), &one.font));
        for (palette, linked) in std::iter::once((None, every)).chain(palette_fonts) {
            let listed = skipped.len();
            for &setting in &picked {
                work::check()?;
                let asked = &containers;
                let containers = crate::export_steps::setting_containers(linked, setting, asked, &mut warnings);
                if matches!(dest, Dest::File(_)) && containers != *asked {
                    return Err(p.bad(
                        "`destination` is one file, but the setting's Webfont Formats parameter asks for other files than that one: give a folder",
                    ));
                }
                let label = setting.and_then(|i| font.instances.get(i)).map_or_else(|| "default".to_string(), |i| i.name.clone());
                let named = var::names::variable_names(linked, setting).map_err(|e| super::export_check::refusal(&subjects, Some(e.into())))?;
                let mut stem = named.file_stem;
                let names = containers.iter().map(|c| format!("{stem}.{}", c.extension(file_flavour)));
                let folder = match variable_folder(linked, setting, &dest, sink, names) {
                    Ok(folder) => folder,
                    Err(reason) => {
                        skipped.push(skip_variable(&label, &reason));
                        continue;
                    }
                };
                let named = |c: Container| {
                    let name = format!("{stem}.{}", c.extension(file_flavour));
                    folder.as_deref().map_or_else(|| name.clone(), |folder| crate::export_steps::in_folder(folder, &name))
                };
                if let Some(entry) = skip_refused(linked, setting, &options, &label, containers.iter().map(|&c| (named(c), c))) {
                    skipped.push(entry);
                    continue;
                }
                folds.add_variable(linked, setting);
                let ctx = crate::export_steps::StepContext { data: &glyph_data };
                let filtered = crate::export_steps::prepare_variable(linked, setting, &[], &ctx, &mut warnings)?;
                let extras = web_extras(linked, &woff_metadata::variable_params(&filtered, setting), &containers, &mut warnings);
                let mut built = ByContainer::new(glyphcraft_compile::export_params::may_differ_by_container(&filtered));
                let mut files = Vec::with_capacity(containers.len());
                for &container in &containers {
                    let font = built.get(container, |web_container| {
                        let v = var::compile_variable(&filtered, setting, &Options { web_container, ..options.clone() }, &var_options)
                            .map_err(|e| super::export_check::refusal(&subjects, Some(e.into())))?;
                        stem = v.file_stem;
                        Ok(v.compiled)
                    })?;
                    let data = container.wrap(&font.bytes, &extras)?;
                    let name = format!("{stem}.{}", container.extension(file_flavour));
                    let name = match &folder {
                        Some(folder) => crate::export_steps::in_folder(folder, &name),
                        None => name,
                    };
                    files.push(sink.put_placed(name, container, data, &mut warnings)?);
                }
                let Some((compiled, mut notes)) = built.finish() else { continue };
                if family.is_some() {
                    notes.retain(|note| !super::export_split::of_one_file(note));
                }
                if installs {
                    to_install.extend(files.iter().filter(|f| f.container == Container::Plain).map(|f| super::test_install::Built {
                        name: f.name.clone(),
                        path: f.path.clone(),
                        data: f.data.clone(),
                    }));
                }
                let made = files.len();
                let files: Vec<Value> = files
                    .iter()
                    .map(|file| {
                        let mut v = json!({ "name": file.name, "container": file.container.name(), "bytes": file.bytes });
                        if let Value::Object(m) = &mut v {
                            match (&file.path, &file.data) {
                                (Some(path), _) => m.insert("path".into(), json!(path.to_string_lossy())),
                                (None, Some(data)) if !installs => {
                                    m.insert("dataBase64".into(), json!(base64::engine::general_purpose::STANDARD.encode(data)))
                                }
                                _ => None,
                            };
                        }
                        v
                    })
                    .collect();
                let mut entry = json!({
                    "setting": label, "fileName": stem, "glyphs": compiled.glyph_order.len(),
                    "warnings": notes, "files": files,
                });
                for (key, name) in [("family", family), ("palette", palette)] {
                    if let Some((entry, name)) = entry.as_object_mut().zip(name) {
                        entry.insert(key.into(), json!(name));
                    }
                }
                fonts.push(entry);
                work::advance(made, &stem);
            }
            // What a palette's fonts and the further files skip, the first fonts have skipped and listed.
            if palette.is_some() || at > 0 {
                skipped.truncate(listed);
            }
        }
    }
    if fonts.is_empty() {
        return Err(super::export_check::nothing_written(&subjects, &skipped));
    }
    if let Some(parts) = &parts {
        warnings.retain(|warning| !super::export_split::of_one_file(warning));
        warnings.extend(parts.warnings(&glyph_data));
        let mut seen = std::collections::HashSet::new();
        warnings.retain(|warning| seen.insert(warning.clone()));
    }
    folds.before(&mut warnings);
    work::check()?;
    if let Some(own) = own_sink {
        own.commit()?;
        // As file.exportStatic: fonts asked for in memory do not set up the person's next export.
        if !matches!(dest, Dest::Memory)
            && let Some(warning) = super::export_settings::remember(s, super::export_settings::Tab::Variable, kept)
        {
            warnings.push(warning);
        }
    } else if let Some(together) = together {
        together.kept.push((super::export_settings::Tab::Variable, kept));
        together.install.append(&mut to_install);
    }
    let installed = match &install {
        Some(install) => Some(install.finish(to_install, &dest, &mut warnings)?),
        None => None,
    };
    let mut result = json!({ "fonts": fonts, "skipped": skipped, "warnings": warnings });
    if let (Some(installed), Value::Object(m)) = (installed, &mut result) {
        m.insert("installed".into(), json!(installed));
    }
    Ok(result)
}

/// The files of a font of `font` that is not built, by the names they would have. The name of an instance comes from it and
/// the origin master, not from the outlines between the masters, so it is read with the instance at that master: it may
/// be one that cannot be interpolated. `None` where the font does not give the names.
pub(super) fn unbuilt_files(font: &Font, job: &Job, req: &Request, source: &str) -> Option<Vec<Value>> {
    let mut font = font.clone();
    if let Target::Instance(index) = job.target {
        let origin = glyphcraft_model::axes::origin(&font).or(font.masters.first())?.location.clone();
        Arc::make_mut(&mut font.instances).get_mut(index)?.location = origin;
    }
    let font = &font;
    let resolved = glyphcraft_compile::drawing::resolve(font, &job.target).ok()?;
    let stem = stem(font, &job.target, &resolved, &req.options, source, req.naming);
    let folder = crate::export_steps::export_folder(&resolved, &req.options).ok()?;
    let (flavours, containers) = req.outputs(font, job, &mut Vec::new()).ok()?;
    let name = |flavour: Flavour, container: Container| req.placed(folder.as_deref(), req.file_name(job, &stem, flavour, container));
    let files = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| (f, c)));
    Some(files.map(|(f, c)| json!({ "name": name(f, c), "container": c.name() })).collect())
}

fn compile_plan(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.compilePlan", p)?;
    let (jobs, mut req, sel) = compile_request(s, &p)?;
    super::compile_cid::read(&p, &mut req.options)?;
    const SECTIONS: [&str; 6] = ["outputs", "glyphOrder", "productionNames", "tables", "features", "instances"];
    let sections: Vec<&str> = match p.opt_strings("sections")? {
        None => SECTIONS.to_vec(),
        Some(list) => {
            if let Some(other) = list.iter().find(|n| !SECTIONS.contains(*n)) {
                return Err(p.bad(format!("`sections` holds {}, got \"{other}\"", SECTIONS.join(", "))));
            }
            list
        }
    };
    let want = |name: &str| sections.contains(&name);
    let data = match &req.options.glyph_data.0 {
        Some(data) => data.clone(),
        None => s.glyph_data()?,
    };
    let doc = s.doc()?;
    let mut warnings: Vec<String> = Vec::new();
    // A project compile builds the font its preparation makes, as `font.compile` does.
    let project_font = match super::compile_project::read(&p, doc.path.as_deref())? {
        Some((mut project, notes)) => {
            project.truetype = sel.formats.statics == [Flavour::TrueType] && sel.formats.variable.is_empty();
            warnings.extend(notes);
            let mut prepared = super::compile_project::prepare(&p, &project, &doc.font, &mut req.options)?;
            warnings.append(&mut prepared.warnings);
            Some(prepared.font)
        }
        None => None,
    };
    let (font, source) = (project_font.as_ref().unwrap_or(&doc.font), doc.title.as_str());
    let renamed = super::compile_select::renamed(font, sel.family.as_deref());
    let font = renamed.as_ref().unwrap_or(font);
    let featured = sel.features.font(font, &mut warnings);
    let font = featured.as_ref().unwrap_or(font);
    let shaped = sel.output.font(&p, font, &mut warnings)?;
    let font = shaped.as_ref().unwrap_or(font);
    font.check()?;
    let linked = crate::export_steps::linked(font, doc.path.as_deref(), &data, &mut warnings)?;
    let plain = glyphcraft_model::alternates::in_plain_form(&linked);
    let filtered = glyphcraft_compile::source_filters::apply(plain.as_ref().unwrap_or(&linked), &mut warnings)?;
    let font: &Font = &filtered;
    let ctx = crate::export_steps::StepContext { data: &data };
    // Tells the fonts the build would skip for where their Export Folder leads. The fonts of a
    // collection are packed in memory, and the web has no folder.
    let in_memory = cfg!(target_arch = "wasm32") || p.bool_or("collection", false)?;
    let sink = Sink::new(if in_memory { &Dest::Memory } else { &req.dest }, false, s.export_outside())?;
    let (mut outputs, mut instances, mut skipped) = (Vec::new(), Vec::new(), sel.skipped.clone());
    let prepared = glyphcraft_compile::prepare_source(font, &mut warnings);
    let mut glyph_order: Option<Vec<String>> = None;
    let mut production_names: Option<Map<String, Value>> = None;
    work::plan(jobs.len());
    let whole = font;
    for job in &jobs {
        work::check()?;
        work::advance(1, &job.label);
        // Propagation reads the job's source as stored; the drawing reads it prepared.
        let crate::export_steps::JobFonts { source: job_source, drawn } =
            match crate::export_steps::job_fonts(whole, &prepared, job, &req.options, &ctx, &mut warnings)? {
                Ok(fonts) => fonts,
                Err(e) => {
                    if req.strict && is_incompatible(&e) {
                        return Err(e.into());
                    }
                    let mut entry = skip(job, &format!("it cannot be interpolated: {e}"));
                    if let (Some(files), Some(entry)) = (unbuilt_files(&prepared, job, &req, source), entry.as_object_mut()) {
                        entry.insert("files".into(), json!(files));
                    }
                    skipped.push(entry);
                    continue;
                }
            };
        let font: &Font = &job_source;
        let resolved = glyphcraft_compile::drawing::resolve(&drawn, &job.target)?;
        let stem = stem(font, &job.target, &resolved, &req.options, source, req.naming);
        let folder = match crate::export_steps::export_folder(&resolved, &req.options) {
            Ok(folder) => folder,
            Err(e) => {
                skipped.push(skip(job, &e.to_string()));
                continue;
            }
        };
        let (flavours, containers) = match req.outputs(whole, job, &mut warnings) {
            Ok(outputs) => outputs,
            Err(reason) => {
                skipped.push(skip(job, &reason));
                continue;
            }
        };
        let names = |flavour: Flavour, container: Container| req.placed(folder.as_deref(), req.file_name(job, &stem, flavour, container));
        let files = flavours.iter().flat_map(|&f| containers.iter().map(move |&c| (f, c)));
        if let Some(reason) = sink.refusal(files.map(|(f, c)| names(f, c))) {
            skipped.push(skip(job, &reason));
            continue;
        }
        instances.push(json!({ "instance": job.label, "source": job.source, "master": resolved.master, "location": resolved.location }));
        for &flavour in &flavours {
            let plan_options = glyphcraft_compile::with_instance_feature_axes(&req.options, whole, &job.target);
            let plan = match glyphcraft_compile::plan::plan_resolved_from(font, resolved.clone(), flavour, &plan_options) {
                Ok(plan) => plan,
                Err(e) => {
                    let e = EngineError::from(e);
                    let Some(shared) = shared_codes(&e, font, &resolved, &plan_options) else { return Err(e) };
                    skipped.push(skip_shared(&job.label, job.source, &shared, containers.iter().map(|&c| (names(flavour, c), c))));
                    continue;
                }
            };
            let files: Vec<Value> = containers
                .iter()
                .map(|&c| {
                    let name = names(flavour, c);
                    match super::compile_select::plan_path(&req.dest, &name) {
                        Some(path) => json!({ "name": name, "container": c.name(), "path": path.to_string_lossy() }),
                        None => json!({ "name": name, "container": c.name() }),
                    }
                })
                .collect();
            let mut out = json!({
                "instance": job.label, "source": job.source, "format": format_name(flavour), "postscriptName": plan.postscript_name,
                "style": plan.style_name, "glyphs": plan.glyph_order.len(), "removeOverlap": req.options.remove_overlap, "files": files,
                "warnings": plan.warnings,
            });
            if let Value::Object(m) = &mut out {
                if want("tables") {
                    m.insert("tables".into(), json!(plan.tables));
                }
                if want("features") {
                    m.insert("features".into(), json!(plan.features));
                }
            }
            outputs.push(out);
            if glyph_order.is_none() {
                production_names = Some(
                    plan.glyph_order
                        .iter()
                        .zip(&plan.final_names)
                        .filter(|(source, written)| source != written)
                        .map(|(source, written)| (source.clone(), json!(written)))
                        .collect(),
                );
                glyph_order = Some(plan.glyph_order);
            }
        }
    }
    if sel.formats.cff2 {
        super::compile_masters::name_cff2(&mut outputs);
    }
    if !sel.formats.variable.is_empty() {
        let mut picks = super::compile_select::variable_picks(&p, font, &mut warnings)?;
        super::compile_select::name_by_postscript(font, req.naming, &mut picks, &outputs)?;
        outputs.extend(super::compile_select::plan_variable(font, &picks, &sel.formats.variable, &req, &sink, &mut warnings, &mut skipped)?);
    }
    outputs.extend(super::compile_masters::plan(font, source, &sel.formats.masters, &req, &mut skipped)?);
    if outputs.is_empty() {
        warnings.push("nothing would be built".into());
    } else if matches!(req.dest, Dest::File(_)) && outputs.len() > 1 {
        warnings.push(format!("`destination` is one file, but {} fonts would be built: font.compile refuses this", outputs.len()));
    }
    let mut result = Map::new();
    if want("outputs") || want("tables") || want("features") {
        result.insert("outputs".into(), Value::Array(outputs));
    }
    if want("glyphOrder") {
        result.insert("glyphOrder".into(), json!(glyph_order.unwrap_or_default()));
    }
    if want("productionNames") {
        result.insert("productionNames".into(), Value::Object(production_names.unwrap_or_default()));
    }
    if want("instances") {
        result.insert("instances".into(), Value::Array(instances));
    }
    result.insert("skipped".into(), Value::Array(skipped));
    result.insert("warnings".into(), json!(warnings));
    Ok(Value::Object(result))
}
