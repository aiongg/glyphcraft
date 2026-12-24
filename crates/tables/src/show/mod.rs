//! `tables show` (M12.2; rows `tables show`, `tables.show`): a tree of a table's fields, named
//! as the OpenType specification names them, with glyph ids shown as names when the font has
//! them. The basic and layout tables are read with read-fonts' typed tables; the others field by
//! field ([`raw`]), so every field has its offset and damage shows where it is.
//!
//! The tables decoded are listed in [`DECODED`]; any other table is one node with its length.
//! Children below [`ShowOptions::depth`] are counted in [`ShowNode::more`], not built. The whole
//! call builds at most [`MAX_SHOW_NODES`] nodes with at most [`MAX_SHOW_TEXT`] bytes of values and
//! does at most [`MAX_SHOW_WORK`] steps of work; past any of these limits the tables are marked truncated.

use std::fmt::Display;

use read_fonts::tables::gasp::Gasp;
use read_fonts::tables::hhea::Hhea;
use read_fonts::tables::layout::{ClassDef, CoverageTable};
use read_fonts::tables::maxp::Maxp;
use read_fonts::tables::post::{DEFAULT_GLYPH_NAMES, Post};
use read_fonts::types::{F2Dot14, FWord, Fixed, LongDateTime, MajorMinor, NameId, UfWord, Version16Dot16};
use read_fonts::{FontData, FontRead, ReadError};

use crate::limits::{MAX_GLYPHS, MAX_SHOW_NODES, MAX_TABLES};
use crate::sfnt::{SfntFont, Tag, parse_tag, tag_str};
use crate::{Result, TablesError};

/// Most steps of work one call does, counting the children of collapsed records.
pub const MAX_SHOW_WORK: usize = 4 * MAX_SHOW_NODES;
/// Most bytes of values one call holds: many records can point at one long string or list. This
/// crate's tests, which reach it, get less.
pub const MAX_SHOW_TEXT: usize = if cfg!(test) { 8 << 20 } else { 256 << 20 };
/// Longest `--path`, in bytes.
const MAX_PATH: usize = 1_024;
/// Most numbers a list value (`featureIndices`, `lookupListIndices`) prints.
const MAX_LIST_ITEMS: usize = 1_000;

/// The tables [`show`] decodes into fields.
pub const DECODED: [&Tag; 45] = [
    b"head", b"hhea", b"maxp", b"OS/2", b"post", b"name", b"cmap", b"hmtx", b"loca", b"glyf", b"GDEF", b"GSUB", b"GPOS", b"fvar", b"avar", b"gasp",
    b"DSIG", b"STAT", b"gvar", b"cvar", b"HVAR", b"VVAR", b"MVAR", b"BASE", b"JSTF", b"MATH", b"COLR", b"CPAL", b"SVG ", b"sbix", b"CBLC", b"EBLC",
    b"CFF ", b"CFF2", b"kern", b"vhea", b"vmtx", b"VORG", b"cvt ", b"fpgm", b"prep", b"hdmx", b"LTSH", b"VDMX", b"meta",
];

/// What [`show`] shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShowOptions {
    /// Tables to show; empty shows every table.
    pub tables: Vec<Tag>,
    /// Deepest level of the tree; `None` shows everything (still capped by
    /// [`crate::limits::MAX_SHOW_NODES`]).
    pub depth: Option<usize>,
    /// Show glyph ids as glyph names where the font names its glyphs.
    pub glyph_names: bool,
}

/// One field or record of a table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShowNode {
    /// The field name, or the record index as text.
    pub name: String,
    /// The field's type as the specification writes it (`uint16`, `Fixed`, `Offset16`…), or
    /// `table`, `record`, `array` for nodes with children, `error` for a part that could not be
    /// read.
    pub kind: &'static str,
    /// The value as text; `None` for a record or array.
    pub value: Option<String>,
    /// Byte offset of the field from the start of the table, when known.
    pub offset: Option<usize>,
    pub children: Vec<ShowNode>,
    /// Children not shown because the depth limit was reached.
    pub more: usize,
}

/// One table's tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownTable {
    pub tag: Tag,
    pub length: usize,
    /// The fields; a table read-fonts does not know is one node with the length.
    pub root: ShowNode,
    /// More nodes existed than the limit allowed.
    pub truncated: bool,
    /// The table is one [`show`] decodes and it could be read.
    pub decoded: bool,
    /// Why a table that is normally decoded could not be read.
    pub error: Option<String>,
}

