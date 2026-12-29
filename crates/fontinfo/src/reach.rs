//! Which exports read each parameter of the catalogue, and from which levels: what
//! `font.customParameters.effective` and `file.exportCheck` say about a parameter that does
//! nothing. Row: `fontInfo.customParameters.precedence`.
//!
//! An entry describes the code that reads the parameter, not what the parameter is for. When a
//! stage starts or stops reading a parameter, or reads it from another level, its entry here
//! changes with it. Where that code is:
//! - most parameters are read after the levels are merged (`glyphcraft_model::Font::resolve`):
//!   [`Use::Merged`];
//! - `engine/src/export_steps.rs`, `engine/src/linked.rs`, `compile/src/var`, `interp`,
//!   `hinting/src/settings.rs`, `color/src/palette.rs` and `spacing/src/link.rs` read some
//!   directly from the font, the master or the export: [`Use::First`] and [`Use::Every`];
//! - `compile::info` reads the names from the General fields: [`Use::Name`].

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::catalog::Scopes;
use crate::target::Scope;

/// How one kind of export uses a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Merged: the most specific level's value counts, by the rules of the model's resolution.
    Merged,
    /// Read at these levels only, the most specific one that sets it winning.
    First(Scopes),
    /// Read at these levels only, all of which count: none replaces another.
    Every(Scopes),
    /// A name. It is read from the General field of the same name, and from a parameter row only
    /// where that field is empty and the row has a spelling the compiler knows
    /// (`glyphcraft_compile::info::name_params`).
    Name,
    /// Not read by this export because its use is elsewhere: the text says where. Nothing to
    /// warn about.
    Elsewhere(&'static str),
    /// Read by nothing this export runs: the text says why.
    NoEffect(&'static str),
    /// No export does what the parameter asks for yet: the text says what is missing.
    Unsupported(&'static str),
}

impl Use {
    /// Whether this kind of export reads the parameter from `level`.
    pub fn reads(self, level: Scope) -> bool {
        match self {
            Use::Merged | Use::Name => true,
            Use::First(levels) | Use::Every(levels) => levels.allows(level),
            Use::Elsewhere(_) | Use::NoEffect(_) | Use::Unsupported(_) => false,
        }
    }
}

/// What the exports do with one parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    /// The font of a static instance, or of a master.
    pub static_font: Use,
    /// A variable font. Its most specific level is its variable font setting.
    pub variable_font: Use,
    /// When the parameter counts, for one that some files of these exports do not need.
    pub when: Option<&'static str>,
}

/// The same in every kind of export.
const fn both(usage: Use) -> Reach {
    split(usage, usage)
}

const fn split(static_font: Use, variable_font: Use) -> Reach {
    Reach { static_font, variable_font, when: None }
}

const fn when(reach: Reach, when: &'static str) -> Reach {
    Reach { static_font: reach.static_font, variable_font: reach.variable_font, when: Some(when) }
}

const FONT: Scopes = Scopes::FONT;
const MASTER: Scopes = Scopes::MASTER;
const EXPORT: Scopes = Scopes::INSTANCE;
const FONT_EXPORT: Scopes = Scopes::FONT.with(Scopes::INSTANCE);
const FONT_MASTER: Scopes = Scopes::FONT.with(Scopes::MASTER);
const EVERY_LEVEL: Scopes = FONT_MASTER.with(Scopes::INSTANCE);

const EDITOR: Use = Use::Elsewhere("only the editor reads it; it is not written to a font");
const SAVING: Use = Use::Elsewhere("it is read when the document is saved, not when a font is exported");
const VARIABLE_ONLY: Use = Use::NoEffect("only a variable font reads it");
const STATIC_ONLY: Use = Use::NoEffect("only a static font reads it");
const VARIABLE_NAMES: Use = Use::Elsewhere("it names this style in the font's variable fonts, not in its static font");
const STAT_VALUES: Use = Use::Elsewhere("the STAT table of the font's variable fonts reads it from each static export");
const NO_BITMAP_OR_SVG: Use = Use::NoEffect("a variable font is written without sbix and SVG tables");
const APPLE_LAYOUT: Use = Use::Unsupported("morx tables are not built from feature code");

const POSTSCRIPT: &str = "in a font with PostScript outlines";
const TRUETYPE: &str = "in a font with TrueType outlines";
const WEB: &str = "in a WOFF or WOFF2 file";

/// The catalogue's names by what the exports do with them, each name once.
const GROUPS: &[(&[&str], Reach)] = &[
    (
        &[
            "Add Class",
            "Add Feature",
            "Add Prefix",
            "codePageRanges",
            "Color Layers to COLR",
            "Color Palette for CPAL",
            "Compatible name Table",
            "Decompose Components",
            "Decompose Glyphs",
            "DisableAllAutomaticBehaviour",
            "Don't use Production Names",
            "Export COLR Table",
            "Export Glyphs",
            "Export Mac Name Table Entries",
            "Export OpenType",
            "Export vmtx Table",
            "fsType",
            "Has WWS Names",
            "hheaAscender",
            "hheaDescender",
            "hheaLineGap",
            "isFixedPitch",
            "italicAngle",
            "Keep Glyphs",
            "Keep Kerning in one Lookup",
            "MakeOTF Compatibility Mode", // brand-ok: the file-format key
            "meta Table",
            "Name Table Entry",
            "Optical Size",
            "panose",
            "Post Table Type",
            "Prevent Name ID",
            "Reencode Glyphs",
            "Remove Classes",
            "Remove Features",
            "Remove Glyphs",
            "Remove Prefixes",
            "Rename Glyphs",
            "Replace Class",
            "Replace Feature",
            "Replace Prefix",
            "strikeoutPosition",
            "strikeoutSize",
            "subscriptXOffset",
            "subscriptXSize",
            "subscriptYOffset",
            "subscriptYSize",
            "superscriptXOffset",
            "superscriptXSize",
            "superscriptYOffset",
            "superscriptYSize",
            "typoAscender",
            "typoDescender",
            "typoLineGap",
            "underlinePosition",
            "underlineThickness",
            "unicodeRanges",
            "unitsPerEm",
            "Update Features",
            "Use Arabic Presentation Form Unicodes",
            "Use Extension Kerning",
            "Use Typo Metrics",
            "vheaVertAscender",
            "vheaVertDescender",
            "vheaVertLineGap",
            "winAscent",
            "winDescent",
        ],
        both(Use::Merged),
    ),
    (
        &[
            "blueFuzz",
            "blueScale",
            "blueShift",
            "Disable Subroutines",
            "Export PostScript Hints",
            "Family Alignment Zones",
            "Grid Spacing",
            "PostScript Autohint All",
            "PostScript Autohint Max Segments",
        ],
        when(both(Use::Merged), POSTSCRIPT),
    ),
    (&["PostScript Autohint No Flex"], when(split(Use::Merged, Use::NoEffect("a variable font's hints have no flex")), POSTSCRIPT)),
    (&["PostScript Autohint Font Info"], when(split(Use::Merged, Use::Unsupported("override sets are not read in a variable font")), POSTSCRIPT)),
    (
        &[
            "cvt Table",
            "Export TrueType Hints",
            "fpgm Table Assembly",
            "gasp Table",
            "Ignore Vertical Hints",
            "prep Table Assembly",
            "TrueType Curve Error",
            "TrueType Keep GlyphOrder",
            "TTFAutohint control instructions",
            "TTFAutohint options",
            "TTFBlueFuzz",
            "TTFDontPreserveDiagonals",
            "TTFFamilyZonesThreshold",
            "TTFMinimumDistance",
            "TTFOvershootSuppressionBelowPPM",
            "TTFZoneRoundingThreshold",
        ],
        when(both(Use::Merged), TRUETYPE),
    ),
    (&["Disable autohinting for glyphs"], when(both(Use::Merged), "while the export hints automatically")),
    (&["TTFAutohint binary path"], when(split(Use::Merged, STATIC_ONLY), "while the export hints automatically with that program")),
    (&["Remove post names for webfonts", "Webfont Only"], when(both(Use::Merged), WEB)),
    (&["Color Layers to SVG", "Color Palette for SVG", "Export sbix Table", "Export SVG Table", "SBIX to SVG"], split(Use::Merged, NO_BITMAP_OR_SVG)),
    (&["Export kern Table"], when(split(Use::Merged, Use::NoEffect("a variable font gets no kern table")), TRUETYPE)),
    (&["ROS"], when(split(Use::Merged, Use::NoEffect("a variable font is not CID-keyed")), POSTSCRIPT)),
    (&["fileName"], split(Use::Merged, Use::First(EXPORT))),
    (&["Export Folder"], split(Use::Merged, Use::First(FONT_EXPORT))),
    // The names, which the General fields hold.
    (
        &[
            "compatibleFullNames",
            "copyrights",
            "descriptions",
            "designers",
            "designerURL",
            "familyNames",
            "licenses",
            "licenseURL",
            "manufacturers",
            "manufacturerURL",
            "postscriptFontName",
            "postscriptFullNames",
            "preferredFamilyNames",
            "preferredSubfamilyNames",
            "sampleTexts",
            "styleMapFamilyNames",
            "styleMapStyleNames",
            "styleNames",
            "trademarks",
            "uniqueID",
            "variableStyleNames",
            "vendorID",
            "versionString",
            "WWSFamilyName",
            "WWSSubfamilyName",
        ],
        both(Use::Name),
    ),
    (&["variationsPostScriptNamePrefix"], split(Use::Name, Use::First(FONT_EXPORT))),
    (&["variablePostscriptFontName", "variableStyleName", "Variable Font Style Name"], split(VARIABLE_NAMES, Use::First(FONT_EXPORT))),
    (&["Variable Font Family Name", "Variable Font File Name", "Variable SubfamilyName"], split(VARIABLE_ONLY, Use::First(FONT_EXPORT))),
    // The export steps.
    (&["Filter", "PreFilter"], split(Use::Every(EVERY_LEVEL), Use::Every(EXPORT))),
    (&["Scale to UPM"], split(Use::First(EVERY_LEVEL), Use::First(FONT_EXPORT))),
    (&["Autohint", "Webfont Formats"], both(Use::First(EXPORT))),
    (
        &["Save as TrueType"],
        split(Use::First(EXPORT), Use::NoEffect("a variable font has the outline format chosen for the export, whatever this parameter says")),
    ),
    (&["Import Font", "Import Master"], both(Use::Every(FONT))),
    (&["Ignore custom GlyphData file"], both(Use::First(FONT))),
    // Hinting read outside the merged levels.
    (&["Get Hints From Master"], split(Use::First(FONT), Use::First(FONT_EXPORT))),
    (&["TTFStems"], when(both(Use::First(MASTER)), TRUETYPE)),
    (&["Style Flags"], when(both(Use::First(MASTER)), "in the font of the master itself, or a variable font whose origin it is")),
    // The font's zones are the family's; they stand beside the master's.
    (&["TTFZones"], when(split(Use::Every(FONT_MASTER), Use::Every(EVERY_LEVEL)), TRUETYPE)),
    // Colour, spacing, components and glyph order.
    (&["Color Palettes"], split(Use::First(FONT_MASTER), Use::First(EVERY_LEVEL))),
    (&["Master Color"], when(both(Use::First(MASTER)), "while a Color Layers parameter is on; otherwise only the editor shows it")),
    (&["Link Metrics With First Master", "Link Metrics With Master", "opticalOffset"], both(Use::First(MASTER))),
    (&["glyphOrder", "Propagate Anchors", "unfilledLoops"], split(Use::First(FONT), Use::First(FONT_EXPORT))),
    // Interpolation and variable fonts.
    (&["Axis Location"], split(Use::Every(MASTER.with(EXPORT)), Use::Every(MASTER))),
    (&["Axis Mappings", "Variable Font Origin", "Variation Font Origin"], split(Use::First(FONT), Use::First(FONT_EXPORT))),
    (&["Virtual Master"], split(Use::Every(FONT), Use::Every(FONT_EXPORT))),
    (&["Disable Masters"], split(VARIABLE_ONLY, Use::First(EXPORT))),
    (&["Ignore out of bounds instances"], when(split(Use::First(FONT), STATIC_ONLY), "for an instance beyond the masters")),
    (&["InterpolationWeightY"], split(Use::First(EXPORT), STATIC_ONLY)),
    (&["Local Interpolation"], when(split(Use::First(FONT_EXPORT), STATIC_ONLY), "in the font of an instance")),
    (
        &[
            "Decompose Brace Layers",
            "Decompose Components in Variable Font",
            "Export STAT Table",
            "Feature for Feature Variations",
            "Italic Style Linking",
            "Optimize Variable Deltas",
            "Variable Font Optimize Deltas",
        ],
        split(VARIABLE_ONLY, Use::First(FONT_EXPORT)),
    ),
    (&["Export as Static Font"], split(Use::First(EXPORT), STATIC_ONLY)),
    (&["Include in Variable Font"], both(Use::Elsewhere("the font's variable fonts read it from each static export"))),
    (&["Elidable STAT Axis Value Name", "Style Name as STAT entry"], both(STAT_VALUES)),
    // Read by no export.
    (
        &[
            "ascender",
            "capHeight",
            "CJK Grid",
            "CJK Grid Horizontal",
            "CJK Grid Vertical",
            "CJK Guide",
            "CJK Square Height",
            "CJK Square Width",
            "Square Guide",
            "curveTension",
            "Default Layer Width",
            "descender",
            "Design Grid",
            "EditView Line Height",
            "Enforce Compatibility Check",
            "Fit Curve Panel Settings",
            "inkTrapWidth",
            "Instance Preview",
            "Master Background Color",
            "Master Background Color Dark",
            "Master Color Dark",
            "Master Icon Glyph Name",
            "Master Stroke Color",
            "Master Stroke Color Dark",
            "note",
            "Point To Unit Ratio",
            "Preview Ascender",
            "Preview Descender",
            "shoulderHeight",
            "smallCapHeight",
            "suggestDistance",
        ],
        both(EDITOR),
    ),
    (&["Use Line Breaks", "Write DisplayStrings", "Write lastChange"], both(SAVING)),
    (&["Keep Overlapping Components"], when(split(Use::Merged, Use::NoEffect("a variable font keeps such components without it")), TRUETYPE)),
    (
        &["Keep Transformed Components"],
        both(Use::NoEffect("such components stay components in TrueType outlines without it, and PostScript outlines have none")),
    ),
    (&["Keep UI-Font Bounding Box"], both(Use::NoEffect("the generated conjuncts never stack, so there is nothing for it to change"))),
    (&["Export AAT", "Export morx Table"], both(APPLE_LAYOUT)),
    (&["Hangul Composition Groups"], both(Use::Unsupported("Hangul glyphs are not composed from its groups"))),
];

/// What the exports do with the parameter `name` (a name of the catalogue, not another spelling);
/// `None` for a name the catalogue does not have.
pub fn reach(name: &str) -> Option<Reach> {
    static INDEX: OnceLock<HashMap<&'static str, Reach>> = OnceLock::new();
    INDEX.get_or_init(|| GROUPS.iter().flat_map(|(names, reach)| names.iter().map(move |n| (*n, *reach))).collect()).get(name).copied()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::catalog;

    #[test]
    fn every_name_of_the_catalogue_has_one_stated_effect() {
        let mut listed: BTreeMap<&str, usize> = BTreeMap::new();
        for name in GROUPS.iter().flat_map(|(names, _)| *names) {
            *listed.entry(name).or_default() += 1;
        }
        let missing: Vec<&str> = catalog::all().iter().map(|p| p.name).filter(|n| !listed.contains_key(n)).collect();
        assert!(missing.is_empty(), "state in GROUPS what the exports do with {missing:?}");
        let wrong: Vec<_> = listed.iter().filter(|(name, count)| **count > 1 || catalog::lookup(name).is_none_or(|p| p.name != **name)).collect();
        assert!(wrong.is_empty(), "listed twice, or no name of the catalog: {wrong:?}");
    }

    /// A parameter that states where it may be set is read from one of those levels, unless
    /// nothing reads it.
    #[test]
    fn a_stated_scope_is_read() {
        for p in catalog::all().iter().filter(|p| !p.scopes.is_any()) {
            let r = reach(p.name).unwrap();
            let allowed: Vec<Scope> = Scope::ALL.into_iter().filter(|s| p.scopes.allows(*s)).collect();
            let unread = |u: Use| matches!(u, Use::Elsewhere(_) | Use::NoEffect(_) | Use::Unsupported(_));
            let read = |u: Use| allowed.iter().any(|s| u.reads(*s));
            assert!(read(r.static_font) || read(r.variable_font) || (unread(r.static_font) && unread(r.variable_font)), "{}: {r:?}", p.name);
        }
    }

    #[test]
    fn names_are_the_name_properties() {
        for p in catalog::all() {
            assert_eq!(reach(p.name).unwrap().static_font == Use::Name, catalog::property(p).is_some(), "{}", p.name);
        }
    }
}
