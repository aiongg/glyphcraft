//! TrueType instructions as a text program: one instruction per line, read back by the same
//! grammar. Rows: `hint.tt.setProgramText`, `hint.tt.getProgramText`.
//!
//! The grammar is our own (the reference manual names the Code panel and gives no syntax; guesses
//! on the rows). Keywords are case-insensitive, a name is a double-quoted string, and `;` starts
//! a comment.
//!
//! ```text
//! Snap 0.3 [zone <zone>] [rounding <mode>] [horizontal]
//! Stem 0.3 0.5 [stem <stem>] [triple] [rounding <mode>] [horizontal]   ; reference, then target
//! Shift 0.3 0.5 [rounding <mode>] [horizontal]                          ; reference, then target
//! Interpolate 0.3 0.5 0.4 [rounding <mode>] [horizontal]                ; two references, then target
//! Delta 0.3 "Bold" 12-14 up 16 down {0, 0, 0, 0, 0, 0} 9 up
//! ```
//!
//! * A point is `path.node` (counted as the commands count them), `path.node&path.node` for the
//!   intersection of two node pairs, or `lsb` or `rsb`.
//! * `<zone>` and `<stem>` are `auto`, `none`, `#index` or a quoted name; `<mode>` is `round`,
//!   `up`, `down`, `none` or `gdiOnly`. Written text leaves out what is the default of the type.
//! * A Delta names a column (a quoted master or instance name, or a stored key in braces)
//!   followed by `ppm direction` pairs; a ppm is one size or a range `a-b`.
//! * Flagged `triple` Stem instructions group by threes in list order, as stored.
//!
//! Parsing checks every instruction against the touched state of the ones before it, the way the
//! commands do, and names the line of the first failure.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use glyphcraft_model::Layer;

use crate::replay::TouchedState;
use crate::settings::{DeltaDir, Deltas};
use crate::{Direction, MAX_DELTA_COLUMNS, MAX_DELTA_PPM, MAX_LAYER_HINTS, NodeRef, Rounding, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef};

/// Most bytes of program text accepted.
pub const MAX_PROGRAM_TEXT: usize = 1 << 20;

/// Why a program did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextError {
    /// The line, from 1.
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for TextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// What the names and points of a program resolve against.
pub struct TextEnv<'a> {
    /// The layer the program is for: its nodes must exist.
    pub layer: &'a Layer,
    /// The main master's TT zone names, by index.
    pub zones: &'a [String],
    /// The main master's TT stems by index: name and whether the stem is horizontal.
    pub stems: &'a [(String, bool)],
    /// A Delta column (a name or a key in braces) as the stored key, or why it names none.
    pub column: &'a dyn Fn(&str) -> Result<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Quoted(String),
}

impl Tok {
    fn text(&self) -> &str {
        match self {
            Tok::Word(s) | Tok::Quoted(s) => s,
        }
    }

    /// The keyword a bare word spells, lowercase.
    fn keyword(&self) -> Option<String> {
        match self {
            Tok::Word(s) => Some(s.to_ascii_lowercase()),
            Tok::Quoted(_) => None,
        }
    }
}

fn tokens(line: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            c if c.is_whitespace() => {
                chars.next();
            }
            ';' => break,
            '"' => {
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '\\')) => s.push(e),
                            _ => return Err("a name has only the escapes \\\" and \\\\".into()),
                        },
                        Some(c) => s.push(c),
                        None => return Err("a name is missing its closing quote".into()),
                    }
                }
                out.push(Tok::Quoted(s));
            }
            '{' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some(c) => {
                            s.push(c);
                            if c == '}' {
                                break;
                            }
                        }
                        None => return Err("a column key is missing its closing brace".into()),
                    }
                }
                out.push(Tok::Word(s));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == ';' || c == '"' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                out.push(Tok::Word(s));
            }
        }
    }
    Ok(out)
}

struct Cursor {
    toks: std::vec::IntoIter<Tok>,
    next: Option<Tok>,
}

