//! Statements of the feature file language fea-rs does not read, taken out of the code before
//! fea-rs parses it (M8.33; rows `fea.gsub8.null`, `fea.table.hhea`, `fea.table.vhea`,
//! `fea.table.os2.scriptAndStrikeout`, `fea.table.gdef.ligatureCaretByDev`,
//! `fea.legacy.except`, `fea.anonymous`; H.fea.1: `fea.var.tableValues`, `fea.var.locationDef`;
//! H4.fea.1: `fea.table.vmtx`).
//!
//! First the code of includes inside blocks is put in place, and CIDs
//! are written as glyph names (`splice.rs`); then the rules that need a glyph the font is made without
//! are listed, or taken out where the code cannot be compiled with those glyphs (`left_out.rs`).
//!
//! | Statement | What happens |
//! |---|---|
//! | `CaretSlopeRise`, `CaretSlopeRun` (hhea, vhea), `CaretOffset` (vhea), the subscript, superscript and strikeout fields of `OS/2` | written as spaces; the value is kept ([`Lifted::apply_hhea`] and the others add it to the result) |
//! | `LigatureCaretByDev g 300 <device 11 -1>;` | compiled as `LigatureCaretByPos` with a placeholder position, which [`Lifted::apply_carets`] replaces by a caret with the device table |
//! | `except a b, c d sub …;` | `ignore sub a' b, c' d; sub …;`, as AFDKO's feature compiler reads it: a pattern without a mark has its first glyph marked, and a rule without one (a `by` rule) has every glyph marked |
//! | `anonymous tag { … } tag;` | written as spaces; the text comes back in [`Compiled::anonymous`] and in a warning |
//! | `rsub … by NULL;`, `rsub …;` | refused, as fontTools' feaLib refuses it: a reverse substitution lookup has no way to delete a glyph |
//! | a variable value `(…)` for a field of `hhea`, `vhea` or `OS/2` | written as spaces; the value is resolved by `var_values.rs` and set by [`Lifted::finish`], its deltas going to `MVAR` |
//! | `VertOriginY g n;`, `VertAdvanceY g n;` in `table vmtx`, fixed or variable | written as spaces; [`Lifted::finish`] puts the value into [`Compiled::vmtx`] (a variable one resolved by `var_values.rs`) |
//! | `pos base x a' y <anchor 250 450> mark @TOP;` | the same, the marks behind the marked base: `pos x a' @TOP' lookup inline_attachment_1 y;` |
//! | a variable value in `LigatureCaretByPos` or a `BASE` coordinate | compiled as a placeholder number, which `var_values.rs` replaces by the value with a variation index |
//! | `locationDef <location> @name;` | written as spaces; `@name` in a later variable value is written as the location |
//! | a glyph range with members the font lacks (`[a.sc-c.sc]`) | the members the font has, with a warning (`fea.glyphRange.missingMembers`) |
//! | a numeric glyph range (`[g01-g03]`) | its members: fea-rs 1.0.0 leaves the last one out (`fea.glyphRange.numeric`) |
//! | `ignore sub a, x b';` | `ignore sub a', x b';`: beside a marked pattern fea-rs gives one without a mark no input glyph, and panics on it |
//! | in a variable font, a named anchor with a variable value (`anchorDef (120 wght=900:130) 0 TOP;`) | written as spaces; `<anchor TOP>` is written as `<anchor (120 wght=900:130) 0>` |
//! | a comment or string right behind a name (`sub a by b# c`), a byte order mark | a space between the two; spaces |
//! | a quoted tag after `feature`, `script`, `language`, `languagesystem` or a block's closing brace | the bare tag, with a warning (`fea.tagQuoted`) |
//! | `pos a 80 0 -160 0;` | `pos a <80 0 -160 0>;`, with a warning (`fea.legacy.bareValueRecord`) |
//! | `nameid 1` to `nameid 6` in `table name` | written as spaces, with a warning (`fea.table.name.reserved`) |
//! | `FontRevision N;` a request's [`RevisionRule`] changes (`fea.table.head.fontRevision`) | `FontRevision` with the number the rule gives |
//! | `fsType N;`, or `FSType` with an octal or hexadecimal number (`fea.table.os2.fsType`) | `FSType` with the decimal number |
//! | `pos x base a <anchor 250 450> mark @TOP' y;`, `pos x cursive a' <anchor 0 0> <anchor 500 0> y;` (H2.ot.3) | a named lookup holding the attachment rule without its context goes in before the enclosing block, and the rule becomes `pos x a @TOP' lookup inline_attachment_1 y;` |
//!
//! Before those, [`Lifter::variable_values`] rewrites the variable values outside table blocks
//! (P12.layout.1; `fea.var.scalar` and the rows beside it): a static font made at a location of
//! the design ([`Scope`]) gets each as its value there, which leaves fea-rs plain numbers; a
//! variable font gets a value per location (`(<1 2 3 4> wght=900:<5 6 7 8>)`,
//! `<anchor (<1 2> wght=900:<3 4>)>`) as a variable value per component, a `locationDef` name as
//! its location and a nudged coordinate (`wght=600n+`) as the normalised one it stands for.
//!
//! Line breaks outside the rewritten pieces stay where they are, and [`Lifted::source`] takes a
//! place in the rewritten text back to the file.
//!
//! Each file is read by itself (the include statements left are outside every block, so no
//! block goes over into another file), once and without recursion.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use write_fonts_052::tables::gdef::{CaretValue, Gdef};
use write_fonts_052::tables::layout::DeviceOrVariationIndex;

use crate::alias::Rewrites;
use crate::dialect::{System, Systems};
use crate::left_out::{Cut, LeftOutRule, Purpose};
use crate::resolve::{Loaded, byte_order_mark, skip_comment, skip_string};
use crate::revision::RevisionRule;
use crate::splice::{SpliceMap, Spliced};
use crate::variations::Info;
use crate::{AnonymousBlock, Compiled, Diagnostic, GlyphId16, GlyphOrder, Limits, Location, Metric, MetricsValues, Os2Values, Severity, Tag};

/// Most tokens of one statement this pass looks at; a longer statement is left to fea-rs.
pub(crate) const MAX_STATEMENT_TOKENS: usize = 65_536;
/// Most device tables in `LigatureCaretByDev` statements: each takes one of the placeholders.
const MAX_DEVICE_CARETS: usize = 1_024;
/// Most sizes (pixels per em) one device table spans.
const MAX_DEVICE_SIZES: usize = 4_096;
/// Most bytes of an anonymous block's text a warning quotes.
const MAX_QUOTED: usize = 2_000;
/// Most variable values in table blocks, those a later statement replaces included.
pub(crate) const MAX_TABLE_VARIABLES: usize = 4_096;
/// Most locations one variable value lists.
pub(crate) const MAX_SCALAR_LOCATIONS: usize = 1_024;
/// Most `locationDef` names.
const MAX_LOCATION_NAMES: usize = 1_024;
/// Most named anchors with a variable value.
const MAX_ANCHOR_NAMES: usize = 65_536;
/// Most `VertOriginY` and `VertAdvanceY` statements: one of each per glyph of the largest font.
const MAX_VMTX_VALUES: usize = 2 * crate::MAX_GLYPHS;

/// Text one of these does not appear in holds none of the statements.
const MARKERS: [&str; 20] = [
    "except",
    "anon",
    "rsub",
    "reversesub",
    "Caret",
    "scriptX",
    "scriptY",
    "Strikeout",
    "(",
    "locationDef",
    "-",
    "\"",
    "pos",
    "nameid",
    "Vert",
    "#",
    "ignore",
    "\u{feff}",
    "Type",
    "FontRevision",
];
/// Most members one glyph range is expanded to.
const MAX_RANGE_MEMBERS: usize = 65_536;
const TOO_MANY_MEMBERS: &str = "the glyph ranges of the feature code stand for too many glyphs";
/// Most bytes of a word that holds a hyphen: every hyphen of it may be a range's.
const MAX_HYPHENATED: usize = 256;
/// Most digits in which the two ends of a glyph range differ, as the feature file specification
/// has it.
const MAX_RANGE_DIGITS: usize = 3;
/// Most lookups in-line contextual attachment rules make, one each.
const MAX_INLINE_LOOKUPS: usize = 16_384;
/// The name of such a lookup, a number behind it.
const INLINE_LOOKUP: &str = "inline_attachment_";

/// The code without the statements, and what they said.
pub(crate) struct Lifted {
    pub(crate) files: Loaded,
    /// Where the text came from before anything else was rewritten.
    spliced: SpliceMap,
    /// Per file that rules were taken out of, which happens before the other rewrites: where, in order.
    cuts: HashMap<String, Vec<Placed>>,
    /// The rules that need a glyph the font is made without, placed in the files as written.
    pub(crate) rules_left_out: Vec<LeftOutRule>,
    /// The tags of the features taken out whole.
    pub(crate) features_left_out: Vec<String>,
    /// Per file whose production names were replaced, which happens last: where, in order.
    aliases: HashMap<String, Vec<Placed>>,
    /// Per file [`crate::dialect`] rewrote, which happens before that: where, in order.
    dialect: HashMap<String, Vec<Placed>>,
    /// Per file whose variable values were rewritten, which happens first: where, in order.
    values: HashMap<String, Vec<Placed>>,
    /// Per file whose text the statements changed after that: where, in order.
    edits: HashMap<String, Vec<Placed>>,
    hhea: MetricsValues,
    vhea: MetricsValues,
    os2: Os2Values,
    /// The fixed `vmtx` values, each with its place among the block's statements.
    vmtx: Vec<(VmtxField, GlyphId16, u32, i16)>,
    /// How many `vmtx` statements were read: the next one's place.
    vmtx_count: u32,
    carets: HashMap<i16, DeviceCaret>,
    /// The variable values of table blocks, in code order.
    pub(crate) variables: Vec<Variable>,
    anonymous: Vec<AnonymousBlock>,
    /// Warnings about the code, placed in the files as written.
    pub(crate) warnings: Vec<Diagnostic>,
    /// The anonymous blocks quoted, for a compile's warnings.
    pub(crate) anonymous_warnings: Vec<Diagnostic>,
}

/// A coordinate's unit in a variable value's location (`fea.var.locationUnits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    User,
    Design,
    Normalized,
    /// Normalised in the axes of the font itself, `p`, where the font holds a part of a design ([`crate::Part`]) and the others
    /// mean the design: how the crates that write feature code give a master's place there.
    Font,
}

/// A variable value as written: the value at each location; an empty location is the default.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scalar {
    pub(crate) values: Vec<(Coordinates, i16)>,
}

/// A location as written: a coordinate per axis.
pub(crate) type Coordinates = Vec<Coordinate>;

/// One axis of a location as written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Coordinate {
    pub(crate) tag: Tag,
    pub(crate) value: f64,
    pub(crate) unit: Unit,
    /// The F2Dot14 steps the normalised position moves by: 1 for `+` after the unit, -1 for `-`
    /// (`fea.var.locationNudge`).
    pub(crate) nudge: i8,
}

/// What the variable values outside table blocks and the `FontRevision` statements are read with.
#[derive(Clone, Copy, Default)]
pub(crate) struct Scope<'a> {
    /// The design's axes; `None` for a font without axes, whose variable values fea-rs refuses.
    pub(crate) info: Option<&'a Info<'a>>,
    /// [`crate::CompileRequest::overlaid`]
    pub(crate) overlaid: &'a [crate::ConditionBlock],
    /// For a static font: its normalised location, at which each value is taken.
    pub(crate) at: Option<&'a Location>,
    pub(crate) revision: RevisionRule,
    /// [`crate::CompileRequest::lookup_per_rule_type`]
    pub(crate) lookup_per_rule_type: bool,
    /// The font's own glyphs, when the code is compiled with those left out too: the rules that need one of
    /// those are listed for it and stay in the code.
    pub(crate) font: Option<&'a GlyphOrder>,
    /// [`crate::resolve::missing`] of the files.
    pub(crate) missing: &'static str,
}

/// Where a variable value of a table block goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A field of `hhea`, `vhea` or `OS/2`, by its keyword.
    Field(Table, &'static str),
    /// The ligature caret fea-rs builds with this placeholder position.
    Caret(i16),
    /// The `BASE` coordinate fea-rs builds with this placeholder number.
    Base(i16),
    /// A glyph's `vmtx` value, with the statement's place among the block's statements.
    Vmtx(VmtxField, GlyphId16, u32),
}

/// Which value of a glyph a `vmtx` statement sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VmtxField {
    /// `VertOriginY`: the y of the vertical origin.
    Origin,
    /// `VertAdvanceY`: the vertical advance.
    Advance,
}

/// One variable value of a table block, and where it is written.
#[derive(Clone, Debug)]
pub(crate) struct Variable {
    pub(crate) slot: Slot,
    pub(crate) scalar: Scalar,
    pub(crate) file: String,
    pub(crate) span: Range<usize>,
}

/// The table fields a variable value may be given for, each with the `MVAR` value tag that
/// varies it; `None` for a field the format gives no variation.
pub(crate) const VARIABLE_FIELDS: [(Table, &str, Option<&[u8; 4]>); 29] = [
    (Table::Hhea, "CaretOffset", Some(b"hcof")),
    (Table::Hhea, "CaretSlopeRise", Some(b"hcrs")),
    (Table::Hhea, "CaretSlopeRun", Some(b"hcrn")),
    (Table::Hhea, "Ascender", None),
    (Table::Hhea, "Descender", None),
    (Table::Hhea, "LineGap", None),
    (Table::Vhea, "CaretOffset", Some(b"vcof")),
    (Table::Vhea, "CaretSlopeRise", Some(b"vcrs")),
    (Table::Vhea, "CaretSlopeRun", Some(b"vcrn")),
    (Table::Vhea, "VertTypoAscender", Some(b"vasc")),
    (Table::Vhea, "VertTypoDescender", Some(b"vdsc")),
    (Table::Vhea, "VertTypoLineGap", Some(b"vlgp")),
    (Table::Os2, "TypoAscender", Some(b"hasc")),
    (Table::Os2, "TypoDescender", Some(b"hdsc")),
    (Table::Os2, "TypoLineGap", Some(b"hlgp")),
    (Table::Os2, "winAscent", Some(b"hcla")),
    (Table::Os2, "winDescent", Some(b"hcld")),
    (Table::Os2, "XHeight", Some(b"xhgt")),
    (Table::Os2, "CapHeight", Some(b"cpht")),
    (Table::Os2, "SubscriptXSize", Some(b"sbxs")),
    (Table::Os2, "SubscriptXOffset", Some(b"sbxo")),
    (Table::Os2, "SubscriptYSize", Some(b"sbys")),
    (Table::Os2, "SubscriptYOffset", Some(b"sbyo")),
    (Table::Os2, "SuperscriptXSize", Some(b"spxs")),
    (Table::Os2, "SuperscriptXOffset", Some(b"spxo")),
    (Table::Os2, "SuperscriptYSize", Some(b"spys")),
    (Table::Os2, "SuperscriptYOffset", Some(b"spyo")),
    (Table::Os2, "StrikeoutSize", Some(b"strs")),
    (Table::Os2, "StrikeoutPosition", Some(b"stro")),
];

/// The `MVAR` tag of a field slot.
pub(crate) fn mvar_tag(table: Table, keyword: &str) -> Option<Tag> {
    VARIABLE_FIELDS.iter().find(|(t, k, _)| *t == table && *k == keyword).and_then(|(_, _, tag)| tag.map(Tag::new))
}

