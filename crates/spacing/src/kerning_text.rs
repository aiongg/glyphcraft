//! The kerning-text format: one master's kerning (and optionally its groups and metrics) as
//! tab-separated lines. The Kerning window copies pairs in it, and the metrics export writes it.
//! Format id: `kerning-text`.
//!
//! Every line is a list of fields separated by tabs. The number of fields and the first field
//! decide what a line is:
//!
//! | Fields | Line | Meaning |
//! |---|---|---|
//! | 3 | `left\tright\tvalue` | a pair; a side that starts with `@` is a group, in command spelling (the group that faces the pair) |
//! | 2 | `kerning-text\t1` | the header with the version, optional, only as the first line |
//! | 2 | `master\tname` | the master the lines were taken from, for information |
//! | 2 | `unitsPerEm\t1000` | the units per em of the font the values are of; copied pairs say it |
//! | 2 | `direction\tltr` | the pairs' direction: `ltr`, `rtl` or `vertical` |
//! | 4 or more | `group\tside\tname\tmember…` | members of the group `name` on `side` (`left`, `right`, `top`, `bottom`); several lines for one group add up |
//! | 8 | `metrics\tglyph\tlsb\trsb\twidth\tleftKey\trightKey\twidthKey` | a glyph's metrics; an empty field has no value |
//! | 10 | `vmetrics\tglyph\ttsb\tbsb\tvertWidth\tvertOrigin\ttopKey\tbottomKey\tvertWidthKey\tvertOriginKey` | a glyph's vertical metrics (version 2) |
//!
//! There are two versions; a text without a header is version 1. In version 1 one `direction` line,
//! wherever it stands, applies to every pair. In version 2 a `direction` line applies to the pairs
//! after it, there may be several (two sections of one direction add up), pairs before the first
//! one are left to right, and `vmetrics` lines are allowed. A `direction` line without pairs is an
//! empty table of that direction; a text with neither says nothing about kerning.
//!
//! In a `vmetrics` line `vertWidth` and `vertOrigin` are what the layer itself stores, empty where
//! it stores nothing and the master's ascender and descender apply; `tsb` and `bsb` are measured.
//!
//! Blank lines are skipped, a line may end in `\r` and a byte-order mark may come first. Names hold no control characters (the
//! model forbids them), so a tab never occurs inside a field. Values are decimal numbers.
//!
//! Untrusted input: the text, each line and the number of pairs, group members and metrics lines
//! of either kind are capped ([`MAX_TEXT_BYTES`], [`MAX_LINE_BYTES`], [`MAX_PAIRS`],
//! [`MAX_GROUP_MEMBERS`], [`MAX_METRICS_LINES`]); values must be finite and in range. An error names the line (from 1)
//! and the byte offset of the field in the text (from 0). [`write`] refuses what [`read`] would
//! refuse, so what it writes always reads back.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use glyphcraft_model::{Font, MAX_COORDINATE, MAX_GLYPHS, MAX_NAME_LEN};

use crate::kerning::pairs::{NewPair, stored_pairs};
use crate::kerning::{Direction, GroupSide, Position, Side, facing, group_list};
use crate::{MAX_KEY_LEN, SIDEBEARING_RANGE, WIDTH_RANGE};

/// Largest kerning text, in bytes.
pub const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Longest line, in bytes, without the line break.
pub const MAX_LINE_BYTES: usize = 4096;
/// Most pairs one text may hold (also the most one paste or import takes).
pub const MAX_PAIRS: usize = 500_000;
/// Most group members over all group lines: each glyph is in at most one group per side.
pub const MAX_GROUP_MEMBERS: usize = 4 * MAX_GLYPHS;
/// Most metrics lines, and most vertical metrics lines: one per glyph.
pub const MAX_METRICS_LINES: usize = MAX_GLYPHS;
/// The values a kerning pair may have (the 16-bit range the compiled font stores).
pub const VALUE_RANGE: RangeInclusive<f64> = -32_768.0..=32_767.0;
/// The first field of the header line.
pub const HEADER: &str = "kerning-text";
/// The version of a text with the pairs of one direction and no vertical metrics.
pub const VERSION: &str = "1";
/// The version of a text with the pairs of several directions or with vertical metrics.
pub const VERSION_2: &str = "2";
/// The vertical origins a layer may store.
pub const VERT_ORIGIN_RANGE: RangeInclusive<f64> = -MAX_COORDINATE..=MAX_COORDINATE;

/// A parsed kerning text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KerningText {
    pub master: Option<String>,
    /// The units per em of the font the values are of; a paste into a font with another number scales them.
    pub units_per_em: Option<u16>,
    /// The direction of `pairs`; `None` is left to right.
    pub direction: Option<Direction>,
    /// One entry per group, in the order the groups first appear.
    pub groups: Vec<GroupLine>,
    pub metrics: Vec<MetricsLine>,
    pub vertical_metrics: Vec<VerticalMetricsLine>,
    /// In text order.
    pub pairs: Vec<NewPair>,
    /// The pairs of the text's other directions; empty in version 1.
    pub more: Vec<Section>,
}

impl KerningText {
    /// The pairs by direction, in text order: `pairs`, then `more`. Nothing for a text that has
    /// neither a direction nor pairs.
    pub fn sections(&self) -> impl Iterator<Item = (Direction, &[NewPair])> {
        let first = (self.direction.is_some() || !self.pairs.is_empty()).then(|| (self.direction.unwrap_or(Direction::Ltr), self.pairs.as_slice()));
        first.into_iter().chain(self.more.iter().map(|s| (s.direction, s.pairs.as_slice())))
    }

    /// How many pairs all sections hold.
    pub fn pair_count(&self) -> usize {
        self.sections().map(|(_, pairs)| pairs.len()).sum()
    }
}

/// The pairs of one direction, in text order.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub direction: Direction,
    pub pairs: Vec<NewPair>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupLine {
    pub side: GroupSide,
    pub name: String,
    pub members: Vec<String>,
}