impl Cursor {
    fn new(toks: Vec<Tok>) -> Self {
        let mut toks = toks.into_iter();
        let next = toks.next();
        Self { toks, next }
    }

    fn take(&mut self) -> Option<Tok> {
        std::mem::replace(&mut self.next, self.toks.next())
    }
}

fn node(text: &str, layer: &Layer) -> Result<NodeRef, String> {
    let bad = || format!("`{text}` is not a point: write path.node, path.node&path.node, lsb or rsb");
    let (path, node) = text.split_once('.').ok_or_else(bad)?;
    let r = NodeRef::new(path.parse().map_err(|_| bad())?, node.parse().map_err(|_| bad())?);
    r.check(layer).map_err(|_| format!("point {}.{} does not resolve on the layer", r.path, r.node))?;
    Ok(r)
}

fn point(cur: &mut Cursor, layer: &Layer, what: &str) -> Result<TtPoint, String> {
    let Some(Tok::Word(text)) = cur.take() else { return Err(format!("expected {what}: a point")) };
    match text.to_ascii_lowercase().as_str() {
        "lsb" => Ok(TtPoint::Lsb),
        "rsb" => Ok(TtPoint::Rsb),
        _ => match text.split_once('&') {
            Some((a, b)) => Ok(TtPoint::Intersection { a: node(a, layer)?, b: node(b, layer)? }),
            None => Ok(TtPoint::Node(node(&text, layer)?)),
        },
    }
}

fn rounding_of(word: &str) -> Option<Rounding> {
    match word.to_ascii_lowercase().as_str() {
        "round" => Some(Rounding::Round),
        "up" => Some(Rounding::Up),
        "down" => Some(Rounding::Down),
        "none" => Some(Rounding::NoRounding),
        "gdionly" => Some(Rounding::GdiOnly),
        _ => None,
    }
}

fn rounding_word(r: Rounding) -> &'static str {
    match r {
        Rounding::Round => "round",
        Rounding::Up => "up",
        Rounding::Down => "down",
        Rounding::NoRounding => "none",
        Rounding::GdiOnly => "gdiOnly",
    }
}

/// A zone or stem reference: `auto`, `none`, `#index` or a quoted name. `None` is `none`, an
/// index with the entry's orientation when the entries have one.
fn reference(tok: Option<Tok>, names: &[&str], what: &str) -> Result<Option<Option<usize>>, String> {
    let Some(tok) = tok else { return Err(format!("`{what}` needs auto, none, #index or a quoted name")) };
    match &tok {
        Tok::Quoted(name) => match names.iter().position(|n| n == name) {
            Some(i) => Ok(Some(Some(i))),
            None => Err(format!("the main master has no TT {what} named \"{name}\"")),
        },
        Tok::Word(w) => match w.to_ascii_lowercase().as_str() {
            "auto" => Ok(None),
            "none" => Ok(Some(None)),
            _ => match w.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
                Some(i) => Ok(Some(Some(i))),
                None => Err(format!("`{what}` needs auto, none, #index or a quoted name, found `{w}`")),
            },
        },
    }
}

struct Options {
    direction: Option<Direction>,
    rounding: Option<Rounding>,
    zone: Option<ZoneRef>,
    stem: Option<(StemRef, Option<bool>)>,
    triple: bool,
}