/// The trees of the tables `options` names.
pub fn show(font: &SfntFont, options: &ShowOptions) -> Result<Vec<ShownTable>> {
    if options.tables.len() > MAX_TABLES {
        return Err(TablesError::TooLarge { what: "the number of tables asked for", limit: MAX_TABLES });
    }
    let mut tags: Vec<Tag> = Vec::new();
    if options.tables.is_empty() {
        tags = font.tags();
    } else {
        for tag in &options.tables {
            if !font.tables.contains_key(tag) {
                return Err(TablesError::MissingTable(tag_str(*tag)));
            }
            if !tags.contains(tag) {
                tags.push(*tag);
            }
        }
    }
    let names = if options.glyph_names { glyph_names(font) } else { Vec::new() };
    let mut tree = Tree { names: &names, max_depth: options.depth.unwrap_or(usize::MAX), ..Tree::default() };
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        let data = font.get(tag).unwrap_or_default();
        tree.truncated = false;
        tree.level = 0;
        tree.base = data.as_ptr() as usize;
        tree.table_len = data.len();
        let known = DECODED.contains(&&tag);
        let mut failure = None;
        let name = tag_str(tag).trim_end().to_string();
        let built = if known {
            tree.group(name.clone(), "table", Some(0), |t, k| {
                if let Err(e) = decode(t, k, font, tag, data) {
                    failure = Some(e.to_string());
                }
            })
        } else {
            None
        };
        let (root, decoded) = match built {
            Some(mut root) if failure.is_none() => {
                place(tag, &mut root.children);
                (root, true)
            }
            _ => (ShowNode { name, kind: "table", value: Some(format!("{} bytes", data.len())), offset: Some(0), ..ShowNode::default() }, false),
        };
        out.push(ShownTable { tag, length: data.len(), root, truncated: tree.truncated, decoded, error: failure });
    }
    Ok(out)
}

/// Gives the fields of a table that is one flat record their offsets: they are shown in the order they are stored in, one
/// right after the other.
fn place(tag: Tag, fields: &mut [ShowNode]) {
    if !matches!(&tag, b"head" | b"hhea" | b"maxp" | b"OS/2" | b"post") {
        return;
    }
    let mut at = 0_usize;
    for field in fields {
        // Four reserved numbers that are not shown stand before it.
        if field.name == "metricDataFormat" {
            at = at.saturating_add(8);
        }
        let size = match field.kind {
            "uint16" | "int16" | "FWORD" | "UFWORD" => 2,
            "uint32" | "int32" | "Fixed" | "version" | "Version16Dot16" | "Tag" => 4,
            "LONGDATETIME" => 8,
            "uint8[10]" => 10,
            // The names after the header of `post`.
            _ => return,
        };
        field.offset = Some(at);
        at = at.saturating_add(size);
    }
}

/// The node `path` names in `tables`: a tag, then field names separated by periods, each
/// followed by any number of `[index]` (`GPOS.lookupList.lookups[3]`).
pub fn find<'a>(tables: &'a [ShownTable], path: &str) -> Result<&'a ShowNode> {
    if path.len() > MAX_PATH {
        return Err(TablesError::TooLarge { what: "the path", limit: MAX_PATH });
    }
    let mut parts = path.split('.');
    let first = parts.next().unwrap_or_default();
    let (tag_text, first_indices) = split_indices(first)?;
    let tag = parse_tag(tag_text)?;
    let table = tables.iter().find(|t| t.tag == tag).ok_or_else(|| TablesError::MissingTable(tag_str(tag)))?;
    let mut node = &table.root;
    let mut walked = tag_text.to_string();
    let step = |node: &'a ShowNode, name: &str, walked: &mut String| -> Result<&'a ShowNode> {
        let next = node.children.iter().find(|c| c.name == name);
        let next = next.ok_or_else(|| {
            let hint = if node.more > 0 { " (it is beyond the depth shown: give a larger depth)" } else { "" };
            TablesError::BadOptions(format!("`{walked}` has no field `{name}`{hint}"))
        })?;
        walked.push('.');
        walked.push_str(name);
        Ok(next)
    };
    for index in first_indices {
        node = step(node, &index.to_string(), &mut walked)?;
    }
    for part in parts {
        let (name, indices) = split_indices(part)?;
        node = step(node, name, &mut walked)?;
        for index in indices {
            node = step(node, &index.to_string(), &mut walked)?;
        }
    }
    Ok(node)
}