/// One glyph's metrics in a master; the keys in the form a metrics field shows them (`=H`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetricsLine {
    pub glyph: String,
    pub lsb: Option<f64>,
    pub rsb: Option<f64>,
    pub width: Option<f64>,
    pub left_key: Option<String>,
    pub right_key: Option<String>,
    pub width_key: Option<String>,
}

/// One glyph's vertical metrics in a master: the sidebearings as measured, the vertical width and
/// origin the layer stores, and the keys in the form a metrics field shows them (`=H`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VerticalMetricsLine {
    pub glyph: String,
    pub tsb: Option<f64>,
    pub bsb: Option<f64>,
    pub vert_width: Option<f64>,
    pub vert_origin: Option<f64>,
    pub top_key: Option<String>,
    pub bottom_key: Option<String>,
    pub vert_width_key: Option<String>,
    pub vert_origin_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ReadError {
    #[error("the kerning text is {0} bytes long; the limit is {MAX_TEXT_BYTES}")]
    TooLarge(usize),
    #[error("line {line} is {len} bytes long; the limit is {MAX_LINE_BYTES}")]
    LineTooLong { line: usize, len: usize },
    #[error("line {line}, byte {byte}: {message}")]
    Bad { line: usize, byte: usize, message: String },
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum WriteError {
    #[error("{what} `{name}` cannot be written: {problem}")]
    Name { what: &'static str, name: String, problem: String },
    #[error("the pair {left} {right} has the value {value}; kerning text takes finite values from -32768 to 32767")]
    Value { left: String, right: String, value: f64 },
    #[error("the metrics of `{glyph}` hold {value}, which is not a finite number in range")]
    Metric { glyph: String, value: f64 },
    #[error("there are {0} pairs; kerning text holds at most {MAX_PAIRS}")]
    TooManyPairs(usize),
    #[error("{0} would make a line longer than {MAX_LINE_BYTES} bytes")]
    LineTooLong(String),
    #[error("the kerning text would be longer than {MAX_TEXT_BYTES} bytes")]
    TooLarge,
}

/// `master`'s own pairs in `direction`, in stored order, with the master's name, the direction
/// and every group on the two sides that face the pairs of that direction. No metrics lines.
pub fn from_master(font: &Font, direction: Direction, master: &str) -> KerningText {
    KerningText {
        master: master_name(font, master),
        direction: Some(direction),
        groups: group_lines(font, &[facing(direction, Position::First), facing(direction, Position::Second)]),
        pairs: own_pairs(font, direction, master),
        ..Default::default()
    }
}

/// `master`'s own pairs in every direction it has pairs in, with the master's name and every group
/// on the four sides. No metrics lines. With left-to-right pairs and groups alone it is
/// [`from_master`] of that direction.
pub fn from_master_all(font: &Font, master: &str) -> KerningText {
    let mut sections =
        Direction::ALL.into_iter().map(|direction| Section { direction, pairs: own_pairs(font, direction, master) }).filter(|s| !s.pairs.is_empty());
    let (direction, pairs) = sections.next().map_or((None, Vec::new()), |s| (Some(s.direction), s.pairs));
    KerningText {
        master: master_name(font, master),
        direction,
        groups: group_lines(font, &[GroupSide::Right, GroupSide::Left, GroupSide::Bottom, GroupSide::Top]),
        pairs,
        more: sections.collect(),
        ..Default::default()
    }
}

fn master_name(font: &Font, master: &str) -> Option<String> {
    font.masters.iter().find(|m| m.id == master).map(|m| m.name.clone())
}

fn own_pairs(font: &Font, direction: Direction, master: &str) -> Vec<NewPair> {
    stored_pairs(font, direction, master).iter().map(|p| NewPair { left: p.left(), right: p.right(), value: p.value }).collect()
}

fn group_lines(font: &Font, sides: &[GroupSide]) -> Vec<GroupLine> {
    let mut groups = Vec::new();
    for side in sides {
        for (name, members) in group_list(font, *side) {
            groups.push(GroupLine { side: *side, name: name.to_string(), members: members.into_iter().map(str::to_string).collect() });
        }
    }
    groups
}

// ---------- writing ----------

/// Writes `doc`: the header, the master and direction lines, group lines, metrics lines, then the
/// pairs, each line ending in `\n`. Version 2 is written only for a `doc` with more than one
/// section or with vertical metrics; there each section's direction line stands before its pairs.
pub fn write(doc: &KerningText) -> Result<String, WriteError> {
    let count = doc.pair_count();
    if count > MAX_PAIRS {
        return Err(WriteError::TooManyPairs(count));
    }
    let version_2 = !doc.more.is_empty() || !doc.vertical_metrics.is_empty();
    let mut out = String::new();
    let line = |out: &mut String, text: &str, what: &dyn Fn() -> String| -> Result<(), WriteError> {
        if text.len() > MAX_LINE_BYTES {
            return Err(WriteError::LineTooLong(what()));
        }
        if out.len() + text.len() + 1 > MAX_TEXT_BYTES {
            return Err(WriteError::TooLarge);
        }
        out.push_str(text);
        out.push('\n');
        Ok(())
    };
    let version = if version_2 { VERSION_2 } else { VERSION };
    line(&mut out, &format!("{HEADER}\t{version}"), &|| "the header".into())?;
    if let Some(m) = &doc.master {
        check_name("master", m)?;
        line(&mut out, &format!("master\t{m}"), &|| format!("master `{m}`"))?;
    }
    if let Some(units) = doc.units_per_em {
        line(&mut out, &format!("unitsPerEm\t{units}"), &|| "the units per em".into())?;
    }
    let direction_line = |out: &mut String, d: Direction| line(out, &format!("direction\t{}", d.name()), &|| "the direction".into());
    if let Some(d) = doc.direction.filter(|_| !version_2) {
        direction_line(&mut out, d)?;
    }
    for g in &doc.groups {
        if Side::parse(&format!("@{}", g.name)).is_err() {
            return Err(WriteError::Name { what: "group", name: g.name.clone(), problem: "not a valid group name".into() });
        }
        let prefix = format!("group\t{}\t{}", g.side.name(), g.name);
        let mut text = prefix.clone();
        let mut count = 0;
        for m in &g.members {
            check_name("glyph", m)?;
            if count > 0 && text.len() + 1 + m.len() > MAX_LINE_BYTES {
                line(&mut out, &text, &|| format!("group `{}`", g.name))?;
                text.clone_from(&prefix);
                count = 0;
            }
            text.push('\t');
            text.push_str(m);
            count += 1;
        }
        if count > 0 {
            line(&mut out, &text, &|| format!("group `{}`", g.name))?;
        }
    }
    for m in &doc.metrics {
        let text = metrics_line(
            "metrics",
            &m.glyph,
            &[(m.lsb, &SIDEBEARING_RANGE), (m.rsb, &SIDEBEARING_RANGE), (m.width, &WIDTH_RANGE)],
            &[&m.left_key, &m.right_key, &m.width_key],
        )?;
        line(&mut out, &text, &|| format!("the metrics of `{}`", m.glyph))?;
    }
    for m in &doc.vertical_metrics {
        let text = metrics_line(
            "vmetrics",
            &m.glyph,
            &[(m.tsb, &SIDEBEARING_RANGE), (m.bsb, &SIDEBEARING_RANGE), (m.vert_width, &WIDTH_RANGE), (m.vert_origin, &VERT_ORIGIN_RANGE)],
            &[&m.top_key, &m.bottom_key, &m.vert_width_key, &m.vert_origin_key],
        )?;
        line(&mut out, &text, &|| format!("the vertical metrics of `{}`", m.glyph))?;
    }
    for (direction, pairs) in doc.sections() {
        if version_2 {
            direction_line(&mut out, direction)?;
        }
        for p in pairs {
            let text = pair_line(p)?;
            line(&mut out, &text, &|| format!("the pair {} {}", p.left.command(), p.right.command()))?;
        }
    }
    Ok(out)
}

/// A metrics line of `kind`: the glyph, the values (each in its range, or empty), the keys.
fn metrics_line(kind: &str, glyph: &str, values: &[(Option<f64>, &RangeInclusive<f64>)], keys: &[&Option<String>]) -> Result<String, WriteError> {
    check_name("glyph", glyph)?;
    let mut fields = vec![kind.to_string(), glyph.to_string()];
    for (v, range) in values {
        match v {
            Some(v) if !(v.is_finite() && range.contains(v)) => return Err(WriteError::Metric { glyph: glyph.to_string(), value: *v }),
            Some(v) => fields.push(number(*v)),
            None => fields.push(String::new()),
        }
    }
    for k in keys {
        let k = k.as_deref().unwrap_or_default();
        if k.len() > MAX_KEY_LEN || k.chars().any(char::is_control) {
            return Err(WriteError::Name {
                what: "metrics key",
                name: k.chars().take(40).collect(),
                problem: "too long or holds a control character".into(),
            });
        }
        fields.push(k.to_string());
    }
    Ok(fields.join("\t"))
}

fn pair_line(p: &NewPair) -> Result<String, WriteError> {
    let (left, right) = (p.left.command(), p.right.command());
    for (side, text) in [(&p.left, &left), (&p.right, &right)] {
        let problem = match Side::parse(text) {
            Ok(read) if read == *side => continue,
            Ok(_) => "it does not read back as the same side".to_string(),
            Err(e) => e.to_string(),
        };
        let what = if side.is_group() { "group" } else { "glyph" };
        return Err(WriteError::Name { what, name: side.name().chars().take(40).collect(), problem });
    }
    if !(p.value.is_finite() && VALUE_RANGE.contains(&p.value)) {
        return Err(WriteError::Value { left, right, value: p.value });
    }
    Ok(format!("{left}\t{right}\t{}", number(p.value)))
}

fn check_name(what: &'static str, name: &str) -> Result<(), WriteError> {
    let problem = if name.trim().is_empty() {
        "it is empty or blank"
    } else if name.len() > MAX_NAME_LEN {
        "it is longer than 255 bytes"
    } else if name.chars().any(char::is_control) {
        "it holds a control character"
    } else {
        return Ok(());
    };
    Err(WriteError::Name { what, name: name.chars().take(40).collect(), problem: problem.into() })
}

/// The shortest decimal text that reads back as `v` (`-40`, `12.5`).
fn number(v: f64) -> String {
    format!("{v}")
}

// ---------- reading ----------

/// Reads a kerning text.
pub fn read(text: &str) -> Result<KerningText, ReadError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(ReadError::TooLarge(text.len()));
    }
    let bytes = text.len();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut doc = KerningText::default();
    let mut group_at: HashMap<(GroupSide, String), usize> = HashMap::new();
    let mut members = 0usize;
    // Offsets count from the start of the text as given.
    let mut offset = bytes - text.len();
    let mut first_line = true;
    let mut version_2 = false;
    let mut pairs = 0usize;
    // The section pairs go to: `None` is `doc.pairs`, else a position in `doc.more`.
    let mut section: Option<usize> = None;
    for (i, raw) in text.split('\n').enumerate() {
        let line_no = i + 1;
        let start = offset;
        offset += raw.len() + 1;
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.len() > MAX_LINE_BYTES {
            return Err(ReadError::LineTooLong { line: line_no, len: line.len() });
        }
        if line.trim().is_empty() {
            continue;
        }
        let was_first = std::mem::replace(&mut first_line, false);
        let mut fields: Vec<(usize, &str)> = Vec::new();
        let mut at = start;
        for f in line.split('\t') {
            fields.push((at, f));
            at += f.len() + 1;
        }
        let bad = |byte: usize, message: String| ReadError::Bad { line: line_no, byte, message };
        match fields.as_slice() {
            [(lb, l), (rb, r), (vb, v)] => {
                if pairs >= MAX_PAIRS {
                    return Err(bad(start, format!("more than {MAX_PAIRS} pairs")));
                }
                let left = Side::parse(l).map_err(|e| bad(*lb, format!("left side: {e}")))?;
                let right = Side::parse(r).map_err(|e| bad(*rb, format!("right side: {e}")))?;
                let value = read_number(v, &VALUE_RANGE).map_err(|m| bad(*vb, m))?;
                let list = match section.and_then(|i| doc.more.get_mut(i)) {
                    Some(s) => &mut s.pairs,
                    None => &mut doc.pairs,
                };
                list.push(NewPair { left, right, value });
                pairs += 1;
            }
            [(kb, k), (vb, v)] => match *k {
                HEADER if was_first => match *v {
                    VERSION => {}
                    VERSION_2 => version_2 = true,
                    _ => {
                        return Err(bad(
                            *vb,
                            format!("version `{}` is not supported; this program reads versions {VERSION} and {VERSION_2}", clip(v)),
                        ));
                    }
                },
                HEADER => return Err(bad(*kb, "the header may only be the first line".into())),
                "master" => {
                    if doc.master.is_some() {
                        return Err(bad(*kb, "a second master line".into()));
                    }
                    read_name(v).map_err(|m| bad(*vb, format!("master: {m}")))?;
                    doc.master = Some(v.to_string());
                }
                "unitsPerEm" => {
                    let units = v.parse::<u16>().ok().filter(|units| *units > 0);
                    if doc.units_per_em.is_some() || units.is_none() {
                        return Err(bad(*vb, format!("units per em `{}` is not one number from 1 to 65535", clip(v))));
                    }
                    doc.units_per_em = units;
                }
                "direction" => {
                    if doc.direction.is_some() && !version_2 {
                        return Err(bad(*kb, format!("a second direction line; a text with several needs the header `{HEADER}` {VERSION_2}")));
                    }
                    let d = Direction::from_name(v).ok_or_else(|| bad(*vb, format!("direction `{}` is not ltr, rtl or vertical", clip(v))))?;
                    if version_2 && !doc.pairs.is_empty() {
                        // Pairs before the first direction line are left to right.
                        doc.direction.get_or_insert(Direction::Ltr);
                    }
                    let first = *doc.direction.get_or_insert(d);
                    section = if first == d {
                        None
                    } else {
                        Some(doc.more.iter().position(|s| s.direction == d).unwrap_or_else(|| {
                            doc.more.push(Section { direction: d, pairs: Vec::new() });
                            doc.more.len() - 1
                        }))
                    };
                }
                other => return Err(bad(*kb, format!("`{}` is not a line kind this format knows (master, unitsPerEm, direction)", clip(other)))),
            },
            [(_, "group"), (sb, side), (nb, name), rest @ ..] if !rest.is_empty() => {
                let side =
                    GroupSide::from_name(side).ok_or_else(|| bad(*sb, format!("group side `{}` is not left, right, top or bottom", clip(side))))?;
                if let Err(e) = Side::parse(&format!("@{name}")) {
                    return Err(bad(*nb, e.to_string()));
                }
                members += rest.len();
                if members > MAX_GROUP_MEMBERS {
                    return Err(bad(start, format!("more than {MAX_GROUP_MEMBERS} group members")));
                }
                for (mb, m) in rest {
                    read_name(m).map_err(|msg| bad(*mb, format!("group member: {msg}")))?;
                }
                let key = (side, name.to_string());
                let gi = match group_at.get(&key) {
                    Some(gi) => *gi,
                    None => {
                        doc.groups.push(GroupLine { side, name: name.to_string(), members: Vec::new() });
                        group_at.insert(key, doc.groups.len() - 1);
                        doc.groups.len() - 1
                    }
                };
                if let Some(g) = doc.groups.get_mut(gi) {
                    g.members.extend(rest.iter().map(|(_, m)| m.to_string()));
                }
            }
            [(_, "metrics"), (gb, glyph), (lb, lsb), (rb, rsb), (wb, width), (_, lk), (_, rk), (_, wk)] => {
                if doc.metrics.len() >= MAX_METRICS_LINES {
                    return Err(bad(start, format!("more than {MAX_METRICS_LINES} metrics lines")));
                }
                read_name(glyph).map_err(|m| bad(*gb, format!("glyph: {m}")))?;
                let opt = |b: usize, v: &str, range: &RangeInclusive<f64>| read_optional(v, range).map_err(|m| bad(b, m));
                check_keys(fields.get(5..).unwrap_or_default()).map_err(|(b, m)| bad(b, m))?;
                doc.metrics.push(MetricsLine {
                    glyph: glyph.to_string(),
                    lsb: opt(*lb, lsb, &SIDEBEARING_RANGE)?,
                    rsb: opt(*rb, rsb, &SIDEBEARING_RANGE)?,
                    width: opt(*wb, width, &WIDTH_RANGE)?,
                    left_key: read_key(lk),
                    right_key: read_key(rk),
                    width_key: read_key(wk),
                });
            }
            [(kb, "vmetrics"), _, _, _, ..] if !version_2 => {
                return Err(bad(*kb, format!("a vmetrics line needs the header `{HEADER}` {VERSION_2}")));
            }
            [(_, "vmetrics"), (gb, glyph), (tb, tsb), (bb, bsb), (wb, width), (ob, origin), (_, tk), (_, bk), (_, wk), (_, ok)] => {
                if doc.vertical_metrics.len() >= MAX_METRICS_LINES {
                    return Err(bad(start, format!("more than {MAX_METRICS_LINES} vmetrics lines")));
                }
                read_name(glyph).map_err(|m| bad(*gb, format!("glyph: {m}")))?;
                let opt = |b: usize, v: &str, range: &RangeInclusive<f64>| read_optional(v, range).map_err(|m| bad(b, m));
                check_keys(fields.get(6..).unwrap_or_default()).map_err(|(b, m)| bad(b, m))?;
                doc.vertical_metrics.push(VerticalMetricsLine {
                    glyph: glyph.to_string(),
                    tsb: opt(*tb, tsb, &SIDEBEARING_RANGE)?,
                    bsb: opt(*bb, bsb, &SIDEBEARING_RANGE)?,
                    vert_width: opt(*wb, width, &WIDTH_RANGE)?,
                    vert_origin: opt(*ob, origin, &VERT_ORIGIN_RANGE)?,
                    top_key: read_key(tk),
                    bottom_key: read_key(bk),
                    vert_width_key: read_key(wk),
                    vert_origin_key: read_key(ok),
                });
            }
            [(kb, "vmetrics"), _, _, _, ..] => return Err(bad(*kb, format!("a vmetrics line has 10 fields, this one has {}", fields.len()))),
            [(kb, "metrics"), ..] => return Err(bad(*kb, format!("a metrics line has 8 fields, this one has {}", fields.len()))),
            [(kb, "group"), ..] => return Err(bad(*kb, "a group line needs a side, a name and at least one member".into())),
            _ => return Err(bad(start, format!("a pair line has 3 fields (left, right, value), this one has {}", fields.len()))),
        }
    }
    Ok(doc)
}