fn options(cur: &mut Cursor, kind: &str, env: &TextEnv) -> Result<Options, String> {
    let mut o = Options { direction: None, rounding: None, zone: None, stem: None, triple: false };
    while let Some(tok) = cur.take() {
        let word = tok.keyword().ok_or_else(|| format!("unexpected name \"{}\"", tok.text()))?;
        let twice = || format!("`{word}` is given twice");
        match word.as_str() {
            "horizontal" | "vertical" => {
                if o.direction.is_some() {
                    return Err("the direction is given twice".into());
                }
                o.direction = Some(if word == "horizontal" { Direction::Horizontal } else { Direction::Vertical });
            }
            "rounding" => {
                if o.rounding.is_some() {
                    return Err(twice());
                }
                let mode = cur.take().and_then(|t| t.keyword());
                o.rounding =
                    Some(mode.as_deref().and_then(rounding_of).ok_or_else(|| "`rounding` needs round, up, down, none or gdiOnly".to_string())?);
            }
            "zone" if kind == "snap" => {
                if o.zone.is_some() {
                    return Err(twice());
                }
                let names: Vec<&str> = env.zones.iter().map(String::as_str).collect();
                o.zone = Some(match reference(cur.take(), &names, "zone")? {
                    None => ZoneRef::Auto,
                    Some(None) => ZoneRef::NoZone,
                    Some(Some(i)) => ZoneRef::Index(i),
                });
            }
            "stem" if kind == "stem" => {
                if o.stem.is_some() {
                    return Err(twice());
                }
                let names: Vec<&str> = env.stems.iter().map(|(n, _)| n.as_str()).collect();
                o.stem = Some(match reference(cur.take(), &names, "stem")? {
                    None => (StemRef::Auto, None),
                    Some(None) => (StemRef::NoStem, None),
                    Some(Some(i)) => (StemRef::Index(i), env.stems.get(i).map(|(_, h)| *h)),
                });
            }
            "triple" if kind == "stem" => {
                if o.triple {
                    return Err(twice());
                }
                o.triple = true;
            }
            other => return Err(format!("a {kind} instruction has no option `{other}`")),
        }
    }
    Ok(o)
}

/// A ppm or a range `a-b`.
fn ppms(text: &str) -> Result<std::ops::RangeInclusive<u16>, String> {
    let size = |t: &str| {
        t.parse::<u16>()
            .ok()
            .filter(|n| (1..=MAX_DELTA_PPM).contains(n))
            .ok_or_else(|| format!("`{text}` is not a size from 1 to {MAX_DELTA_PPM} or a range such as 12-14"))
    };
    let (a, b) = match text.split_once('-') {
        Some((a, b)) => (size(a)?, size(b)?),
        None => (size(text)?, size(text)?),
    };
    if a > b {
        return Err(format!("the range `{text}` runs backwards"));
    }
    Ok(a..=b)
}

fn delta_cells(cur: &mut Cursor, env: &TextEnv) -> Result<Deltas, String> {
    let mut cells = Deltas::new();
    let mut column: Option<String> = None;
    let mut count = 0usize;
    while let Some(tok) = cur.take() {
        let is_column = matches!(&tok, Tok::Quoted(_)) || tok.text().starts_with('{');
        if is_column {
            let key = (env.column)(tok.text())?;
            cells.entry(key.clone()).or_default();
            if cells.len() > MAX_DELTA_COLUMNS {
                return Err(format!("a Delta instruction may have cells in at most {MAX_DELTA_COLUMNS} columns"));
            }
            column = Some(key);
            continue;
        }
        let Some(col) = &column else { return Err("a Delta names a column first: a quoted master or instance name, or a key in braces".into()) };
        let range = ppms(tok.text())?;
        let dir = match cur.take().and_then(|t| t.keyword()).as_deref() {
            Some("up") => DeltaDir::Up,
            Some("down") => DeltaDir::Down,
            _ => return Err(format!("size `{}` needs `up` or `down`", tok.text())),
        };
        let rows = cells.entry(col.clone()).or_default();
        for size in range {
            count = count.saturating_add(1);
            if count > MAX_DELTA_COLUMNS * usize::from(MAX_DELTA_PPM) {
                return Err("a Delta names too many cells".into());
            }
            rows.insert(size, dir);
        }
    }
    cells.retain(|_, rows| !rows.is_empty());
    Ok(cells)
}