/// Cuts `node` to `depth` levels of children, counting what is cut in [`ShowNode::more`].
/// The trees [`show`] builds are less than a hundred levels deep (`COLR` paint graphs, the
/// deepest, are cut off), so the recursion is bounded.
pub fn prune(node: &mut ShowNode, depth: usize) {
    if depth == 0 {
        node.more = node.more.saturating_add(node.children.len());
        node.children.clear();
        return;
    }
    for child in &mut node.children {
        prune(child, depth - 1);
    }
}

/// `lookups[3][0]` as `lookups` and `[3, 0]`.
fn split_indices(part: &str) -> Result<(&str, Vec<usize>)> {
    let bad = || TablesError::BadOptions(format!("`{part}` is not a field name with optional [index] parts"));
    let (name, mut rest) = match part.find('[') {
        Some(i) => (part.get(..i).unwrap_or_default(), part.get(i..).unwrap_or_default()),
        None => (part, ""),
    };
    if name.is_empty() {
        return Err(bad());
    }
    let mut indices = Vec::new();
    while !rest.is_empty() {
        let body = rest.strip_prefix('[').ok_or_else(bad)?;
        let end = body.find(']').ok_or_else(bad)?;
        let number = body.get(..end).unwrap_or_default().parse::<usize>().map_err(|_| bad())?;
        indices.push(number);
        rest = body.get(end.saturating_add(1)..).unwrap_or_default();
        if indices.len() > 64 {
            return Err(bad());
        }
    }
    Ok((name, indices))
}

// ── The tree builder ────────────────────────────────────────────────────────────────────────────

/// Builds nodes within the limits. `level` is the depth of the nodes being made (the root's
/// children are at 1). A record at `max_depth` runs its builder in counting mode: nothing is
/// allocated, the children are only counted into `more`.
#[derive(Default)]
struct Tree<'n> {
    names: &'n [String],
    max_depth: usize,
    level: usize,
    nodes: usize,
    work: usize,
    text: usize,
    counting: bool,
    truncated: bool,
    /// The address of the table's first byte, to turn subtable slices into offsets.
    base: usize,
    table_len: usize,
}

