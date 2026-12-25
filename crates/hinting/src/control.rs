//! TTFAutohint control instructions: per-glyph corrections in ttfautohint's control syntax, as
//! the handbook lists it (`left`, `right`, `nodir`, `touch`, `point`, one-letter abbreviations).
//!
//! `left`, `right` and `nodir` feed our autohinter's analysis; `touch` and `point` become
//! Delta-like corrections. Text over [`MAX_CONTROL_TEXT`] bytes or [`MAX_CONTROL_LINES`] lines is
//! refused. Rows: `hinting.tt.param.ttfAutohintControlInstructions`,
//! `autohint.tt.controlInstructions.syntax`.
//!
//! The grammar is the one ttfautohint's manual gives (read as user documentation): entries end at
//! a semicolon or a line end, a backslash at the end of a line continues it, `#` starts a
//! comment. An entry is an optional font index, one or more comma-separated glyph names,
//! indexes (decimal, octal after `0`, hexadecimal after `0x`) or `first-last` ranges of them,
//! then one of
//!
//! | Form | Meaning |
//! |---|---|
//! | `left` or `right` points [`(` left offset `,` right offset `)`] | a segment of that direction |
//! | `nodir` points | weak points |
//! | `touch` or `point` points [`xshift` x] [`yshift` y] `@` sizes | a correction at those sizes |
//! | script feature `@` glyphs | the glyphs are hinted as that script's style |
//! | script feature `width` widths | the style's horizontal stem widths, in font units |
//!
//! The style forms take an optional font index first, like the others. Tags are four characters;
//! [`crate::tt_styles`] applies the forms. Each keyword may be shortened to its first letter. Points and sizes are comma-separated
//! numbers or `a-b` ranges, whose ends may be left out: `-4` starts at the first point or at 6
//! pixels, `8-` ends at the glyph's last point or at 53 pixels. Shifts are pixels from −1 to 1.
//!
//! [`parse`] keeps glyph names, indexes and ranges as written; [`ControlInstructions::resolve_glyphs`]
//! turns them into names against the glyph order of the font being hinted.

use std::collections::HashMap;

use glyphcraft_model::{Font, glyph_props};

use crate::settings::glyph_data;
use crate::{HintingError, MAX_CONTROL_LINES, MAX_CONTROL_TEXT, MAX_DELTA_PPM};

/// Points one entry may name, ranges expanded.
pub const MAX_CONTROL_POINTS: usize = 65_536;
/// Highest point index an entry may name (the TrueType point limit).
const MAX_POINT_INDEX: u32 = 65_535;
/// The sizes a range without a first or a last one takes: those ttfautohint's manual allows in
/// control instructions.
const FIRST_SIZE: u32 = 6;
const LAST_SIZE: u32 = 53;
/// Stem widths one style line may give.
const MAX_STYLE_WIDTHS: usize = 64;
/// Largest left or right offset, in font units (the range of a TrueType coordinate).
const MAX_OFFSET: u32 = 32_767;
/// Points and sizes all parsed lines hold together: an entry's numbers are copied once per glyph
/// it names, so the text's size alone does not bound them.
pub const MAX_CONTROL_NUMBERS: usize = 1 << 22;

/// What one line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    /// Each point is a one-point segment whose outline runs left (or right) from it, from the
    /// point's x plus the left offset to its x plus the right offset (font units).
    Left {
        left_offset: i32,
        right_offset: i32,
    },
    Right {
        left_offset: i32,
        right_offset: i32,
    },
    /// Points are weak (no direction).
    NoDir,
    /// Shift the points at the given sizes before IUP, which then leaves them where they are.
    Touch {
        x_shift: f64,
        y_shift: f64,
    },
    /// Shift the points at the given sizes after IUP.
    Point {
        x_shift: f64,
        y_shift: f64,
    },
}

/// One control instruction.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlLine {
    /// 1-based line in the text, for messages.
    pub line: usize,
    pub font_index: u32,
    pub glyph: String,
    pub kind: ControlKind,
    pub points: Vec<u32>,
    /// Every point of the glyph from this one on, for a range without an end (`8-`).
    pub open_from: Option<u32>,
    pub ppems: Vec<u16>,
}

/// What a style line gives its style.
#[derive(Clone, Debug, PartialEq)]
pub enum StyleForm {
    /// `script feature @ glyphs`: these glyphs belong to the style.
    Glyphs(Vec<String>),
    /// `script feature width widths`: the style's horizontal stem widths in font units.
    Widths(Vec<u32>),
}

/// One style line.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleLine {
    /// 1-based line in the text, for messages.
    pub line: usize,
    pub font_index: u32,
    /// The script tag, lower case.
    pub script: String,
    /// The feature tag, lower case.
    pub feature: String,
    pub form: StyleForm,
}

/// Parsed control instructions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ControlInstructions {
    pub lines: Vec<ControlLine>,
    /// The style lines, in text order: a later one overrides an earlier one for the same style.
    pub styles: Vec<StyleLine>,
}