/// A caret with a device table.
struct DeviceCaret {
    position: i16,
    device: Device,
}

/// The change in pixels at each size from `first` to `last`.
struct Device {
    first: u16,
    last: u16,
    deltas: Vec<i8>,
}

/// One rewrite: `out` of the rewritten text stands for `source` of the text it was made from.
struct Placed {
    out: Range<usize>,
    source: Range<usize>,
}

/// The place `pos` of a rewritten text has in the text `edits` (in order) rewrote.
fn source_of(edits: &[Placed], pos: usize) -> usize {
    let before = edits.partition_point(|e| e.out.start <= pos);
    let Some(edit) = before.checked_sub(1).and_then(|i| edits.get(i)) else { return pos };
    match pos.checked_sub(edit.out.end) {
        Some(after) => edit.source.end.saturating_add(after),
        None => edit.source.start.saturating_add(pos.saturating_sub(edit.out.start)).min(edit.source.end),
    }
}

/// `text` with `edits` made, which are in order, and where each went.
fn rewrite(text: &str, edits: Vec<Edit>) -> (String, Vec<Placed>) {
    let mut rewritten = String::with_capacity(text.len());
    let mut placed = Vec::with_capacity(edits.len());
    let mut copied = 0usize;
    for edit in edits {
        rewritten.push_str(text.get(copied..edit.range.start).unwrap_or(""));
        let start = rewritten.len();
        rewritten.push_str(&edit.with);
        let source = edit.range.start.max(copied)..edit.range.end.max(copied);
        copied = source.end;
        placed.push(Placed { out: start..rewritten.len(), source });
    }
    rewritten.push_str(text.get(copied..).unwrap_or(""));
    (rewritten, placed)
}

impl Lifted {
    /// `pos` in the rewritten text of `file` as an offset in the spliced text of `file`.
    fn unrewritten(&self, file: &str, pos: usize) -> usize {
        let pos = self.aliases.get(file).map_or(pos, |edits| source_of(edits, pos));
        let pos = self.dialect.get(file).map_or(pos, |edits| source_of(edits, pos));
        let pos = self.edits.get(file).map_or(pos, |edits| source_of(edits, pos));
        let pos = self.values.get(file).map_or(pos, |edits| source_of(edits, pos));
        self.cuts.get(file).map_or(pos, |edits| source_of(edits, pos))
    }

    /// The file as written, and the byte offset in it, of `pos` in the rewritten text of `file`.
    pub(crate) fn source(&self, file: &str, pos: usize) -> (String, usize) {
        self.spliced.position(file, self.unrewritten(file, pos))
    }

    /// A message about the rewritten text as one about the files.
    pub(crate) fn place(&self, d: Diagnostic) -> Diagnostic {
        let start = self.unrewritten(&d.file, d.span.start);
        let end = self.unrewritten(&d.file, d.span.end).max(start);
        let (file, span) = self.spliced.locate(&d.file, start..end);
        Diagnostic { file, span, ..d }
    }

    /// Replaces production names by the glyphs' own, keeping the places.
    pub(crate) fn replace_names(&mut self, rewritten: Rewrites, limits: &Limits) -> Result<(), Vec<Diagnostic>> {
        self.aliases = self.rewrite_files(rewritten, limits)?;
        Ok(())
    }

    /// Replaces what [`crate::dialect`] writes in another way, keeping the places.
    pub(crate) fn settle(&mut self, rewritten: Rewrites, limits: &Limits) -> Result<(), Vec<Diagnostic>> {
        self.dialect = self.rewrite_files(rewritten, limits)?;
        Ok(())
    }

    /// Replaces the text of some files by `rewritten`; where each rewrite went, by file.
    fn rewrite_files(&mut self, rewritten: Rewrites, limits: &Limits) -> Result<HashMap<String, Vec<Placed>>, Vec<Diagnostic>> {
        let mut texts = BTreeMap::new();
        let mut places = HashMap::new();
        for (path, edits) in rewritten {
            let Some(text) = self.files.get(&path) else { continue };
            let edits = edits.into_iter().map(|(range, with)| Edit { range, with }).collect();
            let (text, placed) = rewrite(text, edits);
            texts.insert(path.clone(), Arc::from(text));
            places.insert(path, placed);
        }
        self.files = with_texts(&self.files, texts, limits)?;
        Ok(places)
    }

    pub(crate) fn apply_hhea(&self, values: &mut MetricsValues) {
        metrics(values, &self.hhea);
    }

    pub(crate) fn apply_vhea(&self, values: &mut MetricsValues) {
        metrics(values, &self.vhea);
    }

    pub(crate) fn apply_os2(&self, values: &mut Os2Values) {
        let mut from = self.os2;
        for (_, field) in OS2_FIELDS {
            if let Some(value) = *field(&mut from) {
                *field(values) = Some(value);
            }
        }
    }

    /// Puts the device tables into the ligature carets fea-rs built at the placeholders.
    pub(crate) fn apply_carets(&self, gdef: &mut Gdef) {
        if self.carets.is_empty() {
            return;
        }
        let Some(list) = gdef.lig_caret_list.as_mut() else { return };
        for glyph in &mut list.lig_glyphs {
            let mut changed = false;
            for caret in &mut glyph.caret_values {
                let CaretValue::Format1(plain) = &**caret else { continue };
                if let Some(DeviceCaret { position, device }) = self.carets.get(&plain.coordinate) {
                    let table = DeviceOrVariationIndex::device(device.first, device.last, &device.deltas);
                    caret.set(CaretValue::format_3(*position, table));
                    changed = true;
                }
            }
            if changed {
                glyph.caret_values.sort_by_key(|c| match &**c {
                    CaretValue::Format1(t) => i32::from(t.coordinate),
                    CaretValue::Format2(t) => i32::from(t.caret_value_point_index),
                    CaretValue::Format3(t) => i32::from(t.coordinate),
                });
            }
        }
    }

    /// Adds the lifted values to `compiled`: the fixed ones, then the variable ones of
    /// `resolved` (their default, and their deltas by `MVAR` tag).
    pub(crate) fn finish(&self, compiled: &mut Compiled, resolved: &[(Slot, Metric)]) {
        self.apply_hhea(&mut compiled.hhea);
        self.apply_vhea(&mut compiled.vhea);
        self.apply_os2(&mut compiled.os2);
        for (slot, metric) in resolved {
            let Slot::Field(table, keyword) = *slot else { continue };
            set_field(compiled, table, keyword, metric.default);
            if let Some(tag) = mvar_tag(table, keyword) {
                // A later statement counts, also one that does not vary.
                compiled.metric_variations.retain(|(t, _)| *t != tag);
                if metric.is_variable() {
                    compiled.metric_variations.push((tag, metric.clone()));
                }
            }
        }
        compiled.metric_variations.sort_by_key(|(tag, _)| *tag);
        // A later statement for the same glyph and value wins.
        let mut vmtx: BTreeMap<(GlyphId16, bool), (u32, Metric)> = BTreeMap::new();
        let fixed = self.vmtx.iter().map(|&(field, glyph, place, value)| (field, glyph, place, Metric::fixed(value)));
        let variable = resolved.iter().filter_map(|(slot, metric)| match *slot {
            Slot::Vmtx(field, glyph, place) => Some((field, glyph, place, metric.clone())),
            _ => None,
        });
        for (field, glyph, place, metric) in fixed.chain(variable) {
            let key = (glyph, field == VmtxField::Origin);
            if vmtx.get(&key).is_none_or(|(p, _)| *p < place) {
                vmtx.insert(key, (place, metric));
            }
        }
        for ((glyph, origin), (_, metric)) in vmtx {
            let map = if origin { &mut compiled.vmtx.origins } else { &mut compiled.vmtx.advances };
            map.insert(glyph, metric);
        }
        compiled.anonymous = self.anonymous.clone();
    }
}

/// Sets the field `keyword` of `table` in `compiled` to `value`; `winAscent` and `winDescent`
/// take the value as unsigned, which the resolution has checked.
fn set_field(compiled: &mut Compiled, table: Table, keyword: &str, value: i16) {
    let metrics = match table {
        Table::Hhea => Some(&mut compiled.hhea),
        Table::Vhea => Some(&mut compiled.vhea),
        _ => None,
    };
    if let Some(m) = metrics {
        let field = match keyword {
            "CaretOffset" => &mut m.caret_offset,
            "CaretSlopeRise" => &mut m.caret_slope_rise,
            "CaretSlopeRun" => &mut m.caret_slope_run,
            "Ascender" | "VertTypoAscender" => &mut m.ascender,
            "Descender" | "VertTypoDescender" => &mut m.descender,
            "LineGap" | "VertTypoLineGap" => &mut m.line_gap,
            _ => return,
        };
        *field = Some(value);
        return;
    }
    let os2 = &mut compiled.os2;
    match keyword {
        "TypoAscender" => os2.typo_ascender = Some(value),
        "TypoDescender" => os2.typo_descender = Some(value),
        "TypoLineGap" => os2.typo_line_gap = Some(value),
        "winAscent" => os2.win_ascent = u16::try_from(value).ok(),
        "winDescent" => os2.win_descent = u16::try_from(value).ok(),
        "XHeight" => os2.x_height = Some(value),
        "CapHeight" => os2.cap_height = Some(value),
        _ => {
            if let Some(field) = os2_field(os2, keyword) {
                *field = Some(value);
            }
        }
    }
}

fn metrics(to: &mut MetricsValues, from: &MetricsValues) {
    to.caret_offset = from.caret_offset.or(to.caret_offset);
    to.caret_slope_rise = from.caret_slope_rise.or(to.caret_slope_rise);
    to.caret_slope_run = from.caret_slope_run.or(to.caret_slope_run);
}

type Os2Field = fn(&mut Os2Values) -> &mut Option<i16>;

/// The `OS/2` keywords fea-rs has no grammar for, each with its [`Os2Values`] field.
const OS2_FIELDS: [(&str, Os2Field); 10] = [
    ("SubscriptXSize", |o| &mut o.subscript_x_size),
    ("SubscriptXOffset", |o| &mut o.subscript_x_offset),
    ("SubscriptYSize", |o| &mut o.subscript_y_size),
    ("SubscriptYOffset", |o| &mut o.subscript_y_offset),
    ("SuperscriptXSize", |o| &mut o.superscript_x_size),
    ("SuperscriptXOffset", |o| &mut o.superscript_x_offset),
    ("SuperscriptYSize", |o| &mut o.superscript_y_size),
    ("SuperscriptYOffset", |o| &mut o.superscript_y_offset),
    ("StrikeoutSize", |o| &mut o.strikeout_size),
    ("StrikeoutPosition", |o| &mut o.strikeout_position),
];

fn os2_field<'a>(values: &'a mut Os2Values, keyword: &str) -> Option<&'a mut Option<i16>> {
    OS2_FIELDS.iter().find(|(name, _)| *name == keyword).map(|(_, field)| field(values))
}

/// The code reached from `root` without the statements of this module: includes inside blocks
/// put in place, CIDs written as names, variable values read with `scope`. The rules that need a glyph
/// the font is made without are listed for [`Scope::font`], or taken out when `order` leaves the glyph out.
/// Errors name the files as written.
pub(crate) fn lift(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits, scope: Scope) -> Result<Lifted, Vec<Diagnostic>> {
    let Spliced { files, map, warnings } = crate::splice::splice(root, files, order, limits, scope.missing)?;
    let purpose = Purpose { source: false, lookup_per_rule_type: scope.lookup_per_rule_type };
    let mut unlisted = None;
    let cut = match scope.font {
        // A list that cannot be made stops nothing: the tables lose the glyphs without it.
        Some(font) => {
            crate::left_out::cut(root, &files, font, limits, purpose).map(|cut| Cut { rules: cut.rules, ..Cut::default() }).unwrap_or_else(|why| {
                unlisted = why.into_iter().next();
                Cut::default()
            })
        }
        None => crate::left_out::cut(root, &files, order, limits, purpose)?,
    };
    let (mut texts, mut cuts) = (BTreeMap::new(), HashMap::new());
    for (path, edits) in cut.edits {
        let Some(text) = files.get(&path) else { continue };
        let (text, placed) = rewrite(text, edits.into_iter().map(|(range, with)| Edit { range, with }).collect());
        texts.insert(path.clone(), Arc::from(text));
        cuts.insert(path, placed);
    }
    let files = with_texts(&files, texts, limits)?;
    let origin = |file: &str, span: Range<usize>| {
        let span = match cuts.get(file) {
            Some(edits) => {
                let start = source_of(edits, span.start);
                start..source_of(edits, span.end).max(start)
            }
            None => span,
        };
        map.locate(file, span)
    };
    let place = |d: &mut Diagnostic| (d.file, d.span) = origin(&d.file, d.span.clone());
    let mut out = lift_spliced(root, &files, order, limits, scope).map_err(|mut errors| {
        errors.iter_mut().for_each(place);
        errors
    })?;
    out.warnings.iter_mut().chain(&mut out.anonymous_warnings).for_each(place);
    out.warnings.splice(0..0, warnings);
    out.warnings.extend(unlisted.map(|why| {
        let message = format!("the rules left out for glyphs that aren't exported could not be listed: {}", why.message);
        Diagnostic::request(Severity::Warning, message)
    }));
    for variable in &mut out.variables {
        (variable.file, variable.span) = origin(&variable.file, variable.span.clone());
    }
    out.rules_left_out = cut.rules;
    for rule in &mut out.rules_left_out {
        (rule.file, rule.span) = map.locate(&rule.file, rule.span.clone());
    }
    out.features_left_out = cut.features;
    out.cuts = cuts;
    out.spliced = map;
    Ok(out)
}