fn line_instruction(toks: Vec<Tok>, env: &TextEnv) -> Result<TtInstruction, String> {
    let mut cur = Cursor::new(toks);
    let head = cur.take().ok_or("empty line")?;
    let kind = head.keyword().ok_or("a line starts with Snap, Stem, Shift, Interpolate or Delta")?;
    let layer = env.layer;
    match kind.as_str() {
        "delta" => {
            let target = point(&mut cur, layer, "the point")?;
            let cells = delta_cells(&mut cur, env)?;
            Ok(TtInstruction::new(TtKind::Delta { cells }, Direction::Vertical, target))
        }
        "snap" | "stem" | "shift" | "interpolate" => {
            let (origin, other, target) = match kind.as_str() {
                "snap" => (None, None, point(&mut cur, layer, "the point")?),
                "interpolate" => {
                    let a = point(&mut cur, layer, "the first reference")?;
                    let b = point(&mut cur, layer, "the second reference")?;
                    (Some(a), Some(b), point(&mut cur, layer, "the target")?)
                }
                _ => {
                    let origin = point(&mut cur, layer, "the reference")?;
                    (Some(origin), None, point(&mut cur, layer, "the target")?)
                }
            };
            let o = options(&mut cur, &kind, env)?;
            let direction = o.direction.unwrap_or(Direction::Vertical);
            let (stem, horizontal) = o.stem.unwrap_or((StemRef::Auto, None));
            if let Some(h) = horizontal
                && h != (direction == Direction::Vertical)
            {
                return Err("the stem's orientation does not suit the direction: vertical instructions fit horizontal stems and horizontal ones vertical stems".into());
            }
            if o.triple && direction == Direction::Horizontal {
                return Err("a triple hint links vertical instructions".into());
            }
            let tt = match kind.as_str() {
                "snap" => TtKind::Snap { zone: o.zone.unwrap_or(ZoneRef::Auto) },
                "stem" => TtKind::Stem { stem, triple: o.triple.then_some(0) },
                "shift" => TtKind::Shift,
                _ => TtKind::Interpolate,
            };
            let mut t = TtInstruction::new(tt, direction, target);
            t.origin = origin;
            t.other = other;
            t.rounding = o.rounding.unwrap_or(t.rounding);
            Ok(t)
        }
        other => Err(format!("`{other}` is not an instruction: Snap, Stem, Shift, Interpolate or Delta")),
    }
}

/// Parses `text` into instructions, each checked against the touched state of the ones before.
pub fn parse_program(text: &str, env: &TextEnv) -> Result<Vec<TtInstruction>, TextError> {
    if text.len() > MAX_PROGRAM_TEXT {
        return Err(TextError { line: 1, message: format!("the program is longer than {MAX_PROGRAM_TEXT} bytes") });
    }
    let mut list: Vec<TtInstruction> = Vec::new();
    let mut lines: Vec<usize> = Vec::new();
    let mut state = TouchedState::default();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let fail = |message: String| TextError { line, message };
        let toks = tokens(raw).map_err(fail)?;
        if toks.is_empty() {
            continue;
        }
        if list.len() >= MAX_LAYER_HINTS {
            return Err(fail(format!("more than {MAX_LAYER_HINTS} instructions")));
        }
        let t = line_instruction(toks, env).map_err(fail)?;
        state.check(&t).map_err(fail)?;
        state.run(&t);
        list.push(t);
        lines.push(line);
    }
    // The stored form keeps one flag, so the flagged Stem instructions form groups of three.
    let flagged: Vec<usize> =
        list.iter().enumerate().filter(|(_, t)| matches!(t.kind, TtKind::Stem { triple: Some(_), .. })).map(|(i, _)| i).collect();
    if !flagged.len().is_multiple_of(3) {
        let line = flagged.last().and_then(|i| lines.get(*i)).copied().unwrap_or(1);
        return Err(TextError { line, message: "`triple` Stem instructions come in threes".into() });
    }
    for (n, &i) in flagged.iter().enumerate() {
        if let Some(TtInstruction { kind: TtKind::Stem { triple, .. }, .. }) = list.get_mut(i) {
            *triple = u32::try_from(n / 3).ok();
        }
    }
    Ok(list)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn write_point(out: &mut String, p: &TtPoint) {
    match p {
        TtPoint::Node(r) => {
            let _ = write!(out, "{}.{}", r.path, r.node);
        }
        TtPoint::Intersection { a, b } => {
            let _ = write!(out, "{}.{}&{}.{}", a.path, a.node, b.path, b.node);
        }
        TtPoint::Lsb => out.push_str("lsb"),
        TtPoint::Rsb => out.push_str("rsb"),
    }
}