impl ControlInstructions {
    /// The instructions of the first font split by glyph, under the names the glyphs have in `font`
    /// ([`GlyphNames`]), so a run over many glyphs looks each one up once. Lines for another font
    /// index or a glyph the font lacks are left out and reported.
    pub fn by_glyph(&self, font: &Font, warnings: &mut Vec<String>) -> HashMap<String, ControlInstructions> {
        let mut out: HashMap<String, ControlInstructions> = HashMap::new();
        let mut names = GlyphNames::new(font);
        let mut reports = Vec::new();
        for l in &self.lines {
            if l.font_index != 0 {
                reports
                    .push(format!("control instructions, line {}: font index {} is not the first font; the line was left out", l.line, l.font_index));
                continue;
            }
            let Some(glyph) = names.find(&l.glyph) else {
                reports.push(format!("control instructions, line {}: there is no glyph `{}`", l.line, l.glyph));
                continue;
            };
            out.entry(glyph.clone()).or_default().lines.push(ControlLine { glyph, ..l.clone() });
        }
        // One entry for several glyphs gives several lines with one number.
        reports.dedup();
        let more = reports.len().saturating_sub(MAX_REPORTED_LINES);
        warnings.extend(reports.into_iter().take(MAX_REPORTED_LINES));
        if more > 0 {
            warnings.push(format!(
                "control instructions: {more} more {entries} another font or a glyph the font does not have",
                entries = glyphcraft_model::noun(more, "entry names", "entries name")
            ));
        }
        out
    }

    /// Replaces the glyph indexes and ranges the lines name with the glyph names of `order`
    /// (glyph 0 first), one line per glyph. A name of `order` stays a name even when it looks
    /// like an index or a range; any other word stays as written, for the glyph lookup to report.
    /// Returns a warning for each index or range that names no glyph, which is left out.
    pub fn resolve_glyphs(&mut self, order: &[&str]) -> Result<Vec<String>, HintingError> {
        let position: std::collections::HashMap<&str, usize> = order.iter().enumerate().rev().map(|(i, n)| (*n, i)).collect();
        let mut warnings = Vec::new();
        let mut budget = MAX_CONTROL_NUMBERS;
        let too_many = || HintingError::LimitExceeded { what: "points and sizes in control instructions", limit: MAX_CONTROL_NUMBERS };
        let mut lines = Vec::with_capacity(self.lines.len());
        for l in std::mem::take(&mut self.lines) {
            let names = match glyph_ids(&l.glyph, order, &position) {
                Ok(names) => names,
                Err(why) => {
                    warnings.push(format!("control instructions, line {}: {why}; the entry was left out", l.line));
                    continue;
                }
            };
            let per_line = l.points.len().saturating_add(l.ppems.len());
            for name in names {
                if lines.len() >= MAX_CONTROL_LINES {
                    return Err(HintingError::LimitExceeded { what: "control instructions", limit: MAX_CONTROL_LINES });
                }
                budget = budget.checked_sub(per_line).ok_or_else(too_many)?;
                lines.push(ControlLine { glyph: name, ..l.clone() });
            }
        }
        self.lines = lines;
        for s in &mut self.styles {
            let StyleForm::Glyphs(ids) = &mut s.form else { continue };
            let mut names = Vec::with_capacity(ids.len());
            for id in ids.iter() {
                match glyph_ids(id, order, &position) {
                    Ok(found) => {
                        budget = budget.checked_sub(found.len()).ok_or_else(too_many)?;
                        names.extend(found);
                    }
                    Err(why) => warnings.push(format!("control instructions, line {}: {why}; it was left out", s.line)),
                }
            }
            *ids = names;
        }
        Ok(warnings)
    }

    /// [`Self::resolve_glyphs`] for hinting the source of a font that is not being compiled. `order`
    /// is the exported font's glyph order: the name each glyph has there and its name in the source.
    /// Control instructions speak of the exported font; the result names the source's glyphs. A glyph
    /// the export renames is not found under its source name, as in the export.
    pub fn resolve_exported(&mut self, order: &[(String, String)]) -> Result<Vec<String>, HintingError> {
        let mut warnings = self.resolve_glyphs(&order.iter().map(|(exported, _)| exported.as_str()).collect::<Vec<_>>())?;
        let sources: HashMap<&str, &str> = order.iter().rev().map(|(exported, source)| (exported.as_str(), source.as_str())).collect();
        let renamed: HashMap<&str, &str> =
            order.iter().filter(|(e, s)| e != s && !sources.contains_key(s.as_str())).map(|(e, s)| (s.as_str(), e.as_str())).collect();
        let mut keep = |line: usize, name: &mut String| {
            if let Some(source) = sources.get(name.as_str()) {
                *name = (*source).to_string();
            } else if let Some(exported) = renamed.get(name.as_str()) {
                warnings.push(format!("control instructions, line {line}: the export names glyph `{name}` `{exported}`; the entry was left out"));
                return false;
            }
            true
        };
        self.lines.retain_mut(|l| keep(l.line, &mut l.glyph));
        for s in &mut self.styles {
            if let StyleForm::Glyphs(ids) = &mut s.form {
                ids.retain_mut(|id| keep(s.line, id));
            }
        }
        Ok(warnings)
    }
}