fn lift_spliced(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits, scope: Scope) -> Result<Lifted, Vec<Diagnostic>> {
    let marked = files.values().any(|text| MARKERS.iter().any(|m| text.contains(m)));
    let mut lifter = Lifter::new(files, order, limits, HashMap::new());
    let mut values: HashMap<String, Vec<Placed>> = HashMap::new();
    let part = scope.info.filter(|info| info.is_part());
    if marked || part.is_some() {
        for (path, text) in files.iter().filter(|(_, text)| text.contains("locationDef")) {
            lifter.definitions(path, text, Lifter::location_def);
        }
        let mut sets = part.map(|info| crate::part::cut_sets(root, files, info, scope.overlaid)).unwrap_or_default();
        for (path, text) in files.iter() {
            let mut edits = if text.contains('(') { lifter.variable_values(path, text, scope) } else { Vec::new() };
            if let Some(sets) = sets.remove(path) {
                // A value in a block that goes whole goes with it. The blocks are in order and apart.
                edits.retain(|edit| {
                    let ahead = sets.partition_point(|(range, _)| range.start <= edit.range.start);
                    ahead.checked_sub(1).and_then(|i| sets.get(i)).is_none_or(|(range, _)| edit.range.end > range.end)
                });
                edits.extend(sets.into_iter().map(|(range, with)| Edit { range, with }));
                edits.sort_by_key(|edit| edit.range.start);
            }
            if !edits.is_empty() {
                let (rewritten, placed) = rewrite(text, edits);
                lifter.texts.insert(path.clone(), Arc::from(rewritten));
                values.insert(path.clone(), placed);
            }
        }
    }
    if !lifter.errors.is_empty() {
        return Err(lifter.errors);
    }
    let Lifter { texts, locations, .. } = lifter;
    let files = &with_texts(files, texts, limits)?;

    let mut lifter = Lifter::new(files, order, limits, locations);
    lifter.places = include_places(root, files);
    lifter.revision = scope.revision;
    if marked {
        for (path, text) in files.iter().filter(|(_, text)| text.contains("anchorDef")) {
            lifter.definitions(path, text, Lifter::anchor_def);
        }
        for (path, text) in files.iter() {
            lifter.file(path, text);
        }
    }
    // The statements were read in the text with its values rewritten.
    let place = |file: &str, span: &mut Range<usize>| {
        if let Some(edits) = values.get(file) {
            let start = source_of(edits, span.start);
            *span = start..source_of(edits, span.end).max(start);
        }
    };
    let Lifter { texts, mut errors, mut out, vmtx_places, anonymous_places, .. } = lifter;
    out.in_code_order(&vmtx_places, &anonymous_places);
    for d in errors.iter_mut().chain(&mut out.warnings).chain(&mut out.anonymous_warnings) {
        place(&d.file, &mut d.span);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    for variable in &mut out.variables {
        place(&variable.file, &mut variable.span);
    }
    out.files = with_texts(files, texts, limits)?;
    out.values = values;
    // fea-rs takes a NUL for the end of the file and leaves out what follows it.
    if let Some((path, at)) = out.files.iter().find_map(|(path, text)| Some((path, text.find('\0')?))) {
        let at = out.unrewritten(path, at);
        return Err(vec![Diagnostic::at(path.clone(), at..at.saturating_add(1), Severity::Error, "the code holds a NUL character; remove it")]);
    }
    Ok(out)
}

/// Where a statement stands in the code with its includes put in place: the position of the include
/// statement in each file on the way from the root, then its own. These compare in code order.
pub(crate) type Place = Vec<usize>;

/// The place each file's text goes to: of the last include statement that names it, for a value stated
/// twice is the later one's. The includes were followed once by the reader, so there is no circle.
pub(crate) fn include_places(root: &str, files: &Loaded) -> HashMap<String, Place> {
    places_by(root, files, |known, place| known < place)
}

/// The place of each file's text at the first include statement that names it.
pub(crate) fn first_include_places(root: &str, files: &Loaded) -> HashMap<String, Place> {
    places_by(root, files, |known, place| place < known)
}

/// The place of each file's text; of two, the second where `better` says so.
fn places_by(root: &str, files: &Loaded, better: impl Fn(&Place, &Place) -> bool) -> HashMap<String, Place> {
    let mut places: HashMap<String, Place> = HashMap::from([(root.to_string(), Place::new())]);
    if files.len() < 2 {
        return places;
    }
    let root_dir = crate::resolve::parent(root);
    let includes: HashMap<&str, Vec<(String, usize)>> = files
        .iter()
        .map(|(path, text)| {
            let statements = crate::resolve::include_statements(text, crate::resolve::View::Written).into_iter();
            let targets =
                statements.filter_map(|(raw, span)| Some((crate::resolve::resolve(root_dir, path, raw, |p| files.contains_key(p))?, span.start)));
            (path.as_str(), targets.collect())
        })
        .collect();
    // A file is placed once every file that includes it is.
    let mut waiting: HashMap<&str, usize> = HashMap::new();
    for (target, _) in includes.values().flatten() {
        *waiting.entry(target.as_str()).or_default() += 1;
    }
    let mut ready: Vec<&str> = files.keys().map(String::as_str).filter(|p| !waiting.contains_key(p)).collect();
    while let Some(path) = ready.pop() {
        let from = places.get(path).cloned();
        for (target, at) in includes.get(path).into_iter().flatten() {
            if let Some(from) = &from {
                let mut place = from.clone();
                place.push(*at);
                match places.get_mut(target) {
                    Some(known) if better(known, &place) => *known = place,
                    Some(_) => {}
                    None => {
                        places.insert(target.clone(), place);
                    }
                }
            }
            if let Some(left) = waiting.get_mut(target.as_str()) {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    ready.push(target.as_str());
                }
            }
        }
    }
    places
}

/// `files` with `texts` in place of the files of the same path.
fn with_texts(files: &Loaded, texts: BTreeMap<String, Arc<str>>, limits: &Limits) -> Result<Loaded, Vec<Diagnostic>> {
    if texts.is_empty() {
        return Ok(files.clone());
    }
    let mut rewritten: BTreeMap<String, Arc<str>> = (**files).clone();
    rewritten.extend(texts);
    if rewritten.values().fold(0usize, |n, t| n.saturating_add(t.len())) > limits.text_bytes {
        return Err(vec![Diagnostic::request(Severity::Error, format!("the feature code is larger than {} bytes", limits.text_bytes))]);
    }
    Ok(Arc::new(rewritten))
}

// ---------------------------------------------------------------------------------------------
// Tokens

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Str,
    Punct(u8),
}

#[derive(Clone, Copy)]
pub(crate) struct Tok {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl Tok {
    pub(crate) fn is(self, byte: u8) -> bool {
        self.kind == Kind::Punct(byte)
    }
}

pub(crate) fn word(text: &str, tok: Tok) -> &str {
    if tok.kind == Kind::Word { text.get(tok.start..tok.end).unwrap_or("") } else { "" }
}

const fn is_punct(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'[' | b']' | b'(' | b')' | b';' | b'\'' | b',' | b'<' | b'>' | b'=')
}

/// The bytes a word goes on over. The code of a large font is a megabyte and is split several times.
static IN_WORD: [bool; 256] = {
    let mut table = [true; 256];
    let mut rest: &mut [bool] = &mut table;
    let mut b = 0u8;
    while let Some((slot, after)) = rest.split_first_mut() {
        *slot = !(b.is_ascii_whitespace() || is_punct(b) || matches!(b, b'#' | b'"'));
        rest = after;
        b = b.wrapping_add(1);
    }
    table
};

fn in_word(b: u8) -> bool {
    IN_WORD.get(usize::from(b)).copied().unwrap_or(true)
}

/// The token at or after `pos`, comments skipped.
#[inline]
pub(crate) fn next_token(bytes: &[u8], mut pos: usize) -> Option<Tok> {
    loop {
        match *bytes.get(pos)? {
            b if b.is_ascii_whitespace() => pos += 1,
            b'#' => pos = skip_comment(bytes, pos),
            b'"' => return Some(Tok { kind: Kind::Str, start: pos, end: skip_string(bytes, pos).min(bytes.len()) }),
            b if is_punct(b) => return Some(Tok { kind: Kind::Punct(b), start: pos, end: pos + 1 }),
            _ => {
                let len = bytes.get(pos..).and_then(|rest| rest.iter().position(|b| !in_word(*b))).unwrap_or(bytes.len().saturating_sub(pos));
                return Some(Tok { kind: Kind::Word, start: pos, end: pos.saturating_add(len) });
            }
        }
    }
}

/// The names a glyph range stands for.
pub(crate) struct RangeNames {
    pub(crate) names: Vec<String>,
    /// The range counts up a number of the same width at both ends, and has more than one name.
    counts: bool,
    /// How many digits in a row the two ends of a range that counts differ in.
    digits: usize,
}

/// The names between the ends of a glyph range: one letter changes (`a.sc-c.sc`), or one run of
/// digits counts up (`g01-g03`, kept at the first end's width when both ends have one).
pub(crate) fn expand(from: &str, to: &str) -> Option<RangeNames> {
    let ends = RangeEnds::new(from, to)?;
    let counts = ends.first < ends.last && ends.width.is_some_and(|width| width > 0);
    Some(RangeNames { counts, digits: if counts { ends.differ } else { 0 }, names: ends.names().collect() })
}

/// The names a range written without spaces stands for: split at the hyphen with a glyph of
/// the font on both sides, else at the first that gives two ends of one shape. `None` when it
/// is no range, or could be more than one.
pub(crate) fn split_range(order: &GlyphOrder, name: &str) -> Option<RangeNames> {
    let splits = || name.match_indices('-').filter_map(|(at, _)| Some((name.get(..at)?, name.get(at + 1..)?)));
    let known: Vec<(&str, &str)> = splits().filter(|(from, to)| order.knows(from) && order.knows(to)).take(2).collect();
    match known.as_slice() {
        [] => splits().find_map(|(from, to)| expand(from, to)),
        [(from, to)] => expand(from, to),
        _ => None,
    }
}

/// The names of the glyph range from `from` to `to`, as the compiler reads it; `None` when the
/// two ends make no range, or one of more than 65,536 names. The names are made as they are
/// taken, so asking whether a range exists, or how long it is, costs no more than reading the ends.
pub fn glyph_range<'a>(from: &'a str, to: &str) -> Option<impl ExactSizeIterator<Item = String> + use<'a>> {
    RangeEnds::new(from, to).map(RangeEnds::names)
}

/// What the two ends of a glyph range say.
struct RangeEnds<'a> {
    /// The text before and after what counts.
    head: &'a str,
    tail: &'a str,
    /// The two ends of the count.
    first: usize,
    last: usize,
    /// The width numbers are kept at, 0 for as they come; `None` when a letter counts.
    width: Option<usize>,
    /// The length of the part of the first end that the last one does not share.
    differ: usize,
}

impl<'a> RangeEnds<'a> {
    fn new(from: &'a str, to: &str) -> Option<Self> {
        let prefix = from.bytes().zip(to.bytes()).take_while(|(a, b)| a == b).count();
        let (f, t) = (from.get(prefix..)?, to.get(prefix..)?);
        let suffix = f.bytes().rev().zip(t.bytes().rev()).take_while(|(a, b)| a == b).count();
        let (fm, tm) = (f.get(..f.len().checked_sub(suffix)?)?, t.get(..t.len().checked_sub(suffix)?)?);
        if let ([a], [b]) = (fm.as_bytes(), tm.as_bytes())
            && a.is_ascii_alphabetic()
            && b.is_ascii_alphabetic()
            && a.is_ascii_lowercase() == b.is_ascii_lowercase()
            && a <= b
        {
            let (head, tail) = (from.get(..prefix)?, f.get(f.len() - suffix..)?);
            return Some(Self { head, tail, first: usize::from(*a), last: usize::from(*b), width: None, differ: 1 });
        }
        // Numbers: the part that differs, with the digits next to it on both sides.
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        let before = from.get(..prefix)?.bytes().rev().take_while(u8::is_ascii_digit).count();
        let start = prefix.checked_sub(before)?;
        let after = digits(f.get(f.len().checked_sub(suffix)?..)?);
        let tail = suffix.checked_sub(after)?;
        let (nf, nt) = (from.get(start..from.len().checked_sub(tail)?)?, to.get(start..to.len().checked_sub(tail)?)?);
        if nf.is_empty() || nf.len() > 9 || nt.len() > 9 || digits(nf) != nf.len() || digits(nt) != nt.len() {
            return None;
        }
        let (first, last) = (nf.parse::<usize>().ok()?, nt.parse::<usize>().ok()?);
        if last.checked_sub(first)? >= MAX_RANGE_MEMBERS {
            return None;
        }
        let width = Some(if nf.len() == nt.len() { nf.len() } else { 0 });
        Some(Self { head: from.get(..start)?, tail: from.get(from.len().checked_sub(tail)?..)?, first, last, width, differ: fm.len() })
    }

    fn names(self) -> impl ExactSizeIterator<Item = String> + use<'a> {
        let Self { head, tail, first, last, width, .. } = self;
        (first..last + 1).map(move |n| match width {
            Some(width) => format!("{head}{n:0width$}{tail}"),
            None => format!("{head}{}{tail}", u8::try_from(n).map_or('?', char::from)),
        })
    }
}

/// An anonymous block in feature code: byte ranges in the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnonymousSpan {
    pub tag: Range<usize>,
    /// From the line after the opening brace up to the line of the closing one.
    pub content: Range<usize>,
    /// Behind the closing semicolon.
    pub end: usize,
}

/// The anonymous block whose `anon` or `anonymous` keyword starts at byte `at` of `code`; `None`
/// when no such block starts there or its closing brace, tag and semicolon are not on one line.
/// What is between the braces is not read as code.
pub fn anonymous_block(code: &str, at: usize) -> Option<AnonymousSpan> {
    let bytes = code.as_bytes();
    let keyword = next_token(bytes, at)?;
    if keyword.start != at || !matches!(word(code, keyword), "anon" | "anonymous") {
        return None;
    }
    let tag = next_token(bytes, keyword.end).filter(|t| t.kind == Kind::Word)?;
    let open = next_token(bytes, tag.end).filter(|t| t.is(b'{'))?;
    let name = word(code, tag).as_bytes();
    let same_line = |mut i: usize| {
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace() && !matches!(b, b'\n' | b'\r')) {
            i += 1;
        }
        i
    };
    let mut from = open.end;
    let (close, end) = loop {
        let close = from.checked_add(bytes.get(from..)?.iter().position(|b| *b == b'}')?)?;
        from = close + 1;
        let label = same_line(from);
        if bytes.get(label..).is_some_and(|rest| rest.starts_with(name)) {
            let semi = same_line(label.saturating_add(name.len()));
            if bytes.get(semi) == Some(&b';') {
                break (close, semi + 1);
            }
        }
    };
    let inside = bytes.get(open.end..close)?;
    let start = match inside.iter().position(|b| matches!(b, b'\n' | b'\r')) {
        Some(n) => {
            let at = open.end.saturating_add(n);
            let crlf = bytes.get(at) == Some(&b'\r') && bytes.get(at + 1) == Some(&b'\n');
            at + if crlf { 2 } else { 1 }
        }
        None => open.end,
    };
    let rest = bytes.get(start..close).unwrap_or(&[]);
    let last = rest.iter().rposition(|b| matches!(b, b'\n' | b'\r')).map_or(0, |n| n + 1);
    let blank = rest.get(last..).is_some_and(|line| line.iter().all(u8::is_ascii_whitespace));
    let stop = if blank { start.saturating_add(last) } else { close };
    Some(AnonymousSpan { tag: tag.start..tag.end, content: start..stop.max(start), end })
}

/// `text` as spaces, with its line breaks.
pub(crate) fn blank(text: &str) -> String {
    text.bytes().map(|b| if matches!(b, b'\n' | b'\r') { char::from(b) } else { ' ' }).collect()
}

// ---------------------------------------------------------------------------------------------
// The pass

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Table {
    Hhea,
    Vhea,
    Os2,
    Gdef,
    Base,
    Name,
    Vmtx,
    Head,
    Other,
}

/// A change to one file's text.
struct Edit {
    range: Range<usize>,
    with: String,
}