impl Tree<'_> {
    /// Charges one node; false (and truncated) past a limit.
    fn spend(&mut self) -> bool {
        if self.work >= MAX_SHOW_WORK || (!self.counting && self.nodes >= MAX_SHOW_NODES) {
            self.truncated = true;
            return false;
        }
        self.work += 1;
        if !self.counting {
            self.nodes += 1;
        }
        true
    }

    fn leaf(&mut self, name: impl Into<String>, kind: &'static str, value: impl Display) -> Option<ShowNode> {
        if !self.spend() {
            return None;
        }
        if self.counting {
            return Some(ShowNode::default());
        }
        let value = value.to_string();
        self.text = self.text.saturating_add(value.len());
        if self.text > MAX_SHOW_TEXT {
            self.truncated = true;
            return None;
        }
        Some(ShowNode { name: name.into(), kind, value: Some(value), ..ShowNode::default() })
    }

    fn err(&mut self, name: impl Into<String>, e: ReadError) -> Option<ShowNode> {
        self.leaf(name, "error", e)
    }

    fn group(
        &mut self,
        name: impl Into<String>,
        kind: &'static str,
        offset: Option<usize>,
        build: impl FnOnce(&mut Self, &mut Vec<ShowNode>),
    ) -> Option<ShowNode> {
        if !self.spend() {
            return None;
        }
        if self.counting {
            return Some(ShowNode::default());
        }
        let mut node = ShowNode { name: name.into(), kind, offset, ..ShowNode::default() };
        let mut children = Vec::new();
        if self.level >= self.max_depth {
            self.counting = true;
            build(self, &mut children);
            self.counting = false;
            node.more = children.len();
        } else {
            self.level += 1;
            build(self, &mut children);
            self.level -= 1;
            node.children = children;
        }
        Some(node)
    }

    /// Where a subtable starts in the table, from its bytes (which borrow the table's bytes).
    fn at(&self, data: FontData<'_>) -> Option<usize> {
        let start = (data.as_bytes().as_ptr() as usize).checked_sub(self.base)?;
        (start <= self.table_len).then_some(start)
    }

    fn glyph(&self, gid: u32) -> String {
        match self.names.get(gid as usize).filter(|n| !n.is_empty()) {
            Some(name) => format!("{name} ({gid})"),
            None => gid.to_string(),
        }
    }

    /// The text of a value that takes work to write. A node that is only counted (below the depth
    /// shown) gets none, so records that share long lists cost no more collapsed than open.
    fn value(&self, write: impl FnOnce() -> String) -> String {
        if self.counting { String::new() } else { write() }
    }

    /// An array of glyphs, one leaf each, named by position.
    fn glyphs(&mut self, name: &str, offset: Option<usize>, gids: impl Iterator<Item = u32>) -> Option<ShowNode> {
        self.group(name, "array", offset, |t, k| {
            for (i, gid) in gids.enumerate() {
                if t.truncated {
                    break;
                }
                let label = t.glyph(gid);
                k.extend(t.leaf(i.to_string(), "GlyphID", label));
            }
        })
    }

    fn coverage(&mut self, name: &str, coverage: std::result::Result<CoverageTable<'_>, ReadError>) -> Option<ShowNode> {
        match coverage {
            Ok(c) => {
                let at = self.at(c.offset_data());
                if !self.charge_coverage(&c) {
                    return None;
                }
                self.glyphs(name, at, c.iter().map(|g| g.to_u32()))
            }
            Err(e) => self.err(name, e),
        }
    }

    /// Charges the ranges of a coverage table before it is walked: a range that ends before it
    /// starts yields no glyph, so charging the glyphs alone would leave the walk unbounded.
    fn charge_coverage(&mut self, c: &CoverageTable<'_>) -> bool {
        match c {
            CoverageTable::Format1(_) => true,
            CoverageTable::Format2(f) => self.charge(f.range_records().len()),
        }
    }

    fn class_def(&mut self, name: &str, class_def: std::result::Result<ClassDef<'_>, ReadError>, class_names: &[&str]) -> Option<ShowNode> {
        match class_def {
            Ok(cd) => {
                let at = self.at(cd.offset_data());
                self.group(name, "ClassDef", at, |t, k| {
                    k.extend(t.leaf("classFormat", "uint16", cd.class_format()));
                    if let ClassDef::Format2(f) = &cd
                        && !t.charge(f.class_range_records().len())
                    {
                        return;
                    }
                    for (gid, class) in cd.iter() {
                        if t.truncated {
                            break;
                        }
                        let label = t.glyph(gid.to_u32());
                        let value = match class_names.get(usize::from(class)) {
                            Some(n) if !n.is_empty() => format!("{class} ({n})"),
                            _ => class.to_string(),
                        };
                        k.extend(t.leaf(label, "uint16", value));
                    }
                })
            }
            Err(e) => self.err(name, e),
        }
    }
}

// ── Field values ────────────────────────────────────────────────────────────────────────────────

/// A field value: its type name and its text (`None` for an absent optional field).
trait Field {
    fn kind(&self) -> &'static str;
    fn text(&self) -> Option<String>;
}

macro_rules! field {
    ($($ty:ty => $kind:literal),* $(,)?) => {
        $(impl Field for $ty {
            fn kind(&self) -> &'static str {
                $kind
            }
            fn text(&self) -> Option<String> {
                Some(self.to_string())
            }
        })*
    };
}

field!(u8 => "uint8", u16 => "uint16", i16 => "int16", u32 => "uint32", i32 => "int32", Fixed => "Fixed", F2Dot14 => "F2DOT14",
    FWord => "FWORD", UfWord => "UFWORD", MajorMinor => "version", Version16Dot16 => "Version16Dot16",
    read_fonts::types::Tag => "Tag");

impl Field for NameId {
    fn kind(&self) -> &'static str {
        "uint16"
    }
    fn text(&self) -> Option<String> {
        Some(self.to_u16().to_string())
    }
}

impl Field for LongDateTime {
    fn kind(&self) -> &'static str {
        "LONGDATETIME"
    }
    fn text(&self) -> Option<String> {
        Some(date(self.as_secs()))
    }
}

impl<T: Field> Field for Option<T> {
    fn kind(&self) -> &'static str {
        self.as_ref().map_or("", Field::kind)
    }
    fn text(&self) -> Option<String> {
        self.as_ref().and_then(Field::text)
    }
}