/// A glyph index as the manual writes one: decimal, octal after a leading `0`, hexadecimal
/// after `0x`.
fn glyph_index(word: &str) -> Option<usize> {
    let (digits, radix) = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None if word.len() > 1 && word.starts_with('0') => (word.get(1..)?, 8),
        None => (word, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok().and_then(|i| usize::try_from(i).ok())
}

/// The glyph names `id` stands for: a name of `order`, the glyph at an index, the glyphs of a
/// range `first-last` whose ends are names or indexes, or else `id` itself.
fn glyph_ids(id: &str, order: &[&str], position: &std::collections::HashMap<&str, usize>) -> Result<Vec<String>, String> {
    if position.contains_key(id) {
        return Ok(vec![id.to_string()]);
    }
    let at = |w: &str| position.get(w).copied().or_else(|| glyph_index(w));
    if let Some(i) = glyph_index(id) {
        return order.get(i).map(|n| vec![(*n).to_string()]).ok_or_else(|| format!("the font has no glyph {i}"));
    }
    let Some((first, last)) = id.split_once('-').and_then(|(a, b)| Some((at(a)?, at(b)?))) else {
        return Ok(vec![id.to_string()]);
    };
    if first > last {
        return Err(format!("`{id}` is not a range: its first glyph comes after its last"));
    }
    order.get(first..=last).map(|names| names.iter().map(|n| (*n).to_string()).collect()).ok_or_else(|| format!("`{id}` reaches past the last glyph"))
}

/// Entries of the control instructions reported one by one; the rest are counted.
const MAX_REPORTED_LINES: usize = 20;

/// The glyphs of a font by the names control instructions use: the glyph's own name, else its
/// production name (`uni0430` for `a-cy`), which is what the handbook asks for.
pub(crate) struct GlyphNames<'a> {
    font: &'a Font,
    /// Production name to name, built when a name is first not found.
    production: Option<HashMap<String, String>>,
}

impl<'a> GlyphNames<'a> {
    pub(crate) fn new(font: &'a Font) -> Self {
        Self { font, production: None }
    }

    /// The font's own name of the glyph called `name`.
    pub(crate) fn find(&mut self, name: &str) -> Option<String> {
        if self.font.glyph(name).is_some() {
            return Some(name.to_string());
        }
        let font = self.font;
        let production = self.production.get_or_insert_with(|| {
            let mut map = HashMap::new();
            let Some(data) = glyph_data() else { return map };
            for g in font.glyphs.iter() {
                if let Some(p) = glyph_props(g, data, false).production_name.value {
                    map.entry(p).or_insert_with(|| g.name.clone());
                }
            }
            map
        });
        production.get(name).cloned()
    }
}

/// Parses control-instruction text.
pub fn parse(text: &str) -> Result<ControlInstructions, HintingError> {
    if text.len() > MAX_CONTROL_TEXT {
        return Err(HintingError::LimitExceeded { what: "bytes of control instructions", limit: MAX_CONTROL_TEXT });
    }
    if text.lines().count() > MAX_CONTROL_LINES {
        return Err(HintingError::LimitExceeded { what: "lines of control instructions", limit: MAX_CONTROL_LINES });
    }
    let mut out = ControlInstructions::default();
    let mut budget = MAX_CONTROL_NUMBERS;
    // Entries: (first line, text), comments removed and continued lines joined.
    let mut entry = String::new();
    let mut entry_line = 1;
    let mut continued = false;
    for (i, raw) in text.lines().enumerate() {
        let line_no = i + 1;
        if !continued {
            entry_line = line_no;
        }
        let code = raw.split('#').next().unwrap_or("");
        let (code, more) = match code.trim_end().strip_suffix('\\') {
            Some(c) => (c, true),
            None => (code, false),
        };
        for (k, part) in code.split(';').enumerate() {
            if k > 0 {
                parse_entry(&entry, entry_line, &mut out, &mut budget)?;
                entry.clear();
                entry_line = line_no;
            }
            entry.push(' ');
            entry.push_str(part);
        }
        continued = more;
        if !more {
            parse_entry(&entry, entry_line, &mut out, &mut budget)?;
            entry.clear();
        }
    }
    parse_entry(&entry, entry_line, &mut out, &mut budget)?;
    Ok(out)
}

/// A script or feature tag: four letters or digits that are no keyword.
fn tag(word: Option<&String>) -> Option<&String> {
    word.filter(|w| w.len() == 4 && w.chars().all(|c| c.is_ascii_alphanumeric()) && keyword(w).is_none())
}