struct Lifter<'a> {
    files: &'a Loaded,
    order: &'a GlyphOrder,
    revision: RevisionRule,
    texts: BTreeMap<String, Arc<str>>,
    /// Numbers low enough to be placeholders that the code itself uses, once looked for, and
    /// the next one to try.
    placeholders: Option<(HashSet<i16>, i16)>,
    /// The `locationDef` names met so far, each with its location: read once, for a short name can
    /// stand for a long text.
    locations: HashMap<String, Coordinates>,
    /// The `anchorDef` names with a variable value, each with its anchor as written.
    anchors: HashMap<String, String>,
    /// The tables met in blocks of which fea-rs keeps the last only.
    table_blocks: HashSet<&'static str>,
    /// The table fields given a variable value so far.
    variable_fields: HashSet<(Table, &'static str)>,
    /// How many variable values the table blocks have given so far.
    variables_read: usize,
    /// Where each file stands among the includes ([`include_places`]).
    places: HashMap<String, Place>,
    /// The declared language systems, once looked for.
    systems: Option<Systems>,
    /// Where the statement stands whose value each lifted table field has.
    field_places: HashMap<(Table, String), Place>,
    /// Where each `vmtx` statement stands, in the order they were read.
    vmtx_places: Vec<Place>,
    /// Where each anonymous block stands, in the order they were read.
    anonymous_places: Vec<Place>,
    max_messages: usize,
    /// How many more names glyph ranges may be expanded to.
    range_members: usize,
    /// How many more bytes rewrites that copy text (variable values, ranges, named anchors,
    /// in-line attachments) may write.
    room: usize,
    errors: Vec<Diagnostic>,
    /// The lookups made for in-line contextual attachment rules so far.
    inline_lookups: usize,
    /// The numbers behind `inline_attachment_` in the code as written, once looked for.
    inline_names: Option<HashSet<usize>>,
    /// The glyphs that have a `VertOriginY` (`true`) or `VertAdvanceY` statement already.
    vmtx_seen: HashSet<(GlyphId16, bool)>,
    out: Lifted,
}

/// The file being read.
struct File<'a> {
    path: &'a str,
    text: &'a str,
    edits: Vec<Edit>,
    /// Where the outermost open block's statement starts, while a block is open.
    outer: Option<usize>,
    /// The `lookupflag` statement in force in each open block; empty for none.
    flags: Vec<Rc<str>>,
    /// The script and language the outermost open block's statements have set.
    system: Option<System>,
}

/// A glyph range in the tokens of a statement: those it takes, and what is written for it.
struct FoundRange {
    first: usize,
    last: usize,
    with: String,
}

impl<'a> Lifter<'a> {
    fn new(files: &'a Loaded, order: &'a GlyphOrder, limits: &Limits, locations: HashMap<String, Coordinates>) -> Self {
        Self {
            files,
            order,
            revision: RevisionRule::default(),
            texts: BTreeMap::new(),
            placeholders: None,
            locations,
            anchors: HashMap::new(),
            table_blocks: HashSet::new(),
            variable_fields: HashSet::new(),
            variables_read: 0,
            places: HashMap::new(),
            systems: None,
            field_places: HashMap::new(),
            vmtx_places: Vec::new(),
            anonymous_places: Vec::new(),
            max_messages: limits.diagnostics.max(1),
            range_members: limits.class_members,
            room: limits.text_bytes,
            errors: Vec::new(),
            inline_lookups: 0,
            inline_names: None,
            vmtx_seen: HashSet::new(),
            out: Lifted {
                files: files.clone(),
                spliced: SpliceMap::default(),
                cuts: HashMap::new(),
                rules_left_out: Vec::new(),
                features_left_out: Vec::new(),
                aliases: HashMap::new(),
                dialect: HashMap::new(),
                values: HashMap::new(),
                edits: HashMap::new(),
                hhea: MetricsValues::default(),
                vhea: MetricsValues::default(),
                os2: Os2Values::default(),
                vmtx: Vec::new(),
                vmtx_count: 0,
                carets: HashMap::new(),
                variables: Vec::new(),
                anonymous: Vec::new(),
                warnings: Vec::new(),
                anonymous_warnings: Vec::new(),
            },
        }
    }
}

impl Lifted {
    /// Numbers the `vmtx` statements and lists the anonymous blocks in code order, from where each
    /// stands, both lists in the order the statements were read.
    fn in_code_order(&mut self, vmtx: &[Place], anonymous: &[Place]) {
        let mut order: Vec<usize> = (0..vmtx.len()).collect();
        order.sort_by_key(|i| vmtx.get(*i));
        let mut number = vec![0u32; vmtx.len()];
        for (n, i) in order.into_iter().enumerate() {
            if let (Some(slot), Ok(n)) = (number.get_mut(i), u32::try_from(n)) {
                *slot = n;
            }
        }
        let renumber = |place: &mut u32| {
            if let Some(n) = usize::try_from(*place).ok().and_then(|i| number.get(i)) {
                *place = *n;
            }
        };
        self.vmtx.iter_mut().for_each(|(_, _, place, _)| renumber(place));
        for variable in &mut self.variables {
            if let Slot::Vmtx(_, _, place) = &mut variable.slot {
                renumber(place);
            }
        }
        let mut blocks: Vec<(Option<&Place>, AnonymousBlock)> =
            std::mem::take(&mut self.anonymous).into_iter().enumerate().map(|(i, block)| (anonymous.get(i), block)).collect();
        blocks.sort_by(|a, b| a.0.cmp(&b.0));
        self.anonymous = blocks.into_iter().map(|(_, block)| block).collect();
    }
}