/// Pushes one leaf per accessor, named in the specification's camel case.
macro_rules! fields {
    ($t:expr, $k:expr, $v:expr, [$($f:ident),* $(,)?]) => {
        $(
            let value = $v.$f();
            if let Some(text) = Field::text(&value) {
                $k.extend($t.leaf(camel(stringify!($f)), Field::kind(&value), text));
            }
        )*
    };
}

/// `units_per_em` as `unitsPerEm`.
fn camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    let mut upper = false;
    for c in snake.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn hex16(v: u16) -> String {
    format!("0x{v:04X}")
}

fn hex32(v: u32) -> String {
    format!("0x{v:08X}")
}

/// Seconds since 1904-01-01 00:00 as a UTC date and time.
fn date(secs: i64) -> String {
    let unix = secs.saturating_sub(2_082_844_800);
    let (days, tod) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Days to a civil date (proleptic Gregorian); every product stays far inside i64.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}", tod / 3_600, tod % 3_600 / 60, tod % 60)
}

/// Numbers as a comma-separated list, at most [`MAX_LIST_ITEMS`] of them.
fn join<T: Display>(items: impl Iterator<Item = T>) -> String {
    let mut out = String::new();
    for (i, item) in items.enumerate() {
        if i == MAX_LIST_ITEMS {
            out.push_str(", …");
            break;
        }
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&item.to_string());
    }
    out
}

// ── Glyph names ─────────────────────────────────────────────────────────────────────────────────

/// The glyph names by glyph id: those of `post` (formats 1 and 2), else those of the `CFF `
/// charset; empty when neither names any.
fn glyph_names(font: &SfntFont) -> Vec<String> {
    let names = post_glyph_names(font);
    if names.is_empty() { cff::glyph_names(font) } else { names }
}

fn post_glyph_names(font: &SfntFont) -> Vec<String> {
    let Some(post) = font.get(*b"post").and_then(|d| Post::read(FontData::new(d)).ok()) else { return Vec::new() };
    let version = post.version();
    if version == Version16Dot16::VERSION_1_0 {
        return DEFAULT_GLYPH_NAMES.iter().map(|s| (*s).to_string()).collect();
    }
    if version != Version16Dot16::VERSION_2_0 {
        return Vec::new();
    }
    let Some(index) = post.glyph_name_index() else { return Vec::new() };
    // Read the extra names once: looking each one up by index walks the list from its start.
    let extra: Vec<&str> =
        post.string_data().map(|d| d.iter().take(MAX_GLYPHS + 1).map(|s| s.map(|p| p.as_str()).unwrap_or_default()).collect()).unwrap_or_default();
    index
        .iter()
        .take(MAX_GLYPHS + 1)
        .map(|i| {
            let i = usize::from(i.get());
            let name = match i.checked_sub(DEFAULT_GLYPH_NAMES.len()) {
                None => DEFAULT_GLYPH_NAMES.get(i).copied(),
                Some(j) => extra.get(j).copied(),
            };
            name.unwrap_or_default().to_string()
        })
        .collect()
}

fn num_glyphs(font: &SfntFont) -> Option<u16> {
    font.get(*b"maxp").and_then(|d| Maxp::read(FontData::new(d)).ok()).map(|m| m.num_glyphs())
}

// ── Decoders ────────────────────────────────────────────────────────────────────────────────────

type Kids = Vec<ShowNode>;
type Decoded = std::result::Result<(), ReadError>;