fn keyword(token: &str) -> Option<&'static str> {
    let t = token.to_ascii_lowercase();
    ["left", "right", "nodir", "touch", "point", "xshift", "yshift", "width"]
        .into_iter()
        .find(|k| t == *k || (t.len() == 1 && k.starts_with(t.as_str())))
}

/// Splits an entry into words, numbers, `@`, `(`, `)`, `,` and `-`.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '@' | '(' | ')' | ',') {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            if !c.is_whitespace() {
                out.push(c.to_string());
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The points of an entry.
#[derive(Clone, Copy)]
struct Points<'a> {
    list: &'a [u32],
    open_from: Option<u32>,
}

/// Adds one line per glyph to `out`, each holding `points` and `ppems`, within the line limit
/// and the running `budget` of numbers.
#[allow(clippy::too_many_arguments)]
fn push_lines(
    out: &mut ControlInstructions,
    budget: &mut usize,
    glyphs: &[String],
    line: usize,
    font_index: u32,
    kind: &ControlKind,
    points: Points<'_>,
    ppems: &[u16],
) -> Result<(), HintingError> {
    let per_line = points.list.len().saturating_add(ppems.len());
    for g in glyphs {
        if out.lines.len() >= MAX_CONTROL_LINES {
            return Err(HintingError::LimitExceeded { what: "control instructions", limit: MAX_CONTROL_LINES });
        }
        *budget = budget
            .checked_sub(per_line)
            .ok_or(HintingError::LimitExceeded { what: "points and sizes in control instructions", limit: MAX_CONTROL_NUMBERS })?;
        out.lines.push(ControlLine {
            line,
            font_index,
            glyph: g.clone(),
            kind: kind.clone(),
            points: points.list.to_vec(),
            open_from: points.open_from,
            ppems: ppems.to_vec(),
        });
    }
    Ok(())
}