/// A zone or stem written as a quoted name, or `#index` when the name is missing, repeated or runs
/// over several lines, which a program's lines cannot hold.
fn write_reference(index: usize, names: &[&str]) -> String {
    match names.get(index) {
        Some(n) if names.iter().filter(|m| *m == n).count() == 1 && !n.contains('\n') => quote(n),
        _ => format!("#{index}"),
    }
}

/// The text program of `list`: what [`parse_program`] reads back to the same instructions.
pub fn format_program(list: &[TtInstruction], zones: &[String], stems: &[(String, bool)]) -> String {
    let zone_names: Vec<&str> = zones.iter().map(String::as_str).collect();
    let stem_names: Vec<&str> = stems.iter().map(|(n, _)| n.as_str()).collect();
    let mut out = String::new();
    for t in list {
        let head = match &t.kind {
            TtKind::Snap { .. } => "Snap",
            TtKind::Stem { .. } => "Stem",
            TtKind::Shift => "Shift",
            TtKind::Interpolate => "Interpolate",
            TtKind::Delta { .. } => "Delta",
        };
        out.push_str(head);
        for p in t.origin.iter().chain(&t.other) {
            out.push(' ');
            write_point(&mut out, p);
        }
        out.push(' ');
        write_point(&mut out, &t.target);
        match &t.kind {
            TtKind::Snap { zone } => match zone {
                ZoneRef::Auto => {}
                ZoneRef::NoZone => out.push_str(" zone none"),
                ZoneRef::Index(i) => {
                    let _ = write!(out, " zone {}", write_reference(*i, &zone_names));
                }
            },
            TtKind::Stem { stem, triple } => {
                match stem {
                    StemRef::Auto => {}
                    StemRef::NoStem => out.push_str(" stem none"),
                    StemRef::Index(i) => {
                        let _ = write!(out, " stem {}", write_reference(*i, &stem_names));
                    }
                }
                if triple.is_some() {
                    out.push_str(" triple");
                }
            }
            TtKind::Delta { cells } => {
                for (column, rows) in cells {
                    if column.starts_with('{') {
                        let _ = write!(out, " {column}");
                    } else {
                        let _ = write!(out, " {}", quote(column));
                    }
                    write_rows(&mut out, rows);
                }
            }
            _ => {}
        }
        if !matches!(t.kind, TtKind::Delta { .. }) && t.rounding != TtInstruction::default_rounding(&t.kind) {
            let _ = write!(out, " rounding {}", rounding_word(t.rounding));
        }
        if t.direction == Direction::Horizontal {
            out.push_str(" horizontal");
        }
        out.push('\n');
    }
    out
}