impl Lifter<'_> {
    /// Where byte `at` of the file `path` stands in the code.
    fn place(&self, path: &str, at: usize) -> Place {
        let mut place = self.places.get(path).cloned().unwrap_or_default();
        place.push(at);
        place
    }

    /// Whether the statement at `at` states `keyword` of `table` later in the code than those read
    /// before it; the files are not read in the order their includes put them.
    fn is_latest(&mut self, path: &str, table: Table, keyword: &str, at: usize) -> bool {
        let place = self.place(path, at);
        let key = (table, keyword.to_string());
        if self.field_places.get(&key).is_some_and(|known| *known > place) {
            return false;
        }
        self.field_places.insert(key, place);
        true
    }

    fn error(&mut self, path: &str, span: Range<usize>, message: impl Into<String>) {
        if self.errors.len() < self.max_messages {
            self.errors.push(Diagnostic::at(path, span, Severity::Error, message));
        }
    }

    fn warn(&mut self, path: &str, span: Range<usize>, message: impl Into<String>) {
        if self.out.warnings.len() < self.max_messages {
            self.out.warnings.push(Diagnostic::at(path, span, Severity::Warning, message));
        }
    }

    fn file(&mut self, path: &str, text: &str) {
        let mut file = File { path, text, edits: Vec::new(), outer: None, flags: Vec::new(), system: None };
        let mark = byte_order_mark(text);
        if mark > 0 {
            file.edits.push(Edit { range: 0..mark, with: " ".repeat(mark) });
        }
        self.scan(&mut file);
        let File { mut edits, .. } = file;
        // The lookup of an in-line attachment rule goes in at its block's start, before text that
        // earlier edits changed.
        edits.sort_by_key(|e| e.range.start);
        if edits.is_empty() {
            return;
        }
        let (rewritten, placed) = rewrite(text, edits);
        self.texts.insert(path.to_string(), Arc::from(rewritten));
        self.out.edits.insert(path.to_string(), placed);
    }

    fn scan(&mut self, file: &mut File<'_>) {
        let text = file.text;
        let bytes = text.as_bytes();
        let mut blocks: Vec<Option<Table>> = Vec::new();
        let mut statement: Vec<Tok> = Vec::new();
        let mut whole = true;
        // After a block's closing brace: its label, up to the semicolon.
        let mut label = false;
        let mut unterminated = false;
        let mut pos = byte_order_mark(text);
        while let Some(tok) = next_token(bytes, pos) {
            pos = tok.end.max(pos + 1);
            let table = blocks.last().copied().flatten();
            if tok.kind == Kind::Word {
                // fea-rs reads on through a comment or string that starts right behind a name.
                if matches!(bytes.get(tok.end), Some(b'#' | b'"')) {
                    file.edits.push(Edit { range: tok.end..tok.end, with: " ".into() });
                }
                if tok.end.saturating_sub(tok.start) > MAX_HYPHENATED && word(text, tok).contains('-') {
                    self.error(file.path, tok.start..tok.end, format!("a glyph name or range may have at most {MAX_HYPHENATED} bytes"));
                    statement.clear();
                    whole = false;
                    continue;
                }
            }
            match tok.kind {
                Kind::Punct(b'{') => {
                    let first = statement.first().copied();
                    let top = blocks.is_empty() && !label && !unterminated;
                    if let Some(first) = first.filter(|t| top && matches!(word(text, *t), "anon" | "anonymous")) {
                        if let Some(span) = anonymous_block(text, first.start) {
                            pos = span.end.max(pos);
                            self.anonymous(file, first.start, span);
                            statement.clear();
                            whole = true;
                            continue;
                        }
                        unterminated = true;
                    }
                    let named = match statement.as_slice() {
                        [keyword, tag] if !label && word(text, *keyword) == "table" => Some(match word(text, *tag) {
                            "hhea" => Table::Hhea,
                            "vhea" => Table::Vhea,
                            "OS/2" => Table::Os2,
                            "GDEF" => Table::Gdef,
                            "BASE" => Table::Base,
                            "name" => Table::Name,
                            "vmtx" => Table::Vmtx,
                            "head" => Table::Head,
                            _ => Table::Other,
                        }),
                        _ => table,
                    };
                    if let (true, false, [keyword, tag]) = (blocks.is_empty(), label, statement.as_slice())
                        && word(text, *keyword) == "table"
                        && let Some(name) = ["BASE", "GDEF", "OS/2", "STAT", "head"].into_iter().find(|name| *name == word(text, *tag))
                        && !self.table_blocks.insert(name)
                    {
                        let message = format!("the code has more than one `table {name}` block; only the last one counts");
                        self.warn(file.path, keyword.start..tag.end, message);
                    }
                    // The nesting check of `resolve` bounds the depth.
                    if blocks.is_empty() {
                        file.outer = Some(statement.first().map_or(tok.start, |t| t.start));
                        file.system = None;
                    }
                    let inherited = file.flags.last().cloned().unwrap_or_else(|| Rc::from(""));
                    file.flags.push(inherited);
                    blocks.push(named);
                    statement.clear();
                    whole = true;
                    label = false;
                }
                Kind::Punct(b'}') => {
                    blocks.pop();
                    // The flags a lookup block sets stay in force in the feature around it.
                    if let (Some(inner), Some(around)) = (file.flags.pop(), file.flags.last_mut()) {
                        *around = inner;
                    }
                    if blocks.is_empty() {
                        file.outer = None;
                    }
                    statement.clear();
                    whole = true;
                    label = true;
                }
                Kind::Punct(b';') => {
                    if whole && !label {
                        self.statement(file, &statement, tok.end, table);
                        self.block_state(file, &statement);
                    } else if let Some(first) = statement.first().filter(|t| !whole && word(text, **t) == "ignore") {
                        // fea-rs reads the rest of the statement again for each of its patterns.
                        self.error(file.path, first.start..tok.end, format!("a statement may have at most {MAX_STATEMENT_TOKENS} glyphs and marks"));
                    }
                    statement.clear();
                    whole = true;
                    label = false;
                }
                Kind::Word if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                    // The path may hold any character.
                    let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { break };
                    pos = tok.end.saturating_add(len).saturating_add(1);
                }
                Kind::Str if self.quoted_tag(file, &statement, label, tok) => {
                    statement.push(Tok { kind: Kind::Word, start: tok.start + 1, end: tok.end - 1 });
                }
                _ if statement.len() < MAX_STATEMENT_TOKENS => statement.push(tok),
                _ => whole = false,
            }
        }
    }

    /// Follows the statements that set the lookup flags in force: `lookupflag`, and `script`,
    /// which clears them unless the script's default language is in force already.
    fn block_state(&mut self, file: &mut File<'_>, tokens: &[Tok]) {
        let text = file.text;
        let Some((first, rest)) = tokens.split_first() else { return };
        let tag = || rest.first().and_then(|t| crate::dialect::tag(word(text, *t)));
        match word(text, *first) {
            "lookupflag" if !file.flags.is_empty() => {
                let flags = self.joined(file.path, text, tokens);
                if let Some(in_force) = file.flags.last_mut() {
                    *in_force = Rc::from(flags);
                }
            }
            "script" => {
                let Some(system) = tag().map(|script| (script, Tag::new(b"dflt"))) else { return };
                if self.system(file) != system {
                    file.flags.iter_mut().for_each(|flags| *flags = Rc::from(""));
                }
                file.system = Some(system);
            }
            "language" => {
                let (script, _) = self.system(file);
                file.system = tag().map(|language| (script, language)).or(file.system);
            }
            _ => {}
        }
    }

    /// The script and language in force in the open block: until a statement sets them, those of the
    /// first language system declared before it.
    fn system(&mut self, file: &File<'_>) -> System {
        if let Some(system) = file.system {
            return system;
        }
        let at = self.place(file.path, file.outer.unwrap_or(0));
        let (files, places) = (self.files, &self.places);
        self.systems.get_or_insert_with(|| Systems::read(files, places)).first_before(&at)
    }

    /// Whether `bytes` more of copied text fit; an error when they do not.
    fn takes(&mut self, path: &str, span: Range<usize>, bytes: usize) -> bool {
        let Some(room) = self.room.checked_sub(bytes) else {
            self.error(
                path,
                span,
                "the feature code grows too large when its variable values, ranges, named anchors and in-line rules are written out",
            );
            return false;
        };
        self.room = room;
        true
    }

    fn anonymous(&mut self, file: &mut File<'_>, start: usize, span: AnonymousSpan) {
        let text = file.text;
        let tag = text.get(span.tag.clone()).unwrap_or("").to_string();
        let content = text.get(span.content.clone()).unwrap_or("");
        file.edits.push(Edit { range: start..span.end, with: blank(text.get(start..span.end).unwrap_or("")) });
        if self.out.anonymous_warnings.len() < self.max_messages {
            let quoted: String = content.char_indices().take_while(|(i, _)| *i < MAX_QUOTED).map(|(_, c)| c).collect();
            let cut = if quoted.len() < content.len() { " (cut)" } else { "" };
            let message = format!("the anonymous block `{tag}` is not compiled; its text is{cut}:\n{quoted}");
            self.out.anonymous_warnings.push(Diagnostic::at(file.path, start..span.end, Severity::Warning, message));
        }
        let place = self.place(file.path, start);
        self.anonymous_places.push(place);
        self.out.anonymous.push(AnonymousBlock { tag, text: content.to_string() });
    }

    /// One statement: its tokens without the semicolon, which ends at `end`.
    fn statement(&mut self, file: &mut File<'_>, tokens: &[Tok], end: usize, table: Option<Table>) {
        let edits_before = file.edits.len();
        if matches!(table, None | Some(Table::Gdef)) {
            self.glyph_ranges(file, tokens);
        }
        let ranges = file.edits.len();
        self.dispatch(file, tokens, end, table);
        // A range rewrite inside text another rewrite replaced is dropped; fea-rs reports the range.
        if file.edits.len() > ranges && ranges > edits_before {
            let mut all = file.edits.split_off(edits_before);
            all.sort_by_key(|e| (e.range.start, e.range.end));
            let mut kept: Vec<Edit> = Vec::with_capacity(all.len());
            for edit in all {
                match kept.last() {
                    Some(last) if edit.range.start < last.range.end => {
                        if edit.range.end - edit.range.start >= last.range.end - last.range.start {
                            kept.pop();
                            kept.push(edit);
                        }
                    }
                    _ => kept.push(edit),
                }
            }
            file.edits.extend(kept);
        }
    }

    fn dispatch(&mut self, file: &mut File<'_>, tokens: &[Tok], end: usize, table: Option<Table>) {
        let Some((first, rest)) = tokens.split_first() else { return };
        let keyword = word(file.text, *first);
        let span = first.start..end;
        if keyword == "locationDef" && table.is_none() {
            if file.outer.is_some() {
                return self.error(file.path, span, "a locationDef statement must stand outside every block");
            }
            // Read by `location_def`.
            return self.remove(file, span);
        }
        if keyword == "anchorDef" && table.is_none() && file.outer.is_none() && varies(file.text, rest) {
            // Read by `anchor_def`.
            return self.remove(file, span);
        }
        if let Some(t) = table.filter(|_| !rest.first().is_some_and(|t| t.is(b'(')))
            && let Some(&(_, name, _)) = VARIABLE_FIELDS.iter().find(|(f, k, _)| *f == t && *k == keyword)
            && self.is_latest(file.path, t, name, span.start)
            && self.variable_fields.remove(&(t, name))
        {
            // The later of two statements for a field counts.
            self.out.variables.retain(|v| v.slot != Slot::Field(t, name));
        }
        if let Some(t) = table.filter(|t| matches!(t, Table::Hhea | Table::Vhea | Table::Os2))
            && rest.first().is_some_and(|t| t.is(b'('))
            && let Some(&(_, name, _)) = VARIABLE_FIELDS.iter().find(|(f, k, _)| *f == t && *k == keyword)
        {
            return self.variable_field(file, t, name, rest, span);
        }
        if matches!((keyword, table), ("LigatureCaretByPos", Some(Table::Gdef)) | (_, Some(Table::Base))) && rest.iter().any(|t| t.is(b'(')) {
            return self.variable_placeholders(file, table, rest, span);
        }
        match (keyword, table) {
            ("CaretSlopeRise" | "CaretSlopeRun", Some(Table::Hhea | Table::Vhea)) | ("CaretOffset", Some(Table::Vhea)) => {
                let Some(value) = self.metric(file, rest, keyword, span.clone()) else { return };
                if !table.is_some_and(|t| self.is_latest(file.path, t, keyword, span.start)) {
                    return self.remove(file, span);
                }
                let values = if table == Some(Table::Hhea) { &mut self.out.hhea } else { &mut self.out.vhea };
                match keyword {
                    "CaretSlopeRise" => values.caret_slope_rise = Some(value),
                    "CaretSlopeRun" => values.caret_slope_run = Some(value),
                    _ => values.caret_offset = Some(value),
                }
                self.remove(file, span);
            }
            (_, Some(Table::Os2)) if OS2_FIELDS.iter().any(|(name, _)| *name == keyword) => {
                let Some(value) = self.metric(file, rest, keyword, span.clone()) else { return };
                if self.is_latest(file.path, Table::Os2, keyword, span.start)
                    && let Some(field) = os2_field(&mut self.out.os2, keyword)
                {
                    *field = Some(value);
                }
                self.remove(file, span);
            }
            ("FSType" | "fsType", Some(Table::Os2)) => self.fs_type(file, keyword, rest, span),
            ("FontRevision", Some(Table::Head)) => self.font_revision(file, rest),
            ("LigatureCaretByDev", Some(Table::Gdef)) => self.device_carets(file, *first, rest, span),
            ("VertOriginY", Some(Table::Vmtx)) => self.vmtx(file, VmtxField::Origin, keyword, rest, span),
            ("VertAdvanceY", Some(Table::Vmtx)) => self.vmtx(file, VmtxField::Advance, keyword, rest, span),
            ("rsub" | "reversesub", None) => {
                let by = top_level(rest).position(|t| word(file.text, *t) == "by");
                let deletes = match by {
                    Some(at) => top_level(rest).nth(at + 1).is_some_and(|t| word(file.text, *t) == "NULL"),
                    None => !top_level(rest).any(|t| word(file.text, *t) == "from"),
                };
                if deletes {
                    self.error(
                        file.path,
                        span,
                        "a reverse chaining substitution cannot delete a glyph: the lookup type has no way to write it; give the replacement after `by`",
                    );
                }
            }
            ("except", None) => self.except(file, *first, rest, span),
            ("ignore", None) => self.ignore_patterns(file, rest),
            ("pos" | "position", None) if self.inline_attachment(file, rest, span.clone()) => {}
            ("pos" | "position", None) if self.bare_value_record(file, rest) => {}
            ("nameid", Some(Table::Name)) if self.reserved_name_id(file, rest, span.clone()) => self.remove(file, span),
            _ if !self.anchors.is_empty() => self.expand_anchors(file, tokens),
            _ => {}
        }
    }

    /// A quoted tag in the position of a bare one (`feature "liga" { … } "liga";`, older feature
    /// files): the quotes become spaces. `true` when `tok` was one.
    fn quoted_tag(&mut self, file: &mut File<'_>, statement: &[Tok], label: bool, tok: Tok) -> bool {
        let text = file.text;
        let first = statement.first().map_or("", |t| word(text, *t));
        let place = label
            || match first {
                "feature" | "script" | "language" => statement.len() == 1,
                "languagesystem" => statement.len() <= 2,
                _ => false,
            };
        let inner = tok.start.checked_add(1).and_then(|s| text.get(s..tok.end.saturating_sub(1))).unwrap_or("");
        let bare = inner.trim_end_matches(' ');
        let fits = tok.end > tok.start + 1 && text.as_bytes().get(tok.end - 1) == Some(&b'"') && inner.len() <= 4;
        if !place || !fits || bare.is_empty() || !bare.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return false;
        }
        file.edits.push(Edit { range: tok.start..tok.end, with: format!(" {inner} ") });
        self.warn(
            file.path,
            tok.start..tok.end,
            format!(
                "the quoted tag {} is read as the tag `{bare}`; older feature files quote tags, current ones do not",
                text.get(tok.start..tok.end).unwrap_or("")
            ),
        );
        true
    }

    /// `pos <glyph or class> 80 0 -160 0;` (files before version 1.2) as `pos … <80 0 -160 0>;`.
    fn bare_value_record(&mut self, file: &mut File<'_>, rest: &[Tok]) -> bool {
        let text = file.text;
        let Some(split) = rest.len().checked_sub(4).filter(|n| *n >= 1) else { return false };
        let (target, numbers) = rest.split_at(split);
        let number = |t: &Tok| t.kind == Kind::Word && word(text, *t).parse::<i32>().is_ok();
        if !numbers.iter().all(number) {
            return false;
        }
        let glyph = match target {
            [one] => one.kind == Kind::Word,
            [open, .., close] => open.is(b'[') && close.is(b']') && !target.iter().any(|t| t.is(b'\'')),
            [] => false,
        };
        let (Some(from), Some(to)) = (numbers.first(), numbers.last()) else { return false };
        if !glyph {
            return false;
        }
        let record = text.get(from.start..to.end).unwrap_or("");
        file.edits.push(Edit { range: from.start..to.end, with: format!("<{record}>") });
        self.warn(file.path, from.start..to.end, "a value record without angle brackets is read as `<…>`; older feature files write it so");
        true
    }

    /// `nameid 1 …;` to `nameid 6 …;` name what the font compiler sets, and are dropped with a
    /// warning. `true` when this one is.
    fn reserved_name_id(&mut self, file: &mut File<'_>, rest: &[Tok], span: Range<usize>) -> bool {
        let number = |text: &str| match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None if text.starts_with('0') => u32::from_str_radix(text, 8).ok(),
            None => text.parse().ok(),
        };
        let Some(id) = rest.first().and_then(|t| number(word(file.text, *t))).filter(|id| (1..=6).contains(id)) else { return false };
        self.warn(file.path, span, format!("name ID {id} is set by the font compiler; the record is dropped"));
        true
    }

    /// Writes out the glyph ranges of a statement that fea-rs does not read as the feature file
    /// specification has them.
    fn glyph_ranges(&mut self, file: &mut File<'_>, tokens: &[Tok]) {
        for found in self.ranges(file.path, file.text, tokens, true) {
            if let (Some(first), Some(last)) = (tokens.get(found.first), tokens.get(found.last)) {
                file.edits.push(Edit { range: first.start..last.end, with: found.with });
            }
        }
    }

    /// The glyph ranges in the classes of `tokens` that are written out, in order: those with
    /// members missing from the font (`[a.sc-c.sc]`), as the members that exist, and those that
    /// count up (`[g01 - g03]`), of which fea-rs leaves out the last member. With `warn`, a
    /// message about each that lacks members or whose ends differ in too many digits.
    fn ranges(&mut self, path: &str, text: &str, tokens: &[Tok], warn: bool) -> Vec<FoundRange> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            let first = i;
            i += 1;
            match tok.kind {
                Kind::Punct(b'[') => depth += 1,
                Kind::Punct(b']') => depth = depth.saturating_sub(1),
                Kind::Word if depth > 0 => {
                    let name = word(text, tok);
                    let bare = name.strip_prefix('\\').unwrap_or(name);
                    // A class name, or a CID.
                    if name.starts_with('@') || (bare.len() < name.len() && bare.starts_with(|c: char| c.is_ascii_digit())) {
                        continue;
                    }
                    if self.range_members == 0 {
                        self.error(path, tok.start..tok.end, TOO_MANY_MEMBERS);
                        continue;
                    }
                    let next = |at: usize| tokens.get(at).map_or("", |t| word(text, *t));
                    let (range, last) = match next(i) {
                        "-" => (expand(bare, next(i + 1).trim_start_matches('\\')), i + 1),
                        to if to.len() > 1 && to.starts_with('-') && !self.order.has_name(to) => (expand(bare, to.trim_start_matches('-')), i),
                        _ if bare.contains('-') && !self.order.has_name(bare) => (split_range(self.order, bare), first),
                        _ => continue,
                    };
                    let (Some(range), Some(end)) = (range, tokens.get(last).map(|t| t.end)) else { continue };
                    let span = tok.start..end;
                    i = last + 1;
                    let Some(left) = self.range_members.checked_sub(range.names.len()) else {
                        self.range_members = 0;
                        self.error(path, span, TOO_MANY_MEMBERS);
                        continue;
                    };
                    self.range_members = left;
                    let kept: Vec<&str> = range.names.iter().map(String::as_str).filter(|n| self.order.has_name(n)).collect();
                    let missing = range.names.len() - kept.len();
                    if missing == 0 && !range.counts {
                        continue;
                    }
                    if range.digits > MAX_RANGE_DIGITS {
                        if warn {
                            let written = text.get(span.clone()).unwrap_or(name);
                            self.error(path, span, format!("the ends of the range {written} may differ in at most {MAX_RANGE_DIGITS} digits"));
                        }
                        continue;
                    }
                    let with = kept.join(" ");
                    if !self.takes(path, span.clone(), with.len()) {
                        continue;
                    }
                    if missing > 0 && warn {
                        let written = text.get(span.clone()).unwrap_or(name);
                        self.warn(path, span, format!("the range {written} leaves out glyphs the font does not have ({missing})"));
                    }
                    out.push(FoundRange { first, last, with });
                }
                _ => {}
            }
        }
        out
    }

    /// A field of `hhea`, `vhea` or `OS/2` given as a variable value: `keyword (…)`.
    fn variable_field(&mut self, file: &mut File<'_>, table: Table, keyword: &'static str, rest: &[Tok], span: Range<usize>) {
        let [open, inner @ .., close] = rest else { return };
        if !open.is(b'(') || !close.is(b')') {
            return self.error(file.path, span, format!("{keyword} takes one number, or one variable value in parentheses"));
        }
        let Some(scalar) = self.scalar(file, inner, span.clone()) else { return };
        if !self.is_latest(file.path, table, keyword, span.start) {
            return self.remove(file, span);
        }
        if self.room_for_variable(file.path, span.clone()) {
            self.out.variables.retain(|v| v.slot != Slot::Field(table, keyword));
            self.variable_fields.insert((table, keyword));
            self.out.variables.push(Variable { slot: Slot::Field(table, keyword), scalar, file: file.path.to_string(), span: span.clone() });
            self.remove(file, span);
        }
    }

    /// The variable values of a `LigatureCaretByPos` or `BASE` statement, each written as a
    /// placeholder number.
    fn variable_placeholders(&mut self, file: &mut File<'_>, table: Option<Table>, rest: &[Tok], span: Range<usize>) {
        let mut edits = Vec::new();
        let mut i = 0usize;
        while let Some(tok) = rest.get(i) {
            if !tok.is(b'(') {
                i += 1;
                continue;
            }
            let Some(close) = rest.get(i..).and_then(|r| r.iter().position(|t| t.is(b')'))).map(|n| i.saturating_add(n)) else {
                return self.error(file.path, span, "a variable value is not closed by `)`");
            };
            let (Some(inner), Some(end)) = (rest.get(i + 1..close), rest.get(close)) else { return };
            let range = tok.start..end.end;
            let Some(scalar) = self.scalar(file, inner, range.clone()) else { return };
            if !self.room_for_variable(file.path, range.clone()) {
                return;
            }
            let Some(placeholder) = self.placeholder() else {
                return self.error(file.path, range, "the code uses every number a variable value could stand in for");
            };
            let slot = if table == Some(Table::Base) { Slot::Base(placeholder) } else { Slot::Caret(placeholder) };
            self.out.variables.push(Variable { slot, scalar, file: file.path.to_string(), span: range.clone() });
            edits.push(Edit { range, with: placeholder.to_string() });
            i = close.saturating_add(1);
        }
        file.edits.append(&mut edits);
    }

    /// `VertOriginY <glyph> <value>;` or `VertAdvanceY <glyph> <value>;`, the value a number or a
    /// variable value in parentheses.
    fn vmtx(&mut self, file: &mut File<'_>, field: VmtxField, keyword: &str, rest: &[Tok], span: Range<usize>) {
        let Some((glyph, value)) = rest.split_first() else {
            return self.error(file.path, span, format!("{keyword} takes a glyph name and a number"));
        };
        if glyph.kind != Kind::Word || value.is_empty() {
            return self.error(file.path, span, format!("{keyword} takes a glyph name and a number"));
        }
        let name = word(file.text, *glyph);
        let Some(id) = self.order.id(name.strip_prefix('\\').unwrap_or(name)) else {
            return self.error(file.path, glyph.start..glyph.end, format!("{keyword} names the glyph `{name}`, which the font does not have"));
        };
        if usize::try_from(self.out.vmtx_count).map_or(true, |n| n >= MAX_VMTX_VALUES) {
            return self.error(file.path, span, format!("the vmtx block has more than {MAX_VMTX_VALUES} statements"));
        }
        if !self.vmtx_seen.insert((id, field == VmtxField::Origin)) {
            self.warn(file.path, span.clone(), format!("`{name}` has a {keyword} already; this one counts"));
        }
        let place = self.out.vmtx_count;
        self.out.vmtx_count = place.saturating_add(1);
        let stands = self.place(file.path, span.start);
        self.vmtx_places.push(stands);
        if let [open, inner @ .., close] = value
            && open.is(b'(')
        {
            if !close.is(b')') {
                return self.error(file.path, span, format!("{keyword} takes one number, or one variable value in parentheses"));
            }
            let Some(scalar) = self.scalar(file, inner, span.clone()) else { return };
            if !self.room_for_variable(file.path, span.clone()) {
                return;
            }
            self.out.variables.push(Variable { slot: Slot::Vmtx(field, id, place), scalar, file: file.path.to_string(), span: span.clone() });
        } else {
            let Some(number) = self.metric(file, value, keyword, span.clone()) else { return };
            if field == VmtxField::Advance && number < 0 {
                return self.error(file.path, span, format!("{keyword} cannot be negative"));
            }
            self.out.vmtx.push((field, id, place, number));
        }
        self.remove(file, span);
    }

    fn room_for_variable(&mut self, path: &str, span: Range<usize>) -> bool {
        let room = self.variables_read < MAX_TABLE_VARIABLES;
        self.variables_read = self.variables_read.saturating_add(1);
        if !room {
            self.error(path, span, format!("the code has more than {MAX_TABLE_VARIABLES} variable values in table blocks"));
        }
        room
    }

    fn scalar(&mut self, file: &File<'_>, inner: &[Tok], span: Range<usize>) -> Option<Scalar> {
        match parse_scalar(file.text, inner, &self.locations) {
            Ok(scalar) => Some(scalar),
            Err(why) => {
                self.error(file.path, span, why);
                None
            }
        }
    }

    /// The rewrites of the variable values of one file outside its table blocks, in order: in a
    /// static font each value's number at the font's location, in a variable font the forms
    /// fea-rs does not read (see the module text). A value fea-rs reads as written stays.
    fn variable_values(&mut self, path: &str, text: &str, scope: Scope) -> Vec<Edit> {
        let bytes = text.as_bytes();
        let mut edits = Vec::new();
        // Per open block: whether it is a table block or inside one.
        let mut tables: Vec<bool> = Vec::new();
        // The statement so far: its first two tokens, how many there are, and the last two.
        let mut head: [Option<Tok>; 2] = [None; 2];
        let mut count = 0usize;
        let mut last: [Option<Tok>; 2] = [None; 2];
        // Kerning states the same value for many pairs.
        let mut known: HashMap<(&str, usize), Option<String>> = HashMap::new();
        let is_word = |tok: Option<Tok>, names: &[&str]| tok.is_some_and(|t| names.contains(&word(text, t)));
        let mut pos = byte_order_mark(text);
        while let Some(tok) = next_token(bytes, pos) {
            pos = tok.end.max(pos + 1);
            let in_table = tables.last().copied().unwrap_or(false);
            match tok.kind {
                Kind::Punct(b'{') => {
                    let anonymous = head[0].filter(|t| tables.is_empty() && is_word(Some(*t), &["anon", "anonymous"]));
                    if let Some(span) = anonymous.and_then(|t| anonymous_block(text, t.start)) {
                        pos = span.end.max(pos);
                    } else {
                        tables.push(in_table || (count == 2 && is_word(head[0], &["table"])));
                    }
                    (head, count, last) = ([None; 2], 0, [None; 2]);
                    continue;
                }
                Kind::Punct(b'}') => {
                    tables.pop();
                    (head, count, last) = ([None; 2], 0, [None; 2]);
                    continue;
                }
                Kind::Punct(b';') => {
                    (head, count, last) = ([None; 2], 0, [None; 2]);
                    continue;
                }
                Kind::Word if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                    let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { break };
                    pos = tok.end.saturating_add(len).saturating_add(1);
                    continue;
                }
                Kind::Punct(b'(') if !in_table => {
                    // One that is not closed, or holds another, is left to fea-rs, which refuses it.
                    if let Some((inner, end)) = parenthesised(bytes, tok.end) {
                        pos = end;
                        let anchor = is_word(last[1], &["anchor"]) && last[0].is_some_and(|t| t.is(b'<'));
                        let per_location = if anchor || is_word(head[0], &["anchorDef"]) { 2 } else { 4 };
                        let written = text.get(tok.start..end).unwrap_or("");
                        let result = match known.get(&(written, per_location)) {
                            Some(with) => Ok(with.clone()),
                            None => self.variable_value(text, &inner, per_location, scope).inspect(|with| {
                                known.insert((written, per_location), with.clone());
                            }),
                        };
                        match result {
                            Ok(Some(with)) => {
                                // A short name can stand for a long location.
                                if !self.takes(path, tok.start..end, with.len()) {
                                    return edits;
                                }
                                edits.push(Edit { range: tok.start..end, with });
                            }
                            Ok(None) => {}
                            Err(why) => self.error(path, tok.start..end, why),
                        }
                    }
                }
                _ => {}
            }
            if let Some(slot) = head.get_mut(count) {
                *slot = Some(tok);
            }
            count = count.saturating_add(1);
            last = [last[1], Some(tok)];
        }
        edits
    }

    /// What the variable value of the tokens inside its parentheses is written as; `None` to
    /// leave it as it is. A value per location has `per_location` numbers at each.
    fn variable_value(&self, text: &str, inner: &[Tok], per_location: usize, scope: Scope) -> Result<Option<String>, String> {
        let records = inner.iter().any(|t| t.is(b'<'));
        let named_or_nudged = inner.iter().any(|t| {
            let coordinate = word(text, *t).split(':').next().unwrap_or("");
            coordinate.starts_with('@') || coordinate.ends_with(['+', '-'])
        });
        // fea-rs reads a design coordinate as the axis's converter has it ([`crate::variations::Info::converter_design`]).
        let turned = scope.info.is_some_and(Info::any_falls)
            && inner.iter().any(|t| word(text, *t).split(':').next().is_some_and(|coordinate| coordinate.ends_with('d')));
        if scope.info.is_some_and(Info::is_part) {
            // Every value is taken over the font's own axes. What is no variable value is left for fea-rs, which refuses it.
            if !records && !named_or_nudged && parse_scalar(text, inner, &self.locations).is_err() {
                return Ok(None);
            }
        } else if !records && !named_or_nudged && scope.at.is_none() {
            // One that is the same everywhere is a plain number, as for feaLib; fea-rs 1.0.0 gives
            // it deltas of zero. What is wrong with a value is left for fea-rs to say.
            let same = scope.info.and_then(|info| {
                let scalar = parse_scalar(text, inner, &self.locations).ok()?;
                let (_, value) = scalar.values.first()?;
                (scalar.values.iter().all(|(_, v)| v == value) && info.resolve_scalar(&scalar).is_ok()).then(|| value.to_string())
            });
            if same.is_some() || !turned {
                return Ok(same);
            }
        }
        let scalars =
            if records { parse_records(text, inner, per_location, &self.locations)? } else { vec![parse_scalar(text, inner, &self.locations)?] };
        let written = scalars.iter().map(|s| write_scalar(s, records, scope)).collect::<Result<Vec<_>, _>>()?.join(" ");
        Ok(Some(if records && per_location == 4 { format!("<{written}>") } else { written }))
    }

    /// Writes the name of a variable anchor in `<anchor TOP>` as the anchor, for fea-rs to read.
    fn expand_anchors(&mut self, file: &mut File<'_>, tokens: &[Tok]) {
        for (at, tok) in tokens.iter().enumerate() {
            let Some(size) = self.named_anchor(file.text, tokens, at).map(str::len) else { continue };
            let range = tok.start..tok.end;
            if !self.takes(file.path, range.clone(), size) {
                return;
            }
            let with = self.named_anchor(file.text, tokens, at).unwrap_or_default().to_string();
            file.edits.push(Edit { range, with });
        }
    }

    /// The anchor written for the token at `at` when it is the name in `<anchor TOP>` of a
    /// variable anchor.
    fn named_anchor(&self, text: &str, tokens: &[Tok], at: usize) -> Option<&str> {
        let anchor = self.anchors.get(word(text, *tokens.get(at)?))?;
        let opens = tokens.get(at.checked_sub(2)?)?.is(b'<') && word(text, *tokens.get(at.checked_sub(1)?)?) == "anchor";
        (opens && tokens.get(at.checked_add(1)?)?.is(b'>')).then_some(anchor.as_str())
    }

    /// The text of `tokens` as the rewritten code has it, with a space between each and marks
    /// left out: ranges and variable anchors written out.
    fn joined(&mut self, path: &str, text: &str, tokens: &[Tok]) -> String {
        let mut ranges = self.ranges(path, text, tokens, false).into_iter().peekable();
        let mut out = String::new();
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            let at = i;
            i += 1;
            if tok.is(b'\'') {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            if let Some(range) = ranges.next_if(|r| r.first == at) {
                out.push_str(&range.with);
                i = range.last + 1;
                continue;
            }
            let written = text.get(tok.start..tok.end).unwrap_or("");
            match self.named_anchor(text, tokens, at).map(str::len) {
                Some(size) if self.takes(path, tok.start..tok.end, size) => {
                    out.push_str(self.named_anchor(text, tokens, at).unwrap_or(written));
                }
                _ => out.push_str(written),
            }
        }
        out
    }

    /// `ignore sub a, x b' c;`: gives a pattern without a mark one behind its first glyph when
    /// another pattern of the statement has one. Where none has, fea-rs does the same itself.
    fn ignore_patterns(&mut self, file: &mut File<'_>, rest: &[Tok]) {
        let Some((verb, patterns)) = rest.split_first() else { return };
        if !matches!(word(file.text, *verb), "sub" | "substitute" | "pos" | "position") || !patterns.iter().any(|t| t.is(b'\'')) {
            return;
        }
        for pattern in patterns.split(|t| t.is(b',')).filter(|p| !p.iter().any(|t| t.is(b'\''))) {
            let Some(first) = items(pattern).and_then(|found| found.first().map(|i| i.end)) else { continue };
            file.edits.push(Edit { range: first..first, with: "'".into() });
            self.warn(file.path, first..first, "this pattern of the `ignore` statement has no marked glyph: its first glyph is read as marked");
        }
    }

    /// Hands `read` each statement outside every block of one file: its path, its text, the
    /// statement's tokens and the place behind its semicolon.
    fn definitions(&mut self, path: &str, text: &str, read: fn(&mut Self, &str, &str, &[Tok], usize)) {
        let bytes = text.as_bytes();
        let mut statement: Vec<Tok> = Vec::new();
        let mut depth = 0usize;
        let mut pos = byte_order_mark(text);
        while let Some(tok) = next_token(bytes, pos) {
            pos = tok.end.max(pos + 1);
            match tok.kind {
                Kind::Punct(b'{') => {
                    depth = depth.saturating_add(1);
                    statement.clear();
                }
                Kind::Punct(b'}') => {
                    depth = depth.saturating_sub(1);
                    statement.clear();
                }
                Kind::Punct(b';') => {
                    if depth == 0 {
                        read(self, path, text, &statement, tok.end);
                    }
                    statement.clear();
                }
                Kind::Word if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                    let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { break };
                    pos = tok.end.saturating_add(len).saturating_add(1);
                }
                _ if statement.len() < MAX_STATEMENT_TOKENS => statement.push(tok),
                _ => {}
            }
        }
    }

    /// `locationDef <location> @name;`
    fn location_def(&mut self, path: &str, text: &str, tokens: &[Tok], end: usize) {
        let Some((first, rest)) = tokens.split_first() else { return };
        if word(text, *first) != "locationDef" {
            return;
        }
        let span = first.start..end;
        let Some((name, location)) = rest.split_last() else {
            return self.error(path, span, "locationDef takes a location and a name, as in `locationDef wght=200,wdth=80 @light;`");
        };
        let Some(name) = word(text, *name).strip_prefix('@').filter(|n| location_name(n)) else {
            return self.error(path, span, "a location's name is `@`, then a letter or underscore, then letters, digits, underscores or periods");
        };
        let mut joined = String::new();
        for tok in location {
            match tok.kind {
                Kind::Word => joined.push_str(word(text, *tok)),
                Kind::Punct(b @ (b'=' | b',')) => joined.push(char::from(b)),
                _ => return self.error(path, span, "locationDef takes a location and a name, as in `locationDef wght=200,wdth=80 @light;`"),
            }
        }
        let coordinates = match parse_location(&joined, &HashMap::new()) {
            Ok(coordinates) => coordinates,
            Err(why) => return self.error(path, span, why),
        };
        if self.locations.len() >= MAX_LOCATION_NAMES {
            return self.error(path, span, format!("the code names more than {MAX_LOCATION_NAMES} locations"));
        }
        if self.locations.insert(name.to_string(), coordinates).is_some() {
            self.error(path, span, format!("the location `@{name}` is named twice"));
        }
    }

    /// `anchorDef (120 wght=900:130) 0 TOP;`: fea-rs takes plain numbers only in a named anchor.
    fn anchor_def(&mut self, path: &str, text: &str, tokens: &[Tok], end: usize) {
        let Some((first, rest)) = tokens.split_first() else { return };
        let Some((name, anchor)) = rest.split_last() else { return };
        if word(text, *first) != "anchorDef" || !varies(text, rest) {
            return;
        }
        let span = first.start..end;
        let name = word(text, *name);
        if name.is_empty() || anchor.is_empty() {
            return self.error(path, span, "anchorDef takes an x and a y coordinate and a name, as in `anchorDef (120 wght=900:130) 0 TOP;`");
        }
        if self.anchors.len() >= MAX_ANCHOR_NAMES {
            return self.error(path, span, format!("the code names more than {MAX_ANCHOR_NAMES} variable anchors"));
        }
        let parts: Vec<&str> = anchor.iter().map(|t| text.get(t.start..t.end).unwrap_or("")).collect();
        if self.anchors.insert(name.to_string(), parts.join(" ")).is_some() {
            self.error(path, span, format!("the anchor `{name}` is named twice"));
        }
    }

    /// The one number of a table field.
    fn metric(&mut self, file: &File<'_>, rest: &[Tok], keyword: &str, span: Range<usize>) -> Option<i16> {
        let value = match rest {
            [value] => word(file.text, *value).parse::<i64>().ok(),
            _ => None,
        };
        match value.map(i16::try_from) {
            Some(Ok(v)) => Some(v),
            Some(Err(_)) => {
                self.error(file.path, span, format!("the {keyword} value is outside -32768 to 32767"));
                None
            }
            None => {
                self.error(file.path, span, format!("{keyword} takes one whole number"));
                None
            }
        }
    }

    /// `fsType N;` and `FSType` with an octal (`010`) or hexadecimal (`0x0008`) number, written
    /// as fea-rs reads it. Anything else is left to fea-rs.
    fn fs_type(&mut self, file: &mut File<'_>, keyword: &str, rest: &[Tok], span: Range<usize>) {
        let [value] = rest else { return };
        let number = word(file.text, *value);
        if !number.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let (digits, radix) = match number.strip_prefix("0x").or_else(|| number.strip_prefix("0X")) {
            Some(hex) => (hex, 16),
            None if number.len() > 1 && number.starts_with('0') => (number, 8),
            None => (number, 10),
        };
        if keyword == "FSType" && radix == 10 {
            return;
        }
        let parsed = digits.bytes().all(|b| char::from(b).is_digit(radix)).then(|| u64::from_str_radix(digits, radix).ok()).flatten();
        let Some(parsed) = parsed else {
            return self.error(file.path, span, format!("`{number}` is not a decimal, octal (leading 0) or hexadecimal (leading 0x) number"));
        };
        file.edits.push(Edit { range: span.start..value.end, with: format!("FSType {parsed}") });
    }

    /// `FontRevision N.NNN;` as [`RevisionRule`] has it.
    fn font_revision(&mut self, file: &mut File<'_>, rest: &[Tok]) {
        let [value] = rest else { return };
        let (written, warnings) = self.revision.rewrite(word(file.text, *value));
        for message in warnings {
            self.warn(file.path, value.start..value.end, message);
        }
        if let Some(with) = written {
            file.edits.push(Edit { range: value.start..value.end, with });
        }
    }

    fn remove(&mut self, file: &mut File<'_>, span: Range<usize>) {
        let with = blank(file.text.get(span.clone()).unwrap_or(""));
        file.edits.push(Edit { range: span, with });
    }

    /// `LigatureCaretByDev <glyph or class> (<position> <device>)+;`
    fn device_carets(&mut self, file: &mut File<'_>, keyword: Tok, rest: &[Tok], span: Range<usize>) {
        const FORM: &str = "LigatureCaretByDev takes a glyph or a glyph class, then a position and a device table for each caret, \
             as in `LigatureCaretByDev f_i 300 <device 11 -1>;`";
        let Some(mut left) = items(rest).and_then(|found| found.first().map(|item| item.tokens)).and_then(|n| rest.get(n..)) else {
            return self.error(file.path, span, FORM);
        };
        let mut edits = vec![Edit { range: keyword.start..keyword.end, with: "LigatureCaretByPos".into() }];
        let mut found = false;
        while let Some((position, after)) = left.split_first() {
            let Some(value) = word(file.text, *position).parse::<i16>().ok() else { return self.error(file.path, span, FORM) };
            let close = after.iter().position(|t| t.is(b'>'));
            let device = match (after.split_first(), close) {
                (Some((open, _)), Some(close)) if open.is(b'<') => after.get(1..close),
                _ => None,
            };
            let (Some(device), Some(close)) = (device, close) else { return self.error(file.path, span, FORM) };
            let end = after.get(close).map_or(position.end, |t| t.end);
            let tail = blank(file.text.get(position.end..end).unwrap_or(""));
            let number = match device_table(file.text, device) {
                Ok(None) => value,
                Ok(Some(device)) => {
                    if self.out.carets.len() >= MAX_DEVICE_CARETS {
                        return self.error(file.path, span, format!("the code has more than {MAX_DEVICE_CARETS} ligature carets with device tables"));
                    }
                    let Some(placeholder) = self.placeholder() else {
                        return self.error(file.path, span, "the code uses every number a caret with a device table could stand in for");
                    };
                    self.out.carets.insert(placeholder, DeviceCaret { position: value, device });
                    placeholder
                }
                Err(why) => return self.error(file.path, position.start..end, why),
            };
            edits.push(Edit { range: position.start..end, with: format!("{number}{tail}") });
            found = true;
            left = after.get(close + 1..).unwrap_or(&[]);
        }
        if !found {
            return self.error(file.path, span, FORM);
        }
        file.edits.append(&mut edits);
    }

    /// A negative position the code does not use, to stand for a caret with a device table or a
    /// variable value. `None` when it uses all of them.
    fn placeholder(&mut self) -> Option<i16> {
        let files = self.files;
        let (used, next) = self.placeholders.get_or_insert_with(|| (files.values().flat_map(|t| negative_numbers(t)).collect(), i16::MIN));
        while used.contains(&*next) {
            *next = next.saturating_add(1);
        }
        // Only the negative numbers of the code were looked for.
        let found = Some(*next).filter(|n| *n < 0)?;
        *next = found.saturating_add(1);
        Some(found)
    }

    /// `except <pattern> (, <pattern>)* sub …;`
    fn except(&mut self, file: &mut File<'_>, keyword: Tok, rest: &[Tok], span: Range<usize>) {
        let text = file.text;
        let Some(at) = rest.iter().position(|t| matches!(word(text, *t), "sub" | "substitute" | "rsub" | "reversesub")) else { return };
        let (Some(patterns), Some(rule)) = (rest.get(..at), rest.get(at..)) else { return };
        let Some((verb, rule)) = rule.split_first() else { return };
        let mut edits = vec![Edit { range: keyword.start..keyword.end, with: "ignore sub".into() }];
        for pattern in patterns.split(|t| t.is(b',')) {
            let Some(found) = items(pattern) else { return };
            let Some(first) = found.first() else { return };
            if !found.iter().any(|i| i.marked) {
                edits.push(Edit { range: first.end..first.end, with: "'".into() });
            }
        }
        let Some(last) = patterns.last() else { return };
        edits.push(Edit { range: last.end..last.end, with: ";".into() });
        let by = rule.iter().position(|t| matches!(word(text, *t), "by" | "from"));
        if let (true, Some(by)) = (matches!(word(text, *verb), "sub" | "substitute"), by)
            && rule.get(by).is_some_and(|t| word(text, *t) == "by")
            && let Some(found) = rule.get(..by).and_then(items)
            && !found.iter().any(|i| i.marked)
        {
            edits.extend(found.iter().map(|i| Edit { range: i.end..i.end, with: "'".into() }));
        }
        file.edits.append(&mut edits);
        self.warn(
            file.path,
            span,
            "`except` is the form feature files had before version 1.2: write its sequences as `ignore sub …;` before the rule, and mark the rule's glyphs with `'`",
        );
    }
}