fn parse_entry(text: &str, line: usize, out: &mut ControlInstructions, budget: &mut usize) -> Result<(), HintingError> {
    let err = |message: String| HintingError::Control { line, message };
    let t = tokens(text);
    if t.is_empty() {
        return Ok(());
    }
    // Style forms: [font index] script feature @ glyphs, [font index] script feature width widths.
    let style_at = [0usize, 1].into_iter().find(|&o| {
        (o == 0 || t.first().is_some_and(|w| w.parse::<u32>().is_ok()))
            && tag(t.get(o)).is_some_and(|w| w.parse::<u32>().is_err())
            && tag(t.get(o + 1)).is_some()
            && t.get(o + 2).is_some_and(|w| w == "@" || keyword(w) == Some("width"))
    });
    if let Some(o) = style_at {
        let font_index = if o == 1 { t.first().and_then(|w| w.parse().ok()).unwrap_or(0) } else { 0 };
        let (script, feature) =
            (t.get(o).map(|w| w.to_ascii_lowercase()).unwrap_or_default(), t.get(o + 1).map(|w| w.to_ascii_lowercase()).unwrap_or_default());
        let rest = t.get(o + 3..).unwrap_or_default();
        let form = if t.get(o + 2).is_some_and(|w| w == "@") {
            let mut glyphs = Vec::new();
            let mut i = 0;
            loop {
                let g = rest
                    .get(i)
                    .filter(|w| !matches!(w.as_str(), "," | "@" | "(" | ")"))
                    .ok_or_else(|| err(format!("expected glyph names after `@` in `{}`", text.trim())))?;
                glyphs.push(g.clone());
                i += 1;
                match rest.get(i) {
                    Some(c) if c == "," => i += 1,
                    Some(w) => return Err(err(format!("unexpected `{w}` after the glyphs"))),
                    None => break,
                }
            }
            *budget = budget
                .checked_sub(glyphs.len())
                .ok_or(HintingError::LimitExceeded { what: "points and sizes in control instructions", limit: MAX_CONTROL_NUMBERS })?;
            StyleForm::Glyphs(glyphs)
        } else {
            let Numbers { list: widths, rest: after, .. } =
                numbers(rest, MAX_STYLE_WIDTHS, MAX_OFFSET, Ends::Written).map_err(|m| err(format!("widths: {m}")))?;
            if widths.is_empty() || !after.is_empty() || widths.contains(&0) {
                return Err(err(format!("the widths must be whole font units from 1 to {MAX_OFFSET}")));
            }
            StyleForm::Widths(widths)
        };
        if out.styles.len() >= MAX_CONTROL_LINES {
            return Err(HintingError::LimitExceeded { what: "control instructions", limit: MAX_CONTROL_LINES });
        }
        out.styles.push(StyleLine { line, font_index, script, feature, form });
        return Ok(());
    }
    // An optional font index, then glyphs joined by commas, then the instruction: a glyph may be
    // called like a keyword, so position decides.
    let instruction = |w: Option<&String>| w.is_some_and(|w| matches!(keyword(w), Some("left" | "right" | "nodir" | "touch" | "point")));
    let glyph_list = |from: usize| -> Option<(Vec<String>, usize)> {
        let mut glyphs = Vec::new();
        let mut i = from;
        loop {
            let g = t.get(i).filter(|w| !matches!(w.as_str(), "," | "@" | "(" | ")"))?;
            glyphs.push(g.clone());
            i += 1;
            if t.get(i).is_some_and(|w| w == ",") {
                i += 1;
            } else {
                return instruction(t.get(i)).then_some((glyphs, i));
            }
        }
    };
    // The font index is tried first: in `0 l nodir 1` the glyph is `l`, and read without an index
    // the `l` would be the instruction and `nodir` its points, which cannot be.
    let indexed = t.first().and_then(|w| w.parse::<u32>().ok()).zip(glyph_list(1));
    let (font_index, glyphs, at) = match indexed {
        Some((f, (g, at))) => (f, g, at),
        None => match glyph_list(0) {
            Some((g, at)) => (0, g, at),
            None => return Err(err(format!("expected glyphs and then left, right, nodir, touch or point in `{}`", text.trim()))),
        },
    };
    let kind_word = keyword(t.get(at).map(String::as_str).unwrap_or("")).unwrap_or("");
    let rest = t.get(at + 1..).unwrap_or_default();
    let Numbers { list: points, open_from, rest } =
        numbers(rest, MAX_CONTROL_POINTS, MAX_POINT_INDEX, Ends::Points).map_err(|m| err(format!("points: {m}")))?;
    let points = Points { list: &points, open_from };
    if points.list.is_empty() && open_from.is_none() {
        return Err(err("no point is named".into()));
    }
    let kind = match kind_word {
        "left" | "right" => {
            // Optional (left offset, right offset), whole font units.
            let (mut left_offset, mut right_offset) = (0, 0);
            if rest.first().is_some_and(|w| w == "(") {
                let inner: Vec<i32> = rest
                    .iter()
                    .skip(1)
                    .take_while(|w| *w != ")")
                    .filter(|w| *w != ",")
                    .map(|w| w.parse::<i32>().ok().filter(|v| v.unsigned_abs() <= MAX_OFFSET))
                    .collect::<Option<_>>()
                    .unwrap_or_default();
                let [l, r] = inner.as_slice() else {
                    return Err(err(format!("the offsets must be `(left, right)` in whole font units up to {MAX_OFFSET}")));
                };
                if rest.iter().filter(|w| *w == ")").count() != 1 {
                    return Err(err(format!("the offsets must be `(left, right)` in whole font units up to {MAX_OFFSET}")));
                }
                if rest.last().is_some_and(|w| w != ")") {
                    return Err(err("text after the offsets".into()));
                }
                (left_offset, right_offset) = (*l, *r);
            } else if !rest.is_empty() {
                return Err(err(format!("unexpected `{}`", rest.join(" "))));
            }
            if kind_word == "left" { ControlKind::Left { left_offset, right_offset } } else { ControlKind::Right { left_offset, right_offset } }
        }
        "nodir" => {
            if !rest.is_empty() {
                return Err(err(format!("unexpected `{}`", rest.join(" "))));
            }
            ControlKind::NoDir
        }
        _ => {
            let (mut x_shift, mut y_shift) = (0.0, 0.0);
            let mut i = 0;
            while let Some(w) = rest.get(i) {
                match keyword(w) {
                    Some(k @ ("xshift" | "yshift")) => {
                        let v: f64 = rest
                            .get(i + 1)
                            .and_then(|n| n.parse().ok())
                            .filter(|v: &f64| v.is_finite() && (-1.0..=1.0).contains(v))
                            .ok_or_else(|| err(format!("{k} needs a number of pixels from -1 to 1")))?;
                        if k == "xshift" {
                            x_shift = v
                        } else {
                            y_shift = v
                        }
                        i += 2;
                    }
                    _ => break,
                }
            }
            if rest.get(i).is_none_or(|w| w != "@") {
                return Err(err("a correction needs `@` and its sizes".into()));
            }
            let sizes = Ends::Sizes(FIRST_SIZE, LAST_SIZE);
            let Numbers { list: ppems, rest: after, .. } =
                numbers(rest.get(i + 1..).unwrap_or_default(), usize::from(MAX_DELTA_PPM), u32::from(MAX_DELTA_PPM), sizes)
                    .map_err(|m| err(format!("sizes: {m}")))?;
            if ppems.is_empty() || !after.is_empty() || ppems.contains(&0) {
                return Err(err(format!("the sizes must be pixel sizes from 1 to {MAX_DELTA_PPM}")));
            }
            let ppems: Vec<u16> = ppems.into_iter().filter_map(|p| u16::try_from(p).ok()).collect();
            let kind = if kind_word == "touch" { ControlKind::Touch { x_shift, y_shift } } else { ControlKind::Point { x_shift, y_shift } };
            return push_lines(out, budget, &glyphs, line, font_index, &kind, points, &ppems);
        }
    };
    push_lines(out, budget, &glyphs, line, font_index, &kind, points, &[])
}