/// `ppm direction` pairs, runs of neighbouring sizes with one direction as ranges.
fn write_rows(out: &mut String, rows: &BTreeMap<u16, DeltaDir>) {
    let mut run: Option<(u16, u16, DeltaDir)> = None;
    let flush = |out: &mut String, run: Option<(u16, u16, DeltaDir)>| {
        if let Some((a, b, d)) = run {
            let dir = if d == DeltaDir::Up { "up" } else { "down" };
            if a == b {
                let _ = write!(out, " {a} {dir}");
            } else {
                let _ = write!(out, " {a}-{b} {dir}");
            }
        }
    };
    for (&ppm, &d) in rows {
        run = match run {
            Some((a, b, rd)) if rd == d && b.checked_add(1) == Some(ppm) => Some((a, ppm, rd)),
            other => {
                flush(out, other);
                Some((ppm, ppm, d))
            }
        };
    }
    flush(out, run);
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Path, Shape};

    use super::*;

    fn layer() -> Layer {
        let mut l = Layer::new("m01", 500.0);
        l.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        l
    }

    fn parse(text: &str) -> Result<Vec<TtInstruction>, TextError> {
        let layer = layer();
        let zones = vec!["x-height".to_string(), "base".to_string()];
        let stems = vec![("Thin".to_string(), true), ("Upright".to_string(), false)];
        let column = |key: &str| -> Result<String, String> {
            match key {
                "Bold" => Ok("{700, 0, 0, 0, 0, 0}".into()),
                k if k.starts_with('{') => Ok(k.into()),
                k => Err(format!("no column {k}")),
            }
        };
        parse_program(text, &TextEnv { layer: &layer, zones: &zones, stems: &stems, column: &column })
    }

    #[test]
    fn written_text_reads_back_to_the_same_instructions() {
        let text = "Snap 0.0 zone \"x-height\" rounding up\nStem 0.0 0.1 stem \"Thin\"\nShift 0.1 0.2\n\
                    Interpolate 0.0 0.2 0.3 rounding gdiOnly\nDelta 1.0 {700, 0, 0, 0, 0, 0} 12-14 up 16 down\nSnap 0.3 horizontal\n";
        let list = parse(text).unwrap();
        assert_eq!(list.len(), 6);
        let zones = vec!["x-height".to_string(), "base".to_string()];
        let stems = vec![("Thin".to_string(), true), ("Upright".to_string(), false)];
        let written = format_program(&list, &zones, &stems);
        assert_eq!(parse(&written).unwrap(), list);
        assert_eq!(format_program(&parse(&written).unwrap(), &zones, &stems), written);
    }

    #[test]
    fn a_name_with_a_line_break_is_written_as_its_index() {
        let list = parse("Snap 0.0 zone \"base\"\n").unwrap();
        let written = format_program(&list, &["x-height".to_string(), "ba\nse".to_string()], &[]);
        assert_eq!(written, "Snap 0.0 zone #1\n");
        assert_eq!(parse(&written).unwrap(), list);
    }

    #[test]
    fn errors_name_the_line() {
        assert_eq!(parse("Snap 0.0\nSnap 9.9\n").unwrap_err().line, 2);
        assert_eq!(parse("; nothing\nSnap 0.0\nFlip 0.1\n").unwrap_err().line, 3);
        // A Shift whose reference was never touched.
        assert!(parse("Shift 0.0 0.1\n").is_err());
        assert!(parse("Snap 0.0 zone \"nope\"\n").is_err());
        assert!(parse("Snap 0.0 \"text\n").is_err());
        assert!(parse("Delta 0.0 12 up\n").is_err());
        assert!(parse("Delta 0.0 \"Bold\" 60000 up\n").is_err());
    }

    #[test]
    fn a_horizontal_stem_does_not_suit_a_horizontal_instruction() {
        assert!(parse("Snap 0.0\nStem 0.0 0.1 stem \"Thin\" horizontal\n").is_err());
        assert!(parse("Snap 0.0\nStem 0.0 0.1 stem \"Thin\"\n").is_ok());
    }

    #[test]
    fn triple_stems_come_in_threes() {
        let three = "Snap 0.0\nStem 0.0 0.1 triple\nStem 0.1 0.2 triple\nStem 0.2 0.3 triple\n";
        let list = parse(three).unwrap();
        assert!(list.iter().skip(1).all(|t| matches!(t.kind, TtKind::Stem { triple: Some(0), .. })));
        assert!(parse("Snap 0.0\nStem 0.0 0.1 triple\n").is_err());
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        assert!(parse("\n; only a comment\n   \n").unwrap().is_empty());
        assert_eq!(parse("snap 0.0 ; keep\n").unwrap().len(), 1);
    }
}