const SCALAR_FORM: &str = "a variable value is written `(default axis=coordinate:value …)`, as in `(40 wght=900:60)`";

/// The tokens from `pos` up to the closing parenthesis, and the place after it. `None` when the
/// statement ends or another parenthesis opens first, or there are too many.
fn parenthesised(bytes: &[u8], mut pos: usize) -> Option<(Vec<Tok>, usize)> {
    let mut tokens = Vec::new();
    while let Some(tok) = next_token(bytes, pos) {
        pos = tok.end.max(pos + 1);
        match tok.kind {
            Kind::Punct(b')') => return Some((tokens, tok.end)),
            Kind::Punct(b'(' | b';' | b'{' | b'}') => return None,
            _ if tokens.len() < MAX_STATEMENT_TOKENS => tokens.push(tok),
            _ => return None,
        }
    }
    None
}

/// The components of a value given whole at each location, `<1 2> wght=900:<3 4>` with `size`
/// numbers in each pair of angle brackets: one variable value per component.
fn parse_records(text: &str, tokens: &[Tok], size: usize, names: &HashMap<String, Coordinates>) -> Result<Vec<Scalar>, String> {
    let form = || {
        if size == 2 {
            "an anchor given per location is written `(<x y> axis=coordinate:<x y> …)`, as in `<anchor (<120 -20> wght=900:<140 -20>)>`".to_string()
        } else {
            "a value record given per location is written `(<a b c d> axis=coordinate:<a b c d> …)`, as in `(<0 0 20 0> wght=900:<0 0 30 0>)`"
                .to_string()
        }
    };
    let mut scalars = vec![Scalar::default(); size];
    let mut location = String::new();
    let mut count = 0usize;
    let mut rest = tokens;
    while let Some((tok, after)) = rest.split_first() {
        rest = after;
        match tok.kind {
            Kind::Word => location.push_str(word(text, *tok)),
            Kind::Punct(b @ (b'=' | b',')) => location.push(char::from(b)),
            Kind::Punct(b'<') => {
                let close = after.iter().position(|t| t.is(b'>')).ok_or_else(form)?;
                let numbers = after.get(..close).filter(|n| n.len() == size).ok_or_else(form)?;
                rest = after.get(close.saturating_add(1)..).unwrap_or(&[]);
                if count >= MAX_SCALAR_LOCATIONS {
                    return Err(format!("a variable value may list at most {MAX_SCALAR_LOCATIONS} locations"));
                }
                let coordinates = match location.strip_suffix(':') {
                    Some(location) => parse_location(location, names)?,
                    None if !location.is_empty() => return Err(form()),
                    None if scalars.first().is_some_and(|s| s.values.iter().any(|(l, _)| l.is_empty())) => {
                        return Err("a variable value gives its default value twice".into());
                    }
                    None => Vec::new(),
                };
                for (scalar, number) in scalars.iter_mut().zip(numbers) {
                    let value = word(text, *number).parse::<i64>().map_err(|_| form())?;
                    let value = i16::try_from(value).map_err(|_| format!("the value {value} is outside -32768 to 32767"))?;
                    scalar.values.push((coordinates.clone(), value));
                }
                location.clear();
                count = count.saturating_add(1);
            }
            _ => return Err(form()),
        }
    }
    if count == 0 || !location.is_empty() {
        return Err(form());
    }
    Ok(scalars)
}

