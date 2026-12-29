//! The plain names of the tables, in the order the list has them.

const TABLES: &[(&str, &str)] = &[
    ("name", "Names"),
    ("OS/2", "Metrics"),
    ("hhea", "Line spacing"),
    ("cmap", "Characters"),
    ("glyf", "Outlines"),
    ("CFF", "Outlines"),
    ("CFF2", "Outlines"),
    ("hmtx", "Widths"),
    ("GPOS", "Kerning, marks"),
    ("GSUB", "Substitution"),
    ("GDEF", "Glyph classes"),
    ("post", "PostScript"),
    ("head", "Header"),
    ("maxp", "Limits"),
    ("loca", "Outline index"),
    ("COLR", "Color layers"),
    ("CPAL", "Color palettes"),
    ("SVG", "Color drawings"),
    ("sbix", "Color pictures"),
    ("CBDT", "Color pictures"),
    ("CBLC", "Picture index"),
    ("fvar", "Axes"),
    ("STAT", "Style names"),
    ("gvar", "Outline variation"),
    ("avar", "Axis bends"),
    ("HVAR", "Width variation"),
    ("MVAR", "Metric variation"),
    ("VVAR", "Height variation"),
    ("cvar", "Hint variation"),
    ("kern", "Old kerning"),
    ("BASE", "Baselines"),
    ("MATH", "Math"),
    ("JSTF", "Justification"),
    ("vhea", "Vertical spacing"),
    ("vmtx", "Heights"),
    ("VORG", "Vertical origins"),
    ("gasp", "Smoothing"),
    ("cvt", "Hint values"),
    ("fpgm", "Hint functions"),
    ("prep", "Hint setup"),
    ("hdmx", "Pixel widths"),
    ("LTSH", "Linear sizes"),
    ("VDMX", "Pixel heights"),
    ("meta", "Metadata"),
    ("DSIG", "Signature"),
];

pub fn place(tag: &str) -> usize {
    TABLES.iter().position(|table| table.0 == tag).unwrap_or(TABLES.len())
}

/// Empty for a table without a plain name.
pub fn plain(tag: &str) -> &'static str {
    TABLES.iter().find(|table| table.0 == tag).map_or("", |table| table.1)
}