/// The ends a range takes when they are left out (`8-`, `-4`, `-`).
#[derive(Clone, Copy)]
enum Ends {
    /// Both must be written.
    Written,
    /// These two.
    Sizes(u32, u32),
    /// 0 and the last point of whichever glyph the entry names ([`Numbers::open_from`]).
    Points,
}

/// What [`numbers`] read.
struct Numbers<'t> {
    list: Vec<u32>,
    /// Every number from this one on, for a range without an end.
    open_from: Option<u32>,
    /// The tokens after the numbers.
    rest: &'t [String],
}

/// A piece of a number list.
#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Number(u32),
    Dash,
    Comma,
}

/// The pieces of a token of digits and hyphens or of a comma, or `None` for any other token.
fn pieces(token: &str) -> Option<Vec<Piece>> {
    if token == "," {
        return Some(vec![Piece::Comma]);
    }
    let mut out = Vec::new();
    for (i, part) in token.split('-').enumerate() {
        if i > 0 {
            out.push(Piece::Dash);
        }
        if !part.is_empty() {
            out.push(Piece::Number(part.parse().ok()?));
        }
    }
    Some(out)
}

/// Reads the number list at the start of `t`, at most `limit` numbers in all, each at most `max`,
/// in the syntax ttfautohint's manual gives for its x-height snapping exceptions: numbers and
/// `a-b` ranges between commas, blanks and extra commas without meaning, and the ends of a range
/// optional as `ends` allows.
fn numbers(t: &[String], limit: usize, max: u32, ends: Ends) -> Result<Numbers<'_>, String> {
    let read: Vec<(usize, Piece)> =
        t.iter().map_while(|w| pieces(w)).enumerate().flat_map(|(i, list)| list.into_iter().map(move |p| (i, p))).collect();
    if let Some(w) = t.first().filter(|_| read.is_empty()) {
        return Err(format!("`{w}` is not a number or a range"));
    }
    let mut out = Numbers { list: Vec::new(), open_from: None, rest: &[] };
    let piece = |k: usize| read.get(k).map(|(_, p)| *p);
    let number = |k: usize| match piece(k) {
        Some(Piece::Number(n)) => Some(n),
        _ => None,
    };
    let mut k = 0;
    // The token after the last one read.
    let mut end = 0;
    while let Some(p) = piece(k) {
        if p == Piece::Comma {
            k += 1;
            end = read.get(k - 1).map_or(end, |(i, _)| i + 1);
            continue;
        }
        let start = k;
        let first = number(k);
        k += usize::from(first.is_some());
        let range = piece(k) == Some(Piece::Dash);
        k += usize::from(range);
        let last = if range { number(k) } else { first };
        k += usize::from(range && last.is_some());
        let shown = || {
            format!(
                "`{}{}{}`",
                first.map_or(String::new(), |n| n.to_string()),
                if range { "-" } else { "" },
                if range { last.map_or(String::new(), |n| n.to_string()) } else { String::new() }
            )
        };
        let (a, b) = match (first, last, ends) {
            (Some(a), Some(b), _) => (a, Some(b)),
            (_, _, Ends::Written) => return Err(format!("{} is not a number or a range", shown())),
            (a, b, Ends::Sizes(low, high)) => (a.unwrap_or(low), Some(b.unwrap_or(high))),
            (a, b, Ends::Points) => (a.unwrap_or(0), b),
        };
        if a > b.unwrap_or(max) || b.unwrap_or(max) > max {
            return Err(format!("{} is not a range from 0 to {max}", shown()));
        }
        match b {
            Some(b) => {
                let count = usize::try_from(b - a).unwrap_or(usize::MAX).saturating_add(1);
                if out.list.len().saturating_add(count) > limit {
                    return Err(format!("more than {limit} numbers"));
                }
                out.list.extend(a..=b);
            }
            None => out.open_from = Some(out.open_from.map_or(a, |o| o.min(a))),
        }
        // A list goes on after a comma only, and no piece of a token is left behind.
        end = read.get(k.saturating_sub(1)).map_or(end, |(i, _)| i + 1);
        match read.get(k) {
            None | Some((_, Piece::Comma)) => {}
            Some((i, _)) if *i >= end => break,
            Some((i, _)) => return Err(format!("`{}` is not a number or a range", t.get(*i).map_or("", String::as_str))),
        }
        if k == start {
            break;
        }
    }
    out.rest = t.get(end..).unwrap_or_default();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manual_s_forms_parse() {
        let text = "# comment\na, b touch 3-5 yshift 0.5 @ 12, 14-15; l n 1\n0 d left 2, 4 (-10, 20)\nlatn dflt @ e\ne p 7 x -0.25 \\\n  @ 9";
        let c = parse(text).unwrap();
        let kinds: Vec<(&str, &ControlKind, &[u32], &[u16])> =
            c.lines.iter().map(|l| (l.glyph.as_str(), &l.kind, l.points.as_slice(), l.ppems.as_slice())).collect();
        assert_eq!(kinds.len(), 5, "{kinds:?}");
        assert_eq!(kinds[0], ("a", &ControlKind::Touch { x_shift: 0.0, y_shift: 0.5 }, &[3, 4, 5][..], &[12, 14, 15][..]));
        assert_eq!(kinds[1].0, "b");
        assert_eq!((kinds[2].0, kinds[2].1), ("l", &ControlKind::NoDir));
        assert_eq!((kinds[3].0, kinds[3].1, kinds[3].2), ("d", &ControlKind::Left { left_offset: -10, right_offset: 20 }, &[2, 4][..]));
        assert_eq!((kinds[4].1, kinds[4].3), (&ControlKind::Point { x_shift: -0.25, y_shift: 0.0 }, &[9][..]));
        assert_eq!(c.lines[4].line, 5);
        assert_eq!(
            c.styles,
            vec![StyleLine { line: 4, font_index: 0, script: "latn".into(), feature: "dflt".into(), form: StyleForm::Glyphs(vec!["e".into()]) }]
        );
    }

    #[test]
    fn number_lists_take_open_ranges_blanks_and_extra_commas() {
        let one = |text: &str| parse(text).map(|c| c.lines[0].clone());
        let points = |list: &str| one(&format!("a nodir {list}")).map(|l| (l.points, l.open_from));
        assert_eq!(points("8-").unwrap(), (vec![], Some(8)));
        assert_eq!(points("-2, 7").unwrap(), (vec![0, 1, 2, 7], None));
        assert_eq!(points("1, 9-, 12 -").unwrap(), (vec![1], Some(9)));
        assert_eq!(points("2 - 4,, 6 -7,").unwrap(), (vec![2, 3, 4, 6, 7], None));
        assert_eq!(points("-").unwrap(), (vec![], Some(0)));
        for wrong in ["2--4", "2-3-4", "4-2", "1 2", ",", "70000", "x"] {
            assert!(points(wrong).is_err(), "{wrong}");
        }
        let sizes = |list: &str| one(&format!("a touch 1 y 0.5 @ {list}")).map(|l| l.ppems);
        assert_eq!(sizes("-7, 52-").unwrap(), [6, 7, 52, 53]);
        assert!(sizes("0-7").is_err());
        assert!(parse("latn dflt width 40-").is_err(), "widths are single numbers or closed ranges");
    }

    #[test]
    fn style_forms_take_glyph_lists_and_widths() {
        let c = parse("1 CYRL dflt @ a, b.alt\nlatn smcp width 40, 50-51; grek dflt width 30").unwrap();
        let forms: Vec<_> = c.styles.iter().map(|s| (s.font_index, s.script.as_str(), s.feature.as_str(), &s.form)).collect();
        assert_eq!(forms[0], (1, "cyrl", "dflt", &StyleForm::Glyphs(vec!["a".into(), "b.alt".into()])));
        assert_eq!(forms[1], (0, "latn", "smcp", &StyleForm::Widths(vec![40, 50, 51])));
        assert_eq!(forms[2], (0, "grek", "dflt", &StyleForm::Widths(vec![30])));
        assert!(c.lines.is_empty());
        for text in ["latn dflt @", "latn dflt @ a b", "latn dflt width", "latn dflt width 0", "latn dflt width 40 @ a", "latn dflt width 40000"] {
            assert!(matches!(parse(text), Err(HintingError::Control { line: 1, .. })), "{text}");
        }
    }

    /// Glyph indexes (decimal, octal, hexadecimal) and ranges of names or indexes name the same
    /// glyphs as their names; an index or range that names no glyph is warned about and left out.
    #[test]
    fn glyph_indexes_and_ranges_name_glyphs_of_the_order() {
        let order = [".notdef", "space", "a", "b", "c", "a.sc", "b.sc", "10"];
        let mut by_index = parse("2 touch 1 @ 12\n0x3, 04 nodir 1\nlatn smcp @ a.sc-6, 1\n1 2-b left 3").unwrap();
        assert!(by_index.resolve_glyphs(&order).unwrap().is_empty());
        let mut by_name = parse("a touch 1 @ 12\nb, c nodir 1\nlatn smcp @ a.sc, b.sc, space\n1 a, b left 3").unwrap();
        assert!(by_name.resolve_glyphs(&order).unwrap().is_empty());
        assert_eq!(by_index, by_name);

        let mut named = parse("10 nodir 1\nlatn smcp @ x.sc-y.sc").unwrap();
        assert!(named.resolve_glyphs(&order).unwrap().is_empty());
        assert_eq!(named.lines[0].glyph, "10", "a glyph's name wins over the index it looks like");
        assert_eq!(named.styles[0].form, StyleForm::Glyphs(vec!["x.sc-y.sc".into()]), "an unknown name is left for the lookup");

        let mut missing = parse("9 nodir 1\nc-a nodir 1\nb-99 nodir 1\nlatn smcp @ a, 0x20").unwrap();
        let warnings = missing.resolve_glyphs(&order).unwrap();
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert!(missing.lines.is_empty());
        assert_eq!(missing.styles[0].form, StyleForm::Glyphs(vec!["a".into()]));
    }

    /// The exported font has `b` as `beta`, and `a` in the place of `c`: indexes and names are the exported font's, the
    /// result's names are the source's.
    #[test]
    fn exported_indexes_and_names_give_source_glyphs() {
        let order: Vec<(String, String)> =
            [(".notdef", ".notdef"), ("space", "space"), ("beta", "b"), ("c", "a")].map(|(e, s)| (e.to_string(), s.to_string())).into();
        let mut c = parse("2 nodir 1\nbeta nodir 2\n3 nodir 3\nb nodir 4\nhidden nodir 5\nlatn smcp @ beta, b, c").unwrap();
        let warnings = c.resolve_exported(&order).unwrap();
        assert_eq!(c.lines.iter().map(|l| l.glyph.as_str()).collect::<Vec<_>>(), ["b", "b", "a", "hidden"]);
        assert_eq!(c.styles[0].form, StyleForm::Glyphs(vec!["b".into(), "a".into()]));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("line 4") && warnings[0].contains("`beta`"), "{warnings:?}");
    }

    #[test]
    fn a_glyph_called_like_a_keyword_may_follow_a_font_index() {
        for text in ["l n 1", "0 l n 1", "0 l l 1", "0, l n 1", "5 l 1"] {
            assert!(parse(text).is_ok(), "{text}: {:?}", parse(text));
        }
        let line = |text: &str| parse(text).unwrap().lines.remove(0);
        assert_eq!((line("0 l n 1").glyph.as_str(), line("0 l n 1").kind), ("l", ControlKind::NoDir));
        assert_eq!((line("2 l l 1").font_index, line("2 l l 1").glyph.as_str()), (2, "l"));
        assert_eq!(line("5 l 1").glyph, "5", "glyph 5, left");
    }

    #[test]
    fn glyphs_are_found_by_production_name_and_missing_ones_are_reported() {
        let mut font = Font::new("Names");
        let mut g = glyphcraft_model::Glyph::new("a-cy");
        g.unicodes.push(0x430);
        font.glyphs.push(g);
        let c = parse("uni0430, A nodir 1\na-cy left 2\nnothere nodir 1\n1 A nodir 3").unwrap();
        let mut warnings = Vec::new();
        let by = c.by_glyph(&font, &mut warnings);
        assert_eq!(by.len(), 2, "{by:?}");
        assert_eq!(by["a-cy"].lines.iter().map(|l| (l.line, l.glyph.as_str())).collect::<Vec<_>>(), [(1, "a-cy"), (2, "a-cy")]);
        assert_eq!(by["A"].lines.len(), 1);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("line 3") && warnings[0].contains("nothere") && warnings[1].contains("line 4"), "{warnings:?}");
    }

    #[test]
    fn malformed_text_is_refused_with_its_line() {
        for (text, line) in [
            ("a frob 1", 1),
            ("\na touch 1 @", 2),
            ("a touch 1 yshift 3 @ 12", 1),
            ("a touch 1 @ 0", 1),
            ("a left", 1),
            ("a left 1 (5)", 1),
            ("a right 1 (5, 40000)", 1),
            ("a nodir 1-4000000000", 1),
            ("a nodir 9-3", 1),
            ("touch 1 @ 12", 1),
            ("a touch 1 @ 12-99999", 1),
        ] {
            match parse(text) {
                Err(HintingError::Control { line: l, .. }) => assert_eq!(l, line, "{text}"),
                other => panic!("{text}: {other:?}"),
            }
        }
        assert!(matches!(parse(&"a n 1\n".repeat(MAX_CONTROL_LINES + 1)), Err(HintingError::LimitExceeded { .. })));
    }

    #[test]
    fn many_glyphs_on_one_entry_stay_within_the_limits() {
        // One short entry naming many glyphs copies its points once per glyph.
        let text = format!("{} nodir 0-65535", vec!["a"; 100].join(","));
        let e = parse(&text).unwrap_err();
        assert!(matches!(e, HintingError::LimitExceeded { limit: MAX_CONTROL_NUMBERS, .. }), "{e:?}");
        assert!(e.to_string().contains("points and sizes"), "{e}");
        let text = format!("{} nodir 1", vec!["a"; MAX_CONTROL_LINES + 1].join(","));
        assert!(matches!(parse(&text), Err(HintingError::LimitExceeded { limit: MAX_CONTROL_LINES, .. })));
    }
}