/// `scalar` for fea-rs to read: its number at the location of a static font, else a variable
/// value. A `component` of a value per location that is the same everywhere is a plain number.
fn write_scalar(scalar: &Scalar, component: bool, scope: Scope) -> Result<String, String> {
    if let Some((info, at)) = scope.info.zip(scope.at) {
        return Ok(info.resolve_scalar(scalar)?.at(&at.0).to_string());
    }
    let native = scope.info.map(|info| info.native(scalar)).transpose()?;
    let scalar = native.as_deref().unwrap_or(scalar);
    if let (true, [(location, value)]) = (scope.info.is_some_and(Info::is_part), scalar.values.as_slice())
        && location.is_empty()
    {
        return Ok(value.to_string());
    }
    if let Some(info) = scope.info.filter(|_| component)
        && let Some((_, value)) = scalar.values.first()
        && scalar.values.iter().all(|(_, v)| v == value)
    {
        // Which refuses what a variable value may not be, as fea-rs does for the others.
        info.resolve_scalar(scalar)?;
        return Ok(value.to_string());
    }
    let mut values = Vec::with_capacity(scalar.values.len());
    for (location, value) in &scalar.values {
        if location.is_empty() {
            values.push(value.to_string());
            continue;
        }
        let mut axes = Vec::with_capacity(location.len());
        for c in location {
            let (at, unit) = match scope.info.filter(|_| c.nudge != 0) {
                Some(info) => (info.normalize(c)?, "n"),
                None => (
                    match (c.unit, scope.info) {
                        (Unit::Design, Some(info)) => info.converter_design(c.tag, c.value),
                        _ => c.value,
                    },
                    match c.unit {
                        Unit::User => "u",
                        Unit::Design => "d",
                        Unit::Normalized | Unit::Font => "n",
                    },
                ),
            };
            // Adding zero makes a negative zero a plain one.
            axes.push(format!("{}={}{unit}", c.tag.to_string().trim_end(), at + 0.0));
        }
        values.push(format!("{}:{value}", axes.join(",")));
    }
    Ok(format!("({})", values.join(" ")))
}

/// The variable value of the tokens inside its parentheses. `names` are the `locationDef`
/// locations.
fn parse_scalar(text: &str, tokens: &[Tok], names: &HashMap<String, Coordinates>) -> Result<Scalar, String> {
    let mut joined = String::new();
    let mut after_word = false;
    for tok in tokens {
        match tok.kind {
            Kind::Word => {
                if after_word {
                    joined.push(' ');
                }
                joined.push_str(word(text, *tok));
                after_word = true;
            }
            Kind::Punct(b @ (b'=' | b',')) => {
                joined.push(char::from(b));
                after_word = false;
            }
            _ => return Err(SCALAR_FORM.into()),
        }
    }
    let joined = joined.replace(" :", ":").replace(": ", ":");
    let mut scalar = Scalar::default();
    for item in joined.split(' ').filter(|s| !s.is_empty()) {
        if scalar.values.len() >= MAX_SCALAR_LOCATIONS {
            return Err(format!("a variable value may list at most {MAX_SCALAR_LOCATIONS} locations"));
        }
        let (location, value) = match item.rsplit_once(':') {
            Some((location, value)) => (Some(location), value),
            None => (None, item),
        };
        let value = value.parse::<i64>().map_err(|_| SCALAR_FORM.to_string())?;
        let value = i16::try_from(value).map_err(|_| format!("the value {value} is outside -32768 to 32767"))?;
        let coordinates = match location {
            Some(location) => parse_location(location, names)?,
            None if scalar.values.iter().any(|(l, _)| l.is_empty()) => return Err("a variable value gives its default value twice".into()),
            None => Vec::new(),
        };
        scalar.values.push((coordinates, value));
    }
    if scalar.values.is_empty() {
        return Err(SCALAR_FORM.into());
    }
    Ok(scalar)
}

/// `wght=200,wdth=80d` or `@name`, as coordinates.
fn parse_location(text: &str, names: &HashMap<String, Coordinates>) -> Result<Coordinates, String> {
    const FORM: &str = "a location is written `axis=coordinate`, separated by commas, as in `wght=200,wdth=80`; a coordinate may end in `u` (user), `d` (design) or `n` (normalized), and then in `+` or `-` for the next step up or down";
    if let Some(name) = text.strip_prefix('@') {
        return names.get(name).cloned().ok_or_else(|| format!("no location is named `@{name}`; name it with `locationDef` first"));
    }
    let mut out: Coordinates = Vec::new();
    for item in text.split(',') {
        let (tag, coordinate) = item.split_once('=').ok_or(FORM)?;
        let (coordinate, nudge) = match coordinate.strip_suffix(['+', '-']) {
            // After a unit only.
            Some(stripped) if stripped.ends_with(['n', 'd', 'u']) => (stripped, if coordinate.ends_with('+') { 1 } else { -1 }),
            _ => (coordinate, 0),
        };
        let (number, unit) = match coordinate.as_bytes().last() {
            Some(b'n') => (coordinate.strip_suffix('n'), Unit::Normalized),
            Some(b'p') => (coordinate.strip_suffix('p'), Unit::Font),
            Some(b'd') => (coordinate.strip_suffix('d'), Unit::Design),
            Some(b'u') => (coordinate.strip_suffix('u'), Unit::User),
            _ => (Some(coordinate), Unit::User),
        };
        let value = number.and_then(|n| n.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(FORM)?;
        let tag = axis_tag(tag).ok_or_else(|| format!("`{tag}` is not an axis tag"))?;
        if out.iter().any(|c| c.tag == tag) {
            return Err(format!("the location gives the axis `{tag}` twice"));
        }
        if out.len() >= crate::MAX_AXES {
            return Err(format!("a location may give at most {} axes", crate::MAX_AXES));
        }
        out.push(Coordinate { tag, value, unit, nudge });
    }
    Ok(out)
}

/// An axis tag of one to four characters, padded with spaces.
pub(crate) fn axis_tag(text: &str) -> Option<Tag> {
    if text.is_empty() || text.len() > 4 || !text.is_ascii() {
        return None;
    }
    let mut bytes = [b' '; 4];
    for (to, from) in bytes.iter_mut().zip(text.bytes()) {
        *to = from;
    }
    Tag::new_checked(&bytes).ok()
}

/// `@` taken off: a letter or underscore, then letters, digits, underscores or periods.
fn location_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
}

/// Whether a statement gives a variable value or a number value (`$name`).
fn varies(text: &str, tokens: &[Tok]) -> bool {
    tokens.iter().any(|t| t.is(b'(') || word(text, *t).starts_with('$'))
}

/// The tokens outside brackets.
fn top_level(tokens: &[Tok]) -> impl Iterator<Item = &Tok> {
    let mut depth = 0usize;
    tokens.iter().filter(move |t| match t.kind {
        Kind::Punct(b'[' | b'<' | b'(') => {
            depth = depth.saturating_add(1);
            false
        }
        Kind::Punct(b']' | b'>' | b')') => {
            depth = depth.saturating_sub(1);
            false
        }
        _ => depth == 0,
    })
}

/// A glyph or glyph class of a sequence.
struct Item {
    /// Where it ends, its mark not counted.
    end: usize,
    marked: bool,
    /// The tokens it takes, its mark counted.
    tokens: usize,
}

/// The glyphs and glyph classes of a sequence, as far as it is one; `None` when it starts with
/// something else or has a bracket that is not closed.
fn items(tokens: &[Tok]) -> Option<Vec<Item>> {
    let mut out: Vec<Item> = Vec::new();
    let mut i = 0usize;
    while let Some(tok) = tokens.get(i) {
        let from = i;
        let end = match tok.kind {
            Kind::Word => tok.end,
            Kind::Punct(b'[') => {
                let close = tokens.get(i..)?.iter().position(|t| t.is(b']'))?;
                i = i.saturating_add(close);
                tokens.get(i)?.end
            }
            _ if out.is_empty() => return None,
            _ => break,
        };
        i += 1;
        let marked = tokens.get(i).is_some_and(|t| t.is(b'\''));
        i += usize::from(marked);
        out.push(Item { end, marked, tokens: i - from });
    }
    Some(out)
}