fn read_number(text: &str, range: &RangeInclusive<f64>) -> Result<f64, String> {
    let t = text.trim();
    let ok = !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E'));
    let v = if ok { t.parse::<f64>().ok() } else { None };
    match v {
        Some(v) if v.is_finite() && range.contains(&v) => Ok(v),
        Some(v) if v.is_finite() => Err(format!("{v} is outside {} to {}", range.start(), range.end())),
        Some(_) => Err(format!("`{}` is too large", clip(t))),
        None => Err(format!("`{}` is not a number", clip(t))),
    }
}

/// A metrics field: a number in `range`, or nothing.
fn read_optional(text: &str, range: &RangeInclusive<f64>) -> Result<Option<f64>, String> {
    if text.trim().is_empty() { Ok(None) } else { read_number(text, range).map(Some) }
}

fn read_key(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

/// Checks the key fields of a metrics line, each with its byte offset; an error names the byte.
fn check_keys(fields: &[(usize, &str)]) -> Result<(), (usize, String)> {
    for (b, k) in fields {
        if k.len() > MAX_KEY_LEN {
            return Err((*b, format!("a metrics key may be at most {MAX_KEY_LEN} bytes long")));
        }
        if let Some((at, _)) = k.char_indices().find(|(_, c)| c.is_control()) {
            return Err((b + at, "a metrics key may not hold a control character".into()));
        }
    }
    Ok(())
}

fn read_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        Err("the name is empty".into())
    } else if name.len() > MAX_NAME_LEN {
        Err(format!("the name is longer than {MAX_NAME_LEN} bytes"))
    } else if name.chars().any(char::is_control) {
        Err("the name holds a control character".into())
    } else {
        Ok(())
    }
}