fn decode(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, tag: Tag, data: &[u8]) -> Decoded {
    let fd = FontData::new(data);
    match &tag {
        b"head" => basic::head(t, k, fd),
        b"hhea" => {
            let h = Hhea::read(fd)?;
            fields!(
                t,
                k,
                h,
                [
                    version,
                    ascender,
                    descender,
                    line_gap,
                    advance_width_max,
                    min_left_side_bearing,
                    min_right_side_bearing,
                    x_max_extent,
                    caret_slope_rise,
                    caret_slope_run,
                    caret_offset,
                    metric_data_format,
                    number_of_h_metrics
                ]
            );
            Ok(())
        }
        b"maxp" => {
            let m = Maxp::read(fd)?;
            fields!(
                t,
                k,
                m,
                [
                    version,
                    num_glyphs,
                    max_points,
                    max_contours,
                    max_composite_points,
                    max_composite_contours,
                    max_zones,
                    max_twilight_points,
                    max_storage,
                    max_function_defs,
                    max_instruction_defs,
                    max_stack_elements,
                    max_size_of_instructions,
                    max_component_elements,
                    max_component_depth
                ]
            );
            Ok(())
        }
        b"OS/2" => basic::os2(t, k, fd),
        b"post" => basic::post(t, k, font, fd),
        b"name" => basic::name(t, k, fd),
        b"cmap" => basic::cmap(t, k, font, fd),
        b"hmtx" => basic::hmtx(t, k, font, fd),
        b"loca" => {
            let loca = basic::loca(font, data)?;
            k.extend(t.group("offsets", "array", None, |t, k| {
                for i in 0..loca.len() {
                    if t.truncated {
                        break;
                    }
                    k.extend(t.leaf(i.to_string(), "Offset32", loca.get_raw(i).unwrap_or_default()));
                }
            }));
            Ok(())
        }
        b"glyf" => basic::glyf(t, k, font, data),
        b"GDEF" => basic::gdef(t, k, data),
        b"GSUB" => layout::gsub(t, k, fd),
        b"GPOS" => layout::gpos(t, k, fd),
        b"fvar" => basic::fvar(t, k, fd),
        b"avar" => {
            variations::avar(t, k, data);
            Ok(())
        }
        b"gasp" => {
            let g = Gasp::read(fd)?;
            fields!(t, k, g, [version, num_ranges]);
            let ranges = g.gasp_ranges();
            k.extend(t.group("gaspRanges", "array", None, |t, k| {
                for (i, r) in ranges.iter().enumerate() {
                    k.extend(t.group(i.to_string(), "record", None, |t, k| {
                        k.extend(t.leaf("rangeMaxPPEM", "uint16", r.range_max_ppem()));
                        k.extend(t.leaf("rangeGaspBehavior", "uint16", hex16(r.range_gasp_behavior().bits())));
                    }));
                }
            }));
            Ok(())
        }
        b"DSIG" => {
            let version = data.get(..4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes).ok_or(ReadError::OutOfBounds)?;
            let count = data.get(4..6).and_then(|b| b.try_into().ok()).map(u16::from_be_bytes).ok_or(ReadError::OutOfBounds)?;
            k.extend(t.leaf("version", "uint32", version));
            k.extend(t.leaf("numSignatures", "uint16", count));
            Ok(())
        }
        _ => {
            decode_bytes(t, k, font, tag, data);
            Ok(())
        }
    }
}

/// The tables read field by field. Damage shows as an `error` node where it is.
fn decode_bytes(t: &mut Tree<'_>, k: &mut Kids, font: &SfntFont, tag: Tag, d: &[u8]) {
    match &tag {
        b"STAT" => variations::stat(t, k, d),
        b"gvar" => variations::gvar(t, k, d),
        b"cvar" => variations::cvar(t, k, font, d),
        b"HVAR" => variations::metrics_variations(t, k, d, false),
        b"VVAR" => variations::metrics_variations(t, k, d, true),
        b"MVAR" => variations::mvar(t, k, d),
        b"BASE" => layout_extra::base(t, k, d),
        b"JSTF" => layout_extra::jstf(t, k, d),
        b"MATH" => layout_extra::math(t, k, d),
        b"COLR" => color::colr(t, k, d),
        b"CPAL" => color::cpal(t, k, d),
        b"SVG " => color::svg(t, k, d),
        b"sbix" => color::sbix(t, k, font, d),
        b"CBLC" | b"EBLC" => color::bitmap_location(t, k, d),
        b"CFF " => cff::cff(t, k, d),
        b"CFF2" => cff::cff2(t, k, d),
        b"kern" => metrics::kern(t, k, d),
        b"vhea" => metrics::vhea(t, k, d),
        b"vmtx" => metrics::vmtx(t, k, font, d),
        b"VORG" => metrics::vorg(t, k, d),
        b"cvt " => metrics::cvt(t, k, d),
        b"fpgm" | b"prep" => metrics::program(t, k, d),
        b"hdmx" => metrics::hdmx(t, k, font, d),
        b"LTSH" => metrics::ltsh(t, k, d),
        b"VDMX" => metrics::vdmx(t, k, d),
        b"meta" => metrics::meta(t, k, d),
        _ => {}
    }
}

mod basic;
mod cff;
mod color;
mod layout;
mod layout_extra;
mod metrics;
mod raw;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
mod variations;