/// The sizes and deltas of `device 11 -1, 12 -2` (the angle brackets taken off); `None` for a
/// NULL device. Sizes between the given ones change nothing, as feaLib fills them.
fn device_table(text: &str, tokens: &[Tok]) -> Result<Option<Device>, String> {
    let mut words = tokens.iter().map(|t| if t.is(b',') { "," } else { word(text, *t) });
    if words.next() != Some("device") {
        return Err("a device table is written `<device 11 -1, 12 -2>` or `<device NULL>`".into());
    }
    let rest: Vec<&str> = words.collect();
    if rest == ["NULL"] {
        return Ok(None);
    }
    let mut sizes: BTreeMap<u16, i8> = BTreeMap::new();
    for pair in rest.split(|w| *w == ",") {
        let parsed = match pair {
            [size, delta] => size.parse::<u16>().ok().zip(delta.parse::<i8>().ok()),
            _ => None,
        };
        let Some((size, delta)) = parsed else {
            return Err("a device table is a list of sizes and changes in pixels (-128 to 127), as in `<device 11 -1, 12 -2>`".into());
        };
        if sizes.insert(size, delta).is_some() {
            return Err(format!("the device table gives the size {size} twice"));
        }
    }
    let (Some(first), Some(last)) = (sizes.keys().next().copied(), sizes.keys().next_back().copied()) else { return Ok(None) };
    if usize::from(last.saturating_sub(first)) >= MAX_DEVICE_SIZES {
        return Err(format!("the device table spans more than {MAX_DEVICE_SIZES} sizes"));
    }
    let deltas = (first..=last).map(|size| sizes.get(&size).copied().unwrap_or(0)).collect();
    Ok(Some(Device { first, last, deltas }))
}

/// The negative 16-bit numbers in `text`.
fn negative_numbers(text: &str) -> impl Iterator<Item = i16> {
    text.split('-').skip(1).filter_map(|rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        rest.get(..digits).and_then(|d| format!("-{d}").parse::<i16>().ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lifted(code: &str) -> Lifted {
        let files: Loaded = Arc::new(BTreeMap::from([("f.fea".to_string(), Arc::from(code))]));
        lift("f.fea", &files, &GlyphOrder::default(), &Limits::default(), Scope::default()).unwrap_or_else(|d| panic!("{d:?}"))
    }

    #[test]
    fn places_in_rewritten_code_are_places_in_the_file() {
        let code = "feature calt {\n  except x a, y a sub [a b] by c;\n  sub d by e;\n} calt;\ntable vhea { CaretOffset\n 5; } vhea;\n";
        let out = lifted(code);
        let text = out.files.get("f.fea").unwrap();
        assert!(text.contains("ignore sub x' a, y' a; sub [a b]' by c;"), "{text}");
        assert_eq!(text.lines().count(), code.lines().count());
        for needle in ["y", "sub [a", "c;", "sub d", "table vhea", "vhea;"] {
            assert_eq!(out.source("f.fea", text.find(needle).unwrap()).1, code.find(needle).unwrap(), "{needle}");
        }
        assert_eq!(out.source("f.fea", text.len()).1, code.len());
    }

    #[test]
    fn code_without_these_statements_stays_as_it_is() {
        let code = "@except = [a b]; lookup anon { sub a by b; } anon; feature ss01 { lookup anon; rsub a' b by c; } ss01; # except x sub y\n\
                    table hhea { CaretOffset 5; } hhea;";
        assert_eq!(&**lifted(code).files.get("f.fea").unwrap(), code);
    }

    #[test]
    fn an_anonymous_block_is_taken_to_its_closing_line() {
        let code = "anon sbit { # open\n  } sbit }\n\"{ ;\n  } sbit ; x";
        let span = anonymous_block(code, 0).unwrap();
        assert_eq!(code.get(span.content).unwrap(), "  } sbit }\n\"{ ;\n");
        assert_eq!(code.get(span.end..).unwrap(), " x");
        assert!(anonymous_block("anon sbit { } sbit\n;", 0).is_none());
        assert_eq!(anonymous_block("anon a { b c } a;", 0).unwrap().content, 8..13);
    }

    /// A caret of the code at a placeholder's number would get the device table meant for another.
    #[test]
    fn a_placeholder_is_never_a_number_the_code_uses() {
        let lift_with = |lowest_free: i32| {
            let used: String = (1..=32_768).filter(|n| *n != lowest_free).map(|n| format!(" -{n}")).collect();
            let code = format!("#{used}\ntable GDEF {{ LigatureCaretByDev f_i 300 <device 11 -1>; LigatureCaretByPos f_l 0; }} GDEF;\n");
            let files: Loaded = Arc::new(BTreeMap::from([("f.fea".to_string(), Arc::from(code))]));
            lift("f.fea", &files, &GlyphOrder::default(), &Limits::default(), Scope::default())
        };
        let free = lift_with(7).unwrap_or_else(|d| panic!("{d:?}"));
        assert_eq!(free.carets.keys().copied().collect::<Vec<_>>(), [-7]);
        let taken = lift_with(0).err().expect("no number is free");
        assert!(taken.iter().any(|d| d.message.contains("uses every number")), "{taken:?}");
    }

    #[test]
    fn hostile_code_is_read_without_a_panic() {
        for code in [
            "except",
            "except ;",
            "except sub;",
            "except [ sub a by b;",
            "anon",
            "anon {",
            "anon a{",
            "rsub;",
            "table GDEF { LigatureCaretByDev",
            "}}}; rsub a by NULL;",
            "include(",
            "\"x rsub",
        ] {
            let files: Loaded = Arc::new(BTreeMap::from([("f.fea".to_string(), Arc::from(code))]));
            let _ = lift("f.fea", &files, &GlyphOrder::default(), &Limits::default(), Scope::default());
        }
        let many = "anon a { } ".repeat(50_000);
        let files: Loaded = Arc::new(BTreeMap::from([("f.fea".to_string(), Arc::from(many.as_str()))]));
        assert!(lift("f.fea", &files, &GlyphOrder::default(), &Limits::default(), Scope::default()).is_ok());
    }
}

// ---------------------------------------------------------------------------------------------
// In-line contextual mark and cursive attachment (rows `fea.gpos8.inlineMark`,
// `fea.gpos8.inlineCursive`; AFDKO feature file specification §6.h.iv and §6.h.v)

/// A glyph or glyph class of a sequence: its first and last token, its mark not counted.
#[derive(Clone, Copy)]
struct Glyphs {
    first: Tok,
    last: Tok,
    marked: bool,
}

/// The glyphs and glyph classes from `tokens[at]` on, and the index after them.
fn sequence(tokens: &[Tok], mut at: usize) -> (Vec<Glyphs>, usize) {
    let mut out = Vec::new();
    while let Some(first) = tokens.get(at).copied() {
        let last = match first.kind {
            Kind::Word => first,
            Kind::Punct(b'[') => {
                let Some(close) = tokens.get(at..).and_then(|rest| rest.iter().position(|t| t.is(b']'))) else { break };
                at = at.saturating_add(close);
                let Some(last) = tokens.get(at).copied() else { break };
                last
            }
            _ => break,
        };
        at = at.saturating_add(1);
        let marked = tokens.get(at).is_some_and(|t| t.is(b'\''));
        at = at.saturating_add(usize::from(marked));
        out.push(Glyphs { first, last, marked });
    }
    (out, at)
}

/// The index after the angle-bracket group that opens at `tokens[at]`, groups inside it
/// (an anchor's device tables) included.
fn angle_group(tokens: &[Tok], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate().skip(at) {
        if t.is(b'<') {
            depth = depth.saturating_add(1);
        } else if t.is(b'>') {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i.saturating_add(1));
            }
        } else if depth == 0 {
            return None;
        }
    }
    None
}

/// `text` with its line breaks only, to keep a rewrite on the lines it replaced.
fn line_breaks(text: &str) -> String {
    text.chars().filter(|c| matches!(c, '\n' | '\r')).collect()
}

impl Lifter<'_> {
    /// A mark or cursive attachment rule written in context (`pos x base a <anchor …> mark @TOP' y;`,
    /// `pos x cursive a' <anchor …> <anchor …> y;`): its attachment goes into a named lookup before
    /// the enclosing block, with the block's lookup flags, and the rule becomes a chaining rule that
    /// applies it. `true` when `rest` (the rule after `pos`) was one, or was refused as one.
    fn inline_attachment(&mut self, file: &mut File<'_>, rest: &[Tok], span: Range<usize>) -> bool {
        let text = file.text;
        let mut depth = 0usize;
        let mut found = None;
        for (i, t) in rest.iter().enumerate() {
            match t.kind {
                Kind::Punct(b'[' | b'<' | b'(') => depth = depth.saturating_add(1),
                Kind::Punct(b']' | b'>' | b')') => depth = depth.saturating_sub(1),
                Kind::Word if depth == 0 && matches!(word(text, *t), "base" | "ligature" | "mark" | "cursive") => {
                    found = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(at) = found else { return false };
        let (Some(prefix), Some(keyword), Some(body)) = (rest.get(..at), rest.get(at).copied(), rest.get(at.saturating_add(1)..)) else {
            return false;
        };
        let (before, prefix_end) = sequence(prefix, 0);
        if prefix_end != prefix.len() {
            return false;
        }
        let kind = word(text, keyword);
        let cursive = kind == "cursive";
        let (base, clauses_start) = sequence(body, 0);
        // The glyph the mark attaches to is the marked one of several (`base x a' y`), the glyphs
        // around it its context.
        let marked_base = base.iter().rposition(|g| g.marked);
        let Some(target) = base.get(marked_base.unwrap_or(0)).copied() else { return false };

        // The anchors, and for mark attachment the mark class after each.
        let mut classes: Vec<(Tok, bool)> = Vec::new();
        let mut anchors = 0usize;
        let mut i = clauses_start;
        let mut clauses_end = clauses_start;
        loop {
            if kind == "ligature" && body.get(i).is_some_and(|t| word(text, *t) == "ligComponent") {
                i = i.saturating_add(1);
                continue;
            }
            if !body.get(i).is_some_and(|t| t.is(b'<')) {
                break;
            }
            let Some(after) = angle_group(body, i) else { return false };
            i = after;
            anchors = anchors.saturating_add(1);
            if !cursive && body.get(i).is_some_and(|t| word(text, *t) == "mark") {
                let Some(class) = body.get(i.saturating_add(1)).copied().filter(|t| word(text, *t).starts_with('@')) else { return false };
                i = i.saturating_add(2);
                let marked = body.get(i).is_some_and(|t| t.is(b'\''));
                i = i.saturating_add(usize::from(marked));
                classes.push((class, marked));
            }
            clauses_end = i;
        }
        let (after, end) = sequence(body, clauses_end);
        if end != body.len() || anchors == 0 || (!cursive && classes.is_empty()) {
            return false;
        }
        let marked = before.iter().chain(&base).chain(&after).any(|g| g.marked) || classes.iter().any(|(_, m)| *m);
        if before.is_empty() && after.is_empty() && base.len() == 1 && !marked {
            // The plain rule, which fea-rs reads.
            return false;
        }

        let refuse = if file.outer.is_none() {
            Some("a contextual attachment rule must be inside a feature or lookup block of the same file")
        } else if cursive && (base.len() != 1 || !target.marked || anchors != 2) {
            Some(
                "a contextual cursive rule is written `pos <glyphs before> cursive <glyph>' <entry anchor> <exit anchor> <glyphs after>;`, its glyph marked with `'`",
            )
        } else if !marked {
            Some("a contextual mark attachment rule marks the mark classes it attaches with `'`")
        } else if self.inline_lookups >= MAX_INLINE_LOOKUPS {
            Some("the feature code has too many contextual attachment rules")
        } else {
            None
        };
        if let Some(message) = refuse {
            self.error(file.path, span, message);
            return true;
        }
        let (Some(outer), Some(first_clause), Some(last_clause)) =
            (file.outer, body.get(clauses_start).copied(), clauses_end.checked_sub(1).and_then(|n| body.get(n)).copied())
        else {
            return false;
        };

        let files = self.files;
        let taken = self.inline_names.get_or_insert_with(|| {
            let numbers = files.values().flat_map(|t| t.split(INLINE_LOOKUP).skip(1));
            numbers.filter_map(|rest| rest.get(..rest.bytes().take_while(u8::is_ascii_digit).count())?.parse().ok()).collect()
        });
        self.inline_lookups = self.inline_lookups.saturating_add(1);
        while self.inline_lookups < MAX_INLINE_LOOKUPS && taken.contains(&self.inline_lookups) {
            self.inline_lookups = self.inline_lookups.saturating_add(1);
        }
        let name = format!("{INLINE_LOOKUP}{}", self.inline_lookups);
        // Joined token by token, so a comment inside the rule does not hide the rest of the lookup.
        let clauses = self.joined(file.path, text, body.get(clauses_start..clauses_end).unwrap_or_default());
        let attached = self.joined(file.path, text, glyph_tokens(body, target));
        let flags = file.flags.last().cloned().filter(|f| !f.is_empty());
        let size = flags.as_ref().map_or(0, |f| f.len()).saturating_add(attached.len()).saturating_add(clauses.len());
        if !self.takes(file.path, span, size) {
            return true;
        }
        let flag = flags.map(|f| format!("{f}; ")).unwrap_or_default();
        let lookup = format!("lookup {name} {{ {flag}pos {kind} {attached} {clauses}; }} {name}; ");
        let replaced = text.get(first_clause.start..last_clause.end).unwrap_or("");
        let input = if cursive {
            String::new()
        } else {
            let mut names: Vec<&str> = Vec::new();
            let any = classes.iter().any(|(_, m)| *m);
            for (class, m) in &classes {
                let class = word(text, *class);
                if (*m || !any) && !names.contains(&class) {
                    names.push(class);
                }
            }
            match names.as_slice() {
                [one] => format!("{one}' "),
                _ => format!("[{}]' ", names.join(" ")),
            }
        };
        file.edits.push(Edit { range: outer..outer, with: lookup });
        file.edits.push(Edit { range: keyword.start..keyword.end, with: blank(kind) });
        let applied = format!("{input}lookup {name}");
        match marked_base.and_then(|i| base.get(i.saturating_add(1))) {
            // The marks follow the glyph they attach to, before the rest of its context.
            Some(next) => {
                file.edits.push(Edit { range: next.first.start..next.first.start, with: format!("{applied} ") });
                file.edits.push(Edit { range: first_clause.start..last_clause.end, with: format!(" {}", line_breaks(replaced)) });
            }
            None => file.edits.push(Edit { range: first_clause.start..last_clause.end, with: format!("{applied}{}", line_breaks(replaced)) }),
        }
        true
    }
}

/// The tokens of `body` that `glyphs` takes, its mark not counted.
fn glyph_tokens(body: &[Tok], glyphs: Glyphs) -> &[Tok] {
    let from = body.iter().position(|t| t.start == glyphs.first.start).unwrap_or(0);
    let to = body.iter().position(|t| t.start == glyphs.last.start).map_or(from, |i| i.saturating_add(1));
    body.get(from..to).unwrap_or_default()
}