/// At most 40 characters of untrusted text, for a message.
fn clip(text: &str) -> String {
    let mut out: String = text.chars().take(40).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    fn pair(left: &str, right: &str, value: f64) -> NewPair {
        NewPair { left: Side::parse(left).unwrap(), right: Side::parse(right).unwrap(), value }
    }

    #[test]
    fn every_line_kind_reads_back_and_long_groups_split_across_lines() {
        let members: Vec<String> = (0..800).map(|i| format!("glyph{i:05}")).collect();
        let doc = KerningText {
            master: Some("Regular".into()),
            direction: Some(Direction::Rtl),
            groups: vec![
                GroupLine { side: GroupSide::Left, name: "big".into(), members: members.clone() },
                GroupLine { side: GroupSide::Right, name: "big".into(), members: vec!["a".into()] },
            ],
            metrics: vec![
                MetricsLine {
                    glyph: "a".into(),
                    lsb: Some(12.5),
                    rsb: Some(-3.0),
                    width: Some(500.0),
                    left_key: Some("=n".into()),
                    ..Default::default()
                },
                MetricsLine { glyph: "space".into(), width: Some(250.0), width_key: Some("==n*0.5".into()), ..Default::default() },
            ],
            pairs: vec![pair("@big", "a", -40.0), pair("a", "@big", 0.25), pair("b", "c", -0.0)],
            ..Default::default()
        };
        let text = write(&doc).unwrap();
        assert!(text.lines().all(|l| l.len() <= MAX_LINE_BYTES));
        assert!(text.lines().filter(|l| l.starts_with("group\tleft\tbig\t")).count() > 1, "a long group takes several lines");
        assert!(text.contains("\nmetrics\tspace\t\t\t250\t\t\t==n*0.5\n"), "{text}");
        assert!(text.ends_with("@big\ta\t-40\na\t@big\t0.25\nb\tc\t-0\n"), "{text}");
        assert_eq!(read(&text).unwrap(), doc);
        assert_eq!(read(&text.replace('\n', "\r\n")).unwrap(), doc, "CRLF line ends");
        assert_eq!(read(&format!("\u{feff}{text}")).unwrap(), doc, "a byte-order mark");
        assert!(read("\u{feff}a\tb\tx").unwrap_err().to_string().contains("line 1, byte 7"), "offsets count the mark");
    }

    /// Sections in three directions, groups on four sides and vertical metrics with every field.
    fn every_direction() -> KerningText {
        KerningText {
            units_per_em: Some(1000),
            master: Some("Regular".into()),
            direction: Some(Direction::Rtl),
            groups: vec![
                GroupLine { side: GroupSide::Bottom, name: "flat".into(), members: vec!["A".into()] },
                GroupLine { side: GroupSide::Top, name: "flat".into(), members: vec!["T".into()] },
            ],
            metrics: vec![MetricsLine { glyph: "A".into(), lsb: Some(3.0), ..Default::default() }],
            vertical_metrics: vec![
                VerticalMetricsLine {
                    glyph: "A".into(),
                    tsb: Some(70.5),
                    bsb: Some(-12.0),
                    vert_width: Some(1100.0),
                    vert_origin: Some(-40_000.0),
                    top_key: Some("=H".into()),
                    bottom_key: Some("==|".into()),
                    vert_width_key: Some("=T-100".into()),
                    vert_origin_key: Some("==T".into()),
                },
                VerticalMetricsLine { glyph: "T".into(), tsb: Some(1.0), bottom_key: Some("=A".into()), ..Default::default() },
            ],
            pairs: vec![pair("A", "T", 5.0)],
            more: vec![
                Section { direction: Direction::Vertical, pairs: vec![pair("@flat", "@flat", -30.0), pair("A", "T", 7.5)] },
                Section { direction: Direction::Ltr, pairs: vec![pair("A", "T", -80.0)] },
            ],
        }
    }

    #[test]
    fn several_directions_and_vertical_metrics_make_version_2_and_read_back() {
        let doc = every_direction();
        let text = write(&doc).unwrap();
        assert!(text.starts_with("kerning-text\t2\nmaster\tRegular\nunitsPerEm\t1000\ngroup\tbottom\tflat\tA\n"), "{text}");
        assert!(text.contains("\nvmetrics\tA\t70.5\t-12\t1100\t-40000\t=H\t==|\t=T-100\t==T\nvmetrics\tT\t1\t\t\t\t\t=A\t\t\n"), "{text}");
        assert!(
            text.ends_with("\ndirection\trtl\nA\tT\t5\ndirection\tvertical\n@flat\t@flat\t-30\nA\tT\t7.5\ndirection\tltr\nA\tT\t-80\n"),
            "{text}"
        );
        assert_eq!(read(&text).unwrap(), doc);
        // One section and no vertical metrics stay version 1, with the direction line at the top.
        let one = KerningText { vertical_metrics: Vec::new(), more: Vec::new(), ..doc };
        let text = write(&one).unwrap();
        assert!(text.starts_with("kerning-text\t1\nmaster\tRegular\nunitsPerEm\t1000\ndirection\trtl\ngroup\t"), "{text}");
        assert_eq!(read(&text).unwrap(), one);
    }

    #[test]
    fn direction_lines_apply_to_the_whole_of_version_1_and_to_what_follows_in_version_2() {
        let sections = |text: &str| -> Vec<(Direction, Vec<f64>)> {
            read(text).unwrap().sections().map(|(d, pairs)| (d, pairs.iter().map(|p| p.value).collect())).collect()
        };
        assert_eq!(sections("a\tb\t1\ndirection\trtl\na\tc\t2\n"), [(Direction::Rtl, vec![1.0, 2.0])], "version 1, without a header");
        assert_eq!(sections("a\tb\t1\n"), [(Direction::Ltr, vec![1.0])]);
        assert_eq!(
            sections("kerning-text\t2\na\tb\t1\ndirection\trtl\na\tb\t2\ndirection\tltr\na\tc\t3\ndirection\trtl\na\tc\t4\n"),
            [(Direction::Ltr, vec![1.0, 3.0]), (Direction::Rtl, vec![2.0, 4.0])],
            "sections of one direction add up"
        );
        assert_eq!(sections("kerning-text\t2\ndirection\tvertical\n"), [(Direction::Vertical, Vec::new())], "an empty table");
        assert!(sections("kerning-text\t2\nmaster\tRegular\n").is_empty(), "nothing about kerning");
    }

    #[test]
    fn hostile_vertical_lines_and_directions_name_their_line() {
        for (body, says) in [
            ("vmetrics\tA\tx\t\t\t\t\t\t\t", "line 2, byte 26: `x` is not a number"),
            ("vmetrics\tA\t\t\t-1\t\t\t\t\t", "outside 0 to 65535"),
            ("vmetrics\tA\t\t\t\t1e7\t\t\t\t", "outside -1000000 to 1000000"),
            ("vmetrics\tA\t\t\t\t1e999\t\t\t\t", "too large"),
            ("vmetrics\t\t\t\t\t\t\t\t\t", "glyph: the name is empty"),
            ("vmetrics\tA\t\t\t\t\t\t\ta\u{1}\t", "control character"),
            ("vmetrics\tA\t1\t2", "10 fields, this one has 4"),
            ("vmetrics\tA\t1\t2\t3\t4\t\t\t\t\t", "10 fields, this one has 11"),
            ("direction\tdown", "ltr, rtl or vertical"),
        ] {
            let e = read(&format!("kerning-text\t2\n{body}")).unwrap_err().to_string();
            assert!(e.contains(says) && e.starts_with("line 2, byte "), "{body:?}: {e}");
        }
        let long = format!("kerning-text\t2\nvmetrics\tA\t\t\t\t\t{}\t\t\t", "k".repeat(MAX_KEY_LEN + 1));
        assert!(read(&long).unwrap_err().to_string().contains("metrics key"));
        let e = read("vmetrics\tA\t1\t2\t3\t4\t\t\t\t").unwrap_err().to_string();
        assert!(e.contains("line 1") && e.contains("needs the header"), "{e}");

        // The limits hold over all sections and for vertical lines on their own.
        let halves = |n: usize| format!("kerning-text\t2\n{}direction\trtl\n{}", "a\tb\t1\n".repeat(MAX_PAIRS / 2), "a\tb\t1\n".repeat(n));
        assert_eq!(read(&halves(MAX_PAIRS - MAX_PAIRS / 2)).unwrap().pair_count(), MAX_PAIRS);
        assert!(read(&halves(MAX_PAIRS - MAX_PAIRS / 2 + 1)).unwrap_err().to_string().contains("more than"));
        let lines = |n: usize| format!("kerning-text\t2\n{}", "vmetrics\ta\t\t\t\t\t\t\t\t\n".repeat(n));
        assert_eq!(read(&lines(MAX_METRICS_LINES)).unwrap().vertical_metrics.len(), MAX_METRICS_LINES);
        assert!(read(&lines(MAX_METRICS_LINES + 1)).unwrap_err().to_string().contains("vmetrics lines"));

        // Writing refuses the same values.
        let refused = |line: VerticalMetricsLine| write(&KerningText { vertical_metrics: vec![line], ..Default::default() }).is_err();
        assert!(refused(VerticalMetricsLine { glyph: "A".into(), vert_width: Some(-1.0), ..Default::default() }));
        assert!(refused(VerticalMetricsLine { glyph: "A".into(), vert_origin: Some(f64::NAN), ..Default::default() }));
        assert!(refused(VerticalMetricsLine { glyph: "A".into(), top_key: Some("a\tb".into()), ..Default::default() }));
        let many = Section { direction: Direction::Rtl, pairs: vec![pair("a", "b", 1.0); MAX_PAIRS] };
        let doc = KerningText { pairs: vec![pair("a", "b", 1.0)], more: vec![many], ..Default::default() };
        assert!(matches!(write(&doc), Err(WriteError::TooManyPairs(_))));
    }

    #[test]
    fn write_refuses_what_read_would_refuse() {
        for bad in [f64::NAN, f64::INFINITY, 40_000.0] {
            let doc = KerningText { pairs: vec![pair("a", "b", bad)], ..Default::default() };
            assert!(matches!(write(&doc), Err(WriteError::Value { .. })), "{bad}");
        }
        let doc = KerningText {
            pairs: vec![NewPair { left: Side::Group("has space".into()), right: Side::Glyph("b".into()), value: 1.0 }],
            ..Default::default()
        };
        assert!(write(&doc).is_err());
        let doc =
            KerningText { pairs: vec![NewPair { left: Side::Glyph("@x".into()), right: Side::Glyph("b".into()), value: 1.0 }], ..Default::default() };
        assert!(write(&doc).is_err(), "a glyph named like a group would read back as a group");
        let doc =
            KerningText { groups: vec![GroupLine { side: GroupSide::Left, name: "g".into(), members: vec!["a\tb".into()] }], ..Default::default() };
        assert!(write(&doc).is_err());
    }

    #[test]
    fn hostile_text_fails_with_a_message() {
        assert!(matches!(read(&"a\tb\t1\n".repeat(MAX_TEXT_BYTES / 6 + 1)), Err(ReadError::TooLarge(_))));
        assert!(matches!(read(&"x".repeat(MAX_LINE_BYTES + 1)), Err(ReadError::LineTooLong { line: 1, .. })));
        let members = vec!["a"; 5000].join("\t");
        let many = format!("group\tleft\tg\t{}\n", members.get(..3999).unwrap()).repeat(MAX_GROUP_MEMBERS / 2000 + 2);
        assert!(read(&many).unwrap_err().to_string().contains("group members"));
        assert!(read("metrics\ta\tx\t\t\t\t\t").unwrap_err().to_string().contains("line 1, byte 10"));
        assert!(read(&format!("metrics\ta\t\t\t\t{}\t\t", "k".repeat(300))).unwrap_err().to_string().contains("metrics key"));
        assert!(read("master\ta\nmaster\tb").is_err());
        assert_eq!(read("").unwrap(), KerningText::default());
    }

    #[test]
    fn every_limit_holds_at_the_limit_and_one_past() {
        let pairs = |n: usize| "a\tb\t1\n".repeat(n);
        assert_eq!(read(&pairs(MAX_PAIRS)).unwrap().pairs.len(), MAX_PAIRS);
        assert!(read(&pairs(MAX_PAIRS + 1)).unwrap_err().to_string().contains("more than"));

        let metrics = |n: usize| "metrics\ta\t\t\t\t\t\t\n".repeat(n);
        assert_eq!(read(&metrics(MAX_METRICS_LINES)).unwrap().metrics.len(), MAX_METRICS_LINES);
        assert!(read(&metrics(MAX_METRICS_LINES + 1)).unwrap_err().to_string().contains("metrics lines"));

        // Group lines of 2,040 members each: the member count is over all lines.
        let line = format!("group\tleft\tg{}\n", "\ta".repeat(2040));
        let lines = MAX_GROUP_MEMBERS / 2040;
        let rest = MAX_GROUP_MEMBERS - lines * 2040;
        let at_limit = format!("{}group\tleft\th{}\n", line.repeat(lines), "\ta".repeat(rest));
        assert_eq!(read(&at_limit).unwrap().groups.iter().map(|g| g.members.len()).sum::<usize>(), MAX_GROUP_MEMBERS);
        let past = format!("{at_limit}group\tright\tg\ta\n");
        assert!(read(&past).unwrap_err().to_string().contains("group members"));

        // A line of exactly the limit is read, one byte more is refused.
        let fill = |n: usize| format!("group\tleft\tg{}", "\ta".repeat(n));
        assert_eq!(fill(MAX_LINE_BYTES / 2 - 6).len(), MAX_LINE_BYTES);
        assert!(read(&fill(MAX_LINE_BYTES / 2 - 6)).is_ok());
        assert!(matches!(read(&format!("{}x", fill(MAX_LINE_BYTES / 2 - 6))), Err(ReadError::LineTooLong { line: 1, .. })));
        assert!(read(&format!("{}\r", fill(MAX_LINE_BYTES / 2 - 6))).is_ok(), "the carriage return is not part of the line");

        // Names: 255 bytes pass, 256 do not.
        assert!(read(&format!("{}\tb\t1", "n".repeat(MAX_NAME_LEN))).is_ok());
        assert!(read(&format!("{}\tb\t1", "n".repeat(MAX_NAME_LEN + 1))).unwrap_err().to_string().contains("at most"));
        assert!(read(&format!("master\t{}", "n".repeat(MAX_NAME_LEN + 1))).is_err());
    }

    #[test]
    fn odd_numbers_and_lines_give_a_message() {
        for (text, says) in [
            ("a\tb\t32768", "outside"),
            ("a\tb\t-32769", "outside"),
            ("a\tb\t1e5", "outside"),
            ("a\tb\t1e999", "too large"),
            ("a\tb\t-1e999", "too large"),
            ("a\tb\t", "not a number"),
            ("a\tb\t-", "not a number"),
            ("a\tb\t.", "not a number"),
            ("a\tb\te", "not a number"),
            ("a\tb\t1 2", "not a number"),
            ("a\tb\t१२", "not a number"),
            ("a\tb\tnan", "not a number"),
            ("a\tb\tinf", "not a number"),
            ("a\t\t1", "empty"),
            ("\tb\t1", "empty"),
            ("a\tb", "not a line kind"),
            ("a", "3 fields (left, right, value), this one has 1"),
            ("a\tb\tc\td", "3 fields (left, right, value), this one has 4"),
            ("metrics\ta\tb\tc", "8 fields"),
            ("group\tleft\tg\t", "empty"),
            ("group\tmiddle\tg\ta", "left, right"),
            ("group\tleft\t\ta", ""),
            ("kerning-text\t3", "version"),
            ("a\tb\t1\nkerning-text\t1", "first line"),
            ("direction\tdiagonal", "ltr, rtl or vertical"),
            ("direction\tltr\ndirection\trtl", "second direction"),
            ("a\u{0}\tb\t1", "control"),
        ] {
            let e = read(text).unwrap_err().to_string();
            assert!(e.contains(says), "{text:?}: {e}");
        }
        // The digits of a number with hundreds of places make infinity, not a hang or a panic.
        assert!(read(&format!("a\tb\t{}", "9".repeat(400))).unwrap_err().to_string().contains("too large"));
        // The byte offset counts bytes of the text, not characters.
        assert!(read("é\tb\tx").unwrap_err().to_string().contains("byte 5"));
    }

    /// Every character of a good text replaced in turn by awkward ones: the reader answers, whatever it says.
    #[test]
    fn a_good_text_with_any_character_replaced_never_panics() {
        let doc = KerningText {
            master: Some("Regular".into()),
            direction: Some(Direction::Ltr),
            groups: vec![GroupLine { side: GroupSide::Left, name: "g".into(), members: vec!["a".into(), "b".into()] }],
            metrics: vec![MetricsLine { glyph: "a".into(), lsb: Some(1.5), width: Some(500.0), left_key: Some("=n".into()), ..Default::default() }],
            pairs: vec![pair("@g", "a", -40.0), pair("a", "b", 12.5)],
            ..Default::default()
        };
        let replacements = ["\0", "\n", "\r", "\t", "@", " ", "-", "e", "9", "é", "\u{10FFFF}", "\u{feff}", "\u{85}"];
        let mut answered = 0usize;
        for text in [write(&doc).unwrap(), write(&every_direction()).unwrap()] {
            for (at, c) in text.char_indices() {
                for r in replacements {
                    let mut changed = String::with_capacity(text.len() + 4);
                    changed.push_str(text.get(..at).unwrap_or_default());
                    changed.push_str(r);
                    changed.push_str(text.get(at + c.len_utf8()..).unwrap_or_default());
                    let _ = read(&changed);
                    answered += 1;
                }
                let _ = read(text.get(..at).unwrap_or_default());
            }
        }
        assert!(answered > 500, "{answered}");
    }

    /// Names that are hard to write: whatever `write` accepts, `read` gives back unchanged.
    #[test]
    fn what_write_gives_always_reads_back() {
        let long = "n".repeat(MAX_NAME_LEN + 1);
        let names = [
            "a",
            " ",
            "a b",
            " a",
            "a\tb",
            "a\nb",
            "a\r",
            "\r",
            "\u{0}",
            "\u{85}",
            "\u{2028}",
            "@x",
            "@",
            "kerning-text",
            "group",
            "metrics",
            "master",
            "direction",
            "ü",
            "-1",
            "=H",
            "",
            &long,
        ];
        let mut written = 0;
        for name in names {
            for other in ["b", name] {
                let doc = KerningText {
                    master: Some(name.into()),
                    groups: vec![GroupLine { side: GroupSide::Left, name: "g".into(), members: vec![name.into(), other.into()] }],
                    metrics: vec![MetricsLine { glyph: name.into(), left_key: Some(other.into()), lsb: Some(1.0), ..Default::default() }],
                    pairs: vec![NewPair { left: Side::Glyph(name.into()), right: Side::Glyph(other.into()), value: -5.0 }],
                    ..Default::default()
                };
                let doc = KerningText {
                    metrics: doc
                        .metrics
                        .into_iter()
                        .map(|mut m| {
                            m.left_key = m.left_key.filter(|k| !k.is_empty());
                            m
                        })
                        .collect(),
                    ..doc
                };
                if let Ok(text) = write(&doc) {
                    assert_eq!(read(&text).as_ref(), Ok(&doc), "{name:?} {other:?}: {text:?}");
                    written += 1;
                }
                // Each kind of line on its own, so one bad field does not hide the others.
                for part in [
                    KerningText { master: doc.master.clone(), ..Default::default() },
                    KerningText { groups: doc.groups.clone(), ..Default::default() },
                    KerningText { metrics: doc.metrics.clone(), ..Default::default() },
                    KerningText { pairs: doc.pairs.clone(), ..Default::default() },
                ] {
                    if let Ok(text) = write(&part) {
                        assert_eq!(read(&text).as_ref(), Ok(&part), "{name:?} {other:?}: {text:?}");
                        written += 1;
                    }
                }
            }
        }
        assert!(written > 20, "{written}");
        assert!(
            write(&KerningText {
                pairs: vec![NewPair { left: Side::Glyph("a\nb".into()), right: Side::Glyph("b".into()), value: 1.0 }],
                ..Default::default()
            })
            .unwrap_err()
            .to_string()
            .contains("control character")
        );
    }
}
